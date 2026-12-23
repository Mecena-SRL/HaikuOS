//! Scrittura: file nuovi o riscritti, cartelle, nomi, cancellazioni.
//!
//! Ordine di ogni operazione, con uno svuotamento della cache del disco tra un passo e l'altro:
//! volume segnato «aperto», dati in cluster liberi, tabella dei cluster, voce di cartella, cluster
//! vecchi liberati, volume segnato «chiuso». Una chiavetta tolta a metà ha il file di prima o quello
//! nuovo, al più dei cluster persi; mai un file mischiato.
//! Un volume lasciato aperto da qualcun altro si controlla tutto prima di scriverci (`check`).

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Range;

use crate::vol::{gather, Root};
use crate::{dir, le16, le32, le64, BlocksMut, Date, Disk, Entry, Error, Kind, Volume};

const FAT_READONLY: u8 = 0x01;
const ATTR_DIR: u8 = 0x10;
const ATTR_FILE: u8 = 0x20;

/// Un volume aperto anche in scrittura. Vale finché scrive solo lui.
pub struct Rw {
    pub v: Volume,
    /// Un bit per cluster occupato, dal cluster 2 (come la mappa di exFAT).
    used: Vec<u8>,
    free: u32,
    /// Da dove cercare i prossimi cluster.
    hint: u32,
    /// exFAT: dove sta la mappa, e la tabella delle maiuscole.
    map: Vec<(u64, u64)>,
    upper: Vec<u16>,
}

/// Una cartella trovata lungo un percorso.
struct Dir {
    e: Entry,
    runs: Vec<(u64, u64)>,
    raw: Vec<u8>,
    /// Posto sul disco della sua voce nella cartella sopra (exFAT ci scrive la dimensione).
    own: Option<(Vec<(u64, u64)>, Range<usize>)>,
}

impl Dir {
    /// Le voci, coi loro posti.
    fn slots(&self, ex: bool) -> Vec<(Range<usize>, Entry)> {
        if ex { dir::ex_slots(&self.raw) } else { dir::fat_slots(&self.raw) }
    }
}

/// Scrive `data` dal byte `at` di una fila di tratti.
fn scatter<B: BlocksMut>(d: &mut Disk<B>, runs: &[(u64, u64)], mut at: u64, mut data: &[u8]) -> Result<(), Error> {
    for &(off, len) in runs {
        if data.is_empty() {
            break;
        }
        if at >= len {
            at -= len;
            continue;
        }
        let n = ((len - at) as usize).min(data.len());
        d.write_at(off + at, &data[..n])?;
        data = &data[n..];
        at = 0;
    }
    if data.is_empty() { Ok(()) } else { Err(Error::Corrupt) }
}

impl Volume {
    /// Apre il volume anche in scrittura. `Corrupt` se non è in ordine: allora si può solo leggere.
    pub fn writable<B: BlocksMut>(self, d: &mut Disk<B>) -> Result<Rw, Error> {
        let mut rw = Rw { v: self, used: alloc::vec![0; self.clusters.div_ceil(8) as usize], free: 0, hint: 0, map: Vec::new(), upper: Vec::new() };
        if self.kind == Kind::ExFat {
            rw.load_exfat(d)?;
        } else {
            rw.load_fat(d)?;
        }
        rw.free = (0..self.clusters).filter(|&k| !rw.is_used(k)).count() as u32;
        // FAT12 non ha un segno di chiusura: si controlla sempre (è piccolo).
        if self.kind == Kind::Fat12 || rw.dirty(d)? {
            rw.check(d)?;
        }
        Ok(rw)
    }
}

impl Rw {
    fn ex(&self) -> bool {
        self.v.kind == Kind::ExFat
    }

    /// `k` = cluster meno 2.
    fn is_used(&self, k: u32) -> bool {
        self.used[k as usize / 8] >> (k % 8) & 1 != 0
    }

    pub fn free_bytes(&self) -> u64 {
        self.free as u64 * self.v.cluster
    }

    fn load_fat<B: BlocksMut>(&mut self, d: &mut Disk<B>) -> Result<(), Error> {
        let n = self.v.clusters;
        if self.v.kind == Kind::Fat12 {
            for c in 2..n + 2 {
                let mut b = [0u8; 2];
                d.read_at(self.v.fat + c as u64 * 3 / 2, &mut b)?;
                let v = le16(&b, 0);
                if (if c & 1 != 0 { v >> 4 } else { v & 0xFFF }) != 0 {
                    self.used[(c - 2) as usize / 8] |= 1 << ((c - 2) % 8);
                }
            }
            return Ok(());
        }
        let w = if self.v.kind == Kind::Fat16 { 2 } else { 4 };
        let mut buf = alloc::vec![0u8; 65536];
        let (mut c, end) = (2u32, n + 2);
        while c < end {
            let k = ((end - c) as usize).min(buf.len() / w);
            d.read_at(self.v.fat + c as u64 * w as u64, &mut buf[..k * w])?;
            for (i, e) in buf[..k * w].chunks_exact(w).enumerate() {
                let v = if w == 2 { le16(e, 0) as u32 } else { le32(e, 0) & 0x0FFF_FFFF };
                if v != 0 {
                    let x = c as usize - 2 + i;
                    self.used[x / 8] |= 1 << (x % 8);
                }
            }
            c += k as u32;
        }
        Ok(())
    }

