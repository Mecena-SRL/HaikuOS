//! Filtri su pixel premoltiplicati: le funzioni di `filter` e i passi di `<filter>`.

use super::build::{length, Build};
use super::path::Scan;
use super::turned;
use crate::css::style::{Filter, BLENDS};
use crate::css::values::Color;
use crate::dom::{Element, NodeId};
use crate::math::{pow, sincos};
use crate::mem::Meter;
use crate::raster::{blend, blur_px, mul, over, premul, scale, scale_of, M};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;

type Px = Rc<Vec<u32>>;

/// `<filter>` pronto: `m` porta lo spazio di chi è filtrato in quello della scena.
#[derive(Clone, Debug, PartialEq)]
pub struct Fx {
    pub m: M,
    /// Regione `[x0, y0, x1, y1]`: fuori non resta niente.
    pub area: [f32; 4],
    steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    op: Op,
    a: In,
    b: In,
    /// Conti fatti in luce lineare (`color-interpolation-filters`).
    linear: bool,
}

/// Quanto un filtro allarga il disegno a sinistra, in alto, a destra e in basso.
pub type Halo = [f32; 4];

fn halo(dx: f32, dy: f32, x: f32, y: f32) -> Halo {
    [x - dx, y - dy, x + dx, y + dy].map(|v| v.max(0.0))
}

pub fn both(a: Halo, b: Halo) -> Halo {
    core::array::from_fn(|i| a[i] + b[i])
}

/// Passi di un filtro, al più.
const STEPS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
enum In {
    Source,
    Alpha,
    Step(usize),
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Blur(f32, f32),
    Offset(f32, f32),
    Flood(Color),
    /// Quattro righe da cinque numeri.
    Matrix(Box<[f32; 20]>),
    /// `over`, `in`, `out`, `atop`, `xor`, `arithmetic` con i suoi quattro numeri.
    Composite(u8, [f32; 4]),
    Blend(u8),
    Merge(Vec<In>),
    Shadow(f32, f32, f32, f32, Color),
    /// Allarga (`true`) o restringe.
    Morph(bool, f32, f32),
    /// Una tavola per canale: rosso, verde, blu, alfa.
    Table(Box<[[u8; 256]; 4]>),
}

const LUM: [f32; 3] = [0.2126, 0.7152, 0.0722];

