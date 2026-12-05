//! TGA (Truevision): tipi 1/2/3 e versioni RLE 9/10/11, 8/15/16/24/32 bit,
//! palette, tutte le origini. Scrive RLE 24/32 bit con piè di pagina TGA 2.0.
use super::{argb, check_dims, u16le};
use crate::{Error, Image, Result};
use alloc::{vec, vec::Vec};

/// TGA non ha magic: controlla che l'header sia plausibile.
pub fn probe(b: &[u8]) -> bool {
    if b.len() < 18 {
        return false;
    }
    let (cmt, ty, bpp, ces) = (b[1], b[2], b[16], b[7]);
    let w = u16::from_le_bytes([b[12], b[13]]);
    let h = u16::from_le_bytes([b[14], b[15]]);
    let mapped = ty & 7 == 1;
    w > 0
        && h > 0
        && b[17] & 0xC0 == 0
        && matches!(ty, 1 | 2 | 3 | 9 | 10 | 11)
        && (cmt == 1) == mapped
        && (if mapped { bpp == 8 && matches!(ces, 15 | 16 | 24 | 32) } else { matches!(bpp, 8 | 15 | 16 | 24 | 32) })
}

fn color(p: &[u8], bpp: u8, alpha_bits: u8) -> u32 {
    match bpp {
        8 => argb(255, p[0], p[0], p[0]),
        15 | 16 => {
            let v = u16::from_le_bytes([p[0], p[1]]) as u32;
            let c = |s: u32| (((v >> s) & 31) * 255 / 31) as u8;
            let a = if bpp == 16 && alpha_bits == 1 && v & 0x8000 == 0 { 0 } else { 255 };
            argb(a, c(10), c(5), c(0))
        }
        24 => argb(255, p[2], p[1], p[0]),
        _ => argb(p[3], p[2], p[1], p[0]),
    }
}

pub fn decode(b: &[u8]) -> Result<Image> {
    if !probe(b) {
        return Err(Error::Format);
    }
    let (ty, bpp, desc) = (b[2], b[16], b[17]);
    let (cm_first, cm_len, ces) = (u16le(b, 3)? as usize, u16le(b, 5)? as usize, b[7]);
    let (w, h) = (u16le(b, 12)? as u32, u16le(b, 14)? as u32);
    check_dims(w, h)?;
    let mut p = 18 + b[0] as usize;
    let mut pal = Vec::new();
    if b[1] == 1 {
        let es = (ces as usize).div_ceil(8);
        let t = b.get(p..p + es * cm_len).ok_or(Error::Eof)?;
        p += es * cm_len;
        pal = t.chunks(es).map(|c| color(c, ces, 1)).collect();
    }
    let ps = (bpp as usize).div_ceil(8);
    let n = (w * h) as usize;
    // pixel grezzi (dopo l'eventuale RLE) in ordine di file
    let rle;
    let raw: &[u8] = if ty >= 9 {
        // un pacchetto RLE di 1 + ps byte vale al più 128 pixel
        let mut v = Vec::with_capacity((n * ps).min(b.len() * 128));
        while v.len() < n * ps {
            let c = *b.get(p).ok_or(Error::Eof)?;
            let k = (c & 127) as usize + 1;
            p += 1;
            if c & 128 != 0 {
                let px = b.get(p..p + ps).ok_or(Error::Eof)?;
                for _ in 0..k {
                    v.extend_from_slice(px);
                }
                p += ps;
            } else {
                v.extend_from_slice(b.get(p..p + k * ps).ok_or(Error::Eof)?);
                p += k * ps;
            }
        }
        v.truncate(n * ps);
        rle = v;
        &rle
    } else {
        b.get(p..p + n * ps).ok_or(Error::Eof)?
    };
    let (wu, hu) = (w as usize, h as usize);
    let mut px = vec![0u32; n];
    for (i, c) in raw.chunks(ps).enumerate() {
        let (mut x, mut y) = (i % wu, i / wu);
        if desc & 0x20 == 0 {
            y = hu - 1 - y;
        }
        if desc & 0x10 != 0 {
            x = wu - 1 - x;
        }
        px[y * wu + x] = if ty & 7 == 1 {
            let k = (c[0] as usize).checked_sub(cm_first).ok_or(Error::Corrupt)?;
            *pal.get(k).ok_or(Error::Corrupt)?
        } else {
            color(c, bpp, desc & 15)
        };
    }
    Ok(Image { w, h, px })
}

/// Codifica TGA RLE (tipo 10), origine in alto, 24 bit o 32 se c'è trasparenza.
pub fn encode(img: &Image) -> Result<Vec<u8>> {
    if img.w > 65535 || img.h > 65535 {
        return Err(Error::Unsupported);
    }
    let alpha = !super::opaque(img);
    let ps = if alpha { 4 } else { 3 };
    let mut o = vec![0u8, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    o.extend_from_slice(&(img.w as u16).to_le_bytes());
    o.extend_from_slice(&(img.h as u16).to_le_bytes());
    o.extend_from_slice(&[ps as u8 * 8, 0x20 | if alpha { 8 } else { 0 }]);
    for row in img.px.chunks(img.w as usize) {
        let mut i = 0;
        while i < row.len() {
            let run = row[i..].iter().take(128).take_while(|&&p| p == row[i]).count();
            if run >= 2 {
                o.push(0x80 | (run - 1) as u8);
                o.extend_from_slice(&row[i].to_le_bytes()[..ps]);
                i += run;
                continue;
            }
            // letterali fino a una ripetizione
            let mut j = i + 1;
            while j < row.len() && j - i < 128 && (j + 1 >= row.len() || row[j] != row[j + 1]) {
                j += 1;
            }
            o.push((j - i - 1) as u8);
            for p in &row[i..j] {
                o.extend_from_slice(&p.to_le_bytes()[..ps]);
            }
            i = j;
        }
    }
    o.extend_from_slice(&[0; 8]);
    o.extend_from_slice(b"TRUEVISION-XFILE.\0");
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn roundtrip() {
        for alpha in [false, true] {
            let img = pattern(300, 7, alpha);
            assert_eq!(decode(&encode(&img).unwrap()).unwrap(), img);
        }
        let flat = Image::new(200, 3);
        assert!(encode(&flat).unwrap().len() < 80);
    }

    #[test]
    fn reference_files() {
        let all = [
            fixture!("tga32.tga"),
            fixture!("tga32_rle.tga"),
            fixture!("tga24_ff.tga"),
            fixture!("tga16_ff.tga"),
            fixture!("tga_gray_rle.tga"),
            fixture!("tga_pal.tga"),
        ];
        for (i, (f, want)) in all.iter().enumerate() {
            assert!(probe(f));
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0, "fixture {i}");
        }
    }
}
