//! Saturazione: nastro, valvola, transistor, trasformatore, digitale. Lavora da una nota in su, il resto
//! passa com'è; quanto si spinge non cambia quanto è forte.
use super::super::{dsp::*, math::*};
use super::over::{Bend, Curve, Over, DELAY};
use super::{follow, gear, num, pick, Core, Family, Info, Late, Time};
use alloc::boxed::Box;
use core::f32::consts::{FRAC_1_SQRT_2, TAU};

pub(super) static INFO: Info = Info {
    id: "saturazione",
    name: "Saturazione",
    family: Family::Tone,
    params: &[
        gear("tipo", "Tipo", &["Nastro", "Valvola", "Transistor", "Trasformatore", "Digitale"]),
        num("da", "Lavora da", "Hz", 20.0, 2000.0, 20.0),
        num("spinta", "Spinta", "dB", 0.0, 36.0, 6.0),
        num("pende", "Pende verso il caldo", "%", -100.0, 100.0, 0.0),
        num("tono", "Tono dopo", "%", -100.0, 100.0, 0.0),
        num("soffio", "Soffio del nastro", "%", 0.0, 100.0, 0.0),
        num("oscilla", "Oscilla", "%", 0.0, 100.0, 0.0),
        pick("precisione", "Precisione", &["4 volte", "Diretta"]),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| {
        Box::new(Heat {
            rate,
            v: [0.0; 8],
            over: [Over::new(), Over::new()],
            bend: [Bend::default(); 2],
            cut: [Biquad::default(); 5],
            deep: Biquad::default(),
            tilt: [Biquad::default(); 4],
            dc: Biquad::default(),
            late: Late::new(0),
            tape: [0, 1].map(|_| Line::new((0.003 * rate) as usize)),
            gain: [1.0; 2],
            level: [1.0; 2],
            hold: [0.0; 2],
            count: 0.0,
            wow: [0.0; 2],
            rng: Rng(0xCA5E),
            hiss: [0.0; 2],
        })
    },
};

struct Heat {
    rate: f32,
    v: [f32; 8],
    over: [Over; 2],
    bend: [Bend; 2],
    /// Divide sotto e sopra la nota scelta (due volte ognuno), e ruota il suono diretto allo stesso modo.
    cut: [Biquad; 5],
    /// I bassi che riempiono il trasformatore.
    deep: Biquad,
    /// Pendenza prima e dopo, tono, e la gobba bassa del nastro.
    tilt: [Biquad; 4],
    dc: Biquad,
    late: Late,
    tape: [Line; 2],
    /// Spinta e livello che la compensa: dove si va e dove si è.
    gain: [f32; 2],
    level: [f32; 2],
    hold: [f32; 2],
    count: f32,
    wow: [f32; 2],
    rng: Rng,
    hiss: [f32; 2],
}

/// La curva di ogni tipo.
const CURVE: [Curve; 5] = [Curve::Soft, Curve::Tube, Curve::Hard, Curve::Soft, Curve::Hard];

/// Quanto alzare per ridare la forza di prima a un seno da -12 dB.
fn level(c: Curve, gain: f32) -> f32 {
    let wave = |i: usize| sin(TAU * (i as f32 + 0.5) / 32.0) * 0.25;
    let force = |f: &dyn Fn(f32) -> f32| sqrt((0..32).map(|i| f(wave(i)) * f(wave(i))).sum());
    force(&|x| x) / force(&|x| c.at(x * gain))
}

impl Heat {
    fn precise(&self) -> bool {
        self.v[7] < 0.5 && self.v[0] < 4.0
    }

    /// Il punto intorno a cui il nastro oscilla, in campioni.
    fn center(&self) -> usize {
        if self.v[6] > 0.0 { (0.001 * self.rate) as usize } else { 0 }
    }
}

impl Core for Heat {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        let kind = v[0] as usize;
        for (f, kind) in self.cut.iter_mut().zip([Filter::LowPass, Filter::LowPass, Filter::HighPass, Filter::HighPass, Filter::AllPass]) {
            f.c = Coefs::new(kind, self.rate, v[1], FRAC_1_SQRT_2, 0.0);
        }
        self.deep.c = Coefs::matched(Filter::LowPass, self.rate * if self.precise() { 4.0 } else { 1.0 }, 160.0, 0.5, 0.0);
        self.dc.c = Coefs::matched(Filter::HighPass, self.rate, 8.0, FRAC_1_SQRT_2, 0.0);
        // Il nastro scalda per primi gli acuti: li alza prima della curva e li rimette a posto dopo.
        let lean = v[3] * 0.09 - if kind == 0 { 5.0 } else { 0.0 };
        let shelf = |db: f32| Coefs::matched(Filter::HighShelf, self.rate, 1500.0, 0.5, db);
        (self.tilt[0].c, self.tilt[1].c, self.tilt[2].c) = (shelf(-lean), shelf(lean), shelf(v[4] * 0.12));
        self.tilt[3].c = Coefs::matched(Filter::Peak, self.rate, 70.0, 0.8, if kind == 0 { 0.08 * v[2].min(18.0) } else { 0.0 });
        self.gain[0] = db(v[2]);
        // Forte uguale: un suono a -12 dB esce a -12 dB.
        self.level[0] = if kind == 4 { 1.0 } else { level(CURVE[kind], self.gain[0]) };
        let n = self.delay();
        if n != self.late.len() {
            self.late = Late::new(n);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: [&[f32]; 2], _: &Time) {
        let v = self.v;
        let (kind, precise, center) = (v[0] as usize, self.precise(), self.center());
        let (curve, k) = (CURVE[kind], follow(self.rate, 10.0));
        let hiss = if v[5] > 0.0 { db(v[5] * 0.36 - 84.0) } else { 0.0 };
        let deep = v[6] / 100.0 * 0.0009 * self.rate;
        // Digitale: meno gradini e meno campioni quanto più si spinge.
        let (grid, every) = (exp2(15.0 - v[2] * 0.36), exp2(v[2] * 0.11));
        for (l, r) in l.iter_mut().zip(r) {
            let mut x = [*l, *r];
            for p in [&mut self.gain, &mut self.level] {
                p[1] = p[0] + (p[1] - p[0]) * k;
            }
            let (g, level) = (self.gain[1], self.level[1]);
            let mut under = [0.0; 2];
            if v[1] > 20.0 {
                let [a, b, c, d, _] = &mut self.cut;
                let two = |f: &mut Biquad, g: &mut Biquad| [0, 1].map(|c| g.tick(c, f.tick(c, x[c])));
                let (low, high) = (two(a, b), two(c, d));
                x = high;
                under = self.late.tick(low);
            }
            if kind == 4 {
                self.count += 1.0;
                if self.count >= every {
                    self.count -= every;
                    self.hold = x.map(|x| round(x.clamp(-1.0, 1.0) * grid) / grid);
                }
                x = self.hold;
            }
            for (c, x) in x.iter_mut().enumerate() {
                if kind < 4 {
                    let y = self.tilt[0].tick(c, *x);
                    let (bend, fill) = (&mut self.bend[c], &mut self.deep);
                    let mut f = |y: f32| {
                        if kind < 3 {
                            return bend.tick(curve, y * g) * level;
                        }
                        // Il trasformatore si riempie coi bassi; sopra passa intero.
                        let low = fill.tick(c, y);
                        bend.tick(curve, low * g) * level + y - low
                    };
                    let y = if precise { self.over[c].run(y, f) } else { f(y) };
                    *x = self.tilt[1].tick(c, self.dc.tick(c, y));
                    *x = self.tilt[3].tick(c, *x);
                }
                *x = self.tilt[2].tick(c, *x);
                if hiss > 0.0 {
                    // Un fruscio con meno bassi, come quello vero.
                    let n = self.rng.f();
                    self.hiss[c] += (n - self.hiss[c]) * 0.3;
                    *x += (n - self.hiss[c]) * hiss;
                }
            }
            if center > 0 {
                for (p, hz) in self.wow.iter_mut().zip([0.71, 6.3]) {
                    *p = fract(*p + hz / self.rate);
                }
                let d = center as f32 + deep * (0.8 * sin(TAU * self.wow[0]) + 0.2 * sin(TAU * self.wow[1]));
                for (t, x) in self.tape.iter_mut().zip(&mut x) {
                    t.push(*x);
                    *x = t.read(d + 1.0);
                }
            }
            (*l, *r) = (x[0] + under[0], x[1] + under[1]);
        }
    }

    fn pass(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.v[1] > 20.0 { [0, 1].map(|c| self.cut[4].tick(c, x[c])) } else { x }
    }

    fn delay(&self) -> usize {
        self.center() + if self.precise() { DELAY } else { 0 }
    }

    /// Quanto esce per quanto entra, da -1 a 1.
    fn curve(&self, _: Option<usize>, x: f32) -> f32 {
        if self.v[0] >= 4.0 {
            let grid = exp2(15.0 - self.v[2] * 0.36);
            return round(x * grid) / grid;
        }
        CURVE[self.v[0] as usize].at(x * self.gain[0]) * self.level[0]
    }

    fn reset(&mut self) {
        self.over.iter_mut().for_each(Over::reset);
        self.tape.iter_mut().for_each(Line::clear);
        for f in self.tilt.iter_mut().chain(&mut self.cut).chain([&mut self.deep, &mut self.dc]) {
            *f = Biquad::new(f.c);
        }
        self.late.reset();
        (self.bend, self.hold) = ([Bend::default(); 2], [0.0; 2]);
    }
}