impl Fx {
    /// Legge il filtro `n` per un elemento col riquadro `[x, y, larghezza, altezza]`.
    pub(super) fn read(b: &Build, n: NodeId, m: &M, r: [f32; 4]) -> Option<Fx> {
        let i = b.i;
        let e = i.doc.element(n).filter(|e| e.name == "filter")?;
        let user = e.attr("filterUnits") == Some("userSpaceOnUse");
        let side = |k: &str, d: f32, o: f32, whole: f32| match e.attr(k) {
            Some(v) if user => length(v, whole, 16.0).unwrap_or(o + d * whole),
            v => o + v.and_then(|v| length(v, 1.0, 16.0)).unwrap_or(d) * whole,
        };
        let (x, y) = (side("x", -0.1, r[0], r[2]), side("y", -0.1, r[1], r[3]));
        let (w, h) = (side("width", 1.2, 0.0, r[2]), side("height", 1.2, 0.0, r[3]));
        let unit = if e.attr("primitiveUnits") == Some("objectBoundingBox") { (r[2], r[3]) } else { (1.0, 1.0) };
        let mut fx = Fx { m: *m, area: [x, y, x + w, y + h], steps: Vec::new() };
        let mut names: Vec<(&str, usize)> = Vec::new();
        for &k in i.doc.children(n) {
            let inner = i.doc.children(k).len();
            if !b.spend(100 + 20 * inner) || !i.limit.room(48 * inner) {
                return None;
            }
            let Some(p) = i.doc.element(k) else { continue };
            let last = fx.steps.len().checked_sub(1).map_or(In::Source, In::Step);
            let input = |e: &Element, k: &str| match e.attr(k) {
                Some("SourceGraphic") => In::Source,
                Some("SourceAlpha") => In::Alpha,
                Some(v) => names.iter().rev().find(|n| n.0 == v).map_or(last, |n| In::Step(n.1)),
                None => last,
            };
            let num = |k: &str, d: f32| p.attr(k).and_then(|v| Scan::new(v).num()).unwrap_or(d);
            let two = |k: &str| {
                let l = p.attr(k).map(|v| Scan::new(v).list()).unwrap_or_default();
                let x = l.first().copied().unwrap_or(0.0);
                (x * unit.0, l.get(1).copied().unwrap_or(x) * unit.1)
            };
            let flood = || i.styles.get(k).map_or(Color::BLACK, |s| Color { a: (s.svg.flood.a as f32 * s.svg.flood_op) as u8, ..s.svg.flood });
            let op = match p.name.as_str() {
                "feGaussianBlur" => {
                    let (x, y) = two("stdDeviation");
                    Op::Blur(x, y)
                }
                "feOffset" => Op::Offset(num("dx", 0.0) * unit.0, num("dy", 0.0) * unit.1),
                "feFlood" => Op::Flood(flood()),
                "feDropShadow" => {
                    let (x, y) = if p.attr("stdDeviation").is_some() { two("stdDeviation") } else { (2.0, 2.0) };
                    Op::Shadow(num("dx", 2.0) * unit.0, num("dy", 2.0) * unit.1, x, y, flood())
                }
                "feColorMatrix" => Op::Matrix(Box::new(matrix(p))),
                "feComposite" => {
                    let op = ["over", "in", "out", "atop", "xor", "arithmetic"].iter().position(|o| Some(*o) == p.attr("operator")).unwrap_or(0);
                    Op::Composite(op as u8, ["k1", "k2", "k3", "k4"].map(|k| num(k, 0.0)))
                }
                "feBlend" => Op::Blend(BLENDS.iter().position(|b| Some(*b) == p.attr("mode")).unwrap_or(0) as u8),
                "feMerge" => Op::Merge(i.doc.children(k).iter().filter_map(|&c| i.doc.element(c)).map(|c| input(c, "in")).collect()),
                "feMorphology" => {
                    let (x, y) = two("radius");
                    Op::Morph(p.attr("operator") == Some("dilate"), x, y)
                }
                "feComponentTransfer" => {
                    let f = |n: &str| i.doc.children(k).iter().rev().filter_map(|&c| i.doc.element(c)).find(|c| c.name == n).map_or_else(|| core::array::from_fn(|i| i as u8), transfer);
                    Op::Table(Box::new(["feFuncR", "feFuncG", "feFuncB", "feFuncA"].map(f)))
                }
                // Rumore, luci e immagini: niente, piuttosto che un riquadro pieno.
                "feTurbulence" | "feImage" | "feDiffuseLighting" | "feSpecularLighting" => Op::Flood(Color::TRANSPARENT),
                n if n.starts_with("fe") => Op::Offset(0.0, 0.0),
                _ => continue,
            };
            let space = p.attr("color-interpolation-filters").or(e.attr("color-interpolation-filters"));
            if fx.steps.len() == STEPS {
                break;
            }
            fx.steps.push(Step { a: input(p, "in"), b: input(p, "in2"), op, linear: space != Some("sRGB") });
            if let Some(r) = p.attr("result") {
                names.push((r, fx.steps.len() - 1));
            }
        }
        Some(fx)
    }

    /// Quanto può allargarsi il disegno, in unità di chi è filtrato.
    pub fn spread(&self) -> Halo {
        self.steps.iter().map(|s| match s.op {
            Op::Blur(x, y) => halo(0.0, 0.0, x * 3.0, y * 3.0),
            Op::Offset(x, y) => halo(x, y, 0.0, 0.0),
            Op::Shadow(dx, dy, x, y, _) => halo(dx, dy, x * 3.0, y * 3.0),
            Op::Morph(_, x, y) => halo(0.0, 0.0, x, y),
            _ => [0.0; 4],
        }).fold([0.0; 4], both)
    }

