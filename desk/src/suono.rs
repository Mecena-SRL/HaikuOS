//! Il suono di brani e filmati: lo fa il sistema, uguale per Musica, l'anteprima rapida, il Browser e
//! chi verrà. L'app dice cosa suona e a che punto è (`Media`, o un `Nastro` suo); qui si apre il file, si legge a pezzi (`prisma::audio::Stream`,
//! con tutti i suoi bit) e si dà al motore (`haudio`, nel kernel) alla frequenza del file. Il tempo
//! vero è quello della scheda: se l'orologio dell'app se ne allontana, si corregge l'app. Senza motore
//! (sull'host, senza scheda) resta il tempo dell'app, muto.
use crate::app::Media;
use crate::fs::{Fs, Id, Kind};
use crate::lang::say;
use crate::pari::{misura, Pari};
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
    /// Campioni letti che nel motore non ci stavano, e il pezzo che viene dopo.
    resto: Vec<i32>,
    dopo: Vec<i32>,
    /// Dove dovrebbe essere l'app, se nessuno ha toccato il cursore del tempo.
    pos: u32,
    finito: bool,
    pari: Pari,
    /// Il millisecondo della voce all'ultimo salto, e i fotogrammi scritti da allora.
    da: u32,
    scritti: u64,
    /// Dove nella voce comincia il brano che si sente, e dove quello già in coda dietro.
    zero: u32,
    confine: Option<u32>,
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
        let (nuova, salta) = (self.voce.is_none(), self.salta(pos, suona, dt));
        if nuova && suona && !self.finito {
            // Si prova una volta: un file rotto resta muto.
            self.voce = apri(file.as_deref());
            self.finito = self.voce.is_none();
        }
        let Some(v) = &mut self.voce else { return Stato::Muto };
        if nuova || salta {
            // Ferma finché la scorta non è piena: se parte prima, il primo pezzo può non bastare.
            v.suona(false);
            v.vai(pos);
            self.resto.clear();
            self.dopo.clear();
            (self.finito, self.da, self.scritti, self.zero) = (false, pos, 0, 0);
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
                    if self.dopo.is_empty() {
                        leggi(s, &mut self.dopo);
                        self.pari.primo(&self.dopo);
                        self.finito = self.dopo.is_empty();
                    }
                    core::mem::swap(&mut self.resto, &mut self.dopo);
                    leggi(s, &mut self.dopo);
                    self.pari.passa(&mut self.resto, &self.dopo, ch, s.rate);
                }
                let n = v.posto().min(self.resto.len() / ch).min(left);
                if n == 0 {
                    break;
                }
                v.scrivi(&self.resto[..n * ch]);
                self.resto.drain(..n * ch);
                self.scritti += n as u64;
                left -= n;
            }
        }
        v.suona(true);
        if v.vuota() && (file.is_none() || self.finito && self.resto.is_empty()) {
            return Stato::Finito;
        }
        Stato::Qui(v.ms().saturating_sub(self.zero))
    }

    /// Se `pos` è un salto voluto.
    fn salta(&mut self, pos: u32, suona: bool, dt: u32) -> bool {
        let atteso = if suona { self.pos + dt.min(500) } else { self.ora().saturating_sub(self.zero) };
        self.voce.is_some() && pos.abs_diff(atteso) > SALTO
    }

    /// Il millisecondo della voce, che non riparte da un brano all'altro.
    fn ora(&mut self) -> u32 {
        self.voce.as_mut().map_or(0, |v| v.ms())
    }

    /// Il file è tutto nella voce.
    fn letto(&self) -> bool {
        self.finito && self.resto.is_empty()
    }

    /// Dietro a questo file, tutto nella voce, ne viene un altro.
    fn segue(&mut self, rate: u32) {
        (self.confine, self.finito) = (Some(self.da + (self.scritti * 1000 / rate.max(1) as u64) as u32), false);
    }

    /// Da adesso si sente il brano in coda, cominciato a `c`.
    fn passato(&mut self, c: u32, ora: u32, dt: u32) {
        (self.zero, self.confine) = (c, None);
        self.qui(ora, dt);
    }

    /// Dove si è nel brano, senza salti da seguire.
    fn qui(&mut self, ora: u32, dt: u32) -> u32 {
        let p = ora.saturating_sub(self.zero);
        self.pos = p.saturating_sub(dt.min(500));
        p
    }

    /// L'app si è rimessa a tempo.
    pub fn a(&mut self, pos: u32) {
        self.pos = pos;
    }
}

