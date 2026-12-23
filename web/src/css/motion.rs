//! Il movimento in CSS: curve (css-easing-2), tempi (web-animations-1), trasformazioni, valori fra due di ogni proprietà
//! (css-values-4, css-transforms-2). Chi si muove in una pagina sta in `play`.

use super::grid::{Bound, GridLine, Track, TrackSpec};
use super::props::{rotation, P, PROBE};
use super::style::*;
use super::syntax::{Cv, Tok};
use super::values::{keyword, parse_num, single, split_commas, Color, Lp};
use crate::font::Tag;
use crate::js::math::floor;
use crate::math::{atan2, cos, sin, sqrt};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

// --- Curve ----------------------------------------------------------------------------------------

/// Come avanza un movimento nel suo tempo.
#[derive(Debug, Clone, PartialEq)]
pub enum Ease {
    Linear,
    Curve([f32; 4]),
    /// Gradini, e dove stanno i salti: 0 in fondo, 1 all'inizio, 2 a nessuno dei due capi, 3 a tutti e due.
    Steps(u32, u8),
    /// `linear(…)`: avanzamento e valore di ogni punto.
    Points(Rc<[(f32, f32)]>),
}

const NAMED: [(&str, [f32; 4]); 4] = [("ease", [0.25, 0.1, 0.25, 1.0]), ("ease-in", [0.42, 0.0, 1.0, 1.0]), ("ease-out", [0.0, 0.0, 0.58, 1.0]), ("ease-in-out", [0.42, 0.0, 0.58, 1.0])];

impl Ease {
    pub const EASE: Ease = Ease::Curve(NAMED[0].1);

    pub fn parse(c: &Cv) -> Option<Ease> {
        let num = |v: &[Cv]| parse_num(single(v)?, &PROBE);
        match c {
            Cv::Tok(Tok::Ident(i)) => Some(match &*i.to_ascii_lowercase() {
                "linear" => Ease::Linear,
                "step-start" => Ease::Steps(1, 1),
                "step-end" => Ease::Steps(1, 0),
                k => Ease::Curve(NAMED.iter().find(|n| n.0 == k)?.1),
            }),
            Cv::Func(f, a) if f == "cubic-bezier" => {
                let v: Vec<f32> = split_commas(a).into_iter().map(num).collect::<Option<_>>()?;
                let v: [f32; 4] = v.try_into().ok()?;
                [v[0], v[2]].iter().all(|x| (0.0..=1.0).contains(x)).then_some(Ease::Curve(v))
            }
            Cv::Func(f, a) if f == "steps" => {
                let v = split_commas(a);
                let (n, at) = (num(v.first()?)?, v.get(1).copied().unwrap_or(&[]));
                let at = match keyword(at, &mut [0; 40]) {
                    "jump-end" | "end" => 0,
                    "start" => 1,
                    "jump-start" => 5,
                    "jump-none" => 2,
                    "jump-both" => 3,
                    _ if v.len() == 1 => 0,
                    _ => return None,
                };
                (v.len() < 3 && n as u32 as f32 == n && n >= if at == 2 { 2.0 } else { 1.0 }).then_some(Ease::Steps(n as u32, at))
            }
            Cv::Func(f, a) if f == "linear" => {
                let mut v: Vec<(Option<f32>, f32)> = Vec::new();
                for p in split_commas(a) {
                    let (mut y, mut at) = (None, Vec::new());
                    for c in p.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
                        match c {
                            Cv::Tok(Tok::Percentage(p)) => at.push(p / 100.0),
                            c => y = Some(parse_num(c, &PROBE)?),
                        }
                    }
                    v.push((at.first().copied(), y?));
                    v.extend(at.get(1).map(|x| (Some(*x), y.unwrap_or(0.0))));
                }
                let n = v.len();
                if n < 2 {
                    return None;
                }
                v[0].0.get_or_insert(0.0);
                v[n - 1].0.get_or_insert(1.0);
                // non si torna indietro; chi non ha un posto si divide lo spazio
                let mut top = f32::MIN;
                for x in v.iter_mut().filter_map(|p| p.0.as_mut()) {
                    top = x.max(top);
                    *x = top;
                }
                let mut out: Vec<(f32, f32)> = Vec::with_capacity(n);
                for i in 0..n {
                    let x = v[i].0.unwrap_or_else(|| {
                        let next = (i..n).find(|j| v[*j].0.is_some()).unwrap_or(n - 1);
                        let from = out[i - 1].0;
                        from + (v[next].0.unwrap_or(1.0) - from) / (next + 1 - i) as f32
                    });
                    out.push((x, v[i].1));
                }
                Some(Ease::Points(out.into()))
            }
            _ => None,
        }
    }

    /// Il valore al punto `x`; `before`: il movimento non è ancora cominciato (conta per i gradini).
    pub fn at(&self, x: f64, before: bool) -> f64 {
        match self {
            Ease::Linear => x,
            Ease::Curve(c) => {
                let [x1, y1, x2, y2] = c.map(f64::from);
                if x == 0.0 || x == 1.0 {
                    return x;
                }
                // fuori si prosegue dritti
                if x < 0.0 {
                    return x * if x1 > 0.0 { y1 / x1 } else if y1 == 0.0 && x2 > 0.0 { y2 / x2 } else { 0.0 };
                }
                if x > 1.0 {
                    return 1.0 + (x - 1.0) * if x2 < 1.0 { (y2 - 1.0) / (x2 - 1.0) } else if y2 == 1.0 && x1 < 1.0 { (y1 - 1.0) / (x1 - 1.0) } else { 0.0 };
                }
                let f = |a: f64, b: f64, t: f64| (((1.0 - 3.0 * b + 3.0 * a) * t + 3.0 * b - 6.0 * a) * t + 3.0 * a) * t;
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..32 {
                    let t = (lo + hi) / 2.0;
                    *(if f(x1, x2, t) < x { &mut lo } else { &mut hi }) = t;
                }
                f(y1, y2, (lo + hi) / 2.0)
            }
            Ease::Steps(n, jump) => {
                let at = x * *n as f64;
                let mut s = floor(at) + (jump % 2) as f64 - (before && at == floor(at)) as u8 as f64;
                if x >= 0.0 {
                    s = s.max(0.0);
                }
                let all = match jump { 2 => n - 1, 3 => n + 1, _ => *n } as f64;
                (if x <= 1.0 { s.min(all) } else { s }) / all
            }
            Ease::Points(p) => {
                let i = p.iter().rposition(|q| q.0 as f64 <= x).unwrap_or(0).min(p.len() - 2);
                let ((a, u), (b, v)) = (p[i], p[i + 1]);
                let (a, b, u, v) = (a as f64, b as f64, u as f64, v as f64);
                if a == b { v } else { u + (x - a) / (b - a) * (v - u) }
            }
        }
    }

    /// Com'è scritta negli altri browser.
    pub fn text(&self) -> String {
        match self {
            Ease::Linear => "linear".into(),
            Ease::Curve(c) => NAMED.iter().find(|n| n.1 == *c).map_or_else(|| format!("cubic-bezier({}, {}, {}, {})", c[0], c[1], c[2], c[3]), |n| n.0.into()),
            Ease::Steps(n, at) => format!("steps({n}{})", ["", ", start", ", jump-none", ", jump-both", "", ", jump-start"][*at as usize]),
            Ease::Points(p) => format!("linear({})", p.iter().map(|p| format!("{} {}%", p.1, p.0 * 100.0)).collect::<Vec<_>>().join(", ")),
        }
    }
}

