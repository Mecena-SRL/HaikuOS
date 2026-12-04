//! Lumen: sviluppo fotografico non distruttivo, alla Aperture/Lightroom. Barra laterale con
//! la libreria, le versioni (copie virtuali), le istantanee e la cronologia; al centro il
//! browser a griglia, la lente con la pellicola o il confronto prima/dopo; a destra
//! l'ispettore: Regola (istogramma, base, presenza, bilanciamento del bianco con contagocce,
//! curva tonale, colore HSL, viraggio, dettaglio, effetti, bianco e nero), Preset con
//! anteprime vive e Ritaglia (proporzioni, raddrizza, ruota, rifletti, griglia). La ricetta
//! è `suite::lumen`, salvata accanto alla foto; l'esportazione usa i codificatori di prisma.
use crate::app::*;
use crate::fs::{lower, Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use crate::text::{Face, Weight};
use crate::theme::Theme;
use crate::ui;
use alloc::collections::BTreeMap;
use alloc::{format, string::String, vec, vec::Vec};
use prisma::image::ops;
use prisma::Image;
use suite::lumen::{self as lm, Doc, Export, Recipe, PARAMS, SECTIONS};

/// Barra laterale, ispettore e pellicola (punti).
const SIDE: i32 = 200;
const INSP: i32 = 292;
const STRIP: i32 = 82;
/// Ritaglio intero, in decimillesimi.
const FULL: [i32; 4] = [0, 0, 10000, 10000];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Browse,
    Loupe,
    Compare,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Adjust,
    Presets,
    Crop,
    /// Ritocca: maschere locali e correttivo.
    Local,
}

/// Schede dell'ispettore nell'ordine in cui si vedono.
const TABS: [(Tab, &str); 4] = [(Tab::Adjust, "Regola"), (Tab::Local, "Ritocca"), (Tab::Presets, "Preset"), (Tab::Crop, "Ritaglia")];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    All,
    Edited,
    Favorites,
    Album(Id),
}

/// Bersagli dei clic, registrati mentre si disegna.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Src(Source),
    Photo(Id),
    Mode(Mode),
    Tab(Tab),
    Fold(usize),
    Reset(usize),
    Auto,
    Pick,
    Param(usize),
    Hsl(usize),
    HslMode(u8),
    Channel(u8),
    Curve,
    Mono(i32),
    Version(usize),
    NewVersion,
    Snap(usize),
    NewSnap,
    Step(usize),
    Preset(usize),
    Copy,
    Paste,
    Aspect(usize),
    Rotate(i32),
    Flip(bool),
    Grid,
    CropReset,
    CropDone,
    Undo,
    Redo,
    Export,
    Search,
    Divider,
    Canvas,
    ExFormat(bool),
    ExQuality,
    ExSize(usize),
    ExSharpen(u8),
    ExCancel,
    ExGo,
    /// Campi del foglio di esportazione: 0 nome, 1 cartella; tutte le modificate.
    ExField(u8),
    ExAll,
    Side(bool),
    Mask(usize),
    MaskAdd(u8),
    MaskDel(usize),
    MaskInvert,
    MaskAdj(usize),
    MaskFeather,
    MaskSize,
    SpotMode(bool),
    SpotSize,
    SpotClear,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Slider(Hit, Rect),
    Point(usize, Rect),
    Divider(Rect),
    /// Maniglia (0-3 angoli, 4-7 lati, 8 sposta), ritaglio iniziale, punto iniziale.
    Crop(u8, [i32; 4], i32, i32),
    /// Maschera: 0 sposta il centro, 1 raggi, 2 fine della sfumatura lineare, 3 pennello.
    Mask(u8),
}

/// Foglio di esportazione: nome, cartella, tutte le modificate, campo attivo.
#[derive(Default)]
struct ExForm {
    name: ui::TextField,
    dir: ui::TextField,
    all: bool,
    focus: Option<u8>,
}

/// Anteprima della lente: originale ridotto, geometria applicata, sviluppo e istogramma.
struct Cache {
    src: (Id, i32, i32),
    src_img: Image,
    geo: Option<(Id, i32, i32, [i32; 11], bool)>,
    geo_img: Image,
    dev: Option<Recipe>,
    dev_bmp: Bitmap,
    before: Bitmap,
    hist: [[u32; 256]; 3],
}

impl Default for Cache {
    fn default() -> Cache {
        Cache { src: (0, 0, 0), src_img: Image::default(), geo: None, geo_img: Image::default(), dev: None, dev_bmp: Bitmap::default(), before: Bitmap::default(), hist: [[0; 256]; 3] }
    }
}

pub struct Lumen {
    pub file: Option<Id>,
    pub doc: Doc,
    /// Ricetta che si sta modificando (diventa un passo al rilascio del controllo).
    pub live: Recipe,
    pub mode: Mode,
    pub tab: Tab,
    pub src: Source,
    /// Sezioni dell'ispettore chiuse.
    pub folded: [bool; 11],
    pub hsl_mode: u8,
    pub channel: u8,
    /// Divisore del confronto, 0..=1000.
    pub split: i32,
    pub picking: bool,
    pub grid: bool,
    pub query: String,
    pub searching: bool,
    clip: Option<Recipe>,
    /// Foglio di esportazione: impostazioni e misura scelta.
    pub export: Option<(Export, usize)>,
    ex: ExForm,
    /// Esportazione in corso di più foto: impostazioni, cartella, foto rimaste, quante in tutto.
    batch: Option<(Export, Id, Vec<Id>, usize)>,
    /// Ritocca: maschera scelta (le altre si vedono appena), correttivo clona/ripara e misura.
    pub mask_sel: Option<usize>,
    pub spot_clone: bool,
    pub spot_size: i32,
    /// Confronto affiancato invece che diviso.
    pub side_by_side: bool,
    overlay: Option<(lm::Mask, i32, i32, Bitmap)>,
    toast: Option<(String, u32)>,
    /// Scorrimento e altezza del contenuto: ispettore, barra laterale, browser.
    scroll: [i32; 3],
    total: [i32; 3],
    areas: [Rect; 3],
    hits: Vec<(Rect, Hit)>,
    /// Slider delle righe: bersaglio e traccia.
    sliders: Vec<(Hit, Rect)>,
    curve_rect: Rect,
    tool_hits: Vec<(Rect, Hit)>,
    drag: Option<Drag>,
    mouse: (i32, i32),
    pub narrow: bool,
    side_w: i32,
    img_rect: Rect,
    cache: Cache,
    recipes: BTreeMap<Id, Recipe>,
    thumbs: BTreeMap<Id, (Recipe, i32, Bitmap)>,
    presets: Option<((Id, [i32; 11], i32), Vec<Bitmap>)>,
}

fn is_photo(k: &Kind) -> bool {
    matches!(k, Kind::Image { .. }) || k.is_real_image()
}

fn to_img(b: &Bitmap) -> Image {
    Image { w: b.w as u32, h: b.h as u32, px: b.px.clone() }
}

fn to_bmp(i: Image) -> Bitmap {
    Bitmap { w: i.w as i32, h: i.h as i32, px: i.px }
}

/// Regolazioni della geometria (le proporzioni no: contano solo per il ritaglio).
fn gkey(r: &Recipe, crop: bool) -> [i32; 11] {
    let mut k: [i32; 11] = r.v[lm::STRAIGHTEN..].try_into().unwrap();
    k[8] = 0;
    if crop {
        k[4..8].copy_from_slice(&FULL);
    }
    k
}

/// Documento nascosto accanto alla foto.
fn side_file(fs: &Fs, id: Id) -> Option<Id> {
    let n = fs.node(id);
    fs.lookup(n.parent, &format!(".{}.lumen", n.name))
}

fn load_doc(fs: &Fs, id: Id) -> Doc {
    side_file(fs, id).and_then(|s| fs.text(s)).and_then(|t| Doc::from_text(t).ok()).unwrap_or_else(|| Doc::new(&fs.path(id)))
}

/// Misura dell'originale da chiedere per mostrare `r` in dw×dh pixel, e la scala.
fn source_size(fs: &Fs, id: Id, r: &Recipe, dw: i32, dh: i32, crop: bool) -> (i32, i32, f32) {
    let (w, h) = aspect(fs, id);
    let (ow, oh) = r.oriented(w as u32, h as u32);
    let c = if crop { FULL } else { r.v[lm::CROP..lm::CROP + 4].try_into().unwrap() };
    let s = (dw as f32 * 10000.0 / c[2] as f32 / ow as f32).max(dh as f32 * 10000.0 / c[3] as f32 / oh as f32);
    let s = s.min(2400.0 / w as f32).min(1600.0 / h as f32).min(1.0);
    (((w as f32 * s) as i32).max(1), ((h as f32 * s) as i32).max(1), s)
}

/// Proporzioni della foto sviluppata (dopo rotazione e ritaglio).
fn shape_of(fs: &Fs, id: Id, r: &Recipe, crop: bool) -> (i32, i32) {
    let (w, h) = aspect(fs, id);
    let (ow, oh) = r.oriented(w as u32, h as u32);
    if crop || !r.cropped() {
        return (ow as i32, oh as i32);
    }
    ((ow as i64 * r.v[lm::CROP + 2] as i64 / 10000).max(1) as i32, (oh as i64 * r.v[lm::CROP + 3] as i64 / 10000).max(1) as i32)
}

/// Rettangolo con proporzioni w:h centrato in `area`.
fn fit(area: Rect, w: i32, h: i32) -> Rect {
    let k = (area.w as i64 * 4096 / w.max(1) as i64).min(area.h as i64 * 4096 / h.max(1) as i64);
    area.centered((w as i64 * k / 4096) as i32, (h as i64 * k / 4096) as i32)
}

/// Rettangolo in decimillesimi di `ir`.
fn sub(ir: Rect, c: [i32; 4]) -> Rect {
    let m = |v: i32, n: i32| (v as i64 * n as i64 / 10000) as i32;
    Rect::new(ir.x + m(c[0], ir.w), ir.y + m(c[1], ir.h), m(c[2], ir.w), m(c[3], ir.h))
}

fn hue_stops(h: f32, k: u8) -> [Color; 3] {
    match k {
        0 => [ops::hsv(h - 30.0, 0.8, 0.95), ops::hsv(h, 0.8, 0.95), ops::hsv(h + 30.0, 0.8, 0.95)],
        1 => [rgb(0x8A8A8E), ops::hsv(h, 0.45, 0.9), ops::hsv(h, 1.0, 0.95)],
        _ => [ops::hsv(h, 0.9, 0.25), ops::hsv(h, 0.8, 0.7), ops::hsv(h, 0.3, 1.0)],
    }
}

const RAINBOW: [Color; 7] = [0xFFFF3B30, 0xFFFFCC00, 0xFF34C759, 0xFF30D5C8, 0xFF0A84FF, 0xFFBF5AF2, 0xFFFF3B30];
const HUE_LABELS: [&str; 8] = ["Rossi", "Arancioni", "Gialli", "Verdi", "Acqua", "Blu", "Viola", "Magenta"];

impl Lumen {
    pub fn new(fs: &Fs, file: Option<Id>) -> Lumen {
        let file = file.filter(|&f| fs.exists(f) && is_photo(&fs.node(f).kind));
        let doc = file.map_or_else(|| Doc::new(""), |f| load_doc(fs, f));
        Lumen {
            file,
            live: doc.recipe().clone(),
            doc,
            mode: if file.is_some() { Mode::Loupe } else { Mode::Browse },
            tab: Tab::Adjust,
            src: Source::All,
            folded: [false, false, false, false, false, true, true, true, true, true, false],
            hsl_mode: 1,
            channel: 0,
            split: 500,
            picking: false,
            grid: true,
            query: String::new(),
            searching: false,
            clip: None,
            export: None,
            ex: ExForm::default(),
            batch: None,
            mask_sel: None,
            spot_clone: false,
            spot_size: 250,
            side_by_side: false,
            overlay: None,
            toast: None,
            scroll: [0; 3],
            total: [0; 3],
            areas: [Rect::default(); 3],
            hits: Vec::new(),
            sliders: Vec::new(),
            curve_rect: Rect::default(),
            tool_hits: Vec::new(),
            drag: None,
            mouse: (-1, -1),
            narrow: false,
            side_w: SIDE,
            img_rect: Rect::default(),
            cache: Cache::default(),
            recipes: BTreeMap::new(),
            thumbs: BTreeMap::new(),
            presets: None,
        }
    }

    /// Apre una foto (il suo documento accanto, o uno nuovo).
    pub fn open(&mut self, fs: &Fs, id: Id) {
        if self.file != Some(id) {
            self.file = Some(id);
            self.doc = load_doc(fs, id);
            self.live = self.doc.recipe().clone();
            self.picking = false;
            self.mask_sel = None;
        }
    }

    /// Foto della sorgente scelta, più recenti prima, filtrate dalla ricerca.
    pub fn photos(&mut self, fs: &Fs) -> Vec<Id> {
        let q = lower(&self.query);
        self.list(fs, self.src, &q)
    }

    fn list(&mut self, fs: &Fs, src: Source, q: &str) -> Vec<Id> {
        let mut v = match src {
            Source::Album(d) => fs.children(d).into_iter().filter(|&i| is_photo(&fs.node(i).kind)).collect(),
            _ => fs.all_of(fs.home, is_photo),
        };
        v.sort_by(|a, b| fs.node(*b).mtime.cmp(&fs.node(*a).mtime));
        match src {
            Source::Favorites => v.retain(|&i| fs.node(i).fav),
            Source::Edited => v.retain(|&i| !self.recipe_of(fs, i).is_default()),
            _ => {}
        }
        if !q.is_empty() {
            v.retain(|&i| lower(&fs.node(i).name).contains(q));
        }
        v
    }

    fn recipe_of(&mut self, fs: &Fs, id: Id) -> Recipe {
        if self.file == Some(id) {
            return self.live.clone();
        }
        self.recipes.entry(id).or_insert_with(|| load_doc(fs, id).recipe().clone()).clone()
    }

    /// La ricetta viva diventa un passo della cronologia e si salva.
    fn commit(&mut self, cx: &mut Ctx, label: &str) {
        if self.doc.version_mut().commit(label, self.live.clone()) {
            self.save(cx);
        }
    }

    fn save(&mut self, cx: &mut Ctx) {
        let Some(id) = self.file.filter(|&f| cx.fs.exists(f)) else { return };
        let b = self.doc.to_text().into_bytes();
        match side_file(cx.fs, id) {
            Some(s) => cx.fs.write(s, b),
            None => {
                let (parent, name) = (cx.fs.node(id).parent, cx.fs.node(id).name.clone());
                cx.fs.add(parent, &format!(".{name}.lumen"), Kind::Blob(b.clone()), b.len() as u64, cx.now_min);
            }
        }
        self.live = self.doc.recipe().clone();
        self.recipes.insert(id, self.live.clone());
    }

