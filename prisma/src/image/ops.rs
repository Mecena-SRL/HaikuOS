//! Operazioni da fotoritocco: geometria (ritaglio, rotazioni, raddrizzamento,
//! ridimensionamento bilineare/Lanczos3), toni e colore (esposizione, contrasto,
//! luci/ombre, saturazione/vividezza, bilanciamento del bianco, curve, livelli),
//! nitidezza, sfocature, vignettatura, istogramma, miglioramento automatico,
//! bianco e nero e preset pellicola; per lo sviluppo (Lumen) bianchi/neri, chiarezza,
//! miscelatore HSL, viraggio diviso, riduzione del rumore e grana. Lavora su pixel
//! 0xAARRGGBB non premoltiplicati.
use crate::Image;
use alloc::{vec, vec::Vec};
use core::f32::consts::{FRAC_PI_2, LN_2, LOG2_E, PI, SQRT_2, TAU};

/// Funzioni matematiche minime (in `no_std` f32 non ha sqrt/exp/ln/sin).
pub mod m {
    use super::*;

    pub fn floor(x: f32) -> f32 {
        let i = x as i32 as f32;
        if i > x { i - 1.0 } else { i }
    }
    pub fn sqrt(x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
        for _ in 0..3 {
            y = 0.5 * (y + x / y);
        }
        y
    }
    pub fn exp(x: f32) -> f32 {
        let x = x.clamp(-87.0, 88.0);
        let k = floor(x * LOG2_E + 0.5);
        let r = x - k * LN_2;
        let p = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r / 720.0)))));
        p * f32::from_bits(((k as i32 + 127) as u32) << 23)
    }
    pub fn ln(x: f32) -> f32 {
        if x <= 0.0 {
            return f32::NEG_INFINITY;
        }
        let b = x.to_bits();
        let mut e = ((b >> 23) & 255) as i32 - 127;
        let mut f = f32::from_bits(b & 0x7F_FFFF | 0x3F80_0000);
        if f > SQRT_2 {
            f *= 0.5;
            e += 1;
        }
        let s = (f - 1.0) / (f + 1.0);
        let s2 = s * s;
        2.0 * s * (1.0 + s2 * (1.0 / 3.0 + s2 * (0.2 + s2 * (1.0 / 7.0 + s2 / 9.0)))) + e as f32 * LN_2
    }
    pub fn pow(x: f32, y: f32) -> f32 {
        if x <= 0.0 { 0.0 } else { exp(y * ln(x)) }
    }
    pub fn sin(x: f32) -> f32 {
        let x = x - TAU * floor(x / TAU + 0.5);
        let x = if x > FRAC_PI_2 { PI - x } else if x < -FRAC_PI_2 { -PI - x } else { x };
        let x2 = x * x;
        x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0 * (1.0 - x2 / 110.0)))))
    }
    pub fn cos(x: f32) -> f32 {
        sin(x + FRAC_PI_2)
    }
}

// ---------------------------------------------------------------- utilità

#[inline]
fn rgb(p: u32) -> [f32; 3] {
    [((p >> 16) & 255) as f32 / 255.0, ((p >> 8) & 255) as f32 / 255.0, (p & 255) as f32 / 255.0]
}

#[inline]
fn pack(a: u32, c: [f32; 3]) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    a & 0xFF00_0000 | q(c[0]) << 16 | q(c[1]) << 8 | q(c[2])
}

#[inline]
fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Pixel premoltiplicato in virgola mobile (0..255).
#[inline]
fn pm(p: u32) -> [f32; 4] {
    let a = (p >> 24) as f32;
    let k = a / 255.0;
    [((p >> 16) & 255) as f32 * k, ((p >> 8) & 255) as f32 * k, (p & 255) as f32 * k, a]
}

#[inline]
fn unpm(v: [f32; 4]) -> u32 {
    let a = v[3].clamp(0.0, 255.0);
    if a < 0.5 {
        return 0;
    }
    let q = |c: f32| ((c * 255.0 / a).clamp(0.0, 255.0) + 0.5) as u32;
    ((a + 0.5) as u32) << 24 | q(v[0]) << 16 | q(v[1]) << 8 | q(v[2])
}

/// Applica `f` al colore (0..1) di ogni pixel, alfa invariata.
fn map(img: &mut Image, f: impl Fn([f32; 3]) -> [f32; 3]) {
    img.px.iter_mut().for_each(|p| *p = pack(*p, f(rgb(*p))));
}

// ---------------------------------------------------------------- geometria

/// Ritaglio, limitato ai bordi dell'immagine.
pub fn crop(img: &Image, x: u32, y: u32, w: u32, h: u32) -> Image {
    let (x, y) = (x.min(img.w), y.min(img.h));
    let (w, h) = (w.min(img.w - x), h.min(img.h - y));
    let mut px = Vec::with_capacity((w * h) as usize);
    for r in y..y + h {
        let s = (r * img.w + x) as usize;
        px.extend_from_slice(&img.px[s..s + w as usize]);
    }
    Image { w, h, px }
}

pub fn flip_h(img: &mut Image) {
    img.px.chunks_mut(img.w.max(1) as usize).for_each(|r| r.reverse());
}

pub fn flip_v(img: &mut Image) {
    let w = img.w as usize;
    let h = img.h as usize;
    for y in 0..h / 2 {
        let (a, b) = img.px.split_at_mut((h - 1 - y) * w);
        a[y * w..y * w + w].swap_with_slice(&mut b[..w]);
    }
}

pub fn rotate180(img: &mut Image) {
    img.px.reverse();
}

/// Rotazione di 90° in senso orario.
pub fn rotate90(img: &Image) -> Image {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut px = vec![0; w * h];
    for y in 0..h {
        for x in 0..w {
            px[x * h + (h - 1 - y)] = img.px[y * w + x];
        }
    }
    Image { w: img.h, h: img.w, px }
}

/// Rotazione di 270° in senso orario (90° antiorario).
pub fn rotate270(img: &Image) -> Image {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut px = vec![0; w * h];
    for y in 0..h {
        for x in 0..w {
            px[(w - 1 - x) * h + y] = img.px[y * w + x];
        }
    }
    Image { w: img.h, h: img.w, px }
}

/// Campionamento bilineare premoltiplicato; fuori dall'immagine è trasparente.
fn bilinear(img: &Image, x: f32, y: f32) -> [f32; 4] {
    let (x0, y0) = (m::floor(x), m::floor(y));
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let at = |x: i64, y: i64| {
        if x < 0 || y < 0 || x >= img.w as i64 || y >= img.h as i64 { [0.0; 4] } else { pm(img.px[(y * img.w as i64 + x) as usize]) }
    };
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
    let mut o = [0.0; 4];
    for k in 0..4 {
        o[k] = (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
    }
    o
}

/// Rotazione di `deg` gradi (orari) attorno al centro, ingrandita di `zoom`, su una
/// tela w×h; gli angoli scoperti sono trasparenti.
fn rotate_into(img: &Image, deg: f32, zoom: f32, w: u32, h: u32) -> Image {
    let a = deg * PI / 180.0;
    let (s, c) = (m::sin(a), m::cos(a));
    let (cx, cy) = (img.w as f32 / 2.0, img.h as f32 / 2.0);
    let (ox, oy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = ((x as f32 + 0.5 - ox) / zoom, (y as f32 + 0.5 - oy) / zoom);
            let (sx, sy) = (c * dx + s * dy + cx - 0.5, -s * dx + c * dy + cy - 0.5);
            px.push(unpm(bilinear(img, sx, sy)));
        }
    }
    Image { w, h, px }
}

