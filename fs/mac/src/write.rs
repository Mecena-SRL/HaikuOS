//! Scrittura senza mai toccare ciò che è in uso: dati, alberi e mappa dei blocchi nuovi vanno in
//! blocchi liberi, poi un solo settore (l'intestazione) li fa valere. Se manca la corrente il
//! volume è quello di prima o quello di dopo; il registro (journal) non serve e resta vuoto.

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use haiku_vol::{Disk, Error, Why};

use crate::btree::{build, Rec, Runs};
use crate::hfs::{fork, hidden, units, Found, Hfs, ALLOC, ATTRS, CATALOG, EXTENTS, INCONSISTENT, ROOT, UNMOUNTED};
use crate::{be16, be32, name, parts, put16, put32, put64};

/// Oltre, riscrivere il catalogo a ogni modifica costa troppo.
const CATALOG_MAX: u64 = 64 << 20;
const HAS_THREAD: u16 = 2;
const FOLDER_COUNT: u16 = 0x10;

/// Il file che si sta scrivendo: i suoi blocchi non sono ancora di nessuno sul disco.
pub(crate) struct Pending {
    h: u64,
    parent: u32,
    name: Vec<u16>,
    replace: bool,
    runs: Runs,
    size: u64,
    tail: Vec<u8>,
    failed: bool,
}

pub(crate) fn bit(map: &[u8], b: u32) -> bool {
    map[b as usize / 8] & (0x80 >> (b % 8)) != 0
}

pub(crate) fn mark(map: &mut [u8], runs: &[(u32, u32)], on: bool) {
    for &(s, n) in runs {
        for b in s..s + n {
            let m = 0x80 >> (b % 8);
            if on {
                map[b as usize / 8] |= m;
            } else {
                map[b as usize / 8] &= !m;
            }
        }
    }
}

/// Prende `n` blocchi liberi (e li segna), tenendo `out` entro otto gruppi: di seguito all'ultimo,
/// poi il primo buco che li tiene tutti, poi i buchi più grandi.
fn take(map: &mut [u8], total: u32, mut n: u32, out: &mut Runs) -> Result<(), Error> {
    if let Some(r) = out.last_mut() {
        let mut b = r.0 + r.1;
        while n > 0 && b < total && !bit(map, b) {
            mark(map, &[(b, 1)], true);
            (r.1, b, n) = (r.1 + 1, b + 1, n - 1);
        }
    }
    if n == 0 {
        return Ok(());
    }
    let mut holes: Runs = Vec::new();
    let mut b = 0;
    while b < total {
        if bit(map, b) {
            b += 1;
            continue;
        }
        let s = b;
        while b < total && !bit(map, b) {
            b += 1;
        }
        holes.push((s, b - s));
    }
    match holes.iter().find(|h| h.1 >= n) {
        Some(&h) => holes = vec![h],
        None => holes.sort_by_key(|h| core::cmp::Reverse(h.1)),
    }
    for (s, len) in holes {
        if n == 0 || out.len() == 8 {
            break;
        }
        let k = len.min(n);
        mark(map, &[(s, k)], true);
        out.push((s, k));
        n -= k;
    }
    if n == 0 {
        Ok(())
    } else {
        Err(Error::Full)
    }
}

fn put_fork(h: &mut [u8], at: usize, size: u64, runs: &Runs) {
    put64(h, at, size);
    put32(h, at + 12, runs.iter().map(|r| r.1).sum());
    for i in 0..8 {
        let r = runs.get(i).copied().unwrap_or((0, 0));
        put32(h, at + 16 + 8 * i, r.0);
        put32(h, at + 20 + 8 * i, r.1);
    }
}

pub(crate) fn key(parent: u32, n: &[u16]) -> Vec<u8> {
    let mut k = vec![0; 8 + 2 * n.len()];
    put16(&mut k, 0, 6 + 2 * n.len() as u16);
    put32(&mut k, 2, parent);
    put16(&mut k, 6, n.len() as u16);
    for (i, &c) in n.iter().enumerate() {
        put16(&mut k, 8 + 2 * i, c);
    }
    k
}

