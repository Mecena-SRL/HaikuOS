//! Foto come GNOME (Foto e Loupe): nell'intestazione le viste Foto (per mese), Album (copertine
//! delle cartelle) e Preferiti; un clic apre il visore con frecce, cuore, proprietà (F9), rotazione
//! (Ctrl+R), regolazioni, presentazione (F5) e Canc nel Cestino con «Annulla». Frecce e Invio
//! nella griglia con `ui::focus` (console e PSP senza puntatore).
use crate::app::*;
use crate::fs::{date_of, human_size, Fs, Id, Kind, MONTHS_LONG};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::lang::say;
use crate::paint::{Bitmap, Painter};
use crate::text::Weight;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Library,
    Albums,
    Favorites,
    Album(Id),
}

pub struct Photos {
    pub src: Source,
    /// Lato delle miniature (punti).
    pub cell: i32,
    scroll: i32,
    pub open: Option<Id>,
    pub info: bool,
    pub rotate: u8,
    /// Regolazioni -500..=500.
    pub exposure: i32,
    pub saturation: i32,
    pub warmth: i32,
    pub editing: bool,
    pub slideshow: Option<u32>,
    prev_slide: Option<(Id, u32)>,
    /// Miniature (copertine nella vista Album) in ordine di lettura e quella col fuoco della tastiera.
    cells: Vec<(Id, Rect)>,
    kb: Option<usize>,
    sliders: Vec<(Rect, u8)>,
    drag_slider: Option<u8>,
    content_h: i32,
    view: Rect,
    edited: Option<(Id, i32, i32, i32, u8, i32, i32, Bitmap)>,
    /// La foto aperta è tra i preferiti: il cuore dell'intestazione non vede i file.
    fav: bool,
    /// Proprietà a foglio intero al posto della foto (schermo stretto).
    sheet: bool,
    /// Foto mandate nel Cestino dal visore (Ctrl+Z le rimette) e l'avviso con «Annulla».
    trashed: Vec<Id>,
    toast: Option<(String, u32)>,
    toast_r: Rect,
    stat: String,
}

/// Foto e video di una vista, dal più recente.
fn media(fs: &Fs, src: Source) -> Vec<Id> {
    let m = |k: &Kind| matches!(k, Kind::Image { .. } | Kind::Video { .. });
    let mut v: Vec<Id> = match src {
        Source::Album(d) => fs.children(d).into_iter().filter(|&i| m(&fs.node(i).kind)).collect(),
        Source::Favorites => fs.all_of(fs.home, m).into_iter().filter(|&i| fs.node(i).fav).collect(),
        _ => fs.all_of(fs.home, m),
    };
    v.sort_by_key(|&i| core::cmp::Reverse(fs.node(i).mtime));
    v
}

/// Ritaglio quadrato al centro della foto: miniature e copertine.
fn crop(cx: &mut Ctx, p: &mut Painter, id: Id, cell: Rect) {
    let (aw, ah) = aspect(cx.fs, id);
    let d = p.dev(cell);
    let (bw, bh) = if aw > ah { (d.w * aw / ah, d.h) } else { (d.w, d.h * ah / aw) };
    let b = cx.thumbs.get(cx.fs, id, bw.max(1), bh.max(1)).clone();
    let oc = p.clip_to(cell);
    p.image(&b, Rect::new(cell.x - p.logical((bw - d.w) / 2), cell.y - p.logical((bh - d.h) / 2), p.logical(bw), p.logical(bh)), 0);
    p.restore(oc);
}

impl Photos {
    pub fn new(_fs: &Fs) -> Photos {
        Photos {
            src: Source::Library,
            cell: 120,
            scroll: 0,
            open: None,
            info: false,
            rotate: 0,
            exposure: 0,
            saturation: 0,
            warmth: 0,
            editing: false,
            slideshow: None,
            prev_slide: None,
            cells: Vec::new(),
            kb: None,
            sliders: Vec::new(),
            drag_slider: None,
            content_h: 0,
            view: Rect::default(),
            edited: None,
            fav: false,
            sheet: false,
            trashed: Vec::new(),
            toast: None,
            toast_r: Rect::default(),
            stat: String::new(),
        }
    }

    pub fn photos(&self, fs: &Fs) -> Vec<Id> {
        media(fs, self.src)
    }

    fn albums(fs: &Fs) -> Vec<Id> {
        let mut v: Vec<Id> = vec![fs.pictures];
        v.extend(fs.children(fs.pictures).into_iter().filter(|&c| fs.node(c).is_dir()));
        v
    }

