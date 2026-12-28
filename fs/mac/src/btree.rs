//! Gli alberi di HFS+: lettura di un nodo alla volta e ricostruzione di un albero intero dalle sue voci.

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use haiku_vol::{Disk, Error};

use crate::{be16, be32, put16, put32};

/// Gruppi di blocchi: (primo, quanti).
pub type Runs = Vec<(u32, u32)>;
/// Una voce di foglia: chiave (con la sua lunghezza davanti) e dato.
pub type Rec = (Vec<u8>, Vec<u8>);

pub const LEAF: u8 = 0xFF;
pub const INDEX: u8 = 0;

/// Legge `buf` da `off` di un file fatto di `runs`.
pub fn read_runs<D: Disk>(d: &mut D, bs: u32, runs: &[(u32, u32)], mut off: u64, mut buf: &mut [u8]) -> Result<(), Error> {
    for &(start, count) in runs {
        if buf.is_empty() {
            break;
        }
        let len = count as u64 * bs as u64;
        if off >= len {
            off -= len;
            continue;
        }
        let n = (len - off).min(buf.len() as u64) as usize;
        let (a, b) = buf.split_at_mut(n);
        d.read(start as u64 * bs as u64 + off, a)?;
        buf = b;
        off = 0;
    }
    if buf.is_empty() {
        Ok(())
    } else {
        Err(Error::Corrupt)
    }
}

/// Ciò che dice il nodo di testa.
#[derive(Clone)]
pub struct Tree {
    pub runs: Runs,
    pub node: usize,
    pub depth: u16,
    pub root: u32,
    pub leaves: u32,
    pub first: u32,
    pub max_key: u16,
    pub total: u32,
    pub free: u32,
    pub clump: u32,
    pub kind: u8,
    pub compare: u8,
    pub attrs: u32,
}

impl Tree {
    pub fn open<D: Disk>(d: &mut D, bs: u32, runs: Runs, len: u64) -> Result<Tree, Error> {
        let mut h = [0; 512];
        read_runs(d, bs, &runs, 0, &mut h)?;
        let t = Tree {
            node: be16(&h, 32) as usize,
            depth: be16(&h, 14),
            root: be32(&h, 16),
            leaves: be32(&h, 20),
            first: be32(&h, 24),
            max_key: be16(&h, 34),
            total: be32(&h, 36),
            free: be32(&h, 40),
            clump: be32(&h, 46),
            kind: h[50],
            compare: h[51],
            attrs: be32(&h, 52),
            runs,
        };
        if h[8] != 1 || !t.node.is_power_of_two() || !(512..=32768).contains(&t.node) || t.total as u64 * t.node as u64 > len {
            return Err(Error::Corrupt);
        }
        Ok(t)
    }

    pub fn node<D: Disk>(&self, d: &mut D, bs: u32, n: u32) -> Result<Vec<u8>, Error> {
        if n >= self.total {
            return Err(Error::Corrupt);
        }
        let mut b = vec![0; self.node];
        read_runs(d, bs, &self.runs, n as u64 * self.node as u64, &mut b)?;
        Ok(b)
    }

    /// Tutte le voci delle foglie, in ordine.
    pub fn all<D: Disk>(&self, d: &mut D, bs: u32) -> Result<Vec<Rec>, Error> {
        let (mut n, mut seen, mut out) = (self.first, 0, Vec::new());
        while n != 0 {
            seen += 1;
            if seen > self.total {
                return Err(Error::Corrupt);
            }
            let b = self.node(d, bs, n)?;
            if b[8] != LEAF {
                return Err(Error::Corrupt);
            }
            for (k, v) in records(&b)? {
                out.push((k.to_vec(), v.to_vec()));
            }
            n = be32(&b, 0);
        }
        Ok(out)
    }

    /// Scorre le voci dalla prima che può essere `cmp` ≥ Equal, finché `f` torna vero.
    /// `cmp` dice dove sta una chiave rispetto a quella cercata.
    pub fn scan<D: Disk>(&self, d: &mut D, bs: u32, cmp: impl Fn(&[u8]) -> Ordering, mut f: impl FnMut(&[u8], &[u8]) -> Result<bool, Error>) -> Result<(), Error> {
        let mut n = self.root;
        if n == 0 {
            return Ok(());
        }
        for _ in 0..16 {
            let b = self.node(d, bs, n)?;
            if b[8] != INDEX {
                break;
            }
            let r = records(&b)?;
            let i = r.iter().position(|(k, _)| cmp(k) == Ordering::Greater).unwrap_or(r.len());
            let v = r.get(i.saturating_sub(1)).ok_or(Error::Corrupt)?.1;
            n = be32(v.get(..4).ok_or(Error::Corrupt)?, 0);
        }
        let mut seen = 0;
        while n != 0 {
            seen += 1;
            let b = self.node(d, bs, n)?;
            if b[8] != LEAF || seen > self.total {
                return Err(Error::Corrupt);
            }
            for (k, v) in records(&b)? {
                if cmp(k) != Ordering::Less && !f(k, v)? {
                    return Ok(());
                }
            }
            n = be32(&b, 0);
        }
        Ok(())
    }
}

