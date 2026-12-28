//! BMP/DIB: 1/4/8/16/24/32 bit, RLE4/RLE8, bitfield, header OS/2 e V1..V5.
//! Scrive 24 bit se opaca, altrimenti 32 bit con header V4 e canale alfa.
use super::{argb, shrink, u16le, u32le, Room};
use crate::{Error, Image, Result};
use alloc::{vec, vec::Vec};

pub(crate) fn decode(b: &[u8], room: Room) -> Result<Image> {
    if b.get(..2) != Some(b"BM") {
        return Err(Error::Format);
    }
    let off = u32le(b, 10)? as usize;
    dib(b.get(14..).ok_or(Error::Eof)?, Some(off.checked_sub(14).ok_or(Error::Corrupt)?), false, room)
}

/// Valore di un campo a maschera scalato a 8 bit.
#[inline]
fn field(v: u32, m: u32) -> u8 {
    if m == 0 {
        return 255;
    }
    let x = (v & m) >> m.trailing_zeros();
    let max = m >> m.trailing_zeros();
    if max == 255 { x as u8 } else { (x as u64 * 255 / max as u64) as u8 }
}

/// Decodifica un DIB (header + palette + pixel). `off` = inizio dei pixel rispetto al
/// DIB (se noto); `ico` = altezza doppia con maschera AND in coda.
pub(crate) fn dib(d: &[u8], off: Option<usize>, ico: bool, room: Room) -> Result<Image> {
    let hs = u32le(d, 0)? as usize;
    let (w, h, bpp, comp, used) = if hs == 12 {
        (u16le(d, 4)? as i32, u16le(d, 6)? as i16 as i32, u16le(d, 10)?, 0, 0)
    } else if hs >= 40 {
        (u32le(d, 4)? as i32, u32le(d, 8)? as i32, u16le(d, 14)?, u32le(d, 16)?, u32le(d, 32)? as usize)
    } else {
        return Err(Error::Corrupt);
    };
    let top_down = h < 0;
    let h = if ico { h.unsigned_abs() / 2 } else { h.unsigned_abs() };
    let w = w.unsigned_abs();
    // coi salti (RLE) servono anche due byte per pixel di indici
    let k = room.fit(w, h, |k, px| (if comp == 0 { 4 } else { 6 }) * w as u64 * h as u64 + if k > 0 { 4 * px } else { 0 })?;
    let mut p = hs;
    let mut masks = match bpp {
        16 => [0x7C00, 0x3E0, 0x1F, 0],
        _ => [0xFF_0000, 0xFF00, 0xFF, if ico { 0xFF00_0000 } else { 0 }],
    };
    if comp == 3 || comp == 6 {
        let n = if comp == 6 { 4 } else { 3 };
        let at = if hs >= 52 { 40 } else { p += 4 * n; hs };
        for (i, m) in masks.iter_mut().enumerate().take(n.max(if hs >= 56 { 4 } else { 0 })) {
            *m = u32le(d, at + 4 * i)?;
        }
    } else if comp != 0 && !(comp == 1 && bpp == 8) && !(comp == 2 && bpp == 4) {
        return Err(Error::Unsupported); // JPEG/PNG incorporati, Huffman 1D...
    }
    let pal: Vec<u32> = if bpp <= 8 {
        let es = if hs == 12 { 3 } else { 4 };
        let n = if used > 0 && used <= 256 { used } else { 1 << bpp };
        let t = d.get(p..p + n * es).ok_or(Error::Eof)?;
        p += n * es;
        t.chunks(es).map(|c| argb(255, c[2], c[1], c[0])).collect()
    } else {
        Vec::new()
    };
    let data = d.get(off.unwrap_or(p)..).ok_or(Error::Eof)?;
    let (wu, hu) = (w as usize, h as usize);
    let stride = (wu * bpp as usize).div_ceil(32) * 4;
    let uncompressed = comp != 1 && comp != 2;
    if uncompressed && data.len() < stride * hu {
        return Err(Error::Eof);
    }
    let mut img = Image { w, h, px: vec![0; wu * hu] };
    let row_y = |r: usize| if top_down { r } else { hu - 1 - r };
    if !uncompressed {
        // anche con i salti (escape 2) l'RLE non comprime oltre ~16000:1
        if wu * hu > (data.len() << 14) + 65536 {
            return Err(Error::Corrupt);
        }
        let idx = rle(data, wu, hu, comp == 2)?;
        for r in 0..hu {
            for x in 0..wu {
                let i = idx[r * wu + x];
                img.px[row_y(r) * wu + x] = if i == u16::MAX { 0 } else { pal.get(i as usize).copied().unwrap_or(0xFF00_0000) };
            }
        }
        return Ok(shrink(img, k));
    }
    for r in 0..hu {
        let row = &data[r * stride..r * stride + stride];
        let out = &mut img.px[row_y(r) * wu..row_y(r) * wu + wu];
        for (x, o) in out.iter_mut().enumerate() {
            *o = match bpp {
                1 | 2 | 4 | 8 => {
                    let b = bpp as usize;
                    let i = (row[x * b / 8] >> (8 - b - x * b % 8)) & ((1u16 << b) - 1) as u8;
                    pal.get(i as usize).copied().unwrap_or(0xFF00_0000)
                }
                24 => argb(255, row[3 * x + 2], row[3 * x + 1], row[3 * x]),
                16 | 32 => {
                    let v = if bpp == 16 { u16le(row, 2 * x)? as u32 } else { u32le(row, 4 * x)? };
                    argb(field(v, masks[3]), field(v, masks[0]), field(v, masks[1]), field(v, masks[2]))
                }
                _ => return Err(Error::Unsupported),
            };
        }
    }
    if ico {
        // 32 bit con alfa tutta zero: vale la maschera AND, come per le profondità minori
        if bpp == 32 && img.px.iter().all(|&p| p >> 24 == 0) || bpp < 32 {
            img.px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
            let ms = wu.div_ceil(32) * 4;
            if let Some(m) = data.get(stride * hu..stride * hu + ms * hu) {
                for r in 0..hu {
                    for x in 0..wu {
                        if m[r * ms + x / 8] >> (7 - x % 8) & 1 != 0 {
                            img.px[row_y(r) * wu + x] = 0;
                        }
                    }
                }
            }
        }
    }
    Ok(shrink(img, k))
}