// --- Tempi ----------------------------------------------------------------------------------------

/// Quando comincia e finisce un movimento, in millisecondi, e come si ripete.
#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    pub delay: f64,
    pub end_delay: f64,
    pub dur: f64,
    pub iter: f64,
    pub iter_start: f64,
    /// 0 avanti, 1 indietro, 2 avanti e indietro, 3 indietro e avanti.
    pub dir: u8,
    /// Vale anche dopo (1) e prima (2).
    pub fill: u8,
    pub ease: Ease,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing { delay: 0.0, end_delay: 0.0, dur: 0.0, iter: 1.0, iter_start: 0.0, dir: 0, fill: 0, ease: Ease::Linear }
    }
}

/// A che punto è: 0 prima, 1 in corso, 2 dopo, 3 fermo del tutto; a che ripetizione, e quanto è avanti (niente = non
/// ha effetto).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub phase: u8,
    pub turn: f64,
    pub at: Option<f64>,
}

impl Timing {
    /// Quanto dura con le ripetizioni.
    pub fn active(&self) -> f64 {
        if self.dur == 0.0 || self.iter == 0.0 { 0.0 } else { self.dur * self.iter }
    }

    pub fn end(&self) -> f64 {
        (self.delay + self.active() + self.end_delay).max(0.0)
    }

    /// Al tempo `t` dall'inizio; `back`: il tempo scorre all'indietro.
    pub fn point(&self, t: Option<f64>, back: bool) -> Point {
        let Some(t) = t else { return Point { phase: 3, turn: 0.0, at: None } };
        let (long, end) = (self.active(), self.end());
        let from = self.delay.min(end).max(0.0);
        let to = (self.delay + long).min(end).max(0.0);
        let phase = if t < from || (back && t == from) { 0 } else if t > to || (!back && t == to) { 2 } else { 1 };
        let run = match phase {
            0 => (self.fill & 2 != 0).then(|| (t - self.delay).max(0.0)),
            1 => Some(t - self.delay),
            _ => (self.fill & 1 != 0).then(|| (t - self.delay).min(long).max(0.0)),
        };
        // la ripetizione si dice anche quando non c'è effetto: serve agli eventi
        let now = run.unwrap_or(if phase == 0 { 0.0 } else { long });
        let all = self.iter_start + if self.dur == 0.0 { if phase == 0 { 0.0 } else { self.iter } } else { now / self.dur };
        let mut p = if all.is_infinite() { self.iter_start - floor(self.iter_start) } else { all - floor(all) };
        if p == 0.0 && phase != 0 && now == long && self.iter != 0.0 {
            p = 1.0;
        }
        let turn = if phase == 2 && self.iter.is_infinite() { f64::INFINITY } else if p == 1.0 { floor(all) - 1.0 } else { floor(all) };
        let odd = turn.is_finite() && turn as i64 % 2 != 0;
        let ahead = match self.dir { 0 => true, 1 => false, 2 => !odd, _ => odd };
        let p = if ahead { p } else { 1.0 - p };
        Point { phase, turn, at: run.map(|_| self.ease.at(p, if ahead { phase == 0 } else { phase == 2 })) }
    }
}

