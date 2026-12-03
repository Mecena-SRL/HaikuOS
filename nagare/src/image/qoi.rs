//! QOI (Quite OK Image), specifica 1.0.
use super::{check_dims, u32be};
use crate::{Error, Image, Result};
use alloc::vec::Vec;

#[inline]
fn hash(p: [u8; 4]) -> usize {
    (p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7 + p[3] as usize * 11) % 64
}

#[inline]
fn rgba(p: u32) -> [u8; 4] {
    [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]
}

pub fn decode(b: &[u8]) -> Result<Image> {
    if b.get(..4) != Some(b"qoif") {
        return Err(Error::Format);
    }
    let (w, h) = (u32be(b, 4)?, u32be(b, 8)?);
    check_dims(w, h)?;
    let n = (w * h) as usize;
    // un byte di QOI_OP_RUN vale al più 62 pixel
    let mut px = Vec::with_capacity(n.min(b.len() * 62));
    let mut seen = [[0u8; 4]; 64];
    let mut p = [0u8, 0, 0, 255];
    let mut i = 14;
    while px.len() < n {
        let c = *b.get(i).ok_or(Error::Eof)?;
        i += 1;
        let mut run = 1;
        match c {
            0xFE | 0xFF => {
                let k = if c == 0xFE { 3 } else { 4 };
                p[..k].copy_from_slice(b.get(i..i + k).ok_or(Error::Eof)?);
                i += k;
            }
            _ => match c >> 6 {
                0 => p = seen[c as usize],
                1 => {
                    for (k, s) in [4, 2, 0].into_iter().enumerate() {
                        p[k] = p[k].wrapping_add((c >> s) & 3).wrapping_sub(2);
                    }
                }
                2 => {
                    let d = *b.get(i).ok_or(Error::Eof)?;
                    i += 1;
                    let dg = (c & 63).wrapping_sub(32);
                    p[0] = p[0].wrapping_add(dg.wrapping_sub(8).wrapping_add(d >> 4));
                    p[1] = p[1].wrapping_add(dg);
                    p[2] = p[2].wrapping_add(dg.wrapping_sub(8).wrapping_add(d & 15));
                }
                _ => run = (c & 63) as usize + 1,
            },
        }
        seen[hash(p)] = p;
        let v = super::argb(p[3], p[0], p[1], p[2]);
        px.extend(core::iter::repeat_n(v, run.min(n - px.len())));
    }
    Ok(Image { w, h, px })
}

pub fn encode(img: &Image) -> Result<Vec<u8>> {
    let mut o = Vec::with_capacity(img.px.len() * 2 + 22);
    o.extend_from_slice(b"qoif");
    o.extend_from_slice(&img.w.to_be_bytes());
    o.extend_from_slice(&img.h.to_be_bytes());
    o.extend_from_slice(&[if super::opaque(img) { 3 } else { 4 }, 0]);
    let mut seen = [[0u8; 4]; 64];
    let mut prev = [0u8, 0, 0, 255];
    let mut run = 0u8;
    for (k, &px) in img.px.iter().enumerate() {
        let p = rgba(px);
        if p == prev {
            run += 1;
            if run == 62 || k + 1 == img.px.len() {
                o.push(0xC0 | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            o.push(0xC0 | (run - 1));
            run = 0;
        }
        let h = hash(p);
        if seen[h] == p {
            o.push(h as u8);
        } else {
            seen[h] = p;
            if p[3] != prev[3] {
                o.push(0xFF);
                o.extend_from_slice(&p);
            } else {
                let d = |k: usize| p[k].wrapping_sub(prev[k]) as i8;
                let (dr, dg, db) = (d(0), d(1), d(2));
                let (rg, bg) = (dr.wrapping_sub(dg), db.wrapping_sub(dg));
                if (-2..2).contains(&dr) && (-2..2).contains(&dg) && (-2..2).contains(&db) {
                    o.push(0x40 | ((dr + 2) as u8) << 4 | ((dg + 2) as u8) << 2 | (db + 2) as u8);
                } else if (-32..32).contains(&dg) && (-8..8).contains(&rg) && (-8..8).contains(&bg) {
                    o.push(0x80 | (dg + 32) as u8);
                    o.push(((rg + 8) as u8) << 4 | (bg + 8) as u8);
                } else {
                    o.push(0xFE);
                    o.extend_from_slice(&p[..3]);
                }
            }
        }
        prev = p;
    }
    o.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::pattern;

    #[test]
    fn roundtrip() {
        for alpha in [false, true] {
            let img = pattern(50, 40, alpha);
            assert_eq!(decode(&encode(&img).unwrap()).unwrap(), img);
        }
        let flat = Image { w: 300, h: 1, px: alloc::vec![0xFF10_2030; 300] };
        let e = encode(&flat).unwrap();
        assert!(e.len() < 40);
        assert_eq!(decode(&e).unwrap(), flat);
    }

    #[test]
    fn reference_files() {
        for (f, want) in [fixture!("qoi_rgba.qoi"), fixture!("qoi_photo.qoi")] {
            assert_eq!(decode(f).unwrap(), want[0].img);
        }
    }
}
