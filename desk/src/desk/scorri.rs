//! Le righe che col dito scorrono di lato (bibbia, «Elenchi e menu») e il biglietto «Annulla» di quel che
//! un'app ha appena fatto. Sotto il dito il clic aspetta: di lato la riga si tira, su e giù scorre l'elenco,
//! fermo si apre.
use super::*;
use crate::anteprima::Righe;

/// La riga lasciata torna al suo posto, o se ne va.
const TORNA: u32 = 160;
/// `durata-annulla` della bibbia.
const ANNULLA: u32 = 8000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verso {
    Fermo,
    Lato,
    /// Su e giù: righe già scorse.
    Giu(i32),
}

/// Il dito su una riga del foglio `id` (0 = gli avvisi), da dove è partito.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dito {
    id: u32,
    r: Rect,
    x: i32,
    y: i32,
    verso: Verso,
}

/// La riga lasciata: da dove a dove, e da quando; in fondo a `a` la cosa si fa.
#[derive(Clone, Copy)]
pub(super) struct Lasciata(Dito, i32, i32, u32);

impl Desk {
    fn righe_dito(&mut self, id: u32) -> Option<&mut Righe> {
        match self.index(id) {
            Some(i) => self.wins[i].app.righe(),
            None => Some(&mut self.avvisi_righe),
        }
    }

    /// Il dito scende su una riga che scorre di lato: vero se è sua.
    pub(super) fn dito_premi(&mut self, id: u32, x: i32, y: i32) -> bool {
        if !self.ingressi.tocco || self.riga_va.is_some() {
            return false;
        }
        let Some(r) = self.righe_dito(id).and_then(|q| q.sotto(x, y)) else { return false };
        self.drag = Drag::Riga(Dito { id, r, x, y, verso: Verso::Fermo });
        true
    }

    pub(super) fn dito_tira(&mut self, mut d: Dito, x: i32, y: i32) {
        let (dx, dy) = (x - d.x, y - d.y);
        if d.verso == Verso::Fermo && dx.abs().max(dy.abs()) > 10 {
            d.verso = if dx.abs() > dy.abs() { Verso::Lato } else { Verso::Giu(0) };
        }
        match d.verso {
            Verso::Lato => {
                if let Some(q) = self.righe_dito(d.id) {
                    q.presa = q.azioni[(dx < 0) as usize].is_some().then_some((d.r, dx.clamp(-d.r.w, d.r.w)));
                }
            }
            Verso::Giu(fatte) => {
                let n = dy / d.r.h.max(1);
                if let Some(i) = self.index(d.id).filter(|_| n != fatte) {
                    let m = self.meta(i);
                    let mut cx = ctx!(self);
                    self.wins[i].app_in(m, d.x, d.y).wheel(&mut cx, d.x, d.y, n - fatte);
                }
                d.verso = Verso::Giu(n);
            }
            Verso::Fermo => {}
        }
        self.drag = Drag::Riga(d);
    }

    pub(super) fn dito_lascia(&mut self, d: Dito, x: i32) {
        self.drag = Drag::None;
        match d.verso {
            Verso::Fermo => match self.index(d.id) {
                Some(i) => {
                    let mut cx = ctx!(self);
                    self.wins[i].app.down(&mut cx, d.x, d.y, 1, Mods::NONE);
                    self.wins[i].app.up(&mut cx, d.x, d.y);
                    self.process_reqs();
                    self.touched(d.id);
                }
                None => self.notif_click(d.x, d.y),
            },
            Verso::Lato => {
                let dx = self.righe_dito(d.id).and_then(|q| q.presa).map_or(0, |e| e.1);
                let fatta = dx.abs() >= Righe::soglia(d.r) && (x - d.x).signum() == dx.signum();
                self.riga_va = Some(Lasciata(d, dx, if fatta { d.r.w * dx.signum() } else { 0 }, self.now));
            }
            Verso::Giu(_) => {}
        }
    }

    /// Un passo della riga lasciata; vero finché si muove.
    pub(super) fn dito_tick(&mut self) -> bool {
        // Il biglietto ancora disegnato ha finito il suo tempo.
        if self.wins.iter().any(|w| w.fatto_r.w > 0 && w.fatto.as_ref().is_some_and(|f| self.now.wrapping_sub(f.1) >= ANNULLA)) {
            self.scene_ok = false;
        }
        let Some(Lasciata(d, da, a, t0)) = self.riga_va else { return false };
        let t = self.now.wrapping_sub(t0);
        let e = ease((t * 1024 / TORNA).min(1024) as i32, false);
        if let Some(q) = self.righe_dito(d.id) {
            q.presa = (t < TORNA).then_some((d.r, da + (a - da) * e / 1024));
        }
        if t >= TORNA {
            self.riga_va = None;
            if a != 0 {
                match self.index(d.id) {
                    Some(i) => {
                        let mut cx = ctx!(self);
                        self.wins[i].app.di_lato(&mut cx, d.x, d.y, a > 0);
                        self.process_reqs();
                        self.touched(d.id);
                    }
                    None => {
                        if let Some(i) = self.notif_rows().iter().position(|e| e.1 == d.r) {
                            self.notif_open(i, true);
                        }
                    }
                }
            }
        }
        self.scene_ok = false;
        true
    }

    pub(super) fn fatto_premi(&mut self, i: usize, x: i32, y: i32) -> bool {
        let w = &mut self.wins[i];
        let Some((f, _)) = w.fatto.as_ref().filter(|_| w.fatto_r.contains(x, y)) else { return false };
        let id = f.annulla;
        let mut cx = ctx!(self);
        self.wins[i].app.menu(&mut cx, id);
        self.process_reqs();
        self.scene_ok = false;
        true
    }

    /// Le righe del foglio `id` che scorrono di lato, per le prove.
    pub fn righe_di_lato(&mut self, id: u32) -> Vec<Rect> {
        self.righe_dito(id).map_or(Vec::new(), |q| q.tutte().to_vec())
    }

    /// Il biglietto «Annulla» del foglio `id`, per le prove: che cosa dice e dov'è.
    pub fn fatto_di(&self, id: u32) -> Option<(String, Rect)> {
        let w = &self.wins[self.index(id)?];
        w.fatto.as_ref().filter(|_| w.fatto_r.w > 0).map(|f| (f.0.frase.clone(), w.fatto_r))
    }
}

impl Win {
    /// Il biglietto «Annulla» in basso nel contenuto `area`; dove c'è la capsula della scelta aspetta.
    pub(super) fn paint_fatto(&mut self, p: &mut Painter, area: Rect, now: u32, th: &Theme) {
        let f = self.app.fatto();
        self.fatto_r = Rect::default();
        if f.as_ref() != self.fatto.as_ref().map(|f| &f.0) {
            self.fatto = f.map(|f| (f, now));
        }
        if let Some((f, _)) = self.fatto.as_ref().filter(|f| now.wrapping_sub(f.1) < ANNULLA && self.scelti_r.is_empty()) {
            self.fatto_r = ui::biglietto(p, area, crate::lang::tr(&f.frase), true, th);
        }
    }
}
