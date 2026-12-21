//! Decodificatore WebP: contenitore RIFF, VP8L (lossless, tutte le trasformazioni), VP8 (lossy, solo
//! keyframe, filtro di anello normale e semplice, upsampling "fancy" come libwebp) e canale ALPH.
//! Le animazioni sono rifiutate (`Unsupported`).

use super::vp8tab::*;
use super::{Image, MAX_PIXELS};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebpError {
    Signature,
    Truncated,
    Corrupt,
    Unsupported,
    TooLarge,
}
use WebpError::*;
type R<T> = Result<T, WebpError>;

fn le(d: &[u8], i: usize, n: usize) -> R<usize> {
    d.get(i..i + n).map(|s| s.iter().rev().fold(0, |v, &b| v << 8 | b as usize)).ok_or(Truncated)
}

fn size(w: usize, h: usize) -> R<()> {
    if w == 0 || h == 0 || (w * h) as u64 > MAX_PIXELS { Err(TooLarge) } else { Ok(()) }
}

pub fn decode(d: &[u8]) -> R<Image> {
    if d.get(..4) != Some(b"RIFF") || d.get(8..12) != Some(b"WEBP") {
        return Err(Signature);
    }
    let d = &d[..d.len().min(8 + le(d, 4, 4)?)];
    let (mut p, mut alph, mut anim) = (12, None, false);
    while p + 8 <= d.len() {
        let n = le(d, p + 4, 4)?;
        let c = d.get(p + 8..p + 8 + n).ok_or(Truncated)?;
        match &d[p..p + 4] {
            b"VP8X" => anim = c.first().ok_or(Corrupt)? & 2 != 0,
            b"ALPH" => alph = Some(c),
            b"VP8L" => return vp8l(c),
            b"VP8 " => return lossy(c, alph),
            _ => {}
        }
        p += 8 + n + (n & 1);
    }
    Err(if anim { Unsupported } else { Corrupt })
}

/// Alfa: grezza o VP8L (canale verde), poi filtro inverso (orizzontale, verticale, gradiente).
fn alpha(a: &[u8], w: usize, h: usize) -> R<Vec<u8>> {
    let (f, body) = (*a.first().ok_or(Corrupt)?, &a[1..]);
    let mut v: Vec<u8> = match f & 3 {
        0 => body.get(..w * h).ok_or(Truncated)?.to_vec(),
        1 => argb(&mut Bits { d: body, p: 0 }, w, h)?.iter().map(|p| (p >> 8) as u8).collect(),
        _ => return Err(Unsupported),
    };
    let m = f >> 2 & 3;
    for y in 0..h * (m > 0) as usize {
        for x in 0..w {
            let i = y * w + x;
            let p = match (x, y) {
                (0, 0) => 0,
                (_, 0) => v[i - 1],
                (0, _) => v[i - w],
                _ => match m {
                    1 => v[i - 1],
                    2 => v[i - w],
                    _ => (v[i - 1] as i32 + v[i - w] as i32 - v[i - w - 1] as i32).clamp(0, 255) as u8,
                },
            };
            v[i] = v[i].wrapping_add(p);
        }
    }
    Ok(v)
}

// ---------------------------------------------------------------- VP8L

struct Bits<'a> {
    d: &'a [u8],
    p: usize,
}

impl Bits<'_> {
    /// Legge `n` bit (LSB prima); oltre la fine entrano zeri, `over` lo segnala.
    fn get(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for i in 0..n as usize {
            let q = self.p + i;
            v |= ((self.d.get(q >> 3).map_or(0, |b| b >> (q & 7)) & 1) as u32) << i;
        }
        self.p += n as usize;
        v
    }
    fn over(&self) -> bool {
        self.p > self.d.len() * 8
    }
}

/// Codice di Huffman canonico alla maniera di `puff.c`; un solo simbolo si legge con zero bit.
struct Huff {
    cnt: [u16; 16],
    sym: Vec<u16>,
    one: bool,
}

