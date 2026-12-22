//! Il suono dei brani: lo fa il sistema, uguale per Musica, l'anteprima rapida e chi verrà. L'app dice
//! cosa suona e a che punto è (`Media`); qui si apre il file, si legge a pezzi (`prisma::audio::Stream`,
//! con tutti i suoi bit) e si dà al motore (`haudio`, nel kernel) alla frequenza del file. Il tempo
//! vero è quello della scheda: se l'orologio dell'app se ne allontana, si corregge l'app. Senza motore
//! (sull'host, senza scheda) resta il tempo dell'app, muto.
use crate::app::Media;
use crate::fs::{Fs, Id, Kind};
use crate::lang::say;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};
use haudio::smf::Song;
use prisma::audio::{self, Stream};

/// Un suono aperto nel motore. In pausa resta dov'è; lasciandolo cadere sfuma.
pub trait Voce {
    /// Fotogrammi che ci stanno ancora.
    fn posto(&self) -> usize;
    fn scrivi(&mut self, q31: &[i32]);
    /// A che millisecondo del brano è ciò che si sente adesso.
    fn ms(&mut self) -> u32;
    /// Butta ciò che è in coda: il prossimo suono è quello di `ms`.
    fn vai(&mut self, ms: u32);
    fn suona(&mut self, si: bool);
    /// Non ha più niente da far sentire.
    fn vuota(&self) -> bool;
}

/// Cosa si vuole suonare: campioni (frequenza e canali), o note per il sintetizzatore.
pub enum Cosa {
    Campioni(u32, u8),
    Note(Song),
}

pub type Apri = fn(Cosa) -> Option<Box<dyn Voce>>;

static APRI: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Dal kernel, all'avvio: chi apre i suoni.
pub fn set_apri(f: Apri) {
    APRI.store(f as *mut (), Ordering::Release);
}

fn apri(c: Cosa) -> Option<Box<dyn Voce>> {
    let p = APRI.load(Ordering::Acquire);
    // SAFETY: ci scrive solo `set_apri`, una funzione di quel tipo.
    (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut (), Apri>(p) }).and_then(|f| f(c))
}

/// Un file che dal nome e dai byte è un brano diventa `Kind::Audio`, coi suoi titoli.
pub fn riconosci(nome: &str, b: Vec<u8>) -> Kind {
    let e = crate::app::estensione(nome);
    if !["mp3", "flac", "wav", "ogg", "oga", "opus", "aif", "aiff", "aifc", "mid", "midi"].contains(&e.as_str()) {
        return Kind::Office(b);
    }
    let (ms, t) = if b.starts_with(b"MThd") {
        (Song::parse(&b).map_or(0, |s| s.len / 48), audio::Tags::default())
    } else {
        (audio::meta(&b).map_or(0, |m| m.ms()), audio::tags(&b))
    };
    if ms == 0 {
        return Kind::Office(b);
    }
    let o = |s: String, d: &str| if s.trim().is_empty() { d.into() } else { s };
    let album = o(t.album, say("Senza album", "No album"));
    Kind::Audio {
        title: o(t.title, nome.rsplit_once('.').map_or(nome, |x| x.0)),
        artist: o(t.artist, say("Artista sconosciuto", "Unknown artist")),
        seed: album.bytes().fold(7, |h: u32, c| h.wrapping_mul(31) ^ c as u32) % 7,
        album,
        secs: ms.div_ceil(1000) as u32,
        dati: Arc::from(b),
    }
}

/// La copertina dentro il file, se c'è, grande `w` per `h`.
pub fn copertina(dati: &[u8], w: i32, h: i32) -> Option<crate::paint::Bitmap> {
    let c = audio::tags(dati).cover?;
    let i = prisma::probe::probe(&c)?;
    if i.w.saturating_mul(i.h) > crate::importa::MAX_PIXELS / 4 {
        return None;
    }
    let i = prisma::image::decode(&c).ok()?;
    Some(crate::paint::Bitmap { w: i.w as i32, h: i.h as i32, px: i.px.into() }.downscale(w, h))
}

