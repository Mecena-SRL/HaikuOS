//! Video (`<video>`): WebM, MP4 e gli altri contenitori di `prisma`, coi codec di `prisma`. Il suono lo legge chi ha una scheda
//! (`Browser::suona`), che riporta `pos` dov'è davvero ciò che si sente.

use alloc::{string::String, vec::Vec};
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::Relaxed};
use prisma::{audio::Stream, container::{demux, Codec}, video::Movie};

/// Fotogrammi decodificati al più a ogni passo: un processore lento resta indietro e poi salta al prossimo
/// fotogramma chiave, invece di fermare la scrivania.
const MOST: usize = 4;

/// Memoria che resta libera per il resto del sistema quando si accende un decoder.
const SPARE: usize = 24 << 20;
/// Memoria libera per scaricare un altro video: il file, la sua copia mentre cresce e quella divisa in pacchetti.
const FETCH: usize = 64 << 20;

static ROOM: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Come sapere quanti byte liberi ha il sistema; senza, valgono solo i tetti fissi.
pub fn set_room(f: fn() -> usize) {
    ROOM.store(f as *mut (), Relaxed);
}

fn room() -> usize {
    let p = ROOM.load(Relaxed);
    if p.is_null() {
        return usize::MAX;
    }
    // SAFETY: `p` arriva solo da `set_room`, che vi scrive un `fn() -> usize`.
    unsafe { core::mem::transmute::<*mut (), fn() -> usize>(p)() }
}

/// C'è posto per scaricare e aprire un altro video.
pub fn roomy() -> bool {
    room() >= FETCH
}

/// Memoria dei decoder accesi, di tutte le schede e le finestre insieme. Nel kernel lo heap è uno solo e, quando
/// finisce, si ferma il sistema: chi non ci sta aspetta fermo sull'ultimo fotogramma.
const BUDGET: usize = 96 << 20;
static USED: AtomicUsize = AtomicUsize::new(0);

/// La parte di `BUDGET` presa da un decoder acceso; torna libera da sola.
struct Share(usize);

impl Share {
    fn take(n: usize) -> Option<Share> {
        if room() < n.saturating_add(SPARE) {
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
pub fn crowded() -> bool {
    HELD.load(Relaxed) > FILES || !roomy()
}

/// Quanta memoria prende al più un decoder: i fotogrammi che tiene (4:2:0), misurati a 1080 righe.
fn cost(m: &Movie) -> usize {
    let (w, h) = m.shot.as_ref().map_or((m.w, m.h), |s| s.size());
    let frames = if m.track.codec == Codec::Av1 { 24 } else { 12 };
    (w as usize * h as usize).saturating_mul(3 * frames) / 2
}

/// Video di una pagina: il filmato, il suo suono e il tempo di riproduzione.
pub struct Player {
    /// URL risolto: è anche la chiave del fotogramma in `ImageCache`.
    pub src: String,
    pub movie: Movie,
    pub pos: u32,
    pub playing: bool,
    pub looped: bool,
    /// Traccia audio, se c'è; suona solo se `sound` (avviato dalla persona e non `muted`).
    pub audio: Option<Stream<Vec<u8>>>,
    pub sound: bool,
    /// Millisecondi da aspettare, perché le immagini sono più avanti del suono.
    attesa: u32,
    /// Il decoder è acceso; `None` se riposa e tiene solo il file e l'ultimo fotogramma.
    live: Option<Share>,
    /// Il decoder appena riacceso non è ancora tornato a `pos`.
    ritrova: bool,
    _file: File,
}

impl Player {
    /// Apre il video fermo sul primo fotogramma.
    pub fn open(src: String, data: &[u8]) -> Option<Player> {
        let mut d = demux(data).ok()?;
        let mut movie = Movie::take(&mut d).ok()?;
        // Il primo fotogramma si decodifica e poi il decoder riposa: una pagina con molti filmati ne accende uno per volta.
        // Se la memoria è presa da altri si apre senza immagine, che arriva quando tocca a lui.
        let live = Share::take(cost(&movie));
        let ok = live.is_none() || movie.seek(0, 1);
        movie.rest();
        (ok && cost(&movie) <= BUDGET).then(|| Player { src, movie, pos: 0, playing: false, looped: false, audio: Stream::track(&mut d), sound: false, attesa: 0, live: None, ritrova: false, _file: File::new(data.len()) })
    }

    /// Spegne il decoder; ripartendo si torna allo stesso punto.
    pub fn rest(&mut self) {
        if self.live.take().is_some() {
            self.movie.rest();
        }
    }

    pub fn resting(&self) -> bool {
        self.live.is_none()
    }

    /// Fa avanzare il tempo di `dt` ms; vero se il fotogramma (`movie.shot`) è cambiato.
    pub fn advance(&mut self, dt: u32) -> bool {
        if self.playing && self.live.is_some() && self.movie.done() && self.pos as u64 >= self.movie.ms {
            // In fondo: da capo, o fermo sull'ultimo fotogramma.
            (self.pos, self.playing) = (0, self.looped);
        }
        if !self.playing {
            return false;
        }
        if self.live.is_none() {
            // Il tempo riparte quando il decoder ha ritrovato il punto; nel frattempo si vede l'ultimo fotogramma.
            let Some(s) = Share::take(cost(&self.movie)) else { return false };
            self.live = Some(s);
            self.ritrova = true;
        }
        let trovato = self.ritrova;
        if self.ritrova {
            self.movie.seek(self.pos as u64, MOST);
            self.ritrova = !self.movie.ready(self.pos as u64);
            if self.ritrova {
                return false;
            }
        }
        let fermo = self.attesa.min(dt);
        self.attesa -= fermo;
        self.pos = self.pos.saturating_add(dt - fermo);
        self.movie.seek(self.pos as u64, MOST) || trovato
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
        let open = || Player::open(String::new(), clip).unwrap();
        let (mut a, before) = (open(), HELD.load(Relaxed));
        a.playing = true;
        // Tutto preso: aspetta fermo; liberato, parte da solo. Le altre prove, in parallelo, prendono solo pochi KB.
        let all = loop {
            if let Some(s) = Share::take(BUDGET - USED.load(Relaxed)) {
                break s;
            }
        };
        assert!(!a.advance(100) && a.resting() && a.pos == 0);
        drop(all);
        assert!((0..50).any(|_| a.advance(100)) && !a.resting());
        a.rest();
        assert!(a.resting() && HELD.load(Relaxed) >= clip.len() && before >= clip.len());
        assert!(!crowded());
        let f = File::new(FILES);
        assert!(crowded());
        drop(f);
    }
}
