//! Il lettore di Proiettore. Un `Player` tiene i file aperti, il montaggio (`Edit`), il motore
//! audio e le immagini; la finestra chiama `tick` a ogni giro e chiede `frame` per disegnare.
//!
//! - **Orologio**: se c'è un suono che si decodifica, comanda l'audio (la posizione viene dal
//!   motore, meno quel che è ancora nella scheda); altrimenti si va a orologio. Così immagini
//!   e suono non si separano mai, anche a 0,25× e 4×.
//! - **Fotogrammi in ritardo**: `Movie::frame` decodifica in avanti dal fotogramma chiave giusto
//!   e i pacchetti intermedi non diventano mai pixel; se la finestra è in ritardo i fotogrammi
//!   si saltano (`Stats::dropped`), non si accumulano.
//! - **Passo esatto**: `step` va al fotogramma vero precedente o seguente, non a un tempo a caso.
use super::edit::Edit;
use super::info::{inspect, Info};
use crate::audio::Sink;
use crate::musica::engine::{Engine, Src};
use crate::musica::{cue_at, srt, Cue};
use alloc::rc::Rc;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use prisma::video::Movie;
use prisma::Image;

/// Velocità proposte (come il menu «Velocità» di QuickTime, più i quarti).
pub const SPEEDS: [f32; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 4.0];

/// Un file aperto.
struct Media {
    bytes: Rc<Vec<u8>>,
    info: Info,
    movie: Option<Movie>,
}

/// Quanti fotogrammi si sono mostrati e quanti saltati perché in ritardo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub shown: u32,
    pub dropped: u32,
}

pub struct Player {
    pub edit: Edit,
    media: Vec<Media>,
    pub playing: bool,
    /// Ha raggiunto la fine (e non si ripete).
    pub ended: bool,
    /// Posizione nel montaggio, ms.
    pub pos: u32,
    pub speed: f32,
    /// 0..=1.
    pub volume: f32,
    pub muted: bool,
    pub looping: bool,
    eng: Option<Engine<usize>>,
    /// Il motore suona la clip corrente.
    audio: bool,
    cur: usize,
    pub subs: Vec<Cue>,
    pub subs_on: bool,
    xf: Option<((usize, usize), Image)>,
    last: Option<(usize, usize)>,
    pub stats: Stats,
}

impl Player {
    /// Apre un file. Anche se non si decodifica (H.264…) si apre: si guarda l'ispettore e si taglia
    /// senza ricodificare. Errore solo se non è un file multimediale.
    pub fn open(path: &str, bytes: Vec<u8>) -> Result<Player, String> {
        let info = inspect(&bytes).ok_or("formato non riconosciuto / unknown format")?;
        let movie = if info.video_ok() { Movie::open(&bytes).ok() } else { None };
        let edit = Edit::new(path, info.ms.max(1));
        Ok(Player { edit, media: alloc::vec![Media { bytes: Rc::new(bytes), info, movie }], playing: false, ended: false, pos: 0, speed: 1.0, volume: 1.0, muted: false, looping: false, eng: None, audio: false, cur: usize::MAX, subs: Vec::new(), subs_on: true, xf: None, last: None, stats: Stats::default() })
    }

