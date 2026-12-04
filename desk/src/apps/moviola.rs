//! Moviola: montaggio video alla maniera di iMovie. Il modello è `suite::moviola` (lo stesso
//! del server MCP); qui solo il disegno e i gesti.
//!
//! - **Progetti**: barra laterale (tutti, film, trailer, modelli), griglia di copertine,
//!   «Nuovo» → film o trailer da un modello.
//! - **Montaggio**: in alto a sinistra il browser (Media, Audio, Titoli, Sfondi, Transizioni),
//!   a destra il visore con la barra delle regolazioni (colore, ritaglio e Ken Burns,
//!   stabilizzazione, volume, velocità, filtro, informazioni), sotto la linea del tempo
//!   magnetica (titoli, video collegati, trama con pellicola e onda audio, suoni, musica).
//! - **Trailer**: al posto della linea del tempo, Schema, Storyboard ed Elenco inquadrature.
//! - **Esporta**: HKV in MKV o MP4 con audio FLAC o PCM, nella cartella Filmati.
//!
//! - **Pro** (un interruttore nella barra): le pagine Media, Montaggio, Colore, Audio ed
//!   Esporta alla maniera di Resolve, Final Cut, Premiere e Avid; vedi `pro`.
//!
//! Scorciatoie: Spazio riproduci, ←/→ un fotogramma, Cmd B dividi, Alt Cmd B stacca audio,
//! Canc elimina, Cmd Z/Maiusc Cmd Z annulla/ripeti, Cmd T titolo, Cmd E esporta,
//! E aggiungi in fondo, Q collega, W inserisci alla testina, Cmd +/− zoom.
use crate::app::*;
use crate::art;
use crate::fs::{genre, Fs, Genre, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::collections::BTreeMap;
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use prisma::{Image, Pcm};
use suite::audio::{Feeder, Sink};
use suite::moviola::{self as mv, export, gen, render, trailer, Clip, Project, FULL};

mod pro;
pub use pro::{Job, Page, PTool};

const YELLOW: u32 = 0xFFD60A;
const PURPLE: u32 = 0xA25BF5;
const BLUE: u32 = 0x0A84FF;
const GREEN: u32 = 0x30D158;
const TEAL: u32 = 0x40C8E0;
const ORANGE: u32 = 0xFF9F0A;
const STEP: u32 = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Projects,
    Editor,
}

/// Schede del browser.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Media,
    Audio,
    Titles,
    Backgrounds,
    Transitions,
}
const TABS: [(Tab, &str, Sym); 5] = [
    (Tab::Media, "Media", Sym::Film),
    (Tab::Audio, "Audio", Sym::Music),
    (Tab::Titles, "Titoli", Sym::TextT),
    (Tab::Backgrounds, "Sfondi", Sym::Photo),
    (Tab::Transitions, "Transizioni", Sym::Bowtie),
];

/// Raccolte del browser (colonna di sinistra).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lib {
    Movies,
    Photos,
    Generated,
    Music,
    Songs,
    Sfx,
    Tracks,
}

/// Filtro della griglia dei progetti.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    All,
    Movies,
    Trailers,
}

/// Elemento selezionato nella linea del tempo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sel {
    None,
    Clip(usize),
    /// Transizione verso la clip `i`.
    Cut(usize),
    Over(usize),
    Title(usize),
    Sound(usize),
    Music,
}

