//! Codec immagine: riconoscimento dai magic byte, decodifica e codifica.
//! PNG, GIF e WebP (anche animati), BMP, QOI, TGA, PNM/PAM, ICO, JPEG.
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
pub mod exr;
pub mod jpeg;
pub mod ops;
pub mod png;
pub mod pnm;
pub mod qoi;
pub mod quant;
mod reel;
pub mod tga;
pub mod webp;
pub mod zlib;

pub use reel::Reel;

use crate::{mem::Free, Error, Image, Result};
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
    decode_within(b, Room { bytes: Free::default().share(1) as u64, ..Room::WHOLE })
}

/// Come `decode`, ma dimezzata per lato quante volte serve per stare in `room`.
pub fn decode_within(b: &[u8], room: Room) -> Result<Image> {
    match sniff(b).ok_or(Error::Format)? {
        Format::Png => png::decode(b, room),
        Format::Jpeg => jpeg::decode(b, room),
        Format::Gif => Reel::first(b, room),
        Format::WebP => webp::decode(b, room),
        Format::Bmp => bmp::decode(b, room),
        Format::Ico => ico::decode(b, room),
        f => {
            let k = match size(b) {
                Some((w, h)) => room.fit(w, h, |_, px| 4 * (w as u64 * h as u64 + px))?,
                None => 0,
            };
            Ok(shrink(match f {
                Format::Qoi => qoi::decode(b),
                Format::Tga => tga::decode(b),
                _ => pnm::decode(b),
            }?, k))
        }
    }
}

/// Larghezza e altezza scritte in testa al file, senza decodificarlo.
pub fn size(b: &[u8]) -> Option<(u32, u32)> {
    let be = |k: usize| u32be(b, k).unwrap_or(0);
    let le = |k: usize| u32le(b, k).unwrap_or(0);
    let (w, h) = match sniff(b)? {
        Format::Png => (be(16), be(20)),
        Format::Qoi => (be(4), be(8)),
        Format::Gif => (le(6) & 0xFFFF, le(8) & 0xFFFF),
        Format::Bmp if le(14) == 12 => (le(18) & 0xFFFF, le(20) & 0xFFFF),
        Format::Bmp => (le(18), (le(22) as i32).unsigned_abs()),
        Format::Jpeg => jpeg::size(b)?,
        Format::Tga => (le(12) & 0xFFFF, le(14) & 0xFFFF),
        Format::Ppm | Format::Pgm | Format::Pam => pnm::dims(b)?,
        Format::WebP => match b.get(12..16)? {
            b"VP8L" => ((le(21) & 0x3FFF) + 1, (le(21) >> 14 & 0x3FFF) + 1),
            b"VP8X" => ((le(24) & 0xFF_FFFF) + 1, (le(27) & 0xFF_FFFF) + 1),
            b"VP8 " => (le(26) & 0x3FFF, le(28) & 0x3FFF),
            _ => return None,
        },
        Format::Ico => ico::best(b).ok()?.0,
    };
    (w > 0 && h > 0).then_some((w, h))
}

/// Decodifica tutti i fotogrammi (GIF, APNG e WebP animati); per gli altri formati uno solo.
pub fn decode_frames(b: &[u8]) -> Result<Vec<Frame>> {
    let Ok(mut r) = Reel::open(b) else {
        return Ok(vec![Frame { img: decode(b)?, delay_ms: 0 }]);
    };
    let mut out = Vec::new();
    while let Some(delay_ms) = r.next(b)? {
        // ogni fotogramma è una copia della tela: con la tela stessa devono stare in `MAX_PX`
        if (out.len() as u64 + 2) * r.img.w as u64 * r.img.h as u64 > MAX_PX {
            return Err(Error::Unsupported);
        }
        Free::default().need(4 * r.img.px.len())?;
        out.push(Frame { img: r.img.clone(), delay_ms });
    }
    if out.is_empty() { Err(Error::Corrupt) } else { Ok(out) }
}

/// Quanto può prendere chi legge un'immagine.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// Quante volte la si può dimezzare per lato: almeno e al più.
    pub half: (u32, u32),
    /// Pixel da restituire.
    pub px: u64,
    /// Byte presi nel momento peggiore, pixel compresi.
    pub bytes: u64,
}

impl Room {
    /// L'immagine com'è.
    pub const WHOLE: Room = Room { half: (0, 0), px: MAX_PX, bytes: u64::MAX };
    /// Più di così non si dimezza: le somme di `Shrink` non traboccano.
    pub const HALVES: u32 = 8;