/// Il prossimo pezzo di `s` in `q`, che resta vuoto solo alla fine.
fn leggi<B: AsRef<[u8]>>(s: &mut Stream<B>, q: &mut Vec<i32>) {
    while q.is_empty() {
        let Some(x) = s.next_q31() else { return };
        q.extend_from_slice(x);
    }
}

/// La voce per un file a campioni.
pub fn voce_di<B: AsRef<[u8]>>(s: &Stream<B>) -> Option<Box<dyn Voce>> {
    apri(Cosa::Campioni(s.rate, s.channels.min(255) as u8))
}

/// Per quanto si va avanti col brano dopo se l'app non dice di esserci passata.
const ATTESA: u32 = 2000;

type File = Stream<Arc<[u8]>>;

/// Il brano aperto.
#[derive(Default)]
pub struct Suono {
    f: Option<Id>,
    file: Option<File>,
    nastro: Nastro,
    /// Se i brani vanno allo stesso volume, e se questo sta nell'album di quello prima.
    pari: bool,
    stesso: bool,
    /// Il brano dopo (`Media::poi`), aperto appena questo è tutto nella voce. Se ha la stessa frequenza e gli stessi canali
    /// il suo suono va in coda subito dietro (`Nastro::confine`) e `file` è già il suo; se no aspetta qui.
    poi: Option<(Id, Option<File>)>,
}

/// Il file di un brano, e se è fatto di note le sue note.
fn leggi_brano(fs: &Fs, f: Id) -> (Option<File>, Option<Song>) {
    let Some(Kind::Audio { dati, artist, seed, secs, .. }) = fs.get(f).map(|n| &n.kind) else { return (None, None) };
    if let Some(b) = fs.dal_disco(f) {
        return (b.ok().and_then(|b| Stream::open(Arc::from(b)).ok()), None);
    }
    match if dati.is_empty() { Some(crate::brani::componi(artist, *seed, *secs)) } else { Song::parse(dati) } {
        None => (Stream::open(dati.clone()).ok(), None),
        note => (None, note),
    }
}

/// Se due brani di fila sono dello stesso album (o lo stesso).
fn insieme(fs: &Fs, a: Id, b: Id) -> bool {
    let album = |f| match fs.get(f).map(|n| &n.kind) {
        Some(Kind::Audio { album, .. }) if *album != say("Senza album", "No album") => Some(album),
        _ => None,
    };
    a == b || album(a).is_some_and(|x| album(b) == Some(x))
}

impl Suono {
    /// Un passo della scrivania: `m` è ciò che suona adesso, `dt` i millisecondi dal passo prima, `pari` se i brani vanno
    /// portati allo stesso volume.
    pub fn passo(&mut self, fs: &Fs, m: &mut Media, dt: u32, pari: bool) {
        let (ora, dopo) = (self.nastro.ora(), self.poi.as_ref().map(|p| p.0));
        // Si sente già il brano dopo, o ci manca un soffio e l'app è un po' avanti: se c'è passata, da qui è lui.
        if let Some(c) = self.nastro.confine.filter(|&c| ora + SALTO >= c && m.track == dopo && (m.track != self.f || m.pos < SALTO)) {
            (self.f, self.poi) = (m.track, None);
            self.nastro.passato(c, ora, dt);
        }
        let oltre = self.nastro.confine.filter(|&c| ora >= c);
        if self.f != m.track || self.pari != pari {
            let stesso = self.pari && pari && self.f.zip(m.track).is_some_and(|(a, b)| insieme(fs, a, b));
            let file = self.poi.take().filter(|p| Some(p.0) == m.track).and_then(|p| p.1);
            self.da_capo(m.track, stesso);
            (self.pari, self.file) = (pari, file);
            self.volume();
        } else if oltre.is_some_and(|c| ora >= c + ATTESA) {
            self.da_capo(m.track, true);
            self.poi = dopo.map(|p| (p, None));
        } else if oltre.is_none() && self.poi.is_some() && (dopo != m.poi || self.nastro.salta(m.pos, m.playing, dt)) {
            // Un salto indietro, o un altro brano dopo: quello in coda non va più bene.
            self.da_capo(m.track, true);
        }
        let Some(f) = self.f.filter(|&f| fs.exists(f)) else { return };
        let mut note = None;
        if self.file.is_none() && m.playing && self.nastro.voce.is_none() && !self.nastro.finito {
            (self.file, note) = leggi_brano(fs, f);
            self.volume();
        }
        let voce = |s: Option<&File>| match note {
            Some(n) => apri(Cosa::Note(n)),
            None => s.and_then(voce_di),
        };
        let oltre = self.nastro.confine.is_some() && oltre.is_some();
        let pos = if oltre { self.nastro.qui(ora, dt) } else { m.pos };
        let stato = self.nastro.passo(self.file.as_mut(), pos, m.playing, dt, voce);
        if let Some(p) = m.poi.filter(|&p| m.playing && self.poi.is_none() && self.nastro.letto() && fs.exists(p)) {
            self.prepara(fs, f, p);
        }
        let pos = match stato {
            // Il brano è finito: l'app, che conta i secondi interi, passa oltre.
            _ if oltre => m.dur,
            Stato::Finito => m.dur,
            Stato::Qui(ms) if ms.abs_diff(m.pos) > SCARTO => ms,
            _ => return,
        };
        if !oltre {
            self.nastro.a(pos);
        }
        if pos != m.pos {
            (m.pos, m.vai) = (pos, Some(pos));
        }
    }

