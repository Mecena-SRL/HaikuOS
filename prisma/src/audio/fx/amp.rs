//! Ampli: cinque testate con stadi di valvole in fila e il circuito dei toni calcolato dai componenti
//! (D. Yeh e J. Smith, «Discretization of the '59 Fender Bassman Tone Stack», 2006), la cassa, uno o due
//! microfoni davanti al cono e la stanza. Lavora in una traccia sola, come un ampli; la stanza è in due.
use super::super::{dsp::*, math::*};
use super::over::{Bend, Curve, Over, DELAY};
use super::{conv::Conv, find, gear, num, pick, Core, Family, Info, Time};
use alloc::{boxed::Box, vec::Vec};
use core::f32::consts::{FRAC_1_SQRT_2, TAU};

const MIKES: [&str; 3] = ["Dinamico", "A condensatore", "A nastro"];

pub(super) static INFO: Info = Info {
    id: "ampli",
    name: "Ampli",
    family: Family::Tone,
    params: &[
        gear("testa", "Testata", &["Chiaro", "Crema", "Tagliente", "Muro", "Basso"]),
        num("guadagno", "Guadagno", "", 0.0, 10.0, 5.0),
        num("bassi", "Bassi", "", 0.0, 10.0, 5.0),
        num("medi", "Medi", "", 0.0, 10.0, 5.0),
        num("alti", "Alti", "", 0.0, 10.0, 5.0),
        num("presenza", "Presenza", "", 0.0, 10.0, 5.0),
        num("volume", "Volume", "", 0.0, 10.0, 5.0),
        gear("cassa", "Cassa", &["Un cono da 12", "Due coni da 12", "Quattro coni da 12", "Quattro da 10", "Otto da 10", "Senza cassa", "Una cassa vera"]),
        gear("micro", "Microfono", &MIKES),
        num("posto", "Dal centro al bordo", "%", 0.0, 100.0, 40.0),
        num("lontano", "Lontano dal cono", "cm", 0.0, 60.0, 4.0),
        gear("secondo", "Secondo microfono", &["No", MIKES[0], MIKES[1], MIKES[2]]),
        num("quanto2", "Quanto del secondo", "%", 0.0, 100.0, 30.0),
        num("stanza", "Stanza", "%", 0.0, 100.0, 0.0),
        pick("fruscio", "Fruscio a corde ferme", &["Com'è", "Via"]),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Amp::new(rate)),
};

/// Una testata: resistenze (Ω) e condensatori (F) dei toni, taglio dei bassi prima delle valvole, brillio,
/// guadagno minimo e massimo in dB, quanti stadi, quanto si può spingere il finale.
struct Head {
    parts: [f64; 7],
    low: f32,
    bright: f32,
    gain: [f32; 2],
    stages: usize,
    push: f32,
}

static HEADS: [Head; 5] = [
    Head { parts: [250e3, 250e3, 10e3, 100e3, 250e-12, 100e-9, 47e-9], low: 40.0, bright: 4.0, gain: [-6.0, 24.0], stages: 1, push: 10.0 },
    Head { parts: [250e3, 1e6, 25e3, 56e3, 250e-12, 20e-9, 20e-9], low: 50.0, bright: 1.0, gain: [4.0, 38.0], stages: 2, push: 18.0 },
    Head { parts: [220e3, 1e6, 22e3, 33e3, 470e-12, 22e-9, 22e-9], low: 110.0, bright: 5.0, gain: [14.0, 54.0], stages: 3, push: 16.0 },
    Head { parts: [250e3, 1e6, 25e3, 47e3, 500e-12, 20e-9, 20e-9], low: 170.0, bright: 3.0, gain: [30.0, 72.0], stages: 4, push: 10.0 },
    Head { parts: [250e3, 1e6, 25e3, 56e3, 250e-12, 47e-9, 47e-9], low: 22.0, bright: 0.0, gain: [-6.0, 32.0], stages: 2, push: 12.0 },
];