/// La voce "filo": dall'identificativo al posto nel catalogo.
pub(crate) fn thread(kind: u16, parent: u32, n: &[u16]) -> Vec<u8> {
    let mut v = vec![0; 8];
    put16(&mut v, 0, kind);
    put32(&mut v, 4, parent);
    v.extend_from_slice(&key(parent, n)[6..]);
    v
}

/// Dove sta (o dove andrebbe) una chiave del catalogo.
fn position(cat: &[Rec], parent: u32, n: &[u16], sensitive: bool) -> Result<Result<usize, usize>, Error> {
    let (mut lo, mut hi) = (0, cat.len());
    while lo < hi {
        let m = (lo + hi) / 2;
        let k = &cat[m].0;
        let o = match be32(k, 2).cmp(&parent) {
            Ordering::Equal => name::cmp(&units(k, 6)?, n, sensitive).ok_or(Error::Unsupported("nome vicino di ordine ignoto"))?,
            o => o,
        };
        match o {
            Ordering::Less => lo = m + 1,
            Ordering::Greater => hi = m,
            Ordering::Equal => return Ok(Ok(m)),
        }
    }
    Ok(Err(lo))
}

fn insert(cat: &mut Vec<Rec>, parent: u32, n: &[u16], v: Vec<u8>, sensitive: bool) -> Result<(), Error> {
    match position(cat, parent, n, sensitive)? {
        Ok(_) => Err(Error::Exists),
        Err(i) => {
            cat.insert(i, (key(parent, n), v));
            Ok(())
        }
    }
}

fn delete(cat: &mut Vec<Rec>, parent: u32, n: &[u16]) -> Result<(), Error> {
    let k = key(parent, n);
    let i = cat.iter().position(|r| r.0 == k).ok_or(Error::Corrupt)?;
    cat.remove(i);
    Ok(())
}

/// La voce della cartella `id` (passando dal suo filo).
fn folder_at(cat: &[Rec], id: u32) -> Result<usize, Error> {
    let t = key(id, &[]);
    let th = &cat.iter().find(|r| r.0 == t).ok_or(Error::Corrupt)?.1;
    if th.len() < 10 || be16(th, 0) != 3 {
        return Err(Error::Corrupt);
    }
    let k = key(be32(th, 4), &units(th, 8)?);
    cat.iter().position(|r| r.0 == k && r.1.len() >= 88 && be16(&r.1, 0) == 1 && be32(&r.1, 8) == id).ok_or(Error::Corrupt)
}

impl<D: Disk> Hfs<D> {
    /// Prima della prima scrittura il volume si controlla: con una mappa dei blocchi sbagliata si
    /// scriverebbe sopra i file.
    fn writable(&mut self) -> Result<(), Error> {
        if let Some(w) = self.ro {
            return Err(Error::ReadOnly(w));
        }
        if fork(&self.h, CATALOG).size > CATALOG_MAX {
            return Err(Error::Unsupported("catalogo troppo grande per scriverci"));
        }
        if !self.verified {
            if !self.sound()? {
                self.ro = Some(Why::Dirty);
                return Err(Error::ReadOnly(Why::Dirty));
            }
            self.verified = true;
        }
        Ok(())
    }

    /// Carica la mappa dei blocchi in uso.
    pub(crate) fn load_bitmap(&mut self) -> Result<(), Error> {
        if !self.bitmap.is_empty() {
            return Ok(());
        }
        let f = fork(&self.h, ALLOC);
        let need = (self.total as usize).div_ceil(8);
        if f.size < need as u64 || f.size > 1 << 30 {
            return Err(Error::Corrupt);
        }
        let mut m = vec![0; f.size as usize];
        self.read_fork(6, &f, 0, &mut m)?;
        self.bitmap = m;
        Ok(())
    }

