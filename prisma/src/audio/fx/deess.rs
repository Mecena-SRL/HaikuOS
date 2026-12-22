//! Sibilanti: riconosce le esse da quanto pesano gli acuti sul resto della voce, non da quanto è forte chi
//! canta, e abbassa solo quella fascia o tutto.
use super::super::{dsp::*, math::*};
use super::{follow, num, pick, Core, Ear, Family, Info, Late, Time};
use alloc::boxed::Box;

pub(super) static INFO: Info = Info {
    id: "sibilanti",
    name: "Sibilanti",
    family: Family::Voice,
    params: &[
        num("da", "Cerca da", "Hz", 2000.0, 10_000.0, 5200.0),
        num("fino", "Cerca fino a", "Hz", 4000.0, 16_000.0, 9800.0),
        pick("abbassa", "Abbassa", &["Solo la fascia", "Tutto"]),
        num("quanto", "Quanto, al massimo", "dB", 0.0, 24.0, 8.0),
        pick("da_sola", "Soglia", &["Da sola", "A mano"]),
        num("soglia", "Soglia", "dB", -60.0, 0.0, -30.0),
        pick("cerca", "Che cosa cerca", &["Esse e zeta", "Anche effe e sci"]),
        num("prima", "Si accorge prima", "ms", 0.0, 10.0, 3.0),
        pick("ascolta", "Ascolta", &["La voce", "Solo le esse"]),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Deess { rate, v: [0.0; 9], ear: Ear::new(), solo: Ear::new(), hold: Late::new(0), pow: [0.0; 2], g: 0.0, dip: Biquad::default(), i: 0, k: [follow(rate, 2.0), follow(rate, 1.0), follow(rate, 35.0)] }),
};

/// Ogni quanti campioni si rifà il filtro.
const STEP: usize = 16;

struct Deess {
    rate: f32,
    v: [f32; 9],
    ear: Ear,
    solo: Ear,
    hold: Late,
    /// Forza della fascia e di tutto il resto.
    pow: [f32; 2],
    g: f32,
    dip: Biquad,
    i: usize,
    k: [f32; 3],
}

impl Core for Deess {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        let (lo, hi) = (v[0], v[1].max(v[0] * 1.1));
        self.ear.set(self.rate, lo, hi);
        self.solo.set(self.rate, lo, hi);
        let n = (v[7] * self.rate / 1000.0) as usize;
        if n != self.hold.len() {
            self.hold = Late::new(n);
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        let v = self.v;
        let (lo, hi) = (v[0], v[1].max(v[0] * 1.1));
        let (mid, q) = (sqrt(lo * hi), sqrt(lo * hi) / (hi - lo));
        // Una esse ha quasi tutta la forza nella fascia; una effe la sparge.
        let from = if v[6] < 0.5 { -7.0 } else { -12.0 };
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let k = [key[0][i], key[1][i]];
            let band = self.ear.tick(k);
            for (p, x) in self.pow.iter_mut().zip([band, k]) {
                let e = x[0] * x[0] + x[1] * x[1];
                *p = e + (*p - e) * self.k[0];
            }
            let x = self.hold.tick([*l, *r]);
            if self.i == 0 {
                let (b, all) = (3.0103 * log2(self.pow[0] + 1e-10), 3.0103 * log2(self.pow[1] + 1e-10));
                let want = if v[4] < 0.5 {
                    // Quanto la fascia pesa sul tutto, e solo se non è un respiro lontano.
                    ((b - all - from) / 4.0).clamp(0.0, 1.0) * ((b + 55.0) / 10.0).clamp(0.0, 1.0) * v[3]
                } else {
                    (b - v[5]).clamp(0.0, v[3])
                };
                let k = self.k[if want > self.g { 1 } else { 2 }];
                self.g = want + (self.g - want) * pow(k, STEP as f32);
                if v[2] < 0.5 {
                    self.dip.c = Coefs::matched(Filter::Peak, self.rate, mid, q, -self.g);
                }
            }
            self.i = (self.i + 1) % STEP;
            [*l, *r] = if v[8] > 0.5 {
                self.solo.tick(x)
            } else if v[2] < 0.5 {
                [self.dip.tick(0, x[0]), self.dip.tick(1, x[1])]
            } else {
                let g = db(-self.g);
                x.map(|x| x * g)
            };
        }
    }

    fn delay(&self) -> usize {
        self.hold.len()
    }

    fn gain(&self, _: usize) -> f32 {
        -self.g
    }

    fn reset(&mut self) {
        self.ear.reset();
        self.solo.reset();
        self.hold.reset();
        self.dip = Biquad::new(self.dip.c);
        (self.pow, self.g) = ([0.0; 2], 0.0);
    }
}