/// Rotazione arbitraria (gradi, oraria): la tela si allarga per contenere tutto.
pub fn rotate(img: &Image, deg: f32) -> Image {
    let a = deg * PI / 180.0;
    let (s, c) = (m::sin(a).abs(), m::cos(a).abs());
    let (w, h) = (img.w as f32, img.h as f32);
    let ceil = |v: f32| (-m::floor(-(v - 1e-3))).max(1.0) as u32;
    rotate_into(img, deg, 1.0, ceil(w * c + h * s), ceil(w * s + h * c))
}

/// Raddrizza: ruota di `deg` gradi mantenendo le dimensioni e ingrandisce quanto
/// basta perché non si vedano angoli vuoti.
pub fn straighten(img: &Image, deg: f32) -> Image {
    let a = deg * PI / 180.0;
    let (s, c) = (m::sin(a).abs(), m::cos(a).abs());
    let (w, h) = (img.w as f32, img.h as f32);
    let zoom = ((w * c + h * s) / w).max((w * s + h * c) / h);
    let mut out = rotate_into(img, deg, zoom, img.w, img.h);
    // i bordi possono ricevere mezzo pixel trasparente: ricopia l'alfa originale se opaca
    if super::opaque(img) {
        out.px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
    }
    out
}

/// Filtro di ricampionamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
    Lanczos3,
}

fn sinc(x: f32) -> f32 {
    if x.abs() < 1e-5 { 1.0 } else { m::sin(PI * x) / (PI * x) }
}

/// Per ogni pixel d'uscita: primo indice sorgente e pesi normalizzati.
fn weights(src: u32, dst: u32, f: Filter) -> Vec<(usize, Vec<f32>)> {
    let scale = src as f32 / dst as f32;
    let fs = scale.max(1.0);
    let support = if f == Filter::Bilinear { 1.0 } else { 3.0 } * fs;
    (0..dst)
        .map(|i| {
            let c = (i as f32 + 0.5) * scale - 0.5;
            let lo = (m::floor(c - support) as i64 + 1).max(0) as usize;
            let hi = (m::floor(c + support) as i64).clamp(0, src as i64 - 1) as usize;
            let mut w: Vec<f32> = (lo..=hi.max(lo))
                .map(|j| {
                    let x = (j as f32 - c) / fs;
                    if f == Filter::Bilinear { (1.0 - x.abs()).max(0.0) } else if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }
                })
                .collect();
            let s: f32 = w.iter().sum();
            if s.abs() > 1e-6 {
                w.iter_mut().for_each(|v| *v /= s);
            }
            (lo, w)
        })
        .collect()
}

/// Ridimensiona a w×h (alfa premoltiplicata, filtro allargato in riduzione).
pub fn resize(img: &Image, w: u32, h: u32, f: Filter) -> Image {
    if w == 0 || h == 0 || img.w == 0 || img.h == 0 {
        return Image { w, h, px: vec![0; (w * h) as usize] };
    }
    let iw = img.w as usize;
    if f == Filter::Nearest {
        let (sx, sy) = (img.w as f32 / w as f32, img.h as f32 / h as f32);
        let px = (0..h)
            .flat_map(|y| {
                let r = ((y as f32 + 0.5) * sy) as usize;
                (0..w).map(move |x| (r.min(img.h as usize - 1), ((x as f32 + 0.5) * sx) as usize))
            })
            .map(|(r, c)| img.px[r * iw + c.min(iw - 1)])
            .collect();
        return Image { w, h, px };
    }
    let (wx, wy) = (weights(img.w, w, f), weights(img.h, h, f));
    // righe ricampionate in orizzontale, tenute in un anello indicizzato per riga
    let slots = wy.iter().map(|(_, v)| v.len()).max().unwrap_or(1) + 1;
    let mut cache: Vec<(usize, Vec<[f32; 4]>)> = vec![(usize::MAX, vec![[0.0; 4]; w as usize]); slots];
    let mut src = vec![[0.0f32; 4]; iw];
    let mut acc = vec![[0.0f32; 4]; w as usize];
    let mut px = Vec::with_capacity((w * h) as usize);
    for (lo, ws) in &wy {
        acc.iter_mut().for_each(|a| *a = [0.0; 4]);
        for (k, &wt) in ws.iter().enumerate() {
            let y = lo + k;
            let slot = &mut cache[y % slots];
            if slot.0 != y {
                slot.0 = y;
                for (s, &p) in src.iter_mut().zip(&img.px[y * iw..y * iw + iw]) {
                    *s = pm(p);
                }
                for (o, (l, xs)) in slot.1.iter_mut().zip(&wx) {
                    let mut s = [0.0; 4];
                    for (j, &v) in xs.iter().enumerate() {
                        let p = src[l + j];
                        for c in 0..4 {
                            s[c] += p[c] * v;
                        }
                    }
                    *o = s;
                }
            }
            for (a, s) in acc.iter_mut().zip(&slot.1) {
                for c in 0..4 {
                    a[c] += s[c] * wt;
                }
            }
        }
        px.extend(acc.iter().map(|&a| unpm(a)));
    }
    Image { w, h, px }
}

// ---------------------------------------------------------------- toni e colore

/// Regolazioni base in stile camera raw. Tutti i campi a 0 = nessun effetto.
/// `exposure` in stop (EV); gli altri da -1 a 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Adjust {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub saturation: f32,
    pub vibrance: f32,
    /// > 0 più caldo, < 0 più freddo.
    pub temperature: f32,
    /// > 0 verso il magenta, < 0 verso il verde.
    pub tint: f32,
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { m::pow((v + 0.055) / 1.055, 2.4) }
}

fn to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * m::pow(v, 1.0 / 2.4) - 0.055 }
}

/// Applica le regolazioni: esposizione e bilanciamento del bianco in luce lineare,
/// il resto in spazio percettivo (sRGB).
pub fn adjust(img: &mut Image, a: &Adjust) {
    let lin: Vec<f32> = (0..256).map(|i| to_linear(i as f32 / 255.0)).collect();
    // ritorno in sRGB tabulato su [0, 4) per non tagliare le luci prima del recupero
    const N: usize = 4096;
    let enc: Vec<f32> = (0..=N).map(|i| to_srgb(i as f32 * 4.0 / N as f32)).collect();
    let srgb = |v: f32| {
        let x = (v.max(0.0) * (N as f32 / 4.0)).min(N as f32 - 1.0);
        let i = x as usize;
        enc[i] + (enc[i + 1] - enc[i]) * (x - i as f32)
    };
    let gain = m::pow(2.0, a.exposure);
    let mut wb = [1.0 + 0.3 * a.temperature, 1.0 - 0.2 * a.tint, 1.0 - 0.3 * a.temperature];
    let n = luma(wb);
    wb.iter_mut().for_each(|v| *v *= gain / n);
    let k = 1.0 + a.contrast;
    img.px.iter_mut().for_each(|p| {
        let q = *p;
        let mut c = [0, 1, 2].map(|i| srgb(lin[((q >> (16 - 8 * i)) & 255) as usize] * wb[i]));
        let l = luma(c);
        // luci e ombre: maschere morbide sulla luminanza
        let mut l2 = l;
        if a.highlights != 0.0 {
            let w = smoothstep(0.45, 1.0, l);
            l2 += a.highlights * w * 0.5 * if a.highlights > 0.0 { (1.0 - l).max(0.0) } else { l };
        }
        if a.shadows != 0.0 {
            let w = 1.0 - smoothstep(0.0, 0.55, l);
            l2 += a.shadows * w * 0.5 * if a.shadows > 0.0 { 1.0 - l } else { l };
        }
        if l2 != l {
            if l > 1e-4 {
                c.iter_mut().for_each(|v| *v *= l2 / l);
            } else {
                c.iter_mut().for_each(|v| *v += l2 - l);
            }
        }
        if a.contrast != 0.0 {
            c.iter_mut().for_each(|v| *v = 0.5 + (*v - 0.5) * k);
        }
        if a.saturation != 0.0 || a.vibrance != 0.0 {
            let l = luma(c);
            let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
            let sat = if mx > 1e-4 { (mx - mn) / mx } else { 0.0 };
            let f = (1.0 + a.saturation + a.vibrance * (1.0 - sat)).max(0.0);
            c.iter_mut().for_each(|v| *v = l + (*v - l) * f);
        }
        *p = pack(q, c);
    });
}