    /// Quante volte dimezzare un'immagine `w`×`h`; `cost`: i byte che prende, date le volte e i pixel che escono.
    pub(crate) fn fit(self, w: u32, h: u32, cost: impl Fn(u32, u64) -> u64) -> Result<u32> {
        // chi può ridurre legge anche foto più grandi di `MAX_PX`, ma il tempo ha un tetto lo stesso
        let most = if self.half.1 > 0 { 2 * MAX_PX } else { MAX_PX };
        if w == 0 || h == 0 || w as u64 * h as u64 > most {
            return Err(if w == 0 || h == 0 { Error::Corrupt } else { Error::Unsupported });
        }
        (self.half.0.min(Room::HALVES)..=self.half.1.min(Room::HALVES))
            .find(|&k| {
                let px = w.div_ceil(1 << k) as u64 * h.div_ceil(1 << k) as u64;
                px <= self.px && cost(k, px) <= self.bytes
            })
            .ok_or(Error::Unsupported)
    }
}

/// Un'immagine che arriva una riga per volta ed esce dimezzata `k` volte per lato: media d'area, coi colori
/// pesati dall'alfa.
pub(crate) struct Shrink {
    k: u32,
    w: u32,
    /// Righe già sommate in `acc`: alfa, rosso, verde e blu di ogni pixel che esce.
    n: u32,
    acc: Vec<[u32; 4]>,
    img: Image,
}

impl Shrink {
    pub fn new(w: u32, h: u32, k: u32) -> Shrink {
        let (sw, sh) = (w.div_ceil(1 << k), h.div_ceil(1 << k));
        let px = Vec::with_capacity(sw as usize * sh as usize);
        Shrink { k, w, n: 0, acc: vec![[0; 4]; if k > 0 { sw as usize } else { 0 }], img: Image { w: sw, h: sh, px } }
    }

    pub fn row(&mut self, row: &[u32]) {
        if self.k == 0 {
            return self.img.px.extend_from_slice(row);
        }
        for (s, c) in self.acc.iter_mut().zip(row.chunks(1 << self.k)) {
            for p in c {
                let a = p >> 24;
                *s = [s[0] + a, s[1] + (p >> 16 & 255) * a, s[2] + (p >> 8 & 255) * a, s[3] + (p & 255) * a];
            }
        }
        self.n += 1;
        if self.n >> self.k > 0 {
            self.flush();
        }
    }

    /// Per chi non va una riga per volta: si tiene un pixel ogni tanti, senza medie.
    pub fn dot(&mut self, x: usize, y: usize, p: u32) {
        if (x | y) & ((1 << self.k) - 1) == 0 {
            self.img.px.resize(self.img.w as usize * self.img.h as usize, 0);
            self.img.px[(y >> self.k) * self.img.w as usize + (x >> self.k)] = p;
        }
    }

    fn flush(&mut self) {
        for (i, s) in (0..).zip(&mut self.acc) {
            // l'ultima colonna e l'ultima riga possono essere più strette
            let n = (self.w - (i << self.k)).min(1 << self.k) * self.n;
            let [a, r, g, b] = core::mem::take(s);
            let c = |v: u32| if a == 0 { 0 } else { ((v + a / 2) / a) as u8 };
            self.img.px.push(argb(((a + n / 2) / n) as u8, c(r), c(g), c(b)));
        }
        self.n = 0;
    }

    pub fn done(mut self) -> Image {
        if self.n > 0 {
            self.flush();
        }
        self.img
    }
}

/// `img` dimezzata `k` volte per lato.
pub(crate) fn shrink(img: Image, k: u32) -> Image {
    if k == 0 {
        return img;
    }
    let mut s = Shrink::new(img.w, img.h, k);
    img.px.chunks(img.w.max(1) as usize).for_each(|r| s.row(r));
    s.done()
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

    #[test]
    fn halved() {
        for f in [Format::Png, Format::Jpeg, Format::Gif, Format::Bmp, Format::Qoi, Format::Ico] {
            let e = encode(&testutil::pattern(101, 67, false), f, 95).unwrap();
            assert_eq!(size(&e), Some((101, 67)), "{f:?}");
            let img = decode(&e).unwrap();
            for k in 1..4 {
                // il JPEG si riduce nelle frequenze: vicino alla media, non uguale
                let far = testutil::maxdiff(&decode_within(&e, Room { half: (k, k), ..Room::WHOLE }).unwrap(), &shrink(img.clone(), k));
                assert!(far <= if f == Format::Jpeg { 64 } else { 0 }, "{f:?} {k}: {far}");
            }
            // se non ci sta si dimezza da sé, quando può
            let room = Room { half: (0, 3), px: 2000, bytes: u64::MAX };
            assert_eq!(decode_within(&e, room).map(|i| (i.w, i.h)), Ok((51, 34)));
            assert_eq!(decode_within(&e, Room { half: (0, 0), ..room }), Err(Error::Unsupported));
        }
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
