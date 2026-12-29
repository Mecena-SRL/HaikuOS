//! Dalla scena ai pixel premoltiplicati, a qualunque misura. Ogni pezzo chiede memoria e pixel al contatore del foglio:
//! quando finiscono, il resto non si disegna.

use super::path::{rect, stroke, Path, Pen, Poly, P};
use super::{bounds, fx, turned, Group, Ink, Node, Paint, Run, Svg, Text};
use crate::image::Pic;
use crate::font::Glyph;
use crate::math::{atan2, ceil, floor, hypot, sincos};
use crate::mem::Meter;
use crate::raster::{blend, invert, mul, over, premul, put, scale, scale_of, Ramp, Raster, Sampler, ID, M};
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Foglio largo `w` e alto `h`.
pub struct Sheet<'a> {
    pub px: Vec<u32>,
    pub w: i32,
    pub h: i32,
    pub k: &'a Meter,
    /// Dove si disegna, e quanto lascia passare ognuno dei suoi pixel (tutto, se non c'è).
    pub cut: [i32; 4],
    pub veil: Option<Rc<Vec<u8>>>,
    /// Quanto copre quello che si disegna, fino a 255.
    pub alpha: u32,
}

impl<'a> Sheet<'a> {
    pub fn new(w: i32, h: i32, k: &'a Meter) -> Option<Sheet<'a>> {
        Some(Sheet { px: k.sheet(w, h)?, w, h, k, cut: [0, 0, w, h], veil: None, alpha: 255 })
    }

    pub fn row(&mut self, y: i32) -> &mut [u32] {
        &mut self.px[(y * self.w) as usize..((y + 1) * self.w) as usize]
    }

    /// Posa un inchiostro nel riquadro `r`, quanto dice `a` pixel per pixel (senza: del tutto).
    fn lay(&mut self, [x0, y0, x1, y1]: [i32; 4], a: Option<Vec<u8>>, fill: &Fill) {
        let w = (x1 - x0) as usize;
        if let (None, None, Fill::Flat(c)) = (&a, &self.veil, fill) {
            let c = scale(*c, self.alpha);
            for y in y0..y1 {
                let row = &mut self.row(y)[x0 as usize..x1 as usize];
                if c >> 24 == 255 { row.fill(c) } else { row.iter_mut().for_each(|d| *d = over(*d, c)) }
            }
            return;
        }
        let mut a = a.unwrap_or_else(|| alloc::vec![255; w * (y1 - y0) as usize]);
        let (c, k) = (self.cut, self.alpha);
        for (y, a) in (y0..y1).zip(a.chunks_mut(w)) {
            let by = |a: &mut u8, v: u32| *a = ((*a as u32 * v * k + 32512) / 65025) as u8;
            match &self.veil {
                Some(v) => a.iter_mut().zip(&v[((y - c[1]) * (c[2] - c[0]) + x0 - c[0]) as usize..]).for_each(|(a, v)| by(a, *v as u32)),
                None if k < 255 => a.iter_mut().for_each(|a| by(a, 255)),
                None => {}
            }
            let row = self.row(y)[x0 as usize..x1 as usize].iter_mut().zip(&*a);
            match fill {
                Fill::Flat(c) => row.filter(|(_, a)| **a > 0).for_each(|(d, a)| *d = over(*d, scale(*c, *a as u32))),
                Fill::Ramp(g) => (x0..).zip(row).filter(|(_, (_, a))| **a > 0).for_each(|(x, (d, a))| *d = over(*d, scale(g.at(x, y), *a as u32))),
                Fill::Tile(t, k) => match t.row(x0, y, w).filter(|_| *k == 255) {
                    Some(px) => row.zip(px).for_each(|((d, a), p)| *d = over(*d, scale(*p, *a as u32))),
                    None => (x0..).zip(row).filter(|(_, (_, a))| **a > 0).for_each(|(x, (d, a))| *d = over(*d, scale(t.at(x, y), *a as u32 * k / 255))),
                },
            }
        }
    }
}

/// Inchiostro pronto per un foglio.
enum Fill<'a> {
    Flat(u32),
    Ramp(Ramp),
    Tile(Sampler<'a>, u32),
}

impl Svg {
    /// Pixel del riquadro largo `w` e alto `h` con l'angolo in `at`, del disegno grande `size` px; `None` se non ci stanno.
    pub fn paint(&self, size: (f32, f32), at: (i32, i32), w: i32, h: i32, k: &Meter) -> Option<Vec<u32>> {
        let mut s = Sheet::new(w, h, k)?;
        let m = mul(&[1.0, 0.0, 0.0, 1.0, -at.0 as f32, -at.1 as f32], &self.view.place(size.0, size.1));
        nodes(&mut s, &m, &self.kids);
        Some(s.px)
    }

