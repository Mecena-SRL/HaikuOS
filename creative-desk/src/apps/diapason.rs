//! Diapason: lo studio musicale alla GarageBand. Il brano è `suite::diapason::Song` (lo
//! stesso degli agenti MCP); qui il disegno, i gesti e il suono sull'uscita comune.
//!
//! - Selettore di progetti (modelli e recenti) quando si apre senza file o con Cmd N.
//! - Barra unificata: libreria, Smart Controls, editor; trasporto (inizio, ▶, ●, ciclo),
//!   display LCD (battuta.battito, tempo, tonalità, metrica), metronomo e conteggio; loop e
//!   mixer a destra.
//! - Libreria dei suoni nella barra laterale; tracce con intestazioni (icona, nome, muto,
//!   solo, registra, volume), regioni verdi (MIDI), blu (audio) e gialle (batterista),
//!   righello con ciclo e testina, marcatori di arrangiamento trascinabili, automazione di
//!   volume e panorama sulla traccia, traccia master.
//! - Pannello in basso: Smart Controls (manopole, EQ con la curva, effetti e Amp Designer),
//!   editor (rullo di pianoforte, forma d'onda, batterista con piano XY), tastiera.
//! - Browser dei loop con ascolto; vista mixer; esportazione WAV/FLAC/AIFF.
//! Ogni modifica è annullabile (Cmd Z) e riscrive subito il file `.diapason`.
use crate::app::*;
use crate::fs::{Fs, Id, Kind as FsKind};
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui::{self, TextField};
use alloc::collections::BTreeMap;
use alloc::{format, string::String, vec, vec::Vec};
use suite::audio::Sink;
use suite::diapason::gen::{self, loop_at, GENRES, INSTS, TEMPLATES};
use suite::diapason::sound::{self, Engine, CATS, PATCHES};
use suite::diapason::{drummers, key_name, name, Amp, Body, Kind, Note, Region, Song, Track, AMPS, EQ_HZ, EQ_NAMES, HATS, KICK, MAX_BARS, PERC, SECTIONS, TOMS, TPQ};

mod studio;
use studio::{S, SD};

const LIB_W: i32 = 232;
const LOOPS_W: i32 = 304;
/// Traccia master nelle selezioni.
const MASTER: usize = usize::MAX;

// Studio scuro alla GarageBand (le cornici seguono il tema).
const WS: Color = rgb(0x1C1C1E);
const LANE: Color = rgb(0x232325);
const LANE_SEL: Color = rgb(0x2A2F3A);
const HDR: Color = rgb(0x2C2C2E);
const HDR_SEL: Color = rgb(0x3A4150);
const GRID: Color = rgb(0x2E2E31);
const BARLINE: Color = rgb(0x434347);
const TX: Color = rgb(0xEDEDF0);
const TX2: Color = rgb(0x9D9DA4);
const TX3: Color = rgb(0x6B6B72);
const PANEL: Color = rgb(0x28282A);
const PANEL2: Color = rgb(0x323235);
const GREEN: Color = rgb(0x5DBF4F);
const BLUE: Color = rgb(0x3F95E6);
const YELLOW: Color = rgb(0xE9C440);
const CYCLE: Color = rgb(0xE7B92B);
const RED: Color = rgb(0xFF453A);
/// Colori delle categorie della libreria (tasselli delle tracce).
const CAT_COL: [(u32, u32); 11] = [(0x7D7AFF, 0x4B48D6), (0x64D2FF, 0x0A84FF), (0xFF6482, 0xD62E56), (0xFFB340, 0xE0780A), (0xC77DFF, 0x8E44C9), (0xC9A27A, 0x8C6A45), (0x63E06A, 0x248A3D), (0xFFD84D, 0xD9A400), (0x5AC8FA, 0x0A7AE0), (0xA0A0A8, 0x5E5E66), (0x9FA6B2, 0x5B6272)];
const CAT_SYM: [Sym; 11] = [Sym::Piano, Sym::Piano, Sym::Synth, Sym::Guitar, Sym::Guitar, Sym::Strings, Sym::Music, Sym::Drum, Sym::Mic, Sym::Amp, Sym::Mixer];
/// Griglie del rullo: tick e nomi.
const GRIDS: [(u32, &str); 5] = [(960, "1/4"), (480, "1/8"), (240, "1/16"), (120, "1/32"), (320, "1/8T")];
/// Tastiera musicale: tasto → semitono dal Do dell'ottava scelta.
const TYPING: [(char, u8); 13] = [('a', 0), ('w', 1), ('s', 2), ('e', 3), ('d', 4), ('f', 5), ('t', 6), ('g', 7), ('y', 8), ('h', 9), ('u', 10), ('j', 11), ('k', 12)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Panel {
    None,
    Smart,
    Editor,
    Keys,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Tool(u8),
    Template(usize),
    Recent(Id),
    ChooserNew,
    ChooserGo,
    ChooserCancel,
    Cat(usize),
    Patch(u16),
    Head(usize),
    Mute(usize),
    Solo(usize),
    Arm(usize),
    Vol(usize),
    AutoBtn(usize),
    AutoParam,
    Lane(usize),
    Region(usize, usize),
    Edge(usize, usize),
    Ruler,
    CycleBand,
    Marker(usize),
    MarkerAdd,
    AddTrack,
    Tab(Panel),
    SmartTab(u8),
    Knob(u8),
    EqOn,
    EqBand(u8),
    FxPower(u8),
    FxKnob(u8),
    AmpModel(u8),
    Drummer(u8),
    Xy,
    Piece(u8),
    Grid(u8),
    Quantize,
    Transpose(i8),
    Roll,
    VelLane,
    Wave,
    Gain,
    Loop(u16),
    LoopAdd(u16),
    Genre(u8),
    Inst(u8),
    LoopSearch,
    PianoKey(u8),
    Octave(i8),
    KeyVel,
    MixFader(usize),
    MixPan(usize),
    MixSend(usize, u8),
    MixFx(usize, u8),
    Format(u8),
    ExportGo,
    Cancel,
    NewTrack(u8),
    NewTrackGo,
    Block,
    Pad,
    S(S),
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// Regione: traccia, indice, tick di presa dentro la regione.
    Move(usize, usize, u32),
    Resize(usize, usize),
    Knob(u8, i32, u8),
    Fader(usize, i32, u8),
    Pan(usize, i32, i8),
    Send(usize, u8, i32, u8),
    Vol(usize),
    Xy,
    Eq(u8, i32, i8),
    /// Nota del rullo: indice, tick e altezza di presa, ridimensiona.
    Note(usize, i32, i32, bool),
    Vel(usize),
    Marker(usize, i32, u32),
    Cycle(u32),
    Scrub,
    Auto(usize, usize),
    Gain(i32, i8),
    Key(u8),
    LoopDrop(u16),
    KeyVel,
    S(SD),
}

/// Cosa sta suonando: il brano (anche in registrazione), l'ascolto di un loop o solo la
/// tastiera dal vivo.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Play,
    Rec,
    Preview(u16),
    Monitor,
}

struct Snd {
    eng: Engine,
    mode: Mode,
    /// Ultimo istante dell'orologio (senza scheda il motore avanza col tempo).
    ms: u32,
    /// Fotogrammi già nel buffer della scheda (per mostrare la testina giusta).
    lag: u64,
}

pub struct Diapason {
    pub file: Option<Id>,
    pub doc: Song,
    chooser: bool,
    tpl: usize,
    mixer: bool,
    lib: bool,
    loops: bool,
    panel: Panel,
    smart_tab: u8,
    cat: usize,
    sel: usize,
    region: Option<usize>,
    notes_sel: Vec<usize>,
    auto_pan: bool,
    show_master: bool,
    /// Testina in tick da fermi e inizio della riproduzione.
    head: u32,
    snd: Option<Snd>,
    stale: bool,
    rebuilt: u32,
    /// Registrazione: tick di partenza e note (assolute) suonate.
    rec: Vec<Note>,
    rec_from: u32,
    loop_q: TextField,
    loop_focus: bool,
    genre: Option<u8>,
    inst: Option<u8>,
    loop_scroll: i32,
    octave: i8,
    vel: u8,
    /// Note dal vivo da rilasciare: (altezza, istante).
    held: Vec<(u8, u32)>,
    grid: u8,
    roll_lo: u8,
    roll_for: (usize, Option<usize>, i32),
    /// Zoom (punti per battuta) e scorrimenti della linea del tempo.
    px_bar: i32,
    sx: u32,
    sy: i32,
    hits: Vec<(Rect, Hit)>,
    tool: Vec<(Rect, Hit)>,
    drag: Option<Drag>,
    undo: Vec<Song>,
    redo: Vec<Song>,
    waves: BTreeMap<(u16, i8, u32, u8), Vec<u8>>,
    export: Option<u8>,
    new_track: bool,
    /// Tipo scelto nel foglio Nuova traccia e posizione del puntatore (per l'evidenza).
    nt: u8,
    mouse: (i32, i32),
    meters: (Vec<[f32; 2]>, [f32; 2]),
    /// Geometria dell'ultimo disegno per i gesti.
    lanes: Rect,
    roll: Rect,
    roll_rows: i32,
    xy: Rect,
    wave: Rect,
    eqr: Rect,
    compact: bool,
    now: u32,
    st: studio::St,
}

fn stem(n: &str) -> &str {
    n.rsplit_once('.').map_or(n, |x| x.0)
}

impl Diapason {
    pub fn new(fs: &Fs, file: Option<Id>) -> Diapason {
        let doc = file.and_then(|f| fs.text(f)).and_then(|t| Song::from_text(t).ok());
        let chooser = doc.is_none();
        let mut d = Diapason {
            file,
            doc: doc.unwrap_or_default(),
            chooser,
            tpl: 4,
            mixer: false,
            lib: false,
            loops: false,
            panel: Panel::Smart,
            smart_tab: 0,
            cat: 0,
            sel: 0,
            region: None,
            notes_sel: Vec::new(),
            auto_pan: false,
            show_master: false,
            head: 0,
            snd: None,
            stale: false,
            rebuilt: 0,
            rec: Vec::new(),
            rec_from: 0,
            loop_q: TextField::default(),
            loop_focus: false,
            genre: None,
            inst: None,
            loop_scroll: 0,
            octave: 4,
            vel: 96,
            held: Vec::new(),
            grid: 2,
            roll_lo: 48,
            roll_for: (usize::MAX, None, 0),
            px_bar: 0,
            sx: 0,
            sy: 0,
            hits: Vec::new(),
            tool: Vec::new(),
            drag: None,
            undo: Vec::new(),
            redo: Vec::new(),
            waves: BTreeMap::new(),
            export: None,
            new_track: false,
            nt: 0,
            mouse: (0, 0),
            meters: (Vec::new(), [-90.0; 2]),
            lanes: Rect::default(),
            roll: Rect::default(),
            roll_rows: 1,
            xy: Rect::default(),
            wave: Rect::default(),
            eqr: Rect::default(),
            compact: false,
            now: 0,
            st: Default::default(),
        };
        d.cat = d.track().map_or(0, |t| t.patch().cat as usize);
        d
    }

    fn track(&self) -> Option<&Track> {
        if self.sel == MASTER { Some(&self.doc.master) } else { self.doc.tracks.get(self.sel) }
    }
    fn track_mut(&mut self) -> Option<&mut Track> {
        if self.sel == MASTER { Some(&mut self.doc.master) } else { self.doc.tracks.get_mut(self.sel) }
    }
    fn reg(&self) -> Option<&Region> {
        self.doc.tracks.get(self.sel)?.regions.get(self.region?)
    }

    fn save(&self, fs: &mut Fs) {
        if let Some(f) = self.file.filter(|&f| fs.exists(f)) {
            fs.write(f, self.doc.to_text().into_bytes());
        }
    }

    /// Inizio di una modifica (un passo di annulla anche per i trascinamenti lunghi).
    fn begin(&mut self) {
        self.undo.push(self.doc.clone());
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    /// Fine di una modifica: salva, e chi suona la prende.
    fn done(&mut self, cx: &mut Ctx) {
        self.fix();
        self.save(cx.fs);
        self.stale = true;
    }
    fn edit(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut Song)) {
        self.begin();
        f(&mut self.doc);
        self.done(cx);
    }
    fn undo(&mut self, cx: &mut Ctx, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        if let Some(s) = from.pop() {
            to.push(core::mem::replace(&mut self.doc, s));
            self.notes_sel.clear();
            self.done(cx);
        }
    }
    /// Selezioni sempre valide dopo una modifica.
    fn fix(&mut self) {
        if self.sel != MASTER && self.sel >= self.doc.tracks.len() {
            self.sel = self.doc.tracks.len().saturating_sub(1);
        }
        if self.region.is_some_and(|r| self.doc.tracks.get(self.sel).is_none_or(|t| r >= t.regions.len())) {
            self.region = None;
        }
        let n = self.reg().map_or(0, |r| r.notes().len());
        self.notes_sel.retain(|&i| i < n);
    }

    // ------------------------------------------------------------ suono

    fn rate(cx: &Ctx) -> u32 {
        if cx.media.out.live() { cx.media.out.rate() } else { 22_050 }
    }

    /// Posizione mostrata (tick): quella del motore meno ciò che aspetta nella scheda.
    fn pos(&self) -> u32 {
        match &self.snd {
            Some(s) if matches!(s.mode, Mode::Play | Mode::Rec) => {
                let lag = (s.lag * self.doc.bpm as u64 * TPQ as u64 / (s.eng.rate() as u64 * 60)) as u32;
                s.eng.tick().saturating_sub(lag)
            }
            _ => self.head,
        }
    }
    fn playing(&self) -> bool {
        self.snd.as_ref().is_some_and(|s| matches!(s.mode, Mode::Play | Mode::Rec))
    }
    fn recording(&self) -> bool {
        self.snd.as_ref().is_some_and(|s| s.mode == Mode::Rec)
    }

    fn live_track(&self) -> Option<usize> {
        (self.sel != MASTER && self.doc.tracks.get(self.sel).is_some_and(|t| t.kind != Kind::Audio)).then_some(self.sel)
    }

    /// Che cosa si sente in quel modo, e su quale traccia vanno le note suonate a mano.
    fn heard(&self, mode: Mode) -> (Song, Option<usize>) {
        match mode {
            Mode::Preview(id) => {
                let l = loop_at(id);
                let mut s = Song { bpm: self.doc.bpm, key: self.doc.key, minor: self.doc.minor, ..Song::default() };
                let t = s.add_track(gen::loop_track(&l), Some(l.patch));
                s.tracks[t].regions.push(Region::new(0, l.bars * suite::diapason::BATTUTA * 8, &l.name, Body::Loop(id)));
                (s, None)
            }
            Mode::Monitor => {
                let mut s = Song { tracks: self.track().filter(|_| self.sel != MASTER).cloned().into_iter().collect(), ..self.doc.clone() };
                s.tracks.iter_mut().for_each(|t| t.regions.clear());
                (s, Some(0))
            }
            _ => (self.playing_song(), self.live_track()),
        }
    }

    fn start(&mut self, cx: &mut Ctx, mode: Mode) {
        let rate = Self::rate(cx);
        let (song, live) = self.heard(mode);
        let mut eng = self.engine(cx, &song, rate, live);
        if matches!(mode, Mode::Play | Mode::Rec) {
            eng.seek(self.head);
            if mode == Mode::Rec && self.doc.count_in {
                eng.count_in();
            }
        }
        cx.media.out.claim(AppKind::Diapason);
        self.snd = Some(Snd { eng, mode, ms: cx.now_ms, lag: 0 });
        self.rebuilt = cx.now_ms;
        self.stale = false;
    }

    fn stop(&mut self, cx: &mut Ctx) {
        if let Some(s) = self.snd.take() {
            if matches!(s.mode, Mode::Play | Mode::Rec) {
                self.head = self.pos_of(&s);
            }
            if s.mode == Mode::Rec {
                self.keep_take(cx);
            }
            cx.media.out.release(AppKind::Diapason);
        }
    }
    fn pos_of(&self, s: &Snd) -> u32 {
        let lag = (s.lag * self.doc.bpm as u64 * TPQ as u64 / (s.eng.rate() as u64 * 60)) as u32;
        s.eng.tick().saturating_sub(lag)
    }

    fn toggle(&mut self, cx: &mut Ctx) {
        if self.playing() {
            self.stop(cx);
        } else {
            self.stop(cx);
            self.start(cx, Mode::Play);
        }
    }

    fn record(&mut self, cx: &mut Ctx) {
        if self.recording() {
            return self.stop(cx);
        }
        self.stop(cx);
        // traccia armata, o la selezionata se è uno strumento
        let t = self.doc.tracks.iter().position(|t| t.arm && t.kind != Kind::Audio).or(self.live_track().filter(|&t| self.doc.tracks[t].kind == Kind::Inst));
        let Some(t) = t else {
            cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Niente da registrare".into(), body: "Seleziona una traccia strumento: l'ingresso audio non c'è.".into() });
            return;
        };
        self.sel = t;
        self.doc.tracks[t].arm = true;
        self.rec.clear();
        self.rec_from = self.head / self.doc.bar() * self.doc.bar();
        self.head = self.rec_from;
        self.start(cx, Mode::Rec);
    }

    /// Fine della registrazione: le note vanno nella regione MIDI sotto l'inizio o in una nuova.
    fn keep_take(&mut self, cx: &mut Ctx) {
        let notes = core::mem::take(&mut self.rec);
        let Some(t) = self.doc.tracks.iter().position(|t| t.arm) else { return };
        if notes.is_empty() {
            return;
        }
        let bar = self.doc.bar();
        let end = notes.iter().map(Note::end).max().unwrap_or(0).div_ceil(bar) * bar;
        let from = self.rec_from.min(notes[0].at / bar * bar);
        self.edit(cx, |s| {
            let tr = &mut s.tracks[t];
            let hit = tr.regions.iter().position(|r| matches!(r.body, Body::Midi(_)) && r.at <= from && from < r.end().max(r.at + 1));
            let i = hit.unwrap_or_else(|| {
                tr.regions.push(Region::new(from, (end - from).max(bar), "Registrazione", Body::Midi(Vec::new())));
                tr.regions.len() - 1
            });
            let r = &mut tr.regions[i];
            r.len = r.len.max(end.saturating_sub(r.at));
            let at = r.at;
            if let Body::Midi(v) = &mut r.body {
                v.extend(notes.iter().map(|n| Note { at: n.at - at.min(n.at), ..*n }));
                v.sort_by_key(|n| (n.at, n.key));
            }
        });
        self.region = self.doc.tracks[t].regions.iter().position(|r| r.at <= from && from < r.end());
    }

    /// Nota dal vivo (tastiera a schermo o musicale): suona, e in registrazione si scrive.
    fn play_note(&mut self, cx: &mut Ctx, key: u8, on: bool) {
        if on && self.snd.as_ref().is_none_or(|s| matches!(s.mode, Mode::Preview(_))) {
            self.start(cx, Mode::Monitor);
        }
        let pos = self.pos();
        if let Some(s) = self.snd.as_mut() {
            s.eng.play(key, if on { self.vel } else { 0 });
            if s.mode == Mode::Rec && on && !s.eng.counting() {
                let grid = GRIDS[self.grid as usize].0;
                self.rec.push(Note { at: pos, len: grid.max(240), key, vel: self.vel });
            }
        }
        if on {
            self.held.retain(|h| h.0 != key);
            self.held.push((key, self.now + 400));
        }
    }

    fn preview(&mut self, cx: &mut Ctx, id: u16) {
        let same = self.snd.as_ref().is_some_and(|s| s.mode == Mode::Preview(id));
        self.stop(cx);
        if !same {
            self.start(cx, Mode::Preview(id));
        }
    }

    // ------------------------------------------------------------ comandi

    fn tempo(&mut self, cx: &mut Ctx, d: i32) {
        self.edit(cx, |s| s.bpm = (s.bpm as i32 + d).clamp(30, 300) as u32);
    }

    fn add_track(&mut self, cx: &mut Ctx, kind: Kind) {
        self.edit(cx, |s| {
            s.add_track(kind, None);
        });
        self.sel = self.doc.tracks.len() - 1;
        self.region = None;
        if kind == Kind::Drummer {
            // un batterista arriva già con la sua regione, come in GarageBand
            let bars = self.doc.bars().max(8);
            let bar = self.doc.bar();
            let t = self.sel;
            self.doc.tracks[t].regions.push(Region::new(0, bars * bar, drummers()[0].name, Body::Drums(Default::default())));
            self.done(cx);
        }
        self.new_track = false;
        self.cat = self.track().map_or(0, |t| t.patch().cat as usize);
    }

    /// Tipo scelto nel foglio Nuova traccia: strumento, audio, batterista, Session Player
    /// (basso) o sequencer a passi.
    fn add_track_of(&mut self, cx: &mut Ctx, i: u8) {
        match i {
            3 => {
                self.edit(cx, |s| {
                    suite::diapason::studio::add_session(s, 0);
                });
                self.sel = self.doc.tracks.len() - 1;
                (self.region, self.panel, self.new_track) = (Some(0), Panel::Editor, false);
            }
            4 => {
                self.edit(cx, |s| {
                    let t = s.add_track(Kind::Drummer, None);
                    let bar = s.bar();
                    s.tracks[t].name = "Sequencer a passi".into();
                    s.tracks[t].regions.push(Region::new(0, 4 * bar, "Passi", studio::new_body(Kind::Drummer, 7)));
                });
                self.sel = self.doc.tracks.len() - 1;
                (self.region, self.panel, self.new_track) = (Some(0), Panel::Editor, false);
            }
            _ => self.add_track(cx, [Kind::Inst, Kind::Audio, Kind::Drummer][i as usize % 3]),
        }
        self.cat = self.track().map_or(0, |t| t.patch().cat as usize);
    }