impl Huff {
    fn new(lens: &[u8]) -> R<Huff> {
        let mut cnt = [0u16; 16];
        lens.iter().for_each(|&l| cnt[l as usize] += 1);
        cnt[0] = 0;
        let (mut left, n) = (1i32, cnt.iter().sum::<u16>());
        for &c in &cnt[1..] {
            left = left * 2 - c as i32;
            if left < 0 {
                return Err(Corrupt);
            }
        }
        if n == 0 || (n > 1 && left > 0) {
            return Err(Corrupt);
        }
        let sym = (1..16u8).flat_map(|l| lens.iter().enumerate().filter(move |x| *x.1 == l).map(|x| x.0 as u16)).collect();
        Ok(Huff { cnt, sym, one: n == 1 })
    }
    fn read(&self, b: &mut Bits) -> usize {
        if self.one {
            return self.sym[0] as usize;
        }
        let (mut code, mut first, mut idx) = (0i32, 0i32, 0i32);
        for l in 1..16 {
            code |= b.get(1) as i32;
            let c = self.cnt[l] as i32;
            if code - c < first {
                return self.sym[(idx + code - first) as usize] as usize;
            }
            idx += c;
            first = (first + c) << 1;
            code <<= 1;
        }
        0
    }
}

const CL_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn prefix_code(b: &mut Bits, n: usize) -> R<Huff> {
    let mut lens = vec![0u8; n];
    if b.get(1) == 1 {
        let two = b.get(1) == 1;
        let nb = if b.get(1) == 1 { 8 } else { 1 };
        *lens.get_mut(b.get(nb) as usize).ok_or(Corrupt)? = 1;
        if two {
            *lens.get_mut(b.get(8) as usize).ok_or(Corrupt)? = 1;
        }
        return Huff::new(&lens);
    }
    let mut cl = [0u8; 19];
    for &i in &CL_ORDER[..4 + b.get(4) as usize] {
        cl[i] = b.get(3) as u8;
    }
    let cc = Huff::new(&cl)?;
    let mut max = if b.get(1) == 1 {
        let nb = 2 + 2 * b.get(3);
        2 + b.get(nb) as usize
    } else {
        n
    };
    let (mut s, mut prev) = (0, 8u8);
    while s < n && max > 0 {
        max -= 1;
        let c = cc.read(b);
        if c < 16 {
            lens[s] = c as u8;
            s += 1;
            if c != 0 {
                prev = c as u8;
            }
            continue;
        }
        let (v, r) = match c {
            16 => (prev, 3 + b.get(2)),
            17 => (0, 3 + b.get(3)),
            _ => (0, 11 + b.get(7)),
        };
        let e = s + r as usize;
        lens.get_mut(s..e).ok_or(Corrupt)?.fill(v);
        s = e;
        if b.over() {
            return Err(Truncated);
        }
    }
    Huff::new(&lens)
}

