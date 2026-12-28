//! La tela di una pagina (o di un pezzo): pixel 0xAARRGGBB premoltiplicati, ritaglio, fusioni.
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use hdraw::raster::{Mask, Raster, Seg};

#[derive(Clone, Copy, PartialEq)]
pub enum Blend {
    Normal,
    Multiply,
    Screen,
    Darken,
    Lighten,
    Overlay,
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

/// Come si posa un colore.
#[derive(Clone)]
pub struct Ink {
    pub alpha: f32,
    pub blend: Blend,
    /// Ritaglio e maschera morbida, grandi quanto la tela.
    pub clip: Option<Rc<Vec<u8>>>,
    pub soft: Option<Rc<Vec<u8>>>,
}

pub fn mul(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

impl Canvas {
    pub fn new(w: i32, h: i32, fill: u32) -> Canvas {
        Canvas { w, h, px: vec![fill; (w.max(0) * h.max(0)) as usize] }
    }

    /// Posa `rgb` con copertura `a` (0-255) sul pixel `i`.
    #[inline]
    pub fn put(&mut self, i: usize, rgb: u32, a: u32, ink: &Ink) {
        let mut a = a;
        if let Some(c) = &ink.clip {
            a = mul(a, c[i] as u32);
        }
        if let Some(c) = &ink.soft {
            a = mul(a, c[i] as u32);
        }
        if ink.alpha < 1.0 {
            a = (a as f32 * ink.alpha + 0.5) as u32;
        }
        if a == 0 {
            return;
        }
        let d = self.px[i];
        if a >= 255 && ink.blend == Blend::Normal {
            self.px[i] = 0xFF00_0000 | rgb;
            return;
        }
        let da = d >> 24;
        let mut out = (a + mul(da, 255 - a)) << 24;
        for sh in [0, 8, 16] {
            let (mut s, d) = ((rgb >> sh) & 255, (d >> sh) & 255);
            if ink.blend != Blend::Normal && da > 0 {
                let b = (d * 255 / da).min(255);
                let f = match ink.blend {
                    Blend::Multiply => mul(s, b),
                    Blend::Screen => s + b - mul(s, b),
                    Blend::Darken => s.min(b),
                    Blend::Lighten => s.max(b),
                    Blend::Overlay if b < 128 => mul(s, 2 * b),
                    Blend::Overlay => 255 - mul(255 - s, 2 * (255 - b)),
                    Blend::Normal => s,
                };
                s = mul(s, 255 - da) + mul(f, da);
            }
            out |= (mul(s, a) + mul(d, 255 - a)).min(255) << sh;
        }
        self.px[i] = out;
    }

    /// Posa un'altra tela (stessa misura) con l'inchiostro dato.
    pub fn over(&mut self, src: &Canvas, ink: &Ink) {
        for i in 0..self.px.len().min(src.px.len()) {
            let s = src.px[i];
            let a = s >> 24;
            if a > 0 {
                let un = |sh: u32| (((s >> sh) & 255) * 255 / a).min(255) << sh;
                self.put(i, un(0) | un(8) | un(16), a, ink);
            }
        }
    }

    /// Posa una copertura con un colore per pixel.
    pub fn mask(&mut self, m: &Mask, ink: &Ink, color: &mut dyn FnMut(i32, i32) -> Option<u32>) {
        for y in m.oy.max(0)..(m.oy + m.h).min(self.h) {
            let row = ((y - m.oy) * m.w) as usize;
            for x in m.ox.max(0)..(m.ox + m.w).min(self.w) {
                let a = m.a[row + (x - m.ox) as usize] as u32;
                if a > 0 {
                    if let Some(c) = color(x, y) {
                        self.put((y * self.w + x) as usize, c, a, ink);
                    }
                }
            }
        }
    }

    /// Copertura di un tracciato già in pixel; `None` se cade fuori.
    pub fn cover(&self, path: &[Seg], even_odd: bool) -> Option<Mask> {
        let (x, y, x1, y1) = bounds(path)?;
        let (x, y) = ((x.max(0.0)) as i32, (y.max(0.0)) as i32);
        let (w, h) = ((x1.min(self.w as f32) + 2.0) as i32 - x, (y1.min(self.h as f32) + 2.0) as i32 - y);
        let (w, h) = (w.min(self.w - x), h.min(self.h - y));
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut r = Raster::new(w as usize, h as usize);
        let (ox, oy) = (x as f32, y as f32);
        let (mut start, mut at) = ((0.0, 0.0), (0.0, 0.0));
        for s in path {
            match *s {
                Seg::M(x, y) => {
                    r.line(at.0, at.1, start.0, start.1);
                    start = (x - ox, y - oy);
                    at = start;
                }
                Seg::L(x, y) => {
                    r.line(at.0, at.1, x - ox, y - oy);
                    at = (x - ox, y - oy);
                }
                Seg::Q(a, b, x, y) => {
                    r.quad(at.0, at.1, a - ox, b - oy, x - ox, y - oy);
                    at = (x - ox, y - oy);
                }
                Seg::C(a, b, c, d, x, y) => {
                    r.cubic(at.0, at.1, a - ox, b - oy, c - ox, d - oy, x - ox, y - oy);
                    at = (x - ox, y - oy);
                }
                Seg::Z => {
                    r.line(at.0, at.1, start.0, start.1);
                    at = start;
                }
            }
        }
        r.line(at.0, at.1, start.0, start.1);
        Some(if even_odd { r.mask_pari(x, y) } else { r.mask(x, y) })
    }

    /// Il ritaglio di prima incrociato con un tracciato.
    pub fn clip(&self, old: &Option<Rc<Vec<u8>>>, path: &[Seg], even_odd: bool) -> Rc<Vec<u8>> {
        let mut c = vec![0u8; self.px.len()];
        if let Some(m) = self.cover(path, even_odd) {
            for y in m.oy..(m.oy + m.h).min(self.h) {
                for x in m.ox..(m.ox + m.w).min(self.w) {
                    let i = (y * self.w + x) as usize;
                    let a = m.a[((y - m.oy) * m.w + x - m.ox) as usize] as u32;
                    c[i] = mul(a, old.as_ref().map_or(255, |o| o[i] as u32)) as u8;
                }
            }
        }
        Rc::new(c)
    }
}

/// Estremi di un tracciato (con i punti di controllo).
pub fn bounds(path: &[Seg]) -> Option<(f32, f32, f32, f32)> {
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut see = |x: f32, y: f32| b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    for s in path {
        match *s {
            Seg::M(x, y) | Seg::L(x, y) => see(x, y),
            Seg::Q(a, c, x, y) => (see(a, c), see(x, y)).1,
            Seg::C(a, c, d, e, x, y) => (see(a, c), see(d, e), see(x, y)).2,
            Seg::Z => {}
        }
    }
    (b.0 <= b.2).then_some(b)
}

/// Spezzate di un tracciato (le curve in tratti), ciascuna con «chiusa».
fn polylines(path: &[Seg]) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut out: Vec<(Vec<(f32, f32)>, bool)> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut end = |cur: &mut Vec<(f32, f32)>, closed: bool| {
        if !cur.is_empty() {
            out.push((core::mem::take(cur), closed));
        }
    };
    for s in path {
        match *s {
            Seg::M(x, y) => {
                end(&mut cur, false);
                cur.push((x, y));
            }
            Seg::L(x, y) => cur.push((x, y)),
            Seg::Q(a, b, x, y) => cur.extend([(a, b), (x, y)]),
            Seg::C(a, b, c, d, x, y) => {
                let p = cur.last().copied().unwrap_or((x, y));
                let n = ((((p.0 - x).abs() + (p.1 - y).abs() + (a - p.0).abs() + (d - y).abs()) / 6.0) as usize).clamp(4, 32);
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    cur.push((k[0] * p.0 + k[1] * a + k[2] * c + k[3] * x, k[0] * p.1 + k[1] * b + k[2] * d + k[3] * y));
                }
            }
            Seg::Z => {
                let first = cur.first().copied();
                cur.extend(first);
                end(&mut cur, true);
                cur.extend(first);
            }
        }
    }
    // Una coda di un punto solo dopo «chiudi» non è un tratto.
    if cur.len() > 1 {
        end(&mut cur, false);
    }
    out
}

