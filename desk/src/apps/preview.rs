//! Anteprima: visualizzatore di immagini e documenti. Zoom (Ctrl +/-, rotella), adatta alla
//! finestra, scorrimento a trascinamento, rotazione, miniature laterali della stessa cartella.
//! Niente barra propria: ruota e zoom stanno nella zona libera dell'intestazione, lo zoom e la
//! posizione nella riga in fondo. I documenti si leggono a pagine come in Okular (`pagine.rs`).
use crate::app::*;
use crate::fs::{human_size, Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, AppIcon, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub struct Preview {
    pub file: Option<Id>,
    /// Zoom in percento; 0 = adatta.
    pub zoom: i32,
    pub rot: u8,
    pan: (i32, i32),
    grab: Option<(i32, i32, i32, i32)>,
    strip: Vec<(Id, Rect)>,
    pub thumbs: bool,
    /// Riga in fondo: zoom e posizione nella cartella.
    stat: String,
    /// Documento a pagine (PDF, Carta, Word, ODT, testo); None per le immagini.
    pub doc: Option<super::pagine::Doc>,
}

impl Preview {
    pub fn new(fs: &Fs, file: Option<Id>) -> Preview {
        let doc = file.and_then(|f| super::pagine::Doc::load(fs, f));
        Preview { file, zoom: 0, rot: 0, pan: (0, 0), grab: None, strip: Vec::new(), thumbs: true, stat: String::new(), doc }
    }

    fn siblings(&self, fs: &Fs) -> Vec<Id> {
        match self.file {
            Some(f) if fs.exists(f) => fs.sorted(fs.node(f).parent, crate::fs::Sort::Name, false).into_iter().filter(|&i| matches!(fs.node(i).kind, Kind::Image { .. })).collect(),
            _ => Vec::new(),
        }
    }

    fn step(&mut self, fs: &Fs, d: i32) {
        let s = self.siblings(fs);
        if let Some(i) = self.file.and_then(|f| s.iter().position(|&x| x == f)) {
            let n = s.len() as i32;
            self.file = Some(s[((i as i32 + d).rem_euclid(n)) as usize]);
            self.zoom = 0;
            self.pan = (0, 0);
            self.rot = 0;
        }
    }
}

impl App for Preview {
    fn kind(&self) -> AppKind {
        AppKind::Preview
    }
    fn title(&self, fs: &Fs) -> String {
        self.file.filter(|&f| fs.exists(f)).map(|f| fs.node(f).name.clone()).unwrap_or_else(|| "Anteprima".into())
    }
    fn size(&self) -> (i32, i32) {
        (860, 600)
    }

    fn typing(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.find.is_some())
    }

    /// F9 è la barra laterale (il pannello di Okular), come in tutto il sistema.
    fn claims(&self, k: Key, _m: Mods) -> bool {
        self.doc.is_some() && k == Key::F(9)
    }

    /// Il pannello di Okular è la barra laterale: il suo tasto lo mette il sistema accanto ai cerchi.
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [self.doc.as_ref().map(|d| (624, d.side.is_some())), None, None]
    }
    /// Nei documenti Cerca sta nella casella del titolo (Ctrl+F).
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.doc.as_ref().map(|d| d.cerca())
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.doc.as_mut()?.find.as_mut().map(|f| &mut f.text)
    }
    fn cerca_key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) {
        if let Some(d) = &mut self.doc {
            d.cerca_key(k, m);
        }
    }

    fn head(&self) -> Vec<MenuItem> {
        if let Some(d) = &self.doc {
            return d.head();
        }
        // Ruotare e ingrandire sono due gruppi: un filo fra loro.
        alloc::vec![MenuItem::new("Ruota a sinistra", "Ctrl R", 603).sym(Sym::Rotate), MenuItem::sep(), MenuItem::new("Zoom indietro", "Ctrl -", 602).sym(Sym::Minus), MenuItem::new("Zoom avanti", "Ctrl +", 601).sym(Sym::Plus)]
    }
    fn status(&self) -> Option<&str> {
        Some(self.doc.as_ref().map_or(&self.stat, |d| &d.stat))
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        if let Some(d) = self.doc.as_mut() {
            return d.draw(cx, p, r, focus);
        }
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x1A1A1C) } else { rgb(0xE9E9EC) });
        let sib = self.siblings(cx.fs);
        let z = if self.zoom == 0 { String::from(crate::lang::tr("Adatta")) } else { format!("{}%", self.zoom) };
        self.stat = match self.file.and_then(|f| sib.iter().position(|&x| x == f)) {
            Some(k) if sib.len() > 1 => format!("{} · {}/{}", z, k + 1, sib.len()),
            _ => z,
        };
        let (strip, main) = if self.thumbs && sib.len() > 1 && r.w > 400 { r.split_left(120) } else { (Rect::default(), r) };
        self.strip.clear();
        if !strip.is_empty() {
            p.fill(strip, th.window);
            p.fill(Rect::new(strip.r() - 1, strip.y, 1, strip.h), th.sep);
            let cur_i = self.file.and_then(|f| sib.iter().position(|&x| x == f)).unwrap_or(0) as i32;
            let tk = 88;
            let y0 = (strip.y + 12 - (cur_i * (tk + 26) - strip.h / 2 + tk).max(0)).min(strip.y + 12);
            for (i, &id) in sib.iter().enumerate() {
                let tr = Rect::new(strip.x + 16, y0 + i as i32 * (tk + 26), tk, tk * 3 / 4);
                if tr.y > strip.b() {
                    break;
                }
                if Some(id) == self.file {
                    p.rrect(tr.inset(-4), 6, th.accent);
                }
                let d = p.dev(tr);
                let b = cx.thumbs.get(cx.fs, id, d.w, d.h).clone();
                p.image(&b, tr, 3);
                self.strip.push((id, tr));
            }
        }
        let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) else {
            crate::ui::vuoto(p, cx.icons, main, Sym::Photo, "Nessun documento", "Apri una foto o un documento da File, o trascinalo qui.", None, &th);
            return;
        };
        let n = cx.fs.node(f).clone();
        match n.kind {
            Kind::Image { .. } | Kind::Video { .. } | Kind::Audio { .. } => {
                let (mut aw, mut ah) = if let Kind::Audio { .. } = n.kind { (1, 1) } else { aspect(cx.fs, f) };
                if self.rot % 2 == 1 {
                    core::mem::swap(&mut aw, &mut ah);
                }
                let area = main.inset(16);
                let fit = (area.w * 1024 / aw.max(1)).min(area.h * 1024 / ah.max(1));
                let k = if self.zoom == 0 { fit } else { fit * self.zoom / 100 };
                let (w, h) = (aw * k / 1024, ah * k / 1024);
                let ir = Rect::new(area.x + (area.w - w) / 2 + self.pan.0, area.y + (area.h - h) / 2 + self.pan.1, w, h);
                let vis = ir.intersect(&main);
                if !vis.is_empty() {
                    // Si genera solo la parte visibile se l'immagine è molto ingrandita.
                    let d = p.dev(ir);
                    let (bw, bh) = (d.w.min(2400), d.h.min(1600));
                    let (sw, sh) = if self.rot % 2 == 1 { (bh, bw) } else { (bw, bh) };
                    let mut b = cx.thumbs.get(cx.fs, f, sw.max(1), sh.max(1)).clone();
                    if self.rot != 0 {
                        b = rot(&b, self.rot);
                    }
                    p.shadow(ir, 0, 14, 4, rgba(0, 80));
                    p.image(&b, ir, 0);
                }
            }
            Kind::Text(ref t) | Kind::Code(ref t) => {
                let page = Rect::new(main.cx() - 300.min(main.w / 2 - 20), main.y + 20, 600.min(main.w - 40), main.h - 40);
                p.shadow(page, 2, 12, 3, rgba(0, 60));
                p.fill(page, rgb(0xFFFFFF));
                let oc = p.clip_to(page.inset(24));
                let face = if matches!(n.kind, Kind::Code(_)) { Face::Mono } else { Face::Ui };
                for (i, l) in t.lines().enumerate() {
                    p.text_ex(page.x + 28, page.y + 28 + i as i32 * (th.fs + 7), th.fs, l, rgb(0x102139), face, Weight::Regular);
                }
                p.restore(oc);
            }
            _ => {
                let k = 128.min(main.h / 2);
                draw_app(p, cx.icons, self.file.map_or(AppIcon::Doc, |f| icona_di(cx.fs, f)), Rect::new(main.cx() - k / 2, main.cy() - k, k, k));
                p.text_center(Rect::new(main.x, main.cy() + 10, main.w, th.fs + 8), th.fs_title, &n.name, th.text, Weight::Bold);
                let s = format!("{} — {}", n.type_name(), human_size(n.size));
                p.text_center(Rect::new(main.x, main.cy() + 36, main.w, th.fs + 8), th.fs, &s, th.text2, Weight::Regular);
                p.text_center(Rect::new(main.x, main.cy() + 60, main.w, th.fs + 8), th.fs_small, "Il formato non ha ancora un visualizzatore", th.text3, Weight::Regular);
            }
        }
        if sib.len() > 1 {
            for (s, x) in [(Sym::Back, main.x + 12), (Sym::Forward, main.r() - 40)] {
                let br = Rect::new(x, main.cy() - 14, 28, 28);
                p.circle(br.cx(), br.cy(), 14, rgba(0, 70));
                draw_sym(p, cx.icons, s, br.inset(8), rgb(0xFFFFFF));
            }
        }
    }

    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8, _m: Mods) {
        if let Some(d) = self.doc.as_mut() {
            return d.down(x, y);
        }
        if let Some(&(id, _)) = self.strip.iter().find(|(_, r)| r.contains(x, y)) {
            self.file = Some(id);
            self.zoom = 0;
            self.pan = (0, 0);
            return;
        }
        if clicks >= 2 {
            self.zoom = if self.zoom == 0 { 200 } else { 0 };
            self.pan = (0, 0);
            return;
        }
        let _ = cx;
        self.grab = Some((x, y, self.pan.0, self.pan.1));
    }

    fn drag(&mut self, _cx: &mut Ctx, x: i32, y: i32) {
        if let Some(d) = self.doc.as_mut() {
            return d.drag(x, y);
        }
        if let Some((sx, sy, px, py)) = self.grab {
            if self.zoom > 0 {
                self.pan = (px + x - sx, py + y - sy);
            }
        }
    }

    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if let Some(d) = self.doc.as_mut() {
            return d.up();
        }
        if let Some((sx, sy, _, _)) = self.grab.take() {
            if (x - sx).abs() < 4 && (y - sy).abs() < 4 && self.zoom == 0 {
                // Clic ai lati: foto precedente o successiva.
                let _ = (sx, sy);
            }
        }
        let _ = cx;
    }

    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if let Some(doc) = self.doc.as_mut() {
            return doc.wheel(x, y, d);
        }
        let z = if self.zoom == 0 { 100 } else { self.zoom };
        self.zoom = (z + d * 10).clamp(25, 800);
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if let Some(d) = self.doc.as_mut() {
            return d.key(cx, k, m);
        }
        match k {
            Key::Char('+') if m.cmd() => self.zoom = if self.zoom == 0 { 150 } else { (self.zoom * 3 / 2).min(800) },
            Key::Char('-') if m.cmd() => self.zoom = if self.zoom <= 50 { 0 } else { self.zoom * 2 / 3 },
            Key::Char('0') if m.cmd() => {
                self.zoom = 0;
                self.pan = (0, 0);
            }
            Key::Char('r') if m.cmd() => self.rot = (self.rot + 3) % 4,
            Key::Left | Key::Up => self.step(cx.fs, -1),
            Key::Right | Key::Down => self.step(cx.fs, 1),
            Key::Char(' ') | Key::Esc => cx.reqs.push(Req::CloseMe),
            _ => return false,
        }
        true
    }

    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        if let Some(d) = &self.doc {
            return d.menus();
        }
        alloc::vec![(
            "Vista",
            alloc::vec![
                MenuItem::new("Adatta alla finestra", "Ctrl 0", 600),
                MenuItem::new("Zoom avanti", "Ctrl +", 601),
                MenuItem::new("Zoom indietro", "Ctrl -", 602),
                MenuItem::new("Ruota a sinistra", "Ctrl R", 603),
                MenuItem::new("Miniature", "", 604).on(self.thumbs),
                MenuItem::new("Mostra nella cartella", "", 605).enabled(self.file.is_some()),
            ]
        )]
    }

    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if self.doc.as_mut().is_some_and(|d| d.menu(cx, id)) {
            return;
        }
        match id {
            600 => {
                self.zoom = 0;
                self.pan = (0, 0);
            }
            601 => self.zoom = if self.zoom == 0 { 150 } else { (self.zoom * 3 / 2).min(800) },
            602 => self.zoom = if self.zoom <= 50 { 0 } else { self.zoom * 2 / 3 },
            603 => self.rot = (self.rot + 3) % 4,
            604 => self.thumbs = !self.thumbs,
            605 => {
                if let Some(f) = self.file.filter(|&f| cx.fs.exists(f)) {
                    cx.reqs.push(Req::OpenWith(AppKind::Files, cx.fs.node(f).parent));
                }
            }
            _ => {}
        }
    }
}

fn rot(b: &crate::paint::Bitmap, q: u8) -> crate::paint::Bitmap {
    let (w, h) = (b.w, b.h);
    let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let mut o = crate::paint::Bitmap::new(nw, nh, 0);
    let px = &mut o.px[..];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match q % 4 {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => (x, y),
            };
            px[(ny * nw + nx) as usize] = b.px[(y * w + x) as usize];
        }
    }
    o
}
