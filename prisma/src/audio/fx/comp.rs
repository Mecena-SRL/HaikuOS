//! Compressore: sei caratteri, un'orecchia che può non sentire i bassi, sguardo in avanti, e quattro bande
//! nella stessa finestra. Il conto è in decibel: quanto togliere, poi quanto in fretta.
use super::super::{dsp::*, math::*};
use super::{follow, gear, num, pick, Core, Ear, Family, Info, Late, Time};
use alloc::boxed::Box;

const YES: &[&str] = &["No", "Sì"];

pub(super) static INFO: Info = Info {
    id: "compressore",
    name: "Compressore",
    family: Family::Volume,
    params: &[
        pick("carattere", "Carattere", &["Pulito", "Dolce", "Valvola", "Deciso", "Colla", "Mano"]),
        gear("bande", "Bande", &["Tutto insieme", "4 bande"]),
        num("soglia", "Soglia", "dB", -60.0, 0.0, -18.0),
        num("rapporto", "Rapporto", "a 1", 1.0, 20.0, 2.0),
        num("piega", "Piega", "dB", 0.0, 24.0, 6.0),
        num("mai", "Mai più di", "dB", 0.0, 60.0, 60.0),
        pick("piano", "Stringe anche il piano", YES),
        num("attacco", "Attacco", "ms", 0.05, 250.0, 12.0),
        num("ritorno", "Ritorno", "ms", 5.0, 2500.0, 120.0),
        pick("solo", "Ritorno da solo", YES),
        num("prima", "Si accorge prima", "ms", 0.0, 10.0, 0.0),
        num("bassi", "Sente i bassi da", "Hz", 20.0, 500.0, 20.0),
        num("insieme", "Sinistra e destra insieme", "%", 0.0, 100.0, 100.0),
        num("recupera", "Recupera", "dB", -24.0, 24.0, 0.0),
        num("taglio1", "Primo taglio", "Hz", 40.0, 400.0, 120.0),
        num("taglio2", "Secondo taglio", "Hz", 300.0, 3000.0, 700.0),
        num("taglio3", "Terzo taglio", "Hz", 2000.0, 14_000.0, 5000.0),
    ],
    each: &[
        num("soglia", "Soglia", "dB", -60.0, 0.0, -22.0),
        num("rapporto", "Rapporto", "a 1", 1.0, 20.0, 2.0),
        num("mai", "Mai più di", "dB", 0.0, 60.0, 60.0),
        num("attacco", "Attacco", "ms", 0.05, 250.0, 20.0),
        num("ritorno", "Ritorno", "ms", 5.0, 2500.0, 120.0),
        num("recupera", "Recupera", "dB", -24.0, 24.0, 0.0),
        gear("sola", "Solo questa", YES),
    ],
    n: 4,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Comp { rate, ear: Ear::new(), hold: Late::new(0), one: Lane::default(), bands: [Lane::default(); 4], multi: false, cuts: [Split::default(); 2], pass: [Biquad::default(); 3], hush: false }),
};

/// Un carattere: su quanti ms sente il volume (0 = il picco), la piega e l'attacco più stretti che accetta,
/// e se il ritorno se lo sceglie da solo.
const CHARACTER: [(f32, f32, f32, bool); 6] = [
    (0.0, 0.0, 0.0, false),
    (8.0, 12.0, 10.0, true),
    (20.0, 20.0, 5.0, true),
    (0.0, 0.0, 0.0, false),
    (12.0, 4.0, 1.0, true),
    (300.0, 10.0, 60.0, true),
];

/// Chi decide quanto togliere: uno per tutto il suono, o uno per banda.
#[derive(Clone, Copy, Default)]
struct Lane {
    limit: f32,
    slope: f32,
    knee: f32,
    range: f32,
    up: bool,
    make_up: f32,
    link: f32,
    hear: f32,
    att: f32,
    rel: f32,
    /// Quanto in fretta impara e dimentica un ritorno che si sceglie da solo.
    slow: Option<[f32; 2]>,
    k: f32,
    /// Quanto regge un picco: serve solo a chi alza il piano, che se no salirebbe fra un'onda e l'altra.
    fall: f32,
    pow: [f32; 2],
    held: [f32; 2],
    long: [f32; 2],
    now: [f32; 2],
    out: f32,
    solo: bool,
}