/// `transition` o `animation` come sono scritte: un elenco per ogni parte, i più corti si ripetono.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// Proprietà che passano da un valore all'altro (nessuna = tutte), o nomi di `@keyframes`.
    pub names: Vec<String>,
    /// Millisecondi.
    pub dur: Vec<f32>,
    pub delay: Vec<f32>,
    pub ease: Vec<Ease>,
    pub iter: Vec<f32>,
    pub dir: Vec<u8>,
    pub fill: Vec<u8>,
    /// `animation-play-state: paused`, `transition-behavior: allow-discrete`.
    pub flag: Vec<bool>,
}

/// La voce `i` di un elenco che si ripete.
pub fn nth<T: Clone>(v: &[T], i: usize, or: T) -> T {
    if v.is_empty() { or } else { v[i % v.len()].clone() }
}

impl Plan {
    pub fn timing(&self, i: usize) -> Timing {
        let n = |v: &[f32], or: f32| nth(v, i, or) as f64;
        Timing { delay: n(&self.delay, 0.0), dur: n(&self.dur, 0.0), iter: n(&self.iter, 1.0), dir: nth(&self.dir, i, 0), fill: nth(&self.fill, i, 0), ease: nth(&self.ease, i, Ease::EASE), ..Timing::default() }
    }
}

// --- Trasformazioni -------------------------------------------------------------------------------

/// Una funzione di `transform`, vista di fronte.
#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    Move(Lp, Lp),
    /// Attorno a un asse (0 x, 1 y, 2 quello che esce dallo schermo), in gradi.
    Spin(u8, f32),
    Size(f32, f32),
    /// Gradi.
    Skew(f32, f32),
    Matrix([f32; 6]),
    /// Fra due elenchi che non hanno la stessa forma: si sa quando si conosce il riquadro.
    Between(Rc<[Turn]>, Rc<[Turn]>, f32),
}

pub const STILL: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Prodotto di due matrici: prima `f`, poi `m`.
fn times(m: &[f32; 6], f: &[f32; 6]) -> [f32; 6] {
    crate::raster::mul(m, f)
}

impl Turn {
    fn matrix(&self, w: f32, h: f32) -> [f32; 6] {
        let lin = |m: [f32; 4]| [m[0], m[1], m[2], m[3], 0.0, 0.0];
        match self {
            Turn::Move(x, y) => [1.0, 0.0, 0.0, 1.0, x.resolve(w), y.resolve(h)],
            Turn::Spin(2, a) => lin(rotation(*a)),
            // una rotazione nello spazio, vista di fronte, accorcia un lato
            Turn::Spin(0, a) => lin([1.0, 0.0, 0.0, cos(a.to_radians())]),
            Turn::Spin(_, a) => lin([cos(a.to_radians()), 0.0, 0.0, 1.0]),
            Turn::Size(x, y) => lin([*x, 0.0, 0.0, *y]),
            Turn::Skew(x, y) => {
                let tan = |d: f32| sin(d.to_radians()) / cos(d.to_radians());
                lin([1.0, tan(*y), tan(*x), 1.0])
            }
            Turn::Matrix(m) => *m,
            Turn::Between(a, b, k) => between(compose(a.iter(), w, h), compose(b.iter(), w, h), *k),
        }
    }

    /// Mostra il retro?
    pub fn flips(&self) -> bool {
        match self {
            Turn::Spin(0 | 1, a) => cos(a.to_radians()) < 0.0,
            Turn::Between(a, b, k) => if *k < 0.5 { a } else { b }.iter().fold(false, |f, t| f ^ t.flips()),
            _ => false,
        }
    }

    fn relative(&self) -> bool {
        match self {
            Turn::Move(x, y) => x.relative() || y.relative(),
            Turn::Between(..) => true,
            _ => false,
        }
    }
}

/// Un elenco di funzioni come matrice, per un riquadro `w`×`h`.
pub fn compose<'a>(v: impl IntoIterator<Item = &'a Turn>, w: f32, h: f32) -> [f32; 6] {
    v.into_iter().fold(STILL, |m, t| times(&m, &t.matrix(w, h)))
}

