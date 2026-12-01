//! Rasterizzatore vettoriale con antialiasing, `no_std` e senza allocazione.
//!
//! Un `Path` raccoglie lati (segmenti; curve e archi vengono suddivisi). `fill` calcola per ogni
//! riga l'area esatta coperta (accumulo con segno, come i rasterizzatori di font) e mescola il
//! colore con la copertura. Regola: sottotracciati con lo stesso verso si uniscono, verso
//! opposto = buco. I contorni chiusi con `close_auto` vengono orientati da soli (positivi).

/// Superficie di disegno a 32 bit (0xRRGGBB): l'unica cosa che il backend deve fornire.
pub trait Surface {
    fn width(&self) -> i32;
    fn height(&self) -> i32;
    /// Mescola `rgb` sul pixel con opacità `a` (0..=255). Coordinate già nei limiti.
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8);
    /// Rettangolo pieno opaco (il backend può accelerarlo).
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.width()), (y + h).min(self.height()));
        for yy in y0..y1 {
            for xx in x0..x1 {
                self.blend(xx, yy, rgb, 255);
            }
        }
    }
    /// Vertici agganciati ai pixel interi (stili retro: forme che "tremano" muovendosi).
    fn snap(&self) -> bool {
        false
    }
}

/// Mescola due colori 0xRRGGBB: `t` = 0 → `a`, 255 → `b`.
pub const fn mix(a: u32, b: u32, t: u32) -> u32 {
    const fn ch(a: u32, b: u32, t: u32, s: u32) -> u32 {
        (((a >> s) & 255) * (255 - t) + ((b >> s) & 255) * t + 127) / 255
    }
    (ch(a, b, t, 16) << 16) | (ch(a, b, t, 8) << 8) | ch(a, b, t, 0)
}

#[derive(Clone, Copy, Default)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

pub const MAX_EDGES: usize = 2048;

/// Tracciato: lati in pixel, con trasformazione (scala e traslazione) applicata in ingresso.
pub struct Path {
    edges: [Edge; MAX_EDGES],
    n: usize,
    /// Inizio del sottotracciato corrente (indice del primo lato).
    sub: usize,
    start: (f32, f32),
    cur: (f32, f32),
    /// Trasformazione: p' = p * scale + offset.
    pub scale: f32,
    pub ox: f32,
    pub oy: f32,
}

impl Default for Path {
    fn default() -> Self {
        Self::new()
    }
}

impl Path {
    pub const fn new() -> Path {
        Path { edges: [Edge { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 }; MAX_EDGES], n: 0, sub: 0, start: (0.0, 0.0), cur: (0.0, 0.0), scale: 1.0, ox: 0.0, oy: 0.0 }
    }

    /// Tracciato con trasformazione: le coordinate passate vengono moltiplicate per `scale` e spostate.
    pub fn with_transform(scale: f32, ox: f32, oy: f32) -> Path {
        let mut p = Path::new();
        p.scale = scale;
        p.ox = ox;
        p.oy = oy;
        p
    }

    pub fn clear(&mut self) {
        self.n = 0;
        self.sub = 0;
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    #[inline]
    fn tf(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.scale + self.ox, y * self.scale + self.oy)
    }

    fn push(&mut self, a: (f32, f32), b: (f32, f32)) {
        if self.n < MAX_EDGES && (a.0 != b.0 || a.1 != b.1) {
            self.edges[self.n] = Edge { x0: a.0, y0: a.1, x1: b.0, y1: b.1 };
            self.n += 1;
        }
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        let p = self.tf(x, y);
        self.start = p;
        self.cur = p;
        self.sub = self.n;
    }

    pub fn line_to(&mut self, x: f32, y: f32) {
        let p = self.tf(x, y);
        self.push(self.cur, p);
        self.cur = p;
    }