impl Lane {
    #[allow(clippy::too_many_arguments)]
    fn set(&mut self, rate: f32, kind: usize, limit: f32, ratio: f32, knee: f32, range: f32, att: f32, rel: f32, auto: bool, make_up: f32) {
        let (hear, knee_min, att_min, own) = CHARACTER[kind];
        // «Deciso» stringe da subito e più in fretta di quanto chiesto.
        let quick = if kind == 3 { 0.3 } else { 1.0 };
        (self.limit, self.slope, self.knee, self.range, self.make_up) = (limit, 1.0 / ratio - 1.0, knee.max(knee_min), range, make_up);
        (self.hear, self.att) = (follow(rate, hear), follow(rate, (att * quick).max(att_min)));
        let auto = auto || own;
        self.rel = follow(rate, if auto { 60.0 } else { rel });
        self.slow = auto.then(|| [follow(rate, 400.0), follow(rate, 1500.0)]);
        (self.k, self.fall) = (follow(rate, 5.0), if self.up { follow(rate, 30.0) } else { 0.0 });
    }

    /// Quanti dB cambiare a un suono di `x` dB: meno di zero stringe.
    #[inline]
    fn change(&self, x: f32) -> f32 {
        let over = x - self.limit;
        let bent = |o: f32| if o >= self.knee * 0.5 { o } else if o > -self.knee * 0.5 { (o + self.knee * 0.5) * (o + self.knee * 0.5) / (2.0 * self.knee) } else { 0.0 };
        if self.up && over < 0.0 {
            // Alza il piano, ma non il fruscio: sotto i -60 dB lascia stare un po' per volta.
            return (self.slope * bent(over)).max(-self.range) + (-self.slope * -over).min(self.range).min(12.0) * ((x + 80.0) / 20.0).clamp(0.0, 1.0);
        }
        (self.slope * bent(over)).max(-self.range)
    }

    /// I due guadagni da dare adesso, sentito `x`.
    #[inline]
    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        for c in 0..2 {
            let p = x[c] * x[c];
            self.pow[c] = if self.hear > 0.0 { p + (self.pow[c] - p) * self.hear } else { p.max(self.pow[c] * self.fall) };
        }
        // Il picco di un seno sta 3 dB sopra la sua media: così la soglia vale uguale per ogni carattere.
        let lift = if self.hear > 0.0 { 3.0103 } else { 0.0 };
        let top = self.pow[0].max(self.pow[1]);
        self.out += (self.make_up - self.out) * (1.0 - self.k);
        let mut g = [0.0; 2];
        for c in 0..2 {
            if c == 1 && self.link >= 1.0 {
                (self.held[1], self.long[1], self.now[1]) = (self.held[0], self.long[0], self.now[0]);
                g[1] = g[0];
                break;
            }
            let p = self.pow[c] + (top - self.pow[c]) * self.link;
            let want = -self.change(3.0103 * log2(p + 1e-12) + lift);
            // Il ritorno frena la discesa, l'attacco segue: nessuno dei due sporca l'altro.
            let floor = match self.slow {
                Some([learn, forget]) => {
                    let k = if want > self.long[c] { learn } else { forget };
                    self.long[c] = want + (self.long[c] - want) * k;
                    want.max(self.long[c])
                }
                None => want,
            };
            self.held[c] = want.max(floor + (self.held[c] - floor) * self.rel);
            self.now[c] = self.held[c] + (self.now[c] - self.held[c]) * self.att;
            g[c] = db(self.out - self.now[c]);
        }
        g
    }

    fn reset(&mut self) {
        (self.pow, self.held, self.long, self.now) = ([0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]);
    }
}

/// Quattro bande che sommate ridanno il suono, solo ruotato di fase (Linkwitz-Riley).
#[derive(Clone, Copy, Default)]
struct Split {
    low: [[Biquad; 2]; 3],
    high: [[Biquad; 2]; 3],
    turn: [Biquad; 2],
}

impl Split {
    fn set(&mut self, rate: f32, f: [f32; 3]) {
        let c = |kind, f| Coefs::new(kind, rate, f, core::f32::consts::FRAC_1_SQRT_2, 0.0);
        for (i, f) in f.into_iter().enumerate() {
            self.low[i].iter_mut().for_each(|b| b.c = c(Filter::LowPass, f));
            self.high[i].iter_mut().for_each(|b| b.c = c(Filter::HighPass, f));
        }
        (self.turn[0].c, self.turn[1].c) = (c(Filter::AllPass, f[2]), c(Filter::AllPass, f[0]));
    }

