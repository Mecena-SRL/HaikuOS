//! Caratteri: vista del gestore font. Elenco famiglie a sinistra, anteprima e comandi a destra.
//! Lo stato sta in `fonts::Library`; qui solo disegno e clic.
use crate::app::*;
use crate::apps::fonts::{Library, LibError};
use crate::fs::Fs;
use crate::geom::*;
use crate::input::Mods;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use alloc::format;
use alloc::string::String;

/// Famiglie di sistema (vedi `fonts/README.md`): nome e file vettoriale.
const SYSTEM: [&str; 13] = [
    "Inter", "Noto Sans", "Source Sans 3", "Noto Serif", "Source Serif 4",
    "JetBrains Mono", "Noto Sans Mono", "Source Code Pro", "Space Mono", "Atkinson Hyperlegible",
    "Courier Prime", "Comic Neue", "Caveat",
];

/// Faccia di disegno per nome di famiglia (le altre usano il font di sistema).
fn face_of(family: &str) -> Face {
    match family {
        "Courier Prime" => Face::Typewriter,
        "Comic Neue" => Face::Comic,
        "Caveat" => Face::Script,
        "Source Serif 4" => Face::Title,
        "JetBrains Mono" | "Noto Sans Mono" | "Source Code Pro" | "Space Mono" => Face::Mono,
        _ => Face::Ui,
    }
}
const ACTIONS: [&str; 5] = ["Attiva", "Di sistema", "Rimuovi", "A−", "A+"];
const ROW_H: i32 = 28;
const LIST_W: i32 = 180;
const BAR_H: i32 = 36;

pub struct FontsView {
    lib: Library,
    pub sel: usize,
    /// Prima riga visibile dell'elenco (scorrimento).
    top: usize,
    last: Option<String>,
    r: Rect,
}

impl FontsView {
    pub fn new() -> FontsView {
        let mut lib = Library::new(16, 8);
        for f in SYSTEM {
            let _ = lib.install(f, "Regular", true);
        }
        let _ = lib.set_system(0);
        FontsView { lib, sel: 0, top: 0, last: None, r: Rect::new(0, 0, 0, 0) }
    }

    fn act(&mut self, n: usize) {
        let res: Result<(), LibError> = match n {
            0 => match self.lib.faces().get(self.sel).map(|f| f.active) {
                Some(true) => self.lib.deactivate(self.sel),
                _ => self.lib.activate(self.sel),
            },
            1 => self.lib.set_system(self.sel),
            2 => self.lib.remove(self.sel),
            3 => {
                self.lib.step_size(false);
                Ok(())
            }
            _ => {
                self.lib.step_size(true);
                Ok(())
            }
        };
        self.last = res.err().map(|e| format!("{:?}", e));
        if let Some(n) = self.lib.faces().len().checked_sub(1) {
            self.sel = self.sel.min(n);
        }
    }

}

impl App for FontsView {
    fn kind(&self) -> AppKind {
        AppKind::Fonts
    }
    fn title(&self, _fs: &Fs) -> String {
        String::from("Caratteri")
    }
    fn size(&self) -> (i32, i32) {
        (640, 420)
    }
    fn min_size(&self) -> (i32, i32) {
        (420, 260)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        self.r = r;
        let th = cx.th;
        let (bar, body) = r.split_bottom(BAR_H);
        let (list, side) = body.split_left(LIST_W);
        p.fill(list, th.sidebar);
        let groups = self.lib.families();
        let rows = (list.h / ROW_H).max(1) as usize;
        let max_top = groups.len().saturating_sub(rows);
        self.top = self.top.min(max_top);
        if self.sel < self.top {
            self.top = self.sel;
        } else if self.sel >= self.top + rows {
            self.top = self.sel + 1 - rows;
        }
        for (i, (name, idx)) in groups.iter().enumerate().skip(self.top).take(rows) {
            let row = Rect::new(list.x, list.y + (i - self.top) as i32 * ROW_H, list.w, ROW_H);
            let first = idx[0];
            if first == self.sel {
                p.rrect(row.inset(3), th.radius, th.sel_soft);
            }
            let on = self.lib.faces()[first].active;
            let c = if on { th.text } else { th.text3 };
            p.text(row.x + 10, row.y + 7, th.fs_small, name, c);
        }
        let face = self.lib.faces().get(self.sel);
        if let Some(f) = face {
            let title = format!("{} · {}", f.family, f.style);
            p.text_b(side.x + 16, side.y + 12, th.fs, &title, th.text);
            let status = if self.lib.system() == Some(self.sel) {
                "Font di sistema"
            } else if f.active {
                "Attivo"
            } else {
                "Installato, non attivo"
            };
            p.text(side.x + 16, side.y + 12 + th.fs + 8, th.fs_small, status, th.text2);
            let px = self.lib.size() as i32;
            let sample = "Il veloce cacciatore bianco salta sopra il cane pigro 0123456789";
            let fc = face_of(&f.family);
            p.text_ex(side.x + 16, side.y + 70, px, sample, th.text, fc, Weight::Regular);
            p.text_ex(side.x + 16, side.y + 70 + px * 2, px, "ABCDEFGHIJKLM abcdefghijklm", th.text, fc, Weight::Regular);
        }
        if let Some(e) = &self.last {
            p.text(side.x + 16, side.b() - 24, th.fs_small, e, th.red);
        }
        let w = bar.w / ACTIONS.len() as i32;
        for (i, a) in ACTIONS.iter().enumerate() {
            let b = Rect::new(bar.x + i as i32 * w, bar.y, w, bar.h).inset(4);
            p.rrect(b, th.radius, th.control);
            p.text_center(b, th.fs_small, a, th.text, Weight::Regular);
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        let (_, body) = self.r.split_bottom(BAR_H);
        let (list, _) = body.split_left(LIST_W);
        if list.contains(x, y) {
            let max = self.lib.families().len().saturating_sub(1);
            self.top = if d > 0 { self.top.saturating_sub(1) } else { (self.top + 1).min(max) };
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (bar, body) = self.r.split_bottom(BAR_H);
        let (list, _) = body.split_left(LIST_W);
        if bar.contains(x, y) {
            let w = bar.w / ACTIONS.len() as i32;
            let n = ((x - bar.x) / w.max(1)) as usize;
            if n < ACTIONS.len() {
                self.act(n);
            }
        } else if list.contains(x, y) {
            let i = self.top + ((y - list.y) / ROW_H) as usize;
            if let Some((_, idx)) = self.lib.families().get(i) {
                self.sel = idx[0];
                self.last = None;
            }
        }
    }
}
