//! Il suono a finestre: spettro, ritocco, di nuovo suono. Un ritardo di una finestra.
use super::super::{math::*, vorbis::fft};
use alloc::{vec, vec::Vec};
use core::f32::consts::TAU;

pub(super) struct Stft {
    n: usize,
    win: Vec<f32>,
    tw: Vec<(f32, f32)>,
    /// Sinistra e destra sono la parte reale e quella immaginaria: una trasformata sola per due canali.
    inp: Vec<(f32, f32)>,
    out: Vec<(f32, f32)>,
    z: Vec<(f32, f32)>,
    i: usize,
}

impl Stft {
    /// Finestra di circa 43 ms, quattro per ogni istante.
    pub fn new(rate: f32) -> Stft {
        let n = (rate as usize * 2048 / 50_000).next_power_of_two();
        let turn = |i: usize| TAU * i as f32 / n as f32;
        Stft {
            n,
            win: (0..n).map(|i| 0.5 - 0.5 * cos(turn(i))).collect(),
            tw: (0..n / 2).map(|k| (cos(turn(k)), -sin(turn(k)))).collect(),
            inp: vec![(0.0, 0.0); n],
            out: vec![(0.0, 0.0); n],
            z: vec![(0.0, 0.0); n],
            i: 0,
        }
    }

    /// Un posto vuoto, senza memoria, per prestare quello vero.
    pub fn empty() -> Stft {
        Stft { n: 0, win: Vec::new(), tw: Vec::new(), inp: Vec::new(), out: Vec::new(), z: Vec::new(), i: 0 }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    /// `edit` riceve lo spettro ogni quarto di finestra. La riga `k` sta in `z[k]` e in `z[n - k]`: un guadagno
    /// va dato a tutte e due.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], mut edit: impl FnMut(&mut [(f32, f32)])) {
        let n = self.n;
        for (l, r) in l.iter_mut().zip(r) {
            self.inp[self.i] = (*l, *r);
            (*l, *r) = core::mem::take(&mut self.out[self.i]);
            self.i = (self.i + 1) % n;
            if self.i.is_multiple_of(n / 4) {
                for (k, (z, w)) in self.z.iter_mut().zip(&self.win).enumerate() {
                    let x = self.inp[(self.i + k) % n];
                    *z = (x.0 * w, x.1 * w);
                }
                fft(&mut self.z, &self.tw);
                edit(&mut self.z);
                // L'inversa è la diretta con le due parti scambiate; le finestre al quadrato sommano 1,5.
                self.z.iter_mut().for_each(|z| *z = (z.1, z.0));
                fft(&mut self.z, &self.tw);
                let g = 1.0 / (1.5 * n as f32);
                for (k, (z, w)) in self.z.iter().zip(&self.win).enumerate() {
                    let o = &mut self.out[(self.i + k) % n];
                    *o = (o.0 + z.1 * w * g, o.1 + z.0 * w * g);
                }
            }
        }
    }

    pub fn reset(&mut self) {
        self.inp.fill((0.0, 0.0));
        self.out.fill((0.0, 0.0));
    }
}
