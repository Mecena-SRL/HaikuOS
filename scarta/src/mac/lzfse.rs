//! I due compressori di Apple, LZVN e LZFSE, dalle descrizioni pubbliche dei formati. Lo usa anche `apps/hmac`, per le immagini delle app.
use super::{l32, l64};
use alloc::vec::Vec;

/// LZVN: ogni comando dice quanti byte nuovi seguono e quanto copiare da quelli già usciti.
pub fn lzvn(b: &[u8], max: usize, o: &mut Vec<u8>) -> Option<()> {
    let (mut i, mut d, base) = (0, 0, o.len());
    while o.len() - base < max {
        let c = *b.get(i)? as usize;
        let di = |k: usize| b.get(i + k).map(|&x| x as usize);
        let (l, m, k) = match c {
            6 => return Some(()),
            0x0E | 0x16 => { i += 1; continue; }
            0x1E | 0x26 | 0x2E | 0x36 | 0x3E | 0x70..=0x7F | 0xD0..=0xDF => return None,
            0xE0 => (di(1)? + 16, 0, 2),
            0xE1..=0xEF => (c & 15, 0, 1),
            0xF0 => (0, di(1)? + 16, 2),
            0xF1..=0xFF => (0, c & 15, 1),
            0xA0..=0xBF => { d = di(1)? >> 2 | di(2)? << 6; (c >> 3 & 3, ((c & 7) << 2 | di(1)? & 3) + 3, 3) }
            _ => {
                let k = match c & 7 { 6 => 1, 7 => { d = di(1)? | di(2)? << 8; 3 } h => { d = h << 8 | di(1)?; 2 } };
                (c >> 6, (c >> 3 & 7) + 3, k)
            }
        };
        i += k;
        o.extend(b.get(i..i + l)?);
        i += l;
        copia(o, base, d, m)?;
    }
    Some(())
}
fn copia(o: &mut Vec<u8>, base: usize, d: usize, m: usize) -> Option<()> {
    if m == 0 { return Some(()); }
    let da = o.len().checked_sub(d).filter(|&p| p >= base && d > 0)?;
    for j in da..da + m { o.push(o[j]); }
    Some(())
}

/// Bit letti dalla fine verso l'inizio.
struct Giu<'a> { b: &'a [u8], at: usize }
impl Giu<'_> {
    fn prendi(&mut self, k: u32) -> Option<usize> {
        self.at = self.at.checked_sub(k as usize)?;
        let mut v = 0u64;
        for (j, &c) in self.b.get(self.at / 8..)?.iter().take(5).enumerate() { v |= (c as u64) << (8 * j); }
        Some((v >> (self.at % 8)) as usize & ((1 << k) - 1))
    }
}
/// Un passo della macchina: bit da leggere, dove si va, il valore di partenza e quanti bit in più ha.
#[derive(Clone, Copy, Default)]
struct Passo { k: u32, va: usize, valore: usize, extra: u32 }
fn tavola(stati: usize, freq: &[usize], valore: impl Fn(usize) -> (usize, u32)) -> Option<Vec<Passo>> {
    let mut t = Vec::with_capacity(stati);
    for (i, &f) in freq.iter().enumerate().filter(|f| *f.1 > 0) {
        if f > stati { return None; }
        let k = stati.ilog2() - f.ilog2();
        let soglia = (2 * stati >> k) - f;
        let (valore, extra) = valore(i);
        for j in 0..f { t.push(if j < soglia { Passo { k, va: (f + j << k) - stati, valore, extra } } else { Passo { k: k - 1, va: (j - soglia) << (k - 1), valore, extra } }); }
    }
    if t.len() > stati { return None; }
    t.resize(stati, Passo::default());
    Some(t)
}
fn passo(t: &[Passo], s: &mut usize, b: &mut Giu) -> Option<usize> {
    let p = t.get(*s)?;
    *s = p.va + b.prendi(p.k)?;
    Some(p.valore + b.prendi(p.extra)?)
}

