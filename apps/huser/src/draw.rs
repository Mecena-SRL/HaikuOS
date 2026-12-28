//! Il disegno vero: punti, riempimenti, linee, figure, copie. Colori 0xRRGGBB, com'è in memoria a 32 bit.
//! Chi chiama passa la zona visibile, già dentro la superficie: qui non si scrive mai fuori.
use crate::geom::over;
use crate::raster::{path_mask, Mask, Seg};
use crate::region::{Rect, Region};
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Colore di Windows (0xBBGGRR) ↔ nostro.
pub const fn swap(c: u32) -> u32 {
    (c & 0xFF) << 16 | c & 0xFF00 | c >> 16 & 0xFF
}

#[derive(Clone, Copy)]
pub struct Surf {
    pub px: *mut u8,
    pub w: i32,
    pub h: i32,
    /// Da una riga a quella sotto; negativo se la memoria parte dal basso.
    pub step: isize,
    pub bpp: u32,
    pub pal: *const u32,
    /// Copiando a colori su una bianca e nera, il colore che diventa 1.
    pub key: Option<u32>,
}

impl Surf {
    pub fn rect(&self) -> Rect {
        Rect::size(self.w, self.h)
    }
    unsafe fn row(&self, y: i32) -> *mut u8 {
        self.px.offset(y as isize * self.step)
    }
    /// Quanti colori ha la tavolozza.
    fn colors(&self) -> usize {
        1 << self.bpp.min(8)
    }
    pub unsafe fn get(&self, x: i32, y: i32) -> u32 {
        let (r, x) = (self.row(y), x as usize);
        match self.bpp {
            32 => *(r as *const u32).add(x) & 0xFF_FFFF,
            24 => *r.add(3 * x) as u32 | (*r.add(3 * x + 1) as u32) << 8 | (*r.add(3 * x + 2) as u32) << 16,
            16 => {
                let v = *(r as *const u16).add(x) as u32;
                (v & 31) * 255 / 31 | ((v >> 5 & 31) * 255 / 31) << 8 | ((v >> 10 & 31) * 255 / 31) << 16
            }
            8 => *self.pal.add(*r.add(x) as usize),
            4 => *self.pal.add((*r.add(x / 2) >> (4 - 4 * (x & 1)) & 15) as usize),
            _ => *self.pal.add((*r.add(x / 8) >> (7 - (x & 7)) & 1) as usize),
        }
    }
    /// Il punto com'è in memoria, con la trasparenza se ce l'ha.
    pub unsafe fn raw(&self, x: i32, y: i32) -> u32 {
        if self.bpp == 32 { *(self.row(y) as *const u32).add(x as usize) } else { self.get(x, y) }
    }
    pub unsafe fn set(&self, x: i32, y: i32, c: u32) {
        let (r, x) = (self.row(y), x as usize);
        match self.bpp {
            32 => *(r as *mut u32).add(x) = c,
            24 => (0..3).for_each(|i| *r.add(3 * x + i) = (c >> (8 * i)) as u8),
            16 => *(r as *mut u16).add(x) = (c >> 3 & 31 | (c >> 11 & 31) << 5 | (c >> 19 & 31) << 10) as u16,
            _ => {
                let i = match self.key {
                    Some(k) => (c & 0xFF_FFFF == k) as u8,
                    None => {
                        let far = |p: u32| (0..3).map(|k| ((p >> (8 * k) & 255) as i32 - (c >> (8 * k) & 255) as i32).pow(2)).sum::<i32>();
                        (0..self.colors()).min_by_key(|&i| far(*self.pal.add(i))).unwrap_or(0) as u8
                    }
                };
                match self.bpp {
                    8 => *r.add(x) = i,
                    4 => {
                        let s = 4 - 4 * (x & 1);
                        *r.add(x / 2) = *r.add(x / 2) & !(15 << s) | i << s
                    }
                    _ => {
                        let s = 7 - (x & 7);
                        *r.add(x / 8) = *r.add(x / 8) & !(1 << s) | i << s
                    }
                }
            }
        }
    }
}