    /// Cartella che deve contenere il percorso, e il nome scrivibile.
    fn place(&mut self, path: &str) -> Result<(u32, Vec<u16>), Error> {
        let p = parts(path)?;
        let (last, up) = p.split_last().ok_or(Error::Exists)?;
        let parent = match self.find(&up.join("/"))? {
            None => ROOT,
            Some(f) if f.is_dir() => f.id(),
            Some(_) => return Err(Error::NotDir),
        };
        let n = name::writable(last).ok_or(Error::Name)?;
        if hidden(parent, &n) {
            return Err(Error::Name);
        }
        Ok((parent, n))
    }

    /// Cambia di `items` il contenuto di una cartella e di `dirs` le sue sottocartelle.
    fn bump(&self, cat: &mut [Rec], dir: u32, items: i32, dirs: i32) -> Result<(), Error> {
        let i = folder_at(cat, dir)?;
        let v = &mut cat[i].1;
        let n = be32(v, 4).checked_add_signed(items).ok_or(Error::Corrupt)?;
        put32(v, 4, n);
        put32(v, 16, self.now);
        if be16(v, 2) & FOLDER_COUNT != 0 {
            let n = be32(v, 84).checked_add_signed(dirs).ok_or(Error::Corrupt)?;
            put32(v, 84, n);
        }
        Ok(())
    }

    /// Un file speciale da spostare: solo se sta nei suoi otto gruppi.
    fn whole(&self, at: usize) -> Result<crate::hfs::Fork, Error> {
        let f = fork(&self.h, at);
        if f.runs.iter().map(|r| r.1 as u64).sum::<u64>() < f.blocks as u64 {
            return Err(Error::Unsupported("strutture del volume troppo spezzettate"));
        }
        Ok(f)
    }

    /// Fa valere insieme: `header` cambiata, gli alberi nuovi (o invariati se `None`), i blocchi in
    /// più (`added`) e quelli lasciati (`freed`).
    pub(crate) fn commit(&mut self, mut header: [u8; 512], trees: [(usize, u32, Option<Vec<Rec>>); 3], added: &[(u32, u32)], freed: &[(u32, u32)]) -> Result<(), Error> {
        self.load_bitmap()?;
        let bs = self.bs as u64;
        let mut map = self.bitmap.clone();
        let mut busy = map.clone();
        mark(&mut map, added, true);
        mark(&mut busy, added, true);
        if let Some(p) = &self.pending {
            mark(&mut busy, &p.runs, true);
        }
        let mut old: Runs = freed.to_vec();
        for (at, id, recs) in trees {
            let Some(recs) = recs else { continue };
            let f = self.whole(at)?;
            let t = self.tree(at)?;
            let mut bytes = build(&t, &recs, f.size, bs)?;
            // Se cresce, cresce di un bel po': meno traslochi e meno buchi.
            if bytes.len() as u64 > f.size {
                bytes = build(&t, &recs, bytes.len() as u64 * 3 / 2, bs)?;
            }
            let mut runs = Runs::new();
            take(&mut busy, self.total, (bytes.len() as u64 / bs) as u32, &mut runs)?;
            mark(&mut map, &runs, true);
            let mut off = 0;
            for &(s, n) in &runs {
                let len = (n as u64 * bs) as usize;
                self.d.write(s as u64 * bs, &bytes[off..off + len])?;
                off += len;
            }
            old.extend(self.runs(id, 0, &f)?);
            put_fork(&mut header, at, bytes.len() as u64, &runs);
        }
        let f = self.whole(ALLOC)?;
        let mut runs = Runs::new();
        take(&mut busy, self.total, f.blocks, &mut runs)?;
        mark(&mut map, &runs, true);
        old.extend(self.runs(6, 0, &f)?);
        put_fork(&mut header, ALLOC, f.size, &runs);
        mark(&mut map, &old, false);
        let free = (0..self.total).filter(|&b| !bit(&map, b)).count() as u32;
        let mut off = 0;
        for &(s, n) in &runs {
            let len = (n as u64 * bs) as usize;
            let mut chunk = vec![0; len];
            let have = map.len().saturating_sub(off).min(len);
            chunk[..have].copy_from_slice(&map[off..off + have]);
            self.d.write(s as u64 * bs, &chunk)?;
            off += len;
        }
        put32(&mut header, 48, free);
        put32(&mut header, 52, 0);
        put32(&mut header, 20, self.now);
        let count = be32(&header, 68).wrapping_add(1);
        put32(&mut header, 68, count);
        // Chi usa il registro, vedendo un altro nome qui, lo butta invece di rileggerlo.
        header[8..12].copy_from_slice(b"HvnX");
        let attrs = be32(&header, 4) & !INCONSISTENT | UNMOUNTED;
        put32(&mut header, 4, attrs);
        self.d.flush()?;
        // Da qui l'esito è incerto finché non è riuscito: se fallisce, sola lettura.
        self.ro = Some(Why::Dirty);
        // La copia vecchia si spegne prima: fsck.hfsplus, se la trova valida, le crede più che
        // alla principale. Così non è mai valida e diversa.
        let copy = self.copy_at();
        if !self.from_copy {
            self.d.write(copy, &[0; 512])?;
            self.d.flush()?;
        }
        self.d.write(1024, &header)?;
        self.d.flush()?;
        self.h = header;
        self.bitmap = map;
        self.from_copy = false;
        self.d.write(copy, &header)?;
        self.d.flush()?;
        self.ro = None;
        self.forget();
        Ok(())
    }

