//! `<canvas>` per gli script: `getContext("2d")` con quello che ricorda, percorsi, sfumature, motivi, testi e immagini.
//! Si disegna subito sul foglio (`crate::canvas`). Le classi che portano solo dati stanno in `canvas.js`.
use super::*;
use crate::canvas::{clear, Canvas, Way, BLACK, OPS};
use crate::css::color::{color_text, parse_color};
use crate::css::props::{self, P as Prop};
use crate::css::style::ComputedStyle;
use crate::css::syntax::{parse_value, parse_values, Cv, Tok};
use crate::css::values::Color;
use crate::font::{Face, Want};
use crate::image::Pic;
use crate::js::math;
use crate::math::{ceil, floor, hypot};
use crate::mem::Meter;
use crate::raster::{over, premul, put, resize, scale_of, Gradient, Kind as Shape, ID, M};
use crate::svg::draw::{coverage, juts, line, moved, pour, text, Sheet};
use crate::svg::path::{self, Path, Pen, Poly, Seg, P};
use crate::svg::{turned, Ink, Paint, Run, Text, Tile};
use alloc::format;
use alloc::sync::Arc;
use core::cell::{OnceCell, RefCell};
use core::f64::consts::{PI, TAU};
use prisma::image::{encode, Format};

/// Dallo spazio di chi disegna al foglio, coi decimali degli script.
type Map = [f64; 6];
const ONE: Map = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn by(m: &Map, n: &Map) -> Map {
    [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3], m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]]
}
/// Un punto dello script sul foglio; lontano quanto basta perché i conti restino finiti.
fn seen(m: &Map, x: f64, y: f64) -> P {
    let far = |v: f64| v.max(-1e18).min(1e18) as f32;
    (far(m[0] * x + m[2] * y + m[4]), far(m[1] * x + m[3] * y + m[5]))
}
fn low(m: &Map) -> M {
    m.map(|v| v as f32)
}
fn back(m: &Map) -> Option<Map> {
    let d = m[0] * m[3] - m[1] * m[2];
    let r = [m[3] / d, -m[1] / d, -m[2] / d, m[0] / d, (m[2] * m[5] - m[3] * m[4]) / d, (m[1] * m[4] - m[0] * m[5]) / d];
    r.iter().all(|v| v.is_finite()).then_some(r)
}

// ── Quello che si è scelto ──────────────────────────────────────────────────────────────────────

const ANY: f64 = f64::MAX;
const TINY: f64 = f64::MIN_POSITIVE;
/// Le proprietà che sono numeri: nome, valore all'inizio, e fra quali valori (gli altri non contano).
static NUMS: &[(&str, f64, f64, f64)] = &[
    ("globalAlpha", 1.0, 0.0, 1.0), ("lineWidth", 1.0, TINY, ANY), ("miterLimit", 10.0, TINY, ANY), ("lineDashOffset", 0.0, -ANY, ANY),
    ("shadowBlur", 0.0, 0.0, ANY), ("shadowOffsetX", 0.0, -ANY, ANY), ("shadowOffsetY", 0.0, -ANY, ANY),
];
const ALPHA: usize = 0;
const WIDTH: usize = 1;
const MITER: usize = 2;
const DASH_AT: usize = 3;
const BLUR: usize = 4;
const OFF: usize = 5;

/// Quelle che sono una parola di un elenco: all'inizio vale la prima.
static WORDS: &[(&str, &[&str])] = &[
    ("globalCompositeOperation", OPS),
    ("lineCap", &["butt", "round", "square"]),
    ("lineJoin", &["miter", "round", "bevel"]),
    ("textAlign", &["start", "end", "left", "right", "center"]),
    ("textBaseline", &["alphabetic", "top", "hanging", "middle", "ideographic", "bottom"]),
    ("direction", &["inherit", "ltr", "rtl"]),
    ("imageSmoothingQuality", &["low", "medium", "high"]),
    ("fontKerning", &["auto", "normal", "none"]),
    ("fontStretch", &["normal", "ultra-condensed", "extra-condensed", "condensed", "semi-condensed", "semi-expanded", "expanded", "extra-expanded", "ultra-expanded"]),
    ("fontVariantCaps", &["normal", "small-caps", "all-small-caps", "petite-caps", "all-petite-caps", "unicase", "titling-caps"]),
    ("textRendering", &["auto", "optimizeSpeed", "optimizeLegibility", "geometricPrecision"]),
];
const OP: usize = 0;
const CAP: usize = 1;
const JOIN: usize = 2;
const ALIGN: usize = 3;
const BASE: usize = 4;
const DIR: usize = 5;
/// Da qui in poi cambiano il carattere.
const FONT: usize = 7;
const FONT_PROPS: [Prop; 4] = [Prop::FontKerning, Prop::FontStretch, Prop::FontVariantCaps, Prop::TextRendering];

/// Un `font` letto: com'è scritto, come si rilegge, e il suo stile.
struct Type {
    said: Str,
    text: String,
    style: ComputedStyle,
}

/// Con che cosa si riempie o si traccia: un colore, o l'oggetto (sfumatura o motivo) dato dalla pagina.
#[derive(Clone)]
enum Dye {
    Flat(Color),
    Of(O),
}

/// Quello che `save` mette da parte.
#[derive(Clone)]
struct Look {
    m: Map,
    /// Dove si disegna: un riquadro di pixel, e quanto lascia passare ognuno (tutto, se non c'è).
    cut: [i32; 4],
    veil: Option<Rc<Vec<u8>>>,
    /// `fillStyle` e `strokeStyle`
    dyes: [Dye; 2],
    nums: [f64; NUMS.len()],
    words: [u8; WORDS.len()],
    dash: Rc<Vec<f64>>,
    shade: Color,
    font: Rc<Type>,
    /// `letterSpacing` e `wordSpacing`: come sono scritti, e in px.
    gaps: [(Str, f32); 2],
    smooth: bool,
}

impl Look {
    fn new((w, h): (i32, i32), font: Rc<Type>) -> Look {
        let gap = || ("0px".into(), 0.0);
        let mut nums = [0.0; NUMS.len()];
        nums.iter_mut().zip(NUMS).for_each(|(v, n)| *v = n.1);
        Look { m: ONE, cut: [0, 0, w, h], veil: None, dyes: [Dye::Flat(Color::BLACK), Dye::Flat(Color::BLACK)], nums, words: [0; WORDS.len()], dash: Rc::default(), shade: Color::TRANSPARENT, font, gaps: [gap(), gap()], smooth: true }
    }
    fn pen(&self) -> Pen {
        let dash = self.dash.iter().map(|v| *v as f32).collect();
        Pen { width: self.nums[WIDTH] as f32, cap: self.words[CAP], join: self.words[JOIN], miter: self.nums[MITER] as f32, dash, dash_at: self.nums[DASH_AT] as f32 }
    }
}

/// Un foglio e quello che gli script hanno scelto per disegnarci.
pub struct Sketch {
    pub sheet: Rc<Canvas>,
    now: Look,
    past: Vec<Look>,
    /// Il percorso in corso, ogni pezzo già visto dalla matrice di quando è nato.
    path: Path,
}

impl Sketch {
    /// Da capo: foglio vuoto, e niente di quello che si era scelto.
    fn restart(&mut self, size: (u32, u32), font: Rc<Type>, free: Free) {
        self.sheet.reset(size.0, size.1, free);
        self.now = Look::new(self.sheet.size(), font);
        (self.past, self.path) = Default::default();
    }
}

/// La chiave del foglio di un `<canvas>` fra le immagini della pagina.
pub fn key(n: NodeId) -> String {
    format!("canvas:{n}")
}

/// Un'immagine in pixel, a una certa misura; di un'animazione, quale fotogramma.
struct Shot {
    pic: Pic,
    frame: u32,
    size: (u32, u32),
    px: Rc<Vec<u32>>,
}

/// I fogli della pagina, e quello che chi disegna ritrova pronto.
#[derive(Default)]
pub struct Easel {
    pub sheets: BTreeMap<NodeId, Rc<RefCell<Sketch>>>,
    /// Un foglio della pagina è cambiato.
    pub drew: bool,
    /// Gli ultimi colori e caratteri scritti dagli script, e le ultime immagini copiate.
    hues: Vec<(Str, Option<Color>)>,
    types: Vec<Rc<Type>>,
    shots: Vec<Shot>,
}

impl Easel {
    /// Sfumature e motivi scelti per il foglio di `n`.
    pub fn mark(&self, n: NodeId, st: &mut Marks) {
        let Some(s) = self.sheets.get(&n) else { return };
        let s = s.borrow();
        st.extend(s.past.iter().chain([&s.now]).flat_map(|l| &l.dyes).filter_map(|d| if let Dye::Of(o) = d { Some(*o) } else { None }));
    }
}

impl Host {
    /// `width` e `height` di un `<canvas>`.
    fn area(&self, n: NodeId) -> (u32, u32) {
        let side = |k: &str, or: i32| self.attr(n, k).and_then(faces::int).filter(|v| *v >= 0).unwrap_or(or) as u32;
        (side("width", 300), side("height", 150))
    }
    /// Un colore scritto da uno script.
    fn hue(&mut self, s: &Str) -> Option<Color> {
        if let Some(h) = self.easel.hues.iter().find(|h| h.0 == *s) {
            return h.1;
        }
        // un colore non è mai così lungo
        if s.bytes() > 200 {
            return None;
        }
        self.doc.toil(8);
        let c = parse_color(&parse_values(s.as_str()), Color::BLACK);
        if self.easel.hues.len() == 16 {
            self.easel.hues.remove(0);
        }
        self.easel.hues.push((s.clone(), c));
        c
    }
}

