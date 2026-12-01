//! Impostazioni di sistema: le scelte del configuratore diventano controlli che cambiano la
//! scrivania a caldo (aspetto, accento, dock, finestre, scrivanie, testo). L'ultimo pannello
//! mostra le 104 risposte del configuratore incorporate nel sistema.
use crate::app::*;
use crate::config::{ButtonStyle, DockHide, DockPos, Mode, TitleAlign, Wallpaper, ACCENTS, QUESTIONS};
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Appearance,
    Dock,
    Windows,
    Spaces,
    Display,
    Configurator,
}

const PANES: [(Pane, Sym, &str, u32); 6] = [
    (Pane::Appearance, Sym::Brush, "Aspetto", 0x0A84FF),
    (Pane::Dock, Sym::Dock, "Scrivania e Dock", 0x5E5CE6),
    (Pane::Windows, Sym::Window, "Finestre", 0x30B0C7),
    (Pane::Spaces, Sym::Spaces, "Scrivanie virtuali", 0x34C759),
    (Pane::Display, Sym::Display, "Schermo e testo", 0xFF9F0A),
    (Pane::Configurator, Sym::Sliders, "Configuratore", 0x8E8E93),
];

pub struct Settings {
    pub pane: Pane,
    side: Vec<(Rect, Pane)>,
    hits: Vec<(Rect, u16)>,
    sliders: Vec<(Rect, u16)>,
    drag: Option<u16>,
    scroll: i32,
    view: Rect,
    content_h: i32,
}

impl Settings {
    pub fn new() -> Settings {
        Settings { pane: Pane::Appearance, side: Vec::new(), hits: Vec::new(), sliders: Vec::new(), drag: None, scroll: 0, view: Rect::default(), content_h: 0 }
    }

    /// Applica un controllo (id) alla configurazione.
    fn apply(&mut self, cx: &mut Ctx, id: u16) {
        let c = &mut *cx.cfg;
        match id {
            1 => c.mode = Mode::Light,
            2 => c.mode = Mode::Dark,
            3 => c.mode = Mode::Auto,
            10..=17 => c.accent = (id - 10) as usize,
            20 => c.blur = !c.blur,
            30 => c.dock = DockPos::Floating,
            31 => c.dock = DockPos::Bottom,
            32 => c.dock = DockPos::Left,
            33 => c.dock = DockPos::Top,
            34 => c.magnify = if c.magnify > 100 { 100 } else { 150 },
            35 => c.dock_hide = if c.dock_hide == DockHide::Auto { DockHide::Fullscreen } else { DockHide::Auto },
            36 => c.desktop_icons = !c.desktop_icons,
            37 => c.wallpaper = Wallpaper::Dynamic,
            38 => c.wallpaper = Wallpaper::Single,
            39 => c.wallpaper = Wallpaper::Solid,
            40 => c.buttons_left = true,
            41 => c.buttons_left = false,
            42 => c.buttons = ButtonStyle::Lights,
            43 => c.buttons = ButtonStyle::Flat,
            44 => c.title = TitleAlign::Toolbar,
            45 => c.title = TitleAlign::Center,
            46 => c.title = TitleAlign::Left,
            47 => c.anim_ms = if c.anim_ms > 0 { 0 } else { 260 },
            48 => c.spring = !c.spring,
            49 => c.tiling = !c.tiling,
            50 => c.hover_symbols = !c.hover_symbols,
            51 => c.buttons = ButtonStyle::Boxed,
            29 => c.dock = DockPos::Panel,
            90..=93 => c.preset((id - 90) as u8),
            60 => c.spaces = (c.spaces + 1).min(9),
            61 => c.spaces = c.spaces.saturating_sub(1).max(1),
            _ => return,
        }
        cx.reqs.push(Req::Restyle);
    }

