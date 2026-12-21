//! Calendario minimo: mese con oggi evidenziato, mesi avanti e indietro, promemoria per giorno.
use super::mini::{self, Hits};
use crate::app::*;
use crate::desk::{days_in, weekday};
use crate::fs::{Fs, MONTHS_LONG};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui::TextField;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const DAYS: [&str; 7] = ["Lun", "Mar", "Mer", "Gio", "Ven", "Sab", "Dom"];

pub struct Calendar {
    /// Mese mostrato (anno, mese 1..12); 0 = segue la data di sistema all'apertura.
    pub ym: (u32, u32),
    pub sel: u32,
    /// Promemoria: (anno, mese, giorno, testo).
    pub events: Vec<(u32, u32, u32, String)>,
    pub input: TextField,
    hits: Hits,
}

impl Calendar {
    pub fn new() -> Calendar {
        Calendar { ym: (0, 0), sel: 0, events: Vec::new(), input: TextField::default(), hits: Hits::default() }
    }
    pub fn shift(&mut self, d: i32) {
        let m = self.ym.1 as i32 - 1 + d;
        self.ym = ((self.ym.0 as i32 + m.div_euclid(12)) as u32, m.rem_euclid(12) as u32 + 1);
        self.sel = self.sel.min(days_in(self.ym.0, self.ym.1));
    }
    pub fn add(&mut self) {
        let t = core::mem::take(&mut self.input.text);
        if !t.trim().is_empty() {
            self.events.push((self.ym.0, self.ym.1, self.sel, t));
        }
        self.input.set("");
    }
    fn of_day(&self, d: u32) -> impl Iterator<Item = &String> {
        let (y, m) = self.ym;
        self.events.iter().filter(move |e| (e.0, e.1, e.2) == (y, m, d)).map(|e| &e.3)
    }
}

impl App for Calendar {
    fn kind(&self) -> AppKind {
        AppKind::Calendar
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (720, 520)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        let t = cx.time;
        if self.ym.0 == 0 {
            self.ym = (t.year, t.month);
            self.sel = t.day;
        }
        self.hits.clear();
        let (y, m) = self.ym;
        let top = mini::header(p, &th, r, &format!("{} {}", MONTHS_LONG[(m - 1) as usize], y));
        for (i, (l, id)) in [("‹", 1u16), ("Oggi", 3), ("›", 2)].into_iter().enumerate() {
            let w = if id == 3 { 60 } else { 32 };
            let x = r.r() - 16 - 32 - 8 - 60 - 8 - 32 + [0, 40, 108][i];
            self.hits.button(p, &th, Rect::new(x, r.y + 12, w, 26), l, false, id);
        }
        let side = 220.min(r.w / 3);
        let grid = Rect::new(r.x + 12, top, r.w - side - 36, r.b() - top - 12);
        let cw = grid.w / 7;
        for (i, d) in DAYS.iter().enumerate() {
            p.text_center(Rect::new(grid.x + i as i32 * cw, grid.y, cw, th.fs + 6), th.fs_small, d, th.text2, Weight::Medium);
        }
        let first = (weekday(y, m, 1) + 6) % 7; // lunedì = 0
        let n = days_in(y, m);
        let rows = ((first as u32 + n + 6) / 7) as i32;
        let ch = (grid.h - th.fs - 10) / rows.max(1);
        for d in 1..=n {
            let k = first as i32 + d as i32 - 1;
            let c = Rect::new(grid.x + (k % 7) * cw, grid.y + th.fs + 10 + (k / 7) * ch, cw, ch).inset(2);
            let today = (y, m, d) == (t.year, t.month, t.day);
            if d == self.sel {
                p.rrect(c, 8, th.sel_soft);
            }
            let num = Rect::new(c.x + 4, c.y + 4, 26, 26);
            if today {
                p.circle(num.cx(), num.cy(), 13, th.red);
            }
            p.text_center(num, th.fs, &format!("{d}"), if today { rgb(0xFFFFFF) } else { th.text }, Weight::Medium);
            if self.of_day(d).next().is_some() {
                p.circle(c.cx(), c.b() - 8, 3, th.accent);
            }
            self.hits.area(c, 100 + d as u16);
        }
        // Colonna del giorno scelto: promemoria e campo per aggiungerne.
        let sr = Rect::new(r.r() - side - 12, top, side, r.b() - top - 12);
        p.rrect(sr, 10, th.sidebar);
        p.text_fit(sr.x + 12, sr.y + 10, th.fs, &format!("{} {}", self.sel, MONTHS_LONG[(m - 1) as usize]), th.text, sr.w - 24, Weight::Bold);
        let mut yy = sr.y + 14 + th.fs * 3 / 2;
        let items: Vec<String> = self.of_day(self.sel).cloned().collect();
        if items.is_empty() {
            p.text(sr.x + 12, yy, th.fs_small, "Nessun promemoria", th.text3);
        }
        for e in items {
            p.text_fit(sr.x + 12, yy, th.fs_small, &format!("• {e}"), th.text, sr.w - 24, Weight::Regular);
            yy += th.fs + 4;
        }
        let fr = Rect::new(sr.x + 8, sr.b() - 40, sr.w - 16, 30);
        mini::field(p, &th, fr, &self.input.text, "Nuovo promemoria, Invio", true);
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        match self.hits.at(x, y) {
            Some(1) => self.shift(-1),
            Some(2) => self.shift(1),
            Some(3) => self.ym = (0, 0),
            Some(id) if id > 100 => self.sel = (id - 100) as u32,
            _ => {}
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Enter => self.add(),
            Key::PgUp => self.shift(-1),
            Key::PgDn => self.shift(1),
            _ => return self.input.key(k, m),
        }
        true
    }
}