    /// La seconda intestazione: 1024 byte prima della fine del volume.
    pub(crate) fn copy_at(&self) -> u64 {
        let (end, len) = (self.total as u64 * self.bs as u64, self.d.len() & !511);
        if len >= end && len - end < self.bs as u64 {
            len - 1024
        } else {
            end - 1024
        }
    }

    pub(crate) fn w_create(&mut self, path: &str, replace: bool, size: Option<u64>) -> Result<u64, Error> {
        self.writable()?;
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        let (parent, n) = self.place(path)?;
        if let Some(old) = self.child(parent, &n)? {
            if old.is_dir() {
                return Err(Error::IsDir);
            }
            if !replace {
                return Err(Error::Exists);
            }
        }
        self.load_bitmap()?;
        if size.is_some_and(|s| s.div_ceil(self.bs as u64) + self.reserve() > be32(&self.h, 48) as u64) {
            return Err(Error::Full);
        }
        let h = self.next_handle();
        self.pending = Some(Pending { h, parent, name: n, replace, runs: Vec::new(), size: 0, tail: Vec::new(), failed: false });
        Ok(h)
    }

    /// Blocchi tenuti da parte: senza spazio per un catalogo nuovo non si potrebbe nemmeno cancellare.
    fn reserve(&self) -> u64 {
        let size = |at| fork(&self.h, at).blocks as u64;
        2 * (size(CATALOG) + size(ALLOC) + size(EXTENTS) + size(ATTRS)) + 8
    }

    /// Scrive blocchi interi in posti liberi.
    fn put_blocks(&mut self, p: &mut Pending, data: &[u8]) -> Result<(), Error> {
        let bs = self.bs as usize;
        let n = (data.len() / bs) as u32;
        let had: u64 = p.runs.iter().map(|r| r.1 as u64).sum();
        if had + n as u64 + self.reserve() > be32(&self.h, 48) as u64 {
            return Err(Error::Full);
        }
        let mut map = self.bitmap.clone();
        mark(&mut map, &p.runs, true);
        take(&mut map, self.total, n, &mut p.runs)?;
        // I blocchi nuovi sono la coda dei gruppi.
        let mut skip = had;
        let mut off = 0;
        for &(s, c) in &p.runs {
            if skip >= c as u64 {
                skip -= c as u64;
                continue;
            }
            let len = (c as u64 - skip) as usize * bs;
            self.d.write((s as u64 + skip) * bs as u64, &data[off..off + len])?;
            off += len;
            skip = 0;
        }
        Ok(())
    }

