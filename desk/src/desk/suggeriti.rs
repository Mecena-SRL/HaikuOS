//! Suggerimenti sotto il cursore (`App::suggeriti`, bibbia «Scrivere»): l'app dice quali, qui si disegnano e si
//! scelgono, con le frecce e Invio o col mouse. Invio e Tab restano dell'app finché nessuno è scelto.
use super::*;
use crate::app::{Prima, Suggeriti, Suggerito};
use crate::stile::{self, MARGINE_MENU};
use crate::text::Face;

/// Quelli in vista: di che foglio, quale è scelto, se la persona li ha mandati via, le righe disegnate.
#[derive(Default)]
pub(super) struct Mostra {
    win: u32,
    dove: (i32, i32),
    voci: Vec<Suggerito>,
    scelto: Option<usize>,
    via: bool,
    righe: Vec<(Rect, usize)>,
}

/// Quante righe al più.
const TANTE: usize = 7;

impl Desk {
    /// I suggerimenti del foglio `i`, se ne ha adesso; un elenco nuovo riparte da capo.
    fn suggeriti(&mut self, i: usize) -> Option<Suggeriti> {
        let w = &self.wins[i];
        let s = w.app.suggeriti().filter(|s| !w.cerca && !s.voci.is_empty() && self.overlay == Overlay::None && self.top_index() == Some(i));
        let m = &mut self.sugg;
        let Some(s) = s else {
            if m.win == w.id {
                *m = Mostra::default();
            }
            return None;
        };
        let dove = (s.sotto.x, s.sotto.y);
        if m.win != w.id {
            *m = Mostra { win: w.id, ..Mostra::default() };
        }
        // Un'altra parola: anche se prima li aveva mandati via.
        if m.dove != dove {
            (m.dove, m.via) = (dove, false);
        }
        if m.voci != s.voci {
            (m.scelto, m.voci) = (s.primo.then_some(0), s.voci.clone());
        }
        (!m.via).then_some(s)
    }

    /// Frecce, Invio, Tab ed Esc nei suggerimenti: vero se il tasto era loro.
    pub(super) fn suggeriti_tasto(&mut self, k: Key, m: Mods) -> bool {
        let Some(i) = self.top_index().filter(|_| m == Mods::NONE && matches!(k, Key::Up | Key::Down | Key::Enter | Key::Tab | Key::Esc)) else { return false };
        let Some(s) = self.suggeriti(i) else { return false };
        let (n, q) = (s.voci.len(), self.sugg.scelto);
        match (k, q) {
            (Key::Esc, _) => self.sugg.via = true,
            (Key::Down, _) => self.sugg.scelto = Some(q.map_or(0, |q| (q + 1) % n)),
            // Dal primo si torna a quel che si stava scrivendo.
            (Key::Up, Some(q)) => self.sugg.scelto = if s.primo { Some(q.checked_sub(1).unwrap_or(n - 1)) } else { q.checked_sub(1) },
            (Key::Enter | Key::Tab, Some(q)) => self.suggeriti_scegli(i, s.id + q as u16),
            _ => return false,
        }
        true
    }

    /// Un clic su un suggerimento del foglio `i`.
    pub(super) fn suggeriti_premi(&mut self, i: usize, x: i32, y: i32) -> bool {
        let q = self.sugg.righe.iter().find(|r| r.0.contains(x, y)).map(|r| r.1);
        let (Some(q), Some(s)) = (q, self.suggeriti(i)) else { return false };
        self.suggeriti_scegli(i, s.id + q as u16);
        true
    }

    fn suggeriti_scegli(&mut self, i: usize, id: u16) {
        self.sugg = Mostra::default();
        let mut cx = ctx!(self);
        self.wins[i].app.menu(&mut cx, id);
        self.process_reqs();
        self.scene_ok = false;
    }

    /// Le righe disegnate, per le prove.
    pub fn suggeriti_di(&self) -> Vec<(Rect, usize)> {
        self.sugg.righe.clone()
    }

