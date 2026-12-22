//! Dalla scena ai pixel premoltiplicati, a qualunque misura.

use super::path::{stroke, Path, Poly, P};
use super::{bounds, fx, turned, Group, Ink, Motion, Node, Paint, Run, Svg, Text};
use crate::image::Pic;
use crate::font::Glyph;
use crate::math::{atan2, ceil, floor, hypot, sincos};
use crate::raster::{blend, invert, mul, over, premul, resize, scale, scale_of, Ramp, Raster, Sampler, ID, M};
use alloc::vec;
use alloc::vec::Vec;

/// Foglio largo `w` e alto `h`.
struct Sheet {
    px: Vec<u32>,
    w: i32,
    h: i32,
}

impl Sheet {
    fn new(w: i32, h: i32) -> Sheet {
        Sheet { px: vec![0; (w.max(0) * h.max(0)) as usize], w, h }
    }

    fn row(&mut self, y: i32) -> &mut [u32] {
        &mut self.px[(y * self.w) as usize..((y + 1) * self.w) as usize]
    }
}

/// Inchiostro pronto per un foglio.
enum Fill<'a> {
    Flat(u32),
    Ramp(Ramp),
    Tile(Sampler<'a>, u32),
}

struct Draw {
    t: f32,
}

impl Svg {
    /// Pixel del riquadro largo `w` e alto `h` con l'angolo in `at`, del disegno grande `size` px.
    pub fn paint(&self, size: (f32, f32), at: (i32, i32), w: i32, h: i32, t: f32) -> Vec<u32> {
        let mut s = Sheet::new(w, h);
        let m = mul(&[1.0, 0.0, 0.0, 1.0, -at.0 as f32, -at.1 as f32], &self.view.place(size.0, size.1));
        Draw { t }.nodes(&mut s, &m, &self.kids);
        s.px
    }

    /// Riquadro occupato dal disegno grande `size` px, anche fuori dal suo.
    pub fn extent(&self, size: (f32, f32)) -> [f32; 4] {
        let r = [0.0, 0.0, size.0, size.1];
        reach(&self.kids, &self.view.place(size.0, size.1)).map_or(r, |b| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])])
    }
}

/// Copertura (0..=255) delle forme di un ritaglio viste da `m`, su un foglio `w`×`h`; `None` se lo
/// coprono tutto.
pub fn cover(clip: &[Node], m: &M, w: i32, h: i32) -> Option<Vec<u8>> {
    if let [Node::Shape(s)] = clip {
        if s.path.as_rect(&mul(m, &s.m)).is_some_and(|r| r[0] <= 0.02 && r[1] <= 0.02 && r[2] >= w as f32 - 0.02 && r[3] >= h as f32 - 0.02) {
            return None;
        }
    }
    let mut s = Sheet::new(w, h);
    Draw { t: 0.0 }.nodes(&mut s, m, clip);
    Some(s.px.iter().map(|p| (p >> 24) as u8).collect())
}

/// Riquadro toccato dai pezzi visti da `m`, coi tratti e i filtri.
fn reach(nodes: &[Node], m: &M) -> Option<[f32; 4]> {
    let mut out: Option<[f32; 4]> = None;
    for n in nodes {
        let b = match n {
            Node::Shape(s) => {
                let d = mul(m, &s.m);
                let r = if s.ink.stroke == Paint::None { 0.0 } else { s.ink.pen.width * if s.ink.pen.join == 0 { s.ink.pen.miter.min(4.0) } else { 1.0 } * if s.ink.fixed { 1.0 } else { scale_of(&d) } };
                s.path.bounds(&d).map(|b| grown(b, r))
            }
            // Dove porta un movimento non si sa: tutto il foglio.
            Node::Group(g) if g.anim.is_some() => Some([-1e6, -1e6, 1e6, 1e6]),
            Node::Group(g) => reach_group(g, m),
            Node::Text(t) => bounds(core::slice::from_ref(n), m).map(|b| grown(b, t.runs.iter().fold(0.0, |a, r| r.size.max(a)) * scale_of(&mul(m, &t.m)) / 2.0)),
            n => bounds(core::slice::from_ref(n), m),
        };
        out = super::join(out, b);
    }
    out
}