    /// Numero di segmenti per una curva lunga circa `len` pixel.
    fn segs(len: f32) -> u32 {
        ((len / 3.0) as u32).clamp(4, 32)
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let c = self.tf(cx, cy);
        let p1 = self.tf(x, y);
        let n = Self::segs(dist(p0, c) + dist(c, p1));
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let q = (u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0, u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1);
            self.push(self.cur, q);
            self.cur = q;
        }
    }

    pub fn cubic_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let c1 = self.tf(c1x, c1y);
        let c2 = self.tf(c2x, c2y);
        let p1 = self.tf(x, y);
        let n = Self::segs(dist(p0, c1) + dist(c1, c2) + dist(c2, p1));
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            let q = (a * p0.0 + b * c1.0 + c * c2.0 + d * p1.0, a * p0.1 + b * c1.1 + c * c2.1 + d * p1.1);
            self.push(self.cur, q);
            self.cur = q;
        }
    }

    /// Chiude il sottotracciato corrente così com'è.
    pub fn close(&mut self) {
        if self.n > self.sub && (self.cur.0 != self.start.0 || self.cur.1 != self.start.1) {
            self.push(self.cur, self.start);
        }
        self.cur = self.start;
        self.sub = self.n;
    }

    /// Area con segno del sottotracciato aperto (positiva = orario sullo schermo, y in basso).
    fn sub_area(&self) -> f32 {
        let mut a = 0.0;
        for e in &self.edges[self.sub..self.n] {
            a += e.x0 * e.y1 - e.x1 * e.y0;
        }
        a
    }

    fn reverse_sub(&mut self) {
        for e in &mut self.edges[self.sub..self.n] {
            *e = Edge { x0: e.x1, y0: e.y1, x1: e.x0, y1: e.y0 };
        }
    }

    /// Chiude e orienta: `hole = false` → pieno, `true` → buco (verso opposto).
    pub fn close_oriented(&mut self, hole: bool) {
        if self.n > self.sub && (self.cur.0 != self.start.0 || self.cur.1 != self.start.1) {
            self.push(self.cur, self.start);
        }
        let a = self.sub_area();
        if (a < 0.0) != hole {
            self.reverse_sub();
        }
        self.cur = self.start;
        self.sub = self.n;
    }

    pub fn close_auto(&mut self) {
        self.close_oriented(false);
    }

    /// Poligono chiuso dai punti dati (coordinate prima della trasformazione).
    pub fn polygon(&mut self, pts: &[(f32, f32)], hole: bool) {
        if let Some(&(x, y)) = pts.first() {
            self.move_to(x, y);
            for &(x, y) in &pts[1..] {
                self.line_to(x, y);
            }
            self.close_oriented(hole);
        }
    }

    /// Ellisse (centro, raggi), suddivisa in base alla dimensione in pixel.
    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, hole: bool) {
        let r = (rx.max(ry) * self.scale).max(1.0);
        let n = ((r * 3.0) as usize).clamp(16, 128);
        self.move_to(cx + rx, cy);
        for i in 1..n {
            let a = i as f32 / n as f32 * core::f32::consts::TAU;
            self.line_to(cx + rx * cos(a), cy + ry * sin(a));
        }
        self.close_oriented(hole);
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, hole: bool) {
        self.ellipse(cx, cy, r, r, hole);
    }

    /// Rettangolo con angoli arrotondati (raggio `r`).
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, hole: bool) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        const K: f32 = 0.552_284_8;
        self.move_to(x + r, y);
        self.line_to(x + w - r, y);
        self.cubic_to(x + w - r + r * K, y, x + w, y + r - r * K, x + w, y + r);
        self.line_to(x + w, y + h - r);
        self.cubic_to(x + w, y + h - r + r * K, x + w - r + r * K, y + h, x + w - r, y + h);
        self.line_to(x + r, y + h);
        self.cubic_to(x + r - r * K, y + h, x, y + h - r + r * K, x, y + h - r);
        self.line_to(x, y + r);
        self.cubic_to(x, y + r - r * K, x + r - r * K, y, x + r, y);
        self.close_oriented(hole);
    }

    /// Segmento spesso `w` con estremi arrotondati (unito al resto del tracciato).
    pub fn segment(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let l = sqrt(dx * dx + dy * dy);
        if l > 0.0 {
            let (nx, ny) = (-dy / l * w / 2.0, dx / l * w / 2.0);
            self.polygon(&[(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)], false);
        }
        self.circle(x0, y0, w / 2.0, false);
        self.circle(x1, y1, w / 2.0, false);
    }

    /// Spezzata spessa `w` (giunzioni arrotondate).
    pub fn polyline(&mut self, pts: &[(f32, f32)], w: f32) {
        for k in 1..pts.len() {
            self.segment(pts[k - 1].0, pts[k - 1].1, pts[k].0, pts[k].1, w);
        }
    }

    /// Contorno spesso `w` pixel dei lati di questo tracciato (giunzioni smussate), in `out`.
    /// `out` deve essere senza trasformazione: i lati sono già in pixel.
    pub fn stroke_into(&self, out: &mut Path, w: f32) {
        let h = w / 2.0;
        let mut sub_start = 0;
        for i in 0..self.n {
            let e = self.edges[i];
            let (dx, dy) = (e.x1 - e.x0, e.y1 - e.y0);
            let l = sqrt(dx * dx + dy * dy);
            if l == 0.0 {
                continue;
            }
            let (nx, ny) = (-dy / l * h, dx / l * h);
            out.raw_polygon(&[(e.x0 + nx, e.y0 + ny), (e.x1 + nx, e.y1 + ny), (e.x1 - nx, e.y1 - ny), (e.x0 - nx, e.y0 - ny)]);
            // Lato successivo collegato: nello stesso sottotracciato o chiusura verso il primo.
            let next = if i + 1 < self.n && close_pt(self.edges[i + 1].x0, self.edges[i + 1].y0, e.x1, e.y1) {
                Some(i + 1)
            } else if close_pt(self.edges[sub_start].x0, self.edges[sub_start].y0, e.x1, e.y1) {
                Some(sub_start)
            } else {
                None
            };
            if let Some(j) = next {
                let f = self.edges[j];
                let (fx, fy) = (f.x1 - f.x0, f.y1 - f.y0);
                let fl = sqrt(fx * fx + fy * fy);
                if fl > 0.0 {
                    let (mx, my) = (-fy / fl * h, fx / fl * h);
                    out.raw_polygon(&[(e.x1, e.y1), (e.x1 + nx, e.y1 + ny), (e.x1 + mx, e.y1 + my)]);
                    out.raw_polygon(&[(e.x1, e.y1), (e.x1 - nx, e.y1 - ny), (e.x1 - mx, e.y1 - my)]);
                }
            }
            if next != Some(i + 1) {
                sub_start = i + 1;
            }
        }
    }

    /// Poligono in pixel, senza trasformazione, orientato positivo.
    fn raw_polygon(&mut self, pts: &[(f32, f32)]) {
        let (s, ox, oy) = (self.scale, self.ox, self.oy);
        self.scale = 1.0;
        self.ox = 0.0;
        self.oy = 0.0;
        self.polygon(pts, false);
        self.scale = s;
        self.ox = ox;
        self.oy = oy;
    }

    /// Riquadro dei lati in pixel: (x0, y0, x1, y1).
    fn bounds(&self) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for e in &self.edges[..self.n] {
            b.0 = b.0.min(e.x0).min(e.x1);
            b.1 = b.1.min(e.y0).min(e.y1);
            b.2 = b.2.max(e.x0).max(e.x1);
            b.3 = b.3.max(e.y0).max(e.y1);
        }
        b
    }

    /// Riempie il tracciato con il colore `rgb` e opacità `alpha`.
    pub fn fill<S: Surface + ?Sized>(&mut self, s: &mut S, rgb: u32, alpha: u8) {
        self.close();
        if self.n == 0 || alpha == 0 {
            return;
        }
        if s.snap() {
            for e in &mut self.edges[..self.n] {
                (e.x0, e.y0, e.x1, e.y1) = (round(e.x0), round(e.y0), round(e.x1), round(e.y1));
            }
        }
        const MAXW: usize = 4096;
        let (bx0, by0, bx1, by1) = self.bounds();
        let x0 = (floor(bx0) as i32).max(0);
        let x1 = ((bx1 as i32) + 2).min(s.width());
        let y0 = (floor(by0) as i32).max(0);
        let y1 = ((by1 as i32) + 1).min(s.height());
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let w = ((x1 - x0) as usize).min(MAXW - 2);
        let mut acc = [0f32; MAXW];
        for row in y0..y1 {
            let (ry0, ry1) = (row as f32, row as f32 + 1.0);
            acc[..w + 2].iter_mut().for_each(|v| *v = 0.0);
            let mut any = false;
            for e in &self.edges[..self.n] {
                let (dir, ax, ay, bx, by) = if e.y0 < e.y1 { (1.0, e.x0, e.y0, e.x1, e.y1) } else { (-1.0, e.x1, e.y1, e.x0, e.y0) };
                if by <= ry0 || ay >= ry1 || ay == by {
                    continue;
                }
                any = true;
                let ya = ay.max(ry0);
                let yb = by.min(ry1);
                let slope = (bx - ax) / (by - ay);
                let xa = ax + (ya - ay) * slope - x0 as f32;
                let xb = ax + (yb - ay) * slope - x0 as f32;
                accumulate(&mut acc[..w + 2], xa, ya, xb, yb, dir);
            }
            if !any {
                continue;
            }
            let mut sum = 0.0;
            for (i, v) in acc[..w].iter().enumerate() {
                sum += *v;
                let c = sum.abs().min(1.0);
                if c > 0.002 {
                    let a = (c * alpha as f32 + 0.5) as u32;
                    if a > 0 {
                        s.blend(x0 + i as i32, row, rgb, a.min(255) as u8);
                    }
                }
            }
        }
    }
}

