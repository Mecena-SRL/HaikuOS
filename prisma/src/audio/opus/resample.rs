//! Interpolatore polifase (sinc con finestra) da 8/12/16 kHz a 48 kHz per l'uscita SILK.
use crate::audio::math::{cos, sin};
use alloc::{vec, vec::Vec};

pub struct Resampler {
    l: usize,
    h: usize,
    taps: Vec<f32>,
    hist: Vec<f32>,
}

impl Resampler {
    /// `l`: fattore (6, 4 o 3); `h`: semi-ampiezza del filtro in campioni d'ingresso.
    pub fn new(l: usize, h: usize) -> Resampler {
        let fc = 0.97f32;
        let mut taps = vec![0f32; l * 2 * h];
        for p in 0..l {
            let mut sum = 0f32;
            for j in 0..2 * h {
                let tau = j as f32 - h as f32 + p as f32 / l as f32;
                let x = core::f32::consts::PI * fc * tau;
                let sinc = if x.abs() < 1e-6 { 1.0 } else { sin(x) / x };
                // finestra di Blackman-Harris sull'intervallo (-h, h)
                let u = (tau + h as f32) / (2.0 * h as f32);
                let w = if u <= 0.0 || u >= 1.0 {
                    0.0
                } else {
                    let a = 2.0 * core::f32::consts::PI * u;
                    0.35875 - 0.48829 * cos(a) + 0.14128 * cos(2.0 * a) - 0.01168 * cos(3.0 * a)
                };
                let v = fc * sinc * w;
                taps[p * 2 * h + j] = v;
                sum += v;
            }
            for j in 0..2 * h {
                taps[p * 2 * h + j] /= sum;
            }
        }
        Resampler { l, h, taps, hist: vec![0.0; 2 * h] }
    }

    pub fn delay(&self) -> usize {
        self.h * self.l
    }

    pub fn reset(&mut self) {
        for v in self.hist.iter_mut() {
            *v = 0.0;
        }
    }

    pub fn process(&mut self, x: &[f32], out: &mut Vec<f32>) {
        let n2 = 2 * self.h;
        for &v in x {
            // hist[0] = più recente
            self.hist.copy_within(0..n2 - 1, 1);
            self.hist[0] = v;
            for p in 0..self.l {
                let t = &self.taps[p * n2..(p + 1) * n2];
                let mut s = 0f32;
                for j in 0..n2 {
                    s += t[j] * self.hist[j];
                }
                out.push(s);
            }
        }
    }
}