    fn load_exfat<B: BlocksMut>(&mut self, d: &mut Disk<B>) -> Result<(), Error> {
        let runs = self.v.dir_runs(d, &self.v.root())?;
        let raw = gather(d, &runs)?;
        let find = |k: u8| raw.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[0] == k).ok_or(Error::Corrupt);
        let file = |e: &[u8]| Entry { name: String::new(), is_dir: false, hidden: false, size: le64(e, 24), modified: None, first: le32(e, 20), contiguous: false, valid: 0 };
        // Mappa dei cluster.
        let e = file(find(0x81)?);
        if e.size != self.v.clusters.div_ceil(8) as u64 {
            return Err(Error::Corrupt);
        }
        for c in self.v.chain(d, &e)? {
            self.v.push(&mut self.map, c)?;
        }
        if self.map.iter().map(|r| r.1).sum::<u64>() < e.size {
            return Err(Error::Corrupt);
        }
        self.used = gather(d, &self.map)?;
        self.used.truncate(e.size as usize);
        // Tabella delle maiuscole: senza, i nomi non si confrontano come fa Windows.
        let t = find(0x82)?;
        let (e, want) = (file(t), le32(t, 4));
        if e.size > 128 << 10 || e.size % 2 != 0 {
            return Err(Error::Corrupt);
        }
        let mut runs = Vec::new();
        for c in self.v.chain(d, &e)? {
            self.v.push(&mut runs, c)?;
        }
        let mut b = gather(d, &runs)?;
        if b.len() < e.size as usize {
            return Err(Error::Corrupt);
        }
        b.truncate(e.size as usize);
        if b.iter().fold(0u32, |s, &x| s.rotate_right(1).wrapping_add(x as u32)) != want {
            return Err(Error::Corrupt);
        }
        let mut u = b.chunks_exact(2).map(|x| le16(x, 0));
        while let Some(x) = u.next() {
            match x {
                // 0xFFFF e un numero: tanti caratteri uguali a sé stessi.
                0xFFFF => {
                    let n = u.next().unwrap_or(0) as usize;
                    let at = self.upper.len();
                    self.upper.extend((at..(at + n).min(65536)).map(|c| c as u16));
                }
                _ => self.upper.push(x),
            }
            if self.upper.len() > 65536 {
                return Err(Error::Corrupt);
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ stato del volume

    /// Il volume è stato lasciato aperto, o ha avuto errori.
    fn dirty<B: BlocksMut>(&self, d: &mut Disk<B>) -> Result<bool, Error> {
        let mut b = [0u8; 4];
        Ok(match self.v.kind {
            Kind::ExFat => {
                d.read_at(self.v.base + 106, &mut b[..2])?;
                le16(&b, 0) & 6 != 0
            }
            Kind::Fat12 => true,
            Kind::Fat16 => {
                d.read_at(self.v.base + 0x25, &mut b[..1])?;
                let boot = b[0] & 3 != 0; // il segno di Linux e di Windows NT
                d.read_at(self.v.fat + 2, &mut b[..2])?;
                boot || le16(&b, 0) & 0xC000 != 0xC000
            }
            Kind::Fat32 => {
                d.read_at(self.v.base + 0x41, &mut b[..1])?;
                let boot = b[0] & 3 != 0;
                d.read_at(self.v.fat + 4, &mut b)?;
                boot || le32(&b, 0) & 0x0C00_0000 != 0x0C00_0000
            }
        })
    }

    /// Segna il volume aperto (prima di cambiarlo) o chiuso.
    fn mark<B: BlocksMut>(&self, d: &mut Disk<B>, open: bool) -> Result<(), Error> {
        let set = |b: &mut u8, bit: u8, on: bool| *b = *b & !bit | if on { bit } else { 0 };
        let mut b = [0u8; 1];
        match self.v.kind {
            Kind::ExFat => {
                d.read_at(self.v.base + 106, &mut b)?;
                set(&mut b[0], 2, open);
                d.write_at(self.v.base + 106, &b)?;
            }
            Kind::Fat12 => {}
            k => {
                // Bit 15 (FAT16) o 27 (FAT32) della voce 1, in ogni copia: acceso = chiuso.
                let (at, bit) = if k == Kind::Fat16 { (3, 0x80) } else { (7, 0x08) };
                for i in 0..self.v.copies {
                    let at = self.v.fat + i * self.v.fat_len + at;
                    d.read_at(at, &mut b)?;
                    set(&mut b[0], bit, !open);
                    d.write_at(at, &b)?;
                }
                // Il segno nel settore di avvio lo toglie chi ha controllato il volume (`check`).
                if !open {
                    let at = self.v.base + if k == Kind::Fat16 { 0x25 } else { 0x41 };
                    d.read_at(at, &mut b)?;
                    if b[0] & 1 != 0 {
                        set(&mut b[0], 1, false);
                        d.write_at(at, &b)?;
                    }
                }
            }
        }
        d.blocks.flush()
    }

    /// Un'operazione intera tra l'apertura e la chiusura del volume. Se fallisce per lo spazio o il
    /// nome il volume è com'era e si chiude; dopo un errore del disco resta segnato aperto.
    fn change<B: BlocksMut, T>(&mut self, d: &mut Disk<B>, f: impl FnOnce(&mut Self, &mut Disk<B>) -> Result<T, Error>) -> Result<T, Error> {
        self.mark(d, true)?;
        let r = f(self, d);
        if matches!(r, Err(Error::Io | Error::Corrupt)) {
            return r;
        }
        d.blocks.flush()?;
        if self.v.info != 0 {
            let mut b = [0u8; 512];
            d.read_at(self.v.info, &mut b)?;
            if le32(&b, 0) == 0x4161_5252 && le32(&b, 484) == 0x6141_7272 {
                b[488..492].copy_from_slice(&self.free.to_le_bytes());
                b[492..496].copy_from_slice(&(self.hint + 2).to_le_bytes());
                d.write_at(self.v.info, &b)?;
            }
        }
        self.mark(d, false)?;
        r
    }

    /// Controlla il volume: ogni file e cartella ha i suoi cluster, segnati occupati e di uno solo.
    /// I cluster persi (occupati da nessuno) non danno fastidio e restano.
    pub fn check<B: BlocksMut>(&self, d: &mut Disk<B>) -> Result<(), Error> {
        let mut seen = alloc::vec![0u8; self.used.len()];
        let mut todo = alloc::vec![(self.v.root(), 0u8)];
        while let Some((e, depth)) = todo.pop() {
            let chain = self.v.chain(d, &e)?;
            if !e.is_dir && (chain.len() as u64 * self.v.cluster) < e.size || depth > 64 {
                return Err(Error::Corrupt);
            }
            for c in chain {
                let k = c - 2;
                let (i, bit) = (k as usize / 8, 1 << (k % 8));
                if seen[i] & bit != 0 || !self.is_used(k) {
                    return Err(Error::Corrupt);
                }
                seen[i] |= bit;
            }
            if e.is_dir {
                todo.extend(self.v.list(d, &e)?.into_iter().map(|x| (x, depth + 1)));
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ cluster

    /// Sceglie `n` cluster liberi, di fila se si può, senza ancora segnarli.
    fn pick(&self, n: usize) -> Result<Vec<u32>, Error> {
        if n > self.free as usize {
            return Err(Error::NoSpace);
        }
        let total = self.v.clusters;
        let (mut run, mut some) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for i in 0..total {
            let k = (self.hint + i) % total;
            if self.is_used(k) || k == 0 {
                run.clear();
            }
            if !self.is_used(k) {
                run.push(k + 2);
                if some.len() < n {
                    some.push(k + 2);
                }
            }
            if run.len() == n {
                return Ok(run);
            }
        }
        some.sort_unstable();
        Ok(some)
    }

    fn flag(&mut self, chain: &[u32], on: bool) {
        for &c in chain {
            let k = c as usize - 2;
            let was = self.used[k / 8] >> (k % 8) & 1 != 0;
            if on != was {
                self.used[k / 8] ^= 1 << (k % 8);
                if on { self.free -= 1 } else { self.free += 1 }
            }
        }
        if let (true, Some(&c)) = (on, chain.last()) {
            self.hint = (c - 1) % self.v.clusters;
        }
    }

    /// Voci della FAT da cambiare, in ogni copia.
    fn entries<B: BlocksMut>(&self, d: &mut Disk<B>, set: &mut [(u32, u32)]) -> Result<(), Error> {
        set.sort_unstable();
        for i in 0..self.v.copies {
            let fat = self.v.fat + i * self.v.fat_len;
            let mut k = 0;
            while k < set.len() {
                // Le voci vicine in un colpo solo: una finestra di FAT per volta.
                let pos = |c: u32| match self.v.kind {
                    Kind::Fat12 => c as u64 * 3 / 2,
                    Kind::Fat16 => c as u64 * 2,
                    _ => c as u64 * 4,
                };
                let from = pos(set[k].0) / 4096 * 4096;
                let len = 4098.min((self.v.fat_len - from) as usize); // una voce FAT12 può stare a cavallo
                let mut b = [0u8; 4098];
                d.read_at(fat + from, &mut b[..len])?;
                while k < set.len() && pos(set[k].0) < from + 4096 {
                    let ((c, v), o) = (set[k], (pos(set[k].0) - from) as usize);
                    match self.v.kind {
                        Kind::Fat12 => {
                            let old = le16(&b, o);
                            let new = if c & 1 != 0 { old & 0xF | (v as u16) << 4 } else { old & 0xF000 | v as u16 & 0xFFF };
                            b[o..o + 2].copy_from_slice(&new.to_le_bytes());
                        }
                        Kind::Fat16 => b[o..o + 2].copy_from_slice(&(v as u16).to_le_bytes()),
                        Kind::Fat32 => {
                            let keep = le32(&b, o) & 0xF000_0000;
                            b[o..o + 4].copy_from_slice(&(keep | v & 0x0FFF_FFFF).to_le_bytes());
                        }
                        Kind::ExFat => b[o..o + 4].copy_from_slice(&v.to_le_bytes()),
                    }
                    k += 1;
                }
                d.write_at(fat + from, &b[..len])?;
            }
        }
        Ok(())
    }

    /// Scrive la parte della mappa exFAT che copre `chain`.
    fn save_map<B: BlocksMut>(&self, d: &mut Disk<B>, chain: &[u32]) -> Result<(), Error> {
        let mut sectors: Vec<usize> = chain.iter().map(|&c| (c as usize - 2) / 8 / 512).collect();
        sectors.sort_unstable();
        sectors.dedup();
        for s in sectors {
            let end = (s * 512 + 512).min(self.used.len());
            scatter(d, &self.map, s as u64 * 512, &self.used[s * 512..end])?;
        }
        Ok(())
    }

    /// Occupa `chain`, in ordine. `true` se per exFAT basta dire che è di fila.
    fn take<B: BlocksMut>(&mut self, d: &mut Disk<B>, chain: &[u32]) -> Result<bool, Error> {
        let flat = self.ex() && chain.windows(2).all(|w| w[1] == w[0] + 1);
        if !flat {
            let end = if self.ex() { 0xFFFF_FFFF } else { 0x0FFF_FFFF };
            let mut set: Vec<(u32, u32)> = chain.iter().enumerate().map(|(i, &c)| (c, chain.get(i + 1).copied().unwrap_or(end))).collect();
            self.entries(d, &mut set)?;
        }
        self.flag(chain, true);
        if self.ex() {
            self.save_map(d, chain)?;
        }
        d.blocks.flush()?;
        Ok(flat)
    }

    /// Libera `chain`: ormai nessuna voce di cartella la nomina.
    fn give<B: BlocksMut>(&mut self, d: &mut Disk<B>, chain: &[u32]) -> Result<(), Error> {
        if chain.is_empty() {
            return Ok(());
        }
        self.flag(chain, false);
        if self.ex() {
            return self.save_map(d, chain);
        }
        self.entries(d, &mut chain.iter().map(|&c| (c, 0)).collect::<Vec<_>>())
    }

    // ------------------------------------------------------------ nomi

    fn up(&self, c: u16) -> u16 {
        self.upper.get(c as usize).copied().unwrap_or(c)
    }

    fn same(&self, a: &str, b: &str) -> bool {
        if self.ex() {
            a.encode_utf16().map(|c| self.up(c)).eq(b.encode_utf16().map(|c| self.up(c)))
        } else {
            a.chars().flat_map(char::to_uppercase).eq(b.chars().flat_map(char::to_uppercase))
        }
    }

    /// Un nome che FAT ed exFAT ammettono, e che Windows sa aprire.
    pub fn name_ok(name: &str) -> bool {
        let n = name.encode_utf16().count();
        (1..=255).contains(&n) && !name.chars().any(|c| (c as u32) < 32 || r#""*/:<>?\|"#.contains(c)) && !name.ends_with(['.', ' ']) && !name.starts_with(' ')
    }

    // ------------------------------------------------------------ cartelle

    fn open<B: BlocksMut>(&self, d: &mut Disk<B>, path: &[String]) -> Result<Dir, Error> {
        let mut own = None;
        let mut e = self.v.root();
        for part in path {
            let runs = self.v.dir_runs(d, &e)?;
            let x = Dir { raw: gather(d, &runs)?, e, runs, own: None };
            let (slots, next) = self.find(&x, part).filter(|x| x.1.is_dir).ok_or(Error::NotFound)?;
            own = Some((x.runs, slots));
            e = next;
        }
        let runs = self.v.dir_runs(d, &e)?;
        Ok(Dir { raw: gather(d, &runs)?, e, runs, own })
    }

    fn find(&self, x: &Dir, name: &str) -> Option<(Range<usize>, Entry)> {
        x.slots(self.ex()).into_iter().find(|s| self.same(&s.1.name, name))
    }

    /// Mette le voci `set` in posti liberi di fila, allungando la cartella se serve.
    fn put<B: BlocksMut>(&mut self, d: &mut Disk<B>, x: &mut Dir, set: &[u8]) -> Result<(), Error> {
        let ex = self.ex();
        let need = set.len() / 32;
        let (mut at, mut run) = (None, 0);
        let mut end = x.raw.len() / 32; // primo posto mai usato
        for (k, e) in x.raw.chunks_exact(32).enumerate() {
            if e[0] == 0 {
                end = k;
                // Da qui in poi è tutto libero, qualunque cosa ci sia scritta.
                at = at.or(Some(k - run));
                break;
            }
            run = if (ex && e[0] < 0x80) || (!ex && e[0] == 0xE5) { run + 1 } else { 0 };
            if run == need {
                at = Some(k + 1 - need);
                break;
            }
        }
        let at = at.unwrap_or(x.raw.len() / 32 - run);
        while x.raw.len() / 32 < at + need {
            self.grow(d, x)?;
        }
        let mut out = set.to_vec();
        // Il posto dopo deve dire «fine», se finora la fine era prima.
        if at + need > end && x.raw.get((at + need) * 32).is_some_and(|&b| b != 0) {
            out.extend([0u8; 32]);
        }
        scatter(d, &x.runs, at as u64 * 32, &out)?;
        x.raw[at * 32..at * 32 + out.len()].copy_from_slice(&out);
        d.blocks.flush()
    }

    /// Un cluster vuoto in più per la cartella.
    fn grow<B: BlocksMut>(&mut self, d: &mut Disk<B>, x: &mut Dir) -> Result<(), Error> {
        if matches!(self.v.root, Root::Fixed(..)) && x.e.first == 0 {
            return Err(Error::NoSpace); // la cartella principale di FAT12 e FAT16 non cresce
        }
        if x.raw.len() as u64 + self.v.cluster > 2 << 20 {
            return Err(Error::TooBig);
        }
        let old = self.v.chain(d, &x.e)?;
        let new = self.pick(1)?;
        let zero = alloc::vec![0u8; self.v.cluster as usize];
        d.write_at(self.v.at(new[0])?, &zero)?;
        d.blocks.flush()?;
        self.flag(&new, true);
        if self.ex() {
            self.save_map(d, &new)?;
        }
        let last = *old.last().ok_or(Error::Corrupt)?;
        let end = if self.ex() { 0xFFFF_FFFF } else { 0x0FFF_FFFF };
        let mut set = alloc::vec![(new[0], end)];
        if x.e.contiguous {
            // Non è più detto che sia di fila: la catena passa nella FAT.
            set.extend(old.windows(2).map(|w| (w[0], w[1])));
        }
        // Prima la fine nuova, poi chi ci porta.
        self.entries(d, &mut set)?;
        d.blocks.flush()?;
        self.entries(d, &mut [(last, new[0])])?;
        d.blocks.flush()?;
        x.raw.extend(zero);
        self.v.push(&mut x.runs, new[0])?;
        if let (true, Some((runs, slots))) = (self.ex(), &x.own) {
            x.e.size = x.raw.len() as u64;
            x.e.contiguous = false;
            let mut set = alloc::vec![0u8; slots.len() * 32];
            let mut all = gather(d, runs)?;
            set.copy_from_slice(&all[slots.start * 32..slots.end * 32]);
            set[33] &= !2;
            for o in [40, 56] {
                set[o..o + 8].copy_from_slice(&x.e.size.to_le_bytes());
            }
            seal(&mut set);
            all.clear();
            scatter(d, runs, slots.start as u64 * 32, &set)?;
            d.blocks.flush()?;
        }
        Ok(())
    }

    /// Segna cancellati i posti `slots`.
    fn erase<B: BlocksMut>(&self, d: &mut Disk<B>, x: &mut Dir, slots: Range<usize>) -> Result<(), Error> {
        let part = &mut x.raw[slots.start * 32..slots.end * 32];
        for e in part.chunks_exact_mut(32) {
            e[0] = if self.v.kind == Kind::ExFat { e[0] & 0x7F } else { 0xE5 };
        }
        scatter(d, &x.runs, slots.start as u64 * 32, part)?;
        d.blocks.flush()
    }

    /// Voci nuove per `name`. `like` = voci da cui prendere date, attributi e posto dei dati.
    fn build(&self, x: &Dir, name: &str, what: &What) -> Result<Vec<u8>, Error> {
        if !Self::name_ok(name) {
            return Err(Error::Name);
        }
        let u: Vec<u16> = name.encode_utf16().collect();
        if self.ex() {
            let n = u.len().div_ceil(15);
            let mut s = alloc::vec![0u8; 32 * (2 + n)];
            s[0] = 0x85;
            s[1] = 1 + n as u8;
            s[32] = 0xC0;
            s[33] = 1;
            s[35] = u.len() as u8;
            let hash = u.iter().flat_map(|&c| self.up(c).to_le_bytes()).fold(0u16, |h, b| h.rotate_right(1).wrapping_add(b as u16));
            s[36..38].copy_from_slice(&hash.to_le_bytes());
            for (k, p) in u.chunks(15).enumerate() {
                let o = 32 * (2 + k);
                s[o] = 0xC1;
                for (i, c) in p.iter().enumerate() {
                    s[o + 2 + 2 * i..o + 4 + 2 * i].copy_from_slice(&c.to_le_bytes());
                }
            }
            match what {
                What::Like(old) => {
                    s[4..32].copy_from_slice(&old[4..32]);
                    s[33] = old[33];
                    s[40..64].copy_from_slice(&old[40..64]);
                }
                What::New(a, t) => {
                    s[4] = *a;
                    let (day, time) = dir::dos(*t);
                    for o in [8, 12, 16] {
                        s[o..o + 2].copy_from_slice(&time.to_le_bytes());
                        s[o + 2..o + 4].copy_from_slice(&day.to_le_bytes());
                    }
                }
            }
            return Ok(s); // il chiamante mette i dati e la somma
        }
        let taken: Vec<[u8; 11]> = x.raw.chunks_exact(32).take_while(|e| e[0] != 0).filter(|e| e[0] != 0xE5 && e[11] != 0x0F).map(|e| e[..11].try_into().unwrap()).collect();
        let (short, exact) = short_name(name, &taken).ok_or(Error::NoSpace)?;
        let mut s = Vec::new();
        if !exact {
            let sum = dir::short_sum(&short);
            let n = u.len().div_ceil(13);
            for k in (0..n).rev() {
                let mut e = [0xFFu8; 32];
                e[0] = (k + 1) as u8 | if k + 1 == n { 0x40 } else { 0 };
                (e[11], e[12], e[13], e[26], e[27]) = (0x0F, 0, sum, 0, 0);
                for (i, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].into_iter().enumerate() {
                    // Il nome finisce con uno zero (se c'è posto), poi 0xFFFF.
                    let c = match k * 13 + i {
                        j if j < u.len() => u[j],
                        j if j == u.len() => 0,
                        _ => 0xFFFF,
                    };
                    e[o..o + 2].copy_from_slice(&c.to_le_bytes());
                }
                s.extend(e);
            }
        }
        let mut e = [0u8; 32];
        match what {
            What::Like(old) => {
                e.copy_from_slice(&old[old.len() - 32..]);
                e[12] = 0;
            }
            What::New(a, t) => {
                e[11] = *a;
                let (day, time) = dir::dos(*t);
                for o in [16, 18, 24] {
                    e[o..o + 2].copy_from_slice(&day.to_le_bytes());
                }
                for o in [14, 22] {
                    e[o..o + 2].copy_from_slice(&time.to_le_bytes());
                }
            }
        }
        e[..11].copy_from_slice(&short);
        s.extend(e);
        Ok(s)
    }

    /// Mette nelle voci `set` il posto e la misura dei dati.
    fn point(&self, set: &mut [u8], first: u32, size: u64, flat: bool) {
        if self.ex() {
            set[33] = 1 | if flat && first != 0 { 2 } else { 0 };
            set[40..48].copy_from_slice(&size.to_le_bytes());
            set[52..56].copy_from_slice(&first.to_le_bytes());
            set[56..64].copy_from_slice(&size.to_le_bytes());
            seal(set);
        } else {
            let e = set.len() - 32;
            set[e + 20..e + 22].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
            set[e + 26..e + 28].copy_from_slice(&(first as u16).to_le_bytes());
            set[e + 28..e + 32].copy_from_slice(&(size as u32).to_le_bytes());
        }
    }

    // ------------------------------------------------------------ operazioni

    /// Crea il file `name` nella cartella `path`, o ne riscrive tutto il contenuto.
    pub fn write<B: BlocksMut>(&mut self, d: &mut Disk<B>, path: &[String], name: &str, data: &[u8], now: Date) -> Result<(), Error> {
        if !self.ex() && data.len() as u64 > u32::MAX as u64 {
            return Err(Error::TooBig);
        }
        self.change(d, |s, d| {
            let mut x = s.open(d, path)?;
            let old = s.find(&x, name);
            if let Some((r, e)) = &old {
                if e.is_dir {
                    return Err(Error::Exists);
                }
                if x.raw[if s.ex() { r.start * 32 + 4 } else { r.end * 32 - 21 }] & FAT_READONLY != 0 {
                    return Err(Error::ReadOnly);
                }
            }
            let mut set = match &old {
                Some((r, _)) => {
                    let mut set = x.raw[r.start * 32..r.end * 32].to_vec();
                    let (day, time) = dir::dos(now);
                    let e = if s.ex() { 12 } else { set.len() - 10 };
                    set[e..e + 2].copy_from_slice(&time.to_le_bytes());
                    set[e + 2..e + 4].copy_from_slice(&day.to_le_bytes());
                    if s.ex() {
                        set[21] = 0; // centesimi
                        set[4] |= ATTR_FILE;
                    } else {
                        let a = set.len() - 21;
                        set[a] |= ATTR_FILE;
                    }
                    set
                }
                None => s.build(&x, name, &What::New(ATTR_FILE, now))?,
            };
            let dead = match &old {
                Some((_, e)) => s.v.chain(d, e)?,
                None => Vec::new(),
            };
            let chain = s.pick(data.len().div_ceil(s.v.cluster as usize))?;
            let mut runs = Vec::new();
            for &c in &chain {
                s.v.push(&mut runs, c)?;
            }
            // Dati, con l'ultimo settore pieno di zeri: niente resti di altri file.
            let ss = d.blocks.sector_size() as usize;
            let whole = data.len() / ss * ss;
            scatter(d, &runs, 0, &data[..whole])?;
            if whole < data.len() {
                let mut tail = alloc::vec![0u8; ss];
                tail[..data.len() - whole].copy_from_slice(&data[whole..]);
                scatter(d, &runs, whole as u64, &tail)?;
            }
            d.blocks.flush()?;
            let flat = if chain.is_empty() { false } else { s.take(d, &chain)? };
            s.point(&mut set, chain.first().copied().unwrap_or(0), data.len() as u64, flat);
            match old {
                // La voce nuova prende il posto della vecchia solo se sta in un settore: o c'è una o l'altra.
                Some((r, _)) if s.one_sector(&r) => {
                    // FAT: cambia solo la voce corta, il nome lungo resta.
                    let skip = if s.ex() { 0 } else { set.len() - 32 };
                    scatter(d, &x.runs, r.start as u64 * 32 + skip as u64, &set[skip..])?;
                    d.blocks.flush()?;
                }
                Some((r, _)) => {
                    s.put(d, &mut x, &set)?;
                    s.erase(d, &mut x, r)?;
                }
                None => {
                    if let Err(e) = s.put(d, &mut x, &set) {
                        s.give(d, &chain)?; // nessuno nomina questi cluster
                        return Err(e);
                    }
                }
            }
            s.give(d, &dead)
        })
    }

    /// Le voci in `r` che si riscrivono stanno in un settore solo (FAT: conta solo l'ultima).
    fn one_sector(&self, r: &Range<usize>) -> bool {
        !self.ex() || r.start / 16 == (r.end - 1) / 16
    }

    /// La voce `name` della cartella `path`, com'è adesso.
    pub fn entry<B: BlocksMut>(&self, d: &mut Disk<B>, path: &[String], name: &str) -> Result<Entry, Error> {
        let x = self.open(d, path)?;
        self.find(&x, name).map(|f| f.1).ok_or(Error::NotFound)
    }

    pub fn mkdir<B: BlocksMut>(&mut self, d: &mut Disk<B>, path: &[String], name: &str, now: Date) -> Result<(), Error> {
        self.change(d, |s, d| {
            let mut x = s.open(d, path)?;
            if s.find(&x, name).is_some() {
                return Err(Error::Exists);
            }
            let mut set = s.build(&x, name, &What::New(ATTR_DIR, now))?;
            let chain = s.pick(1)?;
            let mut b = alloc::vec![0u8; s.v.cluster as usize];
            if !s.ex() {
                for (k, (dots, first)) in [(b".          ", chain[0]), (b"..         ", s.parent_first(&x.e))].into_iter().enumerate() {
                    let e = &mut b[k * 32..k * 32 + 32];
                    e.copy_from_slice(&set[set.len() - 32..]);
                    e[..11].copy_from_slice(dots);
                    s.point(e, first, 0, false);
                }
            }
            d.write_at(s.v.at(chain[0])?, &b)?;
            d.blocks.flush()?;
            let flat = s.take(d, &chain)?;
            s.point(&mut set, chain[0], if s.ex() { s.v.cluster } else { 0 }, flat);
            s.put(d, &mut x, &set).or_else(|e| s.give(d, &chain).and(Err(e)))
        })
    }

    /// Cosa scrive ".." per dire questa cartella: la principale è 0, anche su FAT32.
    fn parent_first(&self, e: &Entry) -> u32 {
        if e.first == self.v.root().first { 0 } else { e.first }
    }

    /// Cancella un file, o una cartella vuota.
    pub fn remove<B: BlocksMut>(&mut self, d: &mut Disk<B>, path: &[String], name: &str) -> Result<(), Error> {
        self.change(d, |s, d| {
            let mut x = s.open(d, path)?;
            let (r, e) = s.find(&x, name).ok_or(Error::NotFound)?;
            if e.is_dir && !s.v.list(d, &e)?.is_empty() {
                return Err(Error::NotEmpty);
            }
            let chain = s.v.chain(d, &e)?;
            s.erase(d, &mut x, r)?;
            s.give(d, &chain)
        })
    }

    /// Cambia nome o cartella (nello stesso volume), senza toccare i dati.
    pub fn rename<B: BlocksMut>(&mut self, d: &mut Disk<B>, path: &[String], name: &str, to: &[String], new: &str) -> Result<(), Error> {
        let same = path.len() == to.len() && path.iter().zip(to).all(|(a, b)| self.same(a, b));
        self.change(d, |s, d| {
            let mut x = s.open(d, path)?;
            let (r, e) = s.find(&x, name).ok_or(Error::NotFound)?;
            if e.is_dir && to.len() > path.len() && path.iter().zip(to).all(|(a, b)| s.same(a, b)) && s.same(name, &to[path.len()]) {
                return Err(Error::Name); // una cartella dentro sé stessa
            }
            let old = x.raw[r.start * 32..r.end * 32].to_vec();
            let mut y = if same { None } else { Some(s.open(d, to)?) };
            let dest = y.as_mut().unwrap_or(&mut x);
            // Cambiare solo maiuscole e minuscole è lo stesso file.
            if s.find(dest, new).is_some_and(|f| !same || f.0 != r) {
                return Err(Error::Exists);
            }
            let mut set = s.build(dest, new, &What::Like(&old))?;
            if s.ex() {
                seal(&mut set);
            }
            s.put(d, dest, &set)?;
            if !same && e.is_dir && !s.ex() {
                let up = s.parent_first(&dest.e);
                let at = s.v.at(e.first)? + 32;
                let mut dots = [0u8; 32];
                d.read_at(at, &mut dots)?;
                if &dots[..2] != b".." {
                    return Err(Error::Corrupt);
                }
                s.point(&mut dots, up, 0, false);
                d.write_at(at, &dots)?;
            }
            s.erase(d, &mut x, r)
        })
    }
}

/// Da dove vengono date e attributi di una voce nuova.
enum What<'a> {
    New(u8, Date),
    Like(&'a [u8]),
}

/// Somma di controllo di un gruppo exFAT.
fn seal(set: &mut [u8]) {
    let s = dir::set_sum(set);
    set[2..4].copy_from_slice(&s.to_le_bytes());
}

/// Nome 8.3 per `name`, diverso da `taken`. `true` se dice già tutto, e il nome lungo non serve.
fn short_name(name: &str, taken: &[[u8; 11]]) -> Option<([u8; 11], bool)> {
    let good = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || "$%'-_@~`!(){}^#&".contains(c);
    let (stem, ext) = name.trim_start_matches('.').rsplit_once('.').unwrap_or((name.trim_start_matches('.'), ""));
    let fit = |s: &str, n: usize| -> String {
        s.chars().filter(|c| !matches!(c, ' ' | '.')).map(|c| c.to_ascii_uppercase()).map(|c| if good(c) { c } else { '_' }).take(n).collect()
    };
    let make = |s: &str, e: &str| {
        let mut b = [b' '; 11];
        b[..s.len()].copy_from_slice(s.as_bytes());
        b[8..8 + e.len()].copy_from_slice(e.as_bytes());
        b
    };
    let (s, e) = (fit(stem, 8), fit(ext, 3));
    if s == stem && e == ext && !s.is_empty() && !name.ends_with('.') {
        let b = make(&s, &e);
        if !taken.contains(&b) {
            return Some((b, true));
        }
    }
    let s = if s.is_empty() { "_".to_string() } else { s };
    (1..1_000_000u32).find_map(|n| {
        let tail = alloc::format!("~{n}");
        let b = make(&alloc::format!("{}{tail}", &s[..s.len().min(8 - tail.len())]), &e);
        (!taken.contains(&b)).then_some((b, false))
    })
}
