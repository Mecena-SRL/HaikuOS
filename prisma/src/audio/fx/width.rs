//! Larghezza: quanto sta ai lati, i bassi al centro, il ventaglio che gira, e due lati nati da uno.
use super::super::{dsp::*, math::*};
use super::{follow, gear, num, pick, Core, Family, Info, Time};
use alloc::boxed::Box;

pub(super) static INFO: Info = Info {
    id: "larghezza",
    name: "Larghezza",
    family: Family::Order,
    params: &[
        num("largo", "Largo", "%", 0.0, 200.0, 100.0),
        num("bassi", "Bassi al centro sotto", "Hz", 20.0, 500.0, 20.0),
        num("gira", "Gira tutto", "°", -45.0, 45.0, 0.0),
        gear("da_una", "Da una traccia sola", &["Com'è", "Due, sfalsate"]),
        num("sfalsa", "Sfalsate di", "ms", 2.0, 30.0, 11.0),
        pick("verso", "Verso", &["Dritto", "Lati scambiati", "Destra capovolta"]),
        pick("prova", "Prova", &["No", "In una cassa sola"]),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Width { rate, line: Line::new((0.031 * rate) as usize), low: [Biquad::default(); 2], cut: false, late: 0.0, m: [[0.0; 4]; 2], k: follow(rate, 5.0) }),
};

struct Width {
    rate: f32,
    line: Line,
    low: [Biquad; 2],
    cut: bool,
    late: f32,
    /// Da centro, lati e sfalsato a sinistra e destra: dove si va e dove si è.
    m: [[f32; 4]; 2],
    k: f32,
}

impl Core for Width {
    fn set(&mut self, v: &[f32]) {
        let (s, c) = sincos(v[2] * core::f32::consts::PI / 180.0);
        let wide = v[0] / 100.0;
        self.cut = v[1] > 20.0;
        self.low.iter_mut().for_each(|f| f.c = Coefs::matched(Filter::HighPass, self.rate, v[1], core::f32::consts::FRAC_1_SQRT_2, 0.0));
        self.late = v[4] * self.rate / 1000.0;
        // Girare è una rotazione fra centro e lati: l'energia resta quella.
        let (mut l, mut r) = ([c - s, (c + s) * wide], [c + s, (s - c) * wide]);
        match v[5] as usize {
            1 => core::mem::swap(&mut l, &mut r),
            2 => r = r.map(|x| -x),
            _ => {}
        }
        if v[6] > 0.5 {
            let m = [(l[0] + r[0]) * 0.5, (l[1] + r[1]) * 0.5];
            (l, r) = (m, m);
        }
        self.m[0] = [l[0], l[1], r[0], r[1]];
        self.late *= v[3];
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: [&[f32]; 2], _: &Time) {
        for (l, r) in l.iter_mut().zip(r) {
            let (m, mut s) = ((*l + *r) * 0.5, (*l - *r) * 0.5);
            // Il centro sfalsato va sui lati: in una cassa sola si toglie da sé.
            self.line.push(m);
            if self.late > 0.0 {
                s += self.line.read(self.late) * 0.6;
            }
            if self.cut {
                s = self.low.iter_mut().fold(s, |s, f| f.tick(0, s));
            }
            let [to, now] = &mut self.m;
            for (n, t) in now.iter_mut().zip(to) {
                *n = *t + (*n - *t) * self.k;
            }
            (*l, *r) = (m * now[0] + s * now[1], m * now[2] + s * now[3]);
        }
    }

    fn reset(&mut self) {
        self.line.clear();
        self.low.iter_mut().for_each(|f| *f = Biquad::new(f.c));
    }
}
