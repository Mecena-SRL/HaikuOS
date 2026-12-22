//! Filmati e suoni di una pagina (`<video>`, `<audio>`): i contenitori e i codec di `prisma`. Il suono lo legge chi ha una
//! scheda (`Browser::suona`), che riporta `pos` dov'è davvero ciò che si sente.

use alloc::{string::String, vec::Vec};
use prisma::{audio::Stream, container::demux, video::Movie};

/// Fotogrammi decodificati al più a ogni passo: un processore lento resta indietro e poi salta al prossimo
/// fotogramma chiave, invece di fermare la scrivania.
const MOST: usize = 4;

/// Un filmato, il suo suono e il tempo di riproduzione.
pub struct Player {
    /// URL risolto: è anche la chiave del fotogramma in `ImageCache`.
    pub src: String,
    /// `None` = solo suono.
    pub movie: Option<Movie>,
    pub pos: u32,
    pub playing: bool,
    pub looped: bool,
    /// Traccia audio, se c'è; suona solo se `sound` (avviato dalla persona e non `muted`).
    pub audio: Option<Stream<Vec<u8>>>,
    pub sound: bool,
    /// Millisecondi da aspettare, perché le immagini sono più avanti del suono.
    attesa: u32,
}

impl Player {
    /// Apre il filmato fermo sul primo fotogramma, o un file di solo suono.
    pub fn open(src: String, data: &[u8]) -> Option<Player> {
        let (mut movie, mut audio) = (None, None);
        if let Ok(mut d) = demux(data) {
            movie = Movie::take(&mut d).ok().and_then(|mut m| m.seek(0, 1).then_some(m));
            audio = Stream::track(&mut d);
        }
        let audio = audio.or_else(|| Stream::open(data.to_vec()).ok());
        (movie.is_some() || audio.is_some()).then(|| Player { src, movie, pos: 0, playing: false, looped: false, audio, sound: false, attesa: 0 })
    }

    /// Quanto dura, in millisecondi.
    pub fn ms(&self) -> u64 {
        let sound = self.audio.as_ref().map_or(0, |a| a.frames * 1000 / a.rate.max(1) as u64);
        self.movie.as_ref().map_or(sound, |m| m.ms)
    }

    /// Fa avanzare il tempo di `dt` ms; vero se il fotogramma (`movie.shot`) è cambiato.
    pub fn advance(&mut self, dt: u32) -> bool {
        if self.playing && self.movie.as_ref().is_none_or(Movie::done) && self.pos as u64 >= self.ms() {
            // In fondo: da capo, o fermo sull'ultimo fotogramma.
            self.playing = self.looped;
            self.pos = if self.looped { 0 } else { self.ms() as u32 };
        }
        if !self.playing {
            return false;
        }
        let fermo = self.attesa.min(dt);
        self.attesa -= fermo;
        self.pos = self.pos.saturating_add(dt - fermo);
        self.movie.as_mut().is_some_and(|m| m.seek(self.pos as u64, MOST))
    }

    /// Va a un punto preciso; vero se il fotogramma è cambiato.
    pub fn seek(&mut self, ms: u32) -> bool {
        (self.pos, self.attesa) = (ms, 0);
        self.movie.as_mut().is_some_and(|m| m.seek(ms as u64, usize::MAX))
    }

    /// Il suono è a `ms`: le immagini lo raggiungono o lo aspettano. Non tornano indietro, perché
    /// vorrebbe dire decodificare da capo.
    pub fn segui(&mut self, ms: u32) {
        self.attesa = self.pos.saturating_sub(ms);
        self.pos = self.pos.max(ms);
    }
}
