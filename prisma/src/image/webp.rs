//! WebP. Lossless (VP8L, RFC 9649): tutte le trasformazioni (predittore, colore,
//! sottrazione del verde, palette con impacchettamento), cache colori, codici
//! prefisso multipli. Lossy: il VP8 di `hvideo`, coi colori di libwebp, e il canale
//! alfa (ALPH). Animazioni di tutti e due.
use super::{check_dims, check_frames, png::over, u32le, zlib::{Bits, Huff}, Frame, MAX_PX};
use crate::{video::Shot, Error, Image, Result};
use alloc::{vec, vec::Vec};

/// Primo (o unico) fotogramma.
pub fn decode(b: &[u8]) -> Result<Image> {
    Ok(frames(b, true)?.swap_remove(0).img)
}

/// Tutti i fotogrammi (animazioni ANMF composte sulla tela).
pub fn decode_frames(b: &[u8]) -> Result<Vec<Frame>> {
    frames(b, false)
}

/// Sotto-chunk RIFF: (fourcc, dati).
fn chunks(mut d: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    core::iter::from_fn(move || {
        let len = u32le(d, 4).ok()? as usize;
        let id = d.get(..4)?;
        let data = d.get(8..8 + len)?;
        d = d.get(8 + len + (len & 1)..).unwrap_or(&[]);
        Some((id, data))
    })
}

fn u24(d: &[u8], i: usize) -> Result<u32> {
    d.get(i..i + 3).map(|s| s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16).ok_or(Error::Eof)
}

/// L'immagine fra i sotto-chunk `d`, se c'è, con al più `max` pixel.
fn still(d: &[u8], max: u64) -> Result<Option<Image>> {
    let mut alph = None;
    for (id, c) in chunks(d) {
        match id {
            b"ALPH" => alph = Some(c),
            b"VP8L" => return vp8l(c, max).map(Some),
            b"VP8 " => return lossy(c, alph, max).map(Some),
            _ => {}
        }
    }
    Ok(None)
}

fn lossy(d: &[u8], alph: Option<&[u8]>, max: u64) -> Result<Image> {
    // solo fotogrammi chiave
    if d.first().ok_or(Error::Eof)? & 1 != 0 {
        return Err(Error::Unsupported);
    }
    let f = hvideo::vp8::Decoder::new(max as usize).decode(d)?.ok_or(Error::Corrupt)?;
    let (w, h) = (f.w, f.h);
    let mut img = Shot::Film(f).image(w as u32, h as u32);
    if let Some(a) = alph {
        img.px.iter_mut().zip(alpha(a, w, h)?).for_each(|(p, a)| *p = *p & 0xFF_FFFF | (a as u32) << 24);
    }
    Ok(img)
}

