//! Kairos: le foto, alla Foto di Apple (macOS Sequoia). Barra laterale con Libreria, Ricordi,
//! Persone e animali, Luoghi, Preferiti, Recenti, Video, Importazioni, Nascosti, Eliminati di
//! recente, album e album smart; libreria per anni, mesi, giorni o tutte le foto con zoom;
//! ricerca con suggerimenti; visore con zoom, pellicola, pannello Informazioni (EXIF,
//! istogramma, luogo, persone, parole chiave, stelle, didascalia) e ritocchi veloci
//! (miglioramento automatico, filtri, ritagli, luce, colore, calore); presentazioni e ricordi
//! con Ken Burns e musica. «Modifica in Lumen» passa la foto allo sviluppo completo.
//!
//! Logica e metadati in `suite::kairos` (salvati in /Sistema/kairos.libreria); qui solo vista.
use crate::app::*;
use crate::art::Scene;
use crate::fs::{date_of, Fs, Id, Kind, ROOT};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::raster::Seg;
use crate::text::Weight;
use crate::theme::Theme;
use crate::ui::{self, TextField};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use suite::kairos::{self as k, Library, Memory, Photo, Place, Style, Zoom, CROPS, FILTERS, TRANSITIONS};

/// Sezioni della barra laterale e pagine di dettaglio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Library,
    Memories,
    People,
    Places,
    Favorites,
    Recents,
    Videos,
    Imports,
    Hidden,
    Deleted,
    Album(usize),
    Smart(usize),
    Shared,
    Search,
    Memory(usize),
    Person(usize),
    Place(usize),
}

/// Pannello a destra del visore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    None,
    Info,
    Edit,
}

/// Campo di testo in modifica.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Caption,
    Keyword,
    Person,
    Place,
    Album,
}

/// Bersagli dei clic, registrati mentre si disegna.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Side(View),
    NewAlbum,
    Pic(usize),
    Group(Zoom, u64),
    Card(View),
    Play(usize),
    Film(usize),
    Star(u8),
    Look(u8),
    Crop(u8),
    Slider(u8),
    Seg(u8),
    /// Schede di Modifica: Regola, Filtri, Ritaglia.
    Tab(u8),
    Btn(u8),
    Suggest(usize),
    Chip(Field, usize),
    Edit(Field),
    Scrim,
    Block,
    /// Ricordo: transizione e musica (0 tema, 1.. brani, `u16::MAX` niente).
    MemFx(u8),
    MemSong(u16),
    /// Importa: cartella sì/no; esporta: campo nome (0) o cartella (1).
    ImportDir(Id),
    ExField(u8),
}

// pulsanti (Hit::Btn)
const B_BACK: u8 = 1;
const B_INFO: u8 = 2;
const B_EDIT: u8 = 3;
const B_ROT: u8 = 4;
const B_FAV: u8 = 5;
const B_SHOW: u8 = 6;
const B_LUMEN: u8 = 7;
const B_DEL: u8 = 8;
const B_ZIN: u8 = 9;
const B_ZOUT: u8 = 10;
const B_IMPORT: u8 = 11;
const B_SEARCH: u8 = 12;
const B_PICKER: u8 = 13;
const B_AUTO: u8 = 14;
const B_RESET: u8 = 15;
const B_RESTORE_ALL: u8 = 16;
const B_PURGE_ALL: u8 = 17;
const B_DO_IMPORT: u8 = 18;
const B_CANCEL: u8 = 19;
const B_SAVE_SMART: u8 = 20;
const B_PREV: u8 = 21;
const B_NEXT: u8 = 22;
const B_PAUSE: u8 = 23;
const B_CLOSE: u8 = 24;
const B_FX: u8 = 25;
const B_SONG: u8 = 26;
const B_RESTORE: u8 = 27;
const B_EX_JPEG: u8 = 28;
const B_EX_PNG: u8 = 29;
const B_EX_GO: u8 = 30;

/// Lato delle celle per livello di zoom (Cmd + / Cmd -).
const LEVELS: [i32; 5] = [56, 84, 124, 176, 248];
/// Durata di una diapositiva e della transizione (ms).
const SLIDE: u32 = 3800;
const FADE: u32 = 800;

/// Presentazione o ricordo in riproduzione.
pub struct Show {
    pub items: Vec<usize>,
    pub i: usize,
    /// Inizio della diapositiva corrente (ms); in pausa, quanto ne era passato.
    t0: u32,
    pub paused: bool,
    /// Titolo e sottotitolo del ricordo (cartolina d'apertura).
    pub title: Option<(String, String)>,
    pub fx: usize,
    /// Brano: 0 = tema di Kairos, poi i brani veri di Musica; `None` senza musica.
    pub song: Option<usize>,
    feed: Option<suite::audio::Feeder>,
}