/// Una matrice smontata: scale, rotazione in gradi, e quello che resta (css-transforms-1).
fn apart(m: &[f32; 6]) -> ([f32; 2], f32, [f32; 4]) {
    let mut r = [m[0], m[1], m[2], m[3]];
    let mut size = [sqrt(r[0] * r[0] + r[1] * r[1]), sqrt(r[2] * r[2] + r[3] * r[3])];
    if r[0] * r[3] - r[1] * r[2] < 0.0 {
        let i = (r[0] >= r[3]) as usize;
        size[i] = -size[i];
    }
    for i in 0..4 {
        if size[i / 2] != 0.0 {
            r[i] /= size[i / 2];
        }
    }
    let a = atan2(r[1], r[0]);
    let (s, c) = (-r[1], r[0]);
    let rest = if a == 0.0 { r } else { [c * r[0] + s * r[2], c * r[1] + s * r[3], -s * r[0] + c * r[2], -s * r[1] + c * r[3]] };
    (size, a.to_degrees(), rest)
}

fn between(a: [f32; 6], b: [f32; 6], k: f32) -> [f32; 6] {
    let l = |x: f32, y: f32| x * (1.0 - k) + y * k;
    let ((mut s, mut u, r), (t, mut v, q)) = (apart(&a), apart(&b));
    if (s[0] < 0.0 && t[1] < 0.0) || (s[1] < 0.0 && t[0] < 0.0) {
        s = [-s[0], -s[1]];
        u += if u < 0.0 { 180.0 } else { -180.0 };
    }
    // si gira dalla parte più corta
    if u - v > 180.0 {
        u -= 360.0;
    } else if v - u > 180.0 {
        v -= 360.0;
    }
    let turn = rotation(l(u, v));
    let m = [1.0, 0.0, 0.0, 1.0, l(a[4], b[4]), l(a[5], b[5])];
    let m = times(&m, &[l(r[0], q[0]), l(r[1], q[1]), l(r[2], q[2]), l(r[3], q[3]), 0.0, 0.0]);
    let m = times(&m, &[turn[0], turn[1], turn[2], turn[3], 0.0, 0.0]);
    times(&m, &[l(s[0], t[0]), 0.0, 0.0, l(s[1], t[1]), 0.0, 0.0])
}

impl ComputedStyle {
    /// Le funzioni che lo trasformano, nell'ordine: `translate`, `rotate`, `scale`, `transform`.
    fn all_turns(&self) -> impl Iterator<Item = &Turn> {
        self.moved.iter().chain(&self.spun).chain(&self.sized).chain(self.turns.iter())
    }

    /// Ha una trasformazione (anche se non lo sposta)?
    pub fn turned(&self) -> bool {
        self.all_turns().next().is_some()
    }

    /// Trasformazione di un riquadro `w`×`h`, attorno all'origine delle trasformazioni.
    pub fn matrix(&self, w: f32, h: f32) -> [f32; 6] {
        compose(self.all_turns(), w, h)
    }

    /// Le sue trasformazioni ne mostrano il retro?
    pub fn flips(&self) -> bool {
        self.all_turns().fold(false, |f, t| f ^ t.flips())
    }
}

// --- Valori fra due -------------------------------------------------------------------------------

/// Un valore fra due: `k` 0 è il primo e 1 il secondo, ma può andare oltre. `None`: i due non si mescolano.
pub trait Mix: Sized + Clone {
    fn mix(&self, o: &Self, k: f32) -> Option<Self>;
    /// Quello che manca dall'altra parte, quando ha senso.
    fn blank(&self) -> Option<Self> {
        None
    }
}

macro_rules! whole {
    ($($t:ty),*) => {
        $(impl Mix for $t {
            fn mix(&self, o: &Self, _: f32) -> Option<Self> {
                (self == o).then(|| self.clone())
            }
        })*
    };
}
whole!(
    bool, u8, String, Cv, BgImage, GridLine, Rc<str>, Tag, (bool, bool), (Tag, u16, u8), (String, i32), Display, Position, TextAlign, WhiteSpace, TextTransform, BorderStyle, FlexDirection,
    Justify, Align, ListStyle, Plan, Ease
);

impl Mix for f32 {
    fn mix(&self, o: &f32, k: f32) -> Option<f32> {
        Some(self * (1.0 - k) + o * k)
    }
}

macro_rules! ints {
    ($($t:ty),*) => {
        $(impl Mix for $t {
            fn mix(&self, o: &Self, k: f32) -> Option<Self> {
                Some(crate::math::floor((*self as f32).mix(&(*o as f32), k)? + 0.5) as $t)
            }
        })*
    };
}
ints!(i32, u16);

/// Zero vuol dire «nessuno»: non si mescola con un numero.
impl Mix for u32 {
    fn mix(&self, o: &u32, k: f32) -> Option<u32> {
        if (*self == 0) != (*o == 0) { None } else { (*self as i32).mix(&(*o as i32), k).map(|v| v.max(0) as u32) }
    }
}

macro_rules! pairs {
    ($($a:ty, $b:ty;)*) => {
        $(impl Mix for ($a, $b) {
            fn mix(&self, o: &Self, k: f32) -> Option<Self> {
                Some((self.0.mix(&o.0, k)?, self.1.mix(&o.1, k)?))
            }
        })*
    };
}
pairs!(f32, f32; Tag, f32; Result<Lp, u8>, Result<Lp, u8>;);

