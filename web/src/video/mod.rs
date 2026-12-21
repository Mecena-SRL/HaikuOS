//! Video (`<video>`): WebM con VP8, decodificato in Rust a fotogrammi, senza audio.

pub mod vp8;
mod vp8tab;
pub mod webm;

use crate::image::Image;
use alloc::string::String;
use alloc::vec::Vec;

/// Video di una pagina: dati, indice dei fotogrammi, decodificatore e tempo di riproduzione.
pub struct Player {
    /// URL risolto: è anche la chiave del fotogramma in `ImageCache`.
    pub src: String,
    data: Vec<u8>,
    pub webm: webm::Webm,
    dec: vp8::Decoder,
    next: usize,
    pub pos: u32,
    pub playing: bool,
    pub looped: bool,
}

impl Player {
    /// Apre il video e decodifica il primo fotogramma (da mostrare come immagine ferma).
    pub fn open(src: String, data: Vec<u8>) -> Option<(Player, Image)> {
        let webm = webm::parse(&data).ok()?;
        let mut p = Player { src, data, webm, dec: vp8::Decoder::new(), next: 0, pos: 0, playing: false, looped: false };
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
            (self.next, self.pos, self.dec) = (0, 0, vp8::Decoder::new());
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