    /// Filtra `px` (largo `w`), un foglio che vede la scena con `to`. Se memoria o tempo non bastano resta com'era.
    pub fn run(&self, px: &mut [u32], w: usize, to: &M, meter: &Meter) {
        let m = mul(to, &self.m);
        let (k, h) = (scale_of(&m), px.len() / w.max(1));
        let vec = |x: f32, y: f32| (m[0] * x + m[2] * y, m[1] * x + m[3] * y);
        let luts = [curve(false), curve(true)];
        if !meter.limit.room(px.len() * 20) {
            return;
        }
        let source: Px = Rc::new(px.to_vec());
        // Ogni risultato, e se è in luce lineare.
        let mut done: Vec<(Px, bool)> = Vec::new();
        // Il passo dopo il quale un risultato non serve più.
        let last = |i: usize| self.steps.iter().rposition(|s| [s.a, s.b].contains(&In::Step(i)) || matches!(&s.op, Op::Merge(l) if l.contains(&In::Step(i))));
        for (j, s) in self.steps.iter().enumerate() {
            let cost = match &s.op {
                Op::Blur(..) | Op::Shadow(..) => 20,
                Op::Morph(_, x, y) => 4 + ((x + y) * k * 2.0).min(256.0) as usize,
                Op::Merge(l) => 2 + l.len(),
                _ => 4,
            };
            if !meter.limit.room(px.len() * 16) || !meter.spend(px.len() * cost) {
                return;
            }
            let get = |i: In| {
                let (p, l) = match i {
                    In::Source => (source.clone(), false),
                    In::Alpha => (Rc::new(source.iter().map(|p| p & 0xff00_0000).collect()), s.linear),
                    In::Step(n) => done[n].clone(),
                };
                if l == s.linear { p } else { Rc::new(recolor(&p, &luts[s.linear as usize])) }
            };
            let flat = |c: Color| premul(if s.linear { Color { r: luts[1][c.r as usize], g: luts[1][c.g as usize], b: luts[1][c.b as usize], a: c.a } } else { c });
            let zip = |f: &dyn Fn(u32, u32) -> u32| -> Vec<u32> { get(s.a).iter().zip(get(s.b).iter()).map(|(a, b)| f(*a, *b)).collect() };
            let out = match &s.op {
                Op::Blur(x, y) => {
                    let mut p = get(s.a).to_vec();
                    blur_px(&mut p, w, h, (x * k, y * k));
                    p
                }
                Op::Offset(x, y) => moved(&get(s.a), w, vec(*x, *y)),
                Op::Flood(c) => alloc::vec![flat(*c); px.len()],
                Op::Matrix(v) => {
                    let mut p = get(s.a).to_vec();
                    colors(&mut p, v);
                    p
                }
                Op::Composite(5, k) => {
                    let k = [k[0] / 255.0, k[1], k[2], k[3] * 255.0].map(|v| (v * 65536.0) as i64);
                    zip(&|a, b| {
                        let c = |s: u32| {
                            let (x, y) = ((a >> s & 255) as i64, (b >> s & 255) as i64);
                            ((k[0] * x * y + k[1] * x + k[2] * y + k[3] + 32768) >> 16).clamp(0, 255) as u32
                        };
                        let a = c(24);
                        a << 24 | c(16).min(a) << 16 | c(8).min(a) << 8 | c(0).min(a)
                    })
                }
                Op::Composite(op, _) => zip(&|a, b| {
                    let (x, y) = (a >> 24, b >> 24);
                    match op {
                        1 => scale(a, y),
                        2 => scale(a, 255 - y),
                        3 => scale(a, y) + scale(b, 255 - x),
                        4 => scale(a, 255 - y) + scale(b, 255 - x),
                        _ => over(b, a),
                    }
                }),
                Op::Blend(m) => zip(&|a, b| blend(*m, b, a)),
                Op::Merge(l) => {
                    let mut p = alloc::vec![0; px.len()];
                    for i in l {
                        p.iter_mut().zip(get(*i).iter()).for_each(|(d, s)| *d = over(*d, *s));
                    }
                    p
                }
                Op::Shadow(dx, dy, x, y, c) => {
                    let mut p = get(s.a).to_vec();
                    shadow(&mut p, w, vec(*dx, *dy), (x * k, y * k), flat(*c));
                    p
                }
                Op::Morph(grow, x, y) => morph(&get(s.a), w, (x * k, y * k), *grow),
                Op::Table(t) => {
                    let mut p = get(s.a).to_vec();
                    p.iter_mut().for_each(|p| {
                        let (a, c) = plain(*p);
                        *p = pack(t[3][a as usize], [t[0][c[0] as usize], t[1][c[1] as usize], t[2][c[2] as usize]]);
                    });
                    p
                }
            };
            done.push((Rc::new(out), s.linear));
            for i in 0..j {
                if last(i).is_none_or(|l| l <= j) {
                    done[i].0 = Px::default();
                }
            }
        }
        let Some((out, linear)) = done.pop() else { return px.fill(0) };
        let out = if linear { Rc::new(recolor(&out, &luts[0])) } else { out };
        let b = turned(self.area, &m).map(|v| (v + 0.5) as i32);
        for (i, (d, s)) in px.iter_mut().zip(out.iter()).enumerate() {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            *d = if x >= b[0] && y >= b[1] && x < b[2] && y < b[3] { *s } else { 0 };
        }
    }
}