    fn step(&mut self, fs: &Fs, d: i32) {
        let list = self.photos(fs);
        if let Some(o) = self.open {
            if let Some(i) = list.iter().position(|&x| x == o) {
                let n = list.len() as i32;
                let ni = ((i as i32 + d) % n + n) % n;
                self.prev_slide = Some((o, 0));
                self.open = Some(list[ni as usize]);
                self.rotate = 0;
                self.reset_adjust();
            }
        }
    }

    fn reset_adjust(&mut self) {
        self.exposure = 0;
        self.saturation = 0;
        self.warmth = 0;
    }

    fn set_adjust(&mut self, k: u8, v: i32) {
        match k {
            1 => self.exposure = v,
            2 => self.saturation = v,
            _ => self.warmth = v,
        }
    }

    /// Un clic (o Invio) apre la foto, o l'album nella vista Album, come GNOME.
    fn pick(&mut self, cx: &mut Ctx, id: Id) {
        if self.src == Source::Albums {
            self.go(Source::Album(id));
        } else {
            self.open = Some(id);
            self.rotate = 0;
            self.reset_adjust();
            self.prev_slide = None;
            cx.fs.touch_recent(id);
        }
    }

    fn go(&mut self, s: Source) {
        (self.src, self.open, self.slideshow, self.scroll) = (s, None, None, 0);
        self.kb = self.kb.map(|_| 0);
    }

    /// Esc: esce dalla presentazione, poi dalle proprietà a foglio intero, dal visore, dall'album.
    fn back(&mut self) -> bool {
        if core::mem::take(&mut self.sheet) {
            (self.info, self.editing) = (false, false);
        } else if self.slideshow.take().is_none() && self.open.take().is_none() {
            let Source::Album(_) = self.src else { return false };
            self.go(Source::Albums);
        }
        true
    }

    /// Canc nel visore: la foto va nel Cestino, si passa alla seguente e resta l'avviso con
    /// «Annulla» (Loupe); Ctrl+Z la rimette.
    fn trash(&mut self, cx: &mut Ctx) {
        let Some(id) = self.open else { return };
        let (list, name) = (self.photos(cx.fs), String::from(cx.fs.label(id)));
        cx.fs.trash_it(id);
        if cx.fs.node(id).parent != cx.fs.trash {
            return;
        }
        let k = list.iter().position(|&x| x == id).unwrap_or(0);
        self.open = list.get(k + 1).or(list.get(k.wrapping_sub(1))).copied();
        (self.rotate, self.prev_slide, self.slideshow) = (0, None, None);
        self.trashed.push(id);
        self.toast = Some((format!("«{}» {}", name, say("nel Cestino", "moved to Trash")), cx.now_ms));
    }

    fn undo(&mut self, cx: &mut Ctx) {
        if let Some(id) = self.trashed.pop() {
            cx.fs.restore(id);
            (self.open, self.toast) = (Some(id), None);
        }
    }

    fn slides(&mut self, cx: &mut Ctx) {
        if self.slideshow.take().is_none() {
            self.open = self.open.or_else(|| self.photos(cx.fs).first().copied());
            self.slideshow = Some(cx.now_ms);
        }
    }

    /// Foto regolata (cache dell'ultima variante).
    fn adjusted(&mut self, cx: &mut Ctx, id: Id, w: i32, h: i32) -> Bitmap {
        let key = (id, self.exposure, self.saturation, self.warmth, self.rotate, w, h);
        if let Some(e) = &self.edited {
            if (e.0, e.1, e.2, e.3, e.4, e.5, e.6) == key {
                return e.7.clone();
            }
        }
        let (sw, sh) = if self.rotate % 2 == 1 { (h, w) } else { (w, h) };
        let src = cx.thumbs.get(cx.fs, id, sw, sh).clone();
        let mut b = if self.rotate == 0 { src } else { rotate(&src, self.rotate) };
        if self.exposure != 0 || self.saturation != 0 || self.warmth != 0 {
            for p in b.px.iter_mut() {
                *p = adjust(*p, self.exposure, self.saturation, self.warmth);
            }
        }
        self.edited = Some((key.0, key.1, key.2, key.3, key.4, key.5, key.6, b.clone()));
        b
    }

