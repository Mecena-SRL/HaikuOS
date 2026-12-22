//! RGB → YUV 4:2:0 in aritmetica intera (14 bit di frazione): matrici BT.601 e
//! BT.709, gamma limitata (16-235/240) o piena; la crominanza è la media dei 2×2.
//! Il contrario lo fa il motore video (`hvideo::color`).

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
    Frame { w: img.w, h: img.h, y, u, v, colors, key: true }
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
                let back = f.to_image();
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
