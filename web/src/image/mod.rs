//! Immagini decodificate in RGBA a 8 bit (alfa non premoltiplicato).

pub mod gif;
pub mod jpeg;
pub mod png;
pub mod webp;

use crate::svg::{Sprite, Svg};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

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

/// Decodifica in base alla firma dei byte: PNG, JPEG (anche progressivo), GIF (primo fotogramma),
/// WebP (lossless, lossy keyframe, alfa; animazioni rifiutate).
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
    None
}

/// Immagine di una pagina: pixel, o un disegno che vale a ogni misura.
#[derive(Debug, Clone, PartialEq)]
pub enum Pic {
    Pixels(Rc<Image>),
    Vector(Rc<Svg>),
}

impl Pic {
    /// `measure`: i caratteri di sistema, per i testi dei disegni.
    pub fn load(data: &[u8], measure: &dyn crate::layout::TextMeasure) -> Option<Pic> {
        decode(data).map(Pic::from).or_else(|| Some(Pic::Vector(Rc::new(Svg::load(data, measure)?))))
    }

    /// Larghezza, altezza e proporzioni, per quel che l'immagine dichiara.
    pub fn size(&self) -> (Option<f32>, Option<f32>, Option<f32>) {
        match self {
            Pic::Pixels(i) => {
                let (w, h) = (i.width as f32, i.height as f32);
                (Some(w), Some(h), (w > 0.0 && h > 0.0).then(|| w / h))
            }
            Pic::Vector(v) => (v.size.0, v.size.1, Some(match v.size {
                (Some(w), Some(h)) if w > 0.0 && h > 0.0 => w / h,
                _ => v.view.b[2] / v.view.b[3],
            })),
        }
    }

    /// Misura intera, con `w`×`h` da riempire per i disegni che non ne hanno una.
    pub fn natural(&self, w: f32, h: f32) -> (f32, f32) {
        match self.size() {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), _, Some(r)) => (w, w / r),
            (_, Some(h), Some(r)) => (h * r, h),
            (_, _, Some(r)) => if w / h > r { (h * r, h) } else { (w, w / r) },
            _ => (w, h),
        }
    }
}

impl From<Image> for Pic {
    fn from(i: Image) -> Pic {
        Pic::Pixels(Rc::new(i))
    }
}

/// Immagini di un documento, per URL risolto.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImageCache {
    entries: Vec<(String, u32, Pic)>,
    /// File di cui la pagina disegna dei pezzi (`<use href="icone.svg#nome">`).
    pub sprites: Vec<(String, Rc<Sprite>)>,
    /// Caratteri web (`@font-face`) della pagina.
    pub fonts: crate::font::FontSet,
}

impl ImageCache {
    /// Pixel di un'immagine che non è un disegno.
    pub fn get(&self, url: &str) -> Option<&Image> {
        match self.find(url)?.1 {
            Pic::Pixels(i) => Some(i),
            Pic::Vector(_) => None,
        }
    }

    /// L'immagine e il numero del suo contenuto: cambia a ogni sostituzione, chi disegna ci tiene
    /// legate le copie ridimensionate.
    pub fn find(&self, url: &str) -> Option<(u32, &Pic)> {
        self.entries.iter().find(|e| e.0 == url).map(|e| (e.1, &e.2))
    }

    pub fn insert(&mut self, url: String, pic: impl Into<Pic>) {
        if self.find(&url).is_none() {
            self.entries.push((url, fresh(), pic.into()));
        }
    }

    /// Mette `pic` al posto di quella con la stessa chiave (fotogrammi dei video).
    pub fn replace(&mut self, url: &str, pic: impl Into<Pic>) {
        match self.entries.iter_mut().find(|e| e.0 == url) {
            Some(e) => (e.1, e.2) = (fresh(), pic.into()),
            None => self.entries.push((url.into(), fresh(), pic.into())),
        }
    }
}

fn fresh() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
