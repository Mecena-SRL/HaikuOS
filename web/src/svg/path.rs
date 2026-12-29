//! Contorni: dati di `path`, forme semplici, spianatura in spezzate, tratto e tratteggio.

use crate::math::{atan2, ceil, cos, hypot, sin, sqrt};
use crate::mem::Limit;
use crate::raster::{put, Raster, M};
use alloc::vec::Vec;
use core::f32::consts::{PI, TAU};

pub type P = (f32, f32);

/// Punti in cui si spianano le curve di un contorno, al più.
const MANY: usize = 1 << 18;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(P),
    Line(P),
    Quad(P, P),
    Cubic(P, P, P),
    Close,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path(pub Vec<Seg>);

/// Spezzata.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Poly {
    pub pts: Vec<P>,
    pub closed: bool,
}

impl Poly {
    pub fn sides(&self) -> impl Iterator<Item = (P, P)> + '_ {
        let back = self.closed.then(|| (self.pts[self.pts.len() - 1], self.pts[0]));
        self.pts.windows(2).map(|w| (w[0], w[1])).chain(back)
    }

    pub fn len(&self) -> f32 {
        self.sides().map(|(a, b)| hypot(b.0 - a.0, b.1 - a.1)).sum()
    }
}

/// Legge numeri separati da spazi e virgole, anche attaccati (`1-2`, `.5.5`).
pub struct Scan<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Scan<'a> {
    pub fn new(s: &'a str) -> Scan<'a> {
        Scan { b: s.as_bytes(), i: 0 }
    }

    fn skip(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.i += 1;
        }
    }

    pub fn num(&mut self) -> Option<f32> {
        self.skip();
        let (b, start) = (self.b, self.i);
        let mut i = start;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let digits = |mut i: usize| {
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            i
        };
        i = digits(i);
        if b.get(i) == Some(&b'.') {
            i = digits(i + 1);
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let j = i + 1 + matches!(b.get(i + 1), Some(b'+' | b'-')) as usize;
            // `2em` non è un esponente.
            if b.get(j).is_some_and(u8::is_ascii_digit) {
                i = digits(j);
            }
        }
        let v = core::str::from_utf8(&b[start..i]).ok()?.parse::<f32>().ok().filter(|v| v.is_finite())?;
        self.i = i;
        Some(v)
    }

    /// Bandiera di un arco: un solo carattere, anche senza spazio dopo.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let v = match self.b.get(self.i)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.i += 1;
        Some(v)
    }

    fn pair(&mut self, o: P) -> Option<P> {
        Some((self.num()? + o.0, self.num()? + o.1))
    }

    pub fn list(mut self) -> Vec<f32> {
        core::iter::from_fn(|| self.num()).collect()
    }

    /// Quello che resta da leggere.
    pub fn rest(&self) -> &'a str {
        core::str::from_utf8(&self.b[self.i..]).unwrap_or("").trim()
    }
}

/// Dati di `d`; al primo errore, o quando finisce la memoria, vale quello letto fin lì.
pub fn parse(d: &str, limit: Limit) -> Path {
    let mut p = Path::default();
    commands(&mut Scan::new(d), &mut p, limit);
    p.0.shrink_to_fit();
    p
}

