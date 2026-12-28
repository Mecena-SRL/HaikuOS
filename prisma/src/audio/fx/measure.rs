//! Misure: volume, tono, fase, accordatore. Non cambia il suono, quindi non sta in una cornice: gli si dà
//! il suono e gli si chiedono i numeri quando serve disegnarli.
use super::super::{dsp::Loudness, math::*, vorbis::fft};
use super::{limit::Peak, pitch::Pitch};
use alloc::{vec, vec::Vec};
use core::f32::consts::TAU;

/// Finestra dello spettro e dell'accordatore: 170 ms a 48 kHz.
const N: usize = 8192;

pub struct Measures {
    rate: f32,
    /// LUFS: adesso, ultimi tre secondi, tutto il brano.
    pub loud: Loudness,
    peak: Peak,
    top: f32,
    ring: Vec<[f32; 2]>,
    at: usize,
    fresh: usize,
    /// Sinistra per destra e le due energie, negli ultimi tre decimi.
    pair: [f32; 3],
    k: f32,
    z: Vec<(f32, f32)>,
    tw: Vec<(f32, f32)>,
    mean: Vec<f32>,
    pitch: Pitch,
}

impl Measures {
    pub fn new(rate: f32) -> Measures {
        Measures {
            rate,
            loud: Loudness::new(rate as u32, 2),
            peak: Peak::new(),
            top: 0.0,
            ring: vec![[0.0; 2]; N],
            at: 0,
            fresh: 0,
            pair: [0.0; 3],
            k: 1.0 / (0.3 * rate),
            z: vec![(0.0, 0.0); N],
            tw: (0..N / 2).map(|k| TAU * k as f32 / N as f32).map(|a| (cos(a), -sin(a))).collect(),
            mean: Vec::new(),
            pitch: Pitch::new(N / 2),
        }
    }

    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        self.loud.push(l, r);
        for (&l, &r) in l.iter().zip(r) {
            let p = self.peak.tick([l, r]);
            self.top = self.top.max(p[0]).max(p[1]);
            self.ring[self.at] = [l, r];
            self.at = (self.at + 1) % N;
            for (p, x) in self.pair.iter_mut().zip([l * r, l * l, r * r]) {
                *p += (x - *p) * self.k;
            }
        }
        self.fresh += l.len();
    }

    /// Il picco vero più alto dall'inizio, in dB.
    pub fn peak(&self) -> f32 {
        to_db(self.top)
    }

    /// Da 1 (sinistra e destra uguali) a -1 (opposte: in una cassa sola spariscono).
    pub fn phase(&self) -> f32 {
        self.pair[0] / sqrt(self.pair[1] * self.pair[2]).max(1e-9)
    }

    /// L'energia di adesso per altezza, da 20 Hz a 20 kHz con passi uguali all'orecchio: tutta, e quella ai lati.
    pub fn bands(&mut self, out: &mut [(f32, f32)]) {
        let n = out.len();
        for (i, z) in self.z.iter_mut().enumerate() {
            let x = self.ring[(self.at + i) % N];
            let w = 0.5 - 0.5 * cos(TAU * i as f32 / N as f32);
            *z = (x[0] * w, x[1] * w);
        }
        fft(&mut self.z, &self.tw);
        let edge = |i: usize| 20.0 * pow(1000.0, i as f32 / n as f32) * N as f32 / self.rate;
        // Una nota a 0 dB vale 0 dB; dove le righe sono larghe una nota sola le riempie per intero.
        let unit = 16.0 / (6.0 * N as f32 * N as f32);
        for (i, o) in out.iter_mut().enumerate() {
            let (a, b) = (edge(i), edge(i + 1));
            let (lo, hi) = ((a as usize).max(1), (b as usize).clamp(a as usize + 1, N / 2));
            // Destra viaggia nella parte immaginaria: le due righe gemelle dicono la somma e quanto sono uguali.
            let (e, same) = (lo..hi.max(lo + 1)).map(|k| (self.z[k.min(N / 2)], self.z[N - k.min(N / 2)])).fold((0.0, 0.0), |(e, s), (a, b)| {
                (e + a.0 * a.0 + a.1 * a.1 + b.0 * b.0 + b.1 * b.1, s + a.0 * b.1 + a.1 * b.0)
            });
            *o = (e * unit, (e * 0.5 - same).max(0.0) * unit);
        }
    }
    /// Il tono in dB: la media degli ultimi tre secondi, comunque spesso la si chieda.
    pub fn tone(&mut self, out: &mut [f32]) {
        let n = out.len();
        let mut now = vec![(0.0, 0.0); n];
        self.bands(&mut now);
        let keep = exp(-(self.fresh as f32) / (3.0 * self.rate));
        self.fresh = 0;
        if self.mean.len() != n {
            self.mean = now.iter().map(|e| e.0).collect();
        }
        for ((m, e), o) in self.mean.iter_mut().zip(now).zip(out) {
            *m = e.0 + (*m - e.0) * keep;
            *o = 3.0103 * log2(*m + 1e-12);
        }
    }

    /// La nota che suona: frequenza, numero di nota (69 = la) e centesimi di scarto, col la a `a4` Hz.
    pub fn note(&mut self, a4: f32) -> Option<(f32, i32, f32)> {
        let n = self.pitch.len();
        let (ring, at) = (&self.ring, self.at);
        let get = |i: usize| ring[(at + N - n + i) % N].iter().sum::<f32>();
        let (t, sure) = self.pitch.find(get, self.rate / 2000.0, self.rate / 27.0)?;
        if sure < 0.8 {
            return None;
        }
        let hz = self.rate / t;
        let key = 69.0 + 12.0 * log2(hz / a4);
        let near = round(key);
        Some((hz, near as i32, (key - near) * 100.0))
    }

    /// Ricomincia da capo, per esempio quando riparte il brano.
    pub fn reset(&mut self) {
        *self = Measures::new(self.rate);
    }
}
