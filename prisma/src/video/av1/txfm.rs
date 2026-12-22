//! Trasformate inverse (sezione 7.13): otto righe o colonne per volta, così il compilatore usa i vettori.
use super::tab::COS128;

const L: usize = 8;
type V = [i32; L];
type T = [V; 64];

/// Larghezza e altezza (log2) di ogni misura di trasformata.
pub const W2: [u8; 19] = [2, 3, 4, 5, 6, 2, 3, 3, 4, 4, 5, 5, 6, 2, 4, 3, 5, 4, 6];
pub const H2: [u8; 19] = [2, 3, 4, 5, 6, 3, 2, 4, 3, 5, 4, 6, 5, 4, 2, 5, 3, 6, 4];
const ROW_SHIFT: [u8; 19] = [0, 1, 2, 2, 2, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2];

#[derive(Clone, Copy, PartialEq)]
enum K {
    D,
    A,
    F,
    I,
}
use K::*;
const COL: [K; 16] = [D, A, D, A, F, D, F, A, F, I, D, I, A, I, F, I];
const ROW: [K; 16] = [D, D, A, A, D, F, F, F, A, I, I, D, I, A, I, F];

/// 4096·cos(a·π/128).
const fn cos128(a: i32) -> i32 {
    let a = (a & 255) as usize;
    match a {
        0..=64 => COS[a],
        65..=128 => -COS[128 - a],
        129..=192 => -COS[a - 128],
        _ => COS[256 - a],
    }
}
const COS: [i32; 65] = COS128;

const fn brev(n: u32, x: i32) -> i32 {
    ((x as u32).reverse_bits() >> (32 - n)) as i32
}

/// Rotazione; `flip` scambia le uscite.
#[inline(always)]
fn b(t: &mut T, a: i32, c: i32, ang: i32, flip: bool) {
    let (co, si) = (cos128(ang), cos128(ang - 64));
    let (a, c) = (a as usize & 63, c as usize & 63);
    let (p, q) = (t[a], t[c]);
    let (mut x, mut y) = ([0; L], [0; L]);
    for i in 0..L {
        x[i] = p[i].wrapping_mul(co).wrapping_sub(q[i].wrapping_mul(si)).wrapping_add(2048) >> 12;
        y[i] = p[i].wrapping_mul(si).wrapping_add(q[i].wrapping_mul(co)).wrapping_add(2048) >> 12;
    }
    if flip {
        (x, y) = (y, x);
    }
    t[a] = x;
    t[c] = y;
}

/// Somma e differenza con saturazione a ±`m`.
#[inline(always)]
fn h(t: &mut T, a: i32, c: i32, flip: bool, m: i32) {
    let (a, c) = if flip { (c, a) } else { (a, c) };
    let (a, c) = (a as usize & 63, c as usize & 63);
    let (p, q) = (t[a], t[c]);
    for i in 0..L {
        t[a][i] = p[i].wrapping_add(q[i]).clamp(!m, m);
        t[c][i] = p[i].wrapping_sub(q[i]).clamp(!m, m);
    }
}

