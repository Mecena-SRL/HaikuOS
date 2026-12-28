//! APFS: formattazione e scrittura. Ogni cambiamento va in blocchi che il salvataggio di prima
//! tiene liberi; il superblocco nuovo si scrive per ultimo: resta lo stato vecchio o il nuovo.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use haiku_vol::{Disk, Error};

use crate::apfs::{le16, le32, le64, seal};
use crate::apfs_vol::*;

pub fn w16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn w32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn w64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// Intestazione di un oggetto e somma.
fn finish(b: &mut [u8], oid: u64, xid: u64, kind: u32, sub: u32) {
    w64(b, 8, oid);
    w64(b, 16, xid);
    w32(b, 24, kind);
    w32(b, 28, sub);
    seal(b);
}

/// Chi scrive: lo stato letto dal disco più i blocchi presi in questo giro.
pub struct Writer {
    pub v: Vol,
    /// Lo spazio dell'ultimo salvataggio: quei blocchi non si toccano.
    pub old: Vec<u8>,
    /// Blocchi di un file ancora aperto.
    pub pending: Vec<u8>,
    cursor: u64,
}

impl Writer {
    pub fn new(v: Vol) -> Writer {
        Writer { old: v.map.clone(), pending: vec![0; v.map.len()], v, cursor: 0 }
    }

    fn is_free(&self, i: u64) -> bool {
        !bit(&self.old, i) && !bit(&self.v.map, i) && !bit(&self.pending, i)
    }

    /// Blocchi che si possono prendere adesso.
    pub fn free(&self) -> u64 {
        let used = |i: usize| (self.old[i] | self.v.map[i] | self.pending[i]).count_ones() as u64;
        let n = (self.v.blocks / 8) as usize;
        let tail = (n as u64 * 8..self.v.blocks).filter(|&i| self.is_free(i)).count() as u64;
        n as u64 * 8 - (0..n).map(used).sum::<u64>() + tail
    }

    /// Fino a `max` blocchi di fila: (primo, quanti).
    pub fn take(&mut self, max: u64) -> Result<(u64, u64), Error> {
        let n = self.v.blocks;
        for i in 0..n {
            let at = (self.cursor + i) % n;
            if self.is_free(at) {
                let mut len = 1;
                while len < max && at + len < n && self.is_free(at + len) {
                    len += 1;
                }
                self.cursor = at + len;
                return Ok((at, len));
            }
        }
        Err(Error::Full)
    }

    /// Un blocco per una struttura, subito segnato.
    fn one(&mut self) -> Result<u64, Error> {
        let (at, _) = self.take(1)?;
        set(&mut self.v.map, at, true);
        Ok(at)
    }

    /// Scrive un oggetto fisico in un blocco nuovo.
    fn put<D: Disk>(&mut self, d: &mut D, mut b: Vec<u8>, oid: Option<u64>, kind: u32, sub: u32) -> Result<u64, Error> {
        let at = self.one()?;
        finish(&mut b, oid.unwrap_or(at), self.v.xid + 1, kind, sub);
        d.write(at * BS, &b)?;
        Ok(at)
    }

    /// Una mappa degli oggetti con queste voci (oid → blocco).
    fn omap<D: Disk>(&mut self, d: &mut D, entries: &[(u64, u64, u64)], flags: u32, meta: &mut Vec<u64>) -> Result<u64, Error> {
        let pairs: Pairs = entries
            .iter()
            .map(|&(oid, xid, at)| {
                let mut k = vec![0; 16];
                w64(&mut k, 0, oid);
                w64(&mut k, 8, xid);
                let mut v = vec![0; 16];
                w32(&mut v, 4, BS as u32);
                w64(&mut v, 8, at);
                (k, v)
            })
            .collect();
        let root = build(&pairs, Some((16, 16)), 0x12, &mut |b, is_root| {
            let at = self.put(d, b, None, 0x4000_0000 | if is_root { 2 } else { 3 }, 0x0B)?;
            meta.push(at);
            Ok(at)
        })?;
        let mut o = vec![0; B];
        w32(&mut o, 32, flags);
        w32(&mut o, 40, 0x4000_0002);
        w32(&mut o, 44, 0x4000_0002);
        w64(&mut o, 48, root);
        let at = self.put(d, o, None, 0x4000_000B, 0)?;
        meta.push(at);
        Ok(at)
    }