    fn delete(&mut self, cx: &mut Ctx) {
        if let Some(r) = self.region {
            if !self.notes_sel.is_empty() && self.panel == Panel::Editor {
                let mut sel = core::mem::take(&mut self.notes_sel);
                sel.sort_unstable();
                let t = self.sel;
                self.edit(cx, |s| {
                    if let Body::Midi(n) = &mut s.tracks[t].regions[r].body {
                        for &i in sel.iter().rev() {
                            n.remove(i);
                        }
                    }
                });
                return;
            }
            let t = self.sel;
            self.edit(cx, |s| _ = s.tracks[t].regions.remove(r));
            self.region = None;
        }
    }

    fn duplicate(&mut self, cx: &mut Ctx) {
        let (t, Some(r)) = (self.sel, self.region) else { return };
        let bar = self.doc.bar();
        self.edit(cx, |s| {
            let mut c = s.tracks[t].regions[r].clone();
            c.at = c.end().div_ceil(bar) * bar;
            if c.end() <= MAX_BARS * bar {
                s.tracks[t].regions.push(c);
            }
        });
        self.region = Some(self.doc.tracks[t].regions.len() - 1);
    }

    fn set_patch(&mut self, cx: &mut Ctx, p: u16) {
        if self.sel == MASTER {
            return;
        }
        let t = self.sel;
        self.edit(cx, |s| s.tracks[t].set_patch(p));
    }

    /// Aggiunge un loop: sulla traccia `t` se adatta, altrimenti su una nuova; a `at` tick.
    fn add_loop(&mut self, cx: &mut Ctx, id: u16, t: Option<usize>, at: u32) {
        let l = loop_at(id);
        let kind = gen::loop_track(&l);
        let bar = self.doc.bar();
        let at = at / bar * bar;
        self.edit(cx, |s| {
            let t = match t.filter(|&t| s.tracks.get(t).is_some_and(|x| x.kind == kind)) {
                Some(t) => t,
                None => {
                    let i = s.add_track(kind, Some(l.patch));
                    s.tracks[i].name = INSTS[l.inst as usize].into();
                    i
                }
            };
            s.tracks[t].regions.push(Region::new(at, l.bars * bar, &l.name, Body::Loop(id)));
        });
        self.sel = self.doc.tracks.iter().rposition(|x| x.regions.iter().any(|r| r.at == at && r.body == Body::Loop(id))).unwrap_or(0);
        self.region = self.doc.tracks[self.sel].regions.iter().position(|r| r.at == at && r.body == Body::Loop(id));
    }

    /// Nuovo brano da un modello in un file nuovo della cartella Musica.
    fn create(&mut self, cx: &mut Ctx, tpl: usize) {
        self.stop(cx);
        let t = &TEMPLATES[tpl.min(TEMPLATES.len() - 1)];
        let doc = (t.make)();
        let dir = cx.fs.music;
        let taken = |fs: &Fs, n: &str| fs.children(dir).into_iter().any(|c| fs.node(c).name == n);
        let mut n = format!("{}.diapason", t.name);
        let mut k = 2;
        while taken(cx.fs, &n) {
            n = format!("{} {k}.diapason", t.name);
            k += 1;
        }
        let text = doc.to_text().into_bytes();
        let size = text.len() as u64;
        self.file = Some(cx.fs.add(dir, &n, FsKind::Blob(text), size, cx.now_min));
        self.doc = doc;
        (self.chooser, self.sel, self.region, self.head, self.sx, self.sy, self.px_bar) = (false, 0, None, 0, 0, 0, 0);
        self.undo.clear();
        self.redo.clear();
        self.cat = self.track().map_or(0, |t| t.patch().cat as usize);
    }

    fn open_file(&mut self, cx: &mut Ctx, f: Id) {
        if let Some(s) = cx.fs.text(f).and_then(|t| Song::from_text(t).ok()) {
            self.stop(cx);
            self.file = Some(f);
            self.doc = s;
            (self.chooser, self.sel, self.region, self.head, self.sx, self.sy, self.px_bar) = (false, 0, None, 0, 0, 0, 0);
            self.undo.clear();
        }
    }

    /// Esporta il mixdown accanto al progetto nel formato scelto.
    fn export(&mut self, cx: &mut Ctx, fmt: u8) {
        self.export = None;
        let fail = |cx: &mut Ctx, body: &str| cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Esportazione non riuscita".into(), body: body.into() });
        let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) else { return fail(cx, "Salva prima il progetto.") };
        let (ext, format) = [("wav", prisma::audio::Format::Wav), ("flac", prisma::audio::Format::Flac), ("aiff", prisma::audio::Format::Aiff)][fmt as usize % 3];
        let pcm = self.mixdown(cx);
        let Ok(b) = prisma::audio::encode(&pcm, format) else { return fail(cx, "Codifica fallita.") };
        // nome libero: un'esportazione precedente non si sovrascrive
        let dir = cx.fs.node(f).parent;
        let n = cx.fs.free_name(dir, &format!("{}.{ext}", stem(&cx.fs.node(f).name)));
        let size = b.len() as u64;
        cx.fs.add(dir, &n, FsKind::Blob(b), size, cx.now_min);
        let ms = self.doc.len_ms();
        cx.reqs.push(Req::Notify { app: AppKind::Diapason, title: "Brano esportato".into(), body: format!("{n} · {}:{:02}", ms / 60000, ms / 1000 % 60) });
    }

    // ------------------------------------------------------------ geometria

    fn x_of(&self, t: u32) -> i32 {
        let bar = self.doc.bar() as i64;
        self.lanes.x + ((t as i64 - self.sx as i64) * self.px_bar as i64 / bar) as i32
    }
    fn t_of(&self, x: i32) -> u32 {
        let bar = self.doc.bar() as i64;
        ((x - self.lanes.x) as i64 * bar / self.px_bar.max(1) as i64 + self.sx as i64).max(0) as u32
    }
    fn snap(&self, t: u32) -> u32 {
        let b = self.doc.beat();
        (t + b / 2) / b * b
    }
    fn row_h(&self) -> i32 {
        if self.compact { 34 } else { 64 }
    }

    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1)
    }
    fn at(&mut self, r: Rect, h: Hit) {
        self.hits.push((r, h));
    }

    /// Righe dei loop filtrati dal browser.
    fn loop_list(&self) -> Vec<gen::Loop> {
        let q = self.loop_q.text.to_lowercase();
        gen::loops()
            .into_iter()
            .filter(|l| self.genre.is_none_or(|g| g == l.genre) && self.inst.is_none_or(|i| i == l.inst) && self.tags_ok(l))
            .filter(|l| q.split_whitespace().all(|w| format!("{} {} {}", l.name, GENRES[l.genre as usize], INSTS[l.inst as usize]).to_lowercase().contains(w)))
            .collect()
    }
}

// ---------------------------------------------------------------- disegno: pezzi

fn cat_of(t: &Track) -> usize {
    if t.kind == Kind::Master { 10 } else { t.patch().cat as usize }
}

/// Tassello dello strumento: gradiente della categoria e simbolo bianco.
fn tile(p: &mut Painter, ic: &mut Icons, r: Rect, cat: usize) {
    let (a, b) = CAT_COL[cat.min(10)];
    p.shadow(r, r.w / 4, 3, 1, rgba(0, 60));
    p.rrect_grad(r, r.w / 4, rgb(a), rgb(b));
    p.stroke(r, r.w / 4, 1, rgba(0xFFFFFF, 50));
    let k = r.w * 58 / 100;
    draw_sym(p, ic, CAT_SYM[cat.min(10)], r.centered(k, k), rgb(0xFFFFFF));
}

/// Pulsantino rotondo delle intestazioni (muto, solo, registra).
fn pill(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, on: bool, col: Color) {
    p.rrect(r, r.h / 2, if on { col } else { rgb(0x3A3A3D) });
    p.stroke(r, r.h / 2, 1, if on { fade(col, 200) } else { rgba(0xFFFFFF, 26) });
    let k = r.h * 56 / 100;
    draw_sym(p, ic, s, r.centered(k, k), if on { rgb(0x1C1C1E) } else { TX2 });
}

fn region_color(r: &Region) -> Color {
    match r.body {
        Body::Drums(_) => YELLOW,
        Body::Session(_) => rgb(0xBF5AF2),
        Body::Steps(_) => rgb(0xFF9F0A),
        _ if gen::is_audio(r) => BLUE,
        _ => GREEN,
    }
}

fn fmt_db(v: f32) -> String {
    if v <= -60.0 { "-∞".into() } else { format!("{:+.1}", v) }
}

/// Testo centrato verticalmente in `r`, a sinistra.
fn label(p: &mut Painter, r: Rect, size: i32, s: &str, c: Color, wt: Weight) -> i32 {
    p.text_fit(r.x, r.y + (r.h - size * 5 / 4) / 2, size, s, c, r.w, wt)
}

/// Segmentato scuro per il pannello dello studio.
fn seg_dark(p: &mut Painter, r: Rect, items: &[&str], sel: usize, fs: i32) {
    p.rrect(r, 6, rgb(0x1E1E20));
    p.stroke(r, 6, 1, rgba(0xFFFFFF, 20));
    for (i, s) in items.iter().enumerate() {
        let sr = ui::seg_rect(r, items.len(), i);
        if i == sel {
            p.rrect(sr.inset(2), 5, rgb(0x55555B));
        }
        p.text_center(sr, fs, s, if i == sel { TX } else { TX2 }, if i == sel { Weight::Medium } else { Weight::Regular });
    }
}

/// Fader verticale con il misuratore accanto; `v` 0..=100.
/// Tema scuro per i pannelli, i fogli e la barra: GarageBand è scuro dappertutto.
fn dark(th: &Theme) -> Theme {
    let (sep, soft) = (rgba(0xFFFFFF, 26), rgba(0xFFFFFF, 30));
    Theme { dark: true, window: PANEL, sidebar: PANEL, toolbar: HDR, text: TX, text2: TX2, text3: TX3, sep, sel_soft: soft, hover: rgba(0xFFFFFF, 20), control: PANEL2, control_hi: PANEL2, field: rgb(0x1E1E20), glass: PANEL, glass_border: soft, ..*th }
}

fn fader(p: &mut Painter, r: Rect, v: u8, meter: [f32; 2]) {
    let track = Rect::new(r.x + r.w / 2 - 2, r.y, 4, r.h);
    p.rrect(track, 2, rgb(0x141416));
    // tacche: 0 dB a 80
    for m in [0u8, 40, 60, 80, 100] {
        let y = r.b() - r.h * m as i32 / 100;
        p.fill(Rect::new(r.x, y, 6, 1), if m == 80 { TX2 } else { TX3 });
    }
    for (c, db) in meter.iter().enumerate() {
        let lvl = ((db + 60.0) / 66.0).clamp(0.0, 1.0);
        let h = (r.h as f32 * lvl) as i32;
        let mr = Rect::new(r.r() - 12 + c as i32 * 5, r.b() - h, 4, h);
        p.fill(Rect::new(mr.x, r.y, 4, r.h), rgb(0x141416));
        p.rrect_grad(mr, 1, if *db > -3.0 { rgb(0xFFD60A) } else { rgb(0x63E06A) }, rgb(0x2EA043));
    }
    let y = r.b() - r.h * v.min(100) as i32 / 100;
    let tw = (r.w * 2 / 3).max(26);
    let th = Rect::new(r.x + r.w / 2 - tw / 2, y - 8, tw, 16);
    p.shadow(th, 3, 3, 1, rgba(0, 120));
    p.rrect_grad(th, 3, rgb(0xEDEDF0), rgb(0x9C9CA2));
    p.fill(Rect::new(th.x + 3, th.cy(), th.w - 6, 1), rgb(0x3A3A3C));
}

/// Display LCD alla GarageBand: posizione grande e tre celle (tempo, tonalità, metrica).
fn lcd(p: &mut Painter, r: Rect, th: &Theme, doc: &Song, pos: u32, counting: bool, recording: bool, narrow: bool) {
    let (bg, fg, fg2, line) = if th.dark { (rgb(0x202124), rgb(0xF2F2F7), rgb(0x8E8E96), rgba(0xFFFFFF, 26)) } else { (rgb(0xE6E8EE), rgb(0x1D1F24), rgb(0x6C7078), rgba(0x000000, 26)) };
    p.rrect(r, 8, bg);
    p.stroke(r, 8, 1, line);
    let (b, beat, _) = doc.bbt(pos);
    let big = if narrow { th.fs + 2 } else { th.fs_title + 4 };
    let txt = if counting { String::from("Conteggio") } else { format!("{b:>3}.{beat}") };
    let col = if recording { RED } else { fg };
    let cells: [(String, &str); 3] = [(format!("{}", doc.bpm), "tempo"), (key_name(doc.key, doc.minor), "tonalità"), (format!("{}/{}", doc.sig.0, doc.sig.1), "metrica")];
    let n = if narrow { 1 } else { 3 };
    let first = if narrow { r.w * 52 / 100 } else { r.w * 30 / 100 };
    let small = th.fs_small * 9 / 10;
    let two = r.h >= big + small + 6;
    let top = if two { r.y + (r.h - big * 5 / 4 - small) / 2 } else { r.cy() - big * 5 / 8 };
    let w = p.text_w_ex(big, &txt, Face::Mono, Weight::Bold);
    p.text_ex(r.x + (first - w) / 2, top, big, &txt, col, Face::Mono, Weight::Bold);
    if two {
        p.text_center(Rect::new(r.x, top + big * 5 / 4 - 2, first, small * 5 / 4), small, if counting { "" } else { "battuta  battito" }, fg2, Weight::Regular);
    }
    let cw = (r.w - first) / n;
    for (i, (v, u)) in cells.iter().take(n as usize).enumerate() {
        let c = Rect::new(r.x + first + cw * i as i32, r.y, cw, r.h);
        p.fill(Rect::new(c.x, r.y + 7, 1, r.h - 14), line);
        let vs = if narrow { th.fs } else { th.fs + 1 };
        let ty = if two { r.y + (r.h - vs * 5 / 4 - small) / 2 } else { r.cy() - vs * 5 / 8 };
        p.text_center(Rect::new(c.x, ty, c.w, vs * 5 / 4), vs, v, fg, Weight::Medium);
        if two {
            p.text_center(Rect::new(c.x, ty + vs * 5 / 4 - 2, c.w, small * 5 / 4), small, u, fg2, Weight::Regular);
        }
    }
}

// ---------------------------------------------------------------- disegno: viste

impl Diapason {
    fn draw_chooser(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let sb = if r.w >= 520 { 200 } else { 0 };
        if sb > 0 {
            let x = r.x + 12;
            ui::sidebar_header(p, x + 4, r.y + 14, "Diapason", &th);
            let it = Rect::new(x, r.y + 34, sb - 24, th.row_h);
            ui::sidebar_item(p, cx.icons, it, Sym::Plus, "Nuovo progetto", true, &th);
            self.at(it, Hit::ChooserNew);
            ui::sidebar_header(p, x + 4, it.b() + 16, "Progetti recenti", &th);
            let mut y = it.b() + 36;
            let rec: Vec<Id> = cx.fs.children(cx.fs.music).into_iter().filter(|&c| cx.fs.node(c).name.ends_with(".diapason")).collect();
            for f in rec.into_iter().take(8) {
                let ir = Rect::new(x, y, sb - 24, th.row_h);
                let n = String::from(stem(&cx.fs.node(f).name));
                ui::sidebar_item(p, cx.icons, ir, Sym::Music, &n, self.file == Some(f), &th);
                self.at(ir, Hit::Recent(f));
                y += th.row_h + 2;
            }
        }
        let m = Rect::new(r.x + sb, r.y, r.w - sb, r.h);
        p.fill(m, th.window);
        let pad = if self.compact { 10 } else { 28 };
        let foot = if self.compact { 34 } else { 56 };
        p.text_ex(m.x + pad, m.y + pad / 2 + 4, th.fs_title + 6, "Scegli un progetto", th.text, Face::Ui, Weight::Bold);
        if !self.compact {
            p.text(m.x + pad, m.y + pad / 2 + th.fs_title + 16, th.fs, "Parti da un modello: ogni progetto arriva con tracce, suoni e sezioni pronte.", th.text2);
        }
        let top = m.y + if self.compact { 34 } else { 92 };
        let area = Rect::new(m.x + pad, top, m.w - 2 * pad, m.b() - foot - top - 8);
        let cols = if self.compact { 4 } else { 4.min(((area.w + 20) / 180).max(2)) };
        let gap = if self.compact { 8 } else { 22 };
        let cw = (area.w - gap * (cols - 1)) / cols;
        // le icone si adattano: tutte le righe devono stare nell'area
        let rows = (TEMPLATES.len() as i32 + cols - 1) / cols;
        let extra = if self.compact { 18 } else { 64 };
        let art = (cw * 62 / 100).min(if self.compact { 52 } else { 140 }).min((area.h - gap / 2 * (rows - 1)) / rows - extra).max(16);
        let ch = art + extra;
        for (i, t) in TEMPLATES.iter().enumerate() {
            let (cxi, cyi) = (i as i32 % cols, i as i32 / cols);
            let c = Rect::new(area.x + cxi * (cw + gap), area.y + cyi * (ch + gap / 2), cw, ch);
            if c.b() > area.b() + 4 {
                continue;
            }
            let sel = self.tpl == i;
            let a = Rect::new(c.x + (cw - art) / 2, c.y + 4, art, art);
            if sel {
                p.rrect(Rect::new(c.x, c.y, c.w, c.h).inset(-2), 12, th.sel_soft);
                p.stroke(a.inset(-4), art / 5 + 3, 3, th.accent);
            }
            template_art(p, cx.icons, a, i);
            let fs = if self.compact { th.fs_small } else { th.fs };
            p.text_center(Rect::new(c.x, a.b() + 4, c.w, fs * 5 / 4), fs, t.name, th.text, Weight::Medium);
            if !self.compact {
                p.text_center(Rect::new(c.x, a.b() + 6 + fs * 5 / 4, c.w, th.fs_small * 5 / 4), th.fs_small, t.desc, th.text2, Weight::Regular);
            }
            self.at(c, Hit::Template(i));
        }
        // barra in basso: dettagli del modello e pulsanti
        let fb = Rect::new(m.x, m.b() - foot, m.w, foot);
        p.fill(fb, th.toolbar);
        p.fill(Rect::new(fb.x, fb.y, fb.w, 1), th.sep);
        let d = (TEMPLATES[self.tpl].make)();
        let info = format!("{} · {} bpm · {} · {}/{} · {} tracce", TEMPLATES[self.tpl].name, d.bpm, key_name(d.key, d.minor), d.sig.0, d.sig.1, d.tracks.len());
        let bw = if self.compact { 64 } else { 96 };
        let bh = if self.compact { 22 } else { 28 };
        label(p, Rect::new(fb.x + pad, fb.y, fb.w - 2 * bw - 3 * pad, fb.h), th.fs_small, &info, th.text2, Weight::Regular);
        let go = Rect::new(fb.r() - pad - bw, fb.cy() - bh / 2, bw, bh);
        ui::button(p, go, "Scegli", true, &th);
        self.at(go, Hit::ChooserGo);
        if self.file.is_some() {
            let cancel = Rect::new(go.x - bw - 10, go.y, bw, bh);
            ui::button(p, cancel, "Annulla", false, &th);
            self.at(cancel, Hit::ChooserCancel);
        }
    }

    fn draw_library(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, overlay: bool) {
        let th = dark(cx.th);
        if overlay {
            p.shadow(r, 10, 18, 4, rgba(0, 110));
            p.rrect(r, 10, th.sidebar | 0xFF00_0000);
            self.at(r, Hit::Block);
        } else {
            p.fill(r, th.sidebar);
        }
        let x = r.x + 12;
        let w = r.w - 24;
        let mut y = r.y + 10;
        if let Some(t) = self.track() {
            let k = if self.compact { 34 } else { 56 };
            let (n, pn, cat) = (t.name.clone(), t.patch().name, cat_of(t));
            tile(p, cx.icons, Rect::new(x + 2, y, k, k), cat);
            p.text_fit(x + k + 12, y + k / 2 - th.fs * 5 / 4, th.fs, &n, th.text, w - k - 12, Weight::Bold);
            p.text_fit(x + k + 12, y + k / 2 + 1, th.fs_small, pn, th.text2, w - k - 12, Weight::Regular);
            y += k + 12;
        }
        ui::sidebar_header(p, x + 4, y, "Suoni", &th);
        y += th.fs_small + 10;
        let rh = if self.compact { th.row_h - 4 } else { th.row_h };
        let cats = CATS.len();
        for i in 0..cats {
            let ir = Rect::new(x, y, w, rh);
            if ir.b() > r.b() - 4 {
                break;
            }
            let sel = self.cat == i;
            if sel {
                p.rrect(ir, 6, th.sel_soft);
            }
            let k = th.fs + 2;
            draw_sym(p, cx.icons, CAT_SYM[i], Rect::new(ir.x + 8, ir.y + (rh - k) / 2, k, k), th.accent);
            label(p, Rect::new(ir.x + 16 + k, ir.y, ir.w - k - 36, rh), th.fs, CATS[i], th.text, if sel { Weight::Medium } else { Weight::Regular });
            draw_sym(p, cx.icons, if sel { Sym::ChevronDown } else { Sym::Chevron }, Rect::new(ir.r() - 18, ir.y + (rh - 10) / 2, 10, 10), th.text3);
            self.at(ir, Hit::Cat(i));
            y += rh + 1;
            if sel {
                let cur = self.track().map(|t| t.patch);
                for (pi, pt) in PATCHES.iter().enumerate().filter(|(_, pt)| pt.cat as usize == i) {
                    let pr = Rect::new(x + 22, y, w - 22, rh - 2);
                    if pr.b() > r.b() - 4 {
                        break;
                    }
                    let on = cur == Some(pi as u16);
                    if on {
                        p.rrect(pr, 6, th.accent);
                    }
                    label(p, pr.inset_xy(10, 0), th.fs, pt.name, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Regular);
                    self.at(pr, Hit::Patch(pi as u16));
                    y += rh - 1;
                }
                y += 4;
            }
        }
    }