/// Applica una LUT per canale.
pub fn apply_luts(img: &mut Image, r: &[u8; 256], g: &[u8; 256], b: &[u8; 256]) {
    img.px.iter_mut().for_each(|p| {
        let q = *p;
        *p = q & 0xFF00_0000
            | (r[((q >> 16) & 255) as usize] as u32) << 16
            | (g[((q >> 8) & 255) as usize] as u32) << 8
            | b[(q & 255) as usize] as u32;
    });
}

/// Applica la stessa LUT a R, G e B.
pub fn apply_lut(img: &mut Image, l: &[u8; 256]) {
    apply_luts(img, l, l, l);
}

/// Curva tonale per punti di controllo (ingresso, uscita), interpolata con
/// spline cubica monotona (Fritsch–Carlson): niente oscillazioni.
pub fn curve(points: &[(u8, u8)]) -> [u8; 256] {
    let mut p: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x as f32, y as f32)).collect();
    p.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    p.dedup_by(|a, b| a.0 == b.0);
    let mut lut = [0u8; 256];
    if p.len() < 2 {
        let v = p.first().map(|q| q.1 as u8);
        for (i, o) in lut.iter_mut().enumerate() {
            *o = v.unwrap_or(i as u8);
        }
        return lut;
    }
    let n = p.len();
    let d: Vec<f32> = (0..n - 1).map(|i| (p[i + 1].1 - p[i].1) / (p[i + 1].0 - p[i].0)).collect();
    let mut t: Vec<f32> = (0..n)
        .map(|i| if i == 0 { d[0] } else if i == n - 1 { d[n - 2] } else if d[i - 1] * d[i] <= 0.0 { 0.0 } else { (d[i - 1] + d[i]) / 2.0 })
        .collect();
    for i in 0..n - 1 {
        if d[i] == 0.0 {
            t[i] = 0.0;
            t[i + 1] = 0.0;
        } else {
            let (a, b) = (t[i] / d[i], t[i + 1] / d[i]);
            let s = a * a + b * b;
            if s > 9.0 {
                let k = 3.0 / m::sqrt(s);
                t[i] = k * a * d[i];
                t[i + 1] = k * b * d[i];
            }
        }
    }
    for (x, o) in lut.iter_mut().enumerate() {
        let x = x as f32;
        let y = if x <= p[0].0 {
            p[0].1
        } else if x >= p[n - 1].0 {
            p[n - 1].1
        } else {
            let i = (0..n - 1).find(|&i| x <= p[i + 1].0).unwrap();
            let hgt = p[i + 1].0 - p[i].0;
            let s = (x - p[i].0) / hgt;
            let (s2, s3) = (s * s, s * s * s);
            (2.0 * s3 - 3.0 * s2 + 1.0) * p[i].1
                + (s3 - 2.0 * s2 + s) * hgt * t[i]
                + (-2.0 * s3 + 3.0 * s2) * p[i + 1].1
                + (s3 - s2) * hgt * t[i + 1]
        };
        *o = (y.clamp(0.0, 255.0) + 0.5) as u8;
    }
    lut
}

/// LUT dei livelli: punto nero/bianco d'ingresso, gamma (1 = neutra), uscita.
pub fn levels_lut(black: u8, white: u8, gamma: f32, out_black: u8, out_white: u8) -> [u8; 256] {
    let mut lut = [0u8; 256];
    let span = (white as f32 - black as f32).max(1.0);
    for (i, o) in lut.iter_mut().enumerate() {
        let v = ((i as f32 - black as f32) / span).clamp(0.0, 1.0);
        let v = m::pow(v, 1.0 / gamma.max(0.01));
        *o = (out_black as f32 + v * (out_white as f32 - out_black as f32) + 0.5).clamp(0.0, 255.0) as u8;
    }
    lut
}

/// Livelli su tutti i canali.
pub fn levels(img: &mut Image, black: u8, white: u8, gamma: f32, out_black: u8, out_white: u8) {
    apply_lut(img, &levels_lut(black, white, gamma, out_black, out_white));
}

// ---------------------------------------------------------------- sfocature

/// Buffer premoltiplicato a virgola fissa (×256 per canale).
fn fixed(img: &Image) -> Vec<[u32; 4]> {
    img.px
        .iter()
        .map(|&p| {
            let a = p >> 24;
            let c = |s: u32| ((p >> s) & 255) * a * 256 / 255;
            [c(16), c(8), c(0), a << 8]
        })
        .collect()
}

fn unfixed(b: &[[u32; 4]], img: &mut Image) {
    for (p, v) in img.px.iter_mut().zip(b) {
        let a = v[3];
        *p = if a < 128 {
            0
        } else {
            let c = |x: u32| ((x * 255 + a / 2) / a).min(255);
            ((a + 128) >> 8).min(255) << 24 | c(v[0]) << 16 | c(v[1]) << 8 | c(v[2])
        };
    }
}

/// Passata separabile (righe se `step` = 1, colonne se = w) con kernel a pesi
/// interi che sommano a 65536; bordi estesi.
fn convolve(buf: &mut [[u32; 4]], n: usize, len: usize, step: usize, stride: usize, k: &[u32]) {
    let r = k.len() / 2;
    let mut line = vec![[0u32; 4]; len];
    for i in 0..n {
        let base = i * stride;
        for (j, l) in line.iter_mut().enumerate() {
            *l = buf[base + j * step];
        }
        for j in 0..len {
            let mut s = [0u64; 4];
            for (t, &w) in k.iter().enumerate() {
                let p = line[(j + t).saturating_sub(r).min(len - 1)];
                for c in 0..4 {
                    s[c] += p[c] as u64 * w as u64;
                }
            }
            buf[base + j * step] = s.map(|v| ((v + 32768) >> 16) as u32);
        }
    }
}