/// Distanze 2D (dx, dy) dei primi 120 codici di distanza.
const DIST: [(i8, i8); 120] = [
    (0, 1), (1, 0), (1, 1), (-1, 1), (0, 2), (2, 0), (1, 2), (-1, 2), (2, 1), (-2, 1), (2, 2), (-2, 2), (0, 3), (3, 0),
    (1, 3), (-1, 3), (3, 1), (-3, 1), (2, 3), (-2, 3), (3, 2), (-3, 2), (0, 4), (4, 0), (1, 4), (-1, 4), (4, 1), (-4, 1),
    (3, 3), (-3, 3), (2, 4), (-2, 4), (4, 2), (-4, 2), (0, 5), (3, 4), (-3, 4), (4, 3), (-4, 3), (5, 0), (1, 5), (-1, 5),
    (5, 1), (-5, 1), (2, 5), (-2, 5), (5, 2), (-5, 2), (4, 4), (-4, 4), (3, 5), (-3, 5), (5, 3), (-5, 3), (0, 6), (6, 0),
    (1, 6), (-1, 6), (6, 1), (-6, 1), (2, 6), (-2, 6), (6, 2), (-6, 2), (4, 5), (-4, 5), (5, 4), (-5, 4), (3, 6), (-3, 6),
    (6, 3), (-6, 3), (0, 7), (7, 0), (1, 7), (-1, 7), (5, 5), (-5, 5), (7, 1), (-7, 1), (4, 6), (-4, 6), (6, 4), (-6, 4),
    (2, 7), (-2, 7), (7, 2), (-7, 2), (3, 7), (-3, 7), (7, 3), (-7, 3), (5, 6), (-5, 6), (6, 5), (-6, 5), (8, 0), (4, 7),
    (-4, 7), (7, 4), (-7, 4), (8, 1), (8, 2), (6, 6), (-6, 6), (8, 3), (5, 7), (-5, 7), (7, 5), (-7, 5), (8, 4), (6, 7),
    (-6, 7), (7, 6), (-7, 6), (8, 5), (7, 7), (-7, 7), (8, 6), (8, 7),
];

fn lz(b: &mut Bits, c: usize) -> usize {
    if c < 4 {
        return c + 1;
    }
    let e = (c as u32 - 2) >> 1;
    (((2 + (c & 1)) << e) + b.get(e) as usize) + 1
}

fn div(n: usize, bits: u32) -> usize {
    (n + (1 << bits) - 1) >> bits
}

/// Immagine a codifica entropica w×h; `main` abilita i codici prefisso multipli.
fn entropy(b: &mut Bits, w: usize, h: usize, main: bool) -> R<Vec<u32>> {
    let on = b.get(1) == 1;
    let cb = if on { b.get(4) } else { 0 };
    if on && !(1..=11).contains(&cb) {
        return Err(Corrupt);
    }
    let (mut mb, mut meta) = (0, Vec::new());
    if main && b.get(1) == 1 {
        mb = b.get(3) + 2;
        meta = entropy(b, div(w, mb), div(h, mb), false)?;
    }
    let grp = |m: u32| ((m >> 8) & 0xFFFF) as usize;
    let ng = meta.iter().map(|&m| grp(m)).max().unwrap_or(0) + 1;
    let cn = if cb > 0 { 1 << cb } else { 0 };
    // fino a 65536 gruppi dichiarati: si tengono solo quelli usati
    let mut used = vec![meta.is_empty(); ng];
    meta.iter().for_each(|&m| used[grp(m)] = true);
    let (mut codes, mut slot) = (Vec::new(), vec![0; ng]);
    for (k, &u) in used.iter().enumerate() {
        let g = [256 + 24 + cn, 256, 256, 256, 40].map(|n| prefix_code(b, n));
        if b.over() {
            return Err(Truncated);
        }
        if u {
            slot[k] = codes.len();
            codes.push(g.into_iter().collect::<R<Vec<_>>>()?);
        }
    }
    let mut cache = vec![0u32; cn.max(1)];
    let (mw, n) = (div(w, mb), w * h);
    let mut px: Vec<u32> = Vec::with_capacity(n);
    let mut done = 0;
    while px.len() < n {
        if b.over() {
            return Err(Truncated);
        }
        let i = px.len();
        let g = &codes[if meta.is_empty() { 0 } else { slot[grp(meta[((i / w) >> mb) * mw + ((i % w) >> mb)])] }];
        let s = g[0].read(b);
        if s < 256 {
            let (r, bl, a) = (g[1].read(b) as u32, g[2].read(b) as u32, g[3].read(b) as u32);
            px.push(a << 24 | r << 16 | (s as u32) << 8 | bl);
        } else if s < 280 {
            let len = lz(b, s - 256);
            let ds = g[4].read(b);
            let dc = lz(b, ds);
            let dist = if dc > 120 {
                dc - 120
            } else {
                let (dx, dy) = DIST[dc - 1];
                (dy as isize * w as isize + dx as isize).max(1) as usize
            };
            if dist > i || i + len > n {
                return Err(Corrupt);
            }
            for k in 0..len {
                px.push(px[i - dist + k]);
            }
        } else {
            px.push(*cache.get(s - 280).filter(|_| cn > 0).ok_or(Corrupt)?);
        }
        if cn > 0 {
            for &p in &px[done..] {
                cache[(0x1E35_A7BDu32.wrapping_mul(p) >> (32 - cb)) as usize] = p;
            }
            done = px.len();
        }
    }
    Ok(px)
}