impl Interp {
    /// Il nome della nativa in corso, senza `get` e `set`.
    pub fn called(&self) -> &'static str {
        let n = self.callee.map_or("", |c| if let Kind::Native(d) = self.heap[c].kind { d.0 } else { "" });
        n.strip_prefix("get ").or_else(|| n.strip_prefix("set ")).unwrap_or(n)
    }
    /// Il carattere scritto in `s`, per il foglio di `n`; `None` se non va.
    fn typeface(&mut self, n: NodeId, s: &Str) -> Option<Rc<Type>> {
        if let Some(t) = self.host.easel.types.iter().find(|t| t.said == *s) {
            return Some(t.clone());
        }
        if s.bytes() > 2000 {
            return None;
        }
        let v = parse_value(self.host.css(s.as_str()))?;
        let own = loose(&v);
        let size = if own { self.host.style_of(n, 0).map_or(10.0, |s| s.font_size) } else { 10.0 };
        let style = props::font(v, size)?;
        let caps = if style.font_features.iter().any(|f| f.0 == *b"smcp") { "small-caps " } else { "" };
        let weight = match style.font_weight { 400 => String::new(), 700 => "bold ".into(), w => format!("{w} ") };
        let text = format!("{}{caps}{weight}{} {}", if style.italic { "italic " } else { "" }, computed::px(style.font_size), computed::families(&style.font_family));
        let t = Rc::new(Type { said: s.clone(), text, style });
        if !own {
            let all = &mut self.host.easel.types;
            if all.len() == 32 {
                all.remove(0);
            }
            all.push(t.clone());
        }
        Some(t)
    }
    fn plain_type(&mut self, n: NodeId) -> Rc<Type> {
        self.typeface(n, &"10px sans-serif".into()).unwrap_or_else(|| Rc::new(Type { said: "".into(), text: String::new(), style: ComputedStyle::initial() }))
    }
    /// Il foglio di un `<canvas>`: nasce alla prima richiesta.
    fn sketch(&mut self, n: NodeId) -> Rc<RefCell<Sketch>> {
        if let Some(s) = self.host.easel.sheets.get(&n) {
            return s.clone();
        }
        let ((w, h), font) = (self.host.area(n), self.plain_type(n));
        let sheet = Rc::new(Canvas::new(w, h, self.limit().free));
        self.heap.since += sheet.px().len() / 8;
        let s = Rc::new(RefCell::new(Sketch { now: Look::new(sheet.size(), font), sheet: sheet.clone(), past: Vec::new(), path: Path::default() }));
        self.host.easel.sheets.insert(n, s.clone());
        self.host.show.images.insert(key(n), Pic::Canvas(sheet));
        if self.host.live(n) {
            self.host.touch();
        }
        s
    }
    /// `width` o `height` riscritti, anche uguali: il foglio ricomincia.
    pub fn renew_sheet(&mut self, n: NodeId) {
        let Some(s) = self.host.easel.sheets.get(&n).cloned() else { return };
        let (size, font, free) = (self.host.area(n), self.plain_type(n), self.limit().free);
        s.borrow_mut().restart(size, font, free);
        self.heap.since += s.borrow().sheet.px().len() / 8;
        self.host.easel.drew |= self.host.live(n);
    }

    /// Disegna sul foglio di `n` nel modo scelto: `f` lavora dentro `area`, su un foglio che ha l'angolo dove gli si dice.
    fn ink(&mut self, n: NodeId, s: &Sketch, area: [f32; 4], f: &mut dyn FnMut(&mut Sheet, i32, i32)) {
        let (l, (w, h)) = (&s.now, s.sheet.size());
        let k = Meter::new(self.limit().free, w as usize * h as usize);
        let [blur, x, y] = [BLUR, OFF, OFF + 1].map(|i| l.nums[i] as f32);
        let way = Way { op: l.words[OP], shade: premul(l.shade), blur, off: (x, y), solid: s.sheet.solid.get() };
        self.on_sheet(n, &s.sheet, k, |p| {
            (p.cut, p.veil, p.alpha) = (l.cut, l.veil.clone(), (l.nums[ALPHA] * 255.0 + 0.5) as u32);
            way.lay(p, area, f);
        });
    }
    fn on_sheet(&mut self, n: NodeId, s: &Canvas, k: Meter, f: impl FnOnce(&mut Sheet)) {
        let had = k.left();
        s.draw(&k, f);
        self.host.doc.toil((had - k.left()) as usize / 16);
        self.host.easel.drew |= self.host.live(n);
    }
    /// Con che cosa si riempie (0) o si traccia (1); quello che non si può vedere non dipinge niente.
    fn dye(&self, s: &Sketch, i: usize) -> Paint {
        match &s.now.dyes[i] {
            Dye::Flat(c) => Paint::Flat(*c),
            Dye::Of(o) => match self.ex(&(*o).into()) {
                Some(Ex::Gradient(g)) if !g.stops.is_empty() && g.m.iter().take(4).any(|v| *v != 0.0) => Paint::Gradient(g.clone()),
                Some(Ex::Tile(t, taint)) => {
                    s.sheet.taint.set(s.sheet.taint.get() || *taint);
                    Paint::Tile(if t.near == s.now.smooth { Rc::new(Tile { near: !s.now.smooth, ..(**t).clone() }) } else { t.clone() })
                }
                _ => Paint::None,
            },
        }
    }
}

/// Un carattere che dipende da quello del `<canvas>`: non tutto è in pixel.
fn loose(v: &[Cv]) -> bool {
    v.iter().any(|c| match c {
        Cv::Tok(Tok::Percentage(_)) => true,
        Cv::Tok(Tok::Dimension(_, u)) => !u.eq_ignore_ascii_case("px"),
        Cv::Tok(Tok::Ident(i)) => i.eq_ignore_ascii_case("larger") || i.eq_ignore_ascii_case("smaller"),
        Cv::Func(_, a) => loose(a),
        _ => false,
    })
}
/// Il `<canvas>` di un contesto, col suo foglio.
fn sketch(it: &mut Interp, t: &Value) -> Result<(NodeId, Rc<RefCell<Sketch>>), Value> {
    match it.ex(t) {
        Some(Ex::Canvas(n)) => {
            let n = *n;
            Ok((n, it.sketch(n)))
        }
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
fn failed<X>(it: &mut Interp, kind: &str, why: &str) -> Result<X, Value> {
    let (f, class) = match it.called() {
        "sizeOf" | "copySheet" => ("createImageBitmap", "Window"),
        k @ ("getContext" | "transferControlToOffscreen") => (k, "HTMLCanvasElement"),
        k @ "addColorStop" => (k, "CanvasGradient"),
        k => (k, "CanvasRenderingContext2D"),
    };
    let m = brief!("Failed to execute '{f}' on '{class}': {why}");
    if kind == "TypeError" || kind == "RangeError" { it.fail(kind, &m) } else { it.dom_error(kind, &m) }
}
fn enough(it: &mut Interp, a: &[Value], n: usize) -> Result<(), Value> {
    if a.len() < n { failed(it, "TypeError", &brief!("{n} argument{} required, but only {} present.", if n > 1 { "s" } else { "" }, a.len())) } else { Ok(()) }
}
/// I primi `N` numeri di una chiamata; `None` se uno non è finito.
fn floats<const N: usize>(it: &mut Interp, a: &[Value]) -> Result<Option<[f64; N]>, Value> {
    enough(it, a, N)?;
    let mut v = [0.0; N];
    for (v, a) in v.iter_mut().zip(a) {
        *v = it.to_num(a)?;
    }
    Ok(v.iter().all(|v| v.is_finite()).then_some(v))
}
fn real<const N: usize>(it: &mut Interp, a: &[Value]) -> Result<[f64; N], Value> {
    match floats(it, a)? {
        Some(v) => Ok(v),
        None => failed(it, "TypeError", "The provided double value is non-finite."),
    }
}
/// Una matrice data da uno script: `DOMMatrix`, o un oggetto con `a`…`f` o `m11`…
fn matrix(it: &mut Interp, v: &Value) -> Result<Map, Value> {
    let mut m = ONE;
    if v.is_nil() {
        return Ok(m);
    }
    if v.obj().is_none() {
        return failed(it, "TypeError", "The provided value is not of type 'DOMMatrixInit'.");
    }
    for (m, (k, long)) in m.iter_mut().zip([("a", "m11"), ("b", "m12"), ("c", "m21"), ("d", "m22"), ("e", "m41"), ("f", "m42")]) {
        let (x, y) = (it.get(v, k)?, it.get(v, long)?);
        let x = if x.is_undef() { None } else { Some(it.to_num(&x)?) };
        let y = if y.is_undef() { x } else { Some(it.to_num(&y)?) };
        if x.is_some_and(|x| x == x && y != Some(x)) {
            return failed(it, "TypeError", "Property mismatch on matrix initialization.");
        }
        *m = y.unwrap_or(*m);
    }
    Ok(m)
}

macro_rules! both {
    ($get:expr, $set:expr, $($n:literal)*) => { &[$(Def(concat!("get ", $n), 0, $get), Def(concat!("set ", $n), 1, $set)),*] };
}
pub static NUMBERS: &[Def] = both!(num_get, num_set, "globalAlpha" "lineWidth" "miterLimit" "lineDashOffset" "shadowBlur" "shadowOffsetX" "shadowOffsetY");
pub static KEYWORDS: &[Def] = both!(word_get, word_set, "globalCompositeOperation" "lineCap" "lineJoin" "textAlign" "textBaseline" "direction" "imageSmoothingQuality" "fontKerning" "fontStretch" "fontVariantCaps" "textRendering");

fn num_get(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (k, c) = (it.called(), sketch(it, t)?.1);
    let v = NUMS.iter().zip(&c.borrow().now.nums).find(|n| n.0 .0 == k).map_or(0.0, |n| *n.1);
    Ok(Value::num(v))
}
fn num_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (k, c, v) = (it.called(), sketch(it, t)?.1, it.to_num(arg(a, 0))?);
    if let Some(n) = NUMS.iter().zip(&mut c.borrow_mut().now.nums).find(|n| n.0 .0 == k && (n.0 .2..=n.0 .3).contains(&v)) {
        *n.1 = v;
    }
    Ok(Value::Undef)
}
fn word_get(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (k, c) = (it.called(), sketch(it, t)?.1);
    let v = WORDS.iter().zip(&c.borrow().now.words).find(|n| n.0 .0 == k).map_or("", |n| n.0 .1[*n.1 as usize]);
    Ok(v.into())
}
fn word_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (k, c, v) = (it.called(), sketch(it, t)?.1, it.arg_str(a, 0)?);
    if let Some((w, at)) = WORDS.iter().zip(&mut c.borrow_mut().now.words).find(|n| n.0 .0 == k) {
        if let Some(i) = w.1.iter().position(|w| *w == v.as_str()) {
            *at = i as u8;
        }
    }
    Ok(Value::Undef)
}
fn hue_text(c: Color) -> String {
    if c.a == 255 { format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b) } else { color_text(c) }
}
fn dye_get(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (i, c) = ((it.called() == "strokeStyle") as usize, sketch(it, t)?.1);
    let d = c.borrow().now.dyes[i].clone();
    Ok(match d {
        Dye::Flat(c) => hue_text(c).into(),
        Dye::Of(o) => o.into(),
    })
}
fn dye_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (i, (n, c)) = ((it.called() == "strokeStyle") as usize, sketch(it, t)?);
    let d = match (it.ex(arg(a, 0)), arg(a, 0)) {
        (Some(Ex::Gradient(_) | Ex::Tile(..)), Value::Obj(o)) => Dye::Of(*o),
        (_, v) => match color(it, n, v)? {
            Some(c) => Dye::Flat(c),
            None => return Ok(Value::Undef),
        },
    };
    c.borrow_mut().now.dyes[i] = d;
    Ok(Value::Undef)
}
fn color(it: &mut Interp, n: NodeId, v: &Value) -> Result<Option<Color>, Value> {
    let s = it.to_str(v)?;
    if s.as_str().eq_ignore_ascii_case("currentcolor") {
        return Ok(Some(it.host.style_of(n, 0).map_or(Color::BLACK, |s| s.color)));
    }
    Ok(it.host.hue(&s))
}
fn gap_get(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (i, c) = ((it.called() == "wordSpacing") as usize, sketch(it, t)?.1);
    let s = c.borrow().now.gaps[i].0.clone();
    Ok(s.into())
}
fn gap_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (i, c, s) = ((it.called() == "wordSpacing") as usize, sketch(it, t)?.1, it.arg_str(a, 0)?);
    let mut c = c.borrow_mut();
    let mut st = c.now.font.style.clone();
    // qui vanno solo le lunghezze
    if s.bytes() < 100 && !s.as_str().contains('%') && !s.as_str().trim().eq_ignore_ascii_case("normal") && props::say(&mut st, if i == 0 { Prop::LetterSpacing } else { Prop::WordSpacing }, s.as_str()) {
        c.now.gaps[i] = (s, if i == 0 { st.letter_spacing } else { st.word_spacing });
    }
    Ok(Value::Undef)
}
fn transform(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (name, c) = (it.called(), sketch(it, t)?.1);
    let m = match name {
        "resetTransform" => Some(ONE),
        "setTransform" if a.len() < 6 => Some(matrix(it, arg(a, 0))?),
        "rotate" => floats::<1>(it, a)?.map(|[r]| {
            let (s, c) = (math::sin(r), math::cos(r));
            [c, s, -s, c, 0.0, 0.0]
        }),
        "scale" => floats::<2>(it, a)?.map(|[x, y]| [x, 0.0, 0.0, y, 0.0, 0.0]),
        "translate" => floats::<2>(it, a)?.map(|[x, y]| [1.0, 0.0, 0.0, 1.0, x, y]),
        _ => floats::<6>(it, a)?,
    };
    if let Some(m) = m.filter(|m| m.iter().all(|v| v.is_finite())) {
        let l = &mut c.borrow_mut().now;
        l.m = if name.ends_with("Transform") { m } else { by(&l.m, &m) };
    }
    Ok(Value::Undef)
}

