//! Scrittura: dati e record nuovi vanno in spazio libero, poi la cartella passa al nuovo indice
//! cambiando un puntatore. Un record con `0` collegamenti è di scarto (lo libera `repair`).

use crate::*;
use alloc::string::String;

pub(crate) fn al8(n: usize) -> usize {
    (n + 7) & !7
}

/// Intestazione comune degli attributi; il numero d'istanza si assegna in [`set_attrs`].
fn head(t: u32, name: &str, body: usize, nonres: bool) -> (Vec<u8>, usize) {
    let n = utf16(name);
    let no = if nonres { 64 } else { 24 };
    let at = al8(no + n.len() * 2);
    let mut a = vec![0; al8(at + body)];
    let len = a.len() as u32;
    put(&mut a, 0, &t.to_le_bytes());
    put(&mut a, 4, &len.to_le_bytes());
    a[8] = nonres as u8;
    a[9] = n.len() as u8;
    put(&mut a, 10, &(no as u16).to_le_bytes());
    put(&mut a, 14, &0xFFFFu16.to_le_bytes());
    for (i, c) in n.iter().enumerate() {
        put(&mut a, no + i * 2, &c.to_le_bytes());
    }
    (a, at)
}

pub(crate) fn resident(t: u32, name: &str, v: &[u8]) -> Vec<u8> {
    let (mut a, at) = head(t, name, v.len(), false);
    put(&mut a, 16, &(v.len() as u32).to_le_bytes());
    put(&mut a, 20, &(at as u16).to_le_bytes());
    a[22] = (t == NAME) as u8;
    put(&mut a, at, v);
    a
}

fn pack(runs: &Runs) -> Vec<u8> {
    // Byte necessari a un intero con segno.
    let width = |v: i64| (1..8).find(|&n| v << (64 - 8 * n) >> (64 - 8 * n) == v).unwrap_or(8);
    let (mut out, mut prev) = (Vec::new(), 0i64);
    for &(lcn, len) in runs {
        let ls = width(len as i64);
        let d = lcn as i64 - prev;
        let os = if lcn == SPARSE { 0 } else { width(d) };
        out.push((os << 4 | ls) as u8);
        out.extend_from_slice(&len.to_le_bytes()[..ls]);
        out.extend_from_slice(&d.to_le_bytes()[..os]);
        if lcn != SPARSE {
            prev = lcn as i64;
        }
    }
    out.push(0);
    out
}

pub(crate) fn nonresident(t: u32, name: &str, runs: &Runs, size: u64, cs: u64) -> Vec<u8> {
    let p = pack(runs);
    let (mut a, at) = head(t, name, p.len(), true);
    let n: u64 = runs.iter().map(|r| r.1).sum();
    put(&mut a, 24, &n.wrapping_sub(1).to_le_bytes());
    put(&mut a, 32, &(at as u16).to_le_bytes());
    for (o, v) in [(40, n * cs), (48, size), (56, size)] {
        put(&mut a, o, &v.to_le_bytes());
    }
    put(&mut a, at, &p);
    a
}

/// Un record vuoto e in uso.
pub(crate) fn blank(rs: usize, n: u64, seq: u16, flags: u16) -> Vec<u8> {
    let mut r = vec![0; rs];
    let usa = rs / 512 + 1;
    let first = al8(0x30 + usa * 2);
    put(&mut r, 0, b"FILE");
    for (o, v) in [(4, 0x30), (6, usa as u16), (16, seq), (20, first as u16), (22, flags), (0x30, 1)] {
        put(&mut r, o, &v.to_le_bytes());
    }
    put(&mut r, 24, &(first as u32 + 8).to_le_bytes());
    put(&mut r, 28, &(rs as u32).to_le_bytes());
    put(&mut r, 0x2C, &(n as u32).to_le_bytes());
    put(&mut r, first, &[0xFF; 4]);
    r
}

/// Riscrive gli attributi (in ordine di tipo e nome) lasciando il resto com'era.
pub(crate) fn set_attrs(r: &mut [u8], mut at: Vec<Vec<u8>>) -> Res<()> {
    at.sort_by_cached_key(|a| (ty(a), name_of(a)));
    let mut o = g16(r, 0x14) as usize;
    if o + at.iter().map(|a| a.len()).sum::<usize>() + 8 > r.len() {
        return Err(Error::Unsupported("troppi attributi per un record"));
    }
    let mut next = g16(r, 0x28);
    for a in &mut at {
        if g16(a, 14) == 0xFFFF {
            put(a, 14, &next.to_le_bytes());
            next += 1;
        }
        put(r, o, a);
        o += a.len();
    }
    put(r, o, &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0]);
    put(r, 24, &(o as u32 + 8).to_le_bytes());
    put(r, 0x28, &next.to_le_bytes());
    Ok(())
}

pub(crate) fn file_name(parent: u64, now: u64, alloc: u64, size: u64, flags: u32, name: &[u16]) -> Vec<u8> {
    let mut k = vec![0; 66 + name.len() * 2];
    put(&mut k, 0, &parent.to_le_bytes());
    for i in 0..4 {
        put(&mut k, 8 + i * 8, &now.to_le_bytes());
    }
    put(&mut k, 40, &alloc.to_le_bytes());
    put(&mut k, 48, &size.to_le_bytes());
    put(&mut k, 56, &flags.to_le_bytes());
    k[64] = name.len() as u8; // spazio dei nomi 0 (POSIX): nessun nome 8.3 da tenere in coppia
    for (i, c) in name.iter().enumerate() {
        put(&mut k, 66 + i * 2, &c.to_le_bytes());
    }
    k
}