/// Aggiunge all'accumulatore il contributo del pezzo di lato (xa,ya)-(xb,yb) dentro una riga.
/// Il lato viene spezzato ai bordi delle colonne; per ogni pezzo l'area a destra è esatta.
fn accumulate(acc: &mut [f32], xa: f32, ya: f32, xb: f32, yb: f32, dir: f32) {
    let n = acc.len() as f32 - 1.0;
    let (xa, xb) = (xa.clamp(0.0, n - 1.0), xb.clamp(0.0, n - 1.0));
    let dy_total = yb - ya;
    let dx = xb - xa;
    let (lo, hi) = if xa < xb { (xa, xb) } else { (xb, xa) };
    let c0 = floor(lo) as usize;
    let c1 = floor(hi) as usize;
    if c0 == c1 {
        let mid = (xa + xb) * 0.5 - c0 as f32;
        let d = dir * dy_total;
        acc[c0] += d * (1.0 - mid);
        acc[c0 + 1] += d * mid;
        return;
    }
    // Pezzi fra i bordi di colonna, da `lo` a `hi`.
    let inv = if dx != 0.0 { dy_total / dx.abs() } else { 0.0 };
    let mut x = lo;
    for c in c0..=c1 {
        let nx = if c == c1 { hi } else { (c + 1) as f32 };
        let dy = (nx - x) * inv;
        let mid = (x + nx) * 0.5 - c as f32;
        let d = dir * dy;
        acc[c] += d * (1.0 - mid);
        acc[c + 1] += d * mid;
        x = nx;
    }
}