    /// Un salvataggio nuovo con lo stato in memoria. Se torna `Err` lo stato va riletto.
    pub fn commit<D: Disk>(&mut self, d: &mut D) -> Result<(), Error> {
        let xid = self.v.xid + 1;
        for at in core::mem::take(&mut self.v.meta) {
            set(&mut self.v.map, at, false);
        }
        let mut meta = Vec::new();
        let mut next = le64(&self.v.nx, 88)?;
        let root_oid = le64(&self.v.vsb, 136)?;

        // L'albero dei file: oggetti virtuali, con la loro mappa.
        let recs = core::mem::take(&mut self.v.recs);
        let pairs: Pairs = recs.values().cloned().collect();
        self.v.recs = recs;
        let mut map = Vec::new();
        build(&pairs, None, 0x40, &mut |b, is_root| {
            let oid = if is_root {
                root_oid
            } else {
                next += 1;
                next - 1
            };
            let at = self.put(d, b, Some(oid), if is_root { 2 } else { 3 }, 0x0E)?;
            meta.push(at);
            map.push((oid, xid, at));
            Ok(oid)
        })?;
        map.sort_unstable();
        let vomap = self.omap(d, &map, self.v.vomap_flags, &mut meta)?;

        let pairs: Pairs = self
            .v
            .ext
            .iter()
            .map(|(&at, &(len, owner, refs))| {
                let mut v = vec![0; 20];
                w64(&mut v, 0, len);
                w64(&mut v, 8, owner);
                w32(&mut v, 16, refs);
                ((2 << 60 | at).to_le_bytes().to_vec(), v)
            })
            .collect();
        let eroot = build(&pairs, None, 0x50, &mut |b, is_root| {
            let at = self.put(d, b, None, 0x4000_0000 | if is_root { 2 } else { 3 }, 0x0F)?;
            meta.push(at);
            Ok(at)
        })?;

        let data: u64 = self.v.ext.values().map(|e| e.0 & ((1 << 60) - 1)).sum();
        let mut v = self.v.vsb.clone();
        // Blocchi del volume: le sue strutture, l'albero delle istantanee e i dati.
        let count = meta.len() as u64 + 1 + data;
        let was = le64(&v, 88)?;
        let (got, lost) = (le64(&v, 224)?, le64(&v, 232)?);
        w64(&mut v, 224, got.wrapping_add(count.saturating_sub(was)));
        w64(&mut v, 232, lost.wrapping_add(was.saturating_sub(count)));
        w64(&mut v, 88, count);
        w64(&mut v, 128, vomap);
        w64(&mut v, 144, eroot);
        let void = le64(&v, 8)?;
        finish(&mut v, void, xid, 0x0D, 0);
        let vat = self.one()?;
        d.write(vat * BS, &v)?;
        meta.push(vat);
        let comap = self.omap(d, &[(void, xid, vat)], 1, &mut meta)?;

        self.space(d, xid)?;

        // Il salvataggio: oggetti effimeri, la loro mappa, poi il superblocco.
        let nx = &self.v.nx;
        let (dn, dbase) = (le32(nx, 104)? as u64, le64(nx, 112)?);
        let (pn, pbase) = (le32(nx, 108)? as u64, le64(nx, 120)?);
        let (dnext, pnext) = (le32(nx, 128)? as u64, le32(nx, 132)? as u64);
        let total: u64 = self.v.eph.iter().map(|e| e.data.len() as u64 / BS).sum();
        // Il salvataggio di prima non si deve sovrascrivere.
        if dn < 4 || total * 2 > pn || self.v.eph.len() > 101 {
            return Err(Error::Unsupported("area dei salvataggi troppo piccola"));
        }
        let mut cpm = vec![0; B];
        w32(&mut cpm, 32, 1);
        w32(&mut cpm, 36, self.v.eph.len() as u32);
        let mut at = pnext % pn;
        for (i, e) in self.v.eph.iter_mut().enumerate() {
            let size = e.data.len();
            let (kind, sub, oid) = (le32(&e.data, 24)?, le32(&e.data, 28)?, e.oid);
            finish(&mut e.data, oid, xid, kind, sub);
            let m = 40 + 40 * i;
            w32(&mut cpm, m, e.kind);
            w32(&mut cpm, m + 4, e.sub);
            w32(&mut cpm, m + 8, size as u32);
            w64(&mut cpm, m + 16, e.fs);
            w64(&mut cpm, m + 24, e.oid);
            w64(&mut cpm, m + 32, pbase + at);
            for block in e.data.chunks(B) {
                d.write((pbase + at) * BS, block)?;
                at = (at + 1) % pn;
            }
        }
        let slot = dbase + dnext % dn;
        finish(&mut cpm, slot, xid, 0x4000_000C, 0);
        d.write(slot * BS, &cpm)?;
        let mut nx = self.v.nx.clone();
        w64(&mut nx, 88, next);
        w64(&mut nx, 96, xid + 1);
        w32(&mut nx, 128, ((dnext + 2) % dn) as u32);
        w32(&mut nx, 132, at as u32);
        w32(&mut nx, 136, (dnext % dn) as u32);
        w32(&mut nx, 140, 2);
        w32(&mut nx, 144, (pnext % pn) as u32);
        w32(&mut nx, 148, total as u32);
        w64(&mut nx, 160, comap);
        finish(&mut nx, 1, xid, 0x8000_0001, 0);
        d.flush()?;
        d.write((dbase + (dnext + 1) % dn) * BS, &nx)?;
        d.flush()?;
        // La copia nel blocco 0 (come allo smontaggio). Ciò che cambia sta tutto nel primo settore:
        // anche interrotta, resta la vecchia o la nuova.
        d.write(0, &nx)?;
        d.flush()?;

        self.v.nx = nx;
        self.v.vsb = v;
        self.v.xid = xid;
        self.v.meta = meta;
        self.old.copy_from_slice(&self.v.map);
        Ok(())
    }