/// Un nodo dell'indice: voci con il figlio alla loro sinistra, più il figlio di coda.
pub(crate) struct Node<'a> {
    pub ents: &'a [(Ent, Option<u64>)],
    pub last: Option<u64>,
}

fn entry(e: Option<&Ent>, child: Option<u64>) -> Vec<u8> {
    let k = e.map_or(&[][..], |e| &e.key);
    let len = al8(16 + k.len()) + if child.is_some() { 8 } else { 0 };
    let mut b = vec![0; len];
    put(&mut b, 0, &e.map_or(0, |e| e.r).to_le_bytes());
    put(&mut b, 8, &(len as u16).to_le_bytes());
    put(&mut b, 10, &(k.len() as u16).to_le_bytes());
    b[12] = child.is_some() as u8 | (e.is_none() as u8) << 1;
    put(&mut b, 16, k);
    if let Some(c) = child {
        put(&mut b, len - 8, &c.to_le_bytes());
    }
    b
}

/// Intestazione d'indice seguita dalle voci; `room` = spazio riservato alle voci.
pub(crate) fn node_bytes(n: &Node, start: usize, room: usize) -> Vec<u8> {
    let mut b = vec![0; start];
    for (e, c) in n.ents {
        b.extend(entry(Some(e), *c));
    }
    b.extend(entry(None, n.last));
    let used = b.len() as u32;
    put(&mut b, 0, &(start as u32).to_le_bytes());
    put(&mut b, 4, &used.to_le_bytes());
    put(&mut b, 8, &used.max((start + room) as u32).to_le_bytes());
    b[12] = n.last.is_some() as u8;
    b
}

/// Un blocco `INDX` pronto da scrivere.
pub(crate) fn index_block(blk: usize, vcn: u64, n: &Node) -> Vec<u8> {
    let usa = blk / 512 + 1;
    let start = al8(0x28 + usa * 2) - 24;
    let mut b = vec![0; 24];
    put(&mut b, 0, b"INDX");
    put(&mut b, 4, &0x28u16.to_le_bytes());
    put(&mut b, 6, &(usa as u16).to_le_bytes());
    put(&mut b, 16, &vcn.to_le_bytes());
    b.extend(node_bytes(n, start, blk - 24 - start));
    b.resize(blk, 0);
    put(&mut b, 0x28, &1u16.to_le_bytes());
    protect(&mut b);
    b
}

/// Costruisce l'albero dal basso: scrive i nodi con `emit` (che dice il loro VCN) e torna la cima.
fn build(ents: Vec<Ent>, blk: usize, emit: &mut dyn FnMut(Node) -> Res<u64>) -> Res<u64> {
    let room = blk - 24 - al8(0x28 + (blk / 512 + 1) * 2) + 24 - 64;
    let mut level: Vec<(Ent, Option<u64>)> = ents.into_iter().map(|e| (e, None)).collect();
    let mut last = None;
    loop {
        let (mut up, mut node, mut used) = (Vec::new(), Vec::new(), 0);
        let total = level.len();
        for (i, (e, c)) in level.into_iter().enumerate() {
            let size = al8(16 + e.key.len()) + 8;
            if used + size > room && !node.is_empty() {
                // La voce che non ci sta sale; se è l'ultima sale quella prima.
                let (sep, child, next) = if i + 1 < total {
                    (e, c, None)
                } else {
                    let (s, sc): (Ent, Option<u64>) = node.pop().ok_or(Error::Corrupt)?;
                    (s, sc, Some((e, c)))
                };
                let vcn = emit(Node { ents: &node, last: child })?;
                up.push((sep, Some(vcn)));
                node.clear();
                used = 0;
                if let Some(x) = next {
                    used = size;
                    node.push(x);
                }
            } else {
                used += size;
                node.push((e, c));
            }
        }
        let vcn = emit(Node { ents: &node, last })?;
        if up.is_empty() {
            return Ok(vcn);
        }
        (level, last) = (up, Some(vcn));
    }
}

/// Valore di `$INDEX_ROOT` di una cartella.
pub(crate) fn index_root(blk: usize, cs: u64, node: &Node) -> Vec<u8> {
    let mut v = vec![0; 16];
    put(&mut v, 0, &NAME.to_le_bytes());
    put(&mut v, 4, &1u32.to_le_bytes());
    put(&mut v, 8, &(blk as u32).to_le_bytes());
    v[12] = (blk as u64 / if cs <= blk as u64 { cs } else { 512 }) as u8;
    v.extend(node_bytes(node, 16, 0));
    v
}

/// Un record da riscrivere in due settori si mette prima qui: la firma, il numero e la somma in un
/// settore, poi il record. Windows non lo legge (il journal è vuoto); `repair` sì.
const REDO: u64 = 8192;
const REDO_SIGN: &[u8; 8] = b"HAIKUREC";

fn sum(n: u64, b: &[u8]) -> u64 {
    b.iter().fold(0xCBF2_9CE4_8422_2325 ^ n, |h, &x| (h ^ x as u64).wrapping_mul(0x100_0000_01B3))
}

/// Il file in scrittura a pezzi. I suoi cluster sono presi solo in memoria: sul disco non cambia
/// nessun metadato fino alla chiusura, e se manca la corrente prima non resta niente.
pub(crate) struct Open {
    h: u64,
    path: String,
    replace: bool,
    size: u64,
    /// Quanto può crescere.
    max: u64,
    pub runs: Runs,
    /// Coda non ancora scritta: meno di un settore, o tutto il file se può stare nel record.
    buf: Vec<u8>,
}

/// Il file che si sostituisce: record, attributi, estensioni dei dati.
type Old = (u64, Vec<Vec<u8>>, Runs);

