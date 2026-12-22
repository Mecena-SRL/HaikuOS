//! Transitori: tira o abbassa il colpo e la coda. Guarda di quanto il suono sale o scende, non quanto è
//! forte, così lavora uguale sui colpi piano.
use super::super::math::*;
use super::{follow, num, pick, Core, Ear, Family, Info, Time};
use alloc::boxed::Box;

pub(super) static INFO: Info = Info {
    id: "transitori",
    name: "Transitori",
    family: Family::Volume,
    params: &[
        num("attacco", "Attacco", "%", -100.0, 100.0, 0.0),
        num("coda", "Coda", "%", -100.0, 100.0, 0.0),
        num("fine", "Dove finisce il colpo", "ms", 2.0, 80.0, 18.0),
        num("da", "Lavora sopra", "Hz", 20.0, 5000.0, 20.0),
        num("fino", "Lavora sotto", "Hz", 100.0, 20_000.0, 20_000.0),
        num("piano", "Segue anche i colpi piano", "%", 0.0, 100.0, 70.0),
        pick("zero", "Se passa lo zero", &["Arrotonda", "Lascia passare"]),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Transient { rate, v: [0.0; 7], ear: Ear::new(), part: Ear::new(), split: false, top: (0.0, 0), env: [-90.0; 4], k: [[0.0; 2]; 4], g: 0.0, soft: follow(rate, 0.7) }),
};

struct Transient {
    rate: f32,
    v: [f32; 7],
    ear: Ear,
    part: Ear,
    split: bool,
    /// La cima delle ultime onde, e per quanti campioni ancora vale.
    top: (f32, usize),
    /// Quattro inseguitori in dB: svelto e lento a salire, svelto e lento a scendere.
    env: [f32; 4],
    k: [[f32; 2]; 4],
    g: f32,
    soft: f32,
}

impl Core for Transient {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        let f = |ms: f32| follow(self.rate, ms);
        self.k = [[f(0.3), f(40.0)], [f(v[2]), f(40.0)], [f(0.3), f(30.0)], [f(0.3), f(30.0 + v[2] * 12.0)]];
        self.split = v[3] > 20.0 || v[4] < 20_000.0;
        self.ear.set(self.rate, v[3], v[4].max(v[3]));
        self.part.set(self.rate, v[3], v[4].max(v[3]));
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        let v = self.v;
        let (hold, fall) = ((0.013 * self.rate) as usize, follow(self.rate, 4.0));
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let k = self.ear.tick([key[0][i], key[1][i]]);
            // Tenere la cima per 13 ms: fra un'onda e l'altra di una nota bassa non è un colpo nuovo.
            let x = k[0].abs().max(k[1].abs());
            self.top = match self.top {
                (t, _) if x >= t => (x, hold),
                (t, 0) => (t * fall, 0),
                (t, n) => (t, n - 1),
            };
            let x = to_db(self.top.0 + 3e-5);
            for (e, k) in self.env.iter_mut().zip(self.k) {
                *e = x + (*e - x) * k[(x < *e) as usize];
            }
            let (hit, tail) = ((self.env[0] - self.env[1]).max(0.0), (self.env[3] - self.env[2]).max(0.0));
            // I colpi piano contano quanto si vuole; il fruscio di fondo mai.
            let floor = -20.0 - v[5] * 0.4;
            let weigh = ((self.env[3] - floor) / 10.0).clamp(0.0, 1.0);
            let to = (hit.min(15.0) * v[0] / 100.0 + tail.min(18.0) * v[1] / 100.0) * weigh;
            self.g = to + (self.g - to) * self.soft;
            let g = db(self.g);
            let x = [*l, *r];
            let y = if self.split {
                let part = self.part.tick(x);
                [x[0] + part[0] * (g - 1.0), x[1] + part[1] * (g - 1.0)]
            } else {
                x.map(|x| x * g)
            };
            [*l, *r] = if v[6] < 0.5 { y.map(round_off) } else { y };
        }
    }

    fn gain(&self, _: usize) -> f32 {
        self.g
    }

    fn reset(&mut self) {
        self.ear.reset();
        self.part.reset();
        (self.top, self.env, self.g) = ((0.0, 0), [-90.0; 4], 0.0);
    }
}

/// Dritto fino a tre quarti, poi si piega e non passa mai lo zero.
#[inline]
fn round_off(x: f32) -> f32 {
    let o = x.abs() - 0.75;
    if o <= 0.0 { x } else { (0.75 + 0.25 * tanh(o * 4.0)).copysign(x) }
}
