//! Compensazione del moto (sezione 7.11.3): interpolazione, deformazione, maschere.
use super::obu::Gm;
use super::tab::{DIV_LUT, II_WEIGHTS, SUBPEL, WARP, WEDGE_BOOK, WEDGE_EVEN, WEDGE_ODD, WEDGE_VERT};
use alloc::{vec, vec::Vec};

/// Passo di riga delle predizioni intermedie.
pub const PST: usize = 128;
pub type Pred = [i16; PST * PST];

/// Un piano di riferimento con le ultime coordinate valide.
#[derive(Clone, Copy)]
pub struct Src<'a> {
    pub p: &'a [u16],
    pub st: usize,
    pub lx: i32,
    pub ly: i32,
}

/// Posizione (1/1024) e passo nel riferimento.
#[derive(Clone, Copy)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
    pub xs: i32,
    pub ys: i32,
}

/// Arrotondamenti dopo il filtro orizzontale e quello verticale.
#[derive(Clone, Copy)]
pub struct Rnd {
    pub r0: u32,
    pub r1: u32,
    pub post: u32,
}

impl Rnd {
    pub fn new(bd: u32, compound: bool) -> Rnd {
        let r0 = if bd == 12 { 5 } else { 3 };
        let r1 = if compound { 7 } else { 14 - r0 };
        Rnd { r0, r1, post: 14 - r0 - r1 }
    }
}

const WIN: usize = 2 * 128 + 24;

pub struct Scratch {
    win: [u16; WIN * WIN],
    mid: [i16; 8 * WIN],
}

impl Scratch {
    pub fn new() -> Self {
        Scratch { win: [0; WIN * WIN], mid: [0; 8 * WIN] }
    }
}

/// Somma di otto prese in 16 bit: basta per campioni di 8 bit con i coefficienti dimezzati.
#[inline(always)]
fn fir16(s: &[u16], tap: usize, t: &[i16; 8], add: i16, sh: u32, o: &mut [i16; 8]) {
    let s = &s[..7 * tap + 8];
    let mut acc = [add; 8];
    for (k, &c) in t.iter().enumerate() {
        let Some(r) = s[k * tap..].first_chunk::<8>() else { return };
        for i in 0..8 {
            acc[i] = acc[i].wrapping_add((r[i] as i16).wrapping_mul(c));
        }
    }
    for i in 0..8 {
        o[i] = acc[i] >> sh;
    }
}

#[inline(always)]
fn fir32<S: Copy + Into<i32>>(s: &[S], tap: usize, t: &[i16; 8], sh: u32, o: &mut [i16; 8]) {
    let s = &s[..7 * tap + 8];
    let mut acc = [1i32 << (sh - 1); 8];
    for (k, &c) in t.iter().enumerate() {
        let Some(r) = s[k * tap..].first_chunk::<8>() else { return };
        for i in 0..8 {
            let v: i32 = r[i].into();
            acc[i] += v * c as i32;
        }
    }
    for i in 0..8 {
        o[i] = (acc[i] >> sh) as i16;
    }
}

