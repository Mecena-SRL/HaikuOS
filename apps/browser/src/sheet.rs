//! Pixel della pagina: fogli ARGB premoltiplicati, ritagli arrotondati, inchiostri, ombre. Nei
//! cicli sui pixel solo interi: il kernel x86 non usa la virgola mobile in hardware.

use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use haiku_gui::layout::Rect;
use web::math::sqrt;
use web::raster::{blur_px, lerp, over, scale, Gradient, Mask, Ramp};

pub fn meet(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(x, y, ((a.x + a.w).min(b.x + b.w) - x).max(0), ((a.y + a.h).min(b.y + b.h) - y).max(0))
}

/// Copertura di un angolo arrotondato, pixel per pixel dal vertice esterno.
pub struct Corner {
    w: i32,
    h: i32,
    a: Vec<u8>,
}

impl Corner {
    /// Quarto d'ellisse di raggi `rx`, `ry` (px).
    pub fn new(rx: f32, ry: f32) -> Corner {
        let (w, h) = (ceil(rx), ceil(ry));
        let mut a = vec![255; (w * h) as usize];
        for (i, a) in a.iter_mut().enumerate() {
            let (dx, dy) = (rx - (i as i32 % w) as f32 - 0.5, ry - (i as i32 / w) as f32 - 0.5);
            if dx > 0.0 && dy > 0.0 {
                // Distanza dal bordo dell'ellisse, al primo ordine.
                let (u, v) = (dx / rx, dy / ry);
                let n = sqrt(u * u + v * v).max(1e-6);
                let g = sqrt((u / rx) * (u / rx) + (v / ry) * (v / ry)).max(1e-6) / n;
                *a = (((1.0 - n) / g + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
        Corner { w, h, a }
    }
}

pub fn ceil(v: f32) -> i32 {
    let i = v as i32;
    if (i as f32) < v { i + 1 } else { i }
}

/// Riquadro con gli angoli (alto sinistra, alto destra, basso destra, basso sinistra).
#[derive(Clone)]
pub struct Shape {
    pub r: Rect,
    pub c: [Option<Rc<Corner>>; 4],
}

impl Shape {
    pub fn plain(r: Rect) -> Shape {
        Shape { r, c: [None, None, None, None] }
    }

    pub fn square(&self) -> bool {
        self.c.iter().all(|c| c.is_none())
    }

    /// Copertura del pixel (0..=255).
    pub fn at(&self, x: i32, y: i32) -> u32 {
        let (l, t) = (x - self.r.x, y - self.r.y);
        let (r, b) = (self.r.w - 1 - l, self.r.h - 1 - t);
        if l < 0 || t < 0 || r < 0 || b < 0 {
            return 0;
        }
        let mut k = 255;
        for (c, (u, v)) in self.c.iter().zip([(l, t), (r, t), (r, b), (l, b)]) {
            if let Some(c) = c.as_ref().filter(|c| u < c.w && v < c.h) {
                k = k.min(c.a[(v * c.w + u) as usize] as u32);
            }
        }
        k
    }

    /// Pixel a sinistra e a destra della riga `y` che toccano un angolo.
    fn ends(&self, y: i32) -> (i32, i32) {
        let (t, b) = (y - self.r.y, self.r.y + self.r.h - 1 - y);
        let w = |i: usize, v: i32| self.c[i].as_ref().filter(|c| v < c.h).map_or(0, |c| c.w);
        (w(0, t).max(w(3, b)), w(1, t).max(w(2, b)))
    }
}

/// Ritaglio di un gruppo: riquadro e, se servono, gli angoli dei ritagli aperti.
#[derive(Clone, Copy)]
pub struct Cut<'c> {
    pub r: Rect,
    pub round: Option<&'c Round<'c>>,
}

pub struct Round<'c> {
    pub shape: Shape,
    pub up: Option<&'c Round<'c>>,
}

impl Cut<'_> {
    fn rounds(&self) -> impl Iterator<Item = &Shape> {
        core::iter::successors(self.round, |r| r.up).map(|r| &r.shape)
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        self.rounds().fold(255, |k, s| k.min(s.at(x, y)))
    }
}

/// Sfumatura pronta per il dispositivo, tutta intera o a mattonelle.
pub struct Grad {
    ramp: Ramp,
    tile: Option<(Rect, (bool, bool))>,
    /// Punto da cui si contano `x` e `y`.
    o: (i32, i32),
}

impl Grad {
    /// `g`, in px della pagina, nel riquadro `r` del dispositivo; un punto della pagina cade in
    /// `z` per il punto, più `o`. `tile`: mattonella nel dispositivo e ripetizione.
    pub fn new(g: &Gradient, r: Rect, z: f32, o: (f32, f32), tile: Option<(Rect, (bool, bool))>) -> Option<Grad> {
        let base = tile.map_or((r.x, r.y), |t| (t.0.x, t.0.y));
        let ramp = g.ramp(&[z, 0.0, 0.0, z, o.0 - base.0 as f32, o.1 - base.1 as f32])?;
        Some(Grad { ramp, tile, o: base })
    }