    pub(super) fn paint_suggeriti(&mut self, p: &mut Painter, i: usize, area: Rect, th: &Theme) {
        self.sugg.righe.clear();
        let Some(s) = self.suggeriti(i) else { return };
        let (fs, small, m) = (th.fs, th.fs_small, MARGINE_MENU);
        let rh = if area.h < 300 { stile::riga_fitta(th).min(30) } else { stile::riga(th) };
        let a = area.inset(4);
        // Sotto la parola; sopra se lì c'è più posto. Tante righe quante ne entrano.
        let (giu, su) = (a.b() - s.sotto.b() - 6, s.sotto.y - 6 - a.y);
        let n = s.voci.len().min(TANTE) as i32;
        let sotto = giu >= n * rh + 2 * m || giu >= su;
        let n = n.min((giu.max(su) - 2 * m) / rh).max(1);
        let segno = s.voci.iter().any(|v| v.prima != Prima::Niente);
        let sx = if segno { rh * 5 / 6 + 4 } else { 0 };
        let largo = |v: &Suggerito, p: &mut Painter| 24 + sx + p.width_raw(fs, &v.testo, Face::Ui, Weight::Regular) + if v.coda.is_empty() { 0 } else { 18 + p.width_raw(small, &v.coda, Face::Ui, Weight::Regular) };
        let w = s.voci.iter().map(|v| largo(v, p)).max().unwrap_or(0) + 2 * m;
        let (w, h) = (w.max(s.sotto.w).min(a.w), n * rh + 2 * m);
        // Sotto un campo è largo uguale; sotto una parola le lettere stanno in colonna con le sue.
        let x = if w > s.sotto.w { s.sotto.x - m - 10 } else { s.sotto.x };
        let r = Rect::new(x.min(a.r() - w).max(a.x), if sotto { s.sotto.b() + 6 } else { s.sotto.y - 6 - h }, w, h);
        ui::foglietto(p, r, 14, th);
        _ = p.tocco(r);
        let primo = self.sugg.scelto.map_or(0, |q| (q + 1).saturating_sub(n as usize));
        for (k, v) in s.voci.iter().enumerate().skip(primo).take(n as usize) {
            let q = Rect::new(r.x + m, r.y + m + (k - primo) as i32 * rh, r.w - 2 * m, rh);
            let su = self.sugg.scelto == Some(k);
            let ink = ui::riga(p, q, su, false, th);
            let (nota, ty) = (if su { ink } else { th.text3 }, q.y + (rh - fs * 5 / 4) / 2);
            let c = Rect::new(q.x + 6, q.y, sx, rh);
            match &v.prima {
                Prima::Niente => {}
                Prima::Segno(y) => draw_sym(p, &mut self.icons, *y, c.centered(fs * 16 / 13, fs * 16 / 13), nota),
                Prima::Volto => {
                    let q = c.centered(rh * 3 / 4, rh * 3 / 4);
                    if su {
                        p.circle(q.cx(), q.cy(), q.w / 2 + 1, ink);
                    }
                    crate::anteprima::ritratto(p, None, q, &v.testo, None, th);
                }
                Prima::Lettere(l) => p.center_ex(c, small, l, if su { ink } else { th.accent }, Face::Mono, Weight::Regular),
            }
            let mut spazio = q.w - 18 - sx;
            if !v.coda.is_empty() {
                let resta = spazio - 14 - p.width_raw(fs, &v.testo, Face::Ui, Weight::Regular);
                let cw = p.width_raw(small, &v.coda, Face::Ui, Weight::Regular).min(resta.max(spazio / 2));
                p.fit_raw(q.r() - 12 - cw, q.y + (rh - small * 5 / 4) / 2, small, &v.coda, nota, cw + 1, Face::Ui, Weight::Regular);
                spazio -= cw + 14;
            }
            p.fit_raw(q.x + 10 + sx, ty, fs, &v.testo, ink, spazio, Face::Ui, Weight::Regular);
            self.sugg.righe.push((q, k));
        }
    }
}
