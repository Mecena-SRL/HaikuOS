//! Colori: nomi, `rgb()`, `hsl()`, `hwb()`, `lab()`, `oklch()`, `color()`, quelli calcolati da un altro (`from`),
//! `color-mix()` e le sfumature in uno spazio a scelta (CSS Color 4 e 5). Alla fine tutto diventa sRGB a 8 bit.

use super::syntax::{Cv, Tok};
use super::values::{keyword, math, single, split_commas, CalcVal, UnitCtx};
use crate::js::math::{atan2, cbrt, cos, pow, sin, sqrt};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use Space::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    pub fn is_transparent(&self) -> bool {
        self.a == 0
    }
}

// --- Spazi ---------------------------------------------------------------------------------------

type V = [f64; 3];
type M = [V; 3];

/// Uno spazio di colore. Gli RGB vanno da 0 a 1, le tinte sono in gradi, HSL, HWB e Lab arrivano a 100, OKLab a 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Space {
    Srgb,
    Linear,
    P3,
    A98,
    Pro,
    Rec,
    Xyz,
    Xyz50,
    Hsl,
    Hwb,
    Lab,
    Lch,
    Oklab,
    Oklch,
}

/// Come si passa da un colore all'altro: lo spazio, e la strada della tinta (0 breve, 1 lunga, 2 crescente, 3 decrescente).
pub type How = (Space, u8);

/// Dagli RGB senza curva a XYZ (D65; `PRO`: D50), da D65 a D50, da XYZ ai coni, dai coni a OKLab.
const SRGB: M = [[0.4123907992659595, 0.357584339383878, 0.1804807884018343], [0.21263900587151036, 0.715168678767756, 0.07219231536073371], [0.01933081871559185, 0.11919477979462599, 0.9505321522496606]];
const P3D: M = [[0.4865709486482162, 0.26566769316909306, 0.1982172852343625], [0.2289745640697488, 0.6917385218365064, 0.079286914093745], [0.0, 0.04511338185890264, 1.043944368900976]];
const ADOBE: M = [[0.5766690429101305, 0.1855582379065463, 0.1882286462349947], [0.29734497525053605, 0.6273635662554661, 0.07529145849399788], [0.02703136138641234, 0.07068885253582723, 0.9913375368376388]];
const REC: M = [[0.6369580483012914, 0.14461690358620832, 0.1688809751641721], [0.2627002120112671, 0.6779980715188708, 0.05930171646986196], [0.0, 0.028072693049087428, 1.060985057710791]];
const PRO: M = [[0.7977666449006423, 0.13518129740053308, 0.0313477341283922], [0.2880748288194013, 0.711835234241873, 0.00008993693872564], [0.0, 0.0, 0.8251046025104602]];
const D50: M = [[1.0479297925449969, 0.022946870601609652, -0.05019226628920524], [0.02962780877005599, 0.9904344267538799, -0.017073799063418826], [-0.009243040646204504, 0.015055191490298152, 0.7518742814281371]];
const CONES: M = [[0.819022437996703, 0.3619062600528904, -0.1288737815209879], [0.0329836539323885, 0.9292868615863434, 0.0361446663506424], [0.0481771893596242, 0.2642395317527308, 0.6335478284694309]];
const OK: M = [[0.210454268309314, 0.7936177747023054, -0.0040720430116193], [1.9779985324311684, -2.42859224204858, 0.450593709617411], [0.0259040424655478, 0.7827717124575296, -0.8086757549230774]];
/// Il bianco D50.
const WHITE: V = [0.9642956764295677, 1.0, 0.8251046025104602];

fn mul(m: &M, v: V) -> V {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

/// La terna che `mul` porta in `v`.
fn undo(m: &M, v: V) -> V {
    let det = |a: V, b: V, c: V| a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1]) + c[0] * (a[1] * b[2] - a[2] * b[1]);
    let [a, b, c] = [0, 1, 2].map(|i| [m[0][i], m[1][i], m[2][i]]);
    let d = det(a, b, c);
    [det(v, b, c) / d, det(a, v, c) / d, det(a, b, v) / d]
}

