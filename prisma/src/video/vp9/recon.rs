//! VP9: predizione intra e inter, trasformate inverse sommate all'immagine.
//! L'aritmetica segue libvpx (BSD-3-Clause, vedi prisma/data/NOTICE-vp9.txt).
use super::tab;
use super::txfm::{iadst16, iadst4, iadst8, idct16, idct32, idct4, idct8};
use alloc::vec::Vec;

/// Immagine a piani allineati al superblocco; `w`×`h` è la parte visibile.
#[derive(Clone, Default)]
pub struct Pic {
    pub p: [Vec<u8>; 3],
    pub stride: [usize; 3],
    pub w: usize,
    pub h: usize,
}

impl Pic {
    pub fn new(w: usize, h: usize) -> Pic {
        let (aw, ah) = (w.next_multiple_of(64), h.next_multiple_of(64));
        let c = (aw / 2) * (ah / 2);
        Pic { p: [alloc::vec![0; aw * ah], alloc::vec![0; c], alloc::vec![0; c]], stride: [aw, aw / 2, aw / 2], w, h }
    }

    /// Larghezza e altezza visibili di un piano.
    pub fn dim(&self, plane: usize) -> (usize, usize) {
        if plane == 0 {
            (self.w, self.h)
        } else {
            (self.w.div_ceil(2), self.h.div_ceil(2))
        }
    }
}

// ------------------------------------------------------------ intra

/// Bordi di un blocco da predire e limiti del fotogramma allineato a 8.
pub struct Edge {
    pub up: bool,
    pub left: bool,
    /// Ci sono pixel veri in alto a destra (contano solo per i 4×4).
    pub right: bool,
    pub fw: usize,
    pub fh: usize,
}

#[inline]
fn avg2(a: u8, b: u8) -> u8 {
    ((a as u32 + b as u32 + 1) >> 1) as u8
}
#[inline]
fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((a as u32 + 2 * b as u32 + c as u32 + 2) >> 2) as u8
}