/// Regolazione aperta sopra il visore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    None,
    Enhance,
    Color,
    Crop,
    Steady,
    Volume,
    Speed,
    Filter,
    Info,
}
const TOOLS: [(Tool, Sym, &str); 8] = [
    (Tool::Enhance, Sym::Wand, "Miglioramento"),
    (Tool::Color, Sym::Sliders, "Colore"),
    (Tool::Crop, Sym::Crop, "Ritaglio"),
    (Tool::Steady, Sym::Steady, "Stabilizza"),
    (Tool::Volume, Sym::Volume, "Volume"),
    (Tool::Speed, Sym::Gauge, "Velocità"),
    (Tool::Filter, Sym::Circles, "Filtro"),
    (Tool::Info, Sym::Info, "Informazioni"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrailerTab {
    Outline,
    Storyboard,
    Shots,
}

/// Foglio modale.
pub enum Sheet {
    None,
    /// Film o trailer?
    New,
    /// Scelta del modello (indice selezionato).
    Templates(u8),
    /// Opzioni d'esportazione: risoluzione, MP4, FLAC, qualità (0..=2).
    Export(usize, bool, bool, u8),
    Exporting(alloc::boxed::Box<export::Exporter>),
    Done(Result<Id, String>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IK {
    Video,
    Photo,
    Gen,
    Audio,
    Sfx,
    Track,
    Title(u8),
    Trans(u8),
}

/// Elemento del browser.
#[derive(Clone, Debug)]
struct Item {
    src: String,
    label: String,
    ms: u32,
    k: IK,
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Back,
    Tab(Tab),
    Lib(Lib),
    Search,
    Export,
    NewProject,
    Project(Id),
    Show(Show),
    Template(u8),
    Item(usize),
    ItemAdd(usize),
    Tool(Tool),
    /// Cursore di una proprietà della selezione: chiave, minimo, massimo.
    Slider(&'static str, i32, i32),
    /// Imposta una proprietà a un valore.
    Set(&'static str, String),
    Field(u8),
    Play,
    Home,
    Ruler,
    Lane,
    Clip(usize),
    Trim(usize, bool),
    Cut(usize),
    Over(usize),
    Title(usize),
    Sound(usize),
    Music,
    Zoom,
    Split,
    Detach,
    AddTitle,
    Voice,
    TTab(TrailerTab),
    Shot(usize),
    /// Pulsanti dei fogli: 0 annulla, 1 conferma, 2 film, 3 trailer, 4.. opzioni.
    Btn(u8),
    /// Interruttore Semplice/Pro e tutto ciò che è Pro.
    Mode(bool),
    P(pro::PHit),
}

enum Drag {
    Scrub,
    Clip(usize, i32, bool),
    Trim(usize, bool, i32, u32),
    /// Elemento collegato (0 video, 1 titolo, 2 suono), x di partenza, istante di partenza.
    Item(u8, usize, i32, u32),
    Slider(&'static str, Rect, i32, i32),
    Media(usize),
    P(pro::PDrag),
}

/// Sorgenti della scrivania: file per nome (finti generati da `art`, veri da prisma).
struct Src<'a> {
    fs: &'a Fs,
    names: &'a BTreeMap<String, Id>,
    movies: &'a mut BTreeMap<Id, Option<prisma::video::Movie>>,
    stills: &'a mut BTreeMap<(Id, i32, i32), Image>,
    luts: &'a mut BTreeMap<String, Option<alloc::rc::Rc<mv::grade::Lut>>>,
    /// Usa i proxy (`<nome>.proxy.mkv`) per le immagini, se ci sono.
    proxy: bool,
}

/// Altezza utile delle corsie sotto la testata della linea del tempo.
fn body_h(r: Rect, hh: i32) -> i32 {
    r.h - hh - 1
}

fn img(b: Bitmap) -> Image {
    Image { w: b.w as u32, h: b.h as u32, px: b.px }
}
fn bmp(i: Image) -> Bitmap {
    Bitmap { w: i.w as i32, h: i.h as i32, px: i.px }
}

impl render::Media for Src<'_> {
    fn frame(&mut self, src: &str, ms: u32, w: u32, h: u32) -> Option<Image> {
        let id = *self.names.get(src)?;
        let id = if self.proxy { self.names.get(&export::proxy_name(src)).copied().unwrap_or(id) } else { id };
        // le scene generate costano a pixel: bastano 960 punti
        let k = (960 * 1024 / w.max(1)).min(1024);
        let (w, h) = ((w * k / 1024).max(2) as i32, (h * k / 1024).max(2) as i32);
        let fs = self.fs;
        match &fs.node(id).kind {
            Kind::Image { scene, seed, cap: 0, .. } => Some(self.stills.entry((id, w, h)).or_insert_with(|| img(art::photo(*scene, *seed, w, h, 0))).clone()),
            Kind::Image { cap, .. } => fs.captures.get(*cap as usize - 1).map(|b| img(b.clone())),
            Kind::Video { scene, seed, cap: 0, .. } => Some(img(art::photo(*scene, *seed + 100, w, h, (ms / STEP % 1024) as i32))),
            Kind::Video { cap, frames, .. } => fs.captures.get(*cap as usize - 1 + (ms / 200) as usize % (*frames).max(1) as usize).map(|b| img(b.clone())),
            Kind::Blob(b) if prisma::image::sniff(b).is_some() => {
                if !self.stills.contains_key(&(id, 0, 0)) {
                    let i = prisma::image::decode(b).ok()?;
                    self.stills.insert((id, 0, 0), i);
                }
                self.stills.get(&(id, 0, 0)).cloned()
            }
            Kind::Blob(b) => self.movies.entry(id).or_insert_with(|| prisma::video::Movie::open(b).ok()).as_mut()?.frame(ms as u64).cloned(),
            _ => None,
        }
    }
    fn audio(&mut self, src: &str) -> Option<Pcm> {
        let id = *self.names.get(src)?;
        match &self.fs.node(id).kind {
            // i brani finti suonano una delle musiche generate, i filmati finti un'ambiente
            Kind::Audio { seed, .. } => gen::music(gen::MUSIC[*seed as usize % gen::MUSIC.len()].0),
            Kind::Video { seed, secs, .. } => Some(gen::ambient(*seed, (*secs).min(240))),
            Kind::Blob(b) if src.ends_with(".diapason") => suite::diapason::Song::from_text(core::str::from_utf8(b).ok()?).ok().map(|s| suite::diapason::render_at(&s, gen::RATE)),
            Kind::Blob(b) => prisma::audio::decode(b).ok().or_else(|| render::track_audio(b)),
            _ => None,
        }
    }
    fn info(&mut self, src: &str) -> Option<u32> {
        let id = *self.names.get(src)?;
        Some(match &self.fs.node(id).kind {
            Kind::Video { secs, .. } | Kind::Audio { secs, .. } => secs * 1000,
            Kind::Image { .. } => 0,
            Kind::Blob(b) if src.ends_with(".diapason") => suite::diapason::Song::from_text(core::str::from_utf8(b).ok()?).ok()?.len_ms() as u32,
            Kind::Blob(b) if prisma::image::sniff(b).is_some() => 0,
            Kind::Blob(b) => prisma::probe::probe(b)?.ms.min(u32::MAX as u64) as u32,
            _ => return None,
        })
    }
    fn lut(&mut self, name: &str) -> Option<alloc::rc::Rc<mv::grade::Lut>> {
        if !self.luts.contains_key(name) {
            let l = self.names.get(name).and_then(|&id| self.fs.text(id)).and_then(|t| mv::grade::Lut::parse(t).ok()).map(alloc::rc::Rc::new);
            self.luts.insert(name.into(), l);
        }
        self.luts[name].clone()
    }
}

pub struct Moviola {
    pub file: Option<Id>,
    pub doc: Project,
    pub view: View,
    pub tab: Tab,
    pub lib: Lib,
    pub show: Show,
    pub sel: Sel,
    pub tool: Tool,
    pub ttab: TrailerTab,
    pub sheet: Sheet,
    /// Testina in ms; riproduzione: ultimo istante dell'orologio.
    pub head: u32,
    playing: Option<u32>,
    /// Scorrimento del mouse sulla linea del tempo, e su un elemento del browser (indice, 0..1000).
    skim: Option<u32>,
    bskim: Option<(usize, i32)>,
    /// Punti per secondo (0 = tutto il progetto nella larghezza) e scorrimento in ms.
    pub zoom: i32,
    scroll: u32,
    bscroll: i32,
    /// Elemento scelto nel browser.
    pick: Option<usize>,
    /// Ricerca nel browser e campi di testo (0 ricerca, 1 titolo, 2 sottotitolo, 10.. schema).
    query: ui::TextField,
    field: ui::TextField,
    focus: Option<u8>,
    /// Browser al posto del visore (finestre strette).
    pub browse: bool,
    rev: u32,
    hits: Vec<(Rect, Hit)>,
    drag: Option<Drag>,
    mouse: (i32, i32),
    /// Geometria della linea del tempo: area, x dello zero, punti per secondo, corsie.
    tl: Rect,
    x0: i32,
    pps: i32,
    lanes: [Rect; 5],
    viewer: Rect,
    frame: Option<((u32, u32, i32, i32), Bitmap)>,
    names: BTreeMap<String, Id>,
    names_gen: u32,
    movies: BTreeMap<Id, Option<prisma::video::Movie>>,
    stills: BTreeMap<(Id, i32, i32), Image>,
    small: BTreeMap<(String, u32, i32, i32), Bitmap>,
    waves: BTreeMap<String, Vec<u8>>,
    covers: BTreeMap<Id, (u64, Bitmap)>,
    feed: Option<(u32, Feeder)>,
    mix: Option<(u32, Pcm)>,
    items: Vec<Item>,
    luts: BTreeMap<String, Option<alloc::rc::Rc<mv::grade::Lut>>>,
    /// Modo Pro e il suo stato (pagine, visori, strumenti, coda di esportazione).
    pub pro: bool,
    pub ps: pro::State,
}

/// Durata leggibile: `0:12`, o `4,5 s` sotto i 10 secondi.
fn dur(ms: u32) -> String {
    if ms < 10_000 {
        format!("{},{} s", ms / 1000, ms / 100 % 10)
    } else {
        mv::mmss(ms)
    }
}

fn stem(n: &str) -> &str {
    let n = n.rsplit('/').next().unwrap_or(n);
    n.rsplit_once('.').map_or(n, |x| x.0)
}

/// Nome leggibile di una sorgente.
fn label(src: &str) -> String {
    let find = |l: &[(&str, &str)], k: &str| l.iter().find(|x| x.0 == k).map(|x| String::from(x.1));
    if let Some(n) = src.strip_prefix("gen:") {
        find(&gen::CLIPS, n).unwrap_or_else(|| n.into())
    } else if let Some(n) = src.strip_prefix("shot:") {
        find(&trailer::SHOTS, n).unwrap_or_else(|| n.into())
    } else if let Some(n) = src.strip_prefix("sfx:") {
        find(&gen::SFX, n).unwrap_or_else(|| n.into())
    } else if let Some(n) = src.strip_prefix("music:") {
        find(&gen::MUSIC, n).unwrap_or_else(|| n.into())
    } else {
        stem(src).into()
    }
}

fn hash(b: &[u8]) -> u64 {
    b.iter().fold(b.len() as u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01B3))
}

impl Moviola {
    pub fn new(fs: &Fs, file: Option<Id>) -> Moviola {
        let mut doc: Project = file.and_then(|f| fs.text(f)).and_then(|t| Project::from_text(t).ok()).unwrap_or_default();
        if let (true, Some(f)) = (doc.name.is_empty(), file) {
            doc.name = stem(&fs.node(f).name).into();
        }
        let mut m = Moviola {
            file,
            doc,
            view: if file.is_some() { View::Editor } else { View::Projects },
            tab: Tab::Media,
            lib: Lib::Movies,
            show: Show::All,
            sel: Sel::None,
            tool: Tool::None,
            ttab: TrailerTab::Storyboard,
            sheet: Sheet::None,
            head: 0,
            playing: None,
            skim: None,
            bskim: None,
            zoom: 0,
            scroll: 0,
            bscroll: 0,
            pick: None,
            query: ui::TextField::default(),
            field: ui::TextField::default(),
            focus: None,
            browse: false,
            rev: 0,
            hits: Vec::new(),
            drag: None,
            mouse: (0, 0),
            tl: Rect::default(),
            x0: 0,
            pps: 1,
            lanes: [Rect::default(); 5],
            viewer: Rect::default(),
            frame: None,
            names: BTreeMap::new(),
            names_gen: u32::MAX,
            movies: BTreeMap::new(),
            stills: BTreeMap::new(),
            small: BTreeMap::new(),
            waves: BTreeMap::new(),
            covers: BTreeMap::new(),
            feed: None,
            mix: None,
            items: Vec::new(),
            luts: BTreeMap::new(),
            pro: false,
            ps: pro::State::new(),
        };
        if m.doc.trailer.is_some() {
            m.ttab = TrailerTab::Storyboard;
        }
        m
    }

    /// Apre un progetto in questa finestra.
    pub fn open(&mut self, fs: &Fs, f: Id) {
        let (queue, page) = (core::mem::take(&mut self.ps.queue), self.ps.page);
        *self = Moviola { tab: self.tab, lib: self.lib, pro: self.pro, ..Moviola::new(fs, Some(f)) };
        (self.ps.queue, self.ps.page) = (queue, page);
    }

    fn src<'a>(&'a mut self, fs: &'a Fs) -> Src<'a> {
        if self.names_gen != fs.gen {
            self.names.clear();
            for id in fs.all_of(fs.home, |k| matches!(k, Kind::Video { .. } | Kind::Image { .. } | Kind::Audio { .. } | Kind::Blob(_))) {
                self.names.entry(fs.node(id).name.clone()).or_insert(id);
            }
            self.names_gen = fs.gen;
            self.luts.clear();
        }
        Src { fs, names: &self.names, movies: &mut self.movies, stills: &mut self.stills, luts: &mut self.luts, proxy: self.ps.proxy }
    }

    fn save(&mut self, fs: &mut Fs) {
        self.rev = self.rev.wrapping_add(1);
        if let Some(f) = self.file.filter(|&f| fs.exists(f)) {
            fs.write(f, self.root().to_text().into_bytes());
        }
    }

    /// Ogni modifica passa di qui: annullabile e salvata subito.
    fn edit(&mut self, cx: &mut Ctx, f: impl FnOnce(&mut Project)) {
        self.doc.snap();
        f(&mut self.doc);
        self.fix();
        self.save(cx.fs);
    }

    /// Dopo una modifica: testina e selezione restano valide.
    fn fix(&mut self) {
        self.head = self.head.min(self.doc.ms());
        let ok = match self.sel {
            Sel::Clip(i) => i < self.doc.clips.len(),
            Sel::Cut(i) => i > 0 && i < self.doc.clips.len(),
            Sel::Over(i) => i < self.doc.overs.len(),
            Sel::Title(i) => i < self.doc.titles.len(),
            Sel::Sound(i) => i < self.doc.sounds.len(),
            Sel::Music => !self.doc.music.is_empty(),
            Sel::None => true,
        };
        if !ok {
            self.sel = Sel::None;
        }
    }

    fn undo(&mut self, cx: &mut Ctx, back: bool) {
        if self.doc.undo(back) {
            self.fix();
            self.save(cx.fs);
        }
    }

    /// Cambia una proprietà della selezione (stesse chiavi del file `.moviola`).
    fn set(&mut self, k: &str, v: &str) -> bool {
        let d = &mut self.doc;
        let r = match (self.sel, k) {
            (_, "music_vol") => d.set(k, v),
            (Sel::Clip(i) | Sel::Cut(i), _) => d.clips[i].set(k, v),
            (Sel::Over(i), _) => d.overs[i].set(k, v),
            (Sel::Title(i), _) => d.titles[i].set(k, v),
            (Sel::Sound(i), _) => d.sounds[i].set(k, v),
            _ => Err(String::new()),
        };
        r.is_ok()
    }

    /// Valore attuale di una proprietà numerica della selezione.
    fn get(&self, k: &str) -> i32 {
        let d = &self.doc;
        match (self.sel, k) {
            (_, "music_vol") => d.music_vol as i32,
            (Sel::Clip(i) | Sel::Cut(i), _) => {
                let c = &d.clips[i];
                match k {
                    "exp" => c.look.exp as i32,
                    "con" => c.look.con as i32,
                    "sat" => c.look.sat as i32,
                    "temp" => c.look.temp as i32,
                    "tint" => c.look.tint as i32,
                    "vol" => c.vol as i32,
                    "fin" => c.fin as i32,
                    "fout" => c.fout as i32,
                    "trms" => c.trms as i32,
                    "zoom" => c.kb.map_or(1000, |k| k[1][2] as i32),
                    _ => 0,
                }
            }
            (Sel::Over(i), "vol") => d.overs[i].vol as i32,
            (Sel::Title(i), "len") => d.titles[i].len as i32,
            (Sel::Sound(i), k) => {
                let s = &d.sounds[i];
                match k {
                    "vol" => s.vol as i32,
                    "fin" => s.fin as i32,
                    "fout" => s.fout as i32,
                    _ => 0,
                }
            }
            _ => 0,
        }
    }

    pub fn toggle(&mut self, cx: &mut Ctx) {
        if self.playing.take().is_some() {
            cx.media.out.release(AppKind::Moviola);
            self.feed = None;
        } else if !self.doc.clips.is_empty() {
            if self.head + 100 >= self.doc.ms() {
                self.head = 0;
            }
            self.playing = Some(cx.now_ms);
            if cx.media.out.live() {
                if self.mix.as_ref().is_none_or(|m| m.0 != self.rev) {
                    let d = self.doc.clone();
                    let pcm = render::audio(&d, &mut self.src(cx.fs));
                    self.mix = Some((self.rev, pcm));
                }
                let mut f = Feeder::new(self.mix.as_ref().unwrap().1.clone());
                f.seek(self.head);
                cx.media.out.claim(AppKind::Moviola);
                self.feed = Some((self.rev, f));
            }
        }
    }

    fn stop(&mut self, cx: &mut Ctx) {
        if self.playing.take().is_some() {
            cx.media.out.release(AppKind::Moviola);
            self.feed = None;
        }
    }

    /// Elementi del browser per la scheda e la raccolta correnti, filtrati dalla ricerca.
    fn list(&mut self, fs: &Fs) -> Vec<Item> {
        let mut v = Vec::new();
        let file = |id: Id, k: IK, ms: u32| Item { src: fs.node(id).name.clone(), label: stem(&fs.node(id).name).into(), ms, k };
        let (tab, lib) = (self.tab, self.lib);
        match tab {
            Tab::Media => match lib {
                Lib::Photos => {
                    for id in fs.all_of(fs.home, |k| matches!(k, Kind::Image { .. }) || k.is_real_image()) {
                        v.push(file(id, IK::Photo, 0));
                    }
                }
                Lib::Generated => {
                    for (k, l) in gen::CLIPS.iter().filter(|c| !c.0.starts_with("bg-")) {
                        v.push(Item { src: format!("gen:{k}"), label: (*l).into(), ms: if *k == "countdown" { 5000 } else { 0 }, k: IK::Gen });
                    }
                }
                _ => {
                    let mut ids = fs.all_of(fs.home, |k| matches!(k, Kind::Video { .. }) || k.is_real_video());
                    ids.sort_by_key(|&i| fs.node(i).name.to_lowercase());
                    let mut src = self.src(fs);
                    for id in ids {
                        let ms = src.info_of(&fs.node(id).name).unwrap_or(0);
                        v.push(file(id, IK::Video, ms));
                    }
                }
            },
            Tab::Audio => match lib {
                Lib::Songs => {
                    for id in fs.all_of(fs.home, |k| matches!(k, Kind::Blob(_))).into_iter().filter(|&i| genre(&fs.node(i).name) == Genre::Song) {
                        let ms = fs.text(id).and_then(|t| suite::diapason::Song::from_text(t).ok()).map_or(0, |s| s.len_ms() as u32);
                        v.push(file(id, IK::Audio, ms));
                    }
                }
                Lib::Sfx => {
                    for (k, l) in gen::SFX {
                        v.push(Item { src: format!("sfx:{k}"), label: l.into(), ms: gen::sfx(k).map_or(0, |p| (p.frames() * 1000 / gen::RATE as usize) as u32), k: IK::Sfx });
                    }
                }
                Lib::Tracks => {
                    for (k, l) in gen::MUSIC {
                        v.push(Item { src: format!("music:{k}"), label: l.into(), ms: 0, k: IK::Track });
                    }
                }
                _ => {
                    let mut ids = fs.all_of(fs.home, |k| matches!(k, Kind::Audio { .. }) || matches!(k, Kind::Blob(b) if prisma::audio::sniff(b).is_some()));
                    ids.sort_by_key(|&i| fs.node(i).name.to_lowercase());
                    for id in ids {
                        let ms = match &fs.node(id).kind {
                            Kind::Audio { secs, .. } => secs * 1000,
                            Kind::Blob(b) => prisma::audio::meta(b).map_or(0, |m| m.ms() as u32),
                            _ => 0,
                        };
                        v.push(file(id, IK::Audio, ms));
                    }
                }
            },
            Tab::Titles => {
                for (i, (k, l)) in mv::STYLES.iter().enumerate() {
                    v.push(Item { src: (*k).into(), label: (*l).into(), ms: 0, k: IK::Title(i as u8) });
                }
            }
            Tab::Backgrounds => {
                for (k, l) in gen::CLIPS.iter().filter(|c| c.0.starts_with("bg-")) {
                    v.push(Item { src: format!("gen:{k}"), label: (*l).into(), ms: 0, k: IK::Gen });
                }
            }
            Tab::Transitions => {
                for (i, (k, l)) in mv::TRANSITIONS.iter().enumerate().skip(1) {
                    v.push(Item { src: (*k).into(), label: (*l).into(), ms: 0, k: IK::Trans(i as u8) });
                }
            }
        }
        let q = self.query.text.to_lowercase();
        if !q.is_empty() {
            v.retain(|i| i.label.to_lowercase().contains(&q));
        }
        v
    }

    /// Usa l'elemento `i` del browser: `how` 0 in fondo, 1 alla testina, 2 collegato.
    fn use_item(&mut self, cx: &mut Ctx, i: usize, how: u8) {
        let Some(it) = self.items.get(i).cloned() else {
            return;
        };
        let t = self.head;
        // trailer: riempie l'inquadratura scelta (o la prima vuota)
        if self.doc.trailer.is_some() && matches!(it.k, IK::Video | IK::Photo | IK::Gen) {
            let (shots, _) = trailer::shots(&self.doc);
            let target = match self.sel {
                Sel::Clip(c) if shots.contains(&c) => Some(c),
                _ => shots.iter().copied().find(|&c| self.doc.clips[c].src.starts_with("shot:")),
            };
            if let Some(c) = target {
                let from = (self.skim_ms(i, it.ms)).min(it.ms.saturating_sub(self.doc.clips[c].to - self.doc.clips[c].from));
                self.edit(cx, |d| _ = trailer::fill(d, c, &it.src, from, it.k == IK::Photo));
                let next = trailer::shots(&self.doc).0.into_iter().find(|&c| self.doc.clips[c].src.starts_with("shot:"));
                self.sel = next.map_or(Sel::Clip(c), Sel::Clip);
                self.head = self.doc.starts()[c];
            }
            return;
        }
        match it.k {
            IK::Video | IK::Photo | IK::Gen => {
                let len = if it.ms == 0 { 4000 } else { it.ms };
                let mut c = Clip::new(&it.src, 0, len);
                if it.k == IK::Photo {
                    c.kb = Some([FULL, [80, 80, 840, 840]]);
                }
                if how == 2 {
                    let mode = if it.src == "gen:green" {
                        4
                    } else if it.src == "gen:blue" {
                        5
                    } else {
                        0
                    };
                    let to = len.min(5000);
                    self.edit(cx, |d| _ = d.connect(t, &it.src, 0, to, mode));
                    self.sel = Sel::Over(self.doc.overs.len() - 1);
                } else {
                    // alla testina divide la clip sotto e mette la nuova in mezzo; un solo passo d'annulla
                    let mut j = 0;
                    self.edit(cx, |d| {
                        let at = match (how, d.at(t)) {
                            (1, Some((i, l))) => d.split(t).unwrap_or(if l > d.clips[i].dur() / 2 { i + 1 } else { i }),
                            _ => d.clips.len(),
                        };
                        j = d.insert(at, c);
                    });
                    self.sel = Sel::Clip(j);
                    self.head = self.doc.starts()[j];
                }
            }
            IK::Audio | IK::Sfx => {
                let to = if it.ms == 0 { 4000 } else { it.ms };
                let kind = if it.k == IK::Sfx { 2 } else { 1 };
                self.edit(cx, |d| _ = d.sound(t, &it.src, 0, to, kind));
                self.sel = Sel::Sound(self.doc.sounds.len() - 1);
            }
            IK::Track => {
                self.edit(cx, |d| d.music = it.src.clone());
                self.sel = Sel::Music;
            }
            IK::Title(s) => {
                let text = if s == 9 { "Fine" } else { "Il mio titolo" };
                let sub = if s == 9 { "Regia|Montaggio|Musica" } else { "" };
                self.edit(cx, |d| _ = d.title(t, 3000, s, text, sub));
                self.sel = Sel::Title(self.doc.titles.len() - 1);
                self.tool = Tool::Info;
            }
            IK::Trans(k) => {
                // sul taglio più vicino alla testina
                let s = self.doc.starts();
                if let Some(j) = (1..self.doc.clips.len()).min_by_key(|&j| s[j].abs_diff(t)) {
                    self.edit(cx, |d| d.clips[j].tr = k);
                    self.sel = Sel::Cut(j);
                    self.tool = Tool::Info;
                    self.head = s[j].saturating_sub(800);
                }
            }
        }
    }

    /// Punto della sorgente scelto scorrendo la miniatura del browser.
    fn skim_ms(&self, i: usize, ms: u32) -> u32 {
        match self.bskim {
            Some((j, f)) if j == i => (ms as u64 * f.clamp(0, 1000) as u64 / 1000) as u32,
            _ => 0,
        }
    }

    fn split(&mut self, cx: &mut Ctx) {
        let t = self.head;
        let mut d = self.doc.clone();
        d.snap();
        if let Ok(j) = d.split(t) {
            self.doc = d;
            self.sel = Sel::Clip(j);
            self.save(cx.fs);
        }
    }

    fn detach(&mut self, cx: &mut Ctx) {
        if let Sel::Clip(i) = self.sel {
            let mut d = self.doc.clone();
            d.snap();
            if let Ok(k) = d.detach(i) {
                self.doc = d;
                self.sel = Sel::Sound(k);
                self.save(cx.fs);
            }
        }
    }

    fn delete(&mut self, cx: &mut Ctx) {
        match self.sel {
            Sel::Clip(i) => self.edit(cx, |d| _ = d.remove(i)),
            Sel::Cut(i) => self.edit(cx, |d| d.clips[i].tr = 0),
            Sel::Over(i) => self.edit(cx, |d| _ = d.overs.remove(i)),
            Sel::Title(i) => self.edit(cx, |d| _ = d.titles.remove(i)),
            Sel::Sound(i) => self.edit(cx, |d| _ = d.sounds.remove(i)),
            Sel::Music => self.edit(cx, |d| d.music.clear()),
            Sel::None => return,
        }
        self.sel = Sel::None;
    }

    /// Nuovo progetto (film, o trailer dal modello `t`) nella cartella Filmati.
    pub fn create(&mut self, cx: &mut Ctx, t: Option<u8>) {
        let base = t.map_or("Il mio film", |t| trailer::TEMPLATES[t as usize].label);
        let name = cx.fs.free_name(cx.fs.movies, &format!("{base}.moviola"));
        let doc = match t {
            Some(t) => trailer::build(stem(&name), t, Vec::new()),
            None => Project::new(stem(&name)),
        };
        let text = doc.to_text().into_bytes();
        let id = cx.fs.add(cx.fs.movies, &name, Kind::Blob(text.clone()), text.len() as u64, cx.now_min);
        self.open(cx.fs, id);
        self.sheet = Sheet::None;
        if t.is_some() {
            self.ttab = TrailerTab::Outline;
        }
    }

    /// Progetti `.moviola` della cartella Inizio, i più recenti prima.
    fn projects(&self, fs: &Fs) -> Vec<Id> {
        let mut v: Vec<Id> = fs.all_of(fs.home, |k| matches!(k, Kind::Blob(_))).into_iter().filter(|&i| genre(&fs.node(i).name) == Genre::Movie).collect();
        v.sort_by_key(|&i| (u32::MAX - fs.node(i).mtime, fs.node(i).name.clone()));
        v
    }

    // ------------------------------------------------------------ immagini

    /// Miniatura di una sorgente a `ms` (cache per mezzo secondo).
    fn thumb(&mut self, cx: &mut Ctx, src: &str, ms: u32, w: i32, h: i32) -> Bitmap {
        let (w, h) = (w.clamp(2, 480), h.clamp(2, 270));
        let id = self.src(cx.fs).names.get(src).copied();
        if let Some(id) = id {
            // i file passano dalla cache delle miniature della scrivania
            let t = match cx.fs.node(id).kind {
                Kind::Video { cap, .. } if cap > 0 => (ms / 200) as i32 * 16,
                Kind::Video { .. } => (ms / STEP % 1024) as i32,
                _ if cx.fs.node(id).kind.is_real_video() => (ms / STEP) as i32,
                _ => 0,
            };
            if matches!(cx.fs.node(id).kind, Kind::Video { cap: 0, .. }) {
                // le scene animate: un fotogramma ogni mezzo secondo basta per la pellicola
                let key = (String::from(src), ms / 500, w, h);
                if let Some(b) = self.small.get(&key) {
                    return b.clone();
                }
                if let Kind::Video { scene, seed, .. } = cx.fs.node(id).kind {
                    let b = art::photo(scene, seed + 100, w, h, ((ms / 500 * 500) / STEP % 1024) as i32);
                    self.small.insert(key, b.clone());
                    return b;
                }
            }
            return cx.thumbs.frame(cx.fs, id, w, h, t).clone();
        }
        if self.small.len() > 400 {
            self.small.clear();
        }
        let key = (String::from(src), ms / 500, w, h);
        if let Some(b) = self.small.get(&key) {
            return b.clone();
        }
        let b = render::source(&mut self.src(cx.fs), src, ms / 500 * 500, w as u32, h as u32).map_or_else(|| Bitmap::new(w, h, 0xFF2A2A2E), |i| bmp(render::fit(&i, FULL, w as u32, h as u32)));
        self.small.insert(key, b.clone());
        b
    }

    /// Picchi dell'audio di una sorgente, uno ogni 20 ms (0..=255).
    fn wave(&mut self, cx: &mut Ctx, src: &str) -> &[u8] {
        if !self.waves.contains_key(src) {
            let w = render::sound(&mut self.src(cx.fs), src).map_or_else(Vec::new, |p| {
                let ch = p.channels.max(1) as usize;
                let v: Vec<u64> = p.data.chunks(ch * gen::RATE as usize / 50).map(|c| c.iter().map(|s| s.unsigned_abs() as u64).sum::<u64>() / c.len().max(1) as u64).collect();
                // normalizzata sul picco, come le onde di iMovie
                let top = v.iter().copied().max().unwrap_or(1).max(300);
                v.iter().map(|&x| (x * 240 / top) as u8).collect()
            });
            self.waves.insert(src.into(), w);
        }
        &self.waves[src]
    }

    /// Il fotogramma del progetto all'istante `t` per il visore (in cache finché non cambia).
    fn picture(&mut self, cx: &mut Ctx, t: u32, w: i32, h: i32) -> &Bitmap {
        let key = (self.rev, t, w, h);
        if self.frame.as_ref().is_none_or(|f| f.0 != key) {
            // i fotogrammi visti da poco restano pronti: avanti e indietro non si ridisegna
            let old = self.frame.take();
            let hit = self.ps.recent.iter().position(|f| f.0 == key).map(|k| self.ps.recent.remove(k));
            let f = hit.unwrap_or_else(|| {
                let d = core::mem::take(&mut self.doc);
                let i = render::frame(&d, t, w as u32, h as u32, &mut self.src(cx.fs));
                self.doc = d;
                (key, bmp(i))
            });
            if let Some(o) = old {
                self.ps.recent.retain(|r| r.0 .0 == self.rev);
                if self.ps.recent.len() >= 12 {
                    self.ps.recent.remove(0);
                }
                self.ps.recent.push(o);
            }
            self.frame = Some(f);
        }
        &self.frame.as_ref().unwrap().1
    }

    // ------------------------------------------------------------ geometria

    fn tx(&self, t: u32) -> i32 {
        self.x0 + (t as i64 * self.pps as i64 / 1000) as i32
    }
    fn xt(&self, x: i32) -> u32 {
        (((x - self.x0) as i64 * 1000 / self.pps.max(1) as i64).max(0) as u32).min(self.doc.ms())
    }
    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, h)| h.clone())
    }
    fn narrow(&self, r: Rect) -> bool {
        r.w < 760
    }
}

// ---------------------------------------------------------------- disegno

/// Testo piccolo bianco su una pillola scura.
fn chip(p: &mut Painter, x: i32, y: i32, s: &str, maxw: i32, th: &Theme) -> i32 {
    let fs = th.fs_small * 9 / 10;
    let w = p.text_w_ex(fs, s, Face::Ui, Weight::Medium).min(maxw - 10);
    if w < 10 {
        return 0;
    }
    let r = Rect::new(x, y, w + 10, fs + 6);
    p.rrect(r, 4, rgba(0, 150));
    p.text_fit(x + 5, y + 3, fs, s, rgb(0xFFFFFF), w, Weight::Medium);
    r.w
}

impl Moviola {
    fn draw_projects(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let sb = if r.w < 520 { 0 } else { self.sidebar() };
        if sb > 0 {
            let mut y = r.y + 10;
            ui::sidebar_header(p, r.x + 16, y, "Progetti", &th);
            y += th.fs_small + 8;
            for (s, sym, l) in [(Show::All, Sym::Clapper, "Tutti i progetti"), (Show::Movies, Sym::Film, "Film"), (Show::Trailers, Sym::Star, "Trailer")] {
                let row = Rect::new(r.x + 8, y, sb - 16, th.row_h);
                ui::sidebar_item(p, cx.icons, row, sym, l, self.show == s, &th);
                self.hits.push((row, Hit::Show(s)));
                y += th.row_h + 2;
            }
            y += 14;
            ui::sidebar_header(p, r.x + 16, y, "Nuovo trailer", &th);
            y += th.fs_small + 8;
            for (i, t) in trailer::TEMPLATES.iter().enumerate() {
                let row = Rect::new(r.x + 8, y, sb - 16, th.row_h);
                if row.b() > r.b() - 4 {
                    break;
                }
                if row.contains(self.mouse.0, self.mouse.1) {
                    p.rrect(row, 6, th.hover);
                }
                ui::sidebar_item(p, cx.icons, row, Sym::Star, t.label, false, &th);
                self.hits.push((row, Hit::Template(i as u8)));
                y += th.row_h + 2;
            }
        }
        let r = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h);
        p.fill(r, th.window);
        let pad = if r.w < 500 { 12 } else { 28 };
        let mut list = self.projects(cx.fs);
        list.retain(|&i| {
            let tr = cx.fs.text(i).is_some_and(|t| t.lines().any(|l| l.starts_with("trailer\t")));
            match self.show {
                Show::All => true,
                Show::Movies => !tr,
                Show::Trailers => tr,
            }
        });
        let q = self.query.text.to_lowercase();
        list.retain(|&i| q.is_empty() || cx.fs.node(i).name.to_lowercase().contains(&q));
        let head = match self.show {
            Show::All => "Tutti i progetti",
            Show::Movies => "Film",
            Show::Trailers => "Trailer",
        };
        let big = th.fs_title * 3 / 2;
        p.text_ex(r.x + pad, r.y + pad - 6, big, head, th.text, Face::Ui, Weight::Bold);
        let n = list.len();
        p.text(r.x + pad, r.y + pad + big + 2, th.fs_small, &format!("{n} {}", if n == 1 { "progetto" } else { "progetti" }), th.text2);
        // griglia: la prima cella crea
        let top = r.y + pad + big + th.fs_small + 18;
        let narrow = r.w < 500;
        let cw = if narrow { ((r.w - 2 * pad - 12) / 2).min(((r.b() - top - th.fs * 2 - 16) * 16 / 9).max(90)) } else { 216 };
        let ch = cw * 9 / 16;
        let mg = if narrow { 12 } else { 18 };
        let cols = ((r.w - 2 * pad + mg) / (cw + mg)).max(1);
        let gap = if cols > 1 { (r.w - 2 * pad - cols * cw) / (cols - 1) } else { 0 };
        let bscroll = self.bscroll;
        let cell = |k: i32| Rect::new(r.x + pad + (k % cols) * (cw + gap), top + (k / cols) * (ch + th.fs * 3 + 18) - bscroll, cw, ch);
        let nr = cell(0);
        let hot = nr.contains(self.mouse.0, self.mouse.1);
        p.rrect(nr, 10, if hot { th.hover } else { th.sel_soft });
        p.stroke(nr, 10, 1, th.sep);
        let k = (ch * 34 / 100).max(14);
        p.circle(nr.cx(), nr.cy() - th.fs / 2, k / 2 + 6, th.accent);
        draw_sym(p, cx.icons, Sym::Plus, Rect::new(nr.cx() - k / 4 - 2, nr.cy() - th.fs / 2 - k / 4 - 2, k / 2 + 4, k / 2 + 4), rgb(0xFFFFFF));
        p.text_center(Rect::new(nr.x, nr.cy() + k / 2 + 2, nr.w, th.fs + 4), th.fs_small, "Crea nuovo", th.text, Weight::Medium);
        self.hits.push((nr, Hit::NewProject));
        let old = p.clip_to(Rect::new(r.x, top - 4, r.w, r.b() - top + 4));
        for (j, &id) in list.iter().enumerate() {
            let cr = cell(j as i32 + 1);
            if cr.y > r.b() {
                break;
            }
            let text = cx.fs.text(id).unwrap_or("").to_string();
            let hsh = hash(text.as_bytes());
            let d = p.dev(cr);
            let doc = Project::from_text(&text).unwrap_or_default();
            if self.covers.get(&id).is_none_or(|c| c.0 != hsh || c.1.w != d.w) {
                let t = doc.ms() / 3;
                let i = render::frame(&doc, t, d.w.max(2) as u32, d.h.max(2) as u32, &mut self.src(cx.fs));
                self.covers.insert(id, (hsh, bmp(i)));
            }
            let hover = cr.contains(self.mouse.0, self.mouse.1);
            p.shadow(cr, 10, if hover { 14 } else { 8 }, if hover { 5 } else { 3 }, rgba(0, if th.dark { 150 } else { 60 }));
            p.image(&self.covers[&id].1, cr, 10);
            if doc.trailer.is_some() {
                let w = p.text_w_ex(th.fs_small * 9 / 10, "TRAILER", Face::Ui, Weight::Bold) + 12;
                let b = Rect::new(cr.r() - w - 8, cr.y + 8, w, th.fs_small + 6);
                p.rrect(b, 4, rgba(0, 140));
                p.text_center(b, th.fs_small * 9 / 10, "TRAILER", rgb(0xFFFFFF), Weight::Bold);
            }
            p.text_fit(cr.x + 2, cr.b() + 8, th.fs, stem(&cx.fs.node(id).name), th.text, cr.w - 4, Weight::Bold);
            let info = format!("{} · {} clip", dur(doc.ms()), doc.clips.len());
            p.text(cr.x + 2, cr.b() + 10 + th.fs + 2, th.fs_small, &info, th.text2);
            self.hits.push((Rect::new(cr.x, cr.y, cr.w, cr.h + th.fs * 3), Hit::Project(id)));
        }
        p.restore(old);
        if list.is_empty() && !q.is_empty() {
            p.text_center(Rect::new(r.x, top + ch + 40, r.w, 30), th.fs, "Nessun progetto corrisponde alla ricerca", th.text3, Weight::Regular);
        }
    }

    /// Browser: colonna delle raccolte e griglia degli elementi.
    fn draw_browser(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let libs: &[(Lib, Sym, &str)] = match self.tab {
            Tab::Media => &[(Lib::Movies, Sym::Film, "Filmati"), (Lib::Photos, Sym::Photo, "Foto"), (Lib::Generated, Sym::Star, "Clip generate")],
            Tab::Audio => &[(Lib::Music, Sym::Music, "Musica"), (Lib::Songs, Sym::Doc, "Diapason"), (Lib::Sfx, Sym::Bell, "Effetti sonori"), (Lib::Tracks, Sym::Wave, "Musiche")],
            _ => &[],
        };
        if !libs.is_empty() && !libs.iter().any(|l| l.0 == self.lib) {
            self.lib = libs[0].0;
        }
        let side = if libs.is_empty() {
            0
        } else if r.w < 420 {
            0
        } else {
            (r.w / 3).clamp(120, 170)
        };
        let mut g = r;
        if side > 0 {
            let sr = Rect::new(r.x, r.y, side, r.h);
            p.fill(sr, th.sidebar | 0xFF00_0000);
            p.fill(Rect::new(sr.r(), sr.y, 1, sr.h), th.sep);
            let mut y = r.y + 10;
            ui::sidebar_header(p, r.x + 12, y, TABS.iter().find(|t| t.0 == self.tab).map_or("", |t| t.1), &th);
            y += th.fs_small + 6;
            for &(l, s, name) in libs {
                let row = Rect::new(r.x + 6, y, side - 12, th.row_h);
                ui::sidebar_item(p, cx.icons, row, s, name, self.lib == l, &th);
                self.hits.push((row, Hit::Lib(l)));
                y += th.row_h + 2;
            }
            g = Rect::new(r.x + side + 1, r.y, r.w - side - 1, r.h);
        } else if !libs.is_empty() {
            // stretto: le raccolte in un controllo segmentato
            let sr = Rect::new(r.x + 8, r.y + 6, r.w - 16, (th.row_h - 4).max(20));
            let names: Vec<&str> = libs.iter().map(|l| l.2).collect();
            let sel = libs.iter().position(|l| l.0 == self.lib).unwrap_or(0);
            ui::segmented_text(p, sr, &names, sel, &th);
            for (k, l) in libs.iter().enumerate() {
                self.hits.push((ui::seg_rect(sr, libs.len(), k), Hit::Lib(l.0)));
            }
            g = Rect::new(r.x, sr.b() + 4, r.w, r.b() - sr.b() - 4);
        }
        p.fill(g, th.window);
        self.items = self.list(cx.fs);
        let items = self.items.clone();
        if items.is_empty() {
            let msg = if self.query.text.is_empty() { "Niente qui: aggiungi file nella cartella Inizio" } else { "Nessun risultato" };
            p.text_center(g, th.fs_small, msg, th.text3, Weight::Regular);
            return;
        }
        let rows = matches!(self.tab, Tab::Audio);
        let old = p.clip_to(g);
        if rows {
            let rh = th.row_h + 10;
            for (i, it) in items.iter().enumerate() {
                let row = Rect::new(g.x + 8, g.y + 6 + i as i32 * (rh + 2) - self.bscroll, g.w - 16, rh);
                if row.y > g.b() {
                    break;
                }
                let on = self.pick == Some(i);
                if on {
                    p.rrect(row, 6, th.accent);
                } else if row.contains(self.mouse.0, self.mouse.1) {
                    p.rrect(row, 6, th.hover);
                }
                let fg = if on { rgb(0xFFFFFF) } else { th.text };
                let ic = Rect::new(row.x + 6, row.y + 4, rh - 8, rh - 8);
                p.rrect(
                    ic,
                    5,
                    rgb(match it.k {
                        IK::Sfx => TEAL,
                        IK::Track => GREEN,
                        _ => 0xFF375F,
                    }),
                );
                draw_sym(p, cx.icons, if it.k == IK::Sfx { Sym::Bell } else { Sym::Music }, ic.inset(ic.w / 4), rgb(0xFFFFFF));
                let tw = row.w - rh - 70;
                p.text_fit(ic.r() + 10, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, &it.label, fg, tw, Weight::Regular);
                if it.ms > 0 {
                    let s = dur(it.ms);
                    let w = p.text_w(th.fs_small, &s);
                    p.text(row.r() - w - 34, row.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &s, if on { rgb(0xFFFFFF) } else { th.text2 });
                }
                let add = Rect::new(row.r() - 26, row.y + (rh - 20) / 2, 20, 20);
                if on || row.contains(self.mouse.0, self.mouse.1) {
                    p.circle(add.cx(), add.cy(), 10, if on { rgb(0xFFFFFF) } else { th.accent });
                    draw_sym(p, cx.icons, Sym::Plus, add.inset(5), if on { th.accent } else { rgb(0xFFFFFF) });
                }
                self.hits.push((row, Hit::Item(i)));
                self.hits.push((add, Hit::ItemAdd(i)));
            }
        } else {
            let tw = if g.w < 300 { (g.w - 24) / 2 } else { (g.w - 16 - 3 * 10) / 3 }.clamp(80, 168);
            let thh = tw * 9 / 16;
            let cols = ((g.w - 16 + 10) / (tw + 10)).max(1);
            let gap = if cols > 1 { (g.w - 16 - cols * tw) / (cols - 1) } else { 0 };
            for (i, it) in items.iter().enumerate() {
                let k = i as i32;
                let cr = Rect::new(g.x + 8 + (k % cols) * (tw + gap), g.y + 8 + (k / cols) * (thh + th.fs + 14) - self.bscroll, tw, thh);
                if cr.y > g.b() {
                    break;
                }
                let hover = cr.contains(self.mouse.0, self.mouse.1);
                let d = p.dev(cr);
                match it.k {
                    IK::Title(s) => {
                        let now = if hover { cx.now_ms % 2600 + 200 } else { 1300 };
                        let mut bg = gen::frame("bg-night", 0, d.w.max(2) as u32, d.h.max(2) as u32).unwrap();
                        let ti = mv::Title { anchor: 0, off: 0, len: 3000, style: s, text: "Titolo".into(), sub: "sottotitolo".into() };
                        render::title(&mut bg, &ti, "Titolo", if s == 9 { "Regia|Musica" } else { "sottotitolo" }, now);
                        p.image(&bmp(bg), cr, 6);
                    }
                    IK::Trans(kind) => {
                        let key = (String::from("trans"), 0, d.w, d.h);
                        if !self.small.contains_key(&key) {
                            let a = gen::frame("bg-sunset", 0, d.w as u32, d.h as u32).unwrap();
                            self.small.insert(key.clone(), bmp(a));
                            let b = gen::frame("bg-ocean", 0, d.w as u32, d.h as u32).unwrap();
                            self.small.insert((String::from("trans-b"), 0, d.w, d.h), bmp(b));
                        }
                        let q = if hover { (cx.now_ms % 1800) as f32 / 1500.0 } else { 0.45 };
                        let a = img(self.small[&key].clone());
                        let b = img(self.small[&(String::from("trans-b"), 0, d.w, d.h)].clone());
                        p.image(&bmp(render::transition(kind, &a, &b, q.min(1.0))), cr, 6);
                    }
                    _ => {
                        let ms = match self.bskim {
                            Some((j, f)) if j == i && it.ms > 0 => (it.ms as u64 * f as u64 / 1000) as u32,
                            _ if it.k == IK::Gen && hover => cx.now_ms % 4000,
                            _ => 0,
                        };
                        let b = self.thumb(cx, &it.src, ms, d.w, d.h);
                        p.image(&b, cr, 6);
                        if let Some((j, f)) = self.bskim.filter(|b| b.0 == i && it.ms > 0) {
                            let _ = j;
                            p.fill(Rect::new(cr.x + cr.w * f / 1000, cr.y, 2, cr.h), rgb(0xFF453A));
                        }
                    }
                }
                let on = self.pick == Some(i);
                if on {
                    p.stroke(cr.inset(-2), 8, 3, rgb(YELLOW));
                } else if hover {
                    p.stroke(cr, 6, 1, rgba(0xFFFFFF, 120));
                }
                if it.ms > 0 {
                    let s = dur(it.ms);
                    let w = p.text_w(th.fs_small * 9 / 10, &s) + 10;
                    chip(p, cr.r() - w - 4, cr.b() - th.fs_small - 8, &s, w + 2, &th);
                }
                if it.k == IK::Photo {
                    draw_sym(p, cx.icons, Sym::Crop, Rect::new(cr.x + 6, cr.b() - 18, 12, 12), rgb(0xFFFFFF));
                }
                p.text_fit(cr.x + 1, cr.b() + 4, th.fs_small, &it.label, if on { th.text } else { th.text2 }, cr.w - 2, if on { Weight::Medium } else { Weight::Regular });
                let add = Rect::new(cr.r() - 24, cr.y + 4, 20, 20);
                if hover || on {
                    p.circle(add.cx(), add.cy(), 10, th.accent);
                    draw_sym(p, cx.icons, Sym::Plus, add.inset(5), rgb(0xFFFFFF));
                }
                self.hits.push((cr, Hit::Item(i)));
                self.hits.push((add, Hit::ItemAdd(i)));
            }
        }
        p.restore(old);
    }

    /// Barra delle regolazioni e il pannello aperto.
    fn draw_tools(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) -> Rect {
        let th = *cx.th;
        // in poco spazio la barra scende nella riga del trasporto, a destra
        let short = r.h < 170;
        let bh = if short { 26 } else { 32 };
        let bar = if short { Rect::new(r.x, r.b() - bh, r.w, bh) } else { Rect::new(r.x, r.y, r.w, bh) };
        let usable = |t: Tool| match self.sel {
            Sel::Clip(i) => {
                let c = &self.doc.clips[i];
                let still = c.is_photo() || c.src.starts_with("gen:") || c.src.starts_with("shot:");
                match t {
                    Tool::Steady | Tool::Speed => !c.is_photo(),
                    Tool::Volume => !still,
                    _ => true,
                }
            }
            Sel::Over(_) => matches!(t, Tool::Volume | Tool::Info),
            Sel::Sound(_) | Sel::Music => t == Tool::Volume,
            Sel::Title(_) | Sel::Cut(_) => t == Tool::Info,
            Sel::None => false,
        };
        if self.tool != Tool::None && !usable(self.tool) {
            self.tool = Tool::None;
        }
        let k = bh - 8;
        let gap = if short { 4 } else { 10 };
        let total = TOOLS.len() as i32 * (k + gap) - gap;
        let mut x = if short { r.r() - total - 10 } else { r.x + (r.w - total) / 2 };
        for &(t, s, _) in TOOLS.iter() {
            let br = Rect::new(x - 4, bar.y + 2, k + 8, bh - 4);
            let on = usable(t);
            if self.tool == t {
                p.rrect(br, 6, th.sel_soft);
            } else if on && br.contains(self.mouse.0, self.mouse.1) {
                p.rrect(br, 6, th.hover);
            }
            let col = if !on {
                th.text3
            } else if self.tool == t {
                th.accent
            } else {
                th.text
            };
            draw_sym(p, cx.icons, s, Rect::new(x + 2, bar.y + (bh - k + 4) / 2, k - 4, k - 4), col);
            if on {
                self.hits.push((br, Hit::Tool(t)));
            }
            x += k + gap;
        }
        let top = if short { r.y } else { bar.b() };
        if self.tool == Tool::None || self.sel == Sel::None {
            return Rect::new(r.x, top, r.w, r.b() - top);
        }
        let ph = if short {
            (r.h - bh - 4).min(60)
        } else if r.h < 200 {
            60
        } else {
            76
        };
        let pr = Rect::new(r.x + 8, top + 2, r.w - 16, ph);
        p.rrect(pr, 10, if th.dark { rgb(0x2A2A2D) } else { rgb(0xF2F2F5) });
        let name = TOOLS.iter().find(|t| t.0 == self.tool).map_or("", |t| t.2);
        let lx = pr.x + 12;
        let small = r.h < 200;
        if !small {
            p.text_ex(lx, pr.y + 8, th.fs_small, name, th.text2, Face::Ui, Weight::Bold);
        }
        let cy = if small { pr.y + 8 } else { pr.y + 12 + th.fs_small + 6 };
        let inner = Rect::new(lx, cy, pr.w - 24, pr.b() - cy - 8);
        self.draw_panel(cx, p, inner);
        if short {
            // il pannello copre il visore: resta solo la riga del trasporto
            return Rect::new(r.x, r.b() - bh, r.w, bh);
        }
        Rect::new(r.x, pr.b() + 4, r.w, r.b() - pr.b() - 4)
    }

    /// Pulsanti a pillola in fila; ritorna la x dopo l'ultimo.
    fn pills(&mut self, p: &mut Painter, x: i32, y: i32, maxx: i32, items: &[(&str, Hit, bool)], th: &Theme) -> i32 {
        let mut x = x;
        let h = th.fs_small + 10;
        for (s, hit, on) in items {
            let w = p.text_w_ex(th.fs_small, s, Face::Ui, Weight::Medium) + 16;
            if x + w > maxx {
                break;
            }
            let b = Rect::new(x, y, w, h);
            p.rrect(b, h / 2, if *on { th.accent } else { th.control });
            if !on {
                p.stroke(b, h / 2, 1, th.sep);
            }
            p.text_center(b, th.fs_small, s, if *on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
            self.hits.push((b, hit.clone()));
            x += w + 6;
        }
        x
    }

    /// Cursore con etichetta sopra e valore a destra.
    fn knob(&mut self, p: &mut Painter, r: Rect, label: &str, key: &'static str, lo: i32, hi: i32, show: &str, th: &Theme) {
        p.text(r.x, r.y, th.fs_small, label, th.text);
        let vw = p.text_w(th.fs_small, show);
        p.text(r.r() - vw, r.y, th.fs_small, show, th.text2);
        let sr = Rect::new(r.x + 6, r.y + th.fs_small + 4, r.w - 12, 18);
        let v = self.get(key);
        if lo < 0 {
            ui::slider_bipolar(p, sr, (v - (lo + hi) / 2) * 1000 / (hi - lo).max(1), th);
        } else {
            ui::slider(p, sr, (v - lo) * 1000 / (hi - lo).max(1), th);
        }
        self.hits.push((sr.inset_xy(-6, -4), Hit::Slider(key, lo, hi)));
    }

    fn draw_panel(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let y = r.y;
        let ty = |p: &mut Painter, s: &str| p.text(r.x, y + 4, th.fs_small, s, th.text2);
        match (self.tool, self.sel) {
            (Tool::Enhance, Sel::Clip(i)) => {
                let on = self.doc.clips[i].look.auto;
                let neutral = self.doc.clips[i].look.is_neutral();
                let x = self.pills(p, r.x, y, r.r(), &[("Migliora automaticamente", Hit::Set("auto", if on { "0" } else { "1" }.into()), on)], &th);
                self.pills(p, x + 6, y, r.r(), &[("Ripristina colore", Hit::Btn(20), false)], &th);
                if !neutral && r.h > 30 {
                    p.text(r.x, y + th.fs_small + 18, th.fs_small, "Bilanciamento dei livelli e del colore dall'istogramma del fotogramma.", th.text3);
                } else if r.h > 30 {
                    p.text(r.x, y + th.fs_small + 18, th.fs_small, "Un clic: livelli e colore sistemati come farebbe un montatore.", th.text3);
                }
            }
            (Tool::Color, Sel::Clip(_)) => {
                let w = (r.w - 4 * 12) / 5;
                for (k, (key, l)) in [("exp", "Esposizione"), ("con", "Contrasto"), ("sat", "Saturazione"), ("temp", "Temperatura"), ("tint", "Tinta")].into_iter().enumerate() {
                    let v = self.get(key);
                    let cr = Rect::new(r.x + k as i32 * (w + 12), y, w, r.h);
                    self.knob(p, cr, l, key, -100, 100, &format!("{v:+}"), &th);
                }
            }
            (Tool::Crop, Sel::Clip(i)) => {
                let kb = self.doc.clips[i].kb;
                let mode = match kb {
                    None => 0,
                    Some([a, b]) if a == b => 1,
                    _ => 2,
                };
                let x = self.pills(
                    p,
                    r.x,
                    y,
                    r.r(),
                    &[
                        ("Adatta", Hit::Set("kb", "none".into()), mode == 0),
                        ("Ritaglia", Hit::Set("kb", "100,100,800,800".into()), mode == 1),
                        ("Ken Burns", Hit::Set("kb", "0,0,1000,1000,100,100,800,800".into()), mode == 2),
                    ],
                    &th,
                );
                if mode == 2 {
                    self.pills(
                        p,
                        x + 12,
                        y,
                        r.r(),
                        &[
                            ("Avvicina", Hit::Set("kb", "0,0,1000,1000,150,150,700,700".into()), false),
                            ("Allontana", Hit::Set("kb", "150,150,700,700,0,0,1000,1000".into()), false),
                            ("Panoramica →", Hit::Set("kb", "0,100,700,800,300,100,700,800".into()), false),
                            ("← Panoramica", Hit::Set("kb", "300,100,700,800,0,100,700,800".into()), false),
                        ],
                        &th,
                    );
                } else if mode == 1 {
                    let v = self.get("zoom");
                    self.knob(p, Rect::new(x + 12, y, (r.r() - x - 12).min(240), r.h), "Zoom", "zoom", 300, 1000, &format!("{}%", 100_000 / v.max(1)), &th);
                }
                if r.h > 34 {
                    let hint = match mode {
                        0 => "Tutta l'immagine, con le bande se serve.",
                        1 => "Un'inquadratura fissa, al centro.",
                        _ => "Il riquadro verde è l'inizio, quello rosso la fine.",
                    };
                    p.text(r.x, y + th.fs_small + 18, th.fs_small, hint, th.text3);
                }
            }
            (Tool::Steady, Sel::Clip(i)) => {
                let on = self.doc.clips[i].stab;
                self.pills(p, r.x, y, r.r(), &[("Stabilizza il video mosso", Hit::Set("stab", if on { "0" } else { "1" }.into()), on)], &th);
                if r.h > 30 {
                    p.text(r.x, y + th.fs_small + 18, th.fs_small, "L'impostazione resta nel progetto; l'analisi del movimento arriverà.", th.text3);
                }
            }
            (Tool::Volume, sel) => {
                let w = (r.w - 3 * 12) / 4;
                let key = if sel == Sel::Music { "music_vol" } else { "vol" };
                let v = self.get(key);
                self.knob(p, Rect::new(r.x, y, w, r.h), "Volume", key, 0, 200, &format!("{v}%"), &th);
                if sel != Sel::Music && !matches!(sel, Sel::Over(_)) {
                    for (k, (key, l)) in [("fin", "Entrata"), ("fout", "Uscita")].into_iter().enumerate() {
                        let v = self.get(key);
                        self.knob(p, Rect::new(r.x + (k as i32 + 1) * (w + 12), y, w, r.h), l, key, 0, 3000, &format!("{},{} s", v / 1000, v / 100 % 10), &th);
                    }
                }
                let x = r.x + 3 * (w + 12);
                match sel {
                    Sel::Clip(i) => {
                        let m = self.doc.clips[i].mute;
                        self.pills(p, x, y + 4, r.r(), &[("Muto", Hit::Set("mute", if m { "0" } else { "1" }.into()), m)], &th);
                    }
                    Sel::Sound(i) => {
                        let d = self.doc.sounds[i].duck;
                        self.pills(p, x, y + 4, r.r(), &[("Abbassa gli altri", Hit::Set("duck", if d { "0" } else { "1" }.into()), d)], &th);
                    }
                    _ => {}
                }
            }
            (Tool::Speed, Sel::Clip(i)) => {
                let c = self.doc.clips[i].clone();
                let kind = match c.speed {
                    0 => 3,
                    1..=99 => 0,
                    100 => 1,
                    _ => 2,
                };
                let x = self.pills(
                    p,
                    r.x,
                    y,
                    r.r(),
                    &[
                        ("Lenta", Hit::Set("speed", "50".into()), kind == 0),
                        ("Normale", Hit::Set("speed", "100".into()), kind == 1),
                        ("Veloce", Hit::Set("speed", "200".into()), kind == 2),
                        ("Fermo immagine", Hit::Set("freeze", "1".into()), kind == 3),
                    ],
                    &th,
                );
                self.pills(p, x + 12, y, r.r(), &[("Al contrario", Hit::Set("rev", if c.rev { "0" } else { "1" }.into()), c.rev)], &th);
                let y2 = y + th.fs_small + 16;
                if y2 + th.fs_small + 10 <= r.b() + 6 {
                    let opts: &[(&str, &str)] = match kind {
                        0 => &[("10%", "10"), ("25%", "25"), ("50%", "50")],
                        2 => &[("2×", "200"), ("4×", "400"), ("8×", "800"), ("20×", "2000")],
                        _ => &[],
                    };
                    let items: Vec<(&str, Hit, bool)> = opts.iter().map(|(l, v)| (*l, Hit::Set("speed", (*v).into()), format!("{}", c.speed) == *v)).collect();
                    let x = self.pills(p, r.x, y2, r.r(), &items, &th);
                    p.text(x + 8, y2 + 4, th.fs_small, &format!("Durata: {}", dur(c.dur())), th.text2);
                }
            }
            (Tool::Filter, Sel::Clip(i)) => {
                // a capo invece di perdere i filtri che non stanno: la miniatura più grande che ci sta
                let n = mv::FILTERS.len() as i32;
                let rows = |tw: i32| (n + ((r.w + 6) / (tw + 6)).max(1) - 1) / ((r.w + 6) / (tw + 6)).max(1);
                let tw = (48..=120).rev().step_by(4).find(|&t| rows(t) * (t * 9 / 16 + th.fs_small + 10) <= r.b() - y).unwrap_or(48);
                let th2 = tw * 9 / 16;
                let per = ((r.w + 6) / (tw + 6)).max(1);
                let cur = self.doc.clips[i].look.filter;
                let base = {
                    let c = Clip { look: Default::default(), ..self.doc.clips[i].clone() };
                    let local = self.head.saturating_sub(self.doc.starts()[i]).min(c.dur() - 1);
                    let d = p.dev(Rect::new(0, 0, tw, th2));
                    render::clip(&c, local, d.w.max(2) as u32, d.h.max(2) as u32, &mut self.src(cx.fs))
                };
                for (k, (key, l)) in mv::FILTERS.iter().enumerate() {
                    let k = k as i32;
                    let fr = Rect::new(r.x + k % per * (tw + 6), y + k / per * (th2 + th.fs_small + 10), tw, th2);
                    let mut im = base.clone();
                    render::look(&mut im, &mv::Look { filter: k as u8, ..Default::default() }, 0);
                    p.image(&bmp(im), fr, 4);
                    if cur as i32 == k {
                        p.stroke(fr.inset(-2), 6, 2, rgb(YELLOW));
                    }
                    p.text_fit(fr.x, fr.b() + 2, th.fs_small, l, if cur as i32 == k { th.text } else { th.text2 }, tw, Weight::Regular);
                    self.hits.push((fr, Hit::Set("filter", (*key).into())));
                }
            }
            (Tool::Info, Sel::Clip(i)) => {
                let c = self.doc.clips[i].clone();
                p.text_ex(r.x, y, th.fs, &label(&c.src), th.text, Face::Ui, Weight::Bold);
                let info = if c.is_photo() {
                    format!("Foto · {} sulla linea del tempo", dur(c.dur()))
                } else {
                    format!("Usati {}–{} · {} sulla linea del tempo", mv::mmss(c.from), mv::mmss(c.to), dur(c.dur()))
                };
                p.text(r.x, y + th.fs + 6, th.fs_small, &info, th.text2);
                if c.shot > 0 {
                    p.text(r.x, y + th.fs + th.fs_small + 12, th.fs_small, &format!("Inquadratura del trailer: {}", trailer::SHOTS[c.shot as usize - 1].1), th.text3);
                }
            }
            (Tool::Info, Sel::Cut(i)) => {
                let cur = self.doc.clips[i].tr;
                let items: Vec<(&str, Hit, bool)> = mv::TRANSITIONS.iter().enumerate().map(|(k, (key, l))| (*l, Hit::Set("tr", (*key).into()), cur as usize == k)).collect();
                self.pills(p, r.x, y, r.r(), &items, &th);
                if cur > 0 && r.h > 36 {
                    let v = self.get("trms");
                    self.knob(p, Rect::new(r.x, y + th.fs_small + 14, 220.min(r.w), r.h - th.fs_small - 14), "Durata", "trms", 100, 3000, &format!("{},{} s", v / 1000, v / 100 % 10), &th);
                }
            }
            (Tool::Info, Sel::Over(i)) => {
                let o = self.doc.overs[i].clone();
                let items: Vec<(&str, Hit, bool)> = mv::MODES.iter().enumerate().map(|(k, (key, l))| (*l, Hit::Set("mode", (*key).into()), o.mode as usize == k)).collect();
                self.pills(p, r.x, y, r.r(), &items, &th);
                if o.mode == 1 && r.h > 36 {
                    let y2 = y + th.fs_small + 16;
                    self.pills(
                        p,
                        r.x,
                        y2,
                        r.r(),
                        &[
                            ("↖ In alto a sinistra", Hit::Set("pip", "40,60,340".into()), o.pip[0] < 500 && o.pip[1] < 500),
                            ("↗ In alto a destra", Hit::Set("pip", "960,60,340".into()), o.pip[0] >= 500 && o.pip[1] < 500),
                            ("↙ In basso a sinistra", Hit::Set("pip", "40,940,340".into()), o.pip[0] < 500 && o.pip[1] >= 500),
                            ("↘ In basso a destra", Hit::Set("pip", "960,940,340".into()), o.pip[0] >= 500 && o.pip[1] >= 500),
                        ],
                        &th,
                    );
                }
            }
            (Tool::Info, Sel::Title(i)) => {
                let t = self.doc.titles[i].clone();
                let fw = ((r.w - 24) / 3).max(80);
                for (k, (v, ph)) in [(&t.text, "Titolo"), (&t.sub, "Sottotitolo")].into_iter().enumerate() {
                    let fr = Rect::new(r.x + k as i32 * (fw + 12), y, fw, th.fs + 10);
                    let f = 1 + k as u8;
                    if self.focus == Some(f) {
                        self.field.draw(p, fr, true, &th);
                    } else {
                        let tf = ui::TextField::new(v);
                        tf.draw(p, fr, false, &th);
                        if v.is_empty() {
                            p.text(fr.x + 6, fr.y + (fr.h - th.fs * 5 / 4) / 2, th.fs, ph, th.text3);
                        }
                    }
                    self.hits.push((fr, Hit::Field(f)));
                }
                let lr = Rect::new(r.x + 2 * (fw + 12), y - 2, fw, r.h.min(th.fs_small + 26));
                let v = self.get("len");
                self.knob(p, lr, "Durata", "len", 500, 10_000, &dur(v as u32), &th);
                let y2 = y + th.fs + 18;
                if y2 + th.fs_small + 10 <= r.b() + 6 {
                    let items: Vec<(&str, Hit, bool)> = mv::STYLES.iter().enumerate().map(|(k, (key, l))| (*l, Hit::Set("style", (*key).into()), t.style as usize == k)).collect();
                    self.pills(p, r.x, y2, r.r(), &items, &th);
                }
            }
            _ => {
                ty(p, "Seleziona una clip nella linea del tempo");
            }
        }
    }

    /// Visore 16:9 con trasporto; sopra le regolazioni.
    fn draw_viewer(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x161618) } else { rgb(0xECECEF) });
        let rest = self.draw_tools(cx, p, r);
        let trh = if r.h < 170 { 26 } else { 34 };
        let area = Rect::new(rest.x + 10, rest.y + 2, rest.w - 20, rest.h - trh - 4);
        // con un pannello aperto in poco spazio il visore lascia il posto al pannello
        self.viewer = Rect::new(0, 0, 0, 0);
        if area.h >= 18 {
            let k = (area.w * 1024 / 16).min(area.h * 1024 / 9);
            let (w, h) = ((16 * k / 1024).max(16), (9 * k / 1024).max(9));
            let vr = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h);
            self.viewer = vr;
            p.shadow(vr, 4, 10, 3, rgba(0, 90));
            let t = if self.playing.is_none() { self.skim.unwrap_or(self.head) } else { self.head };
            let d = p.dev(vr);
            let (dw, dh) = (d.w.min(640), d.h.min(360));
            if self.doc.clips.is_empty() {
                p.rrect(vr, 4, rgb(0x0C0C0E));
                let msg = if self.doc.trailer.is_some() { "Riempi le inquadrature dallo Storyboard" } else { "Aggiungi un filmato o una foto dal browser" };
                draw_sym(p, cx.icons, Sym::Film, Rect::new(vr.cx() - 16, vr.cy() - 30, 32, 32), rgb(0x5A5A60));
                p.text_center(Rect::new(vr.x, vr.cy() + 8, vr.w, th.fs + 6), th.fs, msg, rgb(0x9A9AA0), Weight::Regular);
            } else {
                let b = self.picture(cx, t, dw, dh);
                p.image(b, vr, 4);
            }
            // Ken Burns: riquadri d'inizio e fine sopra il visore
            if let (Tool::Crop, Sel::Clip(i)) = (self.tool, self.sel) {
                if let Some([a, b]) = self.doc.clips[i].kb.filter(|k| k[0] != k[1]) {
                    for (f, c) in [(a, GREEN), (b, 0xFF453A)] {
                        let fr = Rect::new(vr.x + vr.w * f[0] as i32 / 1000, vr.y + vr.h * f[1] as i32 / 1000, vr.w * f[2] as i32 / 1000, vr.h * f[3] as i32 / 1000);
                        p.stroke(fr.inset(1), 3, 2, rgb(c));
                    }
                }
            }
        }
        // trasporto
        let ty = r.b() - trh;
        let tr = Rect::new(r.x, ty, r.w, trh);
        let short = r.h < 170;
        let tm = if short { mv::mmss(self.head) } else { format!("{} / {}", mv::mmss(self.head), mv::mmss(self.doc.ms())) };
        let b = trh - 8;
        let fs = if short { th.fs_small } else { th.fs };
        let tw = p.text_w_ex(fs, &tm, Face::Ui, Weight::Medium);
        let px = if short { tr.x + 14 + tw + b + 18 } else { tr.cx() - b / 2 };
        // il tempo accanto ai comandi, non perso nell'angolo
        let tx = if short { tr.x + 14 } else { px - b - 22 - tw };
        p.text_ex(tx, tr.y + (trh - fs * 5 / 4) / 2, fs, &tm, th.text2, Face::Ui, Weight::Medium);
        let pr = Rect::new(px, tr.y + 4, b, b);
        ui::icon_button(p, cx.icons, pr, if self.playing.is_some() { Sym::Pause } else { Sym::Play }, false, &th);
        self.hits.push((pr, Hit::Play));
        let hr = Rect::new(pr.x - b - 10, tr.y + 4, b, b);
        ui::icon_button(p, cx.icons, hr, Sym::Prev, false, &th);
        self.hits.push((hr, Hit::Home));
    }

    /// Linea del tempo magnetica.
    fn draw_timeline(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x1B1B1E) } else { rgb(0xF7F7F9) });
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        let compact = r.h < 150;
        // testata: strumenti e zoom
        let hh = if compact { 24 } else { 32 };
        let hr = Rect::new(r.x, r.y + 1, r.w, hh);
        let bs = hh - 8;
        let mut x = hr.x + 10;
        for (s, hit, tip) in [(Sym::Scissors, Hit::Split, "Dividi"), (Sym::Wave, Hit::Detach, "Stacca audio"), (Sym::TextT, Hit::AddTitle, "Titolo"), (Sym::Mic, Hit::Voice, "Voce")] {
            let br = Rect::new(x, hr.y + 4, bs, bs);
            let hot = br.contains(self.mouse.0, self.mouse.1);
            if hot {
                p.rrect(br, 5, th.hover);
            }
            draw_sym(p, cx.icons, s, br.inset(bs / 5), th.text);
            self.hits.push((br, hit));
            if hot && !compact {
                let w = p.text_w(th.fs_small, tip) + 12;
                let tr = Rect::new(br.x, br.b() + 2, w, th.fs_small + 8);
                p.rrect(tr, 4, rgba(0, 190));
                p.text(tr.x + 6, tr.y + 3, th.fs_small, tip, rgb(0xFFFFFF));
            }
            x += bs + 6;
        }
        let name = if self.doc.name.is_empty() { "Senza titolo" } else { &self.doc.name };
        let info = format!("{name} · {}", mv::mmss(self.doc.ms()));
        if r.w > 520 {
            p.text_center(Rect::new(hr.x + 200, hr.y, hr.w - 400, hh), th.fs_small, &info, th.text2, Weight::Medium);
        }
        let zr = Rect::new(hr.r() - (if compact { 90 } else { 140 }), hr.y + hh / 2 - 9, if compact { 76 } else { 120 }, 18);
        let total = self.doc.ms().max(1000);
        let fit = ((r.w - 40) as i64 * 1000 / total as i64).max(1) as i32;
        let pps = if self.zoom == 0 { fit } else { self.zoom.max(fit) };
        ui::slider(p, zr, ((pps - fit) * 1000 / (400 - fit).max(1)).clamp(0, 1000), &th);
        draw_sym(p, cx.icons, Sym::Search, Rect::new(zr.x - 18, zr.cy() - 6, 12, 12), th.text2);
        self.hits.push((zr.inset_xy(-4, -4), Hit::Zoom));
        // corsie
        let body = Rect::new(r.x, hr.b(), r.w, r.b() - hr.b());
        let ruler = if compact { 14 } else { 18 };
        let has_over = !self.doc.overs.is_empty();
        // le corsie si stringono fino a metà per stare nello spazio disponibile
        let natural = 18 + if has_over { 34 } else { 8 } + 66 + 22 + 20 + 15;
        let k = ((body_h(r, hh) - ruler - 2) * 100 / natural).clamp(50, 100);
        let small = |v: i32| v * k / 100;
        let mut y = body.y + ruler + 2;
        let mut lane = |h: i32| {
            let l = Rect::new(body.x, y, body.w, h);
            y += h + 3;
            l
        };
        let lt = lane(small(22));
        let lo = lane(if has_over { small(34) } else { small(8) });
        let lp = lane(small(66));
        let ls = lane(small(22));
        let lm = lane(small(20));
        self.lanes = [lt, lo, lp, ls, lm];
        self.tl = body;
        self.pps = pps;
        let pad = 16;
        let view_ms = ((body.w - 2 * pad) as i64 * 1000 / pps as i64) as u32;
        let max_scroll = self.doc.ms().saturating_sub(view_ms);
        if self.playing.is_some() && (self.head < self.scroll || self.head > self.scroll + view_ms * 9 / 10) {
            self.scroll = self.head.saturating_sub(view_ms / 10);
        }
        self.scroll = self.scroll.min(max_scroll);
        self.x0 = body.x + pad - (self.scroll as i64 * pps as i64 / 1000) as i32;
        let old = p.clip_to(body);
        // righello
        let step = [100u32, 250, 500, 1000, 2000, 5000, 10_000, 30_000, 60_000].into_iter().find(|s| (*s as i64 * pps as i64 / 1000) >= 60).unwrap_or(60_000);
        let mut t = self.scroll / step * step;
        while self.tx(t) < body.r() {
            let x = self.tx(t);
            p.fill(Rect::new(x, body.y + ruler - 6, 1, 6), th.text3);
            let lab = if step < 1000 { format!("{},{}", t / 1000, t / 100 % 10) } else { mv::mmss(t) };
            p.text(x + 3, body.y + 1, th.fs_small, &lab, th.text2);
            t += step;
        }
        self.hits.push((Rect::new(body.x, body.y, body.w, ruler), Hit::Ruler));
        self.hits.push((Rect::new(body.x, body.y + ruler, body.w, body.h - ruler), Hit::Lane));
        if self.doc.clips.is_empty() {
            let dz = Rect::new(body.x + pad, lp.y, body.w - 2 * pad, lp.h);
            p.rrect(dz, 8, th.sel_soft);
            p.stroke(dz, 8, 1, th.sep);
            p.text_center(dz, th.fs_small, "Trascina qui i filmati e le foto per iniziare il film", th.text2, Weight::Medium);
        }
        let s = self.doc.starts();
        // trama principale
        let wave_h = if compact { 10 } else { 16 };
        for i in 0..self.doc.clips.len() {
            let c = self.doc.clips[i].clone();
            let (xa, xb) = (self.tx(s[i]), self.tx(s[i + 1]));
            if xb < body.x || xa > body.r() {
                continue;
            }
            let has_audio = !c.mute && !c.is_photo() && !c.src.starts_with("gen:") && !c.src.starts_with("shot:") && c.speed > 0;
            let cr = Rect::new(xa + 1, lp.y, (xb - xa - 2).max(2), lp.h - if has_audio { wave_h + 2 } else { 0 });
            let sel = self.sel == Sel::Clip(i);
            let base = if c.src.starts_with("shot:") { rgb(0x3A4050) } else { rgb(0x2C3E66) };
            p.rrect(cr, 6, base);
            // pellicola
            let tw = (cr.h * 16 / 9).max(8);
            let oc = p.clip_to(cr.intersect(&body));
            let mut x = cr.x;
            while x < cr.r() {
                if x + tw >= body.x && x < body.r() {
                    let local = ((x - cr.x) as i64 * c.dur() as i64 / cr.w.max(1) as i64) as u32;
                    let tr = Rect::new(x, cr.y, tw, cr.h);
                    let d = p.dev(tr);
                    let b = if c.is_photo() { self.thumb(cx, &c.src, 0, d.w, d.h) } else { self.thumb(cx, &c.src, c.src_ms(local), d.w, d.h) };
                    p.image(&b, tr, 0);
                    if x > cr.x {
                        p.fill(Rect::new(x, cr.y, 1, cr.h), rgba(0, 90));
                    }
                }
                x += tw;
            }
            p.restore(oc);
            if !c.look.is_neutral() || c.stab {
                draw_sym(p, cx.icons, Sym::Wand, Rect::new(cr.r() - 16, cr.y + 4, 11, 11), rgb(0xFFFFFF));
            }
            let mut cx0 = cr.x + 5;
            let badge = match (c.speed, c.rev) {
                (0, _) => Some(String::from("Fermo")),
                (100, true) => Some(String::from("◀ Contrario")),
                (100, false) => None,
                (v, r) => Some(format!("{}{}%", if r { "◀ " } else { "" }, v)),
            };
            if !compact {
                cx0 += chip(p, cx0, cr.y + 4, &label(&c.src), cr.w - 10, &th) + 4;
                if let Some(b) = badge {
                    chip(p, cx0, cr.y + 4, &b, cr.r() - cx0 - 4, &th);
                }
            }
            if c.shot > 0 && c.src.starts_with("shot:") && cr.w > 30 {
                draw_sym(p, cx.icons, Sym::Plus, Rect::new(cr.cx() - 7, cr.cy() - 7, 14, 14), rgba(0xFFFFFF, 160));
            }
            p.stroke(cr, 6, if sel { 3 } else { 1 }, if sel { rgb(YELLOW) } else { rgba(0, 120) });
            if sel {
                // maniglie per accorciare
                for xh in [cr.x, cr.r() - 6] {
                    p.rrect(Rect::new(xh, cr.y, 6, cr.h), 3, rgb(YELLOW));
                }
            }
            self.hits.push((cr, Hit::Clip(i)));
            self.hits.push((Rect::new(cr.x - 3, cr.y, 9, cr.h), Hit::Trim(i, false)));
            self.hits.push((Rect::new(cr.r() - 6, cr.y, 9, cr.h), Hit::Trim(i, true)));
            if has_audio {
                let ar = Rect::new(cr.x, cr.b() + 2, cr.w, wave_h);
                self.draw_wave(cx, p, ar, &c.src, c.from, c.to, c.vol, rgb(BLUE), sel);
                self.hits.push((ar, Hit::Clip(i)));
            }
            // transizione verso questa clip
            if i > 0 && (c.tr > 0 || self.sel == Sel::Cut(i)) {
                let k = (lp.h / 3).clamp(12, 20);
                let tr = Rect::new(xa - k / 2, lp.y + (cr.h - k) / 2, k, k);
                let on = self.sel == Sel::Cut(i);
                p.rrect(tr, 4, if on { rgb(YELLOW) } else { rgb(0xE8E8EC) });
                p.stroke(tr, 4, 1, rgba(0, 120));
                draw_sym(p, cx.icons, Sym::Bowtie, tr.inset(3), rgb(0x1C1C1E));
                self.hits.push((tr.inset(-2), Hit::Cut(i)));
            }
        }
        // video collegati
        for i in 0..self.doc.overs.len() {
            let o = self.doc.overs[i].clone();
            let a = self.doc.abs(o.anchor, o.off);
            let orr = Rect::new(self.tx(a), lo.y, (self.tx(a + o.dur()) - self.tx(a)).max(4), lo.h);
            let sel = self.sel == Sel::Over(i);
            p.rrect(orr, 5, rgb(0x2C3E66));
            let d = p.dev(Rect::new(0, 0, orr.h * 16 / 9, orr.h));
            let b = self.thumb(cx, &o.src, o.from, d.w, d.h);
            let oc = p.clip_to(orr);
            p.image(&b, Rect::new(orr.x, orr.y, orr.h * 16 / 9, orr.h), 0);
            p.restore(oc);
            if !compact {
                chip(p, orr.x + 4, orr.y + 3, mv::MODES[o.mode as usize].1, orr.w - 8, &th);
            }
            p.stroke(orr, 5, if sel { 3 } else { 1 }, if sel { rgb(YELLOW) } else { rgb(BLUE) });
            p.fill(Rect::new(orr.x, orr.b(), 1, lp.y - orr.b() + 4), rgb(BLUE));
            self.hits.push((orr, Hit::Over(i)));
        }
        // titoli
        for i in 0..self.doc.titles.len() {
            let t = self.doc.titles[i].clone();
            let a = self.doc.abs(t.anchor, t.off);
            let tr = Rect::new(self.tx(a), lt.y, (self.tx(a + t.len) - self.tx(a)).max(4), lt.h);
            let sel = self.sel == Sel::Title(i);
            p.rrect(tr, 4, rgb(PURPLE));
            if sel {
                p.stroke(tr, 4, 2, rgb(YELLOW));
            }
            draw_sym(p, cx.icons, Sym::TextT, Rect::new(tr.x + 4, tr.y + (tr.h - 10) / 2, 10, 10), rgb(0xFFFFFF));
            p.text_fit(tr.x + 18, tr.y + (tr.h - th.fs_small * 5 / 4) / 2, th.fs_small, &self.doc.fill(&t.text), rgb(0xFFFFFF), tr.w - 22, Weight::Medium);
            self.hits.push((tr, Hit::Title(i)));
        }
        // suoni
        for i in 0..self.doc.sounds.len() {
            let snd = self.doc.sounds[i].clone();
            let a = self.doc.abs(snd.anchor, snd.off);
            // almeno 24 px con la campanella: un effetto breve non è una macchia senza nome
            let sr = Rect::new(self.tx(a), ls.y, (self.tx(a + snd.dur()) - self.tx(a)).max(24), ls.h);
            let col = [BLUE, GREEN, TEAL, ORANGE][snd.kind as usize % 4];
            self.draw_wave(cx, p, sr, &snd.src, snd.from, snd.to, snd.vol, rgb(col), self.sel == Sel::Sound(i));
            draw_sym(p, cx.icons, Sym::Bell, Rect::new(sr.x + 4, sr.cy() - 5, 10, 10), rgb(0xFFFFFF));
            let hot = sr.contains(self.mouse.0, self.mouse.1);
            if !compact && (sr.w > 40 || hot) {
                let n = label(&snd.src);
                let w = if sr.w > 40 { sr.w - 22 } else { p.text_w(th.fs_small, &n) + 8 };
                if sr.w <= 40 {
                    p.rrect(Rect::new(sr.x + 16, sr.y - 2, w + 4, th.fs_small + 6), 4, rgb(col));
                }
                p.text_fit(sr.x + 18, sr.y + 1, th.fs_small, &n, rgb(0xFFFFFF), w, Weight::Bold);
            }
            if snd.duck {
                p.fill(Rect::new(sr.x, sr.y - 2, sr.w, 2), rgb(ORANGE));
            }
            self.hits.push((sr, Hit::Sound(i)));
        }
        // musica di sottofondo
        if !self.doc.music.is_empty() {
            let mr = Rect::new(self.tx(0), lm.y, self.tx(self.doc.ms()) - self.tx(0), lm.h);
            let on = self.sel == Sel::Music;
            p.rrect(mr, 4, fade(rgb(GREEN), 200));
            if on {
                p.stroke(mr, 4, 2, rgb(YELLOW));
            }
            draw_sym(p, cx.icons, Sym::Music, Rect::new(mr.x + 6, mr.y + (mr.h - 10) / 2, 10, 10), rgb(0xFFFFFF));
            p.text_fit(
                mr.x + 22,
                mr.y + (mr.h - th.fs_small * 5 / 4) / 2,
                th.fs_small,
                &format!("Musica di sottofondo · {} · {}%", label(&self.doc.music), self.doc.music_vol),
                rgb(0xFFFFFF),
                mr.w - 30,
                Weight::Medium,
            );
            self.hits.push((mr, Hit::Music));
        } else if !compact && !self.doc.clips.is_empty() {
            let mr = Rect::new(body.x + pad, lm.y, (self.tx(self.doc.ms()) - body.x - pad).min(body.w - 2 * pad), lm.h);
            p.stroke(mr, 4, 1, th.sep);
            p.text_fit(mr.x + 8, mr.y + (mr.h - th.fs_small * 5 / 4) / 2, th.fs_small, "Musica di sottofondo: scegli un brano nella scheda Audio", th.text3, mr.w - 16, Weight::Regular);
        }
        // trascinamento dal browser: dove cadrà
        if let Some(Drag::Media(_)) = self.drag {
            let (mx, my) = self.mouse;
            if body.contains(mx, my) {
                let y = if my < lp.y {
                    lo.y
                } else if my >= ls.y {
                    ls.y
                } else {
                    lp.y
                };
                let h = if y == lp.y { lp.h } else { lo.h.max(ls.h) };
                p.fill(Rect::new(mx - 1, y, 3, h), th.accent);
            }
        }
        // testina e scorrimento
        if let Some(t) = self.skim.filter(|_| self.playing.is_none()) {
            let x = self.tx(t);
            p.fill(Rect::new(x, body.y, 1, body.h), rgba(0xFF453A, 200));
        }
        let hx = self.tx(self.head);
        p.fill(Rect::new(hx - 1, body.y + 2, 2, body.h - 2), if th.dark { rgb(0xFFFFFF) } else { rgb(0x1D1D1F) });
        p.circle(hx, body.y + 5, 5, if th.dark { rgb(0xFFFFFF) } else { rgb(0x1D1D1F) });
        p.restore(old);
    }

    fn draw_wave(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, src: &str, from: u32, to: u32, vol: u16, col: Color, sel: bool) {
        p.rrect(r, 4, fade(col, 90));
        let tl = self.tl;
        let w = self.wave(cx, src);
        if !w.is_empty() {
            let n = (to - from) / 20;
            let mid = r.y + r.h / 2;
            for x in r.x.max(tl.x)..r.r().min(tl.r()) {
                let k = ((from / 20) as u64 + (x - r.x) as u64 * n as u64 / r.w.max(1) as u64) as usize;
                let v = w[k.min(w.len() - 1)] as i32 * vol.min(200) as i32 / 100;
                let a = (v * (r.h - 4) / 2 / 255).clamp(1, r.h / 2 - 1);
                p.fill(Rect::new(x, mid - a, 1, 2 * a), col);
            }
        }
        if sel {
            p.stroke(r, 4, 2, rgb(YELLOW));
        }
    }

    /// Trailer: schema, storyboard ed elenco delle inquadrature al posto della linea del tempo.
    fn draw_trailer(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x1B1B1E) } else { rgb(0xF7F7F9) });
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        let sw = (r.w - 24).min(420);
        let sr = Rect::new(r.x + (r.w - sw) / 2, r.y + 8, sw, (th.row_h - 4).max(20));
        let tabs = [(TrailerTab::Outline, "Schema"), (TrailerTab::Storyboard, "Storyboard"), (TrailerTab::Shots, "Elenco inquadrature")];
        let cur = tabs.iter().position(|t| t.0 == self.ttab).unwrap_or(0);
        ui::segmented_text(p, sr, &tabs.map(|t| t.1), cur, &th);
        for (k, t) in tabs.iter().enumerate() {
            self.hits.push((ui::seg_rect(sr, 3, k), Hit::TTab(t.0)));
        }
        let body = Rect::new(r.x + 12, sr.b() + 10, r.w - 24, r.b() - sr.b() - 14);
        let tr = self.doc.trailer.clone().unwrap_or_default();
        let tpl = &trailer::TEMPLATES[tr.template as usize % trailer::TEMPLATES.len()];
        let old = p.clip_to(body);
        match self.ttab {
            TrailerTab::Outline => {
                let cols = if body.w > 700 { 2 } else { 1 };
                let cw = (body.w - (cols - 1) * 24) / cols;
                let lw = (cw / 3).min(150);
                let rh = th.fs + 18;
                p.text_ex(body.x, body.y, th.fs, &format!("Trailer «{}»", tpl.label), th.text, Face::Ui, Weight::Bold);
                p.text(body.x, body.y + th.fs + 4, th.fs_small, tpl.desc, th.text2);
                let y0 = body.y + th.fs + th.fs_small + 16;
                for (i, (_, l)) in trailer::FIELDS.iter().enumerate() {
                    let (col, row) = (i as i32 % cols, i as i32 / cols);
                    let x = body.x + col * (cw + 24);
                    let y = y0 + row * (rh + 6);
                    p.text(x, y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, l, th.text2);
                    let fr = Rect::new(x + lw, y, cw - lw, rh);
                    let f = 10 + i as u8;
                    if self.focus == Some(f) {
                        self.field.draw(p, fr, true, &th);
                    } else {
                        ui::TextField::new(tr.fields.get(i).map_or("", |s| s.as_str())).draw(p, fr, false, &th);
                    }
                    self.hits.push((fr, Hit::Field(f)));
                }
            }
            TrailerTab::Storyboard | TrailerTab::Shots => {
                let list = self.ttab == TrailerTab::Shots;
                let (shots, done) = trailer::shots(&self.doc);
                let tw = if body.h < 110 { 64 } else { 96 };
                let thh = tw * 9 / 16;
                let mut x = body.x;
                let mut y = body.y;
                let s = self.doc.starts();
                let order: Vec<usize> = if list {
                    let mut v = shots.clone();
                    v.sort_by_key(|&i| (self.doc.clips[i].shot, i));
                    v
                } else {
                    (0..self.doc.clips.len()).collect()
                };
                let head = format!("{done} di {} inquadrature riempite · {}", shots.len(), mv::mmss(self.doc.ms()));
                let hw = p.text_w(th.fs_small, &head);
                p.text(r.r() - hw - 16, r.y + 8 + (sr.h - th.fs_small * 5 / 4) / 2, th.fs_small, &head, th.text2);
                for i in order {
                    let c = self.doc.clips[i].clone();
                    if c.shot == 0 {
                        // cartello: il testo del titolo collegato
                        let text = self.doc.titles.iter().find(|t| t.anchor == c.id).map(|t| self.doc.fill(&t.text)).unwrap_or_default();
                        let w = p.text_w_ex(th.fs_small, &text, Face::Ui, Weight::Bold).min(200) + 20;
                        if x + w > body.r() {
                            x = body.x;
                            y += thh + th.fs_small + 14;
                        }
                        let cr = Rect::new(x, y + thh / 2 - th.fs_small, w, th.fs_small * 2 + 4);
                        p.rrect(cr, cr.h / 2, rgb(PURPLE));
                        p.text_center(cr, th.fs_small, &text, rgb(0xFFFFFF), Weight::Bold);
                        if let Some(k) = self.doc.titles.iter().position(|t| t.anchor == c.id) {
                            self.hits.push((cr, Hit::Title(k)));
                        }
                        x += w + 8;
                        continue;
                    }
                    if x + tw > body.r() {
                        x = body.x;
                        y += thh + th.fs_small + 14;
                    }
                    if y > body.b() {
                        break;
                    }
                    let cr = Rect::new(x, y, tw, thh);
                    let d = p.dev(cr);
                    let b = self.thumb(cx, &c.src, c.from, d.w, d.h);
                    p.image(&b, cr, 6);
                    let on = self.sel == Sel::Clip(i);
                    p.stroke(cr.inset(if on { -2 } else { 0 }), 7, if on { 3 } else { 1 }, if on { rgb(YELLOW) } else { th.sep });
                    let sub = format!("{} · {}", trailer::SHOTS[c.shot as usize - 1].1, dur(c.to - c.from));
                    p.text_fit(x, cr.b() + 3, th.fs_small * 9 / 10, &sub, th.text2, tw, Weight::Regular);
                    let _ = s[i];
                    self.hits.push((cr, Hit::Shot(i)));
                    x += tw + 10;
                }
            }
        }
        p.restore(old);
    }

    fn draw_sheet(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        if matches!(self.sheet, Sheet::None) {
            return;
        }
        p.fill(r, rgba(0, if th.dark { 120 } else { 70 }));
        let w = (r.w - 32).min(match self.sheet {
            Sheet::Templates(_) => 720,
            _ => 460,
        });
        let h = (r.h - 24).min(match self.sheet {
            Sheet::Templates(_) => 460,
            Sheet::New => 260,
            _ => 300,
        });
        let sr = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 3, w, h);
        p.shadow(sr, 14, 30, 10, rgba(0, 120));
        p.rrect(sr, 14, if th.dark { rgb(0x2A2A2D) } else { rgb(0xFFFFFF) });
        p.stroke(sr, 14, 1, th.sep);
        self.hits.push((r, Hit::Btn(99)));
        self.hits.push((sr, Hit::Btn(98)));
        let pad = if sr.w < 360 { 14 } else { 22 };
        let tx = sr.x + pad;
        let mut y = sr.y + pad - 4;
        let title = |p: &mut Painter, s: &str, y: i32| p.text_ex(tx, y, th.fs_title, s, th.text, Face::Ui, Weight::Bold);
        let bh = th.fs + 12;
        // foglio basso: i pulsanti salgono accanto al titolo
        let low = sr.h < 240;
        let bottom = if low { sr.b() - pad + 4 } else { sr.b() - pad - bh - 10 };
        let buttons = |me: &mut Moviola, p: &mut Painter, ok: Option<&str>| {
            let by = if low { sr.y + pad - 8 } else { sr.b() - pad - bh + 4 };
            let mut x = sr.r() - pad;
            if let Some(ok) = ok {
                let w = p.text_w(th.fs, ok) + 28;
                let b = Rect::new(x - w, by, w, bh);
                ui::button(p, b, ok, true, &th);
                me.hits.push((b, Hit::Btn(1)));
                x -= w + 10;
            }
            let w = p.text_w(th.fs, "Annulla") + 28;
            let b = Rect::new(x - w, by, w, bh);
            ui::button(p, b, if matches!(me.sheet, Sheet::Done(_)) { "Chiudi" } else { "Annulla" }, false, &th);
            me.hits.push((b, Hit::Btn(0)));
        };
        match &self.sheet {
            Sheet::New => {
                title(p, "Nuovo progetto", y);
                y += th.fs_title + 16;
                let tw = (sr.w - 2 * pad - 16) / 2;
                let thh = (bottom - 4 - y).max(60);
                for (k, (s, name, desc)) in
                    [(Sym::Film, "Film", "Clip, titoli, transizioni e musica, liberamente"), (Sym::Star, "Trailer", "Un modello hollywoodiano da riempire")].into_iter().enumerate()
                {
                    let cr = Rect::new(tx + k as i32 * (tw + 16), y, tw, thh);
                    let hot = cr.contains(self.mouse.0, self.mouse.1);
                    p.rrect(cr, 12, if hot { th.hover } else { th.sel_soft });
                    let ic = (thh / 3).min(44);
                    p.circle(cr.cx(), cr.y + 14 + ic / 2, ic / 2 + 6, if k == 0 { th.accent } else { rgb(ORANGE) });
                    draw_sym(p, cx.icons, s, Rect::new(cr.cx() - ic / 3, cr.y + 14 + ic / 2 - ic / 3, ic * 2 / 3, ic * 2 / 3), rgb(0xFFFFFF));
                    p.text_center(Rect::new(cr.x, cr.y + 26 + ic, cr.w, th.fs + 4), th.fs, name, th.text, Weight::Bold);
                    for (j, l) in ui::wrap(p, desc, th.fs_small, cr.w - 16).iter().enumerate() {
                        p.text_center(Rect::new(cr.x + 6, cr.y + 30 + ic + th.fs + j as i32 * (th.fs_small + 4), cr.w - 12, th.fs_small + 4), th.fs_small, l, th.text2, Weight::Regular);
                    }
                    self.hits.push((cr, Hit::Btn(2 + k as u8)));
                }
                buttons(self, p, None);
            }
            &Sheet::Templates(sel) => {
                title(p, "Scegli un modello di trailer", y);
                y += th.fs_title + 14;
                let cols = if sr.w > 560 || low { 3 } else { 2 };
                let tw = (sr.w - 2 * pad - (cols - 1) * 14) / cols;
                let thh = tw * 9 / 16;
                let avail = bottom - y;
                let rows = (trailer::TEMPLATES.len() as i32 + cols - 1) / cols;
                let thh = thh.min(avail / rows - th.fs - 12).max(30);
                let tw = tw.min(thh * 16 / 9);
                for (k, t) in trailer::TEMPLATES.iter().enumerate() {
                    let k = k as i32;
                    let cr = Rect::new(tx + (k % cols) * (tw + 14), y + (k / cols) * (thh + th.fs + 14), tw, thh);
                    let d = p.dev(cr);
                    let hot = cr.contains(self.mouse.0, self.mouse.1);
                    let key = (format!("tpl{k}"), if hot { cx.now_ms / 100 } else { 0 }, d.w, d.h);
                    if !self.small.contains_key(&key) {
                        let mut bg = gen::frame(&t.bg[4..], 0, d.w.max(2) as u32, d.h.max(2) as u32).unwrap();
                        // titolo bianco: sui fondi chiari (Romantico, Famiglia) si scurisce lo sfondo
                        let luma = bg.px.iter().map(|&c| ((c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)) as u64 / 10).sum::<u64>() / bg.px.len().max(1) as u64;
                        if luma > 150 {
                            bg.px.iter_mut().for_each(|c| *c = 0xFF00_0000 | ((*c >> 1) & 0x7F7F7F) + ((*c >> 3) & 0x1F1F1F));
                        }
                        let ti = mv::Title { anchor: 0, off: 0, len: 3000, style: 2, text: String::new(), sub: String::new() };
                        let ms = if hot { (cx.now_ms % 2600) + 200 } else { 1500 };
                        render::title(&mut bg, &ti, t.label, "", ms);
                        if self.small.len() > 400 {
                            self.small.clear();
                        }
                        self.small.insert(key.clone(), bmp(bg));
                    }
                    p.image(&self.small[&key].clone(), cr, 8);
                    let on = sel as i32 == k;
                    if on {
                        p.stroke(cr.inset(-3), 10, 3, th.accent);
                    }
                    p.text_fit(cr.x, cr.b() + 5, th.fs_small, t.label, th.text, cr.w, Weight::Bold);
                    let n = t.segs.iter().map(|s| match s {
                        trailer::Seg::Shot(_, ms) | trailer::Seg::Card(_, _, ms) => *ms,
                    });
                    let total: u32 = n.sum();
                    let lw = p.text_w(th.fs_small, t.label);
                    p.text_fit(cr.x + lw + 8, cr.b() + 5, th.fs_small, &format!("{} · {}", mv::mmss(total), t.desc), th.text3, cr.w - lw - 8, Weight::Regular);
                    self.hits.push((cr, Hit::Template(k as u8)));
                }
                buttons(self, p, Some("Crea"));
            }
            &Sheet::Export(size, mp4, flac, q) => {
                title(p, "Esporta filmato", y);
                y += th.fs_title + 6;
                if !low {
                    p.text(tx, y, th.fs_small, &format!("{} · {} · nella cartella Filmati", self.doc.name, mv::mmss(self.doc.ms())), th.text2);
                    y += th.fs_small + 16;
                }
                let lw = 96.min(sr.w / 4);
                let rows: [(&str, Vec<&str>, usize, u8); 4] = [
                    ("Risoluzione", export::SIZES.iter().map(|s| s.0).collect(), size, 10),
                    ("Formato", vec!["MKV", "MP4"], mp4 as usize, 20),
                    ("Audio", vec!["FLAC", "PCM"], (!flac) as usize, 30),
                    ("Qualità", vec!["Bassa", "Media", "Alta"], q as usize, 40),
                ];
                for (l, opts, cur, base) in rows {
                    p.text(tx, y + 4, th.fs_small, l, th.text2);
                    let segr = Rect::new(tx + lw, y, sr.w - 2 * pad - lw, th.fs + 8);
                    ui::segmented_text(p, segr, &opts, cur, &th);
                    for k in 0..opts.len() {
                        self.hits.push((ui::seg_rect(segr, opts.len(), k), Hit::Btn(base + k as u8)));
                    }
                    y += th.fs + if low { 10 } else { 16 };
                }
                let (_, w, h) = export::SIZES[size];
                let kb = self.doc.ms() as u64 * (w * h) as u64 / 1000 * [1, 2, 4][q as usize] / 2400 + if flac { 120 } else { 190 } * self.doc.ms() as u64 / 1000;
                p.text(tx, y + 2, th.fs_small, &format!("Video HKV {w}×{h} a 25 fotogrammi/s · circa {} MB", kb / 1000 + 1), th.text3);
                if !low {
                    // onestà prima di tutto: il codec è nostro
                    p.text_fit(tx, y + th.fs_small + 8, th.fs_small, "Si apre solo su HaikuOS: telefoni e TV non leggono ancora il video HKV.", th.text, sr.w - 2 * pad, Weight::Medium);
                }
                buttons(self, p, Some("Esporta"));
            }
            Sheet::Exporting(e) => {
                title(p, "Esportazione in corso", y);
                y += th.fs_title + 18;
                let (a, b) = (e.done, e.total);
                let br = Rect::new(tx, y, sr.w - 2 * pad, 8);
                p.rrect(br, 4, th.sel_soft);
                p.rrect(Rect::new(br.x, br.y, (br.w as i64 * a as i64 / b.max(1) as i64) as i32, 8), 4, th.accent);
                y += 18;
                p.text(tx, y, th.fs_small, &format!("Fotogramma {a} di {b} · {}%", a * 100 / b.max(1)), th.text2);
                let pv = Rect::new(tx, y + th.fs_small + 12, (sr.w - 2 * pad).min(200), (sr.w - 2 * pad).min(200) * 9 / 16);
                if pv.b() < bottom {
                    let t = (a as u64 * 1000 / e.opts.fps.max(1) as u64) as u32;
                    let d = p.dev(pv);
                    let b = self.picture(cx, t.min(self.doc.ms().saturating_sub(1)), d.w.min(320), d.h.min(180)).clone();
                    p.image(&b, pv, 6);
                }
                buttons(self, p, None);
            }
            Sheet::Done(res) => {
                let (head, body) = match res {
                    Ok(id) => ("Filmato esportato", format!("{} · {}", cx.fs.node(*id).name, crate::fs::human_size(cx.fs.node(*id).size))),
                    Err(e) => ("Esportazione non riuscita", e.clone()),
                };
                title(p, head, y);
                y += th.fs_title + 12;
                p.text_fit(tx, y, th.fs, &body, th.text2, sr.w - 2 * pad, Weight::Regular);
                if res.is_ok() {
                    y += th.fs + 8;
                    p.text_fit(tx, y, th.fs_small, "Lo trovi in Filmati, in Musica (Video) e nel browser di Moviola.", th.text3, sr.w - 2 * pad, Weight::Regular);
                }
                let ok = res.is_ok();
                buttons(self, p, ok.then_some("Mostra"));
            }
            Sheet::None => {}
        }
    }
}