    fn at(&self, mut x: i32, mut y: i32) -> u32 {
        if let Some((t, rep)) = self.tile {
            let fold = |v: i32, a: i32, n: i32, rep: bool| if rep { Some(a + (v - a).rem_euclid(n)) } else { Some(v).filter(|v| (a..a + n).contains(v)) };
            let (Some(u), Some(v)) = (fold(x, t.x, t.w, rep.0), fold(y, t.y, t.h, rep.1)) else { return 0 };
            (x, y) = (u, v);
        }
        self.ramp.at(x - self.o.0, y - self.o.1)
    }

    /// Colore di tutta la riga `y`, se non cambia.
    fn row(&self, y: i32) -> Option<u32> {
        if self.tile.is_some() { None } else { self.ramp.row(y - self.o.1) }
    }
}

/// Immagine premoltiplicata di `w`×`h` pixel posata sulla mattonella `tile`.
#[derive(Clone)]
pub struct Tiled {
    pub px: Rc<Vec<u32>>,
    pub w: i32,
    pub h: i32,
    pub tile: Rect,
    pub repeat: (bool, bool),
}

impl Tiled {
    fn at(&self, x: i32, y: i32) -> u32 {
        let t = self.tile;
        let pick = |v: i32, len: i32, n: i32, rep: bool| {
            let v = if rep && !(0..len).contains(&v) { v.rem_euclid(len) } else { v };
            (0..len).contains(&v).then(|| if len == n { v } else { (v as i64 * n as i64 / len as i64) as i32 })
        };
        match (pick(x - t.x, t.w, self.w, self.repeat.0), pick(y - t.y, t.h, self.h, self.repeat.1)) {
            (Some(u), Some(v)) => self.px[(v * self.w + u) as usize],
            _ => 0,
        }
    }

    /// I pixel da `a` a `b` escluso della riga `y`, se sono già nella misura giusta.
    fn row(&self, y: i32, a: i32, b: i32) -> Option<&[u32]> {
        let t = self.tile;
        let fits = (t.w, t.h) == (self.w, self.h) && a >= t.x && a < b && b <= t.x + t.w && (t.y..t.y + t.h).contains(&y);
        let i = fits.then(|| ((y - t.y) * self.w + a - t.x) as usize)?;
        self.px.get(i..i + (b - a) as usize)
    }
}

/// Con che cosa si riempie.
pub enum Ink {
    Flat(u32),
    Grad(Grad),
    Image(Tiled),
}

impl Ink {
    pub fn at(&self, x: i32, y: i32) -> u32 {
        match self {
            Ink::Flat(c) => *c,
            Ink::Grad(g) => g.at(x, y),
            Ink::Image(t) => t.at(x, y),
        }
    }
}

/// Lato di un bordo: colore, tratto (0 pieno, 1 tratteggiato, 2 a punti, 3 doppio).
#[derive(Clone, Copy, PartialEq)]
pub struct Side {
    pub c: u32,
    pub dash: u8,
}

/// Dove si disegna: `r` è il riquadro del dispositivo coperto da `px`.
pub struct Sheet<'a> {
    pub px: &'a mut [u32],
    pub stride: i32,
    pub r: Rect,
}