enum Tile {
    Head(String, String, i32),
    Pic(usize),
    /// Copertina con titolo: bersaglio, foto, titolo, sottotitolo, stile (0 anno, 1 mese, 2 ricordo, 3 luogo).
    Card(Hit, Option<usize>, String, String, u8),
    /// Persona: indice, copertina, nome, quante foto.
    Face(usize, Option<usize>, String, usize),
    /// Carta dei luoghi (o di uno solo).
    Map(Option<usize>),
    /// Riquadro informativo con pulsanti: testo, pulsanti.
    Bar(String, Vec<(u8, &'static str)>),
    Suggest(usize, String),
    Empty(Sym, &'static str, &'static str),
    /// Stile del film di un ricordo: transizioni e musica.
    Style(usize),
}

/// Foglio Esporta: JPEG o PNG, nome (con una foto sola), cartella, campo attivo.
pub struct ExportSheet {
    pub jpeg: bool,
    pub name: TextField,
    pub dir: TextField,
    focus: u8,
}

#[derive(Default)]
struct Lay {
    t: Vec<(Rect, Tile)>,
    h: i32,
}

pub struct Photos {
    pub lib: Library,
    /// Nodo del file di ogni foto (`None` se il file non c'è più).
    ids: Vec<Option<Id>>,
    store: Option<Id>,
    synced: Option<u32>,
    /// Ricordi, luoghi e persone calcolati (si rifanno a ogni modifica).
    mems: Vec<Memory>,
    places: Vec<Place>,
    people: Vec<(String, Vec<usize>)>,
    pub view: View,
    back: View,
    pub zoom: Zoom,
    pub level: usize,
    scroll: i32,
    side_scroll: i32,
    content_h: i32,
    area: Rect,
    jump: Option<u64>,
    pub open: Option<usize>,
    /// Foto della vista corrente, nell'ordine di navigazione del visore.
    list: Vec<usize>,
    pub sel: Vec<usize>,
    pub panel: Panel,
    /// Scheda di Modifica (0 Regola, 1 Filtri, 2 Ritaglia).
    edit_tab: u8,
    panel_scroll: i32,
    /// Zoom del visore in % dell'adattato e spostamento.
    vz: i32,
    pan: (i32, i32),
    grab: Option<(i32, i32, i32, i32)>,
    img: Rect,
    pub query: TextField,
    pub searching: bool,
    edit: Option<(Field, TextField)>,
    pub show: Option<Show>,
    pub importing: bool,
    /// Cartelle escluse dall'importazione e importazione in corso (file rimasti, quanti in tutto).
    import_off: Vec<Id>,
    job: Option<(Vec<Id>, usize)>,
    pub exporting: Option<ExportSheet>,
    picker: bool,
    narrow: bool,
    hits: Vec<(Rect, Hit)>,
    tool: Vec<(Rect, Hit)>,
    hot: Option<Hit>,
    hover_dirty: bool,
    mouse: (i32, i32),
    slider: Option<(Rect, u8)>,
    pics: BTreeMap<(usize, i32, i32, bool, u64), Bitmap>,
    hist: Option<(u64, [[u32; 64]; 3])>,
    toast: Option<(String, u32)>,
    now: u32,
    pending: Option<String>,
    pending_open: Option<Id>,
    /// Ultime foto eliminate o nascoste (Cmd Z le rimette).
    undo: Vec<usize>,
}

/// Impronta dei ritocchi (per la cache delle immagini sviluppate).
fn edit_key(p: &Photo) -> u64 {
    [p.exposure as u64 & 0xFFFF, p.saturation as u64 & 0xFFFF, p.warmth as u64 & 0xFFFF, p.turns as u64, p.crop as u64, p.look as u64, p.auto as u64].iter().fold(7, |h, &v| h.wrapping_mul(0x100_0000_01B3) ^ v)
}

fn to_image(b: &Bitmap) -> prisma::Image {
    prisma::Image { w: b.w as u32, h: b.h as u32, px: b.px.clone() }
}

fn to_bitmap(i: prisma::Image) -> Bitmap {
    Bitmap { w: i.w as i32, h: i.h as i32, px: i.px }
}

/// Ritaglio centrale di `b` alle proporzioni `w`×`h`, poi a quella misura.
fn cover(b: &Bitmap, w: i32, h: i32) -> Bitmap {
    let (cw, ch) = if b.w as i64 * h as i64 > b.h as i64 * w as i64 { ((b.h as i64 * w as i64 / h.max(1) as i64) as i32, b.h) } else { (b.w, (b.w as i64 * h as i64 / w.max(1) as i64) as i32) };
    let (x0, y0) = ((b.w - cw) / 2, (b.h - ch) / 2);
    let mut o = Bitmap::new(cw.max(1), ch.max(1), 0);
    for y in 0..o.h {
        let s = ((y0 + y) * b.w + x0) as usize;
        let d = (y * o.w) as usize;
        o.px[d..d + o.w as usize].copy_from_slice(&b.px[s..s + o.w as usize]);
    }
    if (o.w, o.h) == (w, h) {
        o
    } else {
        o.downscale(w, h)
    }
}

/// Date dei file (minuti dal 1/1/2026) come `AAAAMMGGhhmm`.
fn stamp_of(mins: u32) -> u64 {
    let (d, m, y, h, mi) = date_of(mins);
    k::stamp(y, m + 1, d, h, mi)
}

/// Metadati delle foto d'esempio (generate): luogo, parole chiave per scena.
fn scene_meta(s: Scene) -> (&'static str, &'static [&'static str]) {
    match s {
        Scene::Mountains => ("Cortina d'Ampezzo", &["montagna", "neve"]),
        Scene::Beach => ("Villasimius", &["mare", "estate"]),
        Scene::Forest => ("Foreste Casentinesi", &["bosco", "autunno"]),
        Scene::City => ("Milano", &["città", "notte"]),
        Scene::Flowers => ("Castelluccio", &["fiori", "primavera"]),
        Scene::Aurora => ("Livigno", &["cielo", "notte"]),
        Scene::Dunes => ("Piscinas", &["deserto", "sabbia"]),
        Scene::Sunset => ("Polignano a Mare", &["tramonto", "mare"]),
    }
}

const CAMERAS: [&str; 3] = ["Fujifilm X-T5", "Sony α7 IV", "iPhone 15 Pro"];

/// Il file è una foto o un video per Kairos.
fn is_media(k: &Kind) -> bool {
    matches!(k, Kind::Image { .. } | Kind::Video { .. }) || k.is_real_image() || k.is_real_video()
}

impl Photos {
    pub fn new(_fs: &Fs) -> Photos {
        Photos {
            lib: Library::default(),
            ids: Vec::new(),
            store: None,
            synced: None,
            mems: Vec::new(),
            places: Vec::new(),
            people: Vec::new(),
            view: View::Library,
            back: View::Library,
            zoom: Zoom::All,
            level: 2,
            scroll: 0,
            side_scroll: 0,
            content_h: 0,
            area: Rect::default(),
            jump: None,
            open: None,
            list: Vec::new(),
            sel: Vec::new(),
            panel: Panel::None,
            edit_tab: 0,
            panel_scroll: 0,
            vz: 100,
            pan: (0, 0),
            grab: None,
            img: Rect::default(),
            query: TextField::default(),
            searching: false,
            edit: None,
            show: None,
            importing: false,
            import_off: Vec::new(),
            job: None,
            exporting: None,
            picker: false,
            narrow: false,
            hits: Vec::new(),
            tool: Vec::new(),
            hot: None,
            hover_dirty: false,
            mouse: (0, 0),
            slider: None,
            pics: BTreeMap::new(),
            hist: None,
            toast: None,
            now: 0,
            pending: None,
            pending_open: None,
            undo: Vec::new(),
        }
    }

    // ------------------------------------------------------------------ libreria

    /// Allinea la libreria al file system: la carica (o la crea dalle Immagini e dai
    /// Filmati), ritrova i file, aggiunge le foto nuove delle Immagini, scade gli eliminati.
    fn sync(&mut self, cx: &mut Ctx) {
        if self.synced == Some(cx.fs.gen) {
            return;
        }
        let fs = &mut *cx.fs;
        let now = stamp_of(cx.now_min);
        let first = self.synced.is_none();
        if first {
            let sys = fs.resolve(ROOT, "/Sistema").filter(|&s| s != ROOT);
            self.store = sys.and_then(|s| fs.lookup(s, "kairos.libreria"));
            match self.store.and_then(|s| fs.bytes(s)).and_then(|b| core::str::from_utf8(b).ok()).and_then(|t| Library::from_text(t).ok()) {
                Some(l) => self.lib = l,
                None => self.seed(fs),
            }
            if self.store.is_none() {
                self.store = sys.map(|s| fs.add(s, "kairos.libreria", Kind::Blob(Vec::new()), 0, cx.now_min));
            }
        }
        // foto nuove nelle Immagini e nei Filmati
        let mut added = false;
        for root in [fs.pictures, fs.movies] {
            if root == ROOT {
                continue;
            }
            for id in fs.all_of(root, is_media) {
                let path = fs.path(id);
                if self.lib.index(&path).is_none() {
                    let p = Self::photo_of(fs, id, now);
                    self.lib.add(p);
                    added = true;
                }
            }
        }
        for gone in self.lib.expire(now) {
            if let Some(id) = fs.resolve(ROOT, &gone) {
                fs.trash_it(id);
            }
            added = true;
        }
        self.ids = self.lib.photos.iter().map(|p| fs.resolve(ROOT, &p.path).filter(|&i| !fs.node(i).is_dir())).collect();
        if added || first {
            self.derive();
            self.save(fs);
        }
        self.synced = Some(fs.gen);
    }

    /// Una foto nuova dal file: data, tipo, EXIF.
    fn photo_of(fs: &Fs, id: Id, now: u64) -> Photo {
        let n = fs.node(id);
        let mut p = Photo::new(&fs.path(id));
        p.date = stamp_of(n.mtime);
        p.import = now;
        p.fav = n.fav;
        p.video = matches!(n.kind, Kind::Video { .. }) || n.kind.is_real_video();
        if let Kind::Blob(b) = &n.kind {
            p.read_exif(b);
        }
        p
    }

    /// Prima apertura: libreria dalle Immagini e dai Filmati, con luoghi, persone e parole
    /// chiave per le foto d'esempio, un album dalla cartella Viaggi e qualche album smart.
    fn seed(&mut self, fs: &Fs) {
        self.lib = Library::default();
        for root in [fs.pictures, fs.movies] {
            if root == ROOT {
                continue;
            }
            for id in fs.all_of(root, is_media) {
                let n = fs.node(id);
                let mut p = Self::photo_of(fs, id, stamp_of(n.mtime + 60));
                if let Kind::Image { scene, seed, cap: 0, .. } | Kind::Video { scene, seed, cap: 0, .. } = n.kind {
                    let (place, tags) = scene_meta(scene);
                    p.place = place.into();
                    p.gps = k::place_gps(place);
                    p.tags = tags.iter().map(|t| t.to_string()).collect();
                    p.camera = CAMERAS[seed as usize % 3].into();
                    p.stars = [0, 4, 0, 5, 3, 0, 4][seed as usize % 7];
                    if seed % 4 == 1 {
                        p.people.push("Anna".into());
                    }
                    if seed % 5 == 2 {
                        p.people.push("Luca".into());
                    }
                    if matches!(scene, Scene::Flowers | Scene::Forest | Scene::Beach) && seed % 2 == 0 {
                        p.people.push("Pepe".into());
                    }
                    if seed == 0 {
                        p.caption = "Prima luce sulle Tofane".into();
                    }
                }
                self.lib.add(p);
            }
        }
        if let Some(v) = fs.lookup(fs.pictures, "Viaggi") {
            let photos = fs.all_of(v, is_media).iter().map(|&i| fs.path(i)).collect();
            self.lib.albums.push(k::Album { name: "Viaggi".into(), photos });
        }
        let pets: Vec<String> = self.lib.photos.iter().filter(|p| p.people.iter().any(|x| x == "Pepe")).map(|p| p.path.clone()).collect();
        self.lib.albums.push(k::Album { name: "Pepe".into(), photos: pets });
        for (name, rules) in [("Le migliori", vec!["stelle>=4"]), ("Montagna", vec!["parola=montagna"]), ("Ritoccate", vec!["ritoccata"])] {
            self.lib.smart.push(k::Smart { name: name.into(), any: false, rules: rules.into_iter().map(String::from).collect() });
        }
    }

    /// Ricalcola ricordi, luoghi e persone.
    fn derive(&mut self) {
        self.mems = self.lib.memories();
        self.places = self.lib.places();
        self.people = self.lib.people();
        self.hist = None;
    }

    fn save(&mut self, fs: &mut Fs) {
        if let Some(s) = self.store.filter(|&s| fs.exists(s)) {
            fs.write(s, self.lib.to_text().into_bytes());
        }
    }

    /// Dopo ogni modifica: viste ricalcolate e libreria salvata.
    fn changed(&mut self, cx: &mut Ctx) {
        self.derive();
        self.save(cx.fs);
    }

    fn photo(&self, i: usize) -> &Photo {
        &self.lib.photos[i]
    }

    fn id(&self, i: usize) -> Option<Id> {
        self.ids.get(i).copied().flatten()
    }

    /// Foto di una vista, nell'ordine in cui si mostrano.
    fn items(&self, fs: &Fs, v: View) -> Vec<usize> {
        let l = &self.lib;
        let ok = |i: &usize| self.id(*i).is_some();
        let mut v: Vec<usize> = match v {
            View::Library => l.matching(|_| true),
            View::Favorites => l.matching(|p| p.fav),
            View::Videos => l.matching(|p| p.video),
            View::Recents => fs.recents.iter().rev().filter_map(|&id| self.ids.iter().position(|&x| x == Some(id))).filter(|&i| l.photos[i].visible()).collect(),
            View::Imports => {
                let mut v = l.matching(|_| true);
                v.sort_by_key(|&i| core::cmp::Reverse((l.photos[i].import, l.photos[i].date)));
                v
            }
            View::Hidden => (0..l.photos.len()).filter(|&i| l.photos[i].hidden && l.photos[i].deleted == 0).collect(),
            View::Deleted => {
                let mut v: Vec<usize> = (0..l.photos.len()).filter(|&i| l.photos[i].deleted > 0).collect();
                v.sort_by_key(|&i| l.photos[i].deleted);
                v
            }
            View::Album(a) => l.albums.get(a).map_or(Vec::new(), |a| l.album_items(a)),
            View::Smart(a) => l.smart.get(a).map_or(Vec::new(), |a| l.smart_items(a)),
            View::Search => l.search(&self.query.text),
            View::Memory(m) => self.mems.get(m).map_or(Vec::new(), |m| m.items.clone()),
            View::Person(p) => self.people.get(p).map_or(Vec::new(), |p| p.1.clone()),
            View::Place(p) => self.places.get(p).map_or(Vec::new(), |p| p.items.clone()),
            View::Memories | View::People | View::Places | View::Shared => Vec::new(),
        };
        v.retain(ok);
        v
    }

    fn view_name(&self, v: View) -> String {
        match v {
            View::Library => "Libreria".into(),
            View::Memories => "Ricordi".into(),
            View::People => "Persone e animali".into(),
            View::Places => "Luoghi".into(),
            View::Favorites => "Preferiti".into(),
            View::Recents => "Recenti".into(),
            View::Videos => "Video".into(),
            View::Imports => "Importazioni".into(),
            View::Hidden => "Nascosti".into(),
            View::Deleted => "Eliminati di recente".into(),
            View::Album(a) => self.lib.albums.get(a).map_or(String::new(), |a| a.name.clone()),
            View::Smart(a) => self.lib.smart.get(a).map_or(String::new(), |a| a.name.clone()),
            View::Shared => "Album condivisi".into(),
            View::Search => "Ricerca".into(),
            View::Memory(m) => self.mems.get(m).map_or(String::new(), |m| m.title.clone()),
            View::Person(p) => self.people.get(p).map_or(String::new(), |p| p.0.clone()),
            View::Place(p) => self.places.get(p).map_or(String::new(), |p| p.name.clone()),
        }
    }

    fn view_sym(v: View) -> Sym {
        match v {
            View::Library => Sym::Photo,
            View::Memories | View::Memory(_) => Sym::Memories,
            View::People | View::Person(_) => Sym::People,
            View::Places | View::Place(_) => Sym::Pin,
            View::Favorites => Sym::Heart,
            View::Recents => Sym::Clock,
            View::Videos => Sym::Film,
            View::Imports => Sym::Import,
            View::Hidden => Sym::EyeSlash,
            View::Deleted => Sym::Trash,
            View::Album(_) => Sym::Albums,
            View::Smart(_) => Sym::Gear,
            View::Shared => Sym::Cloud,
            View::Search => Sym::Search,
        }
    }

    /// Voci della barra laterale: (intestazione, vista).
    fn side_entries(&self) -> Vec<(Option<&'static str>, View)> {
        let mut v = vec![
            (Some("Foto"), View::Library),
            (None, View::Memories),
            (None, View::People),
            (None, View::Places),
            (Some("In evidenza"), View::Favorites),
            (None, View::Recents),
            (None, View::Videos),
            (Some("Utilità"), View::Imports),
            (None, View::Hidden),
            (None, View::Deleted),
            (Some("Album"), View::Shared),
        ];
        v.extend((0..self.lib.albums.len()).map(|a| (None, View::Album(a))));
        v.extend((0..self.lib.smart.len()).map(|a| (None, View::Smart(a))));
        v
    }

    /// Va a una vista; dai dettagli si torna alla vista madre.
    pub fn go(&mut self, v: View) {
        if matches!(v, View::Memory(_) | View::Person(_) | View::Place(_)) {
            self.back = self.view;
        }
        self.view = v;
        self.scroll = 0;
        self.sel.clear();
        self.picker = false;
        self.open = None;
        self.edit = None;
    }

    /// File da importare: foto e video fuori dalla libreria (Download, Scrivania, Documenti...).
    fn candidates(&self, fs: &Fs) -> Vec<Id> {
        fs.all_of(fs.home, is_media).into_iter().filter(|&id| !self.ids.contains(&Some(id))).collect()
    }

    /// Da importare, per cartella (Download, Scrivania, Documenti e le loro sottocartelle).
    fn sources(&self, fs: &Fs) -> Vec<(Id, Vec<Id>)> {
        let mut v: Vec<(Id, Vec<Id>)> = Vec::new();
        for id in self.candidates(fs) {
            let d = fs.node(id).parent;
            match v.iter_mut().find(|x| x.0 == d) {
                Some(x) => x.1.push(id),
                None => v.push((d, vec![id])),
            }
        }
        v
    }

    /// Avvia l'importazione delle cartelle scelte: qualche file per fotogramma, con l'avanzamento.
    fn import_all(&mut self, cx: &mut Ctx) {
        let files: Vec<Id> = self.sources(cx.fs).into_iter().filter(|s| !self.import_off.contains(&s.0)).flat_map(|s| s.1).rev().collect();
        if files.is_empty() {
            self.importing = false;
            return;
        }
        let n = files.len();
        self.job = Some((files, n));
    }

    /// Un passo dell'importazione; alla fine la vista Importazioni.
    fn import_step(&mut self, cx: &mut Ctx) {
        let Some((mut files, n)) = self.job.take() else { return };
        let now = stamp_of(cx.now_min);
        for _ in 0..3 {
            let Some(id) = files.pop() else { break };
            if cx.fs.exists(id) {
                let p = Self::photo_of(cx.fs, id, now);
                self.lib.add(p);
                self.ids.push(Some(id));
            }
        }
        if files.is_empty() {
            self.importing = false;
            self.changed(cx);
            self.toast(format!("{n} elementi importati"));
            self.go(View::Imports);
        } else {
            self.job = Some((files, n));
        }
    }

    fn toast(&mut self, s: String) {
        self.toast = Some((s, self.now));
    }

    // ------------------------------------------------------------------ immagini

    /// Foto `i` sviluppata con i ritocchi di `p`, a `w`×`h` pixel: riempita (ritaglio
    /// centrale) o adattata (proporzioni sue). In cache.
    fn pic(&mut self, cx: &mut Ctx, i: usize, p: &Photo, w: i32, h: i32, fill: bool) -> &Bitmap {
        let key = (i, w, h, fill, edit_key(p));
        if !self.pics.contains_key(&key) {
            // sopra le ~570 celle della griglia più fitta a 1920×1080, se no si svuota a ogni fotogramma
            if self.pics.len() > 1200 {
                self.pics.clear();
            }
            let b = self.render(cx, i, p, w.clamp(1, 2400), h.clamp(1, 1600), fill);
            self.pics.insert(key, b);
        }
        &self.pics[&key]
    }

    fn render(&self, cx: &mut Ctx, i: usize, p: &Photo, w: i32, h: i32, fill: bool) -> Bitmap {
        let Some(id) = self.id(i) else { return Bitmap::new(w, h, 0xFF8E8E93) };
        let (mut aw, mut ah) = aspect(cx.fs, id);
        let odd = p.turns % 2 == 1;
        if odd {
            core::mem::swap(&mut aw, &mut ah);
        }
        // proporzioni dopo il ritaglio
        let (cw, ch) = match CROPS[p.crop as usize % CROPS.len()] {
            (_, 0, _) => (aw, ah),
            (_, a, b) => {
                let (a, b) = (a as i32, b as i32);
                if aw as i64 * b as i64 > ah as i64 * a as i64 {
                    (ah * a / b, ah)
                } else {
                    (aw, aw * b / a)
                }
            }
        };
        let (cw, ch) = (cw.max(1) as i64, ch.max(1) as i64);
        // scala per riempire o adattare, poi la misura della sorgente prima del ritaglio
        let s = if fill == (cw * h as i64 > ch * w as i64) { (h as i64 * 1024 / ch).max(1) } else { (w as i64 * 1024 / cw).max(1) };
        let (sw, sh) = (((aw as i64 * s) >> 10).clamp(1, 2400) as i32, ((ah as i64 * s) >> 10).clamp(1, 1600) as i32);
        let (sw, sh) = if odd { (sh, sw) } else { (sw, sh) };
        let src = cx.thumbs.get(cx.fs, id, sw, sh);
        let dev = if p.edited() { to_bitmap(p.develop(&to_image(src))) } else { src.clone() };
        if fill {
            cover(&dev, w, h)
        } else {
            dev
        }
    }

    /// Disegna la foto `i` a riempire `r` (angoli `rad`).
    fn draw_pic(&mut self, cx: &mut Ctx, p: &mut Painter, i: usize, r: Rect, rad: i32) {
        let d = p.dev(r);
        if d.w <= 0 || d.h <= 0 {
            return;
        }
        let ph = self.lib.photos[i].clone();
        let b = self.pic(cx, i, &ph, d.w, d.h, true);
        p.image(b, r, rad);
    }

    // ------------------------------------------------------------------ disegno della griglia

    fn cell_size(&self) -> i32 {
        LEVELS[self.level.min(LEVELS.len() - 1)] * if self.narrow { 3 } else { 4 } / 4
    }

    /// Griglia quadrata di `items` a partire da `l.h`.
    fn grid(&self, l: &mut Lay, items: &[usize], x: i32, w: i32, cell: i32, gap: i32) {
        let cols = ((w + gap) / (cell + gap)).max(1);
        let cw = (w - (cols - 1) * gap) / cols;
        for (n, &i) in items.iter().enumerate() {
            let (c, r) = (n as i32 % cols, n as i32 / cols);
            l.t.push((Rect::new(x + c * (cw + gap), l.h + r * (cw + gap), cw, cw), Tile::Pic(i)));
        }
        l.h += (items.len() as i32 + cols - 1) / cols * (cw + gap);
    }

    /// Mosaico di un giorno: la foto migliore grande (2×2), le altre intorno.
    fn mosaic(&self, l: &mut Lay, items: &[usize], x: i32, w: i32, cell: i32, gap: i32) {
        let cols = ((w + gap) / (cell + gap)).max(1);
        if items.len() < 3 || cols < 4 {
            return self.grid(l, items, x, w, cell, gap);
        }
        let cw = (w - (cols - 1) * gap) / cols;
        let best = self.lib.key_photo(items).unwrap_or(items[0]);
        l.t.push((Rect::new(x, l.h, cw * 2 + gap, cw * 2 + gap), Tile::Pic(best)));
        let (mut c, mut r) = (2, 0);
        for &i in items.iter().filter(|&&i| i != best) {
            l.t.push((Rect::new(x + c * (cw + gap), l.h + r * (cw + gap), cw, cw), Tile::Pic(i)));
            c += 1;
            if c == cols {
                c = if r == 0 { 2 } else { 0 };
                r += 1;
            }
        }
        l.h += (r + (c > 0) as i32).max(2) * (cw + gap);
    }

    /// Copertine in colonne di almeno `min` punti, proporzioni `num`/`den`.
    fn cards(&self, l: &mut Lay, cards: Vec<(Hit, Option<usize>, String, String)>, style: u8, x: i32, w: i32, min: i32, (num, den): (i32, i32)) {
        let gap = if self.narrow { 10 } else { 16 };
        let cols = ((w + gap) / (min + gap)).clamp(1, 4).min(cards.len().max(1) as i32);
        let cw = (w - (cols - 1) * gap) / cols;
        let ch = cw * den / num;
        let n = cards.len() as i32;
        for (k, (hit, cover, t, s)) in cards.into_iter().enumerate() {
            let (c, r) = (k as i32 % cols, k as i32 / cols);
            l.t.push((Rect::new(x + c * (cw + gap), l.h + r * (ch + gap), cw, ch), Tile::Card(hit, cover, t, s, style)));
        }
        l.h += (n + cols - 1) / cols * (ch + gap);
    }

    /// Impaginazione della vista corrente (coordinate del contenuto, y da 0).
    fn layout(&mut self, cx: &mut Ctx, p: &mut Painter, w: i32) -> Lay {
        let th = *cx.th;
        let mut l = Lay::default();
        let pad = if self.narrow { 10 } else { 20 };
        let (x, w) = (pad, w - 2 * pad);
        let big = if self.narrow { th.fs_title + 6 } else { th.fs * 2 };
        let area_h = self.area.h;
        let eh = |l: &Lay| (area_h - l.h - pad).max(150);
        l.h = pad / 2;
        let items = self.items(cx.fs, self.view);
        self.list = items.clone();
        let cell = self.cell_size();
        let count = |n: usize| match n {
            1 => "1 elemento".to_string(),
            n => format!("{n} elementi"),
        };
        let head = |l: &mut Lay, t: String, s: String, size: i32| {
            let h = size * 5 / 4 + if s.is_empty() { 8 } else { th.fs_small * 5 / 4 + 12 };
            l.t.push((Rect::new(x, l.h, w, h), Tile::Head(t, s, size)));
            l.h += h + 4;
        };
        match self.view {
            View::Library => match self.zoom {
                Zoom::Years | Zoom::Months => {
                    let z = if self.zoom == Zoom::Years { Zoom::Months } else { Zoom::Days };
                    let cards = self.lib.groups(&items, self.zoom).into_iter().map(|g| (Hit::Group(z, g.key), self.lib.key_photo(&g.items), g.title, if g.sub.is_empty() { count(g.items.len()) } else { g.sub })).collect();
                    let (min, a) = if self.zoom == Zoom::Years { (300, (16, 9)) } else { (380, (16, 10)) };
                    self.cards(&mut l, cards, (self.zoom == Zoom::Months) as u8, x, w, if self.narrow { 200 } else { min }, a);
                }
                Zoom::Days => {
                    for g in self.lib.groups(&items, Zoom::Days) {
                        let key = g.key;
                        if self.jump.is_some_and(|j| j == key / 100) {
                            self.scroll = l.h;
                            self.jump = None;
                        }
                        head(&mut l, g.title, g.sub, th.fs_title + 2);
                        match g.items.len() {
                            1 | 2 => {
                                let n = g.items.len() as i32;
                                // tutta la larghezza, ritagliate a riempire come in Giorni di Foto
                                let cw = (w - 4 * (n - 1)) / n;
                                let ch = (cw * 2 / 3).min(if n == 1 { 420 } else { 300 });
                                for (k, &i) in g.items.iter().enumerate() {
                                    l.t.push((Rect::new(x + k as i32 * (cw + 4), l.h, cw, ch), Tile::Pic(i)));
                                }
                                l.h += ch + 4;
                            }
                            _ => self.mosaic(&mut l, &g.items, x, w, cell * 3 / 4, 3),
                        }
                        l.h += 14;
                    }
                }
                Zoom::All => {
                    l.h = 0;
                    self.grid(&mut l, &items, 0, w + 2 * pad, cell, 2);
                }
            },
            View::Memories => {
                head(&mut l, "Ricordi".into(), "Creati da Kairos con le tue foto".into(), big);
                if self.mems.is_empty() {
                    l.t.push((Rect::new(x, l.h, w, eh(&l)), Tile::Empty(Sym::Memories, "Ancora nessun ricordo", "Kairos crea i ricordi da sé quando ci sono abbastanza foto di un luogo, di una persona o di un mese.")));
                } else {
                    let cards = self.mems.iter().enumerate().map(|(i, m)| (Hit::Card(View::Memory(i)), self.lib.key_photo(&m.items), m.title.clone(), m.sub.clone())).collect();
                    self.cards(&mut l, cards, 2, x, w, if self.narrow { 180 } else { 260 }, if self.narrow { (4, 3) } else { (4, 5) });
                }
            }
            View::People => {
                head(&mut l, "Persone e animali".into(), String::new(), big);
                l.t.push((Rect::new(x, l.h, w, 0), Tile::Bar("Kairos non riconosce ancora i volti: dai un nome a chi c'è nella foto dal pannello Informazioni (Cmd I).".into(), vec![])));
                l.h += 64;
                if self.people.is_empty() {
                    l.t.push((Rect::new(x, l.h, w, eh(&l)), Tile::Empty(Sym::People, "Nessuna persona", "Apri una foto, mostra le informazioni e aggiungi un nome sotto «Persone».")));
                }
                let d = if self.narrow { 76 } else { 112 };
                let cols = ((w + 16) / (d + 28)).max(1);
                let cw = w / cols;
                for (n, (name, it)) in self.people.iter().enumerate() {
                    let (c, r) = (n as i32 % cols, n as i32 / cols);
                    l.t.push((Rect::new(x + c * cw, l.h + r * (d + th.fs * 3 + 16), cw, d + th.fs * 3), Tile::Face(n, self.lib.key_photo(it), name.clone(), it.len())));
                }
                l.h += (self.people.len() as i32 + cols - 1) / cols * (d + th.fs * 3 + 16);
            }
            View::Places => {
                let mh = if self.narrow { 150 } else { (self.area.h * 55 / 100).max(240) };
                l.t.push((Rect::new(0, 0, w + 2 * pad, mh), Tile::Map(None)));
                l.h = mh + 16;
                head(&mut l, "Luoghi".into(), format!("{} luoghi", self.places.len()), th.fs_title + 4);
                let cards = self.places.iter().enumerate().map(|(i, pl)| (Hit::Card(View::Place(i)), self.lib.key_photo(&pl.items), pl.name.clone(), count(pl.items.len()))).collect();
                self.cards(&mut l, cards, 3, x, w, if self.narrow { 130 } else { 180 }, (1, 1));
            }
            View::Imports => {
                let c = self.candidates(cx.fs).len();
                if c > 0 {
                    l.t.push((Rect::new(x, l.h, w, 0), Tile::Bar(format!("{c} foto e video nuovi in Download, Scrivania e Documenti."), vec![(B_IMPORT, "Importa…")])));
                    l.h += 64;
                }
                for g in self.lib.group_by(&items, |p| p.import / 10_000) {
                    head(&mut l, format!("Importate il {}", k::fmt_day(self.lib.photos[g.items[0]].import)), count(g.items.len()), th.fs_title + 2);
                    self.grid(&mut l, &g.items, x, w, cell * 3 / 4, 3);
                    l.h += 14;
                }
            }
            View::Deleted => {
                head(&mut l, "Eliminati di recente".into(), String::new(), big);
                let btn = if items.is_empty() { vec![] } else { vec![(B_RESTORE_ALL, "Ripristina tutto"), (B_PURGE_ALL, "Elimina tutto")] };
                l.t.push((Rect::new(x, l.h, w, 0), Tile::Bar(format!("Le foto restano qui {} giorni, poi vanno nel Cestino.", k::KEEP_DAYS), btn)));
                l.h += 64;
                if items.is_empty() {
                    l.t.push((Rect::new(x, l.h, w, eh(&l)), Tile::Empty(Sym::Trash, "Nessun elemento eliminato", "Le foto eliminate si possono ripristinare per trenta giorni.")));
                }
                self.grid(&mut l, &items, x, w, cell, 3);
            }
            View::Shared => {
                head(&mut l, "Album condivisi".into(), String::new(), big);
                l.t.push((Rect::new(x, l.h, w, eh(&l)), Tile::Empty(Sym::Cloud, "Condividi con chi vuoi", "Gli album condivisi arriveranno con l'account HaikuOS: per ora esporta le foto dal menu Archivio e mandale come preferisci.")));
                l.h += eh(&l);
            }
            View::Search => {
                let s = self.lib.suggest(&self.query.text);
                head(&mut l, format!("«{}»", self.query.text.trim()), count(items.len()), big);
                let mut cx0 = x;
                for (n, (cat, t, c)) in s.iter().enumerate() {
                    let label = format!("{t}  {c}");
                    let tw = p.text_w(th.fs_small, &label) + p.text_w(th.fs_small, cat) + 34;
                    if cx0 + tw > x + w {
                        cx0 = x;
                        l.h += th.fs * 2 + 8;
                    }
                    l.t.push((Rect::new(cx0, l.h, tw, th.fs * 2), Tile::Suggest(n, format!("{cat}\t{label}"))));
                    cx0 += tw + 8;
                }
                if !s.is_empty() {
                    l.h += th.fs * 2 + 16;
                }
                if items.is_empty() {
                    l.t.push((Rect::new(x, l.h, w, eh(&l)), Tile::Empty(Sym::Search, "Nessun risultato", "Prova con un luogo, una persona, un mese, una parola chiave o una fotocamera.")));
                }
                self.grid(&mut l, &items, x, w, cell, 3);
            }
            View::Smart(a) => {
                let s = self.lib.smart.get(a).map_or(String::new(), |s| format!("{} · {}", count(items.len()), s.rules.iter().map(|r| rule_text(r)).collect::<Vec<_>>().join(if s.any { " o " } else { " e " })));
                head(&mut l, self.view_name(self.view), s, big);
                self.grid(&mut l, &items, x, w, cell, 3);
            }
            v => {
                let (sym, t, b): (Sym, &str, &str) = match v {
                    View::Favorites => (Sym::Heart, "Nessun preferito", "Tocca il cuore di una foto (o premi «.») per ritrovarla qui."),
                    View::Recents => (Sym::Clock, "Niente di recente", "Le foto che apri compaiono qui."),
                    View::Videos => (Sym::Film, "Nessun video", "I filmati della libreria compaiono qui."),
                    View::Hidden => (Sym::EyeSlash, "Nessuna foto nascosta", "Le foto nascoste (Cmd L) non compaiono nella libreria né nei ricordi."),
                    View::Album(_) => (Sym::Albums, "Album vuoto", "Aggiungi foto con il clic destro, «Aggiungi a…»."),
                    _ => (Sym::Photo, "Nessuna foto", "Importa foto e video con il pulsante +."),
                };
                let sub = match v {
                    View::Memory(m) => self.mems.get(m).map_or(String::new(), |m| format!("{} · {}", m.sub, count(m.items.len()))),
                    View::Place(_) | View::Person(_) => {
                        let (a, b) = (items.iter().map(|&i| self.photo(i).date).min().unwrap_or(0), items.iter().map(|&i| self.photo(i).date).max().unwrap_or(0));
                        format!("{} · {}", count(items.len()), k::fmt_span(a, b))
                    }
                    _ => count(items.len()),
                };
                if let View::Memory(m) = v {
                    let hero = if self.narrow { 150 } else { 300 };
                    l.t.push((Rect::new(x, l.h, w, hero), Tile::Card(Hit::Play(m), self.lib.key_photo(&items), self.view_name(v), sub, 4)));
                    l.h += hero + 14;
                    let sh = 2 * (th.fs + 14) + 18 + if self.narrow { th.fs + 14 } else { 0 };
                    l.t.push((Rect::new(x, l.h, w, sh), Tile::Style(m)));
                    l.h += sh + 12;
                } else {
                    if let View::Place(n) = v {
                        let mh = if self.narrow { 110 } else { 200 };
                        l.t.push((Rect::new(x, l.h, w, mh), Tile::Map(Some(n))));
                        l.h += mh + 16;
                    }
                    head(&mut l, self.view_name(v), sub, big);
                }
                if items.is_empty() {
                    l.t.push((Rect::new(x, l.h, w, eh(&l)), Tile::Empty(sym, t, b)));
                }
                self.grid(&mut l, &items, x, w, cell, 3);
            }
        }
        l.h += pad;
        l
    }

    fn draw_grid(&mut self, cx: &mut Ctx, p: &mut Painter, area: Rect) {
        let th = *cx.th;
        let lay = self.layout(cx, p, area.w);
        self.content_h = lay.h;
        self.scroll = self.scroll.clamp(0, (lay.h - area.h).max(0));
        let (ox, oy) = (area.x, area.y - self.scroll);
        let old = p.clip_to(area);
        for (r, t) in &lay.t {
            let r = r.offset(ox, oy);
            if r.b() < area.y - 40 || r.y > area.b() + 40 {
                continue;
            }
            match t {
                Tile::Head(t, s, size) => {
                    p.text_fit(r.x, r.y, *size, t, th.text, r.w, Weight::Bold);
                    if !s.is_empty() {
                        p.text_fit(r.x, r.y + size * 5 / 4 + 2, th.fs_small, s, th.text2, r.w, Weight::Regular);
                    }
                }
                Tile::Pic(i) => self.draw_cell(cx, p, *i, r),
                Tile::Card(hit, cover, t, s, style) => self.draw_card(cx, p, r, *hit, *cover, t, s, *style),
                Tile::Face(n, cover, name, c) => {
                    let d = r.w.min(r.h - th.fs * 3);
                    let cr = Rect::new(r.cx() - d / 2, r.y, d, d);
                    let hot = self.hot == Some(Hit::Card(View::Person(*n)));
                    if hot {
                        p.circle(cr.cx(), cr.cy(), d / 2 + 4, fade(th.accent, 90));
                    }
                    match cover {
                        Some(i) => self.draw_pic(cx, p, *i, cr, d / 2),
                        None => p.circle(cr.cx(), cr.cy(), d / 2, th.sel_soft),
                    }
                    p.text_center(Rect::new(r.x, cr.b() + 6, r.w, th.fs + 4), th.fs, name, th.text, Weight::Medium);
                    p.text_center(Rect::new(r.x, cr.b() + 8 + th.fs + 2, r.w, th.fs_small + 4), th.fs_small, &format!("{c} foto"), th.text2, Weight::Regular);
                    self.hits.push((r, Hit::Card(View::Person(*n))));
                }
                Tile::Map(f) => self.draw_map(cx, p, r, *f),
                Tile::Bar(text, btns) => {
                    let bw: Vec<i32> = btns.iter().map(|b| p.text_w(th.fs, b.1) + 24).collect();
                    let tw = r.w - 32 - bw.iter().map(|w| w + 8).sum::<i32>();
                    let lines = ui::wrap(p, text, th.fs_small, tw.max(80));
                    let h = (lines.len() as i32 * (th.fs_small + 5) + 22).max(th.fs + 26);
                    let br = Rect::new(r.x, r.y, r.w, h);
                    ui::group(p, br, &th);
                    for (n, s) in lines.iter().enumerate() {
                        p.text(br.x + 16, br.y + (h - lines.len() as i32 * (th.fs_small + 5)) / 2 + n as i32 * (th.fs_small + 5), th.fs_small, s, th.text2);
                    }
                    let mut bx = br.r() - 12;
                    for ((id, label), w) in btns.iter().zip(bw).rev() {
                        bx -= w;
                        let b = Rect::new(bx, br.cy() - (th.fs + 12) / 2, w, th.fs + 12);
                        ui::button(p, b, label, *id == B_IMPORT || *id == B_RESTORE_ALL, &th);
                        self.hits.push((b, Hit::Btn(*id)));
                        bx -= 8;
                    }
                }
                Tile::Suggest(n, s) => {
                    let (cat, label) = s.split_once('\t').unwrap_or(("", s));
                    let hot = self.hot == Some(Hit::Suggest(*n));
                    p.rrect(r, r.h / 2, if hot { fade(th.accent, 60) } else { th.sel_soft });
                    let cw = p.text_w(th.fs_small, cat);
                    p.text(r.x + 12, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, cat, th.text2);
                    p.text_ex(r.x + 22 + cw, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, label, th.text, crate::text::Face::Ui, Weight::Medium);
                    self.hits.push((r, Hit::Suggest(*n)));
                }
                Tile::Empty(sym, t, b) => ui::empty_state(p, cx.icons, r, *sym, t, b, &th),
                Tile::Style(m) => self.draw_style(cx, p, r, *m),
            }
        }
        // data che scorre sopra la griglia di Tutte le foto (come Foto)
        if self.view == View::Library && self.zoom == Zoom::All {
            if let Some(&(_, Tile::Pic(i))) = lay.t.iter().find(|(r, _)| r.b() + oy > area.y + 20) {
                let ph = self.photo(i);
                let (t, s) = (k::fmt_month(ph.date), ph.place.clone());
                p.rrect_grad(Rect::new(area.x, area.y, area.w, 84), 0, rgba(0, 165), rgba(0, 0));
                let w = p.text_b(area.x + 18, area.y + 10, th.fs_title + 4, &t, rgb(0xFFFFFF));
                if !s.is_empty() && !self.narrow {
                    // stessa linea di base del mese
                    p.text(area.x + 28 + w, area.y + 10 + (th.fs_title + 4 - th.fs) * 9 / 10, th.fs, &s, rgba(0xFFFFFF, 220));
                }
            }
        }
        if lay.t.is_empty() || (self.list.is_empty() && matches!(self.view, View::Library)) {
            ui::empty_state(p, cx.icons, area, Sym::Photo, "Nessuna foto", "Importa foto e video con il pulsante + nella barra degli strumenti.", &th);
        }
        ui::scrollbar(p, area.inset(2), self.content_h, area.h, self.scroll, &th);
        p.restore(old);
    }

    /// Cella della griglia: foto riempita, cuore, durata dei video, giorni rimasti, selezione.
    fn draw_cell(&mut self, cx: &mut Ctx, p: &mut Painter, i: usize, r: Rect) {
        let th = *cx.th;
        self.draw_pic(cx, p, i, r, 0);
        let ph = self.lib.photos[i].clone();
        let white = rgb(0xFFFFFF);
        let k = th.fs_small.max(10);
        let oc = p.clip_to(r);
        if ph.video || ph.fav || ph.deleted > 0 {
            p.rrect_grad(Rect::new(r.x, r.b() - k - 14, r.w, k + 14), 0, rgba(0, 0), rgba(0, 120));
        }
        if ph.fav {
            draw_sym(p, cx.icons, Sym::HeartFull, Rect::new(r.x + 6, r.b() - k - 6, k, k), white);
        }
        if ph.video && ph.deleted == 0 {
            let secs = match self.id(i).map(|id| &cx.fs.node(id).kind) {
                Some(Kind::Video { secs, .. }) => *secs,
                Some(Kind::Blob(b)) => (prisma::probe::probe(b).map_or(0, |x| x.ms) / 1000) as u32,
                _ => 0,
            };
            let s = format!("{}:{:02}", secs / 60, secs % 60);
            let sw = p.text_w_ex(th.fs_small, &s, crate::text::Face::Ui, Weight::Medium);
            p.text_ex(r.r() - sw - 6, r.b() - th.fs_small - 7, th.fs_small, &s, white, crate::text::Face::Ui, Weight::Medium);
        }
        if ph.deleted > 0 {
            let left = (k::KEEP_DAYS - k::days_between(ph.deleted, stamp_of(cx.now_min))).max(0);
            let s = if left == 1 { "1 giorno".to_string() } else { format!("{left} giorni") };
            p.text_center(Rect::new(r.x, r.b() - th.fs_small - 8, r.w, th.fs_small + 4), th.fs_small, &s, white, Weight::Medium);
        }
        if self.hot == Some(Hit::Pic(i)) && !self.sel.contains(&i) {
            p.fill(r, rgba(0xFFFFFF, 36));
        }
        p.restore(oc);
        if self.sel.contains(&i) {
            p.stroke(r.inset(1), 0, 3, th.accent);
            let c = Rect::new(r.r() - 24, r.b() - 24, 18, 18);
            p.circle(c.cx(), c.cy(), 10, white);
            p.circle(c.cx(), c.cy(), 9, th.accent);
            draw_sym(p, cx.icons, Sym::Check, c.inset(4), white);
        }
        self.hits.push((r, Hit::Pic(i)));
    }

    /// Copertina con titolo (anni, mesi, ricordi, luoghi, testata di un ricordo).
    #[allow(clippy::too_many_arguments)]
    fn draw_card(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, hit: Hit, cover: Option<usize>, t: &str, s: &str, style: u8) {
        let th = *cx.th;
        let rad = if self.narrow { 8 } else { 12 };
        let hot = self.hot == Some(hit);
        if hot {
            p.shadow(r, rad, 12, 4, rgba(0, 70));
        }
        match cover {
            Some(i) => self.draw_pic(cx, p, i, r, rad),
            None => p.rrect(r, rad, th.sel_soft),
        }
        let white = rgb(0xFFFFFF);
        let pad = if self.narrow { 10 } else { 16 };
        let (ts, ss) = match style {
            0 => (th.fs * 5 / 2, th.fs_small),
            1 => (th.fs * 3 / 2 + 2, th.fs_small),
            2 | 4 => (if style == 4 && !self.narrow { th.fs * 2 + 4 } else { th.fs_title + 2 }, th.fs_small),
            _ => (th.fs, th.fs_small),
        };
        let oc = p.clip_to(r);
        if style <= 1 {
            // titolo in alto a sinistra, su un velo che scende
            p.rrect_grad(Rect::new(r.x, r.y, r.w, ts * 3 + ss), rad, rgba(0, 130), rgba(0, 0));
            p.text_fit(r.x + pad, r.y + pad - 2, ts, t, white, r.w - 2 * pad, Weight::Bold);
            p.text_fit(r.x + pad, r.y + pad + ts * 5 / 4, ss, s, rgba(0xFFFFFF, 225), r.w - 2 * pad, Weight::Medium);
        } else {
            // titolo in basso, su un velo che sale
            let vh = ts * 3 + ss * 2 + pad;
            p.rrect_grad(Rect::new(r.x, r.b() - vh, r.w, vh), rad, rgba(0, 0), rgba(0, 150));
            let y = r.b() - pad - ss * 5 / 4 - ts * 5 / 4 - 2;
            p.text_fit(r.x + pad, y, ts, t, white, r.w - 2 * pad, Weight::Bold);
            p.text_fit(r.x + pad, y + ts * 5 / 4 + 2, ss, s, rgba(0xFFFFFF, 215), r.w - 2 * pad, Weight::Medium);
        }
        if style == 4 || style == 2 {
            // pulsante di riproduzione
            let d = if style == 4 { 44 } else { 30 };
            let b = Rect::new(r.r() - pad - d, r.b() - pad - d, d, d);
            p.circle(b.cx(), b.cy(), d / 2, rgba(0xFFFFFF, if hot || style == 4 { 235 } else { 200 }));
            draw_sym(p, cx.icons, Sym::Play, b.inset(d * 3 / 10).offset(d / 20, 0), rgb(0x1D1D1F));
            if style == 4 {
                self.hits.push((b, hit));
            }
        }
        p.restore(oc);
        if style != 4 {
            self.hits.push((r, hit));
        }
    }

    /// Stile del film di un ricordo: chip delle transizioni e della musica (come in Foto).
    fn draw_style(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, m: usize) {
        let th = *cx.th;
        let Some(title) = self.mems.get(m).map(|m| m.title.clone()) else { return };
        let st = self.lib.style(&title);
        let list = songs(cx.fs);
        let cur = match st.song.as_str() {
            "" => 0,
            "-" => u16::MAX,
            p => list.iter().position(|&id| cx.fs.path(id) == p).map_or(0, |i| i as u16 + 1),
        };
        let h = th.fs + 14;
        let lw = if self.narrow { 0 } else { p.text_w_ex(th.fs_small, "Transizione", crate::text::Face::Ui, Weight::Bold) + 18 };
        let mut y = r.y;
        for row in 0..2 {
            let label = ["Transizione", "Musica"][row];
            if self.narrow {
                p.text_ex(r.x, y, th.fs_small, label, th.text2, crate::text::Face::Ui, Weight::Bold);
                y += th.fs_small + 6;
            } else {
                p.text_ex(r.x, y + (h - th.fs_small * 5 / 4) / 2, th.fs_small, label, th.text2, crate::text::Face::Ui, Weight::Bold);
            }
            let mut x = r.x + lw;
            let chips: Vec<(String, Hit, bool)> = if row == 0 {
                TRANSITIONS.iter().enumerate().map(|(i, t)| (String::from(*t), Hit::MemFx(i as u8), st.fx as usize == i)).collect()
            } else {
                let mut v = vec![(String::from("Tema di Kairos"), Hit::MemSong(0), cur == 0)];
                v.extend(list.iter().enumerate().take(6).map(|(i, &id)| {
                    let n = cx.fs.node(id).name.clone();
                    (String::from(n.rsplit_once('.').map_or(n.as_str(), |x| x.0)), Hit::MemSong(i as u16 + 1), cur == i as u16 + 1)
                }));
                v.push((String::from("Nessuna"), Hit::MemSong(u16::MAX), cur == u16::MAX));
                v
            };
            let old = p.clip_to(Rect::new(r.x, y, r.w, h));
            for (t, hit, on) in chips {
                let tw = (p.text_w(th.fs_small, &t) + 26).min(180);
                if x + tw > r.r() {
                    break;
                }
                let cr = Rect::new(x, y, tw, h);
                p.rrect(cr, h / 2, if on { th.accent } else if self.hot == Some(hit) { th.hover } else { th.sel_soft });
                if row == 1 && x == r.x + lw {
                    draw_sym(p, cx.icons, Sym::Music, Rect::new(cr.x + 9, cr.cy() - 5, 10, 10), if on { rgb(0xFFFFFF) } else { th.text2 });
                }
                p.text_fit(cr.x + 13 + if row == 1 && x == r.x + lw { 8 } else { 0 }, cr.y + (h - th.fs_small * 5 / 4) / 2, th.fs_small, &t, if on { rgb(0xFFFFFF) } else { th.text }, tw - 20, Weight::Medium);
                self.hits.push((cr, hit));
                x += tw + 6;
            }
            p.restore(old);
            y += h + 10;
        }
    }

    /// Stile scelto per il ricordo `m` (transizione e brano per `Show`).
    fn mem_style(&self, fs: &Fs, m: &Memory) -> (usize, Option<usize>) {
        let st = self.lib.style(&m.title);
        let song = match st.song.as_str() {
            "" => Some(0),
            "-" => None,
            p => Some(songs(fs).iter().position(|&id| fs.path(id) == p).map_or(0, |i| i + 1)),
        };
        (st.fx as usize, song)
    }

    fn play_memory(&mut self, cx: &mut Ctx, m: usize) {
        let Some(mm) = self.mems.get(m).cloned() else { return };
        let (fx, song) = self.mem_style(cx.fs, &mm);
        self.start_show(cx, mm.items, Some((mm.title, mm.sub)), fx);
        if let Some(s) = &mut self.show {
            s.song = song;
        }
    }

    /// Salva transizione e musica del film in corso (se è un ricordo).
    fn keep_style(&mut self, cx: &Ctx) {
        let Some(s) = &self.show else { return };
        let Some((t, _)) = &s.title else { return };
        let song = match s.song {
            None => String::from("-"),
            Some(0) => String::new(),
            Some(n) => songs(cx.fs).get(n - 1).map_or(String::new(), |&id| cx.fs.path(id)),
        };
        let t = t.clone();
        self.lib.set_style(&t, Style { fx: s.fx as u8, song });
    }

    /// Foglio Esporta: formato, nome (una foto sola) e cartella; poi «Esporta».
    fn draw_export(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let n = self.targets().len();
        let Some(e) = &self.exporting else { return };
        let (jpeg, focus) = (e.jpeg, e.focus);
        let (name, dir) = (e.name.clone(), e.dir.clone());
        p.fill(r, rgba(0, 70));
        self.hits.push((r, Hit::Scrim));
        let rh = th.fs + 12;
        let gap = if self.narrow { 8 } else { 12 };
        let w = (r.w - 24).min(420);
        // stretto: il formato sale accanto al titolo, una riga in meno
        let rows = if self.narrow { 2 } else { 3 };
        let h = (th.fs_title + 30 + rows * (rh + gap) + rh + 20).min(r.h - 16);
        let s = Rect::new(r.cx() - w / 2, r.y + 8, w, h);
        p.shadow(s, 14, 24, 8, rgba(0, 90));
        p.rrect(s, 14, th.window);
        p.stroke(s, 14, 1, th.sep);
        self.hits.push((s, Hit::Block));
        let (x, iw) = (s.x + 18, w - 36);
        let mut y = s.y + 14;
        p.text_fit(x, y, th.fs_title + 2, &if n == 1 { String::from("Esporta la foto") } else { format!("Esporta {n} foto") }, th.text, if self.narrow { iw - 124 } else { iw }, Weight::Bold);
        y += th.fs_title + 16;
        let lw = p.text_w(th.fs_small, "Cartella") + 12;
        let seg = if self.narrow { Rect::new(s.r() - 18 - 116, s.y + 10, 116, rh) } else { Rect::new(x + lw, y, iw - lw, rh) };
        if !self.narrow {
            p.text(x, y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, "Formato", th.text2);
            y += rh + gap;
        }
        ui::segmented_text(p, seg, &["JPEG", "PNG"], (!jpeg) as usize, &th);
        self.hits.push((ui::seg_rect(seg, 2, 0), Hit::Btn(B_EX_JPEG)));
        self.hits.push((ui::seg_rect(seg, 2, 1), Hit::Btn(B_EX_PNG)));
        for (k, (label, f)) in [("Nome", &name), ("Cartella", &dir)].into_iter().enumerate() {
            p.text(x, y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, label, th.text2);
            let fr = Rect::new(x + lw, y, iw - lw, rh);
            if k == 0 && n != 1 {
                p.text_fit(fr.x + 4, fr.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, "il nome di ogni foto", th.text3, fr.w, Weight::Regular);
            } else {
                f.draw(p, fr, focus == k as u8, &th);
                self.hits.push((fr, Hit::ExField(k as u8)));
            }
            y += rh + gap;
        }
        let bw = p.text_w(th.fs, "Annulla").max(p.text_w(th.fs, "Esporta")) + 28;
        let go = Rect::new(s.r() - 18 - bw, s.b() - 14 - rh, bw, rh);
        let no = Rect::new(go.x - 10 - bw, go.y, bw, rh);
        ui::button(p, no, "Annulla", false, &th);
        ui::button(p, go, "Esporta", true, &th);
        self.hits.push((no, Hit::Btn(B_CANCEL)));
        self.hits.push((go, Hit::Btn(B_EX_GO)));
    }

    /// Mappa dei luoghi: l'Italia stilizzata e le spille con la foto e il numero; i luoghi
    /// vicini sulla carta si uniscono in una spilla sola (si apre il più fotografato).
    fn draw_map(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: Option<usize>) {
        let th = *cx.th;
        let only = |n: usize| focus.is_none_or(|f| f == n);
        let g: Vec<(f32, f32)> = self.places.iter().enumerate().filter(|(n, _)| only(*n)).filter_map(|(_, p)| p.gps).map(|(a, b)| (a as f32 / 1e6, b as f32 / 1e6)).collect();
        let (mut la0, mut la1, mut lo0, mut lo1) = if g.is_empty() { (36.4f32, 47.3f32, 6.4f32, 18.7f32) } else { (90f32, -90f32, 180f32, -180f32) };
        for (a, b) in g {
            (la0, la1, lo0, lo1) = (la0.min(a - 0.8), la1.max(a + 1.6), lo0.min(b - 1.0), lo1.max(b + 1.0));
        }
        // un luogo solo: almeno 5° × 6°, se no resta una striscia di costa irriconoscibile
        if la1 - la0 < 5.0 {
            let c = (la0 + la1) / 2.0;
            (la0, la1) = (c - 2.5, c + 2.5);
        }
        if lo1 - lo0 < 6.0 {
            let c = (lo0 + lo1) / 2.0;
            (lo0, lo1) = (c - 3.0, c + 3.0);
        }
        let s = (r.w as f32 / ((lo1 - lo0) * 0.74)).min(r.h as f32 / (la1 - la0)) * 0.94;
        let at = proj(r, ((la0 + la1) / 2.0, (lo0 + lo1) / 2.0), s);
        draw_land(p, r, &at, &th);
        let d = if self.narrow { 30 } else { 46 };
        // gruppi: (x, y, luogo principale, foto)
        let mut pins: Vec<(i32, i32, usize, usize)> = Vec::new();
        for (n, pl) in self.places.iter().enumerate().filter(|(n, _)| only(*n)) {
            let Some((la, lo)) = pl.gps else { continue };
            let (x, y) = at(la as f32 / 1e6, lo as f32 / 1e6);
            // la puntina resta tutta nella mappa, badge compreso
            let x = (x as i32).clamp(r.x + d / 2 + 10, r.r() - d / 2 - 14);
            let y = (y as i32).clamp(r.y + d + 8 + th.fs_small + 6, r.b() - 4);
            match pins.iter_mut().find(|q| (q.0 - x).abs() < d * 6 / 5 && (q.1 - y).abs() < d * 6 / 5) {
                Some(q) => q.3 += pl.items.len(),
                None => pins.push((x, y, n, pl.items.len())),
            }
        }
        let old = p.clip_to(r);
        if focus.is_some() {
            p.stroke(r, 0, 1, th.sep);
        }
        for &(x, y, n, c) in pins.iter().rev() {
            let b = Rect::new(x - d / 2, y - d - 8, d, d);
            let hot = self.hot == Some(Hit::Card(View::Place(n)));
            p.shadow(b, 8, 6, 2, rgba(0, 90));
            p.path(Rect::new(x - 6, y - 10, 12, 10), 12.0, &[Seg::M(0.0, 0.0), Seg::L(12.0, 0.0), Seg::L(6.0, 10.0), Seg::Z], rgb(0xFFFFFF));
            p.rrect(b.inset(-3), 9, if hot { th.accent } else { rgb(0xFFFFFF) });
            if let Some(i) = self.lib.key_photo(&self.places[n].items) {
                self.draw_pic(cx, p, i, b, 6);
            }
            let c = format!("{c}");
            let cw = p.text_w(th.fs_small, &c).max(th.fs_small) + 8;
            let badge = Rect::new(b.r() - cw / 2 - 2, b.y - th.fs_small / 2 - 4, cw, th.fs_small + 6);
            p.rrect(badge, badge.h / 2, th.accent);
            p.text_center(badge, th.fs_small, &c, rgb(0xFFFFFF), Weight::Bold);
            self.hits.push((b.inset(-3), Hit::Card(View::Place(n))));
        }
        p.restore(old);
        if self.places.is_empty() {
            p.text_center(r, th.fs, "Nessuna foto con un luogo", th.text2, Weight::Medium);
        }
    }
}

/// Regola di un album smart in parole.
fn rule_text(r: &str) -> String {
    r.replace(">=", " ≥ ").replace("<=", " ≤ ").replace('~', " contiene ").replace('=', " = ").replace("parola", "parola chiave")
}

/// Contorni dell'Italia (penisola, Sicilia, Sardegna) in (latitudine, longitudine).
const ITALY: [&[(f32, f32)]; 3] = [
    &[
        (43.78, 7.53), (44.10, 8.20), (44.42, 8.90), (44.10, 9.80), (43.55, 10.30), (42.95, 10.50), (42.40, 11.20), (41.75, 12.25), (41.25, 13.10), (40.80, 14.10), (40.60, 14.40), (40.25, 14.90), (39.95, 15.60), (39.15, 16.05), (38.70, 15.90), (38.25, 15.65), (37.95, 16.10), (38.40, 16.55),
        (38.90, 17.10), (39.40, 17.10), (39.95, 16.60), (40.45, 17.20), (39.80, 18.35), (40.30, 18.45), (40.65, 17.95), (41.10, 16.90), (41.63, 15.92), (41.90, 16.18), (41.95, 15.20), (42.45, 14.25), (43.30, 13.70), (43.62, 13.52), (44.05, 12.60), (44.95, 12.45), (45.45, 12.30),
        (45.65, 13.10), (45.70, 13.75), (46.50, 13.70), (46.65, 12.40), (47.05, 12.20), (46.85, 10.45), (46.45, 9.30), (45.85, 9.00), (46.45, 8.40), (45.90, 7.80), (45.90, 7.00), (45.20, 6.65), (44.40, 6.90), (43.95, 7.55),
    ],
    &[(38.25, 15.62), (37.50, 15.10), (36.68, 15.10), (36.80, 14.45), (37.10, 13.90), (37.55, 12.65), (38.00, 12.45), (38.20, 13.30), (38.05, 14.00), (38.10, 14.80)],
    &[(41.25, 9.20), (40.95, 9.65), (40.40, 9.80), (39.95, 9.70), (39.15, 9.60), (39.20, 9.10), (38.90, 8.65), (39.10, 8.35), (39.60, 8.45), (40.10, 8.45), (40.60, 8.15), (40.95, 8.25), (41.10, 8.80)],
];

/// Obiettivo e misure dello scatto: dall'EXIF dei JPEG veri, plausibili per le foto d'esempio.
fn shot(fs: &Fs, id: Id, ph: &Photo) -> (String, String) {
    let n = fs.node(id);
    let (w, h) = aspect(fs, id);
    let mut lens = String::new();
    let mut fmt = n.name.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_uppercase());
    match &n.kind {
        Kind::Blob(b) => {
            if let Some(e) = prisma::image::jpeg::exif(b) {
                let mut v: Vec<String> = Vec::new();
                let r = |x: Option<(u32, u32)>| x.filter(|v| v.1 > 0);
                if let Some((a, b)) = r(e.focal) {
                    v.push(format!("{} mm", a / b));
                }
                if let Some((a, b)) = r(e.fnumber) {
                    v.push(if a * 10 / b % 10 == 0 { format!("f/{}", a / b) } else { format!("f/{}.{}", a / b, a * 10 / b % 10) });
                }
                if let Some((a, b)) = r(e.exposure) {
                    v.push(if a >= b { format!("{} s", a / b) } else { format!("1/{} s", (b + a / 2) / a.max(1)) });
                }
                if let Some(i) = e.iso {
                    v.push(format!("ISO {i}"));
                }
                lens = v.join(" · ");
            }
            if let Some(i) = prisma::probe::probe(b) {
                fmt = i.format.to_ascii_uppercase();
            }
        }
        Kind::Image { seed, .. } | Kind::Video { seed, .. } => {
            lens = ["23 mm · f/2 · 1/500 s · ISO 160", "35 mm · f/1.8 · 1/250 s · ISO 100", "24 mm · f/1.78 · 1/120 s · ISO 64"][*seed as usize % 3].into();
            if ph.video {
                lens = "4K · 30 fps".into();
            }
        }
        _ => {}
    }
    let mp = (w as i64 * h as i64 + 500_000) / 1_000_000;
    let size = if w > 1 { format!("{w} × {h}{} · {} · {fmt}", if mp > 0 { format!(" · {mp} MP") } else { String::new() }, crate::fs::human_size(n.size)) } else { format!("{} · {fmt}", crate::fs::human_size(n.size)) };
    (lens, size)
}

/// Brani veri di Musica per i ricordi.
fn songs(fs: &Fs) -> Vec<Id> {
    fs.all_of(fs.music, |k| matches!(k, Kind::Blob(b) if prisma::audio::sniff(b).is_some()))
}

impl Photos {
    /// Prima di ogni evento: libreria allineata, richieste in sospeso eseguite.
    fn prep(&mut self, cx: &mut Ctx) {
        self.now = cx.now_ms;
        self.sync(cx);
        if let Some(id) = self.pending_open.take() {
            let i = match self.ids.iter().position(|&x| x == Some(id)) {
                Some(i) => Some(i),
                None if cx.fs.exists(id) && is_media(&cx.fs.node(id).kind) => {
                    let p = Self::photo_of(cx.fs, id, stamp_of(cx.now_min));
                    let i = self.lib.add(p);
                    self.ids.push(Some(id));
                    self.changed(cx);
                    Some(i)
                }
                None => None,
            };
            if let Some(i) = i {
                self.list = self.items(cx.fs, View::Library);
                self.open_at(cx, i);
            }
        }
        if let Some(w) = self.pending.take() {
            self.stage(cx, &w);
        }
    }

    /// Scene per le anteprime e i test (`goto`).
    fn stage(&mut self, cx: &mut Ctx, w: &str) {
        let (a, b) = w.split_once(':').unwrap_or((w, ""));
        let find_album = |l: &Library, n: &str| l.albums.iter().position(|a| a.name == n);
        match a {
            "anni" | "mesi" | "giorni" | "tutte" => {
                self.go(View::Library);
                self.zoom = [Zoom::Years, Zoom::Months, Zoom::Days, Zoom::All][["anni", "mesi", "giorni", "tutte"].iter().position(|x| *x == a).unwrap()];
            }
            "ricordi" => self.go(View::Memories),
            "ricordo" => self.go(View::Memory(b.parse().unwrap_or(0))),
            "persone" => self.go(View::People),
            "persona" => self.go(View::Person(0)),
            "luoghi" => self.go(View::Places),
            "luogo" => self.go(View::Place(0)),
            "preferiti" => self.go(View::Favorites),
            "importazioni" => self.go(View::Imports),
            "importa" => {
                self.importing = true;
                if b == "avvio" {
                    self.import_all(cx);
                    self.import_step(cx);
                }
            }
            "esporta" => {
                self.sel = vec![0];
                self.export(cx, prisma::image::Format::Jpeg);
            }
            "eliminati" => {
                let now = stamp_of(cx.now_min.saturating_sub(4 * 1440));
                for i in self.lib.matching(|_| true).into_iter().take(3) {
                    self.lib.photos[i].deleted = now;
                }
                self.changed(cx);
                self.go(View::Deleted);
            }
            "nascosti" => self.go(View::Hidden),
            "condivisi" => self.go(View::Shared),
            "album" => self.go(View::Album(find_album(&self.lib, b).unwrap_or(0))),
            "smart" => self.go(View::Smart(self.lib.smart.iter().position(|a| a.name == b).unwrap_or(0))),
            "cerca" => {
                self.query.set(b);
                self.searching = true;
                self.go(View::Search);
            }
            "visore" | "info" | "modifica" => {
                let i = self.lib.index(b).or_else(|| self.lib.matching(|p| !p.video).get(3).copied());
                if let Some(i) = i {
                    self.list = self.items(cx.fs, self.view);
                    self.open_at(cx, i);
                    self.panel = match a {
                        "info" => Panel::Info,
                        "modifica" => Panel::Edit,
                        _ => Panel::None,
                    };
                }
            }
            "presentazione" => {
                // presentazione:<ricordo o x>[:<diapositiva>:<ms>] (in pausa a quel punto)
                let f: Vec<u32> = b.split(':').map(|x| x.parse().unwrap_or(u32::MAX)).collect();
                match self.mems.get(f[0] as usize).cloned() {
                    Some(_) => self.play_memory(cx, f[0] as usize),
                    None => {
                        let l = self.items(cx.fs, View::Library);
                        self.start_show(cx, l, None, 1);
                    }
                }
                if let (Some(s), [_, i, t]) = (&mut self.show, f.as_slice()) {
                    (s.i, s.t0, s.paused) = (*i as usize % s.items.len(), *t, true);
                }
            }
            _ => {}
        }
    }

    fn open_at(&mut self, cx: &mut Ctx, i: usize) {
        if !self.list.contains(&i) {
            self.list = vec![i];
        }
        self.open = Some(i);
        self.vz = 100;
        self.pan = (0, 0);
        self.panel_scroll = 0;
        self.edit = None;
        if let Some(id) = self.id(i) {
            cx.fs.touch_recent(id);
        }
    }

    fn step(&mut self, cx: &mut Ctx, d: i32) {
        if let Some(o) = self.open {
            if let Some(n) = self.list.iter().position(|&x| x == o) {
                let len = self.list.len() as i32;
                let next = self.list[((n as i32 + d).rem_euclid(len)) as usize];
                let pan = self.panel;
                self.open_at(cx, next);
                self.panel = pan;
            }
        }
    }

    /// Foto su cui agiscono i comandi: quella aperta o la selezione.
    fn targets(&self) -> Vec<usize> {
        match self.open {
            Some(i) => vec![i],
            None => self.sel.clone(),
        }
    }

    fn set_fav(&mut self, cx: &mut Ctx) {
        let t = self.targets();
        let on = !t.iter().all(|&i| self.lib.photos[i].fav);
        for &i in &t {
            self.lib.photos[i].fav = on;
            if let Some(id) = self.id(i) {
                cx.fs.node_mut(id).fav = on;
            }
        }
        self.changed(cx);
    }

    fn set_hidden(&mut self, cx: &mut Ctx) {
        let t = self.targets();
        let on = !t.iter().all(|&i| self.lib.photos[i].hidden);
        t.iter().for_each(|&i| self.lib.photos[i].hidden = on);
        self.undo = t.clone();
        self.toast(format!("{} {}", t.len(), if on { "nascoste" } else { "di nuovo visibili" }));
        self.after_remove(cx);
    }

    /// Elimina: in Eliminati di recente; da lì, definitivamente (il file va nel Cestino).
    fn delete(&mut self, cx: &mut Ctx) {
        let t = self.targets();
        if self.view == View::Deleted {
            return self.purge(cx, t);
        }
        let now = stamp_of(cx.now_min);
        t.iter().for_each(|&i| self.lib.photos[i].deleted = now);
        self.undo = t.clone();
        self.toast(format!("{} in Eliminati di recente", t.len()));
        self.after_remove(cx);
    }

    fn purge(&mut self, cx: &mut Ctx, t: Vec<usize>) {
        let paths: Vec<String> = t.iter().map(|&i| self.lib.photos[i].path.clone()).collect();
        for &i in &t {
            if let Some(id) = self.id(i) {
                cx.fs.trash_it(id);
            }
        }
        self.lib.purge(|p| paths.contains(&p.path));
        self.sel.clear();
        self.open = None;
        self.changed(cx);
        self.synced = Some(u32::MAX);
        self.sync(cx);
    }

    fn restore(&mut self, cx: &mut Ctx, t: Vec<usize>) {
        t.iter().for_each(|&i| (self.lib.photos[i].deleted, self.lib.photos[i].hidden) = (0, false));
        self.toast(format!("{} ripristinate", t.len()));
        self.after_remove(cx);
    }

    /// Dopo nascondi/elimina/ripristina: il visore passa alla foto dopo, la selezione si svuota.
    fn after_remove(&mut self, cx: &mut Ctx) {
        self.changed(cx);
        self.sel.clear();
        if let Some(o) = self.open {
            let rest = self.items(cx.fs, self.view);
            let n = self.list.iter().position(|&x| x == o).unwrap_or(0);
            self.list = rest;
            match self.list.get(n.min(self.list.len().saturating_sub(1))).copied() {
                Some(i) if self.list.len() > 0 && i != o => self.open_at(cx, i),
                _ => self.open = None,
            }
        }
    }

    fn rotate(&mut self, cx: &mut Ctx) {
        for i in self.targets() {
            let p = &mut self.lib.photos[i];
            p.turns = (p.turns + 3) % 4;
        }
        self.changed(cx);
    }

    fn lumen(&mut self, cx: &mut Ctx) {
        if let Some(id) = self.targets().first().and_then(|&i| self.id(i)) {
            cx.reqs.push(Req::OpenWith(AppKind::Lumen, id));
        }
    }

    /// Esporta i ritocchi in Download (JPEG o PNG), dall'originale se è un file vero.
    /// Apre il foglio Esporta (nome della foto, cartella Download).
    fn export(&mut self, cx: &mut Ctx, f: prisma::image::Format) {
        let t = self.targets();
        if t.is_empty() {
            return;
        }
        let name = if t.len() == 1 { String::from(self.lib.photos[t[0]].name()) } else { String::new() };
        self.exporting = Some(ExportSheet { jpeg: f != prisma::image::Format::Png, name: TextField::new(&name), dir: TextField::new(&cx.fs.path(cx.fs.downloads)), focus: if t.len() == 1 { 0 } else { 1 } });
    }

    /// Esporta con i ritocchi nella cartella del foglio.
    fn do_export(&mut self, cx: &mut Ctx) {
        let Some(e) = &self.exporting else { return };
        let (f, ext) = if e.jpeg { (prisma::image::Format::Jpeg, "jpg") } else { (prisma::image::Format::Png, "png") };
        let path = String::from(e.dir.text.trim());
        let Some(dir) = cx.fs.resolve(ROOT, &path).filter(|&d| cx.fs.node(d).is_dir()) else {
            return self.toast(format!("Cartella inesistente: {path}"));
        };
        let typed = String::from(e.name.text.trim());
        let t = self.targets();
        let mut n = 0;
        for &i in &t {
            let Some(id) = self.id(i) else { continue };
            let ph = self.lib.photos[i].clone();
            let img = match &cx.fs.node(id).kind {
                Kind::Blob(b) => prisma::image::decode(b).ok(),
                _ => None,
            };
            let img = img.unwrap_or_else(|| {
                let (w, h) = aspect(cx.fs, id);
                let s = (2400 * 1024 / w.max(1)).min(1600 * 1024 / h.max(1)).min(1024);
                to_image(cx.thumbs.get(cx.fs, id, w * s / 1024, h * s / 1024))
            });
            let Ok(b) = k::render(&ph, &img, f, 90, 2400) else { continue };
            let base = if t.len() == 1 && !typed.is_empty() { typed.clone() } else { String::from(ph.name()) };
            let name = cx.fs.free_name(dir, &format!("{base}.{ext}"));
            let len = b.len() as u64;
            cx.fs.add(dir, &name, Kind::Blob(b), len, cx.now_min);
            n += 1;
        }
        self.exporting = None;
        self.toast(format!("{n} esportate in «{}»", cx.fs.display_name(dir)));
    }

    fn add_to_album(&mut self, cx: &mut Ctx, a: usize) {
        let paths: Vec<String> = self.targets().iter().map(|&i| self.lib.photos[i].path.clone()).collect();
        if let Some(al) = self.lib.albums.get_mut(a) {
            for p in paths {
                if !al.photos.contains(&p) {
                    al.photos.push(p);
                }
            }
            let name = al.name.clone();
            self.toast(format!("Aggiunte a «{name}»"));
        }
        self.changed(cx);
    }

    fn new_album(&mut self, cx: &mut Ctx) {
        let name = self.lib.free_name("Nuovo album");
        let photos = self.targets().iter().map(|&i| self.lib.photos[i].path.clone()).collect();
        self.lib.albums.push(k::Album { name: name.clone(), photos });
        self.changed(cx);
        self.go(View::Album(self.lib.albums.len() - 1));
        self.edit = Some((Field::Album, TextField::new(&name)));
    }

    /// Conferma il campo in modifica.
    fn commit(&mut self, cx: &mut Ctx) {
        let Some((f, t)) = self.edit.take() else { return };
        let v = k::clean(&t.text, if matches!(f, Field::Keyword | Field::Person) { "," } else { "" });
        match (f, self.open) {
            (Field::Album, _) => {
                if let View::Album(a) = self.view {
                    if !v.is_empty() && self.lib.albums.iter().all(|x| x.name != v) {
                        self.lib.albums[a].name = v;
                    }
                }
            }
            (Field::Caption, Some(i)) => self.lib.photos[i].caption = v,
            (Field::Place, Some(i)) => {
                self.lib.photos[i].gps = k::place_gps(&v);
                self.lib.photos[i].place = v;
            }
            (Field::Keyword | Field::Person, Some(i)) if !v.is_empty() => {
                let p = &mut self.lib.photos[i];
                let l = if f == Field::Keyword { &mut p.tags } else { &mut p.people };
                if !l.contains(&v) {
                    l.push(v);
                }
            }
            _ => {}
        }
        self.changed(cx);
    }

    // ------------------------------------------------------------------ presentazione

    fn start_show(&mut self, cx: &mut Ctx, items: Vec<usize>, title: Option<(String, String)>, fx: usize) {
        if items.is_empty() {
            return;
        }
        let song = title.is_some().then_some(0);
        self.show = Some(Show { items, i: 0, t0: cx.now_ms, paused: false, title, fx, song, feed: None });
        self.open = None;
    }

    fn stop_show(&mut self, cx: &mut Ctx) {
        self.show = None;
        cx.media.out.release(AppKind::Photos);
    }

    fn show_step(&mut self, cx: &mut Ctx, d: i32) {
        if let Some(s) = &mut self.show {
            let n = s.items.len() as i32;
            s.i = ((s.i as i32 + d).rem_euclid(n)) as usize;
            s.t0 = if s.paused { FADE } else { cx.now_ms };
        }
    }

    /// Millisecondi passati nella diapositiva corrente.
    fn show_t(&self) -> u32 {
        self.show.as_ref().map_or(0, |s| if s.paused { s.t0 } else { self.now.wrapping_sub(s.t0) })
    }

    /// Musica del ricordo sull'uscita comune (se c'è una scheda audio).
    fn music(&mut self, cx: &mut Ctx) {
        let Some(s) = &mut self.show else { return };
        let Some(song) = s.song.filter(|_| !s.paused && cx.media.out.live()) else { return };
        if s.feed.is_none() {
            let rate = suite::audio::Sink::rate(&cx.media.out);
            let f = match song.checked_sub(1).and_then(|n| songs(cx.fs).get(n).copied()) {
                Some(id) => cx.fs.bytes(id).and_then(|b| prisma::audio::Stream::open(b.to_vec()).ok()).map(suite::audio::Feeder::stream),
                None => Some(suite::audio::Feeder::new(k::soundtrack(rate, 32))),
            };
            s.feed = Some(f.unwrap_or_else(|| suite::audio::Feeder::new(Default::default())));
            cx.media.out.claim(AppKind::Photos);
        }
        let f = s.feed.as_mut().unwrap();
        if f.done() {
            f.seek(0);
        }
        if let Some(out) = cx.media.out.sink(AppKind::Photos) {
            f.feed(out, cx.media.volume.max(1));
        }
    }

    /// Una diapositiva: `t` ms dall'inizio, `alpha` 0..=255, `dx` spostamento (scorrimento).
    #[allow(clippy::too_many_arguments)]
    fn draw_slide(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, i: usize, n: usize, t: u32, alpha: u32, dx: i32, fx: usize) {
        let old = p.opacity;
        p.opacity = alpha.clamp(1, 255);
        let ph = self.lib.photos[i].clone();
        if fx == 0 {
            // Ken Burns: riempie e si avvicina piano, verso un angolo diverso a ogni foto
            let d = p.dev(r);
            let (bw, bh) = (d.w * 115 / 100, d.h * 115 / 100);
            let b = self.pic(cx, i, &ph, bw.min(2400), bh.min(1600), true);
            let z = 1000 + (t.min(SLIDE + FADE) * 150 / (SLIDE + FADE)) as i32;
            let (w, h) = (r.w * z / 1000, r.h * z / 1000);
            let (sx, sy) = [(1, 1), (-1, 1), (1, -1), (-1, -1)][n % 4];
            let (ex, ey) = ((w - r.w) / 2, (h - r.h) / 2);
            let rr = Rect::new(r.x - ex + sx * ex * 6 / 10 + dx, r.y - ey + sy * ey * 6 / 10, w, h);
            let oc = p.clip_to(r);
            p.image(b, rr, 0);
            p.restore(oc);
        } else {
            let d = p.dev(r);
            let b = self.pic(cx, i, &ph, d.w.min(2400), d.h.min(1600), false);
            let (bw, bh) = (b.w.max(1), b.h.max(1));
            // Zoom: la foto entra leggermente ingrandita e si assesta
            let z = if fx == 3 { 1000 + (FADE - t.min(FADE)) as i32 * 120 / FADE as i32 } else { 1000 };
            let s = (r.w * 1024 / bw).min(r.h * 1024 / bh) * z / 1000;
            let (w, h) = (bw * s / 1024, bh * s / 1024);
            let oc = p.clip_to(r);
            p.image(b, Rect::new(r.x + (r.w - w) / 2 + dx, r.y + (r.h - h) / 2, w, h), 0);
            p.restore(oc);
        }
        p.opacity = old;
    }

    fn draw_show(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgb(0x000000));
        let t = self.show_t();
        let (items, i, fx, title, paused, song) = {
            let s = self.show.as_ref().unwrap();
            (s.items.clone(), s.i, s.fx, s.title.clone(), s.paused, s.song)
        };
        let n = items.len();
        let tt = (t.min(FADE) * 255 / FADE) as i32;
        if i > 0 || title.is_none() {
            if t < FADE && n > 1 {
                let prev = (i + n - 1) % n;
                let dx = if fx == 2 { -r.w * tt / 255 } else { 0 };
                self.draw_slide(cx, p, r, items[prev], prev, t + SLIDE, 255, dx, fx);
            }
        }
        let dx = if fx == 2 && t < FADE && (i > 0 || title.is_none()) { r.w - r.w * tt / 255 } else { 0 };
        let alpha = if fx == 2 || (i == 0 && title.is_some()) { 255 } else { tt as u32 };
        self.draw_slide(cx, p, r, items[i], i, t, alpha.max(1), dx, fx);
        // cartolina d'apertura del ricordo
        if let (0, Some((tt0, sub))) = (i, &title) {
            let a = (t.min(600) * 255 / 600).min(255 - (t.saturating_sub(SLIDE - 500)).min(500) * 255 / 500);
            p.rrect_grad(Rect::new(r.x, r.cy(), r.w, r.h / 2), 0, rgba(0, 0), rgba(0, (a * 170 / 255) as u8));
            let big = if self.narrow { th.fs * 2 } else { th.fs * 3 + 4 };
            let y = if self.narrow { r.y + r.h / 4 } else { r.b() - r.h / 4 - big };
            p.text_center(Rect::new(r.x + 20, y, r.w - 40, big * 5 / 4), big, tt0, rgba(0xFFFFFF, a as u8), Weight::Bold);
            p.text_center(Rect::new(r.x + 20, y + big * 5 / 4 + 6, r.w - 40, th.fs * 5 / 4), th.fs + 2, &sub.to_uppercase(), rgba(0xFFFFFF, (a * 220 / 255) as u8), Weight::Medium);
        }
        // comandi
        let bh = if self.narrow { 30 } else { 40 };
        let song_name = match song {
            None => "Senza musica".to_string(),
            Some(0) => "Tema di Kairos".to_string(),
            Some(s) => songs(cx.fs).get(s - 1).map_or(String::new(), |&id| cx.fs.node(id).name.rsplit_once('.').map_or(cx.fs.node(id).name.clone(), |x| x.0.to_string())),
        };
        let fxw = p.text_w(th.fs_small, TRANSITIONS[fx]) + 20;
        let sw = (p.text_w(th.fs_small, &song_name) + 44).min(if self.narrow { 110 } else { 240 });
        let w = bh * 4 + fxw + sw + 40;
        let bar = Rect::new(r.cx() - w / 2, r.b() - bh - if self.narrow { 10 } else { 24 }, w, bh);
        p.shadow(bar, bh / 2, 10, 2, rgba(0, 80));
        p.rrect(bar, bh / 2, rgba(0x2C2C2E, 215));
        let mut x = bar.x + 10;
        let white = rgb(0xFFFFFF);
        for (s, b) in [(Sym::Prev, B_PREV), (if paused { Sym::Play } else { Sym::Pause }, B_PAUSE), (Sym::Next, B_NEXT)] {
            let br = Rect::new(x, bar.y, bh, bh);
            draw_sym(p, cx.icons, s, br.inset(bh * 3 / 10), white);
            self.hits.push((br, Hit::Btn(b)));
            x += bh;
        }
        p.fill(Rect::new(x + 4, bar.y + 8, 1, bh - 16), rgba(0xFFFFFF, 60));
        let fr = Rect::new(x + 10, bar.y + 6, fxw, bh - 12);
        p.rrect(fr, fr.h / 2, rgba(0xFFFFFF, 30));
        p.text_center(fr, th.fs_small, TRANSITIONS[fx], white, Weight::Medium);
        self.hits.push((fr, Hit::Btn(B_FX)));
        x = fr.r() + 8;
        let sr = Rect::new(x, bar.y + 6, sw, bh - 12);
        p.rrect(sr, sr.h / 2, rgba(0xFFFFFF, 30));
        draw_sym(p, cx.icons, Sym::Music, Rect::new(sr.x + 9, sr.cy() - 6, 12, 12), white);
        p.text_fit(sr.x + 26, sr.y + (sr.h - th.fs_small * 5 / 4) / 2, th.fs_small, &song_name, white, sr.w - 34, Weight::Medium);
        self.hits.push((sr, Hit::Btn(B_SONG)));
        let cr = Rect::new(bar.r() - bh - 4, bar.y, bh, bh);
        draw_sym(p, cx.icons, Sym::Close, cr.inset(bh * 34 / 100), white);
        self.hits.push((cr, Hit::Btn(B_CLOSE)));
        // avanzamento
        let pw = r.w * 3 / 10;
        let pr = Rect::new(r.cx() - pw / 2, bar.y - 12, pw, 3);
        p.rrect(pr, 1, rgba(0xFFFFFF, 50));
        let done = ((i as i64 * SLIDE as i64 + t.min(SLIDE) as i64) * pw as i64 / (n as i64 * SLIDE as i64).max(1)) as i32;
        p.rrect(Rect::new(pr.x, pr.y, done.clamp(0, pw), 3), 1, white);
    }
}

/// Proiezione di una carta: (latitudine, longitudine) → punto in `r`, centrata su `c`,
/// `s` punti per grado.
fn proj(r: Rect, c: (f32, f32), s: f32) -> impl Fn(f32, f32) -> (f32, f32) {
    move |la, lo| (r.cx() as f32 + (lo - c.1) * 0.74 * s, r.cy() as f32 - (la - c.0) * s)
}

/// Mare, terra e coste dell'Italia nella proiezione `at`.
fn draw_land(p: &mut Painter, r: Rect, at: &dyn Fn(f32, f32) -> (f32, f32), th: &Theme) {
    p.fill(r, if th.dark { rgb(0x1B2A38) } else { rgb(0xCFE3F1) });
    let (land, coast) = if th.dark { (rgb(0x2E3A2C), rgb(0x4A5A48)) } else { (rgb(0xEDEBE1), rgb(0xC9C3AE)) };
    let old = p.clip_to(r);
    for shape in ITALY {
        let pts: Vec<(f32, f32)> = shape.iter().map(|&(la, lo)| at(la, lo)).collect();
        let segs: Vec<Seg> = pts
            .iter()
            .enumerate()
            .map(|(n, &(x, y))| {
                let (x, y) = ((x - r.x as f32) * 1000.0 / r.w as f32, (y - r.y as f32) * 1000.0 / r.h as f32);
                if n == 0 {
                    Seg::M(x, y)
                } else {
                    Seg::L(x, y)
                }
            })
            .chain([Seg::Z])
            .collect();
        p.path(r, 1000.0, &segs, land);
        for n in 0..pts.len() {
            let (a, b) = (pts[n], pts[(n + 1) % pts.len()]);
            p.line(a.0 as i32, a.1 as i32, b.0 as i32, b.1 as i32, 20, coast);
        }
    }
    p.restore(old);
}

impl Photos {
    fn draw_sidebar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let old = p.clip_to(r);
        let rh = th.row_h;
        let mut y = r.y + 4 - self.side_scroll;
        for (h, v) in self.side_entries() {
            if let Some(h) = h {
                y += 10;
                ui::sidebar_header(p, r.x + 18, y, h, &th);
                if h == "Album" {
                    let b = Rect::new(r.r() - 30, y - 3, th.fs_small + 8, th.fs_small + 8);
                    draw_sym(p, cx.icons, Sym::Plus, b.inset(3), if self.hot == Some(Hit::NewAlbum) { th.text } else { th.text2 });
                    self.hits.push((b.inset(-3), Hit::NewAlbum));
                }
                y += th.fs_small + 8;
            }
            let ir = Rect::new(r.x + 10, y, r.w - 20, rh);
            let sel = self.view == v || matches!((self.view, v), (View::Memory(_), View::Memories) | (View::Person(_), View::People) | (View::Place(_), View::Places));
            if !sel && self.hot == Some(Hit::Side(v)) {
                p.rrect(ir, 6, th.hover);
            }
            match (&self.edit, v) {
                (Some((Field::Album, t)), View::Album(a)) if self.view == View::Album(a) => {
                    let k = th.fs + 2;
                    draw_sym(p, cx.icons, Sym::Albums, Rect::new(ir.x + 8, ir.y + (ir.h - k) / 2, k, k), th.accent);
                    t.draw(p, Rect::new(ir.x + k + 12, ir.y + 2, ir.w - k - 14, ir.h - 4), true, &th);
                }
                _ => ui::sidebar_item(p, cx.icons, ir, Self::view_sym(v), &self.view_name(v), sel, &th),
            }
            self.hits.push((ir, Hit::Side(v)));
            y += rh;
        }
        let total = y + self.side_scroll - r.y + 8;
        self.side_scroll = self.side_scroll.clamp(0, (total - r.h).max(0));
        p.restore(old);
    }