impl App for Moviola {
    fn kind(&self) -> AppKind {
        AppKind::Moviola
    }
    fn title(&self, fs: &Fs) -> String {
        match (self.view, self.file.filter(|&f| fs.exists(f))) {
            (View::Editor, Some(f)) => stem(&fs.node(f).name).into(),
            _ => "Moviola".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (1180, 760)
    }
    fn min_size(&self) -> (i32, i32) {
        (420, 240)
    }
    fn sidebar(&self) -> i32 {
        if self.view == View::Projects {
            200
        } else {
            0
        }
    }
    fn modal(&self) -> bool {
        !matches!(self.sheet, Sheet::None)
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn bar(&self) -> Option<Color> {
        (self.pro && self.view != View::Projects).then_some(rgb(0x19191C))
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        if self.pro && self.view != View::Projects {
            return self.pro_toolbar(cx, p, r);
        }
        let th = *cx.th;
        let b = (th.title_h * 7 / 10).max(18);
        let cy = r.y + (r.h - b) / 2;
        let narrow = r.w < 640;
        if self.view == View::Projects {
            p.text_ex(r.x + 12, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, "Progetti", th.text, Face::Ui, Weight::Bold);
            let nw = p.text_w(th.fs_small, "Nuovo") + 34;
            let nb = Rect::new(r.r() - nw - 10, cy, nw, b);
            p.rrect(nb, 6, th.accent);
            draw_sym(p, cx.icons, Sym::Plus, Rect::new(nb.x + 8, nb.cy() - 5, 10, 10), rgb(0xFFFFFF));
            p.text(nb.x + 23, nb.y + (b - th.fs_small * 5 / 4) / 2, th.fs_small, "Nuovo", rgb(0xFFFFFF));
            self.hits.push((nb, Hit::NewProject));
            if !narrow {
                let sr = Rect::new(nb.x - 210, cy, 196, b);
                ui::search_field(p, cx.icons, sr, &self.query.text, self.focus == Some(0), "Cerca progetti", &th);
                self.hits.push((sr, Hit::Search));
            }
            return;
        }
        // Montaggio: ‹ Progetti, schede del browser, ricerca, esporta
        let bw = if narrow { b + 4 } else { p.text_w(th.fs_small, "Progetti") + 28 };
        let back = Rect::new(r.x + 8, cy, bw, b);
        if back.contains(self.mouse.0, self.mouse.1) {
            p.rrect(back, 6, th.hover);
        }
        draw_sym(p, cx.icons, Sym::Back, Rect::new(back.x + 5, back.cy() - 6, 12, 12), th.text);
        if !narrow {
            p.text(back.x + 20, back.y + (b - th.fs_small * 5 / 4) / 2, th.fs_small, "Progetti", th.text);
        }
        self.hits.push((back, Hit::Back));
        let mw = if narrow { 92 } else { 128 };
        let mode = Rect::new(back.r() + 8, cy, mw, b);
        self.mode_switch(p, mode, &th);
        let eb = Rect::new(r.r() - b - 10, cy, b, b);
        ui::icon_button(p, cx.icons, eb, Sym::Share, matches!(self.sheet, Sheet::Export(..)), &th);
        self.hits.push((eb, Hit::Export));
        let mut right = eb.x - 8;
        if !narrow {
            let sw = (r.w / 6).clamp(110, 180);
            let sr = Rect::new(right - sw, cy, sw, b);
            ui::search_field(p, cx.icons, sr, &self.query.text, self.focus == Some(0), "Cerca", &th);
            self.hits.push((sr, Hit::Search));
            right = sr.x - 12;
        }
        let left = mode.r() + 10;
        let labels = !narrow && right - left > 470;
        let n = TABS.len() as i32;
        let segw = if labels { 440 } else { (n * (b + 14)).min(right - left) };
        let sr = Rect::new(left + (right - left - segw) / 2, cy, segw, b);
        // finestra stretta: la scheda è accesa solo mentre il browser copre il visore
        let cur = if self.narrow(r) && !self.browse { usize::MAX } else { TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0) };
        if labels {
            ui::segmented_text(p, sr, &TABS.map(|t| t.1), cur, &th);
        } else {
            ui::segmented(p, cx.icons, sr, &TABS.map(|t| t.2), cur, &th);
        }
        for (k, t) in TABS.iter().enumerate() {
            self.hits.push((ui::seg_rect(sr, TABS.len(), k), Hit::Tab(t.0)));
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y) && r.y < self.tl.y.min(self.viewer.y).max(1) + 1000).map(|x| x.1.clone()) else {
            return false;
        };
        if matches!(h, Hit::Back | Hit::Tab(_) | Hit::Search | Hit::Export | Hit::NewProject | Hit::Mode(_) | Hit::P(pro::PHit::Page(_))) {
            self.click(cx, h, x, y, 1, Mods::default());
            return true;
        }
        false
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        if self.view == View::Projects {
            self.draw_projects(cx, p, r);
            self.draw_sheet(cx, p, r);
            return;
        }
        if let Some(f) = self.file {
            if !cx.fs.exists(f) {
                self.view = View::Projects;
                self.file = None;
                return self.draw(cx, p, r, _focus);
            }
        }
        if self.pro {
            let dk = pro::dark(cx.th);
            pro::with_dark(cx, &dk, |cx| {
                self.draw_pro(cx, p, r);
                self.draw_sheet(cx, p, r);
            });
            return;
        }
        p.fill(r, th.window);
        let narrow = self.narrow(r);
        let top_h = if r.h < 320 {
            r.h * 44 / 100
        } else if narrow {
            r.h * 55 / 100
        } else {
            (r.h * 54 / 100).max(220)
        };
        let top = Rect::new(r.x, r.y, r.w, top_h);
        let bottom = Rect::new(r.x, top.b(), r.w, r.b() - top.b());
        if narrow {
            if self.browse {
                self.draw_browser(cx, p, top);
            } else {
                self.draw_viewer(cx, p, top);
            }
        } else {
            let bw = (r.w * 40 / 100).clamp(300, 560);
            let br = Rect::new(r.x, r.y, bw, top_h);
            self.draw_browser(cx, p, br);
            p.fill(Rect::new(br.r(), r.y, 1, top_h), th.sep);
            self.draw_viewer(cx, p, Rect::new(br.r() + 1, r.y, r.w - bw - 1, top_h));
        }
        if self.doc.trailer.is_some() {
            self.draw_trailer(cx, p, bottom);
        } else {
            self.draw_timeline(cx, p, bottom);
        }
        // trascinamento dal browser: la miniatura segue il mouse
        if let Some(Drag::Media(i)) = self.drag {
            if let Some(it) = self.items.get(i).cloned() {
                let (mx, my) = self.mouse;
                let gr = Rect::new(mx - 40, my - 22, 80, 45);
                let d = p.dev(gr);
                if matches!(it.k, IK::Video | IK::Photo | IK::Gen) {
                    let b = self.thumb(cx, &it.src, 0, d.w, d.h);
                    p.opacity = 200;
                    p.image(&b, gr, 6);
                    p.opacity = 255;
                }
            }
        }
        self.draw_sheet(cx, p, r);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        self.mouse = (x, y);
        let Some(h) = self.hit(x, y) else {
            self.focus = None;
            return;
        };
        self.click(cx, h, x, y, clicks, m);
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        self.mouse = (x, y);
        if matches!(self.drag, Some(Drag::P(_))) {
            return self.pdrag(cx, x, y);
        }
        match self.drag {
            Some(Drag::Scrub) => {
                self.head = self.xt(x);
                self.stop(cx);
            }
            Some(Drag::Slider(k, r, lo, hi)) => {
                let v = lo + (x - r.x).clamp(0, r.w) * (hi - lo) / r.w.max(1);
                let v = if k == "zoom" { format!("{0},{0},{1},{1}", (1000 - v) / 2, v) } else { format!("{v}") };
                if self.set(if k == "zoom" { "kb" } else { k }, &v) {
                    self.rev = self.rev.wrapping_add(1);
                }
            }
            Some(Drag::Clip(i, x0, _)) if (x - x0).abs() > 4 => self.drag = Some(Drag::Clip(i, x0, true)),
            Some(Drag::Trim(i, end, x0, v0)) => {
                let d = (x - x0) as i64 * 1000 / self.pps.max(1) as i64;
                let c = &self.doc.clips[i];
                let k = c.speed.max(1) as i64;
                let src_d = d * k / 100;
                let v = (v0 as i64 + src_d).max(0) as u32;
                let (from, to) = if end { (c.from, v.max(c.from + 100)) } else { (v.min(c.to - 100), c.to) };
                let (photo, name) = (c.is_photo() || c.src.starts_with("gen:"), c.src.clone());
                let to = if photo { to } else { to.min(self.src(cx.fs).info_of(&name).unwrap_or(u32::MAX).max(from + 100)) };
                let c = &mut self.doc.clips[i];
                (c.from, c.to) = (from, to);
                self.rev = self.rev.wrapping_add(1);
                self.head = self.doc.starts()[i] + if end { self.doc.clips[i].dur().saturating_sub(1) } else { 0 };
            }
            Some(Drag::Item(kind, i, x0, t0)) => {
                let d = (x - x0) as i64 * 1000 / self.pps.max(1) as i64;
                let t = (t0 as i64 + d).max(0) as u32;
                let (a, o) = self.doc.anchor(t.min(self.doc.ms().saturating_sub(1)));
                let p = &mut self.doc;
                match kind {
                    0 => (p.overs[i].anchor, p.overs[i].off) = (a, o),
                    1 => (p.titles[i].anchor, p.titles[i].off) = (a, o),
                    _ => (p.sounds[i].anchor, p.sounds[i].off) = (a, o),
                }
                self.rev = self.rev.wrapping_add(1);
            }
            _ => {}
        }
    }

    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        match self.drag.take() {
            Some(Drag::P(d)) => self.pup(cx, d),
            Some(Drag::Clip(i, _, true)) => {
                // riordina: la clip va dove cade il mouse
                let t = self.xt(x);
                let s = self.doc.starts();
                let mut to = (0..self.doc.clips.len()).find(|&j| t < s[j] + self.doc.clips[j].dur() / 2).unwrap_or(self.doc.clips.len());
                if to > i {
                    to -= 1;
                }
                if to != i {
                    self.edit(cx, |d| d.move_clip(i, to));
                    self.sel = Sel::Clip(to);
                }
            }
            Some(Drag::Media(i)) => {
                if self.tl.contains(x, y) && self.doc.trailer.is_none() {
                    self.head = self.xt(x);
                    let lp = self.lanes[2];
                    let how = if y < lp.y {
                        2
                    } else if y > lp.b() && matches!(self.items.get(i).map(|it| it.k), Some(IK::Audio | IK::Sfx)) {
                        1
                    } else if self.head >= self.doc.ms() {
                        0
                    } else {
                        1
                    };
                    let how = if self.doc.clips.is_empty() { 0 } else { how };
                    self.use_item(cx, i, how);
                } else if self.viewer.contains(x, y) {
                    self.use_item(cx, i, 0);
                }
            }
            Some(Drag::Trim(..) | Drag::Item(..) | Drag::Slider(..)) => {
                self.fix();
                self.save(cx.fs);
            }
            _ => {}
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        self.skim = (self.tl.contains(x, y) && !self.doc.clips.is_empty() && self.doc.trailer.is_none()).then(|| self.xt(x));
        self.bskim = None;
        match self.hit(x, y) {
            Some(Hit::Item(i)) => {
                if let Some(r) = self.hits.iter().rev().find(|(r, h)| *h == Hit::Item(i) && r.contains(x, y)).map(|h| h.0) {
                    self.bskim = Some((i, (x - r.x) * 1000 / r.w.max(1)));
                }
                Cursor::Hand
            }
            Some(Hit::Trim(..)) => Cursor::ResizeH,
            Some(Hit::Field(_) | Hit::Search) => Cursor::Text,
            Some(Hit::Clip(_) | Hit::Over(_) | Hit::Title(_) | Hit::Sound(_) | Hit::Project(_) | Hit::Template(_) | Hit::Btn(_) | Hit::Set(..) | Hit::Tool(_) | Hit::Shot(_) | Hit::Mode(_)) => Cursor::Hand,
            Some(Hit::P(pro::PHit::Edge(..) | pro::PHit::Junction(_))) => Cursor::ResizeH,
            Some(Hit::P(_)) => Cursor::Hand,
            _ => Cursor::Arrow,
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if self.tl.contains(x, y) && self.doc.trailer.is_none() {
            let k = (40_000 / self.pps.max(1)) as i64;
            self.scroll = (self.scroll as i64 - d as i64 * k).max(0) as u32;
        } else {
            self.bscroll = (self.bscroll - d * 24).max(0);
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        // campi di testo
        if let Some(f) = self.focus {
            if matches!(k, Key::Enter | Key::Esc | Key::Tab) {
                if f >= 50 {
                    self.pfield(cx, f, k == Key::Enter);
                    self.field.text.clear();
                }
                self.focus = None;
                return true;
            }
            if f >= 50 {
                return self.field.key(k, m);
            }
            let tf = if f == 0 { &mut self.query } else { &mut self.field };
            if tf.key(k, m) {
                if f > 0 {
                    let v: String = self.field.text.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
                    match f {
                        1 => _ = self.set("text", &v),
                        2 => _ = self.set("sub", &v),
                        _ => {
                            if let Some(t) = self.doc.trailer.as_mut() {
                                t.fields.resize(trailer::FIELDS.len(), String::new());
                                t.fields[(f - 10) as usize] = v;
                            }
                        }
                    }
                    self.save(cx.fs);
                } else {
                    self.bscroll = 0;
                }
                return true;
            }
        }
        if !matches!(self.sheet, Sheet::None) {
            if matches!(k, Key::Esc) {
                self.sheet = Sheet::None;
                return true;
            }
            if matches!(k, Key::Enter) {
                let h = Hit::Btn(1);
                self.click(cx, h, 0, 0, 1, Mods::default());
                return true;
            }
            return false;
        }
        if self.view == View::Projects {
            return match k {
                Key::Char('n' | 'N') if m.cmd() => {
                    self.sheet = Sheet::New;
                    true
                }
                _ => false,
            };
        }
        if self.pro && self.pkey(cx, k, m) {
            return true;
        }
        match k {
            Key::Char(' ') => self.toggle(cx),
            Key::Char('z' | 'Z') if m.cmd() => self.undo(cx, !m.shift),
            Key::Char('b' | 'B') if m.cmd() && m.alt => self.detach(cx),
            Key::Char('b' | 'B') if m.cmd() => self.split(cx),
            Key::Char('e' | 'E') if m.cmd() => self.sheet = Sheet::Export(0, false, true, 1),
            Key::Char('t' | 'T') if m.cmd() => {
                let t = self.head;
                self.edit(cx, |d| _ = d.title(t, 3000, 0, "Il mio titolo", ""));
                self.sel = Sel::Title(self.doc.titles.len() - 1);
                self.tool = Tool::Info;
            }
            Key::Char('+' | '=') if m.cmd() => self.zoom = (self.pps * 3 / 2).min(2000),
            Key::Char('-') if m.cmd() => self.zoom = self.pps * 2 / 3,
            Key::Char('e' | 'E' | 'q' | 'Q' | 'w' | 'W') if !m.cmd() => {
                if let Some(i) = self.pick {
                    let how = match k {
                        Key::Char('e' | 'E') => 0,
                        Key::Char('w' | 'W') => 1,
                        _ => 2,
                    };
                    self.use_item(cx, i, how);
                } else {
                    return false;
                }
            }
            Key::Delete | Key::Backspace => self.delete(cx),
            Key::Left => {
                self.stop(cx);
                self.head = self.head.saturating_sub(STEP);
            }
            Key::Right => {
                self.stop(cx);
                self.head = (self.head + STEP).min(self.doc.ms());
            }
            Key::Up | Key::Down => {
                // al taglio precedente o seguente
                let s = self.doc.starts();
                self.head = if k == Key::Up { s.iter().rev().copied().find(|&t| t < self.head).unwrap_or(0) } else { s.iter().copied().find(|&t| t > self.head).unwrap_or(self.doc.ms()) };
            }
            Key::Home => self.head = 0,
            Key::End => self.head = self.doc.ms(),
            Key::Esc if self.sel != Sel::None => {
                self.sel = Sel::None;
                self.tool = Tool::None;
            }
            Key::Esc => {
                self.stop(cx);
                self.view = View::Projects;
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let mut dirty = false;
        if let Sheet::Exporting(_) = self.sheet {
            let Sheet::Exporting(mut e) = core::mem::replace(&mut self.sheet, Sheet::None) else { unreachable!() };
            let doc = core::mem::take(&mut self.doc);
            let mut done = false;
            let mut err = None;
            for _ in 0..3 {
                match e.step(&doc, &mut self.src(cx.fs)) {
                    Ok(true) => {
                        done = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(x) => {
                        err = Some(x);
                        break;
                    }
                }
            }
            self.sheet = if let Some(x) = err {
                Sheet::Done(Err(x))
            } else if done {
                let ext = if e.opts.mp4 { "mp4" } else { "mkv" };
                let r = e.finish(&doc, &mut self.src(cx.fs)).map(|b| {
                    let name = cx.fs.free_name(cx.fs.movies, &format!("{}.{ext}", if doc.name.is_empty() { "Filmato" } else { &doc.name }));
                    let n = b.len() as u64;
                    cx.fs.add(cx.fs.movies, &name, Kind::Blob(b), n, cx.now_min)
                });
                Sheet::Done(r)
            } else {
                Sheet::Exporting(e)
            };
            self.doc = doc;
            dirty = true;
        }
        if matches!(self.sheet, Sheet::Templates(_)) || matches!(self.tab, Tab::Titles | Tab::Transitions) || self.bskim.is_some() {
            dirty = true;
        }
        dirty |= self.run_queue(cx);
        let Some(t0) = self.playing else { return dirty };
        let dt = cx.now_ms.wrapping_sub(t0).min(500);
        self.playing = Some(cx.now_ms);
        if self.ptick(cx, dt) {
            return true;
        }
        match self.feed.as_mut() {
            Some((_, f)) => match cx.media.out.sink(AppKind::Moviola) {
                Some(out) => {
                    f.feed(out, cx.media.volume);
                    // si mostra ciò che si sente: meno quanto aspetta ancora nell'uscita
                    let lat = (out.rate() as usize).saturating_sub(out.room()) as u64 * 1000 / out.rate().max(1) as u64;
                    self.head = (f.ms().saturating_sub(lat as u32)).max(self.head);
                    if f.done() && lat == 0 {
                        self.head += dt;
                    }
                }
                // l'uscita non c'è più (un'altra app ha preso l'audio): avanza con l'orologio
                None => self.head += dt,
            },
            None => self.head += dt,
        }
        if self.head >= self.doc.ms() {
            self.head = self.doc.ms();
            self.stop(cx);
        }
        true
    }

    fn goto(&mut self, what: &str) {
        self.pgoto(what);
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let ed = self.view == View::Editor;
        let clip = matches!(self.sel, Sel::Clip(_));
        vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Nuovo film", "", 701),
                    MenuItem::new("Nuovo trailer…", "", 702),
                    MenuItem::new("Progetti", "Esc", 703).enabled(ed),
                    MenuItem::sep(),
                    MenuItem::new("Esporta filmato…", "Cmd E", 704).enabled(ed && !self.doc.clips.is_empty()),
                    MenuItem::new("Mostra nella cartella", "", 700).enabled(self.file.is_some()),
                    MenuItem::new("Converti in film", "", 705).enabled(ed && self.doc.trailer.is_some()),
                ],
            ),
            (
                "Modifica",
                vec![
                    MenuItem::new("Annulla", "Cmd Z", 710).enabled(self.doc.can_undo()),
                    MenuItem::new("Ripeti", "Maiusc Cmd Z", 711).enabled(self.doc.can_redo()),
                    MenuItem::sep(),
                    MenuItem::new("Dividi clip", "Cmd B", 713).enabled(ed),
                    MenuItem::new("Stacca audio", "Alt Cmd B", 714).enabled(clip),
                    MenuItem::new("Elimina", "Canc", 712).enabled(self.sel != Sel::None),
                ],
            ),
            (
                "Clip",
                vec![
                    MenuItem::new("Aggiungi titolo", "Cmd T", 730).enabled(ed),
                    MenuItem::new("Lenta (50%)", "", 731).enabled(clip),
                    MenuItem::new("Veloce (2×)", "", 732).enabled(clip),
                    MenuItem::new("Fermo immagine", "", 733).enabled(clip),
                    MenuItem::new("Al contrario", "", 734).enabled(clip),
                    MenuItem::new("Velocità normale", "", 735).enabled(clip),
                    MenuItem::sep(),
                    MenuItem::new("Miglioramento automatico", "", 736).enabled(clip),
                    MenuItem::sep(),
                    MenuItem::new("Clip composta", "Alt Cmd G", 740).enabled(ed && self.pro && clip),
                    MenuItem::new("Esci dalla sequenza", "", 741).enabled(ed && !self.ps.stack.is_empty()),
                    MenuItem::new("Aggiungi marcatore", "M", 742).enabled(ed && self.pro),
                    MenuItem::new("Togli entrata e uscita", "Alt X", 743).enabled(ed && self.pro),
                ],
            ),
            (
                "Controlli",
                vec![
                    MenuItem::new(if self.playing.is_some() { "Pausa" } else { "Riproduci" }, "Spazio", 720).enabled(ed),
                    MenuItem::new("Vai all'inizio", "Inizio", 721).enabled(ed),
                    MenuItem::new("Fotogramma precedente", "←", 722).enabled(ed),
                    MenuItem::new("Fotogramma successivo", "→", 723).enabled(ed),
                    MenuItem::sep(),
                    MenuItem::new("Ingrandisci la linea del tempo", "Cmd +", 724).enabled(ed),
                    MenuItem::new("Riduci la linea del tempo", "Cmd −", 725).enabled(ed),
                    MenuItem::sep(),
                    MenuItem::new(if self.pro { "Passa a Semplice" } else { "Passa a Pro" }, "", 744).enabled(ed),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            700 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::Open(cx.fs.node(f).parent));
                }
            }
            701 => self.create(cx, None),
            702 => self.sheet = Sheet::Templates(0),
            703 => {
                self.stop(cx);
                self.view = View::Projects;
            }
            704 => self.sheet = Sheet::Export(0, false, true, 1),
            705 => self.edit(cx, |d| d.trailer = None),
            710 | 711 => self.undo(cx, id == 710),
            712 => self.delete(cx),
            713 => self.split(cx),
            714 => self.detach(cx),
            720 => self.toggle(cx),
            721 => self.head = 0,
            722 => _ = self.key(cx, Key::Left, Mods::default()),
            723 => _ = self.key(cx, Key::Right, Mods::default()),
            724 => _ = self.key(cx, Key::Char('+'), Mods { ctrl: true, ..Mods::default() }),
            725 => _ = self.key(cx, Key::Char('-'), Mods { ctrl: true, ..Mods::default() }),
            730 => _ = self.key(cx, Key::Char('t'), Mods { ctrl: true, ..Mods::default() }),
            740 => self.pclick(cx, pro::PHit::Compound, 0, 0, 1, Mods::default()),
            741 => self.pclick(cx, pro::PHit::Exit, 0, 0, 1, Mods::default()),
            742 => self.pclick(cx, pro::PHit::Marker, 0, 0, 1, Mods::default()),
            743 => {
                let m = self.ps.mon;
                self.pclick(cx, pro::PHit::Clear(m), 0, 0, 1, Mods::default());
            }
            744 => self.click(cx, Hit::Mode(!self.pro), 0, 0, 1, Mods::default()),
            731..=736 => {
                let (k, v) = [("speed", "50"), ("speed", "200"), ("freeze", "1"), ("rev", "1"), ("speed", "100"), ("auto", "1")][(id - 731) as usize];
                self.doc.snap();
                if self.set(k, v) {
                    self.fix();
                    self.save(cx.fs);
                }
            }
            _ => {}
        }
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        match self.hit(x, y)? {
            Hit::Clip(i) => {
                self.sel = Sel::Clip(i);
                self.head = self.xt(x);
                Some(vec![
                    MenuItem::new("Dividi clip", "Cmd B", 713),
                    MenuItem::new("Stacca audio", "Alt Cmd B", 714),
                    MenuItem::sep(),
                    MenuItem::new("Lenta (50%)", "", 731),
                    MenuItem::new("Veloce (2×)", "", 732),
                    MenuItem::new("Fermo immagine", "", 733),
                    MenuItem::new("Al contrario", "", 734),
                    MenuItem::sep(),
                    MenuItem::new("Elimina", "Canc", 712),
                ])
            }
            Hit::Item(_) | Hit::ItemAdd(_) => {
                let _ = cx;
                None
            }
            Hit::Over(i) | Hit::Title(i) | Hit::Sound(i) => {
                let h = self.hit(x, y)?;
                self.sel = match h {
                    Hit::Over(_) => Sel::Over(i),
                    Hit::Title(_) => Sel::Title(i),
                    _ => Sel::Sound(i),
                };
                Some(vec![MenuItem::new("Elimina", "Canc", 712)])
            }
            _ => None,
        }
    }

    fn typing(&self) -> bool {
        self.focus.is_some()
    }
}

impl Src<'_> {
    fn info_of(&mut self, src: &str) -> Option<u32> {
        render::length(self, src).filter(|&v| v > 0)
    }
}