impl Mix for (Lp, Lp) {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        Some((self.0.mix(&o.0, k)?, self.1.mix(&o.1, k)?))
    }
    fn blank(&self) -> Option<Self> {
        Some((Lp::ZERO, Lp::ZERO))
    }
}

impl Mix for Lp {
    fn mix(&self, o: &Lp, k: f32) -> Option<Lp> {
        let l = |a: f32, b: f32| if a == b || !a.is_finite() { a } else if !b.is_finite() { b } else { a * (1.0 - k) + b * k };
        Some(Lp { px: self.px.mix(&o.px, k)?, pct: self.pct.mix(&o.pct, k)?, lo: l(self.lo, o.lo), hi: l(self.hi, o.hi) })
    }
}

impl Mix for Result<Lp, u8> {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        match (self, o) {
            (Ok(a), Ok(b)) => a.mix(b, k).map(Ok),
            _ => (self == o).then_some(*self),
        }
    }
}

impl Mix for Color {
    fn mix(&self, o: &Color, k: f32) -> Option<Color> {
        // chi è trasparente non dà il suo colore
        let (p, q) = (self.a as f32 * (1.0 - k), o.a as f32 * k);
        let a = p + q;
        if a <= 0.0 {
            return Some(Color::TRANSPARENT);
        }
        let near = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u8;
        let c = |x: u8, y: u8| near((x as f32 * p + y as f32 * q) / a);
        Some(Color { r: c(self.r, o.r), g: c(self.g, o.g), b: c(self.b, o.b), a: near(a) })
    }
}

impl<T: Mix> Mix for Option<T> {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        Some(match (self, o) {
            (None, None) => None,
            (Some(a), Some(b)) => Some(a.mix(b, k)?),
            (Some(a), None) => Some(a.mix(&a.blank()?, k)?),
            (None, Some(b)) => Some(b.blank()?.mix(b, k)?),
        })
    }
}

impl<T: Mix> Mix for Vec<T> {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        (0..self.len().max(o.len())).map(|i| self.get(i).cloned().mix(&o.get(i).cloned(), k)?).collect()
    }
}

impl<T: Mix> Mix for Rc<T> {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        if Rc::ptr_eq(self, o) { Some(self.clone()) } else { (**self).mix(o, k).map(Rc::new) }
    }
}

impl Mix for Size {
    fn mix(&self, o: &Size, k: f32) -> Option<Size> {
        match (self, o) {
            (Size::Lp(a), Size::Lp(b)) => a.mix(b, k).map(Size::Lp),
            _ => (self == o).then_some(*self),
        }
    }
}

impl Mix for LineHeight {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        match (self, o) {
            (LineHeight::Number(a), LineHeight::Number(b)) => a.mix(b, k).map(LineHeight::Number),
            (LineHeight::Px(a), LineHeight::Px(b)) => a.mix(b, k).map(LineHeight::Px),
            _ => (self == o).then_some(*self),
        }
    }
}

impl Mix for VAlign {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        match (self, o) {
            (VAlign::Len(a), VAlign::Len(b)) => a.mix(b, k).map(VAlign::Len),
            _ => (self == o).then_some(*self),
        }
    }
}

impl Mix for BgSize {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        match (self, o) {
            (BgSize::Wh(a, b), BgSize::Wh(c, d)) => Some(BgSize::Wh(a.mix(c, k)?, b.mix(d, k)?)),
            _ => (self == o).then_some(*self),
        }
    }
}

impl Mix for Shadow {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        (self.inset == o.inset).then_some(())?;
        Some(Shadow { inset: self.inset, dx: self.dx.mix(&o.dx, k)?, dy: self.dy.mix(&o.dy, k)?, blur: self.blur.mix(&o.blur, k)?.max(0.0), spread: self.spread.mix(&o.spread, k)?, color: self.color.mix(&o.color, k)? })
    }
    fn blank(&self) -> Option<Self> {
        Some(Shadow { inset: self.inset, dx: 0.0, dy: 0.0, blur: 0.0, spread: 0.0, color: Color::TRANSPARENT })
    }
}

impl Mix for Filter {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        let l = |a: f32, b: f32| (a * (1.0 - k) + b * k).max(0.0);
        let one = |a: f32, b: f32| l(a, b).min(1.0);
        Some(Filter {
            blur: l(self.blur, o.blur), gray: one(self.gray, o.gray), sepia: one(self.sepia, o.sepia), invert: one(self.invert, o.invert), fade: one(self.fade, o.fade),
            bright: l(self.bright, o.bright), contrast: l(self.contrast, o.contrast), saturate: l(self.saturate, o.saturate), hue: self.hue.mix(&o.hue, k)?, shadow: self.shadow.mix(&o.shadow, k)?,
        })
    }
    fn blank(&self) -> Option<Self> {
        Some(Filter::NONE)
    }
}

impl Mix for SvgPaint {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        match (self, o) {
            (SvgPaint::Color(a), SvgPaint::Color(b)) => a.mix(b, k).map(SvgPaint::Color),
            _ => (self == o).then(|| self.clone()),
        }
    }
}