    fn slider_set(&mut self, cx: &mut Ctx, id: u16, v: i32) {
        let c = &mut *cx.cfg;
        match id {
            100 => c.radius_u = 1 + v * 4 / 1000,
            101 => c.dock_size = 32 + v * 48 / 1000,
            102 => c.text_pct = 100 + v * 100 / 1000,
            _ => return,
        }
        cx.reqs.push(Req::Restyle);
    }

    fn row(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, label: &str, sub: &str) -> Rect {
        let th = cx.th;
        if sub.is_empty() {
            p.text(r.x + 14, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, label, th.text);
        } else {
            p.text(r.x + 14, r.y + 6, th.fs, label, th.text);
            p.text(r.x + 14, r.y + 8 + th.fs + 2, th.fs_small, sub, th.text2);
        }
        Rect::new(r.r() - 220, r.y, 206, r.h)
    }

    fn choice(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, opts: &[(&str, u16, bool)]) {
        let th = *cx.th;
        let n = opts.len() as i32;
        let seg = Rect::new(r.x, r.y + (r.h - 26) / 2, r.w, 26);
        p.rrect(seg, 7, th.sel_soft);
        for (i, (label, id, on)) in opts.iter().enumerate() {
            let sr = ui::seg_rect(seg, n as usize, i);
            if *on {
                p.shadow(sr.inset(2), 5, 3, 1, rgba(0, 40));
                p.rrect(sr.inset(2), 5, if th.dark { rgb(0x5A5A5E) } else { rgb(0xFFFFFF) });
            }
            p.text_center(sr, th.fs_small, label, th.text, if *on { Weight::Medium } else { Weight::Regular });
            self.hits.push((sr, *id));
        }
    }

