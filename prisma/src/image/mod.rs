//! Codec immagine: riconoscimento dai magic byte, decodifica e codifica.
//! PNG, GIF (anche animato), BMP, QOI, TGA, PNM/PAM, WebP lossless, ICO, JPEG.
//! Le operazioni di fotoritocco stanno in `ops`.
/// Nei test: (byte del file, fotogrammi attesi) da `tests/data/`.
#[cfg(test)]
macro_rules! fixture {
    ($f:literal) => {
        (
            &include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/", $f))[..],
            crate::image::testutil::expected(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/", $f, ".rgba"))),
        )
    };
}

pub mod bmp;
pub mod gif;
pub mod ico;
pub mod jpeg;
pub mod ops;
pub mod png;
pub mod pnm;
pub mod qoi;
pub mod quant;
pub mod tga;
pub mod webp;
pub mod zlib;

use crate::{Error, Image, Result};
use alloc::{vec, vec::Vec};

/// Formati immagine noti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Bmp,
    Qoi,
    Tga,
    /// PPM binario (P6), RGB.
    Ppm,
    /// PGM binario (P5), grigi.
    Pgm,
    /// PAM (P7), RGBA.
    Pam,
    WebP,
    Ico,
}

/// Fotogramma di un'animazione: immagine intera della tela e durata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub img: Image,
    pub delay_ms: u32,
}

/// Riconosce il formato dai primi byte. TGA non ha magic: si prova per ultimo.
pub fn sniff(b: &[u8]) -> Option<Format> {
    let f = match b {
        [0x89, b'P', b'N', b'G', ..] => Format::Png,
        [0xFF, 0xD8, 0xFF, ..] => Format::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => Format::Gif,
        [b'B', b'M', ..] => Format::Bmp,
        [b'q', b'o', b'i', b'f', ..] => Format::Qoi,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Format::WebP,
        [0, 0, 1 | 2, 0, n, ..] if *n > 0 => Format::Ico,
        [b'P', b'7', ..] => Format::Pam,
        [b'P', b'2' | b'5', ..] => Format::Pgm,
        [b'P', b'1' | b'3' | b'4' | b'6', ..] => Format::Ppm,
        _ if tga::probe(b) => Format::Tga,
        _ => return None,
    };
    Some(f)
}

/// Decodifica un'immagine di qualunque formato noto (il primo fotogramma se animata).
pub fn decode(b: &[u8]) -> Result<Image> {
    match sniff(b).ok_or(Error::Format)? {
        Format::Png => png::decode(b),
        Format::Jpeg => jpeg::decode(b),
        Format::Gif => gif::decode(b),
        Format::Bmp => bmp::decode(b),
        Format::Qoi => qoi::decode(b),
        Format::Tga => tga::decode(b),
        Format::Ppm | Format::Pgm | Format::Pam => pnm::decode(b),
        Format::WebP => webp::decode(b),
        Format::Ico => ico::decode(b),
    }
}

/// Decodifica tutti i fotogrammi (GIF, APNG e WebP animati); per gli altri formati uno solo.
pub fn decode_frames(b: &[u8]) -> Result<Vec<Frame>> {
    match sniff(b) {
        Some(Format::Gif) => gif::decode_frames(b),
        Some(Format::Png) => png::decode_frames(b),
        Some(Format::WebP) => webp::decode_frames(b),
        _ => Ok(vec![Frame { img: decode(b)?, delay_ms: 0 }]),
    }
}

/// Codifica. `quality` 0..=100: qualità per JPEG, sforzo di compressione per PNG,
/// retinatura (>0) per GIF; ignorata altrove.
pub fn encode(img: &Image, f: Format, quality: u8) -> Result<Vec<u8>> {
    if img.px.len() != (img.w as usize) * (img.h as usize) || img.px.is_empty() {
        return Err(Error::Corrupt);
    }
    match f {
        Format::Png => Ok(png::encode(img, quality)),
        Format::Jpeg => jpeg::encode(img, quality),
        Format::Gif => gif::encode(img, quality),
        Format::Bmp => Ok(bmp::encode(img)),
        Format::Qoi => qoi::encode(img),
        Format::Tga => tga::encode(img),
        Format::Ppm | Format::Pgm | Format::Pam => Ok(pnm::encode(img, f)),
        Format::Ico => ico::encode(img),
        Format::WebP => Err(Error::Unsupported),
    }
}

/// Codifica un'animazione (GIF e APNG).
pub fn encode_frames(frames: &[Frame], f: Format, quality: u8) -> Result<Vec<u8>> {
    match f {
        Format::Gif => gif::encode_frames(frames, quality),
        Format::Png => png::encode_frames(frames, quality),
        _ => Err(Error::Unsupported),
    }
}

// ---------------------------------------------------------------- utilità comuni

