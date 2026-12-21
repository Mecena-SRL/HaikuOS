//! Barra laterale dichiarata (docs/interfaccia-di-sistema.md §4.1): l'app dà l'elenco, il sistema
//! disegna l'isola, le righe, la scelta, lo scorrimento e dice su cosa si è cliccato. Misure, tessere,
//! punti e filo sono regole di sistema: cambiate qui, cambiano in tutte le app che la usano.
use crate::app::Ctx;
use crate::geom::*;
use crate::icons::{draw_sym, Sym};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui;
use alloc::string::String;
use alloc::vec::Vec;

/// Il segno a sinistra della riga: niente, un segno nudo o una tessera tonda piena col segno bianco.
pub enum Segno {
    No,
    Sym(Sym),
    Tessera(Sym, Color),
}

/// Una riga: `sotto` non vuoto la fa a due righe; `rosso` colora il sotto di allarme; `punto` è il
/// segno di stato a destra (in riga scelta prende l'inchiostro).
pub struct Voce {
    pub id: u16,
    pub segno: Segno,
    pub testo: String,
    pub sotto: String,
    pub rosso: bool,
    pub punto: Option<Color>,
    pub on: bool,
}

impl Voce {
    pub fn new(id: u16, segno: Segno, testo: &str, on: bool) -> Voce {
        Voce { id, segno, testo: testo.into(), sotto: String::new(), rosso: false, punto: None, on }
    }
    pub fn sotto(mut self, s: String, rosso: bool) -> Voce {
        (self.sotto, self.rosso) = (s, rosso);
        self
    }
    pub fn punto(mut self, c: Option<Color>) -> Voce {
        self.punto = c;
        self
    }
}

pub enum El {
    Occhiello(String),
    /// Filo tra due gruppi.
    Filo,
    /// Più aria prima della riga che segue.
    Aria(i32),
    Voce(Voce),
}

/// Stato della barra: dove sta, quanto è scorsa, dove si clicca.
#[derive(Default)]
pub struct Lato {
    pub col: Rect,
    pub scroll: i32,
    hits: Vec<(Rect, u16)>,
}

impl Lato {
    /// Disegna l'isola nella colonna `col` e la restituisce: la testata, se c'è, la disegna l'app.
    pub fn isola(&mut self, p: &mut Painter, col: Rect, th: &crate::theme::Theme) -> Rect {
        self.hits.clear();
        self.col = ui::isola(p, col, th);
        self.col
    }

    /// Le righe, da `y0` (sotto la testata). Ritorna l'altezza totale per chi vuole mostrare di più.
    pub fn righe(&mut self, cx: &mut Ctx, p: &mut Painter, y0: i32, els: &[El]) -> i32 {
        let (th, l) = (*cx.th, self.col);
        let (h1, h2) = (th.row_h + 2, th.fs * 5 / 2 + 14);
        let tot: i32 = els.iter().map(|e| match e {
            El::Occhiello(_) => th.fs_small * 2,
            El::Filo => 8,
            El::Aria(a) => *a,
            El::Voce(v) => (if v.sotto.is_empty() { h1 } else { h2 }) + 2,
        }).sum::<i32>() + (y0 - l.y) + 6;
        self.scroll = self.scroll.clamp(0, (tot - l.h).max(0));
        let oc = p.clip_to(l);
        let mut y = y0 - self.scroll;
        for e in els {
            match e {
                El::Occhiello(s) => {
                    ui::occhiello(p, l.x + 14, y, l.w - 28, s, &th);
                    y += th.fs_small * 2;
                }
                El::Filo => {
                    p.fill(Rect::new(l.x + 14, y, l.w - 28, 1), th.sep);
                    y += 8;
                }
                El::Aria(a) => y += a,
                El::Voce(v) => {
                    let two = !v.sotto.is_empty();
                    let ir = Rect::new(l.x + 6, y, l.w - 12, if two { h2 } else { h1 });
                    let fg = ui::riga(p, ir, v.on, false, &th);
                    let mut x = ir.x + 8;
                    match v.segno {
                        Segno::No => {}
                        Segno::Sym(s) => {
                            let k = th.row_h - 10;
                            draw_sym(p, cx.icons, s, Rect::new(x, ir.y + (ir.h - k) / 2, k, k), if v.on { fg } else { th.text2 });
                            x += k + 10;
                        }
                        Segno::Tessera(s, c) => {
                            let k = ir.h - if two { 12 } else { 6 };
                            let t = Rect::new(ir.x + (ir.h - k) / 2, ir.y + (ir.h - k) / 2, k, k);
                            p.rrect(t, k / 2, c);
                            draw_sym(p, cx.icons, s, t.inset(k / 5), 0xFFFF_FFFF);
                            x = t.r() + if two { 10 } else { 8 };
                        }
                    }
                    let w = ir.r() - x - if v.punto.is_some() { 26 } else { 8 };
                    if two {
                        p.text_fit(x, ir.y + 6, th.fs, &v.testo, fg, w, Weight::Medium);
                        let sub = if v.on { fg } else if v.rosso { th.red } else { th.text2 };
                        p.text_fit(x, ir.y + 8 + th.fs * 5 / 4, th.fs_small, &v.sotto, sub, w, Weight::Regular);
                    } else {
                        p.text_fit(x, ir.y + (ir.h - th.fs * 5 / 4) / 2, th.fs, &v.testo, fg, w, Weight::Regular);
                    }
                    if let Some(c) = v.punto {
                        p.circle(ir.r() - 14, ir.cy(), 4, if v.on { fg } else { c });
                    }
                    self.hits.push((ir.intersect(&l), v.id));
                    y += ir.h + 2;
                }
            }
        }
        p.restore(oc);
        tot
    }

    /// La riga sotto (x, y).
    pub fn hit(&self, x: i32, y: i32) -> Option<u16> {
        self.hits.iter().find(|h| h.0.contains(x, y)).map(|h| h.1)
    }

    /// Non c'è (più) a schermo: niente clic né rotella.
    pub fn togli(&mut self) {
        (self.hits, self.col) = (Vec::new(), Rect::default());
    }

    /// Dov'è la riga `id` nell'ultimo disegno (per le prove).
    pub fn dove(&self, id: u16) -> Option<Rect> {
        self.hits.iter().find(|h| h.1 == id).map(|h| h.0)
    }

    /// Rotella sopra la barra: vero se l'ha presa.
    pub fn wheel(&mut self, x: i32, y: i32, d: i32) -> bool {
        let su = self.col.contains(x, y);
        if su {
            self.scroll = (self.scroll - d * 16).max(0);
        }
        su
    }
}
