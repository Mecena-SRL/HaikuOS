//! Kairos: l'album fotografico di sistema. Libreria raggruppata per mese, album dalle
//! cartelle, preferiti, zoom della griglia, visore con frecce, cuore, pannello informazioni,
//! rotazione, ritocchi veloci (esposizione, saturazione, calore) e presentazione con
//! dissolvenza. «Modifica» apre la foto in Lumen per lo sviluppo completo.
use crate::app::*;
use crate::fs::{date_of, Fs, Id, Kind, MONTHS_LONG};
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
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
    Favorites,
    Recent,
    Videos,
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
    /// Regolazione mostrata nel foglio in basso delle finestre strette (1..=3).
    edit_k: u8,
    /// Finestra stretta (senza barra laterale né pannello a destra), dall'ultimo `draw`.
    narrow: bool,
    pub slideshow: Option<u32>,
    prev_slide: Option<(Id, u32)>,
    cells: Vec<(Id, Rect)>,
    side: Vec<(Rect, Source)>,
    tool: Vec<(Rect, u8)>,
    sliders: Vec<(Rect, u8)>,
    drag_slider: Option<u8>,
    content_h: i32,
    view: Rect,
    edited: Option<(Id, i32, i32, i32, u8, i32, i32, Bitmap)>,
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
            edit_k: 1,
            narrow: false,
            slideshow: None,
            prev_slide: None,
            cells: Vec::new(),
            side: Vec::new(),
            tool: Vec::new(),
            sliders: Vec::new(),
            drag_slider: None,
            content_h: 0,
            view: Rect::default(),
            edited: None,
        }
    }

    pub fn photos(&self, fs: &Fs) -> Vec<Id> {
        let mut v = match self.src {
            Source::Library | Source::Recent => fs.all_of(fs.home, |k| matches!(k, Kind::Image { .. } | Kind::Video { .. }) || k.is_real_image()),
            Source::Favorites => fs.all_of(fs.home, |k| matches!(k, Kind::Image { .. })).into_iter().filter(|&i| fs.node(i).fav).collect(),
            Source::Videos => fs.all_of(fs.home, |k| matches!(k, Kind::Video { .. })),
            Source::Album(d) => fs.children(d).into_iter().filter(|&i| matches!(fs.node(i).kind, Kind::Image { .. } | Kind::Video { .. }) || fs.node(i).kind.is_real_image()).collect(),
        };
        v.sort_by(|a, b| fs.node(*b).mtime.cmp(&fs.node(*a).mtime));
        if self.src == Source::Recent {
            v.truncate(12);
        }
        v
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

    fn draw_viewer(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, id: Id) {
        self.view = r;
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x111113) } else { rgb(0xF2F2F4) });
        // stretta: niente pannello a destra, le regolazioni in un foglio in basso
        self.narrow = r.w <= 560;
        let none = Rect::default();
        let (main, side, sheet) = match (self.narrow, self.editing) {
            (true, true) => {
                let (m, s) = r.split_top(r.h - 92);
                (m, none, s)
            }
            (true, false) => (r, none, none),
            _ if self.info || self.editing => {
                let (m, s) = r.split_left(r.w - 250);
                (m, s, none)
            }
            _ => (r, none, none),
        };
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
                p.image(cx.thumbs.get(cx.fs, prev, d.w, d.h), ir, 0);
            }
        }
        let b = self.adjusted(cx, id, d.w.max(1), d.h.max(1));
        let old = p.opacity;
        if let Some((_, t)) = self.prev_slide {
            p.opacity = (t.min(1024) * 255 / 1024).max(1);
        }
        p.image(&b, ir, 0);
        p.opacity = old;
        // Frecce.
        for (s, x) in [(Sym::Back, main.x + 14), (Sym::Forward, main.r() - 46)] {
            let br = Rect::new(x, main.cy() - 16, 32, 32);
            p.circle(br.cx(), br.cy(), 16, rgba(0, 90));
            draw_sym(p, cx.icons, s, br.inset(9), rgb(0xFFFFFF));
        }
        if self.slideshow.is_some() {
            p.text_center(Rect::new(main.x, main.b() - 30, main.w, 24), th.fs_small, "Presentazione — Esc per uscire", rgba(0xFFFFFF, 200), Weight::Medium);
        }
        self.sliders.clear();
        if !side.is_empty() {
            p.fill(side, th.window);
            p.fill(Rect::new(side.x, side.y, 1, side.h), th.sep);
            let n = cx.fs.node(id).clone();
            let mut y = side.y + 16;
            p.text_fit(side.x + 16, y, th.fs, &n.name, th.text, side.w - 32, Weight::Bold);
            y += th.fs + 8;
            let (dd, m, yy, hh, mi) = date_of(n.mtime);
            p.text(side.x + 16, y, th.fs_small, &format!("{} {} {}, {:02}:{:02}", dd, MONTHS_LONG[m as usize], yy, hh, mi), th.text2);
            y += th.fs + 4;
            let (w, h) = aspect(cx.fs, id);
            if w > 1 {
                p.text(side.x + 16, y, th.fs_small, &format!("{} × {} — {}", w, h, crate::fs::human_size(n.size)), th.text2);
                y += th.fs + 4;
            }
            p.text_fit(side.x + 16, y, th.fs_small, &shot_info(cx.fs, id), th.text3, side.w - 32, Weight::Regular);
            y += th.fs + 16;
            if self.editing {
                for (k, label, v) in [(1u8, "Esposizione", self.exposure), (2, "Saturazione", self.saturation), (3, "Calore", self.warmth)] {
                    p.text_m(side.x + 16, y, th.fs_small, label, th.text);
                    let val = format!("{:+}", v / 5);
                    let vw = p.text_w(th.fs_small, &val);
                    p.text(side.r() - 16 - vw, y, th.fs_small, &val, th.text2);
                    y += th.fs + 4;
                    let sr = Rect::new(side.x + 20, y, side.w - 40, 20);
                    ui::slider_bipolar(p, sr, v, &th);
                    self.sliders.push((sr, k));
                    y += 34;
                }
                self.reset_link(p, side.x + 16, y, &th);
            }
        }
        if !sheet.is_empty() {
            p.fill(sheet, th.window);
            p.fill(Rect::new(sheet.x, sheet.y, sheet.w, 1), th.sep);
            let seg = Rect::new(sheet.x + 12, sheet.y + 10, sheet.w - 24, 26);
            ui::segmented_text(p, seg, &["Esposizione", "Saturazione", "Calore"], self.edit_k as usize - 1, &th);
            for i in 0..3 {
                self.sliders.push((ui::seg_rect(seg, 3, i), 21 + i as u8));
            }
            let v = [self.exposure, self.saturation, self.warmth][self.edit_k as usize - 1];
            let y = seg.b() + 14;
            let lw = p.text_w(th.fs_small, "Ripristina");
            let sr = Rect::new(sheet.x + 20, y, sheet.w - lw - 90, 20);
            ui::slider_bipolar(p, sr, v, &th);
            self.sliders.push((sr, self.edit_k));
            p.text(sr.r() + 14, sr.cy() - th.fs_small * 5 / 8, th.fs_small, &format!("{:+}", v / 5), th.text2);
            self.reset_link(p, sheet.r() - 12 - lw, sr.cy() - th.fs_small * 5 / 8, &th);
        }
    }

    /// "Ripristina" come collegamento di testo, spento se non c'è nulla da annullare.
    fn reset_link(&mut self, p: &mut Painter, x: i32, y: i32, th: &crate::theme::Theme) {
        let on = self.exposure != 0 || self.saturation != 0 || self.warmth != 0;
        let w = p.text_ex(x, y, th.fs_small, "Ripristina", if on { th.accent } else { th.text3 }, crate::text::Face::Ui, Weight::Medium);
        if on {
            self.sliders.push((Rect::new(x - 4, y - 4, w + 8, th.fs_small + 10), 9));
        }
    }
}

