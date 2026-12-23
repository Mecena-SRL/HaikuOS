//! Memoria unificata: RAM, RAM compressa, VRAM libera e SSD come un solo spazio di pagine.
//!
//! È il motore usato dal kernel (`x86/kernel/src/unimem.rs`); nasce dal prototipo di
//! `sim/src/fusion.rs`. Qui si decide dove sta ogni pagina, il kernel esegue ([`Hw`]): tabelle di
//! pagina, bit di accesso della CPU, letture e scritture su VRAM e disco. Progetto:
//! docs/fusion-memory.md, sezione 7.
//!
//! Regole:
//! - **Niente heap**: tabelle e memorie di lavoro le dà chi crea il motore. Un errore di pagina non
//!   alloca mai.
//! - **Nessuna promessa oltre ciò che c'è**: si ammettono al massimo `RAM + VRAM + SSD` pagine. La
//!   compressione è un guadagno, non conta. Ogni frame di RAM compressa ospita almeno una pagina,
//!   quindi finché il conto torna c'è sempre un posto libero dove mandare una vittima.
//! - **Fuori dalla RAM tutto è cifrato** (ChaCha20-Poly1305, chiave nuova a ogni avvio, contatore mai
//!   ripetuto). L'impronta sta in RAM: una pagina alterata, spostata o vecchia si riconosce.
//! - **Pagine ferme** (`pin`): una scheda le legge e le scrive senza passare dalle tabelle della CPU,
//!   quindi non se ne vanno finché non ha finito. Al massimo un quarto della RAM.
//! - Una pagina di soli zeri non occupa memoria. Ogni frame dato è riscritto per intero: nessuno
//!   vede dati altrui.
#![cfg_attr(not(test), no_std)]

mod lz;

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};

pub const PAGE: usize = 4096;
pub type PageBuf = [u8; PAGE];
/// Pezzi in cui si divide un frame di RAM compressa.
const CHUNKS: usize = 16;
const CHUNK: usize = PAGE / CHUNKS;
/// Intestazione di una pagina compressa: pagina (u32) e byte (u16).
const HEAD: usize = 6;
/// Pezzi massimi di una pagina compressa: oltre 3/4 non conviene.
const MAX_CHUNKS: usize = 12;
/// Parti di una regione su cui si impara separatamente.
pub const PARTS: usize = 8;
pub const MAX_REGIONS: usize = 32;
pub const MAX_PROFILES: usize = 64;
/// Vittime tolte insieme: un solo avviso agli altri core per tutte.
const BATCH: usize = 8;
/// Frame di RAM compressa con posto libero tenuti a portata di mano.
const PARTIAL: usize = 32;
/// Pagine portate su in anticipo, al massimo.
const AHEAD_MAX: u8 = 8;
const NIL: u32 = u32::MAX;

/// Livelli fuori dalla RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    Vram = 0,
    Ssd = 1,
}

const BACKS: [Back; 2] = [Back::Vram, Back::Ssd];

/// Ciò che il motore chiede alla macchina.
pub trait Hw {
    /// Memoria del frame `f`, valida finché il motore non lo cede.
    fn frame(&mut self, f: u32) -> *mut PageBuf;
    /// Rende la pagina `vp` presente sul frame `f`.
    fn map(&mut self, vp: u32, f: u32);
    /// Toglie la pagina. Dopo `flush` nessun core la può più toccare. Vero se era stata usata.
    fn unmap(&mut self, vp: u32) -> bool;
    /// Aspetta che ogni core abbia dimenticato le pagine tolte.
    fn flush(&mut self);
    /// Legge e azzera il bit "usata" della pagina.
    fn accessed(&mut self, vp: u32) -> bool;
    fn read(&mut self, b: Back, slot: u32, buf: &mut PageBuf) -> bool;
    fn write(&mut self, b: Back, slot: u32, buf: &PageBuf) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Oltre lo spazio garantito, o tabella delle regioni piena.
    NoSpace,
    /// Pagina fuori da ogni regione.
    BadPage,
    /// Contenuto perduto: disco guasto o dati alterati fuori dalla RAM.
    Lost,
    /// Pagine ferme per una scheda: troppe insieme, o ancora in uso.
    Busy,
}

/// Dove sta una pagina: 3 bit di tipo, 29 di indice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loc {
    Zero,
    Ram(u32),
    /// frame * 16 + primo pezzo
    Zram(u32),
    Slot(Back, u32),
    Lost,
}

#[derive(Clone, Copy)]
pub struct PageMeta {
    loc: u32,
    region: u8,
    heat: u8,
    /// Portata su in anticipo e non ancora usata.
    ahead: bool,
    /// Quante volte è ferma.
    pins: u8,
}

impl PageMeta {
    pub const EMPTY: PageMeta = PageMeta { loc: 0, region: u8::MAX, heat: 0, ahead: false, pins: 0 };

    fn loc(&self) -> Loc {
        let i = self.loc & (1 << 29) - 1;
        match self.loc >> 29 {
            0 => Loc::Zero,
            1 => Loc::Ram(i),
            2 => Loc::Zram(i),
            3 => Loc::Slot(Back::Vram, i),
            4 => Loc::Slot(Back::Ssd, i),
            _ => Loc::Lost,
        }
    }
    fn set(&mut self, l: Loc) {
        let (k, i) = match l {
            Loc::Zero => (0, 0),
            Loc::Ram(i) => (1, i),
            Loc::Zram(i) => (2, i),
            Loc::Slot(Back::Vram, i) => (3, i),
            Loc::Slot(Back::Ssd, i) => (4, i),
            Loc::Lost => (5, 0),
        };
        self.loc = k << 29 | i;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Free,
    Page,
    Host,
    /// Fuori servizio: oltre il limite di RAM.
    Off,
}

#[derive(Clone, Copy)]
pub struct FrameMeta {
    /// Pagina ospitata, o prossimo frame libero.
    link: u32,
    /// Pezzi occupati (RAM compressa).
    map: u16,
    used: Use,
}

impl FrameMeta {
    pub const EMPTY: FrameMeta = FrameMeta { link: NIL, map: 0, used: Use::Off };
}

#[derive(Clone, Copy)]
pub struct SlotMeta {
    tag: [u8; 16],
    ctr: u64,
    next: u32,
}

impl SlotMeta {
    pub const EMPTY: SlotMeta = SlotMeta { tag: [0; 16], ctr: 0, next: NIL };
}

struct Slots {
    meta: &'static mut [SlotMeta],
    free: u32,
    /// Fermo (`evacuate`): i posti liberi restano in lista ma non si danno.
    off: bool,
    nfree: usize,
    /// Posti guasti, usciti dal giro: non contano più nello spazio garantito.
    bad: usize,
    /// Costo misurato di una pagina (µs): si riempie prima il livello più svelto.
    cost: u32,
}

/// Quanto è usata una parte di regione rispetto alla media della regione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Class {
    #[default]
    Unknown,
    Cold,
    Normal,
    Hot,
}