// ── Percorsi ────────────────────────────────────────────────────────────────────────────────────

/// Dove comincia l'ultima figura.
fn start(p: &Path) -> P {
    p.0.iter().rev().find_map(|s| if let Seg::Move(q) = s { Some(*q) } else { None }).unwrap_or_default()
}
/// La penna pronta a tracciare: dopo una figura chiusa riparte dal suo inizio; senza figure ne comincia una in `q`.
fn ready(p: &mut Path, q: P) -> P {
    let at = match p.0.last() {
        None => q,
        Some(Seg::Close) => start(p),
        Some(Seg::Move(q) | Seg::Line(q) | Seg::Quad(_, q) | Seg::Cubic(_, _, q)) => return *q,
    };
    p.0.push(Seg::Move(at));
    at
}
/// Un rettangolo dato da angolo e misure.
fn frame([x, y, w, h]: [f64; 4], m: &Map) -> Path {
    Path(alloc::vec![Seg::Move(seen(m, x, y)), Seg::Line(seen(m, x + w, y)), Seg::Line(seen(m, x + w, y + h)), Seg::Line(seen(m, x, y + h)), Seg::Close])
}
/// Allunga un percorso visto da `m`: `v` sono i numeri della chiamata, `ccw` gli archi in senso antiorario.
fn extend(p: &mut Path, m: &Map, name: &str, v: &[f64; 8], ccw: bool, r: [(f64, f64); 4]) {
    let q = |i: usize| seen(m, v[i], v[i + 1]);
    match name {
        "closePath" => if !matches!(p.0.last(), None | Some(Seg::Move(_) | Seg::Close)) {
            p.0.push(Seg::Close);
        },
        "moveTo" => match p.0.last_mut() {
            Some(Seg::Move(at)) => *at = q(0),
            _ => p.0.push(Seg::Move(q(0))),
        },
        "lineTo" => {
            let new = p.0.is_empty();
            ready(p, q(0));
            if !new {
                p.0.push(Seg::Line(q(0)));
            }
        }
        "quadraticCurveTo" => {
            ready(p, q(0));
            p.0.push(Seg::Quad(q(0), q(2)));
        }
        "bezierCurveTo" => {
            ready(p, q(0));
            p.0.push(Seg::Cubic(q(0), q(2), q(4)));
        }
        "rect" => p.0.extend(frame([v[0], v[1], v[2], v[3]], m).0),
        "roundRect" => {
            let turn = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
            let b = path::round_rect(0.0, 0.0, v[2].abs() as f32, v[3].abs() as f32, r.map(|r| (r.0 as f32, r.1 as f32)));
            p.0.extend(b.seen(&low(&by(m, &[turn(v[2]), 0.0, 0.0, turn(v[3]), v[0], v[1]]))).0);
        }
        "arcTo" => {
            let at = ready(p, q(0));
            let Some(b) = back(m) else { return };
            // i due lati che partono dall'angolo, lunghi uno
            let side = |x: f64, y: f64| {
                let (x, y) = (x - v[0], y - v[1]);
                let l = math::sqrt(x * x + y * y);
                (x / l, y / l)
            };
            let (x, y) = (at.0 as f64, at.1 as f64);
            let (a, b) = (side(b[0] * x + b[2] * y + b[4], b[1] * x + b[3] * y + b[5]), side(v[2], v[3]));
            let (cross, dot) = (a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1);
            let r = v[4];
            if r == 0.0 || !(cross.abs() > 1e-6) {
                return p.0.push(Seg::Line(q(0)));
            }
            let (d, s) = (r * (1.0 + dot) / cross.abs(), if cross > 0.0 { r } else { -r });
            let (x, y) = (v[0] + a.0 * d, v[1] + a.1 * d);
            let (cx, cy) = (x - a.1 * s, y + a.0 * s);
            let t0 = math::atan2(y - cy, x - cx);
            let dt = math::atan2(v[1] + b.1 * d - cy, v[0] + b.0 * d - cx) - t0;
            let dt = if dt > PI { dt - TAU } else if dt < -PI { dt + TAU } else { dt };
            p.0.push(Seg::Line(seen(m, x, y)));
            path::turn(p, &low(&by(m, &[r, 0.0, 0.0, r, cx, cy])), t0 as f32, dt as f32, None);
        }
        // `arc` ed `ellipse`
        _ => {
            let [x, y, rx, ry, rot, a, b, _] = if name == "arc" { [v[0], v[1], v[2], v[2], 0.0, v[3], v[4], 0.0] } else { *v };
            let d = if ccw { a - b } else { b - a };
            let d = if d >= TAU { TAU } else if d < 0.0 { TAU - -d % TAU } else { d };
            let (s, c) = (math::sin(rot), math::cos(rot));
            let e = by(m, &[rx * c, rx * s, -ry * s, ry * c, x, y]);
            let at = seen(&e, math::cos(a), math::sin(a));
            let new = p.0.is_empty();
            if ready(p, at) != at && !new {
                p.0.push(Seg::Line(at));
            }
            if d > 0.0 {
                path::turn(p, &low(&e), (a % TAU) as f32, if ccw { -d } else { d } as f32, None);
            }
        }
    }
}
/// I raggi di `roundRect`: da uno a quattro, numeri o punti.
fn radii(it: &mut Interp, v: &Value) -> Result<Option<[(f64, f64); 4]>, Value> {
    let many = match v.obj() {
        Some(_) if it.get(v, "@@iterator")?.is_undef() => alloc::vec![v.clone()],
        Some(_) => it.list(v)?,
        None => alloc::vec![if v.is_undef() { Value::Int(0) } else { v.clone() }],
    };
    if !(1..=4).contains(&many.len()) {
        return failed(it, "RangeError", &brief!("{} radii provided. Between one and four radii are necessary.", many.len()));
    }
    let mut r = Vec::new();
    for v in &many {
        let one = if v.obj().is_some() {
            let (x, y) = (it.get(v, "x")?, it.get(v, "y")?);
            let mut n = |v: Value| if v.is_undef() { Ok(0.0) } else { it.to_num(&v) };
            (n(x)?, n(y)?)
        } else {
            let n = it.to_num(v)?;
            (n, n)
        };
        if one.0 < 0.0 || one.1 < 0.0 {
            return failed(it, "RangeError", &brief!("Radius value {} is negative.", if one.0 < 0.0 { one.0 } else { one.1 }));
        }
        r.push(one);
    }
    let r = [r[0], r[1 % r.len()], r[2 % r.len()], if r.len() == 4 { r[3] } else { r[1 % r.len()] }];
    Ok(r.iter().all(|r| r.0.is_finite() && r.1.is_finite()).then_some(r))
}
/// Le funzioni che allungano un percorso, di un foglio o di un `Path2D`.
fn trace(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let name = it.called();
    let n = match name { "closePath" => 0, "moveTo" | "lineTo" => 2, "arc" | "arcTo" => 5, "bezierCurveTo" => 6, "ellipse" => 7, _ => 4 };
    enough(it, a, n)?;
    // prima i valori, che possono chiamare la pagina
    let mut v = [0.0; 8];
    for (v, a) in v.iter_mut().zip(&a[..n]) {
        *v = it.to_num(a)?;
    }
    let r = if name == "roundRect" { radii(it, arg(a, 4))? } else { Some([(0.0, 0.0); 4]) };
    let (Some(r), true) = (r, v.iter().all(|v| v.is_finite())) else { return Ok(Value::Undef) };
    let bad = match name { "arc" => (v[2] < 0.0).then_some(("", v[2])), "arcTo" => (v[4] < 0.0).then_some(("", v[4])), "ellipse" => (v[2] < 0.0).then_some(("major-axis ", v[2])).or((v[3] < 0.0).then_some(("minor-axis ", v[3]))), _ => None };
    if let Some((k, r)) = bad {
        return failed(it, "IndexSizeError", &brief!("The {k}radius provided ({r}) is negative."));
    }
    let ccw = n > 4 && truthy(arg(a, n));
    if let Some(Ex::Path(p)) = it.ex(t) {
        let p = p.clone();
        let p = &mut *p.borrow_mut();
        roomy(it, p, 16)?;
        extend(p, &ONE, name, &v, ccw, r);
        return Ok(Value::Undef);
    }
    let c = sketch(it, t)?.1;
    let c = &mut *c.borrow_mut();
    roomy(it, &mut c.path, 16)?;
    extend(&mut c.path, &c.now.m, name, &v, ccw, r);
    Ok(Value::Undef)
}
/// Il posto per altri `n` pezzi.
fn roomy(it: &mut Interp, p: &mut Path, n: usize) -> Result<(), Value> {
    if p.0.capacity() - p.0.len() < n {
        it.room((p.0.len() * 2 + n) * size_of::<Seg>(), FULL)?;
        p.0.reserve(n);
    }
    it.host.doc.toil(n / 16);
    Ok(())
}
pub static PATH: &[Def] = &[
    Def("closePath", 0, trace), Def("moveTo", 2, trace), Def("lineTo", 2, trace), Def("quadraticCurveTo", 4, trace), Def("bezierCurveTo", 6, trace),
    Def("arcTo", 5, trace), Def("rect", 4, trace), Def("roundRect", 4, trace), Def("arc", 5, trace), Def("ellipse", 7, trace),
];