/// Espande RLE8/RLE4 in indici (riga 0 = prima nel file); u16::MAX = non scritto.
fn rle(d: &[u8], w: usize, h: usize, four: bool) -> Result<Vec<u16>> {
    let mut idx = vec![u16::MAX; w * h];
    let (mut x, mut y, mut p) = (0usize, 0usize, 0usize);
    let mut put = |x: usize, y: usize, v: u8| {
        if x < w && y < h {
            idx[y * w + x] = v as u16;
        }
    };
    while p + 1 < d.len() && y < h {
        let (n, v) = (d[p] as usize, d[p + 1]);
        p += 2;
        if n > 0 {
            for k in 0..n {
                put(x + k, y, if four { if k % 2 == 0 { v >> 4 } else { v & 15 } } else { v });
            }
            x += n;
            continue;
        }
        match v {
            0 => (x, y) = (0, y + 1),
            1 => break,
            2 => {
                let s = d.get(p..p + 2).ok_or(Error::Eof)?;
                (x, y, p) = (x + s[0] as usize, y + s[1] as usize, p + 2);
            }
            n => {
                let n = n as usize;
                let bytes = if four { n.div_ceil(2) } else { n };
                let s = d.get(p..p + bytes).ok_or(Error::Eof)?;
                for k in 0..n {
                    put(x + k, y, if four { if k % 2 == 0 { s[k / 2] >> 4 } else { s[k / 2] & 15 } } else { s[k] });
                }
                x += n;
                p += bytes + bytes % 2;
            }
        }
    }
    Ok(idx)
}

/// Codifica BMP: 24 bit se tutta opaca, altrimenti 32 bit BGRA (header V4).
pub fn encode(img: &Image) -> Vec<u8> {
    let alpha = !super::opaque(img);
    let (w, h) = (img.w as usize, img.h as usize);
    let bpp = if alpha { 32 } else { 24 };
    let hs = if alpha { 108 } else { 40 };
    let stride = (w * bpp / 8 + 3) & !3;
    let off = 14 + hs;
    let size = off + stride * h;
    let mut o = Vec::with_capacity(size);
    o.extend_from_slice(b"BM");
    for v in [size as u32, 0, off as u32, hs as u32, img.w, img.h] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    o.extend_from_slice(&1u16.to_le_bytes());
    o.extend_from_slice(&(bpp as u16).to_le_bytes());
    for v in [if alpha { 3 } else { 0 }, (stride * h) as u32, 2835, 2835, 0, 0] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    if alpha {
        for v in [0xFF_0000u32, 0xFF00, 0xFF, 0xFF00_0000, 0x7352_4742] {
            o.extend_from_slice(&v.to_le_bytes());
        }
        o.resize(off, 0); // endpoint e gamma inutilizzati con sRGB
    }
    for row in img.px.chunks(w).rev() {
        let s = o.len();
        for &p in row {
            let b = p.to_le_bytes();
            o.extend_from_slice(&b[..bpp / 8]);
        }
        o.resize(s + stride, 0);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::decode;
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn roundtrip() {
        for alpha in [false, true] {
            for (w, h) in [(1, 1), (3, 5), (33, 7)] {
                let img = pattern(w, h, alpha);
                assert_eq!(decode(&encode(&img)).unwrap(), img);
            }
        }
    }

    #[test]
    fn reference_files() {
        let all = [
            fixture!("bmp1.bmp"),
            fixture!("bmp4.bmp"),
            fixture!("bmp4_rle.bmp"),
            fixture!("bmp8.bmp"),
            fixture!("bmp8_rle.bmp"),
            fixture!("bmp15.bmp"),
            fixture!("bmp16.bmp"),
            fixture!("bmp24.bmp"),
            fixture!("bmp32.bmp"),
            fixture!("bmp32_ff.bmp"),
        ];
        for (i, (f, want)) in all.iter().enumerate() {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0, "fixture {i}");
        }
    }

    #[test]
    fn truncated() {
        let (f, _) = fixture!("bmp24.bmp");
        assert_eq!(decode(&f[..f.len() - 10]), Err(Error::Eof));
    }
}