/// Con che cosa si riempie.
#[derive(Clone, Default)]
pub enum Ink {
    #[default]
    None,
    Solid(u32),
    /// Righe (`HS_…`), colore, fondo se si vede.
    Hatch(u32, u32, Option<u32>),
    Pattern(Rc<Pattern>),
}

pub struct Pattern {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Ink {
    fn at(&self, x: i32, y: i32) -> Option<u32> {
        match self {
            Ink::None => None,
            Ink::Solid(c) => Some(*c),
            Ink::Hatch(k, c, bg) => {
                let (x, y) = (x & 7, y & 7);
                let on = match k {
                    0 => y == 3,
                    1 => x == 3,
                    2 => x == y,
                    3 => x + y == 7,
                    4 => x == 3 || y == 3,
                    _ => x == y || x + y == 7,
                };
                if on { Some(*c) } else { *bg }
            }
            Ink::Pattern(p) => p.px.get((y.rem_euclid(p.h) * p.w + x.rem_euclid(p.w)) as usize).copied(),
        }
    }
}

/// Operazione di `SetROP2` (1..16): il numero meno uno è la tabella di verità di penna e punto.
fn rop2(op: u8, p: u32, d: u32) -> u32 {
    if op == 13 {
        return p;
    }
    let t = op.wrapping_sub(1);
    let m = |i: u8| if t >> i & 1 != 0 { !0 } else { 0 };
    (m(0) & !p & !d | m(1) & !p & d | m(2) & p & !d | m(3) & p & d) & 0xFF_FFFF
}

/// Operazione di `BitBlt`: tabella di verità di pennello, sorgente e punto.
fn rop3(t: u8, p: u32, s: u32, d: u32) -> u32 {
    let mut o = 0;
    for i in 0..8 {
        if t >> i & 1 != 0 {
            o |= (if i & 4 != 0 { p } else { !p }) & (if i & 2 != 0 { s } else { !s }) & (if i & 1 != 0 { d } else { !d });
        }
    }
    o & 0xFF_FFFF
}

/// Dove si disegna, e come: tutto quello che serve a ogni figura.
pub struct Pen<'a> {
    pub s: Surf,
    /// Zona visibile, in punti della superficie.
    pub clip: &'a Region,
    pub rop: u8,
    /// Origine dei disegni ripetuti.
    pub org: (i32, i32),
    /// In un'immagine a 32 bit si segna anche quanto ogni punto è coperto.
    pub keep: bool,
}