/// Alfa: grezza o VP8L (canale verde), poi filtro inverso (orizzontale, verticale, gradiente).
fn alpha(a: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    let (f, body) = (*a.first().ok_or(Error::Corrupt)?, &a[1..]);
    let mut v: Vec<u8> = match f & 3 {
        0 => body.get(..w * h).ok_or(Error::Eof)?.to_vec(),
        1 => argb(&mut Bits::new(body), w, h)?.iter().map(|p| (p >> 8) as u8).collect(),
        _ => return Err(Error::Unsupported),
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

fn frames(b: &[u8], first_only: bool) -> Result<Vec<Frame>> {
    if b.get(..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WEBP") {
        return Err(Error::Format);
    }
    let body = &b[12..b.len().min(8 + u32le(b, 4)? as usize).max(12)];
    if let Some(img) = still(body, MAX_PX)? {
        return Ok(vec![Frame { img, delay_ms: 0 }]);
    }
    let (mut canvas, mut out) = (None::<Image>, Vec::new());
    for (id, d) in chunks(body) {
        match id {
            b"VP8X" => {
                let (w, h) = (u24(d, 4)? + 1, u24(d, 7)? + 1);
                check_dims(w, h)?;
                canvas = Some(Image { w, h, px: vec![0; (w * h) as usize] });
            }
            b"ANMF" => {
                let c = canvas.as_mut().ok_or(Error::Corrupt)?;
                check_frames(out.len() + 1, c.w, c.h)?;
                let (fx, fy, fw, fh) = (u24(d, 0)? * 2, u24(d, 3)? * 2, u24(d, 6)? + 1, u24(d, 9)? + 1);
                let (dur, flags) = (u24(d, 12)?, *d.get(15).ok_or(Error::Eof)?);
                // La misura si guarda prima di decodificare: un fotogramma che mente non prende altra memoria.
                if fx + fw > c.w || fy + fh > c.h {
                    return Err(Error::Corrupt);
                }
                let f = still(&d[16..], fw as u64 * fh as u64)?.filter(|f| (f.w, f.h) == (fw, fh)).ok_or(Error::Corrupt)?;
                for y in 0..fh {
                    for x in 0..fw {
                        let s = f.px[(y * fw + x) as usize];
                        let o = &mut c.px[((fy + y) * c.w + fx + x) as usize];
                        *o = if flags & 2 != 0 { s } else { over(s, *o) };
                    }
                }
                if first_only {
                    return Ok(vec![Frame { img: canvas.take().unwrap(), delay_ms: dur }]);
                }
                out.push(Frame { img: c.clone(), delay_ms: dur });
                if flags & 1 != 0 {
                    for y in fy..fy + fh {
                        c.px[(y * c.w + fx) as usize..(y * c.w + fx + fw) as usize].fill(0);
                    }
                }
            }
            _ => {}
        }
    }
    if out.is_empty() { Err(Error::Corrupt) } else { Ok(out) }
}

// ---------------------------------------------------------------- VP8L

enum Tr {
    Predict { bits: u32, data: Vec<u32> },
    Color { bits: u32, data: Vec<u32> },
    SubGreen,
    /// palette, bit di impacchettamento, larghezza originale
    Index { pal: Vec<u32>, xbits: u32, w: usize },
}

/// Decodifica un flusso VP8L.
fn vp8l(d: &[u8], max: u64) -> Result<Image> {
    if d.first() != Some(&0x2F) {
        return Err(Error::Format);
    }
    let mut b = Bits::new(&d[1..]);
    let (w, h) = (b.get(14) + 1, b.get(14) + 1);
    b.get(1); // alfa usata: solo un suggerimento
    if b.get(3) != 0 {
        return Err(Error::Unsupported);
    }
    check_dims(w, h)?;
    if w as u64 * h as u64 > max {
        return Err(Error::Corrupt);
    }
    Ok(Image { w, h, px: argb(&mut b, w as usize, h as usize)? })
}

/// I pixel di un flusso VP8L senza la sua intestazione.
fn argb(b: &mut Bits, w: usize, h: usize) -> Result<Vec<u32>> {
    let mut xs = w;
    let mut trs = Vec::new();
    let mut seen = 0u8;
    while b.get(1) == 1 {
        let t = b.get(2);
        if seen & 1 << t != 0 {
            return Err(Error::Corrupt);
        }
        seen |= 1 << t;
        trs.push(match t {
            0 | 1 => {
                let bits = b.get(3) + 2;
                let data = image(b, div(xs, bits), div(h, bits), false)?;
                if t == 0 { Tr::Predict { bits, data } } else { Tr::Color { bits, data } }
            }
            2 => Tr::SubGreen,
            _ => {
                let n = b.get(8) as usize + 1;
                let mut pal = image(b, n, 1, false)?;
                for i in 1..n {
                    pal[i] = add(pal[i], pal[i - 1]);
                }
                let xbits = match n { 0..=2 => 3, 3..=4 => 2, 5..=16 => 1, _ => 0 };
                let w0 = xs;
                xs = div(xs, xbits);
                Tr::Index { pal, xbits, w: w0 }
            }
        });
    }
    let mut px = image(b, xs, h, true)?;
    for t in trs.iter().rev() {
        match t {
            Tr::Predict { bits, data } => predict(&mut px, xs, h, *bits, data),
            Tr::Color { bits, data } => {
                let bw = div(xs, *bits);
                for y in 0..h {
                    for x in 0..xs {
                        let e = data[(y >> bits) * bw + (x >> bits)];
                        let p = &mut px[y * xs + x];
                        let g = (*p >> 8) as u8 as i8 as i32;
                        let delta = |t: u32, c: i32| ((t as u8 as i8 as i32) * c) >> 5;
                        let r = ((*p >> 16) as i32 + delta(e, g)) & 255;
                        let bl = (*p as i32 + delta(e >> 8, g) + delta(e >> 16, r as u8 as i8 as i32)) & 255;
                        *p = *p & 0xFF00_FF00 | (r as u32) << 16 | bl as u32;
                    }
                }
            }
            Tr::SubGreen => px.iter_mut().for_each(|p| {
                let g = (*p >> 8) & 255;
                *p = *p & 0xFF00_FF00 | (((*p >> 16) + g) & 255) << 16 | ((*p & 255) + g) & 255;
            }),
            Tr::Index { pal, xbits, w } => {
                let (bpp, ppb) = (8 >> xbits, 1usize << xbits);
                let mut o = Vec::with_capacity(w * h);
                for y in 0..h {
                    for x in 0..*w {
                        let v = (px[y * xs + x / ppb] >> 8) & 255;
                        let i = (v >> ((x % ppb) * bpp)) & ((1 << bpp) - 1);
                        o.push(pal.get(i as usize).copied().unwrap_or(0));
                    }
                }
                px = o;
                xs = *w;
            }
        }
    }
    Ok(px)
}

#[inline]
fn div(n: usize, bits: u32) -> usize {
    (n + (1 << bits) - 1) >> bits
}

/// Somma per canale modulo 256.
#[inline]
fn add(a: u32, b: u32) -> u32 {
    ((a & 0xFF00_FF00).wrapping_add(b & 0xFF00_FF00) & 0xFF00_FF00) | ((a & 0x00FF_00FF).wrapping_add(b & 0x00FF_00FF) & 0x00FF_00FF)
}

#[inline]
fn avg(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xFEFE_FEFE) >> 1) + (a & b)
}

