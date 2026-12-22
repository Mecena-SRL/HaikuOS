//! Rettangoli e colori. Colori in 0xAARRGGBB, alfa non premoltiplicato.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub const fn r(&self) -> i32 {
        self.x + self.w
    }
    pub const fn b(&self) -> i32 {
        self.y + self.h
    }
    pub const fn cx(&self) -> i32 {
        self.x + self.w / 2
    }
    pub const fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.r() && y < self.b()
    }
    pub fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2 * d).max(0), (self.h - 2 * d).max(0))
    }
    pub fn inset_xy(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, (self.w - 2 * dx).max(0), (self.h - 2 * dy).max(0))
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.r().min(o.r());
        let y1 = self.b().min(o.b());
        Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        Rect::new(x0, y0, self.r().max(o.r()) - x0, self.b().max(o.b()) - y0)
    }
    /// Quel che resta togliendo `o`: sopra, sotto, a sinistra e a destra (anche vuoti).
    pub fn meno(&self, o: &Rect) -> [Rect; 4] {
        let o = self.intersect(o);
        if o.is_empty() {
            return [*self, o, o, o];
        }
        let da = |x, y, r, b| Rect::new(x, y, r - x, b - y);
        [da(self.x, self.y, self.r(), o.y), da(self.x, o.b(), self.r(), self.b()), da(self.x, o.y, o.x, o.b()), da(o.r(), o.y, self.r(), o.b())]
    }
    /// Taglia `n` punti dal lato sinistro: (parte tagliata, resto).
    pub fn split_left(&self, n: i32) -> (Rect, Rect) {
        let n = n.min(self.w);
        (Rect::new(self.x, self.y, n, self.h), Rect::new(self.x + n, self.y, self.w - n, self.h))
    }
    pub fn split_top(&self, n: i32) -> (Rect, Rect) {
        let n = n.min(self.h);
        (Rect::new(self.x, self.y, self.w, n), Rect::new(self.x, self.y + n, self.w, self.h - n))
    }
    pub fn split_bottom(&self, n: i32) -> (Rect, Rect) {
        let n = n.min(self.h);
        (Rect::new(self.x, self.b() - n, self.w, n), Rect::new(self.x, self.y, self.w, self.h - n))
    }
    pub fn split_right(&self, n: i32) -> (Rect, Rect) {
        let n = n.min(self.w);
        (Rect::new(self.r() - n, self.y, n, self.h), Rect::new(self.x, self.y, self.w - n, self.h))
    }
    /// Interpolazione lineare tra due rettangoli, `t` in 0..=1024.
    pub fn lerp(&self, o: &Rect, t: i32) -> Rect {
        let l = |a: i32, b: i32| a + (b - a) * t / 1024;
        Rect::new(l(self.x, o.x), l(self.y, o.y), l(self.w, o.w), l(self.h, o.h))
    }
    pub fn centered(&self, w: i32, h: i32) -> Rect {
        Rect::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }
}

pub type Color = u32;

pub const fn rgb(c: u32) -> Color {
    0xFF00_0000 | (c & 0xFF_FFFF)
}
pub const fn rgba(c: u32, a: u8) -> Color {
    ((a as u32) << 24) | (c & 0xFF_FFFF)
}
pub const fn alpha(c: Color) -> u32 {
    c >> 24
}
/// Moltiplica l'alfa di `c` per `a` / 255.
pub const fn fade(c: Color, a: u32) -> Color {
    (((c >> 24) * a / 255) << 24) | (c & 0xFF_FFFF)
}
/// Miscela `a` e `b`, `t` 0..=255 verso `b`, per difetto: due canali per volta.
pub const fn mix(a: Color, b: Color, t: u32) -> Color {
    // `v / 255` è `(v + 1 + v / 256) / 256`, fino a 255·255.
    const fn due(a: u32, b: u32, t: u32) -> u32 {
        let v = (a & 0xFF_00FF) * (255 - t) + (b & 0xFF_00FF) * t;
        (v + 0x1_0001 + (v >> 8 & 0xFF_00FF)) >> 8 & 0xFF_00FF
    }
    due(a, b, t) | due(a >> 8, b >> 8, t) << 8
}

/// Un'alfa (0..=255) in parti su 256: il niente è 0 e il tutto è 256.
#[inline(always)]
pub const fn parti(a: u32) -> u32 {
    a + (a >> 7)
}

/// `v` / 255 al più vicino, fino a 255·255.
#[inline(always)]
pub const fn su255(v: u32) -> u32 {
    (v + 128 + (v + 128 >> 8)) >> 8
}

/// Da `a` verso `b` di `t` parti su 256, un canale per volta.
#[inline(always)]
pub const fn verso(a: u32, b: u32, t: u32) -> u32 {
    let u = 256 - t;
    let rb = ((a & 0xFF_00FF) * u + (b & 0xFF_00FF) * t + 0x80_0080) >> 8 & 0xFF_00FF;
    let ag = ((a >> 8 & 0xFF_00FF) * u + (b >> 8 & 0xFF_00FF) * t + 0x80_0080) & 0xFF00_FF00;
    rb | ag
}

/// `src`, con la sua alfa per `cov` / 255, sopra il pixel opaco `dst`.
#[inline(always)]
pub const fn over(dst: u32, src: Color, cov: u32) -> u32 {
    verso(dst, src | 0xFF00_0000, parti(su255((src >> 24) * cov)))
}

/// Aggiunge numeri a un'impronta a 64 bit.
#[inline]
pub fn trita(h: u64, v: &[i32]) -> u64 {
    v.iter().fold(h, |h, &x| (h.rotate_left(23) ^ x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

/// Luminanza approssimata 0..=255.
pub const fn luma(c: Color) -> u32 {
    (((c >> 16) & 255) * 54 + ((c >> 8) & 255) * 183 + (c & 255) * 19) >> 8
}

/// Radice quadrata intera, per difetto.
#[inline]
pub fn isqrt(v: u32) -> u32 {
    v.isqrt()
}

/// Radice quadrata per f32 senza libm (Newton, sufficiente per la grafica).
pub fn sqrtf(v: f32) -> f32 {
    if v <= 0.0 {
        return 0.0;
    }
    let mut x = if v > 1.0 { v / 2.0 } else { 1.0 };
    for _ in 0..12 {
        x = 0.5 * (x + v / x);
    }
    x
}

pub fn floorf(v: f32) -> f32 {
    let i = v as i32 as f32;
    if i > v {
        i - 1.0
    } else {
        i
    }
}

pub fn ceilf(v: f32) -> f32 {
    let i = v as i32 as f32;
    if i < v {
        i + 1.0
    } else {
        i
    }
}

/// Seno approssimato (parabola corretta), angolo in giri * 1024 (0..1024 = un giro). Ritorna ×1024.
pub fn sin1024(turn: i32) -> i32 {
    let t = turn.rem_euclid(1024);
    let (t, sign) = if t >= 512 { (t - 512, -1) } else { (t, 1) };
    // Bhaskara: 4x(180-x) / (40500 - x(180-x)) con x in gradi.
    let x = t * 180 / 512;
    let p = x * (180 - x);
    sign * (4 * p * 1024) / (40500 - p)
}

pub fn cos1024(turn: i32) -> i32 {
    sin1024(turn + 256)
}

pub fn sinf(turn: f32) -> f32 {
    // turn in giri
    sin1024((turn * 1024.0) as i32) as f32 / 1024.0
}
