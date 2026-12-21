//! Strumenti: posizione (GPS), radio, bussola e dati mobili. La vista è una sola, quella del cuore
//! (`haiku-strumenti`, `Strumenti::vista`): qui la disegna il pittore della scrivania, nell'app
//! isolata (`apps/strumenti-iso`) i comandi. Mostra solo gli strumenti che la macchina ha; senza
//! nessuno lo dice e offre dei dati di prova, chiamati così. I driver riempiono `st` con
//! `posizione`, `stazioni`, `mag`, `radio_presente`…
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::lang::tr;
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::theme::Theme;
use alloc::string::String;
use alloc::{vec, vec::Vec};
use haiku_strumenti::{Al, Col, Misure, Pen, Rect as HRect, Size, Strumenti};

/// Voci di menu: fuori da 1-52 e 900-999, che sono del sistema. 1520-1523 = gli strumenti.
const VAI: u16 = 1520;
const PROVA: u16 = 1524;
const TASTI: [&str; 4] = ["Ctrl 1", "Ctrl 2", "Ctrl 3", "Ctrl 4"];

pub struct Tools {
    pub st: Strumenti,
    /// Angolo e misure dell'area all'ultimo disegno: i tocchi si fanno sulla stessa vista.
    pub o: (i32, i32),
    pub m: Misure,
}

impl Tools {
    pub fn new() -> Tools {
        Tools { st: Strumenti::new(), o: (0, 0), m: Misure::new(460, 440, 13) }
    }
}

impl Default for Tools {
    fn default() -> Self {
        Self::new()
    }
}

/// La `Pen` della vista sul pittore: le coordinate sono dell'area, che parte da `o`.
struct Disegno<'a, 'b> {
    p: &'a mut Painter<'b>,
    th: &'a Theme,
    o: (i32, i32),
}

impl Disegno<'_, '_> {
    fn at(&self, r: HRect) -> Rect {
        Rect::new(r.x + self.o.0, r.y + self.o.1, r.w, r.h)
    }
    fn col(&self, c: Col) -> Color {
        let t = self.th;
        match c {
            Col::Text => t.text,
            Col::Text2 => t.text2,
            Col::Text3 => t.text3,
            Col::Group => t.sidebar | 0xFF00_0000,
            Col::Accent => t.accent,
            Col::Red => t.red,
            Col::Green => t.green,
            Col::Window => t.window,
            Col::Sep => t.sep,
        }
    }
}

impl Pen for Disegno<'_, '_> {
    fn rect(&mut self, r: HRect, rad: i32, c: Col) {
        let (r, c) = (self.at(r), self.col(c));
        if rad == 0 {
            self.p.fill(r, c)
        } else {
            self.p.rrect(r, rad, c)
        }
    }
    fn text(&mut self, r: HRect, al: Al, size: Size, c: Col, s: &str) {
        let (sz, wt) = match size {
            Size::Small => (self.th.fs_small, Weight::Regular),
            Size::Normal => (self.th.fs, Weight::Regular),
            Size::Title => (self.th.fs_title, Weight::Bold),
        };
        let r = self.at(r);
        let w = self.p.text_w_ex(sz, s, Face::Ui, wt).min(r.w);
        let x = match al {
            Al::Left => r.x,
            Al::Center => r.x + (r.w - w) / 2,
            Al::Right => r.x + r.w - w,
        };
        let c = self.col(c);
        self.p.fit_ex(x, r.y, sz, s, c, r.w, Face::Ui, wt);
    }
    fn circle(&mut self, x: i32, y: i32, rad: i32, c: Col) {
        let c = self.col(c);
        self.p.circle(x + self.o.0, y + self.o.1, rad, c);
    }
    fn button(&mut self, r: HRect, label: &str, main: bool) {
        crate::ui::button(self.p, self.at(r), label, main, self.th);
    }
}

impl App for Tools {
    fn kind(&self) -> AppKind {
        AppKind::Tools
    }
    fn title(&self, _fs: &Fs) -> String {
        tr("Strumenti").into()
    }
    fn size(&self) -> (i32, i32) {
        (460, 480)
    }
    fn min_size(&self) -> (i32, i32) {
        (240, 200)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.o = (r.x, r.y);
        self.m = Misure { w: r.w, h: r.h, fs: th.fs, small: th.fs_small, title: th.fs_title };
        self.st.vista(&mut Disegno { p, th: &th, o: self.o }, self.m);
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.st.tocco_vista(self.m, x - self.o.0, y - self.o.1);
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char('1'..='4'))
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Left => self.st.vicina(-1),
            Key::Right => self.st.vicina(1),
            Key::Tab => self.st.vicina(if m.shift { -1 } else { 1 }),
            Key::Char(c @ '1'..='4') if m.ctrl => self.st.vai(c as usize - '1' as usize),
            _ => false,
        }
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        let (pag, n) = self.st.pagine();
        let mut v: Vec<MenuItem> = pag[..n]
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut it = MenuItem::new(p.nome(), TASTI[i], VAI + i as u16);
                it.checked = *p == self.st.pagina;
                it
            })
            .collect();
        // I dati di prova solo dove non c'è niente di vero: toglierebbero quello che c'è.
        if self.st.esempio || n == 0 {
            if n > 0 {
                v.push(MenuItem::sep());
            }
            v.push(MenuItem::new(if self.st.esempio { "Fine esempio" } else { "Mostra un esempio" }, "", PROVA));
        }
        vec![("Vai", v)]
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        match id {
            PROVA if self.st.esempio => self.st.fine_esempio(),
            PROVA => self.st.esempio(),
            VAI..=1523 => {
                self.st.vai((id - VAI) as usize);
            }
            _ => {}
        }
    }
}
