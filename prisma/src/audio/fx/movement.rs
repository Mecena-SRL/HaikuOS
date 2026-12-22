//! Movimento: otto moti con lo stesso giro, libero o a tempo. I bassi sotto una nota restano fermi.
use super::super::{dsp::*, math::*};
use super::{follow, gear, num, pick, Core, Family, Info, Time};
use alloc::boxed::Box;
use core::f32::consts::{FRAC_PI_2, TAU};

pub(super) static INFO: Info = Info {
    id: "movimento",
    name: "Movimento",
    family: Family::Space,
    params: &[
        gear("moto", "Moto", &["Coro", "Flanger", "Phaser", "Tremolo", "Vibrato", "Rotante", "Giro", "Filtro"]),
        pick("da", "Lo muove", &["Il tempo", "Libero"]),
        num("ogni", "Un giro ogni", "quarti", 0.0625, 64.0, 4.0),
        num("hz", "Un giro ogni", "Hz", 0.02, 20.0, 0.6),
        num("profondo", "Profondo", "%", 0.0, 100.0, 50.0),
        num("copie", "Copie", "", 1.0, 8.0, 3.0),
        num("lontane", "Lontane fra loro", "°", 0.0, 360.0, 120.0),
        num("largo", "Largo", "%", 0.0, 100.0, 100.0),
        num("torna", "Torna indietro", "%", -95.0, 95.0, 0.0),
        num("bassi", "Bassi fermi sotto", "Hz", 20.0, 500.0, 20.0),
        num("centro", "Intorno a", "Hz", 100.0, 8000.0, 900.0),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| {
        Box::new(Movement {
            rate,
            v: [0.0; 11],
            line: [Line::new((0.03 * rate) as usize), Line::new((0.03 * rate) as usize)],
            low: Biquad::default(),
            still: false,
            phase: 0.0,
            speed: 0.0,
            drum: 0.0,
            deep: 0.0,
            back: [0.0; 2],
            all: [[0.0; 8]; 2],
            f: [Biquad::default(); 2],
            horn: [Biquad::default(); 2],
        })
    },
};

/// Ogni quanti campioni si rifanno i conti lenti: seni, filtri, guadagni.
const STEP: usize = 16;

struct Movement {
    rate: f32,
    v: [f32; 11],
    line: [Line; 2],
    low: Biquad,
    still: bool,
    phase: f32,
    speed: f32,
    drum: f32,
    deep: f32,
    back: [f32; 2],
    all: [[f32; 8]; 2],
    f: [Biquad; 2],
    horn: [Biquad; 2],
}

/// Un valore lento portato liscio da un passo all'altro.
#[inline]
fn slide(a: f32, b: f32, i: usize, n: usize) -> f32 {
    a + (b - a) * (i + 1) as f32 / n as f32
}

impl Movement {
    /// Fase del lato `c`, spostata di `part` giri.
    fn wave(&self, phase: f32, c: usize, part: f32) -> f32 {
        // «Largo» sfasa i due lati fino a un quarto di giro.
        sin(TAU * fract(phase + part + if c == 1 { 0.25 * self.v[7] / 100.0 } else { 0.0 }))
    }

    /// Ritardo in campioni di ogni copia, per i moti che spostano il suono nel tempo.
    fn late(&self, kind: usize, phase: f32, c: usize, copy: usize, deep: f32) -> f32 {
        let ms = |x: f32| x * self.rate / 1000.0;
        let w = self.wave(phase, c, copy as f32 * self.v[6] / 360.0);
        match kind {
            0 => ms(6.0 + 0.7 * copy as f32 + 9.0 * deep * (0.5 + 0.5 * w)),
            1 => ms(0.1 + 6.0 * deep * (0.5 + 0.5 * w)),
            // Il vibrato arriva a un semitono: più è lento, più strada fa.
            _ => 1.0 + (0.0595 * deep / (TAU * self.speed.max(0.05)) * self.rate).min(ms(12.0)) * (1.0 + w),
        }
    }
}

impl Core for Movement {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        self.still = v[9] > 20.0;
        self.low.c = Coefs::matched(Filter::LowPass, self.rate, v[9], core::f32::consts::FRAC_1_SQRT_2, 0.0);
        self.horn[0].c = Coefs::new(Filter::LowPass, self.rate, 800.0, 0.5, 0.0);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: [&[f32]; 2], t: &Time) {
        let v = self.v;
        let (kind, timed) = (v[0] as usize, v[1] < 0.5);
        // Una copia può entrare o uscire a poco a poco.
        let many = if kind == 0 { v[5] } else { 1.0 };
        let copies = -floor(-many) as usize;
        let want = if timed { t.bpm / 60.0 / v[2] } else { v[3] };
        // A tempo la fase è quella del brano: se è altrove ci scivola, senza salti.
        let mut push = 0.0;
        if timed && t.rolling {
            let turn = t.beat / v[2] as f64;
            let off = (turn - turn as i64 as f64) as f32 - self.phase;
            push = (off - round(off)).clamp(-0.02, 0.02) / l.len().max(1) as f32;
        }
        let feed = v[8] / 100.0;
        for (l, r) in l.chunks_mut(STEP).zip(r.chunks_mut(STEP)) {
            let n = l.len();
            let (was, deep0) = (self.phase, self.deep);
            // Il rotante ha un peso: prende e perde velocità in un secondo.
            self.speed = want + (self.speed - want) * if kind == 5 && !timed && self.speed > 0.0 { follow(self.rate / n as f32, 600.0) } else { 0.0 };
            let step = self.speed / self.rate + push;
            self.phase = was + step * n as f32;
            self.deep = v[4] / 100.0 + (self.deep - v[4] / 100.0) * follow(self.rate / n as f32, 20.0);
            let (now, deep1) = (self.phase, self.deep);
            let drum = self.drum;
            self.drum = fract(drum + step * n as f32 * 0.87);
            for (c, s) in [&mut *l, &mut *r].into_iter().enumerate() {
                let mut low = [0.0; STEP];
                if self.still {
                    for (x, low) in s.iter_mut().zip(&mut low) {
                        *low = self.low.tick(c, *x);
                        *x -= *low;
                    }
                }
                match kind {
                    0 | 1 | 4 => {
                        let norm = 1.0 / sqrt(1.0 + many);
                        let d: [(f32, f32); 8] = core::array::from_fn(|k| if k < copies { (self.late(kind, was, c, k, deep0), self.late(kind, now, c, k, deep1)) } else { (1.0, 1.0) });
                        for (i, x) in s.iter_mut().enumerate() {
                            self.line[c].push(*x + if kind == 1 { self.back[c] * feed } else { 0.0 });
                            let mut wet = 0.0;
                            for (k, d) in d[..copies].iter().enumerate() {
                                let y = self.line[c].read(slide(d.0, d.1, i, n)) * (many - k as f32).min(1.0);
                                wet += if k % 2 == 1 { -y } else { y };
                            }
                            self.back[c] = wet;
                            *x = match kind {
                                4 => wet,
                                1 => (*x + wet) * 0.5,
                                _ => (*x + wet) * norm,
                            };
                        }
                    }
                    2 => {
                        // Otto passa-tutto del primo ordine: quattro buche che vanno su e giù.
                        let at = |p: f32, d: f32| {
                            let w = tan((v[10] * exp2(2.0 * d * self.wave(p, c, 0.0)) / self.rate).min(0.45) * core::f32::consts::PI);
                            (w - 1.0) / (w + 1.0)
                        };
                        let (a0, a1) = (at(was, deep0), at(now, deep1));
                        for (i, x) in s.iter_mut().enumerate() {
                            let a = slide(a0, a1, i, n);
                            let mut y = *x + self.back[c] * feed;
                            for z in &mut self.all[c] {
                                let o = a * y + *z;
                                *z = y - a * o;
                                y = o;
                            }
                            self.back[c] = y;
                            *x = (*x + y) * 0.5;
                        }
                    }
                    3 | 6 => {
                        let at = |p: f32, d: f32| {
                            if kind == 3 {
                                return 1.0 - d * (0.5 + 0.5 * self.wave(p, c, 0.0));
                            }
                            // Il giro sposta il suono fra i lati senza cambiare quanto è forte.
                            let a = (1.0 + d * sin(TAU * fract(p))) * FRAC_PI_2 * 0.5;
                            (if c == 0 { cos(a) } else { sin(a) }) * core::f32::consts::SQRT_2
                        };
                        let (a, b) = (at(was, deep0), at(now, deep1));
                        s.iter_mut().enumerate().for_each(|(i, x)| *x *= slide(a, b, i, n));
                    }
                    5 => {
                        // Tromba e tamburo girano a velocità diverse; il suono si alza quando la tromba viene avanti.
                        let side = if c == 0 { 0.0 } else { 0.5 * v[7] / 100.0 };
                        let (hs, hc) = sincos(TAU * fract(was + side));
                        let (hs1, hc1) = sincos(TAU * fract(now + side));
                        let (ds, ds1) = (sin(TAU * fract(drum + side)), sin(TAU * fract(self.drum + side)));
                        let ms = self.rate / 1000.0;
                        self.f[c].c = Coefs::new(Filter::HighShelf, self.rate, 2500.0, 0.6, -7.0 * deep1 * (1.0 - hc1));
                        for (i, x) in s.iter_mut().enumerate() {
                            let low = self.horn[0].tick(c, *x);
                            let high = *x - low;
                            self.line[c].push(high);
                            let y = self.line[c].read(ms * (1.0 + 0.55 * deep1) + ms * 0.55 * slide(deep0 * hs, deep1 * hs1, i, n));
                            let y = self.f[c].tick(0, y) * (1.0 + 0.45 * slide(deep0 * hc, deep1 * hc1, i, n));
                            *x = y + low * (1.0 + 0.25 * slide(deep0 * ds, deep1 * ds1, i, n));
                        }
                    }
                    _ => {
                        let hz = v[10] * exp2(3.0 * deep1 * self.wave(now, c, 0.0));
                        self.f[c].c = Coefs::new(Filter::LowPass, self.rate, hz.clamp(30.0, self.rate * 0.45), 0.707 + 5.0 * feed.abs(), 0.0);
                        s.iter_mut().for_each(|x| *x = self.f[c].tick(0, *x));
                    }
                }
                if self.still {
                    s.iter_mut().zip(low).for_each(|(x, low)| *x += low);
                }
            }
            self.phase = fract(self.phase);
        }
    }

    fn gain(&self, _: usize) -> f32 {
        self.phase
    }

    fn reset(&mut self) {
        self.line.iter_mut().for_each(Line::clear);
        for f in self.f.iter_mut().chain(&mut self.horn).chain([&mut self.low]) {
            *f = Biquad::new(f.c);
        }
        (self.back, self.all) = ([0.0; 2], [[0.0; 8]; 2]);
    }
}