/// Alfa e colore non premoltiplicato.
fn plain(p: u32) -> (u8, [u8; 3]) {
    let a = p >> 24;
    let c = |s: u32| if a == 0 { 0 } else { (((p >> s & 255) * 255 + a / 2) / a).min(255) as u8 };
    (a as u8, [c(16), c(8), c(0)])
}

fn pack(a: u8, c: [u8; 3]) -> u32 {
    premul(Color { r: c[0], g: c[1], b: c[2], a })
}

/// Tavola da sRGB a luce lineare (`true`) o ritorno.
fn curve(linear: bool) -> [u8; 256] {
    core::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        let v = match linear {
            true if v <= 0.04045 => v / 12.92,
            true => pow((v + 0.055) / 1.055, 2.4),
            false if v <= 0.003_130_8 => v * 12.92,
            false => 1.055 * pow(v, 1.0 / 2.4) - 0.055,
        };
        (v * 255.0 + 0.5) as u8
    })
}

fn recolor(p: &[u32], lut: &[u8; 256]) -> Vec<u32> {
    p.iter().map(|&p| if p == 0 { 0 } else {
        let (a, c) = plain(p);
        pack(a, c.map(|v| lut[v as usize]))
    }).collect()
}

/// `feColorMatrix`: quattro righe da cinque numeri.
fn matrix(e: &Element) -> [f32; 20] {
    let v = e.attr("values").map(|v| Scan::new(v).list()).unwrap_or_default();
    let mut m = [0.0; 20];
    let mut rgb = |r: [[f32; 3]; 3]| {
        for (i, r) in r.iter().enumerate() {
            m[i * 5..i * 5 + 3].copy_from_slice(r);
        }
        m[18] = 1.0;
        m
    };
    let one = |i: usize, j: usize| if i == j { 1.0 } else { 0.0 };
    match e.attr("type") {
        Some("saturate") => {
            let s = v.first().copied().unwrap_or(1.0);
            rgb(core::array::from_fn(|i| core::array::from_fn(|j| LUM[j] * (1.0 - s) + one(i, j) * s)))
        }
        Some("hueRotate") => rgb(hue(v.first().copied().unwrap_or(0.0))),
        Some("luminanceToAlpha") => {
            m[15..18].copy_from_slice(&LUM);
            m
        }
        _ => v.try_into().unwrap_or_else(|_| rgb(core::array::from_fn(|i| core::array::from_fn(|j| one(i, j))))),
    }
}