impl Moviola {
    /// Clic su un elemento: tutta la logica dei gesti.
    fn click(&mut self, cx: &mut Ctx, h: Hit, x: i32, y: i32, clicks: u8, _m: Mods) {
        if !matches!(h, Hit::Field(_) | Hit::Search) {
            self.focus = None;
        }
        match h {
            Hit::Back => {
                self.stop(cx);
                self.view = View::Projects;
                self.sheet = Sheet::None;
            }
            Hit::Tab(t) => {
                if self.tab == t && self.narrow(self.tl) {
                    self.browse = !self.browse;
                } else {
                    self.browse = true;
                }
                self.tab = t;
                self.pick = None;
                self.bscroll = 0;
            }
            Hit::Lib(l) => {
                self.lib = l;
                self.pick = None;
                self.bscroll = 0;
            }
            Hit::Search => self.focus = Some(0),
            Hit::Export => {
                if !self.doc.clips.is_empty() {
                    self.stop(cx);
                    self.sheet = Sheet::Export(0, false, true, 1);
                }
            }
            Hit::NewProject => self.sheet = Sheet::New,
            Hit::Project(id) => {
                if clicks >= 1 {
                    self.open(cx.fs, id);
                }
            }
            Hit::Show(s) => self.show = s,
            Hit::Template(t) => match self.sheet {
                Sheet::Templates(cur) if cur == t && clicks > 1 => self.create(cx, Some(t)),
                Sheet::Templates(_) => self.sheet = Sheet::Templates(t),
                _ => self.create(cx, Some(t)),
            },
            Hit::Item(i) => {
                self.pick = Some(i);
                let video = self.items.get(i).filter(|it| matches!(it.k, IK::Video | IK::Photo | IK::Audio)).map(|it| it.src.clone());
                if clicks > 1 && self.pro && video.is_some() {
                    // Pro: il doppio clic apre la clip nel visore sorgente
                    self.load_source(cx, &video.unwrap());
                } else if clicks > 1 {
                    self.use_item(cx, i, 0);
                } else {
                    self.drag = Some(Drag::Media(i));
                }
            }
            Hit::ItemAdd(i) => {
                self.pick = Some(i);
                self.use_item(cx, i, 0);
            }
            Hit::Tool(t) => self.tool = if self.tool == t { Tool::None } else { t },
            Hit::Slider(k, lo, hi) => {
                let r = self.hits.iter().rev().find(|(r, h)| r.contains(x, y) && matches!(h, Hit::Slider(..))).map(|h| h.0.inset_xy(6, 4)).unwrap_or_default();
                self.doc.snap();
                self.drag = Some(Drag::Slider(k, r, lo, hi));
                self.drag(cx, x, y);
            }
            Hit::Mode(b) => {
                self.stop(cx);
                self.pro = b;
                self.sheet = Sheet::None;
            }
            Hit::P(h) => self.pclick(cx, h, x, y, clicks, _m),
            Hit::Set(k, v) => {
                self.doc.snap();
                if self.pset_str(k, &v) || self.set(k, &v) {
                    self.fix();
                    self.save(cx.fs);
                }
            }
            Hit::Field(f) => {
                self.focus = Some(f);
                let v = match (f, self.sel) {
                    (1, Sel::Title(i)) => self.doc.titles[i].text.clone(),
                    (2, Sel::Title(i)) => self.doc.titles[i].sub.clone(),
                    (10.., _) => self.doc.trailer.as_ref().and_then(|t| t.fields.get((f - 10) as usize).cloned()).unwrap_or_default(),
                    _ => String::new(),
                };
                self.field = ui::TextField::new(&v);
                self.doc.snap();
            }
            Hit::Play => self.toggle(cx),
            Hit::Home => {
                self.head = 0;
                self.scroll = 0;
            }
            Hit::Ruler | Hit::Lane => {
                self.stop(cx);
                self.head = self.xt(x);
                if h == Hit::Lane {
                    self.sel = Sel::None;
                }
                self.drag = Some(Drag::Scrub);
            }
            Hit::Clip(i) => {
                self.stop(cx);
                self.sel = Sel::Clip(i);
                self.head = self.xt(x);
                if clicks > 1 {
                    self.tool = Tool::Info;
                }
                self.drag = Some(Drag::Clip(i, x, false));
            }
            Hit::Trim(i, end) => {
                if self.sel != Sel::Clip(i) {
                    return self.click(cx, Hit::Clip(i), x, y, clicks, _m);
                }
                self.doc.snap();
                let c = &self.doc.clips[i];
                self.drag = Some(Drag::Trim(i, end, x, if end { c.to } else { c.from }));
            }
            Hit::Cut(i) => {
                self.sel = Sel::Cut(i);
                self.tool = Tool::Info;
            }
            Hit::Over(i) | Hit::Title(i) | Hit::Sound(i) => {
                let (sel, kind, t) = match h {
                    Hit::Over(_) => (Sel::Over(i), 0, self.doc.abs(self.doc.overs[i].anchor, self.doc.overs[i].off)),
                    Hit::Title(_) => (Sel::Title(i), 1, self.doc.abs(self.doc.titles[i].anchor, self.doc.titles[i].off)),
                    _ => (Sel::Sound(i), 2, self.doc.abs(self.doc.sounds[i].anchor, self.doc.sounds[i].off)),
                };
                self.sel = sel;
                if self.doc.trailer.is_none() {
                    self.doc.snap();
                    self.drag = Some(Drag::Item(kind, i, x, t));
                    self.head = self.xt(x);
                } else {
                    self.head = t + 300;
                }
                self.tool = if kind == 2 { Tool::Volume } else { Tool::Info };
            }
            Hit::Music => {
                self.sel = Sel::Music;
                self.tool = Tool::Volume;
            }
            Hit::Zoom => {
                let r = self.hits.iter().rev().find(|(r, h)| r.contains(x, y) && *h == Hit::Zoom).map(|h| h.0.inset_xy(4, 4)).unwrap_or_default();
                let fit = ((self.tl.w - 40) as i64 * 1000 / self.doc.ms().max(1000) as i64).max(1) as i32;
                let v = ui::slider_value(r, x);
                self.zoom = if v < 20 { 0 } else { fit + (400 - fit).max(1) * v / 1000 };
            }
            Hit::Split => self.split(cx),
            Hit::Detach => self.detach(cx),
            Hit::AddTitle => _ = self.key(cx, Key::Char('t'), Mods { ctrl: true, ..Mods::default() }),
            Hit::Voice => {
                // niente microfono: la voce fuori campo si importa dalla scheda Audio
                self.tab = Tab::Audio;
                self.lib = Lib::Music;
                self.browse = true;
                cx.reqs.push(Req::Notify { app: AppKind::Moviola, title: "Voce fuori campo".into(), body: "Nessun microfono trovato: scegli una registrazione nella scheda Audio.".into() });
            }
            Hit::TTab(t) => self.ttab = t,
            Hit::Shot(i) => {
                self.sel = Sel::Clip(i);
                self.head = self.doc.starts()[i];
                self.browse = true;
            }
            Hit::Btn(b) => self.button(cx, b),
        }
    }

