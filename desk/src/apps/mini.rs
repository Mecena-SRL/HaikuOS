//! Pezzi comuni delle app minime (Calendario, Orologio, Contatti, Posta): intestazione,
//! righe di elenco, pulsanti con id. Tutto in memoria: la persistenza arriva con Kintsugi.
use crate::geom::*;
use crate::paint::Painter;
use crate::text::Weight;
use crate::theme::Theme;
use crate::ui;
use alloc::vec::Vec;

/// Pulsanti disegnati nell'ultimo fotogramma: (area, id).
#[derive(Default)]
pub struct Hits(pub Vec<(Rect, u16)>);

impl Hits {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn button(&mut self, p: &mut Painter, th: &Theme, r: Rect, label: &str, primary: bool, id: u16) {
        ui::button(p, r, label, primary, th);
        self.0.push((r, id));
    }
    pub fn area(&mut self, r: Rect, id: u16) {
        self.0.push((r, id));
    }
    pub fn at(&self, x: i32, y: i32) -> Option<u16> {
        self.0.iter().rev().find(|(r, _)| r.contains(x, y)).map(|&(_, id)| id)
    }
}

/// Titolo grande in alto a sinistra; restituisce la y sotto il titolo.
pub fn header(p: &mut Painter, th: &Theme, r: Rect, title: &str) -> i32 {
    p.title_fit(r.x + 16, r.y + 10, th.fs_title * 115 / 100, title, th.text, r.w - 32);
    r.y + 10 + th.fs_title * 3 / 2 + 6
}

/// Riga di elenco con titolo e sottotitolo; evidenziata se `sel`.
pub fn row(p: &mut Painter, th: &Theme, r: Rect, title: &str, sub: &str, sel: bool) {
    if sel {
        p.rrect(r, 6, th.sel_soft);
    }
    p.text_fit(r.x + 10, r.y + 5, th.fs, title, th.text, r.w - 20, Weight::Regular);
    if !sub.is_empty() {
        p.text_fit(r.x + 10, r.y + 7 + th.fs + 2, th.fs_small, sub, th.text2, r.w - 20, Weight::Regular);
    }
}
