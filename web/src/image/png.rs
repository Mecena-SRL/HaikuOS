//! Decodificatore PNG (ISO/IEC 15948, W3C PNG 3): tutti i tipi di colore (grigio, RGB, palette,
//! grigio+alfa, RGBA), profondità 1/2/4/8/16, trasparenza `tRNS`, filtri 0–4, interlacciamento
//! Adam7, CRC dei chunk. Ignorati: gamma, profili colore, APNG (si mostra il primo fotogramma).

use super::{Image, MAX_PIXELS};
use crate::inflate::{crc32, zlib_decompress};
use alloc::vec::Vec;

pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PngError {
    Signature,
    Truncated,
    Crc,
    BadHeader,
    TooLarge,
    MissingPalette,
    Decompress,
    BadFilter,
}

struct Header {
    w: u32,
    h: u32,
    depth: u8,
    ctype: u8,
    interlace: bool,
}

impl Header {
    fn channels(&self) -> usize {
        match self.ctype {
            0 | 3 => 1,
            4 => 2,
            2 => 3,
            _ => 4,
        }
    }

    fn bits_per_pixel(&self) -> usize {
        self.channels() * self.depth as usize
    }

    /// Byte per riga di larghezza `w` (senza il byte di filtro).
    fn stride(&self, w: u32) -> usize {
        (w as usize * self.bits_per_pixel() + 7) / 8
    }
}

