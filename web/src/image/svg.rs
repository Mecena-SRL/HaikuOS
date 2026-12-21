//! SVG statico: `svg`, `g`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `path`
//! (M L H V C S Q T A Z, relativi e assoluti), `fill`/`stroke` con colori CSS, opacità, `fill-rule`,
//! `transform`, `viewBox`, attributo `style`. Niente gradienti, testo, filtri, `use`, CSS esterno:
//! quello che non si capisce si salta. Rasterizzazione con copertura esatta in x e 4 campioni in y.

use super::{Image, MAX_PIXELS};
use crate::css::syntax::{parse_declarations, Cv};
use crate::css::values::parse_color;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvgError {
    NotSvg,
    TooLarge,
}

type M = [f32; 6]; // a b c d e f
const ID: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn mul(p: &M, c: &M) -> M {
    [
        p[0] * c[0] + p[2] * c[1], p[1] * c[0] + p[3] * c[1],
        p[0] * c[2] + p[2] * c[3], p[1] * c[2] + p[3] * c[3],
        p[0] * c[4] + p[2] * c[5] + p[4], p[1] * c[4] + p[3] * c[5] + p[5],
    ]
}
fn app(m: &M, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

// --- matematica minima (no_std) ---------------------------------------------------------------
fn ceil(x: f32) -> f32 {
    let t = x as i64 as f32;
    if t < x { t + 1.0 } else { t }
}
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = if x > 1.0 { x / 2.0 } else { 1.0 };
    for _ in 0..24 {
        g = 0.5 * (g + x / g);
    }
    g
}
const PI: f32 = 3.141_592_7;
pub fn sin(mut a: f32) -> f32 {
    while a > PI {
        a -= 2.0 * PI;
    }
    while a < -PI {
        a += 2.0 * PI;
    }
    let (mut t, mut s, a2) = (a, a, a * a);
    for k in 1..9 {
        t *= -a2 / ((2 * k) as f32 * (2 * k + 1) as f32);
        s += t;
    }
    s
}
pub fn cos(a: f32) -> f32 {
    sin(a + PI / 2.0)
}
fn atan(x: f32) -> f32 {
    // riduzione dell'argomento due volte, poi serie
    let r = |x: f32| x / (1.0 + sqrt(1.0 + x * x));
    let y = r(r(x));
    let (mut t, mut s, y2) = (y, y, y * y);
    for k in 1..9 {
        t *= -y2;
        s += t / (2 * k + 1) as f32;
    }
    4.0 * s
}
fn atan2(y: f32, x: f32) -> f32 {
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        if y >= 0.0 { atan(y / x) + PI } else { atan(y / x) - PI }
    } else if y > 0.0 {
        PI / 2.0
    } else if y < 0.0 {
        -PI / 2.0
    } else {
        0.0
    }
}

// --- XML minimo -------------------------------------------------------------------------------
struct Tag {
    name: String,
    attrs: Vec<(String, String)>,
    close: bool,
    selfclose: bool,
}

fn tags(s: &str) -> Vec<Tag> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if s[i..].starts_with("<!--") {
            i = s[i..].find("-->").map_or(b.len(), |e| i + e + 3);
            continue;
        }
        if s[i..].starts_with("<![CDATA[") {
            i = s[i..].find("]]>").map_or(b.len(), |e| i + e + 3);
            continue;
        }
        if b.get(i + 1) == Some(&b'!') || b.get(i + 1) == Some(&b'?') {
            i = s[i..].find('>').map_or(b.len(), |e| i + e + 1);
            continue;
        }
        let mut j = i + 1;
        let close = b.get(j) == Some(&b'/');
        if close {
            j += 1;
        }
        let st = j;
        while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
            j += 1;
        }
        let name = s[st..j].to_ascii_lowercase();
        let name = name.rsplit(':').next().unwrap_or("").to_string();
        let mut attrs = Vec::new();
        let mut selfclose = false;
        while j < b.len() && b[j] != b'>' {
            if b[j] == b'/' {
                selfclose = true;
                j += 1;
                continue;
            }
            if b[j].is_ascii_whitespace() {
                j += 1;
                continue;
            }
            let ks = j;
            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'=' && b[j] != b'>' && b[j] != b'/' {
                j += 1;
            }
            let k = s[ks..j].to_ascii_lowercase();
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut v = String::new();
            if b.get(j) == Some(&b'=') {
                j += 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if let Some(&qc) = b.get(j).filter(|&&c| c == b'"' || c == b'\'') {
                    let vs = j + 1;
                    j = s[vs..].find(qc as char).map_or(b.len(), |e| vs + e);
                    v = s[vs..j.min(b.len())].to_string();
                    j += 1;
                } else {
                    let vs = j;
                    while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                        j += 1;
                    }
                    v = s[vs..j].to_string();
                }
            }
            attrs.push((k, v));
        }
        i = j + 1;
        out.push(Tag { name, attrs, close, selfclose });
    }
    out
}