#[inline(always)]
fn dct(t: &mut T, n: u32, m: i32) {
    let src = *t;
    for i in 0..1 << n {
        t[i] = src[brev(n, i as i32) as usize & 63];
    }
    if n == 6 {
        for i in 0..16 {
            b(t, 32 + i, 63 - i, 63 - 4 * brev(4, i), false);
        }
    }
    if n >= 5 {
        for i in 0..8 {
            b(t, 16 + i, 31 - i, 6 + (brev(3, 7 - i) << 3), false);
        }
    }
    if n == 6 {
        for i in 0..16 {
            h(t, 32 + i * 2, 33 + i * 2, i & 1 != 0, m);
        }
    }
    if n >= 4 {
        for i in 0..4 {
            b(t, 8 + i, 15 - i, 12 + (brev(2, 3 - i) << 4), false);
        }
    }
    if n >= 5 {
        for i in 0..8 {
            h(t, 16 + 2 * i, 17 + 2 * i, i & 1 != 0, m);
        }
    }
    if n == 6 {
        for i in 0..4 {
            for j in 0..2 {
                b(t, 62 - i * 4 - j, 33 + i * 4 + j, 60 - 16 * brev(2, i) + 64 * j, true);
            }
        }
    }
    if n >= 3 {
        for i in 0..2 {
            b(t, 4 + i, 7 - i, 56 - 32 * i, false);
        }
    }
    if n >= 4 {
        for i in 0..4 {
            h(t, 8 + 2 * i, 9 + 2 * i, i & 1 != 0, m);
        }
    }
    if n >= 5 {
        for i in 0..2 {
            for j in 0..2 {
                b(t, 30 - 4 * i - j, 17 + 4 * i + j, 24 + (j << 6) + ((1 - i) << 5), true);
            }
        }
    }
    if n == 6 {
        for i in 0..8 {
            for j in 0..2 {
                h(t, 32 + i * 4 + j, 35 + i * 4 - j, i & 1 != 0, m);
            }
        }
    }
    for i in 0..2 {
        b(t, 2 * i, 2 * i + 1, 32 + 16 * i, i == 0);
    }
    if n >= 3 {
        for i in 0..2 {
            h(t, 4 + 2 * i, 5 + 2 * i, i != 0, m);
        }
    }
    if n >= 4 {
        for i in 0..2 {
            b(t, 14 - i, 9 + i, 48 + 64 * i, true);
        }
    }
    if n >= 5 {
        for i in 0..4 {
            for j in 0..2 {
                h(t, 16 + 4 * i + j, 19 + 4 * i - j, i & 1 != 0, m);
            }
        }
    }
    if n == 6 {
        for i in 0..2 {
            for j in 0..4 {
                b(t, 61 - i * 8 - j, 34 + i * 8 + j, 56 - i * 32 + (j >> 1) * 64, true);
            }
        }
    }
    for i in 0..2 {
        h(t, i, 3 - i, false, m);
    }
    if n >= 3 {
        b(t, 6, 5, 32, true);
    }
    if n >= 4 {
        for i in 0..2 {
            for j in 0..2 {
                h(t, 8 + 4 * i + j, 11 + 4 * i - j, i != 0, m);
            }
        }
    }
    if n >= 5 {
        for i in 0..4 {
            b(t, 29 - i, 18 + i, 48 + (i >> 1) * 64, true);
        }
    }
    if n == 6 {
        for i in 0..4 {
            for j in 0..4 {
                h(t, 32 + 8 * i + j, 39 + 8 * i - j, i & 1 != 0, m);
            }
        }
    }
    if n >= 3 {
        for i in 0..4 {
            h(t, i, 7 - i, false, m);
        }
    }
    if n >= 4 {
        for i in 0..2 {
            b(t, 13 - i, 10 + i, 32, true);
        }
    }
    if n >= 5 {
        for i in 0..2 {
            for j in 0..4 {
                h(t, 16 + i * 8 + j, 23 + i * 8 - j, i != 0, m);
            }
        }
    }
    if n == 6 {
        for i in 0..8 {
            b(t, 59 - i, 36 + i, if i < 4 { 48 } else { 112 }, true);
        }
    }
    if n >= 4 {
        for i in 0..8 {
            h(t, i, 15 - i, false, m);
        }
    }
    if n >= 5 {
        for i in 0..4 {
            b(t, 27 - i, 20 + i, 32, true);
        }
    }
    if n == 6 {
        for i in 0..8 {
            h(t, 32 + i, 47 - i, false, m);
            h(t, 48 + i, 63 - i, true, m);
        }
    }
    if n >= 5 {
        for i in 0..16 {
            h(t, i, 31 - i, false, m);
        }
    }
    if n == 6 {
        for i in 0..8 {
            b(t, 55 - i, 40 + i, 32, true);
        }
        for i in 0..32 {
            h(t, i, 63 - i, false, m);
        }
    }
}

fn adst4(t: &mut T) {
    for l in 0..L {
        let x = [t[0][l], t[1][l], t[2][l], t[3][l]];
        let k = |c: i32, v: i32| v.wrapping_mul(c);
        let s0 = k(1321, x[0]).wrapping_add(k(3803, x[2])).wrapping_add(k(2482, x[3]));
        let s1 = k(2482, x[0]).wrapping_sub(k(1321, x[2])).wrapping_sub(k(3803, x[3]));
        let s2 = k(3344, x[0].wrapping_sub(x[2]).wrapping_add(x[3]));
        let s3 = k(3344, x[1]);
        let r = |v: i32| v.wrapping_add(2048) >> 12;
        t[0][l] = r(s0.wrapping_add(s3));
        t[1][l] = r(s1.wrapping_add(s3));
        t[2][l] = r(s2);
        t[3][l] = r(s0.wrapping_add(s1).wrapping_sub(s3));
    }
}