    fn draw_tracks(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) {
        let th = *cx.th;
        let compact = self.compact;
        p.fill(a, WS);
        let hw = if compact { 96 } else { 240 };
        let (mk, ru) = if compact { (14, 16) } else { (22, 24) };
        let chh = if self.st.chords { if compact { 16 } else { 24 } } else { 0 };
        let rh = self.row_h();
        let bar = self.doc.bar();
        let lanes = Rect::new(a.x + hw, a.y + mk + ru + chh, a.w - hw, a.h - mk - ru - chh);
        self.lanes = lanes;
        if self.px_bar == 0 {
            self.px_bar = (lanes.w / (self.doc.bars() as i32 + 1).max(4)).clamp(if compact { 14 } else { 24 }, 160);
        }
        // angolo in alto a sinistra: aggiungi traccia e parametro dell'automazione
        let corner = Rect::new(a.x, a.y, hw, mk + ru + chh);
        p.fill(corner, HDR);
        let pb = Rect::new(corner.x + 8, corner.y + (corner.h - 20) / 2, 20, 20).inset(if compact { 2 } else { 0 });
        p.rrect(pb, 5, rgb(0x3A3A3D));
        draw_sym(p, cx.icons, Sym::Plus, pb.inset(5), TX);
        self.at(pb, Hit::AddTrack);
        // traccia accordi: mostra/nascondi
        let cb = Rect::new(pb.r() + 6, pb.y, pb.h + 4, pb.h);
        p.rrect(cb, 5, if self.st.chords { rgb(0x5E5CE6) } else { rgb(0x3A3A3D) });
        draw_sym(p, cx.icons, Sym::Music, cb.inset(4), TX);
        self.at(cb, Hit::S(S::Chords));
        let pb = cb;
        if !compact {
            label(p, Rect::new(pb.r() + 10, corner.y, 90, corner.h), th.fs_small, &format!("{} {}", self.doc.tracks.len(), if self.doc.tracks.len() == 1 { "traccia" } else { "tracce" }), TX2, Weight::Regular);
            if self.doc.tracks.iter().any(|t| t.show_auto) || self.doc.master.show_auto {
                let ar = Rect::new(corner.r() - 98, corner.y + (corner.h - 20) / 2, 90, 20);
                seg_dark(p, ar, &["Volume", "Pan"], self.auto_pan as usize, th.fs_small);
                self.at(ar, Hit::AutoParam);
            }
        }
        // marcatori di arrangiamento e righello
        let old = p.clip_to(Rect::new(lanes.x, a.y, lanes.w, a.h));
        let mrow = Rect::new(lanes.x, a.y, lanes.w, mk);
        p.fill(mrow, rgb(0x262628));
        for (i, m) in self.doc.markers.clone().iter().enumerate() {
            let (x0, x1) = (self.x_of(m.at * bar), self.x_of((m.at + m.len) * bar));
            let mr = Rect::new(x0 + 1, mrow.y + 2, x1 - x0 - 2, mk - 3);
            let hue = [0x6E5AE6, 0x3A86D9, 0xD9555E, 0x3FAE6A, 0xC98A2B, 0x8E8E93][SECTIONS.iter().position(|s| *s == m.name).unwrap_or(5)];
            p.rrect(mr, 4, rgb(hue));
            label(p, mr.inset_xy(6, 0), if compact { th.fs_small * 9 / 10 } else { th.fs_small }, &m.name, rgb(0xFFFFFF), Weight::Medium);
            self.at(mr, Hit::Marker(i));
        }
        let end = self.doc.markers.iter().map(|m| m.at + m.len).max().unwrap_or(0);
        let addm = Rect::new(self.x_of(end * bar) + 4, mrow.y + 2, mk - 3, mk - 3);
        p.rrect(addm, 4, rgb(0x3A3A3D));
        draw_sym(p, cx.icons, Sym::Plus, addm.inset(3), TX2);
        self.at(addm, Hit::MarkerAdd);
        let rr = Rect::new(lanes.x, a.y + mk, lanes.w, ru);
        p.fill(rr, rgb(0x2E2E31));
        self.at(rr, Hit::Ruler);
        if chh > 0 {
            self.draw_chord_row(p, Rect::new(lanes.x, rr.b(), lanes.w, chh), if compact { th.fs_small * 9 / 10 } else { th.fs_small });
        }
        if self.doc.cycle_on {
            let (x0, x1) = (self.x_of(self.doc.cycle.0 * bar), self.x_of(self.doc.cycle.1 * bar));
            let cr = Rect::new(x0, rr.y + 2, x1 - x0, ru / 2);
            p.rrect(cr, 3, CYCLE);
            self.at(cr, Hit::CycleBand);
        }
        let step = ((40 / self.px_bar.max(1) + 1) as u32).next_power_of_two();
        let last = self.t_of(lanes.r()) / bar + 1;
        for b in self.sx / bar..=last {
            let x = self.x_of(b * bar);
            if b % step == 0 {
                p.fill(Rect::new(x, rr.y + ru / 2, 1, ru / 2), TX3);
                p.text(x + 3, rr.y + ru / 2 - 2, th.fs_small * 9 / 10, &format!("{}", b + 1), TX2);
            } else if self.px_bar >= 16 {
                p.fill(Rect::new(x, rr.b() - 5, 1, 5), TX3);
            }
        }
        p.fill(Rect::new(lanes.x, rr.b() - 1, lanes.w, 1), rgba(0, 120));
        p.restore(old);
        // corsie
        let rows: Vec<usize> = (0..self.doc.tracks.len()).chain(self.show_master.then_some(MASTER)).collect();
        let total = rows.len() as i32 * rh;
        self.sy = self.sy.clamp(0, (total - lanes.h + rh / 2).max(0));
        let oc = p.clip_to(Rect::new(a.x, lanes.y, a.w, lanes.h));
        let beat = self.doc.beat();
        for (ri, &ti) in rows.iter().enumerate() {
            let y = lanes.y + ri as i32 * rh - self.sy;
            if y > lanes.b() || y + rh < lanes.y {
                continue;
            }
            let sel = self.sel == ti;
            let t = if ti == MASTER { self.doc.master.clone() } else { self.doc.tracks[ti].clone() };
            let lane = Rect::new(lanes.x, y, lanes.w, rh);
            p.fill(lane, if sel { LANE_SEL } else { LANE });
            // griglia: battute e battiti
            let ol = p.clip_to(lane);
            for b in self.sx / bar..=last {
                let x = self.x_of(b * bar);
                p.fill(Rect::new(x, y, 1, rh), BARLINE);
                if self.px_bar >= 48 {
                    for k in 1..(bar / beat) {
                        p.fill(Rect::new(self.x_of(b * bar + k * beat), y, 1, rh), GRID);
                    }
                }
            }
            if ti != MASTER {
                self.at(lane, Hit::Lane(ti));
            }
            for (j, reg) in t.regions.iter().enumerate() {
                let (x0, x1) = (self.x_of(reg.at), self.x_of(reg.end()));
                if x1 < lane.x || x0 > lane.r() {
                    continue;
                }
                let rgr = Rect::new(x0 + 1, y + 2, (x1 - x0 - 1).max(3), rh - 4);
                let on = sel && self.region == Some(j);
                self.draw_region(cx, p, rgr, reg, on, t.mute, t.show_auto);
                self.at(rgr, Hit::Region(ti, j));
                self.at(Rect::new(rgr.r() - 6, rgr.y, 8, rgr.h), Hit::Edge(ti, j));
            }
            if t.show_auto {
                self.draw_auto(p, lane, &t, sel);
            }
            p.restore(ol);
            p.fill(Rect::new(lane.x, lane.b() - 1, lane.w, 1), rgba(0, 140));
            // intestazione
            let hr = Rect::new(a.x, y, hw, rh);
            self.draw_header(cx, p, hr, &t, ti, sel);
        }
        if rows.is_empty() {
            p.text_center(Rect::new(lanes.x, lanes.y + 40, lanes.w, 20), th.fs, "Nessuna traccia: premi + per aggiungerne una", TX2, Weight::Regular);
        }
        p.restore(oc);
        p.fill(Rect::new(a.x + hw - 1, a.y, 1, a.h), rgba(0, 160));
        // testina
        let x = self.x_of(self.pos());
        if x >= lanes.x && x <= lanes.r() {
            let col = if self.recording() { RED } else { rgb(0xF2F2F5) };
            p.fill(Rect::new(x, a.y + mk + 2, 1, a.h - mk - 2), col);
            p.rrect(Rect::new(x - 5, a.y + mk + 2, 11, 8), 2, col);
        }
    }

    fn draw_header(&mut self, cx: &mut Ctx, p: &mut Painter, hr: Rect, t: &Track, ti: usize, sel: bool) {
        let th = *cx.th;
        let compact = self.compact;
        p.fill(hr, if sel { HDR_SEL } else { HDR });
        p.fill(Rect::new(hr.x, hr.b() - 1, hr.w, 1), rgba(0, 140));
        self.at(hr, Hit::Head(ti));
        let k = if compact { 22 } else { 40 };
        tile(p, cx.icons, Rect::new(hr.x + 8, hr.y + (hr.h - k) / 2, k, k), cat_of(t));
        let tx = hr.x + 16 + k;
        if compact {
            p.text_fit(tx, hr.y + 3, th.fs_small, &t.name, TX, hr.r() - tx - 4, Weight::Medium);
            let bs = 13;
            let mut bx = tx;
            for (s, on, col, h) in [(Sym::Volume, t.mute, rgb(0x5AC8FA), Hit::Mute(ti)), (Sym::Headphones, t.solo, YELLOW, Hit::Solo(ti))] {
                if ti == MASTER {
                    break;
                }
                let b = Rect::new(bx, hr.b() - bs - 4, bs + 6, bs);
                pill(p, cx.icons, b, s, on, col);
                self.at(b, h);
                bx += bs + 10;
            }
            return;
        }
        let nw = hr.r() - tx - 12;
        p.text_fit(tx, hr.y + 9, th.fs, &t.name, TX, nw - 24, Weight::Medium);
        // pulsanti e volume
        let by = hr.y + hr.h - 26;
        let mut bx = tx;
        if ti != MASTER {
            let arm = t.kind == Kind::Inst;
            for (s, on, col, h) in [(Sym::Volume, t.mute, rgb(0x5AC8FA), Hit::Mute(ti)), (Sym::Headphones, t.solo, YELLOW, Hit::Solo(ti)), (Sym::Record, t.arm, RED, Hit::Arm(ti))] {
                if s == Sym::Record && !arm {
                    continue;
                }
                let b = Rect::new(bx, by, 26, 18);
                pill(p, cx.icons, b, s, on, col);
                self.at(b, h);
                bx += 30;
            }
        }
        let ab = Rect::new(hr.r() - 30, hr.y + 7, 20, 18);
        p.rrect(ab, 5, if t.show_auto { rgba(0xE9C440, 220) } else { rgb(0x3A3A3D) });
        draw_sym(p, cx.icons, Sym::Wave, ab.inset(4), if t.show_auto { rgb(0x1C1C1E) } else { TX2 });
        self.at(ab, Hit::AutoBtn(ti));
        let vr = Rect::new(bx + 6, by + 1, hr.r() - bx - 20, 16);
        let v = t.vol as i32;
        p.rrect(Rect::new(vr.x, vr.cy() - 2, vr.w, 4), 2, rgb(0x161618));
        p.rrect(Rect::new(vr.x, vr.cy() - 2, vr.w * v / 100, 4), 2, rgb(0x8E8E96));
        let kx = vr.x + vr.w * v / 100;
        p.shadow(Rect::new(kx - 6, vr.cy() - 6, 12, 12), 6, 2, 1, rgba(0, 120));
        p.circle(kx, vr.cy(), 6, rgb(0xE5E5EA));
        self.at(vr.inset_xy(-4, -2), Hit::Vol(ti));
    }

    fn draw_region(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, reg: &Region, sel: bool, muted: bool, dim: bool) {
        let th = *cx.th;
        let c = region_color(reg);
        let c = if muted || dim { mix(c, rgb(0x55555A), 150) } else { c };
        let body = mix(c, rgb(0x1C1C1E), if sel { 40 } else { 90 });
        let ink = mix(c, rgb(0xFFFFFF), 140);
        p.rrect(r, 4, body);
        let hh = if self.compact { 0 } else { (th.fs_small * 5 / 4 + 2).min(r.h / 3) };
        if hh > 0 {
            p.rrect(Rect::new(r.x, r.y, r.w, hh + 3), 4, c);
            p.fill(Rect::new(r.x, r.y + hh, r.w, 3), body);
            let old = p.clip_to(Rect::new(r.x + 4, r.y, r.w - 8, hh));
            p.text_ex(r.x + 5, r.y + 1, th.fs_small, &reg.name, rgb(0x141414), Face::Ui, Weight::Medium);
            p.restore(old);
        }
        let inner = Rect::new(r.x + 2, r.y + hh + 3, r.w - 4, r.h - hh - 6);
        let old = p.clip_to(inner.intersect(&self.lanes));
        let span = reg.len.max(1) as i64;
        let xt = |t: u32| inner.x + (t as i64 * inner.w as i64 / span) as i32;
        match &reg.body {
            Body::Drums(_) => {
                for n in self.doc.region_notes(reg) {
                    let row = match n.key {
                        36 => 2,
                        38 | 37 | 39 | 40 => 1,
                        41..=50 if !matches!(n.key, 42 | 44 | 46 | 49) => 1,
                        _ => 0,
                    };
                    let h = (inner.h / 3).max(2);
                    let len = (h * n.vel as i32 / 127).max(2);
                    let x = xt(n.at);
                    p.fill(Rect::new(x, inner.y + row * h + (h - len) / 2, 1 + (row == 2) as i32, len), ink);
                }
            }
            _ if gen::is_audio(reg) => {
                let Body::Loop(id) = reg.body else {
                    self.draw_audio_region(p, inner, reg, ink);
                    return p.restore(old);
                };
                let key = (id, reg.shift, self.doc.bpm, self.doc.key);
                let doc = &self.doc;
                let peaks = self.waves.entry(key).or_insert_with(|| gen::loop_peaks(doc, id, reg.shift, 256));
                let cyc = loop_at(id).bars * self.doc.bar();
                let mid = inner.cy();
                for x in inner.x..inner.r() {
                    let t = ((x - inner.x) as i64 * span / inner.w.max(1) as i64) as u32;
                    let pk = peaks[((t % cyc.max(1)) as usize * peaks.len() / cyc.max(1) as usize).min(peaks.len() - 1)] as i32;
                    let h = (pk * inner.h / 2 / 255).max(0);
                    p.fill(Rect::new(x, mid - h, 1, 2 * h + 1), ink);
                }
            }
            _ => {
                let notes = self.doc.region_notes(reg);
                let (lo, hi) = notes.iter().fold((127u8, 0u8), |a, n| (a.0.min(n.key), a.1.max(n.key)));
                let range = (hi as i32 - lo as i32 + 1).max(12);
                let mid = (lo as i32 + hi as i32) / 2;
                for n in &notes {
                    let y = inner.b() - 2 - ((n.key as i32 - mid + range / 2) * (inner.h - 3) / range);
                    p.fill(Rect::new(xt(n.at), y, (xt(n.end().min(reg.len)) - xt(n.at)).max(2), 2), ink);
                }
            }
        }
        p.restore(old);
        if sel {
            p.stroke(r, 4, 2, rgb(0xFFFFFF));
        } else {
            p.stroke(r, 4, 1, fade(c, 220));
        }
    }

    /// Automazione sopra la corsia: linea gialla con i punti.
    fn draw_auto(&mut self, p: &mut Painter, lane: Rect, t: &Track, sel: bool) {
        p.fill(lane, rgba(0x000000, 70));
        let pan = self.auto_pan && t.kind != Kind::Master;
        let pts: Vec<(u32, i32)> = if pan { t.auto_pan.iter().map(|p| (p.0, p.1 as i32 + 50)).collect() } else { t.auto_vol.iter().map(|p| (p.0, p.1 as i32)).collect() };
        let base = if pan { t.pan as i32 + 50 } else { t.vol as i32 };
        let yv = |v: i32| lane.b() - 6 - (v.clamp(0, 100) * (lane.h - 12) / 100);
        let col = if sel { YELLOW } else { fade(YELLOW, 170) };
        if pts.is_empty() {
            p.fill(Rect::new(lane.x, yv(base), lane.w, 2), fade(col, 160));
        } else {
            let mut prev = (lane.x, yv(pts[0].1));
            for &(t, v) in &pts {
                let q = (self.x_of(t), yv(v));
                p.line(prev.0, prev.1, q.0, q.1, 28, col);
                prev = q;
            }
            p.line(prev.0, prev.1, lane.r(), prev.1, 28, col);
            for &(t, v) in &pts {
                let (x, y) = (self.x_of(t), yv(v));
                p.circle(x, y, 5, col);
                p.circle(x, y, 2, rgb(0x1C1C1E));
                self.at(Rect::new(x - 7, y - 7, 14, 14), Hit::Pad);
            }
        }
        self.at(lane, Hit::Pad);
    }

    fn draw_mixer(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) {
        let th = *cx.th;
        p.fill(a, WS);
        // le strisce si allargano a riempire la finestra (come il mixer di GarageBand)
        let sw = if self.compact { 66 } else { ((a.w - 16) / (self.doc.tracks.len() as i32 + 1)).clamp(96, 140) };
        let rows: Vec<usize> = (0..self.doc.tracks.len()).collect();
        let fs = if self.compact { th.fs_small * 9 / 10 } else { th.fs_small };
        let draw_strip = |me: &mut Diapason, p: &mut Painter, ic: &mut Icons, s: Rect, ti: usize| {
            let t = if ti == MASTER { me.doc.master.clone() } else { me.doc.tracks[ti].clone() };
            let sel = me.sel == ti;
            p.rrect(s.inset_xy(2, 4), 8, if sel { rgb(0x30343E) } else { rgb(0x29292C) });
            me.at(s, Hit::Head(ti));
            let mut y = s.y + 10;
            let k = if me.compact { 22 } else { 34 };
            tile(p, ic, Rect::new(s.cx() - k / 2, y, k, k), cat_of(&t));
            y += k + 4;
            p.text_center(Rect::new(s.x + 4, y, s.w - 8, fs * 5 / 4), fs, &t.name, TX, Weight::Medium);
            y += fs * 5 / 4 + 4;
            // effetti in slot
            for (i, (lbl, on)) in [("EQ", t.fx.eq_on), ("Comp", t.fx.comp > 0), ("Amp", t.fx.amp.is_some())].iter().enumerate() {
                if me.compact && i == 2 {
                    break;
                }
                let b = Rect::new(s.x + 8, y, s.w - 16, fs + 6);
                p.rrect(b, 4, if *on { rgb(0x3B5F8C) } else { rgb(0x1E1E20) });
                p.text_center(b, fs, lbl, if *on { TX } else { TX3 }, Weight::Regular);
                me.at(b, Hit::MixFx(ti, i as u8));
                y += fs + 9;
            }
            y = me.mix_slots(p, s, ti, &t, y, fs);
            // mandate e panorama
            let kk = if me.compact { 22 } else { 30 };
            if ti != MASTER {
                let row = Rect::new(s.x + 6, y + 2, s.w - 12, kk);
                for (i, v) in [t.fx.reverb, t.fx.echo].iter().enumerate() {
                    let kr = Rect::new(row.x + i as i32 * (row.w - kk), row.y, kk, kk);
                    ui::knob(p, kr, *v as i32 * 10, rgb(0x5AC8FA), &Theme { dark: true, ..th });
                    me.at(kr, Hit::MixSend(ti, i as u8));
                }
                p.text_center(Rect::new(s.x, row.b(), s.w / 2, fs * 5 / 4), fs * 9 / 10, "Riverbero", TX2, Weight::Regular);
                p.text_center(Rect::new(s.cx(), row.b(), s.w / 2, fs * 5 / 4), fs * 9 / 10, "Eco", TX2, Weight::Regular);
                y += kk + fs + 8;
                let pr = Rect::new(s.cx() - kk / 2, y, kk, kk);
                ui::knob(p, pr, (t.pan as i32 + 50) * 10, YELLOW, &Theme { dark: true, ..th });
                me.at(pr, Hit::MixPan(ti));
                y += kk + 4;
            }
            // fader
            let bottom = s.b() - if me.compact { 26 } else { 58 };
            let fw = (s.w / 3).max(40);
            let fr = Rect::new(s.cx() - fw / 2 + 4, y + 6, fw, (bottom - y - 12).max(20));
            let m = if ti == MASTER { me.meters.1 } else { me.meters.0.get(ti).copied().unwrap_or([-90.0; 2]) };
            fader(p, fr, t.vol, m);
            me.at(Rect::new(s.x, fr.y - 8, s.w, fr.h + 16), Hit::MixFader(ti));
            let dbv = 20.0 * prisma::audio::math::log10(sound::gain(t.vol).max(1e-6));
            if !me.compact {
                p.text_center(Rect::new(s.x, fr.b() + 6, s.w, fs * 5 / 4), fs, &fmt_db(dbv), TX2, Weight::Regular);
            }
            if ti != MASTER {
                let by = s.b() - if me.compact { 20 } else { 30 };
                let bw = 26;
                for (i, (sy, on, col, h)) in [(Sym::Volume, t.mute, rgb(0x5AC8FA), Hit::Mute(ti)), (Sym::Headphones, t.solo, YELLOW, Hit::Solo(ti))].into_iter().enumerate() {
                    let b = Rect::new(s.cx() - bw - 2 + i as i32 * (bw + 4), by, bw, 16);
                    pill(p, ic, b, sy, on, col);
                    me.at(b, h);
                }
            } else {
                p.text_center(Rect::new(s.x, s.b() - 28, s.w, fs * 5 / 4), fs, "Uscita", TX3, Weight::Regular);
            }
        };
        let avail = a.w - sw - 8;
        let n = (avail / sw).max(1) as usize;
        let first = self.sel.min(rows.len()).saturating_sub(n.saturating_sub(1)).min(rows.len().saturating_sub(n));
        for (i, &ti) in rows.iter().skip(first).take(n).enumerate() {
            let s = Rect::new(a.x + 4 + i as i32 * sw, a.y, sw, a.h);
            draw_strip(self, p, cx.icons, s, ti);
        }
        let ms = Rect::new(a.r() - sw - 4, a.y, sw, a.h);
        p.fill(Rect::new(ms.x - 3, a.y + 8, 1, a.h - 16), rgba(0xFFFFFF, 30));
        draw_strip(self, p, cx.icons, ms, MASTER);
    }