/// Quanto può allontanarsi l'orologio dell'app da quello della scheda, e oltre quanto è un salto voluto.
const SCARTO: u32 = 100;
const SALTO: u32 = 300;

/// Il brano aperto.
#[derive(Default)]
pub struct Suono {
    f: Option<Id>,
    voce: Option<Box<dyn Voce>>,
    file: Option<Stream<Arc<[u8]>>>,
    /// Campioni letti che nel motore non ci stavano.
    resto: Vec<i32>,
    /// Dove dovrebbe essere l'app, se nessuno ha toccato il cursore del tempo.
    pos: u32,
    finito: bool,
}

impl Suono {
    /// Un passo della scrivania: `m` è ciò che suona adesso, `dt` i millisecondi dal passo prima.
    pub fn passo(&mut self, fs: &Fs, m: &mut Media, dt: u32) {
        if self.f != m.track {
            *self = Suono { f: m.track, ..Suono::default() };
        }
        let Some(f) = self.f.filter(|&f| fs.exists(f)) else { return };
        if !m.playing {
            let Some(v) = &mut self.voce else { return };
            v.suona(false);
            if m.pos.abs_diff(v.ms()) > SALTO {
                self.vai(m.pos);
            }
            self.pos = m.pos;
            return;
        }
        if self.voce.is_none() {
            // Si prova una volta per brano: un file rotto resta muto.
            if self.finito || !self.apri(fs, f) {
                self.finito = true;
                return;
            }
            self.vai(m.pos);
        } else if m.pos.abs_diff(self.pos + dt.min(500)) > SALTO {
            self.vai(m.pos);
        }
        self.riempi();
        let Some(v) = &mut self.voce else { return };
        v.suona(true);
        let ms = v.ms();
        self.pos = m.pos;
        if v.vuota() && (self.file.is_none() || self.finito && self.resto.is_empty()) {
            // Il brano è finito: l'app, che conta i secondi interi, passa oltre.
            self.pos = m.dur;
        } else if ms.abs_diff(m.pos) > SCARTO {
            self.pos = ms;
        }
        if self.pos != m.pos {
            (m.pos, m.vai) = (self.pos, Some(self.pos));
        }
    }

    fn apri(&mut self, fs: &Fs, f: Id) -> bool {
        let Kind::Audio { dati, artist, seed, secs, .. } = &fs.node(f).kind else { return false };
        let note = if dati.is_empty() { Some(crate::brani::componi(artist, *seed, *secs)) } else { Song::parse(dati) };
        if let Some(s) = note {
            self.voce = apri(Cosa::Note(s));
        } else if let Ok(s) = Stream::open(dati.clone()) {
            self.voce = apri(Cosa::Campioni(s.rate, s.channels.min(255) as u8));
            self.file = Some(s);
        }
        self.voce.is_some()
    }

    fn vai(&mut self, ms: u32) {
        self.resto.clear();
        self.finito = false;
        if let Some(s) = &mut self.file {
            s.seek(ms as u64 * s.rate as u64 / 1000);
        }
        if let Some(v) = &mut self.voce {
            v.vai(ms);
        }
    }

