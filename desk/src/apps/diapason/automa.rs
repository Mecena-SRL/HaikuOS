//! Le linee di volume e direzione sopra le corsie (docs/diapason.md §7): punti da mettere, tirare e togliere.
//! Il motore le segue già; con una linea, il cursore del canale la alza e la abbassa tutta.
use super::{Diapason, Gesto, Zona, LINEE_VOL};
use crate::app::MenuItem;
use crate::banco::{self, Banco};
use crate::geom::{fade, Rect};
use crate::paint::Painter;
use alloc::{vec, vec::Vec};
use suite::diapason::{Song, Track};

pub const VIA_NODO: u16 = LINEE_VOL + 3;
pub const VIA_LINEA: u16 = LINEE_VOL + 4;

/// Il volume del modello a un'altezza della corsa (0..1); vicino allo zero ci si ferma.
pub fn volume_a(k: f32) -> u8 {
    let db = banco::decibel(k.clamp(0.0, 1.0));
    if db < -24.0 { 0 } else if db.abs() < 0.35 { 80 } else { (80.0 + db / 0.3 + 0.5).clamp(1.0, 100.0) as u8 }
}

/// Il volume del canale `c` portato a `v` al tick `at`: se ha una linea si sposta tutta.
pub fn porta_vol(s: &mut Song, c: usize, v: u8, at: u32) {
    if let Some(t) = s.canale_mut(c) {
        let d = v as i32 - t.vol_at(at) as i32;
        t.auto_vol.iter_mut().for_each(|p| p.1 = (p.1 as i32 + d).clamp(0, 100) as u8);
        t.vol = v;
    }
}
pub fn porta_pan(s: &mut Song, c: usize, v: i8, at: u32) {
    if let Some(t) = s.canale_mut(c) {
        let d = v as i32 - t.pan_at(at) as i32;
        t.auto_pan.iter_mut().for_each(|p| p.1 = (p.1 as i32 + d).clamp(-50, 50) as i8);
        t.pan = v;
    }
}

fn punti(t: &Track, pan: bool) -> Vec<(u32, i32)> {
    if pan { t.auto_pan.iter().map(|p| (p.0, p.1 as i32)).collect() } else { t.auto_vol.iter().map(|p| (p.0, p.1 as i32)).collect() }
}
fn scrivi(t: &mut Track, pan: bool, v: &[(u32, i32)]) {
    if pan {
        t.auto_pan = v.iter().map(|p| (p.0, p.1 as i8)).collect();
    } else {
        t.auto_vol = v.iter().map(|p| (p.0, p.1 as u8)).collect();
    }
}

/// Dove sta un valore nella corsia `q`, e che valore c'è a un'altezza.
fn alto(q: Rect, pan: bool, v: i32) -> i32 {
    let q = q.inset(6);
    if pan { q.cy() + v * q.h / 100 } else { q.b() - (q.h as f32 * banco::posto(if v == 0 { -120.0 } else { (v - 80) as f32 * 0.3 })) as i32 }
}
fn valore(q: Rect, pan: bool, y: i32) -> i32 {
    let q = q.inset(6);
    if !pan {
        return volume_a((q.b() - y) as f32 / q.h.max(1) as f32) as i32;
    }
    let v = ((y - q.cy()) * 100 / q.h.max(1)).clamp(-50, 50);
    if v.abs() < 4 { 0 } else { v }
}