    /// Riquadro occupato dal disegno grande `size` px, anche fuori dal suo.
    pub fn extent(&self, size: (f32, f32)) -> [f32; 4] {
        let r = [0.0, 0.0, size.0, size.1];
        reach(&self.kids, &self.view.place(size.0, size.1)).map_or(r, |b| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])])
    }
}

/// Copertura (0..=255) delle forme di un ritaglio viste da `m`, su un foglio `w`×`h`; `None` se lo
/// coprono tutto, o se non c'è memoria per saperlo.
pub fn cover(clip: &[Node], m: &M, w: i32, h: i32, k: &Meter) -> Option<Vec<u8>> {
    if let [Node::Shape(s)] = clip {
        if s.path.as_rect(&mul(m, &s.m)).is_some_and(|r| r[0] <= 0.02 && r[1] <= 0.02 && r[2] >= w as f32 - 0.02 && r[3] >= h as f32 - 0.02) {
            return None;
        }
    }
    let mut s = Sheet::new(w, h, k).filter(|_| k.limit.room((w * h) as usize * 5))?;
    nodes(&mut s, m, clip);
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
                s.area.map(|b| grown(turned(b, &d), [r; 4]))
            }
            Node::Group(g) => reach_group(g, m),
            Node::Text(t) => bounds(core::slice::from_ref(n), m).map(|b| grown(b, [t.runs.iter().fold(0.0, |a, r| r.size.max(a)) * scale_of(&mul(m, &t.m)) / 2.0; 4])),
            n => bounds(core::slice::from_ref(n), m),
        };
        out = super::join(out, b);
    }
    out
}

fn reach_group(g: &Group, m: &M) -> Option<[f32; 4]> {
    let b = match &g.fx {
        Some(f) => turned(f.area, &mul(m, &f.m)),
        None => grown(reach(&g.kids, m)?, g.filter.as_ref().map_or([0.0; 4], fx::spread).map(|v| v * scale_of(&mul(m, &g.m)))),
    };
    // Chi ha un filtro si ritaglia dopo: serve anche quello che sta fuori.
    match g.clip.as_ref().filter(|_| g.fx.is_none() && g.filter.is_none()).map(|c| bounds(c, m)) {
        Some(c) => c.map(|c| [b[0].max(c[0]), b[1].max(c[1]), b[2].min(c[2]), b[3].min(c[3])]).filter(|b| b[0] < b[2] && b[1] < b[3]),
        None => Some(b),
    }
}

fn grown(b: [f32; 4], r: fx::Halo) -> [f32; 4] {
    [b[0] - r[0], b[1] - r[1], b[2] + r[2], b[3] + r[3]]
}

