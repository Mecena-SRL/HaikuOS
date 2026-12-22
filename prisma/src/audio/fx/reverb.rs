//! Riverbero: un posto con le sue misure. Le prime riflessioni vengono dalla geometria (chi suona e chi
//! ascolta fra sei muri), la coda da sedici ritardi intrecciati che non perdono niente se non quello che
//! perdono i muri, una durata per altezza. In più la piastra, la molla e il suono di un luogo vero.
use super::super::{dsp::*, math::*};
use super::{conv::Conv, follow, gear, num, pick, Core, Duck, Family, Info, Time};
use alloc::{boxed::Box, vec, vec::Vec};
use core::f32::consts::TAU;

pub(super) static INFO: Info = Info {
    id: "riverbero",
    name: "Riverbero",
    family: Family::Space,
    params: &[
        gear("tipo", "Tipo", &["Stanza", "Sala", "Piastra", "Molla", "Luogo vero"]),
        num("grande", "Grandezza", "m³", 10.0, 20_000.0, 640.0),
        num("dura", "Dura", "s", 0.1, 20.0, 2.2),
        num("bassi", "Bassi", "%", 30.0, 300.0, 120.0),
        num("acuti", "Acuti", "%", 5.0, 150.0, 50.0),
        num("dopo", "Parte dopo", "ms", 0.0, 250.0, 10.0),
        num("distanza", "Distanza", "m", 0.5, 40.0, 7.0),
        pick("muri", "Muri", &["Legno", "Pietra", "Mattoni", "Vetro", "Tende"]),
        num("largo", "Largo", "%", 0.0, 150.0, 100.0),
        num("parte", "Si fa da parte", "dB", 0.0, 24.0, 0.0),
        num("taglia", "Taglia la coda", "ms", 0.0, 2000.0, 0.0),
        pick("congela", "Congela", &["No", "Sì"]),
    ],
    each: &[],
    n: 0,
    mix: 0.25,
    adds: true,
    make: |rate| Box::new(Reverb::new(rate)),
};

/// Di ogni muro: quanto rimanda, e quanto allunga o accorcia i bassi e gli acuti.
const WALLS: [[f32; 3]; 5] = [[0.82, 0.85, 0.85], [0.95, 1.15, 1.0], [0.9, 1.0, 0.9], [0.93, 0.7, 1.15], [0.55, 1.0, 0.45]];
const LINES: usize = 16;
const SOUND: f32 = 343.0;

/// Una riflessione: dopo quanti campioni, e quanto forte a sinistra e a destra.
type Tap = (usize, [f32; 2]);

struct Reverb {
    rate: f32,
    v: [f32; 12],
    /// Sinistra, destra e la loro media, da cui nascono le riflessioni.
    pre: [Line; 3],
    taps: Vec<Tap>,
    /// «Parte dopo» in campioni: ci scivola.
    after: f32,
    early: f32,
    soft: [f32; 2],
    dull: f32,
    /// Passa-tutto in fila che sciolgono: i primi quattro la coda, gli altri due le riflessioni.
    blur: [[(Line, f32); 6]; 2],
    lines: Vec<Line>,
    len: [f32; LINES],
    next: [f32; LINES],
    /// Per ogni ritardo: guadagno dei medi, e quanto cambiano i bassi e gli acuti.
    loss: [[f32; 3]; LINES],
    lp: [[f32; 2]; LINES],
    k: [f32; 2],
    late: f32,
    lfo: f32,
    /// Sfuma mentre il posto cambia misura.
    veil: f32,
    open: f32,
    duck: Duck,
    env: f32,
    quiet: f32,
    gate: f32,
    springs: [Spring; 2],
    place: Option<Conv>,
}

impl Reverb {
    fn new(rate: f32) -> Reverb {
        let ms = |x: f32| (x * rate / 1000.0) as usize;
        let blur = [[4.77, 3.6, 12.73, 9.31, 1.9, 5.21], [4.61, 3.83, 12.21, 9.83, 2.17, 4.93]].map(|c| c.map(|d| (Line::new(ms(d)), d * rate / 1000.0)));
        Reverb {
            rate,
            v: [0.0; 12],
            pre: [250.0, 250.0, 600.0].map(|d| Line::new(ms(d) + 2)),
            taps: Vec::with_capacity(24),
            after: -1.0,
            early: 0.0,
            soft: [0.0; 2],
            dull: 0.0,
            blur,
            lines: (0..LINES).map(|_| Line::new(ms(150.0))).collect(),
            len: [0.0; LINES],
            next: [0.0; LINES],
            loss: [[0.0; 3]; LINES],
            lp: [[0.0; 2]; LINES],
            k: [1.0 - exp(-TAU * 250.0 / rate), 1.0 - exp(-TAU * 4000.0 / rate)],
            late: 0.0,
            lfo: 0.0,
            veil: 1.0,
            open: 1.0,
            duck: Duck::default(),
            env: 0.0,
            quiet: 0.0,
            gate: 1.0,
            springs: [Spring::new(rate), Spring::new(rate)],
            place: None,
        }
    }