    fn undo(&mut self, cx: &mut Ctx, redo: bool) {
        let v = self.doc.version_mut();
        if if redo { v.redo() } else { v.undo() } {
            self.save(cx);
            self.say(cx, if redo { "Ripetuto" } else { "Annullato" });
        }
    }

    fn say(&mut self, cx: &Ctx, s: &str) {
        self.toast = Some((s.into(), cx.now_ms));
    }

    fn step(&mut self, cx: &mut Ctx, d: i32) {
        let list = self.photos(cx.fs);
        let i = self.file.and_then(|f| list.iter().position(|&x| x == f)).map_or(0, |i| (i as i32 + d).clamp(0, list.len() as i32 - 1) as usize);
        if let Some(&id) = list.get(i) {
            self.open(cx.fs, id);
        }
    }

    fn copy(&mut self, cx: &Ctx) {
        if self.file.is_some() {
            self.clip = Some(self.live.clone());
            self.say(cx, "Impostazioni copiate");
        }
    }

    fn paste(&mut self, cx: &mut Ctx) {
        if let (Some(c), Some(_)) = (self.clip.clone(), self.file) {
            self.live = self.live.look(&c);
            self.commit(cx, "Incolla impostazioni");
            self.say(cx, "Impostazioni incollate");
        }
    }

    fn virtual_copy(&mut self, cx: &mut Ctx) {
        if self.file.is_some() {
            let n = self.doc.free_name();
            self.doc.duplicate(&n);
            self.save(cx);
            self.say(cx, "Copia virtuale creata");
        }
    }

    fn snapshot(&mut self, cx: &mut Ctx) {
        if self.file.is_some() {
            let v = self.doc.version_mut();
            let n = format!("Istantanea {}", v.snaps.len() + 1);
            let r = v.recipe().clone();
            v.snaps.push((n, r));
            self.save(cx);
            self.say(cx, "Istantanea salvata");
        }
    }

    fn rotate(&mut self, cx: &mut Ctx, d: i32) {
        self.live.turn(d);
        self.commit(cx, if d > 0 { "Ruota a destra" } else { "Ruota a sinistra" });
    }

    fn set_mode(&mut self, m: Mode) {
        self.mode = if m != Mode::Browse && self.file.is_none() { Mode::Browse } else { m };
        self.picking = false;
    }

    // ---------------------------------------------------------------- anteprime

    /// Sviluppa la foto aperta per dw×dh pixel (in modalità ritaglio senza ritaglio).
    /// Ricetta in vista: quella attuale, o col preset sotto il puntatore (anteprima alla Lightroom).
    fn shown(&self) -> lm::Recipe {
        let mut r = self.live.clone();
        if let Some(&(_, Hit::Preset(k))) = self.hits.iter().rev().find(|(h, _)| self.hot(*h)) {
            r.apply_preset(lm::PRESETS[k].2);
        }
        r
    }

    fn render(&mut self, cx: &mut Ctx, id: Id, dw: i32, dh: i32, crop: bool) {
        let mut live = self.shown();
        if crop {
            // maschere e correttivi stanno sulla foto ritagliata
            (live.masks, live.spots) = (Vec::new(), Vec::new());
        }
        let (sw, sh, scale) = source_size(cx.fs, id, &live, dw, dh, crop);
        let c = &mut self.cache;
        if c.src != (id, sw, sh) {
            c.src = (id, sw, sh);
            c.src_img = to_img(cx.thumbs.get(cx.fs, id, sw, sh));
            c.geo = None;
        }
        let gk = (id, sw, sh, gkey(&live, crop), crop);
        if c.geo != Some(gk) {
            let mut g = live.clone();
            if crop {
                g.v[lm::CROP..lm::CROP + 4].copy_from_slice(&FULL);
            }
            c.geo_img = lm::geometry(&c.src_img, &g);
            c.before = to_bmp(c.geo_img.clone());
            c.geo = Some(gk);
            c.dev = None;
        }
        if c.dev.as_ref() != Some(&live) {
            let mut o = c.geo_img.clone();
            lm::tone(&mut o, &live, scale);
            let h = ops::histogram(&o);
            c.hist = [h.r, h.g, h.b];
            c.dev_bmp = to_bmp(o);
            c.dev = Some(live);
        }
    }

    /// Miniatura sviluppata (lato lungo `side` pixel).
    fn thumb(&mut self, cx: &mut Ctx, id: Id, side: i32) -> Bitmap {
        let r = self.recipe_of(cx.fs, id);
        let (w, h) = shape_of(cx.fs, id, &r, false);
        let (dw, dh) = if w >= h { (side, side * h / w.max(1)) } else { (side * w / h.max(1), side) };
        if r.is_default() {
            return cx.thumbs.get(cx.fs, id, dw.max(1), dh.max(1)).clone();
        }
        if let Some((k, s, b)) = self.thumbs.get(&id) {
            if *k == r && *s == side {
                return b.clone();
            }
        }
        let (sw, sh, scale) = source_size(cx.fs, id, &r, dw, dh, false);
        let b = to_bmp(lm::develop(&to_img(cx.thumbs.get(cx.fs, id, sw, sh)), &r, scale));
        self.thumbs.insert(id, (r, side, b.clone()));
        b
    }

    /// Anteprime dei preset sulla foto aperta (con la sua geometria).
    fn preset_thumbs(&mut self, cx: &mut Ctx, id: Id, side: i32) {
        let key = (id, gkey(&self.live, false), side);
        if self.presets.as_ref().is_some_and(|p| p.0 == key) {
            return;
        }
        let (w, h) = shape_of(cx.fs, id, &self.live, false);
        let (dw, dh) = if w >= h { (side, side * h / w.max(1)) } else { (side * w / h.max(1), side) };
        let (sw, sh, scale) = source_size(cx.fs, id, &self.live, dw, dh, false);
        let geo = lm::geometry(&to_img(cx.thumbs.get(cx.fs, id, sw, sh)), &self.live);
        let v = lm::PRESETS
            .iter()
            .map(|p| {
                let mut r = self.live.clone();
                r.apply_preset(p.2);
                let mut o = geo.clone();
                lm::tone(&mut o, &r, scale);
                to_bmp(o)
            })
            .collect();
        self.presets = Some((key, v));
    }

    // ---------------------------------------------------------------- disegno

    fn hit(&mut self, r: Rect, h: Hit) {
        self.hits.push((r, h));
    }

    fn hot(&self, r: Rect) -> bool {
        r.contains(self.mouse.0, self.mouse.1)
    }

