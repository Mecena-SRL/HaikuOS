//! Filmati e suoni di una pagina (`<video>`, `<audio>`): i contenitori e i codec di `prisma`. Il suono lo legge chi ha una
//! scheda (`Browser::suona`), che riporta `pos` dov'è davvero ciò che si sente.

use crate::mem::Free;
use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use prisma::audio::{self, Stream};
use prisma::container::{self, Codec, Format};
use prisma::video::Movie;

/// Fotogrammi decodificati al più a ogni passo: un processore lento resta indietro e poi salta al prossimo
/// fotogramma chiave, invece di fermare la scrivania.
pub const MOST: usize = 4;

/// Memoria che resta libera per il resto della pagina quando si accende un decoder.
const SPARE: usize = 8 << 20;
/// Memoria libera per scaricare un altro video: il file, la sua copia mentre cresce e quella divisa in pacchetti.
const FETCH: usize = 48 << 20;

/// C'è posto per scaricare e aprire un altro video.
pub fn roomy(free: Free) -> bool {
    free.room(FETCH)
}

/// Memoria dei decoder accesi, di tutte le schede e le finestre insieme. Nel kernel lo heap è uno solo e, quando
/// finisce, si ferma il sistema: chi non ci sta aspetta fermo sull'ultimo fotogramma.
const BUDGET: usize = 96 << 20;
static USED: AtomicUsize = AtomicUsize::new(0);

/// La parte di `BUDGET` presa da un decoder acceso; torna libera da sola.
struct Share(usize);

impl Share {
    fn take(n: usize, free: Free) -> Option<Share> {
        if !free.room(n.saturating_add(SPARE)) {
            return None;
        }
        USED.try_update(Relaxed, Relaxed, |u| u.checked_add(n).filter(|&t| t <= BUDGET)).ok().map(|_| Share(n))
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        USED.fetch_sub(self.0, Relaxed);
    }
}

/// File dei video aperti, di tutte le schede insieme: oltre questo quelle nascoste li lasciano e li riscaricano poi.
const FILES: usize = 32 << 20;
static HELD: AtomicUsize = AtomicUsize::new(0);

struct File(usize);

impl File {
    fn new(n: usize) -> File {
        HELD.fetch_add(n, Relaxed);
        File(n)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        HELD.fetch_sub(self.0, Relaxed);
    }
}

/// I file dei video aperti prendono troppa memoria, o al sistema ne resta poca.
pub fn crowded(free: Free) -> bool {
    HELD.load(Relaxed) > FILES || !roomy(free)
}

/// Quanta memoria prende di solito un decoder, misurata: byte per ogni pixel. Se poi ne vuole di più la chiede da sé.
fn cost(m: &Movie) -> usize {
    let (w, h) = m.shot.as_ref().map_or((m.w, m.h), |s| s.size());
    let each = match m.track.codec {
        Codec::Vp8 => 6,
        Codec::Vp9 => 12,
        Codec::Av1 => 34,
        _ => 20,
    };
    (w as usize * h as usize).saturating_mul(each)
}

/// Un filmato, il suo suono e il tempo di riproduzione.
pub struct Player {
    /// URL risolto: è anche la chiave del fotogramma in `ImageCache`.
    pub src: String,
    /// `None` = solo suono.
    pub movie: Option<Movie>,
    pub pos: u32,
    pub playing: bool,
    pub looped: bool,
    pub audio: Option<Stream<Vec<u8>>>,
    /// Il suono si sente: solo se il video l'ha fatto partire chi guarda (con `autoplay` resta muto).
    pub sound: bool,
    /// Millisecondi da aspettare, perché le immagini sono più avanti del suono.
    attesa: u32,
    /// Il decoder è acceso; `None` se riposa e tiene solo il file e l'ultimo fotogramma.
    live: Option<Share>,
    /// Il fotogramma di `pos` è ancora da ritrovare: decoder appena riacceso, o salto.
    ritrova: bool,
    /// Fotogrammi da decodificare al più al prossimo passo, fino a `MOST`: meno, se costano molto.
    pub most: usize,
    free: Free,
    _file: File,
}

impl Player {
    /// Apre il filmato fermo sul primo fotogramma, o un file di solo suono. `free`: la memoria che resta al sistema.
    /// Solo i formati degli altri browser: chi scrive una pagina ne ha meno da provare a rompere.
    pub fn open(src: String, data: &[u8], free: Free) -> Option<Player> {
        let (mut movie, mut audio) = (None, None);
        if let Some(Format::Mp4 | Format::Mkv | Format::Ogg | Format::Adts) = container::sniff(data) {
            let mut d = container::demux_within(data, free).ok()?;
            d.tracks.retain(|t| !t.video || matches!(t.codec, Codec::H264 | Codec::H265 | Codec::Av1 | Codec::Vp8 | Codec::Vp9));
            // Il primo fotogramma si decodifica e poi il decoder riposa: una pagina con molti filmati ne accende uno per volta.
            // Se la memoria è presa da altri si apre senza immagine, che arriva quando tocca a lui.
            movie = Movie::take(&mut d).ok().and_then(|mut m| {
                let live = Share::take(cost(&m), free);
                let ok = live.is_none() || m.seek(0, 1);
                m.rest();
                (ok && cost(&m) <= BUDGET).then_some(m)
            });
            audio = Stream::track(&mut d);
        } else if matches!(audio::sniff(data), Some(audio::Format::Wav | audio::Format::Flac | audio::Format::Mp3)) && free.room(data.len()) {
            audio = Stream::within(data.to_vec(), free).ok();
        }
        // misure fuori da queste non le suona nessuno
        let audio = audio.filter(|a| (3000..=768_000).contains(&a.rate) && (1..=32).contains(&a.channels));
        let file = File::new(data.len());
        (movie.is_some() || audio.is_some()).then(|| Player { src, movie, pos: 0, playing: false, looped: false, audio, sound: false, attesa: 0, live: None, ritrova: false, most: MOST, free, _file: file })
    }

