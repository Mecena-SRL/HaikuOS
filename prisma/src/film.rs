//! Un filmato letto a flusso: immagini e suono escono in ordine di tempo un pacchetto alla volta, e in memoria restano solo i
//! pacchetti dei prossimi istanti. Un film di qualunque lunghezza costa come uno corto. È quello di Proiettore
//! (`apps/proiettore`); `video::Movie` e `audio::Stream` restano per chi ha già tutto il file in memoria.
//!
//! Immagini e suono leggono il file ognuno per conto suo: così un file che li tiene lontani non riempie la memoria, e chi legge
//! (`ReadAt`) tiene da parte gli ultimi blocchi. MP4, MOV, Matroska e WebM si leggono così; gli altri contenitori
//! (AVI, MPEG-TS, Ogg, IVF, Y4M) tutti insieme, se ci stanno.
use crate::audio::stream::{heard, packets};
use crate::codec::AudioDecoder;
use crate::container::{self, Format, Packet, ReadAt, Reader, Track};
use crate::mem::Free;
use crate::video::{Decoder, Shot};
use crate::{Error, Result};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::{boxed::Box, rc::Rc, vec, vec::Vec};

/// Pacchetti che si guardano avanti per sapere se un fotogramma è il prossimo nel tempo: i codec ne tengono da parte al più 16.
const AHEAD: usize = 17;

/// Da dove vengono i pacchetti di una traccia.
enum Source {
    Flow(Box<Reader>),
    /// Quelli della traccia, in ordine di file, e il prossimo.
    All(Rc<Vec<Packet>>, usize),
}

impl Source {
    fn next(&mut self, read: &mut ReadAt) -> Option<Packet> {
        match self {
            // Un file rovinato finisce dove si rompe.
            Source::Flow(r) => r.next(read).ok().flatten(),
            Source::All(v, i) => {
                *i += 1;
                v.get(*i - 1).cloned()
            }
        }
    }

    fn seek(&mut self, t: &Track, ms: u64, read: &mut ReadAt) {
        match self {
            Source::Flow(r) => _ = r.seek(t.id, ms, read),
            Source::All(v, i) => *i = v.iter().rposition(|p| p.key && time(t, p.pts) <= ms).unwrap_or(0),
        }
    }
}

/// L'istante in millisecondi di un tempo della traccia.
fn time(t: &Track, pts: i64) -> u64 {
    (pts.max(0) as u128 * 1000 / t.timescale.max(1) as u128) as u64
}

/// Che cosa ha dato un passo.
pub enum Step {
    /// Il prossimo fotogramma e il millisecondo da cui si vede.
    Shot(u64, Shot),
    /// Un pacchetto è andato, ma non c'è ancora un fotogramma: si richiama.
    More,
    End,
}

/// Le immagini.
pub struct Pictures {
    pub track: Track,
    src: Source,
    dec: Decoder,
    ahead: VecDeque<Packet>,
    /// Fotogrammi pronti che aspettano il loro turno, per tempo.
    ready: BTreeMap<i64, Shot>,
    /// Dopo un salto: l'istante cercato, finché non se ne vede il fotogramma.
    want: Option<u64>,
    /// Dopo un salto si aspetta un fotogramma chiave.
    cold: bool,
    ended: bool,
}

impl Pictures {
    fn new(track: Track, src: Source) -> Result<Pictures> {
        let dec = Decoder::new(&track)?;
        Ok(Pictures { track, src, dec, ahead: VecDeque::new(), ready: BTreeMap::new(), want: None, cold: false, ended: false })
    }

    /// Un pacchetto avanti.
    pub fn step(&mut self, read: &mut ReadAt) -> Step {
        while !self.ended && self.ahead.len() < AHEAD {
            match self.src.next(read) {
                // Prima del fotogramma chiave non c'è niente da decodificare.
                Some(p) if self.cold && !p.key => {}
                Some(p) => {
                    self.cold = false;
                    self.ahead.push_back(p);
                }
                // Nessun fotogramma chiave fino in fondo: allora si comincia dal primo pacchetto, com'è.
                None if self.cold => {
                    self.src.seek(&self.track, 0, read);
                    self.cold = false;
                }
                None => self.ended = true,
            }
        }
        let next = self.ahead.iter().map(|p| p.pts).min();
        if let Some(e) = self.ready.first_entry().filter(|e| next.is_none_or(|n| *e.key() < n)) {
            let (pts, s) = e.remove_entry();
            // Dopo un salto si vede l'ultimo fotogramma entro l'istante cercato: quelli prima no.
            let after = self.ready.keys().next().copied().into_iter().chain(next).min();
            if let Some(w) = self.want {
                if after.is_some_and(|a| time(&self.track, a) <= w) {
                    return Step::More;
                }
                self.want = None;
            }
            return Step::Shot(time(&self.track, pts), s);
        }
        let Some(p) = self.ahead.pop_front() else { return Step::End };
        // Nessuno vedrà questo: al decoder basta aggiornare i riferimenti.
        let unseen = self.want.is_some_and(|w| self.ahead.iter().any(|q| q.pts > p.pts && time(&self.track, q.pts) <= w));
        if unseen && self.dec.skip(&p.data) {
            return Step::More;
        }
        if let Ok(Some(s)) = self.dec.decode(&p.data) {
            if !unseen {
                self.ready.insert(p.pts, s);
            }
        }
        Step::More
    }