fn commands(s: &mut Scan, out: &mut Path, limit: Limit) -> Option<()> {
    let (mut at, mut start): (P, P) = ((0.0, 0.0), (0.0, 0.0));
    // Punto di controllo da riflettere e grado della curva che l'ha lasciato.
    let mut ctl: (P, u8) = (at, 0);
    let mut cmd = 0u8;
    loop {
        s.skip();
        let c = *s.b.get(s.i)?;
        if c.is_ascii_alphabetic() {
            s.i += 1;
            cmd = c;
        } else if cmd == 0 || cmd | 32 == b'z' {
            return None;
        }
        if out.0.is_empty() && cmd | 32 != b'm' || !limit.fits(&out.0, 8) {
            return None;
        }
        let o = if cmd >= b'a' { at } else { (0.0, 0.0) };
        let mirror = |n: u8| if ctl.1 == n { (2.0 * at.0 - ctl.0 .0, 2.0 * at.1 - ctl.0 .1) } else { at };
        let mut next = (at, 0);
        match cmd | 32 {
            b'm' => {
                at = s.pair(o)?;
                start = at;
                out.0.push(Seg::Move(at));
                // Le coppie che seguono sono linee.
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'l' | b'h' | b'v' => {
                at = match cmd | 32 {
                    b'l' => s.pair(o)?,
                    b'h' => (s.num()? + o.0, at.1),
                    _ => (at.0, s.num()? + o.1),
                };
                out.0.push(Seg::Line(at));
            }
            b'c' | b's' => {
                let a = if cmd | 32 == b'c' { s.pair(o)? } else { mirror(3) };
                let b = s.pair(o)?;
                at = s.pair(o)?;
                next = (b, 3);
                out.0.push(Seg::Cubic(a, b, at));
            }
            b'q' | b't' => {
                let a = if cmd | 32 == b'q' { s.pair(o)? } else { mirror(2) };
                at = s.pair(o)?;
                next = (a, 2);
                out.0.push(Seg::Quad(a, at));
            }
            b'a' => {
                let (rx, ry, rot) = (s.num()?, s.num()?, s.num()?);
                let (large, sweep) = (s.flag()?, s.flag()?);
                let to = s.pair(o)?;
                arc(out, at, (rx.abs(), ry.abs()), rot, large, sweep, to);
                at = to;
            }
            b'z' => {
                out.0.push(Seg::Close);
                at = start;
                // Dopo la chiusura si riparte dall'inizio della figura, anche senza `M`.
                s.skip();
                if s.b.get(s.i).is_some_and(|c| c | 32 != b'm') {
                    out.0.push(Seg::Move(start));
                }
            }
            _ => return None,
        }
        ctl = if next.1 == 0 { (at, 0) } else { next };
    }
}

/// Arco d'ellisse da `a` a `b` come curve cubiche (SVG 1.1, appendice F.6).
fn arc(out: &mut Path, a: P, (mut rx, mut ry): P, rot: f32, large: bool, sweep: bool, b: P) {
    if a == b {
        return;
    }
    if rx < 1e-6 || ry < 1e-6 {
        return out.0.push(Seg::Line(b));
    }
    let (sn, cs) = (sin(rot.to_radians()), cos(rot.to_radians()));
    let (dx, dy) = ((a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0);
    let (x, y) = (cs * dx + sn * dy, cs * dy - sn * dx);
    let over = (x / rx) * (x / rx) + (y / ry) * (y / ry);
    if over > 1.0 {
        (rx, ry) = (rx * sqrt(over), ry * sqrt(over));
    }
    let (px, py) = (x / rx, y / ry);
    let den = px * px + py * py;
    let k = sqrt(((1.0 - den) / den).max(0.0)) * if large == sweep { -1.0 } else { 1.0 };
    // Centro nello spazio del cerchio unitario, poi angoli dei due estremi.
    let (cx, cy) = (k * py, -k * px);
    let (t0, t1) = (atan2(py - cy, px - cx), atan2(-py - cy, -px - cx));
    let mut dt = t1 - t0;
    if sweep && dt < 0.0 {
        dt += TAU;
    } else if !sweep && dt > 0.0 {
        dt -= TAU;
    }
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let m = [cs * rx, sn * rx, -sn * ry, cs * ry, mid.0 + cs * rx * cx - sn * ry * cy, mid.1 + sn * rx * cx + cs * ry * cy];
    turn(out, &m, t0, dt, Some(b));
}

/// Arco del cerchio unitario visto da `m`, a pezzi di al massimo un quarto di giro.
pub fn turn(out: &mut Path, m: &M, t0: f32, dt: f32, end: Option<P>) {
    let n = ceil(dt.abs() / (PI / 2.0) - 1e-3).max(1.0) as usize;
    let step = dt / n as f32;
    let q = sin(step / 4.0) / cos(step / 4.0);
    let k = q * 4.0 / 3.0;
    let mut t = t0;
    for i in 1..=n {
        let e = t0 + step * i as f32;
        let ((s0, c0), (s1, c1)) = ((sin(t), cos(t)), (sin(e), cos(e)));
        let to = end.filter(|_| i == n).unwrap_or_else(|| put(m, (c1, s1)));
        out.0.push(Seg::Cubic(put(m, (c0 - k * s0, s0 + k * c0)), put(m, (c1 + k * s1, s1 - k * c1)), to));
        t = e;
    }
}

pub fn rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Path {
    round_rect(x, y, w, h, [(rx.min(w / 2.0), ry.min(h / 2.0)); 4])
}

/// Rettangolo con raggi diversi per angolo (alto sinistra, alto destra, basso destra, basso sinistra): quelli che non ci
/// stanno si riducono tutti insieme.
pub fn round_rect(x: f32, y: f32, w: f32, h: f32, r: [P; 4]) -> Path {
    let mut p = Path::default();
    let (r2, b) = (x + w, y + h);
    let sides = [(w, r[0].0 + r[1].0), (h, r[1].1 + r[2].1), (w, r[2].0 + r[3].0), (h, r[3].1 + r[0].1)];
    let k = sides.into_iter().fold(1.0f32, |k, (side, all)| if all > side { k.min(side / all) } else { k });
    let r = r.map(|(a, b)| if a > 0.0 && b > 0.0 { (a * k, b * k) } else { (0.0, 0.0) });
    p.0.push(Seg::Move((x + r[0].0, y)));
    // Fine del lato, centro dell'angolo, angolo di partenza.
    let corners = [
        ((r2 - r[1].0, y), (r2 - r[1].0, y + r[1].1), r[1], -PI / 2.0),
        ((r2, b - r[2].1), (r2 - r[2].0, b - r[2].1), r[2], 0.0),
        ((x + r[3].0, b), (x + r[3].0, b - r[3].1), r[3], PI / 2.0),
        ((x, y + r[0].1), (x + r[0].0, y + r[0].1), r[0], PI),
    ];
    for (side, c, r, t) in corners {
        p.0.push(Seg::Line(side));
        if r.0 > 0.0 {
            turn(&mut p, &[r.0, 0.0, 0.0, r.1, c.0, c.1], t, PI / 2.0, None);
        }
    }
    p.0.push(Seg::Close);
    p
}

pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
    let mut p = Path(alloc::vec![Seg::Move((cx + rx, cy))]);
    turn(&mut p, &[rx, 0.0, 0.0, ry, cx, cy], 0.0, TAU, None);
    p.0.push(Seg::Close);
    p
}

pub fn poly(v: &[f32], close: bool) -> Path {
    let mut p = Path::default();
    for (i, c) in v.chunks_exact(2).enumerate() {
        p.0.push(if i == 0 { Seg::Move((c[0], c[1])) } else { Seg::Line((c[0], c[1])) });
    }
    if close && !p.0.is_empty() {
        p.0.push(Seg::Close);
    }
    p
}

impl Path {
    /// Riquadro `(x0, y0, x1, y1)` dei punti visti da `m`; le curve contano con i punti di controllo.
    pub fn bounds(&self, m: &M) -> Option<[f32; 4]> {
        let mut b: Option<[f32; 4]> = None;
        for s in &self.0 {
            let l = match s {
                Seg::Move(p) | Seg::Line(p) => [Some(*p), None, None],
                Seg::Quad(a, p) => [Some(*a), Some(*p), None],
                Seg::Cubic(a, b, p) => [Some(*a), Some(*b), Some(*p)],
                Seg::Close => continue,
            };
            for p in l.into_iter().flatten().map(|p| put(m, p)) {
                let v = b.get_or_insert([p.0, p.1, p.0, p.1]);
                *v = [v[0].min(p.0), v[1].min(p.1), v[2].max(p.0), v[3].max(p.1)];
            }
        }
        b
    }

    /// Riquadro esatto del disegno visto da `m`: delle curve contano i punti dove si voltano.
    pub fn extent(&self, m: &M) -> Option<[f32; 4]> {
        let mut b: Option<[f32; 4]> = None;
        let mut add = |p: P| {
            let v = b.get_or_insert([p.0, p.1, p.0, p.1]);
            *v = [v[0].min(p.0), v[1].min(p.1), v[2].max(p.0), v[3].max(p.1)];
        };
        let mut at = (0.0, 0.0);
        for s in &self.0 {
            let (a, c, p) = match *s {
                // Un punto da cui non parte niente non occupa spazio.
                Seg::Move(p) => {
                    at = put(m, p);
                    continue;
                }
                Seg::Line(p) => {
                    add(at);
                    at = put(m, p);
                    add(at);
                    continue;
                }
                Seg::Close => continue,
                // Una quadratica è una cubica coi controlli a due terzi.
                Seg::Quad(c, p) => {
                    let (c, p) = (put(m, c), put(m, p));
                    let two = |a: P| (a.0 + (c.0 - a.0) * 2.0 / 3.0, a.1 + (c.1 - a.1) * 2.0 / 3.0);
                    (two(at), two(p), p)
                }
                Seg::Cubic(a, c, p) => (put(m, a), put(m, c), put(m, p)),
            };
            add(at);
            add(p);
            for axis in 0..2 {
                let g = |v: P| if axis == 0 { v.0 } else { v.1 };
                let (o, a1, c1, p1) = (g(at), g(a), g(c), g(p));
                // Zeri della derivata.
                let (qa, qb, qc) = (p1 - 3.0 * c1 + 3.0 * a1 - o, 2.0 * (c1 - 2.0 * a1 + o), a1 - o);
                let d = qb * qb - 4.0 * qa * qc;
                let roots = if qa.abs() < 1e-6 { [-qc / qb, -1.0] } else if d < 0.0 { [-1.0; 2] } else { [(-qb + sqrt(d)) / (2.0 * qa), (-qb - sqrt(d)) / (2.0 * qa)] };
                for t in roots.into_iter().filter(|t| *t > 0.0 && *t < 1.0) {
                    let u = 1.0 - t;
                    let v = |i: fn(P) -> f32| u * u * u * i(at) + 3.0 * u * u * t * i(a) + 3.0 * u * t * t * i(c) + t * t * t * i(p);
                    add((v(|p| p.0), v(|p| p.1)));
                }
            }
            at = p;
        }
        b
    }

    /// Rettangolo dritto visto da `m`, se il contorno non è altro.
    pub fn as_rect(&self, m: &M) -> Option<[f32; 4]> {
        if self.0.len() > 7 {
            return None;
        }
        let mut pts: Vec<P> = Vec::new();
        for (i, s) in self.0.iter().enumerate() {
            match s {
                Seg::Move(p) if i == 0 => pts.push(put(m, *p)),
                Seg::Line(p) => pts.push(put(m, *p)),
                Seg::Close => {}
                _ => return None,
            }
        }
        pts.dedup();
        if pts.len() == 5 && pts[4] == pts[0] {
            pts.pop();
        }
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let [a, b, c, d]: [P; 4] = pts.try_into().ok()?;
        let across = near(a.1, b.1) && near(b.0, c.0) && near(c.1, d.1) && near(d.0, a.0);
        let down = near(a.0, b.0) && near(b.1, c.1) && near(c.0, d.0) && near(d.1, a.1);
        (across || down).then(|| [a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)])
    }

    /// Vertici con le direzioni (radianti) con cui la linea arriva e riparte, per le punte di freccia.
    pub fn corners(&self) -> Vec<(P, f32, f32)> {
        let mut out: Vec<(P, Option<P>, Option<P>)> = Vec::new();
        let (mut at, mut start) = ((0.0, 0.0), 0);
        for s in &self.0 {
            let (go, come, to) = match *s {
                Seg::Move(p) => {
                    start = out.len();
                    out.push((p, None, None));
                    at = p;
                    continue;
                }
                Seg::Line(p) => ways(at, at, p, p),
                Seg::Quad(c, p) => ways(at, c, c, p),
                Seg::Cubic(a, c, p) => ways(at, a, c, p),
                Seg::Close => match out.get(start) {
                    Some(o) => ways(at, at, o.0, o.0),
                    None => continue,
                },
            };
            if let Some(l) = out.last_mut() {
                l.2 = Some(go);
            }
            let first = out.get(start).and_then(|o| o.2);
            out.push((to, Some(come), if matches!(s, Seg::Close) { first } else { None }));
            at = to;
        }
        let angle = |d: P| atan2(d.1, d.0);
        out.into_iter().map(|(p, a, b)| (p, angle(a.or(b).unwrap_or((1.0, 0.0))), angle(b.or(a).unwrap_or((1.0, 0.0))))).collect()
    }

    /// Lo stesso contorno visto da `m`.
    pub fn seen(&self, m: &M) -> Path {
        let f = |p: &P| put(m, *p);
        Path(self.0.iter().map(|s| match s {
            Seg::Move(p) => Seg::Move(f(p)),
            Seg::Line(p) => Seg::Line(f(p)),
            Seg::Quad(a, p) => Seg::Quad(f(a), f(p)),
            Seg::Cubic(a, b, p) => Seg::Cubic(f(a), f(b), f(p)),
            Seg::Close => Seg::Close,
        }).collect())
    }

    /// Figure piene più grasse di `by` per lato: ogni punto si sposta lungo la bisettrice dei suoi
    /// due lati.
    pub fn swell(&self, by: f32) -> Path {
        let mut out = self.clone();
        let mut figs: Vec<Vec<&mut P>> = Vec::new();
        for s in &mut out.0 {
            let pts = match s {
                Seg::Move(p) => {
                    figs.push(Vec::new());
                    [Some(p), None, None]
                }
                Seg::Line(p) => [Some(p), None, None],
                Seg::Quad(a, p) => [Some(a), Some(p), None],
                Seg::Cubic(a, b, p) => [Some(a), Some(b), Some(p)],
                Seg::Close => continue,
            };
            if let Some(f) = figs.last_mut() {
                f.extend(pts.into_iter().flatten());
            }
        }
        let area = |f: &Vec<&mut P>| (0..f.len()).map(|i| (*f[i], *f[(i + 1) % f.len()])).fold(0.0, |s, (a, b)| s + a.0 * b.1 - b.0 * a.1);
        // Il verso delle figure piene dice da che parte è il fuori; i buchi girano al contrario.
        let by = if figs.iter().map(area).sum::<f32>() < 0.0 { -by } else { by };
        for f in &mut figs {
            let q: Vec<P> = f.iter().map(|p| **p).collect();
            let n = q.len();
            // Direzione verso il primo punto diverso, andando avanti o indietro.
            let dir = |i: usize, step: usize| (1..n).map(|k| q[(i + k * step) % n]).map(|p| (p.0 - q[i].0, p.1 - q[i].1)).find(|v| hypot(v.0, v.1) > 1e-5).map(|v| {
                let l = hypot(v.0, v.1);
                (v.0 / l, v.1 / l)
            });
            for (i, p) in f.iter_mut().enumerate() {
                let (Some(a), Some(b)) = (dir(i, n - 1), dir(i, 1)) else { continue };
                // `a` guarda indietro: il lato che arriva va nel verso opposto.
                let d = 1.0 - a.0 * b.0 - a.1 * b.1;
                if d > 0.06 {
                    (p.0, p.1) = (p.0 + (b.1 - a.1) * by / d, p.1 - (b.0 - a.0) * by / d);
                }
            }
        }
        out
    }

    /// Versa il contorno, visto da `m`, nel foglio `r`; le figure aperte si chiudono da sole.
    pub fn pour(&self, r: &mut Raster, m: &M) {
        let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
        for s in &self.0 {
            if r.left < 0 {
                return;
            }
            match *s {
                Seg::Move(p) => {
                    r.line(at.0, at.1, start.0, start.1);
                    at = put(m, p);
                    start = at;
                }
                Seg::Line(p) => {
                    let p = put(m, p);
                    r.line(at.0, at.1, p.0, p.1);
                    at = p;
                }
                Seg::Quad(c, p) => {
                    let (c, p) = (put(m, c), put(m, p));
                    r.quad(at.0, at.1, c.0, c.1, p.0, p.1);
                    at = p;
                }
                Seg::Cubic(a, b, p) => {
                    let (a, b, p) = (put(m, a), put(m, b), put(m, p));
                    r.cubic(at.0, at.1, a.0, a.1, b.0, b.1, p.0, p.1);
                    at = p;
                }
                Seg::Close => {
                    r.line(at.0, at.1, start.0, start.1);
                    at = start;
                }
            }
        }
        r.line(at.0, at.1, start.0, start.1);
    }

    /// Spezzate nello spazio del contorno, fitte per un ingrandimento `k`.
    pub fn flatten(&self, k: f32) -> Vec<Poly> {
        let mut all = Vec::new();
        self.lines(k, 0.0, &mut |v, closed| {
            all.push(Poly { pts: v.iter().map(|k| k.0).collect(), closed });
            true
        });
        all
    }

    /// Byte che servono, al più, a spianarlo.
    pub fn cost(&self) -> usize {
        80 * (self.0.len() + (self.0.len() * 96).min(MANY))
    }

    /// Le spezzate, una per volta a `out` finché ne vuole (e se si chiudono), fitte per un ingrandimento
    /// `k` e una penna larga `r` per lato; dopo tanti punti le curve diventano corde.
    fn lines(&self, k: f32, r: f32, out: &mut dyn FnMut(Vec<Knot>, bool) -> bool) {
        let mut pts = 0;
        let mut cur: Vec<Knot> = Vec::new();
        for s in &self.0 {
            let at = cur.last().map_or((0.0, 0.0), |k| k.0);
            let (a, b, p) = match *s {
                Seg::Move(_) | Seg::Close => {
                    let v = core::mem::take(&mut cur);
                    if !v.is_empty() && !out(v, matches!(s, Seg::Close)) {
                        return;
                    }
                    if let Seg::Move(p) = *s {
                        cur.push(Knot(p, (1.0, 0.0), (1.0, 0.0)));
                    }
                    continue;
                }
                Seg::Line(p) => {
                    let (go, come, _) = ways(at, at, p, p);
                    go_on(&mut cur, p, go, come);
                    continue;
                }
                Seg::Quad(c, p) => (mix(at, c, 2.0 / 3.0), mix(p, c, 2.0 / 3.0), p),
                Seg::Cubic(a, b, p) => (a, b, p),
            };
            let (first, last, _) = ways(at, a, b, p);
            let (d, e, f) = ((a.0 - at.0, a.1 - at.1), (b.0 - a.0, b.1 - a.1), (p.0 - b.0, p.1 - b.1));
            let bend = |a: P, b: P| hypot(b.0 - a.0, b.1 - a.1);
            let turn = |a: P, b: P| if r > 0.0 { atan2(a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1).abs() } else { 0.0 };
            let t = turn(d, e) + turn(e, f);
            // La corda, anche sul bordo della penna, si scosta meno di un decimo di pixel.
            let n = sqrt((bend(d, e).max(bend(e, f)) * 9.0 + t * t * r * 1.5) * k);
            let n = if pts > MANY { 1 } else { ceil(n).clamp(1.0, 96.0) as usize };
            pts += n;
            let mut go = first;
            for i in 1..n {
                let t = i as f32 / n as f32;
                let u = 1.0 - t;
                let q = |o: f32, a: f32, b: f32, p: f32| u * u * u * o + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * p;
                let v = |d: f32, e: f32, f: f32| u * u * d + 2.0 * u * t * e + t * t * f;
                let way = dir((0.0, 0.0), (v(d.0, e.0, f.0), v(d.1, e.1, f.1)));
                go_on(&mut cur, (q(at.0, a.0, b.0, p.0), q(at.1, a.1, b.1, p.1)), go, way);
                go = way;
            }
            go_on(&mut cur, p, go, last);
        }
        if !cur.is_empty() {
            out(cur, false);
        }
    }
}