/// Media mobile su finestra 2r+1 (O(1) per pixel), bordi estesi.
fn box_pass(buf: &mut [[u32; 4]], n: usize, len: usize, step: usize, stride: usize, r: usize) {
    let mut line = vec![[0u32; 4]; len];
    let d = (2 * r + 1) as u64;
    for i in 0..n {
        let base = i * stride;
        for (j, l) in line.iter_mut().enumerate() {
            *l = buf[base + j * step];
        }
        let at = |j: isize| line[j.clamp(0, len as isize - 1) as usize];
        let mut s = [0u64; 4];
        for j in -(r as isize)..=r as isize {
            let p = at(j);
            (0..4).for_each(|c| s[c] += p[c] as u64);
        }
        for j in 0..len {
            buf[base + j * step] = s.map(|v| ((v + d / 2) / d) as u32);
            let (add, sub) = (at(j as isize + r as isize + 1), at(j as isize - r as isize));
            (0..4).for_each(|c| s[c] = s[c] + add[c] as u64 - sub[c] as u64);
        }
    }
}

/// Sfocatura a scatola di raggio `r`.
pub fn box_blur(img: &mut Image, r: u32) {
    if r == 0 || img.px.is_empty() {
        return;
    }
    let (w, h) = (img.w as usize, img.h as usize);
    let mut b = fixed(img);
    box_pass(&mut b, h, w, 1, w, r as usize);
    box_pass(&mut b, w, h, w, 1, r as usize);
    unfixed(&b, img);
}

/// Sfocatura gaussiana: kernel esatto per sigma ≤ 3, altrimenti tre passate a
/// scatola equivalenti (errore < 3%).
pub fn gaussian_blur(img: &mut Image, sigma: f32) {
    if sigma <= 0.0 || img.px.is_empty() {
        return;
    }
    let (w, h) = (img.w as usize, img.h as usize);
    let mut b = fixed(img);
    if sigma <= 3.0 {
        let r = (sigma * 3.0) as i32 + 1;
        let g: Vec<f32> = (-r..=r).map(|i| m::exp(-(i * i) as f32 / (2.0 * sigma * sigma))).collect();
        let s: f32 = g.iter().sum();
        let mut k: Vec<u32> = g.iter().map(|v| (v / s * 65536.0 + 0.5) as u32).collect();
        let err = 65536i64 - k.iter().map(|&v| v as i64).sum::<i64>();
        k[r as usize] = (k[r as usize] as i64 + err) as u32;
        convolve(&mut b, h, w, 1, w, &k);
        convolve(&mut b, w, h, w, 1, &k);
    } else {
        // raggi delle tre scatole (Kovesi)
        let wi = m::sqrt(12.0 * sigma * sigma / 3.0 + 1.0);
        let mut wl = wi as i32;
        if wl % 2 == 0 {
            wl -= 1;
        }
        let wu = wl + 2;
        let mm = ((12.0 * sigma * sigma - (3 * wl * wl + 12 * wl + 9) as f32) / (-4 * wl - 4) as f32 + 0.5) as i32;
        for i in 0..3 {
            let r = (if i < mm { wl } else { wu } as usize - 1) / 2;
            box_pass(&mut b, h, w, 1, w, r);
            box_pass(&mut b, w, h, w, 1, r);
        }
    }
    unfixed(&b, img);
}

/// Maschera di contrasto: `amount` (0..~3), `radius` (sigma in pixel), `threshold`
/// (0..255, differenze minori non vengono accentuate).
pub fn sharpen(img: &mut Image, amount: f32, radius: f32, threshold: u8) {
    let mut blur = img.clone();
    gaussian_blur(&mut blur, radius);
    for (p, &b) in img.px.iter_mut().zip(&blur.px) {
        let q = *p;
        let mut o = q & 0xFF00_0000;
        for s in [16, 8, 0] {
            let (v, bv) = (((q >> s) & 255) as f32, ((b >> s) & 255) as f32);
            let d = v - bv;
            let r = if d.abs() >= threshold as f32 { v + amount * d } else { v };
            o |= ((r.clamp(0.0, 255.0) + 0.5) as u32) << s;
        }
        *p = o;
    }
}

// ---------------------------------------------------------------- effetti

/// Vignettatura: `amount` < 0 scurisce i bordi, > 0 li schiarisce; `midpoint`
/// (0..1) è dove inizia, `feather` (0..1) la morbidezza.
pub fn vignette(img: &mut Image, amount: f32, midpoint: f32, feather: f32) {
    let (w, h) = (img.w as f32, img.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let start = midpoint.clamp(0.0, 1.0);
    let end = start + (1.0 - start) * feather.clamp(0.01, 1.0) + 0.01;
    let iw = img.w.max(1) as usize;
    for (i, p) in img.px.iter_mut().enumerate() {
        let (x, y) = ((i % iw) as f32 + 0.5, (i / iw) as f32 + 0.5);
        let (u, v) = ((x - cx) / cx, (y - cy) / cy);
        let d = m::sqrt(u * u + v * v) / SQRT_2;
        let t = smoothstep(start, end, d) * amount.abs();
        let c = rgb(*p);
        *p = pack(*p, if amount < 0.0 { c.map(|v| v * (1.0 - t)) } else { c.map(|v| v + (1.0 - v) * t) });
    }
}

/// Istogramma dei canali e della luminanza (BT.709).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    pub r: [u32; 256],
    pub g: [u32; 256],
    pub b: [u32; 256],
    pub luma: [u32; 256],
}

impl Histogram {
    /// Valore sotto cui cade la frazione `f` dei pixel, per un canale.
    pub fn percentile(ch: &[u32; 256], f: f32) -> u8 {
        let total: u64 = ch.iter().map(|&v| v as u64).sum();
        let target = (total as f32 * f) as u64;
        let mut acc = 0u64;
        for (i, &v) in ch.iter().enumerate() {
            acc += v as u64;
            if acc > target {
                return i as u8;
            }
        }
        255
    }
}

pub fn histogram(img: &Image) -> Histogram {
    let mut h = Histogram { r: [0; 256], g: [0; 256], b: [0; 256], luma: [0; 256] };
    for &p in &img.px {
        let (r, g, b) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
        h.r[r as usize] += 1;
        h.g[g as usize] += 1;
        h.b[b as usize] += 1;
        h.luma[((54 * r + 183 * g + 19 * b + 128) >> 8) as usize] += 1;
    }
    h
}

/// Miglioramento automatico: estende i livelli per canale (0,5% di taglio, metà
/// per canale e metà sulla luminanza: corregge dominanti senza esagerare), porta
/// la luminanza media verso il grigio medio e aggiunge un po' di vividezza.
pub fn auto_enhance(img: &mut Image) {
    let h = histogram(img);
    let (lb, lw) = (Histogram::percentile(&h.luma, 0.005), Histogram::percentile(&h.luma, 0.995));
    let lut = |c: &[u32; 256]| {
        let (b, w) = (Histogram::percentile(c, 0.005), Histogram::percentile(c, 0.995));
        let (b, w) = ((b as u32 + lb as u32) / 2, (w as u32 + lw as u32) / 2);
        if w <= b + 10 { levels_lut(0, 255, 1.0, 0, 255) } else { levels_lut(b as u8, w as u8, 1.0, 0, 255) }
    };
    apply_luts(img, &lut(&h.r), &lut(&h.g), &lut(&h.b));
    let h = histogram(img);
    let n: u64 = h.luma.iter().map(|&v| v as u64).sum::<u64>().max(1);
    let mean = h.luma.iter().enumerate().map(|(i, &v)| i as u64 * v as u64).sum::<u64>() as f32 / n as f32 / 255.0;
    if mean > 0.02 && mean < 0.98 {
        let g = (m::ln(0.5) / m::ln(mean)).clamp(0.7, 1.5);
        let g = 1.0 + (g - 1.0) * 0.5;
        apply_lut(img, &levels_lut(0, 255, 1.0 / g, 0, 255));
    }
    adjust(img, &Adjust { vibrance: 0.15, ..Adjust::default() });
}

