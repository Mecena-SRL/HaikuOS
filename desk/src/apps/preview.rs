//! Anteprima: visualizzatore di immagini e documenti. Zoom (Cmd +/-, rotella), adatta alla
//! finestra, scorrimento a trascinamento, rotazione, miniature laterali della stessa cartella.
use crate::app::*;
use crate::fs::{human_size, Fs, Id, Kind};
use crate::geom::*;
use crate::icons::{draw_app, draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::ui;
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
    tool: Vec<(Rect, u8)>,
    pub thumbs: bool,
}

impl Preview {
    pub fn new(_fs: &Fs, file: Option<Id>) -> Preview {
        Preview { file, zoom: 0, rot: 0, pan: (0, 0), grab: None, strip: Vec::new(), tool: Vec::new(), thumbs: true }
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
    fn sidebar(&self) -> i32 {
        0
    }

    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let th = *cx.th;
        self.tool.clear();
        let t = self.title(cx.fs);
        let b = (th.title_h * 6 / 10).max(14);
        let y = r.y + (r.h - b) / 2;
        let x = r.x + 8;
        let br = Rect::new(x, y, b, b);
        ui::icon_button(p, cx.icons, br, Sym::Columns, self.thumbs, &th);
        self.tool.push((br, 5));
        p.text_fit(x + b + 10, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, &t, th.text, r.w / 3, Weight::Bold);
        let mut rx = r.r() - 10;
        for (s, id) in [(Sym::Share, 4u8), (Sym::Rotate, 3), (Sym::Plus, 1), (Sym::Minus, 2)] {
            rx -= b + 4;
            let br = Rect::new(rx, y, b, b);
            ui::icon_button(p, cx.icons, br, s, false, &th);
            self.tool.push((br, id));
        }
        let z = if self.zoom == 0 { "Adatta".into() } else { format!("{}%", self.zoom) };
        let zw = p.text_w(th.fs_small, &z);
        p.text(rx - zw - 10, r.y + (r.h - th.fs_small * 5 / 4) / 2, th.fs_small, &z, th.text2);
    }

    fn toolbar_down(&mut self, cx: &mut Ctx, x: i32, y: i32) -> bool {
        let Some(&(_, id)) = self.tool.iter().find(|(r, _)| r.contains(x, y)) else { return false };
        match id {
            1 => self.zoom = if self.zoom == 0 { 150 } else { (self.zoom * 3 / 2).min(800) },
            2 => self.zoom = if self.zoom <= 50 { 0 } else { self.zoom * 2 / 3 },
            3 => self.rot = (self.rot + 3) % 4,
            4 => {
                if let Some(f) = self.file {
                    cx.reqs.push(Req::OpenWith(AppKind::Files, cx.fs.node(f).parent));
                }
            }
            5 => self.thumbs = !self.thumbs,
            _ => {}
        }
        true
    }

    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        p.fill(r, if th.dark { rgb(0x1A1A1C) } else { rgb(0xE9E9EC) });
        let sib = self.siblings(cx.fs);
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
            p.text_center(main, th.fs_title, "Nessun documento", th.text3, Weight::Medium);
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
                draw_app(p, cx.icons, file_icon(&n.kind, &n.name), Rect::new(main.cx() - k / 2, main.cy() - k, k, k));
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
        if let Some((sx, sy, px, py)) = self.grab {
            if self.zoom > 0 {
                self.pan = (px + x - sx, py + y - sy);
            }
        }
    }

    fn up(&mut self, cx: &mut Ctx, x: i32, y: i32) {
        if let Some((sx, sy, _, _)) = self.grab.take() {
            if (x - sx).abs() < 4 && (y - sy).abs() < 4 && self.zoom == 0 {
                // Clic ai lati: foto precedente o successiva.
                let _ = (sx, sy);
            }
        }
        let _ = cx;
    }

    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let z = if self.zoom == 0 { 100 } else { self.zoom };
        self.zoom = (z + d * 10).clamp(25, 800);
    }

    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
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
        alloc::vec![(
            "Vista",
            alloc::vec![
                MenuItem::new("Adatta alla finestra", "Ctrl 0", 600),
                MenuItem::new("Zoom avanti", "Ctrl +", 601),
                MenuItem::new("Zoom indietro", "Ctrl -", 602),
                MenuItem::new("Ruota a sinistra", "Ctrl R", 603),
                MenuItem::new("Miniature", "", 604).on(self.thumbs),
            ]
        )]
    }

    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        match id {
            600 => {
                self.zoom = 0;
                self.pan = (0, 0);
            }
            601 => self.zoom = if self.zoom == 0 { 150 } else { (self.zoom * 3 / 2).min(800) },
            602 => self.zoom = if self.zoom <= 50 { 0 } else { self.zoom * 2 / 3 },
            603 => self.rot = (self.rot + 3) % 4,
            604 => self.thumbs = !self.thumbs,
            _ => {}
        }
    }
}

fn rot(b: &crate::paint::Bitmap, q: u8) -> crate::paint::Bitmap {
    let (w, h) = (b.w, b.h);
    let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let mut o = crate::paint::Bitmap::new(nw, nh, 0);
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