impl Diapason {
    /// La linea scelta della traccia `t`, sopra la corsia `q`.
    pub(super) fn automazione(&self, p: &mut Painter, b: &Banco, t: usize, q: Rect, zone: &mut Vec<(Rect, Zona)>) {
        let (Some(pan), Some(tr)) = (self.auto, self.song.tracks.get(t)) else { return };
        p.fill(q, fade(b.carta, 140));
        zone.push((q, Zona::Linea(t, q)));
        let v = punti(tr, pan);
        let fermo = if pan { tr.pan as i32 } else { tr.vol as i32 };
        let primo = v.first().map_or(fermo, |p| p.1);
        let mut da = (q.x * 16, alto(q, pan, primo) * 16);
        for &(at, val) in &v {
            let a = (self.x_di(at) * 16, alto(q, pan, val) * 16);
            p.seg(da.0, da.1, a.0, a.1, 24, b.ink);
            da = a;
        }
        let col = if v.is_empty() { b.ink3 } else { b.ink };
        p.seg(da.0.min(q.r() * 16), da.1, q.r() * 16, da.1, 24, col);
        for (i, &(at, val)) in v.iter().enumerate() {
            let z = Rect::new(self.x_di(at) - 6, alto(q, pan, val) - 6, 13, 13);
            p.rrect(z.inset(3), 3, b.ink);
            zone.push((z.intersect(&q), Zona::Nodo(t, i, q)));
        }
    }

    /// La mano su una linea: un punto nuovo, o uno preso; con due clic si toglie.
    pub(super) fn giu_linea(&mut self, z: Zona, x: i32, y: i32, clicks: u8) {
        let Some(pan) = self.auto else { return };
        let (t, q, preso) = match z {
            Zona::Linea(t, q) => (t, q, None),
            Zona::Nodo(t, i, q) => (t, q, Some(i)),
            _ => return,
        };
        // Come per un pezzo: si sceglie la traccia senza aprire la tastiera per suonarla.
        (self.traccia, _) = (t, self.scelti.clear());
        if let (Some(i), 2) = (preso, clicks) {
            return self.via_nodo(t, Some(i));
        }
        let at = self.mira(x);
        self.ricorda();
        let Some(tr) = self.song.tracks.get_mut(t) else { return };
        let i = preso.unwrap_or_else(|| {
            let mut v = punti(tr, pan);
            let i = v.partition_point(|p| p.0 < at);
            let nuovo = (at, valore(q, pan, y));
            if v.get(i).is_some_and(|p| p.0 == at) { v[i] = nuovo } else { v.insert(i, nuovo) }
            scrivi(tr, pan, &v);
            i
        });
        self.gesto = Gesto::Nodo(t, i, q);
        (self.motore.vecchio, self.modificato) = (true, true);
    }

    /// Il punto in mano segue il puntatore, fra quello di prima e quello di dopo.
    pub(super) fn tira_nodo(&mut self, x: i32, y: i32) {
        let (Gesto::Nodo(t, i, q), Some(pan)) = (self.gesto, self.auto) else { return };
        let at = self.mira(x);
        let Some(tr) = self.song.tracks.get_mut(t) else { return };
        let mut v = punti(tr, pan);
        if i >= v.len() {
            return;
        }
        let da = if i == 0 { 0 } else { v[i - 1].0 + 1 };
        let a = v.get(i + 1).map_or(u32::MAX, |p| p.0.saturating_sub(1));
        v[i] = (at.clamp(da, a.max(da)), valore(q, pan, y));
        scrivi(tr, pan, &v);
        self.motore.vecchio = true;
    }

    /// Toglie un punto della linea, o tutta.
    pub(super) fn via_nodo(&mut self, t: usize, i: Option<usize>) {
        let Some(pan) = self.auto else { return };
        self.cambia(|s| {
            let Some(tr) = s.tracks.get_mut(t) else { return };
            let mut v = punti(tr, pan);
            match i {
                Some(i) if i < v.len() => _ = v.remove(i),
                Some(_) => {}
                None => v.clear(),
            }
            scrivi(tr, pan, &v);
        });
    }

    pub(super) fn voci_linea(&mut self, t: usize, i: Option<usize>) -> Vec<MenuItem> {
        self.nodo = (t, i);
        vec![MenuItem::new("Togli il punto", "", VIA_NODO).enabled(i.is_some()), MenuItem::new("Togli tutta la linea", "", VIA_LINEA)]
    }
}