/// Che cosa fa ogni cassa: (tipo, Hz, Q, dB). Il primo taglia i bassi, gli ultimi due gli acuti.
const CABS: [[(Filter, f32, f32, f32); 7]; 5] = {
    use Filter::*;
    [
        [(HighPass, 95.0, 0.9, 0.0), (Peak, 135.0, 1.4, 3.0), (Peak, 480.0, 0.9, -3.0), (Peak, 1500.0, 1.2, 1.5), (Peak, 3100.0, 1.6, 5.0), (LowPass, 5200.0, 0.8, 0.0), (LowPass, 6400.0, 0.7, 0.0)],
        [(HighPass, 80.0, 0.9, 0.0), (Peak, 115.0, 1.3, 3.5), (Peak, 420.0, 0.8, -3.5), (Peak, 1200.0, 1.1, 1.0), (Peak, 2700.0, 1.4, 4.5), (LowPass, 4900.0, 0.8, 0.0), (LowPass, 6000.0, 0.7, 0.0)],
        [(HighPass, 72.0, 1.0, 0.0), (Peak, 105.0, 1.3, 4.5), (Peak, 380.0, 0.8, -4.5), (Peak, 1700.0, 1.0, 1.0), (Peak, 2500.0, 1.5, 4.5), (LowPass, 4600.0, 0.85, 0.0), (LowPass, 5600.0, 0.7, 0.0)],
        [(HighPass, 85.0, 0.8, 0.0), (Peak, 160.0, 1.1, 2.5), (Peak, 600.0, 0.9, -2.0), (Peak, 1900.0, 1.0, 2.0), (Peak, 3800.0, 1.5, 4.0), (LowPass, 5800.0, 0.8, 0.0), (LowPass, 7000.0, 0.7, 0.0)],
        [(HighPass, 48.0, 0.9, 0.0), (Peak, 78.0, 1.1, 3.0), (Peak, 500.0, 0.8, -2.5), (Peak, 1100.0, 1.0, 2.0), (Peak, 2300.0, 1.2, 2.5), (LowPass, 3600.0, 0.75, 0.0), (LowPass, 5000.0, 0.7, 0.0)],
    ]
};

/// Il circuito dei toni: tre poli, dai valori dei componenti e dalle tre manopole (da 0 a 1).
#[derive(Default)]
struct Tone {
    b: [f64; 4],
    a: [f64; 3],
    z: [f64; 3],
}

impl Tone {
    /// Numeratore e denominatore in s.
    fn analog(p: &[f64; 7], bass: f64, m: f64, t: f64) -> ([f64; 4], [f64; 4]) {
        let [r1, r2, r3, r4, c1, c2, c3] = *p;
        // La manopola dei bassi è logaritmica, come quella vera.
        let l = (exp64(4.6 * bass) - 1.0) / 98.5;
        let (c12, c13, c23, q) = (c1 * c2, c1 * c3, c2 * c3, c1 * c2 * c3);
        let b1 = t * c1 * r1 + m * c3 * r3 + (l * r2 + r3) * (c1 + c2);
        let b2 = t * r1 * r4 * (c12 + c13) + (m - m * m) * r3 * r3 * (c13 + c23) + m * c13 * r1 * r3 + l * r2 * (c12 * r1 + (c12 + c13) * r4) + l * m * r2 * r3 * (c13 + c23) + r3 * (c12 * r1 + (c12 + c13) * r4);
        let b3 = q * (l * m * r2 * r3 * (r1 + r4) + (m - m * m) * r3 * r3 * (r1 + r4) + t * r1 * r4 * (r3 - m * r3 + l * r2));
        let a1 = c1 * (r1 + r3) + c2 * (r3 + r4) + c3 * r4 + m * c3 * r3 + l * r2 * (c1 + c2);
        let a2 = m * (c13 * r1 * r3 - c23 * r3 * r4) + (m - m * m) * r3 * r3 * (c13 + c23) + l * m * r2 * r3 * (c13 + c23) + l * r2 * (c12 * (r1 + r4) + (c13 + c23) * r4) + r4 * (c12 + c13) * r1 + r3 * (c12 * (r1 + r4) + (c13 + c23) * r4);
        let a3 = q * (l * m * r2 * r3 * (r1 + r4) + (m - m * m) * r3 * r3 * (r1 + r4) + r1 * r4 * (l * r2 + r3 - m * r3));
        ([0.0, b1, b2, b3], [1.0, a1, a2, a3])
    }