    pub(crate) fn w_append(&mut self, h: u64, data: &[u8]) -> Result<(), Error> {
        let mut p = match self.pending.take() {
            Some(p) if p.h == h && !p.failed => p,
            other => {
                self.pending = other;
                return Err(Error::NotFound);
            }
        };
        p.size += data.len() as u64;
        p.tail.extend_from_slice(data);
        let whole = p.tail.len() / self.bs as usize * self.bs as usize;
        let mut r = Ok(());
        if whole > 0 {
            let rest = p.tail.split_off(whole);
            let full = core::mem::replace(&mut p.tail, rest);
            r = self.put_blocks(&mut p, &full);
        }
        p.failed = r.is_err();
        self.pending = Some(p);
        r
    }

    pub(crate) fn w_close(&mut self, h: u64, keep: bool) -> Result<(), Error> {
        let mut p = match self.pending.take() {
            Some(p) if p.h == h => p,
            other => {
                self.pending = other;
                return Err(Error::NotFound);
            }
        };
        if !keep {
            return Ok(());
        }
        if p.failed {
            return Err(Error::Io);
        }
        self.writable()?;
        if !p.tail.is_empty() {
            let mut last = core::mem::take(&mut p.tail);
            last.resize(self.bs as usize, 0);
            self.put_blocks(&mut p, &last)?;
        }
        let mut cat = self.catalog()?;
        let mut header = self.h;
        let mut drop = Removal::default();
        if let Some(old) = self.child(p.parent, &p.name)? {
            if old.is_dir() || !p.replace {
                return Err(Error::Exists);
            }
            self.unlink(&mut cat, &mut header, &old, &mut drop)?;
            self.bump(&mut cat, p.parent, -1, 0)?;
        }
        let id = be32(&header, 64);
        if !(16..u32::MAX).contains(&id) {
            return Err(Error::Unsupported("identificativi finiti"));
        }
        put32(&mut header, 64, id + 1);
        let files = be32(&header, 32).wrapping_add(1);
        put32(&mut header, 32, files);
        let mut v = vec![0; 248];
        put16(&mut v, 0, 2);
        put16(&mut v, 2, HAS_THREAD);
        put32(&mut v, 8, id);
        for at in [12, 16, 20, 24] {
            put32(&mut v, at, self.now);
        }
        put16(&mut v, 42, 0o100644);
        put_fork(&mut v, 88, p.size, &p.runs);
        insert(&mut cat, p.parent, &p.name, v, self.sensitive)?;
        insert(&mut cat, id, &[], thread(4, p.parent, &p.name), self.sensitive)?;
        self.bump(&mut cat, p.parent, 1, 0)?;
        self.commit(header, [(CATALOG, 4, Some(cat)), (EXTENTS, 3, drop.extents), (ATTRS, 8, drop.attrs)], &p.runs, &drop.freed)
    }