    /// Quanto dura, in millisecondi.
    pub fn ms(&self) -> u64 {
        let sound = self.audio.as_ref().map_or(0, |a| a.frames * 1000 / a.rate.max(1) as u64);
        self.movie.as_ref().map_or(sound, |m| m.ms)
    }

    /// Spegne il decoder; ripartendo si torna allo stesso punto.
    pub fn rest(&mut self) {
        if let (Some(_), Some(m)) = (self.live.take(), &mut self.movie) {
            m.rest();
        }
    }

    /// Ha delle immagini, ma non le sta decodificando.
    pub fn resting(&self) -> bool {
        self.movie.is_some() && self.live.is_none()
    }

    /// Sta cercando il fotogramma del punto in cui è.
    pub fn seeking(&self) -> bool {
        self.ritrova
    }

    /// Va a un punto preciso: il suo fotogramma arriva coi prossimi passi.
    pub fn seek(&mut self, ms: u32) {
        (self.pos, self.attesa, self.ritrova) = (ms, 0, self.movie.is_some());
    }

    /// Fa avanzare il tempo di `dt` ms; vero se il fotogramma (`movie.shot`) è cambiato. Se non si vede (`shown` falso)
    /// va avanti solo il suono.
    pub fn advance(&mut self, dt: u32, shown: bool) -> bool {
        let over = self.movie.as_ref().is_none_or(|m| !shown || self.live.is_some() && !self.ritrova && m.done());
        if self.playing && over && self.pos as u64 >= self.ms() {
            // In fondo: da capo, o fermo sull'ultimo fotogramma.
            self.playing = self.looped;
            self.pos = if self.looped { 0 } else { self.ms() as u32 };
        }
        let trovato = self.ritrova && shown;
        if !self.playing && !trovato {
            return false;
        }
        if let Some(m) = self.movie.as_mut().filter(|_| shown) {
            if self.live.is_none() {
                // Il tempo riparte quando il decoder ha ritrovato il punto; nel frattempo si vede l'ultimo fotogramma.
                let Some(s) = Share::take(cost(m), self.free) else { return false };
                (self.live, self.ritrova) = (Some(s), true);
            }
            if self.ritrova {
                m.seek(self.pos as u64, self.most);
                self.ritrova = !m.ready(self.pos as u64);
                if self.ritrova {
                    return false;
                }
            }
        }
        if !self.playing {
            return trovato;
        }
        let fermo = self.attesa.min(dt);
        self.attesa -= fermo;
        self.pos = self.pos.saturating_add(dt - fermo);
        self.movie.as_mut().filter(|_| shown).is_some_and(|m| m.seek(self.pos as u64, self.most)) || trovato
    }

    /// Il suono è a `ms`: le immagini lo raggiungono o lo aspettano. Non tornano indietro, perché
    /// vorrebbe dire decodificare da capo.
    pub fn segui(&mut self, ms: u32) {
        self.attesa = self.pos.saturating_sub(ms);
        self.pos = self.pos.max(ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_memoria_dei_decoder_ha_un_tetto() {
        let clip = include_bytes!("../../testdata/video/prova.webm");
        let all = Free::default();
        let open = || Player::open(String::new(), clip, all).unwrap();
        let (mut a, before) = (open(), HELD.load(Relaxed));
        a.playing = true;
        // Tutto preso: aspetta fermo; liberato, parte da solo. Le altre prove, in parallelo, prendono solo pochi KB.
        let taken = loop {
            if let Some(s) = Share::take(BUDGET - USED.load(Relaxed), all) {
                break s;
            }
        };
        assert!(!a.advance(100, true) && a.resting() && a.pos == 0);
        drop(taken);
        assert!((0..50).any(|_| a.advance(100, true)) && !a.resting());
        a.rest();
        assert!(a.resting() && HELD.load(Relaxed) >= clip.len() && before >= clip.len());
        assert!(!crowded(all));
        let f = File::new(FILES);
        assert!(crowded(all));
        drop(f);
        // Senza memoria per un altro decoder si apre, e aspetta.
        static POCA: AtomicUsize = AtomicUsize::new(crate::mem::RESERVE + SPARE);
        let mut b = Player::open(String::new(), clip, Free(&POCA)).unwrap();
        b.playing = true;
        assert!(!b.advance(100, true) && b.resting() && !roomy(Free(&POCA)));
    }
}