impl Pen<'_> {
    fn pieces(&self, r: Rect) -> impl Iterator<Item = Rect> + '_ {
        self.clip.0.iter().map(move |c| c.and(&r)).filter(|r| !r.empty())
    }

    pub fn fill(&self, r: Rect, ink: &Ink) {
        for r in self.pieces(r) {
            for y in r.t..r.b {
                // SAFETY: `clip` è dentro la superficie.
                unsafe {
                    if let (Ink::Solid(c), 32, 13) = (ink, self.s.bpp, self.rop) {
                        core::slice::from_raw_parts_mut((self.s.row(y) as *mut u32).add(r.l as usize), r.w() as usize).fill(if self.keep { *c | 0xFF00_0000 } else { *c });
                        continue;
                    }
                    for x in r.l..r.r {
                        if let Some(c) = ink.at(x - self.org.0, y - self.org.1) {
                            let c = if self.rop == 13 { c } else { rop2(self.rop, c, self.s.get(x, y)) };
                            self.s.set(x, y, c);
                        }
                    }
                }
            }
        }
    }

    pub fn dot(&self, x: i32, y: i32, c: u32) {
        if self.clip.has(x, y) {
            // SAFETY: come sopra.
            unsafe { self.s.set(x, y, if self.rop == 13 { c } else { rop2(self.rop, c, self.s.get(x, y)) }) }
        }
    }

    /// Una figura sfumata ai bordi; con un'operazione diversa dalla copia i bordi sono netti.
    pub fn mask(&self, m: &Mask, dx: i32, dy: i32, ink: &Ink) {
        let at = Rect::new(m.ox + dx, m.oy + dy, m.ox + dx + m.w, m.oy + dy + m.h);
        for r in self.pieces(at) {
            for y in r.t..r.b {
                let row = &m.a[((y - at.t) * m.w) as usize..][..m.w as usize];
                for x in r.l..r.r {
                    let a = row[(x - at.l) as usize] as u32;
                    if a == 0 {
                        continue;
                    }
                    let Some(c) = ink.at(x - self.org.0, y - self.org.1) else { continue };
                    // SAFETY: come sopra.
                    unsafe {
                        if self.rop == 13 {
                            let d = if a == 255 { 0 } else if self.keep { self.s.raw(x, y) } else { self.s.get(x, y) };
                            self.s.set(x, y, over(d, c | 0xFF00_0000, a) & if self.keep { !0 } else { 0xFF_FFFF });
                        } else if a >= 128 {
                            self.s.set(x, y, rop2(self.rop, c, self.s.get(x, y)));
                        }
                    }
                }
            }
        }
    }

    pub fn path(&self, segs: &[Seg], ink: &Ink) {
        if !matches!(ink, Ink::None) {
            if let Some(m) = path_mask(segs, 1.0, 1.0, 0.0, 0.0) {
                self.mask(&m, 0, 0, ink);
            }
        }
    }

    /// Linea di un punto, senza l'ultimo. `dash`: quanti punti pieni e vuoti, a turno.
    pub fn line(&self, (mut x, mut y): (i32, i32), (x1, y1): (i32, i32), c: u32, dash: &[i32]) {
        if dash.is_empty() && (x == x1 || y == y1) {
            // Le dritte sono rettangoli; andando indietro si tiene il primo punto, non l'ultimo.
            let r = match (x == x1, x1 < x, y1 < y) {
                (true, _, false) => Rect::new(x, y, x + 1, y1),
                (true, _, true) => Rect::new(x, y1 + 1, x + 1, y + 1),
                (_, false, _) => Rect::new(x, y, x1, y + 1),
                (_, true, _) => Rect::new(x1 + 1, y, x + 1, y + 1),
            };
            return self.fill(r, &Ink::Solid(c));
        }
        let (dx, dy) = (x1.saturating_sub(x).saturating_abs().min(1 << 24), -y1.saturating_sub(y).saturating_abs().min(1 << 24));
        let (sx, sy) = ((x1 - x).signum(), (y1 - y).signum());
        let (mut e, mut k) = (dx + dy, 0);
        for _ in 0..dx.max(-dy) {
            let mut n = k % dash.iter().sum::<i32>().max(1);
            if dash.iter().position(|&d| { n -= d; n < 0 }).is_none_or(|i| i % 2 == 0) {
                self.dot(x, y, c);
            }
            k += 1;
            let e2 = 2 * e;
            if e2 >= dy {
                e += dy;
                x += sx;
            }
            if e2 <= dx {
                e += dx;
                y += sy;
            }
        }
    }

    /// Linea larga `w`, con le punte tonde.
    pub fn thick(&self, pts: &[(i32, i32)], closed: bool, w: i32, ink: &Ink) {
        let h = w as f32 / 2.0;
        let off = if w % 2 == 1 { 0.5 } else { 0.0 };
        let last = if closed { pts.len() } else { pts.len().saturating_sub(1) };
        for i in 0..last {
            let f = |p: (i32, i32)| (p.0 as f32 + off, p.1 as f32 + off);
            let (a, b) = (f(pts[i]), f(pts[(i + 1) % pts.len()]));
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let n = libm::sqrtf(dx * dx + dy * dy);
            if n > 0.0 {
                let (nx, ny) = (-dy / n * h, dx / n * h);
                self.path(&[Seg::M(a.0 + nx, a.1 + ny), Seg::L(b.0 + nx, b.1 + ny), Seg::L(b.0 - nx, b.1 - ny), Seg::L(a.0 - nx, a.1 - ny), Seg::Z], ink);
            }
            if w > 2 {
                for p in [a, b] {
                    self.path(&ellipse(p.0 - h, p.1 - h, p.0 + h, p.1 + h), ink);
                }
            }
        }
    }
}

