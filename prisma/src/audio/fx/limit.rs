//! Limitatore: nessun picco oltre il tetto, nemmeno fra un campione e l'altro (BS.1770, quattro volte la
//! frequenza). Guarda avanti e abbassa prima, con una curva morbida, così non gracchia.
use super::super::math::*;
use super::{dot, follow, num, pick, Core, Family, Info, Late, Time};
use alloc::{boxed::Box, vec, vec::Vec};
use core::f32::consts::PI;

const AUTO: &[&str] = &["Da solo", "A mano"];

pub(super) static INFO: Info = Info {
    id: "limitatore",
    name: "Limitatore",
    family: Family::Volume,
    params: &[
        num("spinta", "Spinta", "dB", 0.0, 30.0, 0.0),
        num("tetto", "Tetto", "dB", -24.0, 0.0, -1.0),
        pick("carattere", "Carattere", &["Trasparente", "Morbido", "Deciso"]),
        pick("attacco_da", "Attacco", AUTO),
        num("attacco", "Attacco", "ms", 0.2, 10.0, 3.0),
        pick("ritorno_da", "Ritorno", AUTO),
        num("ritorno", "Ritorno", "ms", 5.0, 1000.0, 80.0),
        num("insieme", "Sinistra e destra insieme", "%", 0.0, 100.0, 100.0),
        pick("precisione", "Precisione", &["4 volte", "Solo i campioni"]),
        pick("bit", "Bit finali", &["Tutti", "24, sfumati", "16, sfumati"]),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Limit::new(rate)),
};

/// Punti per ognuna delle tre posizioni fra due campioni.
const TAPS: usize = 24;

/// Il picco vero di due canali: anche fra un campione e l'altro.
pub(super) struct Peak {
    sinc: [[f32; TAPS]; 3],
    /// Ogni campione due volte, così gli ultimi `TAPS` sono sempre in fila.
    past: [[f32; 2 * TAPS]; 2],
    /// L'ultimo punto fra i due campioni di prima.
    last: [f32; 2],
    at: usize,
    /// Se no guarda solo i campioni.
    exact: bool,
    /// Sotto questa ampiezza bastano i campioni; `near`: per quanto ancora un campione più forte è nel filtro.
    care: f32,
    near: [usize; 2],
}

impl Peak {
    pub fn new() -> Peak {
        // Seno cardinale con finestra di Kaiser (β = 6), fra un campione e l'altro.
        let bessel = |x: f32| (1..16).rev().fold(1.0, |s, k| 1.0 + s * x * x / (4 * k * k) as f32);
        let sinc = core::array::from_fn(|p| {
            let mut h: [f32; TAPS] = core::array::from_fn(|i| {
                let x = i as f32 - (TAPS / 2 - 1) as f32 - (p + 1) as f32 / 4.0;
                let u = x / (TAPS / 2) as f32;
                sin(PI * x) / (PI * x) * bessel(6.0 * sqrt((1.0 - u * u).max(0.0))) / bessel(6.0)
            });
            let sum: f32 = h.iter().sum();
            h.iter_mut().for_each(|h| *h /= sum);
            h
        });
        Peak { sinc, past: [[0.0; 2 * TAPS]; 2], last: [0.0; 2], at: 0, exact: true, care: 0.0, near: [0; 2] }
    }

    /// Il punto più alto attorno a mezzo filtro fa.
    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        self.at = (self.at + TAPS - 1) % TAPS;
        core::array::from_fn(|c| {
            let p = &mut self.past[c];
            (p[self.at], p[self.at + TAPS]) = (x[c], x[c]);
            self.near[c] = if x[c].abs() > self.care { TAPS } else { self.near[c].saturating_sub(1) };
            let line = &p[self.at..self.at + TAPS];
            let (now, next) = (line[TAPS / 2], line[TAPS / 2 - 1]);
            if !self.exact {
                return now.abs().max(next.abs());
            }
            // Lontano dal tetto non serve sapere quanto salga l'onda fra un campione e l'altro.
            if self.near[c] == 0 {
                self.last[c] = 0.0;
                return now.abs().max(next.abs());
            }
            let [c3, c2, c1] = self.sinc.each_ref().map(|h| dot(h, line));
            let y = [core::mem::replace(&mut self.last[c], c3), now, c1, c2, c3, next].map(f32::abs);
            // La punta della parabola che passa per tre punti vicini.
            y.windows(3).fold(y[5], |top, w| {
                let bend = 2.0 * w[1] - w[0] - w[2];
                let tip = if w[1] >= w[0] && w[1] >= w[2] && bend > 0.0 { (w[2] - w[0]) * (w[2] - w[0]) / (8.0 * bend) } else { 0.0 };
                top.max(w[1] + tip)
            })
        })
    }
}

struct Limit {
    rate: f32,
    peak: Peak,
    drive: [f32; 2],
    roof: f32,
    link: f32,
    rel: f32,
    slow: Option<[f32; 2]>,
    k: f32,
    side: [Side; 2],
    hold: Late,
    grain: f32,
    rng: Rng,
    t: u32,
    w: usize,
}

/// Il guadagno di un lato: il più basso che serve nella finestra che si vede avanti, poi due medie mobili
/// in fila lunghe in tutto quanto la finestra, che arrivano giuste sul picco senza spigoli.
#[derive(Clone)]
struct Side {
    q: Vec<(u32, f32)>,
    head: usize,
    n: usize,
    env: f32,
    long: f32,
    soft: [(Vec<f32>, usize, f64); 2],
    now: f32,
}