/// Somma per canale modulo 256.
fn add(a: u32, b: u32) -> u32 {
    ((a & 0xFF00_FF00).wrapping_add(b & 0xFF00_FF00) & 0xFF00_FF00) | ((a & 0x00FF_00FF).wrapping_add(b & 0x00FF_00FF) & 0x00FF_00FF)
}

fn avg(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xFEFE_FEFE) >> 1) + (a & b)
}

fn chan(f: impl Fn(i32, i32, i32) -> i32, a: u32, b: u32, c: u32) -> u32 {
    [0, 8, 16, 24].iter().fold(0, |o, &s| o | (f((a >> s & 255) as i32, (b >> s & 255) as i32, (c >> s & 255) as i32).clamp(0, 255) as u32) << s)
}

fn predict(px: &mut [u32], w: usize, h: usize, bits: u32, modes: &[u32]) {
    let bw = div(w, bits);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let p = if y == 0 {
                if x == 0 { 0xFF00_0000 } else { px[i - 1] }
            } else if x == 0 {
                px[i - w]
            } else {
                let (l, t, tl, tr) = (px[i - 1], px[i - w], px[i - w - 1], px[i - w + 1]);
                match (modes[(y >> bits) * bw + (x >> bits)] >> 8) & 15 {
                    1 => l,
                    2 => t,
                    3 => tr,
                    4 => tl,
                    5 => avg(avg(l, tr), t),
                    6 => avg(l, tl),
                    7 => avg(l, t),
                    8 => avg(tl, t),
                    9 => avg(t, tr),
                    10 => avg(avg(l, tl), avg(t, tr)),
                    11 => {
                        let d = |a: u32, b: u32| [0, 8, 16, 24].iter().map(|&s| ((a >> s & 255) as i32 - (b >> s & 255) as i32).abs()).sum::<i32>();
                        if d(t, tl) < d(l, tl) { l } else { t }
                    }
                    12 => chan(|a, b, c| a + b - c, l, t, tl),
                    13 => chan(|a, _, c| a + (a - c) / 2, avg(l, t), 0, tl),
                    _ => 0xFF00_0000,
                }
            };
            px[i] = add(px[i], p);
        }
    }
}

enum Tr {
    Predict(u32, Vec<u32>),
    Color(u32, Vec<u32>),
    SubGreen,
    /// palette, bit di impacchettamento, larghezza originale
    Index(Vec<u32>, u32, usize),
}