impl Space {
    fn named(k: &str) -> Option<Space> {
        Some(match k {
            "srgb" | "rgb" | "rgba" => Srgb,
            "srgb-linear" => Linear,
            "display-p3" => P3,
            "a98-rgb" => A98,
            "prophoto-rgb" => Pro,
            "rec2020" => Rec,
            "xyz" | "xyz-d65" => Xyz,
            "xyz-d50" => Xyz50,
            "hsl" | "hsla" => Hsl,
            "hwb" => Hwb,
            "lab" => Lab,
            "lch" => Lch,
            "oklab" => Oklab,
            "oklch" => Oklch,
            _ => return None,
        })
    }
    /// I nomi dei canali, e quanto vale il loro 100%.
    fn channels(self) -> (&'static str, V) {
        match self {
            Hsl => ("hsl", [360.0, 100.0, 100.0]),
            Hwb => ("hwb", [360.0, 100.0, 100.0]),
            Lab => ("lab", [100.0, 125.0, 125.0]),
            Lch => ("lch", [100.0, 150.0, 360.0]),
            Oklab => ("lab", [1.0, 0.4, 0.4]),
            Oklch => ("lch", [1.0, 0.4, 360.0]),
            Xyz | Xyz50 => ("xyz", [1.0; 3]),
            _ => ("rgb", [1.0; 3]),
        }
    }
    /// Quale canale è una tinta.
    fn hue(self) -> usize {
        match self { Hsl | Hwb => 0, Lch | Oklch => 2, _ => 3 }
    }
    /// Gli spazi di sempre: fra loro le sfumature si fanno in sRGB.
    fn old(self) -> bool {
        matches!(self, Srgb | Hsl | Hwb)
    }
    /// Lo spazio di partenza di chi conta con una tinta.
    fn base(self) -> Space {
        match self { Hsl | Hwb => Srgb, Lch => Lab, Oklch => Oklab, s => s }
    }
    /// Toglie la curva a un canale (`on`), o la rimette.
    fn curve(self, v: f64, on: bool) -> f64 {
        let x = v.abs();
        let y = match (self, on) {
            (Srgb | P3, true) => if x <= 0.04045 { x / 12.92 } else { pow((x + 0.055) / 1.055, 2.4) },
            (Srgb | P3, false) => if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * pow(x, 1.0 / 2.4) - 0.055 },
            (A98, on) => pow(x, if on { 563.0 / 256.0 } else { 256.0 / 563.0 }),
            (Pro, true) => if x <= 0.031_25 { x / 16.0 } else { pow(x, 1.8) },
            (Pro, false) => if x < 0.001_953_125 { x * 16.0 } else { pow(x, 1.0 / 1.8) },
            (Rec, true) => if x < 0.081_242_858_3 { x / 4.5 } else { pow((x + 0.099_296_826_8) / 1.099_296_826_8, 1.0 / 0.45) },
            (Rec, false) => if x <= 0.018_053_968_5 { x * 4.5 } else { 1.099_296_826_8 * pow(x, 0.45) - 0.099_296_826_8 },
            _ => x,
        };
        if v < 0.0 { -y } else { y }
    }
    fn rgb(self) -> &'static M {
        match self { P3 => &P3D, A98 => &ADOBE, Pro => &PRO, Rec => &REC, _ => &SRGB }
    }
    /// Da uno spazio senza tinta a XYZ D65.
    fn out(self, c: V) -> V {
        match self {
            Xyz => c,
            Xyz50 => undo(&D50, c),
            Oklab => undo(&CONES, undo(&OK, c).map(|v| v * v * v)),
            Lab => {
                let y = (c[0] + 16.0) / 116.0;
                let f = |t: f64| if t > 6.0 / 29.0 { t * t * t } else { (t - 4.0 / 29.0) * 108.0 / 841.0 };
                let v = [y + c[1] / 500.0, y, y - c[2] / 200.0].map(f);
                undo(&D50, [v[0] * WHITE[0], v[1], v[2] * WHITE[2]])
            }
            _ => {
                let v = mul(self.rgb(), c.map(|v| self.curve(v, true)));
                if self == Pro { undo(&D50, v) } else { v }
            }
        }
    }
    /// Da XYZ D65.
    fn from(self, v: V) -> V {
        match self {
            Xyz => v,
            Xyz50 => mul(&D50, v),
            Oklab => mul(&OK, mul(&CONES, v).map(cbrt)),
            Lab => {
                let v = mul(&D50, v);
                let f = |i: usize| { let t = v[i] / WHITE[i]; if t > 216.0 / 24389.0 { cbrt(t) } else { t * 841.0 / 108.0 + 4.0 / 29.0 } };
                [116.0 * f(1) - 16.0, 500.0 * (f(0) - f(1)), 200.0 * (f(1) - f(2))]
            }
            _ => undo(self.rgb(), if self == Pro { mul(&D50, v) } else { v }).map(|v| self.curve(v, false)),
        }
    }
    /// Da una tinta ai canali dello spazio di partenza.
    fn open(self, c: V) -> V {
        let pure = |s: f64, l: f64| [0.0, 8.0, 4.0].map(|n| {
            let k = (n + turn(c[0]) / 30.0) % 12.0;
            l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
        });
        match self {
            Hsl => pure(c[1] / 100.0, c[2] / 100.0),
            Hwb => {
                let (w, b) = (c[1] / 100.0, c[2] / 100.0);
                let k = (w + b).max(1.0);
                pure(1.0, 0.5).map(|v| v * (1.0 - (w + b) / k) + w / k)
            }
            Lch | Oklch => {
                let h = c[2] * core::f64::consts::PI / 180.0;
                [c[0], c[1] * cos(h), c[1] * sin(h)]
            }
            _ => c,
        }
    }
    /// Il contrario di `open`: la tinta di un grigio manca.
    fn shut(self, c: V) -> V {
        let gray = |flat: bool, h: f64| if flat { f64::NAN } else { turn(h) };
        match self {
            Hsl | Hwb => {
                let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
                let (d, l) = (hi - lo, (hi + lo) / 2.0);
                let h = if hi == c[0] { (c[1] - c[2]) / d } else if hi == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 };
                let h = gray(d < 1e-5, h * 60.0);
                if self == Hwb {
                    return [h, lo * 100.0, (1.0 - hi) * 100.0];
                }
                let room = l.min(1.0 - l);
                [h, if room < 1e-9 { 0.0 } else { (hi - l) / room * 100.0 }, l * 100.0]
            }
            Lch | Oklch => {
                let far = sqrt(c[1] * c[1] + c[2] * c[2]);
                [c[0], far, gray(far < if self == Lch { 0.0015 } else { 0.000_004 }, atan2(c[2], c[1]) * 180.0 / core::f64::consts::PI)]
            }
            _ => c,
        }
    }
}

