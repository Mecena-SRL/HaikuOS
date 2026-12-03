//! Video: codec e fotogrammi YUV 4:2:0.
//!
//! - `Vp8Decoder` ([`vp8`]): VP8 completo (RFC 6386), identico bit per bit a libvpx.
//! - [`ivf`]: contenitore IVF (VP8 grezzo, come lo scrivono vpxenc e ffmpeg).
//! - [`mjpeg`]: Motion-JPEG, ogni fotogramma è un JPEG (anche senza tabelle DHT).
//! - [`animation`]: GIF, APNG e WebP animati come sequenza di fotogrammi.
//! - HKV ([`hkv`]): il nostro formato di esportazione, codifica e decodifica.
//! - [`yuv`]: conversioni YUV ↔ RGB (BT.601/709, gamma limitata o piena).
//!
//! Tutti i decoder restituiscono [`Frame`]; `to_image` lo porta in ARGB.

pub mod hkv;
pub mod vp8;
mod vp8tab;
pub mod yuv;

pub use hkv::{HkvDecoder, HkvEncoder};
pub use vp8::Vp8Decoder;
pub use yuv::{Colors, Matrix};

use crate::{image, Error, Image, Result};
use alloc::vec::Vec;

/// Fotogramma YUV 4:2:0 a piani compatti: `y` è w×h, `u` e `v` sono
/// ⌈w/2⌉×⌈h/2⌉.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub colors: Colors,
    /// Fotogramma chiave (decodificabile da solo).
    pub key: bool,
    /// Da mostrare (falso per gli altref nascosti di VP8).
    pub shown: bool,
}

impl Frame {
    /// Fotogramma nero.
    pub fn new(w: u32, h: u32) -> Frame {
        let (n, c) = ((w * h) as usize, (w.div_ceil(2) * h.div_ceil(2)) as usize);
        Frame { w, h, y: alloc::vec![16; n], u: alloc::vec![128; c], v: alloc::vec![128; c], key: true, shown: true, ..Default::default() }
    }

    /// Larghezza e altezza dei piani di crominanza.
    pub fn chroma(&self) -> (usize, usize) {
        (self.w.div_ceil(2) as usize, self.h.div_ceil(2) as usize)
    }

    pub fn to_image(&self) -> Image {
        yuv::to_image(self)
    }

    pub fn from_image(img: &Image, colors: Colors) -> Frame {
        yuv::from_image(img, colors)
    }
}

/// File IVF: codec (fourcc), dimensioni, base dei tempi (rate/scale fotogrammi
/// al secondo) e i pacchetti in ordine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ivf<'a> {
    pub fourcc: [u8; 4],
    pub w: u16,
    pub h: u16,
    pub rate: u32,
    pub scale: u32,
    pub frames: Vec<&'a [u8]>,
}

/// Legge un file IVF ("DKIF"). Un ultimo pacchetto troncato viene scartato.
pub fn ivf(b: &[u8]) -> Result<Ivf<'_>> {
    if b.get(..4) != Some(b"DKIF") {
        return Err(Error::Format);
    }
    let hl = image::u16le(b, 6)? as usize;
    let mut i = hl.max(32);
    let mut frames = Vec::new();
    while let Ok(n) = image::u32le(b, i) {
        let Some(f) = b.get(i + 12..).and_then(|r| r.get(..n as usize)) else { break };
        frames.push(f);
        i += 12 + f.len();
    }
    Ok(Ivf {
        fourcc: b.get(8..12).ok_or(Error::Eof)?.try_into().map_err(|_| Error::Eof)?,
        w: image::u16le(b, 12)?,
        h: image::u16le(b, 14)?,
        rate: image::u32le(b, 16)?,
        scale: image::u32le(b, 20)?,
        frames,
    })
}

/// Un fotogramma Motion-JPEG (AVI "MJPG", QuickTime "jpeg"): un JPEG intero,
/// spesso senza tabelle Huffman (si usano quelle standard).
pub fn mjpeg(b: &[u8]) -> Result<Image> {
    image::jpeg::decode(b)
}

/// GIF, APNG o WebP animati come video: fotogrammi interi della tela con durata.
pub fn animation(b: &[u8]) -> Result<Vec<image::Frame>> {
    match image::sniff(b) {
        Some(image::Format::Gif | image::Format::Png | image::Format::WebP) => image::decode_frames(b),
        _ => Err(Error::Format),
    }
}

#[cfg(test)]
mod tests;
