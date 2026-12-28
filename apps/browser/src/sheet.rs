//! Pixel della pagina: fogli ARGB premoltiplicati, ritagli arrotondati, inchiostri, ombre. Nei
//! cicli sui pixel solo interi: il kernel x86 non usa la virgola mobile in hardware.

use alloc::rc::Rc;
use alloc::vec::Vec;
use haiku_gui::layout::Rect;
use web::math::sqrt;
use web::mem::Meter;
use web::raster::{blur_px, lerp, over, scale, Gradient, Mask, Ramp};

pub fn meet(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    Rect::new(x, y, ((a.x + a.w).min(b.x + b.w) - x).max(0), ((a.y + a.h).min(b.y + b.h) - y).max(0))
}

/// Angolo arrotondato visto dal vertice esterno. Di ogni riga: il primo pixel toccato, e dove stanno in `a` le coperture
/// di quelli a metà; dopo è tutto pieno.
pub struct Corner {
    rows: Vec<(i32, u32)>,
    a: Vec<u8>,
}

impl Corner {
    /// Quarto d'ellisse di raggi `rx`, `ry` (px).
    pub fn new(rx: f32, ry: f32) -> Corner {
        let (w, h) = (ceil(rx), ceil(ry));
        let at = |u: i32, v: i32| {
            let (dx, dy) = (rx - u as f32 - 0.5, ry - v as f32 - 0.5);
            if dx <= 0.0 || dy <= 0.0 {
                return 255;
            }
            // Distanza dal bordo dell'ellisse, al primo ordine.
            let (u, v) = (dx / rx, dy / ry);
            let n = sqrt(u * u + v * v).max(1e-6);
            let g = sqrt((u / rx) * (u / rx) + (v / ry) * (v / ry)).max(1e-6) / n;
            (((1.0 - n) / g + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        };
        let (mut rows, mut a, mut lo) = (Vec::with_capacity(h as usize + 1), Vec::new(), w);
        for v in 0..h {
            // La copertura cresce verso l'interno: il primo pixel toccato non sta mai più in là di quello della riga prima.
            while lo > 0 && at(lo - 1, v) > 0 {
                lo -= 1;
            }
            rows.push((lo, a.len() as u32));
            a.extend((lo..w).map(|u| at(u, v)).take_while(|a| *a < 255));
        }
        rows.push((0, a.len() as u32));
        Corner { rows, a }
    }

    fn row(&self, v: i32) -> Option<(i32, &[u8])> {
        let v = usize::try_from(v).ok()?;
        let ((from, a), end) = (self.rows[v.min(self.rows.len() - 1)], self.rows.get(v + 1)?.1);
        Some((from, &self.a[a as usize..end as usize]))
    }

    /// Copertura del pixel `u` della riga `v`.
    fn at(&self, u: i32, v: i32) -> u32 {
        self.row(v).map_or(255, |(from, a)| if u < from { 0 } else { a.get((u - from) as usize).map_or(255, |a| *a as u32) })
    }

    /// Quanti pixel della riga `v` sono vuoti, e quanti non sono pieni.
    fn wide(&self, v: i32) -> (i32, i32) {
        self.row(v).map_or((0, 0), |(from, a)| (from, from + a.len() as i32))
    }
}

pub fn ceil(v: f32) -> i32 {
    let v = v.clamp(-5e8, 5e8);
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
            if let Some(c) = c {
                k = k.min(c.at(u, v));
            }
        }
        k
    }