pub fn intra(d: &mut [u8], st: usize, x: usize, y: usize, tx: usize, mode: u8, e: &Edge) {
    let n = 4usize << tx;
    // `ab[0]` è l'angolo, `ab[1..]` la riga sopra
    let mut ab = [127u8; 65];
    let mut l = [129u8; 32];
    let at = y * st + x;
    if e.left {
        let ok = n.min(e.fh.saturating_sub(y)).max(1);
        for i in 0..n {
            l[i] = d[at + i.min(ok - 1) * st - 1];
        }
    }
    if e.up {
        let src = &d[at - st..];
        let want = if n == 4 && e.right { 8 } else { n };
        let ok = want.min(e.fw.saturating_sub(x)).max(1);
        ab[1..1 + ok].copy_from_slice(&src[..ok]);
        let v = src[ok - 1];
        ab[1 + ok..1 + 2 * n].fill(v);
        ab[0] = if e.left { d[at - st - 1] } else { 129 };
    }
    let a = &ab[1..];
    let c = ab[0];
    let d = &mut d[at..];
    match mode {
        0 => (0..n).for_each(|r| d[r * st..][..n].copy_from_slice(&a[..n])),
        1 => (0..n).for_each(|r| d[r * st..][..n].fill(l[r])),
        2 => {
            let s = |v: &[u8]| v[..n].iter().map(|&x| x as usize).sum::<usize>();
            let v = match (e.left, e.up) {
                (true, true) => (s(a) + s(&l) + n) / (2 * n),
                (true, false) => (s(&l) + n / 2) / n,
                (false, true) => (s(a) + n / 2) / n,
                _ => 128,
            };
            (0..n).for_each(|r| d[r * st..][..n].fill(v as u8));
        }
        // D45
        3 => {
            let mut row = [0u8; 64];
            for i in 0..2 * n - 2 {
                row[i] = avg3(a[i], a[i + 1], a[i + 2]);
            }
            row[2 * n - 2] = a[2 * n - 1];
            (0..n).for_each(|r| d[r * st..][..n].copy_from_slice(&row[r..r + n]));
        }
        // D135
        4 => {
            let mut b = [0u8; 64];
            for i in 0..n - 2 {
                b[i] = avg3(l[n - 3 - i], l[n - 2 - i], l[n - 1 - i]);
                b[n + 1 + i] = avg3(a[i], a[i + 1], a[i + 2]);
            }
            b[n - 2] = avg3(c, l[0], l[1]);
            b[n - 1] = avg3(l[0], c, a[0]);
            b[n] = avg3(c, a[0], a[1]);
            (0..n).for_each(|r| d[r * st..][..n].copy_from_slice(&b[n - 1 - r..2 * n - 1 - r]));
        }
        // D117
        5 => {
            for i in 0..n {
                d[i] = avg2(ab[i], ab[i + 1]);
                d[st + i] = if i == 0 { avg3(l[0], c, a[0]) } else { avg3(ab[i - 1], ab[i], ab[i + 1]) };
            }
            for r in 2..n {
                d[r * st] = if r == 2 { avg3(c, l[0], l[1]) } else { avg3(l[r - 3], l[r - 2], l[r - 1]) };
                for i in 1..n {
                    d[r * st + i] = d[(r - 2) * st + i - 1];
                }
            }
        }
        // D153
        6 => {
            for r in 0..n {
                d[r * st] = avg2(if r == 0 { c } else { l[r - 1] }, l[r]);
                d[r * st + 1] = match r {
                    0 => avg3(l[0], c, a[0]),
                    1 => avg3(c, l[0], l[1]),
                    _ => avg3(l[r - 2], l[r - 1], l[r]),
                };
            }
            for i in 2..n {
                d[i] = avg3(ab[i - 2], ab[i - 1], ab[i]);
            }
            for r in 1..n {
                for i in 2..n {
                    d[r * st + i] = d[(r - 1) * st + i - 2];
                }
            }
        }
        // D63
        7 => {
            if n == 4 {
                for r in 0..4 {
                    for i in 0..4 {
                        let k = i + r / 2;
                        d[r * st + i] = if r & 1 == 0 { avg2(a[k], a[k + 1]) } else { avg3(a[k], a[k + 1], a[k + 2]) };
                    }
                }
            } else {
                for r in 0..n {
                    // le righe scorrono a sinistra e si riempiono con l'ultimo pixel vero
                    let size = if r < 2 { n } else { n - r / 2 };
                    for i in 0..n {
                        let k = i + r / 2;
                        d[r * st + i] = match () {
                            _ if i >= size => a[n - 1],
                            _ if r & 1 == 0 => avg2(a[k], a[k + 1]),
                            _ => avg3(a[k], a[k + 1], a[k + 2]),
                        };
                    }
                }
            }
        }
        // D207
        8 => {
            for r in (0..n).rev() {
                d[r * st] = if r == n - 1 { l[r] } else { avg2(l[r], l[r + 1]) };
                d[r * st + 1] = match n - 1 - r {
                    0 => l[r],
                    1 => avg3(l[r], l[r + 1], l[r + 1]),
                    _ => avg3(l[r], l[r + 1], l[r + 2]),
                };
                for i in 2..n {
                    d[r * st + i] = if r == n - 1 { l[r] } else { d[(r + 1) * st + i - 2] };
                }
            }
        }
        _ => {
            for r in 0..n {
                let k = l[r] as i32 - c as i32;
                for (o, &t) in d[r * st..][..n].iter_mut().zip(a) {
                    *o = (k + t as i32).clamp(0, 255) as u8;
                }
            }
        }
    }
}

// ------------------------------------------------------------ inter

/// Scala di un riferimento rispetto al fotogramma corrente.
#[derive(Clone, Copy, Default)]
pub struct Scale {
    pub x: i64,
    pub y: i64,
    pub xs: i32,
    pub ys: i32,
    pub scaled: bool,
}