/// Ciò che si è imparato di una regione di un programma: si salva su disco.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// Programma ed etichetta della regione (`key`).
    pub key: u64,
    pub runs: u32,
    /// Uso di ogni parte: 64 = media della regione, 0 = mai usata.
    pub parts: [u8; PARTS],
    /// Quota (0..=255) di pagine lette una dopo l'altra: decide quante portarne su in anticipo.
    pub seq: u8,
    /// Uso di ogni parte da parte delle schede, sulla stessa scala; tutto a zero = nessun uso.
    pub gpu: [u8; PARTS],
}

/// Uso di ogni parte rispetto alla media della regione (64), mediato con ciò che si sapeva già.
fn share(r: &Region, seen: &[u32; PARTS], old: &mut [u8; PARTS], first: bool) -> bool {
    let total: u64 = seen.iter().map(|&s| s as u64).sum();
    if total == 0 {
        return false;
    }
    for (k, (old, &s)) in old.iter_mut().zip(seen).enumerate() {
        // Regioni più corte di `PARTS` pagine: le parti vuote restano nella media.
        let pages = (0..r.len).filter(|&v| r.part(r.base + v) == k).count() as u64;
        let new = if pages == 0 { 64 } else { (s as u64 * r.len as u64 * 64 / (total * pages)).min(255) };
        *old = if first { new as u8 } else { ((*old as u64 + new) / 2) as u8 };
    }
    true
}

impl Profile {
    fn class(&self, part: usize) -> Class {
        match (self.runs, self.parts[part]) {
            (0, _) => Class::Unknown,
            (_, 0..=16) => Class::Cold,
            (_, 17..=95) => Class::Normal,
            _ => Class::Hot,
        }
    }
}