    fn draw_sidebar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.areas[1] = r;
        let old = p.clip_to(r);
        let rh = th.row_h;
        let mut y = r.y + 6 - self.scroll[1];
        let x = r.x + 8;
        let w = r.w - 16;
        let header = |s: &mut Self, p: &mut Painter, icons: &mut crate::icons::Icons, y: &mut i32, label: &str, add: Option<Hit>| {
            *y += 8;
            ui::sidebar_header(p, x + 6, *y, label, &th);
            if let Some(h) = add {
                let b = Rect::new(x + w - 20, *y - 3, 20, 20);
                if s.hot(b) {
                    p.rrect(b, 5, th.hover);
                }
                draw_sym(p, icons, Sym::Plus, b.inset(5), th.text2);
                s.hit(b, h);
            }
            *y += th.fs_small + 8;
        };
        header(self, p, cx.icons, &mut y, "Libreria", None);
        let pics = cx.fs.pictures;
        let mut items: Vec<(Sym, String, Source)> = vec![(Sym::Photo, "Tutte le foto".into(), Source::All), (Sym::Sliders, "Modificate".into(), Source::Edited), (Sym::Heart, "Preferiti".into(), Source::Favorites)];
        let mut albums = vec![pics];
        albums.extend(cx.fs.children(pics).into_iter().filter(|&c| cx.fs.node(c).is_dir()));
        let n_lib = items.len();
        items.extend(albums.into_iter().map(|a| (Sym::Folder, if a == pics { "Immagini".into() } else { cx.fs.display_name(a) }, Source::Album(a))));
        for (k, (s, label, src)) in items.into_iter().enumerate() {
            if k == n_lib {
                header(self, p, cx.icons, &mut y, "Album", None);
            }
            let ir = Rect::new(x, y, w, rh);
            if self.hot(ir) && self.src != src {
                p.rrect(ir, 6, th.hover);
            }
            ui::sidebar_item(p, cx.icons, ir, s, &label, self.src == src && self.mode == Mode::Browse, &th);
            let n = format!("{}", self.list(cx.fs, src, "").len());
            let nw = p.text_w(th.fs_small, &n);
            p.text(ir.r() - 8 - nw, ir.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &n, th.text3);
            self.hit(ir, Hit::Src(src));
            y += rh;
        }
        if self.file.is_some() {
            header(self, p, cx.icons, &mut y, "Versioni", Some(Hit::NewVersion));
            for (i, v) in self.doc.versions.iter().enumerate() {
                let ir = Rect::new(x, y, w, rh);
                let sel = i == self.doc.cur;
                if self.hot(ir) && !sel {
                    p.rrect(ir, 6, th.hover);
                }
                ui::sidebar_item(p, cx.icons, ir, if i == 0 { Sym::Photo } else { Sym::Stack }, &v.name, sel, &th);
                self.hits.push((ir, Hit::Version(i)));
                y += rh;
            }
            header(self, p, cx.icons, &mut y, "Istantanee", Some(Hit::NewSnap));
            let snaps: Vec<String> = self.doc.version().snaps.iter().map(|s| s.0.clone()).collect();
            if snaps.is_empty() {
                p.text_fit(x + 8, y + 2, th.fs_small, "Nessuna — Cmd N per salvarne una", th.text3, w - 8, Weight::Regular);
                y += rh;
            }
            for (i, s) in snaps.iter().enumerate() {
                let ir = Rect::new(x, y, w, rh);
                if self.hot(ir) {
                    p.rrect(ir, 6, th.hover);
                }
                ui::sidebar_item(p, cx.icons, ir, Sym::Camera, s, false, &th);
                self.hit(ir, Hit::Snap(i));
                y += rh;
            }
            header(self, p, cx.icons, &mut y, "Cronologia", None);
            let v = self.doc.version();
            let steps: Vec<(usize, String)> = v.steps.iter().enumerate().rev().map(|(i, s)| (i, s.0.clone())).collect();
            let at = v.at;
            let sh = th.fs + 10;
            for (i, s) in steps {
                let ir = Rect::new(x, y, w, sh);
                if i == at {
                    p.rrect(ir, 6, th.sel_soft);
                } else if self.hot(ir) {
                    p.rrect(ir, 6, th.hover);
                }
                let c = if i > at { th.text3 } else { th.text };
                let nw = p.text_w(th.fs_small, "00");
                let num = format!("{}", i + 1);
                let numw = p.text_w(th.fs_small, &num);
                p.text(ir.x + 8 + nw - numw, ir.y + (sh - th.fs_small * 5 / 4) / 2, th.fs_small, &num, th.text3);
                p.text_fit(ir.x + 16 + nw, ir.y + (sh - th.fs * 5 / 4) / 2, th.fs, &s, c, ir.w - nw - 22, if i == at { Weight::Medium } else { Weight::Regular });
                self.hit(ir, Hit::Step(i));
                y += sh;
            }
        }
        self.total[1] = y + self.scroll[1] - r.y + 12;
        ui::scrollbar(p, r, self.total[1], r.h, self.scroll[1], &th);
        p.restore(old);
    }

    fn draw_browser(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.areas[2] = r;
        p.fill(r, th.window);
        let list = self.photos(cx.fs);
        let old = p.clip_to(r);
        let pad = if self.narrow { 12 } else { 24 };
        let mut y = r.y + pad - 4 - self.scroll[2];
        let title = match self.src {
            Source::All => "Tutte le foto".into(),
            Source::Edited => "Modificate".into(),
            Source::Favorites => "Preferiti".into(),
            Source::Album(d) if d == cx.fs.pictures => "Immagini".into(),
            Source::Album(d) => cx.fs.display_name(d),
        };
        let tsize = th.fs_title * 3 / 2;
        p.text_ex(r.x + pad, y, tsize, &title, th.text, Face::Ui, Weight::Bold);
        y += tsize * 5 / 4 + 2;
        let edited = list.iter().filter(|&&i| !self.recipe_of(cx.fs, i).is_default()).count();
        let sub = if self.query.is_empty() { format!("{} foto · {} modificate", list.len(), edited) } else { format!("{} risultati per «{}»", list.len(), self.query) };
        p.text(r.x + pad, y, th.fs_small, &sub, th.text2);
        y += th.fs_small + 18;
        if list.is_empty() {
            let er = Rect::new(r.x, y, r.w, (r.b() - y).max(120));
            let c = er.centered(64, 64).offset(0, -th.fs * 2);
            p.circle(c.cx(), c.cy(), 32, th.sel_soft);
            draw_sym(p, cx.icons, if self.query.is_empty() { Sym::Photo } else { Sym::Search }, c.inset(18), th.text2);
            let (t, s) = if self.query.is_empty() { ("Nessuna foto qui", "Le foto modificate e i preferiti compaiono da soli in questa vista.") } else { ("Nessun risultato", "Prova con un altro nome di file.") };
            p.text_center(Rect::new(er.x, c.b() + 14, er.w, th.fs_title * 5 / 4), th.fs_title, t, th.text, Weight::Bold);
            p.text_center(Rect::new(er.x + 20, c.b() + 18 + th.fs_title * 3 / 2, er.w - 40, th.fs * 5 / 4), th.fs_small, s, th.text2, Weight::Regular);
        }
        let target = if self.narrow { 104 } else { 172 };
        let gap = if self.narrow { 8 } else { 14 };
        let cols = ((r.w - 2 * pad + gap) / (target + gap)).max(1);
        let cw = (r.w - 2 * pad - (cols - 1) * gap) / cols;
        let ch = cw * 3 / 4;
        let rowh = ch + th.fs_small + 16;
        for (k, &id) in list.iter().enumerate() {
            let (col, row) = (k as i32 % cols, k as i32 / cols);
            let tile = Rect::new(r.x + pad + col * (cw + gap), y + row * (rowh + gap), cw, rowh);
            if tile.b() < r.y || tile.y > r.b() {
                self.hit(tile, Hit::Photo(id));
                continue;
            }
            let cell = Rect::new(tile.x, tile.y, cw, ch);
            let sel = self.file == Some(id);
            p.rrect(cell, 8, if sel { fade(th.accent, 46) } else if self.hot(tile) { th.sel_soft } else { th.hover });
            let d = p.dev(cell.inset(8));
            let b = self.thumb(cx, id, d.w.max(d.h));
            let ir = fit(cell.inset(8), b.w, b.h);
            p.shadow(ir, 2, 6, 2, rgba(0, 50));
            p.image(&b, ir, 2);
            if sel {
                p.stroke(cell, 8, 2, th.accent);
            }
            let (fav, name) = (cx.fs.node(id).fav, cx.fs.node(id).name.clone());
            let mut bx = ir.r() - 6;
            if !self.recipe_of(cx.fs, id).is_default() {
                let br = Rect::new(bx - 20, ir.b() - 26, 20, 20);
                p.circle(br.cx(), br.cy(), 10, rgba(0, 120));
                draw_sym(p, cx.icons, Sym::Sliders, br.inset(5), rgb(0xFFFFFF));
                bx -= 24;
            }
            if fav {
                let br = Rect::new(bx - 20, ir.b() - 26, 20, 20);
                p.circle(br.cx(), br.cy(), 10, rgba(0, 120));
                draw_sym(p, cx.icons, Sym::HeartFull, br.inset(5), rgb(0xFFFFFF));
            }
            p.text_fit(tile.x + 4, cell.b() + 6, th.fs_small, &name, if sel { th.text } else { th.text2 }, cw - 8, if sel { Weight::Medium } else { Weight::Regular });
            self.hit(tile, Hit::Photo(id));
        }
        let rows = (list.len() as i32 + cols - 1) / cols;
        self.total[2] = y + self.scroll[2] - r.y + rows * (rowh + gap) + pad;
        ui::scrollbar(p, r.inset(2), self.total[2], r.h, self.scroll[2], &th);
        p.restore(old);
    }

    fn empty_state(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, th.window);
        let k = if r.h < 260 { 22 } else { 36 };
        let bh = th.fs * 2 + 4;
        let total = 2 * k + 14 + th.fs_title * 5 / 4 + 6 + th.fs * 5 / 4 + 16 + bh;
        let mut y = r.y + (r.h - total) / 2;
        p.circle(r.cx(), y + k, k, th.sel_soft);
        draw_sym(p, cx.icons, Sym::Sliders, Rect::new(r.cx() - k / 2, y + k / 2, k, k), th.accent);
        y += 2 * k + 14;
        p.text_center(Rect::new(r.x, y, r.w, th.fs_title * 5 / 4), th.fs_title, "Nessuna foto da sviluppare", th.text, Weight::Bold);
        y += th.fs_title * 5 / 4 + 6;
        p.text_center(Rect::new(r.x + 20, y, r.w - 40, th.fs * 5 / 4), th.fs, "Scegli una foto nella libreria per iniziare.", th.text2, Weight::Regular);
        y += th.fs * 5 / 4 + 16;
        let bw = p.text_w(th.fs, "Sfoglia la libreria") + 32;
        let b = Rect::new(r.cx() - bw / 2, y, bw, bh);
        ui::button(p, b, "Sfoglia la libreria", true, &th);
        self.hit(b, Hit::Mode(Mode::Browse));
    }

    fn draw_canvas(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x161618) } else { rgb(0xE4E4E7) });
        let crop = self.tab == Tab::Crop;
        let (w, h) = shape_of(cx.fs, id, &self.live, crop);
        let pad = if self.narrow { 10 } else { 28 };
        let side = self.mode == Mode::Compare && self.side_by_side && !crop;
        let ctl = if self.mode == Mode::Compare && !crop { th.fs + 22 } else { 0 };
        let area = Rect::new(r.x, r.y, r.w, r.h - ctl).inset(pad);
        let (before_r, area) = if side {
            let hw = (area.w - pad / 2) / 2;
            (fit(Rect::new(area.x, area.y, hw, area.h), w, h), Rect::new(area.r() - hw, area.y, hw, area.h))
        } else {
            (Rect::default(), area)
        };
        let ir = fit(area, w, h);
        self.img_rect = ir;
        let d = p.dev(ir);
        self.render(cx, id, d.w.max(1), d.h.max(1), crop);
        p.shadow(ir, 0, 14, 4, rgba(0, if th.dark { 160 } else { 70 }));
        self.hit(ir, Hit::Canvas);
        if ctl > 0 {
            let sw = (p.text_w(th.fs_small, "Affiancata") + 28) * 2;
            let sr = Rect::new(r.cx() - sw / 2, r.b() - ctl + 2, sw, th.fs + 8);
            ui::segmented_text(p, sr, &["Divisa", "Affiancata"], side as usize, &th);
            self.hit(ui::seg_rect(sr, 2, 0), Hit::Side(false));
            self.hit(ui::seg_rect(sr, 2, 1), Hit::Side(true));
        }
        if side {
            p.shadow(before_r, 0, 14, 4, rgba(0, if th.dark { 160 } else { 70 }));
            p.image(&self.cache.before, before_r, 0);
            p.image(&self.cache.dev_bmp, ir, 0);
            for (label, q) in [("Prima", before_r), ("Dopo", ir)] {
                let lw = p.text_w_ex(th.fs_small, label, Face::Ui, Weight::Medium) + 16;
                let lr = Rect::new(q.x + 10, q.y + 10, lw, th.fs_small + 10);
                p.rrect(lr, lr.h / 2, rgba(0, 130));
                p.text_center(lr, th.fs_small, label, rgb(0xFFFFFF), Weight::Medium);
            }
        } else if self.mode == Mode::Compare && !crop {
            let sx = ir.x + ir.w * self.split / 1000;
            p.image(&self.cache.dev_bmp, ir, 0);
            let old = p.clip_to(Rect::new(ir.x, ir.y, sx - ir.x, ir.h));
            p.image(&self.cache.before, ir, 0);
            p.restore(old);
            p.fill(Rect::new(sx - 1, ir.y, 2, ir.h), rgb(0xFFFFFF));
            p.shadow(Rect::new(sx - 14, ir.cy() - 14, 28, 28), 14, 6, 1, rgba(0, 90));
            p.circle(sx, ir.cy(), 14, rgb(0xFFFFFF));
            draw_sym(p, cx.icons, Sym::Back, Rect::new(sx - 12, ir.cy() - 5, 10, 10), rgb(0x3A3A3C));
            draw_sym(p, cx.icons, Sym::Forward, Rect::new(sx + 2, ir.cy() - 5, 10, 10), rgb(0x3A3A3C));
            for (label, right) in [("Prima", false), ("Dopo", true)] {
                let lw = p.text_w_ex(th.fs_small, label, Face::Ui, Weight::Medium) + 16;
                let lr = Rect::new(if right { ir.r() - lw - 10 } else { ir.x + 10 }, ir.y + 10, lw, th.fs_small + 10);
                p.rrect(lr, lr.h / 2, rgba(0, 130));
                p.text_center(lr, th.fs_small, label, rgb(0xFFFFFF), Weight::Medium);
            }
            self.hit(Rect::new(sx - 16, ir.y, 32, ir.h), Hit::Divider);
        } else {
            p.image(&self.cache.dev_bmp, ir, 0);
        }
        if crop {
            self.crop_overlay(p, ir);
        }
        if self.tab == Tab::Local {
            self.local_overlay(p, ir);
        }
        if self.picking {
            let t = "Fai clic su un punto che dovrebbe essere grigio neutro";
            let tw = (p.text_w(th.fs_small, t) + 40).min(r.w - 20);
            let hr = Rect::new(r.cx() - tw / 2, r.y + 10, tw, th.fs_small + 14);
            p.rrect(hr, hr.h / 2, rgba(0, 150));
            draw_sym(p, cx.icons, Sym::Dropper, Rect::new(hr.x + 10, hr.cy() - 6, 12, 12), rgb(0xFFFFFF));
            p.text_fit(hr.x + 28, hr.y + 7, th.fs_small, t, rgb(0xFFFFFF), hr.w - 36, Weight::Medium);
        }
    }

    fn crop_overlay(&mut self, p: &mut Painter, ir: Rect) {
        let c: [i32; 4] = self.live.v[lm::CROP..lm::CROP + 4].try_into().unwrap();
        let cr = sub(ir, c);
        let dim = rgba(0, 150);
        p.fill(Rect::new(ir.x, ir.y, ir.w, cr.y - ir.y), dim);
        p.fill(Rect::new(ir.x, cr.b(), ir.w, ir.b() - cr.b()), dim);
        p.fill(Rect::new(ir.x, cr.y, cr.x - ir.x, cr.h), dim);
        p.fill(Rect::new(cr.r(), cr.y, ir.r() - cr.r(), cr.h), dim);
        if self.grid || matches!(self.drag, Some(Drag::Crop(..))) {
            for k in 1..3 {
                p.fill(Rect::new(cr.x + cr.w * k / 3, cr.y, 1, cr.h), rgba(0xFFFFFF, 110));
                p.fill(Rect::new(cr.x, cr.y + cr.h * k / 3, cr.w, 1), rgba(0xFFFFFF, 110));
            }
        }
        p.stroke(cr, 0, 1, rgba(0xFFFFFF, 220));
        let (l, t) = (16.min(cr.w / 3), 3);
        for (k, (x, y)) in [(cr.x, cr.y), (cr.r(), cr.y), (cr.x, cr.b()), (cr.r(), cr.b())].into_iter().enumerate() {
            let (sx, sy) = (if k % 2 == 0 { 1 } else { -1 }, if k < 2 { 1 } else { -1 });
            p.fill(Rect::new(if sx > 0 { x - t } else { x - l }, if sy > 0 { y - t } else { y }, l + t, t), rgb(0xFFFFFF));
            p.fill(Rect::new(if sx > 0 { x - t } else { x }, if sy > 0 { y - t } else { y - l }, t, l + t), rgb(0xFFFFFF));
        }
        for (x, y) in [(cr.cx(), cr.y), (cr.cx(), cr.b()), (cr.x, cr.cy()), (cr.r(), cr.cy())] {
            let hor = y == cr.y || y == cr.b();
            p.fill(if hor { Rect::new(x - 10, y - 2, 20, 3) } else { Rect::new(x - 2, y - 10, 3, 20) }, rgb(0xFFFFFF));
        }
    }

    fn draw_strip(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        p.fill(r, th.window);
        p.fill(Rect::new(r.x, r.y, r.w, 1), th.sep);
        let list = self.photos(cx.fs);
        let h = r.h - 22;
        let cw = h * 4 / 3;
        let gap = 8;
        let cur = self.file.and_then(|f| list.iter().position(|&x| x == f)).unwrap_or(0) as i32;
        let total = list.len() as i32 * (cw + gap) - gap;
        // corta: centrata; lunga: la foto corrente al centro, senza vuoti ai lati
        let x0 = if total <= r.w - 24 { r.cx() - total / 2 } else { (r.cx() - cw / 2 - cur * (cw + gap)).min(r.x + 12).max(r.r() - 12 - total) };
        let old = p.clip_to(r);
        for (k, &id) in list.iter().enumerate() {
            let cell = Rect::new(x0 + k as i32 * (cw + gap), r.y + 11, cw, h);
            if cell.r() < r.x || cell.x > r.r() {
                continue;
            }
            let sel = self.file == Some(id);
            if sel || self.hot(cell) {
                p.rrect(cell.inset(-4), 7, if sel { fade(th.accent, 70) } else { th.hover });
            }
            let d = p.dev(cell);
            let b = self.thumb(cx, id, d.w.max(d.h));
            let ir = fit(cell, b.w, b.h);
            p.image(&b, ir, 3);
            if sel {
                p.stroke(ir.inset(-2), 4, 2, th.accent);
            }
            if !self.recipe_of(cx.fs, id).is_default() {
                p.circle(ir.r() - 8, ir.b() - 8, 6, rgba(0, 130));
                draw_sym(p, cx.icons, Sym::Sliders, Rect::new(ir.r() - 12, ir.b() - 12, 8, 8), rgb(0xFFFFFF));
            }
            self.hit(cell, Hit::Photo(id));
        }
        // sfumature ai bordi dove la pellicola continua
        for k in 0..32i32 {
            let c = fade(th.window, (32 - k) as u32 * 255 / 32);
            if x0 < r.x {
                p.fill(Rect::new(r.x + k, r.y + 1, 1, r.h - 1), c);
            }
            if x0 + total > r.r() {
                p.fill(Rect::new(r.r() - 1 - k, r.y + 1, 1, r.h - 1), c);
            }
        }
        p.restore(old);
    }

    /// Riga con etichetta, slider e valore; ritorna l'altezza.
    fn slider_row(&mut self, p: &mut Painter, th: &Theme, x: i32, y: i32, w: i32, label: &str, value: &str, v1000: i32, stops: Option<&[Color]>, bipolar: bool, hit: Hit) -> i32 {
        let rh = th.fs + 16;
        let lw = (w * 36 / 100).clamp(58, 112);
        let vw = p.text_w(th.fs_small, "−0,00°") + 4;
        let ty = y + (rh - th.fs_small * 5 / 4) / 2;
        p.text_fit(x, ty, th.fs_small, label, th.text, lw - 6, Weight::Regular);
        let sr = Rect::new(x + lw + 6, y, w - lw - vw - 14, rh);
        match stops {
            Some(s) => ui::slider_gradient(p, sr, v1000, s, th),
            None if bipolar => ui::slider_bipolar(p, sr, v1000 - 500, th),
            None => ui::slider(p, sr, v1000, th),
        }
        let tw = p.text_w(th.fs_small, value);
        p.text(x + w - tw, ty, th.fs_small, value, th.text2);
        self.hit(Rect::new(x, y, w, rh), hit);
        self.sliders.push((hit, sr));
        rh
    }

    fn param_row(&mut self, p: &mut Painter, th: &Theme, x: i32, y: i32, w: i32, i: usize) -> i32 {
        let pr = &PARAMS[i];
        let v = self.live.v[i];
        let v1000 = (v - pr.min) * 1000 / (pr.max - pr.min);
        let stops: Option<Vec<Color>> = match i {
            lm::TEMP => Some(vec![rgb(0x3F7FE8), rgb(0xD8DCE0), rgb(0xF0B53C)]),
            lm::TINT => Some(vec![rgb(0x48C760), rgb(0xD8DCE0), rgb(0xD94CD6)]),
            12 | 14 => Some(RAINBOW.to_vec()),
            13 | 15 => Some(vec![rgb(0x8A8A8E), ops::hsv(self.live.v[i - 1] as f32, 1.0, 0.95)]),
            _ => None,
        };
        self.slider_row(p, th, x, y, w, pr.label, &self.live.show(i), v1000, stops.as_deref(), pr.min < 0 && pr.max == -pr.min, Hit::Param(i))
    }

    fn draw_inspector(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        let th = *cx.th;
        p.fill(r, th.window);
        p.fill(Rect::new(r.x, r.y, 1, r.h), th.sep);
        let pad = if self.narrow { 10 } else { 14 };
        let tabs = Rect::new(r.x + pad, r.y + 10, r.w - 2 * pad, th.fs + 12);
        ui::segmented_text(p, tabs, &TABS.map(|t| t.1), TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0), &th);
        for (i, t) in TABS.iter().enumerate() {
            self.hit(ui::seg_rect(tabs, 4, i), Hit::Tab(t.0));
        }
        let body = Rect::new(r.x + 1, tabs.b() + 10, r.w - 1, r.b() - tabs.b() - 10);
        p.fill(Rect::new(r.x + 1, body.y - 1, r.w - 1, 1), th.sep);
        self.areas[0] = body;
        let old = p.clip_to(body);
        let (x, w) = (body.x + pad, body.w - 2 * pad);
        let mut y = body.y + 12 - self.scroll[0];
        match self.tab {
            Tab::Adjust => y = self.adjust_panel(cx, p, x, y, w, id),
            Tab::Presets => y = self.presets_panel(cx, p, x, y, w, id),
            Tab::Crop => y = self.crop_panel(cx, p, x, y, w),
            Tab::Local => y = self.local_panel(cx, p, x, y, w),
        }
        self.total[0] = y + self.scroll[0] - body.y + 16;
        ui::scrollbar(p, body, self.total[0], body.h, self.scroll[0], &th);
        p.restore(old);
    }

    fn adjust_panel(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32, id: Id) -> i32 {
        let th = *cx.th;
        // istogramma
        let tiny = self.areas[0].h < 200;
        let hh = if tiny { 40 } else if self.narrow { 54 } else { 86 };
        let hr = Rect::new(x, y, w, hh);
        p.rrect(hr, 8, if th.dark { rgb(0x111113) } else { rgb(0x2A2A2D) });
        let max = self.cache.hist.iter().flat_map(|c| c[2..254].iter()).copied().max().unwrap_or(1).max(1);
        let inner = hr.inset(6);
        for (c, col) in self.cache.hist.iter().zip([rgba(0xFF453A, 150), rgba(0x32D74B, 130), rgba(0x0A84FF, 150)]) {
            for k in 0..inner.w {
                let b0 = (k * 256 / inner.w) as usize;
                let b1 = (((k + 1) * 256 / inner.w) as usize).max(b0 + 1);
                let v = c[b0..b1].iter().max().copied().unwrap_or(0);
                let bh = ((v as u64 * inner.h as u64 / max as u64) as i32).min(inner.h);
                if bh > 0 {
                    p.fill(Rect::new(inner.x + k, inner.b() - bh, 1, bh), col);
                }
            }
        }
        y = hr.b() + 6;
        let (iw, ih) = aspect(cx.fs, id);
        let n = &cx.fs.node(id).name;
        let ext = n.rsplit_once('.').map_or(String::new(), |e| e.1.to_ascii_uppercase());
        if !tiny {
            p.text_fit(x + 2, y, th.fs_small, &format!("{iw} × {ih} · {ext}"), th.text2, w, Weight::Regular);
            y += th.fs_small + 6;
        }
        y += 6;
        for s in 0..SECTIONS.len() {
            if SECTIONS[s].0 == "ritaglio" {
                continue;
            }
            y = self.section(cx, p, x, y, w, s);
        }
        y
    }

    fn section(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32, s: usize) -> i32 {
        let th = *cx.th;
        let hh = th.fs + 18;
        let head = Rect::new(x - 4, y, w + 8, hh);
        if self.hot(head) {
            p.rrect(head, 6, th.hover);
        }
        let open = !self.folded[s];
        draw_sym(p, cx.icons, if open { Sym::ChevronDown } else { Sym::Chevron }, Rect::new(x, y + hh / 2 - 5, 10, 10), th.text2);
        p.text_ex(x + 18, y + (hh - th.fs * 5 / 4) / 2, th.fs, SECTIONS[s].1, th.text, Face::Ui, Weight::Bold);
        self.hit(head, Hit::Fold(s));
        let mut rx = x + w;
        if !self.live.section_default(s) {
            let b = Rect::new(rx - 22, y + (hh - 22) / 2, 22, 22);
            if self.hot(b) {
                p.rrect(b, 5, th.hover);
            }
            draw_sym(p, cx.icons, Sym::Undo, b.inset(5), th.text2);
            self.hit(b, Hit::Reset(s));
            rx -= 26;
        }
        match SECTIONS[s].0 {
            "base" => {
                let bw = p.text_w_ex(th.fs_small, "Auto", Face::Ui, Weight::Medium) + 30;
                let b = Rect::new(rx - bw, y + (hh - th.fs_small - 10) / 2, bw, th.fs_small + 10);
                p.rrect(b, b.h / 2, if self.hot(b) { fade(th.accent, 60) } else { fade(th.accent, 36) });
                draw_sym(p, cx.icons, Sym::Wand, Rect::new(b.x + 8, b.cy() - 5, 10, 10), th.accent);
                p.text_ex(b.x + 22, b.y + 4, th.fs_small, "Auto", th.accent, Face::Ui, Weight::Medium);
                self.hit(b, Hit::Auto);
            }
            "bianco" => {
                let b = Rect::new(rx - 24, y + (hh - 24) / 2, 24, 24);
                if self.picking || self.hot(b) {
                    p.rrect(b, 6, if self.picking { th.accent } else { th.hover });
                }
                draw_sym(p, cx.icons, Sym::Dropper, b.inset(5), if self.picking { rgb(0xFFFFFF) } else { th.text2 });
                self.hit(b, Hit::Pick);
            }
            _ => {}
        }
        y += hh + 2;
        if open {
            match SECTIONS[s].0 {
                "curva" => y = self.curve_editor(cx, p, x, y, w),
                "colore" => {
                    let seg = Rect::new(x, y, w, th.fs + 10);
                    ui::segmented_text(p, seg, &["Tinta", "Saturazione", "Luminanza"], self.hsl_mode as usize, &th);
                    for k in 0..3 {
                        self.hit(ui::seg_rect(seg, 3, k), Hit::HslMode(k as u8));
                    }
                    y = seg.b() + 6;
                    for h in 0..8 {
                        let v = self.live.hsl[h][self.hsl_mode as usize];
                        let stops = hue_stops(ops::HUES[h], self.hsl_mode);
                        p.circle(x + 5, y + (th.fs + 16) / 2, 5, ops::hsv(ops::HUES[h], 0.85, 0.95));
                        y += self.slider_row(p, &th, x + 16, y, w - 16, HUE_LABELS[h], &lm::show(1, v), (v + 100) * 5, Some(&stops), true, Hit::Hsl(h));
                    }
                }
                "bianconero" => {
                    let seg = Rect::new(x, y, w, th.fs + 10);
                    ui::segmented_text(p, seg, &["No", "Neutro", "Rosso", "Verde", "Blu"], self.live.v[lm::MONO] as usize, &th);
                    for k in 0..5 {
                        self.hit(ui::seg_rect(seg, 5, k), Hit::Mono(k as i32));
                    }
                    y = seg.b() + 6;
                }
                _ => {
                    for i in SECTIONS[s].2.clone() {
                        y += self.param_row(p, &th, x, y, w, i);
                    }
                }
            }
            y += 6;
        }
        p.fill(Rect::new(x, y + 3, w, 1), th.sep);
        y + 8
    }

    fn curve_editor(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32) -> i32 {
        let th = *cx.th;
        let seg = Rect::new(x, y, w.min(200), th.fs + 10);
        ui::segmented_text(p, seg, &["RGB", "Rosso", "Verde", "Blu"], self.channel as usize, &th);
        for k in 0..4 {
            self.hit(ui::seg_rect(seg, 4, k), Hit::Channel(k as u8));
        }
        y = seg.b() + 8;
        let side = w.min(260);
        let a = Rect::new(x + (w - side) / 2, y, side, side * 3 / 4);
        p.rrect(a.inset(-1), 6, if th.dark { rgb(0x111113) } else { rgb(0xF4F4F6) });
        // istogramma del canale, appena accennato
        let ch = self.channel as usize;
        let hist: [u32; 256] = if ch == 0 { core::array::from_fn(|i| (self.cache.hist[0][i] + self.cache.hist[1][i] + self.cache.hist[2][i]) / 3) } else { self.cache.hist[ch - 1] };
        let max = hist[2..254].iter().copied().max().unwrap_or(1).max(1);
        for k in 0..a.w {
            let v = hist[(k * 256 / a.w) as usize];
            let bh = ((v as u64 * a.h as u64 * 7 / 10 / max as u64) as i32).min(a.h);
            p.fill(Rect::new(a.x + k, a.b() - bh, 1, bh), fade(th.text3, 70));
        }
        for k in 1..4 {
            p.fill(Rect::new(a.x + a.w * k / 4, a.y, 1, a.h), th.sep);
            p.fill(Rect::new(a.x, a.y + a.h * k / 4, a.w, 1), th.sep);
        }
        let col = [th.text, rgb(0xFF453A), rgb(0x32D74B), rgb(0x0A84FF)][ch];
        p.line(a.x, a.b(), a.r(), a.y, 12, fade(th.text3, 120));
        let pts = self.points(ch);
        let lut = ops::curve(&pts);
        let at = |i: usize| (a.x + i as i32 * a.w / 255, a.b() - lut[i] as i32 * a.h / 255);
        for i in (0..255).step_by(3) {
            let (p0, p1) = (at(i), at((i + 3).min(255)));
            p.line(p0.0, p0.1, p1.0, p1.1, 26, col);
        }
        for (k, &(i, o)) in pts.iter().enumerate() {
            let (px, py) = (a.x + i as i32 * a.w / 255, a.b() - o as i32 * a.h / 255);
            let on = matches!(self.drag, Some(Drag::Point(j, _)) if j == k);
            p.circle(px, py, 6, if on { th.accent } else { rgb(0xFFFFFF) });
            p.ring(px, py, 6, 1, rgba(0, 90));
        }
        self.hit(a.inset(-6), Hit::Curve);
        self.curve_rect = a;
        a.b() + 8
    }

    fn points(&self, ch: usize) -> Vec<(u8, u8)> {
        let c = &self.live.curves[ch];
        if c.is_empty() { vec![(0, 0), (255, 255)] } else { c.clone() }
    }

    fn presets_panel(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32, id: Id) -> i32 {
        let th = *cx.th;
        let gap = 10;
        let cw = (w - gap) / 2;
        let ch = cw * 2 / 3;
        let d = p.dev(Rect::new(0, 0, cw, ch));
        self.preset_thumbs(cx, id, d.w.max(d.h));
        let mut group = "";
        let mut col = 0;
        for (k, (g, name, text)) in lm::PRESETS.iter().enumerate() {
            if *g != group {
                if col == 1 {
                    y += ch + th.fs_small + 18;
                    col = 0;
                }
                group = g;
                p.text_ex(x, y, th.fs_small, g, th.text2, Face::Ui, Weight::Bold);
                y += th.fs_small + 10;
            }
            let cell = Rect::new(x + col * (cw + gap), y, cw, ch);
            let mut r = self.live.clone();
            r.apply_preset(text);
            let sel = r == self.live;
            p.rrect(cell, 6, if th.dark { rgb(0x111113) } else { rgb(0xE8E8EB) });
            if let Some(b) = self.presets.as_ref().map(|p| &p.1[k]) {
                // da bordo a bordo: si giudica il colore, non le proporzioni
                let s = (cell.w as f32 / b.w.max(1) as f32).max(cell.h as f32 / b.h.max(1) as f32);
                let old = p.clip_to(cell);
                p.image(b, cell.centered((b.w as f32 * s) as i32 + 1, (b.h as f32 * s) as i32 + 1), 0);
                p.restore(old);
            }
            if sel {
                p.stroke(cell.inset(-3), 8, 2, th.accent);
            } else if self.hot(cell) {
                p.stroke(cell.inset(-3), 8, 2, th.sep);
            }
            p.text_fit(cell.x + 2, cell.b() + 5, th.fs_small, name, if sel { th.accent } else { th.text }, cw - 4, if sel { Weight::Medium } else { Weight::Regular });
            self.hit(Rect::new(cell.x, cell.y, cw, ch + th.fs_small + 8), Hit::Preset(k));
            col += 1;
            if col == 2 {
                col = 0;
                y += ch + th.fs_small + 18;
            }
        }
        if col == 1 {
            y += ch + th.fs_small + 18;
        }
        y += 4;
        let bw = (w - gap) / 2;
        let bh = th.fs + 12;
        for (k, (label, h)) in [("Copia", Hit::Copy), ("Incolla", Hit::Paste)].into_iter().enumerate() {
            let b = Rect::new(x + k as i32 * (bw + gap), y, bw, bh);
            ui::button(p, b, label, false, &th);
            if h == Hit::Paste && self.clip.is_none() {
                p.rrect(b, 6, fade(th.window, 140));
            }
            self.hit(b, h);
        }
        y += bh + 6;
        p.text_fit(x, y, th.fs_small, "Copia e incolla l'aspetto su altre foto (Maiusc Cmd C / V)", th.text3, w, Weight::Regular);
        y + th.fs_small + 8
    }

    fn crop_panel(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32) -> i32 {
        let th = *cx.th;
        let label = |p: &mut Painter, y: &mut i32, s: &str| {
            p.text_ex(x, *y, th.fs_small, s, th.text2, Face::Ui, Weight::Bold);
            *y += th.fs_small + 10;
        };
        label(p, &mut y, "Proporzioni");
        let cols = 4;
        let gap = 6;
        let cw = (w - gap * (cols - 1)) / cols;
        let chh = th.fs + 10;
        for (k, a) in lm::ASPECTS.iter().enumerate() {
            let c = Rect::new(x + (k as i32 % cols) * (cw + gap), y + (k as i32 / cols) * (chh + gap), cw, chh);
            let sel = self.live.v[lm::ASPECT] == k as i32;
            p.rrect(c, 6, if sel { th.accent } else if self.hot(c) { th.control_hi } else { th.control });
            if !sel {
                p.stroke(c, 6, 1, th.sep);
            }
            p.text_center(c, th.fs_small, a.0, if sel { rgb(0xFFFFFF) } else { th.text }, if sel { Weight::Medium } else { Weight::Regular });
            self.hit(c, Hit::Aspect(k));
        }
        y += 2 * (chh + gap) + 12;
        y += self.param_row(p, &th, x, y, w, lm::STRAIGHTEN) + 10;
        label(p, &mut y, "Ruota e rifletti");
        let bw = (w - 3 * gap) / 4;
        for (k, (s, h)) in [(Sym::Rotate, Hit::Rotate(-1)), (Sym::RotateCw, Hit::Rotate(1)), (Sym::FlipH, Hit::Flip(true)), (Sym::FlipV, Hit::Flip(false))].into_iter().enumerate() {
            let b = Rect::new(x + k as i32 * (bw + gap), y, bw, th.fs + 16);
            let on = match h {
                Hit::Flip(true) => self.live.v[lm::FLIP_H] != 0,
                Hit::Flip(false) => self.live.v[lm::FLIP_V] != 0,
                _ => false,
            };
            p.rrect(b, 6, if on { fade(th.accent, 50) } else if self.hot(b) { th.control_hi } else { th.control });
            p.stroke(b, 6, 1, th.sep);
            let k2 = b.h * 64 / 100;
            draw_sym(p, cx.icons, s, b.centered(k2, k2), if on { th.accent } else { th.text });
            self.hit(b, h);
        }
        y += th.fs + 28;
        let gr = Rect::new(x, y, w, th.fs + 14);
        p.text(x, y + (gr.h - th.fs * 5 / 4) / 2, th.fs, "Griglia dei terzi", th.text);
        ui::toggle(p, Rect::new(gr.r() - 34, gr.y, 34, gr.h), self.grid, &th);
        self.hit(gr, Hit::Grid);
        y += gr.h + 16;
        let bw = (w - gap) / 2;
        let b1 = Rect::new(x, y, bw, th.fs + 14);
        let b2 = Rect::new(x + bw + gap, y, bw, th.fs + 14);
        ui::button(p, b1, "Ripristina", false, &th);
        ui::button(p, b2, "Fine", true, &th);
        self.hit(b1, Hit::CropReset);
        self.hit(b2, Hit::CropDone);
        y + b1.h + 10
    }

    /// Ritocca: maschere (radiale, lineare, pennello) con le loro regolazioni, e il correttivo.
    fn local_panel(&mut self, cx: &mut Ctx, p: &mut Painter, x: i32, mut y: i32, w: i32) -> i32 {
        let th = *cx.th;
        let label = |p: &mut Painter, y: &mut i32, s: &str| {
            p.text_ex(x, *y, th.fs_small, s, th.text2, Face::Ui, Weight::Bold);
            *y += th.fs_small + 10;
        };
        label(p, &mut y, "Maschere");
        let gap = 6;
        let bw = (w - 2 * gap) / 3;
        let bh = th.fs + 16;
        for (k, (s, t)) in [(Sym::Circles, "Radiale"), (Sym::Split, "Lineare"), (Sym::Brush, "Pennello")].into_iter().enumerate() {
            let b = Rect::new(x + k as i32 * (bw + gap), y, bw, bh);
            p.rrect(b, 7, if self.hot(b) { th.control_hi } else { th.control });
            p.stroke(b, 7, 1, th.sep);
            let tw = p.text_w(th.fs_small, t) + 18;
            let bx = b.cx() - tw / 2;
            draw_sym(p, cx.icons, s, Rect::new(bx, b.cy() - 6, 12, 12), th.accent);
            p.text_fit(bx + 18, b.y + (bh - th.fs_small * 5 / 4) / 2, th.fs_small, t, th.text, b.w - 22, Weight::Medium);
            self.hit(b, Hit::MaskAdd(k as u8));
        }
        y += bh + 10;
        let rh = th.fs + 12;
        let masks = self.live.masks.clone();
        if masks.is_empty() {
            p.text_fit(x, y, th.fs_small, "Schiarisci un viso, scurisci il cielo: aggiungi una maschera.", th.text3, w, Weight::Regular);
            y += th.fs_small + 12;
        }
        for (i, m) in masks.iter().enumerate() {
            let row = Rect::new(x - 4, y, w + 8, rh);
            let sel = self.mask_sel == Some(i);
            if sel || self.hot(row) {
                p.rrect(row, 6, if sel { th.sel_soft } else { th.hover });
            }
            let n = masks[..i].iter().filter(|o| o.kind == m.kind).count() + 1;
            let name = format!("{} {n}{}", ["Radiale", "Lineare", "Pennello"][m.kind as usize], if m.invert { " · invertita" } else { "" });
            draw_sym(p, cx.icons, [Sym::Circles, Sym::Split, Sym::Brush][m.kind as usize], Rect::new(x + 2, row.cy() - 6, 12, 12), if sel { th.accent } else { th.text2 });
            p.text_fit(x + 22, row.y + (rh - th.fs * 5 / 4) / 2, th.fs, &name, th.text, w - 52, if sel { Weight::Medium } else { Weight::Regular });
            self.hit(row, Hit::Mask(i));
            let del = Rect::new(row.r() - 26, row.cy() - 11, 22, 22);
            if self.hot(row) || sel {
                draw_sym(p, cx.icons, Sym::Trash, del.inset(5), th.text2);
                self.hit(del, Hit::MaskDel(i));
            }
            y += rh;
        }
        if let Some(m) = self.mask_sel.and_then(|i| masks.get(i)).cloned() {
            y += 6;
            let hint = ["Trascina sulla foto per disegnare l'ellisse; prendi il centro per spostarla.", "Trascina sulla foto: pieno dove parti, nullo dove arrivi.", "Dipingi sulla foto dove vuoi la regolazione."][m.kind as usize];
            for l in ui::wrap(p, hint, th.fs_small, w) {
                p.text(x, y, th.fs_small, &l, th.text3);
                y += th.fs_small + 4;
            }
            y += 6;
            for (k, &i) in lm::MASK_ADJ.iter().enumerate() {
                let pr = &PARAMS[i];
                let v1000 = (m.adj[k] - pr.min) * 1000 / (pr.max - pr.min);
                let stops = (i == lm::TEMP).then(|| vec![rgb(0x3F7FE8), rgb(0xD8DCE0), rgb(0xF0B53C)]);
                y += self.slider_row(p, &th, x, y, w, pr.label, &lm::show(i, m.adj[k]), v1000, stops.as_deref(), true, Hit::MaskAdj(k));
            }
            if m.kind != 1 {
                y += self.slider_row(p, &th, x, y, w, "Sfumatura", &format!("{}", m.feather), m.feather * 10, None, false, Hit::MaskFeather);
            }
            if m.kind == 2 {
                y += self.slider_row(p, &th, x, y, w, "Pennello", &format!("{}", m.size / 10), (m.size - 100) * 1000 / 1900, None, false, Hit::MaskSize);
            }
            let ir = Rect::new(x, y + 4, w, th.fs + 14);
            p.text(x, ir.y + (ir.h - th.fs * 5 / 4) / 2, th.fs, "Inverti", th.text);
            ui::toggle(p, Rect::new(ir.r() - 34, ir.y, 34, ir.h), m.invert, &th);
            self.hit(ir, Hit::MaskInvert);
            y = ir.b() + 8;
        }
        p.fill(Rect::new(x, y + 4, w, 1), th.sep);
        y += 16;
        label(p, &mut y, "Correttivo");
        let seg = Rect::new(x, y, w, th.fs + 10);
        ui::segmented_text(p, seg, &["Ripara", "Clona"], self.spot_clone as usize, &th);
        self.hit(ui::seg_rect(seg, 2, 0), Hit::SpotMode(false));
        self.hit(ui::seg_rect(seg, 2, 1), Hit::SpotMode(true));
        y = seg.b() + 6;
        y += self.slider_row(p, &th, x, y, w, "Dimensione", &format!("{}", self.spot_size / 10), (self.spot_size - 50) * 1000 / 950, None, false, Hit::SpotSize);
        let n = self.live.spots.len();
        let hint = if self.mask_sel.is_some() { "Scegli «Ripara» o «Clona», poi fai clic su una macchia." } else { "Fai clic su una macchia o un granello: Lumen sceglie da dove copiare." };
        for l in ui::wrap(p, hint, th.fs_small, w) {
            p.text(x, y, th.fs_small, &l, th.text3);
            y += th.fs_small + 4;
        }
        if n > 0 {
            y += 6;
            let b = Rect::new(x, y, w, th.fs + 14);
            ui::button(p, b, &format!("Togli {} {}", n, if n == 1 { "correzione" } else { "correzioni" }), false, &th);
            self.hit(b, Hit::SpotClear);
            y = b.b();
        }
        y + 10
    }

    /// Punto della finestra in decimillesimi della foto mostrata.
    fn frac(&self, x: i32, y: i32) -> (i32, i32) {
        let ir = self.img_rect;
        (((x - ir.x) as i64 * 10000 / ir.w.max(1) as i64) as i32, ((y - ir.y) as i64 * 10000 / ir.h.max(1) as i64) as i32)
    }

    /// Clic sulla foto in Ritocca: disegna la maschera scelta o aggiunge un correttivo.
    fn local_down(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        let (fx, fy) = self.frac(x, y);
        let Some(i) = self.mask_sel.filter(|&i| i < self.live.masks.len()) else {
            let r = self.spot_size;
            let (sx, sy) = lm::auto_source(&self.cache.geo_img, fx, fy, r);
            self.live.spots.push(lm::Spot { x: fx, y: fy, r, sx, sy, clone: self.spot_clone });
            return self.commit(cx, if self.spot_clone { "Clona" } else { "Ripara" });
        };
        let m = &mut self.live.masks[i];
        let mode = match m.kind {
            0 => {
                let c = sub(self.img_rect, [m.g[0], m.g[1], 0, 0]);
                if (c.x - x).abs() < 14 && (c.y - y).abs() < 14 {
                    0
                } else {
                    (m.g[0], m.g[1]) = (fx, fy);
                    1
                }
            }
            1 => {
                (m.g[0], m.g[1], m.g[2], m.g[3]) = (fx, fy, fx, fy + 1);
                2
            }
            _ => {
                m.brush.push((fx, fy));
                3
            }
        };
        self.drag = Some(Drag::Mask(mode));
    }

    fn local_drag(&mut self, mode: u8, x: i32, y: i32) {
        let (fx, fy) = self.frac(x, y);
        let ir = self.img_rect;
        let Some(m) = self.mask_sel.and_then(|i| self.live.masks.get_mut(i)) else { return };
        match mode {
            0 => (m.g[0], m.g[1]) = (fx, fy),
            1 => (m.g[2], m.g[3]) = ((fx - m.g[0]).abs().max(150), (fy - m.g[1]).abs().max(150)),
            2 => (m.g[2], m.g[3]) = (fx, fy),
            _ => {
                // punti a un terzo di pennello l'uno dall'altro
                let step = m.size as i64 * ir.w.max(ir.h) as i64 / 30000;
                let far = m.brush.last().is_none_or(|&(px, py)| {
                    let (dx, dy) = ((px - fx) as i64 * ir.w as i64 / 10000, (py - fy) as i64 * ir.h as i64 / 10000);
                    dx * dx + dy * dy >= step * step
                });
                if far {
                    m.brush.push((fx, fy));
                }
            }
        }
    }

    /// Sopra la foto in Ritocca: la maschera scelta in rosso, le maniglie, i correttivi.
    fn local_overlay(&mut self, p: &mut Painter, ir: Rect) {
        let old = p.clip_to(ir);
        if let Some(m) = self.mask_sel.and_then(|i| self.live.masks.get(i)).cloned() {
            let d = p.dev(ir);
            let (w, h) = ((d.w / 3).clamp(1, 360), (d.h / 3).clamp(1, 240));
            if self.overlay.as_ref().is_none_or(|o| o.0 != m || (o.1, o.2) != (w, h)) {
                let wt = m.weights(w as u32, h as u32);
                let px = wt.iter().map(|&v| ((v * 110.0) as u32) << 24 | 0xFF3B30).collect();
                self.overlay = Some((m.clone(), w, h, Bitmap { w, h, px }));
            }
            if let Some(o) = &self.overlay {
                p.image(&o.3, ir, 0);
            }
            let at = |a: i32, b: i32| (ir.x + (a as i64 * ir.w as i64 / 10000) as i32, ir.y + (b as i64 * ir.h as i64 / 10000) as i32);
            let white = rgb(0xFFFFFF);
            match m.kind {
                0 => {
                    let (cx, cy) = at(m.g[0], m.g[1]);
                    let (rx, ry) = ((m.g[2] as i64 * ir.w as i64 / 10000) as i32, (m.g[3] as i64 * ir.h as i64 / 10000) as i32);
                    let n = 48;
                    for k in 0..n {
                        let (a0, a1) = (k as f32 * 6.2832 / n as f32, (k + 1) as f32 * 6.2832 / n as f32);
                        let pt = |a: f32| (cx + (ops::m::cos(a) * rx as f32) as i32, cy + (ops::m::sin(a) * ry as f32) as i32);
                        let (p0, p1) = (pt(a0), pt(a1));
                        p.line(p0.0, p0.1, p1.0, p1.1, 24, white);
                    }
                    p.circle(cx, cy, 6, white);
                    p.ring(cx, cy, 6, 1, rgba(0, 120));
                }
                1 => {
                    let (a, b) = (at(m.g[0], m.g[1]), at(m.g[2], m.g[3]));
                    let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
                    let l = ops::m::sqrt(dx * dx + dy * dy).max(1.0);
                    let (nx, ny) = ((-dy / l * 2000.0) as i32, (dx / l * 2000.0) as i32);
                    for (q, wd) in [(a, 32), (b, 16)] {
                        p.line(q.0 - nx, q.1 - ny, q.0 + nx, q.1 + ny, wd, white);
                    }
                    p.line(a.0, a.1, b.0, b.1, 12, rgba(0xFFFFFF, 160));
                    p.circle(a.0, a.1, 5, white);
                }
                _ => {}
            }
        }
        let side = ir.w.max(ir.h) as i64;
        for s in self.live.spots.clone() {
            let at = |a: i32, b: i32| (ir.x + (a as i64 * ir.w as i64 / 10000) as i32, ir.y + (b as i64 * ir.h as i64 / 10000) as i32);
            let ((x, y), (sx, sy)) = (at(s.x, s.y), at(s.sx, s.sy));
            let r = ((s.r as i64 * side / 10000) as i32).max(3);
            p.line(x, y, sx, sy, 10, rgba(0xFFFFFF, 150));
            p.ring(sx, sy, r, 1, rgba(0xFFFFFF, 150));
            p.ring(x, y, r, 2, rgb(0xFFFFFF));
        }
        p.restore(old);
    }

    fn draw_export(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        let (Some((e, size)), Some(id)) = (self.export, self.file) else { return };
        if self.ex.dir.text.is_empty() {
            let n = cx.fs.node(id);
            let stem = n.name.rsplit_once('.').map_or(n.name.as_str(), |s| s.0);
            self.ex.name = ui::TextField::new(&format!("{stem} (Lumen)"));
            self.ex.dir = ui::TextField::new(&cx.fs.path(n.parent));
        }
        self.hits.clear();
        self.sliders.clear();
        p.fill(r, rgba(0, 90));
        // stretta: i controlli a coppie, senza etichette sopra
        let compact = r.h < 400;
        let w = (r.w - 16).min(440);
        let rh = th.fs + 12;
        let gap = if compact { 6 } else { 12 };
        let lab = if compact { 0 } else { th.fs_small + 6 };
        let rows = if compact { 3 } else { 6 };
        let h = (th.fs_title + 18 + rows * (lab + rh + gap) + rh + 28).min(r.h - 8);
        let s = r.centered(w, h);
        p.shadow(s, 12, 30, 10, rgba(0, 120));
        p.rrect(s, 12, th.window);
        p.stroke(s, 12, 1, th.glass_border);
        let pad = if compact { 12 } else { 18 };
        let (x, iw) = (s.x + pad, w - 2 * pad);
        let mut y = s.y + if compact { 10 } else { 16 };
        let n_all = self.list(cx.fs, self.src, "").into_iter().filter(|&i| !self.recipe_of(cx.fs, i).is_default()).count();
        let title = if self.ex.all { format!("Esporta {n_all} foto modificate") } else { format!("Esporta «{}»", cx.fs.node(id).name) };
        p.text_fit(x, y, th.fs_title, &title, th.text, iw, Weight::Bold);
        y += th.fs_title + if compact { 10 } else { 14 };
        let sizes: Vec<&str> = if compact { vec!["Orig.", "2048", "1080", "640"] } else { lm::SIZES.iter().map(|z| z.0.split(" · ").next().unwrap_or(z.0)).collect() };
        let half = (iw - 10) / 2;
        // (etichetta, rettangolo) di ogni controllo
        let place = |k: usize, y: &mut i32, p: &mut Painter| -> Rect {
            let pair = compact;
            let (cx0, cw) = if pair { (x + (k as i32 % 2) * (half + 10), half) } else { (x, iw) };
            let label = ["Formato", "Qualità JPEG", "Dimensione", "Nitidezza per lo schermo", "Nome", "Cartella"][k];
            if lab > 0 {
                p.text(cx0, *y, th.fs_small, label, th.text2);
            }
            let c = Rect::new(cx0, *y + lab, cw, rh);
            if !pair || k % 2 == 1 {
                *y += lab + rh + gap;
            }
            c
        };
        for k in 0..6 {
            let mut c = place(k, &mut y, p);
            if compact && k >= 4 {
                let l = ["Nome", "In"][k - 4];
                let lw = p.text_w(th.fs_small, l) + 8;
                p.text(c.x, c.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, l, th.text2);
                c = Rect::new(c.x + lw, c.y, c.w - lw, c.h);
            }
            match k {
                0 => {
                    ui::segmented_text(p, c, &["JPEG", "PNG"], (!e.jpeg) as usize, &th);
                    self.hit(ui::seg_rect(c, 2, 0), Hit::ExFormat(true));
                    self.hit(ui::seg_rect(c, 2, 1), Hit::ExFormat(false));
                }
                1 if e.jpeg => {
                    let vt = format!("{}%", e.quality);
                    let vw = p.text_w(th.fs_small, "100%") + 8;
                    let sr = Rect::new(c.x + 8, c.y, c.w - vw - 16, c.h);
                    ui::slider(p, sr, (e.quality as i32 - 40) * 1000 / 60, &th);
                    let vtw = p.text_w(th.fs_small, &vt);
                    p.text(c.r() - vtw, c.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &vt, th.text2);
                    self.hit(c, Hit::ExQuality);
                    self.sliders.push((Hit::ExQuality, sr));
                }
                1 => _ = p.text_fit(c.x + 4, c.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, "PNG: senza perdita", th.text3, c.w - 4, Weight::Regular),
                2 => {
                    ui::segmented_text(p, c, &sizes, size, &th);
                    for i in 0..sizes.len() {
                        self.hit(ui::seg_rect(c, sizes.len(), i), Hit::ExSize(i));
                    }
                }
                3 => {
                    ui::segmented_text(p, c, if compact { &["Nitid. no", "Normale", "Alta"] } else { &["Nessuna", "Normale", "Alta"] }, e.sharpen as usize, &th);
                    for i in 0..3 {
                        self.hit(ui::seg_rect(c, 3, i), Hit::ExSharpen(i as u8));
                    }
                }
                4 if self.ex.all => _ = p.text_fit(c.x + 4, c.y + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("nome della foto + «(Lumen)».{}", if e.jpeg { "jpg" } else { "png" }), th.text3, c.w - 4, Weight::Regular),
                _ => {
                    let f = if k == 4 { &self.ex.name } else { &self.ex.dir };
                    f.draw(p, c, self.ex.focus == Some(k as u8 - 4), &th);
                    if k == 4 {
                        let ext = if e.jpeg { ".jpg" } else { ".png" };
                        let nw = p.text_w(th.fs, &f.text);
                        if nw + p.text_w(th.fs, ext) + 14 < c.w {
                            p.text(c.x + 6 + nw, c.y + (rh - th.fs * 5 / 4) / 2, th.fs, ext, th.text3);
                        }
                    }
                    self.hit(c, Hit::ExField(k as u8 - 4));
                }
            }
        }
        let bw = p.text_w(th.fs, "Annulla").max(p.text_w(th.fs, "Esporta")) + 28;
        let by = s.b() - rh - if compact { 10 } else { 16 };
        let go = Rect::new(s.r() - pad - bw, by, bw, rh);
        let no = Rect::new(go.x - 10 - bw, by, bw, rh);
        if n_all > 1 {
            let tr = Rect::new(x, by, no.x - x - 8, rh);
            ui::checkbox(p, cx.icons, Rect::new(x, by + (rh - 16) / 2, 16, 16), self.ex.all, &th);
            p.text_fit(x + 22, by + (rh - th.fs_small * 5 / 4) / 2, th.fs_small, &format!("Tutte le modificate ({n_all})"), th.text, tr.w - 22, Weight::Regular);
            self.hit(tr, Hit::ExAll);
        }
        ui::button(p, no, "Annulla", false, &th);
        ui::button(p, go, "Esporta", true, &th);
        self.hit(no, Hit::ExCancel);
        self.hit(go, Hit::ExGo);
    }

    /// Apre il foglio di esportazione (nome e cartella proposti al primo disegno).
    fn open_export(&mut self) {
        if self.file.is_some() {
            self.ex = ExForm::default();
            self.export = Some((Export::default(), 0));
        }
    }

    /// Originale da sviluppare per l'esportazione (piena risoluzione o quanto basta).
    fn source(&mut self, cx: &mut Ctx, id: Id, r: &Recipe, long: u32) -> Option<Image> {
        let (w, h) = aspect(cx.fs, id);
        let (sw, sh) = match long {
            0 => (w, h),
            l => {
                let (cw, ch) = shape_of(cx.fs, id, r, false);
                let s = (l as f32 / cw.max(ch) as f32).min(1.0) * 1.15;
                (((w as f32 * s) as i32).clamp(1, w), ((h as f32 * s) as i32).clamp(1, h))
            }
        };
        match &cx.fs.node(id).kind {
            Kind::Blob(b) => prisma::image::decode(b).ok(),
            Kind::Image { scene, seed, cap: 0, .. } => Some(to_img(&crate::art::photo(*scene, *seed, sw, sh, 0))),
            _ => Some(to_img(cx.thumbs.get(cx.fs, id, sw.min(2400), sh.min(1600)))),
        }
    }

    /// Sviluppa e scrive una foto nella cartella `dir` col nome `name` (senza estensione).
    fn write_one(&mut self, cx: &mut Ctx, id: Id, e: &Export, dir: Id, name: &str) -> Result<String, String> {
        let r = self.recipe_of(cx.fs, id);
        let src = self.source(cx, id, &r, e.long_edge).ok_or("Impossibile leggere l'originale")?;
        let (img, bytes) = lm::export(&src, &r, e)?;
        let name = cx.fs.free_name(dir, &format!("{}.{}", name.trim(), if e.jpeg { "jpg" } else { "png" }));
        cx.fs.add(dir, &name, Kind::Blob(bytes.clone()), bytes.len() as u64, cx.now_min);
        Ok(format!("{name} · {} × {}", img.w, img.h))
    }

    /// Esporta la foto aperta (o tutte le modificate, una per fotogramma) nella cartella scelta.
    fn do_export(&mut self, cx: &mut Ctx) {
        let (Some(id), Some((mut e, size))) = (self.file, self.export) else { return };
        e.long_edge = lm::SIZES[size].1;
        let path = String::from(self.ex.dir.text.trim());
        let Some(dir) = cx.fs.resolve(crate::fs::ROOT, &path).filter(|&d| cx.fs.node(d).is_dir()) else {
            self.ex.focus = Some(1);
            return self.say(cx, &format!("Cartella inesistente: {path}"));
        };
        let name = String::from(self.ex.name.text.trim().trim_end_matches(".jpg").trim_end_matches(".png"));
        if !self.ex.all && name.is_empty() {
            self.ex.focus = Some(0);
            return self.say(cx, "Scrivi un nome per il file");
        }
        self.export = None;
        if self.ex.all {
            let list: Vec<Id> = self.list(cx.fs, self.src, "").into_iter().filter(|&i| !self.recipe_of(cx.fs, i).is_default()).rev().collect();
            let n = list.len();
            self.batch = Some((e, dir, list, n));
            return self.say(cx, &format!("Esportazione di {n} foto…"));
        }
        match self.write_one(cx, id, &e, dir, &name) {
            Ok(m) => {
                self.say(cx, &format!("Esportata in «{}»", cx.fs.display_name(dir)));
                cx.reqs.push(Req::Notify { app: AppKind::Lumen, title: "Foto esportata".into(), body: m });
            }
            Err(m) => self.say(cx, &m),
        }
    }

    /// Un passo dell'esportazione di più foto.
    fn batch_step(&mut self, cx: &mut Ctx) {
        let Some((e, dir, mut list, n)) = self.batch.take() else { return };
        if let Some(id) = list.pop().filter(|&i| cx.fs.exists(i)) {
            let stem = cx.fs.node(id).name.rsplit_once('.').map_or(cx.fs.node(id).name.clone(), |s| s.0.into());
            if let Err(m) = self.write_one(cx, id, &e, dir, &format!("{stem} (Lumen)")) {
                self.say(cx, &m);
            }
        }
        if list.is_empty() {
            self.say(cx, &format!("{n} foto esportate in «{}»", cx.fs.display_name(dir)));
            cx.reqs.push(Req::Notify { app: AppKind::Lumen, title: "Esportazione finita".into(), body: format!("{n} foto in {}", cx.fs.path(dir)) });
        } else {
            self.say(cx, &format!("Esportazione: {} di {n}…", n - list.len()));
            self.batch = Some((e, dir, list, n));
        }
    }

    // ---------------------------------------------------------------- interazione

    /// Applica il valore 0..=1000 di uno slider.
    fn apply(&mut self, h: Hit, v: i32) {
        match h {
            Hit::Param(i) => self.live.set(i, PARAMS[i].min + (v * (PARAMS[i].max - PARAMS[i].min) + 500) / 1000),
            Hit::Hsl(k) => self.live.hsl[k][self.hsl_mode as usize] = v / 5 - 100,
            Hit::ExQuality => {
                if let Some((e, _)) = self.export.as_mut() {
                    e.quality = (40 + v * 60 / 1000) as u8;
                }
            }
            Hit::SpotSize => self.spot_size = 50 + v * 950 / 1000,
            Hit::MaskAdj(_) | Hit::MaskFeather | Hit::MaskSize => {
                let Some(m) = self.mask_sel.and_then(|i| self.live.masks.get_mut(i)) else { return };
                match h {
                    Hit::MaskAdj(k) => {
                        let pr = &PARAMS[lm::MASK_ADJ[k]];
                        m.adj[k] = pr.min + (v * (pr.max - pr.min) + 500) / 1000;
                    }
                    Hit::MaskFeather => m.feather = v / 10,
                    _ => m.size = 100 + v * 1900 / 1000,
                }
            }
            _ => {}
        }
    }

    /// Descrizione del passo per uno slider rilasciato.
    fn label_of(&self, h: Hit) -> String {
        match h {
            Hit::Param(i) => format!("{} {}", PARAMS[i].label, self.live.show(i)),
            Hit::Hsl(k) => format!("{} {}", ["Tinta", "Saturazione", "Luminanza"][self.hsl_mode as usize], HUE_LABELS[k].to_lowercase()),
            Hit::MaskAdj(k) => format!("Maschera: {}", PARAMS[lm::MASK_ADJ[k]].label.to_lowercase()),
            Hit::MaskFeather => "Maschera: sfumatura".into(),
            Hit::MaskSize => "Pennello".into(),
            _ => String::new(),
        }
    }

    /// Dimensioni orientate dell'originale.
    fn oriented(&self, fs: &Fs) -> (u32, u32) {
        let (w, h) = self.file.map_or((1, 1), |f| aspect(fs, f));
        self.live.oriented(w as u32, h as u32)
    }

    /// Trascina una maniglia del ritaglio di (dx, dy) decimillesimi.
    fn crop_to(&mut self, fs: &Fs, h: u8, c: [i32; 4], dx: i32, dy: i32) {
        let (mut l, mut t, mut r, mut b) = (c[0], c[1], c[0] + c[2], c[1] + c[3]);
        if h == 8 {
            let n = [(l + dx).clamp(0, 10000 - c[2]), (t + dy).clamp(0, 10000 - c[3]), c[2], c[3]];
            self.live.v[lm::CROP..lm::CROP + 4].copy_from_slice(&n);
            return;
        }
        let min = 600;
        match h {
            0 => (l, t) = (l + dx, t + dy),
            1 => (r, t) = (r + dx, t + dy),
            2 => (l, b) = (l + dx, b + dy),
            3 => (r, b) = (r + dx, b + dy),
            4 => t += dy,
            5 => b += dy,
            6 => l += dx,
            _ => r += dx,
        }
        l = l.clamp(0, r - min);
        r = r.clamp(l + min, 10000);
        t = t.clamp(0, b - min);
        b = b.clamp(t + min, 10000);
        let (ow, oh) = self.oriented(fs);
        if let Some((aw, ah)) = self.live.aspect_ratio(ow, oh) {
            // altezza in decimillesimi per una larghezza data: h = w · (W·ah)/(aw·H)
            let k = (ow as i64 * ah as i64 * 1000) / (aw as i64 * oh as i64).max(1);
            if h == 4 || h == 5 {
                let w = ((b - t) as i64 * 1000 / k) as i32;
                let cx = (c[0] * 2 + c[2]) / 2;
                (l, r) = (cx - w / 2, cx + w - w / 2);
            } else {
                let hh = ((r - l) as i64 * k / 1000) as i32;
                match h {
                    0 | 1 => t = b - hh,
                    2 | 3 => b = t + hh,
                    _ => {
                        let cy = (c[1] * 2 + c[3]) / 2;
                        (t, b) = (cy - hh / 2, cy + hh - hh / 2);
                    }
                }
            }
            if l < 0 || t < 0 || r > 10000 || b > 10000 || r - l < min / 2 || b - t < min / 2 {
                return;
            }
        }
        self.live.v[lm::CROP..lm::CROP + 4].copy_from_slice(&[l, t, r - l, b - t]);
    }

    fn crop_handle(&self, x: i32, y: i32) -> Option<u8> {
        let cr = sub(self.img_rect, self.live.v[lm::CROP..lm::CROP + 4].try_into().unwrap());
        let near = |px: i32, py: i32| (x - px).abs() <= 14 && (y - py).abs() <= 14;
        let pts = [(cr.x, cr.y), (cr.r(), cr.y), (cr.x, cr.b()), (cr.r(), cr.b()), (cr.cx(), cr.y), (cr.cx(), cr.b()), (cr.x, cr.cy()), (cr.r(), cr.cy())];
        pts.iter().position(|&(px, py)| near(px, py)).map(|k| k as u8).or_else(|| cr.contains(x, y).then_some(8))
    }

    fn curve_down(&mut self, x: i32, y: i32, clicks: u8) {
        let a = self.curve_rect;
        let ch = self.channel as usize;
        let mut pts = self.points(ch);
        let at = |&(i, o): &(u8, u8)| (a.x + i as i32 * a.w / 255, a.b() - o as i32 * a.h / 255);
        if let Some(k) = pts.iter().position(|q| (at(q).0 - x).abs() <= 9 && (at(q).1 - y).abs() <= 9) {
            if clicks >= 2 && k > 0 && k + 1 < pts.len() {
                pts.remove(k);
                self.live.curves[ch] = pts;
            } else {
                self.drag = Some(Drag::Point(k, a));
            }
            return;
        }
        let i = ((x - a.x) * 255 / a.w.max(1)).clamp(1, 254) as u8;
        if pts.iter().any(|q| q.0.abs_diff(i) < 6) {
            return;
        }
        let o = ((a.b() - y) * 255 / a.h.max(1)).clamp(0, 255) as u8;
        let k = pts.iter().position(|q| q.0 > i).unwrap_or(pts.len());
        pts.insert(k, (i, o));
        self.live.curves[ch] = pts;
        self.drag = Some(Drag::Point(k, a));
    }

    fn curve_drag(&mut self, k: usize, a: Rect, x: i32, y: i32) {
        let ch = self.channel as usize;
        let mut pts = self.points(ch);
        if k >= pts.len() {
            return;
        }
        let lo = if k == 0 { 0 } else { pts[k - 1].0 as i32 + 4 };
        let hi = if k + 1 == pts.len() { 255 } else { pts[k + 1].0 as i32 - 4 };
        let i = ((x - a.x) * 255 / a.w.max(1)).clamp(lo, hi.max(lo));
        pts[k] = (i as u8, ((a.b() - y) * 255 / a.h.max(1)).clamp(0, 255) as u8);
        self.live.curves[ch] = if pts == [(0, 0), (255, 255)] { Vec::new() } else { pts };
    }

    fn click(&mut self, cx: &mut Ctx, h: Hit, x: i32, y: i32, clicks: u8) {
        match h {
            Hit::Src(s) => {
                self.src = s;
                self.mode = Mode::Browse;
                self.scroll[2] = 0;
            }
            Hit::Photo(id) => {
                self.open(cx.fs, id);
                if clicks >= 2 && self.mode == Mode::Browse {
                    self.mode = Mode::Loupe;
                }
            }
            Hit::Mode(m) => self.set_mode(m),
            Hit::Tab(t) => {
                self.tab = t;
                self.scroll[0] = 0;
                self.picking = false;
            }
            Hit::Fold(s) => self.folded[s] = !self.folded[s],
            Hit::Reset(s) => {
                let _ = self.live.reset(SECTIONS[s].0);
                self.commit(cx, &format!("Ripristina {}", SECTIONS[s].1.to_lowercase()));
            }
            Hit::Auto => {
                lm::auto(&self.cache.geo_img, &mut self.live);
                self.commit(cx, "Auto");
            }
            Hit::Pick => self.picking = !self.picking,
            Hit::Param(_) | Hit::Hsl(_) | Hit::ExQuality | Hit::MaskAdj(_) | Hit::MaskFeather | Hit::MaskSize | Hit::SpotSize => {
                let Some(&(_, sr)) = self.sliders.iter().find(|s| s.0 == h) else { return };
                if clicks >= 2 && matches!(h, Hit::Param(_) | Hit::Hsl(_) | Hit::MaskAdj(_)) {
                    match h {
                        Hit::Param(i) => self.live.v[i] = PARAMS[i].def,
                        Hit::Hsl(k) => self.live.hsl[k][self.hsl_mode as usize] = 0,
                        Hit::MaskAdj(k) => {
                            if let Some(m) = self.mask_sel.and_then(|i| self.live.masks.get_mut(i)) {
                                m.adj[k] = 0;
                            }
                        }
                        _ => {}
                    }
                    let l = self.label_of(h);
                    self.commit(cx, &l);
                } else if sr.inset_xy(-10, 0).contains(x, y) {
                    self.apply(h, ui::slider_value(sr, x));
                    self.drag = Some(Drag::Slider(h, sr));
                }
            }
            Hit::HslMode(k) => self.hsl_mode = k,
            Hit::Channel(k) => self.channel = k,
            Hit::Curve => self.curve_down(x, y, clicks),
            Hit::Mono(k) => {
                self.live.v[lm::MONO] = k;
                self.commit(cx, &format!("Bianco e nero: {}", lm::MONO_NAMES[k as usize].to_lowercase()));
            }
            Hit::Version(i) => {
                self.doc.cur = i;
                self.save(cx);
            }
            Hit::NewVersion => self.virtual_copy(cx),
            Hit::Snap(i) => {
                let (n, r) = self.doc.version().snaps[i].clone();
                self.live = r;
                self.commit(cx, &format!("Istantanea «{n}»"));
            }
            Hit::NewSnap => self.snapshot(cx),
            Hit::Step(i) => {
                self.doc.version_mut().at = i;
                self.save(cx);
            }
            Hit::Preset(k) => {
                self.live.apply_preset(lm::PRESETS[k].2);
                self.commit(cx, &format!("Preset {}", lm::PRESETS[k].1));
            }
            Hit::Copy => self.copy(cx),
            Hit::Paste => self.paste(cx),
            Hit::Aspect(k) => {
                let (w, h) = self.oriented(cx.fs);
                self.live.set_aspect(k, w, h);
                self.commit(cx, &format!("Proporzioni {}", lm::ASPECTS[k].0));
            }
            Hit::Rotate(d) => self.rotate(cx, d),
            Hit::Flip(hor) => {
                self.live.flip(hor);
                self.commit(cx, if hor { "Rifletti" } else { "Capovolgi" });
            }
            Hit::Grid => self.grid = !self.grid,
            Hit::CropReset => {
                let _ = self.live.reset("ritaglio");
                self.commit(cx, "Ripristina ritaglio");
            }
            Hit::CropDone => self.tab = Tab::Adjust,
            Hit::Undo => self.undo(cx, false),
            Hit::Redo => self.undo(cx, true),
            Hit::Export => self.open_export(),
            Hit::Search => self.searching = true,
            Hit::Divider => self.drag = Some(Drag::Divider(self.img_rect)),
            Hit::Canvas => {
                let ir = self.img_rect;
                if self.picking {
                    let g = &self.cache.geo_img;
                    let gx = ((x - ir.x) as i64 * g.w as i64 / ir.w.max(1) as i64).clamp(0, g.w as i64 - 1) as u32;
                    let gy = ((y - ir.y) as i64 * g.h as i64 / ir.h.max(1) as i64).clamp(0, g.h as i64 - 1) as u32;
                    if let Some(&px) = g.px.get((gy * g.w + gx) as usize) {
                        (self.live.v[lm::TEMP], self.live.v[lm::TINT]) = lm::white_balance(px);
                        self.commit(cx, "Bilanciamento del bianco");
                    }
                    self.picking = false;
                } else if self.tab == Tab::Local {
                    self.local_down(cx, x, y);
                } else if self.tab == Tab::Crop {
                    if let Some(hd) = self.crop_handle(x, y) {
                        self.drag = Some(Drag::Crop(hd, self.live.v[lm::CROP..lm::CROP + 4].try_into().unwrap(), x, y));
                    }
                } else if self.mode == Mode::Compare {
                    self.drag = Some(Drag::Divider(ir));
                    self.split = ((x - ir.x) * 1000 / ir.w.max(1)).clamp(0, 1000);
                } else if clicks >= 2 {
                    self.mode = Mode::Browse;
                }
            }
            Hit::ExFormat(j) => {
                if let Some((e, _)) = self.export.as_mut() {
                    e.jpeg = j;
                }
            }
            Hit::ExSize(k) => {
                if let Some((_, s)) = self.export.as_mut() {
                    *s = k;
                }
            }
            Hit::ExSharpen(k) => {
                if let Some((e, _)) = self.export.as_mut() {
                    e.sharpen = k;
                }
            }
            Hit::ExCancel => self.export = None,
            Hit::ExGo => self.do_export(cx),
            Hit::ExField(k) => self.ex.focus = Some(k),
            Hit::ExAll => self.ex.all = !self.ex.all,
            Hit::Side(b) => self.side_by_side = b,
            Hit::Mask(i) => self.mask_sel = if self.mask_sel == Some(i) { None } else { Some(i) },
            Hit::MaskAdd(k) => {
                let mut m = lm::Mask::new(k);
                m.adj[0] = if k == 1 { -40 } else { 40 };
                self.live.masks.push(m);
                self.mask_sel = Some(self.live.masks.len() - 1);
                self.commit(cx, ["Maschera radiale", "Maschera lineare", "Pennello"][k as usize]);
            }
            Hit::MaskDel(i) => {
                if i < self.live.masks.len() {
                    self.live.masks.remove(i);
                    self.mask_sel = None;
                    self.commit(cx, "Elimina maschera");
                }
            }
            Hit::MaskInvert => {
                if let Some(m) = self.mask_sel.and_then(|i| self.live.masks.get_mut(i)) {
                    m.invert = !m.invert;
                    self.commit(cx, "Inverti maschera");
                }
            }
            Hit::SpotMode(c) => {
                self.spot_clone = c;
                self.mask_sel = None;
            }
            Hit::SpotClear => {
                self.live.spots.clear();
                self.commit(cx, "Togli correttivi");
            }
        }
    }

    fn toggle_fav(&mut self, cx: &mut Ctx) {
        if let Some(f) = self.file {
            let v = !cx.fs.node(f).fav;
            cx.fs.node_mut(f).fav = v;
            self.say(cx, if v { "Aggiunta ai preferiti" } else { "Tolta dai preferiti" });
        }
    }

    fn command(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            900 => self.click(cx, Hit::Export, 0, 0, 1),
            901 => self.virtual_copy(cx),
            902 => self.snapshot(cx),
            903 => self.copy(cx),
            904 => self.paste(cx),
            905 => self.toggle_fav(cx),
            910 => self.undo(cx, false),
            911 => self.undo(cx, true),
            912 if self.file.is_some() => self.click(cx, Hit::Auto, 0, 0, 1),
            913 => self.picking = self.file.is_some() && !self.picking,
            914 => {
                let _ = self.live.reset("tutto");
                self.commit(cx, "Ripristina tutto");
            }
            915 => self.rotate(cx, -1),
            916 => self.rotate(cx, 1),
            920 => self.set_mode(Mode::Browse),
            921 => self.set_mode(Mode::Loupe),
            922 => self.set_mode(if self.mode == Mode::Compare { Mode::Loupe } else { Mode::Compare }),
            928 => {
                self.side_by_side = !self.side_by_side;
                self.mode = if self.file.is_some() { Mode::Compare } else { self.mode };
            }
            923..=925 | 927 => {
                self.tab = [Tab::Adjust, Tab::Presets, Tab::Crop, Tab::Local, Tab::Local][id as usize - 923];
                if self.mode == Mode::Browse {
                    self.set_mode(Mode::Loupe);
                }
            }
            926 => self.side_w = if self.side_w > 0 { 0 } else { SIDE },
            930 => self.set_mode(Mode::Loupe),
            _ => {}
        }
    }
}