    /// Porta al motore al massimo un quarto di secondo per passo.
    fn riempi(&mut self) {
        let (Some(v), Some(s)) = (&mut self.voce, &mut self.file) else { return };
        let ch = s.channels.max(1) as usize;
        let mut left = s.rate as usize / 4;
        while left > 0 {
            if self.resto.is_empty() {
                match s.next_q31() {
                    Some(x) => self.resto.extend_from_slice(x),
                    None => {
                        self.finito = true;
                        return;
                    }
                }
            }
            let n = v.posto().min(self.resto.len() / ch).min(left);
            if n == 0 {
                return;
            }
            v.scrivi(&self.resto[..n * ch]);
            self.resto.drain(..n * ch);
            left -= n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    std::thread_local! {
        /// Il motore finto di questa prova: campioni ricevuti, posizione, se suona.
        static M: RefCell<(Vec<i32>, u32, bool)> = const { RefCell::new((Vec::new(), 0, false)) };
    }

    struct Finta;
    impl Voce for Finta {
        fn posto(&self) -> usize {
            48_000 - M.with_borrow(|m| m.0.len()).min(48_000)
        }
        fn scrivi(&mut self, q: &[i32]) {
            M.with_borrow_mut(|m| m.0.extend_from_slice(q));
        }
        fn ms(&mut self) -> u32 {
            M.with_borrow(|m| m.1)
        }
        fn vai(&mut self, ms: u32) {
            M.with_borrow_mut(|m| (m.0.clear(), m.1 = ms));
        }
        fn suona(&mut self, si: bool) {
            M.with_borrow_mut(|m| m.2 = si);
        }
        fn vuota(&self) -> bool {
            M.with_borrow(|m| m.0.is_empty())
        }
    }

    /// Il motore suona per `ms` millisecondi (un canale a 48 kHz).
    fn passa(ms: u32) -> Vec<i32> {
        M.with_borrow_mut(|m| {
            let n = if m.2 { m.0.len().min(ms as usize * 48) } else { 0 };
            m.1 += n as u32 / 48;
            m.0.drain(..n).collect()
        })
    }

    #[test]
    fn il_brano_suona_al_tempo_della_scheda() {
        set_apri(|_| Some(Box::new(Finta)));
        // 2,5 secondi: ogni campione dice il suo numero.
        let pcm = prisma::Pcm { rate: 48_000, channels: 1, data: (0..120_000).map(|i| (i / 8) as i16).collect() };
        let mut fs = Fs::new();
        let b = audio::encode(&pcm, audio::Format::Flac).unwrap();
        let f = fs.add(fs.downloads, "Prova.flac", Kind::Office(b.clone()), b.len() as u64, 0);
        assert!(matches!(&fs.node(f).kind, Kind::Audio { title, secs: 3, dati, .. } if title == "Prova" && dati.len() == b.len()));
        assert_eq!(crate::pacchetti::byte(&fs, f).unwrap(), b);
        assert!(matches!(riconosci("finto.mp3", b"ciao".to_vec()), Kind::Office(_)));
        let (mut s, mut m) = (Suono::default(), Media { track: Some(f), playing: true, dur: 3000, ..Media::default() });
        let v = |i: usize| ((i / 8) as i32) << 16;
        // Un quarto di secondo per passo.
        s.passo(&fs, &mut m, 0);
        s.passo(&fs, &mut m, 0);
        assert_eq!(passa(500)[23_999], v(23_999));
        // L'app conta 700 ms ma se ne sono sentiti 500: vince la scheda.
        m.pos = 700;
        (m.vai, s.pos) = (None, 200);
        s.passo(&fs, &mut m, 500);
        assert_eq!((m.pos, m.vai), (500, Some(500)));
        // Pausa: niente va avanti. Poi un salto col cursore, e si riprende da lì.
        m.playing = false;
        s.passo(&fs, &mut m, 16);
        assert!(passa(100).is_empty());
        m.pos = 2000;
        s.passo(&fs, &mut m, 16);
        m.playing = true;
        s.passo(&fs, &mut m, 16);
        assert_eq!(passa(16)[0], v(96_000));
        // Alla fine l'app viene portata in fondo, così passa al brano dopo.
        for _ in 0..40 {
            m.pos += 16;
            s.passo(&fs, &mut m, 16);
            passa(16);
        }
        assert_eq!(m.pos, 3000);
        // Ripetuto: di nuovo dall'inizio.
        m.pos = 0;
        s.passo(&fs, &mut m, 16);
        assert_eq!(passa(16)[80], v(80));
    }
}