    /// Toglie un file (o una cartella vuota) dalle voci; il contenuto della cartella lo aggiorna chi chiama.
    fn unlink(&mut self, cat: &mut Vec<Rec>, header: &mut [u8; 512], f: &Found, out: &mut Removal) -> Result<(), Error> {
        let id = f.id();
        // Voci immutabili, e collegamenti fissi: toccarli a metà romperebbe gli altri nomi.
        if f.data[40] & 0x06 != 0 || f.data[41] & 0x06 != 0 {
            return Err(Error::Unsupported("file bloccato"));
        }
        if !f.is_dir() && (f.data[48..56] == *b"hlnkhfs+" || f.data[48..56] == *b"fdrpMACS") {
            return Err(Error::Unsupported("collegamento fisso"));
        }
        if be16(&f.data, 2) & 0x20 != 0 {
            return Err(Error::Unsupported("collegamento fisso"));
        }
        if f.is_dir() {
            if be32(&f.data, 4) != 0 || cat.iter().any(|r| be32(&r.0, 2) == id && r.0.len() > 8) {
                return Err(Error::NotEmpty);
            }
        } else {
            for (at, kind) in [(88, 0u8), (168, 0xFF)] {
                let fk = fork(&f.data, at);
                let runs = self.runs(id, kind, &fk)?;
                if fk.blocks as u64 > fk.runs.iter().map(|r| r.1 as u64).sum::<u64>() {
                    let mut all = match out.extents.take() {
                        Some(x) => x,
                        None => {
                            let t = self.tree(EXTENTS)?;
                            t.all(&mut self.d, self.bs)?
                        }
                    };
                    all.retain(|r| r.0.len() < 12 || be32(&r.0, 4) != id || r.0[2] != kind);
                    out.extents = Some(all);
                }
                out.freed.extend(runs);
            }
        }
        if fork(&self.h, ATTRS).size > 0 {
            let t = self.tree(ATTRS)?;
            let mut all = t.all(&mut self.d, self.bs)?;
            let mine = |r: &Rec| r.0.len() >= 8 && be32(&r.0, 4) == id;
            if all.iter().any(mine) {
                // Attributi grandi con blocchi propri: non si trattano.
                if all.iter().any(|r| mine(r) && (r.1.len() < 4 || be32(&r.1, 0) != 0x10)) {
                    return Err(Error::Unsupported("attributi estesi grandi"));
                }
                all.retain(|r| !mine(r));
                out.attrs = Some(all);
            }
        }
        delete(cat, f.parent, &f.name)?;
        let t = key(id, &[]);
        if let Some(i) = cat.iter().position(|r| r.0 == t) {
            cat.remove(i);
        }
        let at = if f.is_dir() { 36 } else { 32 };
        let n = be32(header, at).checked_sub(1).ok_or(Error::Corrupt)?;
        put32(header, at, n);
        Ok(())
    }

    pub(crate) fn w_mkdir(&mut self, path: &str) -> Result<(), Error> {
        self.writable()?;
        let (parent, n) = self.place(path)?;
        if self.child(parent, &n)?.is_some() {
            return Err(Error::Exists);
        }
        let mut cat = self.catalog()?;
        let mut header = self.h;
        let id = be32(&header, 64);
        if !(16..u32::MAX).contains(&id) {
            return Err(Error::Unsupported("identificativi finiti"));
        }
        put32(&mut header, 64, id + 1);
        let dirs = be32(&header, 36).wrapping_add(1);
        put32(&mut header, 36, dirs);
        let up = folder_at(&cat, parent)?;
        let mut v = vec![0; 88];
        put16(&mut v, 0, 1);
        put16(&mut v, 2, be16(&cat[up].1, 2) & FOLDER_COUNT);
        put32(&mut v, 8, id);
        for at in [12, 16, 20, 24] {
            put32(&mut v, at, self.now);
        }
        put16(&mut v, 42, 0o40755);
        insert(&mut cat, parent, &n, v, self.sensitive)?;
        insert(&mut cat, id, &[], thread(3, parent, &n), self.sensitive)?;
        self.bump(&mut cat, parent, 1, 1)?;
        self.commit(header, [(CATALOG, 4, Some(cat)), (EXTENTS, 3, None), (ATTRS, 8, None)], &[], &[])
    }

    pub(crate) fn w_remove(&mut self, path: &str) -> Result<(), Error> {
        self.writable()?;
        let f = self.find(path)?.ok_or(Error::Name)?;
        let mut cat = self.catalog()?;
        let mut header = self.h;
        let mut drop = Removal::default();
        self.unlink(&mut cat, &mut header, &f, &mut drop)?;
        self.bump(&mut cat, f.parent, -1, if f.is_dir() { -1 } else { 0 })?;
        self.commit(header, [(CATALOG, 4, Some(cat)), (EXTENTS, 3, drop.extents), (ATTRS, 8, drop.attrs)], &[], &drop.freed)
    }