#[inline]
fn close_pt(ax: f32, ay: f32, bx: f32, by: f32) -> bool {
    (ax - bx).abs() < 1e-3 && (ay - by).abs() < 1e-3
}

#[inline]
fn round(x: f32) -> f32 {
    floor(x + 0.5)
}

#[inline]
fn floor(x: f32) -> f32 {
    let t = x as i32 as f32;
    if t > x {
        t - 1.0
    } else {
        t
    }
}

#[inline]
fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    sqrt((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1))
}

/// Radice quadrata (Newton), per `no_std`.
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut r = f32::from_bits((x.to_bits() >> 1) + 0x1FBD_1DF5);
    for _ in 0..3 {
        r = 0.5 * (r + x / r);
    }
    r
}

/// Seno e coseno (riduzione in [-π, π] e polinomio): errore < 1e-4, basta per disegnare.
pub fn sin(x: f32) -> f32 {
    use core::f32::consts::{PI, TAU};
    let mut x = x % TAU;
    if x > PI {
        x -= TAU;
    } else if x < -PI {
        x += TAU;
    }
    // Bhaskara migliorato: parabola più correzione.
    let y = 4.0 / PI * x - 4.0 / (PI * PI) * x * x.abs();
    0.225 * (y * y.abs() - y) + y
}

