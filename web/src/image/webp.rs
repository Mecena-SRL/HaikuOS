//! Decodificatore WebP: contenitore RIFF, VP8L (lossless, tutte le trasformazioni), VP8 (lossy, solo
//! keyframe, via `video::vp8`, upsampling "fancy" come libwebp) e canale ALPH.
//! Le animazioni sono rifiutate (`Unsupported`).

use super::{Image, ImageError, MAX_PIXELS};
use alloc::vec;
use alloc::vec::Vec;

pub type WebpError = ImageError;
use ImageError::*;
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

fn lossy(d: &[u8], alph: Option<&[u8]>) -> R<Image> {
    if d.first().ok_or(Truncated)? & 1 != 0 {
        return Err(Unsupported); // solo keyframe
    }
    let mut v = crate::video::vp8::Decoder::with_max(MAX_PIXELS as usize);
    v.frame(d)?;
    let (w, h) = v.size();
    let al = alph.map(|a| alpha(a, w, h)).transpose()?;
    v.rgba(al.as_deref(), true).ok_or(Corrupt)
}