/// Pixel interi che contengono `b`, dentro un foglio `w`×`h`.
fn pixels(b: [f32; 4], w: i32, h: i32) -> Option<[i32; 4]> {
    let lim = |v: f32| v.clamp(-1e6, 1e6);
    let r = [(floor(lim(b[0])) as i32).max(0), (floor(lim(b[1])) as i32).max(0), (ceil(lim(b[2])) as i32).min(w), (ceil(lim(b[3])) as i32).min(h)];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

pub fn moved(m: &M, x: i32, y: i32) -> M {
    [m[0], m[1], m[2], m[3], m[4] - x as f32, m[5] - y as f32]
}

fn nodes(s: &mut Sheet, m: &M, nodes: &[Node]) {
    for n in nodes {
        if !s.k.spend(16) || s.k.limit.deep() {
            return;
        }
        match n {
            Node::Shape(k) => shape(s, &mul(m, &k.m), &k.path, &k.ink),
            Node::Text(t) => text(s, &mul(m, &t.m), t),
            Node::Image { m: im, size, pic } => image(s, &mul(m, im), *size, pic),
            Node::Group(g) => group(s, m, g),
        }
    }
}

/// Forma vista da `m`: riempimento e tratto.
fn shape(s: &mut Sheet, m: &M, path: &Path, ink: &Ink) {
    if ink.stroke_first {
        line(s, m, path, ink);
    }
    pour(s, m, path, ink.even, &ink.fill, m);
    if !ink.stroke_first {
        line(s, m, path, ink);
    }
}

/// Il tratto di `path`.
pub fn line(s: &mut Sheet, m: &M, path: &Path, ink: &Ink) {
    let (pen, um) = (&ink.pen, m);
    if ink.stroke == Paint::None || !s.k.limit.room(path.cost() + 32 * path.0.len()) {
        return;
    }
    let seen;
    // Spessore in pixel, qualunque sia l'ingrandimento: il contorno va prima sullo schermo.
    let (path, m) = if ink.fixed {
        seen = path.seen(m);
        (&seen, &ID)
    } else {
        (path, m)
    };
    let Some(b) = path.bounds(m).map(|b| grown(b, juts(pen, m))) else { return };
    fill(s, b, false, &ink.stroke, um, false, &mut |r, x, y| {
        let m = moved(m, x, y);
        let (mut at, mut start) = (None::<P>, (0.0, 0.0));
        stroke(path, pen, scale_of(&m), &mut |p| {
            let (from, to) = (at, p.map(|p| put(&m, p)));
            match (from, to) {
                (None, to) => start = to.unwrap_or(start),
                (Some(a), to) => {
                    let b: P = to.unwrap_or(start);
                    r.line(a.0, a.1, b.0, b.1);
                }
            }
            at = to;
            r.left >= 0
        });
    });
}

/// Quanto un tratto visto da `m` sporge dalla sua linea: le punte degli angoli, o gli estremi quadrati.
pub fn juts(pen: &Pen, m: &M) -> [f32; 4] {
    let r = pen.width / 2.0 * if pen.join == 0 { pen.miter.max(1.5) } else { 1.5 };
    let (rx, ry) = (r * hypot(m[0], m[2]), r * hypot(m[1], m[3]));
    [rx, ry, rx, ry]
}

/// Riempie il contorno visto da `m` con un inchiostro che sta nello spazio visto da `um`.
pub fn pour(s: &mut Sheet, m: &M, path: &Path, even: bool, paint: &Paint, um: &M) {
    if !matches!(paint, Paint::None) {
        if let Some(b) = path.bounds(m) {
            let whole = path.as_rect(m).is_some_and(|r| r.iter().all(|v| *v == floor(*v)));
            fill(s, b, even, paint, um, whole, &mut |r, x, y| path.pour(r, &moved(m, x, y)));
        }
    }
}

/// Quanto copre ogni pixel del riquadro quello che `trace` versa: gli si dà il foglio di copertura e dove ha l'angolo.
pub fn coverage([x0, y0, x1, y1]: [i32; 4], even: bool, k: &Meter, trace: &mut dyn FnMut(&mut Raster, i32, i32)) -> Option<Vec<u8>> {
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if !k.limit.room(w * h * 5) || !k.spend(w * h * 4) {
        return None;
    }
    let mut r = Raster::new(w, h);
    r.left = k.left();
    trace(&mut r, x0, y0);
    k.spend((k.left() - r.left) as usize).then(|| if even { r.mask_evenodd(x0, y0) } else { r.mask(x0, y0) }.a)
}

/// Riempie quello che `trace` versa (vedi `coverage`); `b` lo contiene, e con `whole` è tutto pieno.
fn fill(s: &mut Sheet, b: [f32; 4], even: bool, paint: &Paint, um: &M, whole: bool, trace: &mut dyn FnMut(&mut Raster, i32, i32)) {
    let c = s.cut;
    let r = pixels(b, s.w, s.h).map(|r| [r[0].max(c[0]), r[1].max(c[1]), r[2].min(c[2]), r[3].min(c[3])]);
    let Some(r) = r.filter(|r| r[0] < r[2] && r[1] < r[3]) else { return };
    let tile;
    let fill = match paint {
        Paint::None => return,
        Paint::Flat(c) => Fill::Flat(premul(*c)),
        Paint::Gradient(g) => match g.ramp(um) {
            Some(r) if s.k.spend(2048) => Fill::Ramp(r),
            _ => Fill::Flat(premul(g.stops[g.stops.len() - 1].1)),
        },
        Paint::Pattern(p) => {
            // La mattonella si disegna alla sua misura sullo schermo e poi si ripete.
            let pm = mul(um, &p.m);
            let side = |v: f32, a: f32, b: f32| ceil(v * hypot(a, b) - 0.01).clamp(1.0, 4096.0);
            let (w, h) = s.k.fit(side(p.size.0, pm[0], pm[1]), side(p.size.1, pm[2], pm[3]), 1 << 22);
            let (kx, ky) = (w as f32 / p.size.0, h as f32 / p.size.1);
            let Some(mut t) = Sheet::new(w, h, s.k) else { return };
            nodes(&mut t, &[kx, 0.0, 0.0, ky, 0.0, 0.0], &p.kids);
            tile = t.px;
            let Some(sampler) = Sampler::new(&tile, w as usize, &mul(&pm, &[1.0 / kx, 0.0, 0.0, 1.0 / ky, 0.0, 0.0]), true) else { return };
            Fill::Tile(sampler, (p.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32)
        }
        Paint::Tile(t) => {
            let Some(sampler) = Sampler::part(t.px.get(t.at..).unwrap_or(&[]), t.stride, t.size, &mul(um, &t.m), t.wrap, t.near) else { return };
            Fill::Tile(sampler, 255)
        }
    };
    let a = if whole { None } else { coverage(r, even, s.k, trace) };
    let n = (r[2] - r[0]) as usize * (r[3] - r[1]) as usize;
    if a.is_some() || whole && s.k.limit.room(n) && s.k.spend(n * 2) {
        s.lay(r, a, &fill);
    }
}

fn image(s: &mut Sheet, m: &M, size: (f32, f32), pic: &Pic) {
    let Some([x0, y0, x1, y1]) = pixels(turned([0.0, 0.0, size.0, size.1], m), s.w, s.h) else { return };
    // Prima alla misura giusta, poi al suo posto: così rimpicciolendo non si perdono pixel.
    let (w, h) = s.k.fit(size.0 * hypot(m[0], m[1]), size.1 * hypot(m[2], m[3]), 1 << 22);
    let nat = pic.natural(0.0, 0.0);
    if !s.k.spend((w * h) as usize * 4 + ((x1 - x0) * (y1 - y0)) as usize * 8 + (nat.0 * nat.1 * 3.0) as usize) {
        return;
    }
    let px = match pic {
        Pic::Photo(p) => p.at(w as u32, h as u32, s.k.limit.free),
        Pic::Vector(v) => v.paint((w as f32, h as f32), (0, 0), w, h, s.k),
        Pic::Film(f) => Some(f.image(w as u32, h as u32).px),
        Pic::Canvas(_) => None,
    };
    let Some(px) = px.filter(|p| !p.is_empty()) else { return };
    let Some(p) = Sampler::new(&px, w as usize, &mul(m, &[size.0 / w as f32, 0.0, 0.0, size.1 / h as f32, 0.0, 0.0]), false) else { return };
    for y in y0..y1 {
        (x0..x1).zip(&mut s.row(y)[x0 as usize..]).for_each(|(x, d)| *d = over(*d, p.at(x, y)));
    }
}

fn group(s: &mut Sheet, m: &M, g: &Group) {
    let op = (g.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let k = scale_of(&mul(m, &g.m));
    let far = fx::both(g.filter.as_ref().map_or([0.0; 4], fx::spread), g.fx.as_ref().map_or([0.0; 4], |f| f.spread()));
    let [l, t, r, b] = far.map(|v| ceil(v * k).min(512.0) as i32);
    let Some(area) = reach_group(g, m).filter(|_| op > 0) else { return };
    // Anche ciò che sta appena fuori dal foglio si spande dentro.
    let Some(c) = pixels(grown(area, [-r as f32, -b as f32, r as f32, b as f32]), s.w + l + r, s.h + t + b) else { return };
    let (x0, y0) = (c[0] - r, c[1] - b);
    let Some(mut t) = Sheet::new(c[2] - c[0], c[3] - c[1], s.k) else { return };
    let tm = moved(m, x0, y0);
    nodes(&mut t, &tm, &g.kids);
    if let Some(f) = &g.fx {
        f.run(&mut t.px, t.w as usize, &tm, s.k);
    }
    if let Some(f) = g.filter.as_ref().filter(|_| s.k.spend(t.px.len() * 40)) {
        fx::css(f, &mut t.px, t.w as usize, k);
    }
    if let Some(c) = g.clip.as_ref().and_then(|c| cover(c, &tm, t.w, t.h, s.k)) {
        t.px.iter_mut().zip(c).for_each(|(p, a)| *p = scale(*p, a as u32));
    }
    if let Some((mut k, n, alpha)) = g.mask.as_ref().and_then(|(n, alpha)| Some((Sheet::new(t.w, t.h, s.k)?, n, alpha))) {
        nodes(&mut k, &tm, n);
        t.px.iter_mut().zip(&k.px).for_each(|(p, c)| {
            // La luminosità, già moltiplicata per l'alfa.
            let v = if *alpha { c >> 24 } else { ((c >> 16 & 255) * 54 + (c >> 8 & 255) * 183 + (c & 255) * 19) >> 8 };
            *p = scale(*p, v);
        });
    }
    if !s.k.spend(t.px.len() * 4) {
        return;
    }
    for y in y0.max(0)..(y0 + t.h).min(s.h) {
        let (a, b) = (x0.max(0), (x0 + t.w).min(s.w));
        let from = ((y - y0) * t.w + a - x0) as usize;
        let row = &t.px[from..from + (b - a).max(0) as usize];
        s.row(y)[a as usize..b.max(a) as usize].iter_mut().zip(row).for_each(|(d, p)| *d = blend(g.blend, *d, scale(*p, op)));
    }
}

// --- Testo -------------------------------------------------------------------------------------

pub fn text(s: &mut Sheet, m: &M, t: &Text) {
    if !s.k.limit.room(t.runs.iter().map(|r| r.text.len()).sum::<usize>() * 256) {
        return;
    }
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
    // La linea che si segue, spianata una volta sola per tutto il pezzo.
    let mut way: Option<(*const Path, Vec<Poly>)> = None;
    for g in &signs {
        let r = g.run;
        if !s.k.spend(64) {
            return;
        }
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
            if way.as_ref().is_none_or(|w| w.0 != Rc::as_ptr(p)) {
                let lines = if s.k.limit.room(p.cost()) { p.flatten(scale_of(m).max(1.0)) } else { Vec::new() };
                way = Some((Rc::as_ptr(p), lines));
            }
            let lines = &way.as_ref().unwrap().1;
            s.k.spend(lines.iter().map(|l| l.pts.len()).sum());
            let whole: f32 = lines.iter().map(|l| l.len()).sum();
            let mid = g.x + g.adv / 2.0 + if *part { start * whole } else { *start };
            let Some((q, a)) = along(lines, mid) else { continue };
            let (sn, cs) = sincos(a);
            (at, turn) = ((q.0 - cs * g.adv / 2.0 - sn * (g.y + base), q.1 - sn * g.adv / 2.0 + cs * (g.y + base)), a);
        }
        let (sn, cs) = sincos(turn);
        let k = r.size;
        let gm = mul(m, &[cs * k * wide, sn * k * wide, -sn * k, cs * k, at.0, at.1]);
        // Fuori dal foglio non si vede.
        if r.ink.stroke == Paint::None && pixels(turned([-1.0, -2.0, g.adv / k + 1.0, 1.5], &gm), s.w, s.h).is_none() {
            continue;
        }
        // Un'emoji ha i suoi colori, strato per strato.
        if let Some(l) = r.face.layers(&g.g) {
            for (g, c) in l {
                let ink = c.map_or(r.ink.fill.clone(), Paint::Flat);
                pour(s, &gm, &r.face.outline(&g), false, &ink, m);
            }
            continue;
        }
        let p = r.face.outline(&g.g);
        if !p.0.is_empty() {
            if r.ink.stroke == Paint::None {
                pour(s, &gm, &p, false, &r.ink.fill, m);
            } else {
                // Il tratto è in unità del testo, il contorno in em.
                let there = p.seen(&mul(&invert(m).unwrap_or(ID), &gm));
                shape(s, m, &there, &Ink { even: false, ..r.ink.clone() });
            }
        }
        if r.under {
            let t = r.size / 16.0;
            pour(s, m, &rect(at.0, at.1 + r.size * 0.1, g.adv, t, 0.0, 0.0), false, &r.ink.fill, m);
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
