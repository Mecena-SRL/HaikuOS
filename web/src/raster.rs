//! Contorni pieni con antialiasing ad area esatta: ogni lato somma l'area con segno nei pixel che
//! attraversa, poi una passata per riga dà la copertura (come font-rs). Glifi, SVG, icone.

use crate::layout::floor;
use alloc::vec;
use alloc::vec::Vec;

fn ceil(v: f32) -> f32 {
    -floor(-v)
}

/// Maschera alfa con l'angolo in `(ox, oy)`, in pixel del dispositivo.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub ox: i32,
    pub oy: i32,
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
}

pub struct Raster {
    w: usize,
    h: usize,
    acc: Vec<f32>,
}

impl Raster {
    pub fn new(w: usize, h: usize) -> Raster {
        Raster { w, h, acc: vec![0.0; w * h + 4] }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        if (y0 - y1).abs() <= 1e-4 {
            return;
        }
        let (dir, x0, y0, x1, y1) = if y0 < y1 { (1.0, x0, y0, x1, y1) } else { (-1.0, x1, y1, x0, y0) };
        let dxdy = (x1 - x0) / (y1 - y0);
        let mut x = x0;
        let ys = if y0 < 0.0 {
            x -= y0 * dxdy;
            0
        } else {
            y0 as usize
        };
        let yend = (ceil(y1).max(0.0) as usize).min(self.h);
        let wl = self.w as isize;
        for y in ys..yend {
            let ls = (y * self.w) as isize;
            let dy = ((y + 1) as f32).min(y1) - (y as f32).max(y0);
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
            let xa = xa.max(0.0).min(self.w as f32);
            let xb = xb.max(0.0).min(self.w as f32);
            let x0f = floor(xa);
            let x0i = x0f as isize;
            let x1c = ceil(xb);
            let x1i = x1c as isize;
            let mut add = |i: isize, v: f32| {
                if i >= 0 && i < wl {
                    let k = (ls + i) as usize;
                    if k < self.acc.len() {
                        self.acc[k] += v;
                    }
                }
            };
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (xa + xb) - x0f;
                add(x0i, d - d * xmf);
                add(x0i + 1, d * xmf);
            } else {
                let s = 1.0 / (xb - xa);
                let xf = xa - x0f;
                let a0 = 0.5 * s * (1.0 - xf) * (1.0 - xf);
                let x1f = xb - x1c + 1.0;
                let am = 0.5 * s * x1f * x1f;
                add(x0i, d * a0);
                if x1i == x0i + 2 {
                    add(x0i + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - xf);
                    add(x0i + 1, d * (a1 - a0));
                    for xi in x0i + 2..x1i - 1 {
                        add(xi, d * s);
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    add(x1i - 1, d * (1.0 - a2 - am));
                }
                add(x1i, d * am);
            }
            x = xnext;
        }
    }

    pub fn quad(&mut self, x0: f32, y0: f32, cx: f32, cy: f32, x1: f32, y1: f32) {
        let dd = (x0 - 2.0 * cx + x1).abs() + (y0 - 2.0 * cy + y1).abs();
        let n = (1 + (dd * 1.5) as usize).min(24);
        let (mut px, mut py) = (x0, y0);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let x = u * u * x0 + 2.0 * u * t * cx + t * t * x1;
            let y = u * u * y0 + 2.0 * u * t * cy + t * t * y1;
            self.line(px, py, x, y);
            px = x;
            py = y;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn cubic(&mut self, x0: f32, y0: f32, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x1: f32, y1: f32) {
        let dd = (x0 - 2.0 * c1x + c2x).abs() + (y0 - 2.0 * c1y + c2y).abs() + (c1x - 2.0 * c2x + x1).abs() + (c1y - 2.0 * c2y + y1).abs();
        let n = (2 + (dd * 1.2) as usize).min(32);
        let (mut px, mut py) = (x0, y0);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let x = u * u * u * x0 + 3.0 * u * u * t * c1x + 3.0 * u * t * t * c2x + t * t * t * x1;
            let y = u * u * u * y0 + 3.0 * u * u * t * c1y + 3.0 * u * t * t * c2y + t * t * t * y1;
            self.line(px, py, x, y);
            px = x;
            py = y;
        }
    }

    /// Maschera alfa (regola non-zero approssimata: valore assoluto dell'area, saturato).
    pub fn mask(&self, ox: i32, oy: i32) -> Mask {
        self.cover(ox, oy, |v| v.abs().min(1.0))
    }

    /// Come `mask` con la regola pari-dispari.
    pub fn mask_evenodd(&self, ox: i32, oy: i32) -> Mask {
        self.cover(ox, oy, |v| {
            let t = v.abs() % 2.0;
            if t > 1.0 { 2.0 - t } else { t }
        })
    }

    fn cover(&self, ox: i32, oy: i32, f: impl Fn(f32) -> f32) -> Mask {
        let mut a = vec![0u8; self.w * self.h];
        for (row, acc) in a.chunks_mut(self.w.max(1)).zip(self.acc.chunks(self.w.max(1))) {
            let mut v = 0.0f32;
            for (o, d) in row.iter_mut().zip(acc) {
                v += d;
                *o = (f(v) * 255.0 + 0.5) as u8;
            }
        }
        Mask { ox, oy, w: self.w as i32, h: self.h as i32, a }
    }
}
