//! Pixel e contorni, comuni a pagina, glifi e SVG: riempimento con antialiasing ad area esatta,
//! colori premoltiplicati, sfumature campionate, sfocatura. Nei cicli sui pixel solo interi.

use crate::css::values::Color;
use crate::math::{atan2, hypot, sqrt};
use alloc::vec;
use alloc::vec::Vec;

/// Matrice affine `[a, b, c, d, e, f]`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
pub type M = [f32; 6];

pub const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Prima `n`, poi `m`.
pub fn mul(m: &M, n: &M) -> M {
    [
        m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

pub fn put(m: &M, p: (f32, f32)) -> (f32, f32) {
    (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
}

pub fn invert(m: &M) -> Option<M> {
    let d = m[0] * m[3] - m[1] * m[2];
    if d.abs() < 1e-12 || !d.is_finite() {
        return None;
    }
    let (a, b, c, e) = (m[3] / d, -m[1] / d, -m[2] / d, m[0] / d);
    Some([a, b, c, e, -(a * m[4] + c * m[5]), -(b * m[4] + e * m[5])])
}

/// Di quanto `m` ingrandisce, in media.
pub fn scale_of(m: &M) -> f32 {
    sqrt((m[0] * m[3] - m[1] * m[2]).abs())
}

// --- Contorni -------------------------------------------------------------------------------------

/// Maschera alfa con l'angolo in `(ox, oy)`, in pixel del dispositivo.
#[derive(Clone, Debug, Default)]
pub struct Mask {
    pub ox: i32,
    pub oy: i32,
    pub w: i32,
    pub h: i32,
    pub a: Vec<u8>,
}

/// Contorni pieni: ogni lato somma l'area con segno nei pixel che attraversa, poi una passata per
/// riga dà la copertura (come font-rs e FreeType). Punti in 1/256 di pixel, aree in 1/2¹⁷.
pub struct Raster {
    w: i32,
    h: i32,
    acc: Vec<i32>,
    /// Righe e caselle che i lati possono ancora attraversare: finite quelle non si versa più niente.
    pub left: i64,
}

const FULL: u32 = 1 << 17;

fn fix(v: f32) -> i32 {
    // Lontano dal foglio la precisione non conta: basta che i conti non trabocchino.
    let v = v.clamp(-32768.0, 32767.0) * 256.0;
    (if v < 0.0 { v - 0.5 } else { v + 0.5 }) as i32
}

impl Raster {
    pub fn new(w: usize, h: usize) -> Raster {
        Raster { w: w as i32, h: h as i32, acc: vec![0; w * h], left: i64::MAX }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.edge((fix(x0), fix(y0)), (fix(x1), fix(y1)));
    }

    pub fn quad(&mut self, x0: f32, y0: f32, cx: f32, cy: f32, x1: f32, y1: f32) {
        let (a, c, b) = ((fix(x0), fix(y0)), (fix(cx), fix(cy)), (fix(x1), fix(y1)));
        // La corda si scosta dalla curva meno di un decimo di pixel.
        let d = (a.0 - 2 * c.0 + b.0).unsigned_abs() + (a.1 - 2 * c.1 + b.1).unsigned_abs();
        let n = 1 + (d * 5 / 1024).isqrt().min(63) as i64;
        let mut p = a;
        for i in 1..=n {
            let (t, u) = (i, n - i);
            let at = |a: i32, c: i32, b: i32| ((u * u * a as i64 + 2 * u * t * c as i64 + t * t * b as i64) / (n * n)) as i32;
            let q = (at(a.0, c.0, b.0), at(a.1, c.1, b.1));
            self.edge(p, q);
            p = q;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn cubic(&mut self, x0: f32, y0: f32, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x1: f32, y1: f32) {
        let (a, c, e, b) = ((fix(x0), fix(y0)), (fix(c1x), fix(c1y)), (fix(c2x), fix(c2y)), (fix(x1), fix(y1)));
        let bend = |a: i32, c: i32, b: i32| (a - 2 * c + b).unsigned_abs();
        let d = (bend(a.0, c.0, e.0) + bend(a.1, c.1, e.1)).max(bend(c.0, e.0, b.0) + bend(c.1, e.1, b.1));
        let n = 1 + (d * 7 / 256).isqrt().min(95) as i64;
        let mut p = a;
        for i in 1..=n {
            let (t, u) = (i, n - i);
            let at = |a: i32, c: i32, e: i32, b: i32| ((u * u * u * a as i64 + 3 * u * u * t * c as i64 + 3 * u * t * t * e as i64 + t * t * t * b as i64) / (n * n * n)) as i32;
            let q = (at(a.0, c.0, e.0, b.0), at(a.1, c.1, e.1, b.1));
            self.edge(p, q);
            p = q;
        }
    }

    fn edge(&mut self, a: (i32, i32), b: (i32, i32)) {
        let (dir, a, b) = if a.1 < b.1 { (1, a, b) } else { (-1, b, a) };
        let end = b.1.min(self.h << 8);
        let mut y = a.1.max(0);
        // anche un lato fuori dal foglio costa qualcosa
        self.left -= if y < end { 20 + 12 * (end - y >> 8) + 4 * ((b.0 - a.0).abs() >> 8).min(self.w) } else { 4 } as i64;
        if y >= end || self.left < 0 {
            return;
        }
        // Ascissa con 16 bit in più, per non perdere la pendenza.
        let slope = ((b.0 - a.0) as i64 * 65536) / (b.1 - a.1) as i64;
        let mut x = a.0 as i64 * 65536 + (y - a.1) as i64 * slope;
        while y < end {
            let row = y >> 8;
            let next = ((row + 1) << 8).min(end);
            let to = if next == b.1 { b.0 as i64 * 65536 } else { x + (next - y) as i64 * slope };
            self.sweep(row, (x >> 16) as i32, (to >> 16) as i32, (next - y) * dir);
            (x, y) = (to, next);
        }
    }

    /// Lato alto `d` (con segno) nella riga `row`, dall'ascissa `xa` a `xb`.
    fn sweep(&mut self, row: i32, xa: i32, xb: i32, d: i32) {
        let edge = self.w << 8;
        let (xa, xb) = (xa.clamp(0, edge), xb.clamp(0, edge));
        let (l, r) = (xa.min(xb), xa.max(xb));
        let line = &mut self.acc[(row * self.w) as usize..((row + 1) * self.w) as usize];
        // `f`: somma delle due ascisse dentro la casella `c`.
        let mut add = |c: i32, d: i32, f: i32| {
            if let Some(v) = line.get_mut(c as usize) {
                *v += d * (512 - f);
            }
            if let Some(v) = line.get_mut(c as usize + 1) {
                *v += d * f;
            }
        };
        let (first, last) = (l >> 8, r >> 8);
        if first == last {
            return add(first, d, (l & 255) + (r & 255));
        }
        let step = ((d as i64) << 24) / (r - l) as i64;
        let mut done = 0;
        for c in first..=last {
            let (from, to) = ((c << 8).max(l), ((c + 1) << 8).min(r));
            let upto = if to == r { d } else { ((step * (to - l) as i64) >> 24) as i32 };
            add(c, upto - done, from + to - (c << 9));
            done = upto;
        }
    }

    /// Maschera alfa (regola «diverso da zero»: area assoluta, saturata).
    pub fn mask(&self, ox: i32, oy: i32) -> Mask {
        self.cover(ox, oy, |v| v.unsigned_abs().min(FULL))
    }

    /// Come `mask` con la regola pari-dispari.
    pub fn mask_evenodd(&self, ox: i32, oy: i32) -> Mask {
        self.cover(ox, oy, |v| {
            let t = v.unsigned_abs() & (2 * FULL - 1);
            t.min(2 * FULL - t)
        })
    }

    fn cover(&self, ox: i32, oy: i32, f: impl Fn(i32) -> u32) -> Mask {
        let w = self.w.max(1) as usize;
        let mut a = vec![0u8; self.acc.len()];
        for (row, acc) in a.chunks_mut(w).zip(self.acc.chunks(w)) {
            let mut v = 0;
            for (o, d) in row.iter_mut().zip(acc) {
                v += d;
                *o = ((f(v) * 255 + FULL / 2) / FULL) as u8;
            }
        }
        Mask { ox, oy, w: self.w, h: self.h, a }
    }
}

// --- Colori ---------------------------------------------------------------------------------------

/// Colore premoltiplicato `0xAARRGGBB`.
pub fn premul(c: Color) -> u32 {
    scale(0xff00_0000 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32, c.a as u32)
}

/// Tutti i canali per `k` / 255.
pub fn scale(c: u32, k: u32) -> u32 {
    if k == 255 {
        return c;
    }
    let rb = (c & 0xff_00ff) * k + 0x80_0080;
    let ag = ((c >> 8) & 0xff_00ff) * k + 0x80_0080;
    (((rb + ((rb >> 8) & 0xff_00ff)) >> 8) & 0xff_00ff) | ((ag + ((ag >> 8) & 0xff_00ff)) & 0xff00_ff00)
}

/// Da `a` a `b`, con `k` in 256-esimi.
pub fn lerp(a: u32, b: u32, k: u32) -> u32 {
    let two = |a: u32, b: u32| (a & 0xff_00ff) * (256 - k) + (b & 0xff_00ff) * k;
    two(a, b) >> 8 & 0xff_00ff | two(a >> 8, b >> 8) & 0xff00_ff00
}

/// `s` posato sopra `d`.
pub fn over(d: u32, s: u32) -> u32 {
    match s >> 24 {
        255 => s,
        0 => d,
        a => s + scale(d, 255 - a),
    }
}

// --- Sfumature ------------------------------------------------------------------------------------

/// Sfumatura: `m` porta lo spazio dove va da 0 a 1 (vedi `Kind`) in quello di chi la usa.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub kind: Kind,
    pub m: M,
    /// Oltre la prima e l'ultima fermata: 0 resta, 1 ripete, 2 torna indietro.
    pub spread: u8,
    /// In ordine, almeno una.
    pub stops: Vec<(f32, Color)>,
    /// I colori si mescolano com'erano prima dell'alfa (SVG e `<canvas>`), non già premoltiplicati (CSS).
    pub raw: bool,
}

impl Gradient {
    /// Pronta per un foglio di pixel visto da `to`.
    pub fn ramp(&self, to: &M) -> Option<Ramp> {
        // Il colore di un pixel è quello del suo centro.
        let inv = mul(&invert(&mul(to, &self.m))?, &[1.0, 0.0, 0.0, 1.0, 0.5, 0.5]);
        Some(Ramp::new(&self.stops, self.spread, self.kind, self.raw, &inv))
    }
}

/// Sfumatura pronta: tavola dei colori e, per ogni pixel, la voce da leggere.
pub struct Ramp {
    lut: Vec<u32>,
    spread: u8,
    how: Along,
}

enum Along {
    /// Voce in 1/65536: all'origine, per pixel a destra e in basso.
    Line(i64, i64, i64),
    /// Coordinate in 1/2²⁴ di raggio, poi 1/65536 di voce per raggio e prima voce.
    Ring { u: [i64; 3], v: [i64; 3], k: i64, t: i64 },
    /// Fra due cerchi (vedi `Kind::Cone`): conti per pixel.
    Cone { m: M, c: [f32; 4], k: f32, t: f32 },
    /// Conica: l'angolo per pixel.
    Turn { m: M, k: f32, t: f32 },
}

/// Forma di una sfumatura nel suo spazio, dove va da 0 a 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Lungo l'asse x.
    Line,
    /// Distanza dall'origine, vista dal fuoco.
    Ring((f32, f32)),
    /// Da un cerchio nell'origine a un altro: dove sta il secondo, il primo raggio e quanto cresce.
    Cone([f32; 4]),
    /// Giro in senso orario dall'alto.
    Turn,
}

impl Ramp {
    /// `inv` porta i pixel nello spazio della sfumatura.
    fn new(stops: &[(f32, Color)], spread: u8, kind: Kind, raw: bool, inv: &M) -> Ramp {
        let (first, last) = (stops.first().map_or(0.0, |s| s.0), stops.last().map_or(1.0, |s| s.0));
        let len = (last - first).max(1e-4);
        // Una voce per pixel della linea, entro limiti ragionevoli.
        let per = match kind {
            Kind::Line => hypot(inv[0], inv[2]),
            Kind::Ring(_) | Kind::Cone(_) => sqrt((inv[0] * inv[3] - inv[1] * inv[2]).abs()),
            Kind::Turn => 1.0 / 720.0,
        };
        let n = (len / per.max(1e-6)).clamp(64.0, 2048.0) as usize;
        let by = |a: f32, on: bool| if on { a / 255.0 } else { 1.0 };
        let ch = |c: Color| [c.r, c.g, c.b].map(|v| v as f32 * by(c.a as f32, !raw));
        let mut lut = Vec::with_capacity(n);
        let mut s = 0;
        for i in 0..n {
            // La prima e l'ultima voce sono i colori esatti delle fermate.
            let t = first + i as f32 / (n - 1) as f32 * len;
            while i > 0 && s + 1 < stops.len() && stops[s + 1].0 <= t {
                s += 1;
            }
            let (a, b) = (stops[s], stops[(s + 1).min(stops.len() - 1)]);
            let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
            let (p, q) = (ch(a.1), ch(b.1));
            let alpha = a.1.a as f32 + (b.1.a as f32 - a.1.a as f32) * k;
            let v = |i: usize| ((p[i] + (q[i] - p[i]) * k) * by(alpha, raw) + 0.5) as u32;
            lut.push(((alpha + 0.5) as u32) << 24 | v(0) << 16 | v(1) << 8 | v(2));
        }
        let fix = (n - 1) as f32 / len * 65536.0;
        // Fin dove i conti sui pixel non traboccano.
        let int = |v: f32| v.clamp(-1e12, 1e12) as i64;
        let how = match kind {
            Kind::Line => Along::Line(int((inv[4] - first) * fix), int(inv[0] * fix), int(inv[2] * fix)),
            Kind::Ring((0.0, 0.0)) => {
                let big = |v: f32| int(v * 16_777_216.0);
                Along::Ring { u: [big(inv[4]), big(inv[0]), big(inv[2])], v: [big(inv[5]), big(inv[1]), big(inv[3])], k: (fix / 256.0).min(1e9) as i64, t: int(-first * fix) }
            }
            Kind::Ring(f) => {
                // Il fuoco sta sempre dentro il cerchio: è un cerchio senza raggio.
                let r = hypot(f.0, f.1).max(1e-6);
                let q = if r > 0.99 { 0.99 / r } else { 1.0 };
                let (x, y) = (f.0 * q, f.1 * q);
                Along::Cone { m: [inv[0], inv[1], inv[2], inv[3], inv[4] - x, inv[5] - y], c: [-x, -y, 0.0, 1.0], k: fix, t: first }
            }
            Kind::Cone(c) => Along::Cone { m: *inv, c, k: fix, t: first },
            Kind::Turn => Along::Turn { m: *inv, k: fix, t: first },
        };
        Ramp { lut, spread, how }
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        let (i, j) = (x as i64, y as i64);
        let at = |m: &M| put(m, (x as f32, y as f32));
        let i = match &self.how {
            Along::Line(t, dx, dy) => t + i * dx + j * dy,
            Along::Ring { u, v, k, t } => {
                let c = |a: &[i64; 3]| ((a[0] + i * a[1] + j * a[2]) >> 8).clamp(-(1 << 30), 1 << 30);
                let (u, v) = (c(u), c(v));
                t + (((u * u + v * v) as u64).isqrt() as i64 * k >> 8)
            }
            Along::Cone { m, c: [ex, ey, r, dr], k, t } => {
                // Dei due cerchi della famiglia che passano di qui vale il più avanti che esiste.
                let p = at(m);
                let (a, b, c) = (ex * ex + ey * ey - dr * dr, p.0 * ex + p.1 * ey + r * dr, p.0 * p.0 + p.1 * p.1 - r * r);
                let d = b * b - a * c;
                let q = sqrt(d) / a.abs();
                let two = if a.abs() < 1e-5 { [c / (2.0 * b); 2] } else { [b / a + q, b / a - q] };
                let Some(u) = two.into_iter().find(|u| d >= 0.0 && r + u * dr >= 0.0) else { return 0 };
                ((u - t) * k) as i64
            }
            Along::Turn { m, k, t } => {
                let p = at(m);
                let a = atan2(p.0, -p.1) / core::f32::consts::TAU;
                ((if a < 0.0 { a + 1.0 } else { a } - t) * k) as i64
            }
        };
        let (i, n) = (i.saturating_add(32768) >> 16, self.lut.len() as i64 - 1);
        self.lut[match self.spread {
            0 => i.clamp(0, n),
            1 => i.rem_euclid(n),
            _ => {
                let i = i.rem_euclid(2 * n);
                i.min(2 * n - i)
            }
        } as usize]
    }

    /// Colore di tutta la riga `y`, se lungo la riga non cambia.
    pub fn row(&self, y: i32) -> Option<u32> {
        matches!(self.how, Along::Line(_, 0, _)).then(|| self.at(0, y))
    }
}

// --- Sfocatura ------------------------------------------------------------------------------------

/// Sfocatura quasi gaussiana di deviazione `x` e `y`: tre medie mobili per righe e per colonne.
pub fn blur_px(px: &mut [u32], w: usize, h: usize, (x, y): (f32, f32)) {
    let mut tmp = vec![0u32; w.max(h)];
    for (sigma, lines, len, next, step) in [(x, h, w, w, 1), (y, w, h, 1, w)] {
        let d = (sigma * 1.88 + 0.5).min(1e6) as usize;
        if d < 2 || len == 0 {
            continue;
        }
        let half = d / 2;
        let passes = if d % 2 == 1 { [(half, half); 3] } else { [(half, half - 1), (half - 1, half), (half, half)] };
        for line in 0..lines {
            let base = line * next;
            if (0..len).all(|i| px[base + i * step] == 0) {
                continue;
            }
            for (l, r) in passes {
                average(px, &mut tmp, base, step, len, l, r);
            }
        }
    }
}

/// Media mobile da `l` pixel prima a `r` dopo, su una riga di passo `step`.
fn average(px: &mut [u32], tmp: &mut [u32], base: usize, step: usize, len: usize, l: usize, r: usize) {
    let k = (1u64 << 32) / (l + r + 1) as u64;
    // Due canali per parola: ognuno sta in 32 bit (255 per 16 milioni di pixel).
    let split = |p: u32| [(p & 0xff) as u64 | ((p >> 8 & 0xff) as u64) << 32, (p >> 16 & 0xff) as u64 | ((p >> 24) as u64) << 32];
    let mut acc = [0u64; 2];
    let add = |acc: &mut [u64; 2], p: u32| {
        let s = split(p);
        (acc[0], acc[1]) = (acc[0] + s[0], acc[1] + s[1]);
    };
    for i in 0..=r.min(len - 1) {
        add(&mut acc, px[base + i * step]);
    }
    for (i, t) in tmp[..len].iter_mut().enumerate() {
        let c = |v: u64| ((v & 0xffff_ffff) * k + (1 << 31)) >> 32;
        *t = (c(acc[0]) | c(acc[0] >> 32) << 8 | c(acc[1]) << 16 | c(acc[1] >> 32) << 24) as u32;
        if i + r + 1 < len {
            add(&mut acc, px[base + (i + r + 1) * step]);
        }
        if i >= l {
            let s = split(px[base + (i - l) * step]);
            (acc[0], acc[1]) = (acc[0] - s[0], acc[1] - s[1]);
        }
    }
    for (i, t) in tmp[..len].iter().enumerate() {
        px[base + i * step] = *t;
    }
}

// --- Fogli di pixel -------------------------------------------------------------------------------

/// Pixel premoltiplicati letti attraverso una matrice, mescolando i quattro vicini.
pub struct Sampler<'a> {
    px: &'a [u32],
    stride: i64,
    size: (i64, i64),
    /// Punto di partenza e passi a destra e in basso, in 1/65536 di pixel.
    o: (i64, i64),
    dx: (i64, i64),
    dy: (i64, i64),
    /// Oltre i bordi, in largo e in alto: 0 niente, 1 si ripete, 2 resta l'ultimo pixel.
    wrap: [u8; 2],
    /// Vale il pixel più vicino.
    near: bool,
}

impl<'a> Sampler<'a> {
    /// `m` porta i pixel di `px` (largo `w`) in quelli di chi legge.
    pub fn new(px: &'a [u32], w: usize, m: &M, tile: bool) -> Option<Sampler<'a>> {
        Sampler::part(px, w, (w as i32, (px.len() / w.max(1)) as i32), m, [tile as u8; 2], false)
    }

    /// Una parte grande `size` di un foglio che ha righe da `stride`, dal suo primo pixel.
    pub fn part(px: &'a [u32], stride: usize, size: (i32, i32), m: &M, wrap: [u8; 2], near: bool) -> Option<Sampler<'a>> {
        let i = invert(m).filter(|_| size.0 > 0 && size.1 > 0 && px.len() >= (size.1 as usize - 1) * stride + size.0 as usize)?;
        let fix = |v: f32| (v * 65536.0).clamp(-1e12, 1e12) as i64;
        // Dal centro del pixel d'arrivo agli angoli fra i pixel di partenza.
        let o = put(&i, (0.5, 0.5));
        Some(Sampler { px, stride: stride as i64, size: (size.0 as i64, size.1 as i64), o: (fix(o.0) - 32768, fix(o.1) - 32768), dx: (fix(i[0]), fix(i[1])), dy: (fix(i[2]), fix(i[3])), wrap, near })
    }

    fn get(&self, x: i64, y: i64) -> u32 {
        let fold = |v: i64, n: i64, how: u8| match how {
            _ if (0..n).contains(&v) => v,
            1 => v.rem_euclid(n),
            2 => v.clamp(0, n - 1),
            _ => -1,
        };
        let (x, y) = (fold(x, self.size.0, self.wrap[0]), fold(y, self.size.1, self.wrap[1]));
        if x < 0 || y < 0 { 0 } else { self.px[(y * self.stride + x) as usize] }
    }

    /// Gli `n` pixel che vanno in fila da `(x, y)` in poi, se stanno già uno accanto all'altro e nessuno si mescola.
    pub fn row(&self, x: i32, y: i32, n: usize) -> Option<&[u32]> {
        let (u, v) = (self.o.0 + ((x as i64) << 16), self.o.1 + y as i64 * self.dy.1);
        let still = (self.dx, self.dy.0) == ((1 << 16, 0), 0) && (self.near || (u | v) & 0xffff == 0);
        let half = if self.near { 1 << 15 } else { 0 };
        let (u, v) = (u + half >> 16, v + half >> 16);
        (still && u >= 0 && u + n as i64 <= self.size.0 && (0..self.size.1).contains(&v)).then(|| &self.px[(v * self.stride + u) as usize..][..n])
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        let (x, y) = (x as i64, y as i64);
        let (u, v) = (self.o.0 + x * self.dx.0 + y * self.dy.0, self.o.1 + x * self.dx.1 + y * self.dy.1);
        if self.near {
            return self.get(u + (1 << 15) >> 16, v + (1 << 15) >> 16);
        }
        let (ix, iy) = (u >> 16, v >> 16);
        if self.wrap[0] == 0 && (ix < -1 || ix >= self.size.0) || self.wrap[1] == 0 && (iy < -1 || iy >= self.size.1) {
            return 0;
        }
        let (fx, fy) = ((u >> 8 & 255) as u32, (v >> 8 & 255) as u32);
        let row = |y: i64| if fx == 0 { self.get(ix, y) } else { lerp(self.get(ix, y), self.get(ix + 1, y), fx) };
        if fy == 0 { row(iy) } else { lerp(row(iy), row(iy + 1), fy) }
    }
}

/// `src` (premoltiplicata, `sw` per riga) portata a `dw`×`dh`: media d'area se si rimpicciolisce,
/// lineare se si ingrandisce.
pub fn resize(src: &[u32], sw: usize, dw: usize, dh: usize) -> Vec<u32> {
    let sh = src.len() / sw.max(1);
    let half = if sw == dw { turn(src, sw) } else { squeeze(src, sw, dw) };
    if sh == dh { turn(&half, sh) } else { squeeze(&half, sh, dh) }
}

fn turn(src: &[u32], w: usize) -> Vec<u32> {
    let h = src.len() / w.max(1);
    (0..w).flat_map(|x| (0..h).map(move |y| (x, y))).map(|(x, y)| src[y * w + x]).collect()
}

/// Porta le righe da `sw` a `dw` pixel e scambia righe e colonne.
fn squeeze(src: &[u32], sw: usize, dw: usize) -> Vec<u32> {
    let sh = src.len() / sw.max(1);
    let mut out = vec![0; dw * sh];
    let mut w: Vec<u64> = Vec::new();
    for (i, out) in out.chunks_mut(sh.max(1)).enumerate() {
        // Tratto di partenza in 1/65536 di pixel e peso di ogni pixel toccato.
        let at = |i: usize| ((i as u64 * sw as u64) << 16) / dw as u64;
        let (mut a, mut b) = (at(i), at(i + 1));
        if dw > sw {
            // Lineare: fra i due pixel attorno al centro.
            let c = ((a + b) / 2).max(1 << 15) - (1 << 15);
            (a, b) = (c, c + (1 << 16));
        }
        let first = (a >> 16) as usize;
        w.clear();
        let mut p = a;
        while p < b {
            let e = ((p >> 16) + 1 << 16).min(b);
            w.push(e - p);
            p = e;
        }
        let k = (1u64 << 32) / (b - a).max(1);
        for (row, o) in src.chunks(sw).zip(out) {
            let mut acc = [1u64 << 31; 4];
            for (j, w) in w.iter().enumerate() {
                let p = row[(first + j).min(sw - 1)] as u64;
                let w = w * k;
                acc[0] += (p & 0xff) * w;
                acc[1] += (p >> 8 & 0xff) * w;
                acc[2] += (p >> 16 & 0xff) * w;
                acc[3] += (p >> 24) * w;
            }
            *o = acc.iter().enumerate().fold(0, |v, (i, a)| v | ((a >> 32) as u32) << (8 * i));
        }
    }
    out
}

// --- Fusioni --------------------------------------------------------------------------------------

/// `s` sopra `d` (premoltiplicati) con la fusione `mode`, indice in `css::style::BLENDS`.
pub fn blend(mode: u8, d: u32, s: u32) -> u32 {
    let (sa, da) = (s >> 24, d >> 24);
    if mode == 0 || sa == 0 || (da == 0 && mode != 16) {
        return over(d, s);
    }
    let ch = |c: u32| [c >> 16 & 255, c >> 8 & 255, c & 255];
    let (sp, dp) = (ch(s), ch(d));
    let a = sa + da - mul255(sa, da);
    let pack = |a: u32, c: [u32; 3]| a << 24 | c[0].min(a) << 16 | c[1].min(a) << 8 | c[2].min(a);
    if mode == 16 {
        return pack((sa + da).min(255), [0, 1, 2].map(|i| sp[i] + dp[i]));
    }
    let un = |c: [u32; 3], a: u32| c.map(|v| ((v * 255 + a / 2) / a).min(255) as i32);
    let (cs, cb) = (un(sp, sa), un(dp, da));
    let b = match mode {
        12 => tint(with_sat(cs, sat(cb)), lum(cb)),
        13 => tint(with_sat(cb, sat(cs)), lum(cb)),
        14 => tint(cs, lum(cb)),
        15 => tint(cb, lum(cs)),
        _ => [0, 1, 2].map(|i| channel(mode, cb[i], cs[i])),
    };
    pack(a, [0, 1, 2].map(|i| (sp[i] * (255 - da) + dp[i] * (255 - sa) + mul255(sa, da) * b[i] as u32 + 127) / 255))
}

fn mul255(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

/// Un canale: sotto `b`, sopra `s`, fra 0 e 255.
fn channel(mode: u8, b: i32, s: i32) -> i32 {
    match mode {
        1 => b * s / 255,
        2 => b + s - b * s / 255,
        3 => channel(8, s, b),
        4 => b.min(s),
        5 => b.max(s),
        6 => if b == 0 { 0 } else if s == 255 { 255 } else { (b * 255 / (255 - s)).min(255) },
        7 => if b == 255 { 255 } else if s == 0 { 0 } else { 255 - ((255 - b) * 255 / s).min(255) },
        8 => if s < 128 { b * 2 * s / 255 } else { channel(2, b, 2 * s - 255) },
        9 if s < 128 => b - (255 - 2 * s) * b / 255 * (255 - b) / 255,
        9 => {
            let d = if b < 64 { ((16 * b - 12 * 255) * b / 255 + 4 * 255) * b / 255 } else { ((b * 255) as u32).isqrt() as i32 };
            b + (2 * s - 255) * (d - b) / 255
        }
        10 => (b - s).abs(),
        11 => b + s - 2 * b * s / 255,
        _ => s,
    }
}

fn lum(c: [i32; 3]) -> i32 {
    (c[0] * 77 + c[1] * 151 + c[2] * 28) >> 8
}

fn sat(c: [i32; 3]) -> i32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn with_sat(c: [i32; 3], s: i32) -> [i32; 3] {
    let (lo, d) = (c[0].min(c[1]).min(c[2]), sat(c).max(1));
    c.map(|v| (v - lo) * s / d)
}

/// `c` portato alla luminosità `l`, senza uscire da 0..255.
fn tint(c: [i32; 3], l: i32) -> [i32; 3] {
    let c = c.map(|v| v + l - lum(c));
    let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    c.map(|v| {
        let v = if lo < 0 { l + (v - l) * l / (l - lo).max(1) } else { v };
        (if hi > 255 { l + (v - l) * (255 - l) / (hi - l).max(1) } else { v }).clamp(0, 255)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradients_follow_their_matrix() {
        let two = alloc::vec![(0.0, Color::rgb(0, 0, 0)), (1.0, Color::rgb(255, 0, 0))];
        let g = Gradient { kind: Kind::Line, m: [100.0, 0.0, 0.0, 100.0, 10.0, 0.0], spread: 0, stops: two.clone(), raw: false };
        let r = g.ramp(&ID).unwrap();
        let red = |c: u32| c >> 16 & 255;
        assert_eq!((red(r.at(0, 5)), red(r.at(200, 5))), (0, 255));
        assert!(red(r.at(60, 5)).abs_diff(128) < 3 && r.row(3).is_none());
        // Torna indietro oltre la fine; un cerchio schiacciato arriva a 1 sui due raggi.
        assert!(red(Gradient { spread: 2, ..g.clone() }.ramp(&ID).unwrap().at(160, 0)).abs_diff(128) < 3);
        let c = Gradient { kind: Kind::Ring((0.0, 0.0)), m: [50.0, 0.0, 0.0, 20.0, 60.0, 60.0], ..g.clone() }.ramp(&ID).unwrap();
        assert!(red(c.at(85, 60)).abs_diff(128) < 4 && red(c.at(60, 70)).abs_diff(128) < 8 && red(c.at(60, 85)) == 255);
        // Il fuoco fuori centro lascia nero il fuoco e rosso il bordo.
        let f = Gradient { kind: Kind::Ring((0.5, 0.0)), m: [50.0, 0.0, 0.0, 50.0, 60.0, 60.0], ..g.clone() }.ramp(&ID).unwrap();
        assert!(red(f.at(85, 60)) < 10 && red(f.at(109, 60)) > 240 && red(f.at(12, 60)) > 240);
        let t = Gradient { kind: Kind::Turn, m: [1.0, 0.0, 0.0, 1.0, 50.0, 50.0], ..g }.ramp(&ID).unwrap();
        assert!(red(t.at(90, 50)).abs_diff(64) < 4 && red(t.at(50, 90)).abs_diff(128) < 4 && red(t.at(10, 49)).abs_diff(192) < 4);
    }

    #[test]
    fn blends_like_the_spec() {
        let (d, s) = (0xff80_4020, 0xff40_80ff);
        assert_eq!(blend(1, d, s), 0xff20_2020);
        assert_eq!(blend(4, d, s), 0xff40_4020);
        assert_eq!(blend(5, d, s), 0xff80_80ff);
        assert_eq!(blend(10, d, s), 0xff40_40df);
        assert_eq!(blend(16, d, s), 0xffc0_c0ff);
        // Dove sotto non c'è niente resta il colore; a metà trasparenza la fusione vale metà.
        assert_eq!(blend(1, 0, s), s);
        assert!((blend(1, 0xffff_ffff, 0x8000_0000) & 255).abs_diff(127) < 2);
        // Tinta di un grigio: resta grigio con la stessa luminosità.
        assert_eq!(blend(12, 0xff80_8080, 0xffff_0000), 0xff80_8080);
    }

    #[test]
    fn sampler_reads_through_a_matrix() {
        let px = [0xff00_0001, 0xff00_0002, 0xff00_0003, 0xff00_0004];
        let s = Sampler::new(&px, 2, &[2.0, 0.0, 0.0, 2.0, 0.0, 0.0], true).unwrap();
        assert_eq!((s.at(0, 0) >> 24, s.at(9, 9) >> 24), (255, 255));
        let s = Sampler::new(&px, 2, &[1.0, 0.0, 0.0, 1.0, 3.0, 0.0], false).unwrap();
        assert_eq!((s.at(3, 0), s.at(4, 1), s.at(0, 0), s.at(6, 0)), (px[0], px[3], 0, 0));
        assert_eq!(resize(&px, 2, 1, 1).len(), 1);
    }
}