    fn draw_viewer(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, i: usize) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x161618) } else { rgb(0xF5F5F7) });
        let pw = match self.panel {
            Panel::None => 0,
            _ if self.narrow => r.w,
            _ => 300.min(r.w / 2),
        };
        let main = Rect::new(r.x, r.y, r.w - pw, r.h);
        let film = if self.narrow || self.list.len() < 2 || self.panel == Panel::Edit { 0 } else { 64 };
        if main.w > 40 {
            let area = Rect::new(main.x, main.y, main.w, main.h - film).inset(if self.narrow { 6 } else { 18 });
            let ph = self.lib.photos[i].clone();
            let d = p.dev(area);
            let vz = self.vz;
            let (dw, dh) = ((d.w * vz / 100).min(2400), (d.h * vz / 100).min(1600));
            let b = self.pic(cx, i, &ph, dw, dh, false);
            let (bw, bh) = (b.w.max(1), b.h.max(1));
            let s = (area.w as i64 * 1024 / bw as i64).min(area.h as i64 * 1024 / bh as i64);
            let (w, h) = ((bw as i64 * s / 1024) as i32 * vz / 100, (bh as i64 * s / 1024) as i32 * vz / 100);
            let (mx, my) = (((w - area.w) / 2).max(0), ((h - area.h) / 2).max(0));
            self.pan = (self.pan.0.clamp(-mx, mx), self.pan.1.clamp(-my, my));
            let ir = Rect::new(area.cx() - w / 2 + self.pan.0, area.cy() - h / 2 + self.pan.1, w, h);
            let oc = p.clip_to(main);
            if vz == 100 {
                p.shadow(ir, 2, 14, 4, rgba(0, if th.dark { 120 } else { 40 }));
            }
            let b = self.pic(cx, i, &ph, dw, dh, false);
            p.image(b, ir, 0);
            self.img = ir.intersect(&area);
            p.restore(oc);
            if self.vz != 100 {
                let s = format!("{}%", self.vz);
                let zr = Rect::new(area.x + 8, area.b() - th.fs * 2 - 4, p.text_w(th.fs_small, &s) + 20, th.fs * 2 - 4);
                p.rrect(zr, zr.h / 2, rgba(0, 140));
                p.text_center(zr, th.fs_small, &s, rgb(0xFFFFFF), Weight::Medium);
            }
            if self.list.len() > 1 {
                let d = if self.narrow { 26 } else { 32 };
                for (s, x, b) in [(Sym::Back, main.x + 12, B_PREV), (Sym::Forward, main.r() - 12 - d, B_NEXT)] {
                    let br = Rect::new(x, area.cy() - d / 2, d, d);
                    let hot = self.hot == Some(Hit::Btn(b));
                    p.circle(br.cx(), br.cy(), d / 2, rgba(0, if hot { 140 } else { 80 }));
                    draw_sym(p, cx.icons, s, br.inset(d * 3 / 10), rgb(0xFFFFFF));
                    self.hits.push((br, Hit::Btn(b)));
                }
            }
            if film > 0 {
                self.draw_film(cx, p, Rect::new(main.x, main.b() - film, main.w, film), i);
            }
        }
        if pw > 0 {
            let pr = Rect::new(r.r() - pw, r.y, pw, r.h);
            p.fill(pr, th.window);
            if !self.narrow {
                p.fill(Rect::new(pr.x, pr.y, 1, pr.h), th.sep);
            }
            self.hits.push((pr, Hit::Block));
            let old = p.clip_to(pr);
            let h = if self.panel == Panel::Info { self.draw_info(cx, p, pr, i) } else { self.draw_edit(cx, p, pr, i) };
            self.panel_scroll = self.panel_scroll.clamp(0, (h - pr.h).max(0));
            ui::scrollbar(p, pr.inset(2), h, pr.h, self.panel_scroll, &th);
            p.restore(old);
        }
    }

    /// Pellicola sotto la foto, centrata su quella aperta.
    fn draw_film(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, cur: usize) {
        let th = *cx.th;
        let (s, gap) = (r.h - 22, 3);
        let Some(n) = self.list.iter().position(|&x| x == cur) else { return };
        let half = (r.w / (s + gap)) / 2;
        let old = p.clip_to(r.inset_xy(16, 0));
        for k in -half..=half {
            let Some(&i) = self.list.get((n as i32 + k) as usize).filter(|_| n as i32 + k >= 0) else { continue };
            let w = if k == 0 { s * 3 / 2 } else { s };
            let x = r.cx() + k * (s + gap) + if k > 0 { s / 4 + gap } else if k < 0 { -s / 4 - gap } else { 0 } - w / 2;
            let cr = Rect::new(x, r.y + 10, w, s);
            self.draw_pic(cx, p, i, cr, 3);
            if k == 0 {
                p.stroke(cr.inset(-2), 5, 2, th.accent);
            } else if self.hot == Some(Hit::Film(i)) {
                p.fill(cr, rgba(0xFFFFFF, 50));
            }
            self.hits.push((cr, Hit::Film(i)));
        }
        p.restore(old);
    }

    /// Intestazione di sezione nei pannelli.
    fn section(p: &mut Painter, x: i32, y: &mut i32, t: &str, th: &Theme) {
        *y += 18;
        p.text_m(x, *y, th.fs_small, t, th.text2);
        *y += th.fs_small + 10;
    }

    /// Gettoni (persone, parole chiave) con «+» per aggiungerne; ritorna la nuova y.
    fn chips(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, y: i32, w: i32, items: &[String], f: Field) -> i32 {
        let th = *cx.th;
        let h = th.fs + 12;
        let (mut cx0, mut y) = (x, y);
        for (n, t) in items.iter().enumerate() {
            let tw = p.text_w(th.fs_small, t) + 34;
            if cx0 + tw > x + w {
                cx0 = x;
                y += h + 6;
            }
            let r = Rect::new(cx0, y, tw, h);
            let hot = self.hot == Some(Hit::Chip(f, n));
            p.rrect(r, h / 2, if hot { fade(th.accent, 50) } else { th.sel_soft });
            p.text(r.x + 12, r.y + (h - th.fs_small * 5 / 4) / 2, th.fs_small, t, th.text);
            draw_sym(p, cx.icons, Sym::Close, Rect::new(r.r() - 17, r.cy() - 4, 8, 8), th.text2);
            self.hits.push((r, Hit::Chip(f, n)));
            cx0 += tw + 6;
        }
        match &self.edit {
            Some((ef, t)) if *ef == f => {
                if cx0 + 120 > x + w {
                    cx0 = x;
                    y += h + 6;
                }
                t.draw(p, Rect::new(cx0, y, (x + w - cx0).min(200), h), true, &th);
            }
            _ => {
                if cx0 + h > x + w {
                    cx0 = x;
                    y += h + 6;
                }
                let r = Rect::new(cx0, y, h, h);
                p.stroke(r, h / 2, 1, if self.hot == Some(Hit::Edit(f)) { th.accent } else { th.sep });
                draw_sym(p, cx.icons, Sym::Plus, r.inset(h / 3), th.text2);
                self.hits.push((r, Hit::Edit(f)));
            }
        }
        y + h
    }

    /// Pannello Informazioni; ritorna l'altezza del contenuto.
    fn draw_info(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, i: usize) -> i32 {
        let th = *cx.th;
        let ph = self.lib.photos[i].clone();
        let (x, w) = (r.x + 18, r.w - 36);
        let top = r.y + 16 - self.panel_scroll;
        let mut y = top;
        // didascalia
        let ch = th.fs * 2 + 6;
        let cr = Rect::new(x - 6, y, w + 12, ch);
        match &self.edit {
            Some((Field::Caption, t)) => t.draw(p, cr, true, &th),
            _ => {
                if self.hot == Some(Hit::Edit(Field::Caption)) {
                    p.rrect(cr, 6, th.hover);
                }
                let (t, c) = if ph.caption.is_empty() { ("Aggiungi una didascalia", th.text3) } else { (ph.caption.as_str(), th.text) };
                p.text_fit(x, y + (ch - th.fs * 5 / 4) / 2, th.fs, t, c, w, Weight::Regular);
                self.hits.push((cr, Hit::Edit(Field::Caption)));
            }
        }
        y += ch + 10;
        // nome, data, stelle e cuore
        let id = self.id(i).unwrap_or(ROOT);
        p.text_fit(x, y, th.fs_title, &cx.fs.node(id).name, th.text, w - 30, Weight::Bold);
        let hr = Rect::new(x + w - 22, y, 22, 22);
        draw_sym(p, cx.icons, if ph.fav { Sym::HeartFull } else { Sym::Heart }, hr.inset(2), if ph.fav { rgb(0xFF375F) } else { th.text2 });
        self.hits.push((hr, Hit::Btn(B_FAV)));
        y += th.fs_title * 5 / 4 + 4;
        let (_, _, _, hh, mi) = k::parts(ph.date);
        p.text(x, y, th.fs_small, &format!("{} · {:02}:{:02}", k::fmt_day(ph.date), hh, mi), th.text2);
        y += th.fs_small * 5 / 4 + 10;
        let sk = th.fs + 4;
        for n in 1..=5u8 {
            let sr = Rect::new(x + (n as i32 - 1) * (sk + 4), y, sk, sk);
            let on = n <= ph.stars;
            let hot = matches!(self.hot, Some(Hit::Star(h)) if n <= h);
            draw_sym(p, cx.icons, Sym::Star, sr, if on { rgb(0xFFB800) } else if hot { fade(rgb(0xFFB800), 140) } else { th.sel_soft });
            self.hits.push((sr.inset(-2), Hit::Star(n)));
        }
        y += sk + 14;
        // scatto ed esposizione, istogramma
        let (lens, size) = shot(cx.fs, id, &ph);
        let gh = th.fs * 4 + 14 + if lens.is_empty() { 0 } else { th.fs_small + 6 } + 84;
        let g = Rect::new(x - 6, y, w + 12, gh);
        ui::group(p, g, &th);
        let mut gy = g.y + 12;
        draw_sym(p, cx.icons, Sym::Camera, Rect::new(x + 2, gy, th.fs + 2, th.fs + 2), th.text2);
        p.text_fit(x + th.fs + 10, gy, th.fs, if ph.camera.is_empty() { "Fotocamera sconosciuta" } else { &ph.camera }, th.text, w - th.fs - 12, Weight::Medium);
        gy += th.fs * 5 / 4 + 6;
        if !lens.is_empty() {
            p.text_fit(x + 2, gy, th.fs_small, &lens, th.text, w - 4, Weight::Regular);
            gy += th.fs_small * 5 / 4 + 4;
        }
        p.text_fit(x + 2, gy, th.fs_small, &size, th.text2, w - 4, Weight::Regular);
        gy += th.fs_small * 5 / 4 + 10;
        self.draw_hist(cx, p, Rect::new(x + 2, gy, w - 4, 70), i);
        y = g.b() + 4;
        // luogo
        Self::section(p, x, &mut y, "Luogo", &th);
        let place = self.places.iter().find(|pl| pl.name == ph.place).and_then(|pl| pl.gps).or(ph.gps);
        if let Some((la, lo)) = place.filter(|_| !ph.place.is_empty()) {
            let mr = Rect::new(x - 6, y, w + 12, 110);
            let c = (la as f32 / 1e6, lo as f32 / 1e6);
            let at = proj(mr, c, 15.0);
            p.shadow(mr, 10, 6, 1, rgba(0, 30));
            let old = p.clip_to(mr);
            draw_land(p, mr, &at, &th);
            let (px, py) = at(c.0, c.1);
            p.circle(px as i32, py as i32, 9, rgb(0xFFFFFF));
            p.circle(px as i32, py as i32, 7, th.red);
            p.restore(old);
            p.stroke(mr, 10, 1, th.sep);
            y = mr.b() + 8;
        }
        match &self.edit {
            Some((Field::Place, t)) => {
                t.draw(p, Rect::new(x - 6, y, w + 12, th.fs + 12), true, &th);
                y += th.fs + 12;
            }
            _ => {
                let lr = Rect::new(x - 6, y - 2, w + 12, th.fs + 10);
                if self.hot == Some(Hit::Edit(Field::Place)) {
                    p.rrect(lr, 6, th.hover);
                }
                draw_sym(p, cx.icons, Sym::Pin, Rect::new(x, y + 1, th.fs, th.fs), th.accent);
                let (t, c) = if ph.place.is_empty() { ("Aggiungi un luogo", th.text3) } else { (ph.place.as_str(), th.text) };
                p.text_fit(x + th.fs + 8, y, th.fs, t, c, w - th.fs - 8, Weight::Regular);
                self.hits.push((lr, Hit::Edit(Field::Place)));
                y += th.fs + 8;
            }
        }
        Self::section(p, x, &mut y, "Persone e animali", &th);
        y = self.chips(cx, p, x, y, w, &ph.people, Field::Person);
        Self::section(p, x, &mut y, "Parole chiave", &th);
        y = self.chips(cx, p, x, y, w, &ph.tags, Field::Keyword);
        let albums: Vec<&str> = self.lib.albums.iter().filter(|a| a.photos.contains(&ph.path)).map(|a| a.name.as_str()).collect();
        if !albums.is_empty() {
            Self::section(p, x, &mut y, "Album", &th);
            for a in albums {
                draw_sym(p, cx.icons, Sym::Albums, Rect::new(x, y + 1, th.fs, th.fs), th.text2);
                p.text(x + th.fs + 8, y, th.fs_small, a, th.text);
                y += th.fs + 6;
            }
        }
        y + 20 - top
    }

    /// Istogramma RGB della foto sviluppata.
    fn draw_hist(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, i: usize) {
        let th = *cx.th;
        let ph = self.lib.photos[i].clone();
        let key = (i as u64) << 40 ^ edit_key(&ph);
        if self.hist.as_ref().is_none_or(|h| h.0 != key) {
            let b = self.pic(cx, i, &ph, 160, 120, false).clone();
            let h = prisma::image::ops::histogram(&to_image(&b));
            let mut bins = [[0u32; 64]; 3];
            for (c, ch) in [&h.r, &h.g, &h.b].iter().enumerate() {
                for (v, n) in ch.iter().enumerate() {
                    bins[c][v / 4] += n;
                }
            }
            self.hist = Some((key, bins));
        }
        let bins = self.hist.as_ref().unwrap().1;
        let mut top: Vec<u32> = bins.iter().flatten().copied().collect();
        top.sort_unstable();
        let max = top[top.len() * 97 / 100].max(1);
        p.rrect(r, 6, if th.dark { rgb(0x1C1C1E) } else { rgb(0xE8E8ED) });
        let bw = r.w as f32 / 64.0;
        for (c, col) in [(0, 0xFF453A), (1, 0x32D74B), (2, 0x0A84FF)] {
            for (v, &n) in bins[c].iter().enumerate() {
                let h = ((n as i64 * (r.h - 8) as i64 / max as i64) as i32).min(r.h - 8);
                let x0 = r.x + (v as f32 * bw) as i32;
                let x1 = r.x + ((v + 1) as f32 * bw) as i32;
                p.fill(Rect::new(x0, r.b() - 4 - h, (x1 - x0).max(1), h), rgba(col, if th.dark { 120 } else { 110 }));
            }
        }
    }

    /// Ritocchi veloci; ritorna l'altezza del contenuto.
    fn draw_edit(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, i: usize) -> i32 {
        let th = *cx.th;
        let ph = self.lib.photos[i].clone();
        let (x, w) = (r.x + 18, r.w - 36);
        let top = r.y + 16 - self.panel_scroll;
        let mut y = top;
        // migliora automaticamente
        let ar = Rect::new(x, y, w, th.fs * 2 + 10);
        p.rrect(ar, 8, if ph.auto { th.accent } else { th.control });
        if !ph.auto {
            p.stroke(ar, 8, 1, th.sep);
        }
        let c = if ph.auto { rgb(0xFFFFFF) } else { th.text };
        let lw = p.text_w(th.fs, "Migliora automaticamente") + th.fs + 10;
        draw_sym(p, cx.icons, Sym::Wand, Rect::new(ar.cx() - lw / 2, ar.cy() - th.fs / 2, th.fs, th.fs), c);
        p.text_ex(ar.cx() - lw / 2 + th.fs + 10, ar.y + (ar.h - th.fs * 5 / 4) / 2, th.fs, "Migliora automaticamente", c, crate::text::Face::Ui, Weight::Medium);
        self.hits.push((ar, Hit::Btn(B_AUTO)));
        y = ar.b() + 12;
        // schede come in Foto: una cosa per volta
        let sr = Rect::new(x, y, w, th.fs + 12);
        ui::segmented_text(p, sr, &["Regola", "Filtri", "Ritaglia"], self.edit_tab as usize, &th);
        for n in 0..3 {
            self.hits.push((ui::seg_rect(sr, 3, n), Hit::Tab(n as u8)));
        }
        y = sr.b() + 6;
        let tab = self.edit_tab;
        if tab == 1 {
            Self::section(p, x, &mut y, "Filtri · gli stessi preset di Lumen", &th);
            let cols = (w / 84).clamp(3, 6);
            let fw = (w - (cols - 1) * 10) / cols;
            for (n, name) in FILTERS.iter().enumerate() {
                let (c, row) = (n as i32 % cols, n as i32 / cols);
                let fr = Rect::new(x + c * (fw + 10), y + row * (fw + th.fs_small + 16), fw, fw);
                let mut alt = ph.clone();
                alt.look = n as u8;
                let d = p.dev(fr);
                let b = self.pic(cx, i, &alt, d.w, d.h, true);
                p.image(b, fr, 6);
                if ph.look as usize == n {
                    p.stroke(fr.inset(-3), 8, 2, th.accent);
                } else if self.hot == Some(Hit::Look(n as u8)) {
                    p.stroke(fr.inset(-3), 8, 2, th.sep);
                }
                p.text_center(Rect::new(fr.x - 4, fr.b() + 4, fr.w + 8, th.fs_small + 4), th.fs_small, name, if ph.look as usize == n { th.accent } else { th.text2 }, Weight::Medium);
                self.hits.push((fr, Hit::Look(n as u8)));
            }
            y += (FILTERS.len() as i32 + cols - 1) / cols * (fw + th.fs_small + 16);
        }
        if tab == 2 {
            Self::section(p, x, &mut y, "Ritaglio", &th);
            let h = th.fs + 12;
            let mut cx0 = x;
            for (n, (name, _, _)) in CROPS.iter().enumerate().chain([(CROPS.len(), &("Ruota", 0, 0))]) {
                let tw = p.text_w(th.fs_small, name) + if n == CROPS.len() { 38 } else { 24 };
                if cx0 + tw > x + w {
                    cx0 = x;
                    y += h + 6;
                }
                let cr = Rect::new(cx0, y, tw, h);
                let on = n == ph.crop as usize;
                let hit = if n == CROPS.len() { Hit::Btn(B_ROT) } else { Hit::Crop(n as u8) };
                p.rrect(cr, h / 2, if on { th.accent } else if self.hot == Some(hit) { th.hover } else { th.sel_soft });
                let tc = if on { rgb(0xFFFFFF) } else { th.text };
                if n == CROPS.len() {
                    draw_sym(p, cx.icons, Sym::Rotate, Rect::new(cr.x + 10, cr.cy() - 6, 12, 12), tc);
                    p.text(cr.x + 28, cr.y + (h - th.fs_small * 5 / 4) / 2, th.fs_small, name, tc);
                } else {
                    p.text_center(cr, th.fs_small, name, tc, Weight::Medium);
                }
                self.hits.push((cr, hit));
                cx0 += tw + 6;
            }
            y += h + 4;
        }
        if tab == 0 {
            Self::section(p, x, &mut y, "Regolazioni", &th);
            for (n, label, v) in [(1u8, "Luce", ph.exposure), (2, "Colore", ph.saturation), (3, "Calore", ph.warmth)] {
                p.text_m(x, y, th.fs_small, label, th.text);
                let val = format!("{:+}", v);
                let vw = p.text_w(th.fs_small, &val);
                p.text(x + w - vw, y, th.fs_small, &val, th.text2);
                y += th.fs + 2;
                let sr = Rect::new(x + 6, y, w - 12, 20);
                let sv = if n == 1 { v * 5 / 2 } else { v * 5 };
                ui::slider_bipolar(p, sr, sv, &th);
                self.hits.push((sr.inset_xy(-4, -4), Hit::Slider(n)));
                y += 32;
            }
        }
        // in fondo: ripristina e Lumen
        y += 8;
        let bw = (w - 10) / 2;
        let rr = Rect::new(x, y, bw, th.fs + 14);
        ui::button(p, rr, "Ripristina", false, &th);
        if ph.edited() {
            self.hits.push((rr, Hit::Btn(B_RESET)));
        } else {
            p.rrect(rr, 6, fade(th.window, 140));
        }
        let lr = Rect::new(x + bw + 10, y, bw, th.fs + 14);
        ui::button(p, lr, "Modifica in Lumen", true, &th);
        self.hits.push((lr, Hit::Btn(B_LUMEN)));
        y += th.fs + 14;
        y + 20 - top
    }

    // ------------------------------------------------------------------ azioni

    fn act(&mut self, cx: &mut Ctx, hit: Hit, x: i32, y: i32, clicks: u8, m: Mods) {
        if !matches!(hit, Hit::Edit(_)) && self.edit.is_some() && !matches!(hit, Hit::Block) {
            self.commit(cx);
        }
        match hit {
            Hit::Side(v) => {
                if v == self.view && matches!(v, View::Album(_)) && clicks >= 2 {
                    self.edit = Some((Field::Album, TextField::new(&self.view_name(v))));
                } else {
                    self.searching = false;
                    self.go(v);
                }
            }
            Hit::NewAlbum => self.new_album(cx),
            Hit::Pic(i) => {
                if clicks >= 2 {
                    self.sel.clear();
                    self.open_at(cx, i);
                } else if m.cmd() {
                    match self.sel.iter().position(|&x| x == i) {
                        Some(n) => {
                            self.sel.remove(n);
                        }
                        None => self.sel.push(i),
                    }
                } else if m.shift && !self.sel.is_empty() {
                    let (a, b) = (self.list.iter().position(|&x| x == self.sel[0]), self.list.iter().position(|&x| x == i));
                    if let (Some(a), Some(b)) = (a, b) {
                        self.sel = self.list[a.min(b)..=a.max(b)].to_vec();
                    }
                } else {
                    self.sel = vec![i];
                }
            }
            Hit::Group(z, key) => {
                self.zoom = z;
                self.jump = Some(key);
                self.scroll = 0;
            }
            Hit::Card(v) => self.go(v),
            Hit::Play(m) => self.play_memory(cx, m),
            Hit::MemFx(_) | Hit::MemSong(_) => {
                let View::Memory(m) = self.view else { return };
                let Some(title) = self.mems.get(m).map(|m| m.title.clone()) else { return };
                let mut st = self.lib.style(&title);
                match hit {
                    Hit::MemFx(f) => st.fx = f,
                    Hit::MemSong(0) => st.song = String::new(),
                    Hit::MemSong(u16::MAX) => st.song = String::from("-"),
                    Hit::MemSong(k) => st.song = songs(cx.fs).get(k as usize - 1).map_or(String::new(), |&id| cx.fs.path(id)),
                    _ => {}
                }
                self.lib.set_style(&title, st);
                self.save(cx.fs);
            }
            Hit::ImportDir(d) => {
                if let Some(k) = self.import_off.iter().position(|&x| x == d) {
                    self.import_off.remove(k);
                } else {
                    self.import_off.push(d);
                }
            }
            Hit::ExField(f) => {
                if let Some(e) = &mut self.exporting {
                    e.focus = f;
                }
            }
            Hit::Film(i) => {
                let pan = self.panel;
                self.open_at(cx, i);
                self.panel = pan;
            }
            Hit::Star(n) => {
                for i in self.targets() {
                    let p = &mut self.lib.photos[i];
                    p.stars = if p.stars == n { 0 } else { n };
                }
                self.changed(cx);
            }
            Hit::Look(n) | Hit::Crop(n) => {
                if let Some(i) = self.open {
                    let p = &mut self.lib.photos[i];
                    if matches!(hit, Hit::Look(_)) {
                        p.look = n;
                    } else {
                        p.crop = n;
                    }
                    self.changed(cx);
                }
            }
            Hit::Slider(n) => {
                if let Some(&(r, _)) = self.hits.iter().find(|(_, h)| *h == hit) {
                    self.slider = Some((r.inset_xy(4, 4), n));
                    self.drag(cx, x, y);
                }
            }
            Hit::Tab(n) => {
                self.edit_tab = n;
                self.panel_scroll = 0;
            }
            Hit::Seg(n) => {
                self.zoom = [Zoom::Years, Zoom::Months, Zoom::Days, Zoom::All][n as usize];
                self.scroll = 0;
            }
            Hit::Suggest(n) => {
                if let Some((_, t, _)) = self.lib.suggest(&self.query.text).get(n) {
                    self.query.set(&t.clone());
                    self.scroll = 0;
                }
            }
            Hit::Chip(f, n) => {
                if let Some(i) = self.open {
                    let p = &mut self.lib.photos[i];
                    let l = if f == Field::Keyword { &mut p.tags } else { &mut p.people };
                    if n < l.len() {
                        l.remove(n);
                    }
                    self.changed(cx);
                }
            }
            Hit::Edit(f) => {
                if self.edit.as_ref().is_some_and(|e| e.0 == f) {
                    return;
                }
                self.commit(cx);
                let init = match (f, self.open) {
                    (Field::Caption, Some(i)) => self.lib.photos[i].caption.clone(),
                    (Field::Place, Some(i)) => self.lib.photos[i].place.clone(),
                    _ => String::new(),
                };
                self.edit = Some((f, TextField::new(&init)));
                self.searching = false;
            }
            Hit::Scrim => {
                if self.job.is_none() {
                    self.importing = false;
                }
                self.exporting = None;
                self.picker = false;
            }
            Hit::Block => {}
            Hit::Btn(b) => self.button(cx, b),
        }
    }

    fn button(&mut self, cx: &mut Ctx, b: u8) {
        match b {
            B_BACK => {
                if self.open.is_some() {
                    self.open = None;
                    self.edit = None;
                } else {
                    let v = self.back;
                    self.go(if matches!(v, View::Memory(_) | View::Person(_) | View::Place(_)) { View::Library } else { v });
                }
            }
            B_INFO => self.panel = if self.panel == Panel::Info { Panel::None } else { Panel::Info },
            B_EDIT => self.panel = if self.panel == Panel::Edit { Panel::None } else { Panel::Edit },
            B_ROT => self.rotate(cx),
            B_FAV => self.set_fav(cx),
            B_DEL => self.delete(cx),
            B_RESTORE => {
                let t = self.targets();
                self.restore(cx, t);
            }
            B_LUMEN => self.lumen(cx),
            B_ZIN => self.level = (self.level + 1).min(LEVELS.len() - 1),
            B_ZOUT => self.level = self.level.saturating_sub(1),
            B_IMPORT => self.importing = true,
            B_DO_IMPORT => self.import_all(cx),
            B_CANCEL => {
                self.importing = false;
                self.exporting = None;
            }
            B_SEARCH => {
                self.searching = true;
                self.edit = None;
            }
            B_PICKER => self.picker = !self.picker,
            B_AUTO | B_RESET => {
                if let Some(i) = self.open {
                    let p = &mut self.lib.photos[i];
                    if b == B_AUTO {
                        p.auto = !p.auto;
                    } else {
                        p.reset();
                    }
                    self.changed(cx);
                }
            }
            B_RESTORE_ALL => {
                let t = self.items(cx.fs, View::Deleted);
                self.restore(cx, t);
            }
            B_PURGE_ALL => {
                let t = self.items(cx.fs, View::Deleted);
                self.purge(cx, t);
            }
            B_SAVE_SMART => {
                let words: Vec<String> = self.query.text.split_whitespace().map(|w| format!("testo~{w}")).collect();
                let q = self.query.text.trim().to_string();
                if !q.is_empty() {
                    let name = self.lib.free_name(&q);
                    self.lib.smart.push(k::Smart { name, any: false, rules: words });
                    self.changed(cx);
                    self.searching = false;
                    self.go(View::Smart(self.lib.smart.len() - 1));
                }
            }
            B_SHOW => {
                let items = if self.sel.len() > 1 { self.sel.clone() } else { self.items(cx.fs, self.view) };
                let items = if items.is_empty() { self.items(cx.fs, View::Library) } else { items };
                let start = self.open.and_then(|o| items.iter().position(|&x| x == o)).unwrap_or(0);
                self.start_show(cx, items, None, 1);
                if let Some(s) = &mut self.show {
                    s.i = start;
                }
            }
            B_PREV | B_NEXT => {
                let d = if b == B_PREV { -1 } else { 1 };
                if self.show.is_some() {
                    self.show_step(cx, d);
                } else {
                    self.step(cx, d);
                }
            }
            B_PAUSE => {
                let now = cx.now_ms;
                if let Some(s) = &mut self.show {
                    s.t0 = now.wrapping_sub(s.t0); // tempo passato ↔ inizio
                    s.paused = !s.paused;
                    if s.paused {
                        cx.media.out.release(AppKind::Photos);
                        s.feed = None;
                    }
                }
            }
            B_FX => {
                if let Some(s) = &mut self.show {
                    s.fx = (s.fx + 1) % TRANSITIONS.len();
                }
                self.keep_style(cx);
            }
            B_SONG => {
                let n = songs(cx.fs).len() + 1;
                if let Some(s) = &mut self.show {
                    s.song = match s.song {
                        None => Some(0),
                        Some(k) if k + 1 < n => Some(k + 1),
                        _ => None,
                    };
                    s.feed = None;
                    cx.media.out.release(AppKind::Photos);
                }
                self.keep_style(cx);
            }
            B_CLOSE => self.stop_show(cx),
            B_EX_JPEG | B_EX_PNG => {
                if let Some(e) = &mut self.exporting {
                    e.jpeg = b == B_EX_JPEG;
                }
            }
            B_EX_GO => self.do_export(cx),
            _ => {}
        }
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1)
    }

    // ------------------------------------------------------------------ fogli sopra il contenuto

    /// Foglio «Importa»: una riga per cartella con le foto nuove, da spuntare; poi l'avanzamento.
    fn draw_import(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, rgba(0, 70));
        self.hits.push((r, Hit::Scrim));
        let src = self.sources(cx.fs);
        let w = (r.w - 24).min(600);
        let rh = if self.narrow { 40 } else { 64 };
        let rows = if self.job.is_some() { 1 } else { (src.len() as i32).clamp(1, if self.narrow { 3 } else { 5 }) };
        let bh = th.fs + 14;
        let foot = if self.job.is_some() { 0 } else { 14 + bh };
        let h = (18 + th.fs_title * 5 / 4 + 6 + th.fs_small * 5 / 4 + 12 + rows * rh + foot + 16).min(r.h - 16);
        // in alto come un foglio di macOS
        let s = Rect::new(r.cx() - w / 2, r.y + 8, w, h);
        p.shadow(s, 14, 24, 8, rgba(0, 90));
        p.rrect(s, 14, th.window);
        p.stroke(s, 14, 1, th.sep);
        self.hits.push((s, Hit::Block));
        let mut y = s.y + 18;
        p.text_b(s.x + 20, y, th.fs_title + 2, "Importa", th.text);
        y += th.fs_title * 5 / 4 + 6;
        let total: usize = src.iter().map(|x| x.1.len()).sum();
        let sub = match &self.job {
            Some((left, n)) => format!("Importazione di {} su {}…", n - left.len(), n),
            None if src.is_empty() => "Nessuna foto nuova fuori dalla libreria.".to_string(),
            None => format!("{total} foto e video nuovi in {} cartelle. Scegli quali importare.", src.len()),
        };
        p.text_fit(s.x + 20, y, th.fs_small, &sub, th.text2, w - 40, Weight::Regular);
        y += th.fs_small * 5 / 4 + 12;
        let list = Rect::new(s.x + 12, y, s.w - 24, rows * rh);
        if let Some((left, n)) = &self.job {
            // barra d'avanzamento al posto dell'elenco
            let pr = Rect::new(s.x + 20, list.cy() - 3, s.w - 40, 6);
            p.rrect(pr, 3, rgba(0x787880, 60));
            p.rrect(Rect::new(pr.x, pr.y, pr.w * (n - left.len()) as i32 / (*n).max(1) as i32, 6), 3, th.accent);
        }
        let old = p.clip_to(list);
        for (k, (d, files)) in src.iter().enumerate().take(rows as usize) {
            if self.job.is_some() {
                break;
            }
            let rr = Rect::new(list.x, list.y + k as i32 * rh, list.w, rh);
            if k > 0 {
                p.fill(Rect::new(rr.x + 36, rr.y, rr.w - 44, 1), th.sep);
            }
            let on = !self.import_off.contains(d);
            ui::checkbox(p, cx.icons, Rect::new(rr.x + 8, rr.y, 16, rr.h), on, &th);
            self.hits.push((rr, Hit::ImportDir(*d)));
            // miniature a destra, solo se c'è spazio
            let cell = rh - 12;
            let nt = if self.narrow { 0 } else { files.len().min(4) as i32 };
            for (j, &id) in files.iter().take(nt as usize).enumerate() {
                let cr = Rect::new(rr.r() - 8 - (nt - j as i32) * (cell + 4) + 4, rr.y + 6, cell, cell);
                let dv = p.dev(cr);
                let (aw, ah) = aspect(cx.fs, id);
                let k2 = (dv.w * 1024 / aw.max(1)).max(dv.h * 1024 / ah.max(1));
                let b = cover(cx.thumbs.get(cx.fs, id, (aw * k2 / 1024).max(1), (ah * k2 / 1024).max(1)), dv.w, dv.h);
                p.opacity = if on { 255 } else { 110 };
                p.image(&b, cr, 5);
                p.opacity = 255;
            }
            let tw = rr.w - 44 - nt * (cell + 4) - 8;
            let fs_t = if self.narrow { th.fs_small } else { th.fs };
            let ty = rr.cy() - (fs_t * 5 / 4 + th.fs_small * 5 / 4) / 2;
            p.text_fit(rr.x + 36, ty, fs_t, &format!("{} · {}", cx.fs.node(*d).name, files.len()), if on { th.text } else { th.text2 }, tw, Weight::Medium);
            p.text_fit(rr.x + 36, ty + fs_t * 5 / 4, th.fs_small, &cx.fs.path(*d), th.text2, tw, Weight::Regular);
        }
        p.restore(old);
        if self.job.is_some() {
            return;
        }
        let sel: usize = src.iter().filter(|x| !self.import_off.contains(&x.0)).map(|x| x.1.len()).sum();
        let label = if src.is_empty() { "Fine".to_string() } else { format!("Importa {sel} elementi") };
        let bw = p.text_w(th.fs, &label) + 28;
        let ir = Rect::new(s.r() - 20 - bw, s.b() - 16 - bh, bw, bh);
        ui::button(p, ir, &label, sel > 0 || src.is_empty(), &th);
        self.hits.push((ir, Hit::Btn(if src.is_empty() { B_CANCEL } else { B_DO_IMPORT })));
        if !src.is_empty() {
            let cw = p.text_w(th.fs, "Annulla") + 28;
            let cr = Rect::new(ir.x - 10 - cw, ir.y, cw, bh);
            ui::button(p, cr, "Annulla", false, &th);
            self.hits.push((cr, Hit::Btn(B_CANCEL)));
        }
    }

    /// Finestre strette: le sezioni in un riquadro sotto il pulsante della barra.
    fn draw_picker(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.hits.push((r, Hit::Scrim));
        let e = self.side_entries();
        let rh = th.row_h;
        let w = 210.min(r.w - 16);
        let h = (e.len() as i32 * rh + 12).min(r.h - 12);
        let s = Rect::new(r.x + 8, r.y + 4, w, h);
        p.shadow(s, 10, 16, 4, rgba(0, 80));
        p.rrect(s, 10, th.window);
        p.stroke(s, 10, 1, th.sep);
        let old = p.clip_to(s.inset(2));
        let mut y = s.y + 6;
        for (_, v) in e {
            let ir = Rect::new(s.x + 6, y, w - 12, rh);
            ui::sidebar_item(p, cx.icons, ir, Self::view_sym(v), &self.view_name(v), self.view == v, &th);
            self.hits.push((ir, Hit::Side(v)));
            y += rh;
        }
        p.restore(old);
    }
}