/// Riga sullo scatto: EXIF se c'è (fotocamera, diaframma, ISO), altrimenti tipo e cartella.
fn shot_info(fs: &Fs, id: Id) -> String {
    let n = fs.node(id);
    if let Some(e) = match &n.kind {
        Kind::Blob(b) => prisma::image::jpeg::exif(b),
        _ => None,
    } {
        let mut v: Vec<String> = Vec::new();
        let cam = format!("{} {}", e.make.trim(), e.model.trim());
        if !cam.trim().is_empty() {
            v.push(cam.trim().into());
        }
        if let Some((a, b)) = e.fnumber.filter(|f| f.1 > 0) {
            v.push(format!("f/{}.{}", a / b, a * 10 / b % 10));
        }
        if let Some(i) = e.iso {
            v.push(format!("ISO {i}"));
        }
        if !v.is_empty() {
            return v.join(" · ");
        }
    }
    let ext = n.name.rsplit_once('.').map_or(String::new(), |x| x.1.to_ascii_uppercase());
    let dir = if n.parent == fs.pictures { "Immagini".into() } else { fs.display_name(n.parent) };
    format!("{ext} · {dir}")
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
        match self.open {
            Some(id) if fs.exists(id) => fs.node(id).name.clone(),
            _ => match self.src {
                Source::Library => "Libreria".into(),
                Source::Favorites => "Preferiti".into(),
                Source::Recent => "Recenti".into(),
                Source::Videos => "Video".into(),
                Source::Album(d) => fs.display_name(d),
            },
        }
    }
    fn size(&self) -> (i32, i32) {
        (980, 620)
    }
    fn sidebar(&self) -> i32 {
        if self.open.is_some() {
            0
        } else {
            180
        }
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let b = (th.title_h * 7 / 10).max(18);
        let y = r.y + (r.h - b) / 2;
        let mut x = r.x + 8;
        if self.open.is_some() {
            let br = Rect::new(x, y, b, b);
            draw_sym(p, cx.icons, Sym::Back, br.inset(b / 4), th.text);
            self.tool.push((br, 1));
            x += b + 6;
        }
        let t = self.title(cx.fs);
        p.text_fit(x + 4, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &t, th.text, r.w / 3, Weight::Bold);
        let mut rx = r.r() - 10;
        let buttons: Vec<(Sym, u8, bool)> = if let Some(id) = self.open {
            let fav = cx.fs.exists(id) && cx.fs.node(id).fav;
            let mut v = vec![(Sym::Info, 10, self.info), (Sym::Sliders, 11, self.editing), (Sym::Rotate, 12, false), (if fav { Sym::HeartFull } else { Sym::Heart }, 13, fav), (Sym::Slideshow, 14, self.slideshow.is_some())];
            if self.narrow {
                v.remove(0); // il pannello informazioni non ci sta
            }
            v
        } else {
            vec![(Sym::Slideshow, 14, false)]
        };
        for (s, id, on) in buttons {
            rx -= b + 4;
            let br = Rect::new(rx, y, b, b);
            ui::icon_button(p, cx.icons, br, s, on, &th);
            if s == Sym::HeartFull {
                draw_sym(p, cx.icons, s, br.centered(b * 60 / 100, b * 60 / 100), rgb(0xFF375F));
            }
            self.tool.push((br, id));
        }
        if self.open.is_some() {
            let w = p.text_w(th.fs, "Modifica") + 20;
            rx -= w + 6;
            let br = Rect::new(rx, y, w, b);
            ui::button(p, br, "Modifica", true, &th);
            self.tool.push((br, 15));
        }
        if self.open.is_none() && self.narrow {
            // al posto della barra laterale: Libreria, Preferiti, Video, Album
            let sel = match self.src {
                Source::Library | Source::Recent => 0,
                Source::Favorites => 1,
                Source::Videos => 2,
                Source::Album(_) => 3,
            };
            let sr = Rect::new(rx - 8 - 4 * (b + 8), y, 4 * (b + 8), b);
            ui::segmented(p, cx.icons, sr, &[Sym::Photo, Sym::Heart, Sym::Film, Sym::Folder], sel, &th);
            for i in 0..4 {
                self.tool.push((ui::seg_rect(sr, 4, i), 30 + i as u8));
            }
        } else if self.open.is_none() {
            let zr = Rect::new(rx - 110, y, 96, b);
            ui::slider(p, zr, (self.cell - 60) * 1000 / 180, &th);
            self.tool.push((zr, 20));
        }
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(r, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match id {
            1 => {
                self.open = None;
                self.slideshow = None;
                self.editing = false;
            }
            10 => self.info = !self.info,
            11 => self.editing = !self.editing,
            12 => self.rotate = (self.rotate + 3) % 4,
            13 => {
                if let Some(o) = self.open {
                    let f = cx.fs.node(o).fav;
                    cx.fs.node_mut(o).fav = !f;
                }
            }
            14 => {
                if self.open.is_none() {
                    self.open = self.photos(cx.fs).first().copied();
                }
                self.slideshow = if self.slideshow.is_some() { None } else { Some(cx.now_ms) };
            }
            15 => self.edit_in_lumen(cx),
            20 => self.cell = 60 + ui::slider_value(r, x) * 180 / 1000,
            30..=33 => {
                self.src = [Source::Library, Source::Favorites, Source::Videos, Source::Album(cx.fs.pictures)][id as usize - 30];
                self.scroll = 0;
            }
            _ => {}
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if let Some(id) = self.open.filter(|&i| cx.fs.exists(i)) {
            self.draw_viewer(cx, p, r, id);
            return;
        }
        self.open = None;
        let win_top = r.y - th.title_h;
        self.narrow = r.w < 520;
        let sb = if self.narrow { 0 } else { self.sidebar() };
        self.side.clear();
        if sb > 0 {
            let mut y = win_top + th.title_h + 6;
            let rh = th.row_h;
            let mut entries: Vec<(Option<&str>, Sym, String, Source)> = vec![
                (Some("Foto"), Sym::Photo, "Libreria".into(), Source::Library),
                (None, Sym::Heart, "Preferiti".into(), Source::Favorites),
                (None, Sym::Clock, "Recenti".into(), Source::Recent),
                (None, Sym::Film, "Video".into(), Source::Videos),
            ];
            for (i, a) in Self::albums(cx.fs).into_iter().enumerate() {
                let name = if a == cx.fs.pictures { "Immagini".into() } else { cx.fs.display_name(a) };
                entries.push((if i == 0 { Some("Album") } else { None }, Sym::Folder, name, Source::Album(a)));
            }
            for (h, s, label, src) in entries {
                if let Some(h) = h {
                    y += 6;
                    ui::sidebar_header(p, r.x + 14, y, h, &th);
                    y += th.fs_small + 8;
                }
                let ir = Rect::new(r.x + 8, y, sb - 16, rh);
                ui::sidebar_item(p, cx.icons, ir, s, &label, self.src == src, &th);
                self.side.push((ir, src));
                y += rh;
            }
        }
        let area = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h);
        self.view = area;
        let list = self.photos(cx.fs);
        let old = p.clip_to(area);
        self.cells.clear();
        let gap = 4;
        let cols = ((area.w - 24) / (self.cell + gap)).max(1);
        let cw = (area.w - 24 - (cols - 1) * gap) / cols;
        let mut y = area.y + 12 - self.scroll;
        let mut i = 0;
        let mut last_month = u32::MAX;
        let mut col = 0;
        while i < list.len() {
            let id = list[i];
            let (_, m, yy, _, _) = date_of(cx.fs.node(id).mtime);
            let key = yy * 12 + m;
            if key != last_month {
                if col != 0 {
                    y += cw + gap;
                    col = 0;
                }
                y += 6;
                let label = format!("{} {}", MONTHS_LONG[m as usize], yy);
                p.text_b(area.x + 14, y, th.fs_title, &label, th.text);
                y += th.fs_title + 14;
                last_month = key;
            }
            let cell = Rect::new(area.x + 12 + col * (cw + gap), y, cw, cw);
            if cell.b() > area.y && cell.y < area.b() {
                let (aw, ah) = aspect(cx.fs, id);
                let d = p.dev(cell);
                // Riempimento quadrato: ritaglio centrale della foto.
                let (bw, bh) = if aw > ah { (d.w * aw / ah, d.h) } else { (d.w, d.h * ah / aw) };
                let b = cx.thumbs.get(cx.fs, id, bw.max(1), bh.max(1)).clone();
                let oc = p.clip_to(cell);
                let off = Rect::new(cell.x - p.logical((bw - d.w) / 2), cell.y - p.logical((bh - d.h) / 2), p.logical(bw), p.logical(bh));
                p.image(&b, off, 0);
                p.restore(oc);
                let n = cx.fs.node(id);
                if n.fav {
                    draw_sym(p, cx.icons, Sym::HeartFull, Rect::new(cell.x + 6, cell.b() - 20, 14, 14), rgb(0xFFFFFF));
                }
                if let Kind::Video { secs, .. } = n.kind {
                    // velo in fondo alla cella, icona della pellicola e durata (come Foto di Apple)
                    let oc = p.clip_to(cell);
                    p.rrect_grad(Rect::new(cell.x, cell.b() - 24, cell.w, 24), 0, rgba(0, 0), rgba(0, 110));
                    p.restore(oc);
                    let s = format!("{}:{:02}", secs / 60, secs % 60);
                    let sw = p.text_w_ex(th.fs_small, &s, crate::text::Face::Ui, Weight::Medium);
                    let ty = cell.b() - th.fs_small - 8;
                    p.text_ex(cell.r() - sw - 6, ty, th.fs_small, &s, rgb(0xFFFFFF), crate::text::Face::Ui, Weight::Medium);
                    let k = th.fs_small;
                    draw_sym(p, cx.icons, Sym::Film, Rect::new(cell.r() - sw - 10 - k, ty + 1, k, k), rgb(0xFFFFFF));
                }
            }
            self.cells.push((id, cell));
            col += 1;
            if col == cols {
                col = 0;
                y += cw + gap;
            }
            i += 1;
        }
        if col != 0 {
            y += cw + gap;
        }
        self.content_h = y + self.scroll - area.y + 12;
        if list.is_empty() {
            p.text_center(area, th.fs_title, "Nessuna foto", th.text3, Weight::Medium);
        }
        ui::scrollbar(p, area.inset(2), self.content_h, area.h, self.scroll, &th);
        p.restore(old);
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        if let Some(_id) = self.open {
            if let Some(&(r, k)) = self.sliders.iter().find(|(r, _)| r.inset(-4).contains(x, y)) {
                if k == 9 {
                    self.reset_adjust();
                } else if k > 20 {
                    self.edit_k = k - 20;
                } else {
                    self.drag_slider = Some(k);
                    let v = ui::slider_value(r, x) - 500;
                    match k {
                        1 => self.exposure = v,
                        2 => self.saturation = v,
                        _ => self.warmth = v,
                    }
                }
                return;
            }
            let v = self.view_rect_viewer();
            if x < v.x + 60 {
                self.step(cx.fs, -1);
            } else if x > v.r() - 60 && x < v.r() {
                self.step(cx.fs, 1);
            }
            return;
        }
        if let Some(&(_, s)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.src = s;
            self.scroll = 0;
            return;
        }
        if let Some(&(id, _)) = self.cells.iter().find(|(_, r)| r.contains(x, y)) {
            if clicks >= 2 {
                self.open = Some(id);
                self.rotate = 0;
                self.reset_adjust();
                self.prev_slide = None;
                cx.fs.touch_recent(id);
            }
        }
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, _y: i32) {
        if let Some(k) = self.drag_slider {
            if let Some(&(r, _)) = self.sliders.iter().find(|(_, kk)| *kk == k) {
                let v = ui::slider_value(r, x) - 500;
                match k {
                    1 => self.exposure = v,
                    2 => self.saturation = v,
                    _ => self.warmth = v,
                }
            }
        }
    }

    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.drag_slider = None;
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 20).clamp(0, max);
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Esc if self.open.is_some() => {
                if self.slideshow.is_some() {
                    self.slideshow = None;
                } else {
                    self.open = None;
                }
            }
            Key::Left if self.open.is_some() => self.step(cx.fs, -1),
            Key::Right | Key::Char(' ') if self.open.is_some() => self.step(cx.fs, 1),
            Key::Char('r') if m.cmd() => self.rotate = (self.rotate + 3) % 4,
            Key::Char('e') if m.cmd() && self.open.is_some() => self.edit_in_lumen(cx),
            Key::Char('.') => {
                if let Some(o) = self.open {
                    let f = cx.fs.node(o).fav;
                    cx.fs.node_mut(o).fav = !f;
                }
            }
            Key::Char('+') if m.cmd() => self.cell = (self.cell + 30).min(240),
            Key::Char('-') if m.cmd() => self.cell = (self.cell - 30).max(60),
            _ => return false,
        }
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
        busy
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![
            ("Immagine", vec![MenuItem::new("Ruota a sinistra", "Cmd R", 400), MenuItem::new("Preferito", ".", 401), MenuItem::new("Regola", "", 402).on(self.editing), MenuItem::new("Presentazione", "", 403), MenuItem::new("Modifica in Lumen", "Cmd E", 404).enabled(self.open.is_some())]),
            ("Vista", vec![MenuItem::new("Ingrandisci miniature", "Cmd +", 410), MenuItem::new("Riduci miniature", "Cmd -", 411), MenuItem::new("Informazioni", "", 412).on(self.info)]),
        ]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            400 => self.rotate = (self.rotate + 3) % 4,
            401 => {
                if let Some(o) = self.open {
                    let f = cx.fs.node(o).fav;
                    cx.fs.node_mut(o).fav = !f;
                }
            }
            402 => self.editing = !self.editing,
            403 => {
                if self.open.is_none() {
                    self.open = self.photos(cx.fs).first().copied();
                }
                self.slideshow = Some(cx.now_ms);
            }
            404 => self.edit_in_lumen(cx),
            410 => self.cell = (self.cell + 30).min(240),
            411 => self.cell = (self.cell - 30).max(60),
            412 => self.info = !self.info,
            _ => {}
        }
    }
}

impl Photos {
    fn view_rect_viewer(&self) -> Rect {
        // La griglia non è visibile nel visore: usa l'ultima area disegnata come riferimento.
        self.view
    }

    /// «Modifica»: la foto aperta passa a Lumen.
    fn edit_in_lumen(&self, cx: &mut Ctx) {
        if let Some(o) = self.open {
            cx.reqs.push(Req::OpenWith(AppKind::Lumen, o));
        }
    }

    /// Per i test: apre una foto nel visore.
    pub fn show(&mut self, id: Id) {
        self.open = Some(id);
    }
}
