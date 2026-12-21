//! Quantizzazione vettoriale piramidale di CELT (RFC 6716 §4.3.4), lato decodifica.
use super::rc::{ilog, Rc};
use super::tab::*;
use crate::audio::math::{cos, sin, sqrt};
use alloc::{vec, vec::Vec};

const UCOLS: usize = 180;

/// Tabella U(n,k) del conteggio dei vettori PVQ (simmetrica; righe `min(n,k) <= 14`).
pub struct Pvq {
    u: Vec<u32>,
}

impl Pvq {
    pub fn new() -> Pvq {
        let mut u = vec![0u32; 15 * UCOLS];
        // riga 0: U(0,0)=1, U(0,k>0)=0
        u[0] = 1;
        for r in 1..15usize {
            for c in r..UCOLS {
                // U(r,c) = U(r-1,c) + U(r,c-1) + U(r-1,c-1)
                let a = u[(r - 1) * UCOLS + c] as u64;
                let b = if c - 1 >= r { u[r * UCOLS + c - 1] as u64 } else { u[(c - 1) * UCOLS + r] as u64 };
                let d = if c - 1 >= r - 1 { u[(r - 1) * UCOLS + c - 1] as u64 } else { u[(c - 1) * UCOLS + (r - 1)] as u64 };
                u[r * UCOLS + c] = (a + b + d) as u32;
            }
        }
        Pvq { u }
    }

    #[inline]
    fn u(&self, n: usize, k: usize) -> u32 {
        let (a, b) = if n < k { (n, k) } else { (k, n) };
        if a >= 15 || b >= UCOLS {
            return 0;
        }
        self.u[a * UCOLS + b]
    }

    fn v(&self, n: usize, k: usize) -> u32 {
        self.u(n, k).wrapping_add(self.u(n, k + 1))
    }

    /// Vettore d'impulsi `y` (N dimensioni, K impulsi) dall'indice `i`; ritorna la norma al quadrato.
    fn cwrsi(&self, mut n: usize, mut k: usize, mut i: u32, y: &mut [i32]) -> u32 {
        let mut norm = 0u32;
        let mut o = 0;
        while n > 2 {
            let val;
            if k >= n {
                let p = self.u(n, k + 1);
                let s = if i >= p { -1i32 } else { 0 };
                if s != 0 {
                    i -= p;
                }
                let k0 = k;
                let q = self.u(n, n);
                let mut p;
                if q > i {
                    k = n;
                    loop {
                        k -= 1;
                        p = self.u(k, n);
                        if p <= i {
                            break;
                        }
                    }
                } else {
                    p = self.u(n, k);
                    while p > i {
                        k -= 1;
                        p = self.u(n, k);
                    }
                }
                i -= p;
                val = ((k0 - k) as i32 + s) ^ s;
            } else {
                let p = self.u(k, n);
                let q = self.u(k + 1, n);
                if p <= i && i < q {
                    i -= p;
                    val = 0;
                } else {
                    let s = if i >= q { -1i32 } else { 0 };
                    if s != 0 {
                        i -= q;
                    }
                    let k0 = k;
                    let mut p;
                    loop {
                        k -= 1;
                        p = self.u(k, n);
                        if p <= i {
                            break;
                        }
                    }
                    i -= p;
                    val = ((k0 - k) as i32 + s) ^ s;
                }
            }
            norm += (val * val) as u32;
            y[o] = val;
            o += 1;
            n -= 1;
        }
        // n == 2
        let p = (2 * k + 1) as u32;
        let s = if i >= p { -1i32 } else { 0 };
        if s != 0 {
            i -= p;
        }
        let k0 = k;
        k = ((i + 1) / 2) as usize;
        if k > 0 {
            i -= (2 * k - 1) as u32;
        }
        let val = ((k0 - k) as i32 + s) ^ s;
        norm += (val * val) as u32;
        y[o] = val;
        // n == 1
        let s = -(i as i32);
        let val = (k as i32 + s) ^ s;
        norm += (val * val) as u32;
        y[o + 1] = val;
        norm
    }