    fn button(&mut self, cx: &mut Ctx, b: u8) {
        match (&mut self.sheet, b) {
            (_, 98) => {}
            (Sheet::Exporting(_), 99) => {}
            (_, 0 | 99) => self.sheet = Sheet::None,
            (Sheet::New, 2) => self.create(cx, None),
            (Sheet::New, 3) => self.sheet = Sheet::Templates(0),
            (Sheet::Templates(t), 1) => {
                let t = *t;
                self.create(cx, Some(t));
            }
            (Sheet::Export(s, m, f, q), _) => match b {
                1 => {
                    let (_, w, h) = export::SIZES[*s];
                    let o = export::Options { w, h, fps: 25, quality: [55, 80, 94][*q as usize], mp4: *m, flac: *f, ..Default::default() };
                    self.sheet = Sheet::Exporting(alloc::boxed::Box::new(export::Exporter::new(&self.doc, o)));
                }
                10..=13 => *s = (b - 10) as usize,
                20 | 21 => *m = b == 21,
                30 | 31 => *f = b == 30,
                40..=42 => *q = b - 40,
                _ => {}
            },
            (Sheet::Done(Ok(id)), 1) => {
                cx.reqs.push(Req::Open(cx.fs.node(*id).parent));
                self.sheet = Sheet::None;
            }
            (_, 20) => {
                // ripristina il colore della clip
                if let Sel::Clip(i) = self.sel {
                    self.edit(cx, |d| d.clips[i].look = Default::default());
                }
            }
            _ => {}
        }
    }
}