/// Flusso VP8L senza intestazione: trasformazioni, immagine principale, trasformazioni inverse.
fn argb(b: &mut Bits, w: usize, h: usize) -> R<Vec<u32>> {
    let (mut xs, mut trs, mut seen) = (w, Vec::new(), 0u8);
    while b.get(1) == 1 {
        let t = b.get(2);
        if seen & 1 << t != 0 {
            return Err(Corrupt);
        }
        seen |= 1 << t;
        trs.push(match t {
            0 | 1 => {
                let bits = b.get(3) + 2;
                let data = entropy(b, div(xs, bits), div(h, bits), false)?;
                if t == 0 { Tr::Predict(bits, data) } else { Tr::Color(bits, data) }
            }
            2 => Tr::SubGreen,
            _ => {
                let n = b.get(8) as usize + 1;
                let mut pal = entropy(b, n, 1, false)?;
                for i in 1..n {
                    pal[i] = add(pal[i], pal[i - 1]);
                }
                let xb = match n { 0..=2 => 3, 3..=4 => 2, 5..=16 => 1, _ => 0 };
                let w0 = xs;
                xs = div(xs, xb);
                Tr::Index(pal, xb, w0)
            }
        });
    }
    let mut px = entropy(b, xs, h, true)?;
    for t in trs.iter().rev() {
        match t {
            Tr::Predict(bits, data) => predict(&mut px, xs, h, *bits, data),
            Tr::Color(bits, data) => {
                let bw = div(xs, *bits);
                for y in 0..h {
                    for x in 0..xs {
                        let e = data[(y >> bits) * bw + (x >> bits)];
                        let p = &mut px[y * xs + x];
                        let dl = |t: u32, c: i32| ((t as u8 as i8 as i32) * c) >> 5;
                        let g = (*p >> 8) as u8 as i8 as i32;
                        let r = ((*p >> 16) as i32 + dl(e, g)) & 255;
                        let bl = (*p as i32 + dl(e >> 8, g) + dl(e >> 16, r as u8 as i8 as i32)) & 255;
                        *p = *p & 0xFF00_FF00 | (r as u32) << 16 | bl as u32;
                    }
                }
            }
            Tr::SubGreen => px.iter_mut().for_each(|p| {
                let g = (*p >> 8) & 255;
                *p = *p & 0xFF00_FF00 | (((*p >> 16) + g) & 255) << 16 | ((*p & 255) + g) & 255;
            }),
            Tr::Index(pal, xb, w0) => {
                let (bpp, ppb) = (8 >> xb, 1usize << xb);
                let mut o = Vec::with_capacity(w0 * h);
                for y in 0..h {
                    for x in 0..*w0 {
                        let i = (px[y * xs + x / ppb] >> 8 >> ((x % ppb) as u32 * bpp)) & ((1 << bpp) - 1);
                        o.push(pal.get(i as usize).copied().unwrap_or(0));
                    }
                }
                px = o;
                xs = *w0;
            }
        }
    }
    Ok(px)
}

fn vp8l(d: &[u8]) -> R<Image> {
    if d.first() != Some(&0x2F) {
        return Err(Corrupt);
    }
    let mut b = Bits { d: &d[1..], p: 0 };
    let (w, h) = (b.get(14) as usize + 1, b.get(14) as usize + 1);
    b.get(1); // alfa usata: solo un suggerimento
    if b.get(3) != 0 {
        return Err(Unsupported);
    }
    size(w, h)?;
    Ok(Image { width: w as u32, height: h as u32, pixels: argb(&mut b, w, h)? })
}

// ---------------------------------------------------------------- VP8 lossy

struct Bool<'a> {
    d: &'a [u8],
    val: u64,
    cnt: i32,
    rng: u32,
}