    /// Griglia per mese, o copertine degli album con nome e numero di foto.
    fn draw_grid(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.view = r;
        let albums = self.src == Source::Albums;
        let list = if albums { Self::albums(cx.fs) } else { self.photos(cx.fs) };
        self.stat = format!("{} {}", list.len(), if albums { say("album", "albums") } else { say("foto", "photos") });
        let old = p.clip_to(r);
        self.cells.clear();
        let (gap, pad) = if albums { (16, 16) } else { (4, 12) };
        let want = if albums { (self.cell * 3 / 2).min(r.w / 4) } else { self.cell.min(r.w / 5) };
        let cols = ((r.w - 2 * pad + gap) / (want + gap)).max(1);
        let cw = (r.w - 2 * pad - (cols - 1) * gap) / cols;
        let below = if albums { th.fs * 5 / 2 + th.fs_small + 4 } else { 0 };
        let (mut y, mut col, mut month) = (r.y + pad - self.scroll, 0, u32::MAX);
        for (k, &id) in list.iter().enumerate() {
            if !albums {
                let (_, m, yy, _, _) = date_of(cx.fs.node(id).mtime);
                if yy * 12 + m != month {
                    if col != 0 {
                        (y, col) = (y + cw + gap, 0);
                    }
                    p.title_fit(r.x + pad + 2, y + 6, th.fs_title, &format!("{} {}", MONTHS_LONG[m as usize], yy), th.text, r.w - 2 * pad);
                    (y, month) = (y + th.fs_title * 5 / 4 + 18, yy * 12 + m);
                }
            }
            let cell = Rect::new(r.x + pad + col * (cw + gap), y, cw, cw);
            if cell.b() + below > r.y && cell.y < r.b() {
                if albums {
                    let v = media(cx.fs, Source::Album(id));
                    match v.first() {
                        Some(&c) => crop(cx, p, c, cell),
                        None => {
                            p.rrect(cell, 6, th.sel_soft);
                            draw_sym(p, cx.icons, Sym::Folder, cell.centered(cw / 3, cw / 3), th.text3);
                        }
                    }
                    p.text_fit(cell.x, cell.b() + 8, th.fs, &cx.fs.display_name(id), th.text, cw, Weight::Medium);
                    p.text(cell.x, cell.b() + 10 + th.fs * 5 / 4, th.fs_small, &format!("{} {}", v.len(), say("foto", "photos")), th.text2);
                } else {
                    crop(cx, p, id, cell);
                    let n = cx.fs.node(id);
                    if n.fav {
                        draw_sym(p, cx.icons, Sym::HeartFull, Rect::new(cell.x + 6, cell.b() - 20, 14, 14), rgb(0xFFFFFF));
                    }
                    if let Kind::Video { secs, .. } = n.kind {
                        let s = format!("{}:{:02}", secs / 60, secs % 60);
                        let sw = p.text_w(th.fs_small, &s);
                        p.text(cell.r() - sw - 6, cell.b() - th.fs_small - 8, th.fs_small, &s, rgb(0xFFFFFF));
                    }
                }
                if self.kb == Some(k) {
                    p.stroke(cell.inset(-3), 6, 2, th.accent);
                }
            }
            self.cells.push((id, cell));
            col += 1;
            if col == cols {
                (y, col) = (y + cw + gap + below, 0);
            }
        }
        if col != 0 {
            y += cw + gap + below;
        }
        self.content_h = y + self.scroll - r.y + pad;
        if list.is_empty() {
            let (s, t) = if self.src == Source::Favorites { (Sym::Heart, "Nessun preferito") } else { (Sym::Photo, "Nessuna foto") };
            draw_sym(p, cx.icons, s, r.centered(56, 56).offset(0, -30), th.text3);
            p.text_center(Rect::new(r.x, r.cy() + 10, r.w, th.fs_title * 2), th.fs_title, t, th.text2, Weight::Medium);
        }
        ui::scrollbar(p, r.inset(2), self.content_h, r.h, self.scroll, &th);
        p.restore(old);
    }