    /// Si riapre tutto. `stesso`: il volume parte da quello di adesso.
    fn da_capo(&mut self, f: Option<Id>, stesso: bool) {
        let p = core::mem::take(&mut self.nastro.pari);
        *self = Suono { f, pari: self.pari, stesso, ..Suono::default() };
        if stesso {
            self.nastro.pari = p;
        }
    }

    /// Misura il file appena aperto.
    fn volume(&mut self) {
        if let Some(s) = self.file.as_mut().filter(|_| self.pari) {
            self.nastro.pari.brano(misura(s), self.stesso);
            s.seek(0);
        }
    }

    /// `f` è tutto nella voce: legge `p`, che se si può gli va subito dietro.
    fn prepara(&mut self, fs: &Fs, f: Id, p: Id) {
        // Prima si lascia la memoria di quello di adesso.
        let Some(come) = self.file.take().map(|s| (s.rate, s.channels)) else { return };
        let mut s = leggi_brano(fs, p).0;
        if s.as_ref().is_some_and(|s| (s.rate, s.channels) == come) {
            (self.file, self.stesso) = (s.take(), insieme(fs, f, p));
            self.volume();
            self.nastro.segue(come.0);
        }
        self.poi = Some((p, s));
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
        s.passo(&fs, &mut m, 0, false);
        s.passo(&fs, &mut m, 0, false);
        assert_eq!(passa(500)[23_999], v(23_999));
        // L'app conta 700 ms ma se ne sono sentiti 500: vince la scheda.
        m.pos = 700;
        m.vai = None;
        s.nastro.a(200);
        s.passo(&fs, &mut m, 500, false);
        assert_eq!((m.pos, m.vai), (500, Some(500)));
        // Pausa: niente va avanti. Poi un salto col cursore, e si riprende da lì.
        m.playing = false;
        s.passo(&fs, &mut m, 16, false);
        assert!(passa(100).is_empty());
        m.pos = 2000;
        s.passo(&fs, &mut m, 16, false);
        m.playing = true;
        s.passo(&fs, &mut m, 16, false);
        assert_eq!(passa(16)[0], v(96_000));
        // Alla fine l'app viene portata in fondo, così passa al brano dopo.
        for _ in 0..40 {
            m.pos += 16;
            s.passo(&fs, &mut m, 16, false);
            passa(16);
        }
        assert_eq!(m.pos, 3000);
        // Ripetuto: di nuovo dall'inizio.
        m.pos = 0;
        s.passo(&fs, &mut m, 16, false);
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

    /// Un FLAC mono da `n` campioni: il campione `i` vale `f(i)`.
    fn brano(fs: &mut Fs, nome: &str, rate: u32, n: usize, f: impl Fn(usize) -> i16) -> (Id, Vec<i32>) {
        let data: Vec<i16> = (0..n).map(f).collect();
        let q = data.iter().map(|&x| (x as i32) << 16).collect();
        let b = audio::encode(&prisma::Pcm { rate, channels: 1, data }, audio::Format::Flac).unwrap();
        let l = b.len() as u64;
        (fs.add(fs.downloads, nome, Kind::Office(b), l, 0), q)
    }

    /// Chi suona una coda, come Musica: conta i secondi interi, e passa al brano dopo `lento` passi più tardi.
    struct App<'a> {
        fs: &'a Fs,
        s: Suono,
        m: Media,
        coda: Vec<Id>,
        qui: usize,
        ripeti: bool,
        lento: usize,
        da: usize,
        pari: bool,
    }