    fn draw_panel(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect) {
        let th = *cx.th;
        p.fill(a, PANEL);
        p.fill(Rect::new(a.x, a.y, a.w, 1), rgba(0, 200));
        let hh = if self.compact { 24 } else { 34 };
        let head = Rect::new(a.x, a.y + 1, a.w, hh);
        p.fill(head, PANEL2);
        p.fill(Rect::new(a.x, head.b(), a.w, 1), rgba(0, 140));
        let body = Rect::new(a.x, head.b() + 1, a.w, a.b() - head.b() - 1);
        // schede del pannello
        let tabs = [(Panel::Smart, "Controlli rapidi", Sym::Knob), (Panel::Editor, "Editor", Sym::Scissors), (Panel::Keys, "Tastiera", Sym::Piano)];
        let tw = if self.compact { 28 } else { 132 };
        let mut x = a.x + 8;
        for (pn, lbl, s) in tabs {
            let r = Rect::new(x, head.y + 4, tw, hh - 8);
            if self.panel == pn {
                p.rrect(r, 6, rgb(0x4A4A50));
            }
            let k = hh / 2 - 2;
            if self.compact {
                draw_sym(p, cx.icons, s, r.centered(k, k), if self.panel == pn { TX } else { TX2 });
            } else {
                draw_sym(p, cx.icons, s, Rect::new(r.x + 8, r.cy() - k / 2, k, k), if self.panel == pn { TX } else { TX2 });
                label(p, Rect::new(r.x + 14 + k, r.y, r.w - k - 16, r.h), th.fs_small, lbl, if self.panel == pn { TX } else { TX2 }, Weight::Medium);
            }
            self.at(r, Hit::Tab(pn));
            x += tw + 4;
        }
        let ctx_r = Rect::new(x + 8, head.y, head.r() - x - 16, head.h);
        match self.panel {
            Panel::Smart => self.draw_smart(cx, p, body, ctx_r),
            Panel::Editor => self.draw_editor(cx, p, body, ctx_r),
            Panel::Keys => self.draw_keys(cx, p, body, ctx_r),
            Panel::None => {}
        }
    }

    /// Smart Controls: manopole del suono, EQ con la curva, effetti e Amp Designer.
    fn draw_smart(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, head: Rect) {
        let th = *cx.th;
        let Some(t) = self.track().cloned() else {
            return empty(p, cx.icons, a, Sym::Knob, "Nessuna traccia", "Aggiungi una traccia con + per avere i suoi controlli.", &th);
        };
        let sw = if self.compact { 200 } else { 340 };
        let sr = Rect::new(head.r() - sw, head.y + 4, sw, head.h - 8);
        seg_dark(p, sr, &["Controlli", "EQ", "Effetti", "Plugin"], self.smart_tab as usize, th.fs_small);
        for i in 0..4 {
            self.at(ui::seg_rect(sr, 4, i), Hit::SmartTab(i as u8));
        }
        let info_w = if self.compact { 0 } else { 230 };
        if info_w > 0 {
            let k = 64;
            let ir = Rect::new(a.x + 20, a.y + 18, info_w - 30, a.h - 36);
            tile(p, cx.icons, Rect::new(ir.x, ir.y, k, k), cat_of(&t));
            p.text_fit(ir.x, ir.y + k + 12, th.fs + 2, &t.name, TX, ir.w, Weight::Bold);
            let sub = if t.kind == Kind::Master { "Uscita principale" } else { t.patch().name };
            p.text_fit(ir.x, ir.y + k + 16 + th.fs * 3 / 2, th.fs_small, sub, TX2, ir.w, Weight::Regular);
            p.fill(Rect::new(a.x + info_w, a.y + 14, 1, a.h - 28), rgba(0xFFFFFF, 20));
        }
        let c = Rect::new(a.x + info_w + 12, a.y + 8, a.w - info_w - 24, a.h - 16);
        let dark = Theme { dark: true, ..th };
        match self.smart_tab {
            0 => {
                let knobs = self.knob_list(&t);
                let n = knobs.len() as i32;
                let kw = (c.w / n.max(1)).min(if self.compact { 90 } else { 150 });
                let ks = (kw * 60 / 100).min(c.h - th.fs * 3 - 10).max(24);
                let x0 = c.x + (c.w - kw * n) / 2;
                for (i, (lbl, v)) in knobs.iter().enumerate() {
                    let col = Rect::new(x0 + i as i32 * kw, c.y, kw, c.h);
                    let kr = Rect::new(col.cx() - ks / 2, col.y + (col.h - ks - th.fs * 3) / 2, ks, ks);
                    ui::knob(p, kr, *v as i32 * 10, th.accent, &dark);
                    p.text_center(Rect::new(col.x, kr.b() + 6, col.w, th.fs * 5 / 4), th.fs_small, lbl, TX, Weight::Medium);
                    p.text_center(Rect::new(col.x, kr.b() + 6 + th.fs * 5 / 4, col.w, th.fs * 5 / 4), th.fs_small.max(11), &format!("{v}"), TX2, Weight::Regular);
                    self.at(kr.inset(-6), Hit::Knob(i as u8));
                }
            }
            1 => self.draw_eq(cx, p, c, &t),
            3 => self.draw_plugins(cx, p, c, &t),
            _ => self.draw_fx(cx, p, c, &t),
        }
    }

    /// Manopole mostrate negli Smart Controls: (etichetta, valore 0..=100).
    fn knob_list(&self, t: &Track) -> Vec<(&'static str, u8)> {
        if t.kind == Kind::Master {
            return vec![("Volume", t.vol), ("Eco: tempo", self.doc.eco("ogni") * 6), ("Eco: ripetizioni", self.doc.eco("torna")), ("Compressione", t.fx.comp)];
        }
        (0..4).map(|i| (t.patch().knobs[i].label(), t.knob(i))).collect()
    }

    fn set_knob(&mut self, i: u8, v: u8) {
        let master = self.sel == MASTER;
        if master {
            match i {
                0 => self.doc.master.vol = v,
                1 => self.doc.set_eco("ogni", (v / 6).clamp(1, 16)),
                2 => self.doc.set_eco("torna", v.min(90)),
                _ => self.doc.master.fx.comp = v,
            }
        } else if let Some(t) = self.track_mut() {
            t.set_knob(i as usize, v);
        }
    }

    fn draw_eq(&mut self, cx: &mut Ctx, p: &mut Painter, c: Rect, t: &Track) {
        let th = *cx.th;
        // compatto: l'interruttore sta dentro il grafico, in alto a sinistra
        let top = if self.compact { 0 } else { 30 };
        let tg = if self.compact { Rect::new(c.x + 6, c.y + 6, 70, 18) } else { Rect::new(c.x, c.y, 110, 22) };
        let fx = t.fx;
        let g = Rect::new(c.x, c.y + top, c.w, c.h - top - th.fs_small - 10);
        self.eqr = g;
        p.rrect(g, 8, rgb(0x161618));
        let old = p.clip_to(g);
        // griglia: decadi e ±12 dB
        let fx_of = |f: f32| g.x + ((prisma::audio::math::log10(f / 20.0) / 3.0) * g.w as f32) as i32;
        for f in [50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0] {
            p.fill(Rect::new(fx_of(f), g.y, 1, g.h), rgba(0xFFFFFF, 16));
        }
        let yd = |d: f32| g.cy() - (d / 24.0 * (g.h / 2 - 8) as f32) as i32;
        for d in [-12.0, 0.0, 12.0] {
            p.fill(Rect::new(g.x, yd(d), g.w, 1), rgba(0xFFFFFF, if d == 0.0 { 40 } else { 16 }));
        }
        let e = sound::eq(&fx, 44100.0);
        let col = if fx.eq_on { rgb(0x64D2FF) } else { TX3 };
        let mut prev = None;
        for x in (g.x..g.r()).step_by(2) {
            let f = 20.0 * prisma::audio::math::pow(10.0, (x - g.x) as f32 / g.w as f32 * 3.0);
            let y = yd(e.curve(None, f));
            p.fill(Rect::new(x, y.min(g.cy()), 2, (y - g.cy()).abs().max(1)), fade(col, 50));
            if let Some((px, py)) = prev {
                p.line(px, py, x, y, 28, col);
            }
            prev = Some((x, y));
        }
        let hues = [0xFF6482, 0xFFB340, 0x63E06A, 0x5AC8FA];
        for i in 0..4 {
            let (x, y) = (fx_of(EQ_HZ[i]), yd(fx.eq[i] as f32));
            p.circle(x, y, 8, rgb(hues[i]));
            p.ring(x, y, 8, 2, rgb(0xFFFFFF));
            self.at(Rect::new(x - 12, y - 12, 24, 24), Hit::EqBand(i as u8));
        }
        p.restore(old);
        p.rrect(tg, 6, if fx.eq_on { th.accent } else { rgb(0x3A3A3D) });
        p.text_center(tg, th.fs_small, if fx.eq_on { "EQ attivo" } else { "EQ spento" }, rgb(0xFFFFFF), Weight::Medium);
        self.at(tg, Hit::EqOn);
        for i in 0..4 {
            let x = fx_of(EQ_HZ[i]);
            let s = format!("{} {:+} dB", EQ_NAMES[i], fx.eq[i]);
            let w = p.text_w(th.fs_small, &s);
            p.text((x - w / 2).clamp(g.x, g.r() - w), g.b() + 6, th.fs_small, &s, rgb(hues[i]));
        }
    }

    fn draw_fx(&mut self, cx: &mut Ctx, p: &mut Painter, c: Rect, t: &Track) {
        let th = *cx.th;
        let dark = Theme { dark: true, ..th };
        let master = t.kind == Kind::Master;
        let amp_w = if master { 0 } else { (c.w * 46 / 100).max(200) };
        let cards = if master { 1 } else { 3 };
        let cw = ((c.w - amp_w - 12 * cards) / cards).max(60);
        let fx = t.fx;
        let items: [(&str, u8, bool); 3] = [("Compressore", fx.comp, fx.comp > 0), ("Riverbero", fx.reverb, fx.reverb > 0), ("Eco", fx.echo, fx.echo > 0)];
        for (i, (lbl, v, on)) in items.iter().take(cards as usize).enumerate() {
            let r = Rect::new(c.x + i as i32 * (cw + 12), c.y, cw, c.h);
            p.rrect(r, 10, rgb(0x313134));
            let pw = Rect::new(r.x + 10, r.y + 10, 18, 18);
            p.circle(pw.cx(), pw.cy(), 9, if *on { th.accent } else { rgb(0x4A4A4F) });
            draw_sym(p, cx.icons, Sym::Power, pw.inset(4), rgb(0xFFFFFF));
            self.at(pw.inset(-4), Hit::FxPower(i as u8));
            label(p, Rect::new(pw.r() + 8, pw.y, r.w - 40, 18), th.fs_small, lbl, TX, Weight::Medium);
            let ks = (r.w.min(r.h - 50) * 60 / 100).max(20);
            let kr = Rect::new(r.cx() - ks / 2, r.y + 36 + (r.h - 56 - ks) / 2, ks, ks);
            ui::knob(p, kr, *v as i32 * 10, th.accent, &dark);
            p.text_center(Rect::new(r.x, kr.b() + 4, r.w, th.fs * 5 / 4), th.fs_small, &format!("{v}"), TX2, Weight::Regular);
            self.at(kr.inset(-6), Hit::FxKnob(i as u8));
        }
        if master {
            return;
        }
        // Amp Designer: modello e sei manopole su una piastra color crema
        let r = Rect::new(c.r() - amp_w, c.y, amp_w, c.h);
        p.rrect_grad(r, 10, rgb(0x3B3530), rgb(0x272320));
        p.stroke(r, 10, 1, rgba(0xFFFFFF, 30));
        let pw = Rect::new(r.x + 10, r.y + 10, 18, 18);
        p.circle(pw.cx(), pw.cy(), 9, if fx.amp.is_some() { rgb(0xFF9F0A) } else { rgb(0x4A4A4F) });
        draw_sym(p, cx.icons, Sym::Power, pw.inset(4), rgb(0xFFFFFF));
        self.at(pw.inset(-4), Hit::FxPower(3));
        label(p, Rect::new(pw.r() + 8, pw.y, 120, 18), th.fs_small, "Amp Designer", rgb(0xF5E6C8), Weight::Bold);
        let mr = Rect::new(r.r() - (r.w - 150).min(280) - 10, r.y + 8, (r.w - 150).min(280), 22);
        seg_dark(p, mr, &AMPS, fx.amp.map_or(9, |a| a.model as usize), th.fs_small * 9 / 10);
        for i in 0..4 {
            self.at(ui::seg_rect(mr, 4, i), Hit::AmpModel(i as u8));
        }
        let a = fx.amp.unwrap_or(Amp::new(0));
        let vals = [("Gain", a.gain), ("Bassi", a.bass), ("Medi", a.mid), ("Alti", a.treble), ("Presenza", a.presence), ("Master", a.master)];
        let kw = (r.w - 20) / 6;
        let ks = (kw * 66 / 100).min(r.h - 70).max(18);
        for (i, (lbl, v)) in vals.iter().enumerate() {
            let col = Rect::new(r.x + 10 + i as i32 * kw, r.y + 40, kw, r.h - 48);
            let kr = Rect::new(col.cx() - ks / 2, col.y + (col.h - ks - th.fs * 2) / 2, ks, ks);
            ui::knob(p, kr, *v as i32 * 10, if fx.amp.is_some() { rgb(0xFF9F0A) } else { TX3 }, &dark);
            p.text_center(Rect::new(col.x, kr.b() + 4, col.w, th.fs * 5 / 4), th.fs_small * 9 / 10, lbl, rgb(0xF5E6C8), Weight::Medium);
            self.at(kr.inset(-4), Hit::FxKnob(4 + i as u8));
        }
    }

    fn draw_editor(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, head: Rect) {
        let th = *cx.th;
        let Some(reg) = self.reg().cloned() else {
            return empty(p, cx.icons, a, Sym::Scissors, "Nessuna regione selezionata", "Fai clic su una regione: verde per le note, blu per l'audio, gialla per il batterista.", &th);
        };
        label(p, Rect::new(head.x, head.y, head.w / 2, head.h), th.fs_small, &reg.name, TX, Weight::Medium);
        match &reg.body {
            Body::Drums(_) => self.draw_drummer(cx, p, a, &reg),
            Body::Session(pl) => self.draw_session(cx, p, a, &reg, *pl),
            Body::Steps(sq) => self.draw_steps(cx, p, a, head, &sq.clone()),
            Body::Audio(_) => {
                p.fill(a, rgb(0x1A2230));
                let inner = a.inset(16);
                self.draw_audio_region(p, inner, &reg, rgb(0x64B4FF));
            }
            _ if gen::is_audio(&reg) => self.draw_wave(cx, p, a, head, &reg),
            Body::Midi(_) if self.st.score => {
                self.score_button(cx, p, head);
                self.draw_score(cx, p, a, &reg);
            }
            _ => {
                if matches!(reg.body, Body::Midi(_)) {
                    self.score_button(cx, p, head);
                }
                self.draw_roll(cx, p, a, head, &reg)
            }
        }
    }

    /// Rullo di pianoforte: tasti, griglia, note colorate per intensità, corsia delle intensità.
    fn draw_roll(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, head: Rect, reg: &Region) {
        let th = *cx.th;
        // barra: griglia, quantizza, trasponi
        let gw = if self.compact { 150 } else { 230 };
        let gr = Rect::new(head.r() - gw, head.y + 4, gw, head.h - 8);
        let names: Vec<&str> = GRIDS.iter().map(|g| g.1).collect();
        seg_dark(p, gr, &names, self.grid as usize, th.fs_small * 9 / 10);
        for i in 0..5 {
            self.at(ui::seg_rect(gr, 5, i), Hit::Grid(i as u8));
        }
        let mut x = gr.x - 8;
        let btns: [(&str, Hit); 3] = [("Q", Hit::Quantize), ("+12", Hit::Transpose(12)), ("−12", Hit::Transpose(-12))];
        for (lbl, h) in btns {
            let w = if lbl == "Q" { 26 } else { 34 };
            let b = Rect::new(x - w, gr.y, w, gr.h);
            p.rrect(b, 5, rgb(0x46464C));
            p.text_center(b, th.fs_small, lbl, TX, Weight::Medium);
            self.at(b, h);
            x -= w + 4;
            if self.compact {
                break;
            }
        }
        let kw = if self.compact { 28 } else { 46 };
        let vel_h = if self.compact { 0 } else { 46 };
        let g = Rect::new(a.x + kw, a.y, a.w - kw, a.h - vel_h);
        let rh = if self.compact { 9 } else { 12 };
        let rows = (g.h / rh).max(1);
        self.roll_rows = rows;
        let notes = reg.notes().to_vec();
        // nuova regione (o nuova altezza): centra le note in vista
        if self.roll_for != (self.sel, self.region, rows) {
            self.roll_for = (self.sel, self.region, rows);
            if let (Some(lo), Some(hi)) = (notes.iter().map(|n| n.key).min(), notes.iter().map(|n| n.key).max()) {
                self.roll_lo = ((lo as i32 + hi as i32) / 2 - rows / 2).clamp(0, 127) as u8;
            }
        }
        if self.roll_lo as i32 + rows > 128 {
            self.roll_lo = (128 - rows).max(0) as u8;
        }
        self.roll = Rect::new(g.x, g.y, g.w, rows * rh);
        self.at(self.roll, Hit::Roll);
        let span = reg.len.max(1) as i64;
        let xt = |t: u32| g.x + (t as i64 * g.w as i64 / span) as i32;
        let (bar, beat, grid) = (self.doc.bar(), self.doc.beat(), GRIDS[self.grid as usize].0);
        for row in 0..rows {
            let key = self.roll_lo as i32 + rows - 1 - row;
            let y = g.y + row * rh;
            let black = matches!(key % 12, 1 | 3 | 6 | 8 | 10);
            p.fill(Rect::new(g.x, y, g.w, rh), if black { rgb(0x202022) } else { rgb(0x29292C) });
            if key % 12 == 0 {
                p.fill(Rect::new(g.x, y + rh - 1, g.w, 1), rgba(0xFFFFFF, 30));
            }
            // tastiera
            let kr = Rect::new(a.x, y, kw, rh);
            p.fill(kr, if black { rgb(0x1A1A1C) } else { rgb(0xF2F2F5) });
            p.fill(Rect::new(a.x, y + rh - 1, kw, 1), rgb(0xBDBDC2));
            if key % 12 == 0 {
                let s = name(key as u8);
                p.text(a.x + 3, y + (rh - th.fs_small * 9 / 10 * 5 / 4) / 2, th.fs_small * 9 / 10, &s, rgb(0x6E6E73));
            }
            self.at(kr, Hit::PianoKey(key as u8));
        }
        let lines = reg.len / grid.max(1);
        if lines < 512 {
            for k in 0..=lines {
                let t = k * grid;
                let c = if t % bar == 0 { BARLINE } else if t % beat == 0 { rgb(0x37373B) } else { rgb(0x2E2E31) };
                p.fill(Rect::new(xt(t), g.y, 1, rows * rh), c);
            }
        }
        let old = p.clip_to(self.roll);
        for (i, n) in notes.iter().enumerate() {
            let row = self.roll_lo as i32 + rows - 1 - n.key as i32;
            let sel = self.notes_sel.contains(&i);
            let c = mix(rgb(0x2E8B3E), rgb(0x9BF08F), n.vel as u32 * 2);
            let nr = Rect::new(xt(n.at) + 1, g.y + row * rh + 1, (xt(n.end()) - xt(n.at) - 1).max(3), rh - 2);
            p.rrect(nr, 3, if sel { rgb(0xFFFFFF) } else { c });
            p.stroke(nr, 3, 1, rgba(0, 120));
            if nr.w > 34 && rh >= 12 {
                p.text_fit(nr.x + 4, nr.y + (nr.h - th.fs_small * 8 / 10) / 2 - 1, th.fs_small * 8 / 10, &studio::note_name(n.key as u8), rgb(0x10301A), nr.w - 6, Weight::Medium);
            }
        }
        // testina nella regione
        let pos = self.pos();
        if pos >= reg.at && pos < reg.end() {
            p.fill(Rect::new(xt(pos - reg.at), g.y, 1, rows * rh), rgb(0xF2F2F5));
        }
        p.restore(old);
        if vel_h > 0 {
            let vr = Rect::new(g.x, g.b() + 2, g.w, vel_h - 4);
            p.fill(vr, rgb(0x1E1E20));
            p.text(a.x + 4, vr.y + 4, th.fs_small * 9 / 10, "Intens.", TX3);
            for (i, n) in notes.iter().enumerate() {
                let h = (vr.h - 4) * n.vel as i32 / 127;
                let sel = self.notes_sel.contains(&i);
                p.fill(Rect::new(xt(n.at) + 1, vr.b() - h, 3, h), if sel { rgb(0xFFFFFF) } else { GREEN });
                p.circle(xt(n.at) + 2, vr.b() - h, 3, if sel { rgb(0xFFFFFF) } else { GREEN });
            }
            self.at(vr, Hit::VelLane);
        }
    }