/// Predice `w`×`h` campioni; `f`: filtri verticale e orizzontale. Può scrivere oltre `w` fino al multiplo di 8.
#[allow(clippy::too_many_arguments)]
pub fn block(sc: &mut Scratch, src: Src, pos: Pos, w: usize, h: usize, f: [u8; 2], rnd: Rnd, bd: u32, out: &mut [i16]) {
    let pick = |f: u8, n: usize| match (n <= 4, f) {
        (true, 0 | 2) => 4,
        (true, 1) => 5,
        _ => f as usize,
    };
    let (fv, fh) = (&SUBPEL[pick(f[0], h)], &SUBPEL[pick(f[1], w)]);
    let plain = pos.xs == 1024 && pos.ys == 1024;
    let wr = (w + 7) & !7;
    let (x0, y0) = ((pos.x >> 10) - 3, (pos.y >> 10) - 3);
    let ww = if plain { wr + 8 } else { (((pos.x & 1023) + pos.xs * (w as i32 - 1)) >> 10) as usize + 8 }.min(WIN);
    let hh = ((((pos.y & 1023) + pos.ys * (h as i32 - 1)) >> 10) as usize + 8).min(WIN);
    let inside = x0 >= 0 && y0 >= 0 && x0 + ww as i32 <= src.lx + 1 && y0 + hh as i32 <= src.ly + 1;
    let (s, st) = if inside {
        (&src.p[y0 as usize * src.st + x0 as usize..], src.st)
    } else {
        window(&mut sc.win, src, x0, y0, ww, hh);
        (&sc.win[..], WIN)
    };
    if !plain {
        return scaled(&mut sc.mid, s, st, pos, w, h, hh, fv, fh, rnd, out);
    }
    let (hx, vx) = ((pos.x >> 6 & 15) as usize, (pos.y >> 6 & 15) as usize);
    let (th, tv) = (&fh[hx], &fv[vx]);
    let small = bd == 8;
    let half = |t: &[i16; 8]| t.map(|c| c >> 1);
    let rows = |out: &mut [i16], g: &mut dyn FnMut(usize, &mut [i16])| {
        for (r, o) in out.chunks_mut(PST).take(h).enumerate() {
            g(r, &mut o[..wr]);
        }
    };
    let up = 7 - rnd.r0;
    // arrotondamento che resta quando il filtro verticale non serve
    let rest = rnd.r1 - 7;
    match (hx, vx) {
        (0, 0) => {
            let k = up - rest.min(up);
            rows(out, &mut |r, o| {
                for (o, &p) in o.iter_mut().zip(&s[(r + 3) * st + 3..]) {
                    *o = (p << k) as i16;
                }
            });
        }
        (_, 0) => {
            let t = half(th);
            rows(out, &mut |r, o| {
                for (x, o) in o.chunks_exact_mut(8).enumerate() {
                    let Some(o) = o.first_chunk_mut() else { return };
                    let s = &s[(r + 3) * st + x * 8..];
                    if small {
                        fir16(s, 1, &t, 2, 2, o);
                    } else {
                        fir32(s, 1, th, rnd.r0, o);
                    }
                    if rest > 0 {
                        *o = o.map(|v| (v + (1 << (rest - 1))) >> rest);
                    }
                }
            });
        }
        (0, _) => {
            let t = half(tv);
            // (16·somma) >> r1 oppure, senza composto, somma >> 7
            let sh = rnd.r1 - up;
            rows(out, &mut |r, o| {
                for (x, o) in o.chunks_exact_mut(8).enumerate() {
                    let Some(o) = o.first_chunk_mut() else { return };
                    let s = &s[r * st + 3 + x * 8..];
                    if small {
                        fir16(s, st, &t, 1 << (sh - 2), sh - 1, o);
                    } else {
                        fir32(s, st, tv, sh, o);
                    }
                }
            });
        }
        _ => {
            let t = half(th);
            for x in (0..wr).step_by(8) {
                for (r, o) in sc.mid.chunks_exact_mut(8).take(hh).enumerate() {
                    let Some(o) = o.first_chunk_mut() else { return };
                    let s = &s[r * st + x..];
                    if small {
                        fir16(s, 1, &t, 2, 2, o);
                    } else {
                        fir32(s, 1, th, rnd.r0, o);
                    }
                }
                for r in 0..h {
                    let Some(o) = out[r * PST + x..].first_chunk_mut() else { return };
                    fir32(&sc.mid[r * 8..], 8, tv, rnd.r1, o);
                }
            }
        }
    }
}

/// Copia la finestra ripetendo i bordi del riferimento.
fn window(b: &mut [u16], src: Src, x0: i32, y0: i32, ww: usize, hh: usize) {
    let left = (-x0).clamp(0, ww as i32) as usize;
    let right = ((src.lx + 1 - x0).clamp(0, ww as i32) as usize).max(left);
    for r in 0..hh {
        let y = (y0 + r as i32).clamp(0, src.ly) as usize;
        let line = &src.p[y * src.st..][..src.lx as usize + 1];
        let o = &mut b[r * WIN..][..ww];
        o[..left].fill(line[0]);
        if right > left {
            let s = (x0 + left as i32) as usize;
            o[left..right].copy_from_slice(&line[s..s + right - left]);
        }
        o[right..].fill(line[src.lx as usize]);
    }
}