pub fn path_ctor(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Failed to construct 'Path2D': Please use the 'new' operator, this DOM object constructor cannot be called as a function.") };
    let mut p = Path::default();
    match given(it, a) {
        Some(o) => {
            roomy(it, &mut p, o.borrow().0.len())?;
            p.0.extend_from_slice(&o.borrow().0);
        }
        None if arg(a, 0).is_undef() => {}
        None => {
            let s = it.arg_str(a, 0)?;
            it.host.doc.toil(s.bytes() / 4);
            p = path::parse(s.as_str(), it.limit());
        }
    }
    let o = it.new_ex("Path2D", Ex::Path(Rc::new(RefCell::new(p))));
    let f = it.face("Path2D");
    it.heap[o].proto = Some(it.proto_or(nt, f)?);
    Ok(o.into())
}
pub static PATH2D: &[Def] = &[Def("addPath", 1, |it, t, a| {
    let Some(more) = given(it, a) else { return it.fail("TypeError", "Failed to execute 'addPath' on 'Path2D': parameter 1 is not of type 'Path2D'.") };
    let m = matrix(it, arg(a, 1))?;
    let Some(Ex::Path(p)) = it.ex(t) else { return it.fail("TypeError", "Illegal invocation") };
    let p = p.clone();
    it.room(more.borrow().0.len() * size_of::<Seg>(), FULL)?;
    let more = more.borrow().seen(&low(&m)).0;
    if m.iter().all(|v| v.is_finite()) {
        roomy(it, &mut p.borrow_mut(), more.len())?;
        p.borrow_mut().0.extend(more);
    }
    Ok(Value::Undef)
})];

/// Il `Path2D` dato come primo argomento.
fn given(it: &Interp, a: &[Value]) -> Option<Rc<RefCell<Path>>> {
    if let Some(Ex::Path(p)) = it.ex(arg(a, 0)) { Some(p.clone()) } else { None }
}
/// La regola per riempire: vero = pari-dispari.
fn evenodd(it: &mut Interp, v: &Value) -> Result<bool, Value> {
    if v.is_undef() {
        return Ok(false);
    }
    let s = it.to_str(v)?;
    match s.as_str() {
        "nonzero" => Ok(false),
        "evenodd" => Ok(true),
        s => failed(it, "TypeError", &brief!("The provided value '{s}' is not a valid enum value of type CanvasFillRule.")),
    }
}

/// `fill()` e `stroke()`, del percorso in corso o di un `Path2D`.
fn draw(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let strokes = it.called() == "stroke";
    let ((n, c), own) = (sketch(it, t)?, given(it, a));
    let even = !strokes && evenodd(it, arg(a, own.is_some() as usize))?;
    let c = &*c.borrow();
    let own = own.as_ref().map(|p| p.borrow());
    if strokes {
        // la penna sta nello spazio di chi disegna
        let Some(b) = back(&c.now.m) else { return Ok(Value::Undef) };
        let user;
        let p = match &own {
            Some(p) => &**p,
            None if c.now.m == ONE => &c.path,
            None => {
                it.room(c.path.0.len() * size_of::<Seg>(), FULL)?;
                user = c.path.seen(&low(&b));
                &user
            }
        };
        outline(it, n, c, p);
    } else {
        let (p, pm) = own.as_ref().map_or((&c.path, ID), |p| (&**p, low(&c.now.m)));
        flood(it, n, c, p, &pm, even, &it.dye(c, 0));
    }
    Ok(Value::Undef)
}
/// Riempie `path`, visto da `pm`.
fn flood(it: &mut Interp, n: NodeId, c: &Sketch, path: &Path, pm: &M, even: bool, paint: &Paint) {
    let m = low(&c.now.m);
    it.host.doc.toil(path.0.len() / 8);
    if let Some(b) = path.bounds(pm) {
        it.ink(n, c, b, &mut |s, x, y| pour(s, &moved(pm, x, y), path, even, paint, &moved(&m, x, y)));
    }
}
/// Traccia `path`, che sta nello spazio di chi disegna.
fn outline(it: &mut Interp, n: NodeId, c: &Sketch, path: &Path) {
    let (m, ink) = (low(&c.now.m), Ink { fill: Paint::None, even: false, stroke: it.dye(c, 1), pen: c.now.pen(), stroke_first: false, fixed: false });
    it.host.doc.toil(path.0.len() / 8);
    if let Some(b) = path.bounds(&m) {
        let r = juts(&ink.pen, &m);
        it.ink(n, c, [b[0] - r[0], b[1] - r[1], b[2] + r[2], b[3] + r[3]], &mut |s, x, y| line(s, &moved(&m, x, y), path, &ink));
    }
}
/// `fillRect`, `strokeRect`, `clearRect`
fn block(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (name, (n, c)) = (it.called(), sketch(it, t)?);
    let Some(v) = floats::<4>(it, a)? else { return Ok(Value::Undef) };
    let (c, p) = (&*c.borrow(), frame(v, &ONE));
    let m = low(&c.now.m);
    match name {
        "fillRect" => flood(it, n, c, &p, &m, false, &it.dye(c, 0)),
        "strokeRect" => outline(it, n, c, &p),
        _ => {
            let k = Meter::new(it.limit().free, (c.sheet.size().0 * c.sheet.size().1) as usize);
            it.on_sheet(n, &c.sheet, k, |s| {
                (s.cut, s.veil) = (c.now.cut, c.now.veil.clone());
                clear(s, &m, &p, c.sheet.solid.get());
            });
        }
    }
    Ok(Value::Undef)
}
fn clip(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let ((_, c), own) = (sketch(it, t)?, given(it, a));
    let even = evenodd(it, arg(a, own.is_some() as usize))?;
    let c = &mut *c.borrow_mut();
    let own = own.as_ref().map(|p| p.borrow());
    let (p, pm) = own.as_ref().map_or((&c.path, ID), |p| (&**p, low(&c.now.m)));
    let (l, (w, h)) = (&mut c.now, c.sheet.size());
    let k = Meter::new(it.limit().free, w as usize * h as usize);
    let o = l.cut;
    let near = |v: f32| floor(v.clamp(-1e6, 1e6) + 0.5);
    let square = p.as_rect(&pm).filter(|r| r.iter().all(|v| (v - near(*v)).abs() < 1e-3)).map(|r| r.map(near));
    let r = square.or_else(|| p.bounds(&pm)).map(|b| b.map(|v| v.clamp(-1e6, 1e6))).map_or([0; 4], |b| [(floor(b[0]) as i32).max(o[0]), (floor(b[1]) as i32).max(o[1]), (ceil(b[2]) as i32).min(o[2]), (ceil(b[3]) as i32).min(o[3])]);
    l.cut = [0; 4];
    let old = l.veil.take();
    if r[0] >= r[2] || r[1] >= r[3] {
        return Ok(Value::Undef);
    }
    // quanto passa adesso, per quanto passava prima
    let mut new = if square.is_some() { None } else {
        match coverage(r, even, &k, &mut |s, x, y| p.pour(s, &moved(&pm, x, y))) {
            Some(a) => Some(a),
            // senza memoria non si disegna più niente
            None => return Ok(Value::Undef),
        }
    };
    if let Some(v) = old {
        let row = (r[2] - r[0]) as usize;
        let part = (r[1]..r[3]).flat_map(|y| {
            let from = ((y - o[1]) * (o[2] - o[0]) + r[0] - o[0]) as usize;
            &v[from..from + row]
        });
        match &mut new {
            Some(a) => a.iter_mut().zip(part).for_each(|(a, v)| *a = ((*a as u32 * *v as u32 + 127) / 255) as u8),
            None if k.limit.room(row * (r[3] - r[1]) as usize) => new = Some(part.copied().collect()),
            None => return Ok(Value::Undef),
        }
    }
    it.heap.since += new.as_ref().map_or(0, |v| v.len() / 32);
    (l.cut, l.veil) = (r, new.map(Rc::new));
    it.host.doc.toil(((64 << 20) - k.left()).max(0) as usize / 16);
    Ok(Value::Undef)
}
/// `isPointInPath` e `isPointInStroke`: chi sta sul bordo è dentro.
fn inside(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let strokes = it.called() == "isPointInStroke";
    let (c, own) = (sketch(it, t)?.1, given(it, a));
    let i = own.is_some() as usize;
    let q = floats::<2>(it, &a[i.min(a.len())..])?;
    let even = !strokes && evenodd(it, arg(a, i + 2))?;
    let (Some([x, y]), c) = (q, &*c.borrow()) else { return Ok(false.into()) };
    let own = own.as_ref().map(|p| p.borrow());
    let (p, pm) = own.as_ref().map_or((&c.path, ID), |p| (&**p, low(&c.now.m)));
    it.room(p.cost() + p.0.len() * size_of::<Seg>(), FULL)?;
    it.host.doc.toil(p.0.len());
    // quante volte le linee girano attorno al punto; nessuno se ci passano sopra
    let mut n = Some(0);
    let mut side = |a: P, b: P| {
        let [ax, ay, bx, by] = [a.0 as f64 - x, a.1 as f64 - y, b.0 as f64 - x, b.1 as f64 - y];
        let (cross, long) = (ax * by - ay * bx, (bx - ax).abs() + (by - ay).abs());
        if cross.abs() <= long * 1e-4 && ax.min(bx) <= 1e-4 && ax.max(bx) >= -1e-4 && ay.min(by) <= 1e-4 && ay.max(by) >= -1e-4 {
            n = None;
        } else if (ay <= 0.0) != (by <= 0.0) && (cross > 0.0) == (by > 0.0) {
            n = n.map(|n| n + if by > 0.0 { 1 } else { -1 });
        }
    };
    if strokes {
        let (Some(b), m, pen) = (back(&c.now.m), low(&c.now.m), c.now.pen()) else { return Ok(false.into()) };
        let user = if own.is_some() { p.clone() } else { p.seen(&low(&b)) };
        let (mut at, mut first) = (None::<P>, (0.0, 0.0));
        // dopo tanti punti basta così
        const MANY: usize = 1 << 21;
        let mut left = MANY;
        path::stroke(&user, &pen, scale_of(&m), &mut |q| {
            let q = q.map(|q| put(&m, q));
            match at {
                None => first = q.unwrap_or(first),
                Some(p) => side(p, q.unwrap_or(first)),
            }
            at = q;
            left = left.saturating_sub(1);
            left > 0
        });
        it.host.doc.toil(MANY - left);
    } else {
        for l in p.flatten(scale_of(&pm).max(1.0)) {
            Poly { closed: true, ..l }.sides().for_each(|(a, b)| side(put(&pm, a), put(&pm, b)));
        }
    }
    Ok(n.is_none_or(|n| if even { n % 2 != 0 } else { n != 0 }).into())
}
fn dashes(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let c = sketch(it, t)?.1;
    enough(it, a, 1)?;
    if a[0].obj().is_none() {
        return failed(it, "TypeError", "The provided value cannot be converted to a sequence.");
    }
    let mut v = Vec::new();
    for x in it.list(&a[0])? {
        v.push(it.to_num(&x)?);
    }
    // valgono solo numeri buoni; se sono dispari l'elenco si ripete
    if v.iter().all(|v| *v >= 0.0 && v.is_finite()) && v.len() < 1 << 15 {
        if v.len() % 2 == 1 {
            v.extend_from_within(..);
        }
        c.borrow_mut().now.dash = Rc::new(v);
    }
    Ok(Value::Undef)
}