    /// Apre un montaggio già fatto: `load` dà i byte di ogni sorgente dal suo percorso.
    pub fn from_edit(edit: Edit, load: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Player, String> {
        let first = edit.sources.first().ok_or("montaggio vuoto / empty edit")?.0.clone();
        let mut p = Player::open(&first, load(&first).ok_or_else(|| format!("file illeggibile / cannot read {first}"))?)?;
        for (path, _) in edit.sources.iter().skip(1) {
            let b = load(path).ok_or_else(|| format!("file illeggibile / cannot read {path}"))?;
            let info = inspect(&b).ok_or("formato non riconosciuto / unknown format")?;
            let movie = if info.video_ok() { Movie::open(&b).ok() } else { None };
            p.media.push(Media { bytes: Rc::new(b), info, movie });
        }
        p.edit = edit;
        Ok(p)
    }

    /// Informazioni del primo file (quello che dà nome e formato alla finestra).
    pub fn info(&self) -> &Info {
        &self.media[0].info
    }
    pub fn info_of(&self, src: usize) -> Option<&Info> {
        self.media.get(src).map(|m| &m.info)
    }
    pub fn bytes_of(&self, src: usize) -> Option<Rc<Vec<u8>>> {
        self.media.get(src).map(|m| m.bytes.clone())
    }
    /// Si vede o si sente qualcosa.
    pub fn playable(&self) -> bool {
        self.media.iter().any(|m| m.info.playable())
    }
    /// Il montaggio ha immagini da mostrare.
    pub fn has_picture(&self) -> bool {
        self.media.iter().any(|m| m.movie.is_some())
    }
    pub fn ms(&self) -> u32 {
        self.edit.ms()
    }
    /// Dimensioni dell'immagine come si vede (dopo la rotazione).
    pub fn picture_size(&self) -> (u32, u32) {
        let i = self.info();
        self.edit.size(i.w, i.h)
    }
    /// Fotogrammi al secondo del file corrente (0 se non si sa).
    pub fn fps(&self) -> f32 {
        let s = self.edit.locate(self.pos).map_or(0, |(c, _)| self.edit.clips[c].src);
        self.media.get(s).and_then(|m| m.movie.as_ref()).map_or(0.0, |m| m.fps())
    }

    // ------------------------------------------------------------ trasporto

    pub fn play(&mut self) {
        if self.pos >= self.ms() {
            self.pos = 0;
            self.cur = usize::MAX;
        }
        (self.playing, self.ended) = (true, false);
    }
    pub fn pause(&mut self) {
        self.playing = false;
    }
    pub fn toggle(&mut self) {
        if self.playing { self.pause() } else { self.play() }
    }

    /// Va all'istante `ms` del montaggio.
    pub fn seek(&mut self, ms: u32) {
        self.pos = ms.min(self.ms());
        self.ended = false;
        // alla prossima `tick` il motore riparte da qui; un salto voluto non è un ritardo
        (self.cur, self.last) = (usize::MAX, None);
    }

    /// Avanti o indietro di `delta` ms.
    pub fn skip(&mut self, delta: i64) {
        self.seek((self.pos as i64 + delta).clamp(0, self.ms() as i64) as u32);
    }

    /// Un fotogramma avanti (`n` > 0) o indietro (`n` < 0): ferma e va al fotogramma vero.
    pub fn step(&mut self, n: i32) {
        self.pause();
        let Some((ci, src_ms)) = self.edit.locate(self.pos) else { return };
        let c = self.edit.clips[ci];
        let Some(mv) = self.media.get(c.src).and_then(|m| m.movie.as_ref()) else {
            // niente immagini: un passo vale 40 ms
            return self.skip(n as i64 * 40);
        };
        let idx = (mv.index_at(src_ms as u64) as i64 + n as i64).clamp(0, mv.frames() as i64 - 1) as usize;
        let t = mv.frame_ms(idx) as u32;
        // un fotogramma fuori dalla clip non si raggiunge: si resta ai bordi
        let t = t.clamp(c.from, c.to.saturating_sub(1).max(c.from));
        self.seek(self.edit.timeline(ci, t));
    }

    pub fn set_speed(&mut self, s: f32) {
        self.speed = s.clamp(0.25, 4.0);
        if let Some(e) = &mut self.eng {
            e.set_speed(self.speed);
        }
    }
    /// Il gradino di velocità successivo (o precedente).
    pub fn faster(&mut self) {
        let next = SPEEDS.iter().copied().find(|&s| s > self.speed + 0.001).unwrap_or(SPEEDS[SPEEDS.len() - 1]);
        self.set_speed(next);
    }
    pub fn slower(&mut self) {
        let prev = SPEEDS.iter().rev().copied().find(|&s| s < self.speed - 0.001).unwrap_or(SPEEDS[0]);
        self.set_speed(prev);
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        self.muted = false;
    }

    // ------------------------------------------------------------ il giro

    fn load_audio(&mut self, rate: u32) {
        self.audio = false;
        let Some((ci, src_ms)) = self.edit.locate(self.pos) else { return };
        let s = self.edit.clips[ci].src;
        self.cur = ci;
        let Some(m) = self.media.get(s).filter(|m| m.info.audio_ok()) else { return };
        if self.eng.as_ref().is_none_or(|e| e.rate != rate.max(8000)) {
            self.eng = Some(Engine::new(rate));
        }
        let e = self.eng.as_mut().unwrap();
        if e.key() != Some(&s) {
            match Src::open((*m.bytes).clone()) {
                Some(src) => e.play(s, src, 1.0),
                None => return,
            }
        }
        e.set_speed(self.speed);
        e.seek(src_ms);
        self.audio = true;
    }

    /// Avanza di `dt` ms (da 0 a 500: oltre si tronca) e, se c'è, scrive il suono in `out`.
    /// Vero se la posizione è cambiata (o è finito) e va ridisegnato.
    pub fn tick(&mut self, dt: u32, out: Option<&mut dyn Sink>) -> bool {
        if !self.playing {
            return false;
        }
        let dt = dt.min(500);
        let rate = out.as_ref().map_or(16000, |o| o.rate());
        let before = self.pos;
        let Some((ci, _)) = self.edit.locate(self.pos) else {
            self.playing = false;
            return true;
        };
        if self.cur != ci || self.eng.as_ref().is_some_and(|e| e.rate != rate.max(8000)) {
            self.load_audio(rate);
        }
        let mut moved = false;
        if self.audio {
            let vol = if self.muted { 0.0 } else { self.volume };
            let e = self.eng.as_mut().unwrap();
            e.set_speed(self.speed);
            let mut lat = 0;
            match out {
                Some(o) => {
                    // un quarto di secondo davanti alla scheda
                    let buffered = (o.rate() as usize).saturating_sub(o.room());
                    let want = (o.rate() as usize / 4).saturating_sub(buffered);
                    if want > 0 {
                        let mut buf = alloc::vec![0i16; want * 2];
                        e.render(&mut buf, vol);
                        o.write(&buf);
                    }
                    lat = ((o.rate() as usize).saturating_sub(o.room()) * 1000 / o.rate().max(1) as usize) as u32;
                }
                None => {
                    // senza scheda (prove, MCP) il motore avanza lo stesso
                    let n = (dt as usize * e.rate as usize / 1000).max(1);
                    let mut buf = alloc::vec![0i16; n * 2];
                    e.render(&mut buf, vol);
                }
            }
            if e.ended() {
                self.audio = false;
            } else {
                let src = e.pos_ms().saturating_sub((lat as f32 * self.speed) as u32);
                // mai indietro: dopo un salto la scheda ha ancora il suono vecchio
                self.pos = self.edit.timeline(ci, src).max(self.pos);
                moved = true;
            }
        }
        if !moved {
            self.pos += (dt as f32 * self.speed) as u32;
        }
        // fine della clip: la prossima, con il suono che riparte
        let end = self.edit.start(ci) + self.edit.clips[ci].ms();
        if self.pos >= end && ci + 1 < self.edit.clips.len() {
            self.pos = end;
            self.cur = usize::MAX;
        }
        if self.pos >= self.ms() {
            if self.looping {
                self.seek(0);
            } else {
                (self.pos, self.playing, self.ended) = (self.ms(), false, true);
            }
        }
        self.pos != before || self.ended
    }

    // ------------------------------------------------------------ immagini e testo

    /// Il fotogramma da mostrare ora, già ruotato e capovolto. `None` se non c'è immagine
    /// (solo audio, o codec che non sappiamo decodificare).
    pub fn frame(&mut self) -> Option<&Image> {
        let (ci, src_ms) = self.edit.locate(self.pos)?;
        let s = self.edit.clips[ci].src;
        let mv = self.media.get_mut(s)?.movie.as_mut()?;
        let idx = mv.index_at(src_ms as u64);
        if self.last != Some((s, idx)) {
            if let Some((ls, li)) = self.last {
                if self.playing && ls == s && idx > li + 1 {
                    self.stats.dropped += (idx - li - 1) as u32;
                }
            }
            self.stats.shown += 1;
            self.last = Some((s, idx));
        }
        if !self.edit.transformed() {
            return mv.frame(src_ms as u64);
        }
        if self.xf.as_ref().map(|x| x.0) != Some((s, idx)) {
            let img = self.edit.apply(mv.frame(src_ms as u64)?);
            self.xf = Some(((s, idx), img));
        }
        self.xf.as_ref().map(|x| &x.1)
    }

    /// Legge i sottotitoli SRT; vero se ne ha trovati.
    pub fn load_subtitles(&mut self, text: &str) -> bool {
        self.subs = srt(text);
        self.subs_on = true;
        !self.subs.is_empty()
    }

    /// Il sottotitolo di adesso (sottotitoli sul primo file).
    pub fn subtitle(&self) -> Option<&str> {
        if !self.subs_on {
            return None;
        }
        let (ci, src_ms) = self.edit.locate(self.pos)?;
        (self.edit.clips[ci].src == 0).then(|| cue_at(&self.subs, src_ms).map(|c| c.text.as_str())).flatten()
    }

    // ------------------------------------------------------------ montaggio

    /// Dopo una modifica: la posizione resta dentro, immagini e suono si ricaricano.
    fn edited(&mut self) {
        self.pos = self.pos.min(self.ms());
        (self.cur, self.xf, self.last) = (usize::MAX, None, None);
    }

    /// Taglia (Trim) al tratto da `a` a `b` ms; la testina va all'inizio del nuovo tratto.
    pub fn trim(&mut self, a: u32, b: u32) -> Result<(), String> {
        self.edit.trim(a, b)?;
        self.pos = 0;
        self.edited();
        Ok(())
    }
    /// Dividi clip alla testina.
    pub fn split(&mut self) -> bool {
        let ok = self.edit.split(self.pos);
        self.edited();
        ok
    }
    pub fn delete_clip(&mut self, i: usize) -> Result<(), String> {
        self.edit.delete(i)?;
        self.edited();
        Ok(())
    }
    pub fn rotate(&mut self, clockwise: bool) {
        self.edit.rotate(clockwise);
        self.edited();
    }
    pub fn flip(&mut self, horizontal: bool) {
        if horizontal { self.edit.flip_horizontal() } else { self.edit.flip_vertical() }
        self.edited();
    }
    pub fn undo(&mut self) -> bool {
        let ok = self.edit.undo();
        self.edited();
        ok
    }
    pub fn redo(&mut self) -> bool {
        let ok = self.edit.redo();
        self.edited();
        ok
    }
    /// Aggiungi clip in fondo: un altro file intero.
    pub fn append(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), String> {
        let info = inspect(&bytes).ok_or("formato non riconosciuto / unknown format")?;
        let ms = info.ms.max(1);
        let known = self.edit.sources.iter().position(|(p, m)| p == path && *m == ms);
        if known.is_none() {
            let movie = if info.video_ok() { Movie::open(&bytes).ok() } else { None };
            self.media.push(Media { bytes: Rc::new(bytes), info, movie });
        }
        self.edit.append(path, ms);
        self.edited();
        Ok(())
    }
}