fn reach_group(g: &Group, m: &M) -> Option<[f32; 4]> {
    let b = match &g.fx {
        Some(f) => turned(f.area, &mul(m, &f.m)),
        None => grown(reach(&g.kids, m)?, g.filter.as_ref().map_or(0.0, fx::spread) * scale_of(&mul(m, &g.m))),
    };
    match g.clip.as_ref().map(|c| bounds(c, m)) {
        Some(c) => c.map(|c| [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])]).filter(|b| b[0] < b[2] && b[1] < b[3]),
        None => Some(b),
    }
}

fn grown(b: [f32; 4], r: f32) -> [f32; 4] {
    [b[0] - r, b[1] - r, b[2] + r, b[3] + r]
}

/// Pixel interi che contengono `b`, dentro un foglio `w`×`h`.
fn pixels(b: [f32; 4], w: i32, h: i32) -> Option<[i32; 4]> {
    let lim = |v: f32| v.clamp(-1e6, 1e6);
    let r = [(floor(lim(b[0])) as i32).max(0), (floor(lim(b[1])) as i32).max(0), (ceil(lim(b[2])) as i32).min(w), (ceil(lim(b[3])) as i32).min(h)];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

fn moved(m: &M, x: i32, y: i32) -> M {
    [m[0], m[1], m[2], m[3], m[4] - x as f32, m[5] - y as f32]
}

impl Draw {
    fn nodes(&self, s: &mut Sheet, m: &M, nodes: &[Node]) {
        for n in nodes {
            match n {
                Node::Shape(k) => self.shape(s, &mul(m, &k.m), &k.path, &k.ink),
                Node::Text(t) => self.text(s, &mul(m, &t.m), t),
                Node::Image { m: im, size, pic } => self.image(s, &mul(m, im), *size, pic),
                Node::Group(g) => self.group(s, m, g),
            }
        }
    }

    /// Forma vista da `m`: riempimento e tratto.
    fn shape(&self, s: &mut Sheet, m: &M, path: &Path, ink: &Ink) {
        let line = |s: &mut Sheet| {
            if ink.stroke == Paint::None {
                return;
            }
            if ink.fixed {
                // Spessore in pixel, qualunque sia l'ingrandimento.
                self.pour(s, &ID, &stroke(&path.seen(m), &ink.pen, 1.0), false, &ink.stroke, m);
            } else {
                self.pour(s, m, &stroke(path, &ink.pen, scale_of(m)), false, &ink.stroke, m);
            }
        };
        if ink.stroke_first {
            line(s);
        }
        self.pour(s, m, path, ink.even, &ink.fill, m);
        if !ink.stroke_first {
            line(s);
        }
    }

    /// Riempie il contorno visto da `m` con un inchiostro che sta nello spazio visto da `um`.
    fn pour(&self, s: &mut Sheet, m: &M, path: &Path, even: bool, paint: &Paint, um: &M) {
        let tile;
        if *paint == Paint::None {
            return;
        }
        let Some([x0, y0, x1, y1]) = path.bounds(m).and_then(|b| pixels(b, s.w, s.h)) else { return };
        let fill = match paint {
            Paint::None => return,
            Paint::Flat(c) => Fill::Flat(premul(*c)),
            Paint::Gradient(g) => match g.ramp(um) {
                Some(r) => Fill::Ramp(r),
                None => Fill::Flat(premul(g.stops[g.stops.len() - 1].1)),
            },
            Paint::Pattern(p) => {
                // La mattonella si disegna alla sua misura sullo schermo e poi si ripete.
                let pm = mul(um, &p.m);
                let side = |v: f32, a: f32, b: f32| (ceil(v * hypot(a, b) - 0.01).clamp(1.0, 2048.0)) as i32;
                let (w, h) = (side(p.size.0, pm[0], pm[1]), side(p.size.1, pm[2], pm[3]));
                let (kx, ky) = (w as f32 / p.size.0, h as f32 / p.size.1);
                let mut t = Sheet::new(w, h);
                self.nodes(&mut t, &[kx, 0.0, 0.0, ky, 0.0, 0.0], &p.kids);
                tile = t.px;
                let Some(sampler) = Sampler::new(&tile, w as usize, &mul(&pm, &[1.0 / kx, 0.0, 0.0, 1.0 / ky, 0.0, 0.0]), true) else { return };
                Fill::Tile(sampler, (p.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32)
            }
        };
        let (w, h) = (x1 - x0, y1 - y0);
        let mut r = Raster::new(w as usize, h as usize);
        path.pour(&mut r, &moved(m, x0, y0));
        let mask = if even { r.mask_evenodd(x0, y0) } else { r.mask(x0, y0) };
        for (y, a) in (y0..).zip(mask.a.chunks(w as usize)) {
            let row = &mut s.row(y)[x0 as usize..x1 as usize];
            match &fill {
                Fill::Flat(c) => row.iter_mut().zip(a).filter(|(_, a)| **a > 0).for_each(|(d, a)| *d = over(*d, scale(*c, *a as u32))),
                Fill::Ramp(g) => (x0..).zip(row.iter_mut().zip(a)).filter(|(_, (_, a))| **a > 0).for_each(|(x, (d, a))| *d = over(*d, scale(g.at(x, y), *a as u32))),
                Fill::Tile(t, k) => (x0..).zip(row.iter_mut().zip(a)).filter(|(_, (_, a))| **a > 0).for_each(|(x, (d, a))| *d = over(*d, scale(t.at(x, y), *a as u32 * k / 255))),
            }
        }
    }

    fn image(&self, s: &mut Sheet, m: &M, size: (f32, f32), pic: &Pic) {
        let Some([x0, y0, x1, y1]) = pixels(turned([0.0, 0.0, size.0, size.1], m), s.w, s.h) else { return };
        // Prima alla misura giusta, poi al suo posto: così rimpicciolendo non si perdono pixel.
        let (w, h) = ((size.0 * hypot(m[0], m[1]) + 0.5).clamp(1.0, 4096.0) as i32, (size.1 * hypot(m[2], m[3]) + 0.5).clamp(1.0, 4096.0) as i32);
        let px = match pic {
            Pic::Pixels(i) => {
                let px: Vec<u32> = i.pixels.iter().map(|p| scale(p | 0xff00_0000, p >> 24)).collect();
                if (i.width as i32, i.height as i32) == (w, h) { px } else { resize(&px, i.width as usize, w as usize, h as usize) }
            }
            Pic::Vector(v) => v.paint((w as f32, h as f32), (0, 0), w, h, self.t),
            Pic::Film(f) => f.image(w as u32, h as u32).px,
        };
        let Some(p) = Sampler::new(&px, w as usize, &mul(m, &[size.0 / w as f32, 0.0, 0.0, size.1 / h as f32, 0.0, 0.0]), false) else { return };
        for y in y0..y1 {
            (x0..x1).zip(&mut s.row(y)[x0 as usize..]).for_each(|(x, d)| *d = over(*d, p.at(x, y)));
        }
    }

    fn group(&self, s: &mut Sheet, m: &M, g: &Group) {
        let mut m = *m;
        let mut opacity = g.opacity;
        if let Some(a) = &g.anim {
            let (o, t) = pose(a, self.t);
            (opacity, m) = (o, mul(&m, &t));
        }
        let op = (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        let k = scale_of(&mul(&m, &g.m));
        let more = g.filter.as_ref().map_or(0.0, fx::spread).max(g.fx.as_ref().map_or(0.0, |f| f.spread())) * k;
        let Some(b) = reach_group(g, &m).filter(|_| op > 0) else { return };
        let pad = ceil(more).min(512.0) as i32;
        // Il margine serve alle sfocature: anche ciò che sta appena fuori dal foglio si spande dentro.
        let Some(r) = pixels([b[0] + pad as f32, b[1] + pad as f32, b[2] + pad as f32, b[3] + pad as f32], s.w + 2 * pad, s.h + 2 * pad) else { return };
        let (x0, y0) = (r[0] - pad, r[1] - pad);
        let mut t = Sheet::new(r[2] - r[0], r[3] - r[1]);
        let tm = moved(&m, x0, y0);
        self.nodes(&mut t, &tm, &g.kids);
        if let Some(f) = &g.fx {
            f.run(&mut t.px, t.w as usize, &tm);
        }
        if let Some(f) = &g.filter {
            fx::css(f, &mut t.px, t.w as usize, k);
        }
        if let Some(c) = g.clip.as_ref().and_then(|c| cover(c, &tm, t.w, t.h)) {
            t.px.iter_mut().zip(c).for_each(|(p, a)| *p = scale(*p, a as u32));
        }
        if let Some((n, alpha)) = &g.mask {
            let mut k = Sheet::new(t.w, t.h);
            self.nodes(&mut k, &tm, n);
            t.px.iter_mut().zip(&k.px).for_each(|(p, c)| {
                // La luminosità, già moltiplicata per l'alfa.
                let v = if *alpha { c >> 24 } else { ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8 };
                *p = scale(*p, v);
            });
        }
        for y in y0.max(0)..(y0 + t.h).min(s.h) {
            let (a, b) = (x0.max(0), (x0 + t.w).min(s.w));
            let from = ((y - y0) * t.w + a - x0) as usize;
            let row = &t.px[from..from + (b - a) as usize];
            s.row(y)[a as usize..b as usize].iter_mut().zip(row).for_each(|(d, p)| *d = blend(g.blend, *d, scale(*p, op)));
        }
    }

    // --- Testo -------------------------------------------------------------------------------------

    fn text(&self, s: &mut Sheet, m: &M, t: &Text) {
        struct Sign<'r> {
            g: Glyph,
            run: &'r Run,
            x: f32,
            y: f32,
            adv: f32,
            turn: f32,
        }
        let mut signs: Vec<Sign> = Vec::new();
        // Pezzi che si allineano insieme: cominciano a ogni posizione assoluta.
        let mut chunks: Vec<(usize, f32, u8)> = Vec::new();
        let (mut x, mut y) = (0.0, 0.0);
        let mut line = Vec::new();
        for r in &t.runs {
            // Con posizioni o giri lettera per lettera ogni lettera è a sé; altrimenti il pezzo intero.
            let split = !r.turn.is_empty() || [&r.x, &r.y, &r.dx, &r.dy].iter().any(|v| v.len() > 1);
            let ends = r.text.char_indices().map(|c| c.0).skip(1).filter(|_| split).chain([r.text.len()]);
            let mut from = 0;
            for (i, to) in ends.enumerate() {
                let at = |v: &[f32]| v.get(i).copied();
                if at(&r.x).is_some() || at(&r.y).is_some() || signs.is_empty() || (i == 0 && r.along.is_some()) {
                    x = at(&r.x).unwrap_or(if i == 0 && r.along.is_some() { 0.0 } else { x });
                    y = at(&r.y).unwrap_or(y);
                    chunks.push((signs.len(), x, r.anchor));
                }
                x += at(&r.dx).unwrap_or(0.0);
                y += at(&r.dy).unwrap_or(0.0);
                line.clear();
                r.face.shape(&r.text[from..to], r.gap.0 != 0.0, &mut line);
                from = to;
                let k = r.size / 65536.0;
                for g in &line {
                    let adv = g.adv as f32 * k + if g.mark { 0.0 } else { r.gap.0 } + if g.space { r.gap.1 } else { 0.0 };
                    signs.push(Sign { g: *g, run: r, x: x + g.dx as f32 * k, y: y - g.dy as f32 * k, adv, turn: at(&r.turn).or(r.turn.last().copied()).unwrap_or(0.0) });
                    x += adv;
                }
            }
        }
        let mut wide = 1.0;
        if let (Some((len, letters)), Some(first)) = (t.length, signs.first().map(|s| s.x)) {
            // `textLength`: si stira tutto, o si allargano solo gli spazi fra le lettere.
            let own = x - first;
            if letters && own > 0.0 {
                wide = len / own;
                signs.iter_mut().for_each(|s| (s.x, s.adv) = (first + (s.x - first) * wide, s.adv * wide));
            } else if signs.len() > 1 {
                let more = (len - own) / (signs.len() - 1) as f32;
                signs.iter_mut().enumerate().for_each(|(i, s)| s.x += more * i as f32);
            }
        }
        for (i, &(from, start, anchor)) in chunks.iter().enumerate() {
            let to = chunks.get(i + 1).map_or(signs.len(), |c| c.0);
            let Some(last) = signs[from..to].last() else { continue };
            let back = (last.x + last.adv - start) * anchor as f32 / 2.0;
            signs[from..to].iter_mut().for_each(|s| s.x -= back);
        }
        for g in &signs {
            let r = g.run;
            let (asc, desc, _) = r.face.line;
            // Dove cade la linea di base rispetto al punto chiesto.
            let base = r.size * match r.base {
                1 => 0.26,
                2 => (asc - desc) / 2.0,
                3 => asc * 0.8,
                4 => asc,
                5 => -desc,
                _ => 0.0,
            };
            let (mut at, mut turn) = ((g.x, g.y + base), g.turn.to_radians());
            if let Some((p, start, part)) = &r.along {
                let lines = p.flatten(scale_of(m).max(1.0));
                let whole: f32 = lines.iter().map(|l| l.len()).sum();
                let mid = g.x + g.adv / 2.0 + if *part { start * whole } else { *start };
                let Some((q, a)) = along(&lines, mid) else { continue };
                let (sn, cs) = sincos(a);
                (at, turn) = ((q.0 - cs * g.adv / 2.0 - sn * (g.y + base), q.1 - sn * g.adv / 2.0 + cs * (g.y + base)), a);
            }
            let (sn, cs) = sincos(turn);
            let k = r.size;
            let gm = mul(m, &[cs * k * wide, sn * k * wide, -sn * k, cs * k, at.0, at.1]);
            // Un'emoji ha i suoi colori, strato per strato.
            if let Some(l) = r.face.layers(&g.g) {
                for (g, c) in l {
                    let ink = c.map_or(r.ink.fill.clone(), Paint::Flat);
                    self.pour(s, &gm, &r.face.outline(&g), false, &ink, m);
                }
                continue;
            }
            let p = r.face.outline(&g.g);
            if !p.0.is_empty() {
                if r.ink.stroke == Paint::None {
                    self.pour(s, &gm, &p, false, &r.ink.fill, m);
                } else {
                    // Il tratto è in unità del testo, il contorno in em.
                    let there = p.seen(&mul(&invert(m).unwrap_or(ID), &gm));
                    self.shape(s, m, &there, &Ink { even: false, ..r.ink.clone() });
                }
            }
            if r.under {
                let t = r.size / 16.0;
                self.pour(s, m, &super::path::rect(at.0, at.1 + r.size * 0.1, g.adv, t, 0.0, 0.0), false, &r.ink.fill, m);
            }
        }
    }
}

/// Punto e direzione a distanza `d` dall'inizio di una linea; `None` fuori.
fn along(lines: &[Poly], mut d: f32) -> Option<(P, f32)> {
    if d < 0.0 {
        return None;
    }
    for l in lines {
        for (a, b) in l.sides() {
            let len = hypot(b.0 - a.0, b.1 - a.1);
            if d <= len && len > 0.0 {
                let k = d / len;
                return Some(((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k), atan2(b.1 - a.1, b.0 - a.0)));
            }
            d -= len;
        }
    }
    None
}

/// Opacità e spostamento di un gruppo animato al tempo `t`.
fn pose(a: &Motion, t: f32) -> (f32, M) {
    let (op, dx, dy) = a.spec.at(t).unwrap_or(a.spec.base);
    let (rot, sc) = a.spec.spin_at(t).unwrap_or((0.0, 1.0));
    let (sn, cs) = sincos(rot.to_radians());
    let o = a.origin;
    let (c, s) = (cs * sc, sn * sc);
    let turn = [c, s, -s, c, o.0 + dx - c * o.0 + s * o.1, o.1 + dy - s * o.0 - c * o.1];
    (op, mul(&mul(&a.up, &turn), &a.back))
}