/// Le voci di un nodo: (chiave con lunghezza, dato).
pub fn records(b: &[u8]) -> Result<Vec<(&[u8], &[u8])>, Error> {
    let count = be16(b, 10) as usize;
    if 14 + 2 * (count + 1) > b.len() {
        return Err(Error::Corrupt);
    }
    let at = |i: usize| be16(b, b.len() - 2 * (i + 1)) as usize;
    (0..count)
        .map(|i| {
            let (a, z) = (at(i), at(i + 1));
            if a < 14 || z > b.len() - 2 * (count + 1) || a + 2 > z {
                return Err(Error::Corrupt);
            }
            let k = 2 + be16(b, a) as usize;
            let v = a + k + (k & 1);
            if v > z || k < 8 {
                return Err(Error::Corrupt);
            }
            Ok((&b[a..a + k], &b[v..z]))
        })
        .collect()
}

fn node(size: usize, kind: u8, height: u8, recs: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0; size];
    b[8] = kind;
    b[9] = height;
    put16(&mut b, 10, recs.len() as u16);
    let mut at = 14;
    for (i, r) in recs.iter().enumerate() {
        put16(&mut b, size - 2 * (i + 1), at as u16);
        b[at..at + r.len()].copy_from_slice(r);
        at += r.len();
    }
    put16(&mut b, size - 2 * (recs.len() + 1), at as u16);
    b
}

/// Un albero nuovo con queste voci (già in ordine), lungo almeno `min` byte e multiplo di `round`.
pub fn build(t: &Tree, recs: &[Rec], min: u64, round: u64) -> Result<Vec<u8>, Error> {
    let size = t.node;
    let room = size - 14 - 2;
    let pack = |key: &[u8], data: &[u8]| {
        let mut r = key.to_vec();
        r.resize(r.len() + (r.len() & 1), 0);
        r.extend_from_slice(data);
        r.resize(r.len() + (r.len() & 1), 0);
        r
    };
    // Livello per livello: nodi col loro contenuto, numerati da 1.
    let mut nodes: Vec<Vec<u8>> = Vec::new();
    let mut level: Vec<Rec> = Vec::new(); // (prima chiave, dato) delle voci di questo livello
    let mut src: &[Rec] = recs;
    let (mut height, mut first, mut last) = (1u8, 0, 0);
    while !src.is_empty() {
        let mut groups: Vec<(Vec<u8>, Vec<Vec<u8>>)> = Vec::new();
        let mut used = 0;
        for (k, v) in src {
            let key = if height > 1 && t.attrs & 4 == 0 {
                // Chiavi d'indice di lunghezza fissa.
                let mut k = k.clone();
                k.resize(2 + t.max_key as usize, 0);
                put16(&mut k, 0, t.max_key);
                k
            } else {
                k.clone()
            };
            let r = pack(&key, v);
            if r.len() + 2 > room {
                return Err(Error::Unsupported("voce più grande di un nodo"));
            }
            if groups.is_empty() || used + r.len() + 2 > room {
                groups.push((k.clone(), Vec::new()));
                used = 0;
            }
            used += r.len() + 2;
            groups.last_mut().unwrap().1.push(r);
        }
        let base = nodes.len() as u32 + 1;
        level.clear();
        for (i, (key, rs)) in groups.iter().enumerate() {
            let mut b = node(size, if height == 1 { LEAF } else { INDEX }, height, rs);
            let n = base + i as u32;
            if i + 1 < groups.len() {
                put32(&mut b, 0, n + 1);
            }
            if i > 0 {
                put32(&mut b, 4, n - 1);
            }
            nodes.push(b);
            level.push((key.clone(), n.to_be_bytes().to_vec()));
        }
        if height == 1 {
            first = base;
            last = base + groups.len() as u32 - 1;
        }
        if groups.len() == 1 {
            break;
        }
        height += 1;
        if height > 8 {
            return Err(Error::Unsupported("albero troppo profondo"));
        }
        src = &level;
    }
    let used = nodes.len() + 1;
    let bytes = ((used as u64 + 4) * size as u64).max(min).next_multiple_of(round.max(size as u64));
    let total = (bytes / size as u64) as usize;
    let map = size - 256;
    if total > map * 8 {
        return Err(Error::Unsupported("albero troppo grande"));
    }
    let depth = if recs.is_empty() { 0 } else { height as u16 };
    let mut h = vec![0; size];
    h[8] = 1;
    put16(&mut h, 10, 3);
    put16(&mut h, 14, depth);
    put32(&mut h, 16, if recs.is_empty() { 0 } else { nodes.len() as u32 });
    put32(&mut h, 20, recs.len() as u32);
    put32(&mut h, 24, first);
    put32(&mut h, 28, last);
    put16(&mut h, 32, size as u16);
    put16(&mut h, 34, t.max_key);
    put32(&mut h, 36, total as u32);
    put32(&mut h, 40, (total - used) as u32);
    put32(&mut h, 46, t.clump);
    h[50] = t.kind;
    h[51] = t.compare;
    put32(&mut h, 52, t.attrs);
    for i in 0..used {
        h[248 + i / 8] |= 0x80 >> (i % 8);
    }
    for (i, at) in [14, 120, 248, size - 8].into_iter().enumerate() {
        put16(&mut h, size - 2 * (i + 1), at as u16);
    }
    let mut out = h;
    for n in nodes {
        out.extend(n);
    }
    out.resize(bytes as usize, 0);
    Ok(out)
}