impl Scale {
    pub fn new(rw: usize, rh: usize, w: usize, h: usize) -> Option<Scale> {
        if 2 * w < rw || 2 * h < rh || w > 16 * rw || h > 16 * rh {
            return None;
        }
        let (x, y) = (((rw << 14) / w) as i64, ((rh << 14) / h) as i64);
        Some(Scale { x, y, xs: (16 * x >> 14) as i32, ys: (16 * y >> 14) as i32, scaled: x != 1 << 14 || y != 1 << 14 })
    }
    pub fn sx(&self, v: i32) -> i32 {
        (v as i64 * self.x >> 14) as i32
    }
    pub fn sy(&self, v: i32) -> i32 {
        (v as i64 * self.y >> 14) as i32
    }
}

/// Da dove si legge nel riferimento: angolo intero, frazione e passo in sedicesimi.
pub struct Mc {
    pub x: i32,
    pub y: i32,
    pub fx: i32,
    pub fy: i32,
    pub xs: i32,
    pub ys: i32,
    pub w: usize,
    pub h: usize,
    /// 0 regolare, 1 morbido, 2 nitido, 3 bilineare.
    pub filter: usize,
    /// Seconda predizione: media con quel che c'è già.
    pub avg: bool,
}

fn taps(filter: usize, f: i32) -> [i32; 8] {
    if filter == 3 {
        return [0, 0, 0, 128 - 8 * f, 8 * f, 0, 0, 0];
    }
    let i = (filter * 16 + f as usize) * 8;
    core::array::from_fn(|k| tab::SUBPEL_FILTERS[i + k] as i32)
}

#[inline(always)]
fn r7(v: i32) -> u8 {
    ((v + 64) >> 7).clamp(0, 255) as u8
}

#[inline(always)]
fn put(o: &mut u8, v: u8, avg: bool) {
    *o = if avg { avg2(*o, v) } else { v };
}

/// Otto prese su una riga. Le prese negative sommano al più a -54, quindi la somma vera sta in
/// [-255·54, 255·182]: spostata di 128·128 entra in un u16 senza perdere nulla, e così il
/// compilatore vettorizza tutto a 16 bit.
/// Una presa alla volta su `N` pixel fissi: cicli che si vettorizzano sempre.
#[inline(always)]
fn fir<const N: usize>(s: &[u8], tap: usize, o: &mut [u8], t: &[u16; 8], avg: bool) {
    let Some(o) = o.first_chunk_mut::<N>() else { return };
    let s = &s[..7 * tap + N];
    let mut acc = [128 * 128 + 64u16; N];
    for (k, &c) in t.iter().enumerate() {
        if let Some(r) = s[k * tap..].first_chunk::<N>() {
            for i in 0..N {
                acc[i] = acc[i].wrapping_add((r[i] as u16).wrapping_mul(c));
            }
        }
    }
    for i in 0..N {
        acc[i] = (acc[i] >> 7).saturating_sub(128).min(255);
    }
    if avg {
        for i in 0..N {
            acc[i] = (acc[i] + o[i] as u16 + 1) >> 1;
        }
    }
    for i in 0..N {
        o[i] = acc[i] as u8;
    }
}

/// `tap`: distanza tra le prese (1 in orizzontale, il passo di riga in verticale).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn filter(src: &[u8], sst: usize, tap: usize, out: &mut [u8], ost: usize, w: usize, h: usize, t: &[i32; 8], avg: bool) {
    let t = &t.map(|x| x as u16);
    for r in 0..h {
        let s = &src[r * sst..];
        let o = &mut out[r * ost..][..w];
        match w {
            4 => fir::<4>(s, tap, o, t, avg),
            8 => fir::<8>(s, tap, o, t, avg),
            _ => o.chunks_exact_mut(16).enumerate().for_each(|(i, o)| fir::<16>(&s[i * 16..], tap, o, t, avg)),
        }
    }
}