#[allow(clippy::too_many_arguments)]
fn scaled(mid: &mut [i16], s: &[u16], st: usize, pos: Pos, w: usize, h: usize, hh: usize, fv: &[[i16; 8]; 16], fh: &[[i16; 8]; 16], rnd: Rnd, out: &mut [i16]) {
    let mut col = [0i32; 8];
    for c in 0..w {
        let p = (pos.x & 1023) + pos.xs * c as i32;
        let t = &fh[(p >> 6 & 15) as usize];
        let x = (p >> 10) as usize;
        for r in 0..hh {
            let v: i32 = s[r * st + x..][..8].iter().zip(t).map(|(&a, &b)| a as i32 * b as i32).sum();
            mid[r] = ((v + (1 << (rnd.r0 - 1))) >> rnd.r0) as i16;
        }
        for r in 0..h {
            let p = (pos.y & 1023) + pos.ys * r as i32;
            let t = &fv[(p >> 6 & 15) as usize];
            for (k, v) in col.iter_mut().enumerate() {
                *v = mid[(p >> 10) as usize + k] as i32 * t[k] as i32;
            }
            out[r * PST + c] = ((col.iter().sum::<i32>() + (1 << (rnd.r1 - 1))) >> rnd.r1) as i16;
        }
    }
}

/// Parametri di taglio di una deformazione, se è valida.
pub fn shear(m: &Gm) -> Option<[i32; 4]> {
    let c = |v: i64| v.clamp(-32768, 32767);
    let (sh, f) = divisor(m[2] as i64);
    if m[2] <= 0 {
        return None;
    }
    let v = (m[4] as i64) << 16;
    let w = m[3] as i64 * m[4] as i64;
    let r = [c(m[2] as i64 - 65536), c(m[3] as i64), c(rs(v * f, sh)), c(m[5] as i64 - rs(w * f, sh) - 65536)].map(|v| (rs(v, 6) << 6) as i32);
    let [a, b, g, d] = r;
    (4 * a.abs() + 7 * b.abs() < 65536 && 4 * g.abs() + 4 * d.abs() < 65536).then_some(r)
}

/// Arrotondamento simmetrico.
fn rs(v: i64, s: u32) -> i64 {
    if s == 0 {
        return v;
    }
    let h = 1i64 << (s - 1);
    if v < 0 {
        -((h - v) >> s)
    } else {
        (v + h) >> s
    }
}

fn divisor(d: i64) -> (u32, i64) {
    let a = d.unsigned_abs().max(1);
    let n = 63 - a.leading_zeros();
    let e = a - (1 << n);
    let f = if n > 8 { (e + (1 << (n - 9))) >> (n - 8) } else { e << (8 - n) };
    let v = DIV_LUT[(f as usize).min(256)] as i64;
    (n + 14, if d < 0 { -v } else { v })
}