    pub(crate) fn w_rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.writable()?;
        let f = self.find(from)?.ok_or(Error::Name)?;
        let (parent, n) = self.place(to)?;
        if let Some(other) = self.child(parent, &n)? {
            // Cambiare solo maiuscole è lo stesso file.
            if other.id() != f.id() || other.parent != f.parent {
                return Err(Error::Exists);
            }
        }
        if f.data[40] & 0x06 != 0 || f.data[41] & 0x06 != 0 || be16(&f.data, 2) & 0x20 != 0 {
            return Err(Error::Unsupported("file bloccato o collegamento"));
        }
        let mut cat = self.catalog()?;
        // Una cartella non entra in se stessa.
        let (mut up, mut turns) = (parent, 0);
        while f.is_dir() && up != ROOT {
            turns += 1;
            if up == f.id() || turns > 1000 {
                return Err(Error::Name);
            }
            up = be32(&cat[folder_at(&cat, up)?].0, 2);
        }
        let dirs = if f.is_dir() { 1 } else { 0 };
        delete(&mut cat, f.parent, &f.name)?;
        insert(&mut cat, parent, &n, f.data.clone(), self.sensitive)?;
        let t = key(f.id(), &[]);
        if let Some(i) = cat.iter().position(|r| r.0 == t) {
            cat[i].1 = thread(if f.is_dir() { 3 } else { 4 }, parent, &n);
        }
        self.bump(&mut cat, f.parent, -1, -dirs)?;
        self.bump(&mut cat, parent, 1, dirs)?;
        self.commit(self.h, [(CATALOG, 4, Some(cat)), (EXTENTS, 3, None), (ATTRS, 8, None)], &[], &[])
    }
}

/// Ciò che una cancellazione cambia fuori dal catalogo.
#[derive(Default)]
struct Removal {
    extents: Option<Vec<Rec>>,
    attrs: Option<Vec<Rec>>,
    freed: Runs,
}

/// File spezzati in più di otto pezzi e attributi estesi: chi scrive qui non li crea, quindi le
/// prove li compongono a mano e fsck.hfsplus li giudica prima e dopo la cancellazione.
#[cfg(test)]
mod tests {
    use super::*;
    use haiku_vol::test::Mem;
    use haiku_vol::Fs;

    fn fsck(img: &[u8], what: &str) {
        let p = std::env::temp_dir().join(std::format!("haiku-mac-unit-{}.img", std::process::id()));
        std::fs::write(&p, img).unwrap();
        let o = std::process::Command::new("fsck.hfsplus").arg("-fn").arg(&p).output().unwrap();
        std::fs::remove_file(&p).unwrap();
        let text = std::string::String::from_utf8_lossy(&o.stdout);
        assert!(o.status.success() && text.contains("appears to be OK"), "{what}:\n{text}");
    }

    fn open(img: &[u8]) -> Hfs<Mem> {
        Hfs::open(Mem::new(img.to_vec())).unwrap()
    }

