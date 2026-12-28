//! ICO/CUR: sceglie l'immagine più grande (e più profonda); voci PNG o DIB con
//! maschera AND. La codifica scrive una sola voce PNG (fino a 256×256).
use super::{bmp, png, u16le, u32le, Room};
use crate::{Error, Image, Result};
use alloc::vec::Vec;

/// L'immagine più grande (e più profonda): misura scritta nell'indice e dati.
pub(crate) fn best(b: &[u8]) -> Result<((u32, u32), &[u8])> {
    if u16le(b, 0)? != 0 || !matches!(u16le(b, 2)?, 1 | 2) {
        return Err(Error::Format);
    }
    let mut best: Option<((u32, u16), (u32, u32), &[u8])> = None;
    for i in 0..u16le(b, 4)? as usize {
        let e = 6 + 16 * i;
        let dim = |v: u8| if v == 0 { 256 } else { v as u32 };
        let wh = b.get(e..e + 2).ok_or(Error::Eof)?;
        let (w, h) = (dim(wh[0]), dim(wh[1]));
        let key = (w * h, u16le(b, e + 6)?);
        let (size, off) = (u32le(b, e + 8)? as usize, u32le(b, e + 12)? as usize);
        let Some(d) = b.get(off..off.saturating_add(size)) else { continue };
        if best.is_none_or(|(k, ..)| key > k) {
            best = Some((key, (w, h), d));
        }
    }
    best.map(|(_, s, d)| (s, d)).ok_or(Error::Corrupt)
}

pub(crate) fn decode(b: &[u8], room: Room) -> Result<Image> {
    let (_, d) = best(b)?;
    if d.starts_with(b"\x89PNG") {
        png::decode(d, room)
    } else {
        bmp::dib(d, None, true, room)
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
    use crate::image::decode;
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