    fn draw_viewer(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x111113) } else { rgb(0xF2F2F4) });
        let list = self.photos(cx.fs);
        self.stat = format!("{} / {}", list.iter().position(|&x| x == id).map_or(0, |k| k + 1), list.len());
        // Poco spazio (PSP, telefono): un foglio alla volta, le proprietà al posto della foto.
        self.sheet = (self.info || self.editing) && r.w <= 560;
        let (main, side) = match (self.info || self.editing, self.sheet) {
            (false, _) => (r, Rect::default()),
            (true, false) => r.split_left(r.w - 260),
            (true, true) => {
                self.sliders.clear();
                return self.side_panel(cx, p, r, id);
            }
        };
        self.view = main;
        let (mut aw, mut ah) = aspect(cx.fs, id);
        if self.rotate % 2 == 1 {
            core::mem::swap(&mut aw, &mut ah);
        }
        let area = main.inset(20);
        let k = (area.w * 1024 / aw.max(1)).min(area.h * 1024 / ah.max(1));
        let (w, h) = (aw * k / 1024, ah * k / 1024);
        let ir = Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h);
        let d = p.dev(ir);
        // Dissolvenza della presentazione.
        if let Some((prev, t)) = self.prev_slide {
            if t < 1024 && cx.fs.exists(prev) {
                let b = cx.thumbs.get(cx.fs, prev, d.w, d.h).clone();
                p.image(&b, ir, 0);
            }
        }
        let b = self.adjusted(cx, id, d.w.max(1), d.h.max(1));
        let old = p.opacity;
        if let Some((_, t)) = self.prev_slide {
            p.opacity = (t.min(1024) * 255 / 1024).max(1);
        }
        p.image(&b, ir, 0);
        p.opacity = old;
        if list.len() > 1 {
            for (s, x) in [(Sym::Back, main.x + 14), (Sym::Forward, main.r() - 46)] {
                let br = Rect::new(x, main.cy() - 16, 32, 32);
                p.circle(br.cx(), br.cy(), 16, rgba(0, 90));
                draw_sym(p, cx.icons, s, br.inset(9), rgb(0xFFFFFF));
            }
        }
        if self.slideshow.is_some() {
            p.text_center(Rect::new(main.x, main.b() - 30, main.w, 24), th.fs_small, "Presentazione — Esc per uscire", rgba(0xFFFFFF, 200), Weight::Medium);
        }
        self.sliders.clear();
        if !side.is_empty() {
            self.side_panel(cx, p, side, id);
        }
    }

    /// Proprietà come in Loupe (etichetta piccola sopra il valore), poi le regolazioni.
    fn side_panel(&mut self, cx: &mut Ctx, p: &mut Painter, side: Rect, id: Id) {
        let th = *cx.th;
        p.fill(side, th.window);
        p.fill(Rect::new(side.x, side.y, 1, side.h), th.sep);
        let n = cx.fs.node(id).clone();
        let (dd, m, yy, hh, mi) = date_of(n.mtime);
        let size = match n.kind {
            Kind::Video { secs, .. } => ("Durata", format!("{}:{:02}", secs / 60, secs % 60)),
            Kind::Image { w, h, .. } => ("Dimensioni immagine", format!("{} × {}", w, h)),
            _ => ("Tipo", String::new()),
        };
        let ext = n.name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_uppercase());
        let rows = [size, ("Formato", ext), ("Dimensione del file", human_size(n.size)), ("Cartella", cx.fs.display_name(n.parent)), ("Data", format!("{} {} {}, {:02}:{:02}", dd, MONTHS_LONG[m as usize], yy, hh, mi))];
        let (x, w) = (side.x + 16, side.w - 32);
        let mut y = side.y + 14;
        p.text_fit(x, y, th.fs, &n.name, th.text, w, Weight::Bold);
        y += th.fs * 2;
        // Etichetta sopra il valore; sul foglio intero (PSP) a fianco, per stare in una schermata.
        let (dx, dy) = if self.sheet { (w / 3, 0) } else { (0, th.fs_small * 5 / 4 + 2) };
        for (l, v) in rows {
            p.text(x, y + 2 * (dx > 0) as i32, th.fs_small, l, th.text3);
            p.text_fit(x + dx, y + dy, th.fs, &v, th.text, w - dx, Weight::Regular);
            y += dy + th.fs * 5 / 4 + if self.sheet { 6 } else { 12 };
        }
        y += 6;
        if self.editing {
            for (k, label, v) in [(1u8, "Esposizione", self.exposure), (2, "Saturazione", self.saturation), (3, "Calore", self.warmth)] {
                p.text_m(x, y, th.fs_small, label, th.text);
                let sr = Rect::new(x + 4, y + th.fs + 4, w - 8, 20);
                ui::slider(p, sr, (v + 500).clamp(0, 1000), &th);
                self.sliders.push((sr, k));
                y += th.fs + 38;
            }
        }
        let br = Rect::new(x, y, w, 28);
        ui::button(p, br, if self.editing { "Ripristina" } else { "Regola" }, false, &th);
        self.sliders.push((br, if self.editing { 9 } else { 8 }));
    }

    /// Le tre viste di GNOME Foto: nell'intestazione (in fondo sul telefono) e nel menu Vai.
    fn views(&self) -> Vec<MenuItem> {
        let s = self.src;
        vec![
            MenuItem::new("Foto", "Alt 1", 430).sym(Sym::Photo).on(s == Source::Library),
            MenuItem::new(say("Album", "Albums"), "Alt 2", 431).sym(Sym::Folder).on(matches!(s, Source::Albums | Source::Album(_))),
            MenuItem::new("Preferiti", "Alt 3", 432).sym(Sym::Heart).on(s == Source::Favorites),
        ]
    }

    /// Comandi della foto aperta: ☰ › Immagine e tasto destro nel visore.
    fn image_menu(&self) -> Vec<MenuItem> {
        let v = self.open.is_some();
        vec![
            MenuItem::new("Ruota a destra", "Ctrl R", 400).sym(Sym::Rotate).enabled(v),
            MenuItem::new("Ruota a sinistra", "Ctrl Maiusc R", 404).enabled(v),
            MenuItem::new("Preferito", ".", 401).sym(Sym::Heart).on(self.fav).enabled(v),
            MenuItem::new("Regola", "", 402).sym(Sym::Sliders).on(self.editing).enabled(v),
            MenuItem::new("Proprietà", "F9", 412).sym(Sym::Info).on(self.info).enabled(v),
            MenuItem::new("Presentazione", "F5", 403).sym(Sym::Slideshow).on(self.slideshow.is_some()),
            MenuItem::sep(),
            MenuItem::new("Sposta nel Cestino", "Canc", 405).sym(Sym::Trash).enabled(v),
        ]
    }

    /// Per i test: apre una foto nel visore.
    pub fn show(&mut self, id: Id) {
        self.open = Some(id);
    }
}