    /// Le riflessioni di primo e secondo ordine in una stanza di `volume` m³, relative al suono diretto.
    fn walls(&mut self, volume: f32, far: f32, back: f32) {
        let a = pow(volume / 2.08, 1.0 / 3.0);
        let room = [1.3 * a, 1.6 * a, a];
        let far = far.min(room[1] * 0.8);
        let ear = [room[0] * 0.53, room[1] * 0.1 + far, (room[2] * 0.5).min(1.6)];
        let who = [room[0] * 0.46, room[1] * 0.1, (room[2] * 0.5).min(1.5)];
        let most = 0.33 * self.rate;
        self.taps.clear();
        for n in 0..125 {
            let i = [n % 5 - 2, n / 5 % 5 - 2, n / 25 - 2];
            let bounces: i32 = i.iter().map(|i: &i32| i.abs()).sum();
            if !(1..=2).contains(&bounces) {
                continue;
            }
            let p: [f32; 3] = core::array::from_fn(|c| i[c] as f32 * room[c] + if i[c] % 2 == 0 { who[c] } else { room[c] - who[c] } - ear[c]);
            let d = sqrt(p.iter().map(|x| x * x).sum());
            let g = far / d * if bounces == 1 { back } else { back * back };
            // Più strada fa, più ne finisce nella coda invece che in un'eco netta.
            let g = g * exp(-(d - far).max(0.0) / 25.0);
            // Da che parte arriva: un lato non sente mai zero, come una testa vera.
            let side = p[0] / d;
            let late = (d - far).max(0.0) / SOUND * self.rate;
            self.taps.push((late.min(most) as usize + 1, [g * sqrt(0.5 - 0.4 * side), g * sqrt(0.5 + 0.4 * side)]));
        }
    }
}