impl<'a> Bool<'a> {
    fn new(d: &'a [u8]) -> Self {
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

    fn read(&mut self, p: u8) -> bool {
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

    fn bit(&mut self) -> bool {
        self.read(128)
    }

    fn lit(&mut self, n: u32) -> u32 {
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
    fn tree(&mut self, t: &[i8], p: &[u8]) -> u8 {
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
const KF_YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, -0, -1, -2, -3];
const UV_TREE: [i8; 6] = [-0, 2, -1, 4, -2, -3];
const BMODE_TREE: [i8; 18] = [-0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -5, -6, -4, 14, -7, 16, -8, -9];
const ZZ: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const CATS: [&[u8]; 4] = [&[173, 148, 140], &[176, 155, 140, 135], &[180, 157, 141, 134, 130], &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129]];

/// Piano con bordo di 8 pixel (127 sopra, 129 a sinistra per le predizioni intra).
struct Plane {
    s: usize,
    d: Vec<u8>,
}

const B: usize = 8;

impl Plane {
    fn new(w: usize, h: usize) -> Plane {
        let s = w + 2 * B;
        let mut p = Plane { s, d: vec![0; s * (h + 2 * B)] };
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
    skip: bool,
    /// Almeno un blocco con token (decide i bordi interni del filtro).
    coded: bool,
    bmodes: [u8; 16],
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

fn lossy(d: &[u8], alph: Option<&[u8]>) -> R<Image> {
    let tag = le(d, 0, 3)?;
    if tag & 1 != 0 || d.get(3..6) != Some(&[0x9d, 0x01, 0x2a][..]) {
        return Err(Unsupported); // solo keyframe
    }
    let (w, h) = (le(d, 6, 2)? & 0x3fff, le(d, 8, 2)? & 0x3fff);
    size(w, h)?;
    let p0 = tag >> 5;
    let mut b = Bool::new(d.get(10..10 + p0).ok_or(Truncated)?);
    b.lit(2); // spazio colore e clamping: si satura sempre
    let seg_on = b.bit();
    let (mut seg_map, mut seg_abs, mut seg_q, mut seg_lf, mut tree) = (false, false, [0; 4], [0; 4], [255u8; 3]);
    if seg_on {
        seg_map = b.bit();
        if b.bit() {
            seg_abs = b.bit();
            seg_q = [0; 4].map(|_| b.opt(7));
            seg_lf = [0; 4].map(|_| b.opt(6));
        }
        if seg_map {
            tree = [0; 3].map(|_| if b.bit() { b.lit(8) as u8 } else { 255 });
        }
    }
    let (simple_f, level, sharp) = (b.bit(), b.lit(6) as i32, b.lit(3) as i32);
    let (delta, mut rf0, mut m0) = (b.bit(), 0, 0);
    if delta && b.bit() {
        for k in 0..8 {
            if b.bit() {
                let v = b.lit(6) as i32;
                let v = if b.bit() { -v } else { v };
                if k == 0 { rf0 = v } else if k == 4 { m0 = v }
            }
        }
    }
    let nparts = 1usize << b.lit(2);
    let q = b.lit(7) as i32;
    let dd = [0; 5].map(|_| b.opt(4));
    let dq: [[[i32; 2]; 3]; 4] = core::array::from_fn(|k| {
        let q = match (seg_on, seg_abs) {
            (false, _) => q,
            (true, true) => seg_q[k],
            (true, false) => q + seg_q[k],
        };
        let i = |x: i32| (q + x).clamp(0, 127) as usize;
        [
            [DC_QUANT[i(dd[0])] as i32, AC_QUANT[i(0)] as i32],
            [DC_QUANT[i(dd[1])] as i32 * 2, (AC_QUANT[i(dd[2])] as i32 * 155 / 100).max(8)],
            [(DC_QUANT[i(dd[3])] as i32).min(132), AC_QUANT[i(dd[4])] as i32],
        ]
    });
    b.bit(); // refresh_entropy_probs: irrilevante con un solo fotogramma
    let mut coef = DEFAULT_COEFF_PROBS;
    for (p, &u) in coef.iter_mut().flatten().flatten().flatten().zip(COEFF_UPDATE_PROBS.iter().flatten().flatten().flatten()) {
        if b.read(u) {
            *p = b.lit(8) as u8;
        }
    }
    let skip_prob = if b.bit() { Some(b.lit(8) as u8) } else { None };

    // partizioni dei coefficienti
    let rest = d.get(10 + p0..).ok_or(Truncated)?;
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
                m.seg = if b.read(tree[0]) { 2 + b.read(tree[2]) as u8 } else { b.read(tree[1]) as u8 };
            }
            m.skip = skip_prob.is_some_and(|p| b.read(p));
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

            // token (25 blocchi: 16 luma, 8 croma, Y2), già dequantizzati
            let (bt, a, l) = (&mut parts[r % np], &mut above[c], &mut left);
            let mut co = [0i16; 400];
            let dq = &dq[if seg_on { m.seg as usize } else { 0 }];
            if m.skip {
                a[..8].fill(0);
                l[..8].fill(0);
                if m.ymode != BPRED {
                    a[8] = 0;
                    l[8] = 0;
                }
            } else {
                let (mut first, mut ty) = (0, 3);
                if m.ymode != BPRED {
                    let n = coeffs(bt, &coef[1], (a[8] + l[8]) as usize, 0, dq[1], &mut co[384..400]);
                    a[8] = (n > 0) as u8;
                    l[8] = a[8];
                    m.coded |= n > 0;
                    (first, ty) = (1, 0);
                }
                for k in 0..16 {
                    let (x, y) = (k & 3, k >> 2);
                    let n = coeffs(bt, &coef[ty], (a[x] + l[y]) as usize, first, dq[0], &mut co[k * 16..k * 16 + 16]);
                    a[x] = (n > first) as u8;
                    l[y] = a[x];
                    m.coded |= n > first;
                }
                for k in 0..8 {
                    let (x, y) = (4 + (k & 1) + (k >> 2) * 2, 4 + ((k >> 1) & 1) + (k >> 2) * 2);
                    let n = coeffs(bt, &coef[2], (a[x] + l[y]) as usize, 0, dq[2], &mut co[256 + k * 16..272 + k * 16]);
                    a[x] = (n > 0) as u8;
                    l[y] = a[x];
                    m.coded |= n > 0;
                }
            }
            mbs[i] = m;

            // ricostruzione
            let (x0, y0) = (c * 16, r * 16);
            if m.coded && m.ymode != BPRED {
                let mut dc = [0i16; 16];
                iwht(&co[384..400], &mut dc);
                for k in 0..16 {
                    co[k * 16] = dc[k];
                }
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
            } else {
                pred_block(py, x0, y0, 16, m.ymode, r > 0, c > 0);
            }
            pred_block(pu, x0 / 2, y0 / 2, 8, m.uvmode, r > 0, c > 0);
            pred_block(pv, x0 / 2, y0 / 2, 8, m.uvmode, r > 0, c > 0);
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
            if seg_on {
                let s = seg_lf[m.seg as usize];
                lvl = if seg_abs { s } else { lvl + s }.clamp(0, 63);
            }
            if delta {
                lvl = (lvl + rf0 + if m.ymode == BPRED { m0 } else { 0 }).clamp(0, 63);
            }
            if lvl == 0 {
                continue;
            }
            let mut il = lvl >> ((sharp > 0) as i32 + (sharp > 4) as i32);
            if sharp > 0 {
                il = il.min(9 - sharp);
            }
            let il = il.max(1);
            let hev = if lvl >= 40 { 2 } else { (lvl >= 15) as i32 };
            let (mbl, sbl) = ((lvl + 2) * 2 + il, lvl * 2 + il);
            let inner = m.coded || m.ymode == BPRED;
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

    // YUV 4:2:0 → RGB con upsampling "fancy" di libwebp
    let al = alph.map(|a| alpha(a, w, h)).transpose()?;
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
        for x in 0..w {
            let (yy, u, v) = (pic[0].d[pic[0].at(x, y)] as i32, up(&pic[1], x, y), up(&pic[2], x, y));
            let yy = 19077 * yy >> 8;
            let r = clip(yy + (26149 * v >> 8) - 14234);
            let g = clip(yy - (6419 * u >> 8) - (13320 * v >> 8) + 8708);
            let bl = clip(yy + (33050 * u >> 8) - 17685);
            pixels.push((al.as_ref().map_or(255, |a| a[y * w + x]) as u32) << 24 | r << 16 | g << 8 | bl);
        }
    }
    Ok(Image { width: w as u32, height: h as u32, pixels })
}