// --- numeri e trasformazioni ------------------------------------------------------------------
fn nums(s: &str) -> Vec<f32> {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b'-' || b[i] == b'+' {
            let st = i;
            i += 1;
            let mut dot = b[st] == b'.';
            while i < b.len() {
                let c = b[i];
                if c.is_ascii_digit() {
                    i += 1;
                } else if c == b'.' && !dot {
                    dot = true;
                    i += 1;
                } else if (c == b'e' || c == b'E') && b.get(i + 1).map_or(false, |&n| n.is_ascii_digit() || n == b'-' || n == b'+') {
                    i += 2;
                } else {
                    break;
                }
            }
            if let Ok(v) = s[st..i].parse::<f32>() {
                out.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn len(s: &str, whole: f32) -> f32 {
    let s = s.trim();
    let n = nums(s).first().copied().unwrap_or(0.0);
    if s.ends_with('%') { n * whole / 100.0 } else if s.ends_with("pt") { n * 4.0 / 3.0 } else if s.ends_with("em") { n * 16.0 } else { n }
}

fn transform(s: &str) -> M {
    let mut m = ID;
    let mut rest = s;
    while let Some(p) = rest.find('(') {
        let name = rest[..p].trim().rsplit(|c: char| c.is_whitespace() || c == ',').next().unwrap_or("");
        let Some(e) = rest[p..].find(')') else { break };
        let a = nums(&rest[p + 1..p + e]);
        let t: M = match (name, a.len()) {
            ("matrix", 6) => [a[0], a[1], a[2], a[3], a[4], a[5]],
            ("translate", 1) => [1.0, 0.0, 0.0, 1.0, a[0], 0.0],
            ("translate", 2) => [1.0, 0.0, 0.0, 1.0, a[0], a[1]],
            ("scale", 1) => [a[0], 0.0, 0.0, a[0], 0.0, 0.0],
            ("scale", 2) => [a[0], 0.0, 0.0, a[1], 0.0, 0.0],
            ("rotate", n) if n == 1 || n == 3 => {
                let r = a[0] * PI / 180.0;
                let (c, s) = (cos(r), sin(r));
                let rot: M = [c, s, -s, c, 0.0, 0.0];
                if n == 3 {
                    let to: M = [1.0, 0.0, 0.0, 1.0, a[1], a[2]];
                    let back: M = [1.0, 0.0, 0.0, 1.0, -a[1], -a[2]];
                    mul(&mul(&to, &rot), &back)
                } else {
                    rot
                }
            }
            ("skewx", 1) => [1.0, 0.0, tan(a[0]), 1.0, 0.0, 0.0],
            ("skewy", 1) => [1.0, tan(a[0]), 0.0, 1.0, 0.0, 0.0],
            _ => ID,
        };
        m = mul(&m, &t);
        rest = &rest[p + e + 1..];
    }
    m
}
fn tan(deg: f32) -> f32 {
    let r = deg * PI / 180.0;
    sin(r) / cos(r)
}

// --- stile ------------------------------------------------------------------------------------
#[derive(Clone)]
struct St {
    fill: Option<[f32; 3]>,
    stroke: Option<[f32; 3]>,
    sw: f32,
    fo: f32,
    so: f32,
    op: f32,
    evenodd: bool,
    m: M,
    cur: [f32; 3],
}

fn color(v: &str, cur: [f32; 3]) -> Option<Option<[f32; 3]>> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("none") || v.starts_with("url(") {
        return Some(None);
    }
    if v.eq_ignore_ascii_case("currentcolor") {
        return Some(Some(cur));
    }
    let d = parse_declarations(&alloc::format!("color: {v}"));
    let cv: &[Cv] = &d.first()?.value;
    let c = parse_color(cv, crate::css::values::Color::rgb(0, 0, 0))?;
    Some(Some([c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0]))
}

fn set(st: &mut St, k: &str, v: &str) {
    match k {
        "fill" => {
            if let Some(c) = color(v, st.cur) {
                st.fill = c;
            }
        }
        "stroke" => {
            if let Some(c) = color(v, st.cur) {
                st.stroke = c;
            }
        }
        "color" => {
            if let Some(Some(c)) = color(v, st.cur) {
                st.cur = c;
            }
        }
        "stroke-width" => st.sw = len(v, 100.0),
        "opacity" => st.op = v.trim().parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
        "fill-opacity" => st.fo = v.trim().parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
        "stroke-opacity" => st.so = v.trim().parse::<f32>().unwrap_or(1.0).clamp(0.0, 1.0),
        "fill-rule" => st.evenodd = v.trim() == "evenodd",
        _ => {}
    }
}

// --- geometria --------------------------------------------------------------------------------
type Poly = Vec<(f32, f32)>;

fn cubic(out: &mut Poly, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) {
    let n = 16;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        out.push((
            u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0,
            u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1,
        ));
    }
}

fn arc(out: &mut Poly, p0: (f32, f32), mut rx: f32, mut ry: f32, rot: f32, large: bool, sweep: bool, p1: (f32, f32)) {
    if rx == 0.0 || ry == 0.0 || p0 == p1 {
        out.push(p1);
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    let phi = rot * PI / 180.0;
    let (c, s) = (cos(phi), sin(phi));
    let (dx, dy) = ((p0.0 - p1.0) / 2.0, (p0.1 - p1.1) / 2.0);
    let (x1, y1) = (c * dx + s * dy, -s * dx + c * dy);
    let l = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if l > 1.0 {
        let k = sqrt(l);
        rx *= k;
        ry *= k;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = sqrt((num / den).max(0.0));
    if large == sweep {
        co = -co;
    }
    let (cxp, cyp) = (co * rx * y1 / ry, -co * ry * x1 / rx);
    let (cx, cy) = (c * cxp - s * cyp + (p0.0 + p1.0) / 2.0, s * cxp + c * cyp + (p0.1 + p1.1) / 2.0);
    let a0 = atan2((y1 - cyp) / ry, (x1 - cxp) / rx);
    let a1 = atan2((-y1 - cyp) / ry, (-x1 - cxp) / rx);
    let mut da = a1 - a0;
    if sweep && da < 0.0 {
        da += 2.0 * PI;
    } else if !sweep && da > 0.0 {
        da -= 2.0 * PI;
    }
    let n = 24;
    for i in 1..=n {
        let a = a0 + da * i as f32 / n as f32;
        let (ex, ey) = (rx * cos(a), ry * sin(a));
        out.push((c * ex - s * ey + cx, s * ex + c * ey + cy));
    }
}

/// Sottopercorsi (con flag "chiuso") dal dato di `path`.
fn path(d: &str) -> Vec<(Poly, bool)> {
    let b = d.as_bytes();
    let mut subs: Vec<(Poly, bool)> = Vec::new();
    let (mut cur, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let (mut last_c, mut last_q): (Option<(f32, f32)>, Option<(f32, f32)>) = (None, None);
    let mut cmd = b' ';
    let mut i = 0;
    let mut poly: Poly = Vec::new();
    macro_rules! flush {
        ($closed:expr) => {
            if poly.len() > 1 || $closed {
                subs.push((core::mem::take(&mut poly), $closed));
            } else {
                poly.clear();
            }
        };
    }
    // legge n numeri da `i`; i flag dell'arco sono cifre singole
    let read = |i: &mut usize, n: usize, arc_flags: bool| -> Option<Vec<f32>> {
        let mut v = Vec::new();
        while v.len() < n {
            while *i < b.len() && (b[*i].is_ascii_whitespace() || b[*i] == b',') {
                *i += 1;
            }
            if *i >= b.len() {
                return None;
            }
            if arc_flags && (v.len() == 3 || v.len() == 4) && (b[*i] == b'0' || b[*i] == b'1') {
                v.push((b[*i] - b'0') as f32);
                *i += 1;
                continue;
            }
            let st = *i;
            if b[*i] == b'-' || b[*i] == b'+' {
                *i += 1;
            }
            let mut dot = false;
            while *i < b.len() {
                let c = b[*i];
                if c.is_ascii_digit() {
                    *i += 1;
                } else if c == b'.' && !dot {
                    dot = true;
                    *i += 1;
                } else if (c == b'e' || c == b'E') && b.get(*i + 1).map_or(false, |&n| n.is_ascii_digit() || n == b'-') {
                    *i += 2;
                } else {
                    break;
                }
            }
            v.push(d[st..*i].parse::<f32>().ok()?);
        }
        Some(v)
    };
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
            if cmd == b'z' || cmd == b'Z' {
                flush!(true);
                cur = start;
                poly.push(cur);
                last_c = None;
                last_q = None;
                continue;
            }
        } else if cmd == b' ' || cmd == b'z' || cmd == b'Z' {
            break;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { cur } else { (0.0, 0.0) };
        let upper = cmd.to_ascii_uppercase();
        let n = match upper {
            b'M' | b'L' | b'T' => 2,
            b'H' | b'V' => 1,
            b'C' => 6,
            b'S' | b'Q' => 4,
            b'A' => 7,
            _ => break,
        };
        let Some(v) = read(&mut i, n, upper == b'A') else { break };
        match upper {
            b'M' => {
                flush!(false);
                cur = (ox + v[0], oy + v[1]);
                start = cur;
                poly.push(cur);
                cmd = if rel { b'l' } else { b'L' };
                last_c = None;
                last_q = None;
            }
            b'L' | b'H' | b'V' => {
                let p = match upper {
                    b'L' => (ox + v[0], oy + v[1]),
                    b'H' => (if rel { cur.0 + v[0] } else { v[0] }, cur.1),
                    _ => (cur.0, if rel { cur.1 + v[0] } else { v[0] }),
                };
                if poly.is_empty() {
                    poly.push(cur);
                }
                poly.push(p);
                cur = p;
                last_c = None;
                last_q = None;
            }
            b'C' | b'S' => {
                let (p1, p2, p3) = if upper == b'C' {
                    ((ox + v[0], oy + v[1]), (ox + v[2], oy + v[3]), (ox + v[4], oy + v[5]))
                } else {
                    let r = last_c.map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1));
                    (r, (ox + v[0], oy + v[1]), (ox + v[2], oy + v[3]))
                };
                if poly.is_empty() {
                    poly.push(cur);
                }
                cubic(&mut poly, cur, p1, p2, p3);
                last_c = Some(p2);
                last_q = None;
                cur = p3;
            }
            b'Q' | b'T' => {
                let (q, p) = if upper == b'Q' {
                    ((ox + v[0], oy + v[1]), (ox + v[2], oy + v[3]))
                } else {
                    (last_q.map_or(cur, |c| (2.0 * cur.0 - c.0, 2.0 * cur.1 - c.1)), (ox + v[0], oy + v[1]))
                };
                let c1 = (cur.0 + 2.0 / 3.0 * (q.0 - cur.0), cur.1 + 2.0 / 3.0 * (q.1 - cur.1));
                let c2 = (p.0 + 2.0 / 3.0 * (q.0 - p.0), p.1 + 2.0 / 3.0 * (q.1 - p.1));
                if poly.is_empty() {
                    poly.push(cur);
                }
                cubic(&mut poly, cur, c1, c2, p);
                last_q = Some(q);
                last_c = None;
                cur = p;
            }
            _ => {
                let p = (ox + v[5], oy + v[6]);
                if poly.is_empty() {
                    poly.push(cur);
                }
                arc(&mut poly, cur, v[0], v[1], v[2], v[3] != 0.0, v[4] != 0.0, p);
                cur = p;
                last_c = None;
                last_q = None;
            }
        }
    }
    flush!(false);
    subs
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Poly {
    let k = 0.552_284_75;
    let mut p = vec![(cx + rx, cy)];
    cubic(&mut p, (cx + rx, cy), (cx + rx, cy + k * ry), (cx + k * rx, cy + ry), (cx, cy + ry));
    cubic(&mut p, (cx, cy + ry), (cx - k * rx, cy + ry), (cx - rx, cy + k * ry), (cx - rx, cy));
    cubic(&mut p, (cx - rx, cy), (cx - rx, cy - k * ry), (cx - k * rx, cy - ry), (cx, cy - ry));
    cubic(&mut p, (cx, cy - ry), (cx + k * rx, cy - ry), (cx + rx, cy - k * ry), (cx + rx, cy));
    p
}

// --- rasterizzazione --------------------------------------------------------------------------
struct Canvas {
    w: usize,
    h: usize,
    /// RGBA premoltiplicato.
    px: Vec<[f32; 4]>,
}

impl Canvas {
    /// Riempie i poligoni (già in pixel) con `rgb` e `alpha`.
    fn fill(&mut self, polys: &[Poly], rgb: [f32; 3], alpha: f32, evenodd: bool) {
        const SUB: usize = 4;
        let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new(); // x0,y0,x1,y1 con y0<y1, direzione
        let (mut ymin, mut ymax) = (f32::MAX, f32::MIN);
        for p in polys {
            for k in 0..p.len() {
                let (a, b) = (p[k], p[(k + 1) % p.len()]);
                if a.1 == b.1 {
                    continue;
                }
                ymin = ymin.min(a.1.min(b.1));
                ymax = ymax.max(a.1.max(b.1));
                edges.push(if a.1 < b.1 { (a.0, a.1, b.0, b.1, 1) } else { (b.0, b.1, a.0, a.1, -1) });
            }
        }
        if edges.is_empty() {
            return;
        }
        let (y0, y1) = ((ymin.max(0.0)) as usize, ceil(ymax.min(self.h as f32)) as usize);
        let mut cover = vec![0f32; self.w + 1];
        for y in y0..y1 {
            cover.iter_mut().for_each(|c| *c = 0.0);
            for sub in 0..SUB {
                let sy = y as f32 + (sub as f32 + 0.5) / SUB as f32;
                let mut xs: Vec<(f32, i32)> = edges
                    .iter()
                    .filter(|e| e.1 <= sy && sy < e.3)
                    .map(|e| (e.0 + (sy - e.1) / (e.3 - e.1) * (e.2 - e.0), e.4))
                    .collect();
                xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal));
                let mut wind = 0;
                for k in 0..xs.len().saturating_sub(1) {
                    wind += if evenodd { 1 } else { xs[k].1 };
                    let inside = if evenodd { wind % 2 != 0 } else { wind != 0 };
                    if !inside {
                        continue;
                    }
                    let (a, b) = (xs[k].0.max(0.0), xs[k + 1].0.min(self.w as f32));
                    if b <= a {
                        continue;
                    }
                    let (ia, ib) = (a as usize, b as usize);
                    if ia == ib {
                        cover[ia] += (b - a) / SUB as f32;
                    } else {
                        cover[ia] += ((ia + 1) as f32 - a) / SUB as f32;
                        for c in cover.iter_mut().take(ib).skip(ia + 1) {
                            *c += 1.0 / SUB as f32;
                        }
                        if ib < self.w {
                            cover[ib] += (b - ib as f32) / SUB as f32;
                        }
                    }
                }
            }
            for x in 0..self.w {
                let a = (cover[x] * alpha).min(1.0);
                if a > 0.0 {
                    let d = &mut self.px[y * self.w + x];
                    for k in 0..3 {
                        d[k] = rgb[k] * a + d[k] * (1.0 - a);
                    }
                    d[3] = a + d[3] * (1.0 - a);
                }
            }
        }
    }
}