/// Una tinta fra 0 e 360.
fn turn(h: f64) -> f64 {
    (h % 360.0 + 360.0) % 360.0
}

/// Un colore nel suo spazio, con l'opacità; NaN = un canale che manca.
#[derive(Debug, Clone, Copy)]
struct Val {
    s: Space,
    c: V,
    a: f64,
}

impl Val {
    fn to(self, s: Space) -> Val {
        if self.s == s {
            return self;
        }
        let (a, b) = (self.s.base(), s.base());
        let c = self.s.open(self.c.map(some));
        Val { s, c: s.shut(if a == b { c } else { b.from(a.out(c)) }), a: self.a }
    }
    /// Verso `o`, a `k` del percorso; l'opacità pesa i canali.
    fn blend(self, o: Val, k: f64, (s, way): How) -> Val {
        let (p, q) = (self.to(s), o.to(s));
        let a = p.a + (q.a - p.a) * k;
        let c = [0, 1, 2].map(|i| {
            // un canale che manca è quello dell'altro
            let (x, y) = (if p.c[i].is_nan() { q.c[i] } else { p.c[i] }, if q.c[i].is_nan() { p.c[i] } else { q.c[i] });
            if i == s.hue() {
                let d = turn(y) - turn(x);
                let d = match way {
                    0 => if d > 180.0 { d - 360.0 } else if d < -180.0 { d + 360.0 } else { d },
                    1 => if d > 0.0 && d < 180.0 { d - 360.0 } else if d > -180.0 && d <= 0.0 { d + 360.0 } else { d },
                    2 => if d < 0.0 { d + 360.0 } else { d },
                    _ => if d > 0.0 { d - 360.0 } else { d },
                };
                return x + d * k;
            }
            if a > 0.0 { (x * p.a * (1.0 - k) + y * q.a * k) / a } else { x + (y - x) * k }
        });
        Val { s, c, a }
    }
}

/// Un canale che manca vale zero.
fn some(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v }
}

impl From<Color> for Val {
    fn from(c: Color) -> Val {
        Val { s: Srgb, c: [c.r, c.g, c.b].map(|v| v as f64 / 255.0), a: c.a as f64 / 255.0 }
    }
}