    fn set(&mut self, rate: f32, p: &[f64; 7], bass: f64, mid: f64, treble: f64) {
        let (n, d) = Tone::analog(p, bass, mid, treble);
        // s = 2·fs·(1 - z⁻¹) / (1 + z⁻¹)
        let c = 2.0 * rate as f64;
        let warp = |x: [f64; 4]| {
            let [k0, k1, k2, k3] = [x[0], x[1] * c, x[2] * c * c, x[3] * c * c * c];
            [k0 + k1 + k2 + k3, 3.0 * k0 + k1 - k2 - 3.0 * k3, 3.0 * k0 - k1 - k2 + 3.0 * k3, k0 - k1 + k2 - k3]
        };
        let (n, d) = (warp(n), warp(d));
        self.b = n.map(|x| x / d[0]);
        self.a = [d[1] / d[0], d[2] / d[0], d[3] / d[0]];
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y + self.z[2], self.b[3] * x - self.a[2] * y];
        y as f32
    }

    /// Risposta in dB a `hz`.
    fn at(p: &[f64; 7], knobs: [f64; 3], hz: f32) -> f32 {
        let (n, d) = Tone::analog(p, knobs[0], knobs[1], knobs[2]);
        let w = core::f64::consts::TAU * hz as f64;
        let power = |x: [f64; 4]| {
            let (re, im) = (x[0] - x[2] * w * w, x[1] * w - x[3] * w * w * w);
            re * re + im * im
        };
        3.0103 * log2((power(n) / power(d)) as f32)
    }
}

/// Uno stadio: la valvola, poi il condensatore che ferma la continua e gli acuti che si perdono.
#[derive(Clone, Copy, Default)]
struct Tube {
    bend: Bend,
    dc: f32,
    lp: f32,
}

struct Amp {
    rate: f32,
    v: [f32; 15],
    front: [Biquad; 2],
    over: Over,
    tubes: [Tube; 4],
    tone: Tone,
    last: Bend,
    lift: f32,
    sag: f32,
    k: [f32; 4],
    cab: [Biquad; 7],
    /// Di ogni microfono: vicinanza, posto sul cono, carattere.
    mikes: [[Biquad; 4]; 2],
    mixes: [f32; 2],
    presence: Biquad,
    own: Option<Conv>,
    gate: Box<dyn Core>,
    room: Box<dyn Core>,
}

impl Amp {
    fn new(rate: f32) -> Amp {
        let part = |id: &str| (find(id).expect("effetto").make)(rate);
        let mut room = part("riverbero");
        // Una stanza da registrazione: quaranta metri cubi, assorbente.
        room.set(&[0.0, 40.0, 0.35, 90.0, 60.0, 2.0, 1.5, 0.0, 100.0, 0.0, 0.0, 0.0]);
        let mut gate = part("porta");
        gate.set(&[1.0, 60.0, 8000.0, -52.0, -58.0, 3.0, 0.3, 40.0, 120.0, -60.0, 0.0]);
        let k = |hz: f32| 1.0 - exp(-TAU * hz / (4.0 * rate));
        Amp {
            rate,
            v: [0.0; 15],
            front: [Biquad::default(); 2],
            over: Over::new(),
            tubes: [Tube::default(); 4],
            tone: Tone::default(),
            last: Bend::default(),
            lift: 1.0,
            sag: 0.0,
            k: [k(25.0), k(9000.0), k(30.0), k(4.0)],
            cab: [Biquad::default(); 7],
            mikes: [[Biquad::default(); 4]; 2],
            mixes: [1.0, 0.0],
            presence: Biquad::default(),
            own: None,
            gate,
            room,
        }
    }

