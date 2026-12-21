//! Pixel della pagina: fogli ARGB premoltiplicati, ritagli arrotondati, inchiostri, sfocatura e
//! ridimensionamento. Nei cicli sui pixel solo interi: il kernel x86 non usa la virgola mobile
//! in hardware.

use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use haiku_gui::layout::Rect;
use web::css::values::Color;
use web::image::svg::sqrt;
use web::layout::Gradient;
use web::raster::Mask;

pub fn meet(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(x, y, ((a.x + a.w).min(b.x + b.w) - x).max(0), ((a.y + a.h).min(b.y + b.h) - y).max(0))
}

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

    fn at(&self, x: i32, y: i32) -> u32 {
        self.rounds().fold(255, |k, s| k.min(s.at(x, y)))
    }
}

/// Sfumatura pronta: tavola dei colori e posizione in 1/65536 di voce.
pub struct Grad {
    lut: Vec<u32>,
    wrap: bool,
    tile: Option<(Rect, (bool, bool))>,
    /// Punto da cui si contano `x` e `y`.
    o: (i32, i32),
    how: Along,
}

enum Along {
    Line { t: i64, x: i64, y: i64 },
    /// Centro e passi in 1/1024 di raggio, poi voci per 1/1024 di raggio e prima voce.
    Ring { c: (i64, i64), x: i64, y: i64, k: i64, t: i64 },
    /// Conica: angolo per pixel, dalla formula del layout (px della pagina = a + b·pixel).
    Turn { g: Gradient, a: (f32, f32), b: f32, k: f32, t: f32 },
}

impl Grad {
    /// `g` nel riquadro `r` del dispositivo: un punto `X` del dispositivo è `(X - o) / z` nella pagina.
    pub fn new(g: &Gradient, r: Rect, z: f32, o: (f32, f32)) -> Grad {
        let page = |x: f32, y: f32| ((x - o.0) / z, (y - o.1) / z);
        let (first, last) = (g.stops.first().map_or(0.0, |s| s.0), g.stops.last().map_or(1.0, |s| s.0));
        let len = (last - first).max(1e-4);
        // Una voce ogni pixel della linea, entro limiti ragionevoli.
        let px = match g.kind {
            0 => {
                let (dx, dy) = (g.b.0 - g.a.0, g.b.1 - g.a.1);
                sqrt(dx * dx + dy * dy)
            }
            1 => g.b.0.max(g.b.1),
            _ => 720.0,
        } * z * len;
        let n = px.clamp(64.0, 2048.0) as usize;
        let mut lut = Vec::with_capacity(n);
        let mut s = 0;
        let ch = |c: Color| [c.r as f32 * c.a as f32 / 255.0, c.g as f32 * c.a as f32 / 255.0, c.b as f32 * c.a as f32 / 255.0, c.a as f32];
        for i in 0..n {
            let t = first + (i as f32 + 0.5) / n as f32 * len;
            while s + 1 < g.stops.len() && g.stops[s + 1].0 <= t {
                s += 1;
            }
            let (a, b) = (g.stops[s], g.stops[(s + 1).min(g.stops.len() - 1)]);
            let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
            let (p, q) = (ch(a.1), ch(b.1));
            let v = |i: usize| (p[i] + (q[i] - p[i]) * k + 0.5) as u32;
            lut.push(v(3) << 24 | v(0) << 16 | v(1) << 8 | v(2));
        }
        let fix = n as f32 / len * 65536.0;
        let tile = g.tile.map(|(t, rep)| {
            let edge = |v: f32, o: f32| crate::rnd(v * z + o);
            let (x, y) = (edge(t.x, o.0), edge(t.y, o.1));
            (Rect::new(x, y, crate::rnd(t.w * z).max(1), crate::rnd(t.h * z).max(1)), rep)
        });
        let base = tile.map_or((r.x, r.y), |t| (t.0.x, t.0.y));
        let p = page(base.0 as f32 + 0.5, base.1 as f32 + 0.5);
        let at = |x: f32, y: f32| g.pos(p.0 + x / z, p.1 + y / z);
        let how = match g.kind {
            0 => {
                let t = at(0.0, 0.0);
                let step = |v: f32| ((v - t) / 256.0 * fix) as i64;
                Along::Line { t: ((t - first) * fix) as i64, x: step(at(256.0, 0.0)), y: step(at(0.0, 256.0)) }
            }
            1 => {
                let (rx, ry) = (1024.0 / g.b.0.max(1e-3), 1024.0 / g.b.1.max(1e-3));
                // I passi stanno in 1/256 in più: raggi grandi, pixel piccoli.
                let c = (((p.0 - g.a.0) * rx * 256.0) as i64, ((p.1 - g.a.1) * ry * 256.0) as i64);
                Along::Ring { c, x: (rx / z * 256.0) as i64, y: (ry / z * 256.0) as i64, k: (fix / 1024.0) as i64, t: (-first * fix) as i64 }
            }
            _ => Along::Turn { g: g.clone(), a: p, b: 1.0 / z, k: fix, t: first },
        };
        Grad { lut, wrap: g.repeat, tile, o: base, how }
    }

    fn at(&self, mut x: i32, mut y: i32) -> u32 {
        if let Some((t, rep)) = self.tile {
            let fold = |v: i32, a: i32, n: i32, rep: bool| if rep { Some(a + (v - a).rem_euclid(n)) } else { Some(v).filter(|v| (a..a + n).contains(v)) };
            let (Some(u), Some(v)) = (fold(x, t.x, t.w, rep.0), fold(y, t.y, t.h, rep.1)) else { return 0 };
            (x, y) = (u, v);
        }
        let (x, y) = ((x - self.o.0) as i64, (y - self.o.1) as i64);
        let i = match &self.how {
            Along::Line { t, x: dx, y: dy } => t + x * dx + y * dy,
            Along::Ring { c, x: dx, y: dy, k, t } => {
                let (u, v) = ((c.0 + x * dx) >> 8, (c.1 + y * dy) >> 8);
                t + ((u * u + v * v) as u64).isqrt() as i64 * k
            }
            Along::Turn { g, a, b, k, t } => ((g.pos(a.0 + x as f32 * b, a.1 + y as f32 * b) - t) * k) as i64,
        } >> 16;
        let n = self.lut.len() as i64;
        self.lut[if self.wrap { i.rem_euclid(n) } else { i.clamp(0, n - 1) } as usize]
    }

    /// Colore di tutta la riga `y`, se non cambia.
    fn row(&self, y: i32) -> Option<u32> {
        matches!(self.how, Along::Line { x: 0, .. }).then(|| self.tile.is_none().then(|| self.at(self.o.0, y))).flatten()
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
                Ink::Image(t) => self.span(cut, y, m, n, |x| t.at(x, y)),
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
        blur_px(&mut px, w as usize, h as usize, blur / 2.0);
        Soft { w, h, pad, a: px.iter().map(|p| (p >> 24) as u8).collect() }
    }
}

/// Sfocatura quasi gaussiana di deviazione `sigma`: tre medie mobili per righe e per colonne.
pub fn blur_px(px: &mut [u32], w: usize, h: usize, sigma: f32) {
    let d = (sigma * 1.88 + 0.5) as usize;
    if d < 2 || w == 0 || h == 0 {
        return;
    }
    let half = d / 2;
    let passes = if d % 2 == 1 { [(half, half); 3] } else { [(half, half - 1), (half - 1, half), (half, half)] };
    let mut tmp = vec![0u32; w.max(h)];
    for (lines, len, next, step) in [(h, w, w, 1), (w, h, 1, w)] {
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