    /// Editor del batterista: personaggi, piano XY, pezzi della batteria, rullate e swing.
    fn draw_drummer(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, reg: &Region) {
        let th = *cx.th;
        let Body::Drums(g) = reg.body else { return };
        let dark = Theme { dark: true, ..th };
        let lw = if self.compact { 0 } else if a.w > 1000 { 400 } else { 220 };
        if lw > 0 {
            // due colonne da sei batteristi (una sola se la finestra è stretta)
            let cols = if lw > 300 { 2 } else { 1 };
            let per = drummers().len().div_ceil(cols);
            let rh = ((a.h - 20) / per as i32).min(44);
            let cw = (lw - 20) / cols as i32;
            for (i, d) in drummers().iter().enumerate() {
                let y = a.y + 10 + (i % per) as i32 * rh;
                let r = Rect::new(a.x + 10 + (i / per) as i32 * cw, y, cw - 4, rh - 4);
                let sel = g.who as usize == i;
                if sel {
                    p.rrect(r, 8, rgb(0x46464C));
                }
                let av = rh - 12;
                let hue = [0xFF9F0A, 0xFF6482, 0x5AC8FA, 0xBF5AF2, 0x63E06A, 0xFFD60A][i % 6];
                p.rrect_grad(Rect::new(r.x + 6, r.y + (r.h - av) / 2, av, av), av / 2, rgb(hue), mix(rgb(hue), rgb(0), 90));
                p.text_center(Rect::new(r.x + 6, r.y + (r.h - av) / 2, av, av), th.fs_small, &d.name[..1], rgb(0xFFFFFF), Weight::Bold);
                p.text_fit(r.x + av + 14, r.y + r.h / 2 - th.fs * 5 / 4 + 2, th.fs_small, d.name, TX, r.w - av - 20, Weight::Medium);
                p.text_fit(r.x + av + 14, r.y + r.h / 2 + 1, th.fs_small * 9 / 10, d.genre, TX2, r.w - av - 20, Weight::Regular);
                self.at(r, Hit::Drummer(i as u8));
            }
            p.fill(Rect::new(a.x + lw, a.y + 10, 1, a.h - 20), rgba(0xFFFFFF, 20));
        }
        // piano XY
        let pw = if self.compact { 180 } else { 240 };
        let side = (a.h - 28).min(a.w - lw - pw - 40).max(60);
        let xy = Rect::new(a.x + lw + 20, a.y + (a.h - side) / 2 - 4, side * 13 / 10, side);
        self.xy = xy;
        p.rrect_grad(xy, 10, rgb(0x3A3426), rgb(0x2A261D));
        p.stroke(xy, 10, 1, fade(YELLOW, 90));
        for i in 1..4 {
            p.fill(Rect::new(xy.x + xy.w * i / 4, xy.y + 6, 1, xy.h - 12), rgba(0xFFFFFF, 14));
            p.fill(Rect::new(xy.x + 6, xy.y + xy.h * i / 4, xy.w - 12, 1), rgba(0xFFFFFF, 14));
        }
        let fs = th.fs_small * 9 / 10;
        p.text(xy.x + 8, xy.cy() - fs, fs, "Semplice", TX2);
        let w = p.text_w(fs, "Complesso");
        p.text(xy.r() - w - 8, xy.cy() - fs, fs, "Complesso", TX2);
        p.text_center(Rect::new(xy.x, xy.y + 4, xy.w, fs * 5 / 4), fs, "Forte", TX2, Weight::Regular);
        p.text_center(Rect::new(xy.x, xy.b() - fs * 5 / 4 - 4, xy.w, fs * 5 / 4), fs, "Morbido", TX2, Weight::Regular);
        let (px, py) = (xy.x + 10 + (xy.w - 20) * g.x as i32 / 100, xy.b() - 10 - (xy.h - 20) * g.y as i32 / 100);
        p.circle(px, py, 18, fade(YELLOW, 60));
        p.shadow(Rect::new(px - 10, py - 10, 20, 20), 10, 4, 2, rgba(0, 140));
        p.circle(px, py, 10, YELLOW);
        p.circle(px, py, 4, rgb(0xFFF4C2));
        self.at(xy, Hit::Xy);
        // pezzi e manopole
        let rr = Rect::new(xy.r() + 20, a.y + 10, a.r() - xy.r() - 30, a.h - 20);
        let pieces = [(PERC, "Percussioni", Sym::Music), (HATS, "Charleston e piatti", Sym::Star), (KICK, "Cassa e rullante", Sym::Drum), (TOMS, "Tom", Sym::Drum)];
        let ph = ((rr.h - 70) / 4).clamp(18, 30);
        for (i, (bit, lbl, s)) in pieces.iter().enumerate() {
            let r = Rect::new(rr.x, rr.y + i as i32 * (ph + 4), rr.w, ph);
            let on = g.parts & bit != 0;
            p.rrect(r, 6, if on { rgb(0x4A4330) } else { rgb(0x313134) });
            draw_sym(p, cx.icons, *s, Rect::new(r.x + 8, r.cy() - 7, 14, 14), if on { YELLOW } else { TX3 });
            label(p, Rect::new(r.x + 30, r.y, r.w - 80, r.h), th.fs_small, lbl, if on { TX } else { TX2 }, Weight::Regular);
            ui::toggle(p, Rect::new(r.r() - 42, r.y, 34, r.h), on, &Theme { accent: rgb(0xD9A400), ..dark });
            self.at(r, Hit::Piece(*bit));
        }
        let ky = rr.y + 4 * (ph + 4) + 6;
        let ks = (rr.b() - ky - th.fs * 2).clamp(20, 44);
        for (i, (lbl, v)) in [("Rullate", g.fill), ("Swing", g.swing)].iter().enumerate() {
            let col = Rect::new(rr.x + i as i32 * rr.w / 2, ky, rr.w / 2, rr.b() - ky);
            let kr = Rect::new(col.cx() - ks / 2, col.y, ks, ks);
            ui::knob(p, kr, *v as i32 * 10, YELLOW, &dark);
            p.text_center(Rect::new(col.x, kr.b() + 2, col.w, th.fs * 5 / 4), th.fs_small * 9 / 10, &format!("{lbl} {v}"), TX2, Weight::Regular);
            self.at(kr.inset(-4), Hit::FxKnob(10 + i as u8));
        }
    }

    /// Editor audio: forma d'onda della regione con dissolvenze, guadagno e trasposizione.
    fn draw_wave(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, head: Rect, reg: &Region) {
        let th = *cx.th;
        let Body::Loop(id) = reg.body else { return };
        let l = loop_at(id);
        let info = format!("{} · {} · {} bpm in origine · {}", GENRES[l.genre as usize], INSTS[l.inst as usize], l.bpm, l.key.map_or(String::from("—"), |k| key_name(k, l.minor)));
        if !self.compact {
            label(p, Rect::new(head.x + head.w / 3, head.y, head.w / 2, head.h), th.fs_small, &info, TX2, Weight::Regular);
        }
        let mut x = head.r();
        for (lbl, h) in [("+1", Hit::Transpose(1)), ("−1", Hit::Transpose(-1))] {
            let b = Rect::new(x - 32, head.y + 5, 30, head.h - 10);
            p.rrect(b, 5, rgb(0x46464C));
            p.text_center(b, th.fs_small, lbl, TX, Weight::Medium);
            self.at(b, h);
            x -= 36;
        }
        let side = if self.compact { 0 } else { 170 };
        let w = Rect::new(a.x + 12, a.y + 12, a.w - side - 24, a.h - 24);
        self.wave = w;
        p.rrect(w, 8, rgb(0x14263A));
        let key = (id, reg.shift, self.doc.bpm, self.doc.key);
        let doc = &self.doc;
        let peaks = self.waves.entry(key).or_insert_with(|| gen::loop_peaks(doc, id, reg.shift, 256)).clone();
        let cyc = l.bars * self.doc.bar();
        let span = reg.len.max(1) as i64;
        let fi = (reg.fade_in as i64 * w.w as i64 / span) as i32;
        let fo = (reg.fade_out as i64 * w.w as i64 / span) as i32;
        let g = prisma::audio::math::exp2(reg.gain as f32 / 6.0);
        for x in w.x..w.r() {
            let t = ((x - w.x) as i64 * span / w.w.max(1) as i64) as u32;
            let pk = peaks[((t % cyc.max(1)) as usize * peaks.len() / cyc.max(1) as usize).min(peaks.len() - 1)] as f32;
            let env = ((x - w.x) as f32 / fi.max(1) as f32).min((w.r() - x) as f32 / fo.max(1) as f32).min(1.0);
            let h = ((pk * g * env).min(255.0) as i32 * (w.h / 2 - 6) / 255).max(0);
            p.fill(Rect::new(x, w.cy() - h, 1, 2 * h + 1), rgb(0x64B5FF));
        }
        for k in 1..(reg.len / cyc.max(1)) {
            let x = w.x + (k as i64 * cyc as i64 * w.w as i64 / span) as i32;
            p.fill(Rect::new(x, w.y + 4, 1, w.h - 8), rgba(0xFFFFFF, 40));
        }
        p.line(w.x, w.b() - 4, w.x + fi, w.y + 4, 24, YELLOW);
        p.line(w.r() - fo, w.y + 4, w.r(), w.b() - 4, 24, YELLOW);
        self.at(w, Hit::Wave);
        if side > 0 {
            let s = Rect::new(w.r() + 16, a.y + 14, side - 24, a.h - 28);
            let ks = 54.min(s.h - 50);
            let kr = Rect::new(s.cx() - ks / 2, s.y + 6, ks, ks);
            ui::knob(p, kr, (reg.gain as i32 + 24) * 1000 / 36, BLUE, &Theme { dark: true, ..th });
            self.at(kr.inset(-4), Hit::Gain);
            p.text_center(Rect::new(s.x, kr.b() + 4, s.w, th.fs * 5 / 4), th.fs_small, &format!("Guadagno {:+} dB", reg.gain), TX2, Weight::Regular);
            p.text_center(Rect::new(s.x, kr.b() + 8 + th.fs * 5 / 4, s.w, th.fs * 5 / 4), th.fs_small, &format!("Trasposizione {:+}", reg.shift), TX2, Weight::Regular);
            p.text_center(Rect::new(s.x, kr.b() + 12 + th.fs * 5 / 2, s.w, th.fs * 5 / 4), th.fs_small * 9 / 10, "Trascina gli angoli: dissolvenze", TX3, Weight::Regular);
        }
    }

    /// Tastiera a schermo, con le lettere della tastiera musicale.
    fn draw_keys(&mut self, cx: &mut Ctx, p: &mut Painter, a: Rect, head: Rect) {
        let th = *cx.th;
        let mut x = head.x;
        for (lbl, h) in [("−", Hit::Octave(-1)), ("+", Hit::Octave(1))] {
            let b = Rect::new(x, head.y + 5, 26, head.h - 10);
            p.rrect(b, 5, rgb(0x46464C));
            p.text_center(b, th.fs, lbl, TX, Weight::Medium);
            self.at(b, h);
            x += 30;
        }
        label(p, Rect::new(x + 4, head.y, 90, head.h), th.fs_small, &format!("Ottava Do{}", self.octave), TX, Weight::Medium);
        if !self.compact {
            let vr = Rect::new(x + 110, head.y + 6, 140, head.h - 12);
            label(p, Rect::new(vr.x, head.y, 60, head.h), th.fs_small, "Intensità", TX2, Weight::Regular);
            let s = Rect::new(vr.x + 64, vr.y, 90, vr.h);
            p.rrect(Rect::new(s.x, s.cy() - 2, s.w, 4), 2, rgb(0x161618));
            p.rrect(Rect::new(s.x, s.cy() - 2, s.w * self.vel as i32 / 127, 4), 2, th.accent);
            p.circle(s.x + s.w * self.vel as i32 / 127, s.cy(), 6, rgb(0xEDEDF0));
            self.at(s.inset_xy(-4, -2), Hit::KeyVel);
            label(p, Rect::new(s.r() + 14, head.y, head.r() - s.r() - 14, head.h), th.fs_small * 9 / 10, "Tastiera musicale: A W S E D F T G Y H U J K · Z X ottava", TX3, Weight::Regular);
        }
        let octs = if a.w > 900 { 3 } else { 2 };
        let whites = 7 * octs + 1;
        let kb = a.inset_xy(10, 8);
        let ww = kb.w / whites;
        let base = (self.octave as i32 + 1) * 12;
        let held: Vec<u8> = self.held.iter().map(|h| h.0).collect();
        let wsemi = [0, 2, 4, 5, 7, 9, 11];
        for i in 0..whites {
            let key = (base + (i / 7) * 12 + wsemi[i as usize % 7]) as u8;
            let r = Rect::new(kb.x + i * ww, kb.y, ww - 2, kb.h);
            let down = held.contains(&key);
            p.rrect_grad(r, 5, if down { rgb(0xC8D8F0) } else { rgb(0xFFFFFF) }, if down { rgb(0xA8BCD8) } else { rgb(0xE4E4E8) });
            if key % 12 == 0 {
                p.text_center(Rect::new(r.x, r.b() - th.fs * 2, r.w, th.fs * 5 / 4), th.fs_small * 9 / 10, &name(key), rgb(0x8E8E93), Weight::Regular);
            }
            if let Some((c, _)) = TYPING.iter().find(|t| base + t.1 as i32 == key as i32) {
                p.text_center(Rect::new(r.x, r.b() - th.fs * 4, r.w, th.fs * 5 / 4), th.fs_small, &c.to_uppercase().collect::<String>(), rgb(0x5E5E66), Weight::Medium);
            }
            self.at(r, Hit::PianoKey(key));
        }
        for i in 0..whites - 1 {
            let s = wsemi[i as usize % 7];
            if s == 4 || s == 11 {
                continue;
            }
            let key = (base + (i / 7) * 12 + s + 1) as u8;
            let r = Rect::new(kb.x + i * ww + ww * 2 / 3, kb.y, ww * 2 / 3 - 2, kb.h * 6 / 10);
            let down = held.contains(&key);
            p.rrect_grad(r, 4, if down { rgb(0x4A5A78) } else { rgb(0x3A3A3E) }, if down { rgb(0x2A3448) } else { rgb(0x111113) });
            if let Some((c, _)) = TYPING.iter().find(|t| base + t.1 as i32 == key as i32) {
                p.text_center(Rect::new(r.x, r.b() - th.fs * 2, r.w, th.fs * 5 / 4), th.fs_small * 9 / 10, &c.to_uppercase().collect::<String>(), rgb(0xBDBDC2), Weight::Medium);
            }
            self.at(r, Hit::PianoKey(key));
        }
    }

    fn draw_loops(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, overlay: bool) {
        let th = dark(cx.th);
        if overlay {
            p.shadow(r, 10, 18, 4, rgba(0, 110));
        }
        p.fill(r, th.window);
        p.fill(Rect::new(r.x, r.y, 1, r.h), th.sep);
        self.at(r, Hit::Block);
        let pad = 12;
        let mut y = r.y + 10;
        p.text_ex(r.x + pad, y, th.fs + 2, "Loop", th.text, Face::Ui, Weight::Bold);
        let cnt = self.loop_list().len();
        let s = format!("{cnt} loop");
        let w = p.text_w(th.fs_small, &s);
        p.text(r.r() - pad - w, y + 3, th.fs_small, &s, th.text2);
        y += th.fs * 2;
        let sf = Rect::new(r.x + pad, y, r.w - 2 * pad, if self.compact { 20 } else { 26 });
        ui::search_field(p, cx.icons, sf, &self.loop_q.text, self.loop_focus, "Cerca nei loop", &th);
        self.at(sf, Hit::LoopSearch);
        y = sf.b() + 8;
        // filtri a pillole: generi e strumenti (compatto: una riga sola, la ricerca fa il resto)
        let mut x = r.x + pad;
        for (row, n) in [(0, GENRES.len()), (1, INSTS.len())] {
            if !self.compact {
                x = r.x + pad;
            }
            for i in 0..n {
                let t = if row == 0 { GENRES[i] } else { INSTS[i] };
                let w = p.text_w(th.fs_small, t) + 16;
                if x + w > r.r() - pad {
                    if self.compact {
                        continue;
                    }
                    x = r.x + pad;
                    y += th.fs_small + 12;
                }
                let b = Rect::new(x, y, w, th.fs_small + 8);
                let on = if row == 0 { self.genre == Some(i as u8) } else { self.inst == Some(i as u8) };
                p.rrect(b, b.h / 2, if on { th.accent } else { th.sel_soft });
                p.text_center(b, th.fs_small, t, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Regular);
                self.at(b, if row == 0 { Hit::Genre(i as u8) } else { Hit::Inst(i as u8) });
                x += w + 6;
            }
            if !self.compact || row == 1 {
                y += th.fs_small + 14;
            }
        }
        if !self.compact && r.h > 560 {
            y = self.draw_tags(p, r.x + pad, y - 6, r.w - 2 * pad, &th) + 6;
        }
        p.fill(Rect::new(r.x, y, r.w, 1), th.sep);
        let list = self.loop_list();
        let rh = if self.compact { 26 } else { 40 };
        let lr = Rect::new(r.x, y + 1, r.w, r.b() - y - 1);
        self.loop_scroll = self.loop_scroll.clamp(0, (list.len() as i32 * rh - lr.h).max(0));
        let old = p.clip_to(lr);
        let playing = self.snd.as_ref().and_then(|s| if let Mode::Preview(id) = s.mode { Some(id) } else { None });
        for (i, l) in list.iter().enumerate() {
            let rr = Rect::new(r.x, lr.y + i as i32 * rh - self.loop_scroll, r.w, rh);
            if rr.b() < lr.y || rr.y > lr.b() {
                continue;
            }
            if i % 2 == 1 {
                p.fill(rr, th.hover);
            }
            let on = playing == Some(l.id);
            let pb = Rect::new(rr.x + pad, rr.cy() - 10, 20, 20);
            p.circle(pb.cx(), pb.cy(), 10, if on { th.accent } else { th.sel_soft });
            draw_sym(p, cx.icons, if on { Sym::Pause } else { Sym::Play }, pb.inset(6), if on { rgb(0xFFFFFF) } else { th.text });
            let tag = if l.audio { BLUE } else if l.inst == 0 { YELLOW } else { GREEN };
            let tr = Rect::new(pb.r() + 8, rr.cy() - 7, 14, 14);
            p.rrect(tr, 3, tag);
            draw_sym(p, cx.icons, if l.audio { Sym::Wave } else { Sym::Music }, tr.inset(3), rgb(0xFFFFFF));
            let tx = tr.r() + 8;
            let meta = format!("{} · {} bpm · {} batt.", l.key.map_or(String::from("—"), |k| key_name(k, l.minor)), l.bpm, l.bars);
            if self.compact {
                p.text_fit(tx, rr.cy() - th.fs_small * 5 / 8, th.fs_small, &l.name, th.text, rr.r() - tx - 30, Weight::Regular);
            } else {
                p.text_fit(tx, rr.y + 5, th.fs, &l.name, th.text, rr.r() - tx - 36, Weight::Regular);
                p.text_fit(tx, rr.y + 7 + th.fs * 5 / 4, th.fs_small, &meta, th.text2, rr.r() - tx - 36, Weight::Regular);
            }
            self.at(rr, Hit::Loop(l.id));
            let ab = Rect::new(rr.r() - pad - 20, rr.cy() - 10, 20, 20);
            p.rrect(ab, 6, th.sel_soft);
            draw_sym(p, cx.icons, Sym::Plus, ab.inset(5), th.accent);
            self.at(ab, Hit::LoopAdd(l.id));
        }
        if list.is_empty() {
            p.text_center(Rect::new(lr.x, lr.y + 30, lr.w, 20), th.fs, "Nessun loop con questi filtri", th.text2, Weight::Regular);
        }
        p.restore(old);
        ui::scrollbar(p, lr, list.len() as i32 * rh, lr.h, self.loop_scroll, &th);
    }