/// Aggiunge estensioni, unendo quelle contigue.
fn join(runs: &mut Runs, more: Runs) {
    for x in more {
        match runs.last_mut() {
            Some(l) if l.0 + l.1 == x.0 => l.1 += x.1,
            _ => runs.push(x),
        }
    }
}

impl<D: Disk> Ntfs<D> {
    pub(crate) fn sync(&mut self) -> Res<()> {
        self.disk.flush()
    }

    /// Scrive dati dall'inizio di un flusso, a settori interi.
    pub(crate) fn write_runs(&mut self, runs: &Runs, mut off: u64, data: &[u8]) -> Res<()> {
        let (mut start, mut done) = (0, 0);
        for &(lcn, len) in runs {
            let end = start + len * self.cs;
            if done < data.len() && off < end {
                let k = (end - off).min((data.len() - done) as u64) as usize;
                if lcn == SPARSE || lcn + len > self.clusters {
                    return Err(Error::Corrupt);
                }
                self.disk.write(lcn * self.cs + off - start, &data[done..done + k])?;
                done += k;
                off += k as u64;
            }
            start = end;
        }
        if done < data.len() {
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    /// Settori da scrivere, in un ordine in cui il record è sempre il vecchio o il nuovo. Vero se un
    /// ordine così non c'è: prima il record va messo al sicuro (`save_redo`).
    fn plan(&mut self, n: u64, new: &[u8]) -> Res<(Vec<u8>, Vec<usize>, bool)> {
        let old = self.raw(n)?;
        let mut two = false;
        let mut new = new.to_vec();
        protect(&mut new);
        let mut d: Vec<usize> = (0..self.rs / 512).filter(|i| old[i * 512..][..512] != new[i * 512..][..512]).collect();
        // Se tutto ciò che conta sta nel primo settore (dopo c'è al più la coda del segno di fine),
        // è quel settore che decide.
        if d.len() > 1 && g32(&new, 24) > 512 {
            two = &old[..4] == b"FILE" && g16(&old, 22) & 1 != 0 && g32(&old, 24) > 512;
            // I primi record servono per trovare `$LogFile`: per loro non c'è rete.
            if two && (n < 4 || self.redo_place()?.is_none()) {
                return Err(Error::Unsupported("record troppo pieno per cambiarlo senza rischi"));
            }
            let k = (d[0] == 0) as usize;
            d.rotate_left(k);
        }
        Ok((new, d, two))
    }

    /// In fondo a `$LogFile`, che durante una modifica è vuoto (`begin`): da dove, e in quali tratti.
    fn redo_place(&mut self) -> Res<Option<(Runs, u64)>> {
        let s = stream(&self.file(2)?, DATA, "")?.ok_or(Error::Corrupt)?;
        Ok((s.res.is_none() && s.size >= 65536).then(|| (s.runs, (s.size - REDO) & !511)))
    }

    /// Il record `n` com'era deciso, se una scrittura si è fermata tra i suoi settori.
    pub(crate) fn load_redo(&mut self) -> Res<Option<(u64, Vec<u8>)>> {
        let Some((runs, at)) = self.redo_place()? else { return Ok(None) };
        let mut b = vec![0; 512 + self.rs];
        self.read_runs(&runs, at, &mut b)?;
        let n = g64(&b, 8);
        let ok = &b[..8] == REDO_SIGN && n >= 4 && n < self.records && g64(&b, 16) == sum(n, &b[512..]);
        Ok(ok.then(|| (n, b.split_off(512))))
    }

    fn save_redo(&mut self, n: u64, new: &[u8]) -> Res<()> {
        let (runs, at) = self.redo_place()?.ok_or(Error::Corrupt)?;
        let mut b = vec![0; 512];
        b[..8].copy_from_slice(REDO_SIGN);
        put(&mut b, 8, &n.to_le_bytes());
        put(&mut b, 16, &sum(n, new).to_le_bytes());
        b.extend_from_slice(new);
        self.write_runs(&runs, at, &b)?;
        self.sync()
    }

    /// `$LogFile` torna vuoto anche in fondo.
    fn clear_redo(&mut self) -> Res<()> {
        let Some((runs, at)) = self.redo_place()? else { return Ok(()) };
        self.write_runs(&runs, at, &vec![0xFF; 512 + self.rs])?;
        self.redo = None;
        self.sync()
    }

    /// Finisce la scrittura interrotta tra due settori (`repair`).
    pub(crate) fn finish_redo(&mut self) -> Res<()> {
        if let Some((n, new)) = self.redo.clone() {
            let m = self.mft.clone();
            self.write_runs(&m, n * self.rs as u64, &new)?;
            self.sync()?;
        }
        self.clear_redo()
    }

    pub(crate) fn commit(&mut self, n: u64, r: &[u8]) -> Res<()> {
        let (new, d, two) = self.plan(n, r)?;
        let m = self.mft.clone();
        if two {
            self.save_redo(n, &new)?;
        }
        for &i in &d {
            // Barriera prima e dopo il settore che decide.
            if i == 0 {
                self.sync()?;
            }
            self.write_runs(&m, n * self.rs as u64 + i as u64 * 512, &new[i * 512..][..512])?;
            if i == 0 {
                self.sync()?;
            }
        }
        if two {
            self.sync()?;
            self.clear_redo()?;
        }
        if n < self.mirrored {
            self.disk.write(self.mirror * self.cs + n * self.rs as u64, &new)?;
        }
        self.sync()
    }

    /// Segna o toglie «sporco».
    pub(crate) fn set_dirty(&mut self, on: bool) -> Res<()> {
        let mut r = self.rec(3)?;
        let mut at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        let a = at.iter_mut().find(|a| ty(a) == VOLUME_INFO).ok_or(Error::Corrupt)?;
        let o = g16(a, 20) as usize + 10;
        let f = g16(a, o) & !1 | on as u16;
        put(a, o, &f.to_le_bytes());
        set_attrs(&mut r, at)?;
        self.commit(3, &r)
    }

    /// Prima di toccare: volume sporco e vecchio journal svuotato (Windows non deve rifarlo).
    pub(crate) fn begin(&mut self) -> Res<()> {
        self.set_dirty(true)?;
        let s = stream(&self.file(2)?, DATA, "")?.ok_or(Error::Corrupt)?;
        let mut h = [0; 4];
        self.pull(&s, 0, &mut h)?;
        if &h == b"RSTR" {
            let ff = vec![0xFF; 65536];
            let mut o = 0;
            while o < s.size {
                let k = (s.size - o).min(65536) as usize;
                self.write_runs(&s.runs, o, &ff[..k])?;
                o += k as u64;
            }
            self.sync()?;
        }
        Ok(())
    }

    /// Esegue una modifica. Se non si può finire in sicurezza si rimette tutto a posto; per ogni
    /// altro intoppo il volume resta sporco e si legge soltanto.
    fn change(&mut self, f: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        let r = self.begin().and_then(|_| f(self));
        let done = match r {
            Ok(()) => self.set_dirty(false),
            Err(Error::Unsupported(_) | Error::Full) => self.undo(),
            Err(e) => Err(e),
        };
        if done.is_err() {
            self.ro = Some(Why::Dirty);
        }
        r.and(done)
    }

    fn writable(&self) -> Res<()> {
        self.ro.map_or(Ok(()), |w| Err(Error::ReadOnly(w)))
    }

    pub(crate) fn used(&self, c: u64) -> bool {
        self.map[c as usize / 8] >> (c % 8) & 1 != 0
    }

    /// Segna i cluster (in memoria e su disco).
    pub(crate) fn mark(&mut self, runs: &Runs, on: bool) -> Res<()> {
        let mut dirty = Vec::new();
        for &(lcn, len) in runs {
            if lcn == SPARSE {
                continue;
            }
            for c in lcn..(lcn + len).min(self.clusters) {
                let (i, bit) = (c as usize / 8, 1 << (c % 8));
                self.map[i] = if on { self.map[i] | bit } else { self.map[i] & !bit };
                if dirty.last() != Some(&(i / 512)) {
                    dirty.push(i / 512);
                }
            }
        }
        let r = self.map_runs.clone();
        for s in dirty {
            let mut b = [0xFF; 512];
            let part = &self.map[s * 512..self.map.len().min(s * 512 + 512)];
            b[..part.len()].copy_from_slice(part);
            self.write_runs(&r, s as u64 * 512, &b)?;
        }
        Ok(())
    }

    /// Sceglie `n` cluster liberi a partire da `from`, saltando quelli di `held`.
    fn pick(&self, mut n: u64, from: u64, held: &Runs) -> Res<Runs> {
        let mut out: Runs = Vec::new();
        for c in (from..self.clusters).chain(0..from.min(self.clusters)) {
            if n == 0 {
                break;
            }
            if !self.used(c) && !held.iter().any(|r| (r.0..r.0 + r.1).contains(&c)) {
                join(&mut out, vec![(c, 1)]);
                n -= 1;
            }
        }
        if n > 0 {
            return Err(Error::Full);
        }
        Ok(out)
    }

    /// Prende `n` cluster liberi (mai quelli del file in scrittura).
    pub(crate) fn alloc(&mut self, n: u64, from: u64) -> Res<Runs> {
        let held = self.open.as_ref().map_or_else(Vec::new, |o| o.runs.clone());
        let out = self.pick(n, from, &held)?;
        self.mark(&out, true)?;
        Ok(out)
    }

    fn room_for(&mut self, bytes: u64) -> Res<()> {
        // Margine per indici e $MFT.
        if self.info()?.free < bytes + 64 * self.cs.max(4096) {
            return Err(Error::Full);
        }
        Ok(())
    }

    pub(crate) fn mft_bit(&mut self, n: u64, on: bool) -> Res<()> {
        let s = stream(&self.file(0)?, BITMAP, "")?.ok_or(Error::Corrupt)?;
        if s.res.is_some() {
            return Err(Error::Unsupported("bitmap di $MFT residente"));
        }
        let mut b = [0; 512];
        self.read_runs(&s.runs, n / 4096 * 512, &mut b)?;
        let bit = 1 << (n % 8);
        let i = (n / 8 % 512) as usize;
        b[i] = if on { b[i] | bit } else { b[i] & !bit };
        self.write_runs(&s.runs, n / 4096 * 512, &b)
    }

    /// Un record libero (segnato preso) e la sua sequenza; allunga `$MFT` se serve.
    fn new_record(&mut self) -> Res<(u64, u16)> {
        let map = self.load(0, BITMAP, "")?;
        for n in FIRST_USER..self.records {
            if map.get(n as usize / 8).is_some_and(|b| b >> (n % 8) & 1 == 0) {
                let r = self.raw(n)?;
                if &r[..4] != b"FILE" || g16(&r, 22) & 1 == 0 {
                    self.mft_bit(n, true)?;
                    return Ok((n, if &r[..4] == b"FILE" { g16(&r, 16).max(1) } else { 1 }));
                }
            }
        }
        self.grow_mft()?;
        self.new_record()
    }

    fn grow_mft(&mut self) -> Res<()> {
        let mut r = self.rec(0)?;
        let mut at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        if at.iter().any(|a| ty(a) == LIST) {
            return Err(Error::Unsupported("$MFT con lista di attributi"));
        }
        let s = stream(&at, BITMAP, "")?.ok_or(Error::Corrupt)?;
        let room: u64 = s.runs.iter().map(|x| x.1 * self.cs).sum();
        // Di metà in metà (con un tetto): $MFT resta in poche estensioni.
        let add = (self.records / 2).clamp(64, 16384).next_multiple_of((self.cs / self.rs as u64).max(8));
        let count = self.records + add;
        let bytes = count.div_ceil(64) * 8;
        if s.res.is_some() || bytes > room {
            return Err(Error::Unsupported("bitmap di $MFT piena"));
        }
        let new = self.alloc((add * self.rs as u64).div_ceil(self.cs), self.mft.last().map_or(0, |x| x.0 + x.1))?;
        for i in 0..add {
            let mut e = blank(self.rs, self.records + i, 1, 0);
            protect(&mut e);
            self.write_runs(&new, i * self.rs as u64, &e)?;
        }
        // Zeri nella parte di bitmap che diventa valida.
        let from = s.init.min(s.size);
        let mut b = vec![0; (bytes.div_ceil(512) * 512 - from / 512 * 512) as usize];
        self.read_runs(&s.runs, from / 512 * 512, &mut b)?;
        b[(from % 512) as usize..].fill(0);
        self.write_runs(&s.runs, from / 512 * 512, &b)?;
        self.sync()?;
        let mut all = self.mft.clone();
        all.extend(new);
        for a in &mut at {
            if ty(a) == DATA && a[9] == 0 {
                let id = g16(a, 14);
                *a = nonresident(DATA, "", &all, count * self.rs as u64, self.cs);
                put(a, 14, &id.to_le_bytes());
            } else if ty(a) == BITMAP {
                put(a, 48, &bytes.max(s.size).to_le_bytes());
                put(a, 56, &bytes.max(s.size).to_le_bytes());
            }
        }
        set_attrs(&mut r, at)?;
        self.commit(0, &r)?;
        self.mft = all;
        self.records = count;
        Ok(())
    }

    /// Libera un record (la sequenza avanza: i vecchi riferimenti non valgono più).
    pub(crate) fn drop_record(&mut self, n: u64) -> Res<()> {
        let mut r = self.rec(n)?;
        let f = g16(&r, 22) & !1;
        let seq = g16(&r, 16).wrapping_add(1).max(1);
        put(&mut r, 22, &f.to_le_bytes());
        put(&mut r, 16, &seq.to_le_bytes());
        self.commit(n, &r)?;
        self.mft_bit(n, false)
    }

    pub(crate) fn set_links(&mut self, n: u64, links: u16) -> Res<()> {
        let mut r = self.rec(n)?;
        put(&mut r, 18, &links.to_le_bytes());
        self.commit(n, &r)
    }

    /// Scrive un record nuovo, ancora di nessuno (0 collegamenti).
    fn new_file(&mut self, n: u64, seq: u16, flags: u16, at: Vec<Vec<u8>>) -> Res<()> {
        let mut r = blank(self.rs, n, seq, flags);
        set_attrs(&mut r, at)?;
        let m = self.mft.clone();
        let mut old = vec![0; self.rs];
        self.read_runs(&m, n * self.rs as u64, &mut old)?;
        // Lo stesso numero di controllo di prima, e il primo settore (che dice «in uso») per ultimo:
        // se manca la corrente a metà il record resta libero e leggibile.
        let usn = g16(&old, g16(&old, 4) as usize % (self.rs - 1));
        if &old[..4] == b"FILE" && usn != 0 {
            put(&mut r, 0x30, &usn.to_le_bytes());
        }
        protect(&mut r);
        self.write_runs(&m, n * self.rs as u64 + 512, &r[512..])?;
        self.sync()?;
        self.write_runs(&m, n * self.rs as u64, &r[..512])?;
        if n < self.mirrored {
            self.disk.write(self.mirror * self.cs + n * self.rs as u64, &r)?;
        }
        self.sync()
    }

    /// Cambia il contenuto di una cartella: indice nuovo accanto al vecchio, poi un puntatore.
    pub(crate) fn dir_update(&mut self, dir: u64, gone: &dyn Fn(&Ent) -> bool, add: Vec<Ent>) -> Res<()> {
        self.editable(dir)?;
        let mut r = self.rec(dir)?;
        let at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        let root = stream(&at, INDEX_ROOT, I30)?.and_then(|s| s.res).ok_or(Error::NotDir)?;
        let blk = g32(&root, 8) as usize;
        let mut ents = self.index(dir)?;
        ents.retain(|e| !gone(e));
        ents.extend(add);
        ents.sort_by_cached_key(|e| (self.upper(&e.name()), e.name()));

        let ia = stream(&at, INDEX_ALLOC, I30)?;
        let mut map = stream(&at, BITMAP, I30)?.and_then(|b| b.res).unwrap_or_default();
        let mut runs = ia.as_ref().map_or_else(Vec::new, |s| s.runs.clone());
        let have = ia.map_or(0, |s| s.size) / blk as u64;
        let taken = |i: u64| map.get(i as usize / 8).is_some_and(|b| b >> (i % 8) & 1 != 0);
        let mut need = 0;
        build(ents.clone(), blk, &mut |_| {
            need += 1;
            Ok(0)
        })?;
        let mut slots: Vec<u64> = (0..have).filter(|&i| !taken(i)).take(need).collect();
        // Si raddoppia: poche estensioni, così l'attributo resta piccolo nel record.
        let count = if slots.len() < need { (have * 2).max(have + (need - slots.len()) as u64) } else { have };
        slots.extend((have..count).take(need - slots.len()));

        // 1. Spazio e blocchi presi, con il vecchio indice ancora al suo posto.
        map.resize(map.len().max(count.div_ceil(64) as usize * 8), 0);
        for &i in &slots {
            map[i as usize / 8] |= 1 << (i % 8);
        }
        if count > have {
            let held: u64 = runs.iter().map(|x| x.1).sum();
            let want = (count * blk as u64).div_ceil(self.cs);
            let after = runs.last().map_or(self.clusters / 2, |x| x.0 + x.1);
            join(&mut runs, self.alloc(want.saturating_sub(held), after)?);
        }
        let mut at: Vec<Vec<u8>> = at;
        let bytes = runs.iter().map(|x| x.1).sum::<u64>() * self.cs / blk as u64 * blk as u64;
        let replace = |at: &mut Vec<Vec<u8>>, t: u32, a: Vec<u8>| {
            at.retain(|x| !(ty(x) == t && name_of(x) == utf16(I30)));
            at.push(a);
        };
        // La grandezza copre solo i blocchi usati davvero.
        let size = (count * blk as u64).min(bytes);
        replace(&mut at, INDEX_ALLOC, nonresident(INDEX_ALLOC, I30, &runs, size, self.cs));
        replace(&mut at, BITMAP, resident(BITMAP, I30, &map));
        set_attrs(&mut r, at.clone())?;
        self.commit(dir, &r)?;

        // 2. Nodi nuovi.
        let unit = if self.cs <= blk as u64 { self.cs } else { 512 };
        let mut next = slots.iter();
        let top = build(ents, blk, &mut |node| {
            let off = next.next().ok_or(Error::Corrupt)? * blk as u64;
            self.write_runs(&runs, off, &index_block(blk, off / unit, &node))?;
            Ok(off / unit)
        })?;
        self.sync()?;

        // 3. La radice passa al nuovo, poi si liberano i vecchi blocchi.
        let ptr = index_root(blk, self.cs, &Node { ents: &[], last: Some(top) });
        let mut at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        replace(&mut at, INDEX_ROOT, resident(INDEX_ROOT, I30, &ptr));
        set_attrs(&mut r, at.clone())?;
        self.commit(dir, &r)?;
        map.fill(0);
        for &i in &slots {
            map[i as usize / 8] |= 1 << (i % 8);
        }
        let mut at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        replace(&mut at, BITMAP, resident(BITMAP, I30, &map));
        set_attrs(&mut r, at)?;
        self.commit(dir, &r)
    }

    fn check_name(name: &str) -> Res<Vec<u16>> {
        let n = utf16(name);
        let bad = |c: char| c < ' ' || "\"*/:<>?\\|".contains(c);
        if n.is_empty() || n.len() > 255 || name.contains(bad) || name.ends_with(['.', ' ']) {
            return Err(Error::Name);
        }
        Ok(n)
    }

    /// Un file o una cartella esistente che si può toccare: (record, attributi).
    fn target(&mut self, dir: u64, e: &Ent) -> Res<(u64, Vec<Vec<u8>>)> {
        let n = e.r & NUM;
        if n < FIRST_USER {
            return Err(Error::Unsupported("file di sistema"));
        }
        let r = self.rec(n)?;
        if g16(&r, 16) != (e.r >> 48) as u16 || g16(&r, 22) & 1 == 0 {
            return Err(Error::Corrupt);
        }
        let at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        if at.iter().any(|a| ty(a) == LIST || ty(a) == REPARSE) {
            return Err(Error::Unsupported("file troppo spezzettato o collegamento"));
        }
        // Un solo nome vero (più l'eventuale 8.3): i collegamenti fisici non si toccano.
        let names: Vec<&[u8]> = at.iter().filter(|a| ty(a) == NAME).map(|a| value(a)).collect();
        if names.iter().filter(|v| v.get(65) != Some(&2)).count() != 1 || names.iter().any(|v| g64(v, 0) & NUM != dir) {
            return Err(Error::Unsupported("file con più collegamenti"));
        }
        Ok((n, at))
    }

    /// La cartella si può cambiare? Si guarda prima di toccare; torna quanto occupa il suo indice.
    fn editable(&mut self, n: u64) -> Res<u64> {
        let r = self.rec(n)?;
        let at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        if at.iter().any(|a| ty(a) == LIST || ty(a) == REPARSE) {
            return Err(Error::Unsupported("cartella troppo spezzettata o collegamento"));
        }
        if stream(&at, BITMAP, I30)?.is_some_and(|b| b.res.is_none()) {
            return Err(Error::Unsupported("cartella enorme"));
        }
        Ok(stream(&at, INDEX_ALLOC, I30)?.map_or(0, |s| s.size))
    }

    fn dir_ref(&mut self, n: u64) -> Res<u64> {
        let r = self.rec(n)?;
        if g16(&r, 22) & 2 == 0 {
            return Err(Error::NotDir);
        }
        Ok(n | (g16(&r, 16) as u64) << 48)
    }

    /// `$STANDARD_INFORMATION` e `$FILE_NAME` di una cosa nuova, con la sicurezza della cartella.
    fn fresh(&mut self, dir: u64, name: &[u16], size: u64, flags: u32) -> Res<(Vec<Vec<u8>>, Vec<u8>)> {
        let parent = self.dir_ref(dir)?;
        let sec = stream(&self.file(dir)?, SI, "")?.and_then(|s| s.res).map_or(0, |v| g32(&v, 52));
        let mut si = vec![0; if sec == 0 { 48 } else { 72 }];
        for i in 0..4 {
            put(&mut si, i * 8, &self.now.to_le_bytes());
        }
        put(&mut si, 32, &(flags & 0xFFFF).to_le_bytes());
        if sec != 0 {
            put(&mut si, 52, &sec.to_le_bytes());
        }
        let key = file_name(parent, self.now, size.next_multiple_of(8), size, flags, name);
        Ok((vec![resident(SI, "", &si), resident(NAME, "", &key)], key))
    }

    /// Dove andrebbe il file: cartella, nome, ciò che sostituisce e quanto occupa l'indice.
    fn place(&mut self, path: &str, replace: bool) -> Res<(u64, Vec<u16>, Option<Old>, u64)> {
        let (dir, name) = self.parent(path)?;
        let name16 = Self::check_name(name)?;
        self.dir_ref(dir)?;
        let old = match self.lookup(dir, &name16)? {
            None => None,
            Some(e) => {
                let (n, at) = self.target(dir, &e)?;
                if g16(&self.rec(n)?, 22) & 2 != 0 {
                    return Err(Error::IsDir);
                }
                if !replace {
                    return Err(Error::Exists);
                }
                let s = stream(&at, DATA, "")?.ok_or(Error::Corrupt)?;
                if s.flags & 0x40FF != 0 {
                    return Err(Error::Unsupported("file compresso o cifrato"));
                }
                Some((n, at, s.runs))
            }
        };
        Ok((dir, name16, old, self.editable(dir)?))
    }

    pub(crate) fn open_file(&mut self, path: &str, replace: bool, size: Option<u64>) -> Res<u64> {
        self.writable()?;
        if self.open.is_some() {
            return Err(Error::Busy);
        }
        let index = self.place(path, replace)?.3;
        self.room_for(size.unwrap_or(0) + 2 * index)?;
        let max = self.info()?.free.saturating_sub(64 * self.cs.max(4096) + 2 * index);
        self.handles += 1;
        let (h, path) = (self.handles, path.into());
        self.open = Some(Open { h, path, replace, size: 0, max, runs: Vec::new(), buf: Vec::new() });
        Ok(h)
    }

    pub(crate) fn append_file(&mut self, h: u64, data: &[u8]) -> Res<()> {
        self.writable()?;
        let mut o = self.open.take_if(|o| o.h == h).ok_or(Error::NotFound)?;
        let r = self.extend(&mut o, data);
        self.open = Some(o);
        r
    }

    fn extend(&mut self, o: &mut Open, data: &[u8]) -> Res<()> {
        let size = o.size + data.len() as u64;
        // Finché può stare nel record resta in memoria.
        if o.runs.is_empty() && size <= self.rs as u64 {
            o.buf.extend_from_slice(data);
            o.size = size;
            return Ok(());
        }
        if size > o.max {
            return Err(Error::Full);
        }
        let held: u64 = o.runs.iter().map(|x| x.1).sum();
        let after = o.runs.last().map_or(0, |x| x.0 + x.1);
        let more = self.pick(size.div_ceil(self.cs).saturating_sub(held), after, &o.runs)?;
        join(&mut o.runs, more);
        let mut at = o.size - o.buf.len() as u64;
        let (head, mut rest) = data.split_at((o.buf.len().next_multiple_of(512) - o.buf.len()).min(data.len()));
        o.buf.extend_from_slice(head);
        let mut r = Ok(());
        if o.buf.len() % 512 == 0 {
            r = self.write_runs(&o.runs, at, &o.buf);
            at += o.buf.len() as u64;
            let whole;
            (whole, rest) = rest.split_at(rest.len() / 512 * 512);
            r = r.and_then(|_| self.write_runs(&o.runs, at, whole));
            o.buf.clear();
            o.buf.extend_from_slice(rest);
        }
        if r.is_err() {
            self.ro = Some(Why::Dirty);
        }
        o.size = size;
        r
    }

    /// Con `keep` il file compare: record nuovo, poi la cartella passa a lui.
    pub(crate) fn close_file(&mut self, h: u64, keep: bool) -> Res<()> {
        let mut o = self.open.take_if(|o| o.h == h).ok_or(Error::NotFound)?;
        if !keep {
            return Ok(());
        }
        self.writable()?;
        // Nel frattempo la cartella può essere cambiata: si rilegge.
        let (dir, name16, old, index) = self.place(&o.path, o.replace)?;
        self.room_for(o.size + 2 * index)?;
        if !o.runs.is_empty() {
            let at = o.size - o.buf.len() as u64;
            o.buf.resize(o.buf.len().next_multiple_of(512), 0);
            self.write_runs(&o.runs, at, &o.buf)?;
        }
        self.change(|v| {
            v.mark(&o.runs, true)?;
            let size = o.size;
            let mut at = match &old {
                None => v.fresh(dir, &name16, size, 0x20)?.0,
                // Restano nomi, permessi e flussi con nome; l'identificativo di Windows si perde.
                Some((_, at, _)) => {
                    at.iter().filter(|a| !(ty(a) == DATA && a[9] == 0) && ty(a) != OBJECT_ID).cloned().collect()
                }
            };
            for a in at.iter_mut().filter(|a| ty(a) == SI) {
                let o = g16(a, 20) as usize;
                for i in 1..4 {
                    put(a, o + i * 8, &v.now.to_le_bytes());
                }
            }
            let others: usize = at.iter().map(|a| a.len()).sum();
            let mut runs = o.runs;
            let (stored, attr) = if runs.is_empty() && others + al8(o.buf.len()) + 96 <= v.rs {
                (size.next_multiple_of(8), resident(DATA, "", &o.buf))
            } else {
                if runs.is_empty() {
                    runs = v.alloc(size.div_ceil(v.cs), 0)?;
                    o.buf.resize(o.buf.len().next_multiple_of(512), 0);
                    v.write_runs(&runs, 0, &o.buf)?;
                }
                let n: u64 = runs.iter().map(|x| x.1).sum();
                (n * v.cs, nonresident(DATA, "", &runs, size, v.cs))
            };
            at.push(attr);
            let mut keys = Vec::new();
            for a in at.iter_mut().filter(|a| ty(a) == NAME) {
                let o = g16(a, 20) as usize;
                for (f, x) in [(40, stored), (48, size), (16, v.now)] {
                    put(a, o + f, &x.to_le_bytes());
                }
                keys.push(value(a).to_vec());
            }
            let (n, seq) = v.new_record()?;
            let links = keys.len() as u16;
            v.new_file(n, seq, 1, at)?;
            let gone = old.as_ref().map(|o| o.0);
            if let Some(o) = gone {
                v.set_links(o, 0)?;
            }
            let r = n | (seq as u64) << 48;
            v.dir_update(dir, &|e| Some(e.r & NUM) == gone, keys.into_iter().map(|key| Ent { r, key }).collect())?;
            v.set_links(n, links)?;
            if let Some((o, _, runs)) = &old {
                v.drop_record(*o)?;
                v.mark(runs, false)?;
            }
            Ok(())
        })
    }

    pub(crate) fn make_dir(&mut self, path: &str) -> Res<()> {
        self.writable()?;
        let (dir, name) = self.parent(path)?;
        let name16 = Self::check_name(name)?;
        self.dir_ref(dir)?;
        if self.lookup(dir, &name16)?.is_some() {
            return Err(Error::Exists);
        }
        let index = self.editable(dir)?;
        self.room_for(2 * index)?;
        self.change(|v| {
            let (mut at, key) = v.fresh(dir, &name16, 0, 0x1000_0000)?;
            let blk = 4096;
            let runs = v.alloc((blk as u64).div_ceil(v.cs), v.clusters / 2)?;
            v.write_runs(&runs, 0, &index_block(blk, 0, &Node { ents: &[], last: None }))?;
            let root = index_root(blk, v.cs, &Node { ents: &[], last: Some(0) });
            at.push(resident(INDEX_ROOT, I30, &root));
            at.push(nonresident(INDEX_ALLOC, I30, &runs, blk as u64, v.cs));
            at.push(resident(BITMAP, I30, &1u64.to_le_bytes()));
            let (n, seq) = v.new_record()?;
            v.new_file(n, seq, 3, at)?;
            v.dir_update(dir, &|_| false, vec![Ent { r: n | (seq as u64) << 48, key }])?;
            v.set_links(n, 1)
        })
    }

    pub(crate) fn delete(&mut self, path: &str) -> Res<()> {
        self.writable()?;
        let (dir, name) = self.parent(path)?;
        let e = self.lookup(dir, &utf16(name))?.ok_or(Error::NotFound)?;
        let (n, at) = self.target(dir, &e)?;
        if g16(&self.rec(n)?, 22) & 2 != 0 && !self.index(n)?.is_empty() {
            return Err(Error::NotEmpty);
        }
        let index = self.editable(dir)?;
        self.room_for(2 * index)?;
        self.change(|v| {
            v.set_links(n, 0)?;
            v.dir_update(dir, &|e| e.r & NUM == n, Vec::new())?;
            v.drop_record(n)?;
            for a in at.iter().filter(|a| a[8] != 0) {
                v.mark(&runs(a)?, false)?;
            }
            Ok(())
        })
    }

    /// Nuovo nome: prima la voce nuova, poi il record (un settore), poi via la vecchia.
    pub(crate) fn move_entry(&mut self, from: &str, to: &str) -> Res<()> {
        self.writable()?;
        let (d1, n1) = self.parent(from)?;
        let (d2, n2) = self.parent(to)?;
        let name = Self::check_name(n2)?;
        let e = self.lookup(d1, &utf16(n1))?.ok_or(Error::NotFound)?;
        let (n, mut at) = self.target(d1, &e)?;
        let parent = self.dir_ref(d2)?;
        let same = match self.lookup(d2, &name)? {
            Some(x) if x.r & NUM != n => return Err(Error::Exists),
            x => x.is_some(),
        };
        // Una cartella non va dentro se stessa.
        let mut up = d2;
        for _ in 0..1024 {
            if up == n {
                return Err(Error::Name);
            }
            if up == ROOT {
                break;
            }
            let a = self.file(up)?;
            up = g64(stream(&a, NAME, "")?.and_then(|s| s.res).ok_or(Error::Corrupt)?.as_slice(), 0) & NUM;
        }
        let mut key = e.key.clone();
        key.truncate(66);
        key.resize(66 + name.len() * 2, 0);
        put(&mut key, 0, &parent.to_le_bytes());
        key[64] = name.len() as u8;
        key[65] = 0;
        for (i, c) in name.iter().enumerate() {
            put(&mut key, 66 + i * 2, &c.to_le_bytes());
        }
        at.retain(|a| ty(a) != NAME);
        at.push(resident(NAME, "", &key));
        let mut r = self.rec(n)?;
        set_attrs(&mut r, at)?;
        put(&mut r, 18, &1u16.to_le_bytes());
        self.plan(n, &r)?; // se non si può, non si comincia
        let index = self.editable(d1)? + self.editable(d2)?;
        self.room_for(2 * index)?;
        self.change(|v| {
            let new = Ent { r: e.r, key: key.clone() };
            if same {
                v.dir_update(d1, &|x| x.r & NUM == n, vec![new])?;
                return v.commit(n, &r);
            }
            let fresh = |x: &Ent| x.r & NUM == n && g64(&x.key, 0) == parent && x.name() == name;
            v.dir_update(d2, &|_| false, vec![new])?;
            v.commit(n, &r)?;
            v.dir_update(d1, &|x| x.r & NUM == n && !fresh(x), Vec::new())
        })
    }
}