impl Sheet<'_> {
    /// Posa sulla riga `y`, da `a` a `b` escluso, il colore di `f(x)`.
    pub fn span(&mut self, cut: &Cut, y: i32, a: i32, b: i32, mut f: impl FnMut(i32) -> u32) {
        let (a, b) = (a.max(cut.r.x), b.min(cut.r.x + cut.r.w));
        if a >= b || y < cut.r.y || y >= cut.r.y + cut.r.h {
            return;
        }
        let i = ((y - self.r.y) * self.stride + a - self.r.x) as usize;
        let row = &mut self.px[i..i + (b - a) as usize];
        if cut.rounds().any(|s| s.ends(y) != (0, 0)) {
            for (x, d) in (a..b).zip(row) {
                *d = over(*d, scale(f(x), cut.at(x, y)));
            }
        } else {
            for (x, d) in (a..b).zip(row) {
                *d = over(*d, f(x));
            }
        }
    }

    /// Come `span` coi pixel di `row`, da `x` in poi.
    fn copy(&mut self, cut: &Cut, y: i32, x: i32, row: &[u32]) {
        let i = ((y - self.r.y) * self.stride + x - self.r.x) as usize;
        if !cut.rounds().any(|s| s.ends(y) != (0, 0)) && row.iter().fold(!0, |a, p| a & p) >> 24 == 255 {
            self.px[i..i + row.len()].copy_from_slice(row);
        } else {
            self.span(cut, y, x, x + row.len() as i32, |v| row[(v - x) as usize]);
        }
    }

    /// Come `span` con un colore solo.
    fn flat(&mut self, cut: &Cut, y: i32, a: i32, b: i32, c: u32) {
        if c >> 24 < 255 || cut.round.is_some() {
            if c >> 24 > 0 {
                self.span(cut, y, a, b, |_| c);
            }
            return;
        }
        let (a, b) = (a.max(cut.r.x), b.min(cut.r.x + cut.r.w));
        if a < b && y >= cut.r.y && y < cut.r.y + cut.r.h {
            let i = ((y - self.r.y) * self.stride + a - self.r.x) as usize;
            self.px[i..i + (b - a) as usize].fill(c);
        }
    }

    pub fn rect(&mut self, cut: &Cut, r: Rect, c: u32) {
        for y in r.y.max(cut.r.y)..(r.y + r.h).min(cut.r.y + cut.r.h) {
            self.flat(cut, y, r.x, r.x + r.w, c);
        }
    }

    pub fn fill(&mut self, cut: &Cut, s: &Shape, ink: &Ink) {
        for y in s.r.y.max(cut.r.y)..(s.r.y + s.r.h).min(cut.r.y + cut.r.h) {
            let (l, r) = s.ends(y);
            let (a, b) = (s.r.x, s.r.x + s.r.w);
            let m = (a + l).min(b);
            let n = (b - r).max(m);
            let edge = |x: i32| scale(ink.at(x, y), s.at(x, y));
            self.span(cut, y, a, m, edge);
            match ink {
                Ink::Flat(c) => self.flat(cut, y, m, n, *c),
                Ink::Grad(g) => match g.row(y) {
                    Some(c) => self.flat(cut, y, m, n, c),
                    None => self.span(cut, y, m, n, |x| g.at(x, y)),
                },
                Ink::Image(t) => match t.row(y, m.max(cut.r.x), n.min(cut.r.x + cut.r.w)) {
                    Some(row) => self.copy(cut, y, m.max(cut.r.x), row),
                    None => self.span(cut, y, m, n, |x| t.at(x, y)),
                },
            }
            self.span(cut, y, n, b, edge);
        }
    }

    /// Maschera (glifi, segni) con l'angolo in `(x0, y0)`.
    pub fn stamp(&mut self, cut: &Cut, m: &Mask, x0: i32, y0: i32, ink: &Ink) {
        if m.w <= 0 {
            return;
        }
        for (y, row) in (y0..).zip(m.a.chunks(m.w as usize)) {
            self.span(cut, y, x0, x0 + m.w, |x| match row[(x - x0) as usize] {
                0 => 0,
                a => scale(ink.at(x, y), a as u32),
            });
        }
    }

    /// Bordo fra `out` e `inn`; lati in alto, a destra, in basso, a sinistra.
    pub fn border(&mut self, cut: &Cut, out: &Shape, inn: &Shape, side: [Side; 4]) {
        let (o, i) = (out.r, inn.r);
        let w = [i.y - o.y, o.x + o.w - i.x - i.w, o.y + o.h - i.y - i.h, i.x - o.x];
        let first = (0..4).find(|&k| w[k] > 0).map_or(0, |k| side[k].c);
        let same = side.iter().zip(w).all(|(s, w)| w == 0 || *s == Side { c: first, dash: 0 });
        // Fascia di pixel che può toccare un angolo.
        let (wl, wr) = (w[3].max(out.wide(0)).max(out.wide(3)), w[1].max(out.wide(1)).max(out.wide(2)));
        for y in o.y.max(cut.r.y)..(o.y + o.h).min(cut.r.y + cut.r.h) {
            let (t, b) = (y - o.y, o.y + o.h - 1 - y);
            let px = |x: i32| {
                let k = out.at(x, y) * (255 - inn.at(x, y)) / 255;
                if k == 0 {
                    return 0;
                }
                scale(if same { first } else { mitre(o, w, &side, x, y) }, k)
            };
            let (a, z) = (o.x, o.x + o.w);
            let m = (a + wl).min(z);
            let n = (z - wr).max(m);
            self.span(cut, y, a, m, px);
            // In mezzo c'è solo il lato alto o quello basso.
            let s = if t < w[0] { Some(0) } else if b < w[2] { Some(2) } else { None };
            match s {
                Some(s) if side[s].dash == 0 => self.flat(cut, y, m, n, side[s].c),
                Some(_) => self.span(cut, y, m, n, px),
                None => {}
            }
            self.span(cut, y, n, z, px);
        }
    }

    /// Ombra già sfocata `m`, allargata a `r` (nove pezzi: gli angoli restano, il centro si ripete);
    /// fuori da `cut_out`, o dentro e in negativo se `inset`.
    pub fn shadow(&mut self, cut: &Cut, m: &Soft, r: Rect, c: u32, inset: bool, hole: &Shape) {
        let area = if inset { hole.r } else { Rect::new(r.x - m.pad, r.y - m.pad, r.w + 2 * m.pad, r.h + 2 * m.pad) };
        let (dx, dy) = (r.w + 2 * m.pad - m.w, r.h + 2 * m.pad - m.h);
        let fold = |v: i32, n: i32, extra: i32| if v * 2 < n { v } else { (v - extra).max(n / 2) };
        for y in area.y.max(cut.r.y)..(area.y + area.h).min(cut.r.y + cut.r.h) {
            let v = fold(y - r.y + m.pad, m.h, dy);
            let row = if (0..m.h).contains(&v) { Some(&m.a[(v * m.w) as usize..((v + 1) * m.w) as usize]) } else { None };
            let soft = |x: i32| {
                let u = fold(x - r.x + m.pad, m.w, dx);
                row.filter(|_| (0..m.w).contains(&u)).map_or(0, |r| r[u as usize] as u32)
            };
            if inset {
                self.span(cut, y, area.x, area.x + area.w, |x| scale(c, (255 - soft(x)) * hole.at(x, y) / 255));
            } else {
                // Sotto il riquadro pieno l'ombra non si vede: si salta il tratto coperto.
                let (l, e) = hole.ends(y);
                let inside = y >= hole.r.y && y < hole.r.y + hole.r.h;
                let (a, b) = if inside { (hole.r.x + l, hole.r.x + hole.r.w - e) } else { (area.x + area.w, area.x + area.w) };
                let draw = |x: i32| scale(c, soft(x) * (255 - hole.at(x, y)) / 255);
                self.span(cut, y, area.x, a.min(area.x + area.w), draw);
                self.span(cut, y, b.max(a).max(area.x), area.x + area.w, draw);
            }
        }
    }
}

