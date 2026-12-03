//! ICO/CUR: sceglie l'immagine più grande (e più profonda); voci PNG o DIB con
//! maschera AND. La codifica scrive una sola voce PNG (fino a 256×256).
use super::{bmp, png, u16le, u32le};
use crate::{Error, Image, Result};
use alloc::vec::Vec;

pub fn decode(b: &[u8]) -> Result<Image> {
    if u16le(b, 0)? != 0 || !matches!(u16le(b, 2)?, 1 | 2) {
        return Err(Error::Format);
    }
    let n = u16le(b, 4)? as usize;
    let mut best: Option<(u32, u16, &[u8])> = None;
    for i in 0..n {
        let e = 6 + 16 * i;
        let dim = |v: u8| if v == 0 { 256 } else { v as u32 };
        let wh = b.get(e..e + 2).ok_or(Error::Eof)?;
        let (w, h) = (dim(wh[0]), dim(wh[1]));
        let bpp = u16le(b, e + 6)?;
        let (size, off) = (u32le(b, e + 8)? as usize, u32le(b, e + 12)? as usize);
        let Some(d) = b.get(off..off.saturating_add(size)) else { continue };
        if best.map_or(true, |(a, bb, _)| (w * h, bpp) > (a, bb)) {
            best = Some((w * h, bpp, d));
        }
    }
    let (_, _, d) = best.ok_or(Error::Corrupt)?;
    if d.starts_with(b"\x89PNG") {
        png::decode(d)
    } else {
        bmp::dib(d, None, true)
    }
}

/// Icona con una sola immagine PNG.
pub fn encode(img: &Image) -> Result<Vec<u8>> {
    if img.w > 256 || img.h > 256 {
        return Err(Error::Unsupported);
    }
    let p = png::encode(img, 90);
    let mut o = Vec::with_capacity(22 + p.len());
    o.extend_from_slice(&[0, 0, 1, 0, 1, 0, img.w as u8, img.h as u8, 0, 0, 1, 0, 32, 0]);
    o.extend_from_slice(&(p.len() as u32).to_le_bytes());
    o.extend_from_slice(&22u32.to_le_bytes());
    o.extend_from_slice(&p);
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn roundtrip() {
        let img = pattern(256, 20, true);
        assert_eq!(decode(&encode(&img).unwrap()).unwrap(), img);
        assert!(encode(&pattern(257, 1, false)).is_err());
    }

    #[test]
    fn reference_files() {
        for (f, want) in [fixture!("ico_png.ico"), fixture!("ico_bmp.ico"), fixture!("ico_im.ico")] {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0);
        }
    }
}
