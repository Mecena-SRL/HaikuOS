//! Decodificatore VP8 (RFC 6386) per il video WebM e il WebP lossy: keyframe e interframe con
//! riferimenti last/golden/altref, moto a 6 tap o bilineare, split, partizioni multiple, filtro di anello.

use super::vp8tab::*;
use crate::image::{Image, ImageError, ImageError::*};
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;

type R<T> = Result<T, ImageError>;

fn le(d: &[u8], i: usize, n: usize) -> R<usize> {
    d.get(i..i + n).map(|s| s.iter().rev().fold(0, |v, &b| v << 8 | b as usize)).ok_or(Truncated)
}

pub(super) struct Bool<'a> {
    d: &'a [u8],
    val: u64,
    cnt: i32,
    rng: u32,
}

impl<'a> Bool<'a> {
    pub(super) fn new(d: &'a [u8]) -> Self {
        let mut b = Bool { d, val: 0, cnt: -8, rng: 255 };
        b.fill();
        b
    }

    /// Carica byte nella finestra; finiti i dati entrano zeri.
    fn fill(&mut self) {
        let mut sh = 48 - self.cnt;
        while sh >= 0 {
            let Some((&x, r)) = self.d.split_first() else {
                self.cnt += 0x4000;
                return;
            };
            self.d = r;
            self.val |= (x as u64) << sh;
            self.cnt += 8;
            sh -= 8;
        }
    }

    pub(super) fn read(&mut self, p: u8) -> bool {
        let split = 1 + (((self.rng - 1) * p as u32) >> 8);
        if self.cnt < 0 {
            self.fill();
        }
        let big = (split as u64) << 56;
        let bit = self.val >= big;
        if bit {
            self.rng -= split;
            self.val -= big;
        } else {
            self.rng = split;
        }
        let sh = self.rng.leading_zeros() - 24;
        self.rng <<= sh;
        self.val <<= sh;
        self.cnt -= sh as i32;
        bit
    }

    pub(super) fn bit(&mut self) -> bool {
        self.read(128)
    }

    pub(super) fn lit(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit() as u32)
    }

    /// Valore con segno a `n` bit, presente solo se il flag che lo precede è 1.
    fn opt(&mut self, n: u32) -> i32 {
        if !self.bit() {
            return 0;
        }
        let v = self.lit(n) as i32;
        if self.bit() { -v } else { v }
    }

    /// Lettura da albero: indici positivi sono nodi, foglie come -valore.
    pub(super) fn tree(&mut self, t: &[i8], p: &[u8]) -> u8 {
        let mut i = 0usize;
        loop {
            let n = t[i + self.read(p[i >> 1]) as usize];
            if n <= 0 {
                return (-n) as u8;
            }
            i = n as usize;
        }
    }
}

// modi 16×16: DC, V, H, TM, BPRED; modi 4×4: B_DC, B_TM, B_VE, B_HE, B_LD, B_RD, B_VR, B_VL, B_HD, B_HU
const DC: u8 = 0;
const V: u8 = 1;
const H: u8 = 2;
const BPRED: u8 = 4;
// modi inter, nello stesso campo `ymode`
const ZERO: u8 = 5;
const NEAREST: u8 = 6;
const NEAR: u8 = 7;
const NEW: u8 = 8;
const SPLIT: u8 = 9;
const KF_YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, -0, -1, -2, -3];
const YMODE_TREE: [i8; 8] = [-0, 2, 4, 6, -1, -2, -3, -4];
const SPLIT_TREE: [i8; 6] = [-3, 2, -2, 4, -0, -1];
const SMALL_MV_TREE: [i8; 14] = [2, 8, 4, 6, -0, -1, -2, -3, 10, 12, -4, -5, -6, -7];
const BMODE_PROBS: [u8; 9] = [120, 90, 79, 133, 87, 85, 80, 111, 151];
const UV_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];
const BMODE_TREE: [i8; 18] = [-0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -5, -6, -4, 14, -7, 16, -8, -9];
const ZZ: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const CATS: [&[u8]; 4] = [&[173, 148, 140], &[176, 155, 140, 135], &[180, 157, 141, 134, 130], &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129]];

/// Piano w×h (multipli di 8) con bordo di 8 pixel: 127 sopra e 129 a sinistra per le predizioni intra.
struct Plane {
    s: usize,
    w: usize,
    h: usize,
    d: Vec<u8>,
}

type Frame = [Plane; 3];

const B: usize = 8;

impl Plane {
    fn new(w: usize, h: usize) -> Plane {
        let s = w + 2 * B;
        let mut p = Plane { s, w, h, d: vec![0; s * (h + 2 * B)] };
        let i = p.at(0, 0) - s - 1;
        p.d[i..i + w + 5].fill(127);
        for y in 0..h {
            let i = p.at(0, y) - 1;
            p.d[i] = 129;
        }
        p
    }
    fn at(&self, x: usize, y: usize) -> usize {
        (y + B) * self.s + x + B
    }
}

#[derive(Clone, Copy, Default)]
struct Mb {
    ymode: u8,
    uvmode: u8,
    seg: u8,
    /// Riferimento: 0 intra, 1 last, 2 golden, 3 altref.
    rf: u8,
    skip: bool,
    /// Almeno un blocco con token (decide i bordi interni del filtro).
    coded: bool,
    bmodes: [u8; 16],
    /// Vettori dei 16 sottoblocchi [riga, colonna] in quarti di pixel.
    mvs: [[i32; 2]; 16],
}