impl Core for Reverb {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        let [back, low, high] = WALLS[v[7] as usize];
        let (kind, volume) = (v[0] as usize, v[1]);
        let a = pow(volume / 2.08, 1.0 / 3.0);
        // Quanta strada fa in media il suono fra un muro e l'altro: 4V/S.
        let path = 4.0 * volume / (2.0 * a * a * (1.3 + 1.6 + 2.08)) / SOUND;
        let mean = match kind {
            0 => (path * 1.2).clamp(0.008, 0.05),
            2 => (0.012 * pow(volume / 640.0, 0.15)).clamp(0.008, 0.02),
            _ => (path * 2.0).clamp(0.022, 0.08),
        };
        let mut sum = 0.0;
        for i in 0..LINES {
            // Lunghezze in progressione, scompigliate un poco: nessuna è multipla di un'altra.
            let x = mean * 0.58 * pow(2.9, (i as f32 + 0.37 * fract(i as f32 * 0.618)) / (LINES - 1) as f32);
            self.next[i] = floor((x * self.rate).min(0.148 * self.rate)) + 1.0;
            sum += self.next[i];
            let g = |s: f32| pow(10.0, -3.0 * self.next[i] / (self.rate * s.max(0.05)));
            let mid = g(v[2]);
            self.loss[i] = [mid, g(v[2] * v[3] / 100.0 * low) - mid, g(v[2] * v[4] / 100.0 * high) - mid];
        }
        if self.len[0] == 0.0 {
            self.len = self.next;
        }
        // Più si è lontani, più la coda copre le prime riflessioni.
        self.walls(volume, v[6], back);
        let direct: f32 = self.taps.iter().map(|t| (t.1[0] * t.1[0] + t.1[1] * t.1[1]) * 0.5).sum();
        let field = v[6].min(1.28 * a) / (0.057 * sqrt(volume / v[2]));
        let (e, f) = if kind == 2 { (0.0, 1.0) } else { (1.0, field * 0.35) };
        let level = 1.0 / sqrt(e * direct + f * f);
        self.early = e * level;
        self.dull = 1.0 - exp(-TAU * (3000.0 + 9000.0 * high).min(self.rate * 0.4) / self.rate);
        self.late = f * level / sqrt(2.0 * v[2] * self.rate / (13.8 * sum));
        self.duck.set(self.rate, v[9]);
        for (i, s) in self.springs.iter_mut().enumerate() {
            s.set(self.rate, i as f32, volume, v[2], v[4]);
        }
    }

    fn sound(&mut self, l: &[f32], r: &[f32]) {
        // Ogni luogo suona forte uguale.
        let e: f32 = l.iter().chain(r).map(|x| x * x).sum::<f32>() * 0.5;
        let g = 1.0 / sqrt(e.max(1e-9));
        let fit = |x: &[f32]| x.iter().map(|x| x * g).collect::<Vec<f32>>();
        self.place = Some(Conv::new(&fit(l), &fit(r)));
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        let v = self.v;
        let (kind, freeze, wide) = (v[0] as usize, v[11] > 0.5, v[8] / 100.0);
        let want = v[5] * self.rate / 1000.0;
        if self.after < 0.0 {
            self.after = want;
        }
        let near = 1.0 - follow(self.rate, 5.0);
        let melt = [0.5, 0.62, 0.7, 0.0, 0.0][kind];
        let step = 1.0 / (0.012 * self.rate);
        let fall = follow(self.rate, 60.0);
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let heard = [key[0][i], key[1][i]];
            let off = want - self.after;
            self.after = if off.abs() < 0.01 { want } else { self.after + off * near };
            let after = self.after;
            self.open = (self.open + if freeze { -step } else { step }).clamp(0.0, 1.0);
            self.pre[0].push(*l);
            self.pre[1].push(*r);
            self.pre[2].push((*l + *r) * 0.5);
            let x: [f32; 2] = core::array::from_fn(|c| self.pre[c].read(after + 1.0) * self.open);
            let mut y = match (kind, &mut self.place) {
                (3, _) => {
                    let m = (x[0] + x[1]) * 0.5;
                    let (a, b) = (self.springs[0].tick(m, freeze), self.springs[1].tick(m, freeze));
                    [a + 0.4 * b, b + 0.4 * a]
                }
                (4, Some(p)) => p.tick(x),
                _ => self.field(x, after, melt, freeze, step),
            };
            let (m, s) = ((y[0] + y[1]) * 0.5, (y[0] - y[1]) * 0.5 * wide);
            y = [m + s, m - s];
            let mut g = self.duck.tick(heard);
            if v[10] > 0.0 {
                self.env = heard[0].abs().max(heard[1].abs()).max(self.env * fall);
                self.quiet = if self.env > 0.01 { 0.0 } else { self.quiet + 1.0 };
                self.gate = (self.gate + if self.quiet > v[10] * self.rate / 1000.0 { -0.4 } else { 2.0 } * step).clamp(0.0, 1.0);
                g *= self.gate * self.gate;
            }
            (*l, *r) = (y[0] * g, y[1] * g);
        }
    }

    fn reset(&mut self) {
        self.pre.iter_mut().chain(&mut self.lines).chain(self.blur.iter_mut().flatten().map(|b| &mut b.0)).for_each(Line::clear);
        self.springs.iter_mut().for_each(Spring::reset);
        self.place.iter_mut().for_each(Conv::reset);
        (self.lp, self.soft, self.len, self.veil, self.after) = ([[0.0; 2]; LINES], [0.0; 2], self.next, 1.0, -1.0);
    }
}