/// Un riquadro 8×8 deformato con centro (`x`,`y`) nel piano.
#[allow(clippy::too_many_arguments)]
pub fn warp(src: Src, m: &Gm, sh: &[i32; 4], x: usize, y: usize, ss: (usize, usize), rnd: Rnd, out: &mut [i16]) {
    let (sx, sy) = ((x << ss.0) as i64, (y << ss.1) as i64);
    let dx = (m[2] as i64 * sx + m[3] as i64 * sy + m[0] as i64) >> ss.0;
    let dy = (m[4] as i64 * sx + m[5] as i64 * sy + m[1] as i64) >> ss.1;
    let (ix, iy) = ((dx >> 16) as i32, (dy >> 16) as i32);
    let (fx, fy) = ((dx & 0xffff) as i32, (dy & 0xffff) as i32);
    let mut mid = [[0i32; 8]; 15];
    for (r, o) in mid.iter_mut().enumerate() {
        let i1 = r as i32 - 7;
        let line = &src.p[(iy.saturating_add(i1)).clamp(0, src.ly) as usize * src.st..][..src.lx as usize + 1];
        let mut px = [0i32; 15];
        let x0 = ix.saturating_sub(7);
        if x0 >= 0 && x0 + 15 <= src.lx + 1 {
            for (p, &s) in px.iter_mut().zip(&line[x0 as usize..]) {
                *p = s as i32;
            }
        } else {
            for (k, p) in px.iter_mut().enumerate() {
                *p = line[x0.saturating_add(k as i32).clamp(0, src.lx) as usize] as i32;
            }
        }
        for (c, o) in o.iter_mut().enumerate() {
            let s = fx + sh[0] * (c as i32 - 4) + sh[1] * i1;
            let t = &WARP[(((s + 512) >> 10) + 64) as usize];
            let v: i32 = t.iter().zip(&px[c..]).map(|(&a, &b)| a as i32 * b).sum();
            *o = (v + (1 << (rnd.r0 - 1))) >> rnd.r0;
        }
    }
    for r in 0..8 {
        for c in 0..8 {
            let s = fy + sh[2] * (c as i32 - 4) + sh[3] * (r as i32 - 4);
            let t = &WARP[(((s + 512) >> 10) + 64) as usize];
            let v: i32 = (0..8).map(|k| t[k] as i32 * mid[r + k][c]).sum();
            out[r * PST + c] = ((v + (1 << (rnd.r1 - 1))) >> rnd.r1) as i16;
        }
    }
}

/// Deformazione locale ai minimi quadrati. `s`: per campione, posizione e posizione nel riferimento (riga, colonna).
pub fn estimate(s: &[[i32; 4]], mv: [i16; 2], mid: (i32, i32)) -> Option<Gm> {
    let (mut a, mut bx, mut by) = ([0i64; 3], [0i64; 2], [0i64; 2]);
    let (my, mx) = mid;
    let p = |a: i64, b: i64| ((a * b) >> 2) + a + b;
    for c in s {
        let sy = (c[0] - my * 8) as i64;
        let sx = (c[1] - mx * 8) as i64;
        let dy = (c[2] - my * 8 - mv[0] as i32) as i64;
        let dx = (c[3] - mx * 8 - mv[1] as i32) as i64;
        if (sx - dx).abs() < 256 && (sy - dy).abs() < 256 {
            a[0] += p(sx, sx) + 8;
            a[1] += p(sx, sy) + 4;
            a[2] += p(sy, sy) + 8;
            bx[0] += p(sx, dx) + 8;
            bx[1] += p(sy, dx) + 4;
            by[0] += p(sx, dy) + 4;
            by[1] += p(sy, dy) + 8;
        }
    }
    let det = a[0] * a[2] - a[1] * a[1];
    if det == 0 {
        return None;
    }
    let (sh, mut f) = divisor(det);
    let mut sh = sh as i32 - 16;
    if sh < 0 {
        f <<= -sh;
        sh = 0;
    }
    let div = |v: i64| {
        let v = v as i128 * f as i128;
        let h = if sh > 0 { 1i128 << (sh - 1) } else { 0 };
        let r = if v < 0 { -((h - v) >> sh) } else { (v + h) >> sh };
        r.clamp(-(1 << 40), 1 << 40) as i64
    };
    let non = |v| div(v).clamp(-8191, 8191) as i32;
    let dia = |v| div(v).clamp(65536 - 8191, 65536 + 8191) as i32;
    let m2 = dia(a[2] * bx[0] - a[1] * bx[1]);
    let m3 = non(-a[1] * bx[0] + a[0] * bx[1]);
    let m4 = non(a[2] * by[0] - a[1] * by[1]);
    let m5 = dia(-a[1] * by[0] + a[0] * by[1]);
    let t = |mv: i16, a: i32, b: i32| {
        let v = mv as i64 * 8192 - (mx as i64 * a as i64 + my as i64 * b as i64);
        v.clamp(-(1 << 23), (1 << 23) - 1) as i32
    };
    Some([t(mv[1], m2 - 65536, m3), t(mv[0], m4, m5 - 65536), m2, m3, m4, m5])
}