pub fn decode(data: &[u8]) -> Result<Image, PngError> {
    if !data.starts_with(&SIGNATURE) {
        return Err(PngError::Signature);
    }
    let mut p = 8;
    let mut hdr: Option<Header> = None;
    let mut palette: Vec<u32> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    loop {
        let head = data.get(p..p + 8).ok_or(PngError::Truncated)?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let kind = [head[4], head[5], head[6], head[7]];
        let body = data.get(p + 8..p + 8 + len).ok_or(PngError::Truncated)?;
        let crc = data.get(p + 8 + len..p + 12 + len).ok_or(PngError::Truncated)?;
        if crc32(&data[p + 4..p + 8 + len]) != u32::from_be_bytes([crc[0], crc[1], crc[2], crc[3]]) {
            return Err(PngError::Crc);
        }
        p += 12 + len;
        match &kind {
            b"IHDR" => {
                if body.len() != 13 {
                    return Err(PngError::BadHeader);
                }
                let h = Header {
                    w: u32::from_be_bytes([body[0], body[1], body[2], body[3]]),
                    h: u32::from_be_bytes([body[4], body[5], body[6], body[7]]),
                    depth: body[8],
                    ctype: body[9],
                    interlace: body[12] == 1,
                };
                let ok_depth = match h.ctype {
                    0 => matches!(h.depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(h.depth, 1 | 2 | 4 | 8),
                    2 | 4 | 6 => matches!(h.depth, 8 | 16),
                    _ => false,
                };
                if !ok_depth || h.w == 0 || h.h == 0 || body[10] != 0 || body[11] != 0 || body[12] > 1 {
                    return Err(PngError::BadHeader);
                }
                if h.w as u64 * h.h as u64 > MAX_PIXELS {
                    return Err(PngError::TooLarge);
                }
                hdr = Some(h);
            }
            b"PLTE" => {
                palette = body.chunks_exact(3).map(|c| 0xff00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
            }
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
    }
    let h = hdr.ok_or(PngError::BadHeader)?;
    if h.ctype == 3 && palette.is_empty() {
        return Err(PngError::MissingPalette);
    }
    for (i, a) in trns.iter().enumerate().take(palette.len()) {
        if h.ctype == 3 {
            palette[i] = (palette[i] & 0x00ff_ffff) | (*a as u32) << 24;
        }
    }
    // Dimensione attesa dei dati non compressi: limite esatto per inflate.
    let expected: usize = passes(&h).iter().map(|&(pw, ph)| if pw == 0 || ph == 0 { 0 } else { ph as usize * (1 + h.stride(pw)) }).sum();
    let raw = zlib_decompress(&idat, expected).map_err(|_| PngError::Decompress)?;
    if raw.len() < expected {
        return Err(PngError::Truncated);
    }
    let mut img = Image { width: h.w, height: h.h, pixels: alloc::vec![0; (h.w * h.h) as usize] };
    let mut off = 0;
    const ADAM7: [(u32, u32, u32, u32); 7] = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    let list: Vec<(u32, u32, u32, u32)> = if h.interlace { ADAM7.to_vec() } else { alloc::vec![(0, 0, 1, 1)] };
    for (pi, &(x0, y0, dx, dy)) in list.iter().enumerate() {
        let (pw, ph) = passes(&h)[pi];
        if pw == 0 || ph == 0 {
            continue;
        }
        let stride = h.stride(pw);
        let bpp = (h.bits_per_pixel() + 7) / 8;
        let mut prev = alloc::vec![0u8; stride];
        let mut row = alloc::vec![0u8; stride];
        for ry in 0..ph {
            let f = raw[off];
            row.copy_from_slice(&raw[off + 1..off + 1 + stride]);
            off += 1 + stride;
            unfilter(f, &mut row, &prev, bpp)?;
            for rx in 0..pw {
                let px = pixel(&h, &row, rx as usize, &palette, &trns);
                img.pixels[((y0 + ry * dy) * h.w + x0 + rx * dx) as usize] = px;
            }
            core::mem::swap(&mut prev, &mut row);
        }
    }
    Ok(img)
}

/// Dimensioni dei passaggi (uno solo se non interlacciato).
fn passes(h: &Header) -> Vec<(u32, u32)> {
    if !h.interlace {
        return alloc::vec![(h.w, h.h)];
    }
    const ADAM7: [(u32, u32, u32, u32); 7] = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
    ADAM7
        .iter()
        .map(|&(x0, y0, dx, dy)| ((h.w + dx - 1 - x0.min(h.w)) / dx * (x0 < h.w) as u32, (h.h + dy - 1 - y0.min(h.h)) / dy * (y0 < h.h) as u32))
        .collect()
}

fn unfilter(f: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), PngError> {
    match f {
        0 => {}
        1 => {
            for i in bpp..row.len() {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        2 => {
            for i in 0..row.len() {
                row[i] = row[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..row.len() {
                let a = if i >= bpp { row[i - bpp] as u16 } else { 0 };
                row[i] = row[i].wrapping_add(((a + prev[i] as u16) / 2) as u8);
            }
        }
        4 => {
            for i in 0..row.len() {
                let a = if i >= bpp { row[i - bpp] as i16 } else { 0 };
                let b = prev[i] as i16;
                let c = if i >= bpp { prev[i - bpp] as i16 } else { 0 };
                let p = a + b - c;
                let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                let pred = if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c };
                row[i] = row[i].wrapping_add(pred as u8);
            }
        }
        _ => return Err(PngError::BadFilter),
    }
    Ok(())
}

fn sample(h: &Header, row: &[u8], index: usize) -> u16 {
    match h.depth {
        16 => u16::from_be_bytes([row[index * 2], row[index * 2 + 1]]),
        8 => row[index] as u16,
        d => {
            let bit = index * d as usize;
            let byte = row[bit / 8];
            let shift = 8 - d as usize - bit % 8;
            ((byte >> shift) & ((1u8 << d) - 1)) as u16
        }
    }
}

fn to8(h: &Header, v: u16) -> u32 {
    (match h.depth {
        16 => v >> 8,
        8 => v,
        d => v * 255 / ((1 << d) - 1),
    }) as u32
}

fn pixel(h: &Header, row: &[u8], x: usize, palette: &[u32], trns: &[u8]) -> u32 {
    let ch = h.channels();
    let s = |c: usize| sample(h, row, x * ch + c);
    let trns16 = |i: usize| trns.get(i * 2..i * 2 + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    match h.ctype {
        0 => {
            let v = s(0);
            let a = if trns16(0) == Some(v) { 0 } else { 255 };
            let g = to8(h, v);
            a << 24 | g << 16 | g << 8 | g
        }
        2 => {
            let (r, g, b) = (s(0), s(1), s(2));
            let a = if trns16(0) == Some(r) && trns16(1) == Some(g) && trns16(2) == Some(b) { 0 } else { 255 };
            a << 24 | to8(h, r) << 16 | to8(h, g) << 8 | to8(h, b)
        }
        3 => palette.get(s(0) as usize).copied().unwrap_or(0xff00_0000),
        4 => {
            let g = to8(h, s(0));
            to8(h, s(1)) << 24 | g << 16 | g << 8 | g
        }
        _ => to8(h, s(3)) << 24 | to8(h, s(0)) << 16 | to8(h, s(1)) << 8 | to8(h, s(2)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 13;
    const H: u32 = 7;

    fn rgb(x: u32, y: u32) -> u32 {
        ((x * 19) & 255) << 16 | ((y * 37) & 255) << 8 | ((x + y) * 11) & 255
    }

    fn load(name: &str) -> Image {
        let path = alloc::format!("{}/testdata/png/{name}.png", env!("CARGO_MANIFEST_DIR"));
        decode(&std::fs::read(path).unwrap()).unwrap_or_else(|e| panic!("{name}: {e:?}"))
    }

    fn check(name: &str, f: impl Fn(u32, u32) -> u32) {
        let img = load(name);
        assert_eq!((img.width, img.height), (W, H));
        for y in 0..H {
            for x in 0..W {
                assert_eq!(img.get(x, y), f(x, y), "{name} ({x},{y})");
            }
        }
    }

    // Vettori da tools/gen-png-tests.py: formule identiche a quelle del generatore.
    #[test]
    fn all_color_types_depths_filters_and_adam7() {
        check("rgb8", |x, y| 0xff00_0000 | rgb(x, y));
        check("rgb16", |x, y| 0xff00_0000 | rgb(x, y));
        check("adam7", |x, y| 0xff00_0000 | rgb(x, y));
        check("rgba8", |x, y| ((x * 20) & 255) << 24 | rgb(x, y));
        check("gray8", |x, y| {
            let g = (x * 19 + y) & 255;
            0xff00_0000 | g << 16 | g << 8 | g
        });
        check("graya8", |x, y| {
            let g = (x * 19) & 255;
            ((y * 40) & 255) << 24 | g << 16 | g << 8 | g
        });
        check("gray1", |x, y| if (x ^ y) & 1 == 1 { 0xffff_ffff } else { 0xff00_0000 });
        check("pal4", |x, y| {
            let i = (x + y) % 16;
            let a = match i {
                0 => 0,
                1 => 128,
                _ => 255,
            };
            a << 24 | (i * 16) << 16 | (255 - i * 16) << 8 | ((i * 40) & 255)
        });
    }

    #[test]
    fn corrupt_files_are_rejected_without_panic() {
        let good = std::fs::read(alloc::format!("{}/testdata/png/rgb8.png", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut bad_crc = good.clone();
        bad_crc[20] ^= 1;
        assert_eq!(decode(&bad_crc), Err(PngError::Crc));
        assert_eq!(decode(&good[..40]), Err(PngError::Truncated));
        assert_eq!(decode(b"GIF89a"), Err(PngError::Signature));
        for cut in 0..good.len() {
            let _ = decode(&good[..cut]);
        }
        let mut flip = good.clone();
        for i in 33..flip.len() - 12 {
            flip[i] ^= 0x55;
            let _ = decode(&flip);
            flip[i] ^= 0x55;
        }
    }
}