    impl<'a> App<'a> {
        fn new(fs: &'a Fs, coda: &[Id]) -> Self {
            set_apri(|_| Some(Box::new(Finta)));
            M.with_borrow_mut(|m| *m = (Vec::new(), 0, false));
            let mut a = App { fs, s: Suono::default(), m: Media { playing: true, ..Media::default() }, coda: coda.into(), qui: 0, ripeti: false, lento: 0, da: 0, pari: false };
            a.va(0);
            a
        }
        fn va(&mut self, k: usize) {
            let n = self.coda.len();
            self.qui = k % n;
            let dopo = (self.ripeti || self.qui + 1 < n).then(|| self.coda[(self.qui + 1) % n]);
            let Kind::Audio { secs, .. } = &self.fs.node(self.coda[self.qui]).kind else { panic!() };
            (self.m.track, self.m.poi, self.m.pos, self.m.dur, self.da) = (Some(self.coda[self.qui]), dopo, 0, secs * 1000, 0);
        }
        /// Un passo da 16 ms: ciò che si è sentito.
        fn passo(&mut self) -> Vec<i32> {
            self.s.passo(self.fs, &mut self.m, 16, self.pari);
            let q = passa(16);
            if self.m.playing {
                self.m.pos = (self.m.pos + 16).min(self.m.dur);
            }
            if self.m.pos >= self.m.dur {
                self.da += 1;
                if self.da > self.lento {
                    if self.m.poi.is_some() { self.va(self.qui + 1) } else { self.m.playing = false }
                }
            }
            q
        }
        fn suona(&mut self, passi: usize) -> Vec<i32> {
            (0..passi).flat_map(|_| self.passo()).collect()
        }
    }

    #[test]
    fn i_brani_si_attaccano() {
        let mut fs = Fs::new();
        // Due secondi tondi: l'app ci arriva insieme alla scheda, o prima. Il terzo dura meno della scorta.
        let (a, qa) = brano(&mut fs, "a.flac", 48_000, 96_000, |i| (i / 8) as i16);
        let (b, qb) = brano(&mut fs, "b.flac", 48_000, 70_001, |i| -((i / 8) as i16));
        let (c, qc) = brano(&mut fs, "c.flac", 48_000, 20_000, |i| (i % 100) as i16);
        let (d, qd) = brano(&mut fs, "d.flac", 48_000, 60_000, |i| 1000 + (i % 100) as i16);
        let tutto = [qa.clone(), qb.clone(), qc.clone(), qd.clone()].concat();
        for lento in [0, 1, 5] {
            let mut p = App::new(&fs, &[a, b, c, d]);
            p.lento = lento;
            let mut v = Vec::new();
            for k in 0..tutto.len() / 768 {
                let q = p.passo();
                // Mai un vuoto: ogni passo della scheda è pieno.
                assert_eq!(q.len(), 768, "lento {lento}, passo {k}");
                v.extend(q);
            }
            v.extend(p.suona(80));
            assert!(v == tutto, "lento {lento}: {} campioni su {}", v.len(), tutto.len());
            assert_eq!((p.qui, p.m.playing), (3, false));
        }
        // Un brano solo, ripetuto.
        let mut p = App::new(&fs, &[b]);
        (p.ripeti, p.lento) = (true, 2);
        p.va(0);
        let v = p.suona(300);
        assert!(v[..210_003] == [&qb[..], &qb, &qb].concat(), "ripeti");
        // Mentre suona il secondo, il tempo è il suo.
        let mut p = App::new(&fs, &[a, b]);
        p.suona(125 + 50);
        assert!(p.m.track == Some(b) && p.m.pos.abs_diff(800) < 60, "{}", p.m.pos);
        // E un salto lì dentro è nel suo file.
        p.m.pos = 100;
        assert_eq!(p.passo()[0], qb[4_800]);
    }