impl Shape {
    fn wide(&self, i: usize) -> i32 {
        self.c[i].as_ref().map_or(0, |c| c.w)
    }
}

/// Colore del bordo nel pixel: il lato a cui appartiene, sfumato sulla diagonale fra due lati.
fn mitre(o: Rect, w: [i32; 4], side: &[Side; 4], x: i32, y: i32) -> u32 {
    let (l, t) = (x - o.x, y - o.y);
    let (r, b) = (o.w - 1 - l, o.h - 1 - t);
    // Lato orizzontale e verticale più vicini e distanza (doppia, dal centro del pixel) da ognuno.
    let (hs, v) = if (2 * t + 1) * (w[2] + w[0]).max(1) <= (2 * o.h) * w[0].max(1) && (t <= b || w[2] == 0) { (0, 2 * t + 1) } else { (2, 2 * b + 1) };
    let (vs, u) = if l <= r && w[3] > 0 || w[1] == 0 { (3, 2 * l + 1) } else { (1, 2 * r + 1) };
    let (wh, wv) = (w[hs], w[vs]);
    let c = |s: usize| {
        let along = if s % 2 == 0 { (l, o.w) } else { (t, o.h) };
        let across = if s == hs { v } else { u };
        scale(side[s].c, stroke(side[s].dash, w[s], along.0, along.1, across))
    };
    if wv == 0 {
        return c(hs);
    }
    if wh == 0 {
        return c(vs);
    }
    // Distanza dalla retta che va dal vertice esterno a quello interno.
    let len = ((wh * wh + wv * wv) as u32 * 64).isqrt().max(1) as i32;
    let k = ((u * wh - v * wv) * 4 * 255 / len + 128).clamp(0, 255) as u32;
    match k {
        0 => c(vs),
        255 => c(hs),
        _ => lerp(c(vs), c(hs), k + (k >> 7)),
    }
}