    /// Mappe dei pezzi e blocchi di informazioni cambiati (nella riserva interna), e il gestore.
    fn space<D: Disk>(&mut self, d: &mut D, xid: u64) -> Result<(), Error> {
        let nx_sm = le64(&self.v.nx, 152)?;
        let i = self.v.eph.iter().position(|e| e.oid == nx_sm).ok_or(Error::Corrupt)?;
        let mut sm = core::mem::take(&mut self.v.eph[i].data);
        let (ip_n, bm_n) = (le64(&sm, 152)?, le32(&sm, 164)? as u64);
        let (bm_base, ip_base) = (le64(&sm, 168)?, le64(&sm, 176)?);
        let (blocks, per_cib) = (self.v.blocks, 126);
        let ip_old = self.v.ip_map.clone();
        let mut ip = ip_old.clone();
        let take_ip = |ip: &mut Vec<u8>| {
            let at = (0..ip_n).find(|&i| !bit(&ip_old, i) && !bit(ip, i)).ok_or(Error::Full)?;
            set(ip, at, true);
            Ok::<u64, Error>(ip_base + at)
        };
        let changed: Vec<bool> = (0..self.v.chunks.len()).map(|c| self.v.map[c * B..][..B] != self.old[c * B..][..B]).collect();
        let off = le32(&sm, 80)? as usize;
        let mut free = 0;
        for ci in 0..self.v.cibs.len() {
            let first = ci * per_cib;
            let n = (self.v.chunks.len() - first).min(per_cib);
            let mut c = vec![0; B];
            w32(&mut c, 32, ci as u32);
            w32(&mut c, 36, n as u32);
            for j in 0..n {
                let k = first + j;
                if changed[k] {
                    let at = take_ip(&mut ip)?;
                    d.write(at * BS, &self.v.map[k * B..][..B])?;
                    if self.v.chunks[k].1 != 0 {
                        set(&mut ip, self.v.chunks[k].1 - ip_base, false);
                    }
                    self.v.chunks[k] = (xid, at);
                }
                let start = k as u64 * PER_CHUNK;
                let len = (blocks - start).min(PER_CHUNK);
                let used: u64 = self.v.map[k * B..][..B].iter().map(|b| b.count_ones() as u64).sum();
                free += len - used;
                let e = 40 + 32 * j;
                w64(&mut c, e, self.v.chunks[k].0);
                w64(&mut c, e + 8, start);
                w32(&mut c, e + 16, len as u32);
                w32(&mut c, e + 20, (len - used) as u32);
                w64(&mut c, e + 24, self.v.chunks[k].1);
            }
            if self.v.cibs[ci] == 0 || changed[first..first + n].contains(&true) {
                let at = take_ip(&mut ip)?;
                finish(&mut c, at, xid, 0x4000_0007, 0);
                d.write(at * BS, &c)?;
                if self.v.cibs[ci] != 0 {
                    set(&mut ip, self.v.cibs[ci] - ip_base, false);
                }
                self.v.cibs[ci] = at;
            }
            w64(&mut sm, off + 8 * ci, self.v.cibs[ci]);
        }
        w64(&mut sm, 72, free);

        // La mappa della riserva va nel prossimo blocco libero del suo anello.
        let (head, tail) = (le16(&sm, 320)? as u64, le16(&sm, 322)? as u64);
        let next_at = le32(&sm, 332)? as usize;
        let cur_at = le32(&sm, 328)? as usize;
        let cur = le16(&sm, cur_at)?;
        if head >= bm_n || tail >= bm_n || head == tail || next_at + 2 * bm_n as usize > sm.len() {
            return Err(Error::Corrupt);
        }
        let new_head = le16(&sm, next_at + 2 * head as usize)? as u16;
        w16(&mut sm, next_at + 2 * head as usize, 0xFFFF);
        w16(&mut sm, next_at + 2 * tail as usize, cur as u16);
        w16(&mut sm, next_at + 2 * cur, 0xFFFF);
        w16(&mut sm, 320, new_head);
        w16(&mut sm, 322, cur as u16);
        w16(&mut sm, cur_at, head as u16);
        let xid_at = le32(&sm, 324)? as usize;
        w64(&mut sm, xid_at, xid);
        d.write((bm_base + head) * BS, &ip)?;
        self.v.ip_map = ip;
        self.v.eph[i].data = sm;
        Ok(())
    }
}

