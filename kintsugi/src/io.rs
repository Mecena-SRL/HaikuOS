//! Livello fisico del pool: dispositivi, classi (SSD/HDD), allocatore, space map persistente,
//! superblocchi ad anello, scrittura (compressione, cifratura, copie o stripe Reed-Solomon),
//! lettura con verifica e auto-riparazione, tabella di rilocazione, TRIM.

pub use crate::mappa::Bitmap;
use crate::mappa::Places;
use crate::blake3;
use crate::crypto::Keys;
use crate::dev::{BlockDevice, BS};
use crate::enc::{R, W};
use crate::lz;
use crate::ptr::*;
use crate::scia::Found;
use crate::rs;
use crate::Error;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec::Vec;

/// Blocchi massimi di un disco: 4 PB. Di più è un superblocco falso.
const DEV_MAX: u64 = 1 << 40;

/// Blocchi riservati a inizio e fine di ogni dispositivo (etichette e superblocchi).
pub const LABEL: u64 = 16;
/// Superblocchi nell'anello: le ultime `RING` transazioni restano montabili.
pub const RING: u64 = 8;
/// Letture fallite dopo cui un disco guasto non si interroga più.
const READ_TRIES: u8 = 3;
/// Letture fallite di fila dopo le quali un disco sostituito non si legge più: chi cede ha zone
/// rovinate, chi è morto non risponde mai.
const OLD_TRIES: u8 = 8;
/// Transazioni per cui un blocco liberato non viene riusato (riavvolgimento sicuro).
pub const QUARANTINE: u64 = 2;
pub const MAX_DEVS: usize = 16;
const MAGIC: &[u8; 8] = b"KINTSUGI";
const VERSION: u32 = 2;
const CHUNK_BITS: u64 = (BS * 8) as u64;
const IDX_FAN: usize = BS / 40;
/// Oltre questa occupazione del livello veloce i dati nuovi vanno sul lento.
pub const FAST_HIGH: u64 = 85;
/// Il mover svuota il livello veloce fino a questa occupazione.
pub const FAST_LOW: u64 = 70;

/// Classe di un dispositivo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    /// SSD, NVMe, memoria: metadati, file piccoli, dati caldi, cache di scrittura.
    Fast = 0,
    /// HDD o dischi lenti: dati freddi e grandi.
    Slow = 1,
}

/// Ridondanza e destinazione di una scrittura.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Red {
    /// Copie intere (mirror), 1-3. Ignorato se `parity > 0`.
    pub copies: u8,
    /// Colonne di parità Reed-Solomon (RAID5 = 1, RAID6 = 2, 3 = tre dischi guasti).
    pub parity: u8,
    /// Dati caldi o metadati: sempre sul livello veloce se c'è posto.
    pub hot: bool,
}

impl Red {
    pub const fn copies(n: u8) -> Red {
        Red { copies: n, parity: 0, hot: false }
    }
    /// Dischi guasti tollerati.
    pub fn tolerance(&self) -> usize {
        if self.parity > 0 { self.parity as usize } else { self.copies.max(1) as usize - 1 }
    }
}

/// Letture dopo le quali un blocco è caldo.
pub const PROMOTE_HITS: u32 = 3;
/// Blocchi caldi ricordati al massimo.
const HOT_MAX: usize = 4096;

/// Che cosa ha già visto una visita degli alberi fatta mentre il pool si usa. Due blocchi vivi non stanno mai
/// nello stesso posto, quindi basta un bit per blocco: chi si sposta porta il suo con sé, chi si libera lo perde.
#[derive(Default)]
pub struct Visit {
    seen: Places,
    /// Visti come parte del volume che cambia protezione.
    kin: Places,
    /// Liberati durante la visita: chi li aspettava in coda li salta.
    pub dropped: BTreeSet<(u64, u64)>,
}

impl Visit {
    pub fn seen(&self, d: Dva, kin: bool) -> bool {
        if kin { self.kin.get(d.dev, d.addr) } else { self.seen.get(d.dev, d.addr) }
    }
    pub fn see(&mut self, d: Dva, kin: bool) {
        self.seen.insert(d.dev, d.addr);
        if kin {
            self.kin.insert(d.dev, d.addr);
        }
    }
    pub fn forget(&mut self, d: Dva) {
        self.seen.remove(d.dev, d.addr);
        self.kin.remove(d.dev, d.addr);
    }
    fn moved(&mut self, from: Dva, to: Dva) {
        for m in [&mut self.seen, &mut self.kin] {
            if m.remove(from.dev, from.addr) {
                m.insert(to.dev, to.addr);
            }
        }
    }
}

/// Blocchi piccoli: un nodo intero o meno.
const SMALL: u64 = 4;
/// Fin dove si cerca un buco per un blocco piccolo prima di cominciare un gruppo nuovo (256 MB).
const HOLE_REACH: u64 = 65_536;

/// Disco che stava in un posto prima di quello nuovo. Si legge soltanto, e solo ciò che nessun altro
/// disco ha: ogni blocco si controlla con la sua impronta, quindi un contenuto vecchio non passa mai.
pub struct OldDev {
    pub dev: Box<dyn BlockDevice>,
    pub guid: [u8; 16],
    /// Letture fallite di fila.
    errs: u8,
}

pub struct DevSlot {
    pub dev: Option<Box<dyn BlockDevice>>,
    pub blocks: u64,
    pub guid: [u8; 16],
    pub tier: Tier,
    /// Consumo dichiarato dal disco, in percentuale ([`crate::Pool::set_wear`]).
    pub wear: u8,
    /// Dispositivo tolto dal pool: l'indice resta (i DVA vecchi passano dalla rilocazione).
    pub removed: bool,
    /// Sta uscendo dal pool: si svuota, e niente di nuovo ci va sopra. Scritto nel superblocco: dopo un
    /// riavvio lo svuotamento riprende.
    pub leaving: bool,
    /// Guasto a sistema acceso: non si scrive più (né dati né superblocchi). Le letture si tentano
    /// ancora, per ciò che sta solo lì, finché non ne falliscono `READ_TRIES`.
    pub failed: bool,
    read_errs: u8,
    /// Dischi sostituiti da questo, finché si ricostruisce.
    pub old: Vec<OldDev>,
    /// Nella transazione aperta qualche blocco è finito solo su questo disco.
    sole: bool,
    /// Guastato nella transazione aperta.
    just_failed: bool,
    /// Disco di scorta: collegato e controllato, ma vuoto finché non prende il posto di uno rotto.
    pub spare: bool,
    /// Scorta che fa da memoria veloce ([`crate::scia`]): non prende il posto di nessuno.
    pub scia: bool,
    /// Gli mancano ancora blocchi (appena sostituito, o tornato dopo un'assenza). Scritto nel
    /// superblocco: dopo un riavvio la ricostruzione ricomincia.
    pub rebuilding: bool,
    /// Mappa rifatta con dataset illeggibili per dischi che possono tornare: i loro blocchi
    /// risultano liberi per sbaglio, quindi qui non si alloca.
    pub partial: bool,
    /// La mappa non c'è ancora: la fa la visita degli alberi (`Pool::pass_step`). Fino ad allora ci si
    /// scrivono solo i blocchi che ci stavano già, e nel superblocco la mappa non c'è.
    pub mapping: bool,
    /// Fine dell'area allocabile (riduzione in corso).
    pub limit: u64,
    /// Blocchi dove non si può allocare: quelli usati, quelli in quarantena, i tratti tenuti da parte.
    avail: Bitmap,
    /// Fra quelli, i non usati: sul disco risultano liberi. Di solito pochi, quindi la mappa pesa poco.
    held: Bitmap,
    pub free: u64,
    cursor: u64,
    /// Come `cursor`, per i blocchi piccoli: riempiono i gruppi già cominciati, così gli spazi grandi
    /// restano interi.
    small: u64,
    dirty: BTreeSet<u64>,
    chunks: Vec<(u64, [u8; 32])>,
    idx: Vec<(u64, [u8; 32])>,
    pub top: (u64, [u8; 32]),
}