impl Side {
    fn new(w: usize) -> Side {
        let a = (w / 2).max(1);
        let soft = [a, (w + 1).saturating_sub(a).max(1)].map(|n| (vec![0.0; n], 0, 0.0));
        Side { q: vec![(0, 0.0); w + 2], head: 0, n: 0, env: 0.0, long: 0.0, soft, now: 0.0 }
    }

    /// `x`: dB da togliere, ora visti e da dare fra `w` campioni.
    fn tick(&mut self, t: u32, w: usize, x: f32, rel: f32, slow: Option<[f32; 2]>) -> f32 {
        let cap = self.q.len();
        while self.n > 0 && self.q[(self.head + self.n - 1) % cap].1 <= x {
            self.n -= 1;
        }
        self.q[(self.head + self.n) % cap] = (t, x);
        self.n += 1;
        while t.wrapping_sub(self.q[self.head].0) as usize > w {
            self.head = (self.head + 1) % cap;
            self.n -= 1;
        }
        let top = self.q[self.head].1;
        let floor = match slow {
            Some([learn, forget]) => {
                self.long = top + (self.long - top) * if top > self.long { learn } else { forget };
                top.max(self.long * 0.7)
            }
            None => top,
        };
        self.env = top.max(floor + (self.env - floor) * rel);
        let mut y = self.env;
        for (b, i, sum) in &mut self.soft {
            *sum += (y - core::mem::replace(&mut b[*i], y)) as f64;
            *i += 1;
            if *i == b.len() {
                *i = 0;
                *sum = b.iter().map(|v| *v as f64).sum();
            }
            y = (*sum / b.len() as f64) as f32;
        }
        self.now = y;
        y
    }
}

impl Limit {
    fn new(rate: f32) -> Limit {
        Limit { rate, peak: Peak::new(), drive: [1.0; 2], roof: 1.0, link: 1.0, rel: 0.0, slow: None, k: follow(rate, 5.0), side: [Side::new(1), Side::new(1)], hold: Late::new(0), grain: 0.0, rng: Rng(0x5EED), t: 0, w: 0 }
    }
}

impl Core for Limit {
    fn set(&mut self, v: &[f32]) {
        let kind = v[2] as usize;
        self.drive[1] = db(v[0]);
        self.peak.exact = v[8] < 0.5;
        self.grain = [0.0, 1.0 / 8_388_608.0, 1.0 / 32_768.0][v[9] as usize];
        // Il tetto lascia posto alla sfumatura finale e a quel poco che il filtro non vede.
        self.roof = db(v[1] - if self.peak.exact { 0.05 } else { 0.0 }) - self.grain * 1.5;
        self.peak.care = self.roof * 0.5;
        self.link = v[7] / 100.0;
        let ahead = if v[3] > 0.5 { v[4] } else { [3.0, 6.0, 1.0][kind] };
        self.rel = follow(self.rate, if v[5] > 0.5 { v[6] } else { [60.0, 150.0, 25.0][kind] });
        self.slow = (v[5] < 0.5).then(|| [follow(self.rate, 300.0), follow(self.rate, 900.0)]);
        let w = ((ahead * self.rate / 1000.0) as usize).max(2);
        if w != self.w {
            self.w = w;
            self.side = [Side::new(w), Side::new(w)];
            self.hold = Late::new(w + TAPS / 2 - 1);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: [&[f32]; 2], _: &Time) {
        for (l, r) in l.iter_mut().zip(r) {
            self.drive[0] = self.drive[1] + (self.drive[0] - self.drive[1]) * self.k;
            let x = [*l * self.drive[0], *r * self.drive[0]];
            let need = self.peak.tick(x).map(|p| if p > self.roof { to_db(p / self.roof) } else { 0.0 });
            let top = need[0].max(need[1]);
            self.t = self.t.wrapping_add(1);
            let x = self.hold.tick(x);
            let mut y = [0.0; 2];
            for c in 0..2 {
                if c == 1 && self.link >= 1.0 {
                    self.side[1].now = self.side[0].now;
                } else {
                    let n = need[c] + (top - need[c]) * self.link;
                    self.side[c].tick(self.t, self.w, n, self.rel, self.slow);
                }
                let cut = self.side[c].now;
                y[c] = if cut < 1e-5 { x[c] } else { x[c] * db(-cut) };
                if self.grain > 0.0 {
                    let noise = (self.rng.f() + self.rng.f()) * 0.5;
                    y[c] = round(y[c] / self.grain + noise) * self.grain;
                }
            }
            (*l, *r) = (y[0], y[1]);
        }
    }

    fn delay(&self) -> usize {
        self.hold.len()
    }

    fn gain(&self, k: usize) -> f32 {
        -self.side[k.min(1)].now
    }

    fn curve(&self, _: Option<usize>, x: f32) -> f32 {
        (x + to_db(self.drive[1])).min(to_db(self.roof))
    }

    fn reset(&mut self) {
        self.peak = Peak { exact: self.peak.exact, care: self.peak.care, ..Peak::new() };
        self.side = [Side::new(self.w), Side::new(self.w)];
        self.hold.reset();
    }
}
