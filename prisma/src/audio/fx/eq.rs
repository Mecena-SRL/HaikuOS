//! Equalizzatore: sedici punti liberi. Ogni punto lavora sempre, solo quando il suono è forte, o solo dove
//! fischia, cioè sulle righe che escono dal resto; e su tutto, sul centro, sui lati o su un canale.
use super::super::{dsp::*, math::*};
use super::{gear, num, pick, stft::Stft, Core, Family, Info, Time};
use alloc::{boxed::Box, vec, vec::Vec};

pub(super) static INFO: Info = Info {
    id: "equalizzatore",
    name: "Equalizzatore",
    family: Family::Tone,
    params: &[],
    each: &[
        pick("acceso", "Punto", &["No", "Sì"]),
        gear("forma", "Forma", &["Campana", "Mensola bassa", "Mensola alta", "Taglia sotto", "Taglia sopra", "Buca"]),
        num("dove", "Intorno a", "Hz", 20.0, 20_000.0, 1000.0),
        num("quanto", "Quanto", "dB", -24.0, 24.0, 0.0),
        num("largo", "Largo", "ottave", 0.05, 6.0, 1.0),
        gear("pende", "Pendenza", &["12 dB", "24 dB", "48 dB"]),
        gear("quando", "Quando", &["Sempre", "Solo se forte", "Solo dove fischia"]),
        num("soglia", "Soglia", "dB", -60.0, 0.0, -24.0),
        num("fitto", "Quanto fitto", "%", 0.0, 100.0, 50.0),
        pick("parte", "Dove", &["Tutto", "Centro", "Lati", "Sinistra", "Destra"]),
    ],
    n: 16,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Eq { rate, points: vec![Point { fresh: true, ..Point::default() }; 16], comb: None }),
};

const KIND: [Filter; 6] = [Filter::Peak, Filter::LowShelf, Filter::HighShelf, Filter::HighPass, Filter::LowPass, Filter::Notch];
/// Larghezza di ogni sezione dei tagli a 12, 24 e 48 dB per ottava (Butterworth).
const SLOPE: [&[f32]; 3] = [&[0.7071], &[0.5412, 1.3066], &[0.5098, 0.6013, 0.9, 2.5629]];
/// Ogni quanti campioni si aggiornano i filtri che si muovono.
const STEP: usize = 32;

#[derive(Clone, Default)]
struct Point {
    on: bool,
    kind: usize,
    /// Dove si vuole arrivare e dove si è: frequenza in ottave, dB, larghezza in ottave.
    to: [f32; 3],
    now: [f32; 3],
    slope: usize,
    when: usize,
    limit: f32,
    thick: f32,
    place: usize,
    f: [Biquad; 4],
    /// I filtri a valori raggiunti, per il disegno.
    aim: [Coefs; 4],
    ear: Biquad,
    env: f32,
    fresh: bool,
}

impl Point {
    fn cut(&self) -> bool {
        self.kind == 3 || self.kind == 4
    }

    fn sections(&self) -> usize {
        if self.cut() { SLOPE[self.slope].len() } else { 1 }
    }