/// Vertice di una linea da tracciare: dov'è, con che direzione ci si arriva e con quale si riparte.
#[derive(Clone, Copy)]
struct Knot(P, P, P);

/// Allunga la linea fino a `p`: riparte in direzione `go` e arriva in direzione `come`.
fn go_on(v: &mut Vec<Knot>, p: P, go: P, come: P) {
    let Some(l) = v.last_mut() else { return v.push(Knot(p, come, come)) };
    let c = (p.0 - l.0.0, p.1 - l.0.1);
    let long = c.0 * c.0 + c.1 * c.1;
    if long == 0.0 {
        let stay = l.1;
        return v.push(Knot(p, stay, stay));
    }
    // Dove la curva torna su se stessa (cuspidi) vale la direzione della corda.
    let fair = |d: P| {
        let x = d.0 * c.0 + d.1 * c.1;
        if x > 0.0 && x * x > long * 0.6 { d } else { dir((0.0, 0.0), c) }
    };
    l.2 = fair(go);
    v.push(Knot(p, fair(come), fair(come)));
}

/// Direzioni con cui una curva parte da `o` e arriva in `p`, che ripete.
fn ways(o: P, a: P, b: P, p: P) -> (P, P, P) {
    (dir(o, if a != o { a } else if b != o { b } else { p }), dir(if b != p { b } else if a != p { a } else { o }, p), p)
}

