//! Eco: due ritardi in anello, così il dondolo e il passaggio da una parte all'altra sono lo stesso giro.
//! A ogni salto il suono perde bassi e acuti, si scioglie e, col nastro, si scalda.
use super::super::{dsp::*, math::*};
use super::{follow, gear, num, pick, Core, Duck, Family, Info, Time};
use alloc::boxed::Box;
use core::f32::consts::TAU;

pub(super) static INFO: Info = Info {
    id: "eco",
    name: "Eco",
    family: Family::Space,
    params: &[
        gear("carattere", "Carattere", &["Nastro", "Vecchio pedale", "Pulito", "Al contrario"]),
        gear("va", "Va", &["Dove va il suono", "Da una parte all'altra", "Al centro"]),
        pick("a_tempo", "Ogni", &["A tempo", "Libero"]),
        num("ogni", "Ogni", "sedicesimi", 0.25, 32.0, 3.0),
        num("ms", "Ogni", "ms", 1.0, 4000.0, 350.0),
        num("torna", "Torna indietro", "%", 0.0, 110.0, 45.0),
        num("bassi", "Perde i bassi sotto", "Hz", 20.0, 1000.0, 120.0),
        num("acuti", "Perde gli acuti sopra", "Hz", 500.0, 20_000.0, 6000.0),
        num("oscilla", "Oscilla", "%", 0.0, 100.0, 15.0),
        num("scioglie", "Si scioglie", "%", 0.0, 100.0, 0.0),
        num("dondola", "Dondola", "%", 50.0, 75.0, 50.0),
        num("largo", "Largo", "%", 0.0, 150.0, 100.0),
        num("parte", "Si fa da parte", "dB", 0.0, 24.0, 0.0),
        pick("tieni", "Tienilo", &["No", "Sì"]),
    ],
    each: &[],
    n: 0,
    mix: 0.3,
    adds: true,
    make: |rate| Box::new(Echo { rate, v: [0.0; 14], hops: [Hop::new(rate), Hop::new(rate)], duck: Duck::default(), wow: [0.0; 2], back: [0.0; 2], feed: 0.0, open: 1.0, bpm: 120.0 }),
};

/// Un salto dell'anello, stereo.
struct Hop {
    line: [Line; 2],
    room: usize,
    /// Ritardo chiesto, attuale e di partenza, e a che punto è il passaggio (0 = finito).
    to: f32,
    now: f32,
    from: f32,
    fade: f32,
    cut: [Biquad; 2],
    melt: [[Line; 3]; 2],
    /// A che punto del pezzo al contrario.
    at: f32,
}

/// Le tre lunghezze che sciolgono il suono, in ms, diverse a sinistra e a destra.
const MELT: [[f32; 3]; 2] = [[7.3, 13.1, 23.9], [8.9, 11.7, 26.3]];

impl Hop {
    fn new(rate: f32) -> Hop {
        let melt = MELT.map(|m| m.map(|ms| Line::new((ms * rate / 1000.0) as usize)));
        Hop { line: [Line::new(1), Line::new(1)], room: 0, to: 1.0, now: 0.0, from: 1.0, fade: 0.0, cut: [Biquad::default(); 2], melt, at: 0.0 }
    }

    #[inline]
    fn read(&mut self, kind: usize, wow: f32, rate: f32) -> [f32; 2] {
        let get = |l: &[Line; 2], d: f32| [l[0].read(d), l[1].read(d)];
        if kind == 3 {
            // L'ultimo pezzo, letto all'indietro; ai bordi sfuma per non schioccare.
            self.at = if self.at + 1.0 >= self.to { 0.0 } else { self.at + 1.0 };
            let edge = (self.at.min(self.to - self.at) / (0.006 * rate)).min(1.0);
            return get(&self.line, 1.0 + 2.0 * self.at).map(|x| x * edge * (2.0 - edge));
        }
        if kind == 2 {
            // Il pulito cambia tempo in dissolvenza, senza miagolare.
            if self.fade <= 0.0 && self.to != self.now {
                (self.from, self.now, self.fade) = (self.now, self.to, 1.0);
            }
            let x = get(&self.line, self.now + wow);
            if self.fade <= 0.0 {
                return x;
            }
            self.fade -= 1.0 / (0.03 * rate);
            let (old, k) = (get(&self.line, self.from + wow), self.fade.max(0.0));
            return [x[0] + (old[0] - x[0]) * k, x[1] + (old[1] - x[1]) * k];
        }
        // Nastro e pedale scivolano da un tempo all'altro, e si sente.
        self.now += (self.to - self.now).clamp(-0.5, 0.5) * if (self.to - self.now).abs() < 1.0 { 0.01 } else { 1.0 };
        get(&self.line, self.now + wow)
    }

    /// Che cosa perde il suono a ogni giro.
    #[inline]
    fn wear(&mut self, x: [f32; 2], melt: f32, rate: f32) -> [f32; 2] {
        let mut x = x;
        for c in 0..2 {
            x[c] = self.cut.iter_mut().fold(x[c], |x, f| f.tick(c, x));
            if melt > 0.0 {
                let dry = x[c];
                for (l, ms) in self.melt[c].iter_mut().zip(MELT[c]) {
                    let d = l.read(ms * rate / 1000.0);
                    let v = x[c] + d * melt;
                    l.push(v);
                    x[c] = d - v * melt;
                }
                // Appena aperto si mescola al suono di prima: da solo lo sposterebbe di colpo.
                x[c] = dry + (x[c] - dry) * (melt * 12.0).min(1.0);
            }
        }
        x
    }
}