/// Cerchio di 12 punti, girato come i rettangoli dei tratti.
const ROUND: [(f32, f32); 12] =
    [(1.0, 0.0), (0.866, -0.5), (0.5, -0.866), (0.0, -1.0), (-0.5, -0.866), (-0.866, -0.5), (-1.0, 0.0), (-0.866, 0.5), (-0.5, 0.866), (0.0, 1.0), (0.5, 0.866), (0.866, 0.5)];

/// Il contorno di un tratto largo `w` pixel: un rettangolo per segmento, tondi alle giunte.
/// `cap`: 0 netto, 1 tondo, 2 quadrato. `dash` in pixel.
pub fn stroke(path: &[Seg], w: f32, cap: i64, dash: &[f32], phase: f32) -> Vec<Seg> {
    let mut lines = polylines(path);
    let total: f32 = dash.iter().sum();
    if total > 0.5 {
        let mut cut = Vec::new();
        for (pts, _) in &lines {
            let (mut k, mut left, mut on) = (0, dash[0], true);
            let mut skip = phase % (total * 2.0);
            while skip > left {
                skip -= left;
                k += 1;
                left = dash[k % dash.len()];
                on = !on;
            }
            left -= skip;
            let mut cur = if on { vec![pts[0]] } else { Vec::new() };
            for p in pts.windows(2) {
                let (mut a, b) = (p[0], p[1]);
                let mut len = crate::color::sqrt((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1));
                while len > left && cut.len() < 20_000 {
                    let t = left / len;
                    a = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    len -= left;
                    if on {
                        cur.push(a);
                        cut.push((core::mem::take(&mut cur), false));
                    } else {
                        cur = vec![a];
                    }
                    on = !on;
                    k += 1;
                    left = dash[k % dash.len()].max(0.01);
                }
                left -= len;
                if on {
                    cur.push(b);
                }
            }
            if cur.len() > 1 {
                cut.push((cur, false));
            }
        }
        lines = cut;
    }
    let h = w.max(0.8) / 2.0;
    let mut out = Vec::new();
    let dot = |out: &mut Vec<Seg>, p: (f32, f32)| {
        for (i, c) in ROUND.iter().enumerate() {
            let q = (p.0 + c.0 * h, p.1 + c.1 * h);
            out.push(if i == 0 { Seg::M(q.0, q.1) } else { Seg::L(q.0, q.1) });
        }
        out.push(Seg::Z);
    };
    for (pts, closed) in &lines {
        let n = pts.len();
        if n == 1 && cap == 1 {
            dot(&mut out, pts[0]);
        }
        for (i, p) in pts.windows(2).enumerate() {
            let (mut a, mut b) = (p[0], p[1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = crate::color::sqrt(dx * dx + dy * dy);
            if len < 1e-4 {
                continue;
            }
            let (ux, uy) = (dx / len * h, dy / len * h);
            if cap == 2 && !closed {
                if i == 0 {
                    a = (a.0 - ux, a.1 - uy);
                }
                if i + 2 == n {
                    b = (b.0 + ux, b.1 + uy);
                }
            }
            out.extend([Seg::M(a.0 - uy, a.1 + ux), Seg::L(b.0 - uy, b.1 + ux), Seg::L(b.0 + uy, b.1 - ux), Seg::L(a.0 + uy, a.1 - ux), Seg::Z]);
        }
        if h > 0.9 {
            let ends = cap == 1 || *closed;
            pts.iter().enumerate().filter(|&(i, _)| ends || (i > 0 && i + 1 < n)).for_each(|(_, &p)| dot(&mut out, p));
        }
    }
    out
}