/// Come si fondono le predizioni.
pub enum Blend<'a> {
    One,
    Avg,
    Dist(i32, i32),
    /// Maschera e scala (luma → piano) in log2.
    Mask(&'a [u8], (usize, usize)),
}

#[allow(clippy::too_many_arguments)]
pub fn blend(k: Blend, a: &[i16], b: &[i16], dst: &mut [u16], st: usize, w: usize, h: usize, post: u32, bd: u32) {
    let max = (1i32 << bd) - 1;
    for r in 0..h {
        let d = &mut dst[r * st..][..w];
        let (a, b) = (&a[r * PST..][..w], &b[r * PST..][..w]);
        match k {
            Blend::One => {
                let max = max as i16;
                for i in 0..w {
                    d[i] = a[i].max(0).min(max) as u16;
                }
            }
            Blend::Avg => {
                let (sh, h) = (post + 1, 1 << post);
                for i in 0..w {
                    d[i] = ((a[i] as i32 + b[i] as i32 + h) >> sh).clamp(0, max) as u16;
                }
            }
            Blend::Dist(f, g) => {
                let (sh, h) = (post + 4, 1 << (post + 3));
                for i in 0..w {
                    d[i] = ((a[i] as i32 * f + b[i] as i32 * g + h) >> sh).clamp(0, max) as u16;
                }
            }
            Blend::Mask(m, ss) => {
                let (sh, h) = (post + 6, 1 << (post + 5));
                for i in 0..w {
                    let k = weight(m, ss, i, r);
                    d[i] = ((a[i] as i32 * k + b[i] as i32 * (64 - k) + h) >> sh).clamp(0, max) as u16;
                }
            }
        }
    }
}

#[inline(always)]
fn weight(m: &[u8], ss: (usize, usize), x: usize, y: usize) -> i32 {
    let g = |x: usize, y: usize| m[y * PST + x] as i32;
    match ss {
        (0, _) => g(x, y),
        (_, 0) => (g(2 * x, y) + g(2 * x + 1, y) + 1) >> 1,
        _ => (g(2 * x, 2 * y) + g(2 * x + 1, 2 * y) + g(2 * x, 2 * y + 1) + g(2 * x + 1, 2 * y + 1) + 2) >> 2,
    }
}

/// Fonde la predizione dal riferimento con quella interna già in `dst`.
#[allow(clippy::too_many_arguments)]
pub fn blend_intra(m: &[u8], ss: (usize, usize), a: &[i16], dst: &mut [u16], st: usize, w: usize, h: usize, bd: u32) {
    for r in 0..h {
        for (i, d) in dst[r * st..][..w].iter_mut().enumerate() {
            let k = weight(m, ss, i, r);
            let p = (a[r * PST + i] as i32).clamp(0, (1 << bd) - 1);
            *d = ((k * *d as i32 + (64 - k) * p + 32) >> 6) as u16;
        }
    }
}

const OBMC: [u8; 64] = [
    0, 0, 45, 64, 39, 50, 59, 64, 36, 42, 48, 53, 57, 61, 64, 64, 34, 37, 40, 43, 46, 49, 52, 54, 56, 58, 60, 61, 64, 64, 64, 64, 33, 35, 36, 38, 40, 41, 43, 44, 45, 47, 48, 50, 51, 52, 53, 55, 56, 57, 58, 59, 60, 60, 61, 62, 64,
    64, 64, 64, 64, 64, 64, 64,
];

/// Fonde la predizione del vicino di sopra o di sinistra.
pub fn overlap(a: &[i16], dst: &mut [u16], st: usize, w: usize, h: usize, left: bool, bd: u32) {
    let max = (1 << bd) - 1;
    for r in 0..h {
        for (i, d) in dst[r * st..][..w].iter_mut().enumerate() {
            let m = if left { OBMC[w + i] } else { OBMC[h + r] } as i32;
            let p = (a[r * PST + i] as i32).clamp(0, max);
            *d = ((m * *d as i32 + (64 - m) * p + 32) >> 6) as u16;
        }
    }
}