#[inline(always)]
fn adst_in(t: &mut T, n: u32) {
    let src = *t;
    let k = 1usize << n;
    for i in 0..k {
        t[i] = src[if i & 1 != 0 { i - 1 } else { k - i - 1 }];
    }
}

#[inline(always)]
fn adst_out(t: &mut T, n: u32) {
    let src = *t;
    for i in 0..1usize << n {
        let g = i ^ (i >> 1);
        // codice di Gray a bit rovesciati
        let idx = (((g & 1) << 3 | (g >> 1 & 1) << 2 | (g >> 2 & 1) << 1 | (g >> 3 & 1)) >> (4 - n)) & 15;
        t[i] = if i & 1 != 0 { src[idx].map(|v| v.wrapping_neg()) } else { src[idx] };
    }
}

fn adst8(t: &mut T, m: i32) {
    adst_in(t, 3);
    for i in 0..4 {
        b(t, 2 * i, 2 * i + 1, 60 - 16 * i, true);
    }
    for i in 0..4 {
        h(t, i, 4 + i, false, m);
    }
    for i in 0..2 {
        b(t, 4 + 3 * i, 5 + i, 48 - 32 * i, true);
    }
    for i in 0..2 {
        for j in 0..2 {
            h(t, 4 * j + i, 2 + 4 * j + i, false, m);
        }
    }
    for i in 0..2 {
        b(t, 2 + 4 * i, 3 + 4 * i, 32, true);
    }
    adst_out(t, 3);
}

fn adst16(t: &mut T, m: i32) {
    adst_in(t, 4);
    for i in 0..8 {
        b(t, 2 * i, 2 * i + 1, 62 - 8 * i, true);
    }
    for i in 0..8 {
        h(t, i, 8 + i, false, m);
    }
    for i in 0..2 {
        b(t, 8 + 2 * i, 9 + 2 * i, 56 - 32 * i, true);
        b(t, 13 + 2 * i, 12 + 2 * i, 8 + 32 * i, true);
    }
    for i in 0..4 {
        for j in 0..2 {
            h(t, 8 * j + i, 4 + 8 * j + i, false, m);
        }
    }
    for i in 0..2 {
        for j in 0..2 {
            b(t, 4 + 8 * j + 3 * i, 5 + 8 * j + i, 48 - 32 * i, true);
        }
    }
    for i in 0..2 {
        for j in 0..4 {
            h(t, 4 * j + i, 2 + 4 * j + i, false, m);
        }
    }
    for i in 0..4 {
        b(t, 2 + 4 * i, 3 + 4 * i, 32, true);
    }
    adst_out(t, 4);
}

fn identity(t: &mut T, n: u32) {
    let scale = |v: i32, k: i64| ((v as i64 * k + 2048) >> 12) as i32;
    for r in &mut t[..1 << n] {
        *r = match n {
            2 => r.map(|v| scale(v, 5793)),
            3 => r.map(|v| v.wrapping_mul(2)),
            4 => r.map(|v| scale(v, 11586)),
            _ => r.map(|v| v.wrapping_mul(4)),
        };
    }
}

// Una copia per lunghezza, con i cicli srotolati dal compilatore.
fn dct4(t: &mut T, m: i32) {
    dct(t, 2, m)
}
fn dct8(t: &mut T, m: i32) {
    dct(t, 3, m)
}
fn dct16(t: &mut T, m: i32) {
    dct(t, 4, m)
}
fn dct32(t: &mut T, m: i32) {
    dct(t, 5, m)
}
fn dct64(t: &mut T, m: i32) {
    dct(t, 6, m)
}

fn run(t: &mut T, k: K, n: u32, m: i32) {
    match (k, n) {
        (D, 2) => dct4(t, m),
        (D, 3) => dct8(t, m),
        (D, 4) => dct16(t, m),
        (D, 5) => dct32(t, m),
        (D, _) => dct64(t, m),
        (I, _) => identity(t, n),
        (_, 2) => adst4(t),
        (_, 3) => adst8(t, m),
        _ => adst16(t, m),
    }
}

pub struct Txfm {
    t: T,
    buf: [i32; 64 * 64],
}

impl Txfm {
    pub fn new() -> Self {
        Txfm { t: [[0; L]; 64], buf: [0; 64 * 64] }
    }

