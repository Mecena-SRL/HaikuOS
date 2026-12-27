//! Il suono di brani e filmati: lo fa il sistema, uguale per Musica, l'anteprima rapida, il Browser e
//! chi verrà. L'app dice cosa suona e a che punto è (`Media`, o un `Nastro` suo); qui si apre il file, si legge a pezzi (`prisma::audio::Stream`,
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
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use haudio::engine::Play;
use haudio::midi::Msg;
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
    /// Una nota per chi suona dal vivo (`Cosa::Viva`).
    fn nota(&mut self, _: Msg) {}
    /// Dal vivo: i milionesimi di secondo da ciò che entra, o dal tasto, a ciò che esce. `None`: non si sente, perché la
    /// scheda è ferma o perché il microfono sentirebbe gli altoparlanti e fischierebbe (servono le cuffie).
    fn ritardo(&mut self) -> Option<u32> {
        None
    }
    /// Di un `Ascolta`: aggiunge in `q31` (sinistro e destro) ciò che è entrato dall'ultima volta. Dice quanti
    /// fotogrammi sono entrati in tutto, e da quanti milionesimi di secondo è entrato l'ultimo. `None`: non c'è più.
    fn raccogli(&mut self, _q31: &mut Vec<i32>) -> Option<(u64, u32)> {
        None
    }
}

/// Chi calcola il suono da sé, un pezzo alla volta: gira su un processore libero, svegliato dalla scheda
/// quando ne resta poco. Non chiede memoria e non aspetta nessuno.
pub trait Fonte: Send {
    fn riempi(&mut self, q31: &mut [i32]);
}

/// Cosa si vuole suonare: campioni (frequenza e canali), chi li calcola, o note per il sintetizzatore.
/// Con una `Fonte` a `Voce` non si scrive niente; dopo `suona(false)` nessuno la sta usando.
/// `Viva` è chi suona o canta adesso, in stereo: calcola dentro il giro della scheda, pochi fotogrammi per volta, con
/// la latenza più bassa che c'è. Vero: gli arriva ciò che entra (il microfono); falso: le tastiere MIDI. Come una
/// `Fonte`, non chiede memoria e non aspetta nessuno.
pub enum Cosa {
    Campioni(u32, u8),
    Fonte(u32, u8, Box<dyn Fonte>),
    Note(Song),
    Viva(u32, Box<dyn Play>, bool),
    /// Ciò che entra dal microfono, da registrare: intero, anche quando chi ascolta dal vivo tace o salta. Si prende con
    /// `Voce::raccogli`, almeno una volta al secondo.
    Ascolta(u32),
}

pub type Apri = fn(Cosa) -> Option<Box<dyn Voce>>;

static APRI: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Dal kernel, all'avvio: chi apre i suoni.
pub fn set_apri(f: Apri) {
    APRI.store(f as *mut (), Ordering::Release);
}

/// Qualcuno ascolta il microfono, chiunque sia: lo dice il motore, e il sistema lo mostra come la fotocamera.
static REGISTRA: AtomicBool = AtomicBool::new(false);

pub fn set_registra(si: bool) {
    REGISTRA.store(si, Ordering::Relaxed);
}

pub fn registra() -> bool {
    REGISTRA.load(Ordering::Relaxed)
}

pub(crate) fn apri(c: Cosa) -> Option<Box<dyn Voce>> {
    let p = APRI.load(Ordering::Acquire);
    // SAFETY: ci scrive solo `set_apri`, una funzione di quel tipo.
    (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut (), Apri>(p) }).and_then(|f| f(c))
}