/// Il punto a `t` fra `a` e `b`.
fn mix(a: P, b: P, t: f32) -> P {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// Come si traccia una linea.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pen {
    pub width: f32,
    /// Estremi: 0 tagliati, 1 tondi, 2 quadrati.
    pub cap: u8,
    /// Angoli: 0 a punta, 1 tondi, 2 smussati.
    pub join: u8,
    pub miter: f32,
    pub dash: Vec<f32>,
    pub dash_at: f32,
}

/// Contorni pieni del tratto, nello spazio del percorso: a `out` i punti, e niente alla fine di ognuno (falso: basta così).
/// `k`: ingrandimento del disegno.
pub fn stroke(path: &Path, pen: &Pen, k: f32, out: &mut dyn FnMut(Option<P>) -> bool) {
    let r = pen.width / 2.0;
    // Passo degli archi: la corda si scosta di un ventesimo di pixel.
    let step = (0.64 / sqrt((r * k).max(0.01))).clamp(0.05, 1.0);
    let mut one = |mut v: Vec<Knot>, closed: bool| {
        // spostare la penna non lascia segni
        if v.len() < 2 && !closed {
            return true;
        }
        v.dedup_by(|b, a| {
            let same = near(a.0, b.0);
            if same {
                a.2 = b.2;
            }
            same
        });
        if closed {
            shut(&mut v);
        }
        let mut add = |p| _ = out(Some(p));
        let (n, Knot(c, d, _)) = (v.len(), v[0]);
        if n == 1 {
            // Un punto solo: si vede l'estremo tondo o quadrato.
            match pen.cap {
                1 => {
                    add((c.0 + r, c.1));
                    fan(c, r, 0.0, TAU, step, &mut add);
                }
                2 => [(-r, -r), (r, -r), (r, r), (-r, r)].into_iter().for_each(|(x, y)| add((c.0 + d.0 * x - d.1 * y, c.1 + d.1 * x + d.0 * y))),
                _ => {}
            }
            return out(None);
        }
        for back in [false, true] {
            let mut add = |p| _ = out(Some(p));
            side(&v, closed, r, pen, step, &mut add);
            if !closed {
                cap(v[n - 1].0, v[n - 1].1, r, pen.cap, step, &mut add);
            }
            if (closed || back) && !out(None) {
                return false;
            }
            v.reverse();
            v.iter_mut().for_each(|k| (k.1, k.2) = ((-k.2.0, -k.2.1), (-k.1.0, -k.1.1)));
        }
        true
    };
    let dashed = pen.dash.iter().any(|d| *d > 0.0) && pen.dash.iter().all(|d| *d >= 0.0);
    let mut cuts = 0;
    path.lines(k, r, &mut |v, closed| {
        if !dashed {
            return one(v, closed);
        }
        dashes(v, closed, pen, k, &mut |v, closed| {
            cuts += 1;
            cuts < 1 << 20 && one(v, closed)
        })
    });
}

