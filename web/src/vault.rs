//! Archivio a chiavi ordinate, uno per sito. In memoria stanno le chiavi e il posto di ogni valore; sul disco due specie di
//! file che crescono soltanto: il registro (`nome@N`: che cosa è cambiato, a gruppi che valgono interi o niente) e i pezzi
//! (`nome#N`: i valori, uno dopo l'altro). Un pezzo che non serve quasi più si vuota nell'ultimo e si butta. Senza disco
//! (schede private, prove) è lo stesso, tutto in memoria.
use crate::inflate::crc32;
use crate::mem::Free;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::mem::take;
use core::ops::Bound;

/// Dove chi ospita il Browser tiene i file dei siti: una cartella sola.
pub trait Disk {
    /// I file che cominciano per `head`, coi byte di ognuno.
    fn list(&self, head: &str) -> Vec<(String, u64)>;
    fn read(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>>;
    /// Scrive da `at` in poi, e il file finisce lì (0 = comincia adesso).
    fn write(&self, name: &str, at: u64, b: &[u8]) -> bool;
    fn remove(&self, name: &str);
    /// Quello che è stato fatto fin qui resta, tutto insieme, anche se va via la corrente.
    fn sync(&self) -> bool;
    /// Byte liberi.
    fn room(&self) -> u64;
}

/// Dove sta un valore: pezzo, da dove, quanto.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Spot {
    seg: u32,
    at: u32,
    pub len: u32,
}

/// Un pezzo: quanto ce n'è sul disco, i byte che non ci sono ancora, e quanti in tutto servono.
#[derive(Default)]
struct Seg {
    at: u32,
    new: Vec<u8>,
    live: u32,
}
impl Seg {
    fn end(&self) -> u32 {
        self.at + self.new.len() as u32
    }
}

/// Com'erano le chiavi toccate da un gruppo di modifiche, e quante volte era già stato svuotato l'archivio.
#[derive(Default)]
pub struct Undo(BTreeMap<Box<[u8]>, Option<Spot>>, u32);

/// Non c'è più posto.
#[derive(Debug, PartialEq)]
pub struct Full;

/// Quanto è lungo un pezzo, quanto si legge o si scrive per volta, e quanto aspetta in memoria prima di andare sul disco.
const SEG: usize = 1 << 20;
const NEAR: usize = 1 << 16;
const SPILL: usize = 2 << 20;
/// Memoria di una chiave oltre ai suoi byte, e tetto delle chiavi di un sito.
const COST: usize = 64;
const KEYS: usize = 16 << 20;
/// Tetto di un sito: un quarto del disco che i siti hanno o potrebbero avere, fino a questo; in memoria molto meno.
const MOST: u64 = 1 << 30;
const MOST_RAM: u64 = 16 << 20;

/// Righe del registro: chiave tolta, chiave messa, il gruppo è finito.
const DEL: u8 = 0;
const PUT: u8 = 1;
const END: u8 = 2;

/// Il registro: numero, byte sul disco, quelli da scrivere, e dove comincia il blocco ancora aperto. Un blocco: quanto è
/// lungo, la sua somma, le righe. Il primo gruppo ha tutto quello che c'era.
#[derive(Default)]
struct Log {
    n: u32,
    at: u64,
    new: Vec<u8>,
    from: Option<usize>,
}