    fn knobs(&self) -> [f64; 3] {
        [self.v[2], self.v[3], self.v[4]].map(|x| x as f64 / 10.0)
    }

    fn mike(rate: f32, kind: usize, edge: f32, cm: f32) -> [Biquad; 4] {
        use Filter::*;
        let c = |f, hz: f32, q, g| Biquad::new(Coefs::matched(f, rate, hz.min(rate * 0.45), q, g));
        // Vicino al cono i bassi crescono; verso il bordo il suono si scurisce.
        let near = [7.0, 3.5, 9.0][kind] * exp(-cm / 9.0);
        let [a, b] = match kind {
            0 => [c(HighPass, 90.0, 0.7, 0.0), c(Peak, 5200.0, 1.1, 5.0)],
            1 => [c(HighPass, 25.0, 0.7, 0.0), c(HighShelf, 9000.0, 0.7, 2.5)],
            _ => [c(HighPass, 35.0, 0.7, 0.0), c(HighShelf, 5500.0, 0.6, -5.0)],
        };
        [c(LowShelf, 180.0, 0.7, near - 3.0), c(HighShelf, 2400.0, 0.6, 3.0 - 12.0 * edge), a, b]
    }
}

impl Core for Amp {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        let h = &HEADS[v[0] as usize];
        self.front[0].c = Coefs::matched(Filter::HighPass, self.rate, h.low, FRAC_1_SQRT_2, 0.0);
        self.front[1].c = Coefs::matched(Filter::HighShelf, self.rate, 1800.0, 0.6, h.bright);
        let k = self.knobs();
        self.tone.set(4.0 * self.rate, &h.parts, k[0], k[1], k[2]);
        // I toni tolgono sempre qualcosa: il finale lo ridà, misurato con le manopole a metà.
        self.lift = db(-Tone::at(&h.parts, [0.5; 3], 800.0));
        self.presence.c = Coefs::matched(Filter::HighShelf, self.rate, 3000.0, 0.7, (v[5] - 5.0) * 1.6);
        if let Some(c) = CABS.get(v[7] as usize) {
            for (f, (kind, hz, q, g)) in self.cab.iter_mut().zip(c) {
                f.c = Coefs::matched(*kind, self.rate, *hz, *q, *g);
            }
        }
        let second = v[11] as usize;
        self.mixes = if second == 0 { [1.0, 0.0] } else { [1.0 - v[12] / 100.0, v[12] / 100.0] };
        for (m, kind) in self.mikes.iter_mut().zip([v[8] as usize, second.max(1) - 1]) {
            for (f, new) in m.iter_mut().zip(Amp::mike(self.rate, kind, v[9] / 100.0, v[10])) {
                f.c = new.c;
            }
        }
    }

    fn sound(&mut self, l: &[f32], _: &[f32]) {
        let e: f32 = l.iter().map(|x| x * x).sum();
        let g = 1.0 / sqrt(e.max(1e-9));
        let fit: Vec<f32> = l.iter().map(|x| x * g).collect();
        self.own = Some(Conv::new(&fit, &fit));
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: [&[f32]; 2], t: &Time) {
        let v = self.v;
        let h = &HEADS[v[0] as usize];
        let stages = h.stages;
        let each = db((h.gain[0] + (h.gain[1] - h.gain[0]) * v[1] / 10.0) / stages as f32);
        let push = db(h.push * v[6] / 10.0) * self.lift;
        let out = db(3.0 * v[6] - 26.0);
        let mut m = [0.0; super::BLOCK];
        let m = &mut m[..l.len()];
        m.iter_mut().zip(l.iter().zip(r.iter())).for_each(|(m, (l, r))| *m = (l + r) * 0.5);
        if v[14] > 0.5 {
            let mut twin = [0.0; super::BLOCK];
            let (twin, mut other) = (&mut twin[..m.len()], [0.0; super::BLOCK]);
            twin.copy_from_slice(m);
            self.gate.process(m, &mut other[..twin.len()], [twin, twin], t);
        }
        let bare = v[7] == 5.0;
        for x in m.iter_mut() {
            let y = self.front.iter_mut().fold(*x, |x, f| f.tick(0, x));
            let (tubes, tone, last, k, sag) = (&mut self.tubes, &mut self.tone, &mut self.last, self.k, &mut self.sag);
            let y = self.over.run(y, |mut y| {
                for t in &mut tubes[..stages] {
                    // La valvola non è pari sopra e sotto: da qui le armoniche calde.
                    y = -t.bend.tick(Curve::Tube, y * each);
                    t.dc += (y - t.dc) * k[0];
                    t.lp += (y - t.dc - t.lp) * k[1];
                    y = t.lp;
                }
                // Il finale: più lavora, più l'alimentazione cede e lo stringe.
                let y = tone.tick(y) * push / (1.0 + *sag * 0.6);
                *sag += (y.abs().min(2.0) - *sag) * if y.abs() > *sag { k[2] } else { k[3] };
                last.tick(Curve::Soft, y)
            });
            let y = self.presence.tick(0, y) * out;
            *x = if bare {
                y
            } else if let (6.0, Some(own)) = (v[7], &mut self.own) {
                own.tick([y, y])[0]
            } else {
                let y = self.cab.iter_mut().fold(y, |x, f| f.tick(0, x));
                let mut heard = 0.0;
                for (m, g) in self.mikes.iter_mut().zip(self.mixes).filter(|(_, g)| *g > 0.0) {
                    heard += m.iter_mut().fold(y, |x, f| f.tick(0, x)) * g;
                }
                heard
            };
        }
        l.copy_from_slice(m);
        r.copy_from_slice(m);
        if v[13] > 0.0 {
            let (mut a, mut b) = ([0.0; super::BLOCK], [0.0; super::BLOCK]);
            let (a, b) = (&mut a[..m.len()], &mut b[..m.len()]);
            a.copy_from_slice(m);
            b.copy_from_slice(m);
            self.room.process(a, b, [m, m], t);
            let g = v[13] / 100.0;
            l.iter_mut().zip(a.iter()).chain(r.iter_mut().zip(b.iter())).for_each(|(x, a)| *x += a * g);
        }
    }

    fn delay(&self) -> usize {
        DELAY
    }

    /// La risposta di toni, cassa e microfoni a una frequenza.
    fn curve(&self, _: Option<usize>, hz: f32) -> f32 {
        let see = |f: &[Biquad]| f.iter().map(|f| f.c.response(self.rate, hz)).sum::<f32>();
        let tone = Tone::at(&HEADS[self.v[0] as usize].parts, self.knobs(), hz) + to_db(self.lift) + see(&[self.presence]);
        if self.v[7] >= 5.0 {
            return tone;
        }
        let heard: f32 = self.mikes.iter().zip(self.mixes).map(|(m, g)| db(see(m)) * g).sum();
        tone + see(&self.cab) + to_db(heard)
    }

    fn reset(&mut self) {
        let all = self.front.iter_mut().chain(&mut self.cab).chain(self.mikes.iter_mut().flatten()).chain([&mut self.presence]);
        all.for_each(|f| *f = Biquad::new(f.c));
        self.over.reset();
        self.own.iter_mut().for_each(Conv::reset);
        self.gate.reset();
        self.room.reset();
        (self.tubes, self.last, self.sag, self.tone.z) = ([Tube::default(); 4], Bend::default(), 0.0, [0.0; 3]);
    }
}