/// Lo stesso punto, a meno degli arrotondamenti.
fn near(a: P, b: P) -> bool {
    let e = 1e-5 + (a.0.abs() + a.1.abs()) * 5e-7;
    (a.0 - b.0).abs() < e && (a.1 - b.1).abs() < e
}

/// L'ultimo vertice di una figura chiusa riparte verso il primo.
fn shut(v: &mut Vec<Knot>) {
    let mut line = true;
    while v.len() > 1 && near(v[0].0, v[v.len() - 1].0) {
        v[0].1 = v.pop().map_or(v[0].1, |k| k.1);
        line = false;
    }
    let n = v.len() - 1;
    if line && n > 0 {
        let d = dir(v[n].0, v[0].0);
        (v[n].2, v[0].1) = (d, d);
    }
}

/// Direzione da `a` a `b`.
fn dir(a: P, b: P) -> P {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let l = hypot(x, y).max(1e-9);
    (x / l, y / l)
}

/// Lato sinistro della linea, a distanza `r`, con gli angoli.
fn side(v: &[Knot], closed: bool, r: f32, pen: &Pen, step: f32, out: &mut dyn FnMut(P)) {
    let off = |p: P, d: P| (p.0 + d.1 * r, p.1 - d.0 * r);
    for (i, &Knot(p, a, b)) in v.iter().enumerate() {
        let next = v.get(i + 1).or(closed.then_some(&v[0]));
        if closed || i > 0 {
            out(off(p, a));
        }
        let Some(&Knot(q, c, _)) = next else { break };
        let (cross, dot) = (a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1);
        if a != b && (closed || i > 0) {
            if cross < 0.0 {
                // Lato interno dell'angolo: si passa dal vertice, così non restano buchi.
                out(p);
            } else if dot < 0.999 {
                if pen.join == 0 && 2.0 / (1.0 + dot).max(1e-6) <= pen.miter * pen.miter {
                    let q = r / (1.0 + dot);
                    out((p.0 + (a.1 + b.1) * q, p.1 - (a.0 + b.0) * q));
                } else if pen.join == 1 {
                    fan(p, r, atan2(-a.0, a.1), atan2(cross, dot), step, out);
                }
            }
        }
        out(off(p, b));
        // Una curva più stretta della penna, dal lato interno, tornerebbe indietro: si segue la corda.
        let (x, y) = (q.0 - p.0, q.1 - p.1);
        if x * (x + (c.1 - b.1) * r) + y * (y - (c.0 - b.0) * r) < 0.0 {
            let d = dir(p, q);
            [p, off(p, d), off(q, d), q].into_iter().for_each(&mut *out);
        }
    }
}

