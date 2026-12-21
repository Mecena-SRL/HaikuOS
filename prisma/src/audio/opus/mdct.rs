//! IMDCT per CELT: DCT-IV via FFT complessa a radice mista (dimensioni 5-lisce).
use crate::audio::math::{cos, sin};
use alloc::{vec, vec::Vec};

pub struct Fft {
    n: usize,
    factors: Vec<usize>,
    tw: Vec<(f32, f32)>,
}

impl Fft {
    pub fn new(n: usize) -> Fft {
        let mut factors = Vec::new();
        let mut m = n;
        for f in [4usize, 2, 3, 5] {
            while m % f == 0 {
                factors.push(f);
                m /= f;
            }
        }
        assert!(m == 1, "FFT: dimensione non 5-liscia");
        let tw = (0..n)
            .map(|k| {
                let a = -2.0 * core::f32::consts::PI * k as f32 / n as f32;
                (cos(a), sin(a))
            })
            .collect();
        Fft { n, factors, tw }
    }

    /// DFT in avanti, fuori posto.
    pub fn run(&self, x: &[(f32, f32)], out: &mut [(f32, f32)]) {
        self.rec(x, 1, out, self.n, 0);
    }

    fn rec(&self, x: &[(f32, f32)], stride: usize, out: &mut [(f32, f32)], n: usize, fi: usize) {
        if n == 1 {
            out[0] = x[0];
            return;
        }
        let p = self.factors[fi];
        let m = n / p;
        for q in 0..p {
            self.rec(&x[q * stride..], stride * p, &mut out[q * m..(q + 1) * m], m, fi + 1);
        }
        // butterfly: out[k + j*m] = sum_q w^(q*(k + j*m)) * sub_q[k]
        let step = self.n / n;
        let mut tmp = [(0f32, 0f32); 5];
        for k in 0..m {
            for q in 0..p {
                let (re, im) = out[q * m + k];
                let (wr, wi) = self.tw[(q * k * step) % self.n];
                tmp[q] = (re * wr - im * wi, re * wi + im * wr);
            }
            for j in 0..p {
                let mut sr = 0f32;
                let mut si = 0f32;
                for q in 0..p {
                    let (wr, wi) = self.tw[((q * j * m) % n) * step];
                    sr += tmp[q].0 * wr - tmp[q].1 * wi;
                    si += tmp[q].0 * wi + tmp[q].1 * wr;
                }
                out[j * m + k] = (sr, si);
            }
        }
    }
}

/// DCT-IV di dimensione `m` (m/2 pari alle dimensioni dell'FFT).
pub struct Dct4 {
    m: usize,
    fft: Fft,
    tw: Vec<(f32, f32)>,
    tw2: Vec<(f32, f32)>,
}

impl Dct4 {
    pub fn new(m: usize) -> Dct4 {
        let h = m / 2;
        let tw = (0..h)
            .map(|n| {
                let a = -core::f32::consts::PI * (4 * n + 1) as f32 / (4 * m) as f32;
                (cos(a), sin(a))
            })
            .collect();
        let tw2 = (0..h)
            .map(|k| {
                let a = -core::f32::consts::PI * k as f32 / m as f32;
                (cos(a), sin(a))
            })
            .collect();
        Dct4 { m, fft: Fft::new(h), tw, tw2 }
    }

    /// X[k] = sum x[n] cos(pi/m (n+.5)(k+.5)).
    pub fn run(&self, x: &[f32], out: &mut [f32]) {
        let h = self.m / 2;
        let mut t = vec![(0f32, 0f32); h];
        for n in 0..h {
            let (a, b) = (x[2 * n], x[self.m - 1 - 2 * n]);
            let (wr, wi) = self.tw[n];
            t[n] = (a * wr - b * wi, a * wi + b * wr);
        }
        let mut f = vec![(0f32, 0f32); h];
        self.fft.run(&t, &mut f);
        for k in 0..h {
            let (wr, wi) = self.tw2[k];
            let (re, im) = (f[k].0 * wr - f[k].1 * wi, f[k].0 * wi + f[k].1 * wr);
            out[2 * k] = re;
            out[self.m - 1 - 2 * k] = -im;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn dct4_matches_definition() {
        for m in [120usize, 240, 480, 960, 60] {
            let d = Dct4::new(m);
            let x: Vec<f32> = (0..m).map(|i| ((i * 7919 % 101) as f32 - 50.0) / 50.0).collect();
            let mut out = vec![0f32; m];
            d.run(&x, &mut out);
            let mut worst = 0f64;
            for k in (0..m).step_by(7) {
                let mut s = 0f64;
                for n in 0..m {
                    s += x[n] as f64 * (core::f64::consts::PI / m as f64 * (n as f64 + 0.5) * (k as f64 + 0.5)).cos();
                }
                worst = worst.max((s - out[k] as f64).abs());
            }
            assert!(worst < 1e-3, "m={m} errore {worst}");
        }
    }
}