/// Predizione di un blocco dal piano `rp` (parte visibile `rw`×`rh`, bordi ripetuti all'infinito).
pub fn mc(rp: &[u8], rst: usize, rw: usize, rh: usize, m: &Mc, out: &mut [u8], ost: usize) {
    // ingombro della finestra: tre pixel prima e quattro dopo
    let ww = ((m.fx + (m.w as i32 - 1) * m.xs) >> 4) as usize + 8;
    let hh = ((m.fy + (m.h as i32 - 1) * m.ys) >> 4) as usize + 8;
    let (x0, y0) = (m.x - 3, m.y - 3);
    if x0 >= 0 && y0 >= 0 && x0 as usize + ww <= rw && y0 as usize + hh <= rh {
        return predict(&rp[y0 as usize * rst + x0 as usize..], rst, hh, m, out, ost);
    }
    let fill = |buf: &mut [u8]| {
        let left = (-x0).clamp(0, ww as i32) as usize;
        let right = ((rw as i32 - x0).clamp(0, ww as i32) as usize).max(left);
        for r in 0..hh {
            let y = (y0 + r as i32).clamp(0, rh as i32 - 1) as usize;
            let line = &rp[y * rst..][..rw];
            let o = &mut buf[r * ww..][..ww];
            o[..left].fill(line[0]);
            if right > left {
                let s = (x0 + left as i32) as usize;
                o[left..right].copy_from_slice(&line[s..s + right - left]);
            }
            o[right..].fill(line[rw - 1]);
        }
    };
    if ww * hh <= 24 * 24 {
        let mut ext = [0u8; 24 * 24];
        fill(&mut ext);
        predict(&ext, ww, hh, m, out, ost);
    } else {
        // grande, o riferimento di altra misura
        let mut ext = alloc::vec![0; ww * hh];
        fill(&mut ext);
        predict(&ext, ww, hh, m, out, ost);
    }
}

/// Prima in orizzontale (sette righe in più), poi in verticale; `N` è il passo del buffer.
fn both<const N: usize, const Q: usize>(src: &[u8], sst: usize, m: &Mc, out: &mut [u8], ost: usize, tx: &[i32; 8], ty: &[i32; 8]) {
    let mut tmp = [0u8; Q];
    filter(src, sst, 1, &mut tmp, N, m.w, m.h + 7, tx, false);
    filter(&tmp, N, N, out, ost, m.w, m.h, ty, m.avg);
}

/// `src` comincia tre pixel sopra e a sinistra; `hh` sono le righe utili.
fn predict(src: &[u8], sst: usize, hh: usize, m: &Mc, out: &mut [u8], ost: usize) {
    let (w, h) = (m.w, m.h);
    if m.xs == 16 && m.ys == 16 {
        let (tx, ty) = (taps(m.filter, m.fx), taps(m.filter, m.fy));
        match (m.fx != 0, m.fy != 0) {
            (false, false) => {
                for r in 0..h {
                    let s = &src[(r + 3) * sst + 3..][..w];
                    let o = &mut out[r * ost..][..w];
                    if m.avg {
                        o.iter_mut().zip(s).for_each(|(o, &v)| *o = avg2(*o, v));
                    } else {
                        o.copy_from_slice(s);
                    }
                }
            }
            (true, false) => filter(&src[3 * sst..], sst, 1, out, ost, w, h, &tx, m.avg),
            (false, true) => filter(&src[3..], sst, sst, out, ost, w, h, &ty, m.avg),
            _ => {
                // il buffer si azzera a ogni blocco: quello piccolo basta quasi sempre
                if w <= 16 && h <= 16 {
                    both::<16, { 16 * 23 }>(src, sst, m, out, ost, &tx, &ty);
                } else {
                    both::<64, { 64 * 71 }>(src, sst, m, out, ost, &tx, &ty);
                }
            }
        }
        return;
    }
    let mut tmp = alloc::vec![0u8; 64 * hh];
    for i in 0..w {
        let q = m.fx + i as i32 * m.xs;
        let (o, t) = ((q >> 4) as usize, taps(m.filter, q & 15));
        for r in 0..hh {
            let s = &src[r * sst + o..][..8];
            tmp[r * 64 + i] = r7((0..8).map(|k| s[k] as i32 * t[k]).sum());
        }
    }
    for r in 0..h {
        let q = m.fy + r as i32 * m.ys;
        let (o, t) = ((q >> 4) as usize, taps(m.filter, q & 15));
        for i in 0..w {
            let v = r7((0..8).map(|k| tmp[(o + k) * 64 + i] as i32 * t[k]).sum());
            put(&mut out[r * ost + i], v, m.avg);
        }
    }
}

