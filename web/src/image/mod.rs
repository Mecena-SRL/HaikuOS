//! Immagini decodificate in RGBA a 8 bit (alfa non premoltiplicato).

pub mod gif;
pub mod jpeg;
pub mod png;
pub mod svg;
pub mod webp;

use alloc::vec::Vec;

/// Errori di decodifica comuni (WebP, VP8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    Signature,
    Truncated,
    Corrupt,
    Unsupported,
    TooLarge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Pixel `0xAARRGGBB`, riga per riga.
    pub pixels: Vec<u32>,
}

impl Image {
    pub fn get(&self, x: u32, y: u32) -> u32 {
        self.pixels[(y * self.width + x) as usize]
    }
}

/// Limite di pixel per immagine (difesa contro le "bombe" di dimensioni).
pub const MAX_PIXELS: u64 = 32 * 1024 * 1024;

/// Decodifica in base alla firma dei byte: PNG, JPEG (anche progressivo), GIF (primo fotogramma), SVG statico, WebP (lossless, lossy keyframe, alfa; animazioni rifiutate).
pub fn decode(data: &[u8]) -> Option<Image> {
    if data.starts_with(&png::SIGNATURE) {
        return png::decode(data).ok();
    }
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return jpeg::decode(data).ok();
    }
    if data.starts_with(b"GIF8") {
        return gif::decode(data).ok();
    }
    if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return webp::decode(data).ok();
    }
    if svg::is_svg(data) {
        return svg::decode(data).ok();
    }
    None
}

/// Immagini decodificate di un documento, per URL risolto.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageCache {
    pub entries: Vec<(alloc::string::String, Image)>,
    /// Caratteri web (`@font-face`) della pagina: il layout li usa per misurare, il disegno per scrivere.
    pub fonts: Vec<crate::font::WebFont>,
}

impl ImageCache {
    pub fn get(&self, url: &str) -> Option<&Image> {
        self.entries.iter().find(|(u, _)| u == url).map(|(_, i)| i)
    }

    pub fn insert(&mut self, url: alloc::string::String, img: Image) {
        if self.get(&url).is_none() {
            self.entries.push((url, img));
        }
    }

    /// Mette `img` al posto di quella con la stessa chiave (fotogrammi dei video).
    pub fn replace(&mut self, url: &str, img: Image) {
        match self.entries.iter_mut().find(|(u, _)| u == url) {
            Some(e) => e.1 = img,
            None => self.entries.push((url.into(), img)),
        }
    }
}
