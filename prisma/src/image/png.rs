//! PNG e APNG: tutti i tipi colore e profondità (1..16 bit), Adam7, palette, tRNS.
//! La codifica sceglie da sé grigi/palette/RGB(A) e il filtro per riga.
use super::{argb, check_dims, check_frames, u32be, zlib, Frame};
use crate::{Error, Image, Result};
use alloc::{vec, vec::Vec};

const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

struct Hdr {
    w: u32,
    h: u32,
    depth: u8,
    ctype: u8,
    interlace: bool,
    pal: Vec<u32>,
    /// Colore trasparente (grigi/RGB) a 16 bit per canale.
    key: Option<[u16; 3]>,
}

/// Fotogramma APNG grezzo: controllo (fcTL) e dati compressi.
struct Fc {
    w: u32,
    h: u32,
    x: u32,
    y: u32,
    delay_ms: u32,
    dispose: u8,
    blend: u8,
    data: Vec<u8>,
}

struct Png {
    h: Hdr,
    idat: Vec<u8>,
    /// Fotogrammi APNG; `default_in_anim` se l'IDAT è anche il primo fotogramma.
    frames: Vec<Fc>,
    default_in_anim: bool,
}

fn parse(b: &[u8]) -> Result<Png> {
    if b.get(..8) != Some(SIG) {
        return Err(Error::Format);
    }
    let mut p = 8;
    let mut hdr: Option<Hdr> = None;
    let (mut idat, mut frames) = (Vec::new(), Vec::<Fc>::new());
    let (mut anim, mut default_in_anim, mut seen_idat) = (false, false, false);
    loop {
        let len = u32be(b, p)? as usize;
        let ty = b.get(p + 4..p + 8).ok_or(Error::Eof)?;
        let d = b.get(p + 8..p + 8 + len).ok_or(Error::Eof)?;
        if u32be(b, p + 8 + len)? != zlib::crc32(0, &b[p + 4..p + 8 + len]) {
            return Err(Error::Corrupt);
        }
        p += 12 + len;
        match ty {
            b"IHDR" => {
                if d.len() < 13 {
                    return Err(Error::Corrupt);
                }
                let (w, h, depth, ctype) = (u32be(d, 0)?, u32be(d, 4)?, d[8], d[9]);
                check_dims(w, h)?;
                let ok = match ctype {
                    0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(depth, 1 | 2 | 4 | 8),
                    2 | 4 | 6 => matches!(depth, 8 | 16),
                    _ => false,
                };
                if !ok || d[10] != 0 || d[11] != 0 || d[12] > 1 {
                    return Err(Error::Corrupt);
                }
                hdr = Some(Hdr { w, h, depth, ctype, interlace: d[12] == 1, pal: Vec::new(), key: None });
            }
            b"PLTE" => {
                let h = hdr.as_mut().ok_or(Error::Corrupt)?;
                h.pal = d.chunks_exact(3).map(|c| argb(255, c[0], c[1], c[2])).collect();
            }
            b"tRNS" => {
                let h = hdr.as_mut().ok_or(Error::Corrupt)?;
                let v = |i: usize| d.get(i..i + 2).map(|s| u16::from_be_bytes([s[0], s[1]]));
                match h.ctype {
                    3 => {
                        for (c, &a) in h.pal.iter_mut().zip(d) {
                            *c = *c & 0xFF_FFFF | (a as u32) << 24;
                        }
                    }
                    0 => h.key = v(0).map(|g| [g; 3]),
                    2 => h.key = (|| Some([v(0)?, v(2)?, v(4)?]))(),
                    _ => {}
                }
            }
            b"acTL" => anim = true,
            b"fcTL" if anim => {
                if d.len() < 26 {
                    return Err(Error::Corrupt);
                }
                let (num, den) = (u16::from_be_bytes([d[20], d[21]]) as u32, u16::from_be_bytes([d[22], d[23]]) as u32);
                let den = if den == 0 { 100 } else { den };
                if !seen_idat {
                    default_in_anim = true;
                }
                frames.push(Fc {
                    w: u32be(d, 4)?,
                    h: u32be(d, 8)?,
                    x: u32be(d, 12)?,
                    y: u32be(d, 16)?,
                    delay_ms: num * 1000 / den,
                    dispose: d[24],
                    blend: d[25],
                    data: Vec::new(),
                });
            }
            b"IDAT" => {
                seen_idat = true;
                idat.extend_from_slice(d);
            }
            b"fdAT" if anim => {
                let f = frames.last_mut().ok_or(Error::Corrupt)?;
                f.data.extend_from_slice(d.get(4..).ok_or(Error::Corrupt)?);
            }
            b"IEND" => break,
            _ if ty[0] & 0x20 == 0 => return Err(Error::Unsupported), // critico sconosciuto
            _ => {}
        }
    }
    let h = hdr.ok_or(Error::Corrupt)?;
    if h.ctype == 3 && h.pal.is_empty() || idat.is_empty() {
        return Err(Error::Corrupt);
    }
    Ok(Png { h, idat, frames, default_in_anim })
}