/// Copertura del tratto di un lato largo `w` nel punto `at` di `len`, a `across`/2 px dal bordo esterno.
fn stroke(dash: u8, w: i32, at: i32, len: i32, across: i32) -> u32 {
    match dash {
        1 | 2 => {
            let on = if dash == 2 { w } else { 2 * w.max(2) };
            // Numero intero di tratti: si comincia e si finisce col pieno.
            let n = ((len + on / 2 + w) / (on + w.max(1))).max(1);
            let period = if n > 1 { (len - on) * 256 / (n - 1) } else { len * 512 };
            let p = (at * 256 + 128) % period.max(1);
            if dash == 1 || w < 3 {
                return ((on * 256 - p) + 128).clamp(0, 255) as u32;
            }
            // Punto tondo: distanza dal centro in 1/256 di px.
            let (dx, dy) = ((p - w * 128) as i64, (across * 128 - w * 128) as i64);
            let d = ((dx * dx + dy * dy) as u64).isqrt() as i32;
            (w * 128 - d + 128).clamp(0, 255) as u32
        }
        3 if w >= 3 => {
            let line = (w + 1) / 3;
            let v = across / 2;
            if v < line || v >= w - line { 255 } else { 0 }
        }
        _ => 255,
    }
}

/// Ombra sfocata di un riquadro piccolo, con `pad` px di alone per lato.
pub struct Soft {
    pub w: i32,
    pub h: i32,
    pub pad: i32,
    pub a: Vec<u8>,
}

impl Soft {
    /// `s` con l'angolo nell'origine, sfocato di `blur` px (deviazione `blur / 2`).
    pub fn new(s: &Shape, blur: f32) -> Soft {
        let pad = ceil(blur * 1.5);
        let (w, h) = (s.r.w + 2 * pad, s.r.h + 2 * pad);
        let mut px: Vec<u32> = (0..w * h).map(|i| s.at(i % w - pad, i / w - pad) << 24).collect();
        blur_px(&mut px, w as usize, h as usize, (blur / 2.0, blur / 2.0));
        Soft { w, h, pad, a: px.iter().map(|p| (p >> 24) as u8).collect() }
    }
}

