//! Prisma: motore media di HaikuOS, l'equivalente interno di ffmpeg/VLC.
//! Tutto in Rust `no_std` + `alloc`: codec immagine, audio e video, contenitori
//! (`container`: demux e mux), riconoscimento rapido (`probe`). Lettura e scrittura dove ha senso. Le app (Kairos, Lumen, Diapason, Moviola, Biblioteca,
//! Musica) usano solo i tipi comuni qui sotto.
#![no_std]
extern crate alloc;

pub mod audio;
pub mod codec;
pub mod container;
pub mod face;
pub mod film;
pub mod image;
pub mod mem;
pub mod probe;
pub mod timecode;
pub mod video;

use alloc::vec::Vec;

/// Errore comune dei codec: formato non riconosciuto, dati rotti o funzione mancante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Format,
    Corrupt,
    Unsupported,
    Eof,
}

impl From<hvideo::Error> for Error {
    fn from(e: hvideo::Error) -> Error {
        match e {
            hvideo::Error::Truncated => Error::Eof,
            hvideo::Error::Corrupt => Error::Corrupt,
            hvideo::Error::Unsupported | hvideo::Error::TooLarge => Error::Unsupported,
        }
    }
}

pub type Result<T> = core::result::Result<T, Error>;

/// Immagine in memoria: pixel 0xAARRGGBB, riga per riga.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: u32, h: u32) -> Image {
        Image { w, h, px: alloc::vec![0xFF00_0000; (w * h) as usize] }
    }
}

/// Audio PCM in memoria: campioni i16 interlacciati.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub data: Vec<i16>,
}

impl Pcm {
    /// Numero di fotogrammi (campioni per canale).
    pub fn frames(&self) -> usize {
        self.data.len() / self.channels.max(1) as usize
    }
}