/// Pesi del miscelatore per il bianco e nero.
pub const BW_NEUTRAL: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Filtro rosso: cieli scuri, pelle chiara.
pub const BW_RED: [f32; 3] = [0.8, 0.2, 0.0];
/// Filtro verde: fogliame chiaro.
pub const BW_GREEN: [f32; 3] = [0.1, 0.8, 0.1];
/// Filtro blu: atmosfera, pelle scura.
pub const BW_BLUE: [f32; 3] = [0.1, 0.2, 0.7];

/// Bianco e nero con miscelatore di canali.
pub fn black_white(img: &mut Image, mix: [f32; 3]) {
    map(img, |c| [c[0] * mix[0] + c[1] * mix[1] + c[2] * mix[2]; 3]);
}

/// Preset pellicola.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Mono,
    Noir,
    Sepia,
    Vintage,
    Fade,
    Chrome,
    Vivid,
    Portra,
    Warm,
    Cool,
}

pub fn preset(img: &mut Image, p: Preset) {
    let soft_s = curve(&[(0, 0), (64, 56), (192, 204), (255, 255)]);
    match p {
        Preset::Mono => {
            black_white(img, BW_NEUTRAL);
            apply_lut(img, &soft_s);
        }
        Preset::Noir => {
            black_white(img, BW_RED);
            apply_lut(img, &curve(&[(0, 0), (40, 18), (128, 128), (215, 240), (255, 255)]));
            vignette(img, -0.5, 0.35, 0.7);
        }
        Preset::Sepia => {
            black_white(img, BW_NEUTRAL);
            map(img, |c| [c[0] * 1.07 + 0.03, c[1] * 0.94 + 0.02, c[2] * 0.74]);
            apply_lut(img, &levels_lut(0, 255, 1.0, 12, 245));
        }
        Preset::Vintage => {
            adjust(img, &Adjust { saturation: -0.3, temperature: 0.35, contrast: -0.1, ..Adjust::default() });
            apply_luts(img, &levels_lut(0, 255, 1.0, 30, 240), &levels_lut(0, 255, 1.0, 20, 235), &levels_lut(0, 255, 1.0, 40, 210));
            vignette(img, -0.3, 0.4, 0.8);
        }
        Preset::Fade => {
            adjust(img, &Adjust { saturation: -0.2, contrast: -0.15, ..Adjust::default() });
            apply_lut(img, &curve(&[(0, 38), (128, 132), (255, 240)]));
        }
        Preset::Chrome => {
            adjust(img, &Adjust { contrast: 0.15, saturation: 0.2, temperature: -0.05, ..Adjust::default() });
            apply_lut(img, &soft_s);
        }
        Preset::Vivid => {
            adjust(img, &Adjust { contrast: 0.2, saturation: 0.3, vibrance: 0.3, ..Adjust::default() });
        }
        Preset::Portra => {
            adjust(img, &Adjust { temperature: 0.12, saturation: -0.1, highlights: -0.2, shadows: 0.15, ..Adjust::default() });
            apply_luts(img, &curve(&[(0, 8), (128, 132), (255, 252)]), &curve(&[(0, 6), (255, 250)]), &curve(&[(0, 14), (255, 240)]));
        }
        Preset::Warm => adjust(img, &Adjust { temperature: 0.3, tint: 0.05, ..Adjust::default() }),
        Preset::Cool => adjust(img, &Adjust { temperature: -0.3, ..Adjust::default() }),
    }
}

// ---------------------------------------------------------------- sviluppo (Lumen)