struct Echo {
    rate: f32,
    v: [f32; 14],
    hops: [Hop; 2],
    duck: Duck,
    wow: [f32; 2],
    back: [f32; 2],
    feed: f32,
    /// Quanto suono nuovo entra: niente mentre si tiene.
    open: f32,
    bpm: f32,
}

impl Echo {
    fn times(&mut self) {
        let v = &self.v;
        let one = if v[2] < 0.5 { v[3] * 15.0 / self.bpm.clamp(20.0, 400.0) } else { v[4] / 1000.0 } * self.rate;
        for (h, part) in self.hops.iter_mut().zip([v[10], 100.0 - v[10]]) {
            let mut to = (one * part / 50.0).max(2.0);
            // A tempo lentissimo si dimezza: resta sulla griglia.
            while to > h.room as f32 {
                to /= 2.0;
            }
            h.to = to;
            if h.now == 0.0 {
                h.now = to;
            }
        }
    }
}

impl Core for Echo {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        // Posto per il tempo chiesto fino a 60 battiti al minuto.
        let most = if v[2] < 0.5 { v[3] * 0.25 * 1.5 } else { v[4] / 1000.0 * 1.5 };
        // A raddoppi: girando la manopola la memoria cambia di rado.
        let pad = (0.01 * self.rate) as usize;
        let room = ((most.max(1.125) * self.rate) as usize + 11 + pad).next_power_of_two() - 3 - pad;
        for h in &mut self.hops {
            if room > h.room {
                h.line = [0, 1].map(|_| Line::new(room * if v[0] == 3.0 { 2 } else { 1 } + pad));
                h.room = room;
            }
        }
        let high = match v[0] as usize {
            1 => v[7].min(3500.0),
            _ => v[7],
        };
        for h in &mut self.hops {
            h.cut[0].c = Coefs::matched(Filter::HighPass, self.rate, v[6], 0.6, 0.0);
            h.cut[1].c = Coefs::matched(Filter::LowPass, self.rate, high, 0.6, 0.0);
        }
        self.duck.set(self.rate, v[12]);
        self.times();
    }

    fn shape(&self) -> usize {
        // Da «A tempo» a «Libero» il tempo dell'altro sta ancora scivolando, e può non starci.
        self.hops[0].room * 2 + self.v[2] as usize
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], t: &Time) {
        if t.bpm != self.bpm {
            self.bpm = t.bpm;
            self.times();
        }
        let v = self.v;
        let (kind, across, hold) = (v[0] as usize, v[1] as usize, v[13] > 0.5);
        let (feed, melt, wide) = (if hold { 1.0 } else { v[5] / 100.0 }, v[9] / 100.0 * 0.62, v[11] / 100.0);
        let depth = v[8] / 100.0 * [0.0016, 0.0009, 0.0006, 0.0][kind] * self.rate;
        let k = follow(self.rate, 20.0);
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            self.feed = feed + (self.feed - feed) * k;
            self.open = !hold as u8 as f32 + (self.open - !hold as u8 as f32) * k;
            // Un'onda lenta e una svelta, come un nastro che gira storto.
            for (p, hz) in self.wow.iter_mut().zip([0.63, 5.7]) {
                *p = fract(*p + hz / self.rate);
            }
            let wow = if depth > 0.0 { depth * (1.0 + 0.85 * sin(TAU * self.wow[0]) + 0.15 * sin(TAU * self.wow[1])) } else { 0.0 };
            let mut x = [*l * self.open, *r * self.open];
            if across > 0 {
                x = [(x[0] + x[1]) * 0.5; 2];
            }
            let [a, b] = &mut self.hops;
            let (one, two) = (a.read(kind, wow, self.rate), b.read(kind, wow, self.rate));
            for c in 0..2 {
                a.line[c].push(x[c] + self.back[c] * self.feed);
            }
            let turn = |h: &mut Hop, x: [f32; 2]| {
                let x = if hold && self.open < 0.001 {
                    x
                } else {
                    let w = h.wear(x, melt, self.rate);
                    [0, 1].map(|c| x[c] + (w[c] - x[c]) * self.open)
                };
                // Il nastro e il pedale non superano mai uno; il pulito solo se torna più di quanto parte.
                if kind < 2 || feed > 0.99 { x.map(|x| if x.abs() > 0.1 { warm(x) } else { x }) } else { x }
            };
            let first = turn(a, one);
            self.back = turn(b, two);
            for c in 0..2 {
                b.line[c].push(first[c] * self.feed);
            }
            let y = if across == 1 { [first[0], self.back[1]] } else { [first[0] + self.back[0], first[1] + self.back[1]] };
            let (m, s) = ((y[0] + y[1]) * 0.5, (y[0] - y[1]) * 0.5 * wide);
            let g = self.duck.tick([key[0][i], key[1][i]]);
            (*l, *r) = ((m + s) * g, (m - s) * g);
        }
    }

    fn reset(&mut self) {
        for h in &mut self.hops {
            h.line.iter_mut().chain(h.melt.iter_mut().flatten()).for_each(Line::clear);
            h.cut.iter_mut().for_each(|f| *f = Biquad::new(f.c));
            (h.now, h.fade, h.at) = (h.to, 0.0, 0.0);
        }
        self.back = [0.0; 2];
    }
}

/// Dritto fino a un decimo, poi piega verso uno.
#[inline]
fn warm(x: f32) -> f32 {
    let o = x.abs() - 0.1;
    (0.1 + 0.9 * tanh(o / 0.9)).copysign(x)
}