    /// Il prossimo fotogramma sarà quello che si vede all'istante `ms`; ci si arriva a passi (`step`).
    pub fn seek(&mut self, ms: u64, read: &mut ReadAt) {
        self.src.seek(&self.track, ms, read);
        self.dec.reset();
        self.ahead.clear();
        self.ready.clear();
        (self.want, self.cold, self.ended) = (Some(ms), true, false);
    }

    /// Dopo un salto il fotogramma cercato non è ancora arrivato.
    pub fn seeking(&self) -> bool {
        self.want.is_some()
    }
}

/// Il suono: campioni a 32 bit interlacciati, di fila dal punto cercato. I buchi della traccia diventano silenzio.
pub struct Sound {
    pub track: Track,
    src: Source,
    dec: Box<dyn AudioDecoder>,
    first: Option<Packet>,
    /// Quanto spostare i tempi dei pacchetti, in campioni: l'avvio del decoder, che non si ascolta.
    shift: i64,
    /// Il prossimo campione da dare, dall'inizio del filmato, e se dopo un salto si scalda ancora il decoder.
    at: i64,
    cold: bool,
}

/// Silenzio per volta, e un pacchetto più lontano di così (in millisecondi) è un buco vero, non un tempo arrotondato.
const QUIET: i64 = 4096;
const GAP: i64 = 60;
/// Dopo un salto il decoder si scalda su questi millisecondi prima del punto: bastano a ogni codec (Opus ne chiede 80).
const WARM: i64 = 200;

impl Sound {
    fn new(track: Track, mut src: Source, read: &mut ReadAt) -> Result<Sound> {
        let first = src.next(read).ok_or(Error::Eof)?;
        let dec = packets(&track, &first.data)?;
        // Un file rovinato può dire qualunque cosa.
        if !(4_000..=768_000).contains(&dec.rate()) || !(1..=32).contains(&dec.channels()) {
            return Err(Error::Unsupported);
        }
        let mut s = Sound { track, src, dec, first: None, shift: 0, at: 0, cold: false };
        if s.dec.delay() > 0 {
            // Il decoder lo sa da sé: un tempo prima dello zero dice la stessa cosa, e non conta due volte.
            s.shift = s.dec.delay() as i64 + s.sample(first.pts.min(0));
        }
        s.first = Some(first);
        Ok(s)
    }

    pub fn rate(&self) -> u32 {
        self.dec.rate()
    }
    pub fn channels(&self) -> u16 {
        self.dec.channels()
    }

    /// Il campione a cui comincia un pacchetto.
    fn sample(&self, pts: i64) -> i64 {
        (pts as i128 * self.dec.rate() as i128 / self.track.timescale.max(1) as i128).clamp(-(1 << 50), 1 << 50) as i64 - self.shift
    }

    /// Accoda a `out` il suono che segue; falso alla fine. Può non aggiungere niente, e riprendere dopo.
    pub fn next(&mut self, read: &mut ReadAt, out: &mut Vec<i32>) -> bool {
        let (rate, ch) = (self.dec.rate() as i64, self.dec.channels() as usize);
        let Some(p) = self.first.take().or_else(|| self.src.next(read)) else { return false };
        let start = self.sample(p.pts);
        let n = self.dec.samples(&p.data) as i64;
        if self.cold && start + n < self.at - rate * WARM / 1000 {
            return true;
        }
        // Un buco: silenzio, e il pacchetto aspetta.
        let hole = start - self.at;
        if hole > rate * GAP / 1000 {
            let q = hole.min(QUIET);
            out.resize(out.len() + q as usize * ch, 0);
            self.at += q;
            self.first = Some(p);
            return true;
        }
        let from = out.len();
        if self.dec.decode(&p.data, out).is_err() {
            // Un pacchetto rotto tace, ma il tempo passa lo stesso.
            out.truncate(from);
            out.resize(from + (n.clamp(0, 1 << 16) as usize) * ch, 0);
        }
        let got = (out.len() - from) / ch;
        // Dopo un salto, e all'inizio, si butta ciò che viene prima del punto; poi i pacchetti vanno in fila.
        let cut = if self.cold || self.at == 0 { (self.at - start).clamp(0, got as i64) as usize } else { 0 };
        out.drain(from..from + cut * ch);
        if cut < got {
            self.cold = false;
        }
        self.at += (got - cut) as i64;
        true
    }