/// LUT di bianchi e neri (-1..1): sposta gli estremi della scala tonale. Bianchi > 0
/// porta le luci a bruciare, < 0 le spegne; neri < 0 chiude le ombre, > 0 le solleva.
pub fn whites_blacks(whites: f32, blacks: f32) -> [u8; 256] {
    core::array::from_fn(|i| {
        let x = i as f32 / 255.0;
        let y = x + whites * 0.3 * x * x * x + blacks * 0.3 * (1.0 - x) * (1.0 - x) * (1.0 - x);
        (y.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    })
}

/// Composizione di LUT: prima `a`, poi `b`.
pub fn compose(a: &[u8; 256], b: &[u8; 256]) -> [u8; 256] {
    core::array::from_fn(|i| b[a[i] as usize])
}

/// Chiarezza: contrasto locale sui mezzitoni (`amount` -1..1), dettaglio rispetto a
/// una sfocatura ampia (`radius` in pixel).
pub fn clarity(img: &mut Image, amount: f32, radius: f32) {
    if amount == 0.0 || img.px.is_empty() {
        return;
    }
    let mut blur = img.clone();
    gaussian_blur(&mut blur, radius.max(1.0));
    for (p, &b) in img.px.iter_mut().zip(&blur.px) {
        let c = rgb(*p);
        let l = luma(c);
        let l2 = (l + amount * 1.6 * (l - luma(rgb(b))) * 4.0 * l * (1.0 - l)).clamp(0.0, 1.0);
        *p = pack(*p, if l > 1e-3 { c.map(|v| v * l2 / l) } else { [l2; 3] });
    }
}

/// Centri (gradi) delle otto tinte del miscelatore: rossi, arancioni, gialli, verdi,
/// acqua, blu, viola, magenta.
pub const HUES: [f32; 8] = [0.0, 30.0, 60.0, 120.0, 180.0, 240.0, 270.0, 300.0];

/// Colore da tinta (gradi), saturazione e valore (0..1), opaco.
pub fn hsv(h: f32, s: f32, v: f32) -> u32 {
    pack(0xFF00_0000, hsv_rgb(h, s, v))
}

fn hsv_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = (h - 360.0 * m::floor(h / 360.0)) / 60.0;
    let f = h - m::floor(h);
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match h as u32 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

fn rgb_hsv(c: [f32; 3]) -> (f32, f32, f32) {
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = mx - mn;
    if d < 1e-5 {
        return (0.0, 0.0, mx);
    }
    let h = if mx == c[0] { (c[1] - c[2]) / d } else if mx == c[1] { 2.0 + (c[2] - c[0]) / d } else { 4.0 + (c[0] - c[1]) / d };
    ((h * 60.0 + 360.0) % 360.0, d / mx, mx)
}

/// Miscelatore HSL: per ciascuna delle otto tinte `[tinta, saturazione, luminanza]`
/// in -1..1 (la tinta sposta fino a ±30°). Fra due centri i pesi si interpolano.
pub fn hsl(img: &mut Image, adj: &[[f32; 3]; 8]) {
    if adj.iter().all(|a| *a == [0.0; 3]) {
        return;
    }
    // tabella per grado: niente ricerca dei vicini per ogni pixel
    let lut: Vec<[f32; 3]> = (0..360)
        .map(|d| {
            let d = d as f32;
            let i = (0..8).rev().find(|&i| HUES[i] <= d).unwrap_or(0);
            let (a, b) = (HUES[i], if i == 7 { 360.0 } else { HUES[i + 1] });
            let t = (d - a) / (b - a);
            let (x, y) = (adj[i], adj[(i + 1) % 8]);
            [0, 1, 2].map(|k| x[k] + (y[k] - x[k]) * t)
        })
        .collect();
    map(img, |c| {
        let (h, s, v) = rgb_hsv(c);
        if s < 1e-3 {
            return c;
        }
        let a = lut[(h as usize).min(359)];
        let l0 = luma(c);
        let o = hsv_rgb(h + a[0] * 30.0, (s * (1.0 + a[1])).clamp(0.0, 1.0), v);
        // luminanza: proporzionale alla saturazione (i grigi non si muovono)
        let l1 = (l0 * (1.0 + a[2] * 0.6 * s)).clamp(0.0, 1.0);
        let l = luma(o);
        if l > 1e-3 { o.map(|x| x * l1 / l) } else { o }
    });
}

/// Viraggio diviso: tinta (gradi) e intensità (0..1) per luci e ombre; `balance`
/// (-1..1) sposta il confine verso le ombre o verso le luci.
pub fn split_tone(img: &mut Image, hi: (f32, f32), sh: (f32, f32), balance: f32) {
    if hi.1 <= 0.0 && sh.1 <= 0.0 {
        return;
    }
    let tint = |(h, s): (f32, f32)| {
        let c = hsv_rgb(h, 1.0, 1.0);
        let l = luma(c);
        c.map(|v| (v - l) * s * 0.35)
    };
    let (th, ts) = (tint(hi), tint(sh));
    let mid = 0.5 - balance * 0.35;
    map(img, |c| {
        let w = smoothstep(mid - 0.35, mid + 0.35, luma(c));
        [0, 1, 2].map(|k| c[k] + th[k] * w + ts[k] * (1.0 - w))
    });
}

/// Riduzione del rumore (`amount` 0..1): filtro sigma, cioè media con i vicini solo
/// dove la differenza è piccola; i bordi netti restano.
pub fn denoise(img: &mut Image, amount: f32, radius: f32) {
    if amount <= 0.0 {
        return;
    }
    let mut blur = img.clone();
    gaussian_blur(&mut blur, radius.max(0.5));
    let t = 6.0 + 40.0 * amount;
    let k = (amount * 1.5).min(1.0);
    for (p, &b) in img.px.iter_mut().zip(&blur.px) {
        let q = *p;
        let mut o = q & 0xFF00_0000;
        for s in [16, 8, 0] {
            let (v, bv) = (((q >> s) & 255) as f32, ((b >> s) & 255) as f32);
            let w = 1.0 - smoothstep(t * 0.5, t, (v - bv).abs());
            o |= (((v + (bv - v) * w * k).clamp(0.0, 255.0) + 0.5) as u32) << s;
        }
        *p = o;
    }
}

/// Grana da pellicola: rumore di luminanza a celle di `size` pixel, interpolato,
/// più forte nei mezzitoni. Deterministica (`seed`).
pub fn grain(img: &mut Image, amount: f32, size: f32, seed: u32) {
    if amount <= 0.0 {
        return;
    }
    let size = size.max(1.0);
    let noise = |x: i32, y: i32| {
        let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ seed.wrapping_mul(0xCB1A_B31F);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5BD1_E995);
        h ^= h >> 15;
        (h & 0xFFFF) as f32 / 32768.0 - 1.0
    };
    let w = img.w.max(1) as usize;
    for (i, p) in img.px.iter_mut().enumerate() {
        let (fx, fy) = ((i % w) as f32 / size, (i / w) as f32 / size);
        let (x0, y0) = (fx as i32, fy as i32);
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let a = noise(x0, y0) + (noise(x0 + 1, y0) - noise(x0, y0)) * tx;
        let b = noise(x0, y0 + 1) + (noise(x0 + 1, y0 + 1) - noise(x0, y0 + 1)) * tx;
        let n = a + (b - a) * ty;
        let c = rgb(*p);
        let l = luma(c);
        let d = n * amount * 0.22 * (0.35 + 2.6 * l * (1.0 - l));
        *p = pack(*p, c.map(|v| v + d));
    }
}

/// Riduzione del rumore separata, come negli sviluppatori RAW: la luminanza si leviga solo
/// dove le differenze sono piccole (i bordi restano), la crominanza (macchie di colore, più
/// larghe) si sfoca di più. `luma`, `chroma` 0..=1; `radius` in pixel.
pub fn denoise_ycc(img: &mut Image, luma: f32, chroma: f32, radius: f32) {
    if luma <= 0.0 && chroma <= 0.0 {
        return;
    }
    // Y, Cb, Cr in 0..255 (Cb e Cr spostati di 128) dentro un'immagine, per le sfocature
    let ycc = |p: u32| {
        let c = rgb(p).map(|v| v * 255.0);
        let y = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        [y, (c[2] - y) * 0.564 + 128.0, (c[0] - y) * 0.713 + 128.0]
    };
    let q = |v: f32| (v.clamp(0.0, 255.0) + 0.5) as u32;
    let mut a = Image { w: img.w, h: img.h, px: img.px.iter().map(|&p| { let v = ycc(p); 0xFF00_0000 | q(v[0]) << 16 | q(v[1]) << 8 | q(v[2]) }).collect() };
    let orig = a.clone();
    let mut yb = a.clone();
    gaussian_blur(&mut yb, (radius * (1.0 + luma)).max(0.5));
    gaussian_blur(&mut a, (radius * (2.0 + 6.0 * chroma)).max(0.5));
    let t = 4.0 + 36.0 * luma;
    for (i, p) in img.px.iter_mut().enumerate() {
        let (o, yv, cv) = (orig.px[i], yb.px[i], a.px[i]);
        let ch = |v: u32, s: u32| ((v >> s) & 255) as f32;
        let (y0, y1) = (ch(o, 16), ch(yv, 16));
        let w = (1.0 - smoothstep(t * 0.5, t, (y0 - y1).abs())) * (luma * 1.3).min(1.0);
        let y = y0 + (y1 - y0) * w;
        let k = chroma.min(1.0);
        let cb = ch(o, 8) + (ch(cv, 8) - ch(o, 8)) * k - 128.0;
        let cr = ch(o, 0) + (ch(cv, 0) - ch(o, 0)) * k - 128.0;
        let c = [y + 1.402 * cr, y - 0.344 * cb - 0.714 * cr, y + 1.772 * cb];
        *p = pack(*p, c.map(|v| v / 255.0));
    }
}