/// Un quarto di cerchio è una curva con questo peso.
const K: f32 = 0.552_284_8;

pub fn ellipse(l: f32, t: f32, r: f32, b: f32) -> Vec<Seg> {
    round(l, t, r, b, (r - l) / 2.0, (b - t) / 2.0)
}

/// Rettangolo con gli angoli tondi, larghi `rx` e alti `ry`.
pub fn round(l: f32, t: f32, r: f32, b: f32, rx: f32, ry: f32) -> Vec<Seg> {
    let (kx, ky) = (rx * (1.0 - K), ry * (1.0 - K));
    Vec::from([
        Seg::M(l + rx, t),
        Seg::L(r - rx, t),
        Seg::C(r - kx, t, r, t + ky, r, t + ry),
        Seg::L(r, b - ry),
        Seg::C(r, b - ky, r - kx, b, r - rx, b),
        Seg::L(l + rx, b),
        Seg::C(l + kx, b, l, b - ky, l, b - ry),
        Seg::L(l, t + ry),
        Seg::C(l, t + ky, l + kx, t, l + rx, t),
        Seg::Z,
    ])
}

pub fn polygon(pts: &[(i32, i32)]) -> Vec<Seg> {
    let mut v: Vec<Seg> = pts.iter().enumerate().map(|(i, p)| if i == 0 { Seg::M(p.0 as f32, p.1 as f32) } else { Seg::L(p.0 as f32, p.1 as f32) }).collect();
    v.push(Seg::Z);
    v
}

/// Che cosa si fa di ogni punto copiato.
pub enum Mix<'a> {
    /// `BitBlt`: operazione, e il pennello se serve.
    Rop(u8, &'a Ink),
    /// Il colore che non si copia.
    Key(u32),
    /// `AlphaBlend`: quanto, e se il punto ha il suo alfa.
    Alpha(u32, bool),
}

