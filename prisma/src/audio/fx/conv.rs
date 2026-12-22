//! Il suono di un luogo vero: ogni campione lascia la sua coda (convoluzione), senza ritardo. I primi 256
//! punti si fanno uno per uno, i pezzi corti con trasformate da 512, la coda lunga da 8192.
use super::super::{math::*, vorbis::fft};
use alloc::{vec, vec::Vec};
use core::f32::consts::TAU;

const HEAD: usize = 256;
const LONG: usize = 4096;

type C = (f32, f32);

/// Una parte della coda divisa in pezzi uguali di `n` campioni.
struct Part {
    n: usize,
    tw: Vec<C>,
    /// Spettri dei pezzi e degli ingressi passati: per ogni riga sinistra e destra.
    ir: Vec<Vec<[C; 2]>>,
    past: Vec<Vec<[C; 2]>>,
    at: usize,
    inp: Vec<C>,
    out: Vec<C>,
    z: Vec<C>,
    i: usize,
}

/// Da una trasformata sola ai due canali che ci stavano dentro.
fn split(z: &[C]) -> Vec<[C; 2]> {
    let mut o = vec![[(0.0, 0.0); 2]; z.len() / 2 + 1];
    split_to(z, &mut o);
    o
}

fn split_to(z: &[C], o: &mut [[C; 2]]) {
    let n = z.len();
    for (k, o) in o.iter_mut().enumerate() {
        let (a, b) = (z[k], z[(n - k) % n]);
        *o = [((a.0 + b.0) * 0.5, (a.1 - b.1) * 0.5), ((a.1 + b.1) * 0.5, (b.0 - a.0) * 0.5)];
    }
}

impl Part {
    fn new(n: usize, l: &[f32], r: &[f32]) -> Part {
        let tw: Vec<C> = (0..n).map(|k| TAU * k as f32 / (2 * n) as f32).map(|a| (cos(a), -sin(a))).collect();
        let ir: Vec<_> = l
            .chunks(n)
            .zip(r.chunks(n))
            .map(|(l, r)| {
                let mut z = vec![(0.0, 0.0); 2 * n];
                l.iter().zip(r).zip(&mut z).for_each(|((l, r), z)| *z = (*l, *r));
                fft(&mut z, &tw);
                split(&z)
            })
            .collect();
        let zero = || vec![(0.0, 0.0); 2 * n];
        Part { n, past: ir.iter().map(|p| vec![[(0.0, 0.0); 2]; p.len()]).collect(), ir, tw, at: 0, inp: zero(), out: vec![(0.0, 0.0); n], z: zero(), i: 0 }
    }

    /// Entra un campione, esce quello che i pezzi hanno preparato per adesso.
    fn tick(&mut self, x: C) -> C {
        let n = self.n;
        if self.ir.is_empty() {
            return (0.0, 0.0);
        }
        let y = self.out[self.i];
        self.inp[n + self.i] = x;
        self.i += 1;
        if self.i == n {
            self.i = 0;
            self.z.copy_from_slice(&self.inp);
            self.inp.copy_within(n.., 0);
            fft(&mut self.z, &self.tw);
            let m = self.ir.len();
            self.at = (self.at + m - 1) % m;
            split_to(&self.z, &mut self.past[self.at]);
            self.z.fill((0.0, 0.0));
            for (p, h) in self.ir.iter().enumerate() {
                let s = &self.past[(self.at + p) % m];
                for (k, (h, s)) in h.iter().zip(s).enumerate() {
                    let mul = |a: C, b: C| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
                    let (l, r) = (mul(h[0], s[0]), mul(h[1], s[1]));
                    // Sinistra più i volte destra; l'inversa si fa scambiando le due parti.
                    let z = &mut self.z[k];
                    *z = (z.0 + l.1 + r.0, z.1 + l.0 - r.1);
                    if k > 0 && k < n {
                        let z = &mut self.z[2 * n - k];
                        *z = (z.0 - l.1 + r.0, z.1 + l.0 + r.1);
                    }
                }
            }
            fft(&mut self.z, &self.tw);
            let g = 1.0 / (2 * n) as f32;
            self.out.iter_mut().zip(&self.z[n..]).for_each(|(o, z)| *o = (z.1 * g, z.0 * g));
        }
        y
    }

    fn reset(&mut self) {
        self.past.iter_mut().flatten().for_each(|x| *x = [(0.0, 0.0); 2]);
        self.inp.fill((0.0, 0.0));
        self.out.fill((0.0, 0.0));
    }
}

pub(super) struct Conv {
    head: [Vec<f32>; 2],
    past: [Vec<f32>; 2],
    at: usize,
    parts: [Part; 2],
}

impl Conv {
    /// `l` e `r`: la coda del luogo, alla frequenza di chi suona.
    pub fn new(l: &[f32], r: &[f32]) -> Conv {
        let n = l.len().min(r.len());
        let cut = |a: usize, b: usize| (&l[a.min(n)..b.min(n)], &r[a.min(n)..b.min(n)]);
        let ((a, b), (c, d), (e, f)) = (cut(0, HEAD), cut(HEAD, LONG), cut(LONG, n));
        // Girata, così il primo punto guarda il campione più nuovo.
        let head = [a, b].map(|h| {
            let mut h = h.to_vec();
            h.resize(HEAD, 0.0);
            h.reverse();
            h
        });
        Conv { head, past: [vec![0.0; 2 * HEAD], vec![0.0; 2 * HEAD]], at: 0, parts: [Part::new(HEAD, c, d), Part::new(LONG, e, f)] }
    }

    pub fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let mut y = [0.0; 2];
        for c in 0..2 {
            // Scritto due volte: la finestra è sempre un pezzo unico.
            (self.past[c][self.at], self.past[c][self.at + HEAD]) = (x[c], x[c]);
            let line = &self.past[c][self.at + 1..self.at + 1 + HEAD];
            let mut sum = [0f32; 8];
            for (h, x) in self.head[c].chunks_exact(8).zip(line.chunks_exact(8)) {
                for i in 0..8 {
                    sum[i] += h[i] * x[i];
                }
            }
            y[c] = sum.iter().sum();
        }
        self.at = (self.at + 1) % HEAD;
        for p in &mut self.parts {
            let t = p.tick((x[0], x[1]));
            y = [y[0] + t.0, y[1] + t.1];
        }
        y
    }

    pub fn reset(&mut self) {
        self.past.iter_mut().for_each(|p| p.fill(0.0));
        self.parts.iter_mut().for_each(Part::reset);
    }
}