/// Punti interni di un arco di `dt` radianti attorno a `c`.
fn fan(c: P, r: f32, t0: f32, dt: f32, step: f32, out: &mut dyn FnMut(P)) {
    let n = ceil(dt.abs() / step).max(1.0) as usize;
    for i in 1..n {
        let t = t0 + dt * i as f32 / n as f32;
        out((c.0 + cos(t) * r, c.1 + sin(t) * r));
    }
}

/// Estremo di una linea che arriva in `p` con direzione `d`.
fn cap(p: P, d: P, r: f32, kind: u8, step: f32, out: &mut dyn FnMut(P)) {
    match kind {
        1 => fan(p, r, atan2(-d.0, d.1), PI, step, out),
        2 => {
            out((p.0 + (d.1 + d.0) * r, p.1 + (d.1 - d.0) * r));
            out((p.0 + (d.0 - d.1) * r, p.1 + (d.1 + d.0) * r));
        }
        _ => {}
    }
}

/// Dà a `out` i tratti pieni di una linea tratteggiata; falso se si è fermato lui.
fn dashes(mut v: Vec<Knot>, closed: bool, pen: &Pen, k: f32, out: &mut dyn FnMut(Vec<Knot>, bool) -> bool) -> bool {
    // Lunghezza dell'arco: la corda, più quanto dicono le direzioni ai capi.
    let long = |a: &Knot, b: &Knot| hypot(b.0.0 - a.0.0, b.0.1 - a.0.1) * (13.0 - a.2.0 * b.1.0 - a.2.1 * b.1.1) / 12.0;
    let (m, total) = (pen.dash.len(), pen.dash.iter().sum::<f32>() * if pen.dash.len() % 2 == 1 { 2.0 } else { 1.0 });
    let (a, b) = (v[0].0, v[v.len() - 1].0);
    let whole = v.windows(2).map(|w| long(&w[0], &w[1])).sum::<f32>() + if closed { hypot(a.0 - b.0, a.1 - b.1) } else { 0.0 };
    // Tratti più fitti del pixel (o migliaia): la linea si vede intera.
    if total * k < 0.3 || !(whole / total * m as f32 <= 40_000.0) {
        return out(v, closed);
    }
    if closed {
        go_on(&mut v, a, dir(b, a), dir(b, a));
    }
    let mut at = pen.dash_at - crate::math::floor(pen.dash_at / total) * total;
    if !(0.0..=total).contains(&at) {
        at = 0.0;
    }
    let mut i = 0;
    while at >= pen.dash[i % m] {
        at -= pen.dash[i % m];
        i += 1;
    }
    let mut left = pen.dash[i % m] - at;
    let mut cur = alloc::vec![v[0]];
    for w in v.windows(2) {
        let l = long(&w[0], &w[1]);
        let mut done = 0.0;
        while l - done > left {
            done += left;
            let d = dir((0.0, 0.0), mix(w[0].2, w[1].1, done / l));
            let q = Knot(mix(w[0].0, w[1].0, done / l), d, d);
            if i % 2 == 0 {
                cur.push(q);
                if !out(core::mem::take(&mut cur), false) {
                    return false;
                }
            }
            cur = alloc::vec![q];
            i += 1;
            left = pen.dash[i % m];
        }
        left -= l - done;
        if i % 2 == 0 {
            cur.push(w[1]);
        }
    }
    i % 2 != 0 || cur.len() < 2 || out(cur, false)
}