/// Decodifica la sola immagine principale.
pub fn decode(b: &[u8]) -> Result<Image> {
    let p = parse(b)?;
    pixels(&p.h, p.h.w, p.h.h, &p.idat)
}

/// Decodifica tutti i fotogrammi APNG composti sulla tela (o l'unica immagine).
pub fn decode_frames(b: &[u8]) -> Result<Vec<Frame>> {
    let p = parse(b)?;
    if p.frames.is_empty() {
        return Ok(vec![Frame { img: pixels(&p.h, p.h.w, p.h.h, &p.idat)?, delay_ms: 0 }]);
    }
    let (cw, ch) = (p.h.w, p.h.h);
    check_frames(p.frames.len(), cw, ch)?;
    let mut canvas = Image { w: cw, h: ch, px: vec![0; (cw * ch) as usize] };
    let mut out = Vec::with_capacity(p.frames.len());
    for (i, f) in p.frames.iter().enumerate() {
        if f.w == 0 || f.h == 0 || f.x.checked_add(f.w).is_none_or(|r| r > cw) || f.y.checked_add(f.h).is_none_or(|r| r > ch) {
            return Err(Error::Corrupt);
        }
        let data = if i == 0 && p.default_in_anim { &p.idat } else { &f.data };
        let sub = pixels(&p.h, f.w, f.h, data)?;
        let saved = if f.dispose == 2 { Some(canvas.px.clone()) } else { None };
        for y in 0..f.h {
            for x in 0..f.w {
                let s = sub.px[(y * f.w + x) as usize];
                let d = &mut canvas.px[((f.y + y) * cw + f.x + x) as usize];
                *d = if f.blend == 1 { over(s, *d) } else { s };
            }
        }
        out.push(Frame { img: canvas.clone(), delay_ms: f.delay_ms });
        match (f.dispose, saved) {
            (2, Some(px)) if i > 0 => canvas.px = px,
            (1, _) | (2, _) => {
                for y in f.y..f.y + f.h {
                    canvas.px[(y * cw + f.x) as usize..(y * cw + f.x + f.w) as usize].fill(0);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Composizione "source over" non premoltiplicata.
pub(crate) fn over(s: u32, d: u32) -> u32 {
    let sa = s >> 24;
    if sa == 255 || d >> 24 == 0 {
        return s;
    }
    if sa == 0 {
        return d;
    }
    let da = (d >> 24) * (255 - sa) / 255;
    let a = sa + da;
    let ch = |k: u32| (((s >> k) & 255) * sa + ((d >> k) & 255) * da) / a;
    a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// Decomprime, defiltra (anche Adam7) e converte in ARGB un'immagine w×h.
fn pixels(h: &Hdr, w: u32, hh: u32, z: &[u8]) -> Result<Image> {
    let ch = [1, 0, 3, 1, 2, 0, 4][h.ctype as usize];
    let bits = ch * h.depth as usize;
    let bpp = bits.div_ceil(8);
    let rowlen = |w: usize| (w * bits).div_ceil(8);
    let (w, hh) = (w as usize, hh as usize);
    const ADAM: [(usize, usize, usize, usize); 7] =
        [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    let passes: &[(usize, usize, usize, usize)] = if h.interlace { &ADAM } else { &[(0, 0, 1, 1)] };
    let size: usize = passes
        .iter()
        .map(|&(x0, y0, dx, dy)| {
            let (pw, ph) = ((w + dx - 1 - x0) / dx, (hh + dy - 1 - y0) / dy);
            if pw == 0 { 0 } else { ph * (rowlen(pw) + 1) }
        })
        .sum();
    let raw = zlib::decompress(z, size)?;
    if raw.len() < size {
        return Err(Error::Eof);
    }
    let mut img = Image { w: w as u32, h: hh as u32, px: vec![0; w * hh] };
    let mut off = 0;
    for &(x0, y0, dx, dy) in passes {
        let (pw, ph) = ((w + dx - 1 - x0) / dx, (hh + dy - 1 - y0) / dy);
        if pw == 0 || ph == 0 {
            continue;
        }
        let rl = rowlen(pw);
        let mut prev = vec![0u8; rl];
        let mut cur = vec![0u8; rl];
        for r in 0..ph {
            let ft = raw[off];
            cur.copy_from_slice(&raw[off + 1..off + 1 + rl]);
            off += rl + 1;
            unfilter(ft, &mut cur, &prev, bpp)?;
            let y = y0 + r * dy;
            for i in 0..pw {
                img.px[y * w + x0 + i * dx] = sample(h, &cur, i);
            }
            core::mem::swap(&mut prev, &mut cur);
        }
    }
    Ok(img)
}

fn unfilter(ft: u8, cur: &mut [u8], prev: &[u8], bpp: usize) -> Result<()> {
    let n = cur.len();
    match ft {
        0 => {}
        1 => (bpp..n).for_each(|i| cur[i] = cur[i].wrapping_add(cur[i - bpp])),
        2 => (0..n).for_each(|i| cur[i] = cur[i].wrapping_add(prev[i])),
        3 => (0..n).for_each(|i| {
            let a = if i >= bpp { cur[i - bpp] as u16 } else { 0 };
            cur[i] = cur[i].wrapping_add(((a + prev[i] as u16) / 2) as u8)
        }),
        4 => (0..n).for_each(|i| {
            let (a, c) = if i >= bpp { (cur[i - bpp], prev[i - bpp]) } else { (0, 0) };
            cur[i] = cur[i].wrapping_add(paeth(a, prev[i], c))
        }),
        _ => return Err(Error::Corrupt),
    }
    Ok(())
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

/// Pixel `x` di una riga defiltrata, in ARGB.
#[inline]
fn sample(h: &Hdr, row: &[u8], x: usize) -> u32 {
    let d = h.depth as usize;
    // campione `i` della riga a profondità d (16 bit restituiti interi)
    let s = |i: usize| -> u16 {
        match d {
            16 => u16::from_be_bytes([row[i * 2], row[i * 2 + 1]]),
            8 => row[i] as u16,
            _ => ((row[i * d / 8] >> (8 - d - (i * d) % 8)) & ((1 << d) - 1) as u8) as u16,
        }
    };
    let to8 = |v: u16| -> u8 {
        match d {
            16 => (v >> 8) as u8,
            8 => v as u8,
            _ => (v as u32 * 255 / ((1 << d) - 1)) as u8,
        }
    };
    match h.ctype {
        0 => {
            let g = s(x);
            let a = if h.key.is_some_and(|k| k[0] == g) { 0 } else { 255 };
            let g = to8(g);
            argb(a, g, g, g)
        }
        2 => {
            let (r, g, b) = (s(3 * x), s(3 * x + 1), s(3 * x + 2));
            let a = if h.key == Some([r, g, b]) { 0 } else { 255 };
            argb(a, to8(r), to8(g), to8(b))
        }
        3 => h.pal.get(s(x) as usize).copied().unwrap_or(0xFF00_0000),
        4 => {
            let g = to8(s(2 * x));
            argb(to8(s(2 * x + 1)), g, g, g)
        }
        _ => argb(to8(s(4 * x + 3)), to8(s(4 * x)), to8(s(4 * x + 1)), to8(s(4 * x + 2))),
    }
}

// ---------------------------------------------------------------- encode

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], d: &[u8]) {
    out.extend_from_slice(&(d.len() as u32).to_be_bytes());
    let s = out.len();
    out.extend_from_slice(ty);
    out.extend_from_slice(d);
    let c = zlib::crc32(0, &out[s..]);
    out.extend_from_slice(&c.to_be_bytes());
}

/// Colori distinti se sono al più `max` (ricerca con hash aperto, esce presto).
pub(crate) fn palette_of(px: &[u32], max: usize) -> Option<Vec<u32>> {
    const N: usize = 1024;
    let mut tab = [0u32; N];
    let mut used = [false; N];
    let mut pal = Vec::new();
    let mut last = None;
    for &p in px {
        if last == Some(p) {
            continue;
        }
        last = Some(p);
        let mut i = (p.wrapping_mul(0x9E37_79B1) >> 22) as usize;
        while used[i] && tab[i] != p {
            i = (i + 1) & (N - 1);
        }
        if !used[i] {
            if pal.len() == max {
                return None;
            }
            used[i] = true;
            tab[i] = p;
            pal.push(p);
        }
    }
    Some(pal)
}

/// Scelta del formato: (tipo colore, profondità, palette).
fn choose(img: &Image) -> (u8, u8, Vec<u32>) {
    let opaque = super::opaque(img);
    let gray = img.px.iter().all(|&p| (p >> 16) as u8 == (p >> 8) as u8 && (p >> 8) as u8 == p as u8);
    if gray {
        return (if opaque { 0 } else { 4 }, 8, Vec::new());
    }
    if let Some(mut pal) = palette_of(&img.px, 256) {
        pal.sort_by_key(|&c| c >> 24); // trasparenti in testa: tRNS più corto
        let d = match pal.len() { 0..=2 => 1, 3..=4 => 2, 5..=16 => 4, _ => 8 };
        return (3, d, pal);
    }
    (if opaque { 2 } else { 6 }, 8, Vec::new())
}

/// Righe grezze (senza byte di filtro) nel formato scelto.
fn raw_rows(img: &Image, ctype: u8, depth: u8, pal: &[u32]) -> (Vec<u8>, usize, usize) {
    let w = img.w as usize;
    let ch = [1, 0, 3, 1, 2, 0, 4][ctype as usize];
    let rl = (w * ch * depth as usize).div_ceil(8);
    let mut out = vec![0u8; rl * img.h as usize];
    // palette ordinata per colore: ricerca binaria invece di 256 confronti a pixel
    let mut look: Vec<(u32, u8)> = pal.iter().enumerate().map(|(i, &c)| (c, i as u8)).collect();
    look.sort_unstable();
    for (y, row) in img.px.chunks(w).enumerate() {
        let o = &mut out[y * rl..(y + 1) * rl];
        for (x, &p) in row.iter().enumerate() {
            let [b, g, r, a] = p.to_le_bytes();
            match ctype {
                0 => o[x] = r,
                4 => o[2 * x..2 * x + 2].copy_from_slice(&[r, a]),
                2 => o[3 * x..3 * x + 3].copy_from_slice(&[r, g, b]),
                6 => o[4 * x..4 * x + 4].copy_from_slice(&[r, g, b, a]),
                _ => {
                    let i = look.binary_search_by_key(&p, |e| e.0).map_or(0, |k| look[k].1);
                    let d = depth as usize;
                    o[x * d / 8] |= i << (8 - d - (x * d) % 8);
                }
            }
        }
    }
    (out, rl, (ch * depth as usize).div_ceil(8))
}

/// Filtra le righe: per palette e <8 bit nessun filtro, altrimenti il filtro con
/// la minima somma dei valori assoluti (euristica di libpng).
fn filter(raw: &[u8], rl: usize, bpp: usize, adaptive: bool) -> Vec<u8> {
    let h = raw.len() / rl.max(1);
    let mut out = Vec::with_capacity(raw.len() + h);
    let zero = vec![0u8; rl];
    let mut cand = vec![0u8; rl];
    let mut best = vec![0u8; rl];
    for y in 0..h {
        let cur = &raw[y * rl..(y + 1) * rl];
        let prev = if y > 0 { &raw[(y - 1) * rl..y * rl] } else { &zero[..] };
        if !adaptive {
            out.push(0);
            out.extend_from_slice(cur);
            continue;
        }
        let (mut bt, mut bs) = (0u8, u64::MAX);
        for ft in 0..5u8 {
            for i in 0..rl {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                let b = prev[i];
                cand[i] = cur[i].wrapping_sub(match ft {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    _ => paeth(a, b, c),
                });
            }
            let s: u64 = cand.iter().map(|&v| (v as i8).unsigned_abs() as u64).sum();
            if s < bs {
                bs = s;
                bt = ft;
                best.copy_from_slice(&cand);
            }
        }
        out.push(bt);
        out.extend_from_slice(&best);
    }
    out
}

fn level(q: u8) -> u8 {
    1 + (q.min(100) as u32 * 8 / 100) as u8
}

fn ihdr(out: &mut Vec<u8>, w: u32, h: u32, depth: u8, ctype: u8) {
    let mut d = Vec::with_capacity(13);
    d.extend_from_slice(&w.to_be_bytes());
    d.extend_from_slice(&h.to_be_bytes());
    d.extend_from_slice(&[depth, ctype, 0, 0, 0]);
    chunk(out, b"IHDR", &d);
}

/// Codifica PNG. `quality` 0..100 = sforzo di compressione.
pub fn encode(img: &Image, quality: u8) -> Vec<u8> {
    let (ctype, depth, pal) = choose(img);
    let mut out = SIG.to_vec();
    ihdr(&mut out, img.w, img.h, depth, ctype);
    if ctype == 3 {
        let p: Vec<u8> = pal.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]).collect();
        chunk(&mut out, b"PLTE", &p);
        let t: Vec<u8> = pal.iter().map(|&c| (c >> 24) as u8).collect();
        let n = t.iter().rposition(|&a| a != 255).map_or(0, |i| i + 1);
        if n > 0 {
            chunk(&mut out, b"tRNS", &t[..n]);
        }
    }
    let (raw, rl, bpp) = raw_rows(img, ctype, depth, &pal);
    let f = filter(&raw, rl, bpp, ctype != 3);
    chunk(&mut out, b"IDAT", &zlib::compress(&f, level(quality), ctype != 3));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Codifica APNG: fotogrammi interi RGBA, tutti delle dimensioni del primo.
pub fn encode_frames(frames: &[Frame], quality: u8) -> Result<Vec<u8>> {
    let first = &frames.first().ok_or(Error::Corrupt)?.img;
    let (w, h) = (first.w, first.h);
    let mut out = SIG.to_vec();
    ihdr(&mut out, w, h, 8, 6);
    let mut ac = (frames.len() as u32).to_be_bytes().to_vec();
    ac.extend_from_slice(&0u32.to_be_bytes());
    chunk(&mut out, b"acTL", &ac);
    let mut seq = 0u32;
    for (i, f) in frames.iter().enumerate() {
        if (f.img.w, f.img.h) != (w, h) || f.img.px.len() != (w * h) as usize {
            return Err(Error::Corrupt);
        }
        let mut fc = Vec::with_capacity(26);
        for v in [seq, w, h, 0, 0] {
            fc.extend_from_slice(&v.to_be_bytes());
        }
        fc.extend_from_slice(&(f.delay_ms.min(65535) as u16).to_be_bytes());
        fc.extend_from_slice(&1000u16.to_be_bytes());
        fc.extend_from_slice(&[0, 0]);
        chunk(&mut out, b"fcTL", &fc);
        seq += 1;
        let (raw, rl, bpp) = raw_rows(&f.img, 6, 8, &[]);
        let z = zlib::compress(&filter(&raw, rl, bpp, true), level(quality), true);
        if i == 0 {
            chunk(&mut out, b"IDAT", &z);
        } else {
            let mut d = seq.to_be_bytes().to_vec();
            d.extend_from_slice(&z);
            chunk(&mut out, b"fdAT", &d);
            seq += 1;
        }
    }
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn roundtrip_kinds() {
        let rgba = pattern(61, 17, true);
        let rgb = pattern(61, 17, false);
        let mut gray = rgb.clone();
        gray.px.iter_mut().for_each(|p| *p = *p & 0xFF00_0000 | ((*p & 0xFF) * 0x01_0101));
        let mut ga = gray.clone();
        ga.px.iter_mut().enumerate().for_each(|(i, p)| *p = *p & 0xFF_FFFF | ((i % 256) as u32) << 24);
        let mut pal = Image::new(13, 9);
        pal.px.iter_mut().enumerate().for_each(|(i, p)| *p = [0xFFFF_0000, 0x8000_FF00, 0, 0xFF12_3456, 0xFF00_00FF][i % 5]);
        let mut two = Image::new(9, 3);
        two.px[4] = 0xFFFF_FFFF;
        for (img, ct) in [(&rgba, 6), (&rgb, 2), (&gray, 0), (&ga, 4), (&pal, 3), (&two, 0)] {
            assert_eq!(choose(img).0, ct);
            for q in [0, 50, 100] {
                assert_eq!(&decode(&encode(img, q)).unwrap(), img);
            }
        }
    }

    #[test]
    fn apng_roundtrip() {
        let frames: Vec<Frame> = (0..3)
            .map(|k| {
                let mut img = pattern(20, 10, true);
                img.px[k * 7] = 0xFF00_FF00;
                Frame { img, delay_ms: 40 * (k as u32 + 1) }
            })
            .collect();
        let e = encode_frames(&frames, 60).unwrap();
        assert_eq!(decode_frames(&e).unwrap(), frames);
        assert_eq!(decode(&e).unwrap(), frames[0].img);
    }

    #[test]
    fn over_blend() {
        assert_eq!(over(0x8000_0000 | 0xFF_FFFF, 0xFF00_0000), 0xFF80_8080);
    }

    #[test]
    fn reference_files() {
        let all = [
            fixture!("png_rgba.png"),
            fixture!("png_rgba16_i.png"),
            fixture!("png_rgb16.png"),
            fixture!("png_rgb_i.png"),
            fixture!("png_pal.png"),
            fixture!("png_g1.png"),
            fixture!("png_g2.png"),
            fixture!("png_g4.png"),
            fixture!("png_g16_i.png"),
            fixture!("png_ga.png"),
            fixture!("png_rgb_trns.png"),
            fixture!("png_g_trns.png"),
        ];
        for (i, (f, want)) in all.iter().enumerate() {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0, "fixture {i}");
        }
        let (f, want) = fixture!("png_anim.png");
        assert_eq!(decode_frames(f).unwrap(), want);
    }

    #[test]
    fn rejects_garbage() {
        let (f, _) = fixture!("png_rgba.png");
        let mut b = f.to_vec();
        b[40] ^= 1;
        assert_eq!(decode(&b), Err(Error::Corrupt));
        assert!(decode(&f[..f.len() - 30]).is_err());
        assert_eq!(decode(b"\x89PNG"), Err(Error::Format));
    }
}