impl App for Lumen {
    fn kind(&self) -> AppKind {
        AppKind::Lumen
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map_or_else(|| "Lumen".into(), |f| fs.node(f).name.clone())
    }
    fn size(&self) -> (i32, i32) {
        (1180, 740)
    }
    fn min_size(&self) -> (i32, i32) {
        (420, 230)
    }
    fn sidebar(&self) -> i32 {
        if self.narrow { 0 } else { self.side_w }
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn selected(&self) -> Option<Id> {
        self.file
    }
    fn typing(&self) -> bool {
        self.searching || (self.export.is_some() && self.ex.focus.is_some())
    }

    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool_hits.clear();
        let b = (th.title_h * 7 / 10).max(18);
        let y = r.y + (r.h - b) / 2;
        let mut rx = r.r() - 10;
        let has = self.file.is_some();
        if has {
            if self.narrow {
                rx -= b;
                let br = Rect::new(rx, y, b, b);
                ui::icon_button(p, cx.icons, br, Sym::Share, false, &th);
                self.tool_hits.push((br, Hit::Export));
            } else {
                let w = p.text_w(th.fs, "Esporta") + 26;
                rx -= w;
                let br = Rect::new(rx, y, w, b);
                ui::button(p, br, "Esporta", true, &th);
                self.tool_hits.push((br, Hit::Export));
            }
            rx -= 8;
        }
        if !self.narrow || !has {
            let sw = if self.narrow { 110 } else { 168 };
            rx -= sw;
            let sr = Rect::new(rx, y, sw, b);
            ui::search_field(p, cx.icons, sr, &self.query, self.searching, "Cerca", &th);
            self.tool_hits.push((sr, Hit::Search));
            rx -= 8;
        }
        if has {
            let v = self.doc.version();
            let (can_u, can_r) = (v.at > 0, v.at + 1 < v.steps.len());
            let mut btn = |p: &mut Painter, rx: &mut i32, s: Sym, h: Hit, on: bool, en: bool, me: &mut Self| {
                *rx -= b + 2;
                let br = Rect::new(*rx, y, b, b);
                if on || br.contains(me.mouse.0, me.mouse.1) {
                    p.rrect(br, 6, if on { th.sel_soft } else { th.hover });
                }
                let k = b * 56 / 100;
                draw_sym(p, cx.icons, s, br.centered(k, k), if en { th.text } else { th.text3 });
                me.tool_hits.push((br, h));
            };
            if !self.narrow {
                btn(p, &mut rx, Sym::Wand, Hit::Auto, false, true, self);
            }
            btn(p, &mut rx, Sym::Redo, Hit::Redo, false, can_r, self);
            btn(p, &mut rx, Sym::Undo, Hit::Undo, false, can_u, self);
            rx -= 6;
        }
        let segw = 3 * (b + 14);
        let tx = r.x + 12;
        let title_min = if self.narrow { 60 } else { 140 };
        let sx = (r.cx() - segw / 2).min(rx - segw - 6).max(tx + title_min.min(rx - segw - tx - 6));
        let sr = Rect::new(sx, y, segw, b);
        ui::segmented(p, cx.icons, sr, &[Sym::Grid, Sym::Photo, Sym::Compare], self.mode as usize, &th);
        for (i, m) in [Mode::Browse, Mode::Loupe, Mode::Compare].into_iter().enumerate() {
            self.tool_hits.push((ui::seg_rect(sr, 3, i), Hit::Mode(m)));
        }
        let tw = sx - tx - 12;
        let name = self.title(cx.fs);
        let sub = match self.file {
            Some(_) if self.mode != Mode::Browse => {
                let v = self.doc.version();
                let n = self.live.changes();
                format!("{} · {}", v.name, if n == 0 { "nessuna modifica".into() } else if n == 1 { "1 modifica".into() } else { format!("{n} modifiche") })
            }
            _ => "Libreria".into(),
        };
        let name = if self.mode == Mode::Browse { "Lumen".into() } else { name };
        if r.h >= 34 && tw > 60 {
            let y0 = r.y + (r.h - th.fs * 5 / 4 - th.fs_small * 5 / 4) / 2;
            p.text_fit(tx, y0, th.fs, &name, th.text, tw, Weight::Bold);
            p.text_fit(tx, y0 + th.fs * 5 / 4, th.fs_small, &sub, th.text2, tw, Weight::Regular);
        } else if tw > 30 {
            p.text_fit(tx, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &name, th.text, tw, Weight::Bold);
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, h)) = self.tool_hits.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        if h != Hit::Search {
            self.searching = false;
        }
        self.click(cx, h, x, y, 1);
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        self.sliders.clear();
        if self.file.is_some_and(|f| !cx.fs.exists(f)) {
            self.file = None;
            self.mode = Mode::Browse;
        }
        self.narrow = r.w < 760 || r.h < 420;
        let sb = if self.narrow || r.w < 520 { 0 } else { self.side_w };
        if sb > 0 {
            self.draw_sidebar(cx, p, Rect::new(r.x, r.y, sb, r.h));
        } else {
            self.areas[1] = Rect::default();
        }
        let main = Rect::new(r.x + sb + (sb > 0) as i32, r.y, r.w - sb - (sb > 0) as i32, r.h);
        self.areas[0] = Rect::default();
        self.areas[2] = Rect::default();
        // nessuna foto aperta ma la libreria non è vuota: si sceglie dalla griglia
        let empty = self.photos(cx.fs).is_empty();
        match self.file {
            _ if self.mode == Mode::Browse || (self.file.is_none() && !empty) => self.draw_browser(cx, p, main),
            None => self.empty_state(cx, p, main),
            Some(id) => {
                let iw = if self.narrow { (main.w * 46 / 100).clamp(170, 250) } else { INSP };
                let (insp, canvas) = main.split_right(iw);
                let sh = if canvas.h >= 400 { STRIP } else { 0 };
                let (strip, canvas) = canvas.split_bottom(sh);
                self.draw_canvas(cx, p, canvas, id);
                if sh > 0 {
                    self.draw_strip(cx, p, strip);
                }
                self.draw_inspector(cx, p, insp, id);
            }
        }
        if let Some((t, t0)) = self.toast.clone() {
            let age = cx.now_ms.wrapping_sub(t0);
            let a = if age > 1800 { 255u32.saturating_sub((age - 1800) * 255 / 400) } else { 255 };
            let tw = p.text_w_ex(th.fs, &t, Face::Ui, Weight::Medium) + 32;
            let tr = Rect::new(main.cx() - tw / 2, main.b() - th.fs * 2 - 24 - if self.mode == Mode::Browse || main.h < 400 { 0 } else { STRIP }, tw, th.fs * 2 + 4);
            let old = p.opacity;
            p.opacity = a;
            p.shadow(tr, tr.h / 2, 12, 3, rgba(0, 80));
            p.rrect(tr, tr.h / 2, if th.dark { rgba(0x3A3A3C, 240) } else { rgba(0x1D1D1F, 225) });
            p.text_center(tr, th.fs, &t, rgb(0xFFFFFF), Weight::Medium);
            p.opacity = old;
        }
        if self.export.is_some() {
            self.draw_export(cx, p, r);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        self.mouse = (x, y);
        self.searching = false;
        if let Some(&(_, h)) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)) {
            self.click(cx, h, x, y, clicks);
        }
    }

    fn drag(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        self.mouse = (x, y);
        match self.drag {
            Some(Drag::Slider(h, sr)) => self.apply(h, ui::slider_value(sr, x)),
            Some(Drag::Point(k, a)) => self.curve_drag(k, a, x, y),
            Some(Drag::Divider(ir)) => self.split = ((x - ir.x) * 1000 / ir.w.max(1)).clamp(0, 1000),
            Some(Drag::Crop(h, c, x0, y0)) => {
                let ir = self.img_rect;
                let (dx, dy) = ((x - x0) * 10000 / ir.w.max(1), (y - y0) * 10000 / ir.h.max(1));
                self.crop_to(cx.fs, h, c, dx, dy);
            }
            Some(Drag::Mask(m)) => self.local_drag(m, x, y),
            None => {}
        }
    }

    fn up(&mut self, cx: &mut Ctx, _x: i32, _y: i32) {
        match self.drag.take() {
            Some(Drag::Slider(h, _)) if h != Hit::ExQuality => {
                let l = self.label_of(h);
                self.commit(cx, &l);
            }
            Some(Drag::Point(..)) => self.commit(cx, "Curva tonale"),
            Some(Drag::Crop(..)) => self.commit(cx, "Ritaglio"),
            Some(Drag::Mask(m)) => self.commit(cx, ["Sposta la maschera", "Maschera radiale", "Maschera lineare", "Pennello"][m as usize]),
            _ => {}
        }
    }

    fn hover(&mut self, x: i32, y: i32) -> Cursor {
        self.mouse = (x, y);
        match self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|h| h.1) {
            Some(Hit::Divider) => Cursor::ResizeH,
            Some(Hit::Canvas) if self.tab == Tab::Crop || self.tab == Tab::Local || self.picking || self.mode == Mode::Compare => Cursor::Hand,
            _ => Cursor::Arrow,
        }
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        for k in 0..3 {
            if self.areas[k].contains(x, y) {
                self.scroll[k] = (self.scroll[k] - d * 24).clamp(0, (self.total[k] - self.areas[k].h).max(0));
            }
        }
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if self.searching {
            match k {
                Key::Esc => {
                    self.searching = false;
                    self.query.clear();
                }
                Key::Enter => self.searching = false,
                Key::Backspace => _ = self.query.pop(),
                Key::Char(c) if !m.cmd() => self.query.push(c),
                _ => return false,
            }
            return true;
        }
        if self.export.is_some() {
            match (k, self.ex.focus) {
                (Key::Esc, _) => self.export = None,
                (Key::Enter, _) => self.do_export(cx),
                (Key::Tab, f) => self.ex.focus = Some(f.map_or(0, |f| 1 - f)),
                (_, Some(0)) => _ = self.ex.name.key(k, m),
                (_, Some(_)) => _ = self.ex.dir.key(k, m),
                _ => {}
            }
            return true;
        }
        let c = match k {
            Key::Char(c) => c.to_ascii_lowercase(),
            _ => '\0',
        };
        let id = match (k, c) {
            (_, 'z') if m.cmd() => 910 + m.shift as u16,
            (_, 'c') if m.cmd() && m.shift => 903,
            (_, 'v') if m.cmd() && m.shift => 904,
            (_, '\'') if m.cmd() => 901,
            (_, 'n') if m.cmd() => 902,
            (_, 'e') if m.cmd() => 900,
            (_, 'r') if m.cmd() => 915 + m.shift as u16,
            (_, 'f') if m.cmd() => {
                self.searching = true;
                return true;
            }
            _ if m.cmd() => return false,
            (_, 'g') => 920,
            (_, 'e') => 921,
            (_, 'y') | (_, '\\') => 922,
            (_, 'a') => 923,
            (_, 'p') => 924,
            (_, 'r') => 925,
            (_, 'k') => 927,
            (_, 'w') => 913,
            (_, '.') => 905,
            (Key::Left, _) => {
                self.step(cx, -1);
                return true;
            }
            (Key::Right, _) => {
                self.step(cx, 1);
                return true;
            }
            (Key::Enter, _) if self.mode == Mode::Browse => 921,
            (Key::Esc, _) => {
                if self.picking {
                    self.picking = false;
                } else if self.tab == Tab::Local && self.mask_sel.is_some() {
                    self.mask_sel = None;
                } else if self.tab == Tab::Crop {
                    self.tab = Tab::Adjust;
                } else if self.mode != Mode::Browse {
                    self.mode = if self.mode == Mode::Compare { Mode::Loupe } else { Mode::Browse };
                } else {
                    return false;
                }
                return true;
            }
            _ => return false,
        };
        self.command(cx, id);
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if self.batch.is_some() {
            self.batch_step(cx);
            return true;
        }
        match &self.toast {
            Some((_, t0)) if cx.now_ms.wrapping_sub(*t0) > 2200 => {
                self.toast = None;
                true
            }
            Some(_) => true,
            None => false,
        }
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let has = self.file.is_some();
        vec![
            (
                "Foto",
                vec![
                    MenuItem::new("Esporta…", "Cmd E", 900).sym(Sym::Share).enabled(has),
                    MenuItem::sep(),
                    MenuItem::new("Copia virtuale", "Cmd '", 901).sym(Sym::Stack).enabled(has),
                    MenuItem::new("Nuova istantanea", "Cmd N", 902).sym(Sym::Camera).enabled(has),
                    MenuItem::sep(),
                    MenuItem::new("Copia impostazioni", "Maiusc Cmd C", 903).enabled(has),
                    MenuItem::new("Incolla impostazioni", "Maiusc Cmd V", 904).enabled(has && self.clip.is_some()),
                    MenuItem::sep(),
                    MenuItem::new("Preferito", ".", 905).sym(Sym::Heart).enabled(has),
                ],
            ),
            (
                "Regolazioni",
                vec![
                    MenuItem::new("Annulla", "Cmd Z", 910).sym(Sym::Undo).enabled(has),
                    MenuItem::new("Ripeti", "Maiusc Cmd Z", 911).sym(Sym::Redo).enabled(has),
                    MenuItem::sep(),
                    MenuItem::new("Auto", "", 912).sym(Sym::Wand).enabled(has),
                    MenuItem::new("Contagocce del bianco", "W", 913).sym(Sym::Dropper).on(self.picking).enabled(has),
                    MenuItem::new("Ripristina tutto", "", 914).enabled(has),
                    MenuItem::sep(),
                    MenuItem::new("Ruota a sinistra", "Cmd R", 915).sym(Sym::Rotate).enabled(has),
                    MenuItem::new("Ruota a destra", "Maiusc Cmd R", 916).sym(Sym::RotateCw).enabled(has),
                ],
            ),
            (
                "Vista",
                vec![
                    MenuItem::new("Libreria", "G", 920).sym(Sym::Grid).on(self.mode == Mode::Browse),
                    MenuItem::new("Foto singola", "E", 921).sym(Sym::Photo).on(self.mode == Mode::Loupe).enabled(has),
                    MenuItem::new("Prima e dopo", "Y", 922).sym(Sym::Compare).on(self.mode == Mode::Compare).enabled(has),
                    MenuItem::new("Prima e dopo affiancati", "", 928).on(self.side_by_side).enabled(has),
                    MenuItem::sep(),
                    MenuItem::new("Regola", "A", 923).on(self.tab == Tab::Adjust).enabled(has),
                    MenuItem::new("Ritocca", "K", 927).sym(Sym::Brush).on(self.tab == Tab::Local).enabled(has),
                    MenuItem::new("Preset", "P", 924).on(self.tab == Tab::Presets).enabled(has),
                    MenuItem::new("Ritaglia", "R", 925).sym(Sym::Crop).on(self.tab == Tab::Crop).enabled(has),
                    MenuItem::sep(),
                    MenuItem::new("Barra laterale", "", 926).on(self.side_w > 0),
                ],
            ),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        self.command(cx, id);
    }

    fn context(&mut self, cx: &mut Ctx, x: i32, y: i32) -> Option<Vec<MenuItem>> {
        let Some(&(_, Hit::Photo(id))) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)) else { return None };
        self.open(cx.fs, id);
        Some(vec![
            MenuItem::new("Apri nella lente", "E", 930).sym(Sym::Photo),
            MenuItem::sep(),
            MenuItem::new("Copia impostazioni", "Maiusc Cmd C", 903),
            MenuItem::new("Incolla impostazioni", "Maiusc Cmd V", 904).enabled(self.clip.is_some()),
            MenuItem::new("Copia virtuale", "Cmd '", 901).sym(Sym::Stack),
            MenuItem::new("Ripristina tutto", "", 914),
            MenuItem::sep(),
            MenuItem::new(if cx.fs.node(id).fav { "Togli dai preferiti" } else { "Aggiungi ai preferiti" }, ".", 905).sym(Sym::Heart),
        ])
    }
}