/// Rotazione delle tinte di `deg` gradi.
fn hue(deg: f32) -> [[f32; 3]; 3] {
    let (s, c) = sincos(deg.to_radians());
    let sines = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
    let l = [0.213, 0.715, 0.072];
    core::array::from_fn(|i| core::array::from_fn(|j| l[j] + c * (if i == j { 1.0 - l[j] } else { -l[j] }) + s * sines[i][j]))
}

fn colors(px: &mut [u32], m: &[f32; 20]) {
    let k: [i64; 20] = core::array::from_fn(|i| (m[i] * if i % 5 == 4 { 255.0 } else { 1.0 } * 65536.0) as i64);
    for p in px {
        let (a, c) = plain(*p);
        let v = |r: usize| ((k[r] * c[0] as i64 + k[r + 1] * c[1] as i64 + k[r + 2] * c[2] as i64 + k[r + 3] * a as i64 + k[r + 4] + 32768) >> 16).clamp(0, 255) as u8;
        *p = pack(v(15), [v(0), v(5), v(10)]);
    }
}

/// Tavola di un `feFuncX`.
fn transfer(e: &Element) -> [u8; 256] {
    let num = |k: &str, d: f32| e.attr(k).and_then(|v| Scan::new(v).num()).unwrap_or(d);
    let t = e.attr("tableValues").map(|v| Scan::new(v).list()).unwrap_or_default();
    core::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        let n = t.len();
        let v = match e.attr("type") {
            Some("linear") => num("slope", 1.0) * v + num("intercept", 0.0),
            Some("gamma") => num("amplitude", 1.0) * pow(v, num("exponent", 1.0)) + num("offset", 0.0),
            Some("discrete") if n > 0 => t[((v * n as f32) as usize).min(n - 1)],
            Some("table") if n > 1 => {
                let p = v * (n - 1) as f32;
                let j = (p as usize).min(n - 2);
                t[j] + (t[j + 1] - t[j]) * (p - j as f32)
            }
            _ => v,
        };
        (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    })
}

fn moved(p: &[u32], w: usize, (dx, dy): (f32, f32)) -> Vec<u32> {
    let near = |v: f32| (if v < 0.0 { v - 0.5 } else { v + 0.5 }) as i64;
    let (dx, dy, wide, h) = (near(dx), near(dy), w as i64, (p.len() / w.max(1)) as i64);
    (0..p.len()).map(|i| {
        let (x, y) = (i as i64 % wide - dx, i as i64 / wide - dy);
        if x < 0 || y < 0 || x >= wide || y >= h { 0 } else { p[(y * wide + x) as usize] }
    }).collect()
}

/// Ombra del disegno, di colore `c`, sotto il disegno stesso.
fn shadow(px: &mut [u32], w: usize, d: (f32, f32), std: (f32, f32), c: u32) {
    let mut s: Vec<u32> = moved(px, w, d).iter().map(|p| scale(c, p >> 24)).collect();
    blur_px(&mut s, w, px.len() / w.max(1), std);
    px.iter_mut().zip(s).for_each(|(p, s)| *p = over(s, *p));
}