/// Un numero, sette bit per byte; una stringa: quanto è lunga, e i suoi byte.
pub fn num(out: &mut Vec<u8>, mut n: u64) {
    while n > 127 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
pub fn take_num(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for i in 0..10 {
        let c = *b.split_off_first()?;
        n |= (c as u64 & 127) << (7 * i);
        if c < 128 {
            return Some(n);
        }
    }
    None
}
pub fn text(out: &mut Vec<u8>, s: &str) {
    num(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}
pub fn take_text(b: &mut &[u8]) -> Option<String> {
    let n = take_num(b)? as usize;
    Some(String::from_utf8_lossy(b.split_off(..n)?).into_owned())
}

impl Log {
    fn line(&mut self, k: &[u8], s: Option<&Spot>) {
        let from = self.open();
        self.new.push(if s.is_some() { PUT } else { DEL });
        num(&mut self.new, k.len() as u64);
        self.new.extend_from_slice(k);
        for n in s.iter().flat_map(|s| [s.len, s.seg, s.at]) {
            num(&mut self.new, n as u64);
        }
        if self.new.len() - from > NEAR {
            self.close(from);
        }
    }
    fn end(&mut self) {
        let from = self.open();
        self.new.push(END);
        self.close(from);
    }
    fn open(&mut self) -> usize {
        *self.from.get_or_insert_with(|| {
            self.new.extend([0; 8]);
            self.new.len() - 8
        })
    }
    fn close(&mut self, from: usize) {
        let (head, b) = self.new[from..].split_at_mut(8);
        head[..4].copy_from_slice(&(b.len() as u32).to_le_bytes());
        head[4..].copy_from_slice(&crc32(b).to_le_bytes());
        self.from = None;
    }
    /// Scrive i blocchi chiusi.
    fn write(&mut self, d: &dyn Disk, file: &str) -> bool {
        let ok = self.new.is_empty() || d.write(file, self.at, &self.new);
        if ok {
            self.at += take(&mut self.new).len() as u64;
        }
        ok
    }
}

#[derive(Default)]
pub struct Vault {
    disk: Option<Rc<dyn Disk>>,
    name: String,
    map: BTreeMap<Box<[u8]>, Spot>,
    segs: BTreeMap<u32, Seg>,
    log: Log,
    /// C'è qualcosa di deciso che non è ancora al sicuro.
    dirty: bool,
    /// Byte dei valori: quelli che servono, tutti, e quelli che non sono ancora sul disco. E la memoria delle chiavi.
    live: u64,
    all: u64,
    new: usize,
    keys: usize,
    most: u64,
    /// Quanto disco resta sempre libero, anche se i siti sono tanti.
    spare: u64,
    /// Gruppi di modifiche cominciati e non finiti (intanto non si butta niente), e quante volte è stato svuotato.
    open: u32,
    era: u32,
    /// L'ultimo tratto letto: pezzo, da dove, byte.
    near: RefCell<(u32, u32, Vec<u8>)>,
}

impl Vault {
    /// Un archivio in memoria, che finisce con chi lo tiene.
    pub fn ram() -> Vault {
        let mut v = Vault::default();
        v.most = MOST_RAM;
        v
    }
    /// Apre l'archivio `name`: rilegge il registro, non i valori. `None` = le chiavi non stanno in memoria.
    pub fn open(disk: Rc<dyn Disk>, name: &str) -> Option<Vault> {
        let mut v = Vault::default();
        let mut logs = Vec::new();
        let files = disk.list("");
        let total = disk.room() + files.iter().map(|f| f.1).sum::<u64>();
        (v.name, v.most, v.spare) = (name.into(), (total / 4).min(MOST), total / 2);
        for (f, size) in files.into_iter().filter(|f| f.0.starts_with(name)) {
            let n = f.get(name.len() + 1..).and_then(|n| n.parse().ok());
            match (f.as_bytes().get(name.len()), n) {
                (Some(b'@'), Some(n)) => logs.push((n, size)),
                (Some(b'#'), Some(n)) => drop(v.segs.insert(n, Seg { at: size.min(u32::MAX as u64) as u32, ..Seg::default() })),
                _ => {}
            }
        }
        logs.sort_by(|a, b| b.cmp(a));
        v.log.n = logs.first().map_or(1, |l| l.0 + 1);
        let mut good = false;
        for (n, size) in logs {
            if !good {
                good = v.replay(&*disk, n, size)?;
            }
            if v.log.n != n {
                disk.remove(&v.file('@', n));
            }
        }
        // un valore che non c'è tutto è perso
        let Vault { segs, map, live, keys, all, .. } = &mut v;
        map.retain(|k, s| {
            let g = segs.get_mut(&s.seg).filter(|g| s.at.checked_add(s.len).is_some_and(|e| e <= g.at));
            let ok = s.len == 0 || g.is_some();
            if ok {
                *live += s.len as u64;
                *keys += k.len() + COST;
                g.into_iter().for_each(|g| g.live += s.len);
            }
            ok
        });
        *all = segs.values().map(|g| g.at as u64).sum();
        v.disk = Some(disk);
        Some(v)
    }
    fn file(&self, kind: char, n: u32) -> String {
        format!("{}{kind}{n}", self.name)
    }
    /// Rilegge un registro fino all'ultimo gruppo intero; falso = non c'è nemmeno il primo.
    fn replay(&mut self, d: &dyn Disk, n: u32, size: u64) -> Option<bool> {
        let (file, free) = (self.file('@', n), Free::default());
        let (mut buf, mut i, mut got, mut whole, mut was) = (Vec::new(), 0, 0, false, Undo::default().0);
        let mut at = 0;
        loop {
            let word = |at: usize| buf.get(at..at + 4).map_or(0, |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            let (len, sum) = (word(i) as usize, word(i + 4));
            let (need, have) = (len.saturating_add(8), buf.len() - i);
            if have < need {
                if size - got < (need - have) as u64 {
                    break;
                }
                buf.drain(..i);
                i = 0;
                let more = (need - have).max(NEAR).min((size - got) as usize);
                if !free.room(need.saturating_mul(16)) {
                    return None;
                }
                let Some(b) = d.read(&file, got, more).filter(|b| b.len() == more) else { break };
                got += more as u64;
                buf.extend_from_slice(&b);
                continue;
            }
            let mut b = &buf[i + 8..i + need];
            if len == 0 || crc32(b) != sum || !free.room(len * 16) {
                break;
            }
            i += need;
            at += need as u64;
            while let Some(&tag) = b.split_off_first() {
                if tag == END {
                    (whole, self.log.n, self.log.at) = (true, n, at);
                    was.clear();
                    continue;
                }
                let n = take_num(&mut b).unwrap_or(0) as usize;
                let k: Box<[u8]> = b.split_off(..n).unwrap_or(&[]).into();
                let spot = if tag == PUT { take_num(&mut b).zip(take_num(&mut b)).zip(take_num(&mut b)) } else { None };
                let old = match spot {
                    Some(((len, seg), at)) => self.map.insert(k.clone(), Spot { seg: seg as u32, at: at as u32, len: len as u32 }),
                    None => self.map.remove(&k),
                };
                if whole {
                    was.entry(k).or_insert(old);
                }
            }
        }
        if !whole {
            self.map.clear();
        }
        // un gruppo rimasto a metà non è mai successo
        for (k, old) in was {
            match old {
                Some(s) => self.map.insert(k, s),
                None => self.map.remove(&k),
            };
        }
        Some(whole)
    }

    // ── Leggere ───────────────────────────────────────────────────────────────────────────

    /// Quello che c'è dentro resta dopo lo spegnimento.
    pub fn lasting(&self) -> bool {
        self.disk.is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    /// Byte occupati, e tetto.
    pub fn size(&self) -> (u64, u64) {
        (self.live + self.keys as u64, self.most)
    }
    pub fn spot(&self, k: &[u8]) -> Option<Spot> {
        self.map.get(k).copied()
    }
    pub fn get(&self, k: &[u8]) -> Option<Vec<u8>> {
        self.read(self.spot(k)?)
    }
    /// Le chiavi da `lo` a `hi`, in ordine.
    pub fn range(&self, lo: Bound<&[u8]>, hi: Bound<&[u8]>) -> impl DoubleEndedIterator<Item = (&[u8], Spot)> {
        // un intervallo alla rovescia è vuoto
        let none = match (lo, hi) {
            (Bound::Included(a) | Bound::Excluded(a), Bound::Included(b)) => a > b,
            (Bound::Included(a) | Bound::Excluded(a), Bound::Excluded(b)) => a >= b,
            _ => false,
        };
        let (lo, hi) = if none { (Bound::Unbounded, Bound::Excluded(&[][..])) } else { (lo, hi) };
        self.map.range::<[u8], _>((lo, hi)).map(|(k, s)| (&**k, *s))
    }
    /// Le chiavi che cominciano per `head`.
    pub fn under<'a>(&'a self, head: &'a [u8]) -> impl Iterator<Item = (&'a [u8], Spot)> {
        self.range(Bound::Included(head), Bound::Unbounded).take_while(move |x| x.0.starts_with(head))
    }
    pub fn read(&self, s: Spot) -> Option<Vec<u8>> {
        if s.len == 0 {
            return Some(Vec::new());
        }
        let (g, len) = (self.segs.get(&s.seg)?, s.len as usize);
        if s.at >= g.at {
            let at = (s.at - g.at) as usize;
            return g.new.get(at..at + len).map(|b| b.to_vec());
        }
        let (disk, file) = (self.disk.as_ref()?, self.file('#', s.seg));
        if len > NEAR / 4 {
            return disk.read(&file, s.at as u64, len).filter(|b| b.len() == len);
        }
        // i valori piccoli si leggono a manciate: di solito poi servono i vicini
        let mut near = self.near.borrow_mut();
        let find = |(seg, at, b): &(u32, u32, Vec<u8>)| if *seg == s.seg && s.at >= *at { b.get((s.at - at) as usize..)?.get(..len).map(|b| b.to_vec()) } else { None };
        if let Some(b) = find(&near) {
            return Some(b);
        }
        let at = s.at.saturating_sub(NEAR as u32 / 4);
        *near = (s.seg, at, disk.read(&file, at as u64, NEAR.min((g.at - at) as usize))?);
        find(&near)
    }

    // ── Cambiare ──────────────────────────────────────────────────────────────────────────

    /// Comincia un gruppo di modifiche: finisce con `commit` o con `rollback`.
    pub fn begin(&mut self) -> Undo {
        if self.open == 0 && self.all > self.live * 2 + 4 * SEG as u64 {
            self.save();
        }
        self.open += 1;
        Undo(BTreeMap::new(), self.era)
    }
    /// Una modifica sola, subito decisa; `None` toglie la chiave.
    pub fn set(&mut self, k: &[u8], v: Option<&[u8]>) -> Result<(), Full> {
        let mut u = self.begin();
        let r = match v {
            Some(v) => self.put(k, v, &mut u),
            None => Ok(self.del(k, &mut u)),
        };
        self.commit(u);
        r
    }
    pub fn put(&mut self, k: &[u8], v: &[u8], undo: &mut Undo) -> Result<(), Full> {
        let (cost, len) = (k.len() + COST, v.len() as u64);
        let had = self.spot(k).map_or(0, |s| s.len as u64 + cost as u64);
        if undo.1 != self.era || self.size().0 - had + cost as u64 + len > self.most || self.all + len > self.most * 2 + SEG as u64 || self.keys + cost > KEYS || k.len() > SEG || len > i32::MAX as u64 {
            return Err(Full);
        }
        // sul disco si va a mucchi; se non scrive più, in memoria non si ammassa altro
        let wait = self.new + self.log.new.len();
        if self.lasting() && wait > 0 && wait + v.len() > SPILL && !self.flush() {
            return Err(Full);
        }
        let s = self.lay(v);
        self.point(k, Some(s), undo);
        if v.len() > SPILL {
            self.flush();
        }
        Ok(())
    }
    pub fn del(&mut self, k: &[u8], undo: &mut Undo) {
        if undo.1 == self.era && self.map.contains_key(k) {
            self.point(k, None, undo);
        }
    }
    /// Toglie le chiavi che cominciano per `head`; torna quante erano.
    pub fn clear(&mut self, head: &[u8], undo: &mut Undo) -> usize {
        let mut n = 0;
        loop {
            let k = self.under(head).next().map(|x| x.0.to_vec());
            let Some(k) = k.filter(|_| undo.1 == self.era) else { return n };
            self.point(&k, None, undo);
            n += 1;
        }
    }
    /// Cambia il posto di una chiave e tiene i conti.
    fn point(&mut self, k: &[u8], s: Option<Spot>, undo: &mut Undo) {
        let old = match s {
            Some(s) => {
                self.count(k, s, 1);
                self.map.insert(k.into(), s)
            }
            None => self.map.remove(k),
        };
        old.into_iter().for_each(|o| self.count(k, o, -1));
        let was = *undo.0.entry(k.into()).or_insert(old);
        if was.is_none() && s.is_none() {
            undo.0.remove(k);
        }
    }
    fn count(&mut self, k: &[u8], s: Spot, n: i32) {
        self.live = self.live.wrapping_add_signed(s.len as i64 * n as i64);
        self.keys = self.keys.wrapping_add_signed((k.len() + COST) as isize * n as isize);
        if let Some(g) = self.segs.get_mut(&s.seg) {
            g.live = g.live.wrapping_add_signed(s.len as i32 * n);
        }
    }
    /// Mette un valore in fondo all'ultimo pezzo.
    fn lay(&mut self, v: &[u8]) -> Spot {
        if v.is_empty() {
            return Spot::default();
        }
        let seg = match self.segs.last_key_value() {
            Some((n, g)) if g.end() as usize + v.len() <= SEG => *n,
            Some((n, _)) => n + 1,
            None => 1,
        };
        let g = self.segs.entry(seg).or_default();
        let at = g.end();
        if v.len() > SEG / 4 {
            g.new.reserve_exact(v.len());
        }
        g.new.extend_from_slice(v);
        self.all += v.len() as u64;
        self.new += v.len();
        Spot { seg, at, len: v.len() as u32 }
    }
    pub fn commit(&mut self, undo: Undo) {
        if undo.1 != self.era {
            return;
        }
        self.open -= 1;
        if !self.lasting() || undo.0.is_empty() {
            return;
        }
        for k in undo.0.keys() {
            self.log.line(k, self.map.get(k));
            if self.log.from.is_none() && self.log.new.len() > SPILL {
                self.flush();
            }
        }
        self.log.end();
        self.dirty = true;
    }
    pub fn rollback(&mut self, undo: Undo) {
        if undo.1 == self.era {
            self.open -= 1;
            for (k, old) in undo.0 {
                self.point(&k, old, &mut Undo::default());
            }
        }
    }

    // ── Il disco ──────────────────────────────────────────────────────────────────────────

    /// Valori e registro vanno sul disco. Falso = non ci riesce: restano in memoria, e si riprova.
    fn flush(&mut self) -> bool {
        let Some(d) = self.disk.clone() else { return true };
        if d.room() < self.spare + (self.new + self.log.new.len()) as u64 {
            return false;
        }
        let Vault { segs, name, new, .. } = self;
        for (n, g) in segs.iter_mut().filter(|g| !g.1.new.is_empty()) {
            if !d.write(&format!("{name}#{n}"), g.at as u64, &g.new) {
                return false;
            }
            g.at = g.end();
            *new -= take(&mut g.new).len();
        }
        let file = self.file('@', self.log.n);
        self.log.write(&*d, &file)
    }
    /// C'è qualcosa di deciso che non è ancora al sicuro.
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    /// Mette al sicuro quello che è deciso, e fa un po' d'ordine.
    pub fn save(&mut self) -> bool {
        if self.dirty && !(self.flush() && self.disk.as_ref().is_some_and(|d| d.sync())) {
            return false;
        }
        self.dirty = false;
        if self.open == 0 {
            self.tidy();
        }
        true
    }
    /// Butta i pezzi che non servono più, vuota il più inutile se sono troppi, e riscrive un registro troppo lungo.
    fn tidy(&mut self) {
        for n in self.segs.iter().filter(|g| g.1.live == 0).map(|g| *g.0).collect::<Vec<_>>() {
            let g = self.segs.remove(&n).unwrap_or_default();
            self.all -= g.end() as u64;
            self.new -= g.new.len();
            self.near.take();
            self.disk.iter().for_each(|d| d.remove(&self.file('#', n)));
        }
        if self.log.at > (NEAR + 2 * self.keys) as u64 {
            self.rewrite();
        }
        if self.all <= self.live * 2 + SEG as u64 {
            return;
        }
        let Some(n) = self.segs.iter().min_by_key(|g| g.1.live as u64 * 1024 / g.1.end() as u64).map(|g| *g.0) else { return };
        // se è l'ultimo se ne comincia un altro: non può crescere mentre si vuota
        if self.segs.range(n + 1..).next().is_none() {
            self.segs.insert(n + 1, Seg::default());
        }
        let mut map = take(&mut self.map);
        for (k, s) in map.iter_mut().filter(|x| x.1.seg == n) {
            let Some(v) = self.read(*s) else { continue };
            self.count(k, *s, -1);
            *s = self.lay(&v);
            self.count(k, *s, 1);
            if self.lasting() {
                self.log.line(k, Some(s));
                self.dirty = true;
            }
        }
        self.map = map;
        if self.dirty {
            self.log.end();
        }
    }
    /// Un registro nuovo, con dentro solo quello che c'è adesso.
    fn rewrite(&mut self) {
        let Some(d) = self.disk.clone() else { return };
        let mut log = Log { n: self.log.n + 1, ..Log::default() };
        let (old, file) = (self.file('@', self.log.n), self.file('@', log.n));
        let ok = self.map.iter().all(|(k, s)| {
            log.line(k, Some(s));
            log.from.is_some() || log.write(&*d, &file)
        });
        log.end();
        if ok && log.write(&*d, &file) {
            d.remove(&old);
            self.log = log;
        } else {
            d.remove(&file);
        }
    }
    /// Via tutto, anche dal disco.
    pub fn wipe(&mut self) {
        if let Some(d) = &self.disk {
            ['@', '#'].iter().flat_map(|k| d.list(&format!("{}{k}", self.name))).for_each(|f| d.remove(&f.0));
            d.sync();
        }
        self.map.clear();
        self.segs.clear();
        self.near.take();
        self.log = Log { n: self.log.n + 1, ..Log::default() };
        (self.dirty, self.live, self.all, self.new, self.keys, self.open) = (false, 0, 0, 0, 0, 0);
        self.era += 1;
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::cell::Cell;

    /// Un disco finto: quello che c'è adesso, quello che resta se va via la corrente, e quante scritture riescono ancora.
    #[derive(Default)]
    struct Fake {
        now: RefCell<BTreeMap<String, Vec<u8>>>,
        safe: RefCell<BTreeMap<String, Vec<u8>>>,
        good: Cell<usize>,
        room: Cell<u64>,
    }
    impl Fake {
        fn new(files: BTreeMap<String, Vec<u8>>) -> Rc<Fake> {
            Rc::new(Fake { safe: RefCell::new(files.clone()), now: RefCell::new(files), good: Cell::new(usize::MAX), room: Cell::new(1 << 40) })
        }
        fn bytes(&self) -> usize {
            self.now.borrow().values().map(|f| f.len()).sum()
        }
    }
    impl Disk for Fake {
        fn list(&self, head: &str) -> Vec<(String, u64)> {
            self.now.borrow().iter().filter(|f| f.0.starts_with(head)).map(|f| (f.0.clone(), f.1.len() as u64)).collect()
        }
        fn read(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>> {
            self.now.borrow().get(name)?.get(at as usize..at as usize + n).map(|b| b.to_vec())
        }
        fn write(&self, name: &str, at: u64, b: &[u8]) -> bool {
            let mut now = self.now.borrow_mut();
            let f = now.entry(name.into()).or_default();
            assert!(at as usize <= f.len(), "un buco in {name}");
            f.truncate(at as usize);
            if self.good.get() == 0 {
                // a metà, e a volte il resto è sporco
                f.extend_from_slice(&b[..b.len() / 2]);
                f.resize(at as usize + b.len() / 2 + b.len() % 2 * b.len() / 2, 7);
                return false;
            }
            self.good.set(self.good.get() - 1);
            f.extend_from_slice(b);
            true
        }
        fn remove(&self, name: &str) {
            self.now.borrow_mut().remove(name);
        }
        fn sync(&self) -> bool {
            self.safe.replace(self.now.borrow().clone());
            true
        }
        fn room(&self) -> u64 {
            self.room.get()
        }
    }

    type Model = BTreeMap<Vec<u8>, Vec<u8>>;
    fn all(v: &Vault) -> Model {
        v.range(Bound::Unbounded, Bound::Unbounded).map(|(k, s)| (k.to_vec(), v.read(s).expect("un valore perso"))).collect()
    }
    /// I conti tornano?
    fn check(v: &Vault) {
        assert_eq!(v.live, v.map.values().map(|s| s.len as u64).sum::<u64>());
        assert_eq!(v.keys, v.map.keys().map(|k| k.len() + COST).sum::<usize>());
        assert_eq!(v.all, v.segs.values().map(|g| g.end() as u64).sum::<u64>());
        assert_eq!(v.new, v.segs.values().map(|g| g.new.len()).sum::<usize>());
        for (n, g) in &v.segs {
            assert_eq!(g.live, v.map.values().filter(|s| s.seg == *n).map(|s| s.len).sum::<u32>());
        }
    }

    /// Modifiche a caso, corrente che salta in ogni momento, scritture che non riescono: si ritrova sempre tutto quello che
    /// era al sicuro, e mai un gruppo a metà.
    #[test]
    fn corrente_che_salta() {
        let mut seed = 7u32;
        let mut rnd = move |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        let mut d = Fake::new(BTreeMap::new());
        let mut v = Vault::open(d.clone(), "a").unwrap();
        // com'era dopo ogni gruppo deciso dall'ultima volta al sicuro
        let mut past: Vec<Model> = vec![Model::new()];
        for turn in 0..4000 {
            let mut m = past[past.len() - 1].clone();
            let mut u = v.begin();
            for _ in 0..if rnd(50) == 0 { 400 } else { 1 + rnd(5) } {
                // le chiavi lunghe fanno gruppi di più blocchi
                let n = rnd(60);
                let k = format!("k{n:0w$}", w = if n % 5 == 0 { 40_000 } else { 1 }).into_bytes();
                if rnd(3) == 0 || m.len() > 50 {
                    v.del(&k, &mut u);
                    m.remove(&k);
                } else {
                    let len = if rnd(40) == 0 { rnd(3 << 20) } else { [0, 5, 900, 30_000][rnd(4)] };
                    let b = vec![turn as u8; len];
                    if v.put(&k, &b, &mut u).is_ok() {
                        m.insert(k, b);
                    }
                }
                if rnd(40) == 0 && v.save() {
                    past.drain(..past.len() - 1);
                }
            }
            if rnd(20) == 0 {
                m.keys().for_each(|k| v.del(k, &mut u));
                m.clear();
            }
            if rnd(5) == 0 {
                v.rollback(u);
            } else {
                v.commit(u);
                past.push(m);
            }
            match rnd(24) {
                0..4 => {
                    if v.save() {
                        past.drain(..past.len() - 1);
                    }
                    check(&v);
                    assert!(all(&v) == past[past.len() - 1]);
                }
                4 => d.good.set(rnd(3)),
                5..9 => d.good.set(usize::MAX),
                9 => {
                    // il resto del sistema mette al sicuro quello che c'è in qualunque momento, anche a metà di una scrittura
                    let files = if rnd(2) == 0 { &d.safe } else { &d.now }.borrow().clone();
                    d.good.set(0);
                    d = Fake::new(files);
                    v = Vault::open(d.clone(), "a").unwrap();
                    check(&v);
                    let now = all(&v);
                    let i = past.iter().rposition(|m| *m == now).unwrap_or_else(|| panic!("al giro {turn} si è persa una modifica"));
                    past = vec![past.swap_remove(i)];
                }
                _ => {}
            }
        }
    }

    #[test]
    fn non_cresce_all_infinito() {
        let d = Fake::new(BTreeMap::new());
        let mut v = Vault::open(d.clone(), "a").unwrap();
        for i in 0..6000u32 {
            v.set(&(i % 100).to_be_bytes(), Some(&[i as u8; 4000])).unwrap();
            if i % 50 == 0 {
                v.save();
            }
        }
        assert!((0..10).all(|_| v.save()));
        check(&v);
        assert!(d.bytes() < 3 << 20, "{} byte per 400 KB", d.bytes());
        // senza disco lo stesso
        let mut v = Vault::ram();
        (0..60_000u32).for_each(|i| v.set(b"uno", Some(&[i as u8; 4000])).unwrap());
        assert!(v.all < 5 << 20 && v.get(b"uno").unwrap().len() == 4000 && !v.lasting());
        assert_eq!(v.set(b"due", Some(&vec![0; 17 << 20])), Err(Full));
    }

    #[test]
    fn disco_pieno_e_svuotare() {
        let d = Fake::new(BTreeMap::new());
        let mut v = Vault::open(d.clone(), "a").unwrap();
        let mut other = Vault::open(d.clone(), "ab").unwrap();
        other.set(b"x", Some(b"y")).unwrap();
        assert!(other.save() && v.save() && d.now.borrow().len() == 2, "chi non ha niente non lascia file");
        v.set(b"a", Some(b"1")).unwrap();
        d.room.set(1 << 39);
        assert!(!v.save());
        let full = (0..400).find(|i| v.set(&[*i as u8], Some(&[1; 9000])).is_err());
        assert!(full.is_some_and(|i| i > 200) && v.new + v.log.new.len() <= SPILL, "{full:?}");
        d.room.set(1 << 40);
        assert!(v.save() && !v.dirty());
        // una modifica cominciata prima di svuotare non vale più
        let mut u = v.begin();
        v.put(b"b", b"2", &mut u).unwrap();
        v.wipe();
        assert_eq!(v.put(b"c", b"3", &mut u), Err(Full));
        v.commit(u);
        assert!(v.is_empty() && v.save() && d.now.borrow().len() == 2);
        assert!(Vault::open(d.clone(), "a").unwrap().is_empty());
        assert_eq!(Vault::open(d, "ab").unwrap().get(b"x").unwrap(), b"y");
    }

    #[test]
    fn registro_rovinato_e_pezzi_riusati() {
        let d = Fake::new(BTreeMap::new());
        let mut v = Vault::open(d.clone(), "a").unwrap();
        // il pezzo 1 si butta e ricomincia: quello che si era letto prima non vale più
        for n in [b"1", b"2", b"3"] {
            v.set(b"k", Some(n)).unwrap();
            assert!(v.save() && v.get(b"k").unwrap() == n && v.segs.len() == 1);
            v.set(b"k", None).unwrap();
            assert!(v.save() && v.segs.is_empty());
        }
        v.set(b"a", Some(b"1")).unwrap();
        v.set(b"b", Some(b"2")).unwrap();
        v.save();
        d.now.borrow_mut().get_mut("a@1").unwrap().iter_mut().rev().nth(3).into_iter().for_each(|b| *b ^= 1);
        let v = Vault::open(d, "a").unwrap();
        assert!(v.get(b"a").unwrap() == b"1" && v.get(b"b").is_none());
    }

    #[test]
    fn intervalli() {
        let mut v = Vault::ram();
        for k in ["a", "b1", "b2", "c"] {
            v.set(k.as_bytes(), Some(k.as_bytes())).unwrap();
        }
        let keys = |lo, hi| v.range(lo, hi).map(|x| x.0[x.0.len() - 1]).collect::<Vec<_>>();
        assert_eq!(keys(Bound::Excluded(b"a"), Bound::Included(b"c")), b"12c");
        assert!(keys(Bound::Excluded(b"a"), Bound::Excluded(b"a")).is_empty() && keys(Bound::Included(b"c"), Bound::Included(b"a")).is_empty());
        assert_eq!(v.under(b"b").count(), 2);
    }
}