    fn draw_export(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, fmt: u8) {
        let th = dark(cx.th);
        p.fill(r, rgba(0, 90));
        self.at(r, Hit::Block);
        let w = (r.w - 40).min(420);
        let pad = if self.compact { 12 } else { 22 };
        // alto quanto il contenuto: titolo, riassunto, formato, nota, destinazione, pulsanti
        let notes = if self.compact { 0 } else { th.fs_small * 3 + 16 };
        let h = (pad * 2 + 34 + th.fs * 2 + 34 + notes + 28 + 12).min(r.h - 16);
        let s = Rect::new(r.cx() - w / 2, r.y + 8, w, h);
        p.shadow(s, 12, 30, 10, rgba(0, 120));
        p.rrect(s, 12, th.window);
        p.stroke(s, 12, 1, th.sep);
        self.at(s, Hit::Block);
        let mut y = s.y + pad;
        draw_sym(p, cx.icons, Sym::Share, Rect::new(s.x + pad, y, 22, 22), th.accent);
        p.text_ex(s.x + pad + 32, y + 2, th.fs + 2, "Esporta brano su disco", th.text, Face::Ui, Weight::Bold);
        y += 34;
        let name = self.file.map_or(String::from("Brano"), |f| String::from(stem(&cx.fs.node(f).name)));
        let ms = self.doc.len_ms();
        p.text_fit(s.x + pad, y, th.fs, &format!("«{name}» · {}:{:02} · {} tracce", ms / 60000, ms / 1000 % 60, self.doc.tracks.len()), th.text2, s.w - 2 * pad, Weight::Regular);
        y += th.fs * 2;
        label(p, Rect::new(s.x + pad, y, 80, 26), th.fs, "Formato", th.text, Weight::Regular);
        let seg = Rect::new(s.x + pad + 86, y, s.w - 2 * pad - 86, 26);
        ui::segmented_text(p, seg, &["WAV", "FLAC", "AIFF"], fmt as usize, &th);
        for i in 0..3 {
            self.at(ui::seg_rect(seg, 3, i), Hit::Format(i as u8));
        }
        y += 34;
        let q = ["44,1 kHz · 16 bit · stereo, senza perdita", "44,1 kHz · 16 bit · compresso senza perdita", "44,1 kHz · 16 bit · stereo, per Mac"][fmt as usize % 3];
        // dove finisce, prima di premere: mai sovrascrivere in silenzio
        if !self.compact {
            p.text(s.x + pad + 86, y, th.fs_small, q, th.text2);
            y += th.fs_small * 3 / 2 + 8;
            let to = match self.file.filter(|&f| cx.fs.exists(f)) {
                Some(f) => {
                    let dir = cx.fs.node(f).parent;
                    format!("Salva in «{}» come «{}»", cx.fs.node(dir).name, cx.fs.free_name(dir, &format!("{name}.{}", ["wav", "flac", "aiff"][fmt as usize % 3])))
                }
                None => "Salva prima il progetto: il brano va nella sua cartella".into(),
            };
            p.text_fit(s.x + pad, y, th.fs_small, &to, th.text, s.w - 2 * pad, Weight::Regular);
        }
        let bw = 100;
        let go = Rect::new(s.r() - pad - bw, s.b() - pad - 28, bw, 28);
        ui::button(p, go, "Esporta", true, &th);
        self.at(go, Hit::ExportGo);
        let no = Rect::new(go.x - bw - 10, go.y, bw, 28);
        ui::button(p, no, "Annulla", false, &th);
        self.at(no, Hit::Cancel);
        let ma = Rect::new(s.x + pad, go.y, (no.x - s.x - pad - 10).min(130), 28);
        ui::button(p, ma, "Mastering…", false, &th);
        self.at(ma, Hit::S(S::MasterOpen));
    }

    fn draw_new_track(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = dark(cx.th);
        p.fill(r, rgba(0, 90));
        self.at(r, Hit::Block);
        let w = (r.w - 30).min(720);
        let h = if self.compact { 150 } else { 250 };
        let s = Rect::new(r.cx() - w / 2, r.y + (r.h - h) / 3, w, h);
        p.shadow(s, 12, 30, 10, rgba(0, 120));
        p.rrect(s, 12, th.window);
        self.at(s, Hit::Block);
        let pad = if self.compact { 10 } else { 22 };
        p.text_ex(s.x + pad, s.y + pad, th.fs + 2, "Scegli un tipo di traccia", th.text, Face::Ui, Weight::Bold);
        let opts = [(0usize, "Strumento", "Suona con la tastiera"), (8, "Audio", "Loop e file audio"), (7, "Batterista", "Un batterista virtuale"), (4, "Session Player", "Basso, tastiere o chitarra che seguono gli accordi"), (2, "Passi", "Sequencer a passi")];
        let cw = (s.w - 2 * pad - 12 * 4) / 5;
        let top = s.y + pad + th.fs * 2 + 8;
        for (i, (cat, t, d)) in opts.iter().enumerate() {
            let c = Rect::new(s.x + pad + i as i32 * (cw + 12), top, cw, s.b() - pad - top - 36);
            let on = self.nt as usize == i;
            p.rrect(c, 10, if on { fade(th.accent, 70) } else if c.contains(self.mouse.0, self.mouse.1) { rgba(0xFFFFFF, 40) } else { th.sel_soft });
            if on {
                p.stroke(c, 10, 2, th.accent);
            }
            let k = (c.h - th.fs * 3 - 10).min(64).max(20);
            tile(p, cx.icons, Rect::new(c.cx() - k / 2, c.y + 8, k, k), *cat);
            p.text_center(Rect::new(c.x, c.y + k + 14, c.w, th.fs * 5 / 4), th.fs_small, t, th.text, Weight::Medium);
            if !self.compact {
                p.text_center(Rect::new(c.x, c.y + k + 16 + th.fs * 5 / 4, c.w, th.fs * 5 / 4), th.fs_small * 9 / 10, d, th.text2, Weight::Regular);
            }
            self.at(c, Hit::NewTrack(i as u8));
        }
        let go = Rect::new(s.r() - pad - 90, s.b() - pad - 26, 90, 26);
        ui::button(p, go, "Crea", true, &th);
        self.at(go, Hit::NewTrackGo);
        let no = Rect::new(go.x - 100, go.y, 90, 26);
        ui::button(p, no, "Annulla", false, &th);
        self.at(no, Hit::Cancel);
    }
}

/// Stato vuoto curato: simbolo grande, titolo e suggerimento.
fn empty(p: &mut Painter, ic: &mut Icons, a: Rect, s: Sym, title: &str, hint: &str, th: &Theme) {
    let k = (a.h / 4).clamp(18, 44);
    let y = a.y + (a.h - k - th.fs * 3) / 2;
    draw_sym(p, ic, s, Rect::new(a.cx() - k / 2, y, k, k), TX3);
    p.text_center(Rect::new(a.x, y + k + 8, a.w, th.fs * 5 / 4), th.fs, title, TX2, Weight::Medium);
    p.text_center(Rect::new(a.x + 20, y + k + 10 + th.fs * 5 / 4, a.w - 40, th.fs * 5 / 4), th.fs_small, hint, TX3, Weight::Regular);
}

/// Copertine dei modelli del selettore.
fn template_art(p: &mut Painter, ic: &mut Icons, r: Rect, i: usize) {
    let (a, b, s) = [(0x3A3A40, 0x1C1C20, Sym::Plus), (0x7D7AFF, 0x3A37B8, Sym::Piano), (0xFF9F0A, 0xB8520A, Sym::Amp), (0x5AC8FA, 0x0A64C8, Sym::Mic), (0xBF5AF2, 0x5E1F8C, Sym::Drum), (0x30D5C8, 0x0A6E8C, Sym::Synth), (0xD9A066, 0x7A4A22, Sym::Guitar)][i % 7];
    p.shadow(r, r.w / 5, 10, 4, rgba(0, 90));
    p.rrect_grad(r, r.w / 5, rgb(a), rgb(b));
    // onde decorative
    for k in 0..3 {
        let y = r.y + r.h * (60 + k * 10) / 100;
        p.fill(Rect::new(r.x + r.w / 8, y, r.w * 3 / 4, (r.h / 60).max(1)), rgba(0xFFFFFF, 40 - k as u8 * 10));
    }
    p.stroke(r, r.w / 5, 1, rgba(0xFFFFFF, 60));
    let k = r.w * 40 / 100;
    draw_sym(p, ic, s, Rect::new(r.cx() - k / 2, r.y + r.h * 18 / 100, k, k), rgb(0xFFFFFF));
}

// ---------------------------------------------------------------- App