/// Chiave di profilo: programma ed etichetta della regione (FNV-1a).
pub fn key(program: &str, tag: &str) -> u64 {
    program.bytes().chain([0]).chain(tag.bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

#[derive(Clone, Copy)]
struct Region {
    live: bool,
    base: u32,
    len: u32,
    prof: Profile,
    /// Usi visti in questa esecuzione, per parte.
    seen: [u32; PARTS],
    /// Lo stesso, per le schede.
    gpu: [u32; PARTS],
    faults: u32,
    seq_faults: u32,
    last: u32,
    ahead: u8,
}

impl Region {
    const EMPTY: Region = Region {
        live: false,
        base: 0,
        len: 0,
        prof: Profile { key: 0, runs: 0, parts: [0; PARTS], seq: 0, gpu: [0; PARTS] },
        seen: [0; PARTS],
        gpu: [0; PARTS],
        faults: 0,
        seq_faults: 0,
        last: NIL,
        ahead: 0,
    };
    fn part(&self, vp: u32) -> usize {
        ((vp - self.base) as u64 * PARTS as u64 / self.len as u64) as usize
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Pagine chieste e assenti.
    pub faults: u64,
    /// Di queste, rilette da RAM compressa, VRAM, SSD.
    pub from_zram: u64,
    pub from_vram: u64,
    pub from_ssd: u64,
    /// Pagine mandate in ogni livello.
    pub to_zram: u64,
    pub to_vram: u64,
    pub to_ssd: u64,
    /// Pagine trovate a zero: nessuna memoria occupata.
    pub zeroed: u64,
    /// Portate su in anticipo, e quante di queste sono servite.
    pub ahead: u64,
    pub ahead_used: u64,
    pub lost: u64,
    /// Pagine e byte compressi ora.
    pub zram_pages: u32,
    pub zram_bytes: u64,
}

/// Memorie di lavoro del motore: fuori dallo stack, che nel kernel è piccolo.
pub struct Work {
    page: PageBuf,
    /// Pagina in arrivo, tenuta da parte mentre si fa posto.
    keep: PageBuf,
    packed: [u8; MAX_CHUNKS * CHUNK],
    table: lz::Table,
}

impl Work {
    pub const NEW: Work = Work { page: [0; PAGE], keep: [0; PAGE], packed: [0; MAX_CHUNKS * CHUNK], table: [0; 1 << lz::HBITS] };
}

pub struct Engine {
    pages: &'static mut [PageMeta],
    frames: &'static mut [FrameMeta],
    w: &'static mut Work,
    slots: [Slots; 2],
    regions: [Region; MAX_REGIONS],
    profiles: [Profile; MAX_PROFILES],
    partial: [u32; PARTIAL],
    free: u32,
    nfree: usize,
    /// Frame in servizio e frame di RAM compressa.
    active: usize,
    /// Di quelli, i prestati (`lend`).
    lent: usize,
    hosts: usize,
    hand: usize,
    sample: usize,
    wb: usize,
    committed: usize,
    /// Pagine ferme.
    pinned: usize,
    ctr: u64,
    cipher: ChaCha20Poly1305,
    stats: Stats,
    learned: bool,
}

impl Engine {
    /// Motore con le tabelle date: una voce per pagina virtuale e una per frame di RAM.
    pub fn new(pages: &'static mut [PageMeta], frames: &'static mut [FrameMeta], w: &'static mut Work, key: &[u8; 32]) -> Engine {
        assert!(pages.len() < 1 << 29 && frames.len() < 1 << 25);
        pages.fill(PageMeta::EMPTY);
        frames.fill(FrameMeta::EMPTY);
        let none = || Slots { meta: &mut [], free: NIL, off: false, nfree: 0, bad: 0, cost: u32::MAX };
        let mut e = Engine {
            pages,
            frames,
            w,
            slots: [none(), none()],
            regions: [Region::EMPTY; MAX_REGIONS],
            profiles: [Profile::default(); MAX_PROFILES],
            partial: [NIL; PARTIAL],
            free: NIL,
            nfree: 0,
            active: 0,
            lent: 0,
            hosts: 0,
            hand: 0,
            sample: 0,
            wb: 0,
            committed: 0,
            pinned: 0,
            ctr: 0,
            cipher: ChaCha20Poly1305::new(Key::from_slice(key)),
            stats: Stats::default(),
            learned: false,
        };
        let all = e.frames.len();
        e.set_limit(all);
        e
    }

    /// Usa solo i primi `n` frame. Solo a motore vuoto (per provarlo con poca RAM).
    pub fn set_limit(&mut self, n: usize) -> bool {
        if self.committed + self.lent != 0 {
            return false;
        }
        let n = n.min(self.frames.len());
        (self.free, self.nfree, self.active) = (NIL, 0, n);
        for (i, f) in self.frames.iter_mut().enumerate().rev() {
            *f = FrameMeta { link: self.free, map: 0, used: if i < n { Use::Free } else { Use::Off } };
            if i < n {
                self.free = i as u32;
                self.nfree += 1;
            }
        }
        true
    }

    /// Aggiunge un livello fuori dalla RAM. `cost`: µs misurati per una pagina.
    pub fn attach(&mut self, b: Back, meta: &'static mut [SlotMeta], cost: u32) -> bool {
        let s = &mut self.slots[b as usize];
        if !s.meta.is_empty() || meta.len() >= 1 << 29 {
            return false;
        }
        let n = meta.len();
        for (i, m) in meta.iter_mut().enumerate() {
            *m = SlotMeta { next: if i + 1 < n { i as u32 + 1 } else { NIL }, ..SlotMeta::EMPTY };
        }
        *s = Slots { meta, free: if n > 0 { 0 } else { NIL }, off: false, nfree: n, bad: 0, cost };
        true
    }

    /// Pagine garantite: RAM in servizio, VRAM e SSD.
    pub fn capacity(&self) -> usize {
        self.ours() + self.slots.iter().map(|s| s.meta.len() - s.bad).sum::<usize>()
    }
    pub fn committed(&self) -> usize {
        self.committed
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// Frame in servizio, liberi, e usati per la RAM compressa.
    pub fn ram(&self) -> (usize, usize, usize) {
        (self.ours(), self.nfree, self.hosts)
    }
    fn ours(&self) -> usize {
        self.active - self.lent
    }

    /// Frame che si possono ancora prestare: `keep` restano sempre per le regioni, oltre a quelle promesse.
    pub fn spare(&self, keep: usize) -> usize {
        self.capacity().saturating_sub(self.committed + keep).min(self.nfree)
    }

    pub fn lent(&self) -> usize {
        self.lent
    }

    /// Presta un frame a chi non passa dalle regioni (i programmi Linux e Windows): il contenuto è quello
    /// che c'era, e il motore non lo tocca finché non torna con `unlend`.
    pub fn lend(&mut self, keep: usize) -> Option<u32> {
        let f = (self.spare(keep) > 0).then(|| self.take_frame())??;
        self.frames[f as usize].used = Use::Off;
        self.lent += 1;
        Some(f)
    }
    pub fn unlend(&mut self, f: u32) {
        self.lent -= 1;
        self.give(f);
    }
    pub fn slots(&self, b: Back) -> (usize, usize) {
        let s = &self.slots[b as usize];
        (s.meta.len(), s.nfree)
    }

    /// Pagine di una regione in [RAM, RAM compressa, VRAM, SSD, a zero].
    pub fn residency(&self, base: u32) -> [usize; 5] {
        let mut o = [0; 5];
        if let Some(r) = self.regions.iter().find(|r| r.live && r.base == base) {
            for p in &self.pages[r.base as usize..(r.base + r.len) as usize] {
                match p.loc() {
                    Loc::Ram(_) => o[0] += 1,
                    Loc::Zram(_) => o[1] += 1,
                    Loc::Slot(b, _) => o[2 + b as usize] += 1,
                    Loc::Zero => o[4] += 1,
                    Loc::Lost => {}
                }
            }
        }
        o
    }

    // ---- regioni ----

    /// Nuova regione di `n` pagine a zero per la chiave `key`. Torna la prima pagina. Tra due
    /// regioni resta sempre una pagina vuota: chi esce dai bordi si ferma.
    pub fn alloc(&mut self, key: u64, n: usize) -> Result<u32, Error> {
        if n == 0 || self.committed + n > self.capacity() {
            return Err(Error::NoSpace);
        }
        let i = self.regions.iter().position(|r| !r.live).ok_or(Error::NoSpace)?;
        // Primo buco abbastanza grande: si salta oltre ogni regione che si sovrappone.
        let mut at = 0usize;
        while let Some(end) = self.regions.iter().filter(|r| r.live).filter(|r| at < (r.base + r.len) as usize + 1 && (r.base as usize) < at + n + 1).map(|r| (r.base + r.len) as usize + 1).max() {
            at = end;
        }
        if at + n > self.pages.len() {
            return Err(Error::NoSpace);
        }
        let prof = self.profile(key).unwrap_or(Profile { key, ..Profile::default() });
        self.pages[at..at + n].fill(PageMeta { region: i as u8, ..PageMeta::EMPTY });
        let ahead = if prof.seq >= 128 { AHEAD_MAX } else { 0 };
        self.regions[i] = Region { live: true, base: at as u32, len: n as u32, prof, ahead, ..Region::EMPTY };
        self.committed += n;
        Ok(at as u32)
    }

    /// Libera la regione che comincia a `base` e aggiorna ciò che si è imparato.
    pub fn free<H: Hw>(&mut self, h: &mut H, base: u32) -> Result<(), Error> {
        let i = self.regions.iter().position(|r| r.live && r.base == base).ok_or(Error::BadPage)?;
        let r = self.regions[i];
        if self.pages[r.base as usize..(r.base + r.len) as usize].iter().any(|p| p.pins > 0) {
            return Err(Error::Busy);
        }
        for vp in r.base..r.base + r.len {
            if matches!(self.pages[vp as usize].loc(), Loc::Ram(_)) && h.unmap(vp) {
                self.used(vp);
            }
        }
        h.flush();
        for vp in r.base..r.base + r.len {
            match self.pages[vp as usize].loc() {
                Loc::Ram(f) => self.give(f),
                Loc::Zram(z) => {
                    let n = self.zram_len(h, z);
                    self.zram_drop(z, n);
                }
                Loc::Slot(b, s) => self.slot_give(b, s),
                Loc::Zero | Loc::Lost => {}
            }
            self.pages[vp as usize] = PageMeta::EMPTY;
        }
        self.learn(i);
        self.regions[i].live = false;
        self.committed -= r.len as usize;
        Ok(())
    }

    fn learn(&mut self, i: usize) {
        let (r, mut p) = (&self.regions[i], self.regions[i].prof);
        let first = p.runs == 0;
        let new = p.gpu == [0; PARTS];
        let gpu = share(r, &r.gpu, &mut p.gpu, new);
        // Senza pressione né schede nessuna misura: il profilo resta com'è.
        if !share(r, &r.seen, &mut p.parts, first) {
            if !gpu {
                return;
            }
            if first {
                p.parts = [64; PARTS];
            }
        }
        if r.faults >= 16 {
            let new = r.seq_faults as u64 * 255 / r.faults as u64;
            p.seq = if p.runs == 0 { new as u8 } else { ((p.seq as u64 + new) / 2) as u8 };
        }
        p.runs = p.runs.saturating_add(1);
        self.set_profile(p);
        self.learned = true;
    }

    // ---- profili ----

    pub fn profile(&self, key: u64) -> Option<Profile> {
        self.profiles.iter().copied().find(|p| p.runs > 0 && p.key == key)
    }

    /// Mette un profilo (letto da disco o appena imparato); a tabella piena lascia il posto quello
    /// con meno esecuzioni.
    pub fn set_profile(&mut self, p: Profile) {
        let at = self.profiles.iter().position(|q| q.runs > 0 && q.key == p.key);
        let at = at.unwrap_or_else(|| (0..MAX_PROFILES).min_by_key(|&i| self.profiles[i].runs).unwrap_or(0));
        self.profiles[at] = p;
    }

    /// Vero una volta sola dopo che si è imparato qualcosa: è il momento di salvare.
    pub fn take_learned(&mut self) -> bool {
        core::mem::take(&mut self.learned)
    }

    /// Scrive i profili in `out`: "HUP2", quanti, voci da 32 byte, FNV-1a. Torna i byte.
    pub fn export(&self, out: &mut [u8; EXPORT_MAX]) -> usize {
        out[..4].copy_from_slice(b"HUP2");
        let mut n = 8;
        for p in self.profiles.iter().filter(|p| p.runs > 0) {
            out[n..n + 8].copy_from_slice(&p.key.to_le_bytes());
            out[n + 8..n + 12].copy_from_slice(&p.runs.to_le_bytes());
            out[n + 12..n + 20].copy_from_slice(&p.parts);
            out[n + 20..n + 24].copy_from_slice(&[p.seq, 0, 0, 0]);
            out[n + 24..n + 32].copy_from_slice(&p.gpu);
            n += ENTRY;
        }
        out[4..8].copy_from_slice(&(((n - 8) / ENTRY) as u32).to_le_bytes());
        let s = fnv(&out[..n]);
        out[n..n + 4].copy_from_slice(&s.to_le_bytes());
        n + 4
    }

    /// Rilegge i profili salvati, anche senza la parte delle schede ("HUP1", 24 byte). Dati alterati:
    /// non cambia nulla.
    pub fn import(&mut self, b: &[u8]) -> Option<usize> {
        let (body, sum) = b.split_at_checked(b.len().checked_sub(4)?)?;
        let n = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?) as usize;
        let size = match &body[..4] {
            b"HUP1" => 24,
            b"HUP2" => ENTRY,
            _ => return None,
        };
        if fnv(body).to_le_bytes() != sum || n > MAX_PROFILES || body.len() != 8 + n * size {
            return None;
        }
        for e in body[8..].chunks_exact(size) {
            self.set_profile(Profile {
                key: u64::from_le_bytes(e[..8].try_into().ok()?),
                runs: u32::from_le_bytes(e[8..12].try_into().ok()?).max(1),
                parts: e[12..20].try_into().ok()?,
                seq: e[20],
                gpu: e.get(24..32).map_or([0; PARTS], |g| g.try_into().unwrap_or_default()),
            });
        }
        Some(n)
    }

    // ---- pagine per le schede ----

    /// Porta in RAM le `n` pagine da `at` e le ferma lì: tutte o nessuna. `Busy` se ne sono già ferme
    /// troppe, `NoSpace` se da sole passano il limite.
    pub fn pin<H: Hw>(&mut self, h: &mut H, at: u32, n: u32) -> Result<(), Error> {
        let room = self.ours() / 4;
        if n as usize > room {
            return Err(Error::NoSpace);
        }
        for vp in at..at.checked_add(n).ok_or(Error::BadPage)? {
            let e = match self.pages.get(vp as usize) {
                Some(p) if p.pins == 0 && self.pinned == room || p.pins == u8::MAX => Error::Busy,
                _ => match self.fault(h, vp) {
                    Ok(_) => {
                        let p = &mut self.pages[vp as usize];
                        self.pinned += (p.pins == 0) as usize;
                        p.pins += 1;
                        continue;
                    }
                    Err(e) => e,
                },
            };
            self.unpin(at, vp - at, false);
            return Err(e);
        }
        Ok(())
    }

    /// La scheda ha finito con le `n` pagine da `at`. `cold`: ne tiene una copia sua, quindi qui possono
    /// uscire per prime.
    pub fn unpin(&mut self, at: u32, n: u32, cold: bool) {
        for p in &mut self.pages[at as usize..(at + n) as usize] {
            debug_assert!(p.pins > 0);
            p.pins -= 1;
            self.pinned -= (p.pins == 0) as usize;
            if cold {
                p.heat = 0;
            }
        }
    }

    pub fn pinned(&self) -> usize {
        self.pinned
    }

    /// Un lavoro di una scheda ha usato `n` pagine da `at`, dalla RAM o da una copia sua: si impara quali
    /// parti le servono.
    pub fn gpu_used(&mut self, at: u32, n: u32) {
        for vp in at..at + n {
            let Some(r) = self.pages.get(vp as usize).and_then(|p| self.regions.get_mut(p.region as usize)) else { return };
            let k = r.part(vp);
            r.gpu[k] = r.gpu[k].saturating_add(1);
        }
    }

    /// Quanto le schede hanno usato, nelle esecuzioni di prima, la parte in cui sta `vp`: 64 = media
    /// della regione. `None` se non l'hanno mai usata.
    pub fn gpu_learned(&self, vp: u32) -> Option<u8> {
        let r = self.regions.get(self.pages.get(vp as usize)?.region as usize)?;
        (r.prof.gpu != [0; PARTS]).then(|| r.prof.gpu[r.part(vp)])
    }

    // ---- errore di pagina ----

    /// Rende presente la pagina `vp`. Torna il suo frame (anche se lo era già: un altro core può
    /// essere arrivato prima).
    pub fn fault<H: Hw>(&mut self, h: &mut H, vp: u32) -> Result<u32, Error> {
        let m = *self.pages.get(vp as usize).ok_or(Error::BadPage)?;
        let ri = m.region as usize;
        if ri >= MAX_REGIONS || !self.regions[ri].live {
            return Err(Error::BadPage);
        }
        match m.loc() {
            Loc::Ram(f) => return Ok(f),
            Loc::Lost => return Err(Error::Lost),
            _ => {}
        }
        self.stats.faults += 1;
        let r = &mut self.regions[ri];
        let seq = r.last != NIL && vp == r.last + 1;
        r.faults += 1;
        r.seq_faults += seq as u32;
        r.last = vp;
        r.ahead = if seq { (r.ahead * 2).clamp(1, AHEAD_MAX) } else { r.ahead / 2 };
        let ahead = r.ahead;
        self.used(vp);
        let f = self.bring(h, vp, false)?;
        // Lettura in fila: le prossime pagine salgono prima che servano, ma solo se c'è posto.
        for k in 1..=ahead as u32 {
            let Some(p) = self.pages.get((vp + k) as usize) else { break };
            if p.region as usize != ri || self.nfree <= self.ours() / 32 + 1 {
                break;
            }
            if matches!(p.loc(), Loc::Zram(_) | Loc::Slot(..)) {
                if self.bring(h, vp + k, true).is_err() {
                    break;
                }
                self.stats.ahead += 1;
                self.regions[ri].last = vp + k;
            }
        }
        Ok(f)
    }

    /// Porta in RAM una pagina che non c'è.
    fn bring<H: Hw>(&mut self, h: &mut H, vp: u32, ahead: bool) -> Result<u32, Error> {
        let loc = self.pages[vp as usize].loc();
        // Prima il contenuto nella memoria di lavoro, così il suo posto si libera: è ciò che
        // garantisce che ci sia sempre dove mandare una vittima.
        let full = match loc {
            Loc::Zram(z) => {
                let n = self.zram_len(h, z);
                let at = (z as usize % CHUNKS) * CHUNK;
                // SAFETY: frame di RAM compressa di questo motore; `at + n` sta nel frame.
                let src = unsafe { &(&*h.frame(z / CHUNKS as u32))[at + HEAD..at + n] };
                let ok = lz::decompress(src, &mut self.w.page).is_some();
                self.zram_drop(z, n);
                if !ok {
                    return self.lose(vp);
                }
                self.stats.from_zram += !ahead as u64;
                true
            }
            Loc::Slot(b, s) => {
                let ok = h.read(b, s, &mut self.w.page) && self.open(b, s, vp);
                self.slot_give(b, s);
                if !ok {
                    return self.lose(vp);
                }
                if !ahead {
                    *(if b == Back::Vram { &mut self.stats.from_vram } else { &mut self.stats.from_ssd }) += 1;
                }
                true
            }
            _ => false,
        };
        self.pages[vp as usize].set(Loc::Zero);
        // Fare posto usa `w.page` per cifrare le vittime: la pagina in arrivo va in `w.keep`.
        let f = match self.take_frame() {
            Some(f) => f,
            None => {
                self.w.keep = self.w.page;
                self.evict(h);
                self.w.page = self.w.keep;
                match self.take_frame() {
                    Some(f) => f,
                    None if full => return self.lose(vp),
                    None => return Err(Error::NoSpace),
                }
            }
        };
        // SAFETY: frame appena preso, nessun altro lo usa.
        let dst = unsafe { &mut *h.frame(f) };
        if full {
            dst.copy_from_slice(&self.w.page);
        } else {
            dst.fill(0);
        }
        self.frames[f as usize] = FrameMeta { link: vp, map: 0, used: Use::Page };
        let r = &self.regions[self.pages[vp as usize].region as usize];
        let heat = match r.prof.class(r.part(vp)) {
            Class::Cold => 0,
            Class::Hot => 4,
            _ => 1,
        };
        let p = &mut self.pages[vp as usize];
        p.set(Loc::Ram(f));
        (p.heat, p.ahead) = (if ahead { 0 } else { heat }, ahead);
        h.map(vp, f);
        Ok(f)
    }

    fn lose(&mut self, vp: u32) -> Result<u32, Error> {
        self.pages[vp as usize].set(Loc::Lost);
        self.stats.lost += 1;
        Err(Error::Lost)
    }

    /// Una pagina è stata usata: conta per la sua parte di regione.
    fn used(&mut self, vp: u32) {
        let p = &mut self.pages[vp as usize];
        if core::mem::take(&mut p.ahead) {
            self.stats.ahead_used += 1;
        }
        let r = &mut self.regions[p.region as usize];
        let k = r.part(vp);
        r.seen[k] = r.seen[k].saturating_add(1);
    }

    // ---- frame ----

    fn take_frame(&mut self) -> Option<u32> {
        let f = self.free;
        if f == NIL {
            return None;
        }
        self.free = self.frames[f as usize].link;
        self.nfree -= 1;
        Some(f)
    }

    fn give(&mut self, f: u32) {
        self.frames[f as usize] = FrameMeta { link: self.free, map: 0, used: Use::Free };
        self.free = f;
        self.nfree += 1;
    }

    /// Il frame ospita una pagina che può uscire, e non è già tra le vittime.
    fn movable(&self, f: usize, skip: &[u32]) -> bool {
        let m = &self.frames[f];
        m.used == Use::Page && self.pages[m.link as usize].pins == 0 && !skip.contains(&m.link)
    }

    /// Prossima vittima (algoritmo dell'orologio): chi è stato usato dall'ultimo giro si salva e
    /// si scalda, chi è caldo perde un grado, il primo freddo esce.
    fn victim<H: Hw>(&mut self, h: &mut H, skip: &[u32]) -> Option<u32> {
        // Entro 8 giri il calore (≤ 7) finisce anche se tutto è in uso.
        for _ in 0..self.active * 9 {
            let f = self.hand;
            self.hand = (self.hand + 1) % self.active;
            if !self.movable(f, skip) {
                continue;
            }
            let vp = self.frames[f].link;
            if h.accessed(vp) {
                self.used(vp);
                let r = &self.regions[self.pages[vp as usize].region as usize];
                let up = match r.prof.class(r.part(vp)) {
                    Class::Cold => 0,
                    Class::Hot => 2,
                    _ => 1,
                };
                let p = &mut self.pages[vp as usize];
                p.heat = (p.heat + up).min(7);
                if up > 0 {
                    continue;
                }
            }
            let p = &mut self.pages[vp as usize];
            if p.heat == 0 {
                return Some(vp);
            }
            p.heat -= 1;
        }
        // Tutto usato di continuo: una qualunque.
        (0..self.active).map(|k| (self.hand + k) % self.active).find(|&f| self.movable(f, skip)).map(|f| self.frames[f].link)
    }

    /// Libera almeno un frame, se possibile, mandando giù pagine a gruppi.
    fn evict<H: Hw>(&mut self, h: &mut H) {
        // Ogni gruppo libera almeno un frame, salvo quando tutte le vittime diventano frame di
        // RAM compressa: succede poche volte di fila, poi quei frame hanno posto.
        for _ in 0..8 {
            let mut v = [NIL; BATCH];
            let mut n = 0;
            while n < BATCH.min(self.active / 8).max(1) {
                let Some(vp) = self.victim(h, &v[..n]) else { break };
                v[n] = vp;
                n += 1;
            }
            if n == 0 {
                return;
            }
            for &vp in &v[..n] {
                if h.unmap(vp) {
                    self.used(vp);
                }
            }
            h.flush(); // da qui il contenuto non cambia più
            for &vp in &v[..n] {
                self.push_down(h, vp);
            }
            if self.nfree > 0 {
                return;
            }
        }
    }

    /// Manda giù una pagina già tolta dalle tabelle. Se nessun livello la prende, torna presente.
    fn push_down<H: Hw>(&mut self, h: &mut H, vp: u32) {
        let Loc::Ram(f) = self.pages[vp as usize].loc() else { return };
        self.pages[vp as usize].ahead = false;
        // SAFETY: frame di questa pagina, che nessun core può più toccare.
        let data = unsafe { &*h.frame(f) };
        if data.iter().all(|&b| b == 0) {
            self.pages[vp as usize].set(Loc::Zero);
            self.stats.zeroed += 1;
            self.give(f);
            return;
        }
        let packed = lz::compress(data, &mut self.w.packed[HEAD..], &mut self.w.table).map(|n| n + HEAD);
        if let Some(n) = packed {
            self.w.packed[..4].copy_from_slice(&vp.to_le_bytes());
            self.w.packed[4..6].copy_from_slice(&(n as u16).to_le_bytes());
            if let Some(z) = self.zram_place(n) {
                self.zram_store(h, vp, z, n);
                self.give(f);
                return;
            }
            if self.hosts < self.ours() / 2 {
                self.host(h, vp, f, n);
                return;
            }
        }
        if self.to_slot(h, vp, f) {
            self.give(f);
        } else if let Some(n) = packed {
            self.host(h, vp, f, n); // dischi pieni o guasti: meglio stretti che persi
        } else {
            h.map(vp, f);
        }
    }

    // ---- RAM compressa ----

    /// Trasforma il frame `f` della pagina `vp` (già compressa in `w.packed`) in RAM compressa.
    fn host<H: Hw>(&mut self, h: &mut H, vp: u32, f: u32, n: usize) {
        self.frames[f as usize] = FrameMeta { link: NIL, map: 0, used: Use::Host };
        self.hosts += 1;
        self.zram_store(h, vp, f * CHUNKS as u32, n);
        self.remember(f);
    }

    fn remember(&mut self, f: u32) {
        if self.partial.contains(&f) {
            return;
        }
        // Il posto di chi ha meno spazio.
        let room = |e: &Self, f: u32| if f == NIL { 0 } else { 1 + CHUNKS - e.frames[f as usize].map.count_ones() as usize };
        if let Some(i) = (0..PARTIAL).min_by_key(|&i| room(self, self.partial[i])) {
            if room(self, self.partial[i]) < room(self, f) {
                self.partial[i] = f;
            }
        }
    }

    /// Cerca `n` byte liberi tra i frame di RAM compressa con posto.
    fn zram_place(&self, n: usize) -> Option<u32> {
        let k = n.div_ceil(CHUNK);
        let want = (1u32 << k) - 1;
        self.partial.iter().filter(|&&f| f != NIL).find_map(|&f| {
            let map = self.frames[f as usize].map as u32;
            (0..=CHUNKS - k).find(|&c| map & want << c == 0).map(|c| f * CHUNKS as u32 + c as u32)
        })
    }

    fn zram_store<H: Hw>(&mut self, h: &mut H, vp: u32, z: u32, n: usize) {
        let (f, c) = (z / CHUNKS as u32, z as usize % CHUNKS);
        // SAFETY: frame di RAM compressa, pezzi appena trovati liberi.
        unsafe { (&mut *h.frame(f))[c * CHUNK..c * CHUNK + n].copy_from_slice(&self.w.packed[..n]) };
        self.frames[f as usize].map |= (((1u32 << n.div_ceil(CHUNK)) - 1) << c) as u16;
        self.pages[vp as usize].set(Loc::Zram(z));
        self.stats.to_zram += 1;
        self.stats.zram_pages += 1;
        self.stats.zram_bytes += n as u64;
    }

    /// Byte della pagina compressa a `z`, intestazione compresa, limitati al suo frame.
    fn zram_len<H: Hw>(&self, h: &mut H, z: u32) -> usize {
        let at = (z as usize % CHUNKS) * CHUNK;
        // SAFETY: frame di RAM compressa di questo motore.
        let b = unsafe { &*h.frame(z / CHUNKS as u32) };
        (u16::from_le_bytes([b[at + 4], b[at + 5]]) as usize).clamp(HEAD, PAGE - at)
    }

    fn zram_drop(&mut self, z: u32, n: usize) {
        let (f, c) = (z / CHUNKS as u32, z as usize % CHUNKS);
        self.frames[f as usize].map &= !((((1u32 << n.div_ceil(CHUNK)) - 1) << c) as u16);
        self.stats.zram_pages -= 1;
        self.stats.zram_bytes -= n as u64;
        if self.frames[f as usize].map == 0 {
            for p in self.partial.iter_mut().filter(|p| **p == f) {
                *p = NIL;
            }
            self.hosts -= 1;
            self.give(f);
        } else {
            self.remember(f);
        }
    }

    // ---- VRAM e SSD ----

    /// Cifra la pagina del frame `f` e la scrive nel livello più svelto con posto.
    fn to_slot<H: Hw>(&mut self, h: &mut H, vp: u32, f: u32) -> bool {
        let [a, b] = [self.slots[0].cost, self.slots[1].cost];
        let order = if a <= b { BACKS } else { [Back::Ssd, Back::Vram] };
        for b in order {
            // Un posto che non si lascia scrivere è guasto: esce dal giro per sempre.
            while !self.slots[b as usize].off && self.slots[b as usize].free != NIL {
                let s = self.slots[b as usize].free;
                // SAFETY: frame di questa pagina, fermo.
                self.w.page.copy_from_slice(unsafe { &*h.frame(f) });
                self.ctr += 1;
                let ctr = self.ctr;
                let Ok(tag) = self.cipher.encrypt_in_place_detached(&nonce(b, ctr), &aad(s, vp), &mut self.w.page) else { return false };
                let sl = &mut self.slots[b as usize];
                (sl.free, sl.nfree) = (sl.meta[s as usize].next, sl.nfree - 1);
                sl.meta[s as usize] = SlotMeta { tag: tag.into(), ctr, next: NIL };
                if h.write(b, s, &self.w.page) {
                    self.pages[vp as usize].set(Loc::Slot(b, s));
                    *(if b == Back::Vram { &mut self.stats.to_vram } else { &mut self.stats.to_ssd }) += 1;
                    return true;
                }
                self.slots[b as usize].bad += 1;
            }
        }
        false
    }

    /// Verifica e decifra la pagina letta in `w.page`.
    fn open(&mut self, b: Back, s: u32, vp: u32) -> bool {
        let m = self.slots[b as usize].meta[s as usize];
        self.cipher.decrypt_in_place_detached(&nonce(b, m.ctr), &aad(s, vp), &mut self.w.page, Tag::from_slice(&m.tag)).is_ok()
    }

    fn slot_give(&mut self, b: Back, s: u32) {
        let sl = &mut self.slots[b as usize];
        sl.meta[s as usize] = SlotMeta { next: sl.free, ..SlotMeta::EMPTY };
        (sl.free, sl.nfree) = (s, sl.nfree + 1);
    }

    /// Svuota un livello e smette di usarlo: la VRAM perde il contenuto durante la sospensione.
    /// Falso se altrove non c'è posto. In ogni caso poi serve `resume`.
    pub fn evacuate<H: Hw>(&mut self, h: &mut H, b: Back) -> bool {
        let sl = &self.slots[b as usize];
        if self.committed + sl.meta.len() - sl.bad > self.capacity() {
            return false;
        }
        self.slots[b as usize].off = true;
        for vp in 0..self.pages.len() as u32 {
            if matches!(self.pages[vp as usize].loc(), Loc::Slot(x, _) if x == b) && self.bring(h, vp, false).is_err() {
                return false;
            }
        }
        true
    }

    /// Rimette in uso un livello svuotato con `evacuate`.
    pub fn resume(&mut self, b: Back) {
        self.slots[b as usize].off = false;
    }

    /// Una pagina perduta torna a zero (chi l'aveva va chiuso): il kernel la può rileggere.
    pub fn forget(&mut self, vp: u32) {
        if let Some(p) = self.pages.get_mut(vp as usize).filter(|p| p.loc() == Loc::Lost) {
            p.set(Loc::Zero);
        }
    }

    // ---- lavoro a tempo perso ----

    /// Un po' di lavoro quando il sistema riposa: misura l'uso di `budget` frame, tiene una scorta
    /// di RAM libera (1/32) e, se la RAM compressa è quasi al limite, ne sposta un frame su VRAM o
    /// SSD. Così gli errori di pagina trovano già posto.
    pub fn idle<H: Hw>(&mut self, h: &mut H, budget: usize) {
        if self.committed == 0 {
            return;
        }
        for _ in 0..budget.min(self.active) {
            let f = self.sample;
            self.sample = (self.sample + 1) % self.active;
            if self.frames[f].used == Use::Page {
                let vp = self.frames[f].link;
                if h.accessed(vp) {
                    self.used(vp);
                    let p = &mut self.pages[vp as usize];
                    p.heat = (p.heat + 1).min(7);
                }
            }
        }
        if self.nfree < self.ours() / 32 {
            self.evict(h);
        }
        if self.hosts > self.ours() * 3 / 8 && self.slots.iter().any(|s| !s.off && s.nfree >= CHUNKS) {
            self.write_back(h);
        }
    }

    /// Svuota un frame di RAM compressa verso VRAM o SSD.
    fn write_back<H: Hw>(&mut self, h: &mut H) {
        let Some(f) = (0..self.active).map(|k| (self.wb + k) % self.active).find(|&f| self.frames[f].used == Use::Host) else { return };
        self.wb = f + 1;
        let f = f as u32;
        // Un frame libero per rimettere in chiaro ogni pagina prima di cifrarla.
        let Some(tmp) = self.take_frame() else { return };
        let mut c = 0;
        while c < CHUNKS && self.frames[f as usize].used == Use::Host {
            if self.frames[f as usize].map & 1 << c == 0 {
                c += 1;
                continue;
            }
            let z = f * CHUNKS as u32 + c as u32;
            let n = self.zram_len(h, z);
            // SAFETY: frame di RAM compressa e frame libero, entrambi solo del motore.
            let (src, dst) = unsafe { (&*h.frame(f), &mut *h.frame(tmp)) };
            let at = c * CHUNK;
            let vp = u32::from_le_bytes([src[at], src[at + 1], src[at + 2], src[at + 3]]);
            if self.pages.get(vp as usize).is_none_or(|p| p.loc() != Loc::Zram(z)) || lz::decompress(&src[at + HEAD..at + n], dst).is_none() || !self.to_slot(h, vp, tmp) {
                break;
            }
            self.zram_drop(z, n);
            c += n.div_ceil(CHUNK);
        }
        self.give(tmp);
    }

    /// Controlla che i conti tornino: ogni pagina ha un posto solo e ogni posto una pagina sola.
    pub fn audit<H: Hw>(&self, h: &mut H) -> Result<(), &'static str> {
        let (mut ram, mut zp, mut slots) = (0, 0, [0; 2]);
        for (vp, p) in self.pages.iter().enumerate() {
            match p.loc() {
                Loc::Ram(f) => {
                    let m = &self.frames[f as usize];
                    if m.used != Use::Page || m.link != vp as u32 {
                        return Err("frame di un'altra pagina");
                    }
                    ram += 1;
                }
                Loc::Zram(z) => {
                    let f = z / CHUNKS as u32;
                    let at = (z as usize % CHUNKS) * CHUNK;
                    // SAFETY: frame di RAM compressa di questo motore.
                    let b = unsafe { &*h.frame(f) };
                    if self.frames[f as usize].used != Use::Host || b[at..at + 4] != (vp as u32).to_le_bytes() {
                        return Err("pagina compressa fuori posto");
                    }
                    zp += 1;
                }
                Loc::Slot(b, _) => slots[b as usize] += 1,
                Loc::Zero | Loc::Lost => {}
            }
        }
        if self.pinned != self.pages.iter().filter(|p| p.pins > 0).count() || self.pages.iter().any(|p| p.pins > 0 && !matches!(p.loc(), Loc::Ram(_))) {
            return Err("pagine ferme che non tornano");
        }
        let count = |u: Use| self.frames.iter().filter(|f| f.used == u).count();
        if ram != count(Use::Page) || self.hosts != count(Use::Host) || self.nfree != count(Use::Free) || ram + self.hosts + self.nfree != self.ours() {
            return Err("frame che non tornano");
        }
        if zp != self.stats.zram_pages as usize {
            return Err("pagine compresse che non tornano");
        }
        if self.slots.iter().zip(slots).any(|(s, n)| s.nfree + s.bad + n != s.meta.len()) {
            return Err("posti fuori dalla RAM che non tornano");
        }
        Ok(())
    }
}

const ENTRY: usize = 32;
/// Spazio per [`Engine::export`].
pub const EXPORT_MAX: usize = 8 + MAX_PROFILES * ENTRY + 4;

fn fnv(b: &[u8]) -> u32 {
    b.iter().fold(0x811C_9DC5, |h, &x| (h ^ x as u32).wrapping_mul(0x0100_0193))
}

/// Contatore mai ripetuto con la stessa chiave: una pagina riscritta ha sempre un nonce nuovo.
fn nonce(b: Back, ctr: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[..8].copy_from_slice(&ctr.to_le_bytes());
    n[8] = b as u8;
    n.into()
}

/// Lega la pagina al suo posto e al suo proprietario.
fn aad(slot: u32, vp: u32) -> [u8; 8] {
    let mut a = [0u8; 8];
    a[..4].copy_from_slice(&slot.to_le_bytes());
    a[4..].copy_from_slice(&vp.to_le_bytes());
    a
}