impl Mix for ClipShape {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        Some(match (self, o) {
            (ClipShape::Inset(a, r), ClipShape::Inset(b, q)) => {
                let (mut a, mut r) = (*a, *r);
                for i in 0..4 {
                    (a[i], r[i]) = (a[i].mix(&b[i], k)?, r[i].mix(&q[i], k)?);
                }
                ClipShape::Inset(a, r)
            }
            (ClipShape::Ellipse(a, c, p), ClipShape::Ellipse(b, d, q)) if c == d => ClipShape::Ellipse([a[0].mix(&b[0], k)?, a[1].mix(&b[1], k)?], *c, p.mix(q, k)?),
            (ClipShape::Polygon(e, a), ClipShape::Polygon(f, b)) if e == f && a.len() == b.len() => ClipShape::Polygon(*e, a.mix(b, k)?),
            _ => return (self == o).then(|| self.clone()),
        })
    }
}

impl Mix for Bound {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        match (self, o) {
            (Bound::Lp(a), Bound::Lp(b)) => a.mix(b, k).map(Bound::Lp),
            (Bound::Fit(a), Bound::Fit(b)) => a.mix(b, k).map(Bound::Fit),
            (Bound::Fr(a), Bound::Fr(b)) => a.mix(b, k).map(|v| Bound::Fr(v.max(0.0))),
            _ => (self == o).then_some(*self),
        }
    }
}

impl Mix for Track {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        Some(Track { min: self.min.mix(&o.min, k)?, max: self.max.mix(&o.max, k)? })
    }
}

impl Mix for TrackSpec {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        Some(match (self, o) {
            (TrackSpec::One(a), TrackSpec::One(b)) => TrackSpec::One(a.mix(b, k)?),
            (TrackSpec::Repeat { n, fit, tracks: a }, TrackSpec::Repeat { n: m, fit: g, tracks: b }) if n == m && fit == g => TrackSpec::Repeat { n: *n, fit: *fit, tracks: a.mix(b, k)? },
            _ => return (self == o).then(|| self.clone()),
        })
    }
}

impl Mix for Turn {
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        Some(match (self, o) {
            (Turn::Move(a, b), Turn::Move(c, d)) => Turn::Move(a.mix(c, k)?, b.mix(d, k)?),
            (Turn::Spin(i, a), Turn::Spin(j, b)) if i == j => Turn::Spin(*i, a.mix(b, k)?),
            (Turn::Size(a, b), Turn::Size(c, d)) => Turn::Size(a.mix(c, k)?, b.mix(d, k)?),
            (Turn::Skew(a, b), Turn::Skew(c, d)) => Turn::Skew(a.mix(c, k)?, b.mix(d, k)?),
            (Turn::Matrix(a), Turn::Matrix(b)) => Turn::Matrix(between(*a, *b, k)),
            _ => return None,
        })
    }
    fn blank(&self) -> Option<Self> {
        Some(match self {
            Turn::Move(..) => Turn::Move(Lp::ZERO, Lp::ZERO),
            Turn::Spin(i, _) => Turn::Spin(*i, 0.0),
            Turn::Size(..) => Turn::Size(1.0, 1.0),
            Turn::Skew(..) => Turn::Skew(0.0, 0.0),
            Turn::Matrix(_) => Turn::Matrix(STILL),
            Turn::Between(..) => return None,
        })
    }
}

impl Mix for Rc<[Turn]> {
    /// Funzione per funzione finché sono uguali; il resto come due matrici.
    fn mix(&self, o: &Self, k: f32) -> Option<Self> {
        let mut out: Vec<Turn> = Vec::with_capacity(self.len().max(o.len()));
        for i in 0..self.len().max(o.len()) {
            if let Some(Some(t)) = self.get(i).cloned().mix(&o.get(i).cloned(), k) {
                out.push(t);
                continue;
            }
            let (a, b) = (self.get(i..).unwrap_or(&[]), o.get(i..).unwrap_or(&[]));
            out.push(if a.iter().chain(b).any(Turn::relative) { Turn::Between(a.into(), b.into(), k) } else { Turn::Matrix(between(compose(a, 0.0, 0.0), compose(b, 0.0, 0.0), k)) });
            break;
        }
        Some(out.into())
    }
}

/// Parole e numeri di una variabile registrata, fra due che hanno la stessa forma.
pub fn mix_tokens(a: &[Cv], b: &[Cv], k: f32) -> Option<Vec<Cv>> {
    use super::values::parse_color;
    if let (Some(x), Some(y)) = (parse_color(a, Color::BLACK), parse_color(b, Color::BLACK)) {
        let c = x.mix(&y, k)?;
        return Some(super::syntax::parse_values(&super::values::color_text(c)));
    }
    let list = |v: &[Cv]| v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).cloned().collect::<Vec<_>>();
    let (a, b) = (list(a), list(b));
    if a.len() != b.len() {
        return None;
    }
    let mut out = Vec::new();
    for (x, y) in a.iter().zip(&b) {
        if !out.is_empty() {
            out.push(Cv::Tok(Tok::Ws));
        }
        out.push(match (x, y) {
            (Cv::Tok(Tok::Number(m, i)), Cv::Tok(Tok::Number(n, j))) => Cv::Tok(Tok::Number(m.mix(n, k)?, *i && *j)),
            (Cv::Tok(Tok::Percentage(m)), Cv::Tok(Tok::Percentage(n))) => Cv::Tok(Tok::Percentage(m.mix(n, k)?)),
            (Cv::Tok(Tok::Dimension(m, u)), Cv::Tok(Tok::Dimension(n, w))) if u == w => Cv::Tok(Tok::Dimension(m.mix(n, k)?, u.clone())),
            (Cv::Func(f, v), Cv::Func(g, w)) if f == g => Cv::Func(f.clone(), mix_tokens(v, w, k)?),
            _ if x == y => x.clone(),
            _ => return None,
        });
    }
    Some(out)
}