/// Contorno come poligoni positivi: un rettangolo per segmento più un ottagono a ogni vertice.
fn stroke(poly: &Poly, closed: bool, w: f32) -> Vec<Poly> {
    const OCT: [(f32, f32); 8] = [(1.0, 0.0), (0.707, 0.707), (0.0, 1.0), (-0.707, 0.707), (-1.0, 0.0), (-0.707, -0.707), (0.0, -1.0), (0.707, -0.707)];
    let h = w / 2.0;
    let mut out = Vec::new();
    let n = poly.len();
    let segs = if closed { n } else { n.saturating_sub(1) };
    for k in 0..segs {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = sqrt(dx * dx + dy * dy);
        if l < 1e-6 {
            continue;
        }
        let (nx, ny) = (-dy / l * h, dx / l * h);
        out.push(vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]);
    }
    if h > 0.6 {
        for &(x, y) in poly {
            out.push(OCT.iter().map(|&(ox, oy)| (x + ox * h, y + oy * h)).collect());
        }
    }
    // Orientamento uniforme: per il riempimento non-zero tutti i pezzi devono avere lo stesso segno.
    for p in out.iter_mut() {
        let mut area = 0.0;
        for k in 0..p.len() {
            let (a, b) = (p[k], p[(k + 1) % p.len()]);
            area += a.0 * b.1 - b.0 * a.1;
        }
        if area < 0.0 {
            p.reverse();
        }
    }
    out
}