pub fn lzfse(b: &[u8], max: usize) -> Option<Vec<u8>> {
    let (mut o, mut i) = (Vec::with_capacity(max), 0);
    loop {
        let n = |k: usize| l32(b, i + k);
        match b.get(i..i + 4)? {
            b"bvx$" => return Some(o),
            b"bvx-" => { let k = n(4)?; o.extend(b.get(i + 8..i + 8 + k)?); i += 8 + k; }
            b"bvxn" => { let k = n(8)?; lzvn(b.get(i + 12..i + 12 + k)?, n(4)?.min(max), &mut o)?; i += 12 + k; }
            b"bvx2" => i += blocco(&b[i..], &mut o, max)?,
            _ => return None,
        }
        if o.len() > max { return None; }
    }
}

fn blocco(b: &[u8], o: &mut Vec<u8>, max: usize) -> Option<usize> {
    let v = [l64(b, 8)?, l64(b, 16)?, l64(b, 24)?];
    let c = |i: usize, da: u32, k: u32| (v[i] >> da) as usize & ((1 << k) - 1);
    let (lettere, dl, copie, dc, testa) = (c(0, 0, 20), c(0, 20, 20), c(0, 40, 20), c(1, 40, 20), c(2, 0, 32));
    // Quante volte capita ogni simbolo, coi numeri piccoli in meno bit.
    let mut freq = [0; 20 + 20 + 64 + 256];
    let (mut a, mut k, mut at) = (0u64, 0, 32);
    if testa > 32 {
        for f in &mut freq {
            while k <= 24 && at < testa { a |= (*b.get(at)? as u64) << k; k += 8; at += 1; }
            let x = a as usize & 31;
            let (n, w) = match x & 15 { 7 => (8, 8 + (a as usize >> 4 & 15)), 15 => (14, 24 + (a as usize >> 4 & 0x3FF)), 3 => (5, 4 + (x >> 4 << 1)), 11 => (5, 5 + (x >> 4 << 1)), y => match y & 3 { 0 => (2, 0), 2 => (2, 1), _ => (3, 2 + (y >> 2 & 1)) } };
            if n > k { return None; }
            (*f, a, k) = (w, a >> n, k - n);
        }
    }
    let gradini = |i: usize, e: [u32; 4]| if i < 16 { (i, 0) } else { (16 + e[..i - 16].iter().map(|k| 1 << k).sum::<usize>(), e[i - 16]) };
    let tl = tavola(64, &freq[..20], |i| gradini(i, [2, 3, 5, 8]))?;
    let tm = tavola(64, &freq[20..40], |i| gradini(i, [3, 5, 8, 11]))?;
    let td = tavola(256, &freq[40..104], |i| (((4 + i % 4) << (i / 4)) - 4, i as u32 / 4))?;
    let tc = tavola(1024, &freq[104..], |i| (i, 0))?;
    let fine = |da: usize, n: usize, bit: usize| Some(Giu { b: b.get(da..da + n)?, at: (8 * n + bit).checked_sub(7)? });
    let mut g = fine(testa, dl, c(0, 60, 3))?;
    let mut s = [c(1, 0, 10), c(1, 10, 10), c(1, 20, 10), c(1, 30, 10)];
    let mut l = Vec::with_capacity(lettere);
    while l.len() < lettere { for s in &mut s { l.push(passo(&tc, s, &mut g)? as u8); } }
    let mut g = fine(testa + dl, dc, c(1, 60, 3))?;
    let (mut sl, mut sm, mut sd, mut d, mut p) = (c(2, 32, 10), c(2, 42, 10), c(2, 52, 10), 0, 0);
    for _ in 0..copie {
        let (n, m, x) = (passo(&tl, &mut sl, &mut g)?, passo(&tm, &mut sm, &mut g)?, passo(&td, &mut sd, &mut g)?);
        if x != 0 { d = x; }
        o.extend(l.get(p..p + n)?);
        p += n;
        copia(o, 0, d, m)?;
        if o.len() > max { return None; }
    }
    Some(testa + dl + dc)
}