/// Un albero con queste voci, in ordine: scrive i nodi dal basso con `place(nodo, è la cima)`,
/// che torna l'identificativo da mettere nel padre. `fixed`: misure fisse di chiave e valore.
pub fn build(pairs: &[(Vec<u8>, Vec<u8>)], fixed: Option<(usize, usize)>, flags: u32, place: &mut dyn FnMut(Vec<u8>, bool) -> Result<u64, Error>) -> Result<u64, Error> {
    let toc = if fixed.is_some() { 4 } else { 8 };
    let longest = |i: usize| pairs.iter().map(|p| [&p.0, &p.1][i].len()).max().unwrap_or(0);
    let (klen, vlen) = (longest(0).max(fixed.map_or(0, |f| f.0)), longest(1).max(fixed.map_or(0, |f| f.1)));
    let table = |n: usize, leaf: bool| match fixed {
        Some((k, v)) => (B - 56) / (4 + k + if leaf { v } else { 8 }) * 4,
        None => (8 * n).next_multiple_of(64).max(64),
    };
    let mut level = 0u16;
    let mut entries: Vec<(Vec<u8>, Vec<u8>)> = pairs.to_vec();
    let (mut nodes, total) = (0u64, pairs.len() as u64);
    loop {
        let leaf = level == 0;
        let fits = |from: usize, to: usize, root: bool| {
            let body: usize = entries[from..to].iter().map(|e| e.0.len() + e.1.len()).sum();
            let n = to - from;
            let t = table(n, leaf);
            fixed.is_none_or(|_| n <= t / toc) && 56 + t + body + if root { 40 } else { 0 } <= B
        };
        let root = fits(0, entries.len(), true);
        let mut up = Vec::new();
        let mut from = 0;
        while from < entries.len() || root && from == 0 {
            let mut to = if root { entries.len() } else { from };
            while !root && to < entries.len() && fits(from, to + 1, false) {
                to += 1;
            }
            if !root && to == from {
                return Err(Error::Unsupported("voce più grande di un nodo"));
            }
            let mut b = vec![0; B];
            let n = to - from;
            let t = table(n, leaf);
            w16(&mut b, 32, root as u16 | (leaf as u16) << 1 | if fixed.is_some() { 4 } else { 0 });
            w16(&mut b, 34, level);
            w32(&mut b, 36, n as u32);
            w16(&mut b, 42, t as u16);
            let end = B - if root { 40 } else { 0 };
            let (mut k, mut v) = (0, 0);
            for (i, (key, val)) in entries[from..to].iter().enumerate() {
                let e = 56 + toc * i;
                v += val.len();
                if fixed.is_some() {
                    w16(&mut b, e, k as u16);
                    w16(&mut b, e + 2, v as u16);
                } else {
                    for (j, x) in [k, key.len(), v, val.len()].into_iter().enumerate() {
                        w16(&mut b, e + 2 * j, x as u16);
                    }
                }
                b[56 + t + k..][..key.len()].copy_from_slice(key);
                b[end - v..][..val.len()].copy_from_slice(val);
                k += key.len();
            }
            w16(&mut b, 44, k as u16);
            w16(&mut b, 46, (end - v - 56 - t - k) as u16);
            w16(&mut b, 48, 0xFFFF);
            w16(&mut b, 52, 0xFFFF);
            nodes += 1;
            if root {
                let i = B - 40;
                w32(&mut b, i, flags);
                w32(&mut b, i + 4, B as u32);
                w32(&mut b, i + 8, fixed.map_or(0, |f| f.0) as u32);
                w32(&mut b, i + 12, fixed.map_or(0, |f| f.1) as u32);
                w32(&mut b, i + 16, klen as u32);
                w32(&mut b, i + 20, vlen as u32);
                w64(&mut b, i + 24, total);
                w64(&mut b, i + 32, nodes);
                return place(b, true);
            }
            let id = place(b, false)?;
            up.push((entries[from].0.clone(), id.to_le_bytes().to_vec()));
            from = to;
        }
        entries = up;
        level += 1;
        if level > 10 {
            return Err(Error::Unsupported("albero troppo profondo"));
        }
    }
}