impl DevSlot {
    fn new(dev: Option<Box<dyn BlockDevice>>, blocks: u64, guid: [u8; 16]) -> Self {
        // Di un disco che manca la mappa non serve, e la sua taglia la dice solo un superblocco altrui: niente
        // memoria finché non ce n'è uno (vedi `size_map`).
        let seen = if dev.is_some() { blocks } else { 0 };
        let mut s = DevSlot {
            dev,
            blocks,
            guid,
            tier: Tier::Fast,
            wear: 0,
            removed: false,
            leaving: false,
            failed: false,
            read_errs: 0,
            old: Vec::new(),
            sole: false,
            just_failed: false,
            spare: false,
            scia: false,
            rebuilding: false,
            partial: false,
            mapping: false,
            limit: blocks - LABEL,
            avail: Bitmap::new(seen),
            held: Bitmap::new(seen),
            free: blocks,
            cursor: LABEL,
            small: LABEL,
            dirty: BTreeSet::new(),
            chunks: Vec::new(),
            idx: Vec::new(),
            top: (0, [0; 32]),
        };
        if s.dev.is_some() {
            s.size_map();
        }
        s.mark_used(0, LABEL);
        s.mark_used(blocks - LABEL, LABEL);
        s
    }
    /// La mappa del disco, tutta da scrivere.
    fn size_map(&mut self) {
        let nch = self.blocks.div_ceil(CHUNK_BITS) as usize;
        self.chunks = alloc::vec![(0, [0; 32]); nch];
        self.idx = alloc::vec![(0, [0; 32]); nch.div_ceil(IDX_FAN)];
        self.avail.resize(self.blocks);
        self.held.resize(self.blocks);
    }
    fn mark_used(&mut self, a: u64, n: u64) {
        for i in a..(a + n).min(self.blocks) {
            if !self.is_used(i) {
                self.held.set(i, false);
                self.dirty.insert(i / CHUNK_BITS);
            }
            if !self.avail.get(i) {
                self.avail.set(i, true);
                self.free -= 1;
            }
        }
    }
    /// Il disco fa da memoria veloce: al resto del pool ne resta solo un pezzo in testa.
    pub(crate) fn lend(&mut self) {
        (self.spare, self.scia) = (true, true);
        self.limit = crate::scia::limit(self.blocks);
    }
    /// Ci si può allocare.
    pub fn usable(&self) -> bool {
        self.active() && !self.leaving && !self.partial && !self.mapping
    }
    /// Vivo e con dati (non di scorta).
    pub fn active(&self) -> bool {
        self.alive() && !self.spare
    }
    /// Collegato, nel pool e non guasto.
    pub fn alive(&self) -> bool {
        self.dev.is_some() && !self.removed && !self.failed
    }
    fn alloc(&mut self, n: u64) -> Option<u64> {
        let end = self.limit;
        if n <= SMALL {
            let from = if self.small < end { self.small } else { LABEL };
            let a = self.avail.find_hole(n, from, end.min(from + HOLE_REACH)).or_else(|| self.avail.find_hole(n, LABEL, end.min(LABEL + HOLE_REACH)));
            if let Some(a) = a {
                self.mark_used(a, n);
                self.small = a;
                return Some(a);
            }
        }
        let from = self.cursor.min(end);
        let a = self.avail.find(n, from, end).or_else(|| self.avail.find(n, LABEL, end))?;
        self.mark_used(a, n);
        if n <= SMALL {
            self.small = a;
            // I dati ripartono dal gruppo dopo.
            self.cursor = (a + n + 15) / 16 * 16;
        } else {
            self.cursor = a + n;
        }
        Some(a)
    }
    fn persist_free(&mut self, a: u64, n: u64) {
        for i in a..(a + n).min(self.blocks) {
            if self.is_used(i) {
                self.held.set(i, true);
                self.dirty.insert(i / CHUNK_BITS);
            }
        }
    }
    fn avail_free(&mut self, a: u64, n: u64) {
        for i in a..(a + n).min(self.blocks) {
            if self.held.get(i) {
                self.held.set(i, false);
                self.avail.set(i, false);
                self.free += 1;
            }
        }
    }
    /// Un tratto libero tenuto da parte solo in memoria: sul disco resta libero.
    pub(crate) fn reserve(&mut self, n: u64) -> Option<u64> {
        if self.free < n * 64 {
            return None;
        }
        let from = self.cursor.min(self.limit);
        let a = self.avail.find(n, from, self.limit).or_else(|| self.avail.find(n, LABEL, self.limit))?;
        self.hold(a, n).then_some(a)
    }
    /// Tiene da parte proprio quel tratto. Falso se non è tutto libero.
    pub(crate) fn hold(&mut self, a: u64, n: u64) -> bool {
        if !self.usable() || a < LABEL || a + n > self.limit || (a..a + n).any(|i| self.avail.get(i)) {
            return false;
        }
        self.avail.set_range(a, n, true);
        self.held.set_range(a, n, true);
        self.free -= n;
        true
    }
    pub fn is_used(&self, a: u64) -> bool {
        self.avail.get(a) && !self.held.get(a)
    }
    /// Quanti pezzi di `n` blocchi contigui ci stanno, contando fino a `max`.
    fn runs(&self, n: u64, max: u64) -> u64 {
        let from = if self.cursor < self.limit { self.cursor } else { LABEL };
        let got = self.avail.runs(n, from, self.limit, max);
        if got < max { got + self.avail.runs(n, LABEL, from, max - got) } else { got }
    }
    /// Posti separati da `n` blocchi in tutto il disco.
    pub(crate) fn whole(&self, n: u64) -> u64 {
        self.avail.runs(n, LABEL, self.limit, u64::MAX)
    }
    /// Passa a `f` ogni tratto libero (inizio e lunghezza).
    pub(crate) fn free_runs(&self, mut f: impl FnMut(u64, u64)) {
        self.avail.free_runs(LABEL, self.limit, |a, n| {
            f(a, n);
            None::<()>
        }, u64::MAX);
    }
    /// Blocchi occupati fra `a` e `a + n`.
    pub(crate) fn taken(&self, a: u64, n: u64) -> u64 {
        self.avail.ones(a + n) - self.avail.ones(a)
    }
    /// Prende proprio quel tratto. Falso se non è tutto libero.
    pub(crate) fn take(&mut self, a: u64, n: u64) -> bool {
        if !self.usable() || a < LABEL || a + n > self.limit || (a..a + n).any(|i| self.avail.get(i)) {
            return false;
        }
        self.mark_used(a, n);
        true
    }
    /// Un tratto libero lungo `n`, senza prenderlo.
    pub(crate) fn gap(&self, n: u64) -> Option<u64> {
        self.avail.find(n, self.cursor.min(self.limit), self.limit).or_else(|| self.avail.find(n, LABEL, self.limit))
    }
    /// Occupazione in percentuale.
    pub fn used_pct(&self) -> u64 {
        (self.blocks - self.free) * 100 / self.blocks.max(1)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Stats {
    pub reads: u64,
    pub writes: u64,
    pub bytes_logical: u64,
    pub bytes_stored: u64,
    /// Copie o colonne trovate danneggiate e riscritte da quelle sane.
    pub healed: u64,
    /// Blocchi senza abbastanza copie o colonne valide.
    pub lost: u64,
    /// Blocchi mandati in TRIM.
    pub trimmed: u64,
    /// Colonne o copie spostate (tiering, rimozione, riduzione).
    pub moved: u64,
    /// Letture servite dal livello veloce.
    pub fast_reads: u64,
    /// Blocchi che si leggevano solo da un disco sostituito.
    pub salvaged: u64,
}

pub struct Io {
    pub devs: Vec<DevSlot>,
    /// Transazione aperta.
    pub txg: u64,
    pub guid: [u8; 16],
    /// Blocchi scritti finora, contati una volta sola qualunque sia la protezione.
    pub placed: u64,
    /// Record nuovi con Zstd: lo accende l'ospite ([`crate::Pool::set_zstd`]).
    pub zstd: bool,
    /// Memoria di [`Io::runs`]: a quale stato delle mappe si riferisce, e per ogni taglia fin dove si è
    /// contato e quanto.
    runs: core::cell::RefCell<((u64, u64), BTreeMap<u64, (u64, Vec<u64>)>)>,
    pending_free: Vec<(u8, u64, u64)>,
    quarantine: VecDeque<(u64, Vec<(u8, u64, u64)>)>,
    pub stats: Stats,
    /// Rilocazione: DVA scritto nel puntatore -> posizione attuale. Permette di spostare blocchi
    /// condivisi da snapshot immutabili senza riscriverli (come le "indirect vdev" di ZFS).
    /// Chiave: (DVA scritto nel puntatore, txg di nascita del blocco). La nascita impedisce che
    /// un blocco nuovo, allocato dove stava uno spostato, venga rediretto per errore.
    pub remap: BTreeMap<(u64, u64), Dva>,
    /// Voci di `remap` cambiate dall'ultimo commit (da riportare nell'albero meta).
    pub remap_dirty: BTreeSet<(u64, u64)>,
    /// Rimodellamento: blocco (stessa chiave di `remap`) -> puntatore completo con un'altra
    /// disposizione (stripe più stretta o mirror), con indirizzi fisici. Stessi byte e stessa
    /// impronta: serve a togliere un disco da un RAID largo quanto il pool senza riscrivere gli
    /// alberi, anche per i blocchi condivisi da snapshot.
    pub reshape: BTreeMap<(u64, u64), BlockPtr>,
    pub reshape_dirty: BTreeSet<(u64, u64)>,
    /// Letture per blocco dati dall'ultima manutenzione (calore, per il tiering).
    pub heat: BTreeMap<u64, u32>,
    /// Blocchi letti spesso di recente: salgono sul livello veloce.
    pub hot: BTreeMap<(u64, u64), BlockPtr>,
    /// TRIM automatico dei blocchi liberati (dopo la quarantena).
    pub autotrim: bool,
    /// Visita degli alberi in corso ([`Visit`]).
    pub visit: Option<Visit>,
    /// Registro dei salvataggi della transazione aperta.
    pub log: Option<crate::log::Log>,
    /// Copie del registro (0: non si usa).
    pub log_copies: usize,
    /// Un disco ha rifiutato una scrittura.
    pub(crate) hurt: bool,
    /// Scritture pronte da mandare insieme ([`Io::settle`]): contenuto, e vero se il blocco sta solo su quel disco.
    pile: BTreeMap<(usize, u64), (Vec<u8>, bool)>,
    pile_bytes: usize,
    /// Byte da raccogliere al massimo; 0: si scrive subito.
    pub pile_max: usize,
    /// L'ultimo disco non scrive: ciò che resta nella pila non è al sicuro.
    stuck: bool,
    pub cache: crate::cache::Cache,
    pub(crate) scia: Option<crate::scia::Scia>,
    /// Nodi degli alberi in memoria (circa) e quanti se ne vogliono al massimo.
    pub(crate) nodes: usize,
    pub(crate) nodes_max: usize,
}

/// Blocco pronto da scrivere: contenuto memorizzato e puntatore senza indirizzi.
pub struct Prepared {
    pub stored: Vec<u8>,
    pub ptr: BlockPtr,
}

#[derive(Clone, Debug)]
pub struct SbDev {
    pub blocks: u64,
    pub guid: [u8; 16],
    pub top: (u64, [u8; 32]),
    pub tier: Tier,
    pub removed: bool,
    pub spare: bool,
    pub scia: bool,
    pub rebuilding: bool,
    pub partial: bool,
    pub leaving: bool,
}

pub struct SuperBlock {
    pub txg: u64,
    pub guid: [u8; 16],
    pub meta: BlockPtr,
    pub devs: Vec<SbDev>,
    pub log: Option<crate::log::Log>,
}

/// Blocchi letti al massimo con un comando (1 MB).
const RUN_MAX: u64 = 256;

fn blocks_of(n: usize) -> usize {
    (n + BS - 1) / BS
}

fn ctx(p: &BlockPtr) -> [u8; 11] {
    let mut c = [0u8; 11];
    c[0] = p.kind;
    c[1] = p.level;
    c[2] = p.comp;
    c[3..7].copy_from_slice(&p.lsize.to_le_bytes());
    c[7..11].copy_from_slice(&p.clear.to_le_bytes());
    c
}

/// Trasforma `payload` (funzione pura, eseguibile in parallelo): i primi `clear` byte restano in
/// chiaro (ma autenticati), il resto è compresso (se conviene) e cifrato (se ci sono chiavi).
pub fn prepare(txg: u64, mut payload: Vec<u8>, clear: usize, kind: u8, level: u8, crypt: Option<&Keys>, method: u8) -> Prepared {
    #[cfg(feature = "guasti")]
    crate::guasti::apply(kind, level, &mut payload);
    #[cfg(feature = "guasti")]
    let clear = clear.min(payload.len());
    let secret = &payload[clear..];
    let mut comp = COMP_NONE;
    let lsize = payload.len();
    let mut body = None;
    // I record dei file con Zstd (molto più piccoli), i nodi con LZ.
    let zstd = method == COMP_ZSTD && kind == KIND_DATA && clear == 0;
    if method != COMP_NONE && secret.len() >= 256 {
        let c = if zstd { crate::zs::compress(secret) } else { Some(lz::compress(secret)) };
        if let Some(c) = c.filter(|c| blocks_of(clear + c.len()) < blocks_of(payload.len())) {
            comp = if zstd { COMP_ZSTD } else { COMP_LZ };
            body = Some(c);
        }
    }
    let mut ptr = BlockPtr { kind, level, comp, lsize: lsize as u32, clear: clear as u32, birth: txg, ..Default::default() };
    if let Some(k) = crypt {
        ptr.enc = 1;
        ptr.siv = k.siv(&ctx(&ptr), &payload);
    }
    // Ciò che non si comprime si scrive da dov'è, senza copiarlo.
    if let Some(c) = body {
        payload.truncate(clear);
        payload.extend_from_slice(&c);
    }
    let mut stored = payload;
    if let Some(k) = crypt {
        k.xor(&ptr.siv, &mut stored[clear..]);
    }
    ptr.csize = stored.len() as u32;
    ptr.psize = blocks_of(stored.len()).max(1) as u32;
    ptr.sum = blake3::hash(&stored);
    Prepared { stored, ptr }
}

/// Dai byte memorizzati (già verificati) al contenuto logico: decifra, decomprime, autentica.
/// Funzione pura, eseguibile in parallelo.
pub fn decode(p: &BlockPtr, mut stored: Vec<u8>, crypt: Option<&Keys>) -> Result<Vec<u8>, Error> {
    let clear = p.clear as usize;
    let csize = p.csize as usize;
    if clear > csize || csize > stored.len() {
        return Err(Error::Corrupt);
    }
    stored.truncate(csize);
    if p.enc != 0 {
        let k = crypt.ok_or(Error::Locked)?;
        k.xor(&p.siv, &mut stored[clear..]);
    }
    let out = if p.comp == COMP_LZ {
        let n = (p.lsize as usize).checked_sub(clear).ok_or(Error::Corrupt)?;
        lz::decompress_after(&stored[..clear], &stored[clear..], n).ok_or(Error::Corrupt)?
    } else if p.comp == COMP_ZSTD && clear == 0 {
        crate::zs::decompress(&stored, p.lsize as usize).ok_or(Error::Corrupt)?
    } else {
        stored
    };
    if out.len() != p.lsize as usize {
        return Err(Error::Corrupt);
    }
    if p.enc != 0 && crypt.unwrap().siv(&ctx(p), &out) != p.siv {
        return Err(Error::BadKey);
    }
    Ok(out)
}

/// Impronta corretta dei byte memorizzati.
pub fn verify(p: &BlockPtr, stored: &[u8]) -> bool {
    stored.len() >= p.csize as usize && blake3::hash(&stored[..p.csize as usize]) == p.sum
}

/// Puntatore effettivo (vedi `Io::eff`), con le tabelle passate a parte.
pub fn effective(remap: &BTreeMap<(u64, u64), Dva>, reshape: &BTreeMap<(u64, u64), BlockPtr>, p: &BlockPtr) -> BlockPtr {
    if let Some(q) = reshape.get(&(p.id(), p.birth)) {
        return *q;
    }
    let mut e = *p;
    if !remap.is_empty() {
        for i in 0..e.copies as usize {
            e.dvas[i] = remap.get(&(p.dvas[i].id(), p.birth)).copied().unwrap_or(p.dvas[i]);
        }
    }
    e
}

/// Combinazioni di `r` elementi da `items`.
fn combos(items: &[usize], r: usize, out: &mut Vec<Vec<usize>>, cur: &mut Vec<usize>, start: usize) {
    if cur.len() == r {
        out.push(cur.clone());
        return;
    }
    for i in start..items.len() {
        cur.push(items[i]);
        combos(items, r, out, cur, i + 1);
        cur.pop();
    }
}

impl Io {
    pub fn new(devs: Vec<Option<Box<dyn BlockDevice>>>, sizes: &[(u64, [u8; 16])], guid: [u8; 16], txg: u64) -> Self {
        let devs = devs.into_iter().zip(sizes).map(|(d, (b, g))| DevSlot::new(d, *b, *g)).collect();
        Io {
            devs,
            txg,
            guid,
            placed: 0, zstd: false,
            runs: Default::default(),
            pending_free: Vec::new(),
            quarantine: VecDeque::new(),
            stats: Stats::default(),
            remap: BTreeMap::new(),
            remap_dirty: BTreeSet::new(),
            reshape: BTreeMap::new(),
            reshape_dirty: BTreeSet::new(),
            heat: BTreeMap::new(),
            hot: BTreeMap::new(),
            autotrim: true,
            log: None,
            log_copies: 0,
            hurt: false,
            pile: BTreeMap::new(),
            pile_bytes: 0,
            pile_max: 4 << 20,
            stuck: false,
            cache: Default::default(),
            scia: None,
            nodes: 0,
            nodes_max: usize::MAX,
            visit: None,
        }
    }

    pub fn ndevs(&self) -> usize {
        self.devs.len()
    }

    /// Posizione attuale di un DVA (dopo eventuali rilocazioni).
    pub fn loc(&self, d: Dva, birth: u64) -> Dva {
        if self.remap.is_empty() {
            return d;
        }
        self.remap.get(&(d.id(), birth)).copied().unwrap_or(d)
    }

    /// Puntatore effettivo del blocco, con gli indirizzi fisici attuali: il rimodellamento se
    /// c'è, altrimenti il puntatore con i DVA tradotti dalla rilocazione.
    pub fn eff(&self, p: &BlockPtr) -> BlockPtr {
        effective(&self.remap, &self.reshape, p)
    }

    /// Dove sta oggi la prima copia del blocco nato all'indirizzo `d` nella txg `birth`.
    pub fn at(&self, d: Dva, birth: u64) -> Dva {
        self.reshape.get(&(d.id(), birth)).map(|q| q.dvas[0]).unwrap_or_else(|| self.loc(d, birth))
    }

    fn tier_of(&self, dev: u8) -> Tier {
        self.devs.get(dev as usize).map(|s| s.tier).unwrap_or(Tier::Slow)
    }

    pub fn has_tiers(&self) -> bool {
        let live = || self.devs.iter().filter(|s| s.active());
        live().any(|s| s.tier == Tier::Fast) && live().any(|s| s.tier == Tier::Slow)
    }

    /// Occupazione percentuale del livello veloce (100 se non ci sono dischi veloci).
    pub fn fast_used_pct(&self) -> u64 {
        let (u, t) = self.devs.iter().filter(|s| s.active() && s.tier == Tier::Fast).fold((0, 0), |(u, t), s| (u + s.blocks - s.free, t + s.blocks));
        if t == 0 { 100 } else { u * 100 / t }
    }

    // ---------- scrittura ----------

    /// Dispositivi per una scrittura: prima la classe preferita, poi più spazio libero
    /// (dischi di taglie diverse usati per intero, come SHR).
    pub(crate) fn order(&self, pref: Tier) -> Vec<usize> {
        let mut o: Vec<usize> = (0..self.devs.len()).filter(|&i| self.devs[i].usable()).collect();
        let first = self.worn();
        // Il più consumato sta un quarto più pieno degli altri, quindi riceve un quarto di scritture in più. In
        // proporzione a ciò che ha già: un pool vuoto scrive su tutti. A disco quasi pieno la differenza
        // sparisce, quindi lo spazio utile resta lo stesso.
        let room = |i: usize| {
            let s = &self.devs[i];
            s.free + if first == Some(i) { ((s.blocks - s.free) / 5).min(s.free / 2) } else { 0 }
        };
        o.sort_by_key(|&i| ((self.devs[i].tier != pref) as u8, u64::MAX - room(i)));
        o
    }

    /// L'SSD che si consuma prima degli altri, apposta: SSD uguali che si consumano insieme si rompono insieme. È il
    /// più consumato di adesso, o il primo. Con meno di tre SSD non c'è scelta: ognuno ha già una copia di tutto.
    pub(crate) fn worn(&self) -> Option<usize> {
        let fast: Vec<usize> = (0..self.devs.len()).filter(|&i| self.devs[i].usable() && self.devs[i].tier == Tier::Fast).collect();
        fast.iter().copied().filter(|_| fast.len() > 2).max_by_key(|&i| (self.devs[i].wear, core::cmp::Reverse(i)))
    }

    fn pref(&self, hot: bool) -> Tier {
        // Il livello veloce fa da cache di scrittura finché non è pieno: il mover poi sposta
        // i dati freddi sul lento (come foreground/background target di bcachefs).
        if hot || self.fast_used_pct() < FAST_HIGH { Tier::Fast } else { Tier::Slow }
    }

    pub(crate) fn write_at(&mut self, d: usize, a: u64, buf: &[u8]) -> bool {
        self.unpile(d, a, (buf.len() / BS) as u64);
        if !self.devs[d].alive() {
            return false;
        }
        if self.devs[d].dev.as_mut().map_or(false, |dv| dv.write(a, buf).is_ok() || dv.write(a, buf).is_ok()) {
            return true;
        }
        // Un disco sano rimappa da solo i settori rovinati: se la scrittura fallisce due volte di
        // fila, il disco è da buttare.
        self.fail(d);
        false
    }

    /// Come `write_at`, ma la scrittura parte con le altre: al più tardi alla barriera.
    fn write_later(&mut self, d: usize, a: u64, buf: &[u8]) -> bool {
        if self.stuck || buf.len() >= self.pile_max {
            return self.write_at(d, a, buf);
        }
        self.unpile(d, a, (buf.len() / BS) as u64);
        if !self.devs[d].alive() {
            return false;
        }
        self.pile_bytes += buf.len();
        self.pile.insert((d, a), (buf.to_vec(), false));
        if self.pile_bytes >= self.pile_max {
            self.send_pile();
        }
        true
    }

    /// Ciò che tocca questi blocchi esce dalla pila: sono di un altro blocco, o di nessuno.
    fn unpile(&mut self, d: usize, a: u64, n: u64) {
        while let Some((&k, _)) = self.pile.range(..(d, a + n)).next_back().filter(|(k, v)| k.0 == d && k.1 + (v.0.len() / BS) as u64 > a) {
            self.pile_bytes -= self.pile.remove(&k).map_or(0, |v| v.0.len());
        }
    }

    /// Manda ai dischi ciò che aspetta. Errore se qualcosa non sta ancora da nessuna parte.
    pub(crate) fn settle(&mut self) -> Result<(), Error> {
        self.stuck = false;
        self.send_pile();
        if self.pile.is_empty() { Ok(()) } else { Err(Error::Io) }
    }

    /// Tutta la pila in una volta per disco, unendo ciò che sta in fila.
    fn send_pile(&mut self) {
        self.pile_bytes = 0;
        let mut pile = core::mem::take(&mut self.pile).into_iter().peekable();
        while let Some(&((d, _), _)) = pile.peek() {
            // Tratti in fila: primo blocco, contenuto, pezzi (lunghezza, solo qui).
            let mut runs: Vec<(u64, Vec<u8>, Vec<(usize, bool)>)> = Vec::new();
            while let Some(((_, a), (b, sole))) = pile.next_if(|p| p.0 .0 == d) {
                let part = (b.len(), sole);
                match runs.last_mut() {
                    Some((at, buf, parts)) if *at + (buf.len() / BS) as u64 == a && buf.len() + b.len() <= RUN_MAX as usize * BS => {
                        buf.extend_from_slice(&b);
                        parts.push(part);
                    }
                    _ => runs.push((a, b, alloc::vec![part])),
                }
            }
            let s = &mut self.devs[d];
            let ok = match s.dev.as_mut() {
                Some(v) if !s.failed => v.write_many(&runs.iter().map(|r| (r.0, &r.1[..])).collect::<Vec<_>>()),
                _ => Vec::new(),
            };
            for (i, (mut a, buf, parts)) in runs.into_iter().enumerate() {
                if ok.get(i) == Some(&true) {
                    continue;
                }
                let mut buf = &buf[..];
                for (len, sole) in parts {
                    let (b, rest) = buf.split_at(len);
                    if !self.write_at(d, a, b) {
                        self.rescue(d, a, b, sole);
                    }
                    (a, buf) = (a + (len / BS) as u64, rest);
                }
            }
        }
    }

    /// Un blocco che il disco `d` non ha preso. Se ce n'è un altro pezzo altrove basta quello; se no si scrive
    /// su un altro disco, annotando lo spostamento, o resta nella pila.
    fn rescue(&mut self, d: usize, a: u64, b: &[u8], sole: bool) {
        if !self.devs[d].failed {
            self.stuck = true;
            self.pile_bytes += b.len();
            self.pile.insert((d, a), (b.to_vec(), sole));
            return;
        }
        if !sole {
            return;
        }
        let n = (b.len() / BS) as u64;
        for to in self.order(Tier::Fast) {
            let Some(at) = self.devs[to].alloc(n) else { continue };
            if self.write_at(to, at, b) {
                if let Some(v) = self.visit.as_mut() {
                    v.moved(Dva { dev: d as u8, addr: a }, Dva { dev: to as u8, addr: at });
                }
                let key = (Dva { dev: d as u8, addr: a }.id(), self.txg);
                self.remap.insert(key, Dva { dev: to as u8, addr: at });
                self.remap_dirty.insert(key);
                self.devs[to].sole = true;
                return;
            }
            self.give_back(to, at, n);
        }
        // Perso: la transazione si chiude, ma `commit` lo dice.
        self.devs[d].sole = true;
    }

    /// Mette fuori un disco che non scrive più: da qui il pool lavora come se mancasse. L'ultimo
    /// disco vivo non si butta mai fuori. Vero se il disco è (ora) fuori.
    pub fn fail(&mut self, d: usize) -> bool {
        self.hurt = true;
        if self.devs[d].failed {
            return true;
        }
        if !self.devs.iter().enumerate().any(|(i, s)| i != d && s.active() && !s.mapping) {
            return false;
        }
        let s = &mut self.devs[d];
        s.failed = true;
        s.just_failed = true;
        // Senza mappa nel superblocco: se il disco torna (era il cavo), al montaggio la mappa si
        // rifà da ciò che è raggiungibile. Quella vecchia darebbe per liberi i blocchi di questa
        // transazione.
        s.top = (0, [0; 32]);
        true
    }

    fn undo(&mut self, got: &[Dva], n: u64) {
        for d in got {
            let s = &mut self.devs[d.dev as usize];
            s.persist_free(d.addr, n);
            s.avail_free(d.addr, n);
            self.unpile(d.dev as usize, d.addr, n);
        }
    }

    /// Alloca e scrive il blocco secondo la ridondanza richiesta.
    /// Se non riesce, `pr` resta com'era: ci si ritrova il contenuto con [`decode`].
    pub fn place(&mut self, pr: &mut Prepared, red: Red) -> Result<BlockPtr, Error> {
        let pref = self.pref(red.hot);
        if red.parity > 0 {
            if let Some(p) = self.place_stripe(pr, red.parity.min(MAX_PARITY as u8), pref)? {
                return Ok(p);
            }
            // Troppo pochi dischi per una stripe: mirror con la stessa tolleranza.
            return self.place_mirror(pr, red.parity + 1, pref);
        }
        self.place_mirror(pr, red.copies, pref)
    }

    fn place_mirror(&mut self, pr: &mut Prepared, copies: u8, pref: Tier) -> Result<BlockPtr, Error> {
        let n = pr.ptr.psize as u64;
        pr.stored.resize(n as usize * BS, 0);
        let order = self.order(pref);
        let want = copies.max(1).min(MAX_COPIES as u8) as usize;
        let mut got: Vec<Dva> = Vec::new();
        for round in 0..want {
            for &d in &order {
                if got.len() == want {
                    break;
                }
                // Prima passata: un dispositivo per copia. Poi copie "ditto" sullo stesso disco.
                if round == 0 && got.iter().any(|x| x.dev as usize == d) {
                    continue;
                }
                let Some(a) = self.devs[d].alloc(n) else { continue };
                if !self.write_later(d, a, &pr.stored) {
                    self.undo(&[Dva { dev: d as u8, addr: a }], n);
                    continue;
                }
                got.push(Dva { dev: d as u8, addr: a });
            }
            if got.len() == want {
                break;
            }
        }
        if got.is_empty() {
            return Err(Error::NoSpace);
        }
        if got.iter().all(|g| g.dev == got[0].dev) {
            self.devs[got[0].dev as usize].sole = true;
            for g in &got {
                if let Some(v) = self.pile.get_mut(&(g.dev as usize, g.addr)) {
                    v.1 = true;
                }
            }
        }
        pr.ptr.copies = got.len() as u8;
        pr.ptr.parity = 0;
        pr.ptr.dvas[..got.len()].copy_from_slice(&got);
        self.account(&pr.ptr, got.len() as u64);
        Ok(pr.ptr)
    }

    fn account(&mut self, p: &BlockPtr, ncols: u64) {
        self.placed += p.psize as u64;
        self.stats.writes += 1;
        self.stats.bytes_logical += p.lsize as u64;
        self.stats.bytes_stored += p.dva_blocks() * BS as u64 * ncols;
    }

    /// Stripe Reed-Solomon: `k` colonne di dati e `m` di parità su `k + m` dischi diversi,
    /// ognuna allocata dove c'è spazio (non serve che i dischi abbiano la stessa taglia).
    fn place_stripe(&mut self, pr: &mut Prepared, m: u8, pref: Tier) -> Result<Option<BlockPtr>, Error> {
        let m = m as usize;
        let order = self.order(pref);
        let psize = pr.ptr.psize as usize;
        let kmax = order.len().saturating_sub(m).min(MAX_DVAS - m).min(psize);
        for k in (1..=kmax).rev() {
            let col = (psize + k - 1) / k;
            let cand: Vec<usize> = order.iter().copied().filter(|&d| self.devs[d].free >= col as u64).collect();
            if cand.len() < k + m {
                continue;
            }
            let mut got: Vec<Dva> = Vec::new();
            for &d in &cand {
                if got.len() == k + m {
                    break;
                }
                if let Some(a) = self.devs[d].alloc(col as u64) {
                    got.push(Dva { dev: d as u8, addr: a });
                }
            }
            if got.len() < k + m {
                self.undo(&got, col as u64);
                continue;
            }
            let mut data = core::mem::take(&mut pr.stored);
            data.resize(k * col * BS, 0);
            let cols: Vec<&[u8]> = data.chunks(col * BS).collect();
            let par = rs::encode(&cols, m);
            let mut ok = true;
            for (i, g) in got.iter().enumerate() {
                let buf: &[u8] = if i < k { cols[i] } else { &par[i - k] };
                if !self.write_later(g.dev as usize, g.addr, buf) {
                    ok = false;
                }
            }
            if !ok {
                self.undo(&got, col as u64);
                pr.stored = data;
                pr.stored.truncate(pr.ptr.csize as usize);
                continue;
            }
            let mut p = pr.ptr;
            p.copies = (k + m) as u8;
            p.parity = m as u8;
            p.dvas[..k + m].copy_from_slice(&got);
            self.account(&p, (k + m) as u64);
            pr.stored = data;
            return Ok(Some(p));
        }
        Ok(None)
    }

    /// Come si comprimono i record nuovi di un volume.
    pub fn method(&self, compress: bool) -> u8 {
        match (compress, self.zstd) {
            (false, _) => COMP_NONE,
            (true, false) => COMP_LZ,
            (true, true) => COMP_ZSTD,
        }
    }

    pub fn write(&mut self, payload: Vec<u8>, clear: usize, kind: u8, level: u8, red: Red, crypt: Option<&Keys>, compress: bool) -> Result<BlockPtr, Error> {
        let method = self.method(compress);
        self.place(&mut prepare(self.txg, payload, clear, kind, level, crypt, method), red)
    }

    /// Libera tutte le colonne o copie di un blocco (posizioni attuali). Nato nella txg aperta e
    /// mai spostato: subito riusabile. Altrimenti in quarantena per `QUARANTINE` transazioni.
    pub fn free(&mut self, p: &BlockPtr) {
        let key = (p.id(), p.birth);
        self.hot.remove(&key);
        if self.visit.is_some() {
            let at = self.eff(p).dvas[0];
            let v = self.visit.as_mut().unwrap();
            v.dropped.insert(key);
            v.forget(at);
        }
        if let Some(q) = self.reshape.remove(&key) {
            self.reshape_dirty.insert(key);
            for d in q.dvas() {
                self.free_raw(d.dev, d.addr, q.dva_blocks(), 0);
            }
            self.heat.remove(&p.id());
            return;
        }
        let n = p.dva_blocks();
        for d in p.dvas() {
            let id = (d.id(), p.birth);
            match self.remap.remove(&id) {
                Some(l) => {
                    self.remap_dirty.insert(id);
                    self.free_raw(l.dev, l.addr, n, 0);
                }
                None => self.free_raw(d.dev, d.addr, n, p.birth),
            }
        }
        self.heat.remove(&p.id());
    }

    pub fn free_raw(&mut self, dev: u8, addr: u64, n: u64, birth: u64) {
        let Some(s) = self.devs.get_mut(dev as usize) else { return };
        if addr + n > s.blocks {
            return;
        }
        s.persist_free(addr, n);
        if birth == self.txg {
            s.avail_free(addr, n);
            self.unpile(dev as usize, addr, n);
            self.discard_free(dev, addr, n);
        } else {
            self.pending_free.push((dev, addr, n));
        }
    }

    /// Un tratto di `DevSlot::reserve` torna libero dopo la quarantena.
    pub(crate) fn give_later(&mut self, dev: u8, addr: u64, n: u64) {
        self.pending_free.push((dev, addr, n));
    }

    pub(crate) fn barrier(&mut self, d: usize) -> bool {
        if self.settle().is_err() {
            return false;
        }
        self.devs[d].dev.as_mut().is_some_and(|v| v.flush().is_ok()) || {
            self.fail(d);
            false
        }
    }

    /// TRIM dei soli blocchi liberi dell'intervallo.
    fn discard_free(&mut self, dev: u8, addr: u64, n: u64) {
        let Some(s) = self.devs.get(dev as usize) else { return };
        let end = (addr + n).min(s.blocks);
        let mut i = addr;
        while i < end {
            if self.devs[dev as usize].avail.get(i) {
                i += 1;
                continue;
            }
            let st = i;
            while i < end && !self.devs[dev as usize].avail.get(i) {
                i += 1;
            }
            self.discard(dev, st, i - st);
        }
    }

    fn discard(&mut self, dev: u8, addr: u64, n: u64) {
        if !self.autotrim {
            return;
        }
        if self.trim_run(dev as usize, addr, n) {
            self.stats.trimmed += n;
        }
    }

    /// Un TRIM che non riesce non rovina niente, ma può essere l'unico segno che il disco è morto: se non
    /// risponde nemmeno alla barriera, esce dal pool.
    fn trim_run(&mut self, d: usize, addr: u64, n: u64) -> bool {
        let Some(s) = self.devs.get_mut(d).filter(|s| s.alive()) else { return false };
        let Some(dev) = s.dev.as_mut() else { return false };
        if dev.discard(addr, n).is_ok() {
            return true;
        }
        if dev.flush().is_err() && dev.flush().is_err() {
            self.fail(d);
        }
        false
    }

    /// TRIM di tutto lo spazio libero (fuori dalla quarantena): come `fstrim`.
    pub fn trim_all(&mut self) -> u64 {
        let mut total = 0;
        for d in 0..self.devs.len() {
            if !self.devs[d].usable() {
                continue;
            }
            let (end, mut i) = (self.devs[d].blocks - LABEL, LABEL);
            while i < end {
                if self.devs[d].avail.get(i) {
                    i += 1;
                    continue;
                }
                let s = i;
                while i < end && !self.devs[d].avail.get(i) {
                    i += 1;
                }
                if self.trim_run(d, s, i - s) {
                    total += i - s;
                }
            }
        }
        self.stats.trimmed += total;
        total
    }

    // ---------- lettura ----------

    fn read_at(&mut self, l: Dva, n: u64) -> Option<Vec<u8>> {
        if !self.pile.is_empty() {
            // Non ancora partito: sta qui.
            if let Some((b, _)) = self.pile.get(&(l.dev as usize, l.addr)).filter(|(b, _)| b.len() == n as usize * BS) {
                return Some(b.clone());
            }
            self.send_pile();
        }
        let slot = self.devs.get_mut(l.dev as usize)?;
        if slot.failed && slot.read_errs >= READ_TRIES {
            return None;
        }
        let dev = slot.dev.as_mut()?;
        if l.addr + n > slot.blocks {
            return None;
        }
        let mut buf = alloc::vec![0u8; n as usize * BS];
        if dev.read(l.addr, &mut buf).is_ok() {
            return Some(buf);
        }
        if slot.failed {
            // Ogni tentativo può costare secondi di attesa: dopo qualcuno si smette.
            // Resta collegato: quando si sostituisce può ancora dare ciò che si legge.
            slot.read_errs += 1;
        }
        None
    }

    /// Mette da parte il disco del posto `d`, che si sta sostituendo.
    pub fn retire(&mut self, d: usize) {
        let s = &mut self.devs[d];
        s.read_errs = 0;
        if let Some(dev) = s.dev.take() {
            s.old.push(OldDev { dev, guid: s.guid, errs: 0 });
        }
    }

    /// Ricorda un disco sostituito nel posto `d` prima di un riavvio.
    pub fn recall(&mut self, d: usize, dev: Box<dyn BlockDevice>, guid: [u8; 16]) {
        self.devs[d].old.push(OldDev { dev, guid, errs: 0 });
    }

    /// Cosa c'è alla posizione `l` sui dischi sostituiti di quel posto.
    fn old_at(&mut self, l: Dva, n: u64) -> Vec<Vec<u8>> {
        let Some(slot) = self.devs.get_mut(l.dev as usize) else { return Vec::new() };
        let mut out = Vec::new();
        for o in slot.old.iter_mut().filter(|o| l.addr + n <= o.dev.blocks()) {
            let mut buf = alloc::vec![0u8; n as usize * BS];
            if o.dev.read(l.addr, &mut buf).is_ok() {
                o.errs = 0;
                out.push(buf);
            } else {
                o.errs += 1;
            }
        }
        slot.old.retain(|o| o.errs < OLD_TRIES);
        out
    }

    /// Una copia valida del blocco dai dischi sostituiti.
    fn old_copy(&mut self, p: &BlockPtr) -> Option<Vec<u8>> {
        for &d in p.dvas() {
            if let Some(b) = self.old_at(d, p.psize as u64).into_iter().find(|b| verify(p, b)) {
                self.stats.salvaged += 1;
                return Some(b);
            }
        }
        // Sui dischi non c'è più, ma una copia di passaggio può averla la memoria veloce.
        let b = self.scia_read(p, true)?;
        self.stats.salvaged += 1;
        Some(b)
    }

    /// Riscrive una copia o colonna. Falso se il suo disco non c'è o non scrive.
    fn heal(&mut self, l: Dva, buf: &[u8]) -> bool {
        let ok = (l.dev as usize) < self.devs.len() && self.write_at(l.dev as usize, l.addr, buf);
        self.stats.healed += ok as u64;
        ok
    }

    /// Ordine di lettura delle copie di un mirror: prima i dischi veloci.
    fn read_order(&self, p: &BlockPtr) -> Vec<Dva> {
        let mut v: Vec<Dva> = p.dvas().to_vec();
        v.sort_by_key(|d| (!self.devs.get(d.dev as usize).map_or(false, |s| s.alive()), self.tier_of(d.dev) as u8));
        v
    }

    /// Ricostruisce una stripe (puntatore effettivo). `all`: legge e controlla anche la parità (scrub). Ritorna le
    /// colonne corrette e gli indici delle colonne riparate, o `None` se il blocco è perso.
    fn stripe(&mut self, p: &BlockPtr, all: bool) -> Option<(Vec<Vec<u8>>, Vec<usize>)> {
        let k = p.data_cols();
        let m = p.parity as usize;
        let n = p.dva_blocks();
        let mut cols: Vec<Option<Vec<u8>>> = (0..k + m).map(|_| None).collect();
        for i in 0..k {
            cols[i] = self.read_at(p.dvas[i], n);
        }
        if !all && stripe_ok(p, &cols) {
            // Lettura normale: bastano le colonne di dati (la parità non si legge).
            let v = cols.into_iter().take(k).map(|c| c.unwrap()).collect::<Vec<_>>();
            return Some((v, Vec::new()));
        }
        for i in k..k + m {
            cols[i] = self.read_at(p.dvas[i], n);
        }
        let full = match solve(p, &cols) {
            Some(f) => f,
            None => {
                let f = self.old_stripe(p, &cols)?;
                self.stats.salvaged += 1;
                f
            }
        };
        // Ogni colonna letta che differisce (anche nel riempimento o nella parità) va riscritta.
        let bad: Vec<usize> = (0..k + m).filter(|&i| cols[i].as_ref() != Some(&full[i])).collect();
        Some((full, bad))
    }

    /// Ricompone una stripe usando anche le colonne dei dischi sostituiti, in ogni combinazione con
    /// quelle di adesso.
    fn old_stripe(&mut self, p: &BlockPtr, cols: &[Option<Vec<u8>>]) -> Option<Vec<Vec<u8>>> {
        let n = p.dva_blocks();
        let alt: Vec<(usize, Vec<u8>)> = (0..cols.len()).flat_map(|i| self.old_at(p.dvas[i], n).into_iter().map(move |b| (i, b))).take(6).collect();
        for mask in 1u32..1 << alt.len() {
            let mut t = cols.to_vec();
            for (_, (i, b)) in alt.iter().enumerate().filter(|(j, _)| mask >> j & 1 == 1) {
                t[*i] = Some(b.clone());
            }
            if let Some(f) = solve(p, &t) {
                return Some(f);
            }
        }
        None
    }

    /// Legge i byte memorizzati verificando l'impronta; ripara copie o colonne danneggiate.
    pub(crate) fn touch_heat(&mut self, p: &BlockPtr) {
        if p.kind == KIND_DATA && self.has_tiers() {
            let h = self.heat.entry(p.id()).or_insert(0);
            *h += 1;
            if *h == PROMOTE_HITS && self.hot.len() < HOT_MAX {
                self.hot.insert(p.key(), *p);
            }
            if self.heat.len() > 1 << 20 {
                self.heat.clear();
            }
        }
    }

    pub fn read_stored(&mut self, p: &BlockPtr) -> Result<Vec<u8>, Error> {
        self.stats.reads += 1;
        self.touch_heat(p);
        let p = &self.eff(p);
        if let Some(b) = self.scia_read(p, true) {
            return Ok(b);
        }
        if p.parity > 0 {
            let Some((cols, bad)) = self.stripe(p, false) else {
                self.stats.lost += 1;
                return Err(Error::Corrupt);
            };
            for &i in &bad {
                self.heal(p.dvas[i], &cols[i]);
            }
            let mut out: Vec<u8> = cols[..p.data_cols()].concat();
            out.truncate(p.psize as usize * BS);
            self.scia_put(p, &out);
            return Ok(out);
        }
        let mut good: Option<Vec<u8>> = None;
        let mut bad: Vec<Dva> = Vec::new();
        for d in self.read_order(p) {
            match self.read_at(d, p.psize as u64) {
                Some(b) if verify(p, &b) => {
                    if self.tier_of(d.dev) == Tier::Fast && self.has_tiers() {
                        self.stats.fast_reads += 1;
                    }
                    good = Some(b);
                    break;
                }
                _ => bad.push(d),
            }
        }
        let Some(buf) = good.or_else(|| self.old_copy(p)) else {
            self.stats.lost += 1;
            return Err(Error::Corrupt);
        };
        for d in bad {
            self.heal(d, &buf);
        }
        self.scia_put(p, &buf);
        Ok(buf)
    }

    /// Il blocco (puntatore effettivo) dalla memoria veloce; con `check` solo se è quello giusto.
    fn scia_read(&mut self, p: &BlockPtr, check: bool) -> Option<Vec<u8>> {
        let b = match self.scia_find(p)? {
            Found::Here(b) => Some(b),
            Found::At(d) => self.read_at(d, p.psize as u64),
        };
        if b.as_ref().is_none_or(|b| check && !verify(p, b)) {
            self.scia_wrong(p, b.is_some());
            return None;
        }
        b
    }

    /// Contenuto corretto di ogni DVA (copie o colonne), per spostarlo o ricostruirlo.
    pub fn read_columns(&mut self, p: &BlockPtr) -> Result<Vec<Vec<u8>>, Error> {
        let e = self.eff(p);
        if e.parity > 0 {
            let p = &e;
            let (cols, bad) = self.stripe(p, true).ok_or(Error::Corrupt)?;
            for &i in &bad {
                self.heal(p.dvas[i], &cols[i]);
            }
            return Ok(cols);
        }
        let b = self.read_stored(p)?;
        Ok(alloc::vec![b; e.copies as usize])
    }

    /// Verifica tutte le copie o colonne (scrub) e ripara quelle danneggiate.
    /// Ritorna (riparate, rimaste senza riparazione, perso).
    pub fn scrub_block(&mut self, p: &BlockPtr) -> (u64, u64, bool) {
        let p = &self.eff(p);
        if p.parity > 0 {
            return match self.stripe(p, true) {
                None => {
                    self.stats.lost += 1;
                    (0, 0, true)
                }
                Some((cols, bad)) => {
                    let ok = bad.iter().filter(|&&i| self.heal(p.dvas[i], &cols[i])).count();
                    (ok as u64, (bad.len() - ok) as u64, false)
                }
            };
        }
        let mut good: Option<Vec<u8>> = None;
        let mut bad = Vec::new();
        for &d in p.dvas() {
            match self.read_at(d, p.psize as u64) {
                Some(b) if verify(p, &b) => {
                    if good.is_none() {
                        good = Some(b)
                    }
                }
                _ => bad.push(d),
            }
        }
        match good.or_else(|| self.old_copy(p)) {
            None => {
                self.stats.lost += 1;
                (0, 0, true)
            }
            Some(buf) => {
                let ok = bad.iter().filter(|&&d| self.heal(d, &buf)).count();
                (ok as u64, (bad.len() - ok) as u64, false)
            }
        }
    }

    /// Solo il prefisso in chiaro (puntatori dei figli), verificato: non servono chiavi.
    pub fn read_clear(&mut self, p: &BlockPtr) -> Result<Vec<u8>, Error> {
        let mut b = self.read_stored(p)?;
        b.truncate(p.clear as usize);
        Ok(b)
    }

    /// Legge, decifra e decomprime. Il SIV autentica anche il prefisso in chiaro.
    pub fn read(&mut self, p: &BlockPtr, crypt: Option<&Keys>) -> Result<Vec<u8>, Error> {
        let stored = self.read_stored(p)?;
        decode(p, stored, crypt)
    }

    /// Byte memorizzati senza verifica (prima copia, per la verifica in parallelo). Per le
    /// stripe ricompone le colonne di dati.
    pub fn read_unverified(&mut self, p: &BlockPtr) -> Option<Vec<u8>> {
        self.stats.reads += 1;
        self.touch_heat(p);
        let p = &self.eff(p);
        if let Some(b) = self.scia_read(p, false) {
            return Some(b);
        }
        if p.parity > 0 {
            let n = p.dva_blocks();
            let mut out = Vec::new();
            for i in 0..p.data_cols() {
                out.extend_from_slice(&self.read_at(p.dvas[i], n)?);
            }
            self.scia_put(p, &out);
            return Some(out);
        }
        let d = self.read_order(p)[0];
        if self.has_tiers() && self.tier_of(d.dev) == Tier::Fast {
            self.stats.fast_reads += 1;
        }
        let b = self.read_at(d, p.psize as u64)?;
        self.scia_put(p, &b);
        Some(b)
    }

    /// Come `read_unverified` per più blocchi: quelli vicini sullo stesso disco in un comando solo, e tutti i
    /// comandi di un disco insieme.
    pub fn read_many(&mut self, ps: &[BlockPtr]) -> Vec<Option<Vec<u8>>> {
        if let [p] = ps {
            return alloc::vec![self.read_unverified(p)];
        }
        // Tratti da leggere, e per ogni blocco dove sta: primo tratto, quanti, da che blocco, quanti blocchi.
        let mut runs: Vec<(Dva, u64)> = Vec::new();
        let mut at: Vec<(usize, usize, u64, u64)> = Vec::new();
        let mut open = false;
        // Ciò che è già in memoria, e per gli altri il puntatore se si legge da un disco lento.
        let mut here: Vec<Option<Vec<u8>>> = Vec::new();
        let mut slow: Vec<Option<BlockPtr>> = Vec::new();
        for p in ps {
            self.stats.reads += 1;
            self.touch_heat(p);
            let e = self.eff(p);
            let n = e.dva_blocks();
            here.push(None);
            slow.push(None);
            let fast = match self.scia_find(&e) {
                Some(Found::Here(b)) => {
                    at.push((0, 0, 0, 0));
                    *here.last_mut().unwrap() = Some(b);
                    continue;
                }
                Some(Found::At(d)) => Some(d),
                None => {
                    *slow.last_mut().unwrap() = self.scia.is_some().then_some(e);
                    None
                }
            };
            let n = if fast.is_some() { e.psize as u64 } else { n };
            if fast.is_none() && e.parity > 0 {
                at.push((runs.len(), e.data_cols(), 0, n));
                runs.extend(e.dvas[..e.data_cols()].iter().map(|d| (*d, n)));
                open = false;
                continue;
            }
            let d = fast.unwrap_or_else(|| self.read_order(&e)[0]);
            if self.has_tiers() && self.tier_of(d.dev) == Tier::Fast {
                self.stats.fast_reads += 1;
            }
            match runs.last_mut() {
                Some((s, len)) if open && d.dev == s.dev && d.addr == s.addr + *len && *len + n <= RUN_MAX => *len += n,
                _ => runs.push((d, n)),
            }
            let r = runs.len() - 1;
            at.push((r, 1, runs[r].1 - n, n));
            open = true;
        }
        let mut got = self.read_runs(&runs);
        let mut out = Vec::with_capacity(ps.len());
        for (i, &(r, cols, from, n)) in at.iter().enumerate() {
            if let Some(b) = here[i].take() {
                out.push(Some(b));
                continue;
            }
            let whole = cols == 1 && n == runs[r].1;
            out.push(if whole {
                got[r].take()
            } else if cols > 1 {
                got[r..r + cols].iter_mut().map(Option::take).collect::<Option<Vec<_>>>().map(|v| v.concat())
            } else if let Some(b) = &got[r] {
                Some(b[from as usize * BS..][..n as usize * BS].to_vec())
            } else {
                // Un settore rovinato nel mezzo non deve far perdere i vicini.
                self.read_unverified(&ps[i])
            });
            if let (Some(e), Some(Some(b))) = (&slow[i], out.last()) {
                if runs[r].1 * (cols as u64) < crate::scia::LONG {
                    self.scia_put(e, b);
                }
            }
        }
        out
    }

    /// Un comando per tratto, insieme quelli dello stesso disco. Ciò che non riesce si ritenta da solo.
    fn read_runs(&mut self, runs: &[(Dva, u64)]) -> Vec<Option<Vec<u8>>> {
        if !self.pile.is_empty() {
            self.send_pile();
        }
        let mut out: Vec<Option<Vec<u8>>> = runs.iter().map(|_| None).collect();
        for (d, s) in self.devs.iter_mut().enumerate() {
            let which: Vec<usize> = (0..runs.len()).filter(|&i| runs[i].0.dev as usize == d && runs[i].0.addr + runs[i].1 <= s.blocks).collect();
            let Some(dev) = s.dev.as_mut().filter(|_| which.len() > 1 && !s.failed) else { continue };
            let mut bufs: Vec<(u64, Vec<u8>)> = which.iter().map(|&i| (runs[i].0.addr, alloc::vec![0; runs[i].1 as usize * BS])).collect();
            let ok = dev.read_many(&mut bufs);
            for ((i, (_, b)), ok) in which.into_iter().zip(bufs).zip(ok) {
                out[i] = ok.then_some(b);
            }
        }
        for (o, &(d, n)) in out.iter_mut().zip(runs) {
            if o.is_none() {
                *o = self.read_at(d, n);
            }
        }
        out
    }

    // ---------- rilocazione ----------

    /// Sposta il DVA `i` del blocco sul dispositivo `to` e annota la rilocazione. La vecchia
    /// posizione va in quarantena (le transazioni precedenti restano montabili).
    pub fn move_dva(&mut self, p: &BlockPtr, i: usize, content: &[u8], to: usize) -> Result<(), Error> {
        let n = self.eff(p).dva_blocks();
        let a = self.devs[to].alloc(n).ok_or(Error::NoSpace)?;
        self.move_dva_to(p, i, content, to, a).inspect_err(|_| self.give_back(to, a, n))
    }

    /// `n` blocchi in fila sul disco `to`, vicino a dove si sta scrivendo (si guarda un tratto, non tutto).
    pub fn alloc_run(&mut self, to: usize, n: u64) -> Option<u64> {
        const REACH: u64 = 1 << 21;
        let s = &mut self.devs[to];
        let end = s.limit;
        let from = s.cursor.min(end);
        let a = s.avail.find(n, from, end.min(from + REACH)).or_else(|| s.avail.find(n, LABEL, end.min(LABEL + REACH)))?;
        s.mark_used(a, n);
        s.cursor = a + n;
        Some(a)
    }

    /// Rende blocchi appena presi e mai usati.
    pub fn give_back(&mut self, dev: usize, addr: u64, n: u64) {
        self.undo(&[Dva { dev: dev as u8, addr }], n);
    }

    /// Come `move_dva`, in blocchi già presi. Se la scrittura non riesce restano di chi chiama.
    pub fn move_dva_to(&mut self, p: &BlockPtr, i: usize, content: &[u8], to: usize, a: u64) -> Result<(), Error> {
        let e = self.eff(p);
        let n = e.dva_blocks();
        if !self.write_at(to, a, content) {
            return Err(Error::Io);
        }
        let cur = e.dvas[i];
        let new = Dva { dev: to as u8, addr: a };
        if let Some(v) = self.visit.as_mut().filter(|_| i == 0) {
            v.moved(cur, new);
        }
        let rk = (p.id(), p.birth);
        if let Some(q) = self.reshape.get_mut(&rk) {
            // Blocco rimodellato: si aggiorna il suo puntatore fisico.
            q.dvas[i] = new;
            self.reshape_dirty.insert(rk);
            self.free_raw(cur.dev, cur.addr, n, 0);
            self.stats.moved += 1;
            return Ok(());
        }
        let orig = p.dvas[i];
        let key = (orig.id(), p.birth);
        if new == orig {
            self.remap.remove(&key);
        } else {
            self.remap.insert(key, new);
        }
        self.remap_dirty.insert(key);
        self.free_raw(cur.dev, cur.addr, n, 0);
        self.stats.moved += 1;
        Ok(())
    }

    /// Dispositivo di destinazione per spostare il DVA `i`: diverso da quelli degli altri DVA
    /// del blocco se possibile, della classe voluta se possibile, con spazio.
    pub fn pick_target(&self, p: &BlockPtr, i: usize, want: Option<Tier>, exclude: usize) -> Option<usize> {
        let p = &self.eff(p);
        let n = p.dva_blocks();
        let others: Vec<u8> = p.dvas().iter().enumerate().filter(|(j, _)| *j != i).map(|(_, d)| d.dev).collect();
        let mut c: Vec<usize> = (0..self.devs.len()).filter(|&d| d != exclude && self.devs[d].usable() && self.devs[d].free > n + 8).collect();
        if let Some(t) = want {
            c.retain(|&d| self.devs[d].tier == t);
        }
        c.sort_by_key(|&d| (others.contains(&(d as u8)) as u8, u64::MAX - self.devs[d].free));
        let best = *c.first()?;
        // Le colonne di una stripe devono stare su dischi diversi; le copie lo preferiscono.
        if p.parity > 0 && others.contains(&(best as u8)) {
            return None;
        }
        Some(best)
    }

    /// Riscrive un blocco con la disposizione che i dischi utilizzabili permettono oggi (stripe
    /// più stretta, o mirror con la stessa tolleranza), senza toccare i genitori: il blocco
    /// tiene identità, byte e impronta; il nuovo puntatore va nella tabella di rimodellamento.
    pub fn reshape_block(&mut self, p: &BlockPtr) -> Result<(), Error> {
        let e = self.eff(p);
        self.reshape_to(p, Red { copies: e.copies, parity: e.parity, hot: p.kind != KIND_DATA })
    }

    /// Vero se il blocco ha già la ridondanza `red`, con copie e colonne su dischi diversi.
    pub fn has_red(&self, p: &BlockPtr, red: Red) -> bool {
        let e = self.eff(p);
        let want = if red.parity > 0 { red.parity.min(MAX_PARITY as u8) } else { red.copies.clamp(1, MAX_COPIES as u8) - 1 };
        let apart = (1..e.copies as usize).all(|i| !e.dvas[..i].iter().any(|d| d.dev == e.dvas[i].dev));
        (e.parity > 0) == (red.parity > 0) && e.tolerance() == want as usize && apart
    }

    /// Come `reshape_block`, con una ridondanza scelta (cambio di protezione di un volume).
    pub fn reshape_to(&mut self, p: &BlockPtr, red: Red) -> Result<(), Error> {
        let e = self.eff(p);
        let mut stored = self.read_stored(p)?;
        stored.truncate(p.csize as usize);
        let q = self.place(&mut Prepared { stored, ptr: e }, red)?;
        // Con poco spazio `place` può fare meno copie del chiesto: qui sarebbe una perdita di
        // protezione silenziosa. Si rinuncia e il blocco resta dov'era.
        let want = if red.parity > 0 { red.parity.min(MAX_PARITY as u8) as usize } else { red.copies.clamp(1, MAX_COPIES as u8) as usize - 1 };
        if q.tolerance() < want {
            self.undo(&q.dvas[..q.copies as usize], q.dva_blocks());
            return Err(Error::NoSpace);
        }
        if let Some(v) = self.visit.as_mut() {
            v.moved(e.dvas[0], q.dvas[0]);
        }
        for d in e.dvas() {
            self.free_raw(d.dev, d.addr, e.dva_blocks(), 0);
        }
        for d in p.dvas() {
            let k = (d.id(), p.birth);
            if self.remap.remove(&k).is_some() {
                self.remap_dirty.insert(k);
            }
        }
        let key = (p.id(), p.birth);
        self.reshape.insert(key, q);
        self.reshape_dirty.insert(key);
        self.stats.moved += 1;
        Ok(())
    }

    // ---------- space map ----------

    fn chunk_bytes(&self, d: usize, c: usize) -> Vec<u8> {
        let s = &self.devs[d];
        s.avail.page_without(c, &s.held).iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn write_raw(&mut self, d: usize, addr: u64, buf: &[u8]) -> Result<(), Error> {
        if self.write_at(d, addr, buf) { Ok(()) } else { Err(Error::Io) }
    }

    /// Riscrive in copy-on-write le parti della space map cambiate. Le nuove posizioni allocate
    /// cambiano a loro volta la bitmap: si itera fino al punto fisso, poi si scrive.
    fn commit_spacemap(&mut self, d: usize) -> Result<(), Error> {
        if !self.devs[d].alive() || self.devs[d].mapping {
            return Ok(());
        }
        let mut moved_c: BTreeSet<usize> = BTreeSet::new();
        let mut moved_i: BTreeSet<usize> = BTreeSet::new();
        let mut moved_top = false;
        let old_txg = self.txg.wrapping_sub(1);
        loop {
            let mut changed = false;
            let dirty: Vec<u64> = self.devs[d].dirty.iter().copied().collect();
            for c in dirty {
                let c = c as usize;
                if moved_c.insert(c) {
                    let a = self.devs[d].alloc(1).ok_or(Error::NoSpace)?;
                    let old = self.devs[d].chunks[c].0;
                    self.devs[d].chunks[c].0 = a;
                    if old != 0 {
                        self.free_raw(d as u8, old, 1, old_txg);
                    }
                    changed = true;
                }
            }
            let want_i: BTreeSet<usize> = moved_c.iter().map(|c| c / IDX_FAN).collect();
            for i in want_i {
                if moved_i.insert(i) {
                    let a = self.devs[d].alloc(1).ok_or(Error::NoSpace)?;
                    let old = self.devs[d].idx[i].0;
                    self.devs[d].idx[i].0 = a;
                    if old != 0 {
                        self.free_raw(d as u8, old, 1, old_txg);
                    }
                    changed = true;
                }
            }
            if !moved_top && !moved_i.is_empty() {
                moved_top = true;
                let a = self.devs[d].alloc(1).ok_or(Error::NoSpace)?;
                let old = self.devs[d].top.0;
                self.devs[d].top.0 = a;
                if old != 0 {
                    self.free_raw(d as u8, old, 1, old_txg);
                }
                changed = true;
            }
            if !changed {
                break;
            }
        }
        self.devs[d].dirty.clear();
        for &c in &moved_c {
            let b = self.chunk_bytes(d, c);
            self.devs[d].chunks[c].1 = blake3::hash(&b);
            let a = self.devs[d].chunks[c].0;
            self.write_raw(d, a, &b)?;
        }
        for &i in &moved_i {
            let mut w = W::new();
            let lo = i * IDX_FAN;
            let hi = (lo + IDX_FAN).min(self.devs[d].chunks.len());
            for c in lo..hi {
                let (a, h) = self.devs[d].chunks[c];
                w.u64(a).bytes(&h);
            }
            w.0.resize(BS, 0);
            self.devs[d].idx[i].1 = blake3::hash(&w.0);
            let a = self.devs[d].idx[i].0;
            self.write_raw(d, a, &w.0)?;
        }
        if moved_top {
            let mut w = W::new();
            for &(a, h) in &self.devs[d].idx {
                w.u64(a).bytes(&h);
            }
            w.0.resize(BS, 0);
            self.devs[d].top.1 = blake3::hash(&w.0);
            let a = self.devs[d].top.0;
            self.write_raw(d, a, &w.0)?;
        }
        Ok(())
    }

    fn read_verified(&mut self, d: usize, addr: u64, sum: &[u8; 32]) -> Result<Vec<u8>, Error> {
        let n = self.devs[d].blocks;
        if addr < LABEL || addr >= n - LABEL {
            return Err(Error::Corrupt);
        }
        let mut b = alloc::vec![0u8; BS];
        self.devs[d].dev.as_mut().ok_or(Error::Io)?.read(addr, &mut b).map_err(|_| Error::Io)?;
        if blake3::hash(&b) != *sum {
            return Err(Error::Corrupt);
        }
        Ok(b)
    }

    /// Carica la space map di un dispositivo dal superblocco. Errore: va ricostruita.
    pub fn load_spacemap(&mut self, d: usize, top: (u64, [u8; 32])) -> Result<(), Error> {
        let tb = self.read_verified(d, top.0, &top.1)?;
        let nidx = self.devs[d].idx.len();
        let mut r = R::new(&tb);
        let mut idx = Vec::new();
        for _ in 0..nidx {
            idx.push((r.u64()?, r.arr::<32>()?));
        }
        let nch = self.devs[d].chunks.len();
        let mut chunks = Vec::new();
        for (i, (a, h)) in idx.iter().enumerate() {
            let ib = self.read_verified(d, *a, h)?;
            let mut r = R::new(&ib);
            let lo = i * IDX_FAN;
            for _ in lo..(lo + IDX_FAN).min(nch) {
                chunks.push((r.u64()?, r.arr::<32>()?));
            }
        }
        let mut map = Bitmap::new(self.devs[d].blocks);
        for (c, (a, h)) in chunks.iter().enumerate() {
            let cb = self.read_verified(d, *a, h)?;
            map.load(c, &core::array::from_fn(|i| u64::from_le_bytes(cb[i * 8..i * 8 + 8].try_into().unwrap())));
        }
        let s = &mut self.devs[d];
        s.free = s.blocks - map.ones(s.blocks);
        (s.avail, s.held) = (map, Bitmap::new(s.blocks));
        s.idx = idx;
        s.chunks = chunks;
        s.top = top;
        s.dirty.clear();
        Ok(())
    }

    /// Sostituisce la bitmap di un dispositivo con l'insieme dei blocchi raggiungibili
    /// (ricostruzione dopo space map persa o disco sostituito).
    pub fn rebuild_spacemap(&mut self, d: usize, used: &Bitmap) {
        let b = self.devs[d].blocks;
        self.rebuild_spacemap_sized(d, used, b);
    }

    /// Come `rebuild_spacemap`, cambiando anche la taglia usata del dispositivo (resize).
    pub fn rebuild_spacemap_sized(&mut self, d: usize, used: &Bitmap, blocks: u64) {
        // I blocchi in quarantena di questo disco diventano liberi subito: le voci vecchie
        // non devono più toccare (né mandare in TRIM) blocchi che verranno riallocati.
        self.pending_free.retain(|x| x.0 as usize != d);
        for (_, l) in self.quarantine.iter_mut() {
            l.retain(|x| x.0 as usize != d);
        }
        let s = &mut self.devs[d];
        let guid = s.guid;
        let (tier, wear, failed, sole, just) = (s.tier, s.wear, s.failed, s.sole, s.just_failed);
        let (leaving, spare, rebuilding, partial, scia) = (s.leaving, s.spare, s.rebuilding, s.partial, s.scia);
        let (dev, old, errs) = (s.dev.take(), core::mem::take(&mut s.old), s.read_errs);
        *s = DevSlot::new(dev, blocks, guid);
        (s.old, s.read_errs) = (old, errs);
        (s.tier, s.wear) = (tier, wear);
        s.failed = failed;
        s.sole = sole;
        s.just_failed = just;
        s.leaving = leaving;
        s.spare = spare;
        s.rebuilding = rebuilding;
        s.partial = partial;
        if scia {
            s.lend();
        }
        let lim = used.bits().min(blocks - LABEL);
        for i in LABEL..lim {
            if used.get(i) {
                s.mark_used(i, 1);
            }
        }
        let nch = s.chunks.len() as u64;
        s.dirty = (0..nch).collect();
    }

    // ---------- superblocchi e commit ----------

    fn sb_lbas(blocks: u64, txg: u64) -> [u64; 2] {
        let s = txg % RING;
        [2 + s, blocks - 2 - s]
    }

    fn encode_sb(&self, meta: &BlockPtr, me: usize) -> Vec<u8> {
        let mut w = W::new();
        w.bytes(MAGIC).u32(VERSION).u64(self.txg).bytes(&self.guid).u8(self.devs.len() as u8).u8(me as u8);
        meta.encode(&mut w);
        for s in &self.devs {
            w.u64(s.blocks).bytes(&s.guid).u64(s.top.0).bytes(&s.top.1).u8(s.tier as u8);
            // Un disco tolto vale sempre 1: così lo leggono anche le versioni senza gli altri segni.
            w.u8(if s.removed { 1 } else { (s.spare as u8) << 1 | (s.rebuilding as u8) << 2 | (s.partial as u8) << 3 | (s.leaving as u8) << 4 | (s.scia as u8) << 5 });
        }
        // Chi non conosce il registro lo ignora: perde solo i salvataggi dopo l'ultima transazione.
        if let Some(l) = &self.log {
            l.enc(&mut w);
        }
        w.0.resize(BS - 32, 0);
        #[cfg(feature = "guasti")]
        crate::guasti::apply(crate::guasti::SUPER, 0, &mut w.0);
        let h = blake3::hash(&w.0);
        w.bytes(&h);
        w.0
    }

    pub fn decode_sb(b: &[u8]) -> Option<(SuperBlock, usize)> {
        if b.len() < BS || &b[..8] != MAGIC || blake3::hash(&b[..BS - 32]) != b[BS - 32..BS] {
            return None;
        }
        let mut r = R::new(&b[8..]);
        if r.u32().ok()? != VERSION {
            return None;
        }
        let txg = r.u64().ok()?;
        let guid = r.arr::<16>().ok()?;
        let n = r.u8().ok()? as usize;
        let me = r.u8().ok()? as usize;
        let meta = BlockPtr::decode(&mut r).ok()?;
        let mut devs = Vec::new();
        for _ in 0..n.min(MAX_DEVS) {
            let (blocks, guid, top) = (r.u64().ok()?, r.arr::<16>().ok()?, (r.u64().ok()?, r.arr::<32>().ok()?));
            if blocks < 2 * LABEL + 8 || blocks > DEV_MAX {
                return None;
            }
            let tier = if r.u8().ok()? == 1 { Tier::Slow } else { Tier::Fast };
            let f = r.u8().ok()?;
            devs.push(SbDev { blocks, guid, top, tier, removed: f & 1 != 0, spare: f & 2 != 0, scia: f & 34 == 34, rebuilding: f & 4 != 0, partial: f & 8 != 0, leaving: f & 16 != 0 });
        }
        let log = crate::log::Log::dec(&mut r);
        Some((SuperBlock { txg, guid, meta, devs, log }, me))
    }

    /// Tutti i superblocchi validi di un dispositivo.
    pub fn scan_sbs(dev: &mut dyn BlockDevice) -> Vec<(SuperBlock, usize)> {
        let n = dev.blocks();
        let mut out = Vec::new();
        if n < 2 * LABEL + 8 {
            return out;
        }
        for s in 0..RING {
            for lba in Self::sb_lbas(n, s) {
                let mut b = alloc::vec![0u8; BS];
                if dev.read(lba, &mut b).is_ok() {
                    if let Some(sb) = Self::decode_sb(&b) {
                        out.push(sb);
                    }
                }
            }
        }
        out
    }

    /// Chiude la transazione: space map, barriera, superblocco su ogni dispositivo, barriera.
    /// Il superblocco è l'unico punto di commit: prima di lui niente è visibile al montaggio.
    pub fn commit(&mut self, meta: &BlockPtr) -> Result<(), Error> {
        self.settle()?;
        for d in 0..self.devs.len() {
            match self.commit_spacemap(d) {
                // Il disco è appena stato messo fuori: gli altri vanno avanti.
                Err(Error::Io) if self.devs[d].failed => {
                    self.devs[d].top = (0, [0; 32]);
                }
                r => r?,
            }
        }
        let mut ok = 0;
        for d in 0..self.devs.len() {
            if self.devs[d].alive() {
                if self.devs[d].dev.as_mut().map_or(false, |dv| dv.flush().is_ok()) {
                    // La scorta non ha dati, un disco senza mappa non ne ha di nuovi: da soli non
                    // rendono sicuro niente.
                    ok += (self.devs[d].active() && !self.devs[d].mapping) as u32;
                } else {
                    // Ciò che era nella sua cache può essere perso: non si ritenta (la seconda
                    // barriera può riuscire a vuoto), il disco va fuori.
                    self.fail(d);
                }
            }
        }
        if ok == 0 {
            return Err(Error::Io);
        }
        // Due dischi usciti insieme possono superare la tolleranza di blocchi appena scritti.
        let mut lost = self.devs.iter().filter(|s| s.just_failed && !s.spare).count() > 1;
        for s in self.devs.iter_mut() {
            lost |= core::mem::take(&mut s.sole) && s.just_failed;
            s.just_failed = false;
        }
        self.next_log();
        let sbs: Vec<Vec<u8>> = (0..self.devs.len()).map(|i| self.encode_sb(meta, i)).collect();
        // Il commit vale solo se almeno un dispositivo ha scritto e reso persistente il
        // superblocco. Dopo un errore qui lo stato in memoria non è affidabile: rimontare.
        let mut durable = 0;
        let mut dead = Vec::new();
        for (d, (s, sb)) in self.devs.iter_mut().zip(sbs).enumerate() {
            let blocks = s.blocks;
            if !s.alive() {
                continue;
            }
            if let Some(dev) = s.dev.as_mut() {
                let mut w = 0;
                for lba in Self::sb_lbas(blocks, self.txg) {
                    if dev.write(lba, &sb).is_ok() {
                        w += 1;
                    }
                }
                if w > 0 && dev.flush().is_ok() {
                    durable += (!s.spare && !s.mapping) as u32;
                } else {
                    dead.push(d);
                }
            }
        }
        if durable == 0 {
            return Err(Error::Io);
        }
        // I dati di questi erano già al sicuro (prima barriera): escono dalla prossima transazione.
        for d in dead {
            self.fail(d);
        }
        let freed = core::mem::take(&mut self.pending_free);
        self.quarantine.push_back((self.txg, freed));
        while let Some((t, _)) = self.quarantine.front() {
            if *t + QUARANTINE > self.txg {
                break;
            }
            let (_, list) = self.quarantine.pop_front().unwrap();
            for (d, a, n) in list {
                if let Some(s) = self.devs.get_mut(d as usize) {
                    s.avail_free(a, n);
                }
                // Il blocco non serve più a nessuna transazione montabile: TRIM, ma solo dei
                // blocchi ancora liberi (mai cancellare un blocco riallocato nel frattempo).
                self.discard_free(d, a, n);
            }
        }
        self.txg += 1;
        // Blocchi di questa transazione che stavano solo su un disco uscito prima della barriera: la
        // transazione è chiusa e coerente, ma chi ha salvato deve sapere che non tutto c'è.
        if lost { Err(Error::Io) } else { Ok(()) }
    }

    /// Spazio (liberi, totali) in blocchi su tutti i dispositivi presenti.
    pub fn space(&self) -> (u64, u64) {
        self.devs.iter().filter(|s| s.active() && !s.leaving && !s.mapping).fold((0, 0), |(f, t), s| (f + s.free, t + s.blocks))
    }

    /// Dischi su cui si scrive.
    pub fn targets(&self) -> usize {
        self.devs.iter().filter(|d| d.active() && !d.leaving).count()
    }

    /// Blocchi occupati dalla space map (per la marcatura nel GC e nella verifica).
    pub fn spacemap_blocks(&self, d: usize) -> Vec<u64> {
        let s = &self.devs[d];
        let mut v: Vec<u64> = s.chunks.iter().chain(s.idx.iter()).map(|x| x.0).filter(|&a| a != 0).collect();
        if s.top.0 != 0 {
            v.push(s.top.0);
        }
        v
    }

    /// Libera i blocchi del disco `d` occupati e non segnati in `marks`. Ritorna quanti.
    pub fn free_unmarked(&mut self, d: usize, marks: &Bitmap) -> u64 {
        // Non passano da `free`.
        self.hot.clear();
        let (mut n, end) = (0, self.devs[d].blocks - LABEL);
        for a in LABEL..end {
            if self.devs[d].is_used(a) && !marks.get(a) {
                if let Some(v) = self.visit.as_mut() {
                    v.forget(Dva { dev: d as u8, addr: a });
                }
                self.free_raw(d as u8, a, 1, 0);
                n += 1;
            }
        }
        n
    }

    /// Blocchi liberati in questa txg o in quarantena (non riusabili, ma già liberi su disco).
    pub fn in_flight_frees(&self) -> BTreeMap<u8, Vec<(u64, u64)>> {
        let mut m: BTreeMap<u8, Vec<(u64, u64)>> = BTreeMap::new();
        for (d, a, n) in self.pending_free.iter().chain(self.quarantine.iter().flat_map(|(_, l)| l.iter())) {
            m.entry(*d).or_default().push((*a, *n));
        }
        m
    }

    /// Per ogni disco su cui si scrive, quanti pezzi di `n` blocchi contigui ci stanno (almeno
    /// fino a `max`). Finché le mappe non cambiano non si riguardano.
    pub fn runs<T>(&self, n: u64, max: u64, f: impl Fn(&[u64]) -> T) -> T {
        let now = (self.txg, self.space().0);
        let mut c = self.runs.borrow_mut();
        if c.0 != now {
            *c = (now, BTreeMap::new());
        }
        let e = c.1.entry(n).or_default();
        if e.0 < max {
            // Il tetto cresce un po' a ogni scrittura: si conta più in là, per non rifarlo ogni volta.
            let max = max.next_power_of_two().max(1024);
            *e = (max, self.devs.iter().filter(|s| s.usable()).map(|s| s.runs(n, max)).collect());
        }
        f(&e.1)
    }

    /// Quanti blocchi tornano liberi chiudendo qualche transazione.
    pub fn in_flight(&self) -> u64 {
        self.pending_free.iter().chain(self.quarantine.iter().flat_map(|q| q.1.iter())).map(|f| f.2).sum()
    }

    /// Comincia (o ricomincia) a rifare la mappa del disco `d` dalla visita degli alberi.
    pub fn start_map(&mut self, d: usize) {
        self.mark_all_spacemap_dirty(d);
        let s = &mut self.devs[d];
        (s.avail, s.held) = (Bitmap::new(s.blocks), Bitmap::new(s.blocks));
        (s.free, s.cursor, s.partial, s.mapping) = (s.blocks, LABEL, false, true);
        s.mark_used(0, LABEL);
        s.mark_used(s.blocks - LABEL, LABEL);
    }

    /// Il blocco `p` è raggiungibile: i suoi posti entrano nelle mappe da rifare.
    pub fn map(&mut self, p: &BlockPtr) {
        if self.devs.iter().any(|s| s.mapping) {
            let e = self.eff(p);
            for l in e.dvas() {
                if let Some(s) = self.devs.get_mut(l.dev as usize).filter(|s| s.mapping) {
                    s.mark_used(l.addr, e.dva_blocks());
                }
            }
        }
    }

    /// La visita ha visto tutto: le mappe sono complete e sui loro dischi si può scrivere.
    pub fn finish_maps(&mut self) {
        // I blocchi liberati da poco servono ancora alle transazioni precedenti.
        let held: Vec<(u8, u64, u64)> = self.quarantine.iter().flat_map(|q| q.1.iter()).chain(&self.pending_free).copied().collect();
        for (d, a, n) in held {
            if let Some(s) = self.devs.get_mut(d as usize).filter(|s| s.mapping) {
                for i in a..(a + n).min(s.blocks) {
                    if !s.avail.get(i) {
                        s.avail.set(i, true);
                        s.held.set(i, true);
                        s.free -= 1;
                    }
                }
            }
        }
        for d in 0..self.devs.len() {
            if core::mem::take(&mut self.devs[d].mapping) {
                self.mark_all_spacemap_dirty(d);
            }
        }
    }

    pub fn mark_all_spacemap_dirty(&mut self, d: usize) {
        let s = &mut self.devs[d];
        s.size_map();
        let nch = s.chunks.len() as u64;
        s.top = (0, [0; 32]);
        s.dirty = (0..nch).collect();
    }
}

impl Io {
    /// Verifica la space map senza caricarla.
    pub fn load_spacemap_check(&mut self, d: usize, top: (u64, [u8; 32])) -> Result<(), Error> {
        let tb = self.read_verified(d, top.0, &top.1)?;
        let mut r = R::new(&tb);
        let nidx = self.devs[d].idx.len();
        let nch = self.devs[d].chunks.len();
        for i in 0..nidx {
            let (a, h) = (r.u64()?, r.arr::<32>()?);
            let ib = self.read_verified(d, a, &h)?;
            let mut rr = R::new(&ib);
            let lo = i * IDX_FAN;
            for _ in lo..(lo + IDX_FAN).min(nch) {
                let (ca, ch) = (rr.u64()?, rr.arr::<32>()?);
                self.read_verified(d, ca, &ch)?;
            }
        }
        Ok(())
    }

    /// Dopo un riavvolgimento: cancella i superblocchi delle transazioni scartate, così un
    /// montaggio futuro non può tornare su una linea temporale abbandonata.
    pub fn forget_newer(&mut self, txg: u64) {
        for s in self.devs.iter_mut() {
            let blocks = s.blocks;
            if let Some(dev) = s.dev.as_mut() {
                for slot in 0..RING {
                    for lba in Self::sb_lbas(blocks, slot) {
                        let mut b = alloc::vec![0u8; BS];
                        if dev.read(lba, &mut b).is_ok() {
                            if let Some(sb) = Self::decode_sb(&b) {
                                if sb.0.txg > txg {
                                    let _ = dev.write(lba, &alloc::vec![0u8; BS]);
                                }
                            }
                        }
                    }
                }
                let _ = dev.flush();
            }
        }
    }

    pub fn into_devs(self) -> Vec<Option<Box<dyn BlockDevice>>> {
        self.devs.into_iter().map(|s| s.dev).collect()
    }

    pub fn add_device(&mut self, dev: Box<dyn BlockDevice>, guid: [u8; 16], tier: Tier) -> usize {
        let b = dev.blocks();
        let mut s = DevSlot::new(Some(dev), b, guid);
        s.tier = tier;
        // Il posto di un disco tolto si riusa: nessun blocco vivo ci sta più, e i puntatori vecchi
        // si distinguono dai nuovi per la nascita, come quando si riusa un indirizzo.
        if let Some(i) = self.devs.iter().position(|d| d.removed) {
            self.pending_free.retain(|x| x.0 as usize != i);
            for (_, l) in self.quarantine.iter_mut() {
                l.retain(|x| x.0 as usize != i);
            }
            self.devs[i] = s;
            return i;
        }
        self.devs.push(s);
        self.devs.len() - 1
    }
}

/// Le colonne di dati ci sono tutte e l'impronta torna.
fn stripe_ok(p: &BlockPtr, cols: &[Option<Vec<u8>>]) -> bool {
    let mut h = blake3::Hasher::new();
    let mut left = p.csize as usize;
    for c in &cols[..p.data_cols()] {
        let Some(c) = c else { return false };
        let t = left.min(c.len());
        h.update(&c[..t]);
        left -= t;
    }
    h.finalize() == p.sum
}

/// Colonne corrette di una stripe da quelle lette, o `None` se non bastano.
fn solve(p: &BlockPtr, cols: &[Option<Vec<u8>>]) -> Option<Vec<Vec<u8>>> {
    let (k, m) = (p.data_cols(), p.parity as usize);
    let erased: Vec<usize> = (0..k + m).filter(|&i| cols[i].is_none()).collect();
    if erased.len() > m {
        return None;
    }
    let present: Vec<usize> = (0..k + m).filter(|&i| cols[i].is_some()).collect();
    // Ricostruzione combinatoria: si prova a considerare guaste 0, 1, ... colonne in più
    // finché l'impronta torna (la checksum dice quale colonna mente, come RAIDZ).
    for extra in 0..=(m - erased.len()) {
        let mut sets = Vec::new();
        combos(&present, extra, &mut sets, &mut Vec::new(), 0);
        for s in sets {
            let mut t = cols.to_vec();
            for &i in &s {
                t[i] = None;
            }
            if !rs::reconstruct(&mut t, k, m) || !stripe_ok(p, &t) {
                continue;
            }
            // Forma canonica: dati veri, riempimento a zero, parità ricalcolata.
            let mut data: Vec<u8> = t[..k].iter().flat_map(|c| c.as_ref().unwrap().iter().copied()).collect();
            data[p.csize as usize..].fill(0);
            let dcols: Vec<&[u8]> = data.chunks(p.dva_blocks() as usize * BS).collect();
            let par = rs::encode(&dcols, m);
            return Some(dcols.iter().map(|c| c.to_vec()).chain(par).collect());
        }
    }
    None
}