#[inline]
fn ch(p: u32, s: u32) -> i32 {
    ((p >> s) & 255) as i32
}

fn per_channel(f: impl Fn(i32, i32, i32) -> i32, a: u32, b: u32, c: u32) -> u32 {
    [0, 8, 16, 24].iter().fold(0, |acc, &s| acc | (f(ch(a, s), ch(b, s), ch(c, s)).clamp(0, 255) as u32) << s)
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
                        let d = |a: u32, b: u32| [0, 8, 16, 24].iter().map(|&s| (ch(a, s) - ch(b, s)).abs()).sum::<i32>();
                        if d(t, tl) < d(l, tl) { l } else { t }
                    }
                    12 => per_channel(|a, b, c| a + b - c, l, t, tl),
                    13 => per_channel(|a, _, c| a + (a - c) / 2, avg(l, t), 0, tl),
                    _ => 0xFF00_0000,
                }
            };
            px[i] = add(px[i], p);
        }
    }
}

const CL_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn prefix_code(b: &mut Bits, n: usize) -> Result<Huff> {
    let mut lens = vec![0u8; n];
    if b.get(1) == 1 {
        let two = b.get(1) == 1;
        let nb = if b.get(1) == 1 { 8 } else { 1 };
        let s0 = b.get(nb) as usize;
        *lens.get_mut(s0).ok_or(Error::Corrupt)? = 1;
        if two {
            *lens.get_mut(b.get(8) as usize).ok_or(Error::Corrupt)? = 1;
        }
        return Huff::new_vp8l(&lens);
    }
    let mut cl = [0u8; 19];
    for &i in &CL_ORDER[..4 + b.get(4) as usize] {
        cl[i] = b.get(3) as u8;
    }
    let cc = Huff::new_vp8l(&cl)?;
    let mut max = if b.get(1) == 1 {
        let nb = 2 + 2 * b.get(3);
        2 + b.get(nb) as usize
    } else {
        n
    };
    let (mut s, mut prev) = (0, 8u8);
    while s < n && max > 0 {
        max -= 1;
        let c = cc.read(b)?;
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
        lens.get_mut(s..e).ok_or(Error::Corrupt)?.fill(v);
        s = e;
        if b.over() {
            return Err(Error::Eof);
        }
    }
    Huff::new_vp8l(&lens)
}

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

#[inline]
fn lz_value(b: &mut Bits, code: u16) -> usize {
    let c = code as u32;
    if c < 4 {
        return c as usize + 1;
    }
    let extra = (c - 2) >> 1;
    (((2 + (c & 1)) << extra) + b.get(extra) + 1) as usize
}