    /// Trasforma e somma a `dst`. `c`: coefficienti a righe di `min(w, 32)`, azzerati all'uscita;
    /// `last`: ultima riga e ultima colonna con coefficienti.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, c: &mut [i32], sz: usize, ty: usize, last: (usize, usize), bd: u32, dst: &mut [u16], st: usize) {
        let (n, k) = (W2[sz] as u32, H2[sz] as u32);
        let (w, hh) = (1usize << n, 1usize << k);
        let tw = w.min(32);
        let max = (1i32 << bd) - 1;
        let rect = n.abs_diff(k) == 1;
        let rs = ROW_SHIFT[sz] as u32;
        let r2 = |v: i32| v.wrapping_mul(2896).wrapping_add(2048) >> 12;
        let round = |v: i32, s: u32| if s > 0 { v.wrapping_add(1 << (s - 1)) >> s } else { v };
        let cm = (1i32 << (bd.max(10) + 5)) - 1;
        if ty == 0 && last == (0, 0) {
            // solo la continua: un unico scarto per tutto il blocco
            let mut v = core::mem::take(&mut c[0]);
            if rect {
                v = r2(v);
            }
            v = round(r2(v), rs).clamp(!cm, cm);
            v = round(r2(v), 4);
            for r in 0..hh {
                for p in &mut dst[r * st..][..w] {
                    *p = (*p as i32 + v).clamp(0, max) as u16;
                }
            }
            return;
        }
        let (rk, ck) = (ROW[ty], COL[ty]);
        let rows = last.0 + 1;
        let rm = (1i32 << (bd + 7)) - 1;
        let t = &mut self.t;
        for r0 in (0..rows).step_by(L) {
            let nr = (rows - r0).min(L);
            for (j, v) in t[..w].iter_mut().enumerate() {
                *v = [0; L];
                if j <= last.1 {
                    for i in 0..nr {
                        v[i] = c[(r0 + i) * tw + j];
                    }
                }
            }
            if rect {
                for v in &mut t[..=last.1] {
                    *v = v.map(r2);
                }
            }
            run(t, rk, n, rm);
            for (j, v) in t[..w].iter().enumerate() {
                let x = if rk == F { w - 1 - j } else { j };
                for i in 0..nr {
                    self.buf[((r0 + i) * w + x) & 4095] = round(v[i], rs).clamp(!cm, cm);
                }
            }
        }
        c[..rows * tw].fill(0);
        for x0 in (0..w).step_by(L) {
            let nc = (w - x0).min(L);
            for (i, v) in t[..hh].iter_mut().enumerate() {
                *v = [0; L];
                if i < rows {
                    v[..nc].copy_from_slice(&self.buf[i * w + x0..][..nc]);
                }
            }
            run(t, ck, k, cm);
            for (i, v) in t[..hh].iter().enumerate() {
                let y = if ck == F { hh - 1 - i } else { i };
                let o = &mut dst[y * st + x0..][..nc];
                for (p, &d) in o.iter_mut().zip(v) {
                    *p = (*p as i32 + (d.wrapping_add(8) >> 4)).clamp(0, max) as u16;
                }
            }
        }
    }

    /// Walsh-Hadamard 4×4 dei blocchi senza perdita.
    pub fn wht(&mut self, c: &mut [i32], bd: u32, dst: &mut [u16], st: usize) {
        fn pass(t: [i32; 4], s: u32) -> [i32; 4] {
            let (mut a, mut c, mut d, mut b) = (t[0] >> s, t[1] >> s, t[2] >> s, t[3] >> s);
            a = a.wrapping_add(c);
            d = d.wrapping_sub(b);
            let e = a.wrapping_sub(d) >> 1;
            b = e.wrapping_sub(b);
            c = e.wrapping_sub(c);
            [a.wrapping_sub(b), b, c, d.wrapping_add(c)]
        }
        let mut m = [[0i32; 4]; 4];
        for i in 0..4 {
            m[i] = pass([c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]], 2);
        }
        c[..16].fill(0);
        for j in 0..4 {
            let v = pass([m[0][j], m[1][j], m[2][j], m[3][j]], 0);
            for i in 0..4 {
                let p = &mut dst[i * st + j];
                *p = (*p as i32).wrapping_add(v[i]).clamp(0, (1 << bd) - 1) as u16;
            }
        }
    }
}