/// Massimo (`grow`) o minimo di ogni canale nel riquadro di raggi `r`.
fn morph(p: &[u32], w: usize, r: (f32, f32), grow: bool) -> Vec<u32> {
    let h = p.len() / w.max(1);
    let pick = |a: u32, b: u32| {
        let c = |s: u32| (if grow { (a >> s & 255).max(b >> s & 255) } else { (a >> s & 255).min(b >> s & 255) }) << s;
        c(24) | c(16) | c(8) | c(0)
    };
    let (rx, ry) = (((r.0 + 0.5) as usize).min(64), ((r.1 + 0.5) as usize).min(64));
    let pass = |src: &[u32], n: usize, r: usize, len: usize, step: usize| -> Vec<u32> {
        (0..src.len()).map(|i| {
            let at = i / step % len;
            let base = i - at * step;
            // Fuori dal foglio non c'è niente.
            let edge = if !grow && (at < r || at + r >= len) { 0 } else { src[i] };
            (at.saturating_sub(r)..=(at + r).min(len - 1)).fold(edge, |a, j| pick(a, src[base + j * step]))
        }).take(n).collect()
    };
    let one = if rx > 0 { pass(p, p.len(), rx, w, 1) } else { p.to_vec() };
    if ry > 0 { pass(&one, one.len(), ry, h, w) } else { one }
}

/// Funzioni di `filter` di CSS su `px`, con `k` pixel per px.
pub fn css(f: &Filter, px: &mut [u32], w: usize, k: f32) {
    blur_px(px, w, px.len() / w.max(1), (f.blur * k, f.blur * k));
    tones(px, f);
    if let Some(s) = f.shadow {
        shadow(px, w, (s.dx * k, s.dy * k), (s.blur * k, s.blur * k), premul(s.color));
    }
}

/// Quanto si allarga il disegno con queste funzioni, in px.
pub fn spread(f: &Filter) -> Halo {
    let b = f.blur * 3.0;
    both([b; 4], f.shadow.map_or([0.0; 4], |s| halo(s.dx, s.dy, s.blur * 3.0, s.blur * 3.0)))
}

/// Filtri di colore di un livello, ridotti a una matrice sola.
fn tones(px: &mut [u32], f: &Filter) {
    const SEPIA: [[f32; 3]; 3] = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
    const ZERO: [[f32; 3]; 3] = [[0.0; 3]; 3];
    let one = |i: usize, j: usize| if i == j { 1.0 } else { 0.0 };
    let mut m: [[f32; 3]; 3] = core::array::from_fn(|i| core::array::from_fn(|j| one(i, j)));
    let mut o = [0.0f32; 3];
    // Ogni passo tiene `keep` dei colori, prende il resto da `to` e aggiunge `add`.
    for (keep, to, add) in [
        (1.0 - f.gray, [LUM; 3], 0.0),
        (f.saturate, [LUM; 3], 0.0),
        (1.0 - f.sepia, SEPIA, 0.0),
        (0.0, hue(f.hue), 0.0),
        (1.0 - 2.0 * f.invert, ZERO, f.invert),
        (f.bright, ZERO, 0.0),
        (f.contrast, ZERO, 0.5 - 0.5 * f.contrast),
    ] {
        let t = |i: usize, k: usize| to[i][k] * (1.0 - keep) + one(i, k) * keep;
        let was = (m, o);
        m = core::array::from_fn(|i| core::array::from_fn(|j| (0..3).map(|k| t(i, k) * was.0[k][j]).sum()));
        o = core::array::from_fn(|i| (0..3).map(|k| t(i, k) * was.1[k]).sum::<f32>() + add);
    }
    if m.iter().flatten().enumerate().all(|(i, v)| (v - one(i / 3, i % 3)).abs() < 1e-3) && o.iter().all(|v| v.abs() < 1e-3) {
        return;
    }
    let k = m.map(|r| r.map(|v| (v * 65536.0) as i64));
    let o = o.map(|v| (v * 65536.0) as i64);
    for p in px.iter_mut().filter(|p| **p != 0) {
        let a = (*p >> 24) as i64;
        let c = [(*p >> 16 & 255) as i64, (*p >> 8 & 255) as i64, (*p & 255) as i64];
        let v = |i: usize| ((k[i][0] * c[0] + k[i][1] * c[1] + k[i][2] * c[2] + o[i] * a + 32768) >> 16).clamp(0, a) as u32;
        *p = (a as u32) << 24 | v(0) << 16 | v(1) << 8 | v(2);
    }
}