impl App for Diapason {
    fn kind(&self) -> AppKind {
        AppKind::Diapason
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Diapason".into(), |f| stem(&fs.node(f).name).into())
    }
    fn size(&self) -> (i32, i32) {
        (1180, 720)
    }
    fn min_size(&self) -> (i32, i32) {
        (460, 250)
    }
    fn sidebar(&self) -> i32 {
        if self.chooser {
            200
        } else if self.lib {
            LIB_W
        } else {
            0
        }
    }
    fn modal(&self) -> bool {
        self.export.is_some() || self.new_track || self.st.sheet != 0
    }
    fn bar(&self) -> Option<Color> {
        (!self.chooser).then_some(HDR)
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn typing(&self) -> bool {
        self.loop_focus
    }
    fn goto(&mut self, what: &str) {
        let first = |d: &Diapason, f: &dyn Fn(&Region) -> bool| d.doc.tracks.iter().enumerate().find_map(|(t, tr)| tr.regions.iter().position(f).map(|r| (t, r)));
        let pick = |d: &mut Diapason, f: &dyn Fn(&Region) -> bool| {
            if let Some((t, r)) = first(d, f) {
                (d.sel, d.region) = (t, Some(r));
            }
            d.panel = Panel::Editor;
        };
        self.chooser = what == "chooser";
        match what {
            "mixer" => self.mixer = true,
            "library" => self.lib = true,
            "loops" => self.loops = true,
            "smart" | "eq" | "fx" => {
                self.panel = Panel::Smart;
                self.smart_tab = match what { "eq" => 1, "fx" => 2, _ => 0 };
            }
            "keys" => self.panel = Panel::Keys,
            "editor" => pick(self, &|r| matches!(r.body, Body::Midi(_))),
            "drummer" => pick(self, &|r| matches!(r.body, Body::Drums(_))),
            "audio" => pick(self, &|r| gen::is_audio(r)),
            "export" => self.export = Some(0),
            "plugins" => {
                self.panel = Panel::Smart;
                self.smart_tab = 3;
                self.sel = self.doc.tracks.iter().rposition(|t| !t.fxs.is_empty()).unwrap_or(0);
                self.st.plug = 1;
            }
            "manager" => self.st.sheet = 1,
            "mastering" => {
                self.st.sheet = 2;
                self.master_now();
            }
            "live" => {
                self.st.live = true;
                self.panel = Panel::None;
                if self.doc.live.cells.is_empty() {
                    self.doc.live = suite::diapason::Live::from_song(&self.doc);
                }
                self.st.active = (0..self.doc.tracks.len()).map(|t| self.doc.live.cell(t, 1).map(|_| 1)).collect();
            }
            "chords" => self.st.chords = true,
            "score" => {
                self.st.score = true;
                pick(self, &|r| matches!(r.body, Body::Midi(_)));
            }
            "session" => pick(self, &|r| matches!(r.body, Body::Session(_))),
            "steps" => pick(self, &|r| matches!(r.body, Body::Steps(_))),
            "newtrack" => self.new_track = true,
            "master" => {
                self.show_master = true;
                self.sel = MASTER;
            }
            "automation" => {
                if let Some(t) = self.doc.tracks.iter().position(|t| !t.auto_vol.is_empty()) {
                    self.sel = t;
                }
            }
            _ => {}
        }
        if let Some(t) = what.strip_prefix("track:").and_then(|n| n.parse().ok()) {
            self.sel = t;
        }
        self.cat = self.track().map_or(0, |t| t.patch().cat as usize);
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = dark(cx.th);
        self.tool.clear();
        if self.chooser {
            p.text_center(r, th.fs, "Nuovo progetto", th.text, Weight::Bold);
            return;
        }
        let narrow = r.w < 700;
        let b = (r.h * 62 / 100).clamp(18, 30);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        let toggles = [(Sym::Sidebar, self.lib, 1u8), (Sym::Knob, self.panel == Panel::Smart, 2), (Sym::Scissors, self.panel == Panel::Editor, 3)];
        for (s, on, id) in toggles {
            if narrow && id == 3 {
                continue;
            }
            let br = Rect::new(x, y, b + 4, b);
            ui::icon_button(p, cx.icons, br, s, on, &th);
            self.tool.push((br, Hit::Tool(id)));
            x += b + 8;
        }
        // trasporto e display al centro
        let lcd_w = if narrow { 112 } else if r.w < 1000 { 300 } else { 380 };
        let tb = if narrow { 2 } else { 4 };
        let tw = tb * (b + 6) + 8 + lcd_w + if narrow { 0 } else { 2 * (b + 6) + 8 };
        let mut cxp = (r.x + (r.w - tw) / 2).max(x + 8);
        let playing = self.playing();
        let trans: [(Sym, bool, u8); 4] = [(Sym::Prev, false, 10), (if playing { Sym::Pause } else { Sym::Play }, playing, 11), (Sym::Record, self.recording(), 12), (Sym::Repeat, self.doc.cycle_on, 13)];
        for (s, on, id) in trans {
            if narrow && (id == 10 || id == 13) {
                continue;
            }
            let br = Rect::new(cxp, y, b + 2, b);
            if id == 12 {
                p.rrect(br, 6, if on { fade(RED, 70) } else { 0 });
                draw_sym(p, cx.icons, s, br.centered(b * 50 / 100, b * 50 / 100), RED);
            } else if id == 13 && on {
                p.rrect(br, 6, fade(CYCLE, 200));
                draw_sym(p, cx.icons, s, br.centered(b * 58 / 100, b * 58 / 100), rgb(0x1C1C1E));
            } else {
                ui::icon_button(p, cx.icons, br, s, on, &th);
            }
            self.tool.push((br, Hit::Tool(id)));
            cxp += b + 6;
        }
        cxp += 4;
        let lr = Rect::new(cxp, r.y + 4, lcd_w, r.h - 8);
        let counting = self.snd.as_ref().is_some_and(|s| s.eng.counting());
        lcd(p, lr, &th, &self.doc, self.pos(), counting, self.recording(), narrow);
        self.tool.push((lr, Hit::Tool(14)));
        cxp = lr.r() + 8;
        if !narrow {
            for (s, on, id) in [(Sym::Metronome, self.doc.click, 15u8), (Sym::Clock, self.doc.count_in, 16)] {
                let br = Rect::new(cxp, y, b + 2, b);
                ui::icon_button(p, cx.icons, br, s, on, &th);
                if on {
                    p.stroke(br, 6, 1, fade(th.accent, 160));
                }
                self.tool.push((br, Hit::Tool(id)));
                cxp += b + 6;
            }
        }
        // destra: vista tracce/mixer e loop
        let mut rx = r.r() - 8;
        let lb = Rect::new(rx - b - 4, y, b + 4, b);
        ui::icon_button(p, cx.icons, lb, Sym::Loop, self.loops, &th);
        self.tool.push((lb, Hit::Tool(20)));
        rx = lb.x - 8;
        if !narrow {
            let sw = 3 * (b + 10);
            let sr = Rect::new(rx - sw, y, sw, b);
            if sr.x > cxp + 4 {
                let v = if self.mixer { 2 } else { self.st.live as usize };
                ui::segmented(p, cx.icons, sr, &[Sym::List, Sym::Grid, Sym::Mixer], v, &th);
                self.tool.push((ui::seg_rect(sr, 3, 0), Hit::Tool(21)));
                self.tool.push((ui::seg_rect(sr, 3, 1), Hit::Tool(23)));
                self.tool.push((ui::seg_rect(sr, 3, 2), Hit::Tool(22)));
            }
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(tr, Hit::Tool(id))) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match id {
            1 => self.lib = !self.lib,
            2 => self.panel = if self.panel == Panel::Smart { Panel::None } else { Panel::Smart },
            3 => self.panel = if self.panel == Panel::Editor { Panel::None } else { Panel::Editor },
            10 => {
                self.head = 0;
                self.sx = 0;
                if self.playing() {
                    self.stop(cx);
                    self.head = 0;
                    self.start(cx, Mode::Play);
                }
            }
            11 => self.toggle(cx),
            12 => self.record(cx),
            13 => self.edit(cx, |s| s.cycle_on = !s.cycle_on),
            14 => {
                // celle del display: tempo (metà sinistra −1, destra +1), tonalità e metrica a giro
                let narrow = tr.w < 200;
                let first = tr.w * if narrow { 52 } else { 30 } / 100;
                let cw = (tr.w - first) / if narrow { 1 } else { 3 };
                let c = (x - tr.x - first).div_euclid(cw.max(1));
                match c {
                    0 => self.tempo(cx, if (x - tr.x - first) % cw.max(1) < cw / 2 { -1 } else { 1 }),
                    1 => self.edit(cx, |s| (s.key, s.minor) = if s.minor { ((s.key + 1) % 12, false) } else { (s.key, true) }),
                    2 => self.edit(cx, |s| s.sig = match s.sig { (4, 4) => (3, 4), (3, 4) => (6, 8), _ => (4, 4) }),
                    _ => {}
                }
            }
            15 => self.edit(cx, |s| s.click = !s.click),
            16 => self.edit(cx, |s| s.count_in = !s.count_in),
            20 => self.loops = !self.loops,
            21 => (self.mixer, self.st.live) = (false, false),
            22 => (self.mixer, self.st.live) = (true, false),
            23 => {
                (self.mixer, self.st.live) = (false, true);
                if self.doc.live.cells.is_empty() {
                    self.edit(cx, |s| s.live = suite::diapason::Live::from_song(s));
                }
            }
            _ => {}
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        self.hits.clear();
        self.now = cx.now_ms;
        self.compact = r.h < 360 || r.w < 640;
        if self.chooser {
            return self.draw_chooser(cx, p, r);
        }
        let sb = if self.lib && r.w >= 520 { LIB_W } else { 0 };
        let mut m = Rect::new(r.x + sb, r.y, r.w - sb, r.h);
        let loops_side = self.loops && !self.compact && m.w > LOOPS_W + 400;
        if loops_side {
            m.w -= LOOPS_W;
        }
        // compatto: il mixer prende tutto lo spazio
        if self.panel != Panel::None && !(self.compact && self.mixer) {
            let ph = if self.compact { m.h * 52 / 100 } else { (m.h * 40 / 100).clamp(200, 320) };
            let (pr, rest) = m.split_bottom(ph);
            self.draw_panel(cx, p, pr);
            m = rest;
        }
        if self.mixer {
            self.draw_mixer(cx, p, m);
        } else if self.st.live {
            self.draw_live(cx, p, m);
        } else {
            self.draw_tracks(cx, p, m);
        }
        if sb > 0 {
            self.draw_library(cx, p, Rect::new(r.x, r.y, sb, r.h), false);
        } else if self.lib {
            self.draw_library(cx, p, Rect::new(r.x + 6, r.y + 6, (r.w * 62 / 100).min(LIB_W), r.h - 12), true);
        }
        if self.loops {
            let lr = if loops_side { Rect::new(r.r() - LOOPS_W, r.y, LOOPS_W, r.h) } else { Rect::new(r.r() - (r.w - 40).min(LOOPS_W), r.y, (r.w - 40).min(LOOPS_W), r.h) };
            self.draw_loops(cx, p, lr, !loops_side);
        }
        if self.new_track {
            self.draw_new_track(cx, p, r);
        }
        if let Some(f) = self.export {
            self.draw_export(cx, p, r, f);
        }
        match self.st.sheet {
            1 => self.draw_manager(cx, p, r),
            2 => self.draw_master_sheet(cx, p, r),
            _ => {}
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        let Some(h) = self.hit(x, y) else { return };
        self.loop_focus = h == Hit::LoopSearch;
        let bar = self.doc.bar();
        match h {
            Hit::Template(i) => {
                if clicks >= 2 && self.tpl == i {
                    self.create(cx, i);
                } else {
                    self.tpl = i;
                }
            }
            Hit::ChooserGo => self.create(cx, self.tpl),
            Hit::ChooserCancel => self.chooser = false,
            Hit::Recent(f) => self.open_file(cx, f),
            Hit::Cat(i) => self.cat = if self.cat == i { usize::MAX } else { i },
            Hit::Patch(pi) => self.set_patch(cx, pi),
            Hit::Head(t) => {
                if self.sel != t {
                    self.region = None;
                }
                self.sel = t;
                self.cat = self.track().map_or(0, |t| t.patch().cat as usize);
            }
            Hit::Mute(t) => self.edit(cx, |s| s.tracks[t].mute = !s.tracks[t].mute),
            Hit::Solo(t) => self.edit(cx, |s| s.tracks[t].solo = !s.tracks[t].solo),
            Hit::Arm(t) => self.edit(cx, |s| {
                let on = !s.tracks[t].arm;
                s.tracks.iter_mut().for_each(|x| x.arm = false);
                s.tracks[t].arm = on;
            }),
            Hit::Vol(t) => {
                self.begin();
                self.sel = t;
                self.drag = Some(Drag::Vol(t));
                self.drag(cx, x, y);
            }
            Hit::AutoBtn(t) => {
                self.sel = t;
                let tr = if t == MASTER { &mut self.doc.master } else { &mut self.doc.tracks[t] };
                tr.show_auto = !tr.show_auto;
                self.done(cx);
            }
            Hit::AutoParam => self.auto_pan = !self.auto_pan,
            Hit::Region(t, r) => {
                let tr = &self.doc.tracks[t];
                if self.tr_auto(t) {
                    return self.auto_down(cx, t, x, y, clicks);
                }
                (self.sel, self.region) = (t, Some(r));
                self.notes_sel.clear();
                self.cat = tr.patch().cat as usize;
                if clicks >= 2 {
                    self.panel = Panel::Editor;
                }
                let grab = self.t_of(x).saturating_sub(tr.regions[r].at);
                self.begin();
                self.drag = Some(Drag::Move(t, r, grab));
            }
            Hit::Edge(t, r) => {
                if self.tr_auto(t) {
                    return self.auto_down(cx, t, x, y, clicks);
                }
                (self.sel, self.region) = (t, Some(r));
                self.begin();
                self.drag = Some(Drag::Resize(t, r));
            }
            Hit::Lane(t) => {
                if self.tr_auto(t) {
                    return self.auto_down(cx, t, x, y, clicks);
                }
                self.sel = t;
                self.region = None;
                self.cat = self.doc.tracks[t].patch().cat as usize;
                let kind = self.doc.tracks[t].kind;
                if clicks >= 2 && kind != Kind::Audio {
                    // doppio clic: nuova regione (MIDI o batterista) di 4 battute
                    let at = self.t_of(x) / bar * bar;
                    let body = if kind == Kind::Drummer { Body::Drums(Default::default()) } else { Body::Midi(Vec::new()) };
                    let nm = if kind == Kind::Drummer { drummers()[0].name } else { "Regione MIDI" };
                    self.edit(cx, |s| s.tracks[t].regions.push(Region::new(at, 4 * bar, nm, body)));
                    self.region = Some(self.doc.tracks[t].regions.len() - 1);
                    self.panel = Panel::Editor;
                } else {
                    self.head = self.snap(self.t_of(x));
                }
            }
            Hit::Pad => {
                let t = self.sel;
                if self.tr_auto(t) {
                    self.auto_down(cx, t, x, y, clicks);
                }
            }
            Hit::Ruler => {
                if m.shift || (self.doc.cycle_on && y < self.lanes.y - 10) {
                    let b = self.t_of(x) / bar;
                    self.begin();
                    self.doc.cycle = (b, b + 1);
                    self.doc.cycle_on = true;
                    self.drag = Some(Drag::Cycle(b));
                } else {
                    self.drag = Some(Drag::Scrub);
                    self.drag(cx, x, y);
                }
            }
            Hit::CycleBand => {
                let b = self.t_of(x) / bar;
                self.begin();
                self.drag = Some(Drag::Marker(usize::MAX, x, b));
            }
            Hit::Marker(i) => {
                if clicks >= 2 {
                    // doppio clic: nome della sezione successivo
                    self.edit(cx, |s| {
                        let k = SECTIONS.iter().position(|n| *n == s.markers[i].name).map_or(0, |k| (k + 1) % SECTIONS.len());
                        s.markers[i].name = SECTIONS[k].into();
                    });
                } else {
                    self.begin();
                    self.drag = Some(Drag::Marker(i, x, self.doc.markers[i].at));
                }
            }
            Hit::MarkerAdd => self.edit(cx, |s| {
                let end = s.markers.iter().map(|m| m.at + m.len).max().unwrap_or(0);
                let k = s.markers.len().min(SECTIONS.len() - 1);
                s.markers.push(suite::diapason::Marker { at: end, len: 8, name: SECTIONS[k].into() });
            }),
            Hit::AddTrack => self.new_track = true,
            Hit::NewTrack(i) => {
                self.nt = i;
                if clicks >= 2 {
                    self.add_track_of(cx, i);
                }
            }
            Hit::NewTrackGo => self.add_track_of(cx, self.nt),
            Hit::Tab(pn) => self.panel = pn,
            Hit::SmartTab(i) => self.smart_tab = i,
            Hit::Knob(i) => {
                let v = self.track().map_or(0, |t| self.knob_list(t)[i as usize].1);
                self.begin();
                self.drag = Some(Drag::Knob(i, y, v));
            }
            Hit::EqOn => {
                let t = self.sel;
                self.edit(cx, |s| {
                    let tr = if t == MASTER { &mut s.master } else { &mut s.tracks[t] };
                    tr.fx.eq_on = !tr.fx.eq_on;
                });
            }
            Hit::EqBand(i) => {
                let v = self.track().map_or(0, |t| t.fx.eq[i as usize]);
                self.begin();
                if let Some(t) = self.track_mut() {
                    t.fx.eq_on = true;
                }
                self.drag = Some(Drag::Eq(i, y, v));
            }
            Hit::FxPower(i) => {
                let t = self.sel;
                let patch_amp = self.track().and_then(|t| t.patch().amp).unwrap_or(1);
                self.edit(cx, |s| {
                    let f = &mut if t == MASTER { &mut s.master } else { &mut s.tracks[t] }.fx;
                    match i {
                        0 => f.comp = if f.comp > 0 { 0 } else { 40 },
                        1 => f.reverb = if f.reverb > 0 { 0 } else { 30 },
                        2 => f.echo = if f.echo > 0 { 0 } else { 25 },
                        _ => f.amp = if f.amp.is_some() { None } else { Some(Amp::new(patch_amp)) },
                    }
                });
            }
            Hit::FxKnob(i) => {
                let v = self.fx_knob(i);
                self.begin();
                self.drag = Some(Drag::Knob(100 + i, y, v));
            }
            Hit::AmpModel(i) => {
                let t = self.sel;
                self.edit(cx, |s| {
                    let f = &mut if t == MASTER { &mut s.master } else { &mut s.tracks[t] }.fx;
                    f.amp = Some(f.amp.map_or(Amp::new(i), |a| Amp { model: i, ..a }));
                });
            }
            Hit::Drummer(i) => self.groove(cx, |g, r| {
                g.who = i;
                r.name = drummers()[i as usize].name.into();
            }),
            Hit::Xy => {
                self.begin();
                self.drag = Some(Drag::Xy);
                self.drag(cx, x, y);
            }
            Hit::Piece(b) => self.groove(cx, |g, _| g.parts ^= b),
            Hit::Grid(i) => self.grid = i,
            Hit::Quantize => {
                let (t, Some(r)) = (self.sel, self.region) else { return };
                let g = GRIDS[self.grid as usize].0;
                let sel = self.notes_sel.clone();
                self.edit(cx, |s| {
                    if sel.is_empty() {
                        s.quantize(t, r, g, 100);
                    } else if let Body::Midi(n) = &mut s.tracks[t].regions[r].body {
                        for &i in &sel {
                            n[i].at = (n[i].at + g / 2) / g * g;
                        }
                    }
                });
            }
            Hit::Transpose(d) => {
                let (t, Some(r)) = (self.sel, self.region) else { return };
                let sel = self.notes_sel.clone();
                self.edit(cx, |s| {
                    if sel.is_empty() {
                        s.transpose(t, r, d as i32);
                    } else if let Body::Midi(n) = &mut s.tracks[t].regions[r].body {
                        for &i in &sel {
                            n[i].key = (n[i].key as i32 + d as i32).clamp(0, 127) as u8;
                        }
                    }
                });
            }
            Hit::Roll => self.roll_down(cx, x, y, clicks, m),
            Hit::VelLane => {
                let i = self.note_near(x);
                if let Some(i) = i {
                    self.begin();
                    self.notes_sel = vec![i];
                    self.drag = Some(Drag::Vel(i));
                    self.drag(cx, x, y);
                }
            }
            Hit::Wave => {
                let w = self.wave;
                let Some(reg) = self.reg() else { return };
                let span = reg.len;
                self.begin();
                // metà sinistra: dissolvenza in entrata; destra: in uscita
                let t = ((x - w.x).max(0) as i64 * span as i64 / w.w.max(1) as i64) as u32;
                let (tt, rr) = (self.sel, self.region.unwrap_or(0));
                let r = &mut self.doc.tracks[tt].regions[rr];
                if x < w.cx() {
                    r.fade_in = t;
                } else {
                    r.fade_out = span - t.min(span);
                }
                self.drag = Some(Drag::Gain(i32::MIN, 0));
            }
            Hit::Gain => {
                let g = self.reg().map_or(0, |r| r.gain);
                self.begin();
                self.drag = Some(Drag::Gain(y, g));
            }
            Hit::Loop(id) => {
                if clicks >= 2 {
                    let at = self.pos();
                    self.add_loop(cx, id, None, at);
                } else {
                    self.preview(cx, id);
                    self.drag = Some(Drag::LoopDrop(id));
                }
            }
            Hit::LoopAdd(id) => {
                let at = self.pos();
                let t = Some(self.sel).filter(|&t| t != MASTER);
                self.add_loop(cx, id, t, at);
            }
            Hit::Genre(g) => self.genre = if self.genre == Some(g) { None } else { Some(g) },
            Hit::Inst(i) => self.inst = if self.inst == Some(i) { None } else { Some(i) },
            Hit::PianoKey(k) => {
                self.play_note(cx, k, true);
                self.drag = Some(Drag::Key(k));
            }
            Hit::Octave(d) => self.octave = (self.octave + d).clamp(0, 8),
            Hit::KeyVel => {
                self.drag = Some(Drag::KeyVel);
                self.drag(cx, x, y);
            }
            Hit::MixFader(t) => {
                let v = if t == MASTER { self.doc.master.vol } else { self.doc.tracks[t].vol };
                self.sel = t;
                self.begin();
                self.drag = Some(Drag::Fader(t, y, v));
            }
            Hit::MixPan(t) => {
                self.begin();
                self.drag = Some(Drag::Pan(t, y, self.doc.tracks[t].pan));
            }
            Hit::MixSend(t, i) => {
                let f = &self.doc.tracks[t].fx;
                let v = if i == 0 { f.reverb } else { f.echo };
                self.begin();
                self.drag = Some(Drag::Send(t, i, y, v));
            }
            Hit::MixFx(t, i) => {
                self.sel = t;
                self.panel = Panel::Smart;
                self.smart_tab = if i == 0 { 1 } else { 2 };
                if i == 0 {
                    self.edit(cx, |s| {
                        let tr = if t == MASTER { &mut s.master } else { &mut s.tracks[t] };
                        tr.fx.eq_on = !tr.fx.eq_on;
                    });
                }
            }
            Hit::Format(i) => self.export = Some(i),
            Hit::S(h) => self.s_down(cx, h, x, y),
            Hit::ExportGo => {
                let f = self.export.unwrap_or(0);
                self.export(cx, f);
            }
            Hit::Cancel => {
                self.export = None;
                self.new_track = false;
                self.st.sheet = 0;
            }
            _ => {}
        }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let Some(d) = self.drag else { return };
        let bar = self.doc.bar();
        let lanes = self.lanes;
        let val = |y0: i32, v0: i32, lo: i32, hi: i32| (v0 + (y0 - y) * (hi - lo) / 150).clamp(lo, hi);
        match d {
            Drag::S(d) => self.s_drag(cx, d, x, y),
            Drag::Move(t, r, grab) => {
                let at = self.snap(self.t_of(x).saturating_sub(grab));
                // si può spostare anche su un'altra traccia dello stesso tipo
                let row = ((y - lanes.y + self.sy) / self.row_h()).max(0) as usize;
                let to = if row < self.doc.tracks.len() && row != t && self.doc.tracks[row].kind == self.doc.tracks[t].kind { row } else { t };
                let reg = &mut self.doc.tracks[t].regions[r];
                reg.at = at.min(MAX_BARS * bar - reg.len.min(MAX_BARS * bar));
                if to != t {
                    let reg = self.doc.tracks[t].regions.remove(r);
                    self.doc.tracks[to].regions.push(reg);
                    let nr = self.doc.tracks[to].regions.len() - 1;
                    (self.sel, self.region) = (to, Some(nr));
                    self.drag = Some(Drag::Move(to, nr, grab));
                }
                self.stale = true;
            }
            Drag::Resize(t, r) => {
                let beat = self.doc.beat();
                let end = (self.t_of(x) + beat / 2) / beat * beat;
                let reg = &mut self.doc.tracks[t].regions[r];
                reg.len = end.saturating_sub(reg.at).clamp(beat, MAX_BARS * bar - reg.at);
                reg.fade_out = reg.fade_out.min(reg.len);
                self.stale = true;
            }
            Drag::Vol(t) => {
                let Some((r, _)) = self.hits.iter().find(|h| h.1 == Hit::Vol(t)) else { return };
                let v = ((x - r.x - 4) * 100 / (r.w - 8).max(1)).clamp(0, 100) as u8;
                if t == MASTER { self.doc.master.vol = v } else { self.doc.tracks[t].vol = v }
                self.stale = true;
            }
            Drag::Fader(t, y0, v0) => {
                let v = (v0 as i32 + (y0 - y) * 100 / 220).clamp(0, 100) as u8;
                if t == MASTER { self.doc.master.vol = v } else { self.doc.tracks[t].vol = v }
                self.stale = true;
            }
            Drag::Pan(t, y0, v0) => {
                self.doc.tracks[t].pan = val(y0, v0 as i32, -50, 50) as i8;
                self.stale = true;
            }
            Drag::Send(t, i, y0, v0) => {
                let v = val(y0, v0 as i32, 0, 100) as u8;
                let f = &mut self.doc.tracks[t].fx;
                if i == 0 { f.reverb = v } else { f.echo = v }
                self.stale = true;
            }
            Drag::Knob(i, y0, v0) => {
                let v = val(y0, v0 as i32, 0, 100) as u8;
                if i >= 100 { self.set_fx_knob(i - 100, v) } else { self.set_knob(i, v) }
                self.stale = true;
            }
            Drag::Eq(i, y0, v0) => {
                let g = self.eqr;
                let d = ((y0 - y) * 48 / g.h.max(1)) as i32;
                if let Some(t) = self.track_mut() {
                    t.fx.eq[i as usize] = (v0 as i32 + d).clamp(-24, 24) as i8;
                }
                self.stale = true;
            }
            Drag::Xy => {
                let r = self.xy;
                let gx = ((x - r.x - 10) * 100 / (r.w - 20).max(1)).clamp(0, 100) as u8;
                let gy = ((r.b() - 10 - y) * 100 / (r.h - 20).max(1)).clamp(0, 100) as u8;
                if let Some(Body::Drums(g)) = self.region.and_then(|r| self.doc.tracks.get_mut(self.sel)?.regions.get_mut(r)).map(|r| &mut r.body) {
                    (g.x, g.y) = (gx, gy);
                }
                self.stale = true;
            }
            Drag::Note(i, gx, gy, resize) => self.roll_drag(i, gx, gy, resize, x, y),
            Drag::Vel(i) => {
                let Some((vr, _)) = self.hits.iter().find(|h| h.1 == Hit::VelLane).copied() else { return };
                let v = ((vr.b() - y) * 127 / vr.h.max(1)).clamp(1, 127) as u8;
                if let Some(Body::Midi(n)) = self.region.and_then(|r| self.doc.tracks.get_mut(self.sel)?.regions.get_mut(r)).map(|r| &mut r.body) {
                    if let Some(n) = n.get_mut(i) {
                        n.vel = v;
                    }
                }
                self.stale = true;
            }
            Drag::Marker(i, x0, at0) => {
                let d = ((x - x0) as i64 * bar as i64 / self.px_bar.max(1) as i64 / bar as i64) as i32;
                let to = (at0 as i32 + d).max(0) as u32;
                if i == usize::MAX {
                    let len = self.doc.cycle.1 - self.doc.cycle.0;
                    let from = self.undo.last().map_or(self.doc.cycle.0, |s| s.cycle.0);
                    let to = (from as i32 + d).clamp(0, (MAX_BARS - len) as i32) as u32;
                    self.doc.cycle = (to, to + len);
                } else if self.doc.markers.get(i).is_some_and(|m| m.at != to) {
                    let name = self.doc.markers[i].name.clone();
                    self.doc.move_marker(i, to);
                    // l'indice può cambiare dopo l'ordinamento
                    let ni = self.doc.markers.iter().position(|m| m.at == to.min(MAX_BARS - 1) && m.name == name).unwrap_or(i);
                    self.drag = Some(Drag::Marker(ni, x0, at0));
                }
                self.stale = true;
            }
            Drag::Cycle(b0) => {
                let b = self.t_of(x) / bar;
                self.doc.cycle = (b0.min(b), b0.max(b) + 1);
                self.stale = true;
            }
            Drag::Scrub => {
                self.head = self.snap(self.t_of(x));
                if self.playing() {
                    if let Some(s) = self.snd.as_mut() {
                        s.eng.seek(self.head);
                    }
                    cx.media.out.claim(AppKind::Diapason);
                }
            }
            Drag::Auto(t, i) => {
                let lane = self.lane_rect(t);
                let v = ((lane.b() - 6 - y) * 100 / (lane.h - 12).max(1)).clamp(0, 100);
                let at = self.t_of(x);
                let pan = self.auto_pan && t != MASTER;
                let tr = if t == MASTER { &mut self.doc.master } else { &mut self.doc.tracks[t] };
                let lo = if i > 0 { if pan { tr.auto_pan[i - 1].0 } else { tr.auto_vol[i - 1].0 } } else { 0 };
                let n = if pan { tr.auto_pan.len() } else { tr.auto_vol.len() };
                let hi = if i + 1 < n { if pan { tr.auto_pan[i + 1].0 } else { tr.auto_vol[i + 1].0 } } else { u32::MAX };
                let at = at.clamp(lo, hi);
                if pan {
                    tr.auto_pan[i] = (at, (v - 50) as i8);
                } else {
                    tr.auto_vol[i] = (at, v as u8);
                }
                self.stale = true;
            }
            Drag::Gain(y0, g0) => {
                if y0 == i32::MIN {
                    let w = self.wave;
                    let Some((tt, rr)) = self.region.map(|r| (self.sel, r)) else { return };
                    let r = &mut self.doc.tracks[tt].regions[rr];
                    let t = ((x - w.x).clamp(0, w.w) as i64 * r.len as i64 / w.w.max(1) as i64) as u32;
                    if x < w.cx() { r.fade_in = t.min(r.len / 2) } else { r.fade_out = (r.len - t).min(r.len / 2) }
                } else if let Some(r) = self.region.and_then(|r| self.doc.tracks.get_mut(self.sel)?.regions.get_mut(r)) {
                    r.gain = (g0 as i32 + (y0 - y) / 4).clamp(-24, 12) as i8;
                }
                self.stale = true;
            }
            Drag::KeyVel => {
                if let Some((r, _)) = self.hits.iter().find(|h| h.1 == Hit::KeyVel) {
                    self.vel = ((x - r.x - 4) * 127 / (r.w - 8).max(1)).clamp(1, 127) as u8;
                }
            }
            Drag::Key(k) => {
                if let Some(Hit::PianoKey(n)) = self.hit(x, y) {
                    if n != k {
                        self.play_note(cx, k, false);
                        self.play_note(cx, n, true);
                        self.drag = Some(Drag::Key(n));
                    }
                }
            }
            Drag::LoopDrop(_) => {}
        }
    }

    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let Some(d) = self.drag.take() else { return };
        match d {
            Drag::Key(k) => {
                self.play_note(cx, k, false);
                self.held.retain(|h| h.0 != k);
                let pos = self.snd.as_ref().map(|s| self.pos_of(s));
                if let Some(n) = self.rec.iter_mut().rev().find(|n| n.key == k) {
                    let pos = pos.unwrap_or(n.at);
                    n.len = pos.saturating_sub(n.at).max(3);
                }
            }
            Drag::Scrub | Drag::KeyVel => {}
            Drag::LoopDrop(id) => {
                // rilasciato sulla linea del tempo: il loop va lì
                if self.lanes.contains(x, y) && !self.mixer {
                    self.stop(cx);
                    let row = ((y - self.lanes.y + self.sy) / self.row_h()).max(0) as usize;
                    let at = self.t_of(x);
                    self.add_loop(cx, id, Some(row), at);
                }
            }
            _ => {
                // fine del trascinamento: se non è cambiato niente, niente passo di annulla
                if self.undo.last() == Some(&self.doc) {
                    self.undo.pop();
                } else {
                    self.done(cx);
                }
            }
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.roll.contains(x, y) && self.panel == Panel::Editor {
            self.roll_lo = (self.roll_lo as i32 + d.signum() * 2).clamp(0, (128 - self.roll_rows).max(0)) as u8;
        } else if self.loops && x > self.lanes.r().min(self.hits.iter().find(|h| h.1 == Hit::LoopSearch).map_or(i32::MAX, |h| h.0.x - 20)) {
            self.loop_scroll -= d * 40;
        } else if self.lanes.contains(x, y) {
            let total = (self.doc.tracks.len() + self.show_master as usize) as i32 * self.row_h();
            if total > self.lanes.h {
                self.sy = (self.sy - d * 30).max(0);
            } else {
                let bar = self.doc.bar();
                self.sx = (self.sx as i64 - d as i64 * bar as i64).clamp(0, (MAX_BARS * bar) as i64) as u32 / bar * bar;
            }
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        match self.hit(x, y) {
            Some(Hit::Edge(..)) => Cursor::ResizeH,
            Some(Hit::LoopSearch) => Cursor::Text,
            Some(Hit::Region(..) | Hit::Marker(_) | Hit::Loop(_)) => Cursor::Hand,
            _ => Cursor::Arrow,
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.loop_focus {
            match k {
                Key::Esc | Key::Enter => self.loop_focus = false,
                _ => {
                    self.loop_q.key(k, m);
                    self.loop_scroll = 0;
                }
            }
            return true;
        }
        if self.chooser {
            match k {
                Key::Left => self.tpl = self.tpl.saturating_sub(1),
                Key::Right => self.tpl = (self.tpl + 1).min(TEMPLATES.len() - 1),
                Key::Enter => self.create(cx, self.tpl),
                Key::Esc if self.file.is_some() => self.chooser = false,
                _ => return false,
            }
            return true;
        }
        if self.export.is_some() || self.new_track {
            match k {
                Key::Esc => (self.export, self.new_track) = (None, false),
                Key::Enter if self.export.is_some() => {
                    let f = self.export.unwrap_or(0);
                    self.export(cx, f);
                }
                Key::Enter => self.add_track(cx, [Kind::Inst, Kind::Audio, Kind::Drummer][self.nt as usize % 3]),
                _ => {}
            }
            return true;
        }
        // tastiera musicale (con il pannello Tastiera aperto)
        if self.panel == Panel::Keys && !m.cmd() {
            if let Key::Char(c) = k {
                let c = c.to_ascii_lowercase();
                if let Some(&(_, s)) = TYPING.iter().find(|t| t.0 == c) {
                    let key = ((self.octave as i32 + 1) * 12 + s as i32).clamp(0, 127) as u8;
                    self.play_note(cx, key, true);
                    return true;
                }
                match c {
                    'z' => self.octave = (self.octave - 1).max(0),
                    'x' => self.octave = (self.octave + 1).min(8),
                    'c' => self.vel = self.vel.saturating_sub(16).max(1),
                    'v' => self.vel = (self.vel + 16).min(127),
                    _ => {}
                }
                if matches!(c, 'z' | 'x' | 'c' | 'v') {
                    return true;
                }
            }
        }
        match k {
            Key::Char(' ') => self.toggle(cx),
            Key::Char('z' | 'Z') if m.cmd() => self.undo(cx, !m.shift),
            Key::Char('n' | 'N') if m.cmd() => self.chooser = true,
            Key::Char('e' | 'E') if m.cmd() => self.export = Some(0),
            Key::Char('d' | 'D') if m.cmd() => self.duplicate(cx),
            Key::Char('k' | 'K') if m.cmd() => self.panel = if self.panel == Panel::Keys { Panel::None } else { Panel::Keys },
            Key::Char('r' | 'R') if !m.cmd() => self.record(cx),
            Key::Char('c' | 'C') if !m.cmd() => self.edit(cx, |s| s.cycle_on = !s.cycle_on),
            Key::Char('k' | 'K') => self.edit(cx, |s| s.click = !s.click),
            Key::Char('y' | 'Y') => self.lib = !self.lib,
            Key::Char('b' | 'B') => self.panel = if self.panel == Panel::Smart { Panel::None } else { Panel::Smart },
            Key::Char('e' | 'E') => self.panel = if self.panel == Panel::Editor { Panel::None } else { Panel::Editor },
            Key::Char('o' | 'O') => self.loops = !self.loops,
            Key::Char('x' | 'X') => self.mixer = !self.mixer,
            Key::Char('a' | 'A') => {
                if let Some(t) = self.track_mut() {
                    t.show_auto = !t.show_auto;
                }
                self.done(cx);
            }
            Key::Char('+') => self.tempo(cx, 1),
            Key::Char('-') => self.tempo(cx, -1),
            Key::Enter | Key::Home => {
                self.head = 0;
                self.sx = 0;
            }
            Key::Backspace | Key::Delete => self.delete(cx),
            Key::Left if m.cmd() => self.px_bar = (self.px_bar * 4 / 5).max(8),
            Key::Right if m.cmd() => self.px_bar = (self.px_bar * 5 / 4 + 1).min(400),
            Key::Up | Key::Down if self.panel == Panel::Editor && !self.notes_sel.is_empty() => {
                let d = if k == Key::Up { 1 } else { -1 } * if m.shift { 12 } else { 1 };
                let (t, Some(r)) = (self.sel, self.region) else { return true };
                let sel = self.notes_sel.clone();
                self.edit(cx, |s| {
                    if let Body::Midi(n) = &mut s.tracks[t].regions[r].body {
                        for &i in &sel {
                            n[i].key = (n[i].key as i32 + d).clamp(0, 127) as u8;
                        }
                    }
                });
            }
            Key::Up => self.sel = if self.sel == MASTER { self.doc.tracks.len().saturating_sub(1) } else { self.sel.saturating_sub(1) },
            Key::Down => self.sel = (self.sel + 1).min(self.doc.tracks.len().saturating_sub(1)),
            Key::Esc => {
                self.region = None;
                self.notes_sel.clear();
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        self.now = cx.now_ms;
        // note dal vivo della tastiera musicale: si rilasciano da sole
        let due: Vec<u8> = self.held.iter().filter(|h| h.1 <= cx.now_ms && !matches!(self.drag, Some(Drag::Key(k)) if k == h.0)).map(|h| h.0).collect();
        for k in due {
            self.held.retain(|h| h.0 != k);
            if let Some(s) = self.snd.as_mut() {
                s.eng.play(k, 0);
            }
        }
        self.live_tick();
        // Modifiche durante l'ascolto: il motore le prende mentre suona, a passi per chi trascina.
        if self.stale && cx.now_ms.wrapping_sub(self.rebuilt) > 50 {
            if let Some(mode) = self.snd.as_ref().map(|s| s.mode) {
                let (song, live) = self.heard(mode);
                self.prepare_bank(cx, &song);
                if let Some(s) = self.snd.as_mut() {
                    s.eng.update(&song, live, &mut self.st.bank);
                }
            }
            (self.stale, self.rebuilt) = (false, cx.now_ms);
        }
        let Some(s) = self.snd.as_mut() else { return false };
        let live = cx.media.out.live();
        let rate = s.eng.rate();
        let frames = if live {
            let Some(out) = cx.media.out.sink(AppKind::Diapason) else {
                // un'altra app ha preso l'uscita
                self.snd = None;
                return true;
            };
            let room = out.room();
            let buffered = rate as usize - room.min(rate as usize);
            (rate as usize / 8).saturating_sub(buffered)
        } else {
            let dt = cx.now_ms.wrapping_sub(s.ms).min(500);
            s.ms = cx.now_ms;
            (dt as u64 * rate as u64 / 1000) as usize
        };
        let mut buf = vec![0i16; frames.min(rate as usize) * 2];
        s.eng.render(&mut buf);
        if let Some(out) = cx.media.out.sink(AppKind::Diapason) {
            let v = cx.media.volume.clamp(0, 1000);
            for x in buf.iter_mut() {
                *x = (*x as i32 * v / 1000) as i16;
            }
            out.write(&buf);
            s.lag = (rate as usize).saturating_sub(out.room()) as u64;
        }
        self.meters = s.eng.meters();
        // fine del brano (senza ciclo): si ferma da solo
        if matches!(s.mode, Mode::Play) && !self.doc.cycle_on && s.eng.tick() > self.doc.end() + self.doc.bar() * 2 {
            self.stop(cx);
            self.head = 0;
        }
        // la testina resta visibile durante l'ascolto
        let pos = self.pos();
        if self.playing() && self.px_bar > 0 && self.lanes.w > 0 && self.x_of(pos) > self.lanes.r() - 40 {
            let bar = self.doc.bar();
            self.sx = pos / bar * bar;
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![
            ("Archivio", vec![
                MenuItem::new("Nuovo da modello…", "Cmd N", 700),
                MenuItem::new("Mostra nella cartella", "", 701),
                MenuItem::sep(),
                MenuItem::new("Esporta brano su disco…", "Cmd E", 702).sym(Sym::Share),
            ]),
            ("Modifica", vec![
                MenuItem::new("Annulla", "Cmd Z", 710).enabled(!self.undo.is_empty()),
                MenuItem::new("Ripeti", "Maiusc Cmd Z", 711).enabled(!self.redo.is_empty()),
                MenuItem::sep(),
                MenuItem::new("Duplica regione", "Cmd D", 713).enabled(self.region.is_some()),
                MenuItem::new("Elimina", "Canc", 712).enabled(self.region.is_some()),
            ]),
            ("Traccia", vec![
                MenuItem::new("Nuova traccia…", "", 720),
                MenuItem::new("Elimina traccia", "", 721).enabled(self.sel != MASTER && !self.doc.tracks.is_empty()),
                MenuItem::sep(),
                MenuItem::new("Mostra traccia master", "", 722).on(self.show_master),
                MenuItem::new("Mostra automazione", "A", 723),
            ]),
            ("Registra", vec![
                MenuItem::new(if self.playing() { "Ferma" } else { "Suona" }, "Spazio", 730),
                MenuItem::new("Registra", "R", 731),
                MenuItem::new("Vai all'inizio", "Invio", 732),
                MenuItem::sep(),
                MenuItem::new("Ciclo", "C", 733).on(self.doc.cycle_on),
                MenuItem::new("Metronomo", "K", 734).on(self.doc.click),
                MenuItem::new("Conteggio", "", 735).on(self.doc.count_in),
                MenuItem::sep(),
                MenuItem::new("Tempo più veloce", "+", 736),
                MenuItem::new("Tempo più lento", "-", 737),
            ]),
            ("Vista", vec![
                MenuItem::new("Libreria", "Y", 740).on(self.lib),
                MenuItem::new("Controlli rapidi", "B", 741).on(self.panel == Panel::Smart),
                MenuItem::new("Editor", "E", 742).on(self.panel == Panel::Editor),
                MenuItem::new("Tastiera musicale", "Cmd K", 743).on(self.panel == Panel::Keys),
                MenuItem::new("Browser dei loop", "O", 744).on(self.loops),
                MenuItem::new("Mixer", "X", 745).on(self.mixer),
                MenuItem::sep(),
                MenuItem::new("Ingrandisci", "Cmd →", 746),
                MenuItem::new("Riduci", "Cmd ←", 747),
            ]),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            700 => self.chooser = true,
            701 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            702 => self.export = Some(0),
            710 | 711 => self.undo(cx, id == 710),
            712 => self.delete(cx),
            713 => self.duplicate(cx),
            720 => self.new_track = true,
            721 => {
                let t = self.sel;
                self.edit(cx, |s| _ = s.tracks.remove(t));
            }
            722 => self.show_master = !self.show_master,
            723 => _ = self.key(cx, Key::Char('a'), Mods::NONE),
            730 => self.toggle(cx),
            731 => self.record(cx),
            732 => self.head = 0,
            733 => self.edit(cx, |s| s.cycle_on = !s.cycle_on),
            734 => self.edit(cx, |s| s.click = !s.click),
            735 => self.edit(cx, |s| s.count_in = !s.count_in),
            736 => self.tempo(cx, 1),
            737 => self.tempo(cx, -1),
            740 => self.lib = !self.lib,
            741 => self.panel = if self.panel == Panel::Smart { Panel::None } else { Panel::Smart },
            742 => self.panel = if self.panel == Panel::Editor { Panel::None } else { Panel::Editor },
            743 => self.panel = if self.panel == Panel::Keys { Panel::None } else { Panel::Keys },
            744 => self.loops = !self.loops,
            745 => self.mixer = !self.mixer,
            746 => self.px_bar = (self.px_bar * 5 / 4 + 1).min(400),
            747 => self.px_bar = (self.px_bar * 4 / 5).max(8),
            _ => {}
        }
    }

    fn context(&mut self, _: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        match self.hit(x, y)? {
            Hit::Region(t, r) => {
                (self.sel, self.region) = (t, Some(r));
                Some(vec![MenuItem::new("Duplica", "Cmd D", 713), MenuItem::new("Elimina", "Canc", 712), MenuItem::sep(), MenuItem::new("Apri nell'editor", "E", 742)])
            }
            Hit::Head(t) | Hit::Lane(t) => {
                self.sel = t;
                Some(vec![MenuItem::new("Nuova traccia…", "", 720), MenuItem::new("Elimina traccia", "", 721), MenuItem::new("Mostra automazione", "A", 723)])
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- gesti di dettaglio

impl Diapason {
    fn tr_auto(&self, t: usize) -> bool {
        let tr = if t == MASTER { Some(&self.doc.master) } else { self.doc.tracks.get(t) };
        tr.is_some_and(|t| t.show_auto)
    }

    fn lane_rect(&self, t: usize) -> Rect {
        let row = if t == MASTER { self.doc.tracks.len() } else { t } as i32;
        Rect::new(self.lanes.x, self.lanes.y + row * self.row_h() - self.sy, self.lanes.w, self.row_h())
    }

    /// Clic sull'automazione: prende il punto vicino, o ne aggiunge uno; doppio clic lo toglie.
    fn auto_down(&mut self, cx: &mut Ctx, t: usize, x: i32, y: i32, clicks: u8) {
        self.sel = t;
        let lane = self.lane_rect(t);
        let pan = self.auto_pan && t != MASTER;
        let tr = if t == MASTER { &self.doc.master } else { &self.doc.tracks[t] };
        let pts: Vec<(u32, i32)> = if pan { tr.auto_pan.iter().map(|p| (p.0, p.1 as i32 + 50)).collect() } else { tr.auto_vol.iter().map(|p| (p.0, p.1 as i32)).collect() };
        let yv = |v: i32| lane.b() - 6 - (v * (lane.h - 12) / 100);
        let near = pts.iter().position(|&(at, v)| (self.x_of(at) - x).abs() < 8 && (yv(v) - y).abs() < 8);
        self.begin();
        let tr = if t == MASTER { &mut self.doc.master } else { &mut self.doc.tracks[t] };
        match near {
            Some(i) if clicks >= 2 => {
                if pan { tr.auto_pan.remove(i); } else { tr.auto_vol.remove(i); }
                self.done(cx);
            }
            Some(i) => self.drag = Some(Drag::Auto(t, i)),
            None => {
                let at = self.t_of(x);
                let v = ((lane.b() - 6 - y) * 100 / (lane.h - 12).max(1)).clamp(0, 100);
                let tr = if t == MASTER { &mut self.doc.master } else { &mut self.doc.tracks[t] };
                let i = if pan {
                    let i = tr.auto_pan.partition_point(|p| p.0 <= at);
                    tr.auto_pan.insert(i, (at, (v - 50) as i8));
                    i
                } else {
                    let i = tr.auto_vol.partition_point(|p| p.0 <= at);
                    tr.auto_vol.insert(i, (at, v as u8));
                    i
                };
                self.drag = Some(Drag::Auto(t, i));
            }
        }
    }

    fn groove(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut suite::diapason::Groove, &mut Region)) {
        let (t, Some(r)) = (self.sel, self.region) else { return };
        self.edit(cx, |s| {
            let reg = &mut s.tracks[t].regions[r];
            if let Body::Drums(mut g) = reg.body {
                f(&mut g, reg);
                reg.body = Body::Drums(g);
            }
        });
    }

    fn fx_knob(&self, i: u8) -> u8 {
        let Some(t) = self.track() else { return 0 };
        let a = t.fx.amp.unwrap_or(Amp::new(0));
        match i {
            0 => t.fx.comp,
            1 => t.fx.reverb,
            2 => t.fx.echo,
            4 => a.gain,
            5 => a.bass,
            6 => a.mid,
            7 => a.treble,
            8 => a.presence,
            9 => a.master,
            10 | 11 => match self.reg().map(|r| &r.body) {
                Some(Body::Drums(g)) => if i == 10 { g.fill } else { g.swing },
                _ => 0,
            },
            _ => 0,
        }
    }

    fn set_fx_knob(&mut self, i: u8, v: u8) {
        if i >= 10 {
            if let Some(Body::Drums(g)) = self.region.and_then(|r| self.doc.tracks.get_mut(self.sel)?.regions.get_mut(r)).map(|r| &mut r.body) {
                if i == 10 { g.fill = v } else { g.swing = v }
            }
            return;
        }
        let Some(t) = self.track_mut() else { return };
        let f = &mut t.fx;
        match i {
            0 => f.comp = v,
            1 => f.reverb = v,
            2 => f.echo = v,
            _ => {
                let a = f.amp.get_or_insert(Amp::new(0));
                *[&mut a.gain, &mut a.bass, &mut a.mid, &mut a.treble, &mut a.presence, &mut a.master][(i - 4).min(5) as usize] = v;
            }
        }
    }

    /// Nota del rullo sotto il punto (indice) e la sua posizione in tick e altezza.
    fn roll_pos(&self, x: i32, y: i32) -> (u32, u8) {
        let g = self.roll;
        let len = self.reg().map_or(96, |r| r.len);
        let t = ((x - g.x).clamp(0, g.w - 1) as i64 * len as i64 / g.w.max(1) as i64) as u32;
        let rh = g.h / self.roll_rows.max(1);
        let key = self.roll_lo as i32 + self.roll_rows - 1 - (y - g.y) / rh.max(1);
        (t, key.clamp(0, 127) as u8)
    }

    fn note_near(&self, x: i32) -> Option<usize> {
        let (t, _) = self.roll_pos(x, self.roll.y);
        self.reg()?.notes().iter().enumerate().min_by_key(|(_, n)| (n.at as i64 - t as i64).abs()).map(|x| x.0)
    }

    fn roll_down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        let (t, key) = self.roll_pos(x, y);
        let Some(notes) = self.reg().map(|r| r.notes().to_vec()) else { return };
        let hit = notes.iter().position(|n| n.key == key && (n.at..n.end().max(n.at + 1)).contains(&t));
        let grid = GRIDS[self.grid as usize].0;
        let (tr, r) = (self.sel, self.region.unwrap_or(0));
        match hit {
            Some(i) if clicks >= 2 => {
                self.edit(cx, |s| {
                    if let Body::Midi(n) = &mut s.tracks[tr].regions[r].body {
                        n.remove(i);
                    }
                });
                self.notes_sel.clear();
            }
            Some(i) => {
                if m.shift {
                    if !self.notes_sel.contains(&i) {
                        self.notes_sel.push(i);
                    }
                } else if !self.notes_sel.contains(&i) {
                    self.notes_sel = vec![i];
                }
                let n = notes[i];
                let resize = t + grid.max(3) / 2 >= n.end() && n.len > 3;
                self.begin();
                self.drag = Some(Drag::Note(i, t as i32 - n.at as i32, key as i32, resize));
                self.play_note(cx, key, true);
            }
            None => {
                // nuova nota della lunghezza della griglia
                let at = t / grid * grid;
                let len = grid.max(3);
                let vel = self.vel;
                self.begin();
                if let Body::Midi(n) = &mut self.doc.tracks[tr].regions[r].body {
                    n.push(Note::new(at as i64, len as i64, key as i64, vel as i64));
                    self.notes_sel = vec![n.len() - 1];
                    self.drag = Some(Drag::Note(n.len() - 1, 0, key as i32, false));
                }
                self.play_note(cx, key, true);
            }
        }
    }

    fn roll_drag(&mut self, i: usize, grab: i32, _k0: i32, resize: bool, x: i32, y: i32) {
        let (t, key) = self.roll_pos(x, y);
        let grid = GRIDS[self.grid as usize].0.max(1);
        let Some(reg) = self.region.and_then(|r| self.doc.tracks.get_mut(self.sel)?.regions.get_mut(r)) else { return };
        let len = reg.len;
        let Body::Midi(n) = &mut reg.body else { return };
        let Some(note) = n.get_mut(i) else { return };
        if resize {
            let end = (t + grid / 2) / grid * grid;
            note.len = end.saturating_sub(note.at).max(grid.min(3)).max(1);
        } else {
            let at = (t as i32 - grab).max(0) as u32;
            note.at = ((at + grid / 2) / grid * grid).min(len.saturating_sub(1));
            note.key = key;
        }
        self.stale = true;
    }
}
