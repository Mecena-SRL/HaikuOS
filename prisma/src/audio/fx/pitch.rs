//! Che nota è: il ritardo a cui il suono somiglia di più a se stesso (P. McLeod e G. Wyvill, «A smarter way
//! to find pitch», 2005), con le trasformate.
use super::super::{math::*, vorbis::fft};
use alloc::{vec, vec::Vec};
use core::f32::consts::TAU;

pub(super) struct Pitch {
    n: usize,
    tw: Vec<(f32, f32)>,
    z: Vec<(f32, f32)>,
    r: Vec<f32>,
}

impl Pitch {
    /// Guarda `n` campioni per volta (una potenza di due): servono almeno due onde della nota più bassa.
    pub fn new(n: usize) -> Pitch {
        let tw = (0..n).map(|k| TAU * k as f32 / (2 * n) as f32).map(|a| (cos(a), -sin(a))).collect();
        Pitch { n, tw, z: vec![(0.0, 0.0); 2 * n], r: vec![0.0; n / 2 + 1] }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    /// Periodo in campioni e quanto è sicura (da 0 a 1), fra `min` e `max` campioni.
    pub fn find(&mut self, x: impl Fn(usize) -> f32, min: f32, max: f32) -> Option<(f32, f32)> {
        let n = self.n;
        let mean = (0..n).map(&x).sum::<f32>() / n as f32;
        self.z.iter_mut().enumerate().for_each(|(i, z)| *z = (if i < n { x(i) - mean } else { 0.0 }, 0.0));
        let total: f32 = self.z[..n].iter().map(|z| z.0 * z.0).sum();
        if total < 1e-7 * n as f32 {
            return None;
        }
        // Energia che resta a ogni ritardo: il suono contro se stesso senza chi esce dalla finestra.
        let mut m = 2.0 * total;
        let top = (max as usize + 2).min(n / 2);
        for (t, r) in self.r[..=top].iter_mut().enumerate() {
            *r = m;
            let (a, b) = (self.z[t].0, self.z[n - 1 - t].0);
            m -= a * a + b * b;
        }
        fft(&mut self.z, &self.tw);
        self.z.iter_mut().for_each(|z| *z = (z.0 * z.0 + z.1 * z.1, 0.0));
        fft(&mut self.z, &self.tw);
        let g = 1.0 / (2 * n) as f32;
        for (r, z) in self.r[..=top].iter_mut().zip(&self.z) {
            *r = 2.0 * z.0 * g / r.max(1e-9);
        }
        // Una cima per ogni tratto sopra lo zero, dopo il primo; vince la prima quasi alta come la più alta.
        let r = &self.r[..=top];
        let start = r.iter().position(|x| *x < 0.0)?.max(min as usize).max(1);
        let tips = || (start..top).filter(|&t| r[t] > 0.3 && r[t] >= r[t - 1] && r[t] > r[t + 1]);
        let best = tips().map(|t| r[t]).fold(0.0, f32::max);
        let t = tips().find(|&t| r[t] >= 0.9 * best)?;
        let (a, b, c) = (r[t - 1], r[t], r[t + 1]);
        let bend = 2.0 * b - a - c;
        let off = if bend > 0.0 { (c - a) / (2.0 * bend) } else { 0.0 };
        Some((t as f32 + off, (b + (c - a) * off * 0.25).min(1.0)))
    }
}
