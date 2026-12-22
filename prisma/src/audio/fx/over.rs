//! Quattro volte la frequenza e ritorno: chi piega il suono crea armoniche, e quelle oltre il limite
//! tornerebbero giù come note sbagliate. Andata e ritorno costano 32 campioni di ritardo.
use super::super::math::*;
use super::dot;
use alloc::{vec, vec::Vec};
use core::f32::consts::PI;

const N: usize = 128;
pub(super) const DELAY: usize = N / 4;

pub(super) struct Over {
    /// Il filtro diviso nelle quattro posizioni, e intero.
    up: [Vec<f32>; 4],
    down: Vec<f32>,
    past: Vec<f32>,
    fast: Vec<f32>,
    i: usize,
    k: usize,
}

impl Over {
    pub fn new() -> Over {
        // Passa-basso a metà della frequenza d'origine, finestra di Kaiser da 80 dB; simmetrico su N + 1 punti.
        let bessel = |x: f32| (1..24).rev().fold(1.0, |s, k| 1.0 + s * x * x / (4 * k * k) as f32);
        let mut h: Vec<f32> = (0..=N)
            .map(|i| {
                let x = i as f32 - (N / 2) as f32;
                let u = x / (N / 2) as f32;
                let s = if x == 0.0 { 0.25 } else { sin(PI * x * 0.25) / (PI * x) };
                s * bessel(7.86 * sqrt((1.0 - u * u).max(0.0))) / bessel(7.86)
            })
            .collect();
        let sum: f32 = h.iter().sum();
        h.iter_mut().for_each(|h| *h /= sum);
        let up = [0, 1, 2, 3].map(|p| (0..=N / 4).map(|k| h.get(4 * k + p).map_or(0.0, |h| h * 4.0)).rev().collect());
        Over { up, down: h, past: vec![0.0; 2 * (N / 4 + 1)], fast: vec![0.0; 2 * (N + 1)], i: 0, k: 0 }
    }

    /// Un campione passa per `f` quattro volte.
    #[inline]
    pub fn run(&mut self, x: f32, mut f: impl FnMut(f32) -> f32) -> f32 {
        let m = N / 4 + 1;
        (self.past[self.i], self.past[self.i + m]) = (x, x);
        self.i = (self.i + 1) % m;
        let mut out = 0.0;
        for p in 0..4 {
            let y = f(dot(&self.up[p], &self.past[self.i..self.i + m]));
            (self.fast[self.k], self.fast[self.k + N + 1]) = (y, y);
            self.k = (self.k + 1) % (N + 1);
            if p == 0 {
                // Il primo dei quattro cade sul campione vero: lì si torna giù, e il ritardo è intero.
                out = dot(&self.down, &self.fast[self.k..self.k + N + 1]);
            }
        }
        out
    }

    pub fn reset(&mut self) {
        self.past.fill(0.0);
        self.fast.fill(0.0);
    }
}

/// Come si piega il suono quando è troppo forte.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Curve {
    /// Uguale sopra e sotto: armoniche dispari.
    Soft,
    /// Sotto cede prima, come una valvola: anche le pari.
    Tube,
    /// Dritto, poi un muro.
    Hard,
}

/// Quanto prima cede la valvola dalla parte di sotto.
const LEAN: f32 = 0.6;

impl Curve {
    #[inline]
    pub fn at(self, x: f32) -> f32 {
        let f = |x: f32| x / sqrt(1.0 + x * x);
        match self {
            Curve::Soft => f(x),
            Curve::Tube => if x >= 0.0 { f(x) } else { LEAN * f(x / LEAN) },
            Curve::Hard => x.clamp(-1.0, 1.0),
        }
    }

    /// L'area sotto la curva.
    #[inline]
    fn area(self, x: f32) -> f32 {
        let f = |x: f32| x * x / (sqrt(1.0 + x * x) + 1.0);
        match self {
            Curve::Soft => f(x),
            Curve::Tube => if x >= 0.0 { f(x) } else { LEAN * LEAN * f(x / LEAN) },
            Curve::Hard => if x.abs() <= 1.0 { 0.5 * x * x } else { x.abs() - 0.5 },
        }
    }
}

/// Una curva senza armoniche fuori posto: la media esatta fra un campione e l'altro.
#[derive(Clone, Copy, Default)]
pub(super) struct Bend(f32, f32);

impl Bend {
    #[inline]
    pub fn tick(&mut self, s: Curve, x: f32) -> f32 {
        let f = s.area(x);
        let d = x - self.0;
        let y = if d.abs() > 1e-2 { (f - self.1) / d } else { s.at(0.5 * (x + self.0)) };
        *self = Bend(x, f);
        y
    }
}
