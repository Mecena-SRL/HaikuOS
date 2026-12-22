//! Porta: apre su una soglia e chiude su una più bassa. La stessa sa abbassare piano piano, o fare posto a
//! un'altra traccia, che è la porta al contrario.
use super::super::math::*;
use super::{follow, gear, num, Core, Ear, Family, Info, Late, Time};
use alloc::{boxed::Box, vec::Vec};

pub(super) static INFO: Info = Info {
    id: "porta",
    name: "Porta",
    family: Family::Order,
    params: &[
        gear("modo", "Modo", &["Porta", "Abbassa piano piano", "Fa posto"]),
        num("da", "Solo sopra", "Hz", 20.0, 5000.0, 20.0),
        num("fino", "Solo sotto", "Hz", 100.0, 20_000.0, 20_000.0),
        num("apre", "Apre a", "dB", -80.0, 0.0, -32.0),
        num("chiude", "Chiude a", "dB", -80.0, 0.0, -38.0),
        num("rapporto", "Rapporto", "a 1", 1.0, 10.0, 2.0),
        num("apre_in", "Apre in", "ms", 0.05, 100.0, 0.2),
        num("resta", "Resta aperta", "ms", 0.0, 2000.0, 90.0),
        num("chiude_in", "Chiude in", "ms", 5.0, 4000.0, 140.0),
        num("lascia", "Chiusa lascia", "dB", -80.0, 0.0, -30.0),
        num("prima", "Si accorge prima", "ms", 0.0, 10.0, 0.0),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Gate { rate, ear: Ear::new(), hold: Late::new(0), mode: 0, open: 1.0, close: 1.0, ratio: 1.0, floor: 0.0, rest: 0, up: 0.0, down: 1.0, fall: follow(rate, 12.0), env: 0.0, left: 0, on: false, g: 1.0, hit: None }),
};

struct Gate {
    rate: f32,
    ear: Ear,
    hold: Late,
    mode: usize,
    open: f32,
    close: f32,
    ratio: f32,
    floor: f32,
    rest: usize,
    /// Il guadagno sale verso uno con `up` e scende di `down` a ogni campione, cioè di tanti dB al secondo.
    up: f32,
    down: f32,
    fall: f32,
    env: f32,
    left: usize,
    on: bool,
    g: f32,
    hit: Option<(usize, f32)>,
}

impl Core for Gate {
    fn set(&mut self, v: &[f32]) {
        self.mode = v[0] as usize;
        self.ear.set(self.rate, v[1], v[2].max(v[1]));
        (self.open, self.close, self.ratio) = (db(v[3]), db(v[4].min(v[3])), v[5]);
        self.floor = if v[9] <= -80.0 { 0.0 } else { db(v[9]) };
        self.rest = (v[7] * self.rate / 1000.0) as usize;
        // Chi fa posto si abbassa in fretta e torna con calma.
        let (up, down) = if self.mode == 2 { (v[8], v[6]) } else { (v[6], v[8]) };
        self.up = 1.0 - follow(self.rate, up / 2.0);
        self.down = db(v[9].min(-1.0) * 1000.0 / (down * self.rate));
        let n = (v[10] * self.rate / 1000.0) as usize;
        if n != self.hold.len() {
            self.hold = Late::new(n);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        self.hit = None;
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let k = self.ear.tick([key[0][i], key[1][i]]);
            self.env = k[0].abs().max(k[1].abs()).max(self.env * self.fall);
            if self.env >= self.open {
                if !self.on {
                    self.hit = self.hit.or(Some((i, self.env)));
                }
                (self.on, self.left) = (true, self.rest);
            } else if self.env >= self.close && self.on {
                self.left = self.rest;
            } else if self.left > 0 {
                self.left -= 1;
            } else {
                self.on = false;
            }
            let to = match (self.mode, self.on) {
                (2, on) => if on { self.floor } else { 1.0 },
                (_, true) => 1.0,
                (0, _) => self.floor,
                _ => pow((self.env / self.open).clamp(1e-6, 1.0), self.ratio - 1.0).max(self.floor),
            };
            self.g = if to > self.g { self.g + (to - self.g) * self.up } else { (self.g * self.down).max(to) };
            let x = self.hold.tick([*l, *r]);
            (*l, *r) = (x[0] * self.g, x[1] * self.g);
        }
    }

    fn delay(&self) -> usize {
        self.hold.len()
    }

    fn gain(&self, _: usize) -> f32 {
        to_db(self.g).max(-80.0)
    }

    fn hit(&self) -> Option<(usize, f32)> {
        self.hit
    }

    fn reset(&mut self) {
        self.ear.reset();
        self.hold.reset();
        (self.env, self.left, self.on, self.g) = (0.0, 0, false, 1.0);
    }
}

/// «Impara i colpi»: sente chi suona e trova da sé le due soglie, fra i colpi e quello che c'è in mezzo.
/// Torna i valori da dare a `Fx::load`, o niente se non sente differenze.
pub fn learn(l: &[f32], r: &[f32], rate: f32) -> Option<[(usize, f32); 2]> {
    let win = (rate as usize / 100).max(1);
    let level = |l: &[f32], r: &[f32]| to_db(l.iter().chain(r).fold(0f32, |m, x| m.max(x.abs()))).max(-80.0);
    let v: Vec<f32> = l.chunks(win).zip(r.chunks(win)).map(|(l, r)| level(l, r)).collect();
    // Un colpo è una salita netta; il resto è il fondo.
    let hits = v.windows(3).filter(|w| w[1] > w[0] + 6.0 || w[2] > w[0] + 6.0).map(|w| w[1].max(w[2]));
    let low = hits.fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.min(x))))?;
    let mut rest = v;
    rest.sort_by(f32::total_cmp);
    let floor = rest[rest.len() / 2].min(low - 6.0);
    let open = (low - (low - floor) * 0.4).clamp(-80.0, 0.0);
    Some([(3, open), (4, (open - 6.0).max(-80.0))])
}