/// Token di un blocco 4×4 da `n` in poi, dequantizzati in ordine naturale; ritorna la posizione dopo l'ultimo.
fn coeffs(b: &mut Bool, p: &[[[u8; 11]; 3]; 8], ctx: usize, mut n: usize, dq: [i32; 2], out: &mut [i16]) -> usize {
    let mut pr = &p[BANDS[n]][ctx];
    while n < 16 {
        if !b.read(pr[0]) {
            return n;
        }
        while !b.read(pr[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            pr = &p[BANDS[n]][0];
        }
        let (v, ctx) = if !b.read(pr[2]) {
            (1, 1)
        } else if !b.read(pr[3]) {
            (if !b.read(pr[4]) { 2 } else { 3 + b.read(pr[5]) as i32 }, 2)
        } else if !b.read(pr[6]) {
            (if !b.read(pr[7]) { 5 + b.read(159) as i32 } else { 7 + 2 * b.read(165) as i32 + b.read(145) as i32 }, 2)
        } else {
            let b1 = b.read(pr[8]) as usize;
            let cat = 2 * b1 + b.read(pr[9 + b1]) as usize;
            (CATS[cat].iter().fold(0, |v, &q| 2 * v + b.read(q) as i32) + 3 + (8 << cat), 2)
        };
        let v = if b.bit() { -v } else { v };
        out[ZZ[n]] = (v * dq[(n > 0) as usize]) as i16;
        n += 1;
        pr = &p[BANDS[n]][ctx];
    }
    16
}

/// Walsh-Hadamard inversa del blocco Y2: i DC dei 16 blocchi luma.
fn iwht(i: &[i16], o: &mut [i16; 16]) {
    let mut t = [0i32; 16];
    for c in 0..4 {
        let (a, b) = (i[c] as i32 + i[12 + c] as i32, i[4 + c] as i32 + i[8 + c] as i32);
        let (cc, d) = (i[4 + c] as i32 - i[8 + c] as i32, i[c] as i32 - i[12 + c] as i32);
        t[c] = a + b;
        t[4 + c] = cc + d;
        t[8 + c] = a - b;
        t[12 + c] = d - cc;
    }
    for r in 0..4 {
        let s = &t[r * 4..r * 4 + 4];
        let (a, b, cc, d) = (s[0] + s[3], s[1] + s[2], s[1] - s[2], s[0] - s[3]);
        o[r * 4] = ((a + b + 3) >> 3) as i16;
        o[r * 4 + 1] = ((cc + d + 3) >> 3) as i16;
        o[r * 4 + 2] = ((a - b + 3) >> 3) as i16;
        o[r * 4 + 3] = ((d - cc + 3) >> 3) as i16;
    }
}

/// DCT inversa 4×4 sommata alla predizione in `d[o..]`.
fn idct_add(c: &[i16], d: &mut [u8], o: usize, s: usize) {
    const C1: i32 = 20091;
    const S1: i32 = 35468;
    let mut out = [0i32; 16];
    if c[1..].iter().all(|&v| v == 0) {
        out = [(c[0] as i32 + 4) >> 3; 16];
    } else {
        let mut t = [0i16; 16];
        for k in 0..4 {
            let (i0, i1, i2, i3) = (c[k] as i32, c[4 + k] as i32, c[8 + k] as i32, c[12 + k] as i32);
            let (a, b) = (i0 + i2, i0 - i2);
            let cc = ((i1 * S1) >> 16) - (i3 + ((i3 * C1) >> 16));
            let dd = (i1 + ((i1 * C1) >> 16)) + ((i3 * S1) >> 16);
            t[k] = (a + dd) as i16;
            t[12 + k] = (a - dd) as i16;
            t[4 + k] = (b + cc) as i16;
            t[8 + k] = (b - cc) as i16;
        }
        for r in 0..4 {
            let (i0, i1, i2, i3) = (t[r * 4] as i32, t[r * 4 + 1] as i32, t[r * 4 + 2] as i32, t[r * 4 + 3] as i32);
            let (a, b) = (i0 + i2, i0 - i2);
            let cc = ((i1 * S1) >> 16) - (i3 + ((i3 * C1) >> 16));
            let dd = (i1 + ((i1 * C1) >> 16)) + ((i3 * S1) >> 16);
            out[r * 4] = ((a + dd + 4) >> 3) as i16 as i32;
            out[r * 4 + 3] = ((a - dd + 4) >> 3) as i16 as i32;
            out[r * 4 + 1] = ((b + cc + 4) >> 3) as i16 as i32;
            out[r * 4 + 2] = ((b - cc + 4) >> 3) as i16 as i32;
        }
    }
    for r in 0..4 {
        for k in 0..4 {
            let p = &mut d[o + r * s + k];
            *p = (*p as i32 + out[r * 4 + k]).clamp(0, 255) as u8;
        }
    }
}

/// Predizione 16×16 o 8×8 (DC, V, H, TM) dai pixel già nel piano.
fn pred_block(p: &mut Plane, x: usize, y: usize, n: usize, mode: u8, up: bool, left: bool) {
    let (s, o) = (p.s, p.at(x, y));
    let d = &mut p.d;
    match mode {
        DC => {
            let sh = n.trailing_zeros() - 1 + up as u32 + left as u32;
            let mut sum = 0u32;
            if up {
                sum += d[o - s..o - s + n].iter().map(|&v| v as u32).sum::<u32>();
            }
            if left {
                sum += (0..n).map(|r| d[o + r * s - 1] as u32).sum::<u32>();
            }
            let v = if up || left { ((sum + (1 << (sh - 1))) >> sh) as u8 } else { 128 };
            for r in 0..n {
                d[o + r * s..o + r * s + n].fill(v);
            }
        }
        V => (0..n).for_each(|r| d.copy_within(o - s..o - s + n, o + r * s)),
        H => {
            for r in 0..n {
                let v = d[o + r * s - 1];
                d[o + r * s..o + r * s + n].fill(v);
            }
        }
        _ => {
            let tl = d[o - s - 1] as i32;
            for r in 0..n {
                let l = d[o + r * s - 1] as i32 - tl;
                for k in 0..n {
                    d[o + r * s + k] = (l + d[o - s + k] as i32).clamp(0, 255) as u8;
                }
            }
        }
    }
}

/// Verticale-destra sul bordo `e` (sinistra-basso → alto-destra).
fn vr(e: &[i32; 9], r: usize, c: usize) -> i32 {
    let z = 2 * c as isize - r as isize;
    let i = |k: isize| e[k as usize];
    if z < 0 {
        let k = 4 + z;
        (i(k) + 2 * i(k + 1) + i(k + 2) + 2) >> 2
    } else if z & 1 == 0 {
        let k = 4 + c as isize - r as isize / 2;
        (i(k) + i(k + 1) + 1) >> 1
    } else {
        let k = 3 + c as isize - (r as isize - 1) / 2;
        (i(k) + 2 * i(k + 1) + i(k + 2) + 2) >> 2
    }
}

/// Predizione di un sottoblocco 4×4 (dieci modi) in `d[o..]`.
fn pred4(d: &mut [u8], o: usize, s: usize, mode: u8) {
    let a: [i32; 8] = core::array::from_fn(|k| d[o - s + k] as i32);
    let l: [i32; 4] = core::array::from_fn(|k| d[o + k * s - 1] as i32);
    let p = d[o - s - 1] as i32;
    // bordo da sinistra-basso a destra-alto: L3 L2 L1 L0 P A0 A1 A2 A3
    let e = [l[3], l[2], l[1], l[0], p, a[0], a[1], a[2], a[3]];
    let a3 = |x: i32, y: i32, z: i32| (x + 2 * y + z + 2) >> 2;
    let a2 = |x: i32, y: i32| (x + y + 1) >> 1;
    let mut b = [0i32; 16];
    match mode {
        0 => b = [(a[..4].iter().sum::<i32>() + l.iter().sum::<i32>() + 4) >> 3; 16],
        1 => {
            for r in 0..4 {
                for c in 0..4 {
                    b[r * 4 + c] = (l[r] + a[c] - p).clamp(0, 255);
                }
            }
        }
        2 => {
            for c in 0..4 {
                let v = a3(if c == 0 { p } else { a[c - 1] }, a[c], a[c + 1]);
                for r in 0..4 {
                    b[r * 4 + c] = v;
                }
            }
        }
        3 => {
            let v = [a3(p, l[0], l[1]), a3(l[0], l[1], l[2]), a3(l[1], l[2], l[3]), a3(l[2], l[3], l[3])];
            for r in 0..4 {
                b[r * 4..r * 4 + 4].fill(v[r]);
            }
        }
        4 => {
            for r in 0..4 {
                for c in 0..4 {
                    let i = r + c;
                    b[r * 4 + c] = if i == 6 { a3(a[6], a[7], a[7]) } else { a3(a[i], a[i + 1], a[i + 2]) };
                }
            }
        }
        _ => {
            // diagonali (RFC 6386, 12.3): HD è VR trasposto sul bordo rovesciato
            let mut er = e;
            er.reverse();
            for r in 0..4 {
                for c in 0..4 {
                    b[r * 4 + c] = match mode {
                        5 => a3(e[3 - r + c], e[4 - r + c], e[5 - r + c]),
                        6 => vr(&e, r, c),
                        8 => vr(&er, c, r),
                        7 => match (r, c) {
                            (2, 3) => a3(a[4], a[5], a[6]),
                            (3, 3) => a3(a[5], a[6], a[7]),
                            _ if r & 1 == 0 => a2(a[c + r / 2], a[c + r / 2 + 1]),
                            _ => a3(a[c + r / 2], a[c + r / 2 + 1], a[c + r / 2 + 2]),
                        },
                        _ => match c + 2 * r {
                            z @ 0..=4 if z & 1 == 0 => a2(l[z / 2], l[z / 2 + 1]),
                            z @ 1..=5 => a3(l[z / 2], l[z / 2 + 1], l[(z / 2 + 2).min(3)]),
                            _ => l[3],
                        },
                    };
                }
            }
        }
    }
    for r in 0..4 {
        for c in 0..4 {
            d[o + r * s + c] = b[r * 4 + c] as u8;
        }
    }
}

#[derive(Clone, Copy)]
struct Lim {
    e: i32,
    i: i32,
    h: i32,
}

fn c8(v: i32) -> i32 {
    v.clamp(-128, 127)
}

fn s2u(v: i32) -> u8 {
    (c8(v) + 128) as u8
}

/// Filtro normale su `n` pixel lungo un bordo: `step` attraversa il bordo, `pitch` scorre lungo di esso.
/// `mb`: bordo di macroblocco (filtro largo).
fn edge(d: &mut [u8], o: usize, step: usize, pitch: usize, n: usize, l: Lim, mb: bool) {
    for k in 0..n {
        let i = o + k * pitch;
        let px = |j: isize| d[(i as isize + j * step as isize) as usize] as i32;
        let (p3, p2, p1, p0, q0, q1, q2, q3) = (px(-4), px(-3), px(-2), px(-1), px(0), px(1), px(2), px(3));
        if (p3 - p2).abs() > l.i
            || (p2 - p1).abs() > l.i
            || (p1 - p0).abs() > l.i
            || (q1 - q0).abs() > l.i
            || (q2 - q1).abs() > l.i
            || (q3 - q2).abs() > l.i
            || (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > l.e
        {
            continue;
        }
        let hev = (p1 - p0).abs() > l.h || (q1 - q0).abs() > l.h;
        let [p2, p1, p0, q0, q1, q2] = [p2, p1, p0, q0, q1, q2].map(|v| v - 128);
        let mut set = |j: isize, v: i32| d[(i as isize + j * step as isize) as usize] = s2u(v);
        if mb {
            let w = c8(c8(p1 - q1) + 3 * (q0 - p0));
            if hev {
                set(0, q0 - (c8(w + 4) >> 3));
                set(-1, p0 + (c8(w + 3) >> 3));
            } else {
                for (j, (m, pp, qq)) in [(27, p0, q0), (18, p1, q1), (9, p2, q2)].into_iter().enumerate() {
                    let a = c8((m * w + 63) >> 7);
                    set(j as isize, qq - a);
                    set(-1 - j as isize, pp + a);
                }
            }
        } else {
            let a = c8(if hev { c8(p1 - q1) } else { 0 } + 3 * (q0 - p0));
            let f1 = c8(a + 4) >> 3;
            set(0, q0 - f1);
            set(-1, p0 + (c8(a + 3) >> 3));
            if !hev {
                let a = (f1 + 1) >> 1;
                set(1, q1 - a);
                set(-2, p1 + a);
            }
        }
    }
}

/// Filtro semplice (solo luma, due pixel per lato).
fn simple(d: &mut [u8], o: usize, step: usize, pitch: usize, n: usize, e: i32) {
    for k in 0..n {
        let i = o + k * pitch;
        let (p1, p0, q0, q1) = (d[i - 2 * step] as i32, d[i - step] as i32, d[i] as i32, d[i + step] as i32);
        if (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > e {
            continue;
        }
        let a = c8(c8(p1 - q1) + 3 * (q0 - p0));
        d[i] = s2u(q0 - 128 - (c8(a + 4) >> 3));
        d[i - step] = s2u(p0 - 128 + (c8(a + 3) >> 3));
    }
}

/// Vettore di moto: componente lunga o albero corto, poi segno.
fn mv_comp(b: &mut Bool, p: &[u8; 19]) -> i32 {
    let x = if b.read(p[0]) {
        let mut x = (0..3).chain((4..10).rev()).fold(0, |x, i| x + ((b.read(p[9 + i]) as i32) << i));
        if x & 0xFFF0 == 0 || b.read(p[12]) {
            x += 8; // bit 3 implicito se mancano quelli alti
        }
        x
    } else {
        b.tree(&SMALL_MV_TREE, &p[2..9]) as i32
    };
    if x != 0 && b.read(p[1]) { -x } else { x }
}

fn read_mv(b: &mut Bool, p: &[[u8; 19]; 2], base: [i32; 2]) -> [i32; 2] {
    let y = mv_comp(b, &p[0]);
    [base[0] + y, base[1] + mv_comp(b, &p[1])]
}

/// Modo inter e vettori del macroblocco `i`, coi vicini come `vp8_find_near_mvs`; `lo`/`hi` limitano i predetti.
#[allow(clippy::too_many_arguments)]
fn inter_modes(b: &mut Bool, mbs: &[Mb], i: usize, st: usize, m: &mut Mb, bias: &[bool; 4], lo: [i32; 2], hi: [i32; 2], mvp: &[[u8; 19]; 2]) {
    let nb = [(i - st, 2), (i - 1, 2), (i - st - 1, 1)];
    let (mut near, mut cnt, mut n) = ([[0i32; 2]; 4], [0u8; 4], 0);
    for (k, w) in nb {
        let e = &mbs[k];
        if e.rf == 0 {
            continue;
        }
        let mut v = e.mvs[15];
        if v == [0, 0] {
            cnt[0] += w;
            continue;
        }
        if bias[e.rf as usize] != bias[m.rf as usize] {
            v = [-v[0], -v[1]];
        }
        if v != near[n] {
            n += 1;
            near[n] = v;
        }
        cnt[n] += w;
    }
    if cnt[3] > 0 && near[3] == near[1] {
        cnt[1] += 1;
    }
    cnt[3] = nb.iter().map(|&(k, w)| if mbs[k].ymode == SPLIT { w } else { 0 }).sum();
    if cnt[2] > cnt[1] {
        cnt.swap(1, 2);
        near.swap(1, 2);
    }
    if cnt[1] >= cnt[0] {
        near[0] = near[1];
    }
    let cl = |v: [i32; 2]| [v[0].clamp(lo[0], hi[0]), v[1].clamp(lo[1], hi[1])];
    let best = cl(near[0]);
    let p: [u8; 4] = core::array::from_fn(|k| MODE_CONTEXTS[cnt[k] as usize][k]);
    let (mode, mv) = if !b.read(p[0]) {
        (ZERO, [0, 0])
    } else if !b.read(p[1]) {
        (NEAREST, cl(near[1]))
    } else if !b.read(p[2]) {
        (NEAR, cl(near[2]))
    } else if !b.read(p[3]) {
        (NEW, read_mv(b, mvp, best))
    } else {
        m.ymode = SPLIT;
        let s = b.tree(&SPLIT_TREE, &[110, 111, 150]) as usize;
        let map = &SPLITS[s];
        for j in 0..[2u8, 2, 4, 16][s] {
            let k = map.iter().position(|&x| x == j).unwrap_or(0);
            let l = if k & 3 > 0 { m.mvs[k - 1] } else { mbs[i - 1].mvs[k + 3] };
            let a = if k > 3 { m.mvs[k - 4] } else { mbs[i - st].mvs[k + 12] };
            let z = [0, 0];
            let pr = &SUBMV_PROBS[if l == a { 3 + (a == z) as usize } else if a == z { 2 } else { (l == z) as usize }];
            let v = if !b.read(pr[0]) {
                l
            } else if !b.read(pr[1]) {
                a
            } else if !b.read(pr[2]) {
                z
            } else {
                read_mv(b, mvp, best)
            };
            m.mvs.iter_mut().zip(map).filter(|x| *x.1 == j).for_each(|x| *x.0 = v);
        }
        return;
    };
    m.ymode = mode;
    m.mvs = [mv; 16];
}

/// Compensazione del moto di un blocco n×n in (x, y): vettore in quarti di pixel (luma, `sh` = 2) o ottavi (croma, `sh` = 3).
/// Fuori dal fotogramma si replica il bordo.
#[allow(clippy::too_many_arguments)]
fn mc(src: &Plane, dst: &mut Plane, x: usize, y: usize, n: usize, v: [i32; 2], sh: u32, f: &[[i32; 6]; 8]) {
    let (fy, fx) = (((v[0] << (3 - sh)) & 7) as usize, ((v[1] << (3 - sh)) & 7) as usize);
    let (sx, sy, t) = (x as i32 + (v[1] >> sh) - 2, y as i32 + (v[0] >> sh) - 2, n + 5);
    let mut a = [0u8; 21 * 21];
    for r in 0..t {
        let o = src.at(0, (sy + r as i32).clamp(0, src.h as i32 - 1) as usize);
        let row = &mut a[r * t..r * t + t];
        if sx >= 0 && sx as usize + t <= src.w {
            row.copy_from_slice(&src.d[o + sx as usize..o + sx as usize + t]);
        } else {
            row.iter_mut().enumerate().for_each(|(k, p)| *p = src.d[o + (sx + k as i32).clamp(0, src.w as i32 - 1) as usize]);
        }
    }
    if fx == 0 && fy == 0 {
        for r in 0..n {
            let (o, i) = (dst.at(x, y + r), (r + 2) * t + 2);
            dst.d[o..o + n].copy_from_slice(&a[i..i + n]);
        }
        return;
    }
    let tap = |s: &[u8], i: usize, st: usize, f: &[i32; 6]| ((f.iter().enumerate().map(|(j, &c)| c * s[i + j * st - 2 * st] as i32).sum::<i32>() + 64) >> 7).clamp(0, 255) as u8;
    let mut hb = [0u8; 16 * 21];
    for r in 0..t {
        for k in 0..n {
            hb[r * n + k] = if fx == 0 { a[r * t + k + 2] } else { tap(&a, r * t + k + 2, 1, &f[fx]) };
        }
    }
    for r in 0..n {
        let o = dst.at(x, y + r);
        for k in 0..n {
            dst.d[o + k] = if fy == 0 { hb[(r + 2) * n + k] } else { tap(&hb, (r + 2) * n + k, n, &f[fy]) };
        }
    }
}

/// Predizione inter del macroblocco (c, r) da `rf`; in croma la media dei 4 vettori di ogni 8×8 luma.
fn inter_pred(rf: &Frame, pic: &mut Frame, m: &Mb, c: usize, r: usize, ver: usize) {
    let f = if ver == 0 { &SIXTAP } else { &BILINEAR };
    let full = |v: i32| if ver == 3 { v & !7 } else { v };
    let (x0, y0) = (c * 16, r * 16);
    if m.ymode == SPLIT {
        for k in 0..16 {
            mc(&rf[0], &mut pic[0], x0 + (k & 3) * 4, y0 + (k >> 2) * 4, 4, m.mvs[k], 2, f);
        }
        for j in 0..4 {
            let b = (j >> 1) * 8 + (j & 1) * 2;
            let uv = [0, 1].map(|q| {
                let s: i32 = [b, b + 1, b + 4, b + 5].iter().map(|&k| m.mvs[k][q]).sum();
                full((s + 2 - (s < 0) as i32) >> 2)
            });
            for p in 1..3 {
                mc(&rf[p], &mut pic[p], x0 / 2 + (j & 1) * 4, y0 / 2 + (j >> 1) * 4, 4, uv, 3, f);
            }
        }
    } else {
        mc(&rf[0], &mut pic[0], x0, y0, 16, m.mvs[0], 2, f);
        for p in 1..3 {
            mc(&rf[p], &mut pic[p], x0 / 2, y0 / 2, 8, m.mvs[0].map(full), 3, f);
        }
    }
}

/// Probabilità che persistono tra i fotogrammi (salvate e ripristinate se `refresh_entropy_probs` = 0).
#[derive(Clone)]
struct Probs {
    coef: [[[[u8; 11]; 3]; 8]; 4],
    ym: [u8; 4],
    uv: [u8; 3],
    mv: [[u8; 19]; 2],
}

/// Decodificatore di un flusso VP8: un fotogramma per chiamata, in ordine.
pub struct Decoder {
    max: usize,
    w: usize,
    h: usize,
    /// last, golden, altref
    refs: Option<[Rc<Frame>; 3]>,
    cur: Option<Rc<Frame>>,
    pr: Probs,
    seg_on: bool,
    seg_abs: bool,
    seg_q: [i32; 4],
    seg_lf: [i32; 4],
    segmap: Vec<u8>,
    lf_ref: [i32; 4],
    lf_mode: [i32; 4],
    bias: [bool; 4],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Fotogrammi fino a 1920×1080 pixel.
    pub fn new() -> Self {
        Self::with_max(1920 * 1080)
    }

    pub(crate) fn with_max(max: usize) -> Self {
        let pr = Probs { coef: DEFAULT_COEFF_PROBS, ym: [112, 86, 140, 37], uv: [162, 101, 204], mv: MV_PROBS };
        Decoder { max, w: 0, h: 0, refs: None, cur: None, pr, seg_on: false, seg_abs: false, seg_q: [0; 4], seg_lf: [0; 4], segmap: Vec::new(), lf_ref: [0; 4], lf_mode: [0; 4], bias: [false; 4] }
    }

    /// Decodifica un fotogramma VP8 (i dati di un blocco WebM). `None` per i fotogrammi nascosti (es. altref).
    pub fn decode(&mut self, frame: &[u8]) -> R<Option<Image>> {
        Ok(if self.frame(frame)? { self.rgba(None, false) } else { None })
    }

    pub(crate) fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// Ultimo fotogramma decodificato (anche nascosto) in YUV 4:2:0 planare, ritagliato alla dimensione visibile.
    pub fn yuv420(&self) -> Option<Vec<u8>> {
        let f = self.cur.as_ref()?;
        let mut o = Vec::new();
        for (k, p) in f.iter().enumerate() {
            let (w, h) = if k == 0 { (self.w, self.h) } else { (self.w.div_ceil(2), self.h.div_ceil(2)) };
            (0..h).for_each(|y| o.extend_from_slice(&p.d[p.at(0, y)..p.at(w, y)]));
        }
        Some(o)
    }

    /// RGBA (BT.601 ristretto). Croma "fancy" come libwebp con l'alfa del WebP (`al`), altrimenti
    /// replicato come swscale (più veloce, è quello dei lettori video).
    pub(crate) fn rgba(&self, al: Option<&[u8]>, fancy: bool) -> Option<Image> {
        let (pic, w, h) = (self.cur.as_ref()?, self.w, self.h);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let up = |p: &Plane, x: usize, y: usize| {
            let (n, m) = (x / 2, y / 2);
            let fx = if x & 1 == 1 { (n + 1).min(cw - 1) } else { n.saturating_sub(1) };
            let fy = if y & 1 == 1 { (m + 1).min(ch - 1) } else { m.saturating_sub(1) };
            let g = |a: usize, b: usize| p.d[p.at(a, b)] as i32;
            (((g(n, m) + 3 * g(fx, m) + 3 * g(n, fy) + g(fx, fy) + 8) >> 3) + g(n, m)) >> 1
        };
        let clip = |v: i32| (if v & !16383 == 0 { v >> 6 } else if v < 0 { 0 } else { 255 }) as u32;
        let mut pixels = Vec::with_capacity(w * h);
        for y in 0..h {
            let (o, oc) = (pic[0].at(0, y), pic[1].at(0, y / 2));
            for x in 0..w {
                let (u, v) = if fancy { (up(&pic[1], x, y), up(&pic[2], x, y)) } else { (pic[1].d[oc + x / 2] as i32, pic[2].d[oc + x / 2] as i32) };
                let yy = (19077 * pic[0].d[o + x] as i32) >> 8;
                let r = clip(yy + ((26149 * v) >> 8) - 14234);
                let g = clip(yy - ((6419 * u) >> 8) - ((13320 * v) >> 8) + 8708);
                let bl = clip(yy + ((33050 * u) >> 8) - 17685);
                pixels.push((al.map_or(255, |a| a[y * w + x]) as u32) << 24 | r << 16 | g << 8 | bl);
            }
        }
        Some(Image { width: w as u32, height: h as u32, pixels })
    }

    /// Decodifica nei riferimenti; ritorna `show_frame`.
    pub(crate) fn frame(&mut self, d: &[u8]) -> R<bool> {
        let tag = le(d, 0, 3)?;
        let (key, ver, show, p0) = (tag & 1 == 0, (tag >> 1) & 7, tag >> 4 & 1 == 1, tag >> 5);
        if ver > 3 {
            return Err(Unsupported);
        }
        let mut hd = 3;
        if key {
            if d.get(3..6) != Some(&[0x9d, 0x01, 0x2a][..]) {
                return Err(Corrupt);
            }
            let (w, h) = (le(d, 6, 2)? & 0x3fff, le(d, 8, 2)? & 0x3fff);
            if w == 0 || h == 0 || w * h > self.max {
                return Err(TooLarge);
            }
            // il keyframe azzera tutto lo stato
            *self = Decoder { w, h, segmap: vec![0; w.div_ceil(16) * h.div_ceil(16)], ..Decoder::with_max(self.max) };
            hd = 10;
        }
        let refs = self.refs.clone();
        if !key && refs.is_none() {
            return Err(Corrupt);
        }
        let (w, h) = (self.w, self.h);
        let mut b = Bool::new(d.get(hd..hd + p0).ok_or(Truncated)?);
        if key {
            b.lit(2); // spazio colore e clamping: si satura sempre
        }
        self.seg_on = b.bit();
        let (mut seg_map, mut tree) = (false, [255u8; 3]);
        if self.seg_on {
            seg_map = b.bit();
            if b.bit() {
                self.seg_abs = b.bit();
                self.seg_q = [0; 4].map(|_| b.opt(7));
                self.seg_lf = [0; 4].map(|_| b.opt(6));
            }
            if seg_map {
                tree = [0; 3].map(|_| if b.bit() { b.lit(8) as u8 } else { 255 });
            }
        }
        let (simple_f, level, sharp) = (b.bit(), b.lit(6) as i32, b.lit(3) as i32);
        let delta = b.bit();
        if delta && b.bit() {
            for k in 0..8 {
                if b.bit() {
                    let v = b.lit(6) as i32;
                    *if k < 4 { &mut self.lf_ref[k] } else { &mut self.lf_mode[k - 4] } = if b.bit() { -v } else { v };
                }
            }
        }
        let nparts = 1usize << b.lit(2);
        let q = b.lit(7) as i32;
        let dd = [0; 5].map(|_| b.opt(4));
        let dq: [[[i32; 2]; 3]; 4] = core::array::from_fn(|k| {
            let q = match (self.seg_on, self.seg_abs) {
                (false, _) => q,
                (true, true) => self.seg_q[k],
                (true, false) => q + self.seg_q[k],
            };
            let i = |x: i32| (q + x).clamp(0, 127) as usize;
            [
                [DC_QUANT[i(dd[0])] as i32, AC_QUANT[i(0)] as i32],
                [DC_QUANT[i(dd[1])] as i32 * 2, (AC_QUANT[i(dd[2])] as i32 * 155 / 100).max(8)],
                [(DC_QUANT[i(dd[3])] as i32).min(132), AC_QUANT[i(dd[4])] as i32],
            ]
        });
        // aggiornamento dei riferimenti: golden/altref nuovi o copiati (1 = last, 2 = l'altro)
        let (mut rg, mut ra, mut cg, mut ca, mut rl) = (true, true, 0, 0, true);
        if !key {
            (rg, ra) = (b.bit(), b.bit());
            cg = if rg { 0 } else { b.lit(2) };
            ca = if ra { 0 } else { b.lit(2) };
            self.bias[2] = b.bit();
            self.bias[3] = b.bit();
        }
        let saved = if b.bit() { None } else { Some(self.pr.clone()) };


        if !key {
            rl = b.bit();
        }
        for (p, &u) in self.pr.coef.iter_mut().flatten().flatten().flatten().zip(COEFF_UPDATE_PROBS.iter().flatten().flatten().flatten()) {
            if b.read(u) {
                *p = b.lit(8) as u8;
            }
        }
        let skip_prob = if b.bit() { Some(b.lit(8) as u8) } else { None };
        let (mut pi, mut pl, mut pg) = (0, 0, 0);
        if !key {
            (pi, pl, pg) = (b.lit(8) as u8, b.lit(8) as u8, b.lit(8) as u8);
            if b.bit() {
                self.pr.ym = [0; 4].map(|_| b.lit(8) as u8);
            }
            if b.bit() {
                self.pr.uv = [0; 3].map(|_| b.lit(8) as u8);
            }
            for (p, &u) in self.pr.mv.iter_mut().flatten().zip(MV_UPDATE_PROBS.iter().flatten()) {
                if b.read(u) {
                    let x = b.lit(7) as u8;
                    *p = if x > 0 { x << 1 } else { 1 };
                }
            }
        }

        // partizioni dei coefficienti
        let rest = d.get(hd + p0..).ok_or(Truncated)?;
        let mut pos = (3 * (nparts - 1)).min(rest.len());
        let mut parts = Vec::with_capacity(nparts);
        for k in 0..nparts {
            let len = if k + 1 < nparts { le(rest, 3 * k, 3).unwrap_or(0) } else { rest.len() - pos };
            let end = (pos + len).min(rest.len());
            parts.push(Bool::new(&rest[pos..end]));
            pos = end;
        }

        let (mbw, mbh) = (w.div_ceil(16), h.div_ceil(16));
        let st = mbw + 1;
        let mut mbs = vec![Mb::default(); st * (mbh + 1)];
        let mut pic = [Plane::new(mbw * 16, mbh * 16), Plane::new(mbw * 8, mbh * 8), Plane::new(mbw * 8, mbh * 8)];
        let mut above = vec![[0u8; 9]; mbw];
        for r in 0..mbh {
            let mut left = [0u8; 9];
            let np = parts.len();
            // sopra a destra dell'ultimo macroblocco: ripete l'ultimo pixel della riga sopra
            if r > 0 {
                let y = &mut pic[0];
                let i = y.at(mbw * 16 - 1, r * 16) - y.s;
                let v = y.d[i];
                y.d[i + 1..i + 5].fill(v);
            }
            for c in 0..mbw {
                let i = (r + 1) * st + c + 1;
                let mut m = Mb::default();
                if seg_map {
                    self.segmap[r * mbw + c] = if b.read(tree[0]) { 2 + b.read(tree[2]) as u8 } else { b.read(tree[1]) as u8 };
                }
                m.seg = if self.seg_on { self.segmap[r * mbw + c] } else { 0 };
                m.skip = skip_prob.is_some_and(|p| b.read(p));
                if key {
                    m.ymode = b.tree(&KF_YMODE_TREE, &[145, 156, 163, 128]);
                    if m.ymode == BPRED {
                        for k in 0..16 {
                            let a = if k < 4 { mbs[i - st].bmodes[k + 12] } else { m.bmodes[k - 4] };
                            let l = if k & 3 == 0 { mbs[i - 1].bmodes[k + 3] } else { m.bmodes[k - 1] };
                            m.bmodes[k] = b.tree(&BMODE_TREE, &KF_BMODE_PROBS[a as usize][l as usize]);
                        }
                    } else {
                        m.bmodes = [[0, 2, 3, 1][m.ymode as usize]; 16]; // modo 4×4 implicito, contesto dei vicini
                    }
                    m.uvmode = b.tree(&UV_TREE, &[142, 114, 183]);
                } else if !b.read(pi) {
                    m.ymode = b.tree(&YMODE_TREE, &self.pr.ym);
                    if m.ymode == BPRED {
                        m.bmodes = [0; 16].map(|_| b.tree(&BMODE_TREE, &BMODE_PROBS));
                    }
                    m.uvmode = b.tree(&UV_TREE, &self.pr.uv);
                } else {
                    m.rf = if b.read(pl) { 2 + b.read(pg) as u8 } else { 1 };
                    let (lo, hi) = ([-(r as i32 + 1) * 64, -(c as i32 + 1) * 64], [(mbh - r) as i32 * 64, (mbw - c) as i32 * 64]);
                    inter_modes(&mut b, &mbs, i, st, &mut m, &self.bias, lo, hi, &self.pr.mv);
                }
                let y2 = m.ymode != BPRED && m.ymode != SPLIT;

                // token (25 blocchi: 16 luma, 8 croma, Y2), già dequantizzati
                let (bt, a, l) = (&mut parts[r % np], &mut above[c], &mut left);
                let mut co = [0i16; 400];
                let dq = &dq[m.seg as usize];
                if m.skip {
                    a[..8].fill(0);
                    l[..8].fill(0);
                    if y2 {
                        a[8] = 0;
                        l[8] = 0;
                    }
                } else {
                    let (mut first, mut ty) = (0, 3);
                    if y2 {
                        let n = coeffs(bt, &self.pr.coef[1], (a[8] + l[8]) as usize, 0, dq[1], &mut co[384..400]);
                        a[8] = (n > 0) as u8;
                        l[8] = a[8];
                        m.coded |= n > 0;
                        (first, ty) = (1, 0);
                    }
                    for k in 0..16 {
                        let (x, y) = (k & 3, k >> 2);
                        let n = coeffs(bt, &self.pr.coef[ty], (a[x] + l[y]) as usize, first, dq[0], &mut co[k * 16..k * 16 + 16]);
                        a[x] = (n > first) as u8;
                        l[y] = a[x];
                        m.coded |= n > first;
                    }
                    for k in 0..8 {
                        let (x, y) = (4 + (k & 1) + (k >> 2) * 2, 4 + ((k >> 1) & 1) + (k >> 2) * 2);
                        let n = coeffs(bt, &self.pr.coef[2], (a[x] + l[y]) as usize, 0, dq[2], &mut co[256 + k * 16..272 + k * 16]);
                        a[x] = (n > 0) as u8;
                        l[y] = a[x];
                        m.coded |= n > 0;
                    }
                }
                mbs[i] = m;

                // ricostruzione
                let (x0, y0) = (c * 16, r * 16);
                if m.coded && y2 {
                    let mut dc = [0i16; 16];
                    iwht(&co[384..400], &mut dc);
                    for k in 0..16 {
                        co[k * 16] = dc[k];
                    }
                }
                if let (Some(rs), true) = (&refs, m.rf > 0) {
                    inter_pred(&rs[m.rf as usize - 1], &mut pic, &m, c, r, ver);
                }
                let [py, pu, pv] = &mut pic;
                if m.ymode == BPRED {
                    // i 4 pixel sopra a destra valgono anche per i blocchi 7, 11 e 15
                    let i = py.at(x0 + 16, y0) - py.s;
                    let ar = [py.d[i], py.d[i + 1], py.d[i + 2], py.d[i + 3]];
                    for k in [3, 7, 11] {
                        let j = py.at(x0 + 16, y0 + k);
                        py.d[j..j + 4].copy_from_slice(&ar);
                    }
                    for k in 0..16 {
                        let o = py.at(x0 + (k & 3) * 4, y0 + (k >> 2) * 4);
                        pred4(&mut py.d, o, py.s, m.bmodes[k]);
                        if m.coded {
                            idct_add(&co[k * 16..k * 16 + 16], &mut py.d, o, py.s);
                        }
                    }
                } else if m.rf == 0 {
                    pred_block(py, x0, y0, 16, m.ymode, r > 0, c > 0);
                }
                if m.rf == 0 {
                    pred_block(pu, x0 / 2, y0 / 2, 8, m.uvmode, r > 0, c > 0);
                    pred_block(pv, x0 / 2, y0 / 2, 8, m.uvmode, r > 0, c > 0);
                }
                if m.coded {
                    if m.ymode != BPRED {
                        for k in 0..16 {
                            let o = py.at(x0 + (k & 3) * 4, y0 + (k >> 2) * 4);
                            idct_add(&co[k * 16..k * 16 + 16], &mut py.d, o, py.s);
                        }
                    }
                    for k in 0..8 {
                        let p = if k < 4 { &mut *pu } else { &mut *pv };
                        let o = p.at(x0 / 2 + (k & 1) * 4, y0 / 2 + ((k >> 1) & 1) * 4);
                        idct_add(&co[256 + k * 16..272 + k * 16], &mut p.d, o, p.s);
                    }
                }
            }
        }

        // filtro di anello a fotogramma ricostruito (le predizioni intra leggono pixel non filtrati)
        for r in 0..mbh * (level != 0) as usize {
            for c in 0..mbw {
                let m = &mbs[(r + 1) * st + c + 1];
                let mut lvl = level;
                if self.seg_on {
                    let s = self.seg_lf[m.seg as usize];
                    lvl = if self.seg_abs { s } else { lvl + s }.clamp(0, 63);
                }
                if delta {
                    lvl += self.lf_ref[m.rf as usize];
                    lvl += match m.ymode {
                        BPRED => self.lf_mode[0],
                        ZERO => self.lf_mode[1],
                        SPLIT => self.lf_mode[3],
                        _ if m.rf > 0 => self.lf_mode[2],
                        _ => 0,
                    };
                    lvl = lvl.clamp(0, 63);
                }
                if lvl == 0 {
                    continue;
                }
                let mut il = lvl >> ((sharp > 0) as i32 + (sharp > 4) as i32);
                if sharp > 0 {
                    il = il.min(9 - sharp);
                }
                let il = il.max(1);
                let hev = (lvl >= 15) as i32 + (lvl >= 40) as i32 + (!key && lvl >= 20) as i32;
                let (mbl, sbl) = ((lvl + 2) * 2 + il, lvl * 2 + il);
                let inner = m.coded || m.ymode == BPRED || m.ymode == SPLIT;
                let (lim, sub) = (Lim { e: mbl, i: il, h: hev }, Lim { e: sbl, i: il, h: hev });
                for (k, p) in pic.iter_mut().take(if simple_f { 1 } else { 3 }).enumerate() {
                    let n = if k == 0 { 16 } else { 8 };
                    let (s, o) = (p.s, p.at(c * n, r * n));
                    let d = &mut p.d;
                    for (vert, ok) in [(false, c > 0), (true, r > 0)] {
                        let (step, pitch) = if vert { (s, 1) } else { (1, s) };
                        if ok {
                            if simple_f { simple(d, o, step, pitch, n, mbl) } else { edge(d, o, step, pitch, n, lim, true) }
                        }
                        if inner {
                            for j in (4..n).step_by(4) {
                                if simple_f { simple(d, o + j * step, step, pitch, n, sbl) } else { edge(d, o + j * step, step, pitch, n, sub, false) }
                            }
                        }
                    }
                }
            }
        }

        let cur = Rc::new(pic);
        self.refs = Some(match refs {
            Some([l, g, a]) if !key => {
                let pick = |r: bool, cp: u32, own: &Rc<Frame>, other: &Rc<Frame>| match (r, cp) {
                    (true, _) => cur.clone(),
                    (_, 1) => l.clone(),
                    (_, 2) => other.clone(),
                    _ => own.clone(),
                };
                [if rl { cur.clone() } else { l.clone() }, pick(rg, cg, &g, &a), pick(ra, ca, &a, &g)]
            }
            _ => [cur.clone(), cur.clone(), cur.clone()],
        });
        self.cur = Some(cur);
        if let Some(p) = saved {
            self.pr = p;
        }
        Ok(show)
    }
}
