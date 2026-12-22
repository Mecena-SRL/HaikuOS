//! Musica, alla Apple Music con un po' di VLC. Libreria (aggiunti di recente, artisti,
//! album, brani, video, generi, compositori), playlist e playlist smart, ricerca; barra
//! con i comandi e il «display» al centro; pannelli Prossimi e Testo; In riproduzione a
//! tutta finestra con il visualizzatore; lettore video con sottotitoli SRT; mini player;
//! fogli Equalizzatore, Riproduzione (dissolvenza, senza pause, Sound Check, velocità,
//! timer, A-B), Converti e Nuova playlist smart. La logica sta in `suite::musica`: qui
//! solo il disegno e i comandi. Il suono vero (anche dei brani di esempio, sintetizzati)
//! lo fa `suite::musica::engine` sull'uscita comune della scrivania.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use suite::audio::Sink;
use suite::musica::engine::{self, Engine, Src};
use suite::musica::{cue_at, lrc, mmss, srt, summary, Cue, Group, Library, Options, Order, Playlist, Queue, Repeat, Rule, Smart, Song, SLEEPS, SPEEDS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Nav {
    Recent,
    Artists,
    Albums,
    Songs,
    Videos,
    Genres,
    Composers,
    /// Elenco delle playlist (vista stretta).
    Playlists,
    List(usize),
    Smart(usize),
    Search,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Full {
    None,
    Now,
    Video,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    None,
    Queue,
    Lyrics,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sheet {
    None,
    Eq,
    Options,
    Convert,
    Smart,
}

/// Cosa c'è sotto un punto della finestra (riempito mentre si disegna).
#[derive(Clone, PartialEq, Debug)]
enum Hit {
    Nav(Nav),
    NewList,
    Search,
    /// Comandi: 1 play, 2 succ., 3 prec., 4 casuale, 5 ripeti, 6 -10 s, 7 +10 s, 8 CC,
    /// 9 velocità (gira), 10 esci dal video/In riproduzione, 11 In riproduzione, 12 mini.
    Ctl(u8),
    Seek,
    Vol,
    Song(usize),
    Album(String),
    AlbumPlay(String),
    Group(String),
    PlayAll(bool),
    Love(usize),
    Back,
    Up(usize),
    UpRemove(usize),
    UpClear,
    Panel(Panel),
    Sheet(Sheet),
    Close,
    Absorb,
    EqBand(usize),
    EqPre,
    EqOn,
    Preset(usize),
    /// Righe del foglio Riproduzione: 0 dissolvenza, 1 senza pause, 2 Sound Check, 3 sottotitoli.
    OptToggle(u8),
    Fade,
    Speed(usize),
    Sleep(usize),
    Ab(u8),
    Fmt(usize),
    Convert,
    /// Foglio smart: 0 genere, 1 artista, 2 preferiti, 3 ascolti, 4 aggiunti (casella e valore).
    RuleOn(u8),
    RuleVal(u8),
    Order(usize),
    Limit(usize),
    Create,
    Rename,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Drag {
    None,
    Seek,
    Vol,
    Fade,
    EqBand(usize),
    EqPre,
    /// Brano preso da una riga (da lasciare su una playlist), con il punto di partenza.
    Song(usize, i32, i32),
    /// Elemento dei Prossimi da spostare.
    Up(usize, i32),
}

/// Bozza del foglio «Nuova playlist smart».
#[derive(Clone, Debug, Default)]
struct Draft {
    on: [bool; 5],
    genre: usize,
    artist: usize,
    plays: usize,
    days: usize,
    order: usize,
    limit: usize,
    /// Indice della smart che si sta modificando.
    edit: Option<usize>,
}

const PLAYS: [u32; 4] = [1, 3, 5, 10];

fn volte(n: u32) -> String {
    if n == 1 { "una volta".into() } else { format!("{n} volte") }
}
const DAYS: [u32; 4] = [7, 30, 90, 365];
const LIMITS: [usize; 4] = [0, 10, 25, 50];
const STORE: &str = ".libreria.musica";

/// Genere, compositore, anno e stile del sintetizzatore per gli album di esempio.
fn demo_meta(album: &str) -> (&'static str, &'static str, u32, u8) {
    match album {
        "Stagioni" => ("Classica", "Elena Sarti", 2024, 0),
        "Primavera" => ("Pop", "Luca Ferri", 2025, 1),
        "Notturni" => ("Jazz", "Marta Bellini", 2023, 0),
        "Pendolari" => ("Elettronica", "Luca Ferri", 2026, 2),
        _ => ("", "", 0, 1),
    }
}

fn hash(s: &str) -> u32 {
    s.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

/// File vero che prisma sa suonare o mostrare.
fn real_audio(k: &Kind) -> bool {
    matches!(k, Kind::Blob(b) if prisma::audio::sniff(b).is_some() || m4a_playable(b))
}

/// MP4/M4A di solo audio con un codec che il registro di sistema sa decodificare (AAC).
fn m4a_playable(b: &[u8]) -> bool {
    if b.get(4..8) != Some(b"ftyp") {
        return false;
    }
    prisma::container::demux(b).is_ok_and(|d| !d.tracks.iter().any(|t| t.video) && d.tracks.iter().any(|t| prisma::codec::can_decode(t.codec)))
}

fn is_video(k: &Kind) -> bool {
    matches!(k, Kind::Video { .. }) || k.is_real_video()
}

fn lh(fs: i32) -> i32 {
    fs * 5 / 4
}

fn white(a: u8) -> Color {
    rgba(0xFFFFFF, a)
}

pub struct Music {
    pub lib: Library,
    ids: Vec<Id>,
    sizes: BTreeMap<Id, u64>,
    gen: u32,
    dirty: bool,
    saved_ms: u32,
    pub nav: Nav,
    pub detail: Option<String>,
    query: ui::TextField,
    typing: bool,
    pub full: Full,
    pub panel: Panel,
    pub sheet: Sheet,
    /// Tinta della barra del titolo (In riproduzione e mini player), dal disegno.
    bar_tint: Option<Color>,
    pub mini: bool,
    pub side: bool,
    pub q: Queue<Id>,
    pub playing: bool,
    pub pos: u32,
    pub opt: Options,
    eng: Option<Engine<Id>>,
    audio: bool,
    claimed: bool,
    last_ms: u32,
    sleep_at: Option<u32>,
    gains: BTreeMap<Id, f32>,
    subs: (Option<Id>, Vec<Cue>),
    pub subs_on: bool,
    scroll: i32,
    content_h: i32,
    view: Rect,
    hits: Vec<(Rect, Hit)>,
    drag: Drag,
    mx: i32,
    my: i32,
    moved: bool,
    hud_until: u32,
    now: u32,
    sel: Option<usize>,
    page: Vec<usize>,
    /// File .m4a trovati ma con un codec che non si decodifica.
    aac: usize,
    covers: BTreeMap<(u32, i32), Bitmap>,
    tag_cover: BTreeMap<Id, Option<Bitmap>>,
    sheet_scroll: i32,
    draft: Draft,
    fmt: usize,
    conv: Option<usize>,
    naming: Option<ui::TextField>,
    ctx_song: Option<usize>,
    toast: Option<(String, u32)>,
    pending: Vec<String>,
    eq_graph: Rect,
    fade_r: Rect,
    sheet_h: i32,
    /// Barre del visualizzatore, che scendono piano.
    vis: Vec<f32>,
}

impl Music {
    pub fn new(fs: &Fs, file: Option<Id>) -> Music {
        let mut m = Music {
            lib: Library::new(),
            ids: Vec::new(),
            sizes: BTreeMap::new(),
            gen: u32::MAX,
            dirty: false,
            saved_ms: 0,
            nav: Nav::Albums,
            detail: None,
            query: ui::TextField::default(),
            typing: false,
            full: Full::None,
            panel: Panel::None,
            sheet: Sheet::None,
            bar_tint: None,
            mini: false,
            side: true,
            q: Queue::default(),
            playing: false,
            pos: 0,
            opt: Options::default(),
            eng: None,
            audio: false,
            claimed: false,
            last_ms: 0,
            sleep_at: None,
            gains: BTreeMap::new(),
            subs: (None, Vec::new()),
            subs_on: true,
            scroll: 0,
            content_h: 0,
            view: Rect::default(),
            hits: Vec::new(),
            drag: Drag::None,
            mx: -1,
            my: -1,
            moved: false,
            hud_until: 0,
            now: 0,
            sel: None,
            page: Vec::new(),
            aac: 0,
            covers: BTreeMap::new(),
            tag_cover: BTreeMap::new(),
            sheet_scroll: 0,
            draft: Draft::default(),
            fmt: 0,
            conv: None,
            naming: None,
            ctx_song: None,
            toast: None,
            pending: Vec::new(),
            eq_graph: Rect::default(),
            fade_r: Rect::default(),
            sheet_h: 0,
            vis: Vec::new(),
        };
        m.scan(fs);
        if let Some(f) = file {
            m.play_file(fs, f);
        }
        m
    }

    // ------------------------------------------------------------------ libreria

    fn store(fs: &Fs) -> Option<Id> {
        fs.lookup(fs.music, STORE)
    }

    /// Rilegge la libreria dai file: tag dei file veri, metadati dei brani di esempio;
    /// ascolti, preferiti e playlist restano (file nascosto nella cartella Musica).
    fn scan(&mut self, fs: &Fs) {
        if self.gen == fs.gen {
            return;
        }
        if self.gen == u32::MAX {
            let saved = Self::store(fs).and_then(|i| fs.text(i)).and_then(|t| Library::from_text(t).ok());
            let fresh = saved.is_none();
            if let Some(l) = saved {
                self.lib = l;
            }
            self.gen = fs.gen;
            self.rescan(fs);
            if fresh {
                self.seed_demo();
            }
            return;
        }
        self.gen = fs.gen;
        self.rescan(fs);
    }

    fn rescan(&mut self, fs: &Fs) {
        // .m4a con un codec che non si decodifica (ALAC, ecc.): si dice quanti sono, invece di tacere
        self.aac = fs.all_of(fs.home, |k| matches!(k, Kind::Blob(_))).iter().filter(|&&i| fs.node(i).name.to_ascii_lowercase().ends_with(".m4a") && !matches!(&fs.node(i).kind, Kind::Blob(b) if m4a_playable(b))).count();
        let ids = fs.all_of(fs.home, |k| matches!(k, Kind::Audio { .. } | Kind::Video { .. }) || real_audio(k) || k.is_real_video());
        let mut keep = Vec::new();
        for &id in &ids {
            let n = fs.node(id);
            if n.name.starts_with('.') {
                continue;
            }
            let path = fs.path(id);
            keep.push(path.clone());
            if self.lib.find(&path).is_some() && self.sizes.get(&id) == Some(&n.size) {
                continue;
            }
            self.sizes.insert(id, n.size);
            let mut s = Song::new(&path);
            s.added = n.mtime;
            match &n.kind {
                Kind::Audio { title, artist, album, secs, .. } => {
                    let (g, c, y, _) = demo_meta(album);
                    (s.title, s.artist, s.album, s.ms, s.track) = (title.clone(), artist.clone(), album.clone(), secs * 1000, 0);
                    (s.genre, s.composer, s.year) = (g.into(), c.into(), y);
                }
                Kind::Video { secs, .. } => (s.video, s.ms, s.artist) = (true, secs * 1000, "Filmati".into()),
                Kind::Blob(b) => s.read(b),
                _ => {}
            }
            self.lib.upsert(s);
            self.dirty = true;
        }
        let before = self.lib.songs.len();
        self.lib.retain(|p| keep.iter().any(|k| k == p));
        self.dirty |= before != self.lib.songs.len();
        self.ids = self.lib.songs.iter().map(|s| ids.iter().copied().find(|&i| fs.path(i) == s.path).unwrap_or(0)).collect();
    }

    /// Prima apertura con i file di esempio: un po' di vita (ascolti, preferiti, playlist).
    fn seed_demo(&mut self) {
        let now = self.lib.songs.iter().map(|s| s.added).max().unwrap_or(0);
        for s in self.lib.songs.iter_mut() {
            let h = hash(&s.title);
            if !s.video {
                s.plays = h % 23;
                s.last = if s.plays > 0 { now.saturating_sub(h % 9 * 1440 + h % 600) } else { 0 };
                s.loved = h % 3 == 0;
                s.stars = (h % 6) as u8;
            }
            // «Stagioni» d'esempio è un'edizione in due dischi
            if s.album == "Stagioni" {
                (s.disc, s.track) = if s.title == "Neve sul lago" { (2, 1) } else { (1, s.track) };
            }
        }
        let pick = |l: &Library, f: &dyn Fn(&Song) -> bool| l.music().into_iter().filter(|&i| f(&l.songs[i])).map(|i| l.songs[i].path.clone()).collect::<Vec<_>>();
        let sera = pick(&self.lib, &|s| matches!(s.genre.as_str(), "Jazz" | "Classica"));
        let via = pick(&self.lib, &|s| matches!(s.genre.as_str(), "Pop" | "Elettronica"));
        if !sera.is_empty() {
            self.lib.playlists.push(Playlist { name: "Sera tranquilla".into(), songs: sera });
            self.lib.playlists.push(Playlist { name: "In viaggio".into(), songs: via });
        }
        self.dirty = true;
    }

    fn save(&mut self, cx: &mut Ctx) {
        let t = self.lib.to_text().into_bytes();
        match Self::store(cx.fs) {
            Some(i) => cx.fs.write(i, t),
            None => {
                let (dir, now) = (cx.fs.music, cx.now_min);
                cx.fs.add(dir, STORE, Kind::Blob(t), 0, now);
            }
        }
        self.gen = cx.fs.gen;
        self.dirty = false;
    }

    fn id(&self, i: usize) -> Id {
        self.ids.get(i).copied().unwrap_or(0)
    }
    fn idx(&self, id: Id) -> Option<usize> {
        self.ids.iter().position(|&x| x == id)
    }
    fn song(&self, id: Id) -> Option<&Song> {
        self.idx(id).map(|i| &self.lib.songs[i])
    }
    pub fn current(&self) -> Option<Id> {
        self.q.current().copied()
    }
    fn dur(&self) -> u32 {
        self.current().and_then(|c| self.song(c)).map_or(0, |s| s.ms)
    }

    // ------------------------------------------------------------------ riproduzione

    /// Suona `list` (indici della libreria) da `start`.
    fn play_list(&mut self, cx: &mut Ctx, list: &[usize], start: usize) {
        if list.is_empty() {
            return;
        }
        let ids: Vec<Id> = list.iter().map(|&i| self.id(i)).collect();
        self.q.play(ids, start);
        self.start(cx);
        if self.current().and_then(|c| self.song(c)).is_some_and(|s| s.video) {
            (self.full, self.hud_until) = (Full::Video, 0);
        }
    }

    /// Apre un file da fuori (Finder, Centro di controllo).
    pub fn play_file(&mut self, fs: &Fs, f: Id) {
        self.scan(fs);
        let Some(i) = self.idx(f) else { return };
        let v = self.lib.songs[i].video;
        let list = if v { self.lib.videos() } else { self.lib.music() };
        let k = list.iter().position(|&x| x == i).unwrap_or(0);
        self.q.play(list.iter().map(|&x| self.id(x)).collect(), k);
        (self.pos, self.playing, self.sel) = (0, true, Some(i));
        self.eng = self.eng.take().map(|mut e| (e.stop(), e).1);
        if v {
            self.full = Full::Video;
            self.hud_until = 0;
        }
    }

    /// Fa partire il brano corrente da capo.
    fn start(&mut self, cx: &mut Ctx) {
        (self.pos, self.playing) = (0, true);
        if let Some(e) = &mut self.eng {
            e.stop();
        }
        self.load(cx);
        if let Some(c) = self.current() {
            self.counted(cx, c);
        }
    }

    fn counted(&mut self, cx: &mut Ctx, id: Id) {
        if let Some(i) = self.idx(id) {
            let p = self.lib.songs[i].path.clone();
            self.lib.played(&p, cx.now_min);
            self.dirty = true;
        }
    }

    fn rate(cx: &Ctx) -> u32 {
        if cx.media.out.live() { cx.media.out.rate() } else { 16000 }
    }

    fn src(&self, cx: &Ctx, id: Id, rate: u32) -> Option<Src> {
        match &cx.fs.get(id)?.kind {
            Kind::Audio { title, album, secs, .. } => Some(engine::demo(hash(title), *secs, demo_meta(album).3, rate)),
            Kind::Blob(b) => Src::open(b.to_vec()),
            _ => None,
        }
    }

    fn gain(&mut self, cx: &Ctx, id: Id) -> f32 {
        if !self.opt.sound_check {
            return 1.0;
        }
        if let Some(g) = self.gains.get(&id) {
            return *g;
        }
        let g = self.src(cx, id, 16000).map_or(1.0, |s| engine::sound_check(engine::loudness(s)));
        self.gains.insert(id, g);
        g
    }

    /// Carica il brano corrente nel motore alla posizione `pos` (se ha un suono).
    fn load(&mut self, cx: &mut Ctx) {
        let rate = Self::rate(cx);
        if self.eng.as_ref().is_none_or(|e| e.rate != rate) {
            self.eng = Some(Engine::new(rate));
        }
        let Some(c) = self.current() else { return };
        let g = self.gain(cx, c);
        let src = self.src(cx, c, rate);
        let e = self.eng.as_mut().unwrap();
        self.audio = src.is_some();
        match src {
            Some(s) => {
                e.play(c, s, g);
                if self.pos > 0 {
                    e.seek(self.pos);
                }
            }
            None => e.stop(),
        }
        if self.claimed {
            cx.media.out.claim(AppKind::Music);
        }
        self.load_subs(cx, c);
    }

    /// Sottotitoli o testo: file .srt o .lrc con lo stesso nome accanto al brano.
    fn load_subs(&mut self, cx: &Ctx, id: Id) {
        if self.subs.0 == Some(id) {
            return;
        }
        let n = cx.fs.node(id);
        let base = n.name.rsplit_once('.').map_or(n.name.as_str(), |x| x.0);
        let read = |ext: &str| {
            cx.fs.lookup(n.parent, &format!("{base}.{ext}")).and_then(|s| match &cx.fs.node(s).kind {
                Kind::Text(t) => Some(t.clone()),
                Kind::Blob(b) => Some(String::from_utf8_lossy(b).into_owned()),
                _ => None,
            })
        };
        // .srt per i video, .lrc (testo sincronizzato) per i brani
        let cues = read("srt").map(|t| srt(&t)).or_else(|| read("lrc").map(|t| lrc(&t)));
        self.subs = (Some(id), cues.unwrap_or_default());
    }

    pub fn seek(&mut self, cx: &mut Ctx, ms: u32) {
        self.pos = ms.min(self.dur());
        match &mut self.eng {
            Some(e) if self.audio => e.seek(self.pos),
            Some(_) if self.playing => self.load(cx),
            _ => {}
        }
        if self.claimed {
            cx.media.out.claim(AppKind::Music);
        }
    }

    fn toggle(&mut self, cx: &mut Ctx) {
        if self.current().is_none() {
            let l = if self.page.is_empty() { self.lib.music() } else { self.page.clone() };
            self.play_list(cx, &l, 0);
            return;
        }
        self.playing = !self.playing;
        if !self.playing {
            // il motore è avanti di quel che c'era nell'uscita: si torna al punto udito
            let p = self.pos;
            self.seek(cx, p);
        }
    }

    fn next(&mut self, cx: &mut Ctx) {
        if self.q.next(false).is_some() {
            self.start(cx);
        } else {
            (self.playing, self.pos) = (false, 0);
        }
    }

    fn prev(&mut self, cx: &mut Ctx) {
        if self.pos > 3000 {
            self.seek(cx, 0);
        } else if self.q.prev().is_some() {
            self.start(cx);
        }
    }

    /// Fine naturale del brano senza motore (video muti, brani senza suono).
    fn ended(&mut self, cx: &mut Ctx) {
        if core::mem::take(&mut self.opt.sleep_end) {
            (self.playing, self.pos) = (false, 0);
            return;
        }
        match self.q.next(true) {
            Some(_) => self.start(cx),
            None => {
                (self.playing, self.pos) = (false, 0);
                if self.full == Full::Video {
                    self.hud_until = u32::MAX;
                }
            }
        }
    }

    fn set_shuffle(&mut self, on: bool) {
        self.q.set_shuffle(on);
        if let Some(e) = &mut self.eng {
            e.unqueue();
        }
    }

    fn speed_step(&mut self, d: i32) {
        let i = SPEEDS.iter().position(|&s| s >= self.opt.speed).unwrap_or(2) as i32;
        self.opt.speed = SPEEDS[(i + d).clamp(0, SPEEDS.len() as i32 - 1) as usize];
    }

    fn set_sleep(&mut self, cx: &Ctx, k: usize) {
        self.opt.sleep_end = k == SLEEPS.len();
        self.opt.sleep = SLEEPS.get(k).copied().unwrap_or(0);
        self.sleep_at = (self.opt.sleep > 0).then(|| cx.now_ms.wrapping_add(self.opt.sleep * 60_000));
    }

    fn ab(&mut self) {
        self.opt.ab_mark(self.pos);
    }

    fn sync(&self, cx: &mut Ctx) {
        let cur = self.current();
        let s = cur.and_then(|c| self.song(c));
        let m = &mut cx.media;
        let changed = m.track != cur || m.playing != self.playing;
        m.track = cur;
        m.title = s.map(|s| s.title.clone()).unwrap_or_default();
        m.artist = s.map(|s| s.artist().to_string()).unwrap_or_default();
        m.playing = self.playing;
        m.pos = self.pos;
        m.dur = self.dur();
        if changed && self.playing {
            cx.reqs.push(Req::NowPlaying);
        }
    }

    fn toast(&mut self, cx: &Ctx, s: String) {
        self.toast = Some((s, cx.now_ms.wrapping_add(2500)));
    }

    // ------------------------------------------------------------------ copertine

    fn tag_cover(&mut self, fs: &Fs, id: Id) -> Option<&Bitmap> {
        if !self.tag_cover.contains_key(&id) {
            let b = match fs.get(id).map(|n| &n.kind) {
                Some(Kind::Blob(b)) if !is_video(&Kind::Blob(Vec::new())) => prisma::audio::tags(b).cover.and_then(|c| prisma::image::decode(&c).ok()).map(|i| {
                    let b = Bitmap { w: i.w as i32, h: i.h as i32, px: i.px };
                    let k = b.w.min(b.h);
                    b.downscale(k.min(600), k.min(600))
                }),
                _ => None,
            };
            self.tag_cover.insert(id, b);
        }
        self.tag_cover[&id].as_ref()
    }

    /// Copertina disegnata per un album senza immagine: due colori e un motivo dal nome.
    fn gen_cover(name: &str, n: i32) -> Bitmap {
        const PAL: [(u32, u32); 8] = [
            (0xF2994A, 0xEB5757),
            (0x2D9CDB, 0x56CCF2),
            (0x6A3093, 0xA044FF),
            (0x11998E, 0x38EF7D),
            (0x232526, 0x414345),
            (0xFF5F6D, 0xFFC371),
            (0x1D2B64, 0xF8CDDA),
            (0x0F2027, 0x2C5364),
        ];
        let h = hash(name);
        let (a, b) = PAL[(h % 8) as usize];
        let mut bm = Bitmap::new(n, n, rgb(a));
        {
            let mut p = Painter::new(&mut bm.px, n, n, n as usize, 256, None);
            let r = Rect::new(0, 0, n, n);
            p.rrect_grad(r, 0, rgb(a), rgb(b));
            let k = |v: i32| v * n / 100;
            match (h >> 4) % 4 {
                0 => {
                    for i in 0..5 {
                        p.ring(k(70), k(70), k(14 + i * 13), k(3).max(1), white(60 - i as u8 * 9));
                    }
                }
                1 => {
                    p.circle(k(50), k(58), k(22), white(200));
                    p.fill(Rect::new(0, k(66), n, n - k(66)), rgba(0x000000, 70));
                    for i in 0..4 {
                        p.fill(Rect::new(k(10 + i * 6), k(72 + i * 6), k(80 - i * 12), k(2).max(1)), white(90));
                    }
                }
                2 => {
                    for i in 0..9 {
                        p.line(-k(20) + k(i * 16), n + k(5), k(i * 16) + k(20), -k(5), k(4).max(1) * 16, white(40 + (i % 3) as u8 * 20));
                    }
                }
                _ => {
                    for y in 0..5 {
                        for x in 0..5 {
                            let rad = k(3 + ((x + y + h as i32) % 3) * 3);
                            p.circle(k(14 + x * 18), k(14 + y * 18), rad, white(110));
                        }
                    }
                }
            }
            p.rrect_grad(Rect::new(0, k(60), n, n - k(60)), 0, rgba(0, 0), rgba(0, 60));
        }
        bm
    }

    /// Copertina del brano `id` in `r`: quella vera nei tag, il fotogramma del video, o
    /// quella disegnata per l'album.
    fn cover(&mut self, p: &mut Painter, cx: &mut Ctx, id: Id, r: Rect, rad: i32) {
        let d = p.dev(r);
        let px = d.w.max(d.h).clamp(4, 1200);
        let fs = &*cx.fs;
        if fs.get(id).is_some_and(|n| is_video(&n.kind)) {
            p.image(cx.thumbs.get(fs, id, d.w, d.h), r, rad);
            return;
        }
        let key = (id as u32 | 0x8000_0000, px);
        if !self.covers.contains_key(&key) {
            let real = self.tag_cover(fs, id).map(|b| b.downscale(px, px));
            let album = self.song(id).map(|s| s.album().to_string()).unwrap_or_default();
            if self.covers.len() > 300 {
                self.covers.clear();
            }
            let b = real.unwrap_or_else(|| self.gen_album(&album, px));
            self.covers.insert(key, b);
        }
        p.image(&self.covers[&key], r, rad);
    }

    fn gen_album(&mut self, album: &str, px: i32) -> Bitmap {
        let key = (hash(album) & 0x7FFF_FFFF, px);
        self.covers.entry(key).or_insert_with(|| Self::gen_cover(album, px)).clone()
    }

    /// Copertina di un gruppo: quella del primo brano.
    fn group_cover(&mut self, p: &mut Painter, cx: &mut Ctx, g: &Group, r: Rect, rad: i32) {
        let id = g.songs.first().map(|&i| self.id(i)).unwrap_or(0);
        self.cover(p, cx, id, r, rad);
    }

    /// Colore medio di una copertina (sfondo di In riproduzione).
    fn tint(&mut self, cx: &mut Ctx, id: Id) -> Color {
        let mut b = Bitmap::new(4, 4, 0);
        {
            let mut p = Painter::new(&mut b.px, 4, 4, 4, 256, None);
            self.cover(&mut p, cx, id, Rect::new(0, 0, 4, 4), 0);
        }
        let (mut r, mut g, mut bl) = (0, 0, 0);
        for c in &b.px {
            (r, g, bl) = (r + (c >> 16 & 255), g + (c >> 8 & 255), bl + (c & 255));
        }
        rgb((r / 16) << 16 | (g / 16) << 8 | bl / 16)
    }

    // ------------------------------------------------------------------ disegno: pezzi

    fn hit(&mut self, r: Rect, h: Hit) {
        self.hits.push((r, h));
    }

    fn hot(&self, r: Rect) -> bool {
        r.contains(self.mx, self.my)
    }

    fn sym_btn(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, s: Sym, c: Color, h: Hit) {
        if self.hot(r) {
            p.rrect(r, 6, cx.th.hover);
        }
        let k = r.h * 56 / 100;
        draw_sym(p, cx.icons, s, r.centered(k, k), c);
        self.hit(r, h);
    }

    /// Pulsante pieno in accento con simbolo ed etichetta (Riproduci, Casuale).
    fn pill(&mut self, p: &mut Painter, cx: &mut Ctx, x: i32, y: i32, s: Sym, label: &str, h: Hit) -> i32 {
        let th = *cx.th;
        let w = p.text_w_ex(th.fs, label, Face::Ui, Weight::Medium) + th.fs * 3;
        let r = Rect::new(x, y, w.max(th.fs * 8), th.row_h + 4);
        p.rrect(r, 8, if self.hot(r) { mix(th.accent, rgb(0), 30) } else { th.accent });
        let k = th.fs;
        let tw = p.text_w_ex(th.fs, label, Face::Ui, Weight::Medium);
        let x0 = r.x + (r.w - tw - k - 6) / 2;
        draw_sym(p, cx.icons, s, Rect::new(x0, r.cy() - k / 2, k, k), rgb(0xFFFFFF));
        p.text_ex(x0 + k + 6, r.y + (r.h - lh(th.fs)) / 2, th.fs, label, rgb(0xFFFFFF), Face::Ui, Weight::Medium);
        self.hit(r, h);
        r.w
    }

    fn chip(&mut self, p: &mut Painter, th: &Theme, r: Rect, label: &str, on: bool, h: Hit) {
        p.rrect(r, r.h / 2, if on { th.accent } else if self.hot(r) { th.hover } else { th.sel_soft });
        p.text_center(r, th.fs_small, label, if on { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
        self.hit(r, h);
    }

    /// Stato vuoto: simbolo, titolo e spiegazione al centro.
    fn empty(p: &mut Painter, cx: &mut Ctx, r: Rect, s: Sym, title: &str, body: &str) {
        let th = cx.th;
        let k = (th.fs * 4).min(r.h / 3).max(14);
        let h = k + 12 + lh(th.fs_title) + 6 + lh(th.fs_small);
        let y = r.y + (r.h - h) / 2;
        draw_sym(p, cx.icons, s, Rect::new(r.cx() - k / 2, y, k, k), th.text3);
        p.text_center(Rect::new(r.x, y + k + 12, r.w, lh(th.fs_title)), th.fs_title, title, th.text, Weight::Bold);
        p.text_center(Rect::new(r.x + 16, y + k + 18 + lh(th.fs_title), r.w - 32, lh(th.fs_small)), th.fs_small, body, th.text2, Weight::Regular);
    }

    /// Titolo grande della pagina; ritorna la y sotto.
    fn heading(p: &mut Painter, th: &Theme, x: i32, y: i32, t: &str, sub: &str, w: i32) -> i32 {
        let fs = th.fs * 2;
        p.text_ex(x, y, fs, t, th.text, Face::Ui, Weight::Bold);
        let _ = w;
        let mut y = y + lh(fs) + 2;
        if !sub.is_empty() {
            p.text_fit(x, y, th.fs_small, sub, th.text2, w, Weight::Regular);
            y += lh(th.fs_small);
        }
        y + th.u * 2
    }

    // ------------------------------------------------------------------ barra

    fn compact(&self, w: i32) -> bool {
        w < 720
    }

    /// Display al centro della barra: copertina, titolo, artista — album, avanzamento.
    fn lcd(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        p.rrect(r, 7, if th.dark { white(16) } else { rgba(0, 9) });
        p.stroke(r, 7, 1, th.sep);
        let Some(c) = self.current() else {
            let k = r.h * 6 / 10;
            draw_app(p, cx.icons, AppIcon::Music, r.centered(k, k));
            return;
        };
        let art = Rect::new(r.x, r.y, r.h, r.h);
        self.cover(p, cx, c, art, 6);
        self.hit(art, Hit::Ctl(11));
        let s = self.song(c).cloned().unwrap_or_default();
        let tx = Rect::new(art.r() + 10, r.y, r.w - art.w - 20, r.h);
        let fs = th.fs_small;
        let y0 = r.y + (r.h - 2 * lh(fs) - 4) / 2;
        p.text_center(Rect::new(tx.x, y0, tx.w, lh(fs)), fs, &s.title, th.text, Weight::Medium);
        let sub = if s.album.is_empty() { s.artist().to_string() } else { format!("{} — {}", s.artist(), s.album) };
        p.text_center(Rect::new(tx.x, y0 + lh(fs), tx.w, lh(fs)), fs, &sub, th.text2, Weight::Regular);
        // avanzamento sottile sul bordo basso, con i tempi quando ci si passa sopra
        let bar = Rect::new(tx.x, r.b() - 4, tx.w, 3);
        let dur = self.dur().max(1);
        p.rrect(bar, 1, th.sel_soft);
        p.rrect(Rect::new(bar.x, bar.y, (bar.w as i64 * self.pos as i64 / dur as i64) as i32, 3), 1, th.text2);
        if self.hot(r) {
            let t = mmss(self.pos);
            p.text(r.x + r.h + 4, y0, th.fs_small * 9 / 10, &t, th.text3);
            let e = format!("-{}", mmss(dur.saturating_sub(self.pos)));
            let w = p.text_w(th.fs_small * 9 / 10, &e);
            p.text(r.r() - w - 4, y0, th.fs_small * 9 / 10, &e, th.text3);
        }
        self.hit(Rect::new(bar.x, bar.y - 4, bar.w, 10), Hit::Seek);
        if let Some((a, b)) = self.opt.a.zip(self.opt.b) {
            for t in [a, b] {
                p.fill(Rect::new(bar.x + (bar.w as i64 * t as i64 / dur as i64) as i32, bar.y - 2, 1, 6), th.accent);
            }
        }
    }

    // ------------------------------------------------------------------ barra laterale

    fn sidebar_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        let x = r.x + 10;
        let w = r.w - 20;
        let mut y = r.y + 6;
        let sf = Rect::new(x, y, w, th.row_h + 2);
        ui::search_field(p, cx.icons, sf, &self.query.text, self.typing, "Cerca", &th);
        self.hit(sf, Hit::Search);
        y += sf.h + th.u * 2;
        let item = |m: &mut Music, p: &mut Painter, cx: &mut Ctx, y: &mut i32, s: Sym, label: &str, n: Nav| {
            let ir = Rect::new(x, *y, w, th.row_h);
            let on = m.nav == n && m.full == Full::None;
            if !on && m.hot(ir) {
                p.rrect(ir, 6, th.hover);
            }
            // trascinando un brano, la playlist sotto il puntatore si accende
            let drop = matches!(m.drag, Drag::Song(..)) && matches!(n, Nav::List(_)) && m.hot(ir);
            ui::sidebar_item(p, cx.icons, ir, s, label, on || drop, &th);
            m.hit(ir, Hit::Nav(n));
            *y += th.row_h;
        };
        ui::sidebar_header(p, x + 4, y, "Libreria", &th);
        y += lh(th.fs_small) + 4;
        for (s, l, n) in [
            (Sym::Clock, "Aggiunti di recente", Nav::Recent),
            (Sym::Mic, "Artisti", Nav::Artists),
            (Sym::Album, "Album", Nav::Albums),
            (Sym::Music, "Brani", Nav::Songs),
            (Sym::Film, "Video", Nav::Videos),
            (Sym::Genres, "Generi", Nav::Genres),
            (Sym::Score, "Compositori", Nav::Composers),
        ] {
            item(self, p, cx, &mut y, s, l, n);
        }
        y += th.u * 2;
        let hr = Rect::new(x, y - 2, w, lh(th.fs_small) + 4);
        ui::sidebar_header(p, x + 4, y, "Playlist", &th);
        if self.hot(hr.inset_xy(-10, 0)) || self.lib.playlists.is_empty() {
            let b = Rect::new(hr.r() - hr.h, hr.y, hr.h, hr.h);
            self.sym_btn(p, cx, b, Sym::Plus, th.text2, Hit::NewList);
        }
        y += lh(th.fs_small) + 4;
        for i in 0..self.lib.smart.len() {
            let n = self.lib.smart[i].name.clone();
            item(self, p, cx, &mut y, Sym::Gear, &n, Nav::Smart(i));
        }
        for i in 0..self.lib.playlists.len() {
            let n = self.lib.playlists[i].name.clone();
            item(self, p, cx, &mut y, Sym::Playlist, &n, Nav::List(i));
        }
    }

    /// Schede al posto della barra laterale nella finestra stretta.
    fn chips(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) -> i32 {
        let th = *cx.th;
        let h = th.row_h;
        let mut x = r.x + 8;
        let y = r.y + 6;
        let items = [("Recenti", Nav::Recent), ("Artisti", Nav::Artists), ("Album", Nav::Albums), ("Brani", Nav::Songs), ("Video", Nav::Videos), ("Playlist", Nav::Playlists)];
        for (l, n) in items {
            let w = p.text_w_ex(th.fs_small, l, Face::Ui, Weight::Medium) + th.fs * 3 / 2;
            if x + w > r.r() - h - 8 {
                break;
            }
            let on = self.nav == n || (n == Nav::Playlists && matches!(self.nav, Nav::List(_) | Nav::Smart(_)));
            self.chip(p, &th, Rect::new(x, y, w, h), l, on, Hit::Nav(n));
            x += w + 6;
        }
        let sr = Rect::new(r.r() - h - 6, y, h, h);
        self.sym_btn(p, cx, sr, Sym::Search, if self.nav == Nav::Search { th.accent } else { th.text2 }, Hit::Search);
        h + 12
    }

    // ------------------------------------------------------------------ pagine

    /// Griglia di album; ritorna la y sotto.
    fn album_grid(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, y: i32, groups: &[Group]) -> i32 {
        let th = *cx.th;
        let gap = if r.w < 500 { 12 } else { 22 };
        let min = if r.w < 500 { 96 } else { 150 };
        let cols = ((r.w + gap) / (min + gap)).max(2);
        let cw = (r.w - gap * (cols - 1)) / cols;
        let ch = cw + 8 + lh(th.fs) + lh(th.fs_small) + gap;
        for (i, g) in groups.iter().enumerate() {
            let x = r.x + (i as i32 % cols) * (cw + gap);
            let yy = y + (i as i32 / cols) * ch;
            if yy > self.view.b() || yy + ch < self.view.y {
                continue;
            }
            let a = Rect::new(x, yy, cw, cw);
            p.shadow(a, 8, 10, 4, rgba(0, if th.dark { 90 } else { 40 }));
            self.group_cover(p, cx, g, a, 8);
            if self.hot(a) {
                p.rrect(a, 8, rgba(0, 40));
                let k = (cw / 5).clamp(22, 36);
                let pb = Rect::new(a.x + 10, a.b() - k - 10, k, k);
                p.circle(pb.cx(), pb.cy(), k / 2, if self.hot(pb) { th.accent } else { rgba(0, 120) });
                draw_sym(p, cx.icons, Sym::Play, pb.centered(k * 4 / 10, k * 4 / 10).offset(1, 0), rgb(0xFFFFFF));
                self.hit(a, Hit::Album(g.name.clone()));
                self.hit(pb, Hit::AlbumPlay(g.name.clone()));
            } else {
                self.hit(a, Hit::Album(g.name.clone()));
            }
            p.text_fit(x, a.b() + 8, th.fs, &g.name, th.text, cw, Weight::Medium);
            p.text_fit(x, a.b() + 8 + lh(th.fs), th.fs_small, &g.artist, th.text2, cw, Weight::Regular);
        }
        y + ((groups.len() as i32 + cols - 1) / cols) * ch
    }

    /// Tabella di brani. `cols`: 0 brani (tutte le colonne), 1 album (numero), 2 playlist.
    fn table(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, y: i32, list: &[usize], mode: u8) -> i32 {
        let th = *cx.th;
        let rh = th.row_h + if r.w < 500 { 2 } else { 8 };
        let narrow = r.w < 620;
        let mut y = y;
        // colonne: (etichetta, x relativo, larghezza)
        let fixed_dur = th.fs * 4;
        let flex = r.w - fixed_dur - th.fs * 2 - 16;
        let col = |k: u8| -> (i32, i32) {
            match (mode, narrow, k) {
                (1, _, 0) => (th.fs * 2 + 8, flex - th.fs * 2 - 8),
                (_, true, 0) => (rh + 4, flex * 60 / 100 - rh - 4),
                (_, true, 1) => (flex * 60 / 100 + 8, flex * 40 / 100 - 8),
                (_, false, 0) => (rh + 4, flex * 34 / 100 - rh - 4),
                (_, false, 1) => (flex * 34 / 100 + 8, flex * 24 / 100 - 8),
                (_, false, 2) => (flex * 58 / 100 + 8, flex * 26 / 100 - 8),
                (_, false, 3) => (flex * 84 / 100 + 8, flex * 16 / 100 - 8),
                _ => (0, 0),
            }
        };
        let ncol: u8 = if mode == 1 { 1 } else if narrow { 2 } else { 4 };
        let heads = ["Titolo", "Artista", "Album", "Genere"];
        if mode != 1 {
            for k in 0..ncol {
                let (x, _) = col(k);
                p.text_ex(r.x + x, y + 4, th.fs_small, heads[k as usize], th.text2, Face::Ui, Weight::Medium);
            }
            let dw = p.text_w(th.fs_small, "Durata");
            p.text_ex(r.r() - dw - 8, y + 4, th.fs_small, "Durata", th.text2, Face::Ui, Weight::Medium);
            y += lh(th.fs_small) + 10;
            p.fill(Rect::new(r.x, y - 3, r.w, 1), th.sep);
        }
        let cur = self.current();
        for (n, &i) in list.iter().enumerate() {
            let row = Rect::new(r.x - 6, y, r.w + 12, rh);
            y += rh;
            if row.b() < self.view.y || row.y > self.view.b() {
                self.hit(row, Hit::Song(i));
                continue;
            }
            let s = self.lib.songs[i].clone();
            let id = self.id(i);
            let sel = self.sel == Some(i);
            if sel {
                p.rrect(row, 6, th.accent);
            } else if self.hot(row) && self.sheet == Sheet::None {
                p.rrect(row, 6, th.hover);
            } else if mode != 1 && n % 2 == 1 {
                p.rrect(row, 6, if th.dark { white(7) } else { rgba(0, 7) });
            } else if mode == 1 && n > 0 {
                p.fill(Rect::new(r.x + th.fs * 2 + 8, row.y, r.w - th.fs * 2 - 8, 1), th.sep);
            }
            let playing = cur == Some(id);
            let fg = if sel { rgb(0xFFFFFF) } else if playing { th.accent } else { th.text };
            let fg2 = if sel { white(210) } else { th.text2 };
            let ty = row.y + (rh - lh(th.fs)) / 2;
            if mode == 1 {
                let t = if playing { String::new() } else { format!("{}", if s.track > 0 { s.track as usize } else { n + 1 }) };
                p.text(r.x + 2, ty, th.fs, &t, fg2);
                if playing {
                    self.bars(p, Rect::new(r.x, row.y + rh / 4, th.fs, rh / 2), fg);
                }
            } else {
                let art = Rect::new(r.x, row.y + 4, rh - 8, rh - 8);
                self.cover(p, cx, id, art, 3);
                if playing {
                    p.rrect(art, 3, rgba(0, 120));
                    self.bars(p, art.inset(art.w / 5), rgb(0xFFFFFF));
                }
            }
            for k in 0..ncol {
                let (x, w) = col(k);
                let t = match k {
                    0 => s.title.as_str(),
                    1 if mode == 1 => "",
                    1 => s.artist(),
                    2 => s.album(),
                    _ => s.genre.as_str(),
                };
                p.text_fit(r.x + x, ty, th.fs, t, if k == 0 { fg } else { fg2 }, w - if k == 0 { th.fs + 8 } else { 0 }, if k == 0 { Weight::Medium } else { Weight::Regular });
            }
            // cuore: pieno se amato, vuoto al passaggio
            let (hx, _) = col(1);
            let hr = Rect::new(r.x + hx - th.fs - 14, row.y + (rh - th.fs) / 2, th.fs, th.fs);
            let hr = if mode == 1 { Rect::new(r.r() - fixed_dur - th.fs - 8, hr.y, th.fs, th.fs) } else { hr };
            if s.loved || self.hot(row) {
                draw_sym(p, cx.icons, if s.loved { Sym::HeartFull } else { Sym::Heart }, hr, if sel { rgb(0xFFFFFF) } else if s.loved { th.red } else { th.text3 });
                self.hit(hr.inset(-4), Hit::Love(i));
            }
            let d = mmss(s.ms);
            let dw = p.text_w(th.fs, &d);
            p.text(r.r() - dw - 8, ty, th.fs, &d, fg2);
            self.hits.insert(self.hits.len().saturating_sub(if s.loved || self.hot(row) { 1 } else { 0 }), (row, Hit::Song(i)));
        }
        y
    }

    /// Tre barrette che ballano (brano in riproduzione) dal visualizzatore vero.
    fn bars(&self, p: &mut Painter, r: Rect, c: Color) {
        let b = self.eng.as_ref().filter(|_| self.playing && self.audio).map(|e| e.bands(3)).unwrap_or_else(|| vec![0.4, 0.7, 0.5]);
        for k in 0..3 {
            let v = if self.playing && !self.audio { (sin1024((self.pos / 3) as i32 + k * 300).abs() as f32) / 1024.0 } else { b[k as usize] };
            let h = ((r.h as f32 * (0.2 + 0.8 * v)) as i32).clamp(2, r.h);
            let w = (r.w / 3 - 1).max(1);
            p.rrect(Rect::new(r.x + k * (r.w / 3), r.b() - h, w, h), 1, c);
        }
    }

    fn page(&mut self, p: &mut Painter, cx: &mut Ctx, body: Rect) {
        let th = *cx.th;
        let pad = if body.w < 500 { th.u * 2 } else { th.u * 3 };
        let r = Rect::new(body.x + pad, body.y, body.w - 2 * pad, body.h);
        let mut y = body.y + pad - self.scroll;
        let l = &self.lib;
        self.page.clear();
        match self.nav {
            Nav::Recent | Nav::Albums if self.detail.is_some() => y = self.album_page(p, cx, r, y),
            Nav::Recent | Nav::Albums => {
                let g = if self.nav == Nav::Recent { l.recent() } else { l.albums() };
                let t = if self.nav == Nav::Recent { "Aggiunti di recente" } else { "Album" };
                y = Self::heading(p, &th, r.x, y, t, &format!("{} album", g.len()), r.w);
                if g.is_empty() {
                    Self::empty(p, cx, body, Sym::Album, "Nessun album", "Copia brani nella cartella Musica: compaiono qui.");
                }
                self.page = g.iter().flat_map(|x| x.songs.iter().copied()).collect();
                y = self.album_grid(p, cx, r, y, &g);
            }
            Nav::Songs => {
                let v = l.music();
                let mut sub = summary(v.len(), v.iter().map(|&i| l.songs[i].ms as u64).sum());
                if self.aac > 0 {
                    sub += &format!(" · {} file .m4a con un codec non supportato (non AAC)", self.aac);
                }
                y = Self::heading(p, &th, r.x, y, "Brani", &sub, r.w);
                if v.is_empty() {
                    Self::empty(p, cx, body, Sym::Music, "Nessun brano", "I file audio della cartella Inizio compaiono qui.");
                }
                self.page = v.clone();
                y = self.table(p, cx, r, y, &v, 0);
            }
            Nav::Videos => y = self.videos_page(p, cx, r, y),
            Nav::Artists | Nav::Genres | Nav::Composers => y = self.split_page(p, cx, body, pad),
            Nav::Playlists => {
                y = Self::heading(p, &th, r.x, y, "Playlist", "", r.w);
                let rh = th.row_h + 6;
                let n = self.lib.smart.len() + self.lib.playlists.len();
                for k in 0..n {
                    let (nav, s, name) = if k < self.lib.smart.len() { (Nav::Smart(k), Sym::Gear, self.lib.smart[k].name.clone()) } else { (Nav::List(k - self.lib.smart.len()), Sym::Playlist, self.lib.playlists[k - self.lib.smart.len()].name.clone()) };
                    let row = Rect::new(r.x - 6, y, r.w + 12, rh);
                    if self.hot(row) {
                        p.rrect(row, 6, th.hover);
                    }
                    let ic = Rect::new(r.x, y + 3, rh - 6, rh - 6);
                    p.rrect_grad(ic, 5, if s == Sym::Gear { rgb(0x8E54E9) } else { rgb(0xFF5E62) }, if s == Sym::Gear { rgb(0x4776E6) } else { rgb(0xFF9966) });
                    draw_sym(p, cx.icons, s, ic.inset(ic.w / 4), rgb(0xFFFFFF));
                    p.text_fit(ic.r() + 10, y + (rh - lh(th.fs)) / 2, th.fs, &name, th.text, r.w - rh, Weight::Medium);
                    self.hit(row, Hit::Nav(nav));
                    y += rh;
                }
                let nr = Rect::new(r.x, y + 8, r.w.min(th.fs * 14), th.row_h);
                self.chip(p, &th, nr, "+ Nuova playlist", false, Hit::NewList);
                y = nr.b() + 8;
            }
            Nav::List(_) | Nav::Smart(_) => y = self.playlist_page(p, cx, r, y),
            Nav::Search => y = self.search_page(p, cx, body, r, y),
        }
        self.content_h = y + self.scroll - body.y + pad;
    }

    fn album_page(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, y: i32) -> i32 {
        let th = *cx.th;
        let name = self.detail.clone().unwrap_or_default();
        let Some(g) = self.lib.albums().into_iter().find(|g| g.name == name) else {
            self.detail = None;
            return y;
        };
        let back = Rect::new(r.x - 4, y - th.u, th.row_h * 4, th.row_h);
        if self.hot(back) {
            p.rrect(back, 6, th.hover);
        }
        draw_sym(p, cx.icons, Sym::Back, Rect::new(back.x + 4, back.cy() - th.fs / 2, th.fs, th.fs), th.accent);
        p.text(back.x + th.fs + 10, back.y + (back.h - lh(th.fs)) / 2, th.fs, if self.nav == Nav::Recent { "Recenti" } else { "Album" }, th.accent);
        self.hit(back, Hit::Back);
        let y = y + th.row_h + th.u;
        let small = r.w < 520;
        let k = if small { (lh(th.fs_title) * 2 + lh(th.fs_small) + 6).max(56).min(r.w / 3) } else { (r.w * 28 / 100).clamp(140, 270) };
        let art = Rect::new(r.x, y, k, k);
        p.shadow(art, 10, 18, 8, rgba(0, if th.dark { 120 } else { 60 }));
        self.group_cover(p, cx, &g, art, 10);
        let x = art.r() + th.u * 3;
        // stretto ma largo abbastanza: i due pulsanti a destra, sulla riga della copertina
        let pw = |p: &mut Painter, l: &str| (p.text_w_ex(th.fs, l, Face::Ui, Weight::Medium) + th.fs * 3).max(th.fs * 8);
        let side = small && r.w >= 400;
        let pills = if side { pw(p, "Riproduci") + pw(p, "Casuale") + 10 } else { 0 };
        let w = r.r() - x - if side { pills + 12 } else { 0 };
        let s0 = g.songs.first().map(|&i| self.lib.songs[i].clone()).unwrap_or_default();
        let big = if small { th.fs_title } else { th.fs * 2 };
        let mut ty = art.b() - lh(big) - lh(th.fs_title) - lh(th.fs_small) - th.row_h - 26;
        if small {
            ty = y;
        }
        p.text_fit(x, ty, big, &g.name, th.text, w, Weight::Bold);
        ty += lh(big) + 2;
        p.text_fit(x, ty, th.fs_title, &g.artist, th.accent, w, Weight::Medium);
        ty += lh(th.fs_title) + 4;
        let info = [s0.genre.to_uppercase(), if g.year > 0 { g.year.to_string() } else { String::new() }].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        p.text_fit(x, ty, th.fs_small, &info, th.text2, w, Weight::Medium);
        ty += lh(th.fs_small) + 14;
        let (px, py) = if side { (r.r() - pills, art.cy() - (th.row_h + 4) / 2) } else { (x, ty) };
        let bw = self.pill(p, cx, px, py, Sym::Play, "Riproduci", Hit::PlayAll(false));
        self.pill(p, cx, px + bw + 10, py, Sym::Shuffle, "Casuale", Hit::PlayAll(true));
        if side {
            ty = art.b() - th.row_h - 4;
        }
        self.page = g.songs.clone();
        let mut y = art.b().max(ty + th.row_h + 4) + th.u * 3;
        // più dischi: un'intestazione «Disco N» per ciascuno
        let mut discs: Vec<u32> = g.songs.iter().map(|&i| self.lib.songs[i].disc).collect();
        discs.dedup();
        if discs.len() > 1 {
            for d in discs {
                p.text_b(r.x, y + 8, th.fs, &format!("Disco {}", d.max(1)), th.text2);
                let part: Vec<usize> = g.songs.iter().copied().filter(|&i| self.lib.songs[i].disc == d).collect();
                y = self.table(p, cx, r, y + lh(th.fs) + 12, &part, 1) + th.u * 2;
            }
        } else {
            y = self.table(p, cx, r, y, &g.songs, 1);
        }
        p.text(r.x, y + 14, th.fs_small, &summary(g.songs.len(), g.ms(&self.lib)), th.text2);
        y + 14 + lh(th.fs_small)
    }

    fn videos_page(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, y: i32) -> i32 {
        let th = *cx.th;
        let v = self.lib.videos();
        let y = Self::heading(p, &th, r.x, y, "Video", &format!("{} video", v.len()), r.w);
        if v.is_empty() {
            Self::empty(p, cx, self.view, Sym::Film, "Nessun video", "I filmati MP4, MKV, WebM e AVI della cartella Inizio compaiono qui.");
        }
        self.page = v.clone();
        let gap = if r.w < 500 { 10 } else { 20 };
        let cols = ((r.w + gap) / ((if r.w < 500 { 130 } else { 220 }) + gap)).max(2);
        let cw = (r.w - gap * (cols - 1)) / cols;
        let chh = cw * 9 / 16;
        let ch = chh + 8 + lh(th.fs) + lh(th.fs_small) + gap;
        let cur = self.current();
        for (n, &i) in v.iter().enumerate() {
            let x = r.x + (n as i32 % cols) * (cw + gap);
            let yy = y + (n as i32 / cols) * ch;
            let a = Rect::new(x, yy, cw, chh);
            let id = self.id(i);
            p.shadow(a, 8, 10, 4, rgba(0, 50));
            p.image(cx.thumbs.get(cx.fs, id, p.dev(a).w, p.dev(a).h), a, 8);
            let s = self.lib.songs[i].clone();
            let d = mmss(s.ms);
            let dw = p.text_w(th.fs_small, &d) + 10;
            let br = Rect::new(a.r() - dw - 6, a.b() - lh(th.fs_small) - 8, dw, lh(th.fs_small) + 2);
            p.rrect(br, br.h / 2, rgba(0, 150));
            p.text_center(br, th.fs_small, &d, rgb(0xFFFFFF), Weight::Medium);
            if self.hot(a) || cur == Some(id) {
                let k = (cw / 6).clamp(24, 44);
                p.circle(a.cx(), a.cy(), k / 2, rgba(0, 120));
                draw_sym(p, cx.icons, Sym::Play, Rect::new(a.cx() - k / 5 + 1, a.cy() - k / 5, k * 2 / 5, k * 2 / 5), rgb(0xFFFFFF));
            }
            p.text_fit(x, a.b() + 8, th.fs, &s.title, if cur == Some(id) { th.accent } else { th.text }, cw, Weight::Medium);
            let kind = cx.fs.get(id).and_then(|n| if let Kind::Blob(b) = &n.kind { prisma::probe::probe(b).map(|i| format!("{} · {}×{}", i.format.to_uppercase(), i.w, i.h)) } else { None });
            p.text_fit(x, a.b() + 8 + lh(th.fs), th.fs_small, &kind.unwrap_or_else(|| "Video di esempio".into()), th.text2, cw, Weight::Regular);
            self.hit(a, Hit::Song(i));
        }
        y + ((v.len() as i32 + cols - 1) / cols) * ch
    }

    /// Artisti, generi, compositori: elenco a sinistra, contenuto a destra.
    fn split_page(&mut self, p: &mut Painter, cx: &mut Ctx, body: Rect, pad: i32) -> i32 {
        let th = *cx.th;
        let groups = match self.nav {
            Nav::Artists => self.lib.artists(),
            Nav::Genres => self.lib.genres(),
            _ => self.lib.composers(),
        };
        let (title, sym) = match self.nav {
            Nav::Artists => ("Artisti", Sym::Mic),
            Nav::Genres => ("Generi", Sym::Genres),
            _ => ("Compositori", Sym::Score),
        };
        if groups.is_empty() {
            Self::empty(p, cx, body, sym, &format!("Nessun elemento in {title}"), "Compaiono quando i brani hanno queste informazioni.");
            return body.y;
        }
        let narrow = body.w < 560;
        if self.detail.as_ref().is_none_or(|d| !groups.iter().any(|g| &g.name == d)) && !narrow {
            self.detail = groups.first().map(|g| g.name.clone());
        }
        let lw = if narrow { body.w } else { (body.w * 28 / 100).clamp(180, 260) };
        let show_list = !narrow || self.detail.is_none();
        let mut y_end = body.y;
        if show_list {
            let lr = Rect::new(body.x, body.y, lw, body.h);
            let rh = th.row_h + if narrow { 6 } else { 12 };
            let mut y = lr.y + 8 - if narrow { self.scroll } else { 0 };
            if narrow {
                y = Self::heading(p, &th, lr.x + pad, y + pad - 8, title, "", lr.w);
            }
            for g in &groups {
                let row = Rect::new(lr.x + 8, y, lr.w - 16, rh);
                y += rh;
                if row.b() < body.y || row.y > body.b() {
                    continue;
                }
                let on = self.detail.as_ref() == Some(&g.name);
                if on {
                    p.rrect(row, 6, th.accent);
                } else if self.hot(row) {
                    p.rrect(row, 6, th.hover);
                }
                let a = Rect::new(row.x + 6, row.y + 4, rh - 8, rh - 8);
                match self.nav {
                    Nav::Artists => {
                        self.group_cover(p, cx, g, a, a.w / 2);
                    }
                    _ => {
                        let c = Self::gen_cover(&g.name, 8).px[36];
                        p.rrect_grad(a, a.w / 2, c, mix(c, rgb(0), 80));
                        draw_sym(p, cx.icons, sym, a.inset(a.w / 4), rgb(0xFFFFFF));
                    }
                }
                p.text_fit(a.r() + 10, row.y + (rh - lh(th.fs)) / 2, th.fs, &g.name, if on { rgb(0xFFFFFF) } else { th.text }, row.r() - a.r() - 16, Weight::Medium);
                self.hit(row, Hit::Group(g.name.clone()));
            }
            y_end = y;
            if !narrow {
                p.fill(Rect::new(lr.r(), body.y, 1, body.h), th.sep);
            }
        }
        if narrow && self.detail.is_none() {
            return y_end + self.scroll;
        }
        let Some(g) = groups.iter().find(|g| Some(&g.name) == self.detail.as_ref()).cloned() else { return y_end };
        let rx = if narrow { body.x } else { body.x + lw + 1 };
        let rr = Rect::new(rx + pad, body.y, body.r() - rx - 2 * pad, body.h);
        let old = p.clip_to(Rect::new(rx + 1, body.y, body.r() - rx - 1, body.h));
        let mut y = body.y + pad - self.scroll;
        if narrow {
            let back = Rect::new(rr.x - 4, y - th.u, th.row_h * 4, th.row_h);
            draw_sym(p, cx.icons, Sym::Back, Rect::new(back.x + 4, back.cy() - th.fs / 2, th.fs, th.fs), th.accent);
            p.text(back.x + th.fs + 10, back.y + (back.h - lh(th.fs)) / 2, th.fs, title, th.accent);
            self.hit(back, Hit::Back);
            y += th.row_h;
        }
        let total = g.ms(&self.lib);
        y = Self::heading(p, &th, rr.x, y, &g.name, &summary(g.songs.len(), total), rr.w);
        let bw = self.pill(p, cx, rr.x, y - th.u, Sym::Play, "Riproduci", Hit::PlayAll(false));
        self.pill(p, cx, rr.x + bw + 10, y - th.u, Sym::Shuffle, "Casuale", Hit::PlayAll(true));
        y += th.row_h + th.u * 2;
        self.page = g.songs.clone();
        if self.nav == Nav::Composers {
            y = self.table(p, cx, rr, y, &g.songs, 2);
        } else {
            // album dell'artista o del genere, ognuno con i suoi brani
            let albums: Vec<Group> = self.lib.albums().into_iter().filter(|a| a.songs.iter().any(|i| g.songs.contains(i))).collect();
            for a in albums {
                let songs: Vec<usize> = a.songs.iter().copied().filter(|i| g.songs.contains(i)).collect();
                let k = if rr.w < 500 { 64 } else { 120 };
                let art = Rect::new(rr.x, y, k, k);
                p.shadow(art, 6, 10, 4, rgba(0, 40));
                self.group_cover(p, cx, &a, art, 6);
                self.hit(art, Hit::Album(a.name.clone()));
                let x = art.r() + th.u * 2;
                p.text_fit(x, y, th.fs_title, &a.name, th.text, rr.r() - x, Weight::Bold);
                let info = format!("{}{}", if self.nav == Nav::Genres { a.artist.clone() } else { self.lib.songs[songs[0]].genre.clone() }, if a.year > 0 { format!(" · {}", a.year) } else { String::new() });
                p.text_fit(x, y + lh(th.fs_title) + 2, th.fs_small, &info, th.text2, rr.r() - x, Weight::Regular);
                let ty = y + lh(th.fs_title) + lh(th.fs_small) + 10;
                let yy = self.table(p, cx, Rect::new(x, 0, rr.r() - x, 0), ty, &songs, 1);
                y = yy.max(art.b()) + th.u * 3;
            }
        }
        p.restore(old);
        y + self.scroll
    }

    fn playlist_page(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, y: i32) -> i32 {
        let th = *cx.th;
        let (name, list, smart, desc) = match self.nav {
            Nav::List(k) if k < self.lib.playlists.len() => {
                let pl = &self.lib.playlists[k];
                (pl.name.clone(), self.lib.playlist_songs(pl), false, "Playlist".to_string())
            }
            Nav::Smart(k) if k < self.lib.smart.len() => {
                let sm = &self.lib.smart[k];
                let rules: Vec<String> = sm.rules.iter().map(rule_text).collect();
                (sm.name.clone(), self.lib.smart_songs(sm, self.now), true, format!("Playlist smart · {}", rules.join(if sm.all { ", " } else { " o " })))
            }
            _ => {
                self.nav = Nav::Songs;
                return y;
            }
        };
        let small = r.w < 520;
        let k = if small { 96 } else { (r.w * 24 / 100).clamp(140, 220) };
        let art = Rect::new(r.x, y, k, k);
        p.shadow(art, 10, 18, 8, rgba(0, 60));
        // copertina: mosaico di quattro album, o l'ingranaggio della smart
        let ids: Vec<Id> = {
            let mut seen: Vec<String> = Vec::new();
            list.iter().filter(|&&i| (!seen.contains(&self.lib.songs[i].album)).then(|| seen.push(self.lib.songs[i].album.clone())).is_some()).map(|&i| self.id(i)).take(4).collect()
        };
        if smart || ids.is_empty() {
            p.rrect_grad(art, 10, if smart { rgb(0x8E54E9) } else { rgb(0xFF5E62) }, if smart { rgb(0x4776E6) } else { rgb(0xFF9966) });
            draw_sym(p, cx.icons, if smart { Sym::Gear } else { Sym::Playlist }, art.inset(k * 3 / 10), white(230));
        } else if ids.len() == 1 {
            self.cover(p, cx, ids[0], art, 10);
        } else {
            // con due o tre album le copertine si ripetono in diagonale
            let old = p.clip_to(art);
            for n in 0..4 {
                let id = ids[if n < ids.len() { n } else { (3 - n) % ids.len() }];
                let q = Rect::new(art.x + (n as i32 % 2) * k / 2, art.y + (n as i32 / 2) * k / 2, k / 2, k / 2);
                self.cover(p, cx, id, q, 0);
            }
            p.restore(old);
            p.stroke(art, 10, 1, th.sep);
        }
        let x = art.r() + th.u * 3;
        let w = r.r() - x;
        let big = if small { th.fs_title } else { th.fs * 2 };
        let mut ty = if small { y } else { art.b() - lh(big) - lh(th.fs_small) * 2 - th.row_h - 28 };
        if let Some(f) = &self.naming {
            let fr = Rect::new(x - 4, ty - 2, w.min(th.fs * 24), lh(big) + 4);
            f.draw(p, fr, true, &th);
        } else {
            p.text_fit(x, ty, big, &name, th.text, w, Weight::Bold);
            if !smart {
                self.hit(Rect::new(x, ty, w, lh(big)), Hit::Rename);
            }
        }
        ty += lh(big) + 4;
        p.text_fit(x, ty, th.fs_small, &desc, th.text2, w, Weight::Regular);
        ty += lh(th.fs_small);
        let total: u64 = list.iter().map(|&i| self.lib.songs[i].ms as u64).sum();
        p.text_fit(x, ty, th.fs_small, &summary(list.len(), total), th.text2, w, Weight::Regular);
        ty += lh(th.fs_small) + 14;
        let bw = self.pill(p, cx, x, ty, Sym::Play, "Riproduci", Hit::PlayAll(false));
        let bw2 = self.pill(p, cx, x + bw + 10, ty, Sym::Shuffle, "Casuale", Hit::PlayAll(true));
        if smart && !small {
            let er = Rect::new(x + bw + bw2 + 20, ty, th.row_h + 4, th.row_h + 4);
            p.rrect(er, 8, th.sel_soft);
            self.sym_btn(p, cx, er, Sym::Gear, th.text, Hit::Sheet(Sheet::Smart));
        }
        self.page = list.clone();
        let y = art.b() + th.u * 3;
        if list.is_empty() {
            let er = Rect::new(r.x, y, r.w, (self.view.b() - y).max(th.fs * 10));
            let (t, b) = if smart { ("Nessun brano", "Nessun brano soddisfa le regole, per ora.") } else { ("Playlist vuota", "Trascina qui i brani dalla libreria, o usa il clic destro su un brano.") };
            Self::empty(p, cx, er, Sym::Playlist, t, b);
            return er.b();
        }
        self.table(p, cx, r, y, &list, 2)
    }

    fn search_page(&mut self, p: &mut Painter, cx: &mut Ctx, body: Rect, r: Rect, y: i32) -> i32 {
        let th = *cx.th;
        let q = self.query.text.clone();
        let mut y = y;
        if self.compact(body.w + 400) || body.w < 560 {
            // nella finestra stretta il campo sta nella pagina
            let f = Rect::new(r.x, y, r.w, th.row_h + 4);
            ui::search_field(p, cx.icons, f, &q, self.typing, "Artisti, brani, album…", &th);
            self.hit(f, Hit::Search);
            y += f.h + th.u * 2;
        }
        if q.trim().is_empty() {
            Self::empty(p, cx, Rect::new(body.x, y, body.w, body.b() - y), Sym::Search, "Cerca nella libreria", "Scrivi il nome di un brano, di un artista o di un album.");
            return y;
        }
        let found = self.lib.search(&q);
        y = Self::heading(p, &th, r.x, y, &format!("Risultati per «{q}»"), "", r.w);
        if found.is_empty() {
            Self::empty(p, cx, Rect::new(body.x, y, body.w, (body.b() - y).max(th.fs * 8)), Sym::Search, "Nessun risultato", "Prova con un'altra parola.");
            return y;
        }
        let albums: Vec<Group> = self.lib.albums().into_iter().filter(|g| g.songs.iter().any(|i| found.contains(i))).take(6).collect();
        if !albums.is_empty() {
            p.text_ex(r.x, y, th.fs_title, "Album", th.text, Face::Ui, Weight::Bold);
            y += lh(th.fs_title) + th.u;
            y = self.album_grid(p, cx, r, y, &albums);
        }
        p.text_ex(r.x, y, th.fs_title, "Brani", th.text, Face::Ui, Weight::Bold);
        y += lh(th.fs_title) + th.u;
        self.page = found.clone();
        self.table(p, cx, r, y, &found, 2)
    }

    // ------------------------------------------------------------------ pannelli

    fn panel_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x242426) } else { rgb(0xFAFAFB) });
        p.fill(Rect::new(r.x, r.y, 1, r.h), th.sep);
        let seg = Rect::new(r.x + 16, r.y + 12, r.w - 32, th.row_h);
        ui::segmented_text(p, seg, &["Testo", "Prossimi"], if self.panel == Panel::Queue { 1 } else { 0 }, &th);
        self.hit(ui::seg_rect(seg, 2, 0), Hit::Panel(Panel::Lyrics));
        self.hit(ui::seg_rect(seg, 2, 1), Hit::Panel(Panel::Queue));
        let body = Rect::new(r.x + 1, seg.b() + 12, r.w - 1, r.b() - seg.b() - 12);
        let old = p.clip_to(body);
        if self.panel == Panel::Queue {
            self.queue_draw(p, cx, body);
        } else {
            self.lyrics_draw(p, cx, body, false);
        }
        p.restore(old);
    }

    fn queue_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        let x = r.x + 16;
        let w = r.w - 32;
        let mut y = r.y;
        let rh = th.row_h + 14;
        // brano corrente in testa, con casuale e ripeti come in Sequoia
        if let Some(c) = self.current() {
            p.text_ex(x, y, th.fs_small, "IN RIPRODUZIONE", th.text2, Face::Ui, Weight::Medium);
            y += lh(th.fs_small) + 6;
            self.queue_row(p, cx, Rect::new(x - 6, y, w + 12, rh), c, None);
            y += rh + th.u;
        }
        let bh = th.row_h;
        let b1 = Rect::new(x, y, (w - 8) / 2, bh);
        let b2 = Rect::new(b1.r() + 8, y, (w - 8) / 2, bh);
        for (b, s, on, id, l) in [(b1, Sym::Shuffle, self.q.shuffle, 4u8, "Casuale"), (b2, if self.q.repeat == Repeat::One { Sym::RepeatOne } else { Sym::Repeat }, self.q.repeat != Repeat::Off, 5, "Ripeti")] {
            p.rrect(b, 7, if on { fade(th.accent, 40) } else { th.sel_soft });
            let k = th.fs;
            let tw = p.text_w(th.fs_small, l);
            let x0 = b.x + (b.w - tw - k - 6) / 2;
            draw_sym(p, cx.icons, s, Rect::new(x0, b.cy() - k / 2, k, k), if on { th.accent } else { th.text });
            p.text(x0 + k + 6, b.y + (b.h - lh(th.fs_small)) / 2, th.fs_small, l, if on { th.accent } else { th.text });
            self.hit(b, Hit::Ctl(id));
        }
        y += bh + th.u * 2;
        let up: Vec<Id> = self.q.upcoming().to_vec();
        p.text_ex(x, y, th.fs_small, "PROSSIMI", th.text2, Face::Ui, Weight::Medium);
        if !up.is_empty() {
            let cl = "Cancella";
            let cw = p.text_w(th.fs_small, cl);
            let cr = Rect::new(x + w - cw, y - 2, cw, lh(th.fs_small) + 4);
            p.text(cr.x, y, th.fs_small, cl, th.accent);
            self.hit(cr, Hit::UpClear);
        }
        y += lh(th.fs_small) + 6;
        if up.is_empty() {
            p.text_fit(x, y + 8, th.fs_small, "Nessun brano in coda. Clic destro su un brano: «Riproduci dopo».", th.text3, w, Weight::Regular);
            return;
        }
        for (k, id) in up.iter().enumerate() {
            let row = Rect::new(x - 6, y, w + 12, rh);
            if row.y > r.b() {
                break;
            }
            // segno di dove cade l'elemento trascinato
            if let Drag::Up(from, _) = self.drag {
                if from != k && self.hot(row) {
                    p.fill(Rect::new(row.x, if from < k { row.b() - 1 } else { row.y }, row.w, 2), th.accent);
                }
            }
            self.queue_row(p, cx, row, *id, Some(k));
            y += rh;
        }
    }

    fn queue_row(&mut self, p: &mut Painter, cx: &mut Ctx, row: Rect, id: Id, k: Option<usize>) {
        let th = *cx.th;
        let dragged = matches!(self.drag, Drag::Up(f, _) if Some(f) == k);
        if self.hot(row) || dragged {
            p.rrect(row, 6, th.hover);
        }
        let a = Rect::new(row.x + 6, row.y + 5, row.h - 10, row.h - 10);
        self.cover(p, cx, id, a, 4);
        let s = self.song(id).cloned().unwrap_or_default();
        let tx = a.r() + 10;
        let tw = row.r() - tx - if k.is_some() { th.fs + 16 } else { 8 };
        let ty = row.y + (row.h - lh(th.fs) - lh(th.fs_small)) / 2;
        p.text_fit(tx, ty, th.fs, &s.title, if k.is_none() { th.accent } else { th.text }, tw, Weight::Medium);
        p.text_fit(tx, ty + lh(th.fs), th.fs_small, s.artist(), th.text2, tw, Weight::Regular);
        if let Some(k) = k {
            if self.hot(row) {
                let x = Rect::new(row.r() - th.fs - 10, row.cy() - th.fs / 2, th.fs, th.fs);
                draw_sym(p, cx.icons, Sym::Close, x, th.text2);
                self.hit(row, Hit::Up(k));
                self.hit(x.inset(-4), Hit::UpRemove(k));
            } else {
                let d = mmss(s.ms);
                let w = p.text_w(th.fs_small, &d);
                p.text(row.r() - w - 8, row.y + (row.h - lh(th.fs_small)) / 2, th.fs_small, &d, th.text3);
                self.hit(row, Hit::Up(k));
            }
        }
    }

    /// Testo del brano: i sottotitoli dei video scorrono con quello attivo in evidenza;
    /// per i brani un segnaposto curato (i testi non sono ancora nei file).
    fn lyrics_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, dark: bool) {
        let th = *cx.th;
        let (c1, c2) = if dark { (white(240), white(110)) } else { (th.text, th.text3) };
        let Some(c) = self.current() else {
            Self::empty(p, cx, r, Sym::Lyrics, "Nessun brano", "Il testo compare qui mentre ascolti.");
            return;
        };
        self.load_subs(cx, c);
        if self.subs.1.is_empty() {
            let k = th.fs * 3;
            let y = r.y + r.h / 3 - k;
            draw_sym(p, cx.icons, Sym::Lyrics, Rect::new(r.cx() - k / 2, y, k, k), c2);
            let s = self.song(c).cloned().unwrap_or_default();
            p.text_center(Rect::new(r.x + 8, y + k + 12, r.w - 16, lh(th.fs_title)), th.fs_title, "Testo non disponibile", c1, Weight::Bold);
            p.text_center(Rect::new(r.x + 8, y + k + 16 + lh(th.fs_title), r.w - 16, lh(th.fs_small)), th.fs_small, &format!("per «{}»", s.title), c2, Weight::Regular);
            p.text_center(Rect::new(r.x + 8, y + k + 18 + lh(th.fs_title) + lh(th.fs_small), r.w - 16, lh(th.fs_small)), th.fs_small, "Basta un file .lrc (o .srt) con lo stesso nome.", c2, Weight::Regular);
            return;
        }
        // righe grandi e in grassetto come in Musica; quelle non attive più tenui
        let fs = (r.w / 14).clamp(th.fs + 2, th.fs * 2 + 4);
        // a capo invece di troncare (il grassetto è più largo: si misura con un margine)
        let cues: Vec<(bool, Vec<String>)> = self.subs.1.iter().map(|q| (q.from <= self.pos && self.pos < q.to, q.text.lines().flat_map(|l| ui::wrap(p, l, fs, (r.w - 32) * 9 / 10)).collect())).collect();
        let cur = self.subs.1.iter().position(|q| q.to > self.pos).unwrap_or(cues.len());
        let mut y = r.y + r.h / 3 - cues[..cur].iter().map(|c| c.1.len() as i32 * lh(fs) + th.u).sum::<i32>();
        // solo righe intere: niente mezze parole tagliate in cima
        for (on, ls) in cues {
            for l in ls {
                if y >= r.y && y + lh(fs) <= r.b() {
                    p.text_fit(r.x + 16, y, fs, &l, if on { c1 } else { c2 }, r.w - 32, Weight::Bold);
                }
                y += lh(fs);
            }
            y += th.u;
        }
    }

    // ------------------------------------------------------------------ a tutta finestra

    /// In riproduzione: copertina grande, comandi, visualizzatore e testo su un fondo
    /// preso dai colori della copertina.
    fn now_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        let Some(c) = self.current() else {
            self.full = Full::None;
            return;
        };
        let t = self.tint(cx, c);
        p.rrect_grad(r, 0, mix(t, rgb(0x101014), 120), mix(t, rgb(0x050507), 215));
        self.bar_tint = Some(mix(t, rgb(0x101014), 120));
        self.hit(r, Hit::Absorb);
        let s = self.song(c).cloned().unwrap_or_default();
        let cl = Rect::new(r.x + 12, r.y + 10, th.row_h + 4, th.row_h + 4);
        p.rrect(cl, cl.h / 2, white(if self.hot(cl) { 50 } else { 25 }));
        draw_sym(p, cx.icons, Sym::ChevronDown, cl.centered(th.fs, th.fs), white(230));
        self.hit(cl, Hit::Ctl(10));
        // senza testo la copertina va al centro, non resta a sinistra accanto al vuoto
        let wide = r.w >= 640;
        let lyrics = wide && !self.subs.1.is_empty();
        let (left, right) = if lyrics { (Rect::new(r.x, r.y, r.w * 48 / 100, r.h), Rect::new(r.x + r.w * 48 / 100, r.y, r.w * 52 / 100, r.h)) } else { (r, Rect::default()) };
        let b = th.row_h + 10;
        let ctl_h = 22 + lh(th.fs_title) + lh(th.fs) + th.u * 3 + 10 + lh(th.fs_small) + b + 14 + 16;
        let k = if wide { (left.w - th.u * 12).min(left.h - ctl_h - th.u * 6).max(60) } else { (r.h - 24).min(r.w * 2 / 5) };
        let art = if wide { Rect::new(left.x + (left.w - k) / 2, left.y + (left.h - k - ctl_h) / 2 + th.u, k, k) } else { Rect::new(r.x + 16 + cl.w, r.y + (r.h - k) / 2, k, k) };
        p.shadow(art, 12, 30, 14, rgba(0, 160));
        self.cover(p, cx, c, art, 12);
        // colonna dei comandi: sotto la copertina (largo) o accanto (stretto)
        let col = if wide { Rect::new(art.x, art.b() + 22, art.w, ctl_h) } else { Rect::new(art.r() + 16, art.y, r.r() - art.r() - 32, art.h) };
        let mut y = col.y;
        if wide && !lyrics {
            let big = th.fs_title * 3 / 2;
            let tr = Rect::new(r.x + 16, y - th.u * 2, r.w - 32, lh(big));
            p.text_center(tr, big, &s.title, white(245), Weight::Bold);
            y += lh(big) - th.u * 2;
            p.text_center(Rect::new(r.x + 16, y, r.w - 32, lh(th.fs)), th.fs, &format!("{} — {}", s.artist(), s.album()), white(160), Weight::Regular);
        } else {
            p.text_fit(col.x, y, th.fs_title, &s.title, white(245), col.w, Weight::Bold);
            y += lh(th.fs_title);
            p.text_fit(col.x, y, th.fs, &format!("{} — {}", s.artist(), s.album()), white(160), col.w, Weight::Regular);
        }
        y += lh(th.fs) + th.u * 2;
        let dur = self.dur().max(1);
        let bar = Rect::new(col.x, y, col.w, 6);
        p.rrect(Rect::new(bar.x, bar.y + 1, bar.w, 4), 2, white(50));
        p.rrect(Rect::new(bar.x, bar.y + 1, (bar.w as i64 * self.pos as i64 / dur as i64) as i32, 4), 2, white(220));
        self.hit(bar.inset(-6), Hit::Seek);
        y += 10;
        p.text(col.x, y, th.fs_small, &mmss(self.pos), white(150));
        let e = format!("-{}", mmss(dur.saturating_sub(self.pos)));
        let ew = p.text_w(th.fs_small, &e);
        p.text(col.r() - ew, y, th.fs_small, &e, white(150));
        y += lh(th.fs_small) + th.u;
        let cxm = col.cx();
        let rep = if self.q.repeat == Repeat::One { Sym::RepeatOne } else { Sym::Repeat };
        let items = [(Sym::Shuffle, -2, 4u8, self.q.shuffle), (Sym::Prev, -1, 3, false), (if self.playing { Sym::Pause } else { Sym::Play }, 0, 1, false), (Sym::Next, 1, 2, false), (rep, 2, 5, self.q.repeat != Repeat::Off)];
        let step = (col.w / 5).min(b + 18);
        for (sy, k, id, on) in items {
            let sz = if id == 1 { b + 8 } else { b };
            let br = Rect::new(cxm + k * step - sz / 2, y, sz, sz);
            if self.hot(br) {
                p.circle(br.cx(), br.cy(), sz / 2, white(30));
            }
            let kk = if id == 1 { sz * 55 / 100 } else if id >= 4 { sz * 38 / 100 } else { sz * 48 / 100 };
            draw_sym(p, cx.icons, sy, br.centered(kk, kk), if on { th.accent } else if id >= 4 { white(170) } else { white(240) });
            self.hit(br, Hit::Ctl(id));
        }
        y += b + 14;
        if y + 16 < col.b() + 20 || wide {
            let vr = Rect::new(col.x + 24, y, col.w - 48, 16);
            draw_sym(p, cx.icons, Sym::Volume, Rect::new(col.x, y, 14, 14), white(150));
            p.rrect(Rect::new(vr.x, vr.cy() - 2, vr.w, 4), 2, white(50));
            p.rrect(Rect::new(vr.x, vr.cy() - 2, vr.w * cx.media.volume / 1000, 4), 2, white(200));
            p.circle(vr.x + vr.w * cx.media.volume / 1000, vr.cy(), 6, white(255));
            self.hit(vr.inset(-4), Hit::Vol);
        }
        if !lyrics {
            return;
        }
        // visualizzatore dai campioni veri e testo
        let pad = th.u * 4;
        let vz = Rect::new(right.x + pad, right.y + pad + th.u * 2, right.w - 2 * pad, right.h * 30 / 100);
        self.visualiser(p, vz, t);
        let lr = Rect::new(right.x + pad / 2, vz.b() + th.u * 3, right.w - pad, right.b() - vz.b() - th.u * 4);
        let old = p.clip_to(lr);
        self.lyrics_draw(p, cx, lr, true);
        p.restore(old);
    }

    /// Spettro a barre dal motore (campioni veri); senza suono, barre basse e ferme.
    fn visualiser(&mut self, p: &mut Painter, r: Rect, tint: Color) {
        let n = (r.w / 14).clamp(8, 48) as usize;
        let b = self.eng.as_ref().filter(|_| self.audio && self.playing).map(|e| e.bands(n)).unwrap_or_else(|| vec![0.05; n]);
        // sale subito, scende piano
        self.vis.resize(n, 0.0);
        for (o, v) in self.vis.iter_mut().zip(&b) {
            *o = v.max(*o * 0.8);
        }
        let bw = r.w / n as i32;
        let accent = mix(tint, rgb(0xFFFFFF), 150);
        for (i, v) in self.vis.iter().enumerate() {
            let v = if self.playing { *v } else { v * 0.3 };
            let h = ((r.h as f32 * v) as i32).max(4);
            let x = r.x + i as i32 * bw;
            p.rrect_grad(Rect::new(x + 2, r.b() - h, bw - 4, h), (bw - 4) / 2, accent, fade(accent, 90));
        }
        p.fill(Rect::new(r.x, r.b() + 6, r.w, 1), white(30));
    }

    /// Lettore video: fotogramma alla posizione del suono (A/V insieme), sottotitoli,
    /// comandi che compaiono al movimento del mouse.
    fn video_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(0));
        self.hit(r, Hit::Ctl(1));
        let Some(c) = self.current() else { return };
        let (aw, ah) = aspect(cx.fs, c);
        let (aw, ah) = if aw <= 0 || ah <= 0 { (16, 9) } else { (aw, ah) };
        let k = (r.w * 1024 / aw).min(r.h * 1024 / ah);
        let (w, h) = (aw * k / 1024, ah * k / 1024);
        let vr = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h);
        let d = p.dev(vr);
        let t = match cx.fs.node(c).kind {
            Kind::Video { cap, .. } if cap > 0 => (self.pos / 200) as i32 * 16,
            Kind::Video { .. } => ((self.pos / 125) % 64) as i32 * 16,
            _ => (self.pos / 40) as i32,
        };
        p.image(cx.thumbs.frame(cx.fs, c, d.w.min(1280), d.h.min(720), t), vr, 0);
        let hud = !self.playing || self.now < self.hud_until;
        // sottotitoli: bianco su ombra, sopra la barra se c'è
        if self.subs_on {
            if let Some(q) = cue_at(&self.subs.1, self.pos) {
                let fs = (vr.h / 16).clamp(th.fs, th.fs * 2);
                let lines: Vec<&str> = q.text.lines().collect();
                let mut y = vr.b().min(r.b() - if hud { th.row_h * 3 + 20 } else { 8 }) - lines.len() as i32 * lh(fs) - fs / 2;
                for l in lines {
                    let w = p.text_w_ex(fs, l, Face::Ui, Weight::Medium);
                    let x = r.cx() - w / 2;
                    p.rrect(Rect::new(x - 8, y - 1, w + 16, lh(fs) + 2), 4, rgba(0, 140));
                    p.text_ex(x, y, fs, l, rgb(0xFFFFFF), Face::Ui, Weight::Medium);
                    y += lh(fs) + 2;
                }
            }
        }
        if !hud {
            return;
        }
        let s = self.song(c).cloned().unwrap_or_default();
        // in alto: indietro alla libreria e titolo
        p.rrect_grad(Rect::new(r.x, r.y, r.w, th.row_h * 2 + 10), 0, rgba(0, 150), rgba(0, 0));
        let back = Rect::new(r.x + 12, r.y + 10, th.row_h + 4, th.row_h + 4);
        p.rrect(back, back.h / 2, white(if self.hot(back) { 60 } else { 35 }));
        draw_sym(p, cx.icons, Sym::Back, back.centered(th.fs, th.fs), white(240));
        self.hit(back, Hit::Ctl(10));
        p.text_fit(back.r() + 12, back.y + (back.h - lh(th.fs)) / 2, th.fs, &s.title, white(235), r.w - back.w - 40, Weight::Medium);
        // barra in basso, vetro scuro
        let bw = (r.w - 24).min(720);
        let bh = th.row_h * 2 + 18;
        let bar = Rect::new(r.cx() - bw / 2, r.b() - bh - 12, bw, bh);
        p.frost(bar, 14, rgba(0x1C1C1E, 180));
        p.stroke(bar, 14, 1, white(30));
        self.hit(bar, Hit::Absorb);
        let b = th.row_h + 2;
        let y = bar.y + 6;
        let mid = bar.cx();
        for (sy, dx, id, sz) in [(Sym::Back10, -b - 10, 6u8, b), (if self.playing { Sym::Pause } else { Sym::Play }, 0, 1, b + 4), (Sym::Fwd10, b + 10, 7, b)] {
            let br = Rect::new(mid + dx - sz / 2, y, sz, sz);
            if self.hot(br) {
                p.circle(br.cx(), br.cy(), sz / 2, white(30));
            }
            draw_sym(p, cx.icons, sy, br.centered(sz * 6 / 10, sz * 6 / 10), white(240));
            self.hit(br, Hit::Ctl(id));
        }
        // a destra: velocità, sottotitoli, a sinistra il volume
        let mut x = bar.r() - 12;
        let sp = format!("{}×", fmt_speed(self.opt.speed));
        let sw = p.text_w_ex(th.fs_small, &sp, Face::Ui, Weight::Medium) + 14;
        let sr = Rect::new(x - sw, y + (b - lh(th.fs_small) - 4) / 2, sw, lh(th.fs_small) + 4);
        p.rrect(sr, 5, white(if self.hot(sr) { 60 } else { 30 }));
        p.text_center(sr, th.fs_small, &sp, white(240), Weight::Medium);
        self.hit(sr, Hit::Ctl(9));
        x = sr.x - 8;
        if !self.subs.1.is_empty() {
            let cr = Rect::new(x - b, y, b, b);
            self.sym_btn(p, cx, cr, Sym::Captions, if self.subs_on { white(250) } else { white(110) }, Hit::Ctl(8));
        }
        if bar.w > 420 {
            let vr = Rect::new(bar.x + 14 + 18, y + b / 2 - 6, (bar.w / 6).min(110), 12);
            draw_sym(p, cx.icons, Sym::Volume, Rect::new(bar.x + 12, y + b / 2 - 7, 14, 14), white(200));
            p.rrect(Rect::new(vr.x, vr.cy() - 2, vr.w, 4), 2, white(60));
            p.rrect(Rect::new(vr.x, vr.cy() - 2, vr.w * cx.media.volume / 1000, 4), 2, white(230));
            self.hit(vr.inset(-4), Hit::Vol);
        }
        let ty = bar.b() - lh(th.fs_small) - 8;
        let t0 = mmss(self.pos);
        let dur = self.dur().max(1);
        let t1 = format!("-{}", mmss(dur.saturating_sub(self.pos)));
        let w0 = p.text_w(th.fs_small, &t0).max(p.text_w(th.fs_small, "00:00"));
        let w1 = p.text_w(th.fs_small, &t1).max(p.text_w(th.fs_small, "-00:00"));
        p.text(bar.x + 14, ty, th.fs_small, &t0, white(200));
        p.text(bar.r() - 14 - w1, ty, th.fs_small, &t1, white(200));
        let sk = Rect::new(bar.x + 24 + w0, ty + lh(th.fs_small) / 2 - 3, bar.w - 48 - w0 - w1, 6);
        p.rrect(Rect::new(sk.x, sk.y + 1, sk.w, 4), 2, white(60));
        p.rrect(Rect::new(sk.x, sk.y + 1, (sk.w as i64 * self.pos as i64 / dur as i64) as i32, 4), 2, white(235));
        if let Some((a, bb)) = self.opt.a.zip(self.opt.b) {
            let x0 = sk.x + (sk.w as i64 * a as i64 / dur as i64) as i32;
            let x1 = sk.x + (sk.w as i64 * bb as i64 / dur as i64) as i32;
            p.rrect(Rect::new(x0, sk.y, x1 - x0, 6), 2, fade(th.accent, 160));
        }
        self.hit(sk.inset(-6), Hit::Seek);
    }

    /// Mini player: la copertina occupa la finestra, comandi e titolo sopra.
    fn mini_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(0x111113));
        let Some(c) = self.current() else {
            Self::empty(p, cx, r, Sym::Music, "Niente in riproduzione", "Scegli un brano dalla libreria.");
            self.hit(r, Hit::Ctl(12));
            return;
        };
        let b = th.row_h + 4;
        // colonna dei comandi: titolo, artista, avanzamento con i tempi, tasti
        let ph = 12 + lh(th.fs) + lh(th.fs_small) + 12 + 4 + lh(th.fs_small) + 6 + b + 12;
        let video = self.song(c).is_some_and(|s| s.video);
        let t = self.tint(cx, c);
        let bg = mix(t, rgb(0x101014), 150);
        p.fill(r, bg);
        self.bar_tint = Some(bg);
        // finestra alta: copertina sopra; bassa e larga: copertina a sinistra
        let stack = r.h - ph >= r.w.min(r.h) * 55 / 100;
        let (art, col) = if stack {
            let k = (r.w - 32).min(r.h - ph - 16).max(40);
            (Rect::new(r.cx() - k / 2, r.y + 16 + (r.h - ph - 16 - k) / 2, k, k), Rect::new(r.x + 16, r.b() - ph, r.w - 32, ph))
        } else {
            let k = (r.h - 24).min(r.w * 2 / 5);
            let art = Rect::new(r.x + 12, r.cy() - k / 2, k, k);
            (art, Rect::new(art.r() + 16, r.cy() - ph / 2, r.r() - art.r() - 28, ph))
        };
        p.shadow(art, 10, 18, 6, rgba(0, 140));
        if video {
            let d = p.dev(art);
            p.image(cx.thumbs.frame(cx.fs, c, d.w, d.h, (self.pos / 40) as i32), art, 10);
        } else {
            self.cover(p, cx, c, art, 10);
        }
        let s = self.song(c).cloned().unwrap_or_default();
        let mut y = col.y + 12;
        p.text_center(Rect::new(col.x, y, col.w, lh(th.fs)), th.fs, &s.title, white(250), Weight::Bold);
        y += lh(th.fs);
        p.text_center(Rect::new(col.x, y, col.w, lh(th.fs_small)), th.fs_small, s.artist(), white(170), Weight::Regular);
        y += lh(th.fs_small) + 12;
        let dur = self.dur().max(1);
        let bar = Rect::new(col.x, y, col.w, 4);
        p.rrect(bar, 2, white(50));
        p.rrect(Rect::new(bar.x, y, (bar.w as i64 * self.pos as i64 / dur as i64) as i32, 4), 2, white(230));
        self.hit(bar.inset(-6), Hit::Seek);
        y += 8;
        p.text(col.x, y, th.fs_small, &mmss(self.pos), white(140));
        let e = format!("-{}", mmss(dur.saturating_sub(self.pos)));
        let ew = p.text_w(th.fs_small, &e);
        p.text(col.r() - ew, y, th.fs_small, &e, white(140));
        y += lh(th.fs_small) + 2;
        for (sy, dx, id) in [(Sym::Prev, -b - 16, 3u8), (if self.playing { Sym::Pause } else { Sym::Play }, 0, 1), (Sym::Next, b + 16, 2)] {
            let br = Rect::new(col.cx() + dx - b / 2, y, b, b);
            if self.hot(br) {
                p.rrect(br, b / 2, white(30));
            }
            draw_sym(p, cx.icons, sy, br.centered(b * 6 / 10, b * 6 / 10), white(245));
            self.hit(br, Hit::Ctl(id));
        }
        let ex = Rect::new(r.r() - b - 6, r.y + 6, b, b);
        p.rrect(ex, b / 2, rgba(0, 90));
        draw_sym(p, cx.icons, Sym::Fullscreen, ex.centered(b / 2, b / 2), white(230));
        self.hit(ex, Hit::Ctl(12));
    }

    // ------------------------------------------------------------------ fogli

    fn sheet_draw(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgba(0, if th.dark { 120 } else { 70 }));
        self.hit(r, Hit::Close);
        let w = (r.w - 24).min(if self.sheet == Sheet::Eq { 620 } else { 520 });
        let pad = if w < 420 { 12 } else { 20 };
        let hh = lh(th.fs_title) + pad;
        // altezza dal contenuto del disegno precedente (il primo usa una stima)
        let want = if self.sheet_h > 0 { self.sheet_h + hh + pad * 3 / 2 } else { th.fs * 30 };
        let h = want.min(r.h - 16);
        let s = Rect::new(r.cx() - w / 2, r.y + (r.h - h) / 2, w, h);
        p.shadow(s, 12, 30, 12, rgba(0, 120));
        p.rrect(s, 12, if th.dark { rgb(0x2C2C2E) } else { rgb(0xFFFFFF) });
        p.stroke(s, 12, 1, th.sep);
        self.hit(s, Hit::Absorb);
        let title = match self.sheet {
            Sheet::Eq => "Equalizzatore",
            Sheet::Options => "Riproduzione",
            Sheet::Convert => "Converti",
            _ if self.draft.edit.is_some() => "Modifica playlist smart",
            _ => "Nuova playlist smart",
        };
        p.text_ex(s.x + pad, s.y + pad * 3 / 4, th.fs_title, title, th.text, Face::Ui, Weight::Bold);
        // «Fine» in alto solo per i pannelli; gli altri fogli hanno Annulla accanto al primario
        if matches!(self.sheet, Sheet::Eq | Sheet::Options) {
            let done = Rect::new(s.r() - pad - th.fs * 5, s.y + pad / 2, th.fs * 5, th.row_h + 2);
            ui::button(p, done, "Fine", true, &th);
            self.hit(done, Hit::Close);
        }
        let body = Rect::new(s.x + pad, s.y + hh + pad / 2, s.w - 2 * pad, s.h - hh - pad);
        let old = p.clip_to(Rect::new(s.x, body.y - 4, s.w, body.h + pad - 4));
        let b = Rect::new(body.x, body.y - self.sheet_scroll, body.w, body.h);
        let end = match self.sheet {
            Sheet::Eq => self.eq_sheet(p, cx, b),
            Sheet::Options => self.opt_sheet(p, cx, b),
            Sheet::Convert => self.convert_sheet(p, cx, b),
            _ => self.smart_sheet(p, cx, b),
        };
        p.restore(old);
        self.content_h = end - b.y;
        self.sheet_h = self.content_h;
        self.view = body;
    }

    fn eq_sheet(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) -> i32 {
        let th = *cx.th;
        let mut y = r.y;
        ui::toggle(p, Rect::new(r.x, y, 34, th.row_h), self.opt.eq_on, &th);
        p.text(r.x + 44, y + (th.row_h - lh(th.fs)) / 2, th.fs, "Attivo", th.text);
        self.hit(Rect::new(r.x, y, 100, th.row_h), Hit::EqOn);
        let cur = self.opt.preset_name();
        let label = format!("Preset: {}", cur.unwrap_or("Manuale"));
        let lw = p.text_w(th.fs_small, &label);
        p.text(r.r() - lw, y + (th.row_h - lh(th.fs_small)) / 2, th.fs_small, &label, th.text2);
        y += th.row_h + th.u * 2;
        // preset a gettoni, su più righe
        let mut x = r.x;
        for (i, (n, _)) in prisma::audio::dsp::PRESETS.iter().enumerate() {
            let w = p.text_w_ex(th.fs_small, n, Face::Ui, Weight::Medium) + th.fs * 2;
            if x + w > r.r() {
                x = r.x;
                y += th.row_h + 6;
            }
            self.chip(p, &th, Rect::new(x, y, w, th.row_h), n, cur == Some(*n), Hit::Preset(i));
            x += w + 6;
        }
        y += th.row_h + th.u * 3;
        // grafico: preamplificazione e 10 bande verticali, curva di risposta
        let gh = th.fs * 12;
        let lab = p.text_w(th.fs_small, "+12 dB") + 8;
        let g = Rect::new(r.x + lab, y, r.w - lab, gh);
        for (db, t) in [(12, "+12 dB"), (0, "0 dB"), (-12, "-12 dB")] {
            let yy = g.y + (12 - db) * g.h / 24;
            p.fill(Rect::new(g.x, yy, g.w, 1), if db == 0 { th.text3 } else { th.sep });
            let tw = p.text_w(th.fs_small, t);
            p.text(g.x - tw - 8, yy - lh(th.fs_small) / 2, th.fs_small, t, th.text2);
        }
        let n = 11;
        let cw = g.w / n;
        let yv = |v: f32| g.y + ((12.0 - v.clamp(-12.0, 12.0)) * g.h as f32 / 24.0) as i32;
        let on = self.opt.eq_on;
        let acc = if on { th.accent } else { th.text3 };
        // curva tra i pomelli delle bande
        let pts: Vec<(i32, i32)> = (0..10).map(|i| (g.x + cw * (i + 1) + cw / 2, yv(self.opt.eq[i as usize]))).collect();
        for w in pts.windows(2) {
            p.line(w[0].0, w[0].1, w[1].0, w[1].1, 2 * 16, fade(acc, 150));
        }
        let labels = ["Pre", "32", "64", "125", "250", "500", "1K", "2K", "4K", "8K", "16K"];
        for i in 0..n {
            let v = if i == 0 { self.opt.preamp } else { self.opt.eq[i as usize - 1] };
            let x = g.x + cw * i + cw / 2;
            p.rrect(Rect::new(x - 2, g.y, 4, g.h), 2, th.sel_soft);
            let (y0, y1) = (yv(0.0), yv(v));
            p.rrect(Rect::new(x - 2, y0.min(y1), 4, (y1 - y0).abs().max(1)), 2, acc);
            p.shadow(Rect::new(x - 8, y1 - 8, 16, 16), 8, 3, 1, rgba(0, 70));
            p.circle(x, y1, 8, rgb(0xFFFFFF));
            p.ring(x, y1, 8, 1, th.sep);
            let lw = p.text_w(th.fs_small, labels[i as usize]);
            p.text(x - lw / 2, g.b() + 8, th.fs_small, labels[i as usize], if i == 0 { th.text } else { th.text2 });
            let hr = Rect::new(x - cw / 2, g.y - 8, cw, g.h + 16);
            self.hit(hr, if i == 0 { Hit::EqPre } else { Hit::EqBand(i as usize - 1) });
        }
        self.eq_graph = g;
        g.b() + 8 + lh(th.fs_small)
    }

    fn opt_sheet(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) -> i32 {
        let th = *cx.th;
        let rh = th.row_h + 16;
        let mut y = r.y;
        let o = self.opt.clone();
        let row = |m: &mut Music, p: &mut Painter, y: &mut i32, label: &str, note: &str| -> Rect {
            let rr = Rect::new(r.x, *y, r.w, rh);
            p.text(r.x, rr.y + (rh - lh(th.fs) - if note.is_empty() { 0 } else { lh(th.fs_small) }) / 2, th.fs, label, th.text);
            if !note.is_empty() {
                p.text_fit(r.x, rr.y + (rh + lh(th.fs) - lh(th.fs_small)) / 2, th.fs_small, note, th.text2, r.w / 2, Weight::Regular);
            }
            *y += rh;
            p.fill(Rect::new(r.x, *y - 1, r.w, 1), th.sep);
            let _ = m;
            rr
        };
        let tg = |m: &mut Music, p: &mut Painter, rr: Rect, on: bool, id: u8| {
            let t = Rect::new(rr.r() - 34, rr.y, 34, rr.h);
            ui::toggle(p, t, on, &th);
            m.hit(t.inset_xy(-8, 0), Hit::OptToggle(id));
        };
        let rr = row(self, p, &mut y, "Dissolvenza incrociata", if o.crossfade > 0 { "Tra un brano e l'altro" } else { "Spenta" });
        tg(self, p, rr, o.crossfade > 0, 0);
        if o.crossfade > 0 {
            let sl = Rect::new(rr.r() - 34 - 16 - (r.w / 3), rr.y, r.w / 3, rr.h);
            let v = (o.crossfade as i32 - 1) * 1000 / 11;
            ui::slider(p, Rect::new(sl.x, sl.y, sl.w - 40, sl.h), v, &th);
            p.text(sl.r() - 34, rr.y + (rh - lh(th.fs_small)) / 2, th.fs_small, &format!("{} s", o.crossfade), th.text2);
            self.fade_r = Rect::new(sl.x, sl.y, sl.w - 40, sl.h);
            self.hit(self.fade_r, Hit::Fade);
        }
        let rr = row(self, p, &mut y, "Senza pause", "Gli album suonano come un disco");
        tg(self, p, rr, o.gapless, 1);
        let rr = row(self, p, &mut y, "Sound Check", "Stesso volume per tutti i brani");
        tg(self, p, rr, o.sound_check, 2);
        let seg = |m: &mut Music, p: &mut Painter, rr: Rect, items: &[String], sel: Option<usize>, f: fn(usize) -> Hit| {
            let w = (r.w * 58 / 100).min(items.len() as i32 * th.fs * 5);
            let sr = Rect::new(rr.r() - w, rr.y + (rh - th.row_h) / 2, w, th.row_h);
            let refs: Vec<&str> = items.iter().map(String::as_str).collect();
            ui::segmented_text(p, sr, &refs, sel.unwrap_or(usize::MAX), &th);
            for i in 0..items.len() {
                m.hit(ui::seg_rect(sr, items.len(), i), f(i));
            }
        };
        let rr = row(self, p, &mut y, "Velocità", "");
        let sp: Vec<String> = [0usize, 1, 2, 3, 4, 6].iter().map(|&i| format!("{}×", fmt_speed(SPEEDS[i]))).collect();
        let si = [0usize, 1, 2, 3, 4, 6].iter().position(|&i| SPEEDS[i] == o.speed);
        seg(self, p, rr, &sp, si, |i| Hit::Speed([0usize, 1, 2, 3, 4, 6][i]));
        let left = self.sleep_at.map(|t| t.wrapping_sub(self.now) / 60_000 + 1);
        let note = match (o.sleep_end, left) {
            (true, _) => "A fine brano".to_string(),
            (_, Some(m)) if o.sleep > 0 => format!("Tra {m} min"),
            _ => String::new(),
        };
        let rr = row(self, p, &mut y, "Timer di spegnimento", &note);
        let sl: Vec<String> = ["No", "15", "30", "45", "60", "Fine"].iter().map(|s| s.to_string()).collect();
        let cur = if o.sleep_end { Some(5) } else { SLEEPS.iter().position(|&x| x == o.sleep) };
        seg(self, p, rr, &sl, cur, Hit::Sleep);
        let ab = match (o.a, o.b) {
            (Some(a), Some(b)) => format!("{} – {}", mmss(a), mmss(b)),
            (Some(a), None) => format!("Da {}…", mmss(a)),
            _ => "Ripete un tratto del brano".into(),
        };
        let rr = row(self, p, &mut y, "Ripetizione A-B", &ab);
        let items: Vec<String> = ["A", "B", "Togli"].iter().map(|s| s.to_string()).collect();
        let sel = match (o.a, o.b) {
            (Some(_), Some(_)) => Some(1),
            (Some(_), None) => Some(0),
            _ => None,
        };
        let w = (r.w * 40 / 100).min(th.fs * 14);
        let sr = Rect::new(rr.r() - w, rr.y + (rh - th.row_h) / 2, w, th.row_h);
        ui::segmented_text(p, sr, &["A", "B", "Togli"], sel.unwrap_or(9), &th);
        for i in 0..3 {
            self.hit(ui::seg_rect(sr, 3, i), Hit::Ab(i as u8));
        }
        let _ = items;
        let rr = row(self, p, &mut y, "Sottotitoli", "File .srt accanto al video");
        tg(self, p, rr, self.subs_on, 3);
        y
    }

    fn convert_sheet(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) -> i32 {
        let th = *cx.th;
        let Some(i) = self.conv else { return r.y };
        let s = self.lib.songs[i].clone();
        let id = self.id(i);
        let k = th.fs * 4;
        let a = Rect::new(r.x, r.y, k, k);
        self.cover(p, cx, id, a, 6);
        let x = a.r() + 14;
        p.text_fit(x, r.y + 4, th.fs, &s.title, th.text, r.r() - x, Weight::Bold);
        let info = cx.fs.get(id).and_then(|n| if let Kind::Blob(b) = &n.kind { prisma::probe::probe(b).map(|i| format!("{} · {} · {}", i.format.to_uppercase(), mmss(i.ms as u32), crate::fs::human_size(b.len() as u64))) } else { None });
        p.text_fit(x, r.y + 6 + lh(th.fs), th.fs_small, &info.clone().unwrap_or_else(|| "Brano di esempio: verrà registrato com'è".into()), th.text2, r.r() - x, Weight::Regular);
        let mut y = a.b() + th.u * 3;
        p.text(r.x, y, th.fs, "Converti in", th.text);
        y += lh(th.fs) + 8;
        let fmts: &[&str] = if s.video { &suite::musica::VIDEO_OUT } else { &suite::musica::AUDIO_OUT };
        let labels: Vec<String> = fmts.iter().map(|f| f.to_uppercase()).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let sr = Rect::new(r.x, y, r.w, th.row_h + 2);
        ui::segmented_text(p, sr, &refs, self.fmt.min(fmts.len() - 1), &th);
        for k in 0..fmts.len() {
            self.hit(ui::seg_rect(sr, fmts.len(), k), Hit::Fmt(k));
        }
        y += sr.h + th.u * 2;
        let note = if s.video { "Cambia solo il contenitore: immagini e suono restano identici." } else { "FLAC è senza perdita e più piccolo; WAV e AIFF non sono compressi." };
        p.text_fit(r.x, y, th.fs_small, note, th.text2, r.w, Weight::Regular);
        y += lh(th.fs_small) + 4;
        p.text_fit(r.x, y, th.fs_small, "Il file nuovo va nella stessa cartella.", th.text2, r.w, Weight::Regular);
        y += lh(th.fs_small) + th.u * 2;
        let br = Rect::new(r.r() - th.fs * 7, y, th.fs * 7, th.row_h + 4);
        ui::button(p, br, "Converti", true, &th);
        self.hit(br, Hit::Convert);
        self.cancel(p, br, &th);
        br.b()
    }

    fn smart_sheet(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect) -> i32 {
        let th = *cx.th;
        let genres = self.lib.genres();
        let artists = self.lib.artists();
        let d = self.draft.clone();
        let rh = th.row_h + 10;
        let mut y = r.y;
        let pick = |v: &[Group], i: usize| v.get(i % v.len().max(1)).map_or("—".to_string(), |g| g.name.clone());
        let rows: [(String, String); 5] = [
            ("Genere è".into(), pick(&genres, d.genre)),
            ("Artista è".into(), pick(&artists, d.artist)),
            ("Solo i preferiti".into(), String::new()),
            ("Ascoltato almeno".into(), volte(PLAYS[d.plays])),
            ("Aggiunto negli ultimi".into(), format!("{} giorni", DAYS[d.days])),
        ];
        for (k, (l, v)) in rows.iter().enumerate() {
            let rr = Rect::new(r.x, y, r.w, rh);
            ui::checkbox(p, cx.icons, Rect::new(r.x, rr.y, 16, rh), d.on[k], &th);
            p.text(r.x + 26, rr.y + (rh - lh(th.fs)) / 2, th.fs, l, if d.on[k] { th.text } else { th.text2 });
            self.hit(Rect::new(r.x, rr.y, r.w / 2, rh), Hit::RuleOn(k as u8));
            if !v.is_empty() {
                let w = p.text_w_ex(th.fs_small, v, Face::Ui, Weight::Medium) + th.fs * 3;
                let cr = Rect::new(r.r() - w, rr.y + (rh - th.row_h) / 2, w, th.row_h);
                p.rrect(cr, 6, if self.hot(cr) { th.hover } else { th.sel_soft });
                p.text_center(Rect::new(cr.x, cr.y, cr.w - th.fs, cr.h), th.fs_small, v, th.text, Weight::Medium);
                draw_sym(p, cx.icons, Sym::ChevronDown, Rect::new(cr.r() - th.fs - 4, cr.cy() - th.fs / 3, th.fs * 2 / 3, th.fs * 2 / 3), th.text2);
                self.hit(cr, Hit::RuleVal(k as u8));
            }
            y += rh;
        }
        y += th.u;
        for (l, items, sel, f) in [
            ("Ordine", ["Titolo", "Ascolti", "Recenti", "Aggiunti"], d.order, Hit::Order as fn(usize) -> Hit),
            ("Limite", ["Nessuno", "10", "25", "50"], d.limit, Hit::Limit as fn(usize) -> Hit),
        ] {
            p.text(r.x, y + (rh - lh(th.fs)) / 2, th.fs, l, th.text);
            let w = (r.w * 65 / 100).min(th.fs * 22);
            let sr = Rect::new(r.r() - w, y + (rh - th.row_h) / 2, w, th.row_h);
            ui::segmented_text(p, sr, &items, sel, &th);
            for i in 0..4 {
                self.hit(ui::seg_rect(sr, 4, i), f(i));
            }
            y += rh;
        }
        let sm = self.draft_smart();
        let n = self.lib.smart_songs(&sm, self.now).len();
        y += th.u;
        p.text(r.x, y + 6, th.fs_small, &format!("{} {} con queste regole", n, if n == 1 { "brano" } else { "brani" }), th.text2);
        let br = Rect::new(r.r() - th.fs * 7, y, th.fs * 7, th.row_h + 4);
        ui::button(p, br, if d.edit.is_some() { "Salva" } else { "Crea" }, true, &th);
        self.hit(br, Hit::Create);
        self.cancel(p, br, &th);
        br.b()
    }

    /// «Annulla» a sinistra del pulsante primario `br`, come nei fogli di macOS.
    fn cancel(&mut self, p: &mut Painter, br: Rect, th: &Theme) {
        let c = Rect::new(br.x - 10 - br.w, br.y, br.w, br.h);
        ui::button(p, c, "Annulla", false, th);
        self.hit(c, Hit::Close);
    }

    fn draft_smart(&self) -> Smart {
        let d = &self.draft;
        let (g, a) = (self.lib.genres(), self.lib.artists());
        let mut rules = Vec::new();
        if d.on[0] && !g.is_empty() {
            rules.push(Rule::Genre(g[d.genre % g.len()].name.clone()));
        }
        if d.on[1] && !a.is_empty() {
            rules.push(Rule::Artist(a[d.artist % a.len()].name.clone()));
        }
        if d.on[2] {
            rules.push(Rule::Loved);
        }
        if d.on[3] {
            rules.push(Rule::MinPlays(PLAYS[d.plays]));
        }
        if d.on[4] {
            rules.push(Rule::Added(DAYS[d.days]));
        }
        let name = match rules.first() {
            Some(Rule::Genre(g)) => g.clone(),
            Some(Rule::Artist(a)) => a.clone(),
            Some(Rule::Loved) => "Amati".into(),
            Some(Rule::MinPlays(_)) => "I più ascoltati".into(),
            _ => "Nuovi arrivi".into(),
        };
        Smart { name, rules, all: true, order: Order::ALL[d.order].0, limit: LIMITS[d.limit] }
    }

    fn open_smart_sheet(&mut self, edit: Option<usize>) {
        self.draft = Draft { edit, ..Default::default() };
        if let Some(sm) = edit.and_then(|k| self.lib.smart.get(k)) {
            let (g, a) = (self.lib.genres(), self.lib.artists());
            for r in &sm.rules {
                match r {
                    Rule::Genre(x) => (self.draft.on[0], self.draft.genre) = (true, g.iter().position(|y| &y.name == x).unwrap_or(0)),
                    Rule::Artist(x) => (self.draft.on[1], self.draft.artist) = (true, a.iter().position(|y| &y.name == x).unwrap_or(0)),
                    Rule::Loved => self.draft.on[2] = true,
                    Rule::MinPlays(n) => (self.draft.on[3], self.draft.plays) = (true, PLAYS.iter().position(|x| x >= n).unwrap_or(0)),
                    Rule::Added(n) => (self.draft.on[4], self.draft.days) = (true, DAYS.iter().position(|x| x >= n).unwrap_or(0)),
                    _ => {}
                }
            }
            self.draft.order = Order::ALL.iter().position(|o| o.0 == sm.order).unwrap_or(0);
            self.draft.limit = LIMITS.iter().position(|&l| l == sm.limit).unwrap_or(0);
        } else {
            self.draft.on[0] = true;
        }
        (self.sheet, self.sheet_scroll, self.sheet_h) = (Sheet::Smart, 0, 0);
    }

    fn open_sheet(&mut self, s: Sheet) {
        if s == Sheet::Smart {
            let edit = if let Nav::Smart(k) = self.nav { Some(k) } else { None };
            return self.open_smart_sheet(edit);
        }
        if s == Sheet::Convert {
            self.conv = self.sel.or_else(|| self.current().and_then(|c| self.idx(c)));
            if self.conv.is_none() {
                return;
            }
            self.fmt = 0;
        }
        (self.sheet, self.sheet_scroll, self.sheet_h) = (s, 0, 0);
    }

    fn do_convert(&mut self, cx: &mut Ctx) {
        let Some(i) = self.conv else { return };
        let id = self.id(i);
        let s = &self.lib.songs[i];
        let fmts: &[&str] = if s.video { &suite::musica::VIDEO_OUT } else { &suite::musica::AUDIO_OUT };
        let to = fmts[self.fmt.min(fmts.len() - 1)];
        let bytes = match &cx.fs.node(id).kind {
            Kind::Blob(b) => suite::musica::convert(b, to),
            // brano di esempio: si registra il sintetizzato (44,1 kHz)
            Kind::Audio { title, album, secs, .. } => {
                let mut e: Engine<()> = Engine::new(44100);
                e.play((), engine::demo(hash(title), *secs, demo_meta(album).3, 44100), 1.0);
                let mut data = vec![0i16; *secs as usize * 44100 * 2];
                e.render(&mut data, 1.0);
                let f = [prisma::audio::Format::Flac, prisma::audio::Format::Wav, prisma::audio::Format::Aiff][self.fmt.min(2)];
                prisma::audio::encode(&prisma::Pcm { rate: 44100, channels: 2, data }, f).map_err(|e| format!("{e:?}"))
            }
            _ => Err("niente da convertire".into()),
        };
        let n = cx.fs.node(id);
        let (dir, base) = (n.parent, n.name.rsplit_once('.').map_or(n.name.clone(), |x| x.0.to_string()));
        match bytes {
            Ok(b) => {
                let name = cx.fs.free_name(dir, &format!("{base}.{to}"));
                let len = b.len() as u64;
                let now = cx.now_min;
                cx.fs.add(dir, &name, Kind::Blob(b), len, now);
                cx.reqs.push(Req::Notify { app: AppKind::Music, title: "Conversione completata".into(), body: format!("{name} · {}", crate::fs::human_size(len)) });
                self.toast(cx, format!("Creato «{name}»"));
            }
            Err(e) => self.toast(cx, format!("Conversione non riuscita: {e}")),
        }
        self.sheet = Sheet::None;
    }

    fn new_playlist(&mut self, songs: Vec<String>) {
        let name = self.lib.free_name("Playlist senza titolo");
        self.lib.playlists.push(Playlist { name: name.clone(), songs });
        self.nav = Nav::List(self.lib.playlists.len() - 1);
        (self.detail, self.full, self.scroll) = (None, Full::None, 0);
        self.naming = Some(ui::TextField::new(&name));
        self.dirty = true;
    }

    fn commit_name(&mut self) {
        let Some(f) = self.naming.take() else { return };
        let t = f.text.trim().replace(['\t', '\n'], " ");
        if let Nav::List(k) = self.nav {
            if !t.is_empty() && !self.lib.playlists.iter().enumerate().any(|(i, p)| i != k && p.name == t) {
                self.lib.playlists[k].name = t;
                self.dirty = true;
            }
        }
    }

    fn love(&mut self, i: usize) {
        if let Some(s) = self.lib.songs.get_mut(i) {
            s.loved = !s.loved;
            self.dirty = true;
        }
    }

    fn go(&mut self, n: Nav) {
        self.commit_name();
        (self.nav, self.detail, self.scroll, self.full, self.mini) = (n, None, 0, Full::None, false);
    }

    /// Valore 0..=1000 dallo slider di volume o dalla barra di avanzamento.
    fn drag_to(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        match self.drag {
            Drag::Seek => {
                let r = self.hits.iter().rev().find(|(_, h)| *h == Hit::Seek).map(|x| x.0).unwrap_or_default();
                let r = r.inset_xy(if r.h > 10 { 6 } else { 0 }, 0);
                let ms = (ui::slider_value(r, x) as u64 * self.dur() as u64 / 1000) as u32;
                self.seek(cx, ms);
            }
            Drag::Vol => {
                let r = self.hits.iter().rev().find(|(_, h)| *h == Hit::Vol).map(|x| x.0).unwrap_or_default();
                cx.media.volume = ui::slider_value(r.inset_xy(4, 0), x);
            }
            Drag::Fade => self.opt.crossfade = (1 + ui::slider_value(self.fade_r, x) * 11 / 1000) as u32,
            Drag::EqBand(_) | Drag::EqPre => {
                let g = self.eq_graph;
                let v = (12.0 - (y - g.y) as f32 * 24.0 / g.h.max(1) as f32).clamp(-12.0, 12.0);
                let v = (v * 2.0 + 0.5 * v.signum()) as i32 as f32 / 2.0;
                match self.drag {
                    Drag::EqBand(i) => self.opt.eq[i] = v,
                    _ => self.opt.preamp = v,
                }
                self.opt.eq_on = true;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ anteprime

    /// Stato di comodo per le anteprime e i test.
    fn preview(&mut self, cx: &mut Ctx, what: &str) {
        let (w, arg) = what.split_once(':').unwrap_or((what, ""));
        let find_album = |m: &Music, a: &str| m.lib.albums().into_iter().find(|g| g.name == a);
        match w {
            "recenti" => self.go(Nav::Recent),
            "artisti" => self.go(Nav::Artists),
            "album" if arg.is_empty() => self.go(Nav::Albums),
            "album" => {
                self.go(Nav::Albums);
                self.detail = Some(arg.into());
            }
            "brani" => self.go(Nav::Songs),
            "video" => self.go(Nav::Videos),
            "generi" => self.go(Nav::Genres),
            "compositori" => self.go(Nav::Composers),
            "playlist" => {
                let k = self.lib.playlists.iter().position(|p| p.name == arg).unwrap_or(0);
                self.go(Nav::List(k));
            }
            "smart" => {
                let k = self.lib.smart.iter().position(|p| p.name == arg).unwrap_or(0);
                self.go(Nav::Smart(k));
            }
            "cerca" => {
                self.go(Nav::Search);
                self.query.set(arg);
            }
            "suona" => {
                if let Some(g) = find_album(self, arg) {
                    self.play_list(cx, &g.songs.clone(), 1);
                }
            }
            "tutti" => {
                let l = self.lib.music();
                self.play_list(cx, &l, 2);
            }
            "ora" => self.full = Full::Now,
            "prossimi" => self.panel = Panel::Queue,
            "testo" => self.panel = Panel::Lyrics,
            "eq" => {
                self.opt.preset("Rock");
                self.open_sheet(Sheet::Eq);
            }
            "opzioni" => {
                (self.opt.crossfade, self.opt.sound_check) = (6, true);
                self.set_sleep(cx, 2);
                self.open_sheet(Sheet::Options);
            }
            "converti" => {
                self.sel = self.lib.songs.iter().position(|s| s.path.ends_with(arg));
                self.open_sheet(Sheet::Convert);
            }
            "nuova-smart" => self.open_smart_sheet(None),
            "mini" => self.mini = true,
            "file" => {
                if let Some(i) = self.lib.songs.iter().position(|s| s.path.ends_with(arg)) {
                    let id = self.id(i);
                    self.play_file(cx.fs, id);
                    self.start(cx);
                }
            }
            "pos" => {
                let ms = arg.parse().unwrap_or(0);
                self.seek(cx, ms);
            }
            "pausa" => self.playing = false,
            "hud" => self.hud_until = u32::MAX,
            "ab" => (self.opt.a, self.opt.b) = (Some(4000), Some(9000)),
            "sel" => self.sel = self.lib.songs.iter().position(|s| s.title == arg),
            _ => {}
        }
    }
}

fn fmt_speed(s: f32) -> String {
    let c = (s * 100.0 + 0.5) as u32;
    if c % 100 == 0 { format!("{}", c / 100) } else if c % 10 == 0 { format!("{},{}", c / 100, c / 10 % 10) } else { format!("{},{:02}", c / 100, c % 100) }
}

fn rule_text(r: &Rule) -> String {
    match r {
        Rule::Genre(g) => format!("genere {g}"),
        Rule::Artist(a) => format!("artista {a}"),
        Rule::Text(t) => format!("contiene «{t}»"),
        Rule::Loved => "preferiti".into(),
        Rule::Video(v) => (if *v { "solo video" } else { "solo audio" }).into(),
        Rule::MinPlays(n) => format!("ascoltati almeno {}", volte(*n)),
        Rule::MinStars(n) => format!("almeno {n} stelle"),
        Rule::Added(d) => format!("aggiunti negli ultimi {d} giorni"),
        Rule::Played(d) => format!("ascoltati negli ultimi {d} giorni"),
    }
}

impl App for Music {
    fn kind(&self) -> AppKind {
        AppKind::Music
    }
    fn title(&self, fs: &Fs) -> String {
        match self.current().and_then(|c| self.song(c)) {
            Some(s) if self.playing => s.title.clone(),
            _ => {
                let _ = fs;
                "Musica".into()
            }
        }
    }
    fn size(&self) -> (i32, i32) {
        (1080, 680)
    }
    fn min_size(&self) -> (i32, i32) {
        (300, 220)
    }
    fn sidebar(&self) -> i32 {
        if self.side && !self.mini && self.full == Full::None { 216 } else { 0 }
    }
    fn modal(&self) -> bool {
        self.sheet != Sheet::None
    }
    fn bar(&self) -> Option<Color> {
        self.bar_tint.or(self.mini.then_some(rgb(0x111113)))
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn typing(&self) -> bool {
        self.typing || self.naming.is_some()
    }
    fn selected(&self) -> Option<Id> {
        self.sel.map(|i| self.id(i))
    }
    fn goto(&mut self, what: &str) {
        // le anteprime passano qui prima del primo disegno; il resto lo fa `tick`
        self.pending.extend(what.split('|').map(String::from));
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let compact = self.compact(r.w + self.sidebar());
        let b = (r.h * 62 / 100).min(th.row_h + 6);
        let cy = r.cy();
        // mini player e In riproduzione: la barra prende la tinta della copertina, vuota
        if self.mini || self.bar_tint.is_some() {
            return;
        }
        if compact {
            // stretta: titolo della sezione a sinistra, comandi a destra
            let t = match self.full {
                Full::Now => "In riproduzione".to_string(),
                Full::Video => "Video".to_string(),
                Full::None => self.nav_title().to_string(),
            };
            let mut x = r.r() - 6;
            for (s, id) in [(Sym::Queue, 0u8), (Sym::Next, 2), (if self.playing { Sym::Pause } else { Sym::Play }, 1), (Sym::Prev, 3)] {
                let br = Rect::new(x - b, cy - b / 2, b, b);
                let h = if id == 0 { Hit::Panel(if self.panel == Panel::Queue { Panel::None } else { Panel::Queue }) } else { Hit::Ctl(id) };
                self.sym_btn(p, cx, br, s, if id == 0 && self.panel != Panel::None { th.accent } else { th.text }, h);
                x -= b + 2;
            }
            p.text_fit(r.x + 8, cy - lh(th.fs_title) / 2, th.fs_title, &t, th.text, x - r.x - 16, Weight::Bold);
            return;
        }
        let mut x = r.x + 10;
        let rep = if self.q.repeat == Repeat::One { Sym::RepeatOne } else { Sym::Repeat };
        for (s, id, on) in [(Sym::Shuffle, 4u8, self.q.shuffle), (Sym::Prev, 3, false), (if self.playing { Sym::Pause } else { Sym::Play }, 1, false), (Sym::Next, 2, false), (rep, 5, self.q.repeat != Repeat::Off)] {
            let w = if id == 1 { b + 6 } else { b };
            let br = Rect::new(x, cy - w / 2, w, w);
            let c = if on { th.accent } else if id >= 4 { th.text2 } else { th.text };
            self.sym_btn(p, cx, br, s, c, Hit::Ctl(id));
            x += w + 2;
        }
        // a destra: volume, testo, prossimi
        let mut rx = r.r() - 10;
        for (s, pn) in [(Sym::Queue, Panel::Queue), (Sym::Lyrics, Panel::Lyrics)] {
            let br = Rect::new(rx - b, cy - b / 2, b, b);
            let on = self.panel == pn;
            if on {
                p.rrect(br, 6, th.sel_soft);
            }
            self.sym_btn(p, cx, br, s, if on { th.accent } else { th.text2 }, Hit::Panel(if on { Panel::None } else { pn }));
            rx -= b + 4;
        }
        let lw = (r.w * 40 / 100).clamp(240, 480);
        let vw = if r.w > lw + 2 * (x - r.x) + 200 { 90 } else { 0 };
        if vw > 0 {
            let vr = Rect::new(rx - vw - 4, cy - 8, vw, 16);
            draw_sym(p, cx.icons, Sym::Volume, Rect::new(vr.x - 20, cy - 7, 14, 14), th.text2);
            let v = cx.media.volume;
            p.rrect(Rect::new(vr.x, cy - 2, vr.w, 4), 2, th.sel_soft);
            p.rrect(Rect::new(vr.x, cy - 2, vr.w * v / 1000, 4), 2, th.text2);
            p.shadow(Rect::new(vr.x + vr.w * v / 1000 - 6, cy - 6, 12, 12), 6, 3, 1, rgba(0, 60));
            p.circle(vr.x + vr.w * v / 1000, cy, 6, rgb(0xFFFFFF));
            p.ring(vr.x + vr.w * v / 1000, cy, 6, 1, th.sep);
            self.hit(vr.inset_xy(0, -4), Hit::Vol);
            rx = vr.x - 28;
        }
        let room = rx - x - 16;
        let lw = lw.min(room);
        let lcd = Rect::new(x + 8 + (room - lw) / 2, r.y + 6, lw, r.h - 12);
        self.lcd(p, cx, lcd);
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        self.down(cx, x, y, 1, Mods::NONE);
        self.hits.iter().any(|(r, h)| r.contains(x, y) && *h != Hit::Absorb)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.now = cx.now_ms;
        self.bar_tint = None;
        for w in core::mem::take(&mut self.pending) {
            self.preview(cx, &w);
        }
        self.scan(cx.fs);
        self.hits.clear();
        let narrow = r.w < 520;
        if self.mini {
            self.mini_draw(p, cx, r);
            self.sync(cx);
            return;
        }
        let sb = if narrow { 0 } else { self.sidebar() };
        let pw = if self.panel != Panel::None && self.full != Full::Video { if r.w < 760 { r.w.min(300) } else { 300 } } else { 0 };
        let mut body = Rect::new(r.x + sb + if sb > 0 { 1 } else { 0 }, r.y, r.w - sb - pw - if sb > 0 { 1 } else { 0 }, r.h);
        if sb > 0 {
            let old = p.clip_to(Rect::new(r.x, r.y, sb, r.h));
            self.sidebar_draw(p, cx, Rect::new(r.x, r.y, sb, r.h));
            p.restore(old);
        }
        match self.full {
            Full::Now => {
                let old = p.clip_to(r);
                self.now_draw(p, cx, Rect::new(r.x, r.y, r.w - pw, r.h));
                p.restore(old);
            }
            Full::Video => {
                let old = p.clip_to(r);
                self.video_draw(p, cx, r);
                p.restore(old);
            }
            Full::None => {
                // nella finestra stretta: schede in alto e il brano in basso
                let compact = self.compact(r.w);
                let mut bottom = 0;
                if compact {
                    let ch = self.chips(p, cx, Rect::new(body.x, body.y, body.w, th.row_h + 12));
                    body = Rect::new(body.x, body.y + ch, body.w, body.h - ch);
                    p.fill(Rect::new(body.x, body.y - 1, body.w, 1), th.sep);
                    if self.current().is_some() {
                        bottom = th.row_h + 14;
                    }
                }
                let view = Rect::new(body.x, body.y, body.w, body.h - bottom);
                self.view = view;
                let old = p.clip_to(view);
                self.page(p, cx, view);
                ui::scrollbar(p, view.inset(2), self.content_h, view.h, self.scroll, &th);
                p.restore(old);
                if bottom > 0 {
                    let bar = Rect::new(body.x, view.b(), body.w, bottom);
                    self.now_bar(p, cx, bar);
                }
            }
        }
        if pw > 0 {
            self.panel_draw(p, cx, Rect::new(r.r() - pw, r.y, pw, r.h));
        }
        if let Drag::Song(i, x0, y0) = self.drag {
            if (self.mx - x0).abs() + (self.my - y0).abs() > 6 {
                let t = self.lib.songs[i].title.clone();
                let w = p.text_w_ex(th.fs_small, &t, Face::Ui, Weight::Medium) + 36;
                let gr = Rect::new(self.mx + 8, self.my + 6, w, th.row_h);
                p.shadow(gr, 6, 10, 3, rgba(0, 80));
                p.rrect(gr, 6, th.accent);
                draw_sym(p, cx.icons, Sym::Music, Rect::new(gr.x + 8, gr.cy() - 6, 12, 12), rgb(0xFFFFFF));
                p.text_fit(gr.x + 26, gr.y + (gr.h - lh(th.fs_small)) / 2, th.fs_small, &t, rgb(0xFFFFFF), w - 32, Weight::Medium);
                // dove cadrà nella playlist: una linea sopra la riga
                if matches!(self.nav, Nav::List(_)) {
                    if let Some((row, _)) = self.hits.iter().rev().find(|(h, k)| matches!(k, Hit::Song(j) if *j != i) && h.contains(self.mx, self.my)) {
                        p.rrect(Rect::new(row.x, row.y - 1, row.w, 3), 1, th.accent);
                    }
                }
            }
        }
        if self.sheet != Sheet::None {
            self.sheet_draw(p, cx, r);
        }
        if let Some((t, until)) = &self.toast {
            if (until.wrapping_sub(cx.now_ms) as i32) > 0 {
                let w = p.text_w_ex(th.fs_small, t, Face::Ui, Weight::Medium) + 32;
                let tr = Rect::new(r.cx() - w / 2, r.b() - th.row_h - 24, w, th.row_h + 4);
                p.shadow(tr, tr.h / 2, 14, 4, rgba(0, 90));
                p.rrect(tr, tr.h / 2, if th.dark { rgb(0x3A3A3C) } else { rgb(0x1D1D1F) });
                p.text_center(tr, th.fs_small, t, rgb(0xFFFFFF), Weight::Medium);
            }
        }
        self.sync(cx);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        (self.mx, self.my) = (x, y);
        self.moved = true;
        let Some(h) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|x| x.1.clone()) else {
            self.typing = false;
            return;
        };
        if h != Hit::Search {
            self.typing = false;
        }
        if !matches!(h, Hit::Rename) {
            self.commit_name();
        }
        match h {
            Hit::Nav(n) => self.go(n),
            Hit::NewList => self.new_playlist(Vec::new()),
            Hit::Search => {
                self.typing = true;
                if self.nav != Nav::Search {
                    self.go(Nav::Search);
                }
            }
            Hit::Ctl(c) => match c {
                1 => {
                    self.toggle(cx);
                    if self.full == Full::Video {
                        self.hud_until = cx.now_ms.wrapping_add(3000);
                    }
                }
                2 => self.next(cx),
                3 => self.prev(cx),
                4 => {
                    let s = !self.q.shuffle;
                    self.set_shuffle(s);
                }
                5 => self.q.repeat = self.q.repeat.cycle(),
                6 => self.seek(cx, self.pos.saturating_sub(10_000)),
                7 => self.seek(cx, self.pos + 10_000),
                8 => self.subs_on = !self.subs_on,
                9 => {
                    let i = SPEEDS.iter().position(|&s| s == self.opt.speed).unwrap_or(2);
                    self.opt.speed = SPEEDS[(i + 1) % SPEEDS.len()];
                }
                10 => self.full = Full::None,
                11 => self.full = if self.song(self.current().unwrap_or(0)).is_some_and(|s| s.video) { Full::Video } else { Full::Now },
                12 => self.mini = !self.mini,
                _ => {}
            },
            Hit::Seek => {
                self.drag = Drag::Seek;
                self.drag_to(cx, x, y);
            }
            Hit::Vol => {
                self.drag = Drag::Vol;
                self.drag_to(cx, x, y);
            }
            Hit::Fade => {
                self.drag = Drag::Fade;
                self.drag_to(cx, x, y);
            }
            Hit::EqBand(i) => {
                self.drag = Drag::EqBand(i);
                self.drag_to(cx, x, y);
            }
            Hit::EqPre => {
                self.drag = Drag::EqPre;
                self.drag_to(cx, x, y);
            }
            Hit::Song(i) => {
                self.sel = Some(i);
                let video = self.lib.songs[i].video;
                if clicks >= 2 || video {
                    let list = if self.page.contains(&i) { self.page.clone() } else { vec![i] };
                    let k = list.iter().position(|&x| x == i).unwrap_or(0);
                    self.play_list(cx, &list, k);
                } else {
                    self.drag = Drag::Song(i, x, y);
                }
            }
            Hit::Album(a) => {
                if !matches!(self.nav, Nav::Recent | Nav::Albums) {
                    self.go(Nav::Albums);
                }
                (self.detail, self.scroll) = (Some(a), 0);
            }
            Hit::AlbumPlay(a) => {
                if let Some(g) = self.lib.albums().into_iter().find(|g| g.name == a) {
                    self.play_list(cx, &g.songs, 0);
                }
            }
            Hit::Group(g) => (self.detail, self.scroll) = (Some(g), 0),
            Hit::Back => (self.detail, self.scroll) = (None, 0),
            Hit::PlayAll(sh) => {
                let l = self.page.clone();
                self.set_shuffle(sh);
                self.play_list(cx, &l, 0);
            }
            Hit::Love(i) => self.love(i),
            Hit::Up(k) => {
                if clicks >= 2 {
                    self.q.jump(k);
                    self.start(cx);
                } else {
                    self.drag = Drag::Up(k, y);
                }
            }
            Hit::UpRemove(k) => {
                self.q.remove(k);
            }
            Hit::UpClear => self.q.clear_upcoming(),
            Hit::Panel(pn) => self.panel = pn,
            Hit::Sheet(s) => self.open_sheet(s),
            Hit::Close => self.sheet = Sheet::None,
            Hit::Absorb => {}
            Hit::EqOn => self.opt.eq_on = !self.opt.eq_on,
            Hit::Preset(i) => {
                let n = prisma::audio::dsp::PRESETS[i].0;
                self.opt.preset(n);
            }
            Hit::OptToggle(k) => match k {
                0 => self.opt.crossfade = if self.opt.crossfade > 0 { 0 } else { 6 },
                1 => self.opt.gapless = !self.opt.gapless,
                2 => {
                    self.opt.sound_check = !self.opt.sound_check;
                    if let (Some(c), Some(_)) = (self.current(), &self.eng) {
                        let g = self.gain(cx, c);
                        self.eng.as_mut().unwrap().set_gain(g);
                    }
                }
                _ => self.subs_on = !self.subs_on,
            },
            Hit::Speed(i) => self.opt.speed = SPEEDS[i],
            Hit::Sleep(k) => self.set_sleep(cx, k),
            Hit::Ab(k) => match k {
                0 => (self.opt.a, self.opt.b) = (Some(self.pos), None),
                1 if self.opt.a.is_some_and(|a| self.pos > a + 200) => self.opt.b = Some(self.pos),
                2 => (self.opt.a, self.opt.b) = (None, None),
                _ => {}
            },
            Hit::Fmt(k) => self.fmt = k,
            Hit::Convert => self.do_convert(cx),
            Hit::RuleOn(k) => self.draft.on[k as usize] ^= true,
            Hit::RuleVal(k) => {
                let d = &mut self.draft;
                d.on[k as usize] = true;
                match k {
                    0 => d.genre += 1,
                    1 => d.artist += 1,
                    3 => d.plays = (d.plays + 1) % PLAYS.len(),
                    _ => d.days = (d.days + 1) % DAYS.len(),
                }
            }
            Hit::Order(i) => self.draft.order = i,
            Hit::Limit(i) => self.draft.limit = i,
            Hit::Create => {
                let mut sm = self.draft_smart();
                match self.draft.edit {
                    Some(k) if k < self.lib.smart.len() => {
                        sm.name = self.lib.smart[k].name.clone();
                        self.lib.smart[k] = sm;
                    }
                    _ => {
                        sm.name = self.lib.free_name(&sm.name);
                        self.lib.smart.push(sm);
                        self.go(Nav::Smart(self.lib.smart.len() - 1));
                    }
                }
                self.sheet = Sheet::None;
                self.dirty = true;
            }
            Hit::Rename => {
                if let Nav::List(k) = self.nav {
                    if clicks >= 2 {
                        self.naming = Some(ui::TextField::new(&self.lib.playlists[k].name.clone()));
                    }
                }
            }
        }
        let _ = m;
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        (self.mx, self.my) = (x, y);
        self.drag_to(cx, x, y);
    }

    fn up(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        let target = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|x| x.1.clone());
        match (self.drag, target) {
            (Drag::Song(i, x0, y0), Some(Hit::Nav(Nav::List(k)))) if (x - x0).abs() + (y - y0).abs() > 6 => {
                let p = self.lib.songs[i].path.clone();
                let name = self.lib.playlists[k].name.clone();
                self.lib.playlists[k].songs.push(p);
                self.dirty = true;
                self.toast = Some((format!("Aggiunto a «{name}»"), self.now.wrapping_add(2000)));
            }
            // in una playlist si riordina trascinando un brano su un altro
            (Drag::Song(i, x0, y0), Some(Hit::Song(j))) if i != j && (x - x0).abs() + (y - y0).abs() > 6 => {
                if let Nav::List(k) = self.nav {
                    let (a, b) = (self.lib.songs[i].path.clone(), self.lib.songs[j].path.clone());
                    let l = &mut self.lib.playlists[k].songs;
                    if let (Some(from), Some(to)) = (l.iter().position(|p| *p == a), l.iter().position(|p| *p == b)) {
                        let p = l.remove(from);
                        l.insert(to, p);
                        self.dirty = true;
                        self.page.clear();
                    }
                }
            }
            (Drag::Up(from, _), Some(Hit::Up(to))) | (Drag::Up(from, _), Some(Hit::UpRemove(to))) if from != to => {
                self.q.move_item(from, to);
                if let Some(e) = &mut self.eng {
                    e.unqueue();
                }
            }
            _ => {}
        }
        self.drag = Drag::None;
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        if (x, y) != (self.mx, self.my) {
            self.moved = true;
        }
        (self.mx, self.my) = (x, y);
        Cursor::Arrow
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        if self.sheet != Sheet::None {
            self.sheet_scroll = (self.sheet_scroll - d * 16).clamp(0, max);
        } else {
            self.scroll = (self.scroll - d * 24).clamp(0, max);
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if let Some(f) = &mut self.naming {
            match k {
                Key::Enter | Key::Esc => self.commit_name(),
                _ => {
                    f.key(k, m);
                }
            }
            return true;
        }
        if self.typing {
            match k {
                Key::Esc => {
                    self.typing = false;
                    self.query.set("");
                }
                Key::Enter => self.typing = false,
                _ => {
                    self.query.key(k, m);
                    self.scroll = 0;
                }
            }
            return true;
        }
        let cmd = m.cmd();
        match k {
            Key::Char(' ') => {
                self.toggle(cx);
                if self.full == Full::Video {
                    self.hud_until = cx.now_ms.wrapping_add(3000);
                }
            }
            Key::Right if cmd => self.next(cx),
            Key::Left if cmd => self.prev(cx),
            Key::Right => self.seek(cx, self.pos + 10_000),
            Key::Left => self.seek(cx, self.pos.saturating_sub(10_000)),
            Key::Up if cmd => cx.media.volume = (cx.media.volume + 100).min(1000),
            Key::Down if cmd => cx.media.volume = (cx.media.volume - 100).max(0),
            Key::Up | Key::Down if !self.page.is_empty() => {
                let i = self.sel.and_then(|s| self.page.iter().position(|&x| x == s));
                let n = self.page.len() as i32;
                let j = match (i, k) {
                    (None, _) => 0,
                    (Some(i), Key::Up) => (i as i32 - 1).max(0),
                    (Some(i), _) => (i as i32 + 1).min(n - 1),
                };
                self.sel = Some(self.page[j as usize]);
            }
            Key::Enter if self.sheet == Sheet::Convert => self.do_convert(cx),
            Key::Enter if matches!(self.sheet, Sheet::Eq | Sheet::Options) => self.sheet = Sheet::None,
            Key::Enter => {
                if let Some(s) = self.sel {
                    let l = if self.page.contains(&s) { self.page.clone() } else { vec![s] };
                    let k = l.iter().position(|&x| x == s).unwrap_or(0);
                    self.play_list(cx, &l, k);
                }
            }
            Key::Esc => {
                if self.sheet != Sheet::None {
                    self.sheet = Sheet::None;
                } else if self.full != Full::None {
                    self.full = Full::None;
                } else if self.mini {
                    self.mini = false;
                } else if self.panel != Panel::None {
                    self.panel = Panel::None;
                } else if self.detail.is_some() {
                    self.detail = None;
                } else {
                    return false;
                }
            }
            Key::Char(c) if cmd => {
                let c = c.to_ascii_lowercase();
                match c {
                    'f' => {
                        self.go(Nav::Search);
                        self.typing = true;
                    }
                    'l' => {
                        if let Some(c) = self.current() {
                            self.full = if self.song(c).is_some_and(|s| s.video) { Full::Video } else { Full::Now };
                        }
                    }
                    'u' => self.panel = if self.panel == Panel::Queue { Panel::None } else { Panel::Queue },
                    't' => self.panel = if self.panel == Panel::Lyrics { Panel::None } else { Panel::Lyrics },
                    'e' => self.open_sheet(Sheet::Eq),
                    'j' => self.open_sheet(Sheet::Options),
                    'm' if m.shift => self.mini = !self.mini,
                    'n' if m.shift => self.open_smart_sheet(None),
                    'n' => self.new_playlist(Vec::new()),
                    'b' => self.ab(),
                    'k' => self.subs_on = !self.subs_on,
                    ']' => self.speed_step(1),
                    '[' => self.speed_step(-1),
                    's' => {
                        let s = !self.q.shuffle;
                        self.set_shuffle(s);
                    }
                    'r' => self.q.repeat = self.q.repeat.cycle(),
                    'c' if m.shift => self.open_sheet(Sheet::Convert),
                    'd' => {
                        if let Some(i) = self.sel.or_else(|| self.current().and_then(|c| self.idx(c))) {
                            self.love(i);
                        }
                    }
                    '1'..='7' => {
                        let n = [Nav::Recent, Nav::Artists, Nav::Albums, Nav::Songs, Nav::Videos, Nav::Genres, Nav::Composers][(c as u8 - b'1') as usize];
                        self.go(n);
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        for w in core::mem::take(&mut self.pending) {
            self.preview(cx, &w);
        }
        // comandi dal Centro di controllo
        let cmd = core::mem::take(&mut cx.media.cmd);
        match cmd {
            1 => self.toggle(cx),
            2 => self.next(cx),
            3 => self.prev(cx),
            9 => {
                if let Some(t) = cx.media.track {
                    self.play_file(cx.fs, t);
                    self.start(cx);
                }
            }
            _ => {}
        }
        // stato condiviso con Centro di controllo e notifiche
        if let Some(c) = self.current() {
            let m = &mut *cx.media;
            if m.track != Some(c) || m.title.is_empty() {
                let s = self.song(c).cloned().unwrap_or_default();
                (m.track, m.title, m.artist) = (Some(c), s.title.clone(), s.artist().to_string());
            }
            (m.playing, m.dur) = (self.playing, self.dur());
        }
        self.now = cx.now_ms;
        if core::mem::take(&mut self.moved) && self.full == Full::Video && self.hud_until != u32::MAX {
            self.hud_until = cx.now_ms.wrapping_add(3000);
        }
        self.scan(cx.fs);
        if self.dirty && cx.now_ms.wrapping_sub(self.saved_ms) > 3000 {
            self.saved_ms = cx.now_ms;
            self.save(cx);
        }
        let dt = cx.now_ms.wrapping_sub(self.last_ms).min(500);
        self.last_ms = cx.now_ms;
        if let Some(t) = self.sleep_at {
            if (cx.now_ms.wrapping_sub(t) as i32) >= 0 {
                (self.sleep_at, self.opt.sleep) = (None, 0);
                if self.playing {
                    self.toggle(cx);
                }
            }
        }
        if !self.playing || self.current().is_none() {
            if core::mem::take(&mut self.claimed) {
                cx.media.out.release(AppKind::Music);
            }
            return cmd != 0 || self.toast.is_some();
        }
        let cur = self.current().unwrap();
        let rate = Self::rate(cx);
        if self.eng.as_ref().is_none_or(|e| e.rate != rate || (self.audio && e.key() != Some(&cur))) {
            self.load(cx);
        }
        let speed = self.opt.speed;
        if self.audio {
            let e = self.eng.as_mut().unwrap();
            e.crossfade = self.opt.crossfade * 1000;
            e.gapless = self.opt.gapless;
            e.set_eq(self.opt.eq_on, &self.opt.eq, self.opt.preamp);
            e.set_speed(speed);
            let live = cx.media.out.live();
            if live && !self.claimed {
                self.claimed = true;
                cx.media.out.claim(AppKind::Music);
            }
            let vol = cx.media.volume.clamp(0, 1000) as f32 / 1000.0;
            let mut lat = 0;
            match cx.media.out.sink(AppKind::Music) {
                Some(out) => {
                    // un quarto di secondo davanti alla scheda: gli effetti rispondono presto
                    let buffered = (out.rate() as usize).saturating_sub(out.room());
                    let want = (out.rate() as usize / 4).saturating_sub(buffered);
                    if want > 0 {
                        let mut buf = vec![0i16; want * 2];
                        e.render(&mut buf, vol);
                        out.write(&buf);
                    }
                    lat = ((out.rate() as usize).saturating_sub(out.room()) * 1000 / out.rate().max(1) as usize) as u32;
                }
                None if !live => {
                    let n = (dt as usize * e.rate as usize / 1000).max(1);
                    let mut buf = vec![0i16; n * 2];
                    e.render(&mut buf, vol);
                }
                None => {}
            }
            if let Some(k) = e.take_switched() {
                if self.q.next(true) != Some(k) {
                    // la coda è cambiata nel frattempo: si segue il motore
                    let _ = self.q.items.iter().position(|&x| x == k).map(|i| self.q.idx = i);
                }
                self.counted(cx, k);
                self.load_subs(cx, k);
            }
            let e = self.eng.as_ref().unwrap();
            if !e.ended() {
                self.pos = e.pos_ms().saturating_sub((lat as f32 * speed) as u32);
            } else {
                // il suono di un video può finire prima delle immagini: si va avanti a orologio
                self.audio = false;
                if self.pos + 250 >= self.dur() {
                    self.ended(cx);
                }
            }
        } else {
            self.pos += (dt as f32 * speed) as u32;
            if self.pos >= self.dur() {
                self.ended(cx);
            }
        }
        // il successivo, già aperto per dissolvenza e passaggio senza pause
        if self.audio && !self.opt.sleep_end {
            let peek = self.q.peek().copied();
            let e = self.eng.as_ref().unwrap();
            let (nk, left) = (e.next_key().copied(), e.left_ms());
            if nk.is_some() && nk != peek {
                self.eng.as_mut().unwrap().unqueue();
            } else if nk.is_none() && left < 8000 + self.opt.crossfade * 1000 {
                if let Some(n) = peek.filter(|&n| self.song(n).is_some_and(|s| !s.video)) {
                    if let Some(s) = self.src(cx, n, rate) {
                        let g = self.gain(cx, n);
                        self.eng.as_mut().unwrap().queue(n, s, g);
                    }
                }
            }
        }
        if let Some(a) = self.opt.ab_jump(self.pos) {
            self.seek(cx, a);
        }
        cx.media.pos = self.pos;
        true
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        let h = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|x| x.1.clone())?;
        let i = match h {
            Hit::Song(i) => i,
            Hit::Up(k) => {
                self.ctx_song = None;
                let _ = k;
                return Some(vec![MenuItem::new("Riproduci ora", "", 620 + k as u16).sym(Sym::Play), MenuItem::new("Togli dalla coda", "", 660 + k as u16).sym(Sym::Close)]);
            }
            _ => return None,
        };
        self.sel = Some(i);
        self.ctx_song = Some(i);
        let s = &self.lib.songs[i];
        let mut v = vec![
            MenuItem::new("Riproduci", "Invio", 600).sym(Sym::Play),
            MenuItem::new("Riproduci dopo", "", 601).sym(Sym::Queue),
            MenuItem::new("Riproduci per ultimo", "", 602),
            MenuItem::sep(),
            MenuItem::new(if s.loved { "Non amare più" } else { "Amato" }, "Cmd D", 603).sym(if s.loved { Sym::HeartFull } else { Sym::Heart }),
            MenuItem::new("Nuova playlist con il brano", "", 604).sym(Sym::Plus),
        ];
        for (k, p) in self.lib.playlists.iter().enumerate().take(8) {
            v.push(MenuItem::new(&format!("Aggiungi a «{}»", p.name), "", 700 + k as u16).sym(Sym::Playlist));
        }
        if let Nav::List(_) = self.nav {
            v.push(MenuItem::new("Togli dalla playlist", "", 605).sym(Sym::Minus));
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Converti…", "Cmd Maiusc C", 606).sym(Sym::Convert));
        v.push(MenuItem::new("Mostra nella cartella", "", 607).sym(Sym::Folder));
        let _ = cx;
        Some(v)
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let rep = match self.q.repeat {
            Repeat::Off => "Ripeti: no",
            Repeat::All => "Ripeti: tutto",
            Repeat::One => "Ripeti: uno",
        };
        vec![
            (
                "Brano",
                vec![
                    MenuItem::new("Nuova playlist", "Cmd N", 520).sym(Sym::Playlist),
                    MenuItem::new("Nuova playlist smart…", "Cmd Maiusc N", 521).sym(Sym::Gear),
                    MenuItem::sep(),
                    MenuItem::new("Amato", "Cmd D", 522).sym(Sym::Heart),
                    MenuItem::new("Converti…", "Cmd Maiusc C", 523).sym(Sym::Convert),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Barra laterale", "", 530).on(self.side),
                    MenuItem::new("In riproduzione", "Cmd L", 531).sym(Sym::Music),
                    MenuItem::new("Prossimi", "Cmd U", 532).on(self.panel == Panel::Queue).sym(Sym::Queue),
                    MenuItem::new("Testo", "Cmd T", 533).on(self.panel == Panel::Lyrics).sym(Sym::Lyrics),
                    MenuItem::new("Mini player", "Cmd Maiusc M", 534).on(self.mini).sym(Sym::MiniPlayer),
                    MenuItem::sep(),
                    MenuItem::new("Cerca", "Cmd F", 535).sym(Sym::Search),
                ],
            ),
            (
                "Controlli",
                vec![
                    MenuItem::new(if self.playing { "Pausa" } else { "Riproduci" }, "Spazio", 500),
                    MenuItem::new("Successivo", "Cmd →", 501),
                    MenuItem::new("Precedente", "Cmd ←", 502),
                    MenuItem::new("Avanti 10 secondi", "→", 507),
                    MenuItem::new("Indietro 10 secondi", "←", 508),
                    MenuItem::sep(),
                    MenuItem::new("Casuale", "Cmd S", 503).on(self.q.shuffle),
                    MenuItem::new(rep, "Cmd R", 504),
                    MenuItem::sep(),
                    MenuItem::new("Alza volume", "Cmd ↑", 505),
                    MenuItem::new("Abbassa volume", "Cmd ↓", 506),
                    MenuItem::new("Più veloce", "Cmd ]", 509),
                    MenuItem::new("Più lento", "Cmd [", 510),
                    MenuItem::new("Ripetizione A-B", "Cmd B", 511),
                    MenuItem::new("Sottotitoli", "Cmd K", 512).on(self.subs_on),
                    MenuItem::sep(),
                    MenuItem::new("Equalizzatore…", "Cmd E", 513).sym(Sym::Eq),
                    MenuItem::new("Opzioni di riproduzione…", "Cmd J", 514).sym(Sym::Sliders),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        let ctx = self.ctx_song.take().or(self.sel);
        match id {
            500 => self.toggle(cx),
            501 => self.next(cx),
            502 => self.prev(cx),
            503 => {
                let s = !self.q.shuffle;
                self.set_shuffle(s);
            }
            504 => self.q.repeat = self.q.repeat.cycle(),
            505 => cx.media.volume = (cx.media.volume + 100).min(1000),
            506 => cx.media.volume = (cx.media.volume - 100).max(0),
            507 => self.seek(cx, self.pos + 10_000),
            508 => self.seek(cx, self.pos.saturating_sub(10_000)),
            509 => self.speed_step(1),
            510 => self.speed_step(-1),
            511 => self.ab(),
            512 => self.subs_on = !self.subs_on,
            513 => self.open_sheet(Sheet::Eq),
            514 => self.open_sheet(Sheet::Options),
            520 => self.new_playlist(Vec::new()),
            521 => self.open_smart_sheet(None),
            522 => {
                if let Some(i) = ctx.or_else(|| self.current().and_then(|c| self.idx(c))) {
                    self.love(i);
                }
            }
            523 => self.open_sheet(Sheet::Convert),
            530 => self.side = !self.side,
            531 => self.full = Full::Now,
            532 => self.panel = if self.panel == Panel::Queue { Panel::None } else { Panel::Queue },
            533 => self.panel = if self.panel == Panel::Lyrics { Panel::None } else { Panel::Lyrics },
            534 => self.mini = !self.mini,
            535 => {
                self.go(Nav::Search);
                self.typing = true;
            }
            600..=607 => {
                let Some(i) = ctx else { return };
                let id_ = self.id(i);
                match id {
                    600 => {
                        let l = if self.page.contains(&i) { self.page.clone() } else { vec![i] };
                        let k = l.iter().position(|&x| x == i).unwrap_or(0);
                        self.play_list(cx, &l, k);
                    }
                    601 | 602 if self.current().is_none() => self.play_list(cx, &[i], 0),
                    601 => self.q.play_next(id_),
                    602 => self.q.play_later(id_),
                    603 => self.love(i),
                    604 => {
                        let p = self.lib.songs[i].path.clone();
                        self.new_playlist(vec![p]);
                    }
                    605 => {
                        if let Nav::List(k) = self.nav {
                            let p = self.lib.songs[i].path.clone();
                            if let Some(j) = self.lib.playlists[k].songs.iter().position(|x| *x == p) {
                                self.lib.playlists[k].songs.remove(j);
                                self.dirty = true;
                            }
                        }
                    }
                    606 => {
                        self.sel = Some(i);
                        self.open_sheet(Sheet::Convert);
                    }
                    _ => {
                        let parent = cx.fs.node(id_).parent;
                        cx.reqs.push(Req::Open(parent));
                    }
                }
            }
            620..=659 => {
                self.q.jump((id - 620) as usize);
                self.start(cx);
            }
            660..=699 => {
                self.q.remove((id - 660) as usize);
            }
            700..=799 => {
                let k = (id - 700) as usize;
                if let (Some(i), true) = (ctx, k < self.lib.playlists.len()) {
                    let p = self.lib.songs[i].path.clone();
                    self.lib.playlists[k].songs.push(p);
                    self.dirty = true;
                    let n = self.lib.playlists[k].name.clone();
                    self.toast(cx, format!("Aggiunto a «{n}»"));
                }
            }
            _ => {}
        }
    }
}

impl Music {
    fn nav_title(&self) -> &str {
        match self.nav {
            Nav::Recent => "Recenti",
            Nav::Artists => "Artisti",
            Nav::Albums => "Album",
            Nav::Songs => "Brani",
            Nav::Videos => "Video",
            Nav::Genres => "Generi",
            Nav::Composers => "Compositori",
            Nav::Playlists => "Playlist",
            Nav::List(k) => self.lib.playlists.get(k).map_or("Playlist", |p| p.name.as_str()),
            Nav::Smart(k) => self.lib.smart.get(k).map_or("Playlist", |p| p.name.as_str()),
            Nav::Search => "Cerca",
        }
    }

    /// Barra in basso nella finestra stretta: copertina, titolo, avanzamento.
    fn now_bar(&mut self, p: &mut Painter, cx: &mut Ctx, bar: Rect) {
        let th = *cx.th;
        let Some(c) = self.current() else { return };
        p.fill(bar, th.toolbar);
        p.fill(Rect::new(bar.x, bar.y, bar.w, 1), th.sep);
        let dur = self.dur().max(1);
        p.fill(Rect::new(bar.x, bar.y, (bar.w as i64 * self.pos as i64 / dur as i64) as i32, 2), th.accent);
        self.hit(Rect::new(bar.x, bar.y - 3, bar.w, 6), Hit::Seek);
        let k = bar.h - 10;
        let a = Rect::new(bar.x + 8, bar.y + 5, k, k);
        self.cover(p, cx, c, a, 4);
        let s = self.song(c).cloned().unwrap_or_default();
        let tw = bar.r() - a.r() - 20 - p.text_w(th.fs_small, "00:00 / 00:00");
        p.text_fit(a.r() + 8, a.y + (k - lh(th.fs) - lh(th.fs_small)) / 2, th.fs, &s.title, th.text, tw, Weight::Medium);
        p.text_fit(a.r() + 8, a.y + (k + lh(th.fs) - lh(th.fs_small)) / 2, th.fs_small, s.artist(), th.text2, tw, Weight::Regular);
        let t = format!("{} / {}", mmss(self.pos), mmss(dur));
        let w = p.text_w(th.fs_small, &t);
        p.text(bar.r() - w - 10, bar.y + (bar.h - lh(th.fs_small)) / 2, th.fs_small, &t, th.text2);
        self.hit(Rect::new(bar.x, bar.y + 4, bar.w, bar.h - 4), Hit::Ctl(11));
    }
}

#[cfg(test)]
mod tests {
    use crate::app::AppKind;
    use crate::fs::Kind;
    use crate::input::{Key, Mods};
    use crate::Desk;

    /// Un MP3 vero suona sull'uscita comune, il filmato va avanti col suo orologio,
    /// la conversione in FLAC crea il file accanto.
    #[test]
    fn plays_streams_video_and_converts() {
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        d.attach_audio(48_000);
        let data = |n: &str| std::fs::read(format!("{}/examples/data/musica/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        d.fs.add(d.fs.music, "brano.mp3", Kind::Blob(data("brano.mp3")), 1, 0);
        d.fs.add(d.fs.movies, "clip.webm", Kind::Blob(data("clip.webm")), 1, 0);
        let w = d.open(AppKind::Music, None);
        let mut t = 1100;
        let mut buf = vec![0i16; 9600];
        let mut run = |d: &mut Desk, n: u32| {
            for _ in 0..n {
                t += 100;
                d.tick(t);
                d.audio_fill(&mut buf);
            }
            buf.iter().map(|s| s.unsigned_abs()).max().unwrap()
        };
        run(&mut d, 2);
        d.app_of(w).unwrap().goto("file:brano.mp3");
        assert!(run(&mut d, 10) > 500, "l'MP3 suona");
        assert_eq!(d.media.title, "Lanterne sul porto");
        d.app_of(w).unwrap().goto("file:clip.webm");
        run(&mut d, 5);
        let p0 = d.media.pos;
        run(&mut d, 20);
        assert!(d.media.pos >= p0 + 1500, "il video avanza: {p0} → {}", d.media.pos);
        assert_eq!(d.media.title, "Onde di luce");
        d.app_of(w).unwrap().goto("converti:brano.mp3");
        run(&mut d, 1);
        d.key(Key::Enter, Mods::default());
        let f = d.fs.lookup(d.fs.music, "brano.flac").expect("FLAC creata");
        let Kind::Blob(b) = &d.fs.node(f).kind else { panic!() };
        assert_eq!(prisma::probe::probe(b).map(|i| i.format), Some("flac"));
        run(&mut d, 30);
        assert!(d.fs.lookup(d.fs.music, ".libreria.musica").is_some(), "libreria salvata");
    }

    #[test]
    fn m4a_aac_is_in_the_library_and_plays() {
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        d.attach_audio(48_000);
        let b = std::fs::read(format!("{}/../prisma/tests/data/aac_lc.m4a", env!("CARGO_MANIFEST_DIR"))).unwrap();
        d.fs.add(d.fs.music, "brano.m4a", Kind::Blob(b), 1, 0);
        let w = d.open(AppKind::Music, None);
        let mut t = 1100;
        let mut buf = vec![0i16; 9600];
        let mut run = |d: &mut Desk, n: u32| {
            for _ in 0..n {
                t += 100;
                d.tick(t);
                d.audio_fill(&mut buf);
            }
            buf.iter().map(|s| s.unsigned_abs()).max().unwrap()
        };
        run(&mut d, 2);
        d.app_of(w).unwrap().goto("file:brano.m4a");
        assert!(run(&mut d, 10) > 500, "l'AAC suona");
    }
}