#[cfg(test)]
mod tests {
    use super::{parse as within, *};
    use crate::raster::ID;

    fn parse(d: &str) -> Path {
        within(d, Limit::default())
    }

    /// Area coperta, in pixel.
    fn area(p: &Path) -> f32 {
        let mut r = Raster::new(64, 64);
        p.pour(&mut r, &ID);
        r.mask(0, 0).a.iter().map(|a| *a as f32 / 255.0).sum()
    }

    #[test]
    fn path_data_grammar() {
        let p = parse("M10-20.5.5 1e1L5,5h-1v2z m1 1 2 2");
        assert_eq!(p.0, [
            Seg::Move((10.0, -20.5)), Seg::Line((0.5, 10.0)), Seg::Line((5.0, 5.0)), Seg::Line((4.0, 5.0)), Seg::Line((4.0, 7.0)), Seg::Close,
            Seg::Move((11.0, -19.5)), Seg::Line((13.0, -17.5)),
        ]);
        // Bandiere attaccate ai numeri e fine al primo errore.
        assert_eq!(parse("M0 0a5 5 0 0110 0 L 3 x").0.last().map(|s| matches!(s, Seg::Cubic(_, _, p) if *p == (10.0, 0.0))), Some(true));
        assert!(parse("L1 1").0.is_empty());
    }