    /// A sinistra e a destra della riga `y`: quanti pixel sono vuoti, e quanti toccano un angolo.
    fn ends(&self, y: i32) -> [(i32, i32); 2] {
        let (t, b) = (y - self.r.y, self.r.y + self.r.h - 1 - y);
        let w = |i: usize, v: i32| self.c[i].as_ref().filter(|_| v >= 0).map_or((0, 0), |c| c.wide(v));
        [(w(0, t), w(3, b)), (w(1, t), w(2, b))].map(|(t, b)| (t.0.max(b.0), t.1.max(b.1)))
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

    /// Dove comincia e dove finisce, nella riga `y` fra `a` e `b`, il tratto che nessun angolo tocca; e quanti ritagli ci sono.
    fn clear(&self, y: i32, a: i32, b: i32) -> (i32, i32, usize) {
        let (from, to, n) = self.rounds().fold((a, b, 0), |(p, q, n), s| {
            let [(_, l), (_, r)] = s.ends(y);
            (p.max(s.r.x + l), q.min(s.r.x + s.r.w - r), n + 1)
        });
        let from = from.clamp(a, b);
        (from, to.clamp(from, b), n)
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

/// Dove si disegna: `r` è il riquadro del dispositivo coperto da `px`, `m` quanto si può ancora spendere.
pub struct Sheet<'a> {
    pub px: &'a mut [u32],
    pub stride: i32,
    pub r: Rect,
    pub m: &'a Meter,
}

impl Sheet<'_> {
    fn at(&self, x: i32, y: i32) -> usize {
        ((y - self.r.y) * self.stride + x - self.r.x) as usize
    }

    /// Mette in conto le righe di `r` e i suoi pixel, che costano `each` in più degli altri.
    pub fn dear(&self, r: Rect, each: usize) -> bool {
        self.m.spend(r.h as usize * (r.w as usize * each + 64))
    }

    /// Posa sulla riga `y`, da `a` a `b` escluso, il colore di `f(x)`.
    pub fn span(&mut self, cut: &Cut, y: i32, a: i32, b: i32, mut f: impl FnMut(i32) -> u32) {
        let (a, b) = (a.max(cut.r.x), b.min(cut.r.x + cut.r.w));
        if a >= b || y < cut.r.y || y >= cut.r.y + cut.r.h {
            return;
        }
        let (p, q, n) = cut.clear(y, a, b);
        if !self.m.spend((b - a) as usize + ((b - a - q + p) as usize + 1) * n * 8 + 16) {
            return;
        }
        let i = self.at(a, y);
        let (left, row) = self.px[i..i + (b - a) as usize].split_at_mut((p - a) as usize);
        let (row, right) = row.split_at_mut((q - p) as usize);
        for (x, row, round) in [(a, left, true), (p, row, false), (q, right, true)] {
            if round {
                (x..).zip(row).for_each(|(x, d)| *d = over(*d, scale(f(x), cut.at(x, y))));
            } else {
                (x..).zip(row).for_each(|(x, d)| *d = over(*d, f(x)));
            }
        }
    }

    /// Come `span` dove `f` calcola le coperture, e costa di più.
    fn edge(&mut self, cut: &Cut, y: i32, a: i32, b: i32, f: impl FnMut(i32) -> u32) {
        let n = b.min(cut.r.x + cut.r.w) - a.max(cut.r.x);
        if n > 0 && self.m.spend(n as usize * 12) {
            self.span(cut, y, a, b, f);
        }
    }

    /// Come `span` coi pixel di `row`, da `x` in poi.
    fn copy(&mut self, cut: &Cut, y: i32, x: i32, row: &[u32]) {
        let end = x + row.len() as i32;
        let (mut p, mut q, n) = cut.clear(y, x, end);
        let flat = &row[(p - x) as usize..(q - x) as usize];
        if flat.iter().fold(!0, |a, p| a & p) >> 24 < 255 {
            (p, q) = (end, end);
        }
        self.span(cut, y, x, p, |v| row[(v - x) as usize]);
        if p < q && self.m.spend((q - p) as usize + n * 8) {
            let i = self.at(p, y);
            self.px[i..i + flat.len()].copy_from_slice(flat);
        }
        self.span(cut, y, q, end, |v| row[(v - x) as usize]);
    }

    /// Come `span` con un colore solo.
    fn flat(&mut self, cut: &Cut, y: i32, a: i32, b: i32, c: u32) {
        let (a, b) = (a.max(cut.r.x), b.min(cut.r.x + cut.r.w));
        if c >> 24 == 0 || a >= b || y < cut.r.y || y >= cut.r.y + cut.r.h {
            return;
        }
        let (p, q, n) = if c >> 24 == 255 { cut.clear(y, a, b) } else { (b, b, 0) };
        self.span(cut, y, a, p, |_| c);
        if self.m.spend((q - p) as usize / 4 + n * 8 + 4) {
            let i = self.at(p, y);
            self.px[i..i + (q - p) as usize].fill(c);
        }
        self.span(cut, y, q, b, |_| c);
    }

    pub fn rect(&mut self, cut: &Cut, r: Rect, c: u32) {
        for y in r.y.max(cut.r.y)..(r.y + r.h).min(cut.r.y + cut.r.h) {
            self.flat(cut, y, r.x, r.x + r.w, c);
        }
    }

    pub fn fill(&mut self, cut: &Cut, s: &Shape, ink: &Ink) {
        // Un colore calcolato costa più di uno pronto.
        let each = match ink {
            Ink::Flat(_) => 0,
            Ink::Image(t) if (t.tile.w, t.tile.h) == (t.w, t.h) => 2,
            Ink::Image(_) => 16,
            Ink::Grad(_) => 4,
        };
        if !self.dear(meet(s.r, cut.r), each) {
            return;
        }
        for y in s.r.y.max(cut.r.y)..(s.r.y + s.r.h).min(cut.r.y + cut.r.h) {
            let [(o, l), (p, r)] = s.ends(y);
            let (a, b) = (s.r.x + o, s.r.x + s.r.w - p);
            let m = (s.r.x + l).min(b);
            let n = (s.r.x + s.r.w - r).max(m);
            let edge = |x: i32| scale(ink.at(x, y), s.at(x, y));
            self.edge(cut, y, a, m, edge);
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
            self.edge(cut, y, n, b, edge);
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
        if !self.dear(meet(o, cut.r), 0) {
            return;
        }
        for y in o.y.max(cut.r.y)..(o.y + o.h).min(cut.r.y + cut.r.h) {
            let (t, b) = (y - o.y, o.y + o.h - 1 - y);
            // Fascia di pixel che può toccare un angolo, da fuori o da dentro.
            let ([l, r], [il, ir]) = (out.ends(y), inn.ends(y));
            let (wl, wr) = (l.1.max(w[3] + il.1), r.1.max(w[1] + ir.1));
            let px = |x: i32| {
                let k = out.at(x, y) * (255 - inn.at(x, y)) / 255;
                if k == 0 {
                    return 0;
                }
                scale(if same { first } else { mitre(o, w, &side, x, y) }, k)
            };
            let z = o.x + o.w - r.0;
            let m = (o.x + wl).min(z);
            let n = (o.x + o.w - wr).max(m);
            self.edge(cut, y, o.x + l.0, m, px);
            // In mezzo c'è solo il lato alto o quello basso.
            let s = if t < w[0] { Some(0) } else if b < w[2] { Some(2) } else { None };
            match s {
                Some(s) if side[s].dash == 0 => self.flat(cut, y, m, n, side[s].c),
                Some(_) => self.edge(cut, y, m, n, px),
                None => {}
            }
            self.edge(cut, y, n, z, px);
        }
    }

    /// Ombra di `s`: netta, o sfocata come `m` (nove pezzi: gli angoli restano, il centro si ripete); fuori da `hole`, o
    /// dentro e in negativo se `inset`.
    pub fn shadow(&mut self, cut: &Cut, m: Option<&Soft>, s: &Shape, c: u32, inset: bool, hole: &Shape) {
        let (r, (w, h, pad)) = (s.r, m.map_or((s.r.w, s.r.h, 0), |m| (m.w << m.k, m.h << m.k, m.pad << m.k)));
        let area = if inset { hole.r } else { Rect::new(r.x - pad, r.y - pad, r.w + 2 * pad, r.h + 2 * pad) };
        if !self.dear(meet(area, cut.r), 6) {
            return;
        }
        let (dx, dy) = (r.w + 2 * pad - w, r.h + 2 * pad - h);
        let fold = |v: i32, n: i32, extra: i32| if v * 2 < n { v } else { (v - extra).max(n / 2) };
        for y in area.y.max(cut.r.y)..(area.y + area.h).min(cut.r.y + cut.r.h) {
            let v = fold(y - r.y + pad, h, dy);
            let soft = |x: i32| m.map_or_else(|| s.at(x, y), |m| m.at(fold(x - r.x + pad, w, dx), v));
            if inset {
                self.span(cut, y, area.x, area.x + area.w, |x| scale(c, (255 - soft(x)) * hole.at(x, y) / 255));
            } else {
                // Sotto il riquadro pieno l'ombra non si vede: si salta il tratto coperto.
                let [(_, l), (_, e)] = hole.ends(y);
                let inside = y >= hole.r.y && y < hole.r.y + hole.r.h;
                let (a, b) = if inside { (hole.r.x + l, hole.r.x + hole.r.w - e) } else { (area.x + area.w, area.x + area.w) };
                let draw = |x: i32| scale(c, soft(x) * (255 - hole.at(x, y)) / 255);
                self.span(cut, y, area.x, a.min(area.x + area.w), draw);
                self.span(cut, y, b.max(a).max(area.x), area.x + area.w, draw);
            }
        }
    }
}

/// Colore del bordo nel pixel: il lato a cui appartiene, sfumato sulla diagonale fra due lati.
fn mitre(o: Rect, w: [i32; 4], side: &[Side; 4], x: i32, y: i32) -> u32 {
    let (l, t) = (x - o.x, y - o.y);
    let (r, b) = (o.w - 1 - l, o.h - 1 - t);
    // Lato orizzontale e verticale più vicini e distanza (doppia, dal centro del pixel) da ognuno.
    let long = |a: i32, b: i32| a as i64 * b as i64;
    let (hs, v) = if long(2 * t + 1, (w[2] + w[0]).max(1)) <= long(2 * o.h, w[0].max(1)) && (t <= b || w[2] == 0) { (0, 2 * t + 1) } else { (2, 2 * b + 1) };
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
    let len = ((long(wh, wh) + long(wv, wv)) as u64 * 64).isqrt().max(1) as i64;
    let k = ((long(u, wh) - long(v, wv)) * 4 * 255 / len + 128).clamp(0, 255) as u32;
    match k {
        0 => c(vs),
        255 => c(hs),
        _ => lerp(c(vs), c(hs), k + (k >> 7)),
    }
}

/// Copertura del tratto di un lato largo `w` nel punto `at` di `len`, a `across`/2 px dal bordo esterno.
fn stroke(dash: u8, w: i32, at: i32, len: i32, across: i32) -> u32 {
    let [w, at, len, across] = [w, at, len, across].map(i64::from);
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
            let (dx, dy) = (p - w * 128, across * 128 - w * 128);
            let d = ((dx * dx + dy * dy) as u64).isqrt() as i64;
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

/// Ombra sfocata di un riquadro, con `pad` px di alone per lato. Quelle larghe sono in piccolo: `k` dimezzamenti.
pub struct Soft {
    w: i32,
    h: i32,
    pad: i32,
    k: u32,
    pub a: Vec<u8>,
}

impl Soft {
    /// `s` con l'angolo nell'origine, sfocato di `blur` px (deviazione `blur / 2`), tutto già in piccolo di `k`; `None` se
    /// non c'è memoria.
    pub fn new(s: &Shape, blur: f32, k: u32, m: &Meter) -> Option<Soft> {
        let pad = ceil(blur * 1.5);
        let (w, h) = (s.r.w + 2 * pad, s.r.h + 2 * pad);
        let n = (w * h) as usize;
        if !m.limit.room(n * 5) || !m.spend(n * 24) {
            return None;
        }
        let mut px: Vec<u32> = (0..w * h).map(|i| s.at(i % w - pad, i / w - pad) << 24).collect();
        blur_px(&mut px, w as usize, h as usize, (blur / 2.0, blur / 2.0));
        Some(Soft { w, h, pad, k, a: px.iter().map(|p| (p >> 24) as u8).collect() })
    }

    /// Copertura nel punto (`u`, `v`) della misura vera: se è in piccolo si legge fra i quattro vicini.
    fn at(&self, u: i32, v: i32) -> u32 {
        let get = |x: i32, y: i32| if (0..self.w).contains(&x) && (0..self.h).contains(&y) { self.a[(y * self.w + x) as usize] as u32 } else { 0 };
        if self.k == 0 {
            return get(u, v);
        }
        let near = |x: i32| {
            let x = (((2 * x + 1) as i64) << 7 >> self.k) as i32 - 128;
            (x >> 8, (x & 255) as u32)
        };
        let ((x, fx), (y, fy)) = (near(u), near(v));
        let row = |y: i32| get(x, y) * (256 - fx) + get(x + 1, y) * fx;
        (row(y) * (256 - fy) + row(y + 1) * fy + 32768) >> 16
    }
}