// ── Sfumature e motivi ──────────────────────────────────────────────────────────────────────────

fn gradient(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let name = it.called();
    sketch(it, t)?;
    let (kind, m) = match name {
        "createLinearGradient" => {
            let [x0, y0, x1, y1] = real(it, a)?;
            let (x, y) = (x1 - x0, y1 - y0);
            (Shape::Line, [x, y, -y, x, x0, y0])
        }
        "createRadialGradient" => {
            let [x0, y0, r0, x1, y1, r1] = real(it, a)?;
            if r0 < 0.0 || r1 < 0.0 {
                return failed(it, "IndexSizeError", &brief!("The r{} provided is less than 0.", (r0 >= 0.0) as u8));
            }
            // due cerchi uguali non dipingono niente
            let (x, y, r) = (x1 - x0, y1 - y0, r1 - r0);
            let s = math::sqrt(x * x + y * y).max(r.abs());
            let by = |v: f64| if s > 0.0 { (v / s) as f32 } else { 0.0 };
            (Shape::Cone([by(x), by(y), by(r0), by(r)]), [s, 0.0, 0.0, s, x0, y0])
        }
        _ => {
            let [r, x, y] = real(it, a)?;
            let (s, c) = (math::sin(r + PI / 2.0), math::cos(r + PI / 2.0));
            (Shape::Turn, [c, s, -s, c, x, y])
        }
    };
    Ok(it.new_ex("CanvasGradient", Ex::Gradient(Rc::new(Gradient { kind, m: low(&m), spread: 0, stops: Vec::new(), raw: true }))).into())
}
pub static GRADIENT: &[Def] = &[Def("addColorStop", 2, |it, t, a| {
    let (Some(Ex::Gradient(_)), Some(o)) = (it.ex(t), t.obj()) else { return it.fail("TypeError", "Illegal invocation") };
    enough(it, a, 2)?;
    let ([at], s) = (real(it, &a[..1])?, it.arg_str(a, 1)?);
    if !(0.0..=1.0).contains(&at) {
        return failed(it, "IndexSizeError", &brief!("The provided value ({at}) is outside the range (0.0, 1.0)."));
    }
    let Some(c) = it.host.hue(&s) else { return failed(it, "SyntaxError", &brief!("The value provided ('{s}') could not be parsed as a color.")) };
    it.room(64, FULL)?;
    if let Kind::Host(x) = &mut it.heap[o].kind {
        if let Ex::Gradient(g) = &mut **x {
            let v = &mut Rc::make_mut(g).stops;
            v.insert(v.partition_point(|s| s.0 <= at as f32), (at as f32, c));
            it.host.doc.toil(v.len() / 64);
        }
    }
    Ok(Value::Undef)
})];
fn pattern(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    sketch(it, t)?;
    enough(it, a, 2)?;
    let how = if let Value::Null = a[1] { "".into() } else { it.arg_str(a, 1)? };
    let wrap = match how.as_str() {
        "" | "repeat" => [1, 1],
        "repeat-x" => [1, 0],
        "repeat-y" => [0, 1],
        "no-repeat" => [0, 0],
        k => return failed(it, "SyntaxError", &brief!("The provided type ('{k}') is not one of 'repeat', 'no-repeat', 'repeat-x', or 'repeat-y'.")),
    };
    let Some(s) = source(it, &a[0])? else { return Ok(Value::Null) };
    let size = (s.size.0 as u32, s.size.1 as u32);
    let Some(px) = it.shot(&s.pic, size) else { return Ok(Value::Null) };
    let t = Tile { px, at: 0, stride: size.0 as usize, size: (size.0 as i32, size.1 as i32), m: ID, wrap, near: false };
    Ok(it.new_ex("CanvasPattern", Ex::Tile(Rc::new(t), s.taint)).into())
}
pub static PATTERN: &[Def] = &[Def("setTransform", 0, |it, t, a| {
    let m = matrix(it, arg(a, 0))?;
    if let (Some(o), true) = (t.obj(), m.iter().all(|v| v.is_finite())) {
        if let Kind::Host(x) = &mut it.heap[o].kind {
            if let Ex::Tile(p, _) = &mut **x {
                Rc::make_mut(p).m = low(&m);
            }
        }
    }
    Ok(Value::Undef)
})];

// ── Immagini ────────────────────────────────────────────────────────────────────────────────────

/// Quello che si può copiare su un foglio: la figura, la sua misura, e se è di un altro sito.
struct Source {
    pic: Pic,
    size: (f32, f32),
    taint: bool,
}

/// L'immagine di un argomento; `None` se non è ancora arrivata.
fn source(it: &mut Interp, v: &Value) -> Result<Option<Source>, Value> {
    // un foglio fuori dalla pagina e un'immagine pronta portano un `<canvas>`
    let held = v.obj().and_then(|o| it.slot(o, "sheet"));
    let Some(n) = it.node_of(held.as_ref().unwrap_or(v)) else {
        return match held {
            Some(_) => failed(it, "InvalidStateError", "The image source is detached."),
            None => failed(it, "TypeError", "The provided value is not of type '(CSSImageValue or HTMLCanvasElement or HTMLImageElement or HTMLVideoElement or ImageBitmap or OffscreenCanvas or SVGImageElement or VideoFrame)'."),
        };
    };
    let name = it.host.doc.element(n).map_or("", |e| match &*e.name { "canvas" => "canvas", "img" | "image" => "img", "video" => "video", _ => "" });
    let (url, clean) = match name {
        "canvas" => {
            let c = it.sketch(n).borrow().sheet.clone();
            let (w, h) = c.size();
            if w == 0 || h == 0 {
                return failed(it, "InvalidStateError", "The image argument is a canvas element with a width or height of 0.");
            }
            return Ok(Some(Source { size: (w as f32, h as f32), taint: c.taint.get(), pic: Pic::Canvas(c) }));
        }
        "img" if it.host.load.lost.contains(&n) => return if it.host.attr(n, "src").is_none() { Ok(None) } else { failed(it, "InvalidStateError", "The HTMLImageElement provided is in the 'broken' state.") },
        "img" => match it.host.picture(n) {
            Some(u) => {
                let clean = it.host.load.is_clean(&u);
                (u, clean)
            }
            None => return Ok(None),
        },
        "video" => match it.host.media.get(&n).and_then(|m| m.shown()) {
            Some(s) => s,
            None => return Ok(None),
        },
        _ => return failed(it, "TypeError", "The provided value is not an image."),
    };
    // con lo stesso indirizzo potrebbe esserci un'immagine: di un filmato si copiano solo i fotogrammi
    let Some(pic) = it.host.show.images.find(&url).filter(|p| name == "img" || matches!(p, Pic::Film(_))).cloned() else { return Ok(None) };
    let size = pic.natural(300.0, 150.0);
    Ok(Some(Source { pic, size: (floor(size.0 + 0.5).max(1.0), floor(size.1 + 0.5).max(1.0)), taint: !clean }))
}