impl Reverb {
    /// Prime riflessioni e coda.
    #[inline]
    fn field(&mut self, x: [f32; 2], after: f32, melt: f32, freeze: bool, step: f32) -> [f32; 2] {
        if self.len != self.next {
            self.veil -= step;
            if self.veil <= 0.0 {
                self.len = self.next;
            }
        } else if self.veil < 1.0 {
            self.veil = (self.veil + step).min(1.0);
        }
        let mut early = [0.0; 2];
        if self.early > 0.0 {
            for (d, g) in &self.taps {
                let x = if fract(after) == 0.0 { self.pre[2].at(after as usize + d) } else { self.pre[2].read(after + *d as f32) };
                early = [early[0] + x * g[0], early[1] + x * g[1]];
            }
            for (s, e) in self.soft.iter_mut().zip(&mut early) {
                *s += (*e - *s) * self.dull;
                *e = *s * self.open * self.early * core::f32::consts::SQRT_2;
            }
        }
        let mut x = x;
        for c in 0..2 {
            let (tail, first) = self.blur[c].split_at_mut(4);
            for (x, b, g) in [(&mut x[c], tail, melt), (&mut early[c], first, 0.55)] {
                for (l, d) in b {
                    let o = l.read(*d);
                    let v = *x - o * g;
                    l.push(v);
                    *x = o + v * g;
                }
            }
        }
        self.lfo = fract(self.lfo + 0.7 / self.rate);
        let (sway, turn) = sincos(TAU * self.lfo);
        let deep = if freeze { 0.0 } else { 0.00012 * self.rate };
        let mut s = [0f32; LINES];
        for i in 0..LINES {
            // Quattro ritardi respirano appena: tolgono il suono di metallo.
            let (l, d) = (&self.lines[i], self.len[i]);
            let y = match i {
                3 => l.read(d + deep * (1.0 + sway)),
                6 => l.read(d + deep * (1.0 - sway)),
                9 => l.read(d + deep * (1.0 + turn)),
                12 => l.read(d + deep * (1.0 - turn)),
                _ => l.at(d as usize),
            };
            if freeze {
                s[i] = y;
                continue;
            }
            let (lp, loss) = (&mut self.lp[i], &self.loss[i]);
            lp[0] += (y - lp[0]) * self.k[0];
            lp[1] += (y - lp[1]) * self.k[1];
            s[i] = y * loss[0] + lp[0] * loss[1] + (y - lp[1]) * loss[2];
        }
        let mut late = [0.0; 2];
        for (i, s) in s.iter().enumerate() {
            late[i & 1] += if i & 6 == 2 || i & 6 == 4 { -s } else { *s };
        }
        // Hadamard: ogni ritardo torna in tutti, e l'energia resta quella.
        let mut h = 1;
        while h < LINES {
            for i in (0..LINES).filter(|i| i & h == 0) {
                (s[i], s[i + h]) = (s[i] + s[i + h], s[i] - s[i + h]);
            }
            h *= 2;
        }
        const IN: f32 = 0.353_553_4;
        for (i, (l, s)) in self.lines.iter_mut().zip(s).enumerate() {
            l.push(s * 0.25 + x[i & 1] * if i & 4 == 0 { IN } else { -IN });
        }
        let g = self.late * IN * self.veil;
        [early[0] + late[0] * g, early[1] + late[1] * g]
    }
}

/// Quanti passa-tutto fanno il «ciuf» di una molla.
const COILS: usize = 64;

/// Una molla: un giro in cui gli acuti arrivano dopo i bassi, e a ogni giro di più.
struct Spring {
    line: Line,
    len: f32,
    back: f32,
    coil: Vec<[f32; COILS]>,
    at: usize,
    cut: [Biquad; 3],
    turn: f32,
    level: f32,
}

impl Spring {
    fn new(rate: f32) -> Spring {
        let k = (rate / 8600.0) as usize;
        Spring { line: Line::new((0.12 * rate) as usize), len: 1.0, back: 0.0, coil: vec![[0.0; COILS]; k.max(1)], at: 0, cut: [Biquad::default(); 3], turn: 0.0, level: 1.0 }
    }

    fn set(&mut self, rate: f32, side: f32, volume: f32, secs: f32, high: f32) {
        self.len = (0.031 + 0.0067 * side) * pow(volume / 640.0, 0.2).clamp(0.5, 2.0) * rate;
        let pass = self.len + (COILS * self.coil.len()) as f32 * 0.24;
        self.back = -pow(10.0, -3.0 * pass / (rate * secs));
        self.level = sqrt(1.0 - self.back * self.back) * 1.3;
        let hz = (2600.0 + 34.0 * high).min(4200.0);
        self.cut[0].c = Coefs::matched(Filter::LowPass, rate, hz, 0.5412, 0.0);
        self.cut[1].c = Coefs::matched(Filter::LowPass, rate, hz, 1.3066, 0.0);
        self.cut[2].c = Coefs::matched(Filter::HighPass, rate, 90.0, 0.7071, 0.0);
    }

    fn tick(&mut self, x: f32, freeze: bool) -> f32 {
        const A: f32 = 0.62;
        let mut y = x + self.turn * if freeze { self.back.signum() } else { self.back };
        for z in &mut self.coil[self.at] {
            let o = *z + A * y;
            *z = y - A * o;
            y = o;
        }
        self.at = (self.at + 1) % self.coil.len();
        self.line.push(y);
        self.turn = self.line.read(self.len);
        self.cut.iter_mut().fold(self.turn, |x, f| f.tick(0, x)) * self.level
    }

    fn reset(&mut self) {
        self.line.clear();
        self.coil.iter_mut().for_each(|c| c.fill(0.0));
        self.cut.iter_mut().for_each(|f| *f = Biquad::new(f.c));
        self.turn = 0.0;
    }
}