impl P {
    /// Mette in `out` il valore fra quello di `a` e quello di `b`; falso se i due non si mescolano.
    pub fn mix(self, a: &ComputedStyle, b: &ComputedStyle, k: f32, out: &mut ComputedStyle) -> bool {
        match self {
            P::FontSize => {
                (out.font_size, out.size_kw, out.mono13) = (a.font_size * (1.0 - k) + b.font_size * k, false, false);
            }
            // chi si vede da una parte si vede per tutto il tempo
            P::Visibility => {
                let (x, y) = (a.visibility_hidden, b.visibility_hidden);
                out.visibility_hidden = if x == y || k <= 0.0 { x } else if k >= 1.0 { y } else { false };
            }
            P::Display if (a.display == Display::None) != (b.display == Display::None) => {
                self.copy(out, if (a.display == Display::None && k > 0.0) || (b.display == Display::None && k >= 1.0) { b } else { a });
            }
            // chi non lo dice ha il colore del testo
            P::TextDecorationColor => out.deco_color = a.deco_color.unwrap_or(a.color).mix(&b.deco_color.unwrap_or(b.color), k),
            P::CaretColor => out.caret = a.caret.unwrap_or(a.color).mix(&b.caret.unwrap_or(b.color), k),
            // da un quadrato a un rettangolo si va per moltiplicazioni
            P::AspectRatio => match (a.aspect, b.aspect) {
                (Some(x), Some(y)) => out.aspect = Some(x * crate::math::pow(y / x, k)),
                _ => return false,
            },
            _ if !self.blend(a, b, k, out) => return false,
            _ => {}
        }
        // i bordi sono di punti interi
        if !(0.0..=1.0).contains(&k) || matches!(self, P::BorderTopWidth | P::BorderRightWidth | P::BorderBottomWidth | P::BorderLeftWidth | P::OutlineWidth) {
            self.tame(out);
        }
        true
    }

    /// Come `mix`, ma chi non si mescola salta a metà strada.
    pub fn put(self, a: &ComputedStyle, b: &ComputedStyle, k: f32, out: &mut ComputedStyle) {
        if !self.mix(a, b, k, out) {
            self.copy(out, if k < 0.5 { a } else { b });
        }
    }

    /// Una curva che va oltre non porta fuori dai valori permessi.
    fn tame(self, s: &mut ComputedStyle) {
        use P::*;
        let up = |v: &mut f32| *v = v.max(0.0);
        let thin = |v: &mut f32| *v = if *v > 0.0 && *v < 1.0 { 1.0 } else { crate::math::floor(v.max(0.0)) };
        let one = |v: &mut f32| *v = v.clamp(0.0, 1.0);
        let len = |l: &mut Lp| if l.pct == 0.0 { l.px = l.px.max(0.0) } else { l.lo = l.lo.max(0.0) };
        let size = |z: &mut Size| if let Size::Lp(l) = z { len(l) };
        match self {
            FontSize => up(&mut s.font_size),
            LineHeight => match &mut s.line_height { super::style::LineHeight::Number(n) | super::style::LineHeight::Px(n) => up(n), _ => {} },
            PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => s.padding.iter_mut().for_each(len),
            BorderTopWidth | BorderRightWidth | BorderBottomWidth | BorderLeftWidth => s.border_width.iter_mut().for_each(thin),
            RadiusTl | RadiusTr | RadiusBr | RadiusBl => s.radius.iter_mut().for_each(|r| (len(&mut r.0), len(&mut r.1)).0),
            OutlineWidth => thin(&mut s.outline.0),
            Width => size(&mut s.width),
            Height => size(&mut s.height),
            MinWidth => size(&mut s.min_width),
            MaxWidth => size(&mut s.max_width),
            MinHeight => size(&mut s.min_height),
            MaxHeight => size(&mut s.max_height),
            FlexBasis => size(&mut s.flex_basis),
            FlexGrow => up(&mut s.flex_grow),
            FlexShrink => up(&mut s.flex_shrink),
            RowGap => len(&mut s.row_gap),
            ColumnGap => len(&mut s.column_gap),
            ColumnWidth => up(&mut s.columns.1),
            BorderSpacing => (up(&mut s.table_spacing.0), up(&mut s.table_spacing.1)).0,
            Opacity => one(&mut s.opacity),
            FillOpacity => one(&mut s.ink.fill_op),
            StrokeOpacity => one(&mut s.ink.stroke_op),
            StopOpacity => one(&mut s.svg.stop_op),
            FloodOpacity => one(&mut s.svg.flood_op),
            StrokeWidth => len(&mut s.ink.width),
            _ => {}
        }
    }