impl From<Val> for Color {
    fn from(v: Val) -> Color {
        let [r, g, b] = v.to(Srgb).c.map(|v| clamp_u8(some(v) as f32 * 255.0));
        Color { r, g, b, a: clamp_u8(some(v.a) as f32 * 255.0) }
    }
}

// --- Lettura -------------------------------------------------------------------------------------

pub fn parse_color(v: &[Cv], current: Color) -> Option<Color> {
    match single(v)? {
        Cv::Tok(Tok::Ident(_)) => {
            let mut buf = [0; 40];
            match keyword(v, &mut buf) {
                "currentcolor" => Some(current),
                "transparent" => Some(Color::TRANSPARENT),
                n => named_color(n).or_else(|| system_color(n)),
            }
        }
        Cv::Tok(Tok::Hash(h, _)) => parse_hex(h),
        Cv::Func(f, args) => function(f, args, current).map(Color::from),
        _ => None,
    }
}

fn value(v: &[Cv], current: Color) -> Option<Val> {
    match single(v)? {
        Cv::Func(f, args) => function(f, args, current),
        _ => parse_color(v, current).map(Val::from),
    }
}

/// Un colore scritto come funzione.
fn function(f: &str, args: &[Cv], current: Color) -> Option<Val> {
    match f {
        "light-dark" => return value(split_commas(args).first()?, current),
        "color-mix" => return mix(args, current),
        _ => {}
    }
    let mut v: Vec<&Cv> = args.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let mut from = None;
    if v.first().is_some_and(|c| word(c, "from")) {
        from = Some(value(core::slice::from_ref(*v.get(1)?), current)?);
        v.drain(..2);
    }
    let space = match (f, v.first()?) {
        ("color", Cv::Tok(Tok::Ident(k))) => {
            let s = Space::named(&k.to_ascii_lowercase()).filter(|s| s.base() == *s && !matches!(s, Lab | Oklab))?;
            v.remove(0);
            s
        }
        _ => Space::named(f)?,
    };
    // `rgb()` conta fino a 255
    let whole = if f.starts_with("rgb") { 255.0 } else { 1.0 };
    let (names, full) = space.channels();
    let own = from.map(|c| { let c = c.to(space); (names, c.c.map(|x| x * whole), c.a) });
    let mut out = Val { s: space, c: [0.0; 3], a: own.map_or(1.0, |o| o.2) };
    let mut n = 0;
    for c in v {
        match (c, n) {
            (Cv::Tok(Tok::Comma | Tok::Delim('/')), _) => continue,
            (c, 0..3) => out.c[n] = channel(c, own, full[n] * whole)? / whole,
            (c, 3) => out.a = channel(c, own, 1.0)?.clamp(0.0, 1.0),
            _ => return None,
        }
        n += 1;
    }
    // la luce e la saturazione non escono dalla loro scala
    let (light, vivid) = match space { Hsl => (2, 1), Lab | Lch | Oklab | Oklch => (0, if space.hue() == 2 { 1 } else { 3 }), _ => (3, 3) };
    for (i, x) in out.c.iter_mut().enumerate() {
        *x = if i == light { x.clamp(0.0, full[i]) } else if i == vivid { x.max(0.0) } else { *x };
    }
    (n >= 3).then_some(out)
}