    #[inline]
    fn tick(&mut self, x: [f32; 2]) -> [[f32; 2]; 4] {
        let two = |f: &mut [Biquad; 2], x: [f32; 2]| {
            let [a, b] = f;
            [b.tick(0, a.tick(0, x[0])), b.tick(1, a.tick(1, x[1]))]
        };
        let (lo, hi) = (two(&mut self.low[1], x), two(&mut self.high[1], x));
        let lo = [self.turn[0].tick(0, lo[0]), self.turn[0].tick(1, lo[1])];
        let hi = [self.turn[1].tick(0, hi[0]), self.turn[1].tick(1, hi[1])];
        [two(&mut self.low[0], lo), two(&mut self.high[0], lo), two(&mut self.low[2], hi), two(&mut self.high[2], hi)]
    }

    fn reset(&mut self) {
        self.low.iter_mut().chain(&mut self.high).flatten().chain(&mut self.turn).for_each(|f| *f = Biquad::new(f.c));
    }
}

struct Comp {
    rate: f32,
    ear: Ear,
    hold: Late,
    one: Lane,
    bands: [Lane; 4],
    multi: bool,
    /// Uno taglia ciò che si ascolta, l'altro ciò che esce.
    cuts: [Split; 2],
    pass: [Biquad; 3],
    hush: bool,
}

impl Core for Comp {
    fn set(&mut self, v: &[f32]) {
        let (kind, up, auto, link) = (v[0] as usize, v[6] > 0.5, v[9] > 0.5, v[12] / 100.0);
        (self.one.up, self.one.link) = (up, link);
        self.one.set(self.rate, kind, v[2], v[3], v[4], v[5], v[7], v[8], auto, v[13]);
        for (b, w) in self.bands.iter_mut().zip(v[17..].chunks_exact(7)) {
            (b.up, b.link, b.solo) = (up, link, w[6] > 0.5);
            b.set(self.rate, kind, w[0], w[1], v[4], w[2], w[3], w[4], auto, w[5]);
        }
        self.hush = self.bands.iter().any(|b| b.solo);
        self.multi = v[1] > 0.5;
        self.ear.set(self.rate, v[11], 20_000.0);
        let f = [v[14], v[15], v[16]].map(|f| f.min(self.rate * 0.45));
        self.cuts.iter_mut().for_each(|c| c.set(self.rate, f));
        for (p, f) in self.pass.iter_mut().zip(f) {
            p.c = Coefs::new(Filter::AllPass, self.rate, f, core::f32::consts::FRAC_1_SQRT_2, 0.0);
        }
        let n = (v[10] * self.rate / 1000.0) as usize;
        if n != self.hold.len() {
            self.hold = Late::new(n);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let k = self.ear.tick([key[0][i], key[1][i]]);
            let x = self.hold.tick([*l, *r]);
            if !self.multi {
                let g = self.one.tick(k);
                (*l, *r) = (x[0] * g[0], x[1] * g[1]);
                continue;
            }
            let [heard, out] = &mut self.cuts;
            let (k, x) = (heard.tick(k), out.tick(x));
            (*l, *r) = (0.0, 0.0);
            for ((b, k), x) in self.bands.iter_mut().zip(k).zip(x) {
                let g = b.tick(k);
                if b.solo || !self.hush {
                    (*l, *r) = (*l + x[0] * g[0], *r + x[1] * g[1]);
                }
            }
        }
    }

    fn pass(&mut self, x: [f32; 2]) -> [f32; 2] {
        if !self.multi {
            return x;
        }
        self.pass.iter_mut().fold(x, |x, f| [f.tick(0, x[0]), f.tick(1, x[1])])
    }

    fn delay(&self) -> usize {
        self.hold.len()
    }

    fn gain(&self, k: usize) -> f32 {
        let l = if self.multi { &self.bands[k.min(3)] } else { &self.one };
        -if l.now[0].abs() > l.now[1].abs() { l.now[0] } else { l.now[1] }
    }

    fn curve(&self, k: Option<usize>, x: f32) -> f32 {
        let l = k.and_then(|k| self.bands.get(k)).unwrap_or(&self.one);
        x + l.change(x) + l.make_up
    }

    fn reset(&mut self) {
        self.ear.reset();
        self.hold.reset();
        self.one.reset();
        self.bands.iter_mut().for_each(Lane::reset);
        self.cuts.iter_mut().for_each(Split::reset);
        self.pass.iter_mut().for_each(|f| *f = Biquad::new(f.c));
    }
}