/// Un file che dal nome e dai byte è un brano diventa `Kind::Audio`, coi suoi titoli.
pub fn riconosci(nome: &str, b: Vec<u8>) -> Kind {
    let e = crate::app::estensione(nome);
    if !["mp3", "flac", "wav", "ogg", "oga", "opus", "m4a", "m4b", "aac", "mka", "ac3", "eac3", "ec3", "aif", "aiff", "aifc", "mid", "midi"].contains(&e.as_str()) {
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

/// Una voce tenuta al passo: la riempie dal file, segue i salti dell'app e dice cosa si sente davvero.
#[derive(Default)]
pub struct Nastro {
    voce: Option<Box<dyn Voce>>,
    /// Campioni letti che nel motore non ci stavano.
    resto: Vec<i32>,
    /// Dove dovrebbe essere l'app, se nessuno ha toccato il cursore del tempo.
    pos: u32,
    finito: bool,
}

/// Come sta il suono dopo un passo.
#[derive(PartialEq, Debug)]
pub enum Stato {
    /// Si sente questo millisecondo.
    Qui(u32),
    Finito,
    /// Non c'è una scheda, o il file non si apre.
    Muto,
}

impl Nastro {
    /// L'app crede di essere a `pos`, `dt` millisecondi dopo il passo prima. `file` manca per le note,
    /// che la voce ha già tutte; `apri` si chiama la prima volta che serve il suono.
    pub fn passo<B: AsRef<[u8]>>(&mut self, mut file: Option<&mut Stream<B>>, pos: u32, suona: bool, dt: u32, apri: impl FnOnce(Option<&Stream<B>>) -> Option<Box<dyn Voce>>) -> Stato {
        let nuova = self.voce.is_none();
        if nuova && suona && !self.finito {
            // Si prova una volta: un file rotto resta muto.
            self.voce = apri(file.as_deref());
            self.finito = self.voce.is_none();
        }
        let Some(v) = &mut self.voce else { return Stato::Muto };
        let atteso = if suona { self.pos + dt.min(500) } else { v.ms() };
        if nuova || pos.abs_diff(atteso) > SALTO {
            // Ferma finché la scorta non è piena: se parte prima, il primo pezzo può non bastare.
            v.suona(false);
            v.vai(pos);
            self.resto.clear();
            self.finito = false;
            if let Some(s) = &mut file {
                s.seek(pos as u64 * s.rate as u64 / 1000);
            }
        }
        self.pos = pos;
        if !suona {
            v.suona(false);
            return Stato::Qui(pos);
        }
        // Al massimo un quarto di secondo per passo, e mai troppo lavoro: un file può dirsi a 768 kHz con 32 canali.
        if let Some(s) = &mut file {
            let ch = s.channels.max(1) as usize;
            let mut left = (s.rate as usize / 4).min(48_000);
            while left > 0 && !self.finito {
                if self.resto.is_empty() {
                    match s.next_q31() {
                        Some(x) => self.resto.extend_from_slice(x),
                        None => self.finito = true,
                    }
                }
                let n = v.posto().min(self.resto.len() / ch).min(left);
                if n == 0 {
                    break;
                }
                v.scrivi(&self.resto[..n * ch]);
                self.resto.drain(..n * ch);
                left -= n;
            }
        }
        v.suona(true);
        if v.vuota() && (file.is_none() || self.finito && self.resto.is_empty()) {
            return Stato::Finito;
        }
        Stato::Qui(v.ms())
    }

    /// L'app si è rimessa a tempo.
    pub fn a(&mut self, pos: u32) {
        self.pos = pos;
    }
}

/// La voce per un file a campioni.
pub fn voce_di<B: AsRef<[u8]>>(s: &Stream<B>) -> Option<Box<dyn Voce>> {
    apri(Cosa::Campioni(s.rate, s.channels.min(255) as u8))
}

/// Il brano aperto.
#[derive(Default)]
pub struct Suono {
    f: Option<Id>,
    file: Option<Stream<Arc<[u8]>>>,
    nastro: Nastro,
}

impl Suono {
    /// Un passo della scrivania: `m` è ciò che suona adesso, `dt` i millisecondi dal passo prima.
    pub fn passo(&mut self, fs: &Fs, m: &mut Media, dt: u32) {
        if self.f != m.track {
            *self = Suono { f: m.track, ..Suono::default() };
        }
        let Some(f) = self.f.filter(|&f| fs.exists(f)) else { return };
        let mut note = None;
        if self.file.is_none() && m.playing && self.nastro.voce.is_none() && !self.nastro.finito {
            let Kind::Audio { dati, artist, seed, secs, .. } = &fs.node(f).kind else { return };
            if let Some(b) = fs.dal_disco(f) {
                self.file = b.ok().and_then(|b| Stream::open(Arc::from(b)).ok());
            } else {
                note = if dati.is_empty() { Some(crate::brani::componi(artist, *seed, *secs)) } else { Song::parse(dati) };
                if note.is_none() {
                    self.file = Stream::open(dati.clone()).ok();
                }
            }
        }
        let voce = |s: Option<&Stream<_>>| match note {
            Some(n) => apri(Cosa::Note(n)),
            None => s.and_then(voce_di),
        };
        let pos = match self.nastro.passo(self.file.as_mut(), m.pos, m.playing, dt, voce) {
            // Il brano è finito: l'app, che conta i secondi interi, passa oltre.
            Stato::Finito => m.dur,
            Stato::Qui(ms) if ms.abs_diff(m.pos) > SCARTO => ms,
            _ => return,
        };
        self.nastro.a(pos);
        if pos != m.pos {
            (m.pos, m.vai) = (pos, Some(pos));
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
        // Un M4A porta titoli e copertina.
        let m4a = include_bytes!("../../prisma/tests/data/aac51.m4a");
        assert!(matches!(riconosci("x.m4a", m4a.to_vec()), Kind::Audio { title, artist, album, secs: 1, .. } if (&*title, &*artist, &*album) == ("Titolo", "Uno", "Due")));
        assert!(copertina(m4a, 8, 8).is_some());
        let (mut s, mut m) = (Suono::default(), Media { track: Some(f), playing: true, dur: 3000, ..Media::default() });
        let v = |i: usize| ((i / 8) as i32) << 16;
        // Un quarto di secondo per passo.
        s.passo(&fs, &mut m, 0);
        s.passo(&fs, &mut m, 0);
        assert_eq!(passa(500)[23_999], v(23_999));
        // L'app conta 700 ms ma se ne sono sentiti 500: vince la scheda.
        m.pos = 700;
        m.vai = None;
        s.nastro.a(200);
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

    /// Il suono di un filmato più lungo del suo audio: finisce prima, tace, e al giro dopo ricomincia.
    #[test]
    fn un_filmato_che_ricomincia() {
        set_apri(|_| Some(Box::new(Finta)));
        let pcm = prisma::Pcm { rate: 48_000, channels: 1, data: (0..24_000).map(|i| (i / 8) as i16).collect() };
        let mut f = Stream::<Vec<u8>>::pcm(pcm);
        let mut n = Nastro::default();
        let mut stati = Vec::new();
        for giro in 0..2 {
            for k in 0..10 {
                let s = n.passo(Some(&mut f), k * 100, true, 100, |s| s.and_then(voce_di));
                let primo = passa(100).first().copied();
                assert_eq!(primo, (k < 5).then_some(((k * 600) as i32) << 16), "giro {giro} passo {k}");
                stati.push(s);
            }
        }
        assert_eq!(stati[..10], stati[10..]);
        assert_eq!((&stati[4], &stati[5]), (&Stato::Qui(400), &Stato::Finito));
        // Senza una scheda resta muto, e non ci riprova a ogni passo.
        let mut n = Nastro::default();
        assert_eq!(n.passo(Some(&mut f), 0, true, 0, |_| None), Stato::Muto);
        assert_eq!(n.passo(Some(&mut f), 100, true, 100, |_| panic!()), Stato::Muto);
    }
}