/// Copia `sr` di `s` in `dr`, allargando se serve (lati invertiti: specchiata).
pub fn blit(p: &Pen, dr: Rect, s: Surf, sr: Rect, smooth: bool, mix: Mix) {
    let (n, dn) = (dr.norm(), (dr.w(), dr.h()));
    if n.empty() || sr.w() == 0 || sr.h() == 0 {
        return;
    }
    let plain = dn == (sr.w(), sr.h()) && dn.0 > 0 && dn.1 > 0;
    // SAFETY: `clip` è dentro la destinazione, `src` controlla la sorgente.
    unsafe {
        // Stessa memoria: si legge da una copia.
        let keep: Vec<u8>;
        let mut s = s;
        if s.px == p.s.px && !(plain && matches!(mix, Mix::Rop(0xCC, _)) && s.bpp == 32) {
            let low = if s.step < 0 { s.row(s.h - 1) } else { s.px };
            keep = core::slice::from_raw_parts(low, s.step.unsigned_abs() * s.h as usize).to_vec();
            s.px = keep.as_ptr().add(if s.step < 0 { s.step.unsigned_abs() * (s.h - 1) as usize } else { 0 }) as *mut u8;
        }
        let area = s.rect();
        if plain && s.bpp == 32 && p.s.bpp == 32 && matches!(mix, Mix::Rop(0xCC, _)) {
            let (dx, dy) = (sr.l - dr.l, sr.t - dr.t);
            let mut rs: Vec<Rect> = p.pieces(dr).map(|r| r.at(dx, dy).and(&area).at(-dx, -dy)).filter(|r| !r.empty()).collect();
            // Spostando un pezzo di sé stessi conta l'ordine delle righe e dei pezzi.
            rs.sort_unstable_by_key(|r| if dy >= 0 { (r.t, r.l * dx.signum()) } else { (-r.t, r.l) });
            for r in rs {
                for k in 0..r.h() {
                    let y = if dy >= 0 { r.t + k } else { r.b - 1 - k };
                    core::ptr::copy((s.row(y + dy) as *const u32).add((r.l + dx) as usize), (p.s.row(y) as *mut u32).add(r.l as usize), r.w() as usize);
                }
            }
            return;
        }
        let raw = |x: i32, y: i32| if s.bpp == 32 { *(s.row(y) as *const u32).add(x as usize) } else { s.get(x, y) | 0xFF00_0000 };
        for r in p.pieces(n) {
            for y in r.t..r.b {
                let sy = |o: i64| sr.t as i64 + ((y - dr.t) as i64 * 2 + o) * sr.h() as i64 / (2 * dn.1 as i64);
                for x in r.l..r.r {
                    let sx = |o: i64| sr.l as i64 + ((x - dr.l) as i64 * 2 + o) * sr.w() as i64 / (2 * dn.0 as i64);
                    // Il punto in mezzo; rimpicciolendo bene, la media di quelli che cadono lì.
                    let (cx, cy) = (sx(1) as i32, sy(1) as i32);
                    if !area.has(cx, cy) {
                        continue;
                    }
                    let c = if smooth && (sr.w().abs() > dn.0.abs() || sr.h().abs() > dn.1.abs()) {
                        let (x0, x1) = (sx(0).min(sx(2)).max(0) as i32, sx(0).max(sx(2)).min(s.w as i64) as i32);
                        let (y0, y1) = (sy(0).min(sy(2)).max(0) as i32, sy(0).max(sy(2)).min(s.h as i64) as i32);
                        let (mut a, mut k) = ([0u32; 4], 0);
                        for v in y0..y1.max(y0 + 1).min(s.h) {
                            for u in x0..x1.max(x0 + 1).min(s.w) {
                                let c = raw(u, v);
                                (0..4).for_each(|i| a[i] += c >> (8 * i) & 255);
                                k += 1;
                            }
                        }
                        (0..4).fold(0, |o, i| o | a[i] / k.max(1) << (8 * i))
                    } else {
                        raw(cx, cy)
                    };
                    let d = p.s.get(x, y);
                    let out = match &mix {
                        Mix::Rop(0xCC, _) => c,
                        Mix::Rop(t, ink) => rop3(*t, ink.at(x - p.org.0, y - p.org.1).unwrap_or(0), c, d),
                        Mix::Key(k) if c & 0xFF_FFFF == *k => continue,
                        Mix::Key(_) => c,
                        // Il colore è già moltiplicato per il suo alfa.
                        Mix::Alpha(k, own) => {
                            let a = if *own { c >> 24 } else { 255 } * k / 255;
                            let out = (0..3).fold(0, |o, i| o | ((c >> (8 * i) & 255) * k / 255 + (d >> (8 * i) & 255) * (255 - a) / 255).min(255) << (8 * i));
                            // Anche chi riceve può avere il suo alfa.
                            if p.s.bpp == 32 {
                                let q = (p.s.row(y) as *mut u32).add(x as usize);
                                *q = out | (a + (*q >> 24) * (255 - a) / 255) << 24;
                                continue;
                            }
                            out
                        }
                    };
                    p.s.set(x, y, out & 0xFF_FFFF);
                }
            }
        }
    }
}

/// `PatBlt` e i `BitBlt` senza sorgente.
pub fn patblt(p: &Pen, r: Rect, t: u8, ink: &Ink) {
    for r in p.pieces(r.norm()) {
        for (x, y) in (r.t..r.b).flat_map(|y| (r.l..r.r).map(move |x| (x, y))) {
            // SAFETY: `clip` è dentro la superficie.
            unsafe { p.s.set(x, y, rop3(t, ink.at(x - p.org.0, y - p.org.1).unwrap_or(0), 0, p.s.get(x, y))) }
        }
    }
}