    /// Le due hanno lo stesso valore?
    pub fn same(self, a: &ComputedStyle, b: &ComputedStyle) -> bool {
        match self {
            P::FontSize => a.font_size == b.font_size,
            P::BackgroundPositionX => a.bg.pos.iter().map(|p| p.0).eq(b.bg.pos.iter().map(|p| p.0)),
            P::BackgroundPositionY => a.bg.pos.iter().map(|p| p.1).eq(b.bg.pos.iter().map(|p| p.1)),
            _ => self.alike(a, b),
        }
    }

    /// Si anima nel disegno, senza rifare l'impaginazione.
    pub fn light(self) -> bool {
        matches!(self, P::Opacity | P::Transform | P::Translate | P::Rotate | P::Scale | P::Filter)
    }

    /// Proprietà che non passano mai da un valore all'altro: nomi doppi, e il movimento stesso.
    pub fn still(self) -> bool {
        matches!(self, P::TextFill | P::BackgroundPosition | P::Custom | P::Short | P::All) || (P::AnimationName..=P::TransitionBehavior).contains(&self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::syntax::parse_values;

    fn ease(t: &str) -> Ease {
        Ease::parse(single(&parse_values(t)).unwrap()).unwrap()
    }

    #[test]
    fn curves() {
        let at = |t: &str, x: f64| (ease(t).at(x, false) * 1000.0 + 0.5) as i32;
        // valori di Chromium
        assert_eq!([0.25, 0.5, 0.75].map(|x| at("ease", x)), [409, 802, 960]);
        assert_eq!([0.25, 0.5, 0.75].map(|x| at("ease-in-out", x)), [129, 500, 871]);
        assert_eq!([0.0, 0.49, 0.5, 1.0].map(|x| at("steps(2)", x)), [0, 0, 500, 1000]);
        assert_eq!([0.0, 0.5, 1.0].map(|x| at("steps(2, start)", x)), [500, 1000, 1000]);
        assert_eq!([0.0, 0.4, 1.0].map(|x| at("steps(3, jump-none)", x)), [0, 500, 1000]);
        assert_eq!([0.0, 0.5, 1.0].map(|x| at("steps(1, jump-both)", x)), [500, 500, 1000]);
        assert_eq!([0.25, 0.75].map(|x| at("linear(0, 0.2 50%, 1)", x)), [100, 600]);
        assert_eq!(ease("steps(4, start)").at(0.0, true), 0.0);
        assert!(["steps(0)", "steps(1, jump-none)", "cubic-bezier(2, 0, 0, 1)", "linear(1)", "bounce"].iter().all(|t| Ease::parse(single(&parse_values(t)).unwrap()).is_none()));
    }

    #[test]
    fn times() {
        let t = Timing { delay: 100.0, dur: 200.0, iter: 2.5, dir: 2, ..Timing::default() };
        let p = |x: f64| { let p = t.point(Some(x), false); (p.phase, p.turn, p.at) };
        assert_eq!(p(0.0), (0, 0.0, None));
        assert_eq!(p(150.0), (1, 0.0, Some(0.25)));
        assert_eq!(p(350.0), (1, 1.0, Some(0.75)));
        assert_eq!(p(600.0), (2, 2.0, None));
        let both = Timing { fill: 3, ..t };
        assert_eq!(both.point(Some(900.0), false).at, Some(0.5));
        assert_eq!(both.point(Some(-5.0), false).at, Some(0.0));
        assert_eq!(Timing { dur: 0.0, fill: 1, ..Timing::default() }.point(Some(0.0), false).at, Some(1.0));
    }

    #[test]
    fn turns_between_lists() {
        let list = |v: &[Turn]| -> Rc<[Turn]> { v.into() };
        let m = |a: &[Turn], b: &[Turn], k: f32| compose(&*list(a).mix(&list(b), k).unwrap(), 100.0, 50.0).map(|v| crate::math::floor(v * 100.0 + 0.5) / 100.0);
        // un giro intero resta un giro intero
        assert_eq!(m(&[Turn::Spin(2, 0.0)], &[Turn::Spin(2, 360.0)], 0.25), [0.0, 1.0, -1.0, 0.0, 0.0, 0.0]);
        assert_eq!(m(&[], &[Turn::Move(Lp::pct(50.0), Lp::px(10.0)), Turn::Size(3.0, 3.0)], 0.5), [2.0, 0.0, 0.0, 2.0, 25.0, 5.0]);
        // forme diverse: matrici, per la strada più corta
        assert_eq!(m(&[Turn::Size(2.0, 2.0)], &[Turn::Spin(2, 90.0), Turn::Move(Lp::pct(100.0), Lp::ZERO)], 0.5), [1.06, 1.06, -1.06, 1.06, 0.0, 50.0]);
    }
}
