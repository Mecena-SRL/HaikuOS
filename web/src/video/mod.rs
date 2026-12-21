//! Video (`<video>`): WebM con VP8 o VP9, decodificato in Rust a fotogrammi; audio Opus/Vorbis in `audio`.

pub mod audio;
pub mod vp8;
mod vp8tab;
pub mod vp9;
mod vp9blk;
mod vp9tab;
pub mod webm;

use crate::image::{Image, ImageError};
use alloc::string::String;
use alloc::vec::Vec;

/// Decodificatore scelto dal codec della traccia.
enum Dec {
    Vp8(vp8::Decoder),
    Vp9(vp9::Decoder),
}

impl Dec {
    fn new(vp9: bool) -> Dec {
        if vp9 { Dec::Vp9(vp9::Decoder::new()) } else { Dec::Vp8(vp8::Decoder::new()) }
    }

    fn decode(&mut self, f: &[u8]) -> Result<Option<Image>, ImageError> {
        match self {
            Dec::Vp8(d) => d.decode(f),
            Dec::Vp9(d) => d.decode(f),
        }
    }
}

/// Video di una pagina: dati, indice dei fotogrammi, decodificatore e tempo di riproduzione.
pub struct Player {
    /// URL risolto: è anche la chiave del fotogramma in `ImageCache`.
    pub src: String,
    data: Vec<u8>,
    pub webm: webm::Webm,
    dec: Dec,
    next: usize,
    pub pos: u32,
    pub playing: bool,
    pub looped: bool,
    /// Traccia audio, se c'è; suona solo se `sound` (avviato dalla persona e non `muted`).
    pub audio: Option<audio::Audio>,
    pub sound: bool,
}

impl Player {
    /// Apre il video e decodifica il primo fotogramma (da mostrare come immagine ferma).
    pub fn open(src: String, data: Vec<u8>) -> Option<(Player, Image)> {
        let webm = webm::parse(&data).ok()?;
        let mut p = Player { src, data, dec: Dec::new(webm.vp9), webm, next: 0, pos: 0, playing: false, looped: false, audio: None, sound: false };
        p.audio = audio::Audio::open(&p.data);
        let img = p.step(0)?;
        Some((p, img))
    }

    /// Fa avanzare il tempo di `dt` ms; l'ultimo fotogramma mostrato fino a lì, se ce n'è uno nuovo.
    pub fn advance(&mut self, dt: u32) -> Option<Image> {
        if !self.playing {
            return None;
        }
        self.pos = self.pos.saturating_add(dt);
        if self.next >= self.webm.frames.len() {
            if !self.looped {
                self.playing = false;
                return None;
            }
            (self.next, self.pos, self.dec) = (0, 0, Dec::new(self.webm.vp9));
            self.audio.as_mut().map(audio::Audio::restart);
        }
        if let Some(a) = self.audio.as_mut().filter(|_| self.sound) {
            a.fill(self.pos);
        }
        self.step(self.pos)
    }

    /// Decodifica i fotogrammi fino a `t` ms; restituisce l'ultimo da mostrare.
    fn step(&mut self, t: u32) -> Option<Image> {
        let mut out = None;
        // Almeno uno (il primo), al più 30 per chiamata: un video lento perde fotogrammi.
        let mut n = 0;
        while let Some(f) = self.webm.frames.get(self.next).copied() {
            if n > 0 && (f.ms > t || n >= 30) {
                break;
            }
            self.next += 1;
            n += 1;
            match self.dec.decode(self.data.get(f.at..f.at + f.len)?) {
                Ok(Some(img)) => out = Some(img),
                Ok(None) => {}
                Err(_) => {
                    // Fotogramma rotto: si ferma qui.
                    self.playing = false;
                    break;
                }
            }
        }
        out
    }
}