impl Interp {
    /// I pixel di un'immagine grande `w`×`h`; quelli delle ultime restano pronti.
    fn shot(&mut self, pic: &Pic, (w, h): (u32, u32)) -> Option<Rc<Vec<u32>>> {
        let (free, n) = (self.limit().free, w as usize * h as usize);
        let same = |a: &Pic| match (a, pic) {
            (Pic::Photo(a), Pic::Photo(b)) => Rc::ptr_eq(a, b),
            (Pic::Vector(a), Pic::Vector(b)) => Rc::ptr_eq(a, b),
            (Pic::Film(a), Pic::Film(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        let frame = if let Pic::Photo(p) = pic { p.frame.get() } else { 0 };
        let v = &mut self.host.easel.shots;
        if let Some(i) = v.iter().position(|s| s.size == (w, h) && s.frame == frame && same(&s.pic)) {
            let s = v.remove(i);
            v.push(s);
            return v.last().map(|s| s.px.clone());
        }
        let px = match pic {
            Pic::Canvas(c) => return Some(c.px()).filter(|p| !p.is_empty()),
            _ if !free.room(n * 8) => return None,
            Pic::Photo(p) => p.at(w, h, free)?,
            Pic::Film(f) => f.image(w, h).px,
            Pic::Vector(s) => s.paint((w as f32, h as f32), (0, 0), w as i32, h as i32, &Meter::new(free, n))?,
        };
        self.host.doc.toil(px.len() / 4);
        // tutte insieme in 32 MB, e in un quarto della memoria che c'è
        let most = free.share(4).min(32 << 20) / 4;
        let (mut all, px) = (px.len(), Rc::new(px));
        let keep = v.iter().rev().take(500).take_while(|s| {
            all += s.px.len();
            all <= most
        }).count();
        v.drain(..v.len() - keep);
        if px.len() <= most {
            v.push(Shot { pic: pic.clone(), frame, size: (w, h), px: px.clone() });
        }
        (!px.is_empty()).then_some(px)
    }
    /// Posa la parte `from` di un'immagine nel riquadro `to`: angoli e misure, com'è scritto dagli script.
    fn place_image(&mut self, n: NodeId, c: &Sketch, s: &Source, from: [f64; 4], to: [f64; 4]) {
        // le misure al contrario non ribaltano niente, e quello che sta fuori dall'immagine non c'è
        let side = |i: usize, most: f32| {
            let (a, n, b, m) = (from[i].min(from[i] + from[i + 2]), from[i + 2].abs(), to[i].min(to[i] + to[i + 2]), to[i + 2].abs());
            let (p, q) = (a.max(0.0), (a + n).min(most as f64));
            (p, q - p, b + (p - a) / n * m, (q - p) / n * m)
        };
        let ((x, w, tx, tw), (y, h, ty, th)) = (side(0, s.size.0), side(1, s.size.1));
        if [w, h, tw, th].into_iter().all(|v| v > 0.0 && v < 1e9) && from.iter().chain(&to).all(|v| v.is_finite()) {
            self.lay_image(n, c, s, [x, y, w, h], [tx, ty, tw, th]);
        }
    }
    /// Lo stesso, con la parte tutta dentro l'immagine e le misure positive.
    fn lay_image(&mut self, n: NodeId, c: &Sketch, s: &Source, from: [f64; 4], to: [f64; 4]) {
        let (l, m) = (&c.now, low(&c.now.m));
        let (gx, gy) = (to[2] / from[2], to[3] / from[3]);
        // quanti pixel del foglio per ognuno dell'immagine: rimpicciolita sotto la metà si parte da una copia più piccola
        let far = (gx as f32 * hypot(m[0], m[1])).max(gy as f32 * hypot(m[2], m[3]));
        let mut k = 1.0;
        while l.smooth && k > 0.01 && far <= k / 2.0 {
            k /= 2.0;
        }
        let drawn = matches!(s.pic, Pic::Vector(_));
        let sheet = matches!(s.pic, Pic::Canvas(_));
        let side = |v: f32| match () {
            _ if drawn => ceil(v * far).clamp(1.0, 4096.0),
            _ if sheet => v,
            _ => floor(v * k + 0.5).max(1.0),
        } as u32;
        let (w, h) = (side(s.size.0), side(s.size.1));
        let Some(mut px) = self.shot(&s.pic, (w, h)) else { return };
        // la parte che serve, in pixel interi della copia
        let mut f = [w as f64 / s.size.0 as f64, h as f64 / s.size.1 as f64];
        let cell = |v: f64, most: u32| (v.max(0.0) as usize).min(most as usize);
        let (x0, y0) = (cell(from[0] * f[0] + 1e-6, w - 1), cell(from[1] * f[1] + 1e-6, h - 1));
        let (x1, y1) = (cell(math::ceil((from[0] + from[2]) * f[0] - 1e-6), w).max(x0 + 1), cell(math::ceil((from[1] + from[3]) * f[1] - 1e-6), h).max(y0 + 1));
        let (mut at, mut stride, mut size) = (y0 * w as usize + x0, w as usize, (x1 - x0, y1 - y0));
        let corner = [x0 as f64 / f[0], y0 as f64 / f[1]];
        if sheet && k < 1.0 {
            if !self.limit().free.room(size.0 * size.1 * 8) {
                return;
            }
            let part: Vec<u32> = (y0..y1).flat_map(|y| &px[y * stride + x0..y * stride + x1]).copied().collect();
            let less = (ceil(size.0 as f32 * k) as usize, ceil(size.1 as f32 * k) as usize);
            px = Rc::new(resize(&part, size.0, less.0, less.1));
            self.host.doc.toil(part.len() / 8);
            f = [f[0] * less.0 as f64 / size.0 as f64, f[1] * less.1 as f64 / size.1 as f64];
            (at, stride, size) = (0, less.0, less);
        }
        let tm = low(&[gx / f[0], 0.0, 0.0, gy / f[1], to[0] + (corner[0] - from[0]) * gx, to[1] + (corner[1] - from[1]) * gy]);
        let tile = Paint::Tile(Rc::new(Tile { px, at, stride, size: (size.0 as i32, size.1 as i32), m: tm, wrap: [2, 2], near: !l.smooth }));
        // coi lati dritti il riquadro finisce sui pixel interi
        let (p, near) = (frame(to, &ONE), |v: f32| floor(v.clamp(-1e6, 1e6) + 0.5));
        let straight = p.as_rect(&m).filter(|r| r[2] - r[0] >= 1.0 && r[3] - r[1] >= 1.0).map(|r| r.map(near));
        c.sheet.taint.set(c.sheet.taint.get() || s.taint);
        match straight {
            Some([a, b, x, y]) => flood(self, n, c, &frame([a, b, x - a, y - b].map(f64::from), &ONE), &ID, false, &tile),
            None => flood(self, n, c, &p, &m, false, &tile),
        }
    }
}
fn image(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (n, c) = sketch(it, t)?;
    enough(it, a, 3)?;
    let many = match a.len() { 3 => 2, 5 => 4, 9.. => 8, k => return failed(it, "TypeError", &brief!("Valid arities are: [3, 5, 9], but {k} arguments provided.")) };
    let mut v = [0.0; 8];
    for (v, a) in v.iter_mut().zip(&a[1..=many]) {
        *v = it.to_num(a)?;
    }
    let Some(s) = source(it, &a[0])? else { return Ok(Value::Undef) };
    let (w, h) = (s.size.0 as f64, s.size.1 as f64);
    let [sx, sy, sw, sh, dx, dy, dw, dh] = match many { 2 => [0.0, 0.0, w, h, v[0], v[1], w, h], 4 => [0.0, 0.0, w, h, v[0], v[1], v[2], v[3]], _ => v };
    it.place_image(n, &c.borrow(), &s, [sx, sy, sw, sh], [dx, dy, dw, dh]);
    Ok(Value::Undef)
}

// ── Testo ───────────────────────────────────────────────────────────────────────────────────────

/// Un testo pronto da scrivere o da misurare.
pub struct Line {
    text: String,
    face: Rc<Face>,
    size: f32,
    gap: (f32, f32),
    /// 0 comincia nel punto dato, 1 ci sta in mezzo, 2 ci finisce.
    anchor: u8,
    /// Quanto la linea di base sta sotto il punto dato.
    base: f32,
    width: f32,
    /// Riquadro dell'inchiostro: serve a pochi.
    area: OnceCell<[f32; 4]>,
}

impl Line {
    fn new(it: &mut Interp, l: &Look, s: &Str) -> Result<Line, Value> {
        it.room(s.bytes() * 64, FULL)?;
        it.host.doc.toil(s.bytes());
        let text: String = s.as_str().chars().map(|c| if c.is_ascii_whitespace() { ' ' } else { c }).collect();
        let want = if l.words[FONT..].iter().all(|w| *w == 0) { Want::of(&l.font.style) } else {
            let mut st = l.font.style.clone();
            for (i, p) in FONT_PROPS.into_iter().enumerate().filter(|(i, _)| l.words[FONT + i] > 0) {
                props::say(&mut st, p, WORDS[FONT + i].1[l.words[FONT + i] as usize]);
            }
            Want::of(&st)
        };
        let (show, size) = (&it.host.show, l.font.style.font_size);
        let face = show.images.fonts.face(show.fonts, want);
        let rtl = l.words[DIR] == 2;
        let anchor = match l.words[ALIGN] { 0 => if rtl { 2 } else { 0 }, 1 => if rtl { 0 } else { 2 }, 2 => 0, 3 => 2, _ => 1 };
        let ((asc, desc), (a, d)) = (rounded(&face, size), face.em());
        let base = match l.words[BASE] { 1 => a * size, 2 => asc * 0.8, 3 => (a - d) / 2.0 * size, 4 => -desc, 5 => -d * size, _ => 0.0 };
        let gap = (l.gaps[0].1, l.gaps[1].1);
        Ok(Line { width: face.width(&text, size, gap), text, face, size, gap, anchor, base, area: OnceCell::new() })
    }
    /// Riquadro dei segni, con la penna nell'origine.
    fn area(&self) -> [f32; 4] {
        *self.area.get_or_init(|| {
            let (mut line, mut x, mut b, k) = (Vec::new(), 0.0, None::<[f32; 4]>, self.size / 65536.0);
            self.face.shape(&self.text, self.gap.0 != 0.0, &mut line);
            for g in &line {
                if let Some(e) = self.face.outline(g).extent(&[self.size, 0.0, 0.0, self.size, x + g.dx as f32 * k, -g.dy as f32 * k]) {
                    b = Some(b.map_or(e, |b| [b[0].min(e[0]), b[1].min(e[1]), b[2].max(e[2]), b[3].max(e[3])]));
                }
                x += g.adv as f32 * k + if g.mark { 0.0 } else { self.gap.0 } + if g.space { self.gap.1 } else { 0.0 };
            }
            b.unwrap_or_default()
        })
    }
}
/// Quanto sale e quanto scende una riga, in pixel interi.
fn rounded(f: &Face, size: f32) -> (f32, f32) {
    (floor(f.line.0 * size + 0.5), floor(f.line.1 * size + 0.5))
}
/// `fillText` e `strokeText`
fn write(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (strokes, (n, c)) = (it.called() == "strokeText", sketch(it, t)?);
    enough(it, a, 3)?;
    let (s, x, y) = (it.arg_str(a, 0)?, it.to_num(&a[1])? as f32, it.to_num(&a[2])? as f32);
    let most = if arg(a, 3).is_undef() { f64::MAX } else { it.to_num(&a[3])? };
    if !x.is_finite() || !y.is_finite() || !(most > 0.0 && most.is_finite()) || s.units() == 0 {
        return Ok(Value::Undef);
    }
    let c = &*c.borrow();
    let (l, m) = (Line::new(it, &c.now, &s)?, low(&c.now.m));
    let paint = it.dye(c, strokes as usize);
    let (fill, stroke, pen) = if strokes { (Paint::None, paint, c.now.pen()) } else { (paint, Paint::None, Pen::default()) };
    let w = l.width.min(most as f32);
    let from = x - w * l.anchor as f32 / 2.0;
    let r = l.size + if strokes { juts(&pen, &ID)[0] } else { 0.0 };
    // la riga delle scritte dritte sta su un pixel intero, così le lettere escono nitide
    let y = match m {
        _ if l.size * scale_of(&m) > 256.0 => y + l.base,
        [_, 0.0, 0.0, d, _, f] if d != 0.0 => (floor(d * (y + l.base) + f + 0.5) - f) / d,
        [0.0, _, c, 0.0, e, _] if c != 0.0 => (floor(c * (y + l.base) + e + 0.5) - e) / c,
        _ => y + l.base,
    };
    let area = [from - r, y - r - l.size / 2.0, from + w + r, y + r];
    let ink = Ink { fill, even: false, stroke, pen, stroke_first: false, fixed: false };
    let one = Vec::new;
    let run = Run { text: l.text, x: alloc::vec![x], y: alloc::vec![y], dx: one(), dy: one(), turn: one(), face: l.face, size: l.size, gap: l.gap, anchor: l.anchor, base: 0, ink, under: false, along: None };
    let line = Text { m: ID, runs: alloc::vec![run], length: (w < l.width).then_some((w, true)), area };
    it.ink(n, c, turned(area, &m), &mut |s, x, y| text(s, &moved(&m, x, y), &line));
    Ok(Value::Undef)
}
macro_rules! gets {
    ($f:expr, $($n:literal)*) => { &[$(Def(concat!("get ", $n), 0, $f)),*] };
}
pub static METRICS: &[Def] = gets!(metric, "width" "actualBoundingBoxLeft" "actualBoundingBoxRight" "fontBoundingBoxAscent" "fontBoundingBoxDescent" "actualBoundingBoxAscent" "actualBoundingBoxDescent"
    "hangingBaseline" "alphabeticBaseline" "ideographicBaseline");
fn metric(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let k = it.called();
    let Some(Ex::Metrics(l)) = it.ex(t) else { return it.fail("TypeError", "Illegal invocation") };
    let (shift, (asc, desc)) = (l.width * l.anchor as f32 / 2.0, rounded(&l.face, l.size));
    let v = match k {
        "width" => l.width,
        "actualBoundingBoxLeft" => shift - l.area()[0],
        "actualBoundingBoxRight" => l.area()[2] - shift,
        "actualBoundingBoxAscent" => -l.area()[1] - l.base,
        "actualBoundingBoxDescent" => l.area()[3] + l.base,
        "fontBoundingBoxAscent" => asc - l.base,
        "fontBoundingBoxDescent" => desc + l.base,
        "hangingBaseline" => asc * 0.8 - l.base,
        "ideographicBaseline" => -desc - l.base,
        _ => 0.0 - l.base,
    };
    Ok(Value::num(v as f64))
}

// ── Il contesto ─────────────────────────────────────────────────────────────────────────────────

/// Le funzioni scritte in `canvas.js`.
fn forward(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let name = it.called();
    it.js(window::JS_CANVAS, name, t, a)
}
pub static CONTEXT: &[Def] = &[
    Def("get canvas", 0, |it, t, _| {
        let n = sketch(it, t)?.0;
        let own = t.obj().and_then(|o| it.slot(o, "owner"));
        Ok(own.unwrap_or_else(|| it.wrap(n).into()))
    }),
    Def("save", 0, |it, t, _| {
        let c = sketch(it, t)?.1;
        let c = &mut *c.borrow_mut();
        it.more(&c.past)?;
        c.past.push(c.now.clone());
        Ok(Value::Undef)
    }),
    Def("restore", 0, |it, t, _| {
        let c = sketch(it, t)?.1;
        let c = &mut *c.borrow_mut();
        if let Some(l) = c.past.pop() {
            c.now = l;
        }
        Ok(Value::Undef)
    }),
    Def("reset", 0, |it, t, _| {
        let n = sketch(it, t)?.0;
        it.renew_sheet(n);
        Ok(Value::Undef)
    }),
    Def("isContextLost", 0, |it, t, _| sketch(it, t).map(|_| false.into())),
    Def("scale", 2, transform), Def("rotate", 1, transform), Def("translate", 2, transform), Def("transform", 6, transform), Def("setTransform", 0, transform), Def("resetTransform", 0, transform),
    Def("get fillStyle", 0, dye_get), Def("set fillStyle", 1, dye_set), Def("get strokeStyle", 0, dye_get), Def("set strokeStyle", 1, dye_set),
    Def("get shadowColor", 0, |it, t, _| {
        let c = sketch(it, t)?.1.borrow().now.shade;
        Ok(hue_text(c).into())
    }),
    Def("set shadowColor", 1, |it, t, a| {
        let (n, c) = sketch(it, t)?;
        if let Some(h) = color(it, n, arg(a, 0))? {
            c.borrow_mut().now.shade = h;
        }
        Ok(Value::Undef)
    }),
    Def("get imageSmoothingEnabled", 0, |it, t, _| Ok(sketch(it, t)?.1.borrow().now.smooth.into())),
    Def("set imageSmoothingEnabled", 1, |it, t, a| {
        sketch(it, t)?.1.borrow_mut().now.smooth = truthy(arg(a, 0));
        Ok(Value::Undef)
    }),
    Def("get font", 0, |it, t, _| Ok(sketch(it, t)?.1.borrow().now.font.text.as_str().into())),
    Def("set font", 1, |it, t, a| {
        let ((n, c), s) = (sketch(it, t)?, it.arg_str(a, 0)?);
        if c.borrow().now.font.said != s {
            if let Some(f) = it.typeface(n, &s) {
                c.borrow_mut().now.font = f;
            }
        }
        Ok(Value::Undef)
    }),
    Def("get letterSpacing", 0, gap_get), Def("set letterSpacing", 1, gap_set), Def("get wordSpacing", 0, gap_get), Def("set wordSpacing", 1, gap_set),
    Def("setLineDash", 1, dashes),
    Def("getLineDash", 0, |it, t, _| {
        let v = sketch(it, t)?.1.borrow().now.dash.iter().map(|v| Value::num(*v)).collect();
        Ok(it.new_array(v))
    }),
    Def("beginPath", 0, |it, t, _| {
        sketch(it, t)?.1.borrow_mut().path.0.clear();
        Ok(Value::Undef)
    }),
    Def("fill", 0, draw), Def("stroke", 0, draw), Def("clip", 0, clip), Def("isPointInPath", 2, inside), Def("isPointInStroke", 2, inside), Def("drawFocusIfNeeded", 1, |_, _, _| Ok(Value::Undef)),
    Def("clearRect", 4, block), Def("fillRect", 4, block), Def("strokeRect", 4, block),
    Def("createLinearGradient", 4, gradient), Def("createRadialGradient", 6, gradient), Def("createConicGradient", 3, gradient), Def("createPattern", 2, pattern),
    Def("drawImage", 3, image), Def("fillText", 3, write), Def("strokeText", 3, write),
    Def("measureText", 1, |it, t, a| {
        let c = sketch(it, t)?.1;
        enough(it, a, 1)?;
        let s = it.arg_str(a, 0)?;
        let l = Line::new(it, &c.borrow().now, &s)?;
        Ok(it.new_ex("TextMetrics", Ex::Metrics(l.into())).into())
    }),
    Def("getTransform", 0, forward), Def("createImageData", 1, forward), Def("getImageData", 4, forward), Def("putImageData", 3, forward), Def("getContextAttributes", 0, forward),
];

/// `<canvas>`
pub static ELEMENT: &[Def] = &[
    def!(get el "width" |it, n| it.host.area(n).0),
    def!(set el "width" |it, n, v| set_side(it, n, v, "width", "300")?),
    def!(get el "height" |it, n| it.host.area(n).1),
    def!(set el "height" |it, n, v| set_side(it, n, v, "height", "150")?),
    Def("getContext", 1, |it, t, a| {
        let n = it.el(t)?;
        enough(it, a, 1)?;
        let o = it.wrap(n);
        if it.slot(o, "off").is_some() {
            return failed(it, "InvalidStateError", "Cannot get context from a canvas that has transferred its control to offscreen.");
        }
        context(it, n, a)
    }),
    Def("toDataURL", 0, |it, t, a| {
        let n = it.el(t)?;
        let Some((b, kind)) = snap(it, n, a)? else { return Ok("data:,".into()) };
        it.room(b.len() * 2, FULL)?;
        Ok((brief!("data:{kind};base64,") + &crate::js::base64::encode(&b, false, true)).into())
    }),
    Def("toBlob", 1, forward),
    Def("transferControlToOffscreen", 0, |it, t, a| {
        let n = it.el(t)?;
        let o = it.wrap(n);
        if it.slot(o, "ctx").is_some() {
            return failed(it, "InvalidStateError", "Cannot transfer control from a canvas that has a rendering context.");
        }
        if it.slot(o, "off").is_some() {
            return failed(it, "InvalidStateError", "Cannot transfer control from a canvas for more than one time.");
        }
        it.set_slot(o, "off", true.into());
        forward(it, t, a)
    }),
];
/// Il contesto di un `<canvas>`: sempre lo stesso, e di un genere solo.
fn context(it: &mut Interp, n: NodeId, a: &[Value]) -> Res {
    let (o, kind) = (it.wrap(n), it.arg_str(a, 0)?);
    let flat = kind.as_str() == "2d";
    if !flat && kind.as_str() != "bitmaprenderer" {
        return Ok(Value::Null);
    }
    if let Some(v) = it.slot(o, "ctx") {
        return Ok(if matches!(it.ex(&v), Some(Ex::Canvas(_))) == flat { v } else { Value::Null });
    }
    let v = if flat {
        let solid = if arg(a, 1).obj().is_some() { Some(it.get(&a[1], "alpha")?) } else { None };
        let s = it.sketch(n);
        if let Some(Value::Bool(false)) = solid {
            s.borrow().sheet.solid.set(true);
            it.renew_sheet(n);
        }
        it.new_ex("CanvasRenderingContext2D", Ex::Canvas(n)).into()
    } else {
        it.js(window::JS_CANVAS, "bitmaprenderer", &o.into(), &[])?
    };
    it.set_slot(o, "ctx", v.clone());
    Ok(v)
}
fn set_side(it: &mut Interp, n: NodeId, v: &Value, k: &str, or: &str) -> Result<(), Value> {
    let v = to_i32(it.to_num(v)?);
    let o = it.wrap(n);
    if it.slot(o, "off").is_some() {
        return it.dom_error("InvalidStateError", &brief!("Failed to set the '{k}' property on 'HTMLCanvasElement': Cannot resize canvas after call to transferControlToOffscreen()."));
    }
    let text = v.to_string();
    it.set_attr(n, k, Some(if v < 0 { or } else { &text }));
    Ok(())
}
/// Il colore di un pixel com'era prima dell'alfa: rosso, verde, blu, alfa.
fn straight(p: u32) -> [u8; 4] {
    let a = p >> 24;
    let c = |s: u32| (((p >> s & 255) * 255 + a / 2) / a.max(1)).min(255) as u8;
    [c(16), c(8), c(0), a as u8]
}
/// Il foglio di `n` come file: i byte e il tipo. Gli argomenti: tipo chiesto e qualità.
fn snap(it: &mut Interp, n: NodeId, a: &[Value]) -> Result<Option<(Vec<u8>, &'static str)>, Value> {
    let (kind, q) = (if arg(a, 0).is_undef() { "".into() } else { it.arg_str(a, 0)? }, if let Value::Int(_) | Value::Num(_) = arg(a, 1) { it.to_num(&a[1])? } else { 0.92 });
    let c = it.sketch(n).borrow().sheet.clone();
    let ((w, h), px) = (c.size(), c.px());
    if c.taint.get() {
        let f = if it.called() == "snap" { "toBlob" } else { "toDataURL" };
        let m = brief!("Failed to execute '{f}' on 'HTMLCanvasElement': Tainted canvases may not be exported.");
        return it.dom_error("SecurityError", &m);
    }
    if px.is_empty() {
        return Ok(None);
    }
    it.room(px.len() * 12, FULL)?;
    it.host.doc.toil(px.len());
    let jpeg = kind.as_str().eq_ignore_ascii_case("image/jpeg");
    let px = px.iter().map(|p| {
        // nel JPEG quello che manca è nero
        let [r, g, b, a] = if jpeg { [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255] } else { straight(*p) };
        u32::from_be_bytes([a, r, g, b])
    }).collect();
    let img = prisma::Image { w: w as u32, h: h as u32, px };
    let q = if (0.0..=1.0).contains(&q) { q } else { 0.92 };
    let (f, name, q) = if jpeg { (Format::Jpeg, "image/jpeg", (q * 100.0 + 0.5) as u8) } else { (Format::Png, "image/png", 30) };
    Ok(encode(&img, f, q).ok().map(|b| (b, name)))
}
fn whole<const N: usize>(it: &mut Interp, a: &[Value]) -> Result<[i64; N], Value> {
    let mut v = [0; N];
    for (i, v) in v.iter_mut().enumerate() {
        *v = it.to_num(arg(a, i))?.clamp(-1e9, 1e9) as i64;
    }
    Ok(v)
}
/// Quello che serve a `canvas.js`.
pub static TOOLS: &[Def] = &[
    // un `<canvas>` fuori dal documento
    Def("sheet", 2, |it, _, a| {
        let [w, h] = whole(it, a)?;
        Ok(it.new_sheet(w, h).1)
    }),
    Def("contextOf", 3, |it, _, a| {
        let n = it.el(arg(a, 0))?;
        context(it, n, &a[1..])
    }),
    // l'oggetto fa le veci di quel `<canvas>`; il contesto dice di essere suo
    Def("setSheet", 2, |it, _, a| {
        if let Value::Obj(o) = arg(a, 0) {
            it.set_slot(*o, "sheet", arg(a, 1).clone());
        }
        Ok(Value::Undef)
    }),
    Def("setOwner", 2, |it, _, a| {
        if let Value::Obj(o) = arg(a, 0) {
            it.set_slot(*o, "owner", arg(a, 1).clone());
        }
        Ok(Value::Undef)
    }),
    // tutto quello che c'è su un foglio passa a un altro, e il primo resta vuoto
    Def("moveSheet", 2, |it, _, a| {
        let (n, to) = (it.el(arg(a, 0))?, it.el(arg(a, 1))?);
        it.host.easel.drew |= it.host.live(n) || it.host.live(to);
        let (from, to, free) = (it.sketch(n), it.sketch(to), it.limit().free);
        from.borrow().sheet.hand(&to.borrow().sheet, free);
        Ok(Value::Undef)
    }),
    // larghezza e altezza di quello che si può copiare
    Def("sizeOf", 1, |it, _, a| {
        let s = source(it, arg(a, 0))?.map(|s| alloc::vec![Value::num(s.size.0 as f64), Value::num(s.size.1 as f64)]);
        Ok(s.map_or(Value::Null, |v| it.new_array(v)))
    }),
    // un file d'immagine su un foglio nuovo della sua misura
    Def("decodeSheet", 1, |it, _, a| {
        let Some(b) = it.bytes_of(arg(a, 0)).map(<[u8]>::len) else { return Ok(Value::Null) };
        it.room(b * 2, FULL)?;
        let file = it.bytes_of(&a[0]).unwrap_or(&[]).to_vec();
        let Some(pic) = Pic::load(file, it.host.show.fonts, it.host.limit) else { return Ok(Value::Null) };
        let size = pic.natural(300.0, 150.0);
        let all = [0.0, 0.0, size.0 as f64, size.1 as f64];
        it.copied(&Source { pic, size, taint: false }, all, (all[2], all[3]), true, false)
    }),
    // una parte di un'immagine su un foglio nuovo: chi, angolo e misure, misure nuove, sfumata, capovolta
    Def("copySheet", 9, |it, _, a| {
        let s = source(it, arg(a, 0))?;
        let mut v = [0.0; 6];
        for (i, v) in v.iter_mut().enumerate() {
            *v = it.to_num(arg(a, i + 1))?;
        }
        let [x, y, w, h, tw, th] = v;
        s.map_or(Ok(Value::Null), |s| it.copied(&s, [x, y, w, h], (tw, th), truthy(arg(a, 7)), truthy(arg(a, 8))))
    }),
    Def("mapOf", 1, |it, _, a| {
        let m = sketch(it, arg(a, 0))?.1.borrow().now.m;
        Ok(it.new_array(m.iter().map(|v| Value::num(*v)).collect()))
    }),
    Def("isSolid", 1, |it, _, a| Ok(sketch(it, arg(a, 0))?.1.borrow().sheet.solid.get().into())),
    // i colori di un riquadro del foglio: contesto, angolo, misure
    Def("pixels", 5, |it, _, a| {
        let (c, [x, y, w, h]) = (sketch(it, arg(a, 0))?.1, whole(it, &a[1..])?);
        let c = c.borrow().sheet.clone();
        if c.taint.get() {
            return it.dom_error("SecurityError", "Failed to execute 'getImageData' on 'CanvasRenderingContext2D': The canvas has been tainted by cross-origin data.");
        }
        let (n, full) = ((w * h) as usize * 4, "Failed to execute 'getImageData' on 'CanvasRenderingContext2D': Out of memory at ImageData creation");
        if n > 1 << 28 {
            return it.fail("RangeError", full);
        }
        it.room(n, full)?;
        it.host.doc.toil(n / 64);
        let (mut out, px, (cw, ch)) = (alloc::vec![0; n], c.px(), c.size());
        let (cw, ch) = if px.is_empty() { (0, 0) } else { (cw as i64, ch as i64) };
        let (a, b) = (x.clamp(0, cw), (x + w).clamp(0, cw));
        for j in y.clamp(0, ch)..if a < b { (y + h).clamp(0, ch) } else { 0 } {
            let to = &mut out[((j - y) * w + a - x) as usize * 4..];
            to.chunks_exact_mut(4).zip(&px[(j * cw + a) as usize..(j * cw + b) as usize]).for_each(|(o, p)| o.copy_from_slice(&straight(*p)));
        }
        Ok(it.new_view(2, out))
    }),
    // e li rimette: contesto, byte, larghezza, dove, quale parte
    Def("putPixels", 9, |it, _, a| {
        let ((n, c), [w, x, y, sx, sy, sw, sh]) = (sketch(it, arg(a, 0))?, whole(it, &a[2..])?);
        let c = c.borrow().sheet.clone();
        let (k, (cw, ch)) = (Meter::new(it.limit().free, 0), c.size());
        let (mut all, solid) = (0, c.solid.get());
        let Some(b) = it.bytes_of(arg(a, 1)) else { return Ok(Value::Undef) };
        c.draw(&k, |s| {
            let (from, to) = (sx.max(-x), (sx + sw).min(cw as i64 - x));
            for j in sy.max(-y)..if from < to { (sy + sh).min(ch as i64 - y) } else { 0 } {
                let Some(row) = b.get((j * w + from) as usize * 4..(j * w + to) as usize * 4) else { break };
                let out = &mut s.row((y + j) as i32)[(x + from) as usize..];
                let new = |p: &[u8]| premul(Color { r: p[0], g: p[1], b: p[2], a: p[3] });
                out.iter_mut().zip(row.chunks_exact(4)).for_each(|(o, p)| *o = if solid { over(BLACK, new(p)) } else { new(p) });
                all += row.len();
            }
        });
        it.host.doc.toil(all / 64);
        it.host.easel.drew |= it.host.live(n);
        Ok(Value::Undef)
    }),
    // il foglio come file: byte e tipo
    Def("snap", 3, |it, _, a| {
        let n = it.el(arg(a, 0))?;
        let Some((b, kind)) = snap(it, n, &a[1..])? else { return Ok(Value::Null) };
        let b = it.new_view(crate::js::typed::U8, b);
        it.hold(&b);
        Ok(it.new_array(alloc::vec![b, kind.into()]))
    }),
];

impl Interp {
    /// Un `<canvas>` che non sta in nessun documento.
    fn new_sheet(&mut self, w: i64, h: i64) -> (NodeId, Value) {
        let n = self.new_el("canvas", crate::dom::Namespace::Html);
        let o = self.wrap(n);
        for (k, v) in [("width", w), ("height", h)] {
            self.set_attr(n, k, Some(&v.max(0).to_string()));
        }
        (n, o.into())
    }
    /// Una parte di un'immagine su un foglio nuovo, grande `size`.
    fn copied(&mut self, s: &Source, from: [f64; 4], size: (f64, f64), smooth: bool, flip: bool) -> Res {
        let (n, v) = self.new_sheet(size.0 as i64, size.1 as i64);
        let c = self.sketch(n);
        {
            let l = &mut c.borrow_mut().now;
            l.smooth = smooth;
            if flip {
                l.m = [1.0, 0.0, 0.0, -1.0, 0.0, size.1];
            }
        }
        self.place_image(n, &c.borrow(), s, from, [0.0, 0.0, size.0, size.1]);
        Ok(v)
    }
}