    /// Riparte dall'istante `ms`.
    pub fn seek(&mut self, ms: u64, read: &mut ReadAt) {
        self.src.seek(&self.track, ms.saturating_sub(WARM as u64), read);
        self.dec.reset();
        (self.first, self.cold) = (None, true);
        self.at = (ms.min(1 << 40) * self.dec.rate() as u64 / 1000) as i64;
    }

    /// Il millisecondo del prossimo campione che darà `next`.
    pub fn ms(&self) -> u64 {
        self.at.max(0) as u64 * 1000 / self.dec.rate() as u64
    }
}

/// Un filmato aperto: una traccia di immagini, una di suono, o tutte e due.
pub struct Film {
    pub pictures: Option<Pictures>,
    pub sound: Option<Sound>,
    pub format: Format,
    pub meta: container::Meta,
    /// Tutte le tracce, anche quelle che non si leggono.
    pub tracks: Vec<Track>,
    pub ms: u64,
}

impl Film {
    /// `len`: lunghezza del file. Errore se dentro non c'è niente da vedere né da sentire.
    pub fn open(len: u64, read: &mut ReadAt) -> Result<Film> {
        let free = Free::default();
        let mut head = vec![0; len.min(4096) as usize];
        let n = read(0, &mut head).min(head.len());
        let format = container::sniff(&head[..n]).ok_or(Error::Format)?;
        let flow = matches!(format, Format::Mp4 | Format::Mkv);
        let (tracks, meta, mut all) = if flow {
            let r = Reader::within(len, free, read)?;
            (r.tracks, r.meta, Vec::new())
        } else {
            let n = usize::try_from(len).map_err(|_| Error::Unsupported)?;
            // Il file e i suoi pacchetti, per un momento, stanno in memoria insieme.
            free.need(n.saturating_mul(2))?;
            let mut b = vec![0; n];
            let mut at = 0;
            while at < n {
                match read(at as u64, &mut b[at..]) {
                    0 => return Err(Error::Eof),
                    k => at += k,
                }
            }
            let d = container::demux_within(&b, free)?;
            (d.tracks, d.meta, d.packets)
        };
        let mut source = |t: &Track, read: &mut ReadAt| -> Result<Source> {
            Ok(if flow {
                let mut r = Reader::within(len, free, read)?;
                r.only(t.id);
                Source::Flow(Box::new(r))
            } else {
                Source::All(Rc::new(container::take(&mut all, t)?), 0)
            })
        };
        let (mut pictures, mut sound) = (None, None);
        for t in tracks.iter().filter(|t| t.video) {
            // Un decoder che non c'è, o un profilo che non sa leggere: si prova la traccia dopo.
            if pictures.is_none() && Decoder::new(t).is_ok() {
                pictures = Pictures::new(t.clone(), source(t, read)?).ok();
            }
        }
        for t in tracks.iter().filter(|t| heard(t)) {
            if sound.is_none() {
                let s = source(t, read)?;
                sound = Sound::new(t.clone(), s, read).ok();
            }
        }
        if pictures.is_none() && sound.is_none() {
            return Err(Error::Unsupported);
        }
        let last = |s: &Source, t: &Track| match s {
            Source::All(v, _) => v.iter().map(|p| time(t, p.pts)).max().unwrap_or(0),
            Source::Flow(_) => 0,
        };
        let ms = tracks.iter().map(|t| t.duration_ms).max().unwrap_or(0);
        let ms = ms.max(pictures.as_ref().map_or(0, |p| last(&p.src, &p.track))).max(sound.as_ref().map_or(0, |s| last(&s.src, &s.track)));
        Ok(Film { pictures, sound, format, meta, tracks, ms })
    }
}

#[cfg(test)]
mod tests;