/// Un contenitore nuovo con un volume, senza distinzione tra maiuscole e minuscole.
pub fn format<D: Disk>(d: &mut D, label: &str, serial: u64) -> Result<(), Error> {
    let blocks = d.len() / BS;
    if !(131_072..=MAX_BLOCKS).contains(&blocks) {
        return Err(Error::Unsupported("APFS: da 512 MiB a 1 TiB"));
    }
    if label.is_empty() || label.len() > 255 || label.contains(['\0', '/']) {
        return Err(Error::Name);
    }
    const DESC: u64 = 8;
    const DATA: u64 = 64;
    let chunk_n = blocks.div_ceil(PER_CHUNK);
    let cib_n = chunk_n.div_ceil(126);
    let ip_n = 3 * (chunk_n + cib_n);
    let bm_base = 1 + DESC + DATA;
    let ip_base = bm_base + 16;
    let uuid = |salt: u64| {
        let mut u = [0; 16];
        u[..8].copy_from_slice(&(serial ^ salt).to_le_bytes());
        u[8..].copy_from_slice(&serial.rotate_left(29).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(salt).to_le_bytes());
        // Versione e variante di un UUID casuale.
        u[6] = u[6] & 0x0F | 0x40;
        u[8] = u[8] & 0x3F | 0x80;
        u
    };

    // Il vecchio non deve ricomparire: via il blocco 0 e i salvataggi.
    let zero = vec![0; B];
    for i in 0..ip_base {
        d.write(i * BS, &zero)?;
    }
    d.flush()?;

    let mut nx = vec![0; B];
    nx[32..36].copy_from_slice(b"NXSB");
    w32(&mut nx, 36, BS as u32);
    w64(&mut nx, 40, blocks);
    w64(&mut nx, 64, 2);
    nx[72..88].copy_from_slice(&uuid(1));
    w64(&mut nx, 88, 0x404 + 4);
    w32(&mut nx, 104, DESC as u32);
    w32(&mut nx, 108, DATA as u32);
    w64(&mut nx, 112, 1);
    w64(&mut nx, 120, 1 + DESC);
    w64(&mut nx, 152, 0x400);
    w64(&mut nx, 168, 0x401);
    w32(&mut nx, 180, blocks.div_ceil(131_072).min(100) as u32);
    w64(&mut nx, 184, 0x402);
    w64(&mut nx, 1312, 8 << 32 | 4 << 16 | 1);

    let mut sm = vec![0; B];
    w32(&mut sm, 32, BS as u32);
    w32(&mut sm, 36, PER_CHUNK as u32);
    w32(&mut sm, 40, 126);
    w32(&mut sm, 44, 507);
    w64(&mut sm, 48, blocks);
    w64(&mut sm, 56, chunk_n);
    w32(&mut sm, 64, cib_n as u32);
    w32(&mut sm, 80, 384);
    w32(&mut sm, 128, 384 + 8 * cib_n as u32);
    w32(&mut sm, 148, 16);
    w64(&mut sm, 152, ip_n);
    w32(&mut sm, 160, 1);
    w32(&mut sm, 164, 16);
    w64(&mut sm, 168, bm_base);
    w64(&mut sm, 176, ip_base);
    w64(&mut sm, 208, 0x404);
    // Limiti delle code come li calcola `mkapfs` (provati con `apfsck` a varie misure).
    w16(&mut sm, 224, if ip_n <= 1127 { 1 } else { ip_n.div_ceil(1127).max(3).min(512) as u16 });
    w64(&mut sm, 248, 0x405);
    let main = match blocks {
        0..262_144 => blocks.div_ceil(4544),
        262_144..1_048_576 => blocks.div_ceil(2272),
        _ => 512,
    };
    w16(&mut sm, 264, main.min(512) as u16);
    // Anello delle mappe della riserva: la 0 è in uso, le altre in coda.
    w16(&mut sm, 320, 1);
    w16(&mut sm, 322, 15);
    w32(&mut sm, 324, 336);
    w32(&mut sm, 328, 344);
    w32(&mut sm, 332, 352);
    for i in 0..16u16 {
        w16(&mut sm, 352 + 2 * i as usize, if i == 0 || i == 15 { 0xFFFF } else { i + 1 });
    }
    w32(&mut sm, 24, 0x8000_0005);

    let mut reaper = vec![0; B];
    w64(&mut reaper, 32, 1);
    w32(&mut reaper, 64, 1);
    w32(&mut reaper, 108, B as u32 - 112);
    w32(&mut reaper, 24, 0x8000_0011);

    let mut eph = vec![
        Eph { kind: 0x8000_0005, sub: 0, fs: 0, oid: 0x400, data: sm },
        Eph { kind: 0x8000_0011, sub: 0, fs: 0, oid: 0x401, data: reaper },
    ];
    for oid in [0x404, 0x405] {
        let mut tree = Vec::new();
        build(&[], Some((16, 8)), 0x0C, &mut |b, _| {
            tree = b;
            Ok(0)
        })?;
        w32(&mut tree, 24, 0x8000_0002);
        w32(&mut tree, 28, 9);
        eph.push(Eph { kind: 0x8000_0002, sub: 9, fs: 0, oid, data: tree });
    }

    let mut vsb = vec![0; B];
    vsb[32..36].copy_from_slice(b"APSB");
    w64(&mut vsb, 8, 0x402);
    w64(&mut vsb, 40, 2);
    w64(&mut vsb, 56, 1);
    w16(&mut vsb, 96, 5);
    w32(&mut vsb, 104, 6);
    w16(&mut vsb, 112, 1);
    w32(&mut vsb, 116, 2);
    w32(&mut vsb, 120, 0x4000_0002);
    w32(&mut vsb, 124, 0x4000_0002);
    w64(&mut vsb, 136, 0x403);
    w64(&mut vsb, 176, 16);
    vsb[240..256].copy_from_slice(&uuid(2));
    w64(&mut vsb, 264, 1);
    vsb[272..279].copy_from_slice(b"HaikuOS");
    w64(&mut vsb, 312, 1);
    vsb[704..704 + label.len()].copy_from_slice(label.as_bytes());
    w32(&mut vsb, 960, 3);

    let mut map = vec![0; (chunk_n * BS) as usize];
    for i in (0..1 + DESC + DATA).chain(bm_base..ip_base + ip_n) {
        set(&mut map, i, true);
    }
    let v = Vol { nx, xid: 0, blocks, eph, vsb, recs: Recs::new(), ext: BTreeMap::new(), vomap_flags: 0, meta: Vec::new(), map, chunks: vec![(1, 0); chunk_n as usize], cibs: vec![0; cib_n as usize], ip_map: vec![0; B], limits: None };
    let mut w = Writer::new(v);
    // Tutti i pezzi vanno scritti la prima volta.
    w.old = vec![0; w.v.map.len()];
    w.v.ip_map = vec![0; B];

    // Le due cartelle di partenza e l'albero (vuoto) delle istantanee.
    for (id, name) in [(2, &b"root\0"[..]), (3, &b"private-dir\0"[..])] {
        crate::apfs_ops::add_root(&mut w.v.recs, id, name);
    }
    let mut snap = Vec::new();
    build(&[], None, 0x50, &mut |b, _| {
        snap = b;
        Ok(0)
    })?;
    // Il primo salvataggio è il numero 1; il blocco dell'albero delle istantanee resta suo.
    let at = w.put(d, snap, None, 0x4000_0002, 0x10)?;
    w64(&mut w.v.vsb, 152, at);
    w.commit(d)
}