// ------------------------------------------------------------ trasformate

fn wht(c: &mut [i32], d: &mut [u8], st: usize) {
    fn one(v: [i32; 4]) -> [i32; 4] {
        let [mut a, mut c, mut d, mut b] = v;
        a = a.wrapping_add(c);
        d = d.wrapping_sub(b);
        let e = a.wrapping_sub(d) >> 1;
        b = e.wrapping_sub(b);
        c = e.wrapping_sub(c);
        [a.wrapping_sub(b), b, c, d.wrapping_add(c)]
    }
    for r in c.chunks_exact_mut(4).take(4) {
        r.copy_from_slice(&one([r[0] >> 2, r[1] >> 2, r[2] >> 2, r[3] >> 2]));
    }
    for i in 0..4 {
        let v = one([c[i], c[4 + i], c[8 + i], c[12 + i]]);
        for r in 0..4 {
            let o = &mut d[r * st + i];
            *o = (*o as i32).saturating_add(v[r]).clamp(0, 255) as u8;
        }
    }
}

/// Trasformata inversa di `c` (n×n per righe) sommata a `d`; azzera i coefficienti usati.
/// `ty`: 0 DCT, 1 ADST in verticale, 2 ADST in orizzontale, 3 entrambe. `rows` = righe non nulle.
pub fn inverse(c: &mut [i32], d: &mut [u8], st: usize, tx: usize, ty: usize, lossless: bool, rows: usize, dc_only: bool) {
    let n = 4usize << tx;
    if lossless {
        wht(c, d, st);
        c[..16].fill(0);
        return;
    }
    let shift = [4u32, 5, 6, 6][tx];
    if dc_only && ty == 0 {
        let k = |v: i64| (v * 11585 + (1 << 13)) >> 14;
        let v = ((k(k(c[0] as i64)) + (1 << (shift - 1))) >> shift).clamp(-255, 255) as i32;
        c[0] = 0;
        for r in 0..n {
            d[r * st..][..n].iter_mut().for_each(|o| *o = (*o as i32 + v).clamp(0, 255) as u8);
        }
        return;
    }
    match tx {
        0 => two_pass::<4, 16>(c, d, st, ty, idct4, iadst4, shift, rows),
        1 => two_pass::<8, 64>(c, d, st, ty, idct8, iadst8, shift, rows),
        2 => two_pass::<16, 256>(c, d, st, ty, idct16, iadst16, shift, rows),
        _ => two_pass::<32, 1024>(c, d, st, 0, idct32, idct32, shift, rows),
    }
}

type Pass = fn(&[i64], &mut [i64]);

/// Righe, poi colonne; `Q` = `N`·`N`.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn two_pass<const N: usize, const Q: usize>(c: &mut [i32], d: &mut [u8], st: usize, ty: usize, dct: Pass, adst: Pass, shift: u32, rows: usize) {
    let (cols, rowf) = (if ty & 1 != 0 { adst } else { dct }, if ty & 2 != 0 { adst } else { dct });
    let mut t = [0i64; Q];
    let mut inp = [0i64; N];
    let mut out = [0i64; N];
    for r in 0..rows {
        for (i, v) in inp.iter_mut().zip(&c[r * N..]) {
            *i = *v as i64;
        }
        rowf(&inp, &mut out);
        // trasposta: la colonna i diventa una riga
        for i in 0..N {
            t[i * N + r] = out[i];
        }
    }
    c[..rows * N].fill(0);
    for i in 0..N {
        cols(&t[i * N..][..N], &mut out);
        for (r, &v) in out.iter().enumerate() {
            let o = &mut d[r * st + i];
            *o = (*o as i64 + ((v + (1 << (shift - 1))) >> shift)).clamp(0, 255) as u8;
        }
    }
}