/// I canali del colore da cui si parte: nomi, valori e opacità.
type Own = Option<(&'static str, V, f64)>;

fn word(c: &Cv, k: &str) -> bool {
    matches!(c, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case(k))
}

/// Un canale: numero, percentuale di `full`, angolo in gradi, `none`, un canale del colore di partenza, un conto.
fn channel(c: &Cv, own: Own, full: f64) -> Option<f64> {
    Some(match c {
        Cv::Tok(Tok::Number(n, _)) => *n as f64,
        Cv::Tok(Tok::Percentage(p)) => *p as f64 / 100.0 * full,
        Cv::Tok(Tok::Dimension(n, u)) => *n as f64 * match &*u.to_ascii_lowercase() {
            "deg" => 1.0,
            "turn" => 360.0,
            "rad" => 180.0 / core::f64::consts::PI,
            "grad" => 0.9,
            _ => return None,
        },
        Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("none") => f64::NAN,
        Cv::Tok(Tok::Ident(k)) => {
            let (names, v, a) = own?;
            if k.eq_ignore_ascii_case("alpha") { a } else { v[names.find(&k.to_ascii_lowercase()).filter(|_| k.len() == 1)?] }
        }
        Cv::Func(f, args) => {
            let ctx = UnitCtx { font_size: 16.0, root_font_size: 16.0, vw: 0.0, vh: 0.0, room: (0.0, 0.0) };
            match math(f, &filled(args, own), &ctx)? {
                CalcVal::Num(n) => n as f64,
                CalcVal::Len(l) if l.px == 0.0 => l.pct as f64 / 100.0 * full,
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// Un conto coi numeri al posto dei nomi dei canali, e gli angoli in gradi.
fn filled(args: &[Cv], own: Own) -> Vec<Cv> {
    let one = |c: &Cv| match c {
        Cv::Func(f, a) => Cv::Func(f.clone(), filled(a, own)),
        Cv::Block(b, a) => Cv::Block(*b, filled(a, own)),
        Cv::Tok(Tok::Ident(_) | Tok::Dimension(..)) => channel(c, own, 1.0).map_or_else(|| c.clone(), |v| Cv::Tok(Tok::Number(some(v) as f32, false))),
        c => c.clone(),
    };
    args.iter().map(one).collect()
}

/// `in oklch longer hue`: lo spazio e la strada della tinta, cercati fra altre parole.
pub(super) fn method(v: &[Cv]) -> Option<How> {
    let mut it = v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).skip_while(|c| !word(c, "in")).skip(1);
    let Cv::Tok(Tok::Ident(k)) = it.next()? else { return None };
    let way = it.next().and_then(|c| ["shorter", "longer", "increasing", "decreasing"].iter().position(|w| word(c, w)));
    Some((Space::named(&k.to_ascii_lowercase())?, way.unwrap_or(0) as u8))
}

/// `color-mix(in spazio, A [p%], B [q%])`.
fn mix(args: &[Cv], current: Color) -> Option<Val> {
    let parts = split_commas(args);
    let (how, [a, b]) = (method(parts.first()?)?, parts.get(1..)?) else { return None };
    let side = |p: &[Cv]| {
        let (mut color, mut part) = (Vec::new(), None);
        for c in p {
            match c {
                Cv::Tok(Tok::Percentage(x)) => part = Some(*x as f64 / 100.0),
                Cv::Func(f, _) if Space::named(f).is_none() && channel(c, None, 1.0).is_some() => part = channel(c, None, 1.0),
                c => color.push(c.clone()),
            }
        }
        Some((value(&color, current)?, part))
    };
    let ((a, p), (b, q)) = (side(a)?, side(b)?);
    let (p, q) = match (p, q) { (None, None) => (0.5, 0.5), (Some(p), None) => (p, 1.0 - p), (None, Some(q)) => (1.0 - q, q), (Some(p), Some(q)) => (p, q) };
    let sum = p + q;
    if p < 0.0 || q < 0.0 || sum <= 0.0 {
        return None;
    }
    let mut m = a.blend(b, q / sum, how);
    // meno del 100% in tutto: il resto è trasparente
    m.a *= sum.min(1.0);
    Some(m)
}

/// Lo spazio in cui sfumano dei colori scritti così, se non lo dicono: OKLab, tranne per quelli di sempre.
pub(super) fn modern(v: &[Cv], current: Color) -> Option<How> {
    matches!(single(v)?, Cv::Func(..)).then(|| value(v, current)).flatten().filter(|c| !c.s.old()).map(|_| (Oklab, 0))
}

/// Le fermate di una sfumatura in un altro spazio: fra due ce ne vanno altre, perché chi disegna sfuma in sRGB.
pub fn steps(v: Vec<(f32, Color)>, how: How) -> Vec<(f32, Color)> {
    const N: usize = 32;
    if v.len() > 64 {
        return v;
    }
    let mut out = Vec::with_capacity(v.len() * N);
    for w in v.windows(2) {
        let ((x, a), (y, b)) = (w[0], w[1]);
        out.push(w[0]);
        // la strada lunga fa il giro anche fra due colori uguali
        if y > x && (a != b || how.1 == 1) {
            // più fitte agli estremi, dove un canale che parte da zero corre di più
            let at = |i: usize| (1.0 - cos(i as f64 / N as f64 * core::f64::consts::PI)) / 2.0;
            out.extend((1..N).map(at).map(|k| (x + (y - x) * k as f32, Color::from(Val::from(a).blend(b.into(), k, how)))));
        }
    }
    out.extend(v.last());
    out
}

/// Un colore come lo scrivono gli altri browser: l'opacità ha due cifre, o tre se due non bastano a ritrovarla.
pub fn color_text(c: Color) -> String {
    if c.a == 255 {
        return format!("rgb({}, {}, {})", c.r, c.g, c.b);
    }
    let a = c.a as f32 / 255.0;
    let near = |v: f32| crate::math::floor(v + 0.5);
    let two = near(a * 100.0) / 100.0;
    let a = if near(two * 255.0) as u8 == c.a { two } else { near(a * 1000.0) / 1000.0 };
    format!("rgba({}, {}, {}, {a})", c.r, c.g, c.b)
}

/// Colori di sistema (CSS Color 4 §6.2), tema chiaro.
fn system_color(n: &str) -> Option<Color> {
    Some(match n {
        "canvas" | "field" | "highlighttext" | "accentcolortext" | "selecteditemtext" | "window" => Color::WHITE,
        "canvastext" | "fieldtext" | "buttontext" | "marktext" | "windowtext" => Color::BLACK,
        "buttonface" | "threedface" => Color::rgb(0xef, 0xef, 0xef),
        "buttonborder" => Color::rgb(0x76, 0x76, 0x76),
        "linktext" => Color::rgb(0, 0, 0xee),
        "visitedtext" => Color::rgb(0x55, 0x1a, 0x8b),
        "activetext" => Color::rgb(255, 0, 0),
        "graytext" => Color::rgb(0x80, 0x80, 0x80),
        "mark" => Color::rgb(255, 255, 0),
        "highlight" | "accentcolor" | "selecteditem" => Color::rgb(0x1b, 0x5c, 0xd6),
        _ => return None,
    })
}

fn parse_hex(h: &str) -> Option<Color> {
    let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|x| x as u8)).collect::<Option<_>>()?;
    let dup = |x: u8| x * 17;
    Some(match d.len() {
        3 => Color { r: dup(d[0]), g: dup(d[1]), b: dup(d[2]), a: 255 },
        4 => Color { r: dup(d[0]), g: dup(d[1]), b: dup(d[2]), a: dup(d[3]) },
        6 => Color { r: d[0] * 16 + d[1], g: d[2] * 16 + d[3], b: d[4] * 16 + d[5], a: 255 },
        8 => Color { r: d[0] * 16 + d[1], g: d[2] * 16 + d[3], b: d[4] * 16 + d[5], a: d[6] * 16 + d[7] },
        _ => return None,
    })
}

fn clamp_u8(v: f32) -> u8 {
    let r = v + 0.5;
    if r <= 0.0 {
        0
    } else if r >= 255.0 {
        255
    } else {
        r as u8
    }
}

/// I 148 colori con nome di CSS Color 4.
pub fn named_color(n: &str) -> Option<Color> {
    const T: &[(&str, u32)] = &[
        ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
        ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
        ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
        ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
        ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
        ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
        ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
        ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc),
        ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b),
        ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1),
        ("darkviolet", 0x9400d3), ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969),
        ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0),
        ("forestgreen", 0x228b22), ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff),
        ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000),
        ("greenyellow", 0xadff2f), ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4),
        ("indianred", 0xcd5c5c), ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c),
        ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd),
        ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff),
        ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90),
        ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a), ("lightseagreen", 0x20b2aa),
        ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
        ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32),
        ("linen", 0xfaf0e6), ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
        ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db),
        ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a),
        ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970),
        ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5), ("navajowhite", 0xffdead),
        ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000), ("olivedrab", 0x6b8e23),
        ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa),
        ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5),
        ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb), ("plum", 0xdda0dd),
        ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399), ("red", 0xff0000),
        ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072),
        ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee), ("sienna", 0xa0522d),
        ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090),
        ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4),
        ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8), ("tomato", 0xff6347),
        ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3), ("white", 0xffffff),
        ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
    ];
    let i = T.binary_search_by(|(k, _)| (*k).cmp(n)).ok()?;
    let v = T[i].1;
    Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::syntax::parse_declarations;

    fn val(s: &str) -> Vec<Cv> {
        parse_declarations(&format!("x: {s}")).remove(0).value
    }

    #[test]
    fn colors() {
        let c = |s: &str| parse_color(&val(s), Color::rgb(1, 2, 3));
        assert_eq!(c("red"), Some(Color::rgb(255, 0, 0)));
        assert_eq!(c("RebeccaPurple"), Some(Color::rgb(0x66, 0x33, 0x99)));
        assert_eq!(c("#0f8"), Some(Color::rgb(0, 255, 0x88)));
        assert_eq!(c("#11223380"), Some(Color { r: 0x11, g: 0x22, b: 0x33, a: 0x80 }));
        assert_eq!(c("rgb(255, 0, 128)"), Some(Color::rgb(255, 0, 128)));
        assert_eq!(c("rgb(100% 0% 50% / 50%)"), Some(Color { r: 255, g: 0, b: 128, a: 128 }));
        assert_eq!(c("rgba(0,0,0,0.5)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("hsl(120, 100%, 50%)"), Some(Color::rgb(0, 255, 0)));
        assert_eq!(c("hsl(0deg 100% 25%)"), Some(Color::rgb(128, 0, 0)));
        // Rosso di Tailwind 4 (#fb2c36) e bianco/nero in oklch.
        let r = c("oklch(63.7% .237 25.331)").unwrap();
        assert!((r.r as i32 - 0xfb).abs() <= 2 && (r.g as i32 - 0x2c).abs() <= 3 && (r.b as i32 - 0x36).abs() <= 3, "{r:?}");
        assert_eq!(c("oklch(1 0 0)"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(c("oklab(0 0 0 / 50%)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("color-mix(in srgb, #ff0000 25%, #0000ff)"), Some(Color::rgb(64, 0, 191)));
        assert_eq!(c("color-mix(in oklab, #000 50%, transparent)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("currentColor"), Some(Color::rgb(1, 2, 3)));
        assert_eq!(c("transparent"), Some(Color::TRANSPARENT));
        assert_eq!(c("hwb(120 0% 0%)"), Some(Color::rgb(0, 255, 0)));
        assert_eq!(c("lab(100 0 0)"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(c("rgb(from red r g b / 50%)"), Some(Color { r: 255, g: 0, b: 0, a: 128 }));
        assert_eq!(c("light-dark(#fff, #000)"), Some(Color::WHITE));
        assert_eq!(c("rgb(0 0 0 / calc(1 / 2))"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("CanvasText"), Some(Color::BLACK));
        // come li dipinge Chromium, a meno di uno
        for (t, v) in [
            ("hsl(from #3366cc h s calc(l + 6))", [75, 120, 210]),
            ("oklch(from #3366cc calc(l + .1) c h)", [80, 133, 238]),
            ("lch(from teal calc(l + 20) c h)", [82, 181, 181]),
            ("lab(from #3366cc 70 a calc(b * -1))", [211, 162, 57]),
            ("hwb(from #3366cc h 10% b)", [26, 85, 204]),
            ("rgb(from #3366cc calc(r * .5) g calc(b + 20))", [26, 102, 224]),
            ("hsl(calc(100deg + 20deg) 50% 50%)", [64, 191, 64]),
            ("color(display-p3 .4 .6 .2)", [85, 155, 23]),
            ("color(prophoto-rgb .4 .6 .2)", [82, 178, 5]),
            ("color(a98-rgb .4 .6 .2)", [67, 154, 34]),
            ("color(rec2020 .4 .6 .2)", [74, 168, 41]),
            ("color-mix(in oklch, white, blue)", [115, 163, 255]),
            ("color-mix(in oklch longer hue, red, blue)", [0, 147, 0]),
            ("color-mix(in hsl, #aabbcc 30%, #112233)", [46, 80, 114]),
        ] {
            let k = c(t).unwrap();
            assert!([k.r, k.g, k.b].iter().zip(v).all(|(a, b)| a.abs_diff(b) <= 1), "{t}: {k:?}");
        }
        assert_eq!(c("color-mix(in oklch, red 30%, green 30%)").map(|k| k.a), Some(153));
        assert_eq!(c("color-mix(red 0%, blue 0%)"), None);
        assert_eq!(c("#12"), None);
        assert_eq!(c("notacolor"), None);
        // Tabella ordinata (ricerca binaria).
        assert_eq!(named_color("yellowgreen"), Some(Color::rgb(0x9a, 0xcd, 0x32)));
        assert_eq!(named_color("aliceblue"), Some(Color::rgb(0xf0, 0xf8, 0xff)));
    }
}