#[inline]
pub(crate) fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

#[inline]
pub(crate) fn u16le(b: &[u8], i: usize) -> Result<u16> {
    b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or(Error::Eof)
}

#[inline]
pub(crate) fn u32le(b: &[u8], i: usize) -> Result<u32> {
    b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or(Error::Eof)
}

#[inline]
pub(crate) fn u32be(b: &[u8], i: usize) -> Result<u32> {
    b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])).ok_or(Error::Eof)
}

/// Pixel massimi per immagine, e in totale per un'animazione (256 MB): il desk gira
/// nel kernel, un file ostile non deve poterlo affamare.
pub(crate) const MAX_PX: u64 = 1 << 26;

/// Limite di sicurezza sulle dimensioni (evita allocazioni assurde da file ostili).
pub(crate) fn check_dims(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(Error::Corrupt);
    }
    if w as u64 * h as u64 > MAX_PX {
        return Err(Error::Unsupported);
    }
    Ok(())
}

/// Ogni fotogramma è una copia della tela: `n` fotogrammi w×h più la tela stessa
/// devono stare in `MAX_PX`.
pub(crate) fn check_frames(n: usize, w: u32, h: u32) -> Result<()> {
    if (n as u64 + 1) * w as u64 * h as u64 > MAX_PX { Err(Error::Unsupported) } else { Ok(()) }
}