fn rotate(b: &Bitmap, q: u8) -> Bitmap {
    let (w, h) = (b.w, b.h);
    let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let mut o = Bitmap::new(nw, nh, 0);
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match q % 4 {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => (x, y),
            };
            o.px[(ny * nw + nx) as usize] = b.px[(y * w + x) as usize];
        }
    }
    o
}

/// Regolazione di un pixel: esposizione, saturazione e calore in -500..=500.
pub fn adjust(p: u32, exp: i32, sat: i32, warm: i32) -> u32 {
    let (mut r, mut g, mut b) = (((p >> 16) & 255) as i32, ((p >> 8) & 255) as i32, (p & 255) as i32);
    let k = 1000 + exp;
    r = r * k / 1000;
    g = g * k / 1000;
    b = b * k / 1000;
    let l = (r * 54 + g * 183 + b * 19) >> 8;
    let s = 1000 + sat;
    r = l + (r - l) * s / 1000;
    g = l + (g - l) * s / 1000;
    b = l + (b - l) * s / 1000;
    r += warm / 12;
    b -= warm / 12;
    0xFF00_0000 | ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

impl App for Photos {
    fn kind(&self) -> AppKind {
        AppKind::Photos
    }
    fn title(&self, fs: &Fs) -> String {
        match (self.open, self.src) {
            (Some(id), _) if fs.exists(id) => fs.node(id).name.clone(),
            (_, Source::Album(d)) => fs.display_name(d),
            (_, Source::Albums) => say("Album", "Albums").into(),
            (_, Source::Favorites) => "Preferiti".into(),
            _ => "Foto".into(),
        }
    }
    fn size(&self) -> (i32, i32) {
        (980, 620)
    }
    fn head(&self) -> Vec<MenuItem> {
        if self.open.is_none() {
            return self.views();
        }
        vec![
            MenuItem::new("Indietro", "Esc", 440).sym(Sym::Back),
            MenuItem::new("Preferito", ".", 401).sym(if self.fav { Sym::HeartFull } else { Sym::Heart }).on(self.fav),
            MenuItem::new("Proprietà", "F9", 412).sym(Sym::Info).on(self.info),
        ]
    }
    fn status(&self) -> Option<&str> {
        Some(&self.stat)
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let open = self.open.filter(|&i| cx.fs.exists(i) && cx.fs.node(i).parent != cx.fs.trash);
        self.fav = open.is_some_and(|i| cx.fs.node(i).fav);
        match open {
            Some(id) => self.draw_viewer(cx, p, r, id),
            None => {
                self.open = None;
                self.draw_grid(cx, p, r);
            }
        }
        self.toast_r = Rect::default();
        if let Some((t, _)) = &self.toast {
            self.toast_r = ui::toast(p, r, t, &th);
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        self.kb = None;
        if self.toast_r.contains(x, y) {
            return self.undo(cx);
        }
        if self.open.is_none() {
            if let Some(&(id, _)) = self.cells.iter().find(|(_, r)| r.contains(x, y)) {
                self.pick(cx, id);
            }
            return;
        }
        match self.sliders.iter().find(|(r, _)| r.inset(-4).contains(x, y)) {
            Some(&(_, 8)) => self.editing = true,
            Some(&(_, 9)) => self.reset_adjust(),
            Some(&(_, k)) => {
                self.drag_slider = Some(k);
                self.drag(cx, x, y);
            }
            None if self.sheet => {}
            None if x < self.view.x + 60 => self.step(cx.fs, -1),
            None if x > self.view.r() - 60 && x < self.view.r() => self.step(cx.fs, 1),
            None => {}
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, _y: i32) {
        let Some(k) = self.drag_slider else { return };
        if let Some(&(r, _)) = self.sliders.iter().find(|s| s.1 == k) {
            self.set_adjust(k, ui::slider_value(r, x) - 500);
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.drag_slider = None;
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 20).clamp(0, max);
    }

    fn context(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) -> Option<Vec<MenuItem>> {
        self.open.map(|_| self.image_menu())
    }

    /// Tasti di Loupe e GNOME Foto: Ctrl+R ruota a destra (con Maiusc a sinistra), F9 proprietà,
    /// Canc nel Cestino, Ctrl+Z lo annulla, F5 presentazione, Alt+1..3 le viste, Esc indietro.
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let (v, ctrl) = (self.open.is_some(), m.ctrl && !m.sup);
        let id = match k {
            Key::Esc | Key::Backspace => return self.back(),
            Key::Left | Key::Right | Key::Char(' ') if v => {
                self.step(cx.fs, if k == Key::Left { -1 } else { 1 });
                return true;
            }
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter if !v => {
                let Some(hit) = ui::focus(&mut self.kb, &self.cells, k, &mut self.scroll, self.view, self.content_h) else { return false };
                if let Some(id) = hit {
                    self.pick(cx, id);
                }
                return true;
            }
            Key::Char('r' | 'R') if ctrl && v => 400 + 4 * m.shift as u16,
            Key::Char('.') if v => 401,
            Key::F(9) if v => 412,
            Key::F(5) => 403,
            Key::Delete if v => 405,
            Key::Char('z') if ctrl && !self.trashed.is_empty() => 406,
            Key::Char('+') if ctrl => 410,
            Key::Char('-') if ctrl => 411,
            Key::Char(c @ '1'..='3') if m.alt => 430 + (c as u16 - '1' as u16),
            _ => return false,
        };
        self.menu(cx, id);
        true
    }

    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let mut busy = false;
        if let Some((id, t)) = self.prev_slide {
            if t < 1024 {
                self.prev_slide = Some((id, t + 128));
                busy = true;
            }
        }
        if let Some(t0) = self.slideshow {
            if cx.now_ms.wrapping_sub(t0) > 3000 {
                self.slideshow = Some(cx.now_ms);
                self.step(cx.fs, 1);
                busy = true;
            }
        }
        // L'avviso con «Annulla» se ne va da solo dopo 8 s; Ctrl+Z resta valido.
        if self.toast.as_ref().is_some_and(|t| cx.now_ms.wrapping_sub(t.1) >= 8000) {
            self.toast = None;
            busy = true;
        }
        busy
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Vai", self.views()), ("Immagine", self.image_menu()), ("Vista", vec![MenuItem::new("Ingrandisci miniature", "Ctrl +", 410), MenuItem::new("Riduci miniature", "Ctrl -", 411)])]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            400 | 404 => self.rotate = (self.rotate + if id == 400 { 1 } else { 3 }) % 4,
            401 => {
                if let Some(o) = self.open {
                    let f = !cx.fs.node(o).fav;
                    (cx.fs.node_mut(o).fav, self.fav) = (f, f);
                }
            }
            402 => self.editing = !self.editing,
            403 => self.slides(cx),
            405 => self.trash(cx),
            406 => self.undo(cx),
            410 => self.cell = (self.cell + 30).min(240),
            411 => self.cell = (self.cell - 30).max(60),
            412 => self.info = !self.info,
            430 => self.go(Source::Library),
            431 => self.go(Source::Albums),
            432 => self.go(Source::Favorites),
            440 => {
                self.back();
            }
            _ => {}
        }
    }
}