    /// Con il brano dopo già in coda: un salto indietro, un altro brano, un'altra coda.
    #[test]
    fn si_cambia_idea_all_ultimo() {
        let mut fs = Fs::new();
        let (a, qa) = brano(&mut fs, "a.flac", 48_000, 96_000, |i| (i / 8) as i16);
        let (b, qb) = brano(&mut fs, "b.flac", 48_000, 96_000, |i| -((i / 8) as i16));
        let (c, qc) = brano(&mut fs, "c.flac", 48_000, 96_000, |i| (i % 100) as i16);
        let (lontano, ql) = brano(&mut fs, "l.flac", 44_100, 88_200, |i| 5 + (i / 8) as i16);
        let pronto = |s: &Suono, x| s.nastro.confine.is_some() && s.poi.as_ref().is_some_and(|p| p.0 == x);
        let mut p = App::new(&fs, &[a, b]);
        p.suona(90);
        assert!(pronto(&p.s, b));
        // Indietro: si risente questo, non quello in coda.
        p.m.pos = 500;
        assert_eq!(p.passo()[0], qa[24_000]);
        p.suona(50);
        assert!(pronto(&p.s, b));
        // Avanti a mano: il brano dopo parte dall'inizio, subito.
        p.va(1);
        assert!(p.passo() == qb[..768]);
        // Un altro brano dopo: quello in coda si toglie, e questo continua.
        let mut p = App::new(&fs, &[a, b]);
        let mut v = p.suona(90);
        p.m.poi = Some(c);
        p.coda[1] = c;
        v.extend(p.suona(100));
        assert!(v[..90 * 768] == qa[..90 * 768] && v[v.len() - 1000..] == qc[v.len() - 97_000..v.len() - 96_000], "altro dopo");
        // Pausa a cavallo del confine, poi si riprende: niente va perso.
        let mut p = App::new(&fs, &[a, b]);
        p.lento = 1;
        let mut v = p.suona(126);
        p.m.playing = false;
        assert!(p.suona(20).is_empty());
        p.m.playing = true;
        v.extend(p.suona(20));
        assert!(v[..96_000] == qa[..] && v[96_000..] == qb[..v.len() - 96_000], "pausa");
        // Un'altra frequenza: il file è già pronto, la voce si riapre.
        let mut p = App::new(&fs, &[a, lontano]);
        p.suona(90);
        assert!(p.s.nastro.confine.is_none() && matches!(&p.s.poi, Some((x, Some(_))) if *x == lontano));
        let v = p.suona(60);
        assert!(ql.windows(700).any(|w| w == &v[v.len() - 700..]), "altra frequenza");
        // L'app non risponde più: il brano dopo non va avanti da solo.
        let mut p = App::new(&fs, &[a, b]);
        p.lento = usize::MAX;
        p.suona(300);
        assert!(p.suona(50).is_empty() && p.m.pos == p.m.dur);
        // Si è svegliata: suona.
        p.va(1);
        assert!(p.passo() == qb[..768]);
    }

    /// A volume pari un brano forte e uno piano si sentono uguali; spento, i campioni sono quelli del file.
    #[test]
    fn i_brani_a_volume_pari() {
        let mut fs = Fs::new();
        let seno = |a: f64| move |i: usize| (a * (i as f64 * 0.05).sin()) as i16;
        let (a, qa) = brano(&mut fs, "a.flac", 48_000, 144_000, seno(30_000.0));
        let (b, _) = brano(&mut fs, "b.flac", 48_000, 144_000, seno(3_000.0));
        let picco = |q: &[i32]| q.iter().max().unwrap() >> 16;
        let mut p = App::new(&fs, &[a, b]);
        p.pari = true;
        let v = p.suona(370);
        assert_eq!(v.len(), 370 * 768);
        let (x, y) = (picco(&v[..143_000]), picco(&v[145_000..]));
        assert!(x < 12_000 && x.abs_diff(y) < x as u32 / 20, "{x} {y}");
        // Il cambio è proprio al confine.
        assert!(picco(&v[143_800..144_000]).abs_diff(x) < 200 && picco(&v[144_000..144_200]).abs_diff(y) < 200);
        p.va(0);
        p.pari = false;
        assert!(p.suona(50) == qa[..50 * 768]);
    }
}