/// Correzioni dell'obiettivo. `distortion` > 0 raddrizza il barilotto (le linee che si
/// curvano verso l'esterno), < 0 il cuscinetto; i bordi non restano mai vuoti. `vignette`
/// 0..=1 schiarisce gli angoli scuriti dall'obiettivo.
pub fn lens(img: &Image, distortion: f32, vignette: f32) -> Image {
    let (w, h) = (img.w as f32, img.h as f32);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let diag = m::sqrt(cx * cx + cy * cy).max(1.0);
    let a = distortion * 0.25;
    let s = 1.0 / (1.0 - a).max(1.0);
    let mut out = Image { w: img.w, h: img.h, px: Vec::with_capacity(img.px.len()) };
    for y in 0..img.h {
        for x in 0..img.w {
            let (dx, dy) = ((x as f32 + 0.5 - cx) / diag, (y as f32 + 0.5 - cy) / diag);
            let r2 = dx * dx + dy * dy;
            let k = if a == 0.0 { 1.0 } else { (1.0 - a * r2) * s };
            let p = if k == 1.0 { img.px[(y * img.w + x) as usize] } else { unpm(bilinear(img, cx + dx * k * diag - 0.5, cy + dy * k * diag - 0.5)) | 0xFF00_0000 };
            out.px.push(if vignette > 0.0 { pack(p, rgb(p).map(|v| v * (1.0 + vignette * 0.9 * r2 * r2 * 1.6))) } else { p });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::{maxdiff, pattern};

    fn close(a: f32, b: f32, e: f32) -> bool {
        (a - b).abs() <= e * b.abs().max(1.0)
    }

    #[test]
    fn math() {
        for i in 1..200 {
            let x = i as f32 * 0.137;
            assert!(close(m::sqrt(x) * m::sqrt(x), x, 1e-5));
            assert!(close(m::ln(m::exp(x / 10.0)), x / 10.0, 1e-4));
            let s = m::sin(x);
            let c = m::cos(x);
            assert!(close(s * s + c * c, 1.0, 1e-5));
        }
        assert!(close(m::exp(1.0), core::f32::consts::E, 1e-6));
        assert!(close(m::pow(2.0, 10.0), 1024.0, 1e-5));
        assert!(close(m::sin(PI / 6.0), 0.5, 1e-6));
        assert_eq!(m::floor(-1.5), -2.0);
    }

    #[test]
    fn geometry() {
        let img = pattern(7, 5, true);
        let r = rotate90(&img);
        assert_eq!((r.w, r.h), (5, 7));
        assert_eq!(r.px[4], img.px[0]); // angolo in alto a sinistra → in alto a destra
        assert_eq!(rotate270(&rotate90(&img)), img);
        let mut x = img.clone();
        rotate180(&mut x);
        assert_eq!(rotate90(&rotate90(&img)), x);
        let mut f = img.clone();
        flip_h(&mut f);
        flip_v(&mut f);
        assert_eq!(f, x);
        let c = crop(&img, 2, 1, 100, 2);
        assert_eq!((c.w, c.h), (5, 2));
        assert_eq!(c.px[0], img.px[9]);
        // la rotazione arbitraria di 90° coincide con rotate90 (a meno di arrotondamenti)
        let op = pattern(8, 6, false);
        assert!(maxdiff(&rotate(&op, 90.0), &rotate90(&op)) <= 1);
        let r = rotate(&op, 30.0);
        assert_eq!((r.w, r.h), (10, 10));
        let s = straighten(&op, 3.0);
        assert_eq!((s.w, s.h), (8, 6));
        assert!(s.px.iter().all(|p| p >> 24 == 255));
    }

    #[test]
    fn resize_filters() {
        let img = pattern(40, 30, false);
        for f in [Filter::Nearest, Filter::Bilinear, Filter::Lanczos3] {
            let same = resize(&img, 40, 30, f);
            assert!(maxdiff(&same, &img) <= 1, "{f:?}");
            let a = pattern(40, 30, true);
            assert_eq!(resize(&a, 40, 30, f).px.iter().map(|p| p >> 24).collect::<Vec<_>>(), a.px.iter().map(|p| p >> 24).collect::<Vec<_>>());
            let up = resize(&img, 97, 61, f);
            let down = resize(&up, 40, 30, f);
            assert!(maxdiff(&down, &img) < 90, "{f:?} {}", maxdiff(&down, &img));
        }
        // un colore uniforme resta uniforme
        let flat = Image { w: 13, h: 9, px: vec![0xFF33_6699; 117] };
        for f in [Filter::Bilinear, Filter::Lanczos3] {
            assert!(resize(&flat, 5, 31, f).px.iter().all(|&p| p == 0xFF33_6699));
        }
        // in riduzione la media si conserva
        let mut checker = Image::new(64, 64);
        checker.px.iter_mut().enumerate().for_each(|(i, p)| *p = if (i % 64 + i / 64) % 2 == 0 { 0xFFFF_FFFF } else { 0xFF00_0000 });
        let small = resize(&checker, 8, 8, Filter::Lanczos3);
        assert!(small.px.iter().all(|&p| (p & 255).abs_diff(128) <= 2));
    }

    #[test]
    fn resize_matches_pil() {
        let photo = crate::image::webp::decode(fixture!("webp_photo.webp").0).unwrap();
        let data = |b: &[u8]| crate::image::testutil::expected(b).swap_remove(0).img;
        for (f, want) in [
            (Filter::Lanczos3, data(include_bytes!("../../tests/data/resize_lanczos.rgba"))),
            (Filter::Bilinear, data(include_bytes!("../../tests/data/resize_bilinear.rgba"))),
            (Filter::Lanczos3, data(include_bytes!("../../tests/data/resize_up.rgba"))),
        ] {
            assert!(maxdiff(&resize(&photo, want.w, want.h, f), &want) <= 1, "{f:?} {}x{}", want.w, want.h);
        }
    }

    #[test]
    fn tone() {
        let img = pattern(32, 32, false);
        let mut x = img.clone();
        adjust(&mut x, &Adjust::default());
        assert!(maxdiff(&x, &img) <= 1);
        let mean = |i: &Image| histogram(i).luma.iter().enumerate().map(|(k, &v)| k as u64 * v as u64).sum::<u64>() / i.px.len() as u64;
        let mut br = img.clone();
        adjust(&mut br, &Adjust { exposure: 1.0, ..Adjust::default() });
        assert!(mean(&br) > mean(&img) + 20);
        let mut sh = img.clone();
        adjust(&mut sh, &Adjust { shadows: 1.0, ..Adjust::default() });
        assert!(mean(&sh) > mean(&img));
        let mut gr = img.clone();
        adjust(&mut gr, &Adjust { saturation: -1.0, ..Adjust::default() });
        assert!(gr.px.iter().all(|&p| {
            let c = [(p >> 16) & 255, (p >> 8) & 255, p & 255];
            c.iter().max().unwrap() - c.iter().min().unwrap() <= 1
        }));
        let mut warm = Image { w: 1, h: 1, px: vec![0xFF80_8080] };
        adjust(&mut warm, &Adjust { temperature: 0.5, ..Adjust::default() });
        assert!((warm.px[0] >> 16) & 255 > warm.px[0] & 255);
    }

    #[test]
    fn curves_levels() {
        let id = curve(&[(0, 0), (255, 255)]);
        assert!(id.iter().enumerate().all(|(i, &v)| v == i as u8));
        let c = curve(&[(0, 0), (64, 40), (192, 220), (255, 255)]);
        assert_eq!((c[64], c[192]), (40, 220));
        assert!(c.windows(2).all(|w| w[0] <= w[1]), "monotona");
        let l = levels_lut(20, 200, 1.0, 0, 255);
        assert_eq!((l[0], l[20], l[200], l[255]), (0, 0, 255, 255));
        assert_eq!(levels_lut(0, 255, 2.0, 0, 255)[64], 128);
    }

    #[test]
    fn blur_sharpen() {
        let flat = Image { w: 20, h: 10, px: vec![0xFF40_8020; 200] };
        for s in [0.8, 2.0, 6.0] {
            let mut b = flat.clone();
            gaussian_blur(&mut b, s);
            assert_eq!(b, flat);
        }
        let mut b = flat.clone();
        box_blur(&mut b, 3);
        assert_eq!(b, flat);
        // impulso: la gaussiana conserva la somma e si allarga
        let mut imp = Image::new(41, 41);
        imp.px[20 * 41 + 20] = 0xFFFF_FFFF;
        let mut g = imp.clone();
        gaussian_blur(&mut g, 2.0);
        let sum: u32 = g.px.iter().map(|p| p & 255).sum();
        assert!(sum.abs_diff(255) < 40, "{sum}"); // le code < 0,5 si arrotondano a zero
        assert!(g.px[20 * 41 + 24] & 255 > 0);
        let mut big = imp.clone();
        gaussian_blur(&mut big, 5.0);
        let sum: u32 = big.px.iter().map(|p| p & 255).sum();
        assert!(sum.abs_diff(255) < 60, "{sum}");
        // la nitidezza aumenta il contrasto di un bordo
        let mut edge = Image::new(20, 4);
        edge.px.iter_mut().enumerate().for_each(|(i, p)| *p = if i % 20 < 10 { 0xFF60_6060 } else { 0xFFA0_A0A0 });
        let mut s = edge.clone();
        sharpen(&mut s, 1.0, 1.0, 0);
        assert!(s.px[9] & 255 < 0x60 && s.px[10] & 255 > 0xA0);
        // alfa: un pixel trasparente non sporca i vicini di nero
        let mut t = Image { w: 3, h: 1, px: vec![0xFFFF_0000, 0, 0xFFFF_0000] };
        box_blur(&mut t, 1);
        assert_eq!(t.px[1] & 0xFF_FFFF, 0xFF_0000);
    }

    #[test]
    fn tiny_images() {
        for (w, h) in [(1, 1), (1, 5), (5, 1), (2, 2)] {
            let img = pattern(w, h, true);
            for f in [Filter::Nearest, Filter::Bilinear, Filter::Lanczos3] {
                assert_eq!(resize(&img, 3, 1, f).px.len(), 3);
                assert_eq!(resize(&img, 1, 1, f).px.len(), 1);
            }
            let _ = (rotate(&img, 33.0), straighten(&img, -7.0), rotate90(&img), crop(&img, 5, 5, 1, 1));
            let mut x = img.clone();
            gaussian_blur(&mut x, 1.0);
            gaussian_blur(&mut x, 9.0);
            box_blur(&mut x, 4);
            sharpen(&mut x, 1.0, 2.0, 3);
            vignette(&mut x, -0.5, 0.3, 0.5);
            auto_enhance(&mut x);
            flip_v(&mut x);
            preset(&mut x, Preset::Noir);
        }
        let empty = Image::default();
        assert_eq!(resize(&empty, 4, 4, Filter::Lanczos3).px.len(), 16);
        let mut e = empty.clone();
        gaussian_blur(&mut e, 2.0);
        auto_enhance(&mut e);
        assert_eq!(rotate90(&empty), empty);
    }

    #[test]
    fn effects() {
        let img = pattern(30, 20, false);
        let mut v = img.clone();
        vignette(&mut v, -1.0, 0.2, 0.5);
        assert_eq!(v.px[10 * 30 + 15], img.px[10 * 30 + 15]);
        assert!(v.px[0] & 255 < img.px[0] & 255);
        let h = histogram(&img);
        assert_eq!(h.r.iter().sum::<u32>(), 600);
        let mut bw = img.clone();
        black_white(&mut bw, BW_NEUTRAL);
        assert!(bw.px.iter().all(|&p| (p >> 16) & 255 == p & 255));
        for p in [Preset::Mono, Preset::Noir, Preset::Sepia, Preset::Vintage, Preset::Fade, Preset::Chrome, Preset::Vivid, Preset::Portra, Preset::Warm, Preset::Cool] {
            let mut x = img.clone();
            preset(&mut x, p);
            assert_ne!(x, img, "{p:?}");
        }
        // auto: un'immagine spenta (60..160) viene estesa
        let mut dull = img.clone();
        apply_lut(&mut dull, &levels_lut(0, 255, 1.0, 60, 160));
        auto_enhance(&mut dull);
        let h = histogram(&dull);
        assert!(Histogram::percentile(&h.luma, 0.01) < 30 && Histogram::percentile(&h.luma, 0.99) > 200);
    }
    #[test]
    fn develop_ops() {
        let img = pattern(32, 24, false);
        let wb = whites_blacks(0.5, -0.5);
        assert!(wb[255] == 255 && wb[0] == 0 && wb[200] > 200 && wb[30] < 30);
        assert_eq!(compose(&curve(&[(0, 0), (255, 255)]), &wb), wb);
        let mut a = img.clone();
        clarity(&mut a, 0.0, 4.0);
        assert_eq!(a, img);
        clarity(&mut a, 0.8, 4.0);
        assert_ne!(a, img);
        // rosso più saturo e verso l'arancio; il grigio non si muove
        let mut r = Image::new(2, 1);
        r.px = vec![0xFFC0_4040, 0xFF80_8080];
        let mut adj = [[0.0; 3]; 8];
        adj[0] = [0.5, 0.5, 0.0];
        hsl(&mut r, &adj);
        assert_eq!(r.px[1], 0xFF80_8080);
        assert!((r.px[0] >> 8) & 255 > (r.px[0] & 255) + 0x20 && r.px[0] & 255 < 0x40, "{:08X}", r.px[0]);
        assert_eq!(hsv(120.0, 1.0, 1.0), 0xFF00_FF00);
        let mut g = Image::new(4, 1);
        g.px = vec![0xFF20_2020, 0xFF80_8080, 0xFFE0_E0E0, 0xFF80_8080];
        split_tone(&mut g, (40.0, 1.0), (220.0, 1.0), 0.0);
        assert!(g.px[0] & 255 > (g.px[0] >> 16) & 255, "ombre fredde");
        assert!(g.px[2] & 255 < (g.px[2] >> 16) & 255, "luci calde");
        let mut n = img.clone();
        grain(&mut n, 0.5, 2.0, 7);
        assert_ne!(n, img);
        let mut m2 = img.clone();
        grain(&mut m2, 0.5, 2.0, 7);
        assert_eq!(n, m2, "deterministica");
        denoise(&mut n, 0.8, 1.0);
        assert_eq!((n.w, n.h), (32, 24));
    }
    #[test]
    fn denoise_ycc_and_lens() {
        // rumore di colore su un grigio: la crominanza sparisce, la luminanza resta vicina
        let mut img = Image::new(32, 32);
        for (i, p) in img.px.iter_mut().enumerate() {
            let n = (i as u32).wrapping_mul(2654435761) >> 27;
            *p = 0xFF00_0000 | (110 + n) << 16 | 120 << 8 | (130 - n);
        }
        let spread = |im: &Image| im.px.iter().map(|p| ((p >> 16) & 255) as i32 - (p & 255) as i32).fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let before = spread(&img);
        denoise_ycc(&mut img, 0.3, 1.0, 1.0);
        let after = spread(&img);
        assert!(after.1 - after.0 < (before.1 - before.0) / 2, "{before:?} {after:?}");
        // obiettivo: neutro senza correzioni, angoli più chiari con la vignetta, niente buchi
        let g = pattern(40, 30, false);
        assert_eq!(lens(&g, 0.0, 0.0), g);
        let mut grey = Image::new(40, 30);
        grey.px.iter_mut().for_each(|p| *p = 0xFF80_8080);
        let v = lens(&grey, 0.0, 1.0);
        assert!(v.px[0] & 255 > 0xA0 && v.px[15 * 40 + 20] & 255 < 0x84);
        for d in [-1.0, 1.0] {
            assert!(lens(&grey, d, 0.0).px.iter().all(|&p| p >> 24 == 0xFF && (p & 255) > 0x70), "{d}");
        }
    }

}