    fn toggle_at(&mut self, p: &mut Painter, cx: &mut Ctx, r: Rect, on: bool, id: u16) {
        let tr = Rect::new(r.r() - 40, r.y, 40, r.h);
        ui::toggle(p, tr, on, cx.th);
        self.hits.push((tr, id));
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Settings {
    fn kind(&self) -> AppKind {
        AppKind::Settings
    }
    fn title(&self, _fs: &Fs) -> String {
        PANES.iter().find(|p| p.0 == self.pane).map(|p| p.2).unwrap_or("Impostazioni").into()
    }
    fn size(&self) -> (i32, i32) {
        (780, 560)
    }
    fn min_size(&self) -> (i32, i32) {
        (420, 320)
    }
    fn sidebar(&self) -> i32 {
        210
    }
    fn has_toolbar(&self) -> bool {
        true
    }
    fn toolbar(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        let t = self.title(cx.fs);
        p.text_b(r.x + 14, r.y + (r.h - cx.th.fs_title * 5 / 4) / 2, cx.th.fs_title, &t, cx.th.text);
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let sb = if r.w < 520 { 0 } else { 210 };
        self.side.clear();
        self.hits.clear();
        self.sliders.clear();
        if sb > 0 {
            let mut y = r.y + 6;
            // Utente in cima.
            p.circle(r.x + 30, y + 18, 16, th.sel_soft);
            draw_sym(p, cx.icons, Sym::User, Rect::new(r.x + 20, y + 8, 20, 20), th.text2);
            p.text_m(r.x + 54, y + 6, th.fs, "utente", th.text);
            p.text(r.x + 54, y + 8 + th.fs, th.fs_small, "Amministratore", th.text2);
            y += 50;
            for (pn, s, label, col) in PANES {
                let ir = Rect::new(r.x + 8, y, sb - 16, th.row_h + 2);
                if self.pane == pn {
                    p.rrect(ir, 6, th.accent);
                }
                let k = th.row_h - 6;
                let ib = Rect::new(ir.x + 6, ir.y + (ir.h - k) / 2, k, k);
                p.rrect(ib, 5, rgb(col));
                draw_sym(p, cx.icons, s, ib.inset(k / 5), rgb(0xFFFFFF));
                p.text_fit(ib.r() + 8, ir.y + (ir.h - th.fs * 5 / 4) / 2, th.fs, label, if self.pane == pn { rgb(0xFFFFFF) } else { th.text }, ir.w - k - 20, Weight::Regular);
                self.side.push((ir, pn));
                y += th.row_h + 4;
            }
        }
        let area = Rect::new(r.x + sb + 1, r.y, r.w - sb - 1, r.h).inset_xy(20, 8);
        self.view = area;
        let old = p.clip_to(Rect::new(area.x - 20, area.y - 8, area.w + 40, area.h + 16));
        let mut y = area.y + 6 - self.scroll;
        let rh = th.row_h + 18;
        let cfg = *cx.cfg;
        macro_rules! group {
            ($n:expr) => {{
                let g = Rect::new(area.x, y, area.w, rh * $n);
                ui::group(p, g, &th);
                for k in 1..$n {
                    p.fill(Rect::new(g.x + 14, g.y + k * rh, g.w - 28, 1), th.sep);
                }
                let gy = y;
                y += rh * $n + 18;
                gy
            }};
        }
        match self.pane {
            Pane::Appearance => {
                // Anteprime chiaro / scuro / automatico.
                let pw = ((area.w - 40) / 3).min(150);
                for (i, (label, id, on)) in [("Chiaro", 1u16, cfg.mode == Mode::Light), ("Scuro", 2, cfg.mode == Mode::Dark), ("Automatico", 3, cfg.mode == Mode::Auto)].iter().enumerate() {
                    let pr = Rect::new(area.x + i as i32 * (pw + 20), y, pw, pw * 2 / 3);
                    let (bg, fg) = match i {
                        0 => (rgb(0xE8EBF0), rgb(0xFFFFFF)),
                        1 => (rgb(0x1E2430), rgb(0x2C2C2E)),
                        _ => (rgb(0x8A95A8), rgb(0xE5E5EA)),
                    };
                    p.rrect(pr, 8, bg);
                    if i == 2 {
                        let half = Rect::new(pr.x + pr.w / 2, pr.y, pr.w / 2, pr.h);
                        let oc = p.clip_to(half);
                        p.rrect(pr, 8, rgb(0x1E2430));
                        p.restore(oc);
                    }
                    p.rrect(Rect::new(pr.x + 12, pr.y + 12, pr.w - 24, pr.h - 24), 5, fg);
                    p.rrect(Rect::new(pr.x + 12, pr.y + 12, pr.w - 24, 8), 3, rgb(cfg.accent_rgb()));
                    if *on {
                        p.stroke(pr.inset(-3), 10, 3, th.accent);
                    }
                    p.text_center(Rect::new(pr.x, pr.b() + 4, pr.w, th.fs + 8), th.fs_small, label, th.text, Weight::Medium);
                    self.hits.push((pr, *id));
                }
                y += pw * 2 / 3 + th.fs + 24;
                let g = group!(1);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Disposizione", "Barra, pannello, finestre e panoramica");
                let k = cfg.dock == DockPos::Panel && cfg.status_pill && !cfg.global_menu;
                self.choice(p, cx, Rect::new(c.x - 150, c.y, c.w + 150, c.h), &[("HaikuOS", 90, k), ("macOS", 91, cfg.global_menu), ("GNOME", 92, cfg.dock == DockPos::Floating && !cfg.global_menu), ("KDE", 93, cfg.buttons == ButtonStyle::Boxed)]);
                let g = group!(3);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Colore d'accento", "");
                let n = ACCENTS.len() as i32;
                for (i, (col, _)) in ACCENTS.iter().enumerate() {
                    let cx2 = c.x + 10 + i as i32 * (c.w - 10) / n;
                    let cr = Rect::new(cx2, c.cy() - 9, 18, 18);
                    p.circle(cr.cx(), cr.cy(), 9, rgb(*col));
                    if cfg.accent == i {
                        p.circle(cr.cx(), cr.cy(), 3, rgb(0xFFFFFF));
                    }
                    self.hits.push((cr.inset(-2), 10 + i as u16));
                }
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Raggio degli angoli", "Finestre e pannelli");
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.radius_u - 1) * 1000 / 4, &th);
                self.sliders.push((sr, 100));
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Materiale sfocato", "Barra, dock, menu e pannelli");
                self.toggle_at(p, cx, c, cfg.blur, 20);
            }
            Pane::Dock => {
                let g = group!(5);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Posizione del dock", "");
                self.choice(p, cx, Rect::new(c.x - 120, c.y, c.w + 120, c.h), &[("Pannello", 29, cfg.dock == DockPos::Panel), ("Dock", 30, cfg.dock == DockPos::Floating), ("In basso", 31, cfg.dock == DockPos::Bottom), ("Sinistra", 32, cfg.dock == DockPos::Left)]);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Dimensione", "");
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.dock_size - 32) * 1000 / 48, &th);
                self.sliders.push((sr, 101));
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Ingrandimento", "Le icone crescono sotto il puntatore");
                self.toggle_at(p, cx, c, cfg.magnify > 100, 34);
                let c = self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Nascondi automaticamente", "Appare avvicinando il puntatore al bordo");
                self.toggle_at(p, cx, c, cfg.dock_hide == DockHide::Auto, 35);
                let c = self.row(p, cx, Rect::new(area.x, g + 4 * rh, area.w, rh), "Icone sulla scrivania", "");
                self.toggle_at(p, cx, c, cfg.desktop_icons, 36);
                let g = group!(1);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Sfondo", "");
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("Dinamico", 37, cfg.wallpaper == Wallpaper::Dynamic), ("Tramonto", 38, cfg.wallpaper == Wallpaper::Single), ("Tinta", 39, cfg.wallpaper == Wallpaper::Solid)]);
            }
            Pane::Windows => {
                let g = group!(7);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Pulsanti della finestra", "");
                self.choice(p, cx, c, &[("A sinistra", 40, cfg.buttons_left), ("A destra", 41, !cfg.buttons_left)]);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Stile dei pulsanti", "");
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("Simboli", 43, cfg.buttons == ButtonStyle::Flat), ("Riquadri", 51, cfg.buttons == ButtonStyle::Boxed), ("Semafori", 42, cfg.buttons == ButtonStyle::Lights)]);
                let c = self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Titolo", "");
                self.choice(p, cx, Rect::new(c.x - 60, c.y, c.w + 60, c.h), &[("Nella barra", 44, cfg.title == TitleAlign::Toolbar), ("Centrato", 45, cfg.title == TitleAlign::Center), ("A sinistra", 46, cfg.title == TitleAlign::Left)]);
                let c = self.row(p, cx, Rect::new(area.x, g + 3 * rh, area.w, rh), "Animazioni", "Apertura dal dock, chiusura, scrivanie");
                self.toggle_at(p, cx, c, cfg.anim_ms > 0, 47);
                let c = self.row(p, cx, Rect::new(area.x, g + 4 * rh, area.w, rh), "Movimento a molla", "Leggero rimbalzo alla fine");
                self.toggle_at(p, cx, c, cfg.spring, 48);
                let c = self.row(p, cx, Rect::new(area.x, g + 5 * rh, area.w, rh), "Affianca trascinando ai bordi", "Metà sinistra, destra o tutto lo schermo");
                self.toggle_at(p, cx, c, cfg.tiling, 49);
                let c = self.row(p, cx, Rect::new(area.x, g + 6 * rh, area.w, rh), "Simboli sui pulsanti", "Al passaggio del puntatore");
                self.toggle_at(p, cx, c, cfg.hover_symbols, 50);
            }
            Pane::Spaces => {
                let g = group!(2);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Numero di scrivanie", &format!("{} scrivanie", cfg.spaces));
                let b1 = Rect::new(c.r() - 70, c.cy() - 13, 32, 26);
                let b2 = Rect::new(c.r() - 32, c.cy() - 13, 32, 26);
                ui::button(p, b1, "−", false, &th);
                ui::button(p, b2, "+", false, &th);
                self.hits.push((b1, 61));
                self.hits.push((b2, 60));
                self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Scorciatoie", "Ctrl+←/→ cambia, Ctrl+1…9 salta, F3 Mission Control");
            }
            Pane::Display => {
                let g = group!(3);
                let c = self.row(p, cx, Rect::new(area.x, g, area.w, rh), "Risoluzione", "");
                let s = format!("{} × {} punti", cx.screen.0, cx.screen.1);
                let sw = p.text_w(th.fs, &s);
                p.text(c.r() - sw, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, &s, th.text2);
                let c = self.row(p, cx, Rect::new(area.x, g + rh, area.w, rh), "Dimensione del testo", &format!("{}%", cfg.text_pct));
                let sr = Rect::new(c.x + 10, c.y, c.w - 10, c.h);
                ui::slider(p, sr, (cfg.text_pct - 100) * 10, &th);
                self.sliders.push((sr, 102));
                self.row(p, cx, Rect::new(area.x, g + 2 * rh, area.w, rh), "Accelerazione grafica", "Compositore software con cache; GPU non ancora supportata");
            }
            Pane::Configurator => {
                p.text(area.x, y, th.fs_small, "Scelte del configuratore incorporate (design/configurator/defaults.json)", th.text2);
                y += th.fs + 12;
                let mut cat = "";
                for (_, c, q, a) in QUESTIONS.iter() {
                    if *c != cat {
                        cat = c;
                        y += 6;
                        p.text_b(area.x, y, th.fs, c, th.text);
                        y += th.fs + 8;
                    }
                    if y > area.y - 40 && y < area.b() + 20 {
                        p.text_fit(area.x + 8, y, th.fs_small, q, th.text2, area.w * 55 / 100, Weight::Regular);
                        p.text_fit(area.x + area.w * 58 / 100, y, th.fs_small, a, th.text, area.w * 42 / 100, Weight::Medium);
                    }
                    y += th.fs_small + 8;
                }
            }
        }
        self.content_h = y + self.scroll - area.y + 20;
        ui::scrollbar(p, area.inset_xy(-14, 0), self.content_h, area.h, self.scroll, &th);
        p.restore(old);
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        if let Some(&(_, pn)) = self.side.iter().find(|(r, _)| r.contains(x, y)) {
            self.pane = pn;
            self.scroll = 0;
            return;
        }
        if let Some(&(r, id)) = self.sliders.iter().find(|(r, _)| r.inset(-4).contains(x, y)) {
            self.drag = Some(id);
            self.slider_set(cx, id, ui::slider_value(r, x));
            return;
        }
        if let Some(&(_, id)) = self.hits.iter().find(|(r, _)| r.contains(x, y)) {
            self.apply(cx, id);
        }
    }
    fn drag(&mut self, cx: &mut Ctx, x: i32, _y: i32) {
        if let Some(id) = self.drag {
            if let Some(&(r, _)) = self.sliders.iter().find(|(_, i)| *i == id) {
                self.slider_set(cx, id, ui::slider_value(r, x));
            }
        }
    }
    fn up(&mut self, _cx: &mut Ctx, _x: i32, _y: i32) {
        self.drag = None;
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        let max = (self.content_h - self.view.h).max(0);
        self.scroll = (self.scroll - d * 16).clamp(0, max);
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        let i = PANES.iter().position(|p| p.0 == self.pane).unwrap_or(0);
        match k {
            Key::Down => self.pane = PANES[(i + 1) % PANES.len()].0,
            Key::Up => self.pane = PANES[(i + PANES.len() - 1) % PANES.len()].0,
            _ => return false,
        }
        self.scroll = 0;
        true
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Vista", PANES.iter().enumerate().map(|(i, p)| MenuItem::new(p.2, "", 1000 + i as u16).on(p.0 == self.pane)).collect())]
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if (1000..1006).contains(&id) {
            self.pane = PANES[(id - 1000) as usize].0;
        }
    }
}

/// Per i test: apre un pannello.
pub fn open_pane(s: &mut Settings, p: Pane) {
    s.pane = p;
}