/// Vero se tutti i pixel sono opachi.
pub(crate) fn opaque(img: &Image) -> bool {
    img.px.iter().all(|&p| p >> 24 == 0xFF)
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::Frame;
    use crate::Image;
    use alloc::vec::Vec;

    /// Legge un `.rgba` di gen_image.py: w, h, n, poi n × (ritardo, RGBA).
    pub fn expected(b: &[u8]) -> Vec<Frame> {
        let r = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let (w, h, n) = (r(0), r(4), r(8) as usize);
        let sz = (w * h * 4) as usize;
        (0..n)
            .map(|k| {
                let o = 12 + k * (sz + 4);
                let px = b[o + 4..o + 4 + sz].chunks(4).map(|c| super::argb(c[3], c[0], c[1], c[2])).collect();
                Frame { img: Image { w, h, px }, delay_ms: r(o) }
            })
            .collect()
    }

    /// Immagine di prova con sfumature, bordi netti e alfa variabile.
    pub fn pattern(w: u32, h: u32, alpha: bool) -> Image {
        let mut px = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = x * 255 / (w - 1).max(1);
                let g = y * 255 / (h - 1).max(1);
                let b = if (x / 4 + y / 4) % 2 == 0 { 40 } else { 200 };
                let a = if alpha { (x + y) * 255 / (w + h) } else { 255 };
                px.push(a << 24 | r << 16 | g << 8 | b);
            }
        }
        Image { w, h, px }
    }

    /// Massima differenza per canale tra due immagini delle stesse dimensioni.
    pub fn maxdiff(a: &Image, b: &Image) -> u32 {
        assert_eq!((a.w, a.h), (b.w, b.h));
        a.px.iter()
            .zip(&b.px)
            .map(|(&p, &q)| (0..4).map(|s| ((p >> (s * 8)) & 255).abs_diff((q >> (s * 8)) & 255)).max().unwrap())
            .max()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffing() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n"), Some(Format::Png));
        assert_eq!(sniff(b"GIF89a"), Some(Format::Gif));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8L"), Some(Format::WebP));
        assert_eq!(sniff(b"P6\n1 1\n255\n"), Some(Format::Ppm));
        assert_eq!(sniff(b"hello"), None);
    }

    #[test]
    fn roundtrip_all_lossless() {
        let img = testutil::pattern(37, 23, true);
        for f in [Format::Png, Format::Bmp, Format::Qoi, Format::Tga, Format::Pam, Format::Ico] {
            let e = encode(&img, f, 80).unwrap();
            assert_eq!(sniff(&e), Some(f), "{f:?}");
            assert_eq!(decode(&e).unwrap(), img, "{f:?}");
        }
        let op = testutil::pattern(37, 23, false);
        let e = encode(&op, Format::Ppm, 0).unwrap();
        assert_eq!(decode(&e).unwrap(), op);
    }

    /// `PRISMA_DUMP=dir cargo test -- --ignored dump`: scrive file da verificare con
    /// decodificatori esterni (tests/data/check_image.py).
    #[test]
    #[ignore]
    fn dump() {
        extern crate std;
        let dir = std::env::var("PRISMA_DUMP").unwrap();
        let img = testutil::pattern(97, 61, true);
        let op = testutil::pattern(97, 61, false);
        for (name, im, f, q) in [
            ("rgba.png", &img, Format::Png, 90),
            ("rgb.png", &op, Format::Png, 10),
            ("rgba.bmp", &img, Format::Bmp, 0),
            ("rgb.bmp", &op, Format::Bmp, 0),
            ("rgba.tga", &img, Format::Tga, 0),
            ("rgba.qoi", &img, Format::Qoi, 0),
            ("rgba.ico", &img, Format::Ico, 0),
            ("rgb.ppm", &op, Format::Ppm, 0),
            ("rgb.pgm", &op, Format::Pgm, 0),
            ("rgba.gif", &img, Format::Gif, 80),
            ("rgb.gif", &op, Format::Gif, 0),
        ] {
            std::fs::write(alloc::format!("{dir}/{name}"), encode(im, f, q).unwrap()).unwrap();
            std::fs::write(alloc::format!("{dir}/{name}.raw"), im.px.iter().flat_map(|p| p.to_be_bytes()).collect::<Vec<u8>>()).unwrap();
        }
        let frames: Vec<Frame> = (0..3u32)
            .map(|k| Frame { img: ops::crop(&testutil::pattern(97 + k * 9, 61, k == 1), k * 9, 0, 97, 61), delay_ms: 100 * (k + 1) })
            .collect();
        for (name, f) in [("anim.png", Format::Png), ("anim.gif", Format::Gif)] {
            std::fs::write(alloc::format!("{dir}/{name}"), encode_frames(&frames, f, 50).unwrap()).unwrap();
            for (k, fr) in frames.iter().enumerate() {
                let raw: Vec<u8> = fr.img.px.iter().flat_map(|p| p.to_be_bytes()).collect();
                std::fs::write(alloc::format!("{dir}/{name}.{k}.raw"), raw).unwrap();
            }
        }
        // operazioni sulla foto di prova, da confrontare a occhio o con PIL
        let photo = decode(fixture!("webp_photo.webp").0).unwrap();
        let mut outs = alloc::vec![
            ("ops_lanczos.png", ops::resize(&photo, 37, 23, ops::Filter::Lanczos3)),
            ("ops_bilinear.png", ops::resize(&photo, 37, 23, ops::Filter::Bilinear)),
            ("ops_up.png", ops::resize(&photo, 300, 200, ops::Filter::Lanczos3)),
            ("ops_rot.png", ops::rotate(&photo, 20.0)),
            ("ops_straight.png", ops::straighten(&photo, 5.0)),
        ];
        for (n, p) in [("ops_noir.png", ops::Preset::Noir), ("ops_vintage.png", ops::Preset::Vintage), ("ops_portra.png", ops::Preset::Portra)] {
            let mut x = photo.clone();
            ops::preset(&mut x, p);
            outs.push((n, x));
        }
        let mut x = photo.clone();
        ops::gaussian_blur(&mut x, 4.0);
        outs.push(("ops_blur.png", x));
        for (n, im) in outs {
            std::fs::write(alloc::format!("{dir}/{n}"), encode(&im, Format::Png, 50).unwrap()).unwrap();
        }
        std::fs::write(alloc::format!("{dir}/big.png"), encode(&testutil::pattern(1500, 1000, false), Format::Png, 60).unwrap()).unwrap();
    }

    /// `PRISMA_BENCH=file cargo test --release -- --ignored bench --nocapture`:
    /// tempi di decodifica e di codifica PNG/GIF/QOI di un file.
    #[test]
    #[ignore]
    fn bench() {
        extern crate std;
        use std::time::Instant;
        let b = std::fs::read(std::env::var("PRISMA_BENCH").unwrap()).unwrap();
        let t = Instant::now();
        let img = decode(&b).unwrap();
        std::println!("decode {}x{} {:?}", img.w, img.h, t.elapsed());
        for (f, q) in [(Format::Png, 0), (Format::Png, 50), (Format::Png, 100), (Format::Gif, 80), (Format::Qoi, 0)] {
            let t = Instant::now();
            let e = encode(&img, f, q).unwrap();
            let te = t.elapsed();
            let t = Instant::now();
            decode(&e).unwrap();
            std::println!("{f:?} q{q}: {} byte, enc {te:?}, dec {:?}", e.len(), t.elapsed());
        }
        let t = Instant::now();
        let _ = ops::resize(&img, img.w / 3, img.h / 3, ops::Filter::Lanczos3);
        std::println!("lanczos 1/3 {:?}", t.elapsed());
        let mut x = img.clone();
        let t = Instant::now();
        ops::gaussian_blur(&mut x, 8.0);
        std::println!("gauss 8 {:?}", t.elapsed());
        let t = Instant::now();
        ops::adjust(&mut x, &ops::Adjust { exposure: 0.5, contrast: 0.2, shadows: 0.3, vibrance: 0.2, ..Default::default() });
        std::println!("adjust {:?}", t.elapsed());
    }
}
