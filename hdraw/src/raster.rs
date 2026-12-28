//! Rasterizzatore di contorni con antialiasing ad area esatta (accumulo di aree con segno, come
//! font-rs). Riempie una maschera alfa: glifi, icone, poligoni. Coordinate in pixel f32.
use crate::geom::{ceilf, floorf, trita, Rect};
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Dove una scheda video tiene già questi byte: in quale raccolta (nessuna ha il numero di un'altra) e da quale byte.
#[derive(Debug, Default)]
pub(crate) struct Casella([AtomicU32; 2]);

impl Casella {
    pub fn guarda(&self, raccolta: u32) -> Option<u32> {
        (self.0[0].load(Relaxed) == raccolta).then(|| self.0[1].load(Relaxed))
    }
    pub fn segna(&self, raccolta: u32, da: u32) {
        self.0[1].store(da, Relaxed);
        self.0[0].store(raccolta, Relaxed);
    }
}

impl Clone for Casella {
    fn clone(&self) -> Casella {
        Casella::default()
    }
}

/// Maschera alfa con origine (ox, oy) in pixel del dispositivo.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub ox: i32,
    pub oy: i32,
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
    /// L'impronta di tutto il resto: due maschere col numero uguale sono uguali.
    pub id: u64,
    pub(crate) casella: Casella,
}

impl Mask {
    pub fn new(ox: i32, oy: i32, w: i32, h: i32, a: Vec<u8>) -> Mask {
        let (otto, resto) = a.as_chunks::<8>();
        let n = |b: &[u8]| i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let id = otto.iter().fold(trita(1, &[ox, oy, w, h]), |h, b| trita(h, &[n(b), n(&b[4..])]));
        let id = resto.iter().fold(id, |h, &b| trita(h, &[b as i32]));
        Mask { ox, oy, w, h, a, id, casella: Casella::default() }
    }

    /// I pixel che copre posata in (`x`, `y`).
    pub fn area(&self, x: i32, y: i32) -> Rect {
        Rect::new(x + self.ox, y + self.oy, self.w, self.h)
    }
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
        let yend = (ceilf(y1).max(0.0) as usize).min(self.h);
        let wl = self.w as isize;
        for y in ys..yend {
            let ls = (y * self.w) as isize;
            let dy = ((y + 1) as f32).min(y1) - (y as f32).max(y0);
            let xnext = x + dxdy * dy;
            let d = dy * dir;
            let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
            let xa = xa.max(0.0).min(self.w as f32);
            let xb = xb.max(0.0).min(self.w as f32);
            let x0f = floorf(xa);
            let x0i = x0f as isize;
            let x1c = ceilf(xb);
            let x1i = x1c as isize;
            let mut add = |i: isize, v: f32| {
                // La colonna `w` è fuori: scritta, sporcherebbe la riga dopo.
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
        let mut a = vec![0u8; self.w * self.h];
        for y in 0..self.h {
            let mut acc = 0.0f32;
            for x in 0..self.w {
                acc += self.acc[y * self.w + x];
                let v = acc.abs().min(1.0);
                a[y * self.w + x] = (v * 255.0 + 0.5) as u8;
            }
        }
        Mask::new(ox, oy, self.w as i32, self.h as i32, a)
    }

    /// Copertura con la regola pari-dispari (i buchi dei tracciati `f*` del PDF).
    pub fn mask_pari(&self, ox: i32, oy: i32) -> Mask {
        let mut a = vec![0u8; self.w * self.h];
        for y in 0..self.h {
            let mut acc = 0.0f32;
            for x in 0..self.w {
                acc += self.acc[y * self.w + x];
                let v = acc.abs();
                let v = v - floorf(v / 2.0) * 2.0;
                a[y * self.w + x] = (v.min(2.0 - v) * 255.0 + 0.5) as u8;
            }
        }
        Mask::new(ox, oy, self.w as i32, self.h as i32, a)
    }
}

/// Comando di un tracciato in coordinate libere (poi trasformate).
#[derive(Clone, Copy, Debug)]
pub enum Seg {
    M(f32, f32),
    L(f32, f32),
    Q(f32, f32, f32, f32),
    C(f32, f32, f32, f32, f32, f32),
    Z,
}

/// I pixel che un tracciato può toccare: x, y, larghezza, altezza.
pub fn estremi(segs: &[Seg], sx: f32, sy: f32, tx: f32, ty: f32) -> Option<(i32, i32, i32, i32)> {
    let (mut minx, mut miny, mut maxx, mut maxy) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut see = |x: f32, y: f32| {
        let (x, y) = (x * sx + tx, y * sy + ty);
        minx = minx.min(x);
        miny = miny.min(y);
        maxx = maxx.max(x);
        maxy = maxy.max(y);
    };
    for s in segs {
        match *s {
            Seg::M(x, y) | Seg::L(x, y) => see(x, y),
            Seg::Q(a, b, x, y) => {
                see(a, b);
                see(x, y)
            }
            Seg::C(a, b, c, d, x, y) => {
                see(a, b);
                see(c, d);
                see(x, y)
            }
            Seg::Z => {}
        }
    }
    if minx > maxx {
        return None;
    }
    let ox = floorf(minx) as i32 - 1;
    let oy = floorf(miny) as i32 - 1;
    Some((ox, oy, (ceilf(maxx) as i32 - ox + 2).clamp(1, 4096), (ceilf(maxy) as i32 - oy + 2).clamp(1, 4096)))
}

/// Rasterizza un tracciato con la trasformazione `x' = x*sx + tx`, `y' = y*sy + ty` in una maschera.
pub fn path_mask(segs: &[Seg], sx: f32, sy: f32, tx: f32, ty: f32) -> Option<Mask> {
    let (ox, oy, w, h) = estremi(segs, sx, sy, tx, ty)?;
    let mut r = Raster::new(w as usize, h as usize);
    let t = |x: f32, y: f32| (x * sx + tx - ox as f32, y * sy + ty - oy as f32);
    let (mut sxp, mut syp, mut cx, mut cy) = (0.0, 0.0, 0.0, 0.0);
    for s in segs {
        match *s {
            Seg::M(x, y) => {
                if (cx, cy) != (sxp, syp) {
                    r.line(cx, cy, sxp, syp);
                }
                let p = t(x, y);
                sxp = p.0;
                syp = p.1;
                cx = p.0;
                cy = p.1;
            }
            Seg::L(x, y) => {
                let p = t(x, y);
                r.line(cx, cy, p.0, p.1);
                cx = p.0;
                cy = p.1;
            }
            Seg::Q(a, b, x, y) => {
                let c = t(a, b);
                let p = t(x, y);
                r.quad(cx, cy, c.0, c.1, p.0, p.1);
                cx = p.0;
                cy = p.1;
            }
            Seg::C(a, b, c, d, x, y) => {
                let c1 = t(a, b);
                let c2 = t(c, d);
                let p = t(x, y);
                r.cubic(cx, cy, c1.0, c1.1, c2.0, c2.1, p.0, p.1);
                cx = p.0;
                cy = p.1;
            }
            Seg::Z => {
                r.line(cx, cy, sxp, syp);
                cx = sxp;
                cy = syp;
            }
        }
    }
    if (cx, cy) != (sxp, syp) {
        r.line(cx, cy, sxp, syp);
    }
    Some(r.mask(ox, oy))
}