pub fn cos(x: f32) -> f32 {
    sin(x + core::f32::consts::FRAC_PI_2)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Img {
        w: i32,
        h: i32,
        a: Vec<u32>,
    }
    impl Surface for Img {
        fn width(&self) -> i32 {
            self.w
        }
        fn height(&self) -> i32 {
            self.h
        }
        fn blend(&mut self, x: i32, y: i32, _rgb: u32, a: u8) {
            self.a[(y * self.w + x) as usize] += a as u32;
        }
    }

    fn img(w: i32, h: i32) -> Img {
        Img { w, h, a: vec![0; (w * h) as usize] }
    }

    fn coverage(i: &Img) -> f32 {
        i.a.iter().map(|&v| v as f32 / 255.0).sum()
    }

    #[test]
    fn rectangle_area_exact() {
        let mut i = img(20, 20);
        let mut p = Path::new();
        p.polygon(&[(2.5, 3.25), (12.5, 3.25), (12.5, 9.25), (2.5, 9.25)], false);
        p.fill(&mut i, 0, 255);
        assert!((coverage(&i) - 60.0).abs() < 0.2, "{}", coverage(&i));
        assert_eq!(i.a[(5 * 20 + 5) as usize], 255);
    }

    #[test]
    fn triangle_and_circle_area() {
        let mut i = img(40, 40);
        let mut p = Path::new();
        p.polygon(&[(1.0, 1.0), (31.0, 1.0), (1.0, 21.0)], false);
        p.fill(&mut i, 0, 255);
        assert!((coverage(&i) - 300.0).abs() < 1.0, "{}", coverage(&i));
        let mut i = img(40, 40);
        let mut p = Path::new();
        p.circle(20.0, 20.0, 15.0, false);
        p.fill(&mut i, 0, 255);
        let expect = core::f32::consts::PI * 225.0;
        assert!((coverage(&i) - expect).abs() / expect < 0.01, "{}", coverage(&i));
    }

    #[test]
    fn union_and_holes() {
        // Due quadrati sovrapposti con lo stesso verso: unione, nessun pixel oltre 255.
        let mut i = img(30, 30);
        let mut p = Path::new();
        p.polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], false);
        p.polygon(&[(5.0, 5.0), (15.0, 5.0), (15.0, 15.0), (5.0, 15.0)], false);
        p.fill(&mut i, 0, 255);
        assert!(i.a.iter().all(|&v| v <= 255));
        assert!((coverage(&i) - 175.0).abs() < 0.5);
        // Anello: cerchio con buco.
        let mut i = img(30, 30);
        let mut p = Path::new();
        p.circle(15.0, 15.0, 10.0, false);
        p.circle(15.0, 15.0, 5.0, true);
        p.fill(&mut i, 0, 255);
        assert_eq!(i.a[(15 * 30 + 15) as usize], 0);
        let expect = core::f32::consts::PI * 75.0;
        assert!((coverage(&i) - expect).abs() / expect < 0.02);
    }

    #[test]
    fn stroke_of_square() {
        let mut i = img(30, 30);
        let mut p = Path::new();
        p.polygon(&[(5.0, 5.0), (25.0, 5.0), (25.0, 25.0), (5.0, 25.0)], false);
        let mut s = Path::new();
        p.stroke_into(&mut s, 2.0);
        s.fill(&mut i, 0, 255);
        // Cornice larga 2 attorno a un quadrato 20×20: 22² - 18² = 160 (angoli smussati: un po' meno).
        let c = coverage(&i);
        assert!(c > 155.0 && c < 161.0, "{c}");
        assert_eq!(i.a[(15 * 30 + 15) as usize], 0);
        assert!(i.a.iter().all(|&v| v <= 255));
    }

    #[test]
    fn clipping_is_safe() {
        let mut i = img(10, 10);
        let mut p = Path::new();
        p.circle(0.0, 0.0, 30.0, false);
        p.circle(-50.0, 50.0, 3.0, false);
        p.fill(&mut i, 0, 255);
        assert!(i.a.iter().all(|&v| v == 255));
    }

    #[test]
    fn math_helpers() {
        assert!((sqrt(2.0) - core::f32::consts::SQRT_2).abs() < 1e-5);
        for k in -20..20 {
            let x = k as f32 * 0.37;
            assert!((sin(x) - x.sin()).abs() < 2e-3, "{x}");
            assert!((cos(x) - x.cos()).abs() < 2e-3, "{x}");
        }
        assert_eq!(mix(0x000000, 0xFFFFFF, 255), 0xFFFFFF);
        assert_eq!(mix(0x102030, 0x102030, 77), 0x102030);
    }
}
