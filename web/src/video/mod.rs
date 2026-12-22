//! Video (`<video>`): WebM, MP4 e gli altri contenitori di `prisma`, coi codec di `prisma`; il suono in `audio`.

pub mod audio;

use alloc::string::String;
use prisma::{container::demux, video::Movie};

/// Fotogrammi decodificati al più a ogni passo: un processore lento resta indietro e poi salta al prossimo
/// fotogramma chiave, invece di fermare la scrivania.
const MOST: usize = 4;

/// Video di una pagina: il filmato, il suo suono e il tempo di riproduzione.
pub struct Player {
    /// URL risolto: è anche la chiave del fotogramma in `ImageCache`.
    pub src: String,
    pub movie: Movie,
    pub pos: u32,
    pub playing: bool,
    pub looped: bool,
    /// Traccia audio, se c'è; suona solo se `sound` (avviato dalla persona e non `muted`).
    pub audio: Option<audio::Audio>,
    pub sound: bool,
}

impl Player {
    /// Apre il video fermo sul primo fotogramma.
    pub fn open(src: String, data: &[u8]) -> Option<Player> {
        let mut d = demux(data).ok()?;
        let mut movie = Movie::take(&mut d).ok()?;
        movie.seek(0, 1).then(|| Player { src, movie, pos: 0, playing: false, looped: false, audio: audio::Audio::open(d), sound: false })
    }

    /// Fa avanzare il tempo di `dt` ms; vero se il fotogramma (`movie.shot`) è cambiato.
    pub fn advance(&mut self, dt: u32) -> bool {
        if self.playing && self.movie.done() && self.pos as u64 >= self.movie.ms {
            // In fondo: da capo, o fermo sull'ultimo fotogramma.
            (self.pos, self.playing) = (0, self.looped);
            self.audio.as_mut().map(audio::Audio::restart);
        }
        if !self.playing {
            return false;
        }
        self.pos = self.pos.saturating_add(dt);
        if let Some(a) = self.audio.as_mut().filter(|_| self.sound) {
            a.fill(self.pos);
        }
        self.movie.seek(self.pos as u64, MOST)
    }
}