    #[test]
    fn spezzato_e_con_attributi() {
        let mut m = Mem::new(vec![0; 8 << 20]);
        crate::format(&mut m, "Prova", 1).unwrap();
        let mut fs = Hfs::open(m).unwrap();
        let free0 = fs.info().unwrap().free;
        let data: Vec<u8> = (0..20 * 4096u32).map(|i| (i / 4096 + i % 251) as u8).collect();
        fs.write("/f", &data).unwrap();
        // I 20 blocchi vanno uno sì e uno no, lontano.
        let f = fs.find("/f").unwrap().unwrap();
        let old = fork(&f.data, 88).runs;
        let new: Runs = (0..20).map(|i| (1000 + 2 * i, 1)).collect();
        for (i, r) in new.iter().enumerate() {
            fs.d.write(r.0 as u64 * 4096, &data[i * 4096..][..4096]).unwrap();
        }
        let mut cat = fs.catalog().unwrap();
        let i = cat.iter().position(|r| r.0 == key(ROOT, &[b'f' as u16])).unwrap();
        put_fork(&mut cat[i].1, 88, data.len() as u64, &new[..8].to_vec());
        put32(&mut cat[i].1, 100, 20);
        put16(&mut cat[i].1, 2, HAS_THREAD | 4);
        let ext: Vec<Rec> = new[8..]
            .chunks(8)
            .enumerate()
            .map(|(n, c)| {
                let mut k = vec![0; 12];
                put16(&mut k, 0, 10);
                put32(&mut k, 4, f.id());
                put32(&mut k, 8, 8 + 8 * n as u32);
                let mut v = vec![0; 64];
                for (j, r) in c.iter().enumerate() {
                    put32(&mut v, 8 * j, r.0);
                    put32(&mut v, 8 * j + 4, r.1);
                }
                (k, v)
            })
            .collect();
        let name: Vec<u16> = "com.example.nota".encode_utf16().collect();
        let mut k = vec![0; 14];
        put16(&mut k, 0, 12 + 2 * name.len() as u16);
        put32(&mut k, 4, f.id());
        put16(&mut k, 12, name.len() as u16);
        for c in name {
            k.extend(c.to_be_bytes());
        }
        let mut v = vec![0; 20];
        put32(&mut v, 0, 0x10);
        put32(&mut v, 12, 4);
        v[16..20].copy_from_slice(b"ciao");
        let h = fs.h;
        fs.commit(h, [(CATALOG, 4, Some(cat)), (EXTENTS, 3, Some(ext)), (ATTRS, 8, Some(vec![(k, v)]))], &new, &old).unwrap();
        let img = fs.d.data.clone();
        fsck(&img, "composto");

        let mut fs = open(&img);
        let mut back = vec![0; data.len()];
        assert_eq!(fs.read("/f", 0, &mut back).unwrap(), data.len());
        assert!(back == data);
        fs.rename("/f", "/g").unwrap();
        fsck(&fs.d.data, "rinominato");
        let moved = fs.d.data.clone();
        fs.d.written = 0;
        fs.remove("/g").unwrap();
        fsck(&fs.d.data, "cancellato");
        assert!(crate::check(&mut fs.d).unwrap().ok());
        assert_eq!(fs.info().unwrap().free, free0);
        // La corrente tolta durante la cancellazione.
        for cut in 0..fs.d.written {
            let mut m = Mem::new(moved.clone());
            m.power = cut;
            let _ = Hfs::open(&mut m).unwrap().remove("/g");
            let mut fs = open(&m.data);
            if fs.find("/g").is_ok() {
                let mut back = vec![0; data.len()];
                fs.read("/g", 0, &mut back).unwrap();
                assert!(back == data, "taglio {cut}");
            }
            let r = crate::check(&mut Mem::new(m.data.clone())).unwrap();
            assert!(r.problems.iter().all(|p| p.what.starts_with("La copia")), "taglio {cut}: {r:?}");
        }
    }

    /// Una mappa che dà per liberi blocchi usati: non ci si scrive.
    #[test]
    fn mappa_sbagliata_non_si_scrive() {
        let mut m = Mem::new(vec![0; 8 << 20]);
        crate::format(&mut m, "Prova", 1).unwrap();
        let at = fork(&m.data[1024..1536], ALLOC).runs[0].0 as usize * 4096;
        m.data[at..at + 4096].fill(0);
        let before = m.data.clone();
        let mut fs = Hfs::open(m).unwrap();
        assert_eq!(fs.write("/x", b"x"), Err(Error::ReadOnly(Why::Dirty)));
        assert_eq!(fs.mkdir("/y"), Err(Error::ReadOnly(Why::Dirty)));
        assert!(fs.d.data == before);
    }
}