impl App for Photos {
    fn kind(&self) -> AppKind {
        AppKind::Photos
    }
    fn title(&self, fs: &Fs) -> String {
        match self.open.and_then(|i| self.id(i)) {
            Some(id) if fs.exists(id) => fs.node(id).name.clone(),
            _ => self.view_name(self.view),
        }
    }
    fn size(&self) -> (i32, i32) {
        (1100, 700)
    }
    fn min_size(&self) -> (i32, i32) {
        (360, 240)
    }
    fn sidebar(&self) -> i32 {
        if self.open.is_some() || self.show.is_some() {
            0
        } else {
            212
        }
    }
    fn modal(&self) -> bool {
        self.importing
    }
    fn bar(&self) -> Option<Color> {
        self.show.is_some().then_some(rgb(0))
    }
    fn has_toolbar(&self) -> bool {
        true
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        self.prep(cx);
        let th = *cx.th;
        self.tool.clear();
        self.narrow = r.w < 440 || cx.screen.1 < 400;
        let b = (th.title_h * 6 / 10).clamp(18, 30);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        let mut rx = r.r() - 10;
        let push = |t: &mut Vec<(Rect, Hit)>, r: Rect, h: Hit| t.push((r, h));
        // pulsante a icona, da destra
        let icon = |p: &mut Painter, me: &mut Self, cx: &mut Ctx, rx: &mut i32, s: Sym, h: Hit, on: bool, tint: Option<Color>| {
            *rx -= b + 4;
            let br = Rect::new(*rx, y, b, b);
            if me.hot == Some(h) && !on {
                p.rrect(br, 6, th.hover);
            }
            ui::icon_button(p, cx.icons, br, s, on, &th);
            if let Some(c) = tint {
                draw_sym(p, cx.icons, s, br.centered(b * 60 / 100, b * 60 / 100), c);
            }
            me.tool.push((br, h));
        };
        let two_lines = |p: &mut Painter, x: i32, maxw: i32, t: &str, s: &str| {
            if s.is_empty() || th.title_h < th.fs * 2 + 8 {
                p.text_fit(x, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs + 1, t, th.text, maxw, Weight::Bold);
            } else {
                let y0 = r.y + (r.h - th.fs * 5 / 4 - th.fs_small * 5 / 4) / 2;
                p.text_fit(x, y0, th.fs + 1, t, th.text, maxw, Weight::Bold);
                p.text_fit(x, y0 + th.fs * 5 / 4, th.fs_small, s, th.text2, maxw, Weight::Regular);
            }
        };
        // presentazione: barra nera e vuota sopra il palco
        if self.show.is_some() {
            return;
        }
        if let Some(i) = self.open {
            let br = Rect::new(x, y, b, b);
            if self.hot == Some(Hit::Btn(B_BACK)) {
                p.rrect(br, 6, th.hover);
            }
            draw_sym(p, cx.icons, Sym::Back, br.inset(b / 4), th.text);
            push(&mut self.tool, br, Hit::Btn(B_BACK));
            x += b + 8;
            let ph = self.lib.photos[i].clone();
            let w = p.text_w(th.fs, "Modifica") + 24;
            rx -= w;
            let er = Rect::new(rx, y, w, b);
            ui::button(p, er, if self.panel == Panel::Edit { "Fine" } else { "Modifica" }, self.panel == Panel::Edit, &th);
            push(&mut self.tool, er, Hit::Btn(B_EDIT));
            rx -= 4;
            icon(p, self, cx, &mut rx, Sym::Info, Hit::Btn(B_INFO), self.panel == Panel::Info, None);
            icon(p, self, cx, &mut rx, if ph.fav { Sym::HeartFull } else { Sym::Heart }, Hit::Btn(B_FAV), false, ph.fav.then_some(rgb(0xFF375F)));
            if !self.narrow {
                icon(p, self, cx, &mut rx, Sym::Rotate, Hit::Btn(B_ROT), false, None);
                icon(p, self, cx, &mut rx, Sym::Slideshow, Hit::Btn(B_SHOW), false, None);
                if ph.deleted > 0 {
                    icon(p, self, cx, &mut rx, Sym::Back, Hit::Btn(B_RESTORE), false, None);
                }
                icon(p, self, cx, &mut rx, Sym::Trash, Hit::Btn(B_DEL), false, None);
            }
            let (_, _, _, hh, mi) = k::parts(ph.date);
            let sub = if ph.place.is_empty() { format!("{hh:02}:{mi:02}") } else { format!("{} · {hh:02}:{mi:02}", ph.place) };
            two_lines(p, x, rx - x - 12, &k::fmt_day(ph.date), &sub);
            return;
        }
        if self.narrow && self.searching {
            let sr = Rect::new(x, y, rx - x - b - 8, b);
            ui::search_field(p, cx.icons, sr, &self.query.text, true, "Cerca", &th);
            let cr = Rect::new(sr.r() + 6, y, b, b);
            draw_sym(p, cx.icons, Sym::Close, cr.inset(b / 3), th.text2);
            push(&mut self.tool, cr, Hit::Btn(B_CLOSE));
            return;
        }
        if matches!(self.view, View::Memory(_) | View::Person(_) | View::Place(_)) {
            let br = Rect::new(x, y, b, b);
            draw_sym(p, cx.icons, Sym::Back, br.inset(b / 4), th.text);
            push(&mut self.tool, br, Hit::Btn(B_BACK));
            x += b + 6;
        }
        // destra: ricerca, importa, presentazione, zoom
        if self.narrow {
            icon(p, self, cx, &mut rx, Sym::Search, Hit::Btn(B_SEARCH), false, None);
        } else {
            let sw = (r.w / 5).clamp(120, 220);
            rx -= sw;
            let sr = Rect::new(rx, y, sw, b);
            ui::search_field(p, cx.icons, sr, &self.query.text, self.searching, "Cerca", &th);
            push(&mut self.tool, sr, Hit::Btn(B_SEARCH));
            rx -= 6;
        }
        icon(p, self, cx, &mut rx, Sym::Import, Hit::Btn(B_IMPORT), false, None);
        if self.view == View::Search && !self.narrow {
            let w = p.text_w(th.fs, "Salva come album smart") + 24;
            rx -= w + 4;
            let br = Rect::new(rx, y + 2, w, b - 4);
            ui::button(p, br, "Salva come album smart", false, &th);
            push(&mut self.tool, br, Hit::Btn(B_SAVE_SMART));
        }
        let grid = !matches!(self.view, View::Memories | View::People | View::Places | View::Shared) && !(self.view == View::Library && self.zoom != Zoom::All && self.zoom != Zoom::Days);
        if !self.narrow {
            icon(p, self, cx, &mut rx, Sym::Slideshow, Hit::Btn(B_SHOW), false, None);
            if grid {
                icon(p, self, cx, &mut rx, Sym::Plus, Hit::Btn(B_ZIN), false, None);
                icon(p, self, cx, &mut rx, Sym::Minus, Hit::Btn(B_ZOUT), false, None);
            }
        }
        // sinistra: titolo (o selettore delle sezioni) e anni/mesi/giorni
        let segw = if self.view == View::Library { if self.narrow { 168 } else { 300.min(rx - x - 160) } } else { 0 };
        if self.narrow {
            let name = self.view_name(self.view);
            let w = (p.text_w(th.fs, &name) + th.fs + 34).min(rx - x - segw - 10);
            let pr = Rect::new(x, y, w, b);
            p.rrect(pr, 6, if self.picker { th.sel_soft } else { th.control });
            draw_sym(p, cx.icons, Self::view_sym(self.view), Rect::new(pr.x + 6, pr.cy() - th.fs / 2, th.fs, th.fs), th.accent);
            p.text_fit(pr.x + th.fs + 12, pr.y + (b - th.fs * 5 / 4) / 2, th.fs, &name, th.text, w - th.fs - 30, Weight::Medium);
            draw_sym(p, cx.icons, Sym::ChevronDown, Rect::new(pr.r() - 14, pr.cy() - 4, 8, 8), th.text2);
            push(&mut self.tool, pr, Hit::Btn(B_PICKER));
            x = pr.r() + 8;
        } else {
            let n = self.list.len();
            let sub = match self.view {
                View::Library => match (self.list.first(), self.list.last()) {
                    (Some(&a), Some(&b)) => format!("{} · {} elementi", k::fmt_span(self.photo(b).date, self.photo(a).date), n),
                    _ => String::new(),
                },
                View::Memories => format!("{} ricordi", self.mems.len()),
                View::People => format!("{} persone e animali", self.people.len()),
                View::Places => format!("{} luoghi", self.places.len()),
                View::Shared => String::new(),
                _ => format!("{n} elementi"),
            };
            let tw = (rx - x - segw - 24).max(60);
            // come in Foto: il titolo in barra solo quando quello grande è uscito di vista
            if self.view == View::Library || self.scroll > 56 {
                two_lines(p, x + 4, tw.min(if segw > 0 { 240 } else { tw }), &self.view_name(self.view), &sub);
            }
            x += tw.min(if segw > 0 { 240 } else { tw }) + 16;
        }
        if segw > 0 {
            let labels: &[&str] = if self.narrow { &["Anni", "Mesi", "Giorni", "Tutte"] } else { &["Anni", "Mesi", "Giorni", "Tutte le foto"] };
            let sx = if self.narrow { x } else { (r.x + (r.w - segw) / 2).max(x).min(rx - segw - 8) };
            let sr = Rect::new(sx, y + 1, segw, b - 2);
            let sel = [Zoom::Years, Zoom::Months, Zoom::Days, Zoom::All].iter().position(|&z| z == self.zoom).unwrap_or(3);
            ui::segmented_text(p, sr, labels, sel, &th);
            for n in 0..4 {
                push(&mut self.tool, ui::seg_rect(sr, 4, n), Hit::Seg(n as u8));
            }
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, h)) = self.tool.iter().rev().find(|(r, _)| r.contains(x, y)) else { return false };
        if h == Hit::Btn(B_CLOSE) && self.show.is_none() {
            self.searching = false;
            self.query.set("");
            if self.view == View::Search {
                self.go(View::Library);
            }
            return true;
        }
        self.act(cx, h, x, y, 1, Mods::NONE);
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        self.prep(cx);
        let th = *cx.th;
        self.hits.clear();
        self.narrow = r.w < 520 || cx.screen.1 < 400;
        if self.show.is_some() {
            self.draw_show(cx, p, r);
            return;
        }
        if let Some(i) = self.open.filter(|&i| self.id(i).is_some() && i < self.lib.photos.len()) {
            self.draw_viewer(cx, p, r, i);
            if self.exporting.is_some() {
                self.draw_export(cx, p, r);
            }
            return;
        }
        self.open = None;
        let sb = if r.w < 520 { 0 } else { self.sidebar() };
        if sb > 0 {
            self.draw_sidebar(cx, p, Rect::new(r.x, r.y, sb, r.h));
        }
        let area = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h);
        self.area = area;
        p.fill(area, th.window);
        self.draw_grid(cx, p, area);
        if self.picker && self.narrow {
            self.draw_picker(cx, p, area);
        }
        if self.importing {
            self.draw_import(cx, p, r);
        }
        if self.exporting.is_some() {
            self.draw_export(cx, p, r);
        }
        if let Some((t, t0)) = &self.toast {
            let age = cx.now_ms.wrapping_sub(*t0);
            if age < 2600 {
                let a = if age > 2200 { (2600 - age) * 255 / 400 } else { 255 };
                let w = p.text_w(th.fs, t) + 36;
                let tr = Rect::new(area.cx() - w / 2, area.b() - th.fs * 3 - 12, w, th.fs * 2 + 6);
                p.shadow(tr, tr.h / 2, 10, 2, rgba(0, (a * 60 / 255) as u8));
                p.rrect(tr, tr.h / 2, rgba(if th.dark { 0x3A3A3C } else { 0x1D1D1F }, (a * 235 / 255) as u8));
                p.text_center(tr, th.fs, t, rgba(0xFFFFFF, a as u8), Weight::Medium);
            }
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, m: Mods) {
        self.prep(cx);
        self.mouse = (x, y);
        if let Some(h) = self.hit_at(x, y) {
            return self.act(cx, h, x, y, clicks, m);
        }
        self.commit(cx);
        if self.open.is_some() && self.img.contains(x, y) {
            if clicks >= 2 {
                self.vz = if self.vz == 100 { 250 } else { 100 };
                self.pan = (0, 0);
            } else if self.vz > 100 {
                self.grab = Some((x, y, self.pan.0, self.pan.1));
            }
            return;
        }
        if self.open.is_none() {
            self.sel.clear();
        }
        self.searching = false;
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if let Some((r, n)) = self.slider {
            if let Some(i) = self.open {
                let v = ui::slider_value(r, x) - 500;
                let p = &mut self.lib.photos[i];
                match n {
                    1 => p.exposure = v * 2 / 5,
                    2 => p.saturation = v / 5,
                    _ => p.warmth = v / 5,
                }
            }
            let _ = cx;
            return;
        }
        if let Some((x0, y0, px, py)) = self.grab {
            self.pan = (px + x - x0, py + y - y0);
        }
    }

    fn up(&mut self, cx: &mut Ctx, _x: i32, _y: i32) {
        if self.slider.take().is_some() {
            self.changed(cx);
        }
        self.grab = None;
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        let h = self.hit_at(x, y).or_else(|| self.tool.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1));
        if h != self.hot {
            self.hot = h;
            self.hover_dirty = true;
        }
        match h {
            Some(Hit::Edit(_)) => Cursor::Text,
            Some(Hit::Block | Hit::Scrim) | None if self.grab.is_some() || (self.open.is_some() && self.vz > 100 && self.img.contains(x, y)) => Cursor::Hand,
            _ => Cursor::Arrow,
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        if self.show.is_some() {
            return;
        }
        if self.open.is_some() {
            if self.panel != Panel::None && x > self.img.r() + 20 {
                self.panel_scroll = (self.panel_scroll - d * 20).max(0);
            } else {
                self.vz = if d > 0 { self.vz * 5 / 4 } else { self.vz * 4 / 5 }.clamp(100, 800);
                if self.vz < 110 {
                    (self.vz, self.pan) = (100, (0, 0));
                }
            }
            return;
        }
        if x < self.area.x && !self.narrow {
            self.side_scroll = (self.side_scroll - d * 20).max(0);
            return;
        }
        self.scroll = (self.scroll - d * 20).clamp(0, (self.content_h - self.area.h).max(0));
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.prep(cx);
        if let Some((_, t)) = &mut self.edit {
            match k {
                Key::Enter => self.commit(cx),
                Key::Esc => self.edit = None,
                _ => {
                    t.key(k, m);
                }
            }
            return true;
        }
        if self.searching {
            match k {
                Key::Esc => {
                    self.searching = false;
                    self.query.set("");
                    self.go(View::Library);
                }
                Key::Enter => self.searching = false,
                _ => {
                    if self.query.key(k, m) {
                        if self.query.text.trim().is_empty() {
                            if self.view == View::Search {
                                self.view = View::Library;
                            }
                        } else if self.view != View::Search {
                            self.go(View::Search);
                        }
                        self.scroll = 0;
                    }
                }
            }
            return true;
        }
        if self.show.is_some() {
            match k {
                Key::Esc => self.stop_show(cx),
                Key::Char(' ') => self.button(cx, B_PAUSE),
                Key::Left => self.show_step(cx, -1),
                Key::Right => self.show_step(cx, 1),
                _ => return false,
            }
            return true;
        }
        if self.importing {
            match k {
                Key::Esc if self.job.is_none() => self.importing = false,
                Key::Enter if self.job.is_none() => self.import_all(cx),
                _ => return false,
            }
            return true;
        }
        if let Some(e) = &mut self.exporting {
            match k {
                Key::Esc => self.exporting = None,
                Key::Enter => self.do_export(cx),
                Key::Tab => e.focus = 1 - e.focus,
                _ if e.focus == 0 => _ = e.name.key(k, m),
                _ => _ = e.dir.key(k, m),
            }
            return true;
        }
        let some = !self.targets().is_empty();
        match k {
            Key::Esc if self.open.is_some() => {
                if self.vz != 100 {
                    (self.vz, self.pan) = (100, (0, 0));
                } else {
                    self.open = None;
                }
            }
            Key::Esc if self.picker => self.picker = false,
            Key::Esc if matches!(self.view, View::Memory(_) | View::Person(_) | View::Place(_)) => self.button(cx, B_BACK),
            Key::Esc => self.sel.clear(),
            Key::Left if self.open.is_some() => self.step(cx, -1),
            Key::Right if self.open.is_some() => self.step(cx, 1),
            Key::Char(' ') | Key::Enter if self.open.is_none() && self.sel.len() == 1 => {
                let i = self.sel[0];
                self.open_at(cx, i);
            }
            Key::Char(' ') if self.open.is_some() => self.step(cx, 1),
            Key::Char('f') if m.cmd() => self.searching = true,
            Key::Char('i') if m.cmd() && m.shift => self.importing = true,
            Key::Char('i') if m.cmd() && self.open.is_some() => self.button(cx, B_INFO),
            Key::Char('r') if m.cmd() && some => self.rotate(cx),
            Key::Char('e') if m.cmd() && some => self.lumen(cx),
            Key::Char('l') if m.cmd() && some => self.set_hidden(cx),
            Key::Char('a') if m.cmd() && self.open.is_none() => self.sel = self.list.clone(),
            Key::Char('n') if m.cmd() => self.new_album(cx),
            Key::Char('z') if m.cmd() && !self.undo.is_empty() => {
                let t = core::mem::take(&mut self.undo);
                self.restore(cx, t);
            }
            Key::Backspace | Key::Delete if some && (m.cmd() || self.open.is_some()) => self.delete(cx),
            Key::Char('.') if some => self.set_fav(cx),
            Key::Char(c @ '0'..='5') if some && !m.cmd() => {
                let n = c as u8 - b'0';
                self.targets().iter().for_each(|&i| self.lib.photos[i].stars = n);
                self.changed(cx);
            }
            Key::Char(c @ '1'..='4') if m.cmd() && self.open.is_none() => {
                self.go(View::Library);
                self.zoom = [Zoom::Years, Zoom::Months, Zoom::Days, Zoom::All][(c as u8 - b'1') as usize];
            }
            Key::Char('+') | Key::Char('=') if self.open.is_some() => self.vz = (self.vz * 5 / 4).min(800),
            Key::Char('-') if self.open.is_some() => self.vz = (self.vz * 4 / 5).max(100),
            Key::Char('+') | Key::Char('=') if m.cmd() => self.button(cx, B_ZIN),
            Key::Char('-') if m.cmd() => self.button(cx, B_ZOUT),
            Key::Up | Key::Down | Key::Left | Key::Right if self.open.is_none() && !self.list.is_empty() => {
                let cols = ((self.area.w - 4) / (self.cell_size() + 2)).max(1) as i32;
                let d = match k {
                    Key::Up => -cols,
                    Key::Down => cols,
                    Key::Left => -1,
                    _ => 1,
                };
                let cur = self.sel.last().and_then(|s| self.list.iter().position(|x| x == s)).map_or(0, |n| (n as i32 + d).clamp(0, self.list.len() as i32 - 1));
                self.sel = vec![self.list[cur as usize]];
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        self.prep(cx);
        let mut busy = core::mem::take(&mut self.hover_dirty);
        if self.job.is_some() {
            self.import_step(cx);
            busy = true;
        }
        if let Some((_, t0)) = &self.toast {
            if cx.now_ms.wrapping_sub(*t0) < 2700 {
                busy = true;
            } else {
                self.toast = None;
                busy = true;
            }
        }
        if self.show.is_some() {
            self.music(cx);
            let t = self.show_t();
            let s = self.show.as_mut().unwrap();
            if !s.paused && t >= SLIDE {
                if s.title.is_some() && s.i + 1 == s.items.len() {
                    self.stop_show(cx);
                } else {
                    s.i = (s.i + 1) % s.items.len();
                    s.t0 = cx.now_ms;
                }
            }
            busy = true;
        }
        busy
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let one = !self.targets().is_empty();
        vec![
            (
                "Archivio",
                vec![
                    MenuItem::new("Importa…", "Cmd Maiusc I", 420).sym(Sym::Import),
                    MenuItem::new("Nuovo album", "Cmd N", 421).sym(Sym::Albums),
                    MenuItem::sep(),
                    MenuItem::new("Esporta in JPEG", "", 507).enabled(one),
                    MenuItem::new("Esporta in PNG", "", 508).enabled(one),
                ],
            ),
            (
                "Immagine",
                vec![
                    MenuItem::new("Preferita", ".", 501).enabled(one),
                    MenuItem::new("Ruota a sinistra", "Cmd R", 506).enabled(one),
                    MenuItem::new("Migliora automaticamente", "", 422).enabled(self.open.is_some()),
                    MenuItem::new("Nascondi", "Cmd L", 502).enabled(one),
                    MenuItem::new("Elimina", "Cmd ⌫", 503).enabled(one),
                    MenuItem::sep(),
                    MenuItem::new("Modifica in Lumen", "Cmd E", 509).enabled(one),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Anni", "Cmd 1", 430).on(self.zoom == Zoom::Years),
                    MenuItem::new("Mesi", "Cmd 2", 431).on(self.zoom == Zoom::Months),
                    MenuItem::new("Giorni", "Cmd 3", 432).on(self.zoom == Zoom::Days),
                    MenuItem::new("Tutte le foto", "Cmd 4", 433).on(self.zoom == Zoom::All),
                    MenuItem::sep(),
                    MenuItem::new("Ingrandisci", "Cmd +", 434),
                    MenuItem::new("Riduci", "Cmd -", 435),
                    MenuItem::new("Informazioni", "Cmd I", 436).on(self.panel == Panel::Info),
                    MenuItem::new("Presentazione", "", 437),
                    MenuItem::new("Cerca", "Cmd F", 438),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.prep(cx);
        match id {
            420 => self.importing = true,
            421 => self.new_album(cx),
            422 => self.button(cx, B_AUTO),
            430..=433 => {
                self.go(View::Library);
                self.zoom = [Zoom::Years, Zoom::Months, Zoom::Days, Zoom::All][(id - 430) as usize];
            }
            434 => self.button(cx, B_ZIN),
            435 => self.button(cx, B_ZOUT),
            436 => self.panel = if self.panel == Panel::Info { Panel::None } else { Panel::Info },
            437 => self.button(cx, B_SHOW),
            438 => self.searching = true,
            500 => {
                if let Some(&i) = self.sel.first() {
                    self.open_at(cx, i);
                }
            }
            501 => self.set_fav(cx),
            502 => self.set_hidden(cx),
            503 => self.delete(cx),
            504 => {
                let t = self.targets();
                self.restore(cx, t);
            }
            506 => self.rotate(cx),
            507 => self.export(cx, prisma::image::Format::Jpeg),
            508 => self.export(cx, prisma::image::Format::Png),
            509 => self.lumen(cx),
            510 => self.new_album(cx),
            511 => {
                if let View::Album(a) = self.view {
                    let paths: Vec<String> = self.targets().iter().map(|&i| self.lib.photos[i].path.clone()).collect();
                    self.lib.albums[a].photos.retain(|p| !paths.contains(p));
                    self.sel.clear();
                    self.changed(cx);
                }
            }
            520..=529 => self.add_to_album(cx, (id - 520) as usize),
            530 => {
                let v = self.view;
                self.edit = Some((Field::Album, TextField::new(&self.view_name(v))));
            }
            531 | 532 => {
                match self.view {
                    View::Album(a) if id == 531 => {
                        self.lib.albums.remove(a);
                    }
                    View::Smart(a) if id == 532 => {
                        self.lib.smart.remove(a);
                    }
                    _ => return,
                }
                self.changed(cx);
                self.go(View::Library);
            }
            _ => {}
        }
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        self.prep(cx);
        match self.hit_at(x, y) {
            Some(Hit::Pic(i)) if self.open.is_none() => {
                if !self.sel.contains(&i) {
                    self.sel = vec![i];
                }
            }
            Some(Hit::Side(v @ (View::Album(_) | View::Smart(_)))) => {
                self.go(v);
                return Some(match v {
                    View::Album(_) => vec![MenuItem::new("Rinomina album", "", 530).sym(Sym::Brush), MenuItem::new("Elimina album", "", 531).sym(Sym::Trash)],
                    _ => vec![MenuItem::new("Elimina album smart", "", 532).sym(Sym::Trash)],
                });
            }
            _ if self.open.is_some() => {}
            _ => return None,
        }
        let t = self.targets();
        let fav = t.iter().all(|&i| self.lib.photos[i].fav);
        if self.view == View::Deleted {
            return Some(vec![MenuItem::new("Ripristina", "", 504).sym(Sym::Back), MenuItem::new("Elimina definitivamente", "", 503).sym(Sym::Trash)]);
        }
        let mut v = vec![];
        if self.open.is_none() {
            v.push(MenuItem::new("Apri", "Spazio", 500).sym(Sym::Photo));
        }
        v.push(MenuItem::new(if fav { "Togli dai preferiti" } else { "Aggiungi ai preferiti" }, ".", 501).sym(Sym::Heart));
        v.push(MenuItem::new("Ruota a sinistra", "Cmd R", 506).sym(Sym::Rotate));
        v.push(MenuItem::new("Modifica in Lumen", "Cmd E", 509).sym(Sym::Sliders));
        v.push(MenuItem::sep());
        for (a, al) in self.lib.albums.iter().enumerate().take(10) {
            v.push(MenuItem::new(&format!("Aggiungi a «{}»", al.name), "", 520 + a as u16).sym(Sym::Albums));
        }
        v.push(MenuItem::new("Nuovo album con la selezione", "", 510).sym(Sym::Plus));
        if matches!(self.view, View::Album(_)) {
            v.push(MenuItem::new("Togli dall'album", "", 511).sym(Sym::Minus));
        }
        v.push(MenuItem::sep());
        v.push(MenuItem::new("Esporta in JPEG", "", 507).sym(Sym::Share));
        v.push(MenuItem::new("Esporta in PNG", "", 508).sym(Sym::Share));
        v.push(MenuItem::sep());
        let hidden = t.iter().all(|&i| self.lib.photos[i].hidden);
        v.push(MenuItem::new(if hidden { "Mostra" } else { "Nascondi" }, "Cmd L", 502).sym(Sym::EyeSlash));
        v.push(MenuItem::new("Elimina", "Cmd ⌫", 503).sym(Sym::Trash));
        Some(v)
    }

    fn goto(&mut self, what: &str) {
        self.pending = Some(what.into());
    }

    fn selected(&self) -> Option<Id> {
        self.targets().first().and_then(|&i| self.id(i))
    }

    fn typing(&self) -> bool {
        self.searching || self.edit.is_some()
    }
}

impl Photos {
    /// Apre un file nel visore (dalla scrivania o da File): se non è nella libreria la importa.
    pub fn show(&mut self, id: Id) {
        self.pending_open = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use crate::app::AppKind;
    use crate::fs::ROOT;
    use crate::input::{Key, Mods};
    use crate::Desk;
    use alloc::string::String;
    use alloc::vec;

    fn lib_text(d: &Desk) -> String {
        let f = d.fs.resolve(ROOT, "/Sistema/kairos.libreria").expect("libreria salvata");
        String::from_utf8(d.fs.bytes(f).unwrap().to_vec()).unwrap()
    }

    fn line<'a>(t: &'a str, name: &str) -> &'a str {
        t.lines().find(|l| l.starts_with("foto\t") && l.contains(name)).unwrap_or("")
    }

    /// Ogni vista si disegna a ogni misura, chiara e scura, senza panic.
    #[test]
    fn every_view_draws_at_every_size() {
        for (w, h, hour) in [(480, 272, 10), (1280, 800, 22), (2560, 1440, 10)] {
            let mut d = Desk::new(w, h, if w > 2000 { 512 } else { 256 });
            d.set_time(crate::Time { year: 2026, month: 12, day: 1, hour, min: 0, sec: 0 });
            d.tick(1000);
            let id = d.open(AppKind::Photos, None);
            d.zoom(id);
            let mut px = vec![0u32; (w * h) as usize];
            for v in ["anni", "mesi", "giorni", "tutte", "ricordi", "ricordo:1", "persone", "persona", "luoghi", "luogo", "preferiti", "importazioni", "importa", "nascosti", "eliminati", "condivisi", "album:Viaggi", "smart:Le migliori", "cerca:anna", "cerca:zzz", "visore", "info", "modifica", "presentazione:0", "presentazione:x:2:500"] {
                d.app_of(id).unwrap().goto(v);
                d.frame(&mut px, w as usize);
                d.tick(d.now + 900);
                d.frame(&mut px, w as usize);
                d.key(Key::Esc, Mods::NONE);
                d.key(Key::Esc, Mods::NONE);
            }
        }
    }


    /// Stelle, preferiti, rotazione, nascondi, elimina e ripristina, importa, album:
    /// tutto finisce nel file della libreria.
    #[test]
    fn edits_import_albums_persist() {
        let mut d = Desk::new(1280, 800, 256);
        d.tick(1000);
        let id = d.open(AppKind::Photos, None);
        let mut px = vec![0u32; 1280 * 800];
        d.frame(&mut px, 1280);
        let t = lib_text(&d);
        assert!(t.starts_with("kairos 2\n") && t.contains("album\tViaggi\t") && t.contains("smart\tLe migliori\ttutte\tstelle>=4"));
        assert!(line(&t, "Dolomiti 1.jpg").contains("luogo=Cortina d'Ampezzo"));
        d.app_of(id).unwrap().goto("visore:/Utenti/utente/Immagini/Sfumatura.png");
        d.frame(&mut px, 1280);
        for (k, m) in [(Key::Char('.'), Mods::NONE), (Key::Char('4'), Mods::NONE), (Key::Char('r'), Mods::CMD)] {
            d.key(k, m);
        }
        let l = String::from(line(&lib_text(&d), "Sfumatura.png"));
        assert!(l.contains("preferita") && l.contains("stelle=4") && l.contains("giri=3"), "{l}");
        // Cmd E: Lumen sulla stessa foto
        d.key(Key::Char('e'), Mods::CMD);
        assert!(d.wins.iter().any(|w| w.app.kind() == AppKind::Lumen));
        d.open(AppKind::Photos, None);
        // elimina: in Eliminati di recente; il visore passa alla foto dopo
        d.key(Key::Backspace, Mods::NONE);
        assert!(line(&lib_text(&d), "Sfumatura.png").contains("eliminata="));
        d.key(Key::Char('z'), Mods::CMD);
        assert!(!lib_text(&d).contains("eliminata="), "annullata");
        // importa le foto di Download e Scrivania
        d.app_of(id).unwrap().goto("importa");
        d.frame(&mut px, 1280);
        d.key(Key::Enter, Mods::NONE);
        // l'importazione procede a passi, con l'avanzamento
        for k in 0..4 {
            d.tick(2000 + k * 100);
        }
        assert!(lib_text(&d).contains("/Download/foto-gruppo.jpg") && lib_text(&d).contains("/Scrivania/Cartolina.jpg"));
        // nuovo album, rinominato scrivendo
        d.key(Key::Char('n'), Mods::CMD);
        d.key(Key::Backspace, Mods::CMD);
        d.type_text("Gita");
        d.key(Key::Enter, Mods::NONE);
        assert!(lib_text(&d).contains("album\tGita"));
        // ricerca: si scrive e la vista cambia
        d.key(Key::Char('f'), Mods::CMD);
        d.type_text("milano");
        assert_eq!(d.wins.iter().find(|w| w.app.kind() == AppKind::Photos).unwrap().app.title(&d.fs), "Ricerca");
    }

    /// Un ricordo suona la sua colonna sonora sull'uscita comune e va avanti da solo.
    #[test]
    fn memory_plays_music() {
        let mut d = Desk::new(1280, 800, 256);
        d.attach_audio(8000);
        d.tick(1000);
        let id = d.open(AppKind::Photos, None);
        d.app_of(id).unwrap().goto("presentazione:0");
        let mut lr = vec![0i16; 4000];
        let mut loud = 0;
        for t in 0..30 {
            d.tick(2000 + t * 200);
            d.audio_fill(&mut lr);
            loud = loud.max(lr.iter().map(|x| x.unsigned_abs()).max().unwrap());
        }
        assert!(loud > 500, "si sente: {loud}");
        d.key(Key::Esc, Mods::NONE);
        d.tick(9000);
        d.audio_fill(&mut lr);
        assert!(lr.iter().all(|&x| x == 0), "silenzio dopo l'uscita");
    }
}