fn at<'a>(t: &'a Tag, k: &str) -> Option<&'a str> {
    t.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

pub fn is_svg(d: &[u8]) -> bool {
    let h = &d[..d.len().min(1024)];
    core::str::from_utf8(h).map_or(false, |s| s.contains("<svg"))
}

pub fn decode(d: &[u8]) -> Result<Image, SvgError> {
    let s = core::str::from_utf8(d).map_err(|_| SvgError::NotSvg)?;
    let tg = tags(s);
    let root = tg.iter().find(|t| t.name == "svg" && !t.close).ok_or(SvgError::NotSvg)?;
    let vb = at(root, "viewbox").map(nums).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
    let (vw, vh) = vb.as_ref().map_or((300.0, 150.0), |v| (v[2], v[3]));
    let w = at(root, "width").map_or(vw, |v| len(v, vw)).max(1.0);
    let h = at(root, "height").map_or(vh, |v| len(v, vh)).max(1.0);
    let (w, h) = if at(root, "width").is_none() && at(root, "height").is_some() && vb.is_some() {
        (h * vw / vh, h)
    } else if at(root, "height").is_none() && at(root, "width").is_some() && vb.is_some() {
        (w, w * vh / vw)
    } else {
        (w, h)
    };
    if w > 8192.0 || h > 8192.0 || (w * h) as u64 > MAX_PIXELS {
        return Err(SvgError::TooLarge);
    }
    let (wi, hi) = (ceil(w) as usize, ceil(h) as usize);
    let base = match &vb {
        Some(v) => {
            let k = (w / v[2]).min(h / v[3]);
            [k, 0.0, 0.0, k, -v[0] * k + (w - v[2] * k) / 2.0, -v[1] * k + (h - v[3] * k) / 2.0]
        }
        None => ID,
    };
    let mut cv = Canvas { w: wi, h: hi, px: vec![[0.0; 4]; wi * hi] };
    let init = St { fill: Some([0.0; 3]), stroke: None, sw: 1.0, fo: 1.0, so: 1.0, op: 1.0, evenodd: false, m: base, cur: [0.0; 3] };
    let mut stack = vec![init];
    let mut skip = 0usize; // profondità dentro defs/mask/clipPath/...
    for t in &tg {
        let hidden = matches!(t.name.as_str(), "defs" | "clippath" | "mask" | "symbol" | "marker" | "pattern" | "lineargradient" | "radialgradient" | "filter" | "style" | "title" | "desc" | "metadata" | "text");
        if t.close {
            if skip > 0 {
                skip -= 1;
            } else if stack.len() > 1 && matches!(t.name.as_str(), "g" | "svg" | "a" | "switch") {
                stack.pop();
            }
            continue;
        }
        if skip > 0 || hidden {
            if !t.selfclose {
                skip += 1;
            }
            continue;
        }
        let mut st = stack.last().unwrap().clone();
        for (k, v) in &t.attrs {
            set(&mut st, k, v);
        }
        if let Some(sty) = at(t, "style") {
            for decl in sty.split(';') {
                if let Some((k, v)) = decl.split_once(':') {
                    set(&mut st, k.trim(), v.trim());
                }
            }
        }
        if let Some(tr) = at(t, "transform") {
            st.m = mul(&st.m, &transform(tr));
        }
        let f = |k: &str, whole: f32| at(t, k).map_or(0.0, |v| len(v, whole));
        let mut shapes: Vec<(Poly, bool)> = Vec::new();
        match t.name.as_str() {
            "svg" | "g" | "a" | "switch" => {
                if !t.selfclose {
                    stack.push(st);
                }
                continue;
            }
            "rect" => {
                let (x, y, rw, rh) = (f("x", vw), f("y", vh), f("width", vw), f("height", vh));
                let rx = at(t, "rx").map(|v| len(v, vw));
                let ry = at(t, "ry").map(|v| len(v, vh));
                let (rx, ry) = match (rx, ry) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    _ => (0.0, 0.0),
                };
                let (rx, ry) = (rx.min(rw / 2.0), ry.min(rh / 2.0));
                if rw > 0.0 && rh > 0.0 {
                    if rx > 0.0 && ry > 0.0 {
                        let mut p: Poly = Vec::new();
                        let k = 0.552_284_75;
                        p.push((x + rx, y));
                        p.push((x + rw - rx, y));
                        cubic(&mut p, (x + rw - rx, y), (x + rw - rx + k * rx, y), (x + rw, y + ry - k * ry), (x + rw, y + ry));
                        p.push((x + rw, y + rh - ry));
                        cubic(&mut p, (x + rw, y + rh - ry), (x + rw, y + rh - ry + k * ry), (x + rw - rx + k * rx, y + rh), (x + rw - rx, y + rh));
                        p.push((x + rx, y + rh));
                        cubic(&mut p, (x + rx, y + rh), (x + rx - k * rx, y + rh), (x, y + rh - ry + k * ry), (x, y + rh - ry));
                        p.push((x, y + ry));
                        cubic(&mut p, (x, y + ry), (x, y + ry - k * ry), (x + rx - k * rx, y), (x + rx, y));
                        shapes.push((p, true));
                    } else {
                        shapes.push((vec![(x, y), (x + rw, y), (x + rw, y + rh), (x, y + rh)], true));
                    }
                }
            }
            "circle" => {
                let r = f("r", vw);
                if r > 0.0 {
                    shapes.push((ellipse(f("cx", vw), f("cy", vh), r, r), true));
                }
            }
            "ellipse" => {
                let (rx, ry) = (f("rx", vw), f("ry", vh));
                if rx > 0.0 && ry > 0.0 {
                    shapes.push((ellipse(f("cx", vw), f("cy", vh), rx, ry), true));
                }
            }
            "line" => shapes.push((vec![(f("x1", vw), f("y1", vh)), (f("x2", vw), f("y2", vh))], false)),
            "polyline" | "polygon" => {
                let v = nums(at(t, "points").unwrap_or(""));
                let p: Poly = v.chunks_exact(2).map(|c| (c[0], c[1])).collect();
                if p.len() > 1 {
                    shapes.push((p, t.name == "polygon"));
                }
            }
            "path" => shapes.extend(path(at(t, "d").unwrap_or(""))),
            _ => {}
        }
        for (p, closed) in shapes {
            let dev: Poly = p.iter().map(|&(x, y)| app(&st.m, x, y)).collect();
            if let (Some(c), true) = (st.fill, closed || p.len() > 2) {
                cv.fill(&[dev.clone()], c, st.fo * st.op, st.evenodd);
            }
            if let Some(c) = st.stroke {
                // Spessore scalato dalla trasformazione (media dei due assi).
                let sc = sqrt((st.m[0] * st.m[3] - st.m[1] * st.m[2]).abs());
                let w = st.sw * sc;
                if w > 0.0 {
                    cv.fill(&stroke(&dev, closed, w), c, st.so * st.op, false);
                }
            }
        }
        if !t.selfclose && matches!(t.name.as_str(), "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "path") {
            skip += 1; // contenuto interno (es. <animate>) ignorato fino alla chiusura
        }
    }
    let pixels = cv
        .px
        .iter()
        .map(|p| {
            let a = p[3];
            if a <= 0.0 {
                return 0;
            }
            let c = |v: f32| ((v / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            (((a * 255.0 + 0.5) as u32) << 24) | c(p[0]) << 16 | c(p[1]) << 8 | c(p[2])
        })
        .collect();
    Ok(Image { width: wi as u32, height: hi as u32, pixels })
}