    /// Quanto lavora adesso, da 0 a 1.
    fn amount(&self) -> f32 {
        if self.when == 1 && !self.cut() { ((to_db(self.env) - self.limit) / 6.0).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// Un passo verso i valori chiesti; rifà i filtri solo se qualcosa si muove.
    fn glide(&mut self, rate: f32) {
        let to = [self.to[0], if self.on { self.to[1] * self.amount() } else { 0.0 }, self.to[2]];
        if self.now == to && !self.fresh {
            return;
        }
        for (x, to) in self.now.iter_mut().zip(to) {
            *x = if self.fresh || (*x - to).abs() < 1e-3 { to } else { *x + (to - *x) * 0.2 };
        }
        self.fresh = false;
        let c = self.build(rate, self.now);
        self.f.iter_mut().zip(c).for_each(|(f, c)| f.c = c);
        self.ear.c = Coefs::matched(Filter::BandPass, rate, exp2(self.now[0]), narrow(self.now[2]), 0.0);
    }

    fn build(&self, rate: f32, [oct, gain, wide]: [f32; 3]) -> [Coefs; 4] {
        let mut c = [Coefs::default(); 4];
        for (i, c) in c[..self.sections()].iter_mut().enumerate() {
            let q = if self.cut() { SLOPE[self.slope][i] } else if self.kind == 0 || self.kind == 5 { narrow(wide) } else { narrow(wide).min(1.0) };
            *c = Coefs::matched(KIND[self.kind], rate, exp2(oct), q, gain);
        }
        c
    }

    /// Che cosa passa di qui: i filtri stanno fermi se il punto è spento o lavora sulle righe.
    fn works(&self) -> bool {
        self.when != 2 && (self.on || self.now[1] != 0.0 && !self.cut() && self.kind != 5)
    }
}

/// Da larghezza in ottave a Q.
fn narrow(oct: f32) -> f32 {
    1.0 / (exp2(oct / 2.0) - exp2(-oct / 2.0))
}

struct Eq {
    rate: f32,
    points: Vec<Point>,
    comb: Option<Box<Comb>>,
}

impl Core for Eq {
    fn set(&mut self, v: &[f32]) {
        for (p, v) in self.points.iter_mut().zip(v.chunks_exact(INFO.each.len())) {
            let (kind, slope, was) = (v[1] as usize, v[5] as usize, p.on);
            p.on = v[0] > 0.5;
            p.fresh |= kind != p.kind || slope != p.slope;
            (p.kind, p.slope, p.when, p.place) = (kind, slope, v[6] as usize, v[9] as usize);
            let to = [log2(v[2].min(self.rate * 0.49)), v[3], v[4]];
            if p.fresh || to != p.to {
                p.to = to;
                p.aim = p.build(self.rate, to);
            }
            if p.on && !was {
                // Chi si accende parte già al suo posto e sale da zero.
                (p.now[0], p.now[2]) = (to[0], to[2]);
            }
            (p.limit, p.thick) = (v[7], v[8] / 100.0);
        }
        let whistle = self.points.iter().any(|p| p.on && p.when == 2);
        if whistle != self.comb.is_some() {
            self.comb = whistle.then(|| Box::new(Comb::new(self.rate)));
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        for ((l, r), (a, b)) in l.chunks_mut(STEP).zip(r.chunks_mut(STEP)).zip(key[0].chunks(STEP).zip(key[1].chunks(STEP))) {
            // Prima chi lavora su sinistra e destra, poi chi su centro e lati.
            for wide in [false, true] {
                let mine = |p: &Point| (p.place == 1 || p.place == 2) == wide;
                if !self.points.iter().any(|p| mine(p) && p.works()) {
                    continue;
                }
                if wide {
                    turn(l, r, 0.5);
                }
                for p in self.points.iter_mut().filter(|p| mine(p)) {
                    if p.when == 1 {
                        let k = exp(-1.0 / (0.08 * self.rate));
                        for (a, b) in a.iter().zip(b) {
                            let x = [*a, *b, (*a + *b) * 0.5, (*a - *b) * 0.5];
                            let x = match p.place {
                                0 => if x[0].abs() > x[1].abs() { x[0] } else { x[1] },
                                1 => x[2],
                                2 => x[3],
                                n => x[n - 3],
                            };
                            p.env = p.ear.tick(0, x).abs().max(p.env * k);
                        }
                    }
                    p.glide(self.rate);
                    if !p.works() {
                        continue;
                    }
                    let n = p.sections();
                    for f in &mut p.f[..n] {
                        if p.place != 2 && p.place != 4 {
                            l.iter_mut().for_each(|x| *x = f.tick(0, *x));
                        }
                        if p.place != 1 && p.place != 3 {
                            r.iter_mut().for_each(|x| *x = f.tick(1, *x));
                        }
                    }
                }
                if wide {
                    turn(l, r, 1.0);
                }
            }
        }
        if let Some(c) = &mut self.comb {
            c.run(l, r, &self.points);
        }
    }

    fn delay(&self) -> usize {
        self.comb.as_ref().map_or(0, |c| c.s.len())
    }

    fn gain(&self, k: usize) -> f32 {
        match (self.points.get(k), &self.comb) {
            (Some(p), Some(c)) if p.when == 2 => -c.top,
            (Some(p), _) => p.now[1],
            _ => 0.0,
        }
    }

    fn curve(&self, k: Option<usize>, hz: f32) -> f32 {
        self.points.iter().enumerate().filter(|(i, p)| p.on && p.when != 2 && k.is_none_or(|k| k == *i)).flat_map(|(_, p)| &p.aim[..p.sections()]).map(|c| c.response(self.rate, hz)).sum()
    }

    fn reset(&mut self) {
        for p in &mut self.points {
            p.f.iter_mut().chain([&mut p.ear]).for_each(|f| *f = Biquad::new(f.c));
            p.env = 0.0;
        }
        if let Some(c) = &mut self.comb {
            c.reset();
        }
    }
}

/// Da sinistra e destra a centro e lati (`k` = 0,5) e ritorno (1).
fn turn(l: &mut [f32], r: &mut [f32], k: f32) {
    l.iter_mut().zip(r).for_each(|(l, r)| (*l, *r) = ((*l + *r) * k, (*l - *r) * k));
}

/// «Solo dove fischia»: abbassa le righe che escono dal profilo del suono, il resto passa intatto.
struct Comb {
    s: Stft,
    rate: f32,
    /// Riduzione di ogni riga, in dB.
    cut: Vec<f32>,
    sum: Vec<f32>,
    top: f32,
}

impl Comb {
    fn new(rate: f32) -> Comb {
        let s = Stft::new(rate);
        let n = s.len() / 2 + 1;
        Comb { s, rate, cut: vec![0.0; n], sum: vec![0.0; n + 1], top: 0.0 }
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], points: &[Point]) {
        let Comb { s, rate, cut, sum, top } = self;
        let (n, m) = (s.len(), cut.len());
        let bin = *rate / n as f32;
        // Una riga torna in un decimo di secondo.
        let back = exp(-(n as f32 / 4.0) / (0.1 * *rate));
        s.run(l, r, |z| {
            let mag = |z: &[(f32, f32)], k: usize| [z[k], z[(n - k) % n]].iter().map(|z| z.0 * z.0 + z.1 * z.1).sum::<f32>();
            for k in 0..m {
                sum[k + 1] = sum[k] + 3.0103 * log2(mag(z, k) + 1e-9);
            }
            *top = 0.0;
            for k in 1..m - 1 {
                // Il profilo è la media su un'ottava scarsa attorno alla riga.
                let (a, b) = ((k * 3 / 4).min(k.saturating_sub(6)), (k * 4 / 3).max(k + 6).min(m - 1));
                let out = (sum[k + 1] - sum[k]) - (sum[b + 1] - sum[a]) / (b + 1 - a) as f32;
                let hz = k as f32 * bin;
                let want = points.iter().filter(|p| p.on && p.when == 2).fold(0f32, |w, p| {
                    let (x, q) = (hz / exp2(p.to[0]), narrow(p.to[2]));
                    let near = 1.0 / (1.0 + (x - 1.0 / x) * (x - 1.0 / x) * q * q);
                    w.max((out - 14.0 + 10.0 * p.thick).clamp(0.0, p.to[1].abs()) * near)
                });
                cut[k] = want.max(want + (cut[k] - want) * back);
                *top = top.max(cut[k]);
            }
            for k in 1..m - 1 {
                // Le righe accanto seguono, così il taglio non suona.
                let g = db(-cut[k].max(0.7 * cut[k - 1].max(cut[k + 1])));
                for i in [k, n - k] {
                    z[i] = (z[i].0 * g, z[i].1 * g);
                }
            }
        });
    }

    fn reset(&mut self) {
        self.s.reset();
        self.cut.fill(0.0);
    }
}
