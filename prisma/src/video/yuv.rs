//! YUV 4:2:0 ↔ RGB in aritmetica intera (14 bit di frazione): matrici BT.601 e
//! BT.709, gamma limitata (16-235/240) o piena. Verso RGB la crominanza è
//! interpolata 9-3-3-1 (campioni al centro dei 2×2); verso YUV è la media dei 2×2.

use super::Frame;
use crate::Image;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Matrix {
    #[default]
    Bt601,
    Bt709,
}

/// Come leggere i campioni: matrice e gamma (`full`: 0-255, altrimenti 16-235).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Colors {
    pub matrix: Matrix,
    pub full: bool,
}

const ONE: f32 = 16384.0;

fn fix(x: f32) -> i32 {
    if x >= 0.0 { (x * ONE + 0.5) as i32 } else { -((-x * ONE + 0.5) as i32) }
}

/// (Kr, Kb) e scale di luma e croma per la gamma scelta.
fn consts(c: Colors) -> (f32, f32, f32, f32) {
    let (kr, kb) = match c.matrix {
        Matrix::Bt601 => (0.299, 0.114),
        Matrix::Bt709 => (0.2126, 0.0722),
    };
    if c.full { (kr, kb, 1.0, 1.0) } else { (kr, kb, 219.0 / 255.0, 224.0 / 255.0) }
}

#[inline]
fn px(v: i32) -> u32 {
    (v >> 14).clamp(0, 255) as u32
}

/// Converte un fotogramma in immagine ARGB opaca.
pub fn to_image(f: &Frame) -> Image {
    let (w, h) = (f.w as usize, f.h as usize);
    let cw = w.div_ceil(2);
    let (kr, kb, sy, sc) = consts(f.colors);
    let kg = 1.0 - kr - kb;
    let ky = fix(1.0 / sy);
    let rv = fix(2.0 * (1.0 - kr) / sc);
    let bu = fix(2.0 * (1.0 - kb) / sc);
    let gu = fix(2.0 * kb * (1.0 - kb) / kg / sc);
    let gv = fix(2.0 * kr * (1.0 - kr) / kg / sc);
    let y0 = if f.colors.full { 0 } else { 16 };
    // piani troppo corti (file ostile): immagine vuota, senza allocare w×h dichiarati
    if w == 0 || h == 0 || f.y.len() < w * h || f.u.len() < cw * h.div_ceil(2) || f.v.len() < cw * h.div_ceil(2) {
        return Image { w: 0, h: 0, px: Vec::new() };
    }
    let mut px_out = Vec::with_capacity(w * h);
    let ch = h.div_ceil(2);
    let (mut cu, mut cv) = (alloc::vec![0i32; cw], alloc::vec![0i32; cw]);
    for y in 0..h {
        // riga di croma interpolata in verticale (×4)
        let near = y / 2;
        let far = if y & 1 == 1 { (near + 1).min(ch - 1) } else { near.saturating_sub(1) };
        for (dst, pl) in [(&mut cu, &f.u), (&mut cv, &f.v)] {
            let (a, b) = (&pl[near * cw..near * cw + cw], &pl[far * cw..far * cw + cw]);
            for i in 0..cw {
                dst[i] = 3 * a[i] as i32 + b[i] as i32;
            }
        }
        let yr = &f.y[y * w..y * w + w];
        for (x, &l) in yr.iter().enumerate() {
            let n = x / 2;
            let m = if x & 1 == 1 { (n + 1).min(cw - 1) } else { n.saturating_sub(1) };
            let u = ((3 * cu[n] + cu[m] + 8) >> 4) - 128;
            let v = ((3 * cv[n] + cv[m] + 8) >> 4) - 128;
            let l = (l as i32 - y0) * ky + (1 << 13);
            px_out.push(0xFF00_0000 | px(l + rv * v) << 16 | px(l - gu * u - gv * v) << 8 | px(l + bu * u));
        }
    }
    Image { w: f.w, h: f.h, px: px_out }
}

/// Converte un'immagine (alfa ignorato) in fotogramma 4:2:0.
pub fn from_image(img: &Image, colors: Colors) -> Frame {
    let (w, h) = (img.w as usize, img.h as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (kr, kb, sy, sc) = consts(colors);
    let kg = 1.0 - kr - kb;
    let (yr, yg, yb) = (fix(kr * sy), fix(kg * sy), fix(kb * sy));
    let cb = sc / (2.0 * (1.0 - kb));
    let cr = sc / (2.0 * (1.0 - kr));
    let (ur, ug, ub) = (fix(-kr * cb), fix(-kg * cb), fix((1.0 - kb) * cb));
    let (vr, vg, vb) = (fix((1.0 - kr) * cr), fix(-kg * cr), fix(-kb * cr));
    let y0 = if colors.full { 0 } else { 16 << 14 };
    let rgb = |p: u32| ((p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32);
    let mut y = Vec::with_capacity(w * h);
    for &p in &img.px {
        let (r, g, b) = rgb(p);
        y.push(((yr * r + yg * g + yb * b + y0 + (1 << 13)) >> 14).clamp(0, 255) as u8);
    }
    let (mut u, mut v) = (Vec::with_capacity(cw * ch), Vec::with_capacity(cw * ch));
    for cy in 0..ch {
        for cx in 0..cw {
            let (mut r, mut g, mut b, mut n) = (0, 0, 0, 0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, yy) = (cx * 2 + dx, cy * 2 + dy);
                if x < w && yy < h {
                    let (pr, pg, pb) = rgb(img.px[yy * w + x]);
                    (r, g, b, n) = (r + pr, g + pg, b + pb, n + 1);
                }
            }
            let c = |kr: i32, kg: i32, kb: i32| ((kr * r + kg * g + kb * b + n * ((128 << 14) + (1 << 13))) / (n << 14)).clamp(0, 255) as u8;
            u.push(c(ur, ug, ub));
            v.push(c(vr, vg, vb));
        }
    }
    Frame { w: img.w, h: img.h, y, u, v, colors, key: true, shown: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_reference_colors() {
        // colori pieni: errore piccolo dopo andata e ritorno (croma per 2×2 uniformi)
        for full in [false, true] {
            for matrix in [Matrix::Bt601, Matrix::Bt709] {
                let c = Colors { matrix, full };
                // 32×2: ogni colore su 4 colonne, così la croma interpolata resta pura
                let cols = [0xFFFF0000u32, 0xFF00FF00, 0xFF0000FF, 0xFFFFFFFF, 0xFF000000, 0xFF808080, 0xFF336699, 0xFFC08040];
                let mut img = Image::new(32, 2);
                for (i, p) in img.px.iter_mut().enumerate() {
                    *p = cols[(i % 32) / 4];
                }
                let f = from_image(&img, c);
                let back = to_image(&f);
                for x in (1..32).step_by(4) {
                    let (a, b) = (img.px[x], back.px[x]);
                    for s in [0, 8, 16] {
                        let d = ((a >> s) & 255).abs_diff((b >> s) & 255);
                        assert!(d <= 3, "{c:?} {a:08x} {b:08x}");
                    }
                }
            }
        }
        // valori noti BT.601 limitato: bianco 235, nero 16, rosso (81, 90, 240)
        let mut img = Image::new(2, 2);
        img.px.fill(0xFFFF0000);
        let f = from_image(&img, Colors::default());
        assert_eq!((f.y[0], f.u[0], f.v[0]), (81, 90, 240));
        img.px.fill(0xFFFFFFFF);
        let f = from_image(&img, Colors::default());
        assert_eq!((f.y[0], f.u[0], f.v[0]), (235, 128, 128));
    }
}