    /// Decodifica K impulsi su N dimensioni, normalizza a `gain` e applica la rotazione di spread.
    /// Ritorna la maschera di collasso.
    pub fn unquant(&self, rc: &mut Rc, x: &mut [f32], n: usize, k: usize, spread: u32, blocks: usize, gain: f32) -> u32 {
        let idx = rc.uint(self.v(n, k).max(1));
        let mut y = vec![0i32; n];
        let norm = self.cwrsi(n, k, idx, &mut y);
        let g = gain / sqrt(norm.max(1) as f32);
        for i in 0..n {
            x[i] = g * y[i] as f32;
        }
        exp_rotation(x, n, blocks, k, spread);
        collapse_mask(&y, n, blocks)
    }
}

fn collapse_mask(y: &[i32], n: usize, b: usize) -> u32 {
    if b <= 1 {
        return 1;
    }
    let n0 = n / b;
    let mut m = 0u32;
    for i in 0..b {
        for j in 0..n0 {
            if y[i * n0 + j] != 0 {
                m |= 1 << i;
            }
        }
    }
    m
}

fn rot_impl(x: &mut [f32], len: usize, stride: usize, c: f32, s: f32) {
    if len <= stride {
        return;
    }
    for i in 0..len - stride {
        let x1 = x[i];
        let x2 = x[i + stride];
        x[i + stride] = c * x2 + s * x1;
        x[i] = c * x1 - s * x2;
    }
    if len < 2 * stride + 1 {
        return;
    }
    let mut i = len - 2 * stride - 1;
    loop {
        let x1 = x[i];
        let x2 = x[i + stride];
        x[i + stride] = c * x2 + s * x1;
        x[i] = c * x1 - s * x2;
        if i == 0 {
            break;
        }
        i -= 1;
    }
}

/// Spread: 0 nessuno, 1 leggero, 2 normale, 3 aggressivo.
pub fn exp_rotation(x: &mut [f32], len: usize, stride: usize, k: usize, spread: u32) {
    if 2 * k >= len || spread == 0 {
        return;
    }
    let gain = len as f32 / (len as f32 + (20 - 5 * spread as i32) as f32 * k as f32);
    let theta = core::f32::consts::PI * gain * gain / 4.0;
    let (c, s) = (cos(theta), sin(theta));
    let mut stride2 = 0;
    if len >= stride << 3 {
        stride2 = 1;
        while (stride2 * stride2 + stride2) * stride + (stride >> 2) < len {
            stride2 += 1;
        }
    }
    let l = len / stride;
    for i in 0..stride {
        let seg = &mut x[i * l..(i + 1) * l];
        if stride2 != 0 {
            rot_impl(seg, l, stride2, s, c);
        }
        rot_impl(seg, l, 1, c, s);
    }
}

pub fn renormalize(x: &mut [f32], n: usize, gain: f32) {
    let mut e = 1e-15f32;
    for i in 0..n {
        e += x[i] * x[i];
    }
    let g = gain / sqrt(e);
    for i in 0..n {
        x[i] *= g;
    }
}

pub fn haar1(x: &mut [f32], n0: usize, stride: usize) {
    let n0 = n0 >> 1;
    let r = core::f32::consts::FRAC_1_SQRT_2;
    for i in 0..stride {
        for j in 0..n0 {
            let a = x[stride * (2 * j) + i];
            let b = x[stride * (2 * j + 1) + i];
            x[stride * (2 * j) + i] = (a + b) * r;
            x[stride * (2 * j + 1) + i] = (a - b) * r;
        }
    }
}

pub fn interleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let off = if hadamard { stride - 2 } else { 30 };
    let mut tmp = vec![0f32; n0 * stride];
    for i in 0..stride {
        let o = CELT_HADAMARD_ORDER[off + i] as usize;
        for j in 0..n0 {
            tmp[j * stride + i] = x[o * n0 + j];
        }
    }
    x[..n0 * stride].copy_from_slice(&tmp);
}

pub fn deinterleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let off = if hadamard { stride - 2 } else { 30 };
    let mut tmp = vec![0f32; n0 * stride];
    for i in 0..stride {
        let o = CELT_HADAMARD_ORDER[off + i] as usize;
        for j in 0..n0 {
            tmp[o * n0 + j] = x[j * stride + i];
        }
    }
    x[..n0 * stride].copy_from_slice(&tmp);
}