    #[test]
    fn areas_of_shapes_and_strokes() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < b * 0.01 + 0.05, "{a} invece di {b}");
        near(area(&rect(10.25, 10.5, 20.0, 10.0, 0.0, 0.0)), 200.0);
        near(area(&ellipse(30.0, 30.0, 20.0, 10.0)), PI * 200.0);
        near(area(&parse("M10 30a20 20 0 1 1 40 0a20 20 0 1 1-40 0z")), PI * 400.0);
        let pen = Pen { width: 4.0, cap: 0, join: 0, miter: 4.0, dash: Vec::new(), dash_at: 0.0 };
        let line = |p: Path, pen: &Pen| {
            let mut all = Path::default();
            stroke(&p, pen, 1.0, &mut |p| {
                all.0.push(match (p, all.0.last()) {
                    (None, _) => Seg::Close,
                    (Some(p), None | Some(Seg::Close)) => Seg::Move(p),
                    (Some(p), _) => Seg::Line(p),
                });
                true
            });
            area(&all)
        };
        near(line(parse("M10 10H50"), &pen), 160.0);
        near(line(parse("M10 10H50"), &Pen { cap: 2, ..pen.clone() }), 176.0);
        near(line(parse("M10 10H50"), &Pen { cap: 1, ..pen.clone() }), 160.0 + PI * 4.0);
        // Un punto solo mostra il suo estremo.
        near(line(parse("M30 30h0"), &Pen { cap: 1, width: 20.0, ..pen.clone() }), PI * 100.0);
        // Un quadrato a punta è la differenza di due quadrati; un cerchio resta vuoto in mezzo.
        near(line(rect(10.0, 10.0, 30.0, 30.0, 0.0, 0.0), &pen), 34.0 * 34.0 - 26.0 * 26.0);
        near(line(ellipse(30.0, 30.0, 20.0, 20.0), &pen), PI * (22.0 * 22.0 - 18.0 * 18.0));
        // Il tratteggio, anche con uno spostamento senza senso.
        for at in [0.0, -1e30] {
            near(line(parse("M10 10H50"), &Pen { dash: alloc::vec![5.0], dash_at: at, ..pen.clone() }), 80.0);
        }
    }
}