/// Immagine a codifica entropica w×h; `main` abilita i codici prefisso multipli.
fn image(b: &mut Bits, w: usize, h: usize, main: bool) -> Result<Vec<u32>> {
    let cache_bits = if b.get(1) == 1 {
        let c = b.get(4);
        if !(1..=11).contains(&c) {
            return Err(Error::Corrupt);
        }
        c
    } else {
        0
    };
    let (mut meta_bits, mut meta) = (0, Vec::new());
    if main && b.get(1) == 1 {
        meta_bits = b.get(3) + 2;
        meta = image(b, div(w, meta_bits), div(h, meta_bits), false)?;
    }
    let groups = meta.iter().map(|&m| (m >> 8) & 0xFFFF).max().unwrap_or(0) as usize + 1;
    let cache_n = if cache_bits > 0 { 1 << cache_bits } else { 0 };
    // fino a 65536 gruppi dichiarati: si tengono solo quelli usati dalla meta-immagine
    let mut used = vec![meta.is_empty(); groups];
    meta.iter().for_each(|&m| used[((m >> 8) & 0xFFFF) as usize] = true);
    let mut codes = Vec::with_capacity(groups.min(meta.len().max(1)));
    let mut slot = vec![0u32; groups];
    for (k, &u) in used.iter().enumerate() {
        let mut g = Vec::with_capacity(5);
        for n in [256 + 24 + cache_n, 256, 256, 256, 40] {
            g.push(prefix_code(b, n)?);
        }
        if b.over() {
            return Err(Error::Eof);
        }
        if u {
            slot[k] = codes.len() as u32;
            codes.push(g);
        }
    }
    let mut cache = vec![0u32; cache_n.max(1)];
    let mw = div(w, meta_bits);
    let n = w * h;
    let mut px: Vec<u32> = Vec::with_capacity(n);
    let mut last_cached = 0;
    while px.len() < n {
        if b.over() {
            return Err(Error::Eof);
        }
        let i = px.len();
        let g = if meta.is_empty() { &codes[0] } else { &codes[slot[((meta[((i / w) >> meta_bits) * mw + ((i % w) >> meta_bits)] >> 8) & 0xFFFF) as usize] as usize] };
        let s = g[0].read(b)? as usize;
        if s < 256 {
            let (r, bl, a) = (g[1].read(b)? as u32, g[2].read(b)? as u32, g[3].read(b)? as u32);
            px.push(a << 24 | r << 16 | (s as u32) << 8 | bl);
        } else if s < 280 {
            let len = lz_value(b, s as u16 - 256);
            let dsym = g[4].read(b)?;
            let dc = lz_value(b, dsym);
            let dist = if dc > 120 {
                dc - 120
            } else {
                let (dx, dy) = DIST[dc - 1];
                (dy as isize * w as isize + dx as isize).max(1) as usize
            };
            if dist > i || i + len > n {
                return Err(Error::Corrupt);
            }
            for k in 0..len {
                px.push(px[i - dist + k]);
            }
        } else {
            let c = *cache.get(s - 280).ok_or(Error::Corrupt)?;
            if cache_n == 0 {
                return Err(Error::Corrupt);
            }
            px.push(c);
        }
        if cache_n > 0 {
            for &p in &px[last_cached..] {
                cache[(0x1E35_A7BDu32.wrapping_mul(p) >> (32 - cache_bits)) as usize] = p;
            }
            last_cached = px.len();
        }
    }
    Ok(px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::maxdiff;

    #[test]
    fn reference_files() {
        let all = [
            fixture!("webp_rgba.webp"),
            fixture!("webp_photo.webp"),
            fixture!("webp_photo_fast.webp"),
            fixture!("webp_few.webp"),
            fixture!("webp_two.webp"),
            fixture!("webp_gray.webp"),
            fixture!("webp_ff.webp"),
            fixture!("webp_33.webp"),
            fixture!("webp_33_alfa.webp"),
            fixture!("webp_33_pal.webp"),
            fixture!("webp_33_pal2.webp"),
            // lossy: filtro normale e semplice, alfa VP8L e grezza
            fixture!("webp_vp8.webp"),
            fixture!("webp_vp8_semplice.webp"),
            fixture!("webp_vp8_alfa.webp"),
            fixture!("webp_vp8_alfa_grezza.webp"),
        ];
        for (i, (f, want)) in all.iter().enumerate() {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0, "fixture {i}");
        }
    }

    #[test]
    fn animation() {
        for (f, want) in [fixture!("webp_anim.webp"), fixture!("webp_vp8_anim.webp")] {
            let got = decode_frames(f).unwrap();
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(&want) {
                assert_eq!(g.delay_ms, w.delay_ms);
                assert_eq!(maxdiff(&g.img, &w.img), 0);
            }
        }
    }

    #[test]
    fn broken_files() {
        for (f, _) in [fixture!("webp_rgba.webp"), fixture!("webp_vp8.webp"), fixture!("webp_vp8_alfa.webp")] {
            for n in [0, 12, 20, f.len() / 2, f.len() - 3] {
                assert!(decode(&f[..n]).is_err(), "{n}");
            }
            let mut b = f.to_vec();
            b[30..].iter_mut().for_each(|b| *b ^= 0x5A);
            let _ = decode(&b);
        }
    }
}