/// Maschera dalla differenza fra le due predizioni.
#[allow(clippy::too_many_arguments)]
pub fn diff_mask(a: &[i16], b: &[i16], w: usize, h: usize, inverse: bool, post: u32, bd: u32, m: &mut [u8]) {
    let sh = bd - 8 + post;
    for r in 0..h {
        for i in 0..w {
            let d = (a[r * PST + i] as i32 - b[r * PST + i] as i32).abs();
            let d = (d + (1 << sh >> 1)) >> sh;
            let v = (38 + d / 16).min(64) as u8;
            m[r * PST + i] = if inverse { 64 - v } else { v };
        }
    }
}

/// Maschera della predizione mista: 0 uniforme, 1 verticale, 2 orizzontale, 3 morbida.
pub fn intra_mask(mode: u8, w: usize, h: usize, m: &mut [u8]) {
    let k = 128 / w.max(h);
    for r in 0..h {
        for i in 0..w {
            m[r * PST + i] = match mode {
                1 => II_WEIGHTS[r * k],
                2 => II_WEIGHTS[i * k],
                3 => II_WEIGHTS[r.min(i) * k],
                _ => 32,
            };
        }
    }
}

/// Maschere a cuneo, una tabella per misura di blocco.
pub struct Wedge {
    data: Vec<u8>,
    off: [usize; 22],
}

pub fn has_wedge(bs: usize) -> bool {
    matches!(bs, 3..=9 | 18 | 19)
}

impl Wedge {
    pub fn new() -> Wedge {
        const S: usize = 64;
        let mut ms = vec![0u8; 6 * S * S];
        let at = |d: usize, i: usize, j: usize| d * S * S + i * S + j;
        for i in 0..S {
            for j in 0..S {
                let sh = 16 - ((i as i32 + 1) >> 1);
                let t = if i & 1 == 0 { &WEDGE_EVEN } else { &WEDGE_ODD };
                let v = t[(j as i32 - sh).clamp(0, 63) as usize];
                ms[at(3, i, j)] = v;
                ms[at(2, j, i)] = v;
                ms[at(4, i, S - 1 - j)] = 64 - v;
                ms[at(5, S - 1 - j, i)] = 64 - v;
                ms[at(1, i, j)] = WEDGE_VERT[j];
                ms[at(0, j, i)] = WEDGE_VERT[j];
            }
        }
        let (mut data, mut off) = (Vec::new(), [0; 22]);
        for bs in (0..22).filter(|&b| has_wedge(b)) {
            off[bs] = data.len();
            let (w, h) = super::tile::dims(bs);
            let shape = if h > w {
                0
            } else if h < w {
                1
            } else {
                2
            };
            for sign in 0..2 {
                for &[dir, xo, yo] in &WEDGE_BOOK[shape] {
                    let (xo, yo) = (32 - (xo as usize * w >> 3), 32 - (yo as usize * h >> 3));
                    let g = |i: usize, j: usize| ms[at(dir as usize, yo + i, xo + j)];
                    let sum: usize = (0..w).map(|j| g(0, j) as usize).sum::<usize>() + (1..h).map(|i| g(i, 0) as usize).sum::<usize>();
                    let flip = (sum + (w + h - 1) / 2) / (w + h - 1) < 32;
                    for i in 0..h {
                        data.extend((0..w).map(|j| if (sign == 1) == flip { g(i, j) } else { 64 - g(i, j) }));
                    }
                }
            }
        }
        Wedge { data, off }
    }

    /// Copia la maschera del blocco in `m`.
    pub fn get(&self, bs: usize, sign: usize, index: usize, m: &mut [u8]) {
        let (w, h) = super::tile::dims(bs);
        let s = &self.data[self.off[bs] + (sign * 16 + index) * w * h..][..w * h];
        for (r, s) in s.chunks_exact(w).enumerate() {
            m[r * PST..][..w].copy_from_slice(s);
        }
    }
}