fn rnd_mul16(a: i32, b: i32) -> i32 {
    (a * b + 16384) >> 15
}

pub fn celt_cos(x: i32) -> i32 {
    let x = ((x * x) + 4096) >> 13;
    let x2 = (32767 - x) + rnd_mul16(x, -7651 + rnd_mul16(x, 8277 + rnd_mul16(-626, x)));
    x2 + 1
}

pub fn log2tan(isin: i32, icos: i32) -> i32 {
    let lc = ilog(icos as u32);
    let ls = ilog(isin as u32);
    let icos = icos << (15 - lc);
    let isin = isin << (15 - ls);
    (ls << 11) - (lc << 11) + rnd_mul16(isin, rnd_mul16(isin, -2597) + 7932) - rnd_mul16(icos, rnd_mul16(icos, -2597) + 7932)
}

pub fn bits2pulses(cache: &[u8], bits: i32) -> usize {
    let mut low = 0usize;
    let mut high = cache[0] as usize;
    let bits = bits - 1;
    for _ in 0..6 {
        let center = (low + high + 1) >> 1;
        if cache[center] as i32 >= bits {
            high = center;
        } else {
            low = center;
        }
    }
    let lo = if low == 0 { -1 } else { cache[low] as i32 };
    if bits - lo <= cache[high] as i32 - bits {
        low
    } else {
        high
    }
}

pub fn pulses2bits(cache: &[u8], pulses: usize) -> i32 {
    if pulses == 0 {
        0
    } else {
        cache[pulses] as i32 + 1
    }
}

pub fn stereo_merge(x: &mut [f32], y: &mut [f32], mid: f32, n: usize) {
    let mut xp = 0f32;
    let mut side = 0f32;
    for i in 0..n {
        xp += x[i] * y[i];
        side += y[i] * y[i];
    }
    xp *= mid;
    let mid2 = mid;
    let e0 = mid2 * mid2 + side - 2.0 * xp;
    let e1 = mid2 * mid2 + side + 2.0 * xp;
    if e0 < 6e-4 || e1 < 6e-4 {
        y[..n].copy_from_slice(&x[..n]);
        return;
    }
    let g0 = 1.0 / sqrt(e0);
    let g1 = 1.0 / sqrt(e1);
    for i in 0..n {
        let v0 = mid * x[i];
        let v1 = y[i];
        x[i] = g0 * (v0 - v1);
        y[i] = g1 * (v0 + v1);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn icwrs(p: &Pvq, y: &[i32]) -> u32 {
        let n = y.len();
        let mut idx = 0u32;
        let mut sum = 0usize;
        for i in (0..n).rev() {
            let a = y[i].unsigned_abs() as usize;
            let i_s = p.u(n - i, sum + a + 1);
            idx += p.u(n - i, sum) + if y[i] < 0 { i_s } else { 0 };
            sum += a;
        }
        idx
    }

    #[test]
    fn cwrs_roundtrip() {
        let p = Pvq::new();
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 8
        };
        for &(n, k) in &[(2usize, 5usize), (3, 7), (4, 3), (4, 12), (6, 20), (8, 8), (8, 40), (12, 9), (16, 7), (24, 6), (30, 5), (44, 3), (5, 60)] {
            for _ in 0..200 {
                // vettore casuale con somma |y| = k
                let mut y = vec![0i32; n];
                for _ in 0..k {
                    let pos = rnd() as usize % n;
                    y[pos] += if rnd() & 1 == 0 { 1 } else { -1 };
                }
                // le cancellazioni cambiano la somma: normalizza rifiutando se non è k
                let s: i32 = y.iter().map(|v| v.abs()).sum();
                if s as usize != k {
                    continue;
                }
                let idx = icwrs(&p, &y);
                assert!(idx < p.v(n, k), "n={n} k={k}");
                let mut z = vec![0i32; n];
                p.cwrsi(n, k, idx, &mut z);
                assert_eq!(y, z, "n={n} k={k} idx={idx}");
            }
        }
    }
}
