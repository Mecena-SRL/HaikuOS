//! Dal documento alla scena: forme, testo, `use`, sfumature, motivi, ritagli, maschere, filtri.

use super::fx::Fx;
use super::path::{self, Path, Pen, Scan, P};
use super::{bounds, shift, Fit, Group, Ink, Node, Paint, Pattern, Run, Shape, Svg, Text, View};
use crate::css::cascade::{document_stylesheets, href_id, BgImage, ClipShape, ComputedStyle, Display, Origin, Shadow, Size, StyleEngine, Styles, Stylesheet, SvgPaint, Viewport, WhiteSpace, SVG_CSS};
use crate::css::selector::MatchState;
use crate::css::values::{Color, Lp};
use crate::dom::{Document, Element, Namespace, NodeData, NodeId};
use crate::image::{ImageCache, Pic};
use crate::layout::{resolve, Input, TextMeasure};
use crate::math::{atan2, cos, sin, sqrt};
use crate::mem::Limit;
use crate::raster::{invert, mul, put, Gradient, Kind, ID, M};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

/// Passi per leggere un disegno, al più. I costi: un elemento, un byte di contorno, un byte di testo.
pub const WORK: usize = 1 << 29;
const NODE: usize = 400;
const BYTE: usize = 5;
const CHAR: usize = 50;

/// Dove ci si trova scendendo nel disegno.
#[derive(Clone, Copy)]
struct Cx<'a> {
    /// Dallo spazio dell'elemento a quello della scena.
    m: M,
    /// Finestra su cui valgono le percentuali.
    vp: (f32, f32),
    /// Copia di un `<use>` in cui ci si trova.
    copy: Option<&'a Shadow>,
    /// Dentro un `clipPath`: contano solo le forme.
    clip: bool,
    depth: u8,
}

pub(super) struct Build<'a> {
    pub i: Input<'a>,
    /// Passi che restano.
    left: &'a Cell<usize>,
    /// Riempimento e tratto della linea di cui si disegnano le frecce.
    line: (Paint, Paint),
}

impl<'a> Build<'a> {
    fn new(i: Input<'a>, left: &'a Cell<usize>) -> Build<'a> {
        Build { i, left, line: (Paint::None, Paint::None) }
    }

    /// Fa `n` passi. Falso se bisogna fermarsi: sono finiti, o non c'è più pila o memoria.
    pub fn spend(&self, n: usize) -> bool {
        self.left.set(self.left.get().saturating_sub(n));
        self.left.get() > 0 && !self.i.limit.deep() && self.i.limit.room(1024)
    }

    /// Contorno scritto in `d`.
    fn path(&self, d: &str) -> Path {
        if self.spend(d.len() * BYTE) { path::parse(d, self.i.limit) } else { Path::default() }
    }

    /// Elenco di numeri scritto in `v`, se ci sta.
    fn list(&self, v: &str) -> Vec<f32> {
        if self.spend(v.len() * BYTE) && self.i.limit.room(v.len() * 6) { Scan::new(v).list() } else { Vec::new() }
    }
}

/// Disegno di un elemento `<svg>` della pagina in un riquadro `w`×`h`, con `left` passi al più.
pub fn inline(i: Input, n: NodeId, w: f32, h: f32, left: &Cell<usize>) -> Svg {
    let had = left.get();
    let mut b = Build::new(i, left);
    let e = i.doc.element(n);
    let view = e.and_then(View::of).unwrap_or(View { b: [0.0, 0.0, w.max(0.01), h.max(0.01)], align: (0.0, 0.0), fit: Fit::Meet });
    let cx = Cx { m: ID, vp: (view.b[2], view.b[3]), copy: None, clip: false, depth: 0 };
    let mut kids = Vec::new();
    b.kids(n, &cx, &mut kids);
    let open = i.styles.get(n).is_some_and(|s| s.overflow == [0, 0]);
    Svg { size: (None, None), view, open, cost: had - left.get(), kids }
}

/// Trasformazione propria di un elemento, in una finestra `vp`: quella del CSS prende il posto dell'attributo.
fn own(e: &Element, s: &ComputedStyle, vp: (f32, f32)) -> M {
    if !s.turned() {
        return e.attr("transform").map_or(ID, transform);
    }
    around(s.matrix(vp.0, vp.1), (s.origin.0.resolve(vp.0), s.origin.1.resolve(vp.1)))
}

/// Un elemento dentro il disegno `top`, grande `w`×`h`: dal suo spazio all'angolo del disegno, il riquadro di quello che
/// contiene (angolo e angolo opposto), e il contorno se è una forma.
pub fn measure(i: Input, top: NodeId, n: NodeId, w: f32, h: f32) -> Option<(M, [f32; 4], Option<Path>)> {
    let mut line = alloc::vec![n];
    while *line.last()? != top {
        line.push(i.doc.parent(*line.last()?)?);
    }
    let mut cx = Cx { m: ID, vp: (w, h), copy: None, clip: false, depth: 0 };
    for &k in line.iter().rev() {
        let (e, s) = (i.doc.element(k)?, i.styles.get(k)?);
        if k != top {
            cx.m = mul(&cx.m, &own(e, s, cx.vp));
        }
        if e.name == "svg" {
            let get = |k: &str, whole: f32, d: f32| e.attr(k).and_then(|v| length(v, whole, s.font_size)).unwrap_or(d);
            let r = if k == top { [0.0, 0.0, w, h] } else { [get("x", cx.vp.0, 0.0), get("y", cx.vp.1, 0.0), get("width", cx.vp.0, cx.vp.0), get("height", cx.vp.1, cx.vp.1)] };
            let view = View::of(e);
            let m = mul(&[1.0, 0.0, 0.0, 1.0, r[0], r[1]], &view.map_or(ID, |v| v.place(r[2], r[3])));
            (cx.m, cx.vp) = (mul(&cx.m, &m), view.map_or((r[2], r[3]), |v| (v.b[2], v.b[3])));
        }
    }
    let left = Cell::new(WORK);
    let (e, s, mut b) = (i.doc.element(n)?, i.styles.get(n)?, Build::new(i, &left));
    let at = Cx { m: ID, ..cx };
    let (path, mut kids) = (b.shape(e, s, &at), Vec::new());
    let mut back = ID;
    match e.name.as_str() {
        _ if path.is_some() => {}
        "text" | "tspan" | "textPath" => b.text(n, e, s, &at, &mut kids),
        "use" | "image" => {
            b.node(n, &at, &mut kids);
            back = invert(&own(e, s, at.vp)).unwrap_or(ID);
        }
        _ => b.kids(n, &at, &mut kids),
    }
    let area = path.as_ref().map_or_else(|| bounds(&kids, &back), |p| p.extent(&ID));
    i.doc.toil((WORK - left.get()) / 64);
    Some((cx.m, area.unwrap_or([0.0; 4]), path))
}

/// File SVG letto, con i suoi stili.
pub struct Sprite {
    doc: Document,
    engine: StyleEngine,
    styles: Styles,
}

impl PartialEq for Sprite {
    fn eq(&self, o: &Sprite) -> bool {
        core::ptr::eq(self, o)
    }
}

impl core::fmt::Debug for Sprite {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "Sprite({} nodi)", self.doc.nodes.len())
    }
}

impl Sprite {
    pub fn load(data: &[u8], limit: Limit) -> Option<Sprite> {
        if limit.deep() || !limit.room(data.len() * 4) {
            return None;
        }
        let text = String::from_utf8_lossy(data);
        // Il lettore di HTML capisce anche l'SVG: basta togliere l'intestazione XML e i prefissi.
        let from = text.find("<svg")?;
        if text[..from].contains("<html") {
            return None;
        }
        let mut body = String::from(&text[from..]);
        if body.starts_with("<svg:") {
            body = body.replace("<svg:", "<").replace("</svg:", "</");
        }
        let doc = crate::html::parse_within(&body, false, limit.free);
        let mut sheets = alloc::vec![Rc::new(Stylesheet::parse(SVG_CSS, Origin::UserAgent))];
        sheets.extend(document_stylesheets(&doc));
        let mut engine = StyleEngine::new(sheets, Viewport { width: 300.0, height: 150.0 });
        engine.limit = limit;
        let styles = engine.compute(&doc, &MatchState::default(), None);
        Some(Sprite { doc, engine, styles })
    }
}

impl Svg {
    /// Disegno di un file. Gli stili sono solo i suoi, le immagini solo quelle scritte dentro; i
    /// caratteri sono quelli di sistema.
    pub fn load(data: &[u8], measure: &dyn TextMeasure, limit: Limit) -> Option<Svg> {
        Svg::within(data, measure, limit, &Cell::new(WORK))
    }

    /// Come `load`, coi passi di un altro disegno che lo contiene.
    pub(crate) fn within(data: &[u8], measure: &dyn TextMeasure, limit: Limit, left: &Cell<usize>) -> Option<Svg> {
        left.set(left.get().checked_sub(data.len() * CHAR + 10 * NODE)?);
        let Sprite { doc, styles, .. } = Sprite::load(data, limit)?;
        let root = doc.find_all_in(Document::ROOT, "svg").first().copied()?;
        let mut images = ImageCache::default();
        for n in doc.find_all_in(root, "image") {
            let href = doc.element(n).and_then(|e| e.attr("href").or_else(|| e.attr("xlink:href"))).unwrap_or("");
            if !limit.room(href.len() * 3) {
                break;
            }
            if let Some(p) = crate::url::data(href).and_then(|d| Pic::within(d.1, measure, limit, left)) {
                images.insert(href.into(), p);
            }
        }
        let s = styles.get(root)?;
        let side = |v: Size| match v { Size::Lp(l) if l.pct == 0.0 && l.px > 0.0 => Some(l.px), _ => None };
        let size = (side(s.width), side(s.height));
        let i = Input { doc: &doc, styles: &styles, measure, base: None, images: &images, viewport: (300.0, 150.0), focus: None, limit };
        let mut out = inline(i, root, size.0.unwrap_or(300.0), size.1.unwrap_or(150.0), left);
        if doc.element(root).and_then(View::of).is_none() {
            // Senza `viewBox` il disegno si stira col suo riquadro.
            out.view.fit = Fit::None;
            out.size = (Some(out.view.b[2]), Some(out.view.b[3]));
        } else {
            out.size = size;
        }
        Some(Svg { open: false, ..out })
    }
}

/// Forma di `clip-path` di un elemento della pagina, sul riquadro `[x, y, larghezza, altezza]`.
pub fn clip(i: Input, c: &ClipShape, r: [f32; 4], left: &Cell<usize>) -> Option<Rc<Vec<Node>>> {
    let mut b = Build::new(i, left);
    let cx = Cx { m: [1.0, 0.0, 0.0, 1.0, r[0], r[1]], vp: (r[2], r[3]), copy: None, clip: true, depth: 0 };
    b.clip(c, [0.0, 0.0, r[2], r[3]], &cx).map(Rc::new)
}

/// Filtro `url(#…)` di un elemento della pagina, sul riquadro `r`.
pub fn filter(i: Input, url: &str, r: [f32; 4], left: &Cell<usize>) -> Option<Rc<Fx>> {
    let b = Build::new(i, left);
    Fx::read(&b, b.target(url)?, &[1.0, 0.0, 0.0, 1.0, r[0], r[1]], [0.0, 0.0, r[2], r[3]]).map(Rc::new)
}

/// Lunghezza di un attributo; le percentuali valgono su `whole`.
pub(super) fn length(v: &str, whole: f32, em: f32) -> Option<f32> {
    let mut s = Scan::new(v);
    let n = s.num()?;
    Some(n * match s.rest() {
        "%" => whole / 100.0,
        "em" => em,
        "ex" | "ch" => em / 2.0,
        "rem" | "pc" => 16.0,
        "pt" => 4.0 / 3.0,
        "mm" => 96.0 / 25.4,
        "cm" => 96.0 / 2.54,
        "in" => 96.0,
        _ => 1.0,
    })
}

/// Attributo `transform`: numeri senza unità, angoli in gradi.
fn transform(v: &str) -> M {
    let mut m = ID;
    for part in v.split(')') {
        let Some((name, args)) = part.split_once('(') else { continue };
        let a = Scan::new(args).list();
        let g = |i: usize, d: f32| a.get(i).copied().unwrap_or(d);
        let tan = |d: f32| sin(d.to_radians()) / cos(d.to_radians());
        let t = match name.trim_matches(|c: char| c.is_whitespace() || c == ',') {
            "matrix" if a.len() >= 6 => [a[0], a[1], a[2], a[3], a[4], a[5]],
            "translate" => [1.0, 0.0, 0.0, 1.0, g(0, 0.0), g(1, 0.0)],
            "scale" => [g(0, 1.0), 0.0, 0.0, g(1, g(0, 1.0)), 0.0, 0.0],
            "rotate" => {
                let [a, b, c, d] = rotation(g(0, 0.0));
                around([a, b, c, d, 0.0, 0.0], (g(1, 0.0), g(2, 0.0)))
            }
            "skewX" => [1.0, 0.0, tan(g(0, 0.0)), 1.0, 0.0, 0.0],
            "skewY" => [1.0, tan(g(0, 0.0)), 0.0, 1.0, 0.0, 0.0],
            _ => continue,
        };
        m = mul(&m, &t);
    }
    m
}

fn rotation(deg: f32) -> [f32; 4] {
    let (s, c) = crate::math::sincos(deg.to_radians());
    [c, s, -s, c]
}

/// Matrice applicata attorno a `o`.
fn around(m: M, o: P) -> M {
    [m[0], m[1], m[2], m[3], m[4] + o.0 - m[0] * o.0 - m[2] * o.1, m[5] + o.1 - m[1] * o.0 - m[3] * o.1]
}

fn faded(c: Color, op: f32) -> Color {
    Color { a: (c.a as f32 * op.clamp(0.0, 1.0) + 0.5) as u8, ..c }
}

fn white(even: bool) -> Ink {
    Ink { fill: Paint::Flat(Color::WHITE), even, stroke: Paint::None, pen: Pen::default(), stroke_first: false, fixed: false }
}

fn group(m: M, kids: Vec<Node>) -> Group {
    Group { m, kids, opacity: 1.0, blend: 0, clip: None, mask: None, filter: None, fx: None }
}

/// `clip-path` con una forma di CSS, sul riquadro `r`.
fn clip_shape(b: &Build, c: &ClipShape, r: [f32; 4]) -> Option<(Path, bool)> {
    let [x, y, w, h] = r;
    let at = |p: &(Lp, Lp)| (x + p.0.resolve(w), y + p.1.resolve(h));
    Some(match c {
        ClipShape::Url(_) => return None,
        ClipShape::Inset(e, rad) => {
            let [t, r, b, l] = [e[0].resolve(h), e[1].resolve(w), e[2].resolve(h), e[3].resolve(w)];
            (path::round_rect(x + l, y + t, (w - l - r).max(0.0), (h - t - b).max(0.0), rad.map(|v| (v.0.resolve(w), v.1.resolve(h)))), false)
        }
        ClipShape::Ellipse(rad, circle, o) => {
            let c = at(o);
            // Distanze dai lati, per `closest-side` e `farthest-side`.
            let (dx, dy) = ((c.0 - x, x + w - c.0), (c.1 - y, y + h - c.1));
            let side = |far: u8, d: P| if far == 0 { d.0.abs().min(d.1.abs()) } else { d.0.abs().max(d.1.abs()) };
            let (rx, ry) = if *circle {
                let r = match rad[0] {
                    Ok(l) => l.resolve(sqrt((w * w + h * h) / 2.0)),
                    Err(0) => side(0, dx).min(side(0, dy)),
                    Err(f) => side(f, dx).max(side(f, dy)),
                };
                (r, r)
            } else {
                (rad[0].map_or_else(|f| side(f, dx), |l| l.resolve(w)), rad[1].map_or_else(|f| side(f, dy), |l| l.resolve(h)))
            };
            (path::ellipse(c.0, c.1, rx.max(0.0), ry.max(0.0)), false)
        }
        ClipShape::Polygon(even, p) if b.spend(p.len() * 20) && b.i.limit.room(p.len() * 96) => (path::poly(&p.iter().flat_map(|p| <[f32; 2]>::from(at(p))).collect::<Vec<_>>(), true), *even),
        ClipShape::Polygon(..) => return None,
        ClipShape::Path(even, d) => {
            let p = b.path(d);
            (if b.i.limit.room(p.0.len() * 28) { p.seen(&[1.0, 0.0, 0.0, 1.0, x, y]) } else { p }, *even)
        }
    })
}

impl<'a> Build<'a> {
    fn style(&self, n: NodeId, cx: &Cx<'a>) -> Option<&'a ComputedStyle> {
        match cx.copy.and_then(|c| c.styles.get(&n)) {
            Some(s) => Some(s),
            None => self.i.styles.get(n),
        }
    }

    /// Elemento a cui rimanda `url(#id)`.
    fn target(&self, url: &str) -> Option<NodeId> {
        self.i.styles.ids.get(url.trim().split_once('#')?.1).copied()
    }

    fn kids(&mut self, n: NodeId, cx: &Cx<'a>, out: &mut Vec<Node>) {
        for &k in self.i.doc.children(n) {
            if !self.spend(20) {
                return;
            }
            self.node(k, cx, out);
        }
    }

    fn node(&mut self, n: NodeId, up: &Cx<'a>, out: &mut Vec<Node>) {
        let doc = self.i.doc;
        let Some(e) = doc.element(n).filter(|e| e.ns == Namespace::Svg) else { return };
        let Some(s) = self.style(n, up).filter(|s| s.display != Display::None) else { return };
        if up.depth > 100 || !self.spend(NODE) {
            return;
        }
        // Una trasformazione CSS prende il posto dell'attributo.
        let own = e.attr("transform").filter(|_| !s.turned()).map_or(ID, transform);
        let mut cx = Cx { m: mul(&up.m, &own), depth: up.depth + 1, ..*up };
        let mut kids = Vec::new();
        let x = |k: &str| e.attr(k).and_then(|v| length(v, up.vp.0, s.font_size));
        let y = |k: &str| e.attr(k).and_then(|v| length(v, up.vp.1, s.font_size));
        match e.name.as_str() {
            "g" | "a" => self.kids(n, &cx, &mut kids),
            // Il primo ramo che sappiamo disegnare.
            "switch" => {
                for &k in doc.children(n) {
                    if kids.is_empty() && doc.element(k).is_some_and(|e| e.attr("requiredExtensions").is_none()) {
                        self.node(k, &cx, &mut kids);
                    }
                }
            }
            "svg" => {
                let r = [x("x").unwrap_or(0.0), y("y").unwrap_or(0.0), x("width").unwrap_or(up.vp.0), y("height").unwrap_or(up.vp.1)];
                self.window(n, e, s, r, &cx, &mut kids);
            }
            "use" => {
                cx.m = mul(&cx.m, &[1.0, 0.0, 0.0, 1.0, x("x").unwrap_or(0.0), y("y").unwrap_or(0.0)]);
                let side = (x("width"), y("height"));
                let copy = up.copy.map_or(&self.i.styles.uses, |c| &c.uses).get(&n);
                match (copy, href_id(e).and_then(|id| self.i.styles.ids.get(id))) {
                    (Some(copy), Some(&t)) => self.put(t, side, &Cx { copy: Some(copy), ..cx }, &mut kids),
                    _ => self.graft(e, s, side, &cx, &mut kids),
                }
            }
            "image" if !cx.clip => {
                let r = [x("x").unwrap_or(0.0), y("y").unwrap_or(0.0)];
                self.image(e, s, r, (x("width"), y("height")), &cx, &mut kids);
            }
            "text" if !s.visibility_hidden => self.text(n, e, s, &cx, &mut kids),
            _ => {
                if let Some(p) = self.shape(e, s, &cx).filter(|_| !s.visibility_hidden) {
                    let area = p.extent(&ID);
                    let ink = if cx.clip { white(s.ink.clip_even) } else { self.ink(s, area, &cx) };
                    let marks = !cx.clip && s.ink.markers.iter().any(Option::is_some) && matches!(e.name.as_str(), "path" | "line" | "polyline" | "polygon");
                    let mut points = Vec::new();
                    if marks {
                        let old = core::mem::replace(&mut self.line, (ink.fill.clone(), ink.stroke.clone()));
                        self.markers(&p, s, &cx, &mut points);
                        self.line = old;
                    }
                    if ink.fill != Paint::None || ink.stroke != Paint::None {
                        kids.push(Node::Shape(Shape { m: cx.m, path: Rc::new(p), area, ink }));
                    }
                    kids.append(&mut points);
                }
            }
        }
        self.wrap(s, up, &cx, kids, out);
    }

    /// Elemento `t` al posto di un `<use>`; `side`: la misura che dà a un `symbol`.
    fn put(&mut self, t: NodeId, side: (Option<f32>, Option<f32>), cx: &Cx<'a>, out: &mut Vec<Node>) {
        match (self.i.doc.element(t), self.style(t, cx)) {
            (Some(e), Some(s)) if matches!(e.name.as_str(), "symbol" | "svg") && s.display != Display::None => {
                let get = |v: Option<f32>, k: &str, whole: f32| v.or_else(|| length(e.attr(k)?, whole, 16.0)).unwrap_or(whole);
                let r = [0.0, 0.0, get(side.0, "width", cx.vp.0), get(side.1, "height", cx.vp.1)];
                self.window(t, e, s, r, cx, out);
            }
            _ => self.node(t, cx, out),
        }
    }

    /// `<use>` di un pezzo di un altro file: ha gli stili di quel file, ma eredita da qui.
    fn graft(&mut self, e: &Element, s: &ComputedStyle, side: (Option<f32>, Option<f32>), cx: &Cx, out: &mut Vec<Node>) {
        let Some((file, id)) = e.attr("href").or_else(|| e.attr("xlink:href")).and_then(|h| h.split_once('#')) else { return };
        let file = resolve(self.i.base, file);
        let Some((_, f)) = self.i.images.sprites.iter().find(|s| s.0 == file) else { return };
        let Some(&t) = f.styles.ids.get(id) else { return };
        let all = f.doc.nodes.len();
        if !self.spend(all * 20) || !self.i.limit.room(all * 32) {
            return;
        }
        let copy = f.engine.graft(&f.doc, &f.styles, t, &Rc::new(s.clone()));
        self.spend(copy.styles.len() * 5 * NODE);
        let mut b = Build::new(Input { doc: &f.doc, styles: &f.styles, ..self.i }, self.left);
        b.put(t, side, &Cx { copy: Some(&copy), ..*cx }, out);
    }

    /// `svg` o `symbol` interno: un'altra finestra nel riquadro `r`.
    fn window(&mut self, n: NodeId, e: &Element, s: &ComputedStyle, r: [f32; 4], cx: &Cx<'a>, out: &mut Vec<Node>) {
        let (w, h) = (r[2], r[3]);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let mut m = mul(&cx.m, &[1.0, 0.0, 0.0, 1.0, r[0], r[1]]);
        let frame = m;
        let mut vp = (w, h);
        if let Some(v) = View::of(e) {
            m = mul(&m, &v.place(w, h));
            vp = (v.b[2], v.b[3]);
        }
        let at = out.len();
        self.kids(n, &Cx { m, vp, ..*cx }, out);
        // Si ritaglia solo quello che esce.
        let inside = |n: &[Node]| invert(&frame).and_then(|i| bounds(n, &i)).map_or(true, |b| b[0] >= -0.01 * w && b[1] >= -0.01 * h && b[2] <= 1.01 * w && b[3] <= 1.01 * h);
        if s.overflow != [0, 0] && !cx.clip && !inside(&out[at..]) {
            let kids = out.split_off(at);
            let edge = Shape::new(frame, path::rect(0.0, 0.0, w, h, 0.0, 0.0), white(false));
            out.push(Node::Group(Box::new(Group { clip: Some(Rc::new(alloc::vec![edge])), ..group(frame, kids) })));
        }
    }

    /// Contorno di una forma semplice.
    fn shape(&self, e: &Element, s: &ComputedStyle, cx: &Cx) -> Option<Path> {
        let (vw, vh) = cx.vp;
        let diag = sqrt((vw * vw + vh * vh) / 2.0);
        let get = |k: &str, whole: f32| e.attr(k).and_then(|v| length(v, whole, s.font_size));
        let (x, y) = (|k: &str| get(k, vw).unwrap_or(0.0), |k: &str| get(k, vh).unwrap_or(0.0));
        Some(match e.name.as_str() {
            "path" => self.path(e.attr("d")?),
            "rect" => {
                let side = |css: Size, k: &str, whole: f32| if let Size::Lp(l) = css { l.resolve(whole) } else { get(k, whole).unwrap_or(0.0) };
                let (w, h) = (side(s.width, "width", vw), side(s.height, "height", vh));
                let (rx, ry) = (get("rx", vw), get("ry", vh));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
                if w <= 0.0 || h <= 0.0 {
                    return None;
                }
                path::rect(x("x"), y("y"), w, h, rx, ry)
            }
            "circle" => {
                let r = get("r", diag).filter(|r| *r > 0.0)?;
                path::ellipse(x("cx"), y("cy"), r, r)
            }
            "ellipse" => {
                let (rx, ry) = (get("rx", vw), get("ry", vh));
                path::ellipse(x("cx"), y("cy"), rx.or(ry).filter(|r| *r > 0.0)?, ry.or(rx).filter(|r| *r > 0.0)?)
            }
            "line" => path::poly(&[x("x1"), y("y1"), x("x2"), y("y2")], false),
            k @ ("polyline" | "polygon") => {
                let v = self.list(e.attr("points")?);
                if !self.i.limit.room(v.len() * 48) {
                    return None;
                }
                path::poly(&v, k == "polygon")
            }
            _ => return None,
        })
    }

    /// Riempimento e tratto; `area`: riquadro della forma, per le sfumature che la seguono.
    fn ink(&mut self, s: &ComputedStyle, area: Option<[f32; 4]>, cx: &Cx<'a>) -> Ink {
        let k = &s.ink;
        let diag = sqrt((cx.vp.0 * cx.vp.0 + cx.vp.1 * cx.vp.1) / 2.0);
        let width = k.width.resolve(diag);
        let stroke = if width > 0.0 { self.paint(&k.stroke, k.stroke_op, s, area, cx) } else { Paint::None };
        Ink {
            fill: self.paint(&k.fill, k.fill_op, s, area, cx),
            even: k.even,
            pen: if stroke == Paint::None { Pen::default() } else {
                Pen { width, cap: k.cap, join: k.join, miter: k.miter, dash: k.dash.iter().map(|d| d.resolve(diag)).collect(), dash_at: k.dash_at.resolve(diag) }
            },
            stroke,
            stroke_first: k.stroke_first,
            fixed: s.svg.fixed_stroke,
        }
    }

    fn paint(&mut self, p: &SvgPaint, op: f32, s: &ComputedStyle, area: Option<[f32; 4]>, cx: &Cx<'a>) -> Paint {
        let flat = |c: Color| match faded(c, op) {
            c if c.a == 0 => Paint::None,
            c => Paint::Flat(c),
        };
        match p {
            SvgPaint::None => Paint::None,
            SvgPaint::Current => flat(s.color),
            SvgPaint::Color(c) => flat(*c),
            SvgPaint::Context(stroke) => if *stroke { self.line.1.clone() } else { self.line.0.clone() },
            SvgPaint::Url(u, other) => {
                let area = area.map(|b| [b[0], b[1], b[2] - b[0], b[3] - b[1]]);
                let t = self.target(u);
                let made = match t.and_then(|t| self.i.doc.element(t)).map(|e| e.name.as_str()) {
                    Some("linearGradient" | "radialGradient") => self.gradient(t.unwrap(), op, area, cx),
                    Some("pattern") => self.pattern(t.unwrap(), op, area, cx),
                    _ => None,
                };
                made.or(other.map(flat)).unwrap_or(Paint::None)
            }
        }
    }

    /// L'elemento e quelli che copia con `href`, dal più vicino.
    fn chain(&self, n: NodeId) -> Vec<NodeId> {
        let mut out = alloc::vec![n];
        while let Some(&k) = self.i.doc.element(out[out.len() - 1]).and_then(href_id).and_then(|id| self.i.styles.ids.get(id)) {
            if out.contains(&k) || out.len() > 16 {
                break;
            }
            out.push(k);
        }
        out
    }

    fn gradient(&self, n: NodeId, op: f32, area: Option<[f32; 4]>, cx: &Cx<'a>) -> Option<Paint> {
        let doc = self.i.doc;
        let chain = self.chain(n);
        let get = |k: &str| chain.iter().find_map(|&n| doc.element(n)?.attr(k));
        let mut stops: Vec<(f32, Color)> = Vec::new();
        let kids = chain.iter().map(|&c| doc.children(c)).find(|l| l.iter().any(|&k| doc.element(k).is_some_and(|e| e.name == "stop"))).unwrap_or(&[]);
        if !self.spend(NODE + kids.len() * 50) || !self.i.limit.room(kids.len() * 40) {
            return None;
        }
        for &k in kids {
            let (Some(e), Some(s)) = (doc.element(k).filter(|e| e.name == "stop"), self.style(k, cx)) else { continue };
            let at = e.attr("offset").and_then(|v| length(v, 1.0, 1.0)).unwrap_or(0.0).clamp(0.0, 1.0);
            stops.push((at.max(stops.last().map_or(0.0, |l| l.0)), faded(s.svg.stop, s.svg.stop_op * op)));
        }
        let last = stops.last()?.1;
        let user = get("gradientUnits") == Some("userSpaceOnUse");
        let (base, vp) = if user { (ID, cx.vp) } else {
            // Senza larghezza o altezza la sfumatura non ha dove stendersi.
            let [x, y, w, h] = area.filter(|a| a[2] > 0.0 && a[3] > 0.0)?;
            ([w, 0.0, 0.0, h, x, y], (1.0, 1.0))
        };
        let em = 16.0;
        let val = |k: &str, whole: f32, d: f32| get(k).and_then(|v| length(v, whole, em)).unwrap_or(d * whole);
        let (kind, space) = if doc.element(n)?.name == "linearGradient" {
            let (x1, y1, x2, y2) = (val("x1", vp.0, 0.0), val("y1", vp.1, 0.0), val("x2", vp.0, 1.0), val("y2", vp.1, 0.0));
            let (dx, dy) = (x2 - x1, y2 - y1);
            if dx == 0.0 && dy == 0.0 {
                return Some(Paint::Flat(last));
            }
            (Kind::Line, [dx, dy, -dy, dx, x1, y1])
        } else {
            let (c, r) = ((val("cx", vp.0, 0.5), val("cy", vp.1, 0.5)), val("r", sqrt((vp.0 * vp.0 + vp.1 * vp.1) / 2.0), 0.5));
            let f = (get("fx").map_or(c.0, |_| val("fx", vp.0, 0.5)), get("fy").map_or(c.1, |_| val("fy", vp.1, 0.5)));
            if r <= 0.0 {
                return Some(Paint::Flat(last));
            }
            (Kind::Ring(((f.0 - c.0) / r, (f.1 - c.1) / r)), [r, 0.0, 0.0, r, c.0, c.1])
        };
        let m = mul(&mul(&base, &get("gradientTransform").map_or(ID, transform)), &space);
        let spread = match get("spreadMethod") { Some("repeat") => 1, Some("reflect") => 2, _ => 0 };
        Some(Paint::Gradient(Rc::new(Gradient { kind, m, spread, stops, raw: true })))
    }

    fn pattern(&mut self, n: NodeId, op: f32, area: Option<[f32; 4]>, cx: &Cx<'a>) -> Option<Paint> {
        let doc = self.i.doc;
        let chain = self.chain(n);
        let get = |k: &str| chain.iter().find_map(|&n| doc.element(n)?.attr(k));
        let from = *chain.iter().find(|&&c| doc.children(c).iter().any(|&k| doc.element(k).is_some()))?;
        if cx.depth > 20 {
            return None;
        }
        let user = get("patternUnits") == Some("userSpaceOnUse");
        let (o, vp) = if user { ([0.0, 0.0, 1.0, 1.0], cx.vp) } else { (area?, (1.0, 1.0)) };
        let val = |k: &str, whole: f32| get(k).and_then(|v| length(v, whole, 16.0)).unwrap_or(0.0);
        let (x, y, w, h) = (o[0] + val("x", vp.0) * o[2], o[1] + val("y", vp.1) * o[3], val("width", vp.0) * o[2], val("height", vp.1) * o[3]);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        // Il contenuto sta nello spazio della forma, o in quello della sua finestra.
        let (inner, vp) = match chain.iter().find_map(|&n| View::of(doc.element(n)?)) {
            Some(v) => (v.place(w, h), (v.b[2], v.b[3])),
            None if get("patternContentUnits") == Some("objectBoundingBox") => {
                let a = area?;
                ([a[2], 0.0, 0.0, a[3], a[0] - x, a[1] - y], (1.0, 1.0))
            }
            None => ([1.0, 0.0, 0.0, 1.0, -x, -y], cx.vp),
        };
        let mut kids = Vec::new();
        self.kids(from, &Cx { m: inner, vp, depth: cx.depth + 10, ..*cx }, &mut kids);
        let m = mul(&get("patternTransform").map_or(ID, transform), &[1.0, 0.0, 0.0, 1.0, x, y]);
        Some(Paint::Pattern(Rc::new(Pattern { m, size: (w, h), kids, opacity: op })))
    }

    /// Punte di freccia e altri segni sui vertici di una linea.
    fn markers(&mut self, p: &Path, s: &ComputedStyle, cx: &Cx<'a>, out: &mut Vec<Node>) {
        let doc = self.i.doc;
        if !self.spend(p.0.len() * 20) || !self.i.limit.room(p.0.len() * 128) {
            return;
        }
        let c = p.corners();
        let last = c.len().saturating_sub(1);
        for (i, &(at, a, b)) in c.iter().enumerate() {
            let which = if i == 0 { 0 } else if i == last { 2 } else { 1 };
            let Some(n) = s.ink.markers[which].as_deref().and_then(|u| self.target(u)) else { continue };
            let Some(e) = doc.element(n).filter(|e| e.name == "marker" && cx.depth < 20) else { continue };
            let num = |k: &str, d: f32| e.attr(k).and_then(|v| length(v, 0.0, 16.0)).unwrap_or(d);
            let turn = match e.attr("orient") {
                // A metà strada fra la direzione d'arrivo e quella di partenza.
                Some("auto" | "auto-start-reverse") => {
                    let mid = (cos(a) + cos(b), sin(a) + sin(b));
                    let back = which == 0 && e.attr("orient") == Some("auto-start-reverse");
                    atan2(mid.1, mid.0).to_degrees() + if back { 180.0 } else { 0.0 }
                }
                v => v.and_then(|v| Scan::new(v).num()).unwrap_or(0.0),
            };
            let k = if e.attr("markerUnits") == Some("userSpaceOnUse") { 1.0 } else { s.ink.width.resolve(1.0) };
            let (w, h) = (num("markerWidth", 3.0), num("markerHeight", 3.0));
            let v = View::of(e);
            let inner = v.map_or(ID, |v| v.place(w, h));
            let r = put(&inner, (num("refX", 0.0), num("refY", 0.0)));
            let t = rotation(turn).map(|v| v * k);
            let m = mul(&mul(&cx.m, &[t[0], t[1], t[2], t[3], at.0, at.1]), &mul(&[1.0, 0.0, 0.0, 1.0, -r.0, -r.1], &inner));
            self.kids(n, &Cx { m, vp: v.map_or((w, h), |v| (v.b[2], v.b[3])), copy: None, clip: false, depth: cx.depth + 10 }, out);
        }
    }

    fn image(&mut self, e: &Element, s: &ComputedStyle, at: [f32; 2], size: (Option<f32>, Option<f32>), cx: &Cx<'a>, out: &mut Vec<Node>) {
        let Some(href) = e.attr("href").or_else(|| e.attr("xlink:href")).filter(|_| !s.visibility_hidden) else { return };
        let Some(pic) = self.i.images.find(&resolve(self.i.base, href)) else { return };
        let nat = pic.natural(300.0, 150.0);
        let (w, h) = match size {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * nat.1 / nat.0),
            (None, Some(h)) => (h * nat.0 / nat.1, h),
            _ => nat,
        };
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let v = View::new([0.0, 0.0, nat.0, nat.1], e);
        let frame = mul(&cx.m, &[1.0, 0.0, 0.0, 1.0, at[0], at[1]]);
        let img = Node::Image { m: mul(&frame, &v.place(w, h)), size: nat, pic: pic.clone() };
        if v.fit == Fit::Slice {
            let edge = Shape::new(frame, path::rect(0.0, 0.0, w, h, 0.0, 0.0), white(false));
            out.push(Node::Group(Box::new(Group { clip: Some(Rc::new(alloc::vec![edge])), ..group(frame, alloc::vec![img]) })));
        } else {
            out.push(img);
        }
    }

    /// Trasformazione CSS, opacità, ritaglio, maschera e filtri dell'elemento attorno ai suoi pezzi.
    fn wrap(&mut self, s: &ComputedStyle, up: &Cx<'a>, cx: &Cx<'a>, kids: Vec<Node>, out: &mut Vec<Node>) {
        let opacity = s.opacity * s.filter.map_or(1.0, |f| f.fade);
        if kids.is_empty() || (opacity <= 0.0 && !cx.clip) {
            return;
        }
        let mut g = group(cx.m, kids);
        // Riquadro dell'elemento, solo se serve.
        let area = |k: &[Node]| {
            let b = invert(&cx.m).and_then(|i| bounds(k, &i)).unwrap_or([0.0; 4]);
            [b[0], b[1], b[2] - b[0], b[3] - b[1]]
        };
        if !cx.clip {
            g.opacity = opacity;
            g.blend = s.blend;
            g.filter = s.filter.filter(|f| !f.clear());
            if let Some(u) = &s.filter_url {
                g.fx = self.target(u).and_then(|f| Fx::read(self, f, &cx.m, area(&g.kids))).map(Rc::new);
            }
            if let Some(BgImage::Url(u)) = s.mask.image.first() {
                g.mask = self.target(u).and_then(|n| self.mask(n, area(&g.kids), cx));
            }
        }
        if let Some(c) = &s.clip_path {
            g.clip = self.clip(c, area(&g.kids), cx).map(Rc::new);
        }
        if s.turned() {
            let r = if s.svg.fill_box { area(&g.kids) } else { [0.0, 0.0, cx.vp.0, cx.vp.1] };
            let o = (r[0] + s.origin.0.resolve(r[2]), r[1] + s.origin.1.resolve(r[3]));
            let back = invert(&up.m).unwrap_or(ID);
            let mut one = [Node::Group(Box::new(g))];
            shift(&mut one, &mul(&mul(&up.m, &around(s.matrix(r[2], r[3]), o)), &back));
            let [Node::Group(b)] = one else { return };
            g = *b;
        }
        // Chi si fonde dentro un gruppo isolato non vede ciò che sta sotto il gruppo.
        let apart = s.isolate && g.kids.iter().any(|k| matches!(k, Node::Group(g) if g.blend != 0));
        let plain = g.clip.is_none() && g.mask.is_none() && g.fx.is_none() && g.filter.is_none() && g.blend == 0 && !apart;
        if plain && g.opacity >= 1.0 {
            return out.append(&mut g.kids);
        }
        // Una forma sola con un colore solo: l'opacità va nel colore.
        if let (true, [Node::Shape(k)]) = (plain, g.kids.as_mut_slice()) {
            let p = match (&mut k.ink.fill, &mut k.ink.stroke) {
                (Paint::Flat(c), Paint::None) | (Paint::None, Paint::Flat(c)) => Some(c),
                _ => None,
            };
            if let Some(c) = p {
                *c = faded(*c, g.opacity);
                return out.append(&mut g.kids);
            }
        }
        out.push(Node::Group(Box::new(g)));
    }

    /// Forme che ritagliano, nello spazio di `cx`; `area` è il riquadro di chi si ritaglia.
    fn clip(&mut self, c: &ClipShape, area: [f32; 4], cx: &Cx<'a>) -> Option<Vec<Node>> {
        let ClipShape::Url(u) = c else {
            let (p, even) = clip_shape(self, c, area)?;
            return Some(alloc::vec![Shape::new(cx.m, p, white(even))]);
        };
        let n = self.target(u)?;
        let e = self.i.doc.element(n).filter(|e| e.name == "clipPath" && cx.depth < 60)?;
        let mut m = mul(&cx.m, &e.attr("transform").map_or(ID, transform));
        if e.attr("clipPathUnits") == Some("objectBoundingBox") {
            m = mul(&m, &[area[2], 0.0, 0.0, area[3], area[0], area[1]]);
        }
        let cx = Cx { m, copy: None, clip: true, depth: cx.depth + 10, ..*cx };
        let mut kids = Vec::new();
        self.kids(n, &cx, &mut kids);
        // Un ritaglio può essere a sua volta ritagliato.
        if let Some(c) = self.i.styles.get(n).and_then(|s| s.clip_path.as_deref()) {
            let up = self.clip(c, area, &cx)?;
            kids = alloc::vec![Node::Group(Box::new(Group { clip: Some(Rc::new(up)), ..group(m, kids) }))];
        }
        Some(kids)
    }

    fn mask(&mut self, n: NodeId, area: [f32; 4], cx: &Cx<'a>) -> Option<(Rc<Vec<Node>>, bool)> {
        let e = self.i.doc.element(n).filter(|e| e.name == "mask" && cx.depth < 60)?;
        let mut m = cx.m;
        if e.attr("maskContentUnits") == Some("objectBoundingBox") {
            m = mul(&m, &[area[2], 0.0, 0.0, area[3], area[0], area[1]]);
        }
        let mut kids = Vec::new();
        self.kids(n, &Cx { m, copy: None, clip: false, depth: cx.depth + 10, ..*cx }, &mut kids);
        Some((Rc::new(kids), self.i.styles.get(n).is_some_and(|s| s.svg.mask_alpha)))
    }

    // --- Testo -------------------------------------------------------------------------------------

    fn text(&mut self, n: NodeId, e: &Element, s: &'a ComputedStyle, cx: &Cx<'a>, out: &mut Vec<Node>) {
        let mut runs = Vec::new();
        self.runs(n, e, s, cx, &mut Wait { space: true, ..Wait::default() }, None, &mut runs);
        if let Some(r) = runs.last_mut().filter(|r| r.0.text.ends_with(' ')) {
            r.0.text.pop();
        }
        runs.retain(|r| !r.0.text.is_empty());
        let Some(first) = runs.first() else { return };
        // Stima del riquadro: basta alle sfumature e per sapere dove si disegna.
        let (mut w, mut b) = (0.0f32, [f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        let (mut x, mut y) = (0.0, 0.0);
        let anchor = first.0.anchor as f32 / 2.0;
        for (r, _) in &runs {
            if let Some(&v) = r.x.first() {
                (x, w) = (v, 0.0);
            }
            y = r.y.first().copied().unwrap_or(y) + r.dy.first().copied().unwrap_or(0.0);
            w += r.face.width(&r.text, r.size, r.gap);
            let far = r.x.iter().fold(x + w, |a, v| a.max(v + r.size));
            b = [b[0].min(x - w * anchor), b[1].min(y - r.size * 0.95), b[2].max(far - w * anchor), b[3].max(y + r.size * 0.25)];
        }
        let length = e.attr("textLength").and_then(|v| length(v, cx.vp.0, s.font_size)).map(|l| (l, e.attr("lengthAdjust") == Some("spacingAndGlyphs")));
        // Lungo una linea il testo non si allontana più della sua altezza.
        let along = |r: &(Run, _)| r.0.along.as_ref()?.0.extent(&ID).map(|a| [a[0] - r.0.size, a[1] - r.0.size, a[2] + r.0.size, a[3] + r.0.size]);
        b = runs.iter().fold(None, |a, r| super::join(a, along(r))).unwrap_or(b);
        // Ora che si sa dove sta il testo, i colori che ne seguono il riquadro.
        let runs = runs.into_iter().map(|(r, s)| Run { ink: if cx.clip { white(false) } else { self.ink(s, Some(b), cx) }, ..r }).collect();
        out.push(Node::Text(Box::new(Text { m: cx.m, runs, length, area: b })));
    }

    #[allow(clippy::too_many_arguments)]
    fn runs(&mut self, n: NodeId, e: &Element, s: &'a ComputedStyle, cx: &Cx<'a>, st: &mut Wait, along: Option<&(Rc<Path>, f32, bool)>, out: &mut Vec<(Run, &'a ComputedStyle)>) {
        let list = |k: &str, whole: f32| -> Option<Vec<f32>> {
            let v = e.attr(k).filter(|v| self.spend(v.len() * CHAR) && self.i.limit.room(v.len() * 8))?;
            Some(v.split([' ', ',', '\n', '\t']).filter_map(|p| length(p, whole, s.font_size)).collect())
        };
        // Le posizioni aspettano la prima lettera, anche se è di un elemento più interno.
        for (slot, v) in st.at.iter_mut().zip([list("x", cx.vp.0), list("y", cx.vp.1), list("dx", cx.vp.0), list("dy", cx.vp.1), list("rotate", 0.0)]) {
            if let Some(v) = v {
                *slot = v;
            }
        }
        let keep = e.attr("xml:space") == Some("preserve") || matches!(s.white_space, WhiteSpace::Pre | WhiteSpace::PreWrap);
        for &k in self.i.doc.children(n) {
            if !self.spend(NODE + st.at.iter().map(|v| v.len()).sum::<usize>()) {
                return;
            }
            match &self.i.doc.node(k).data {
                NodeData::Text(t) => {
                    if !self.spend(t.len() * CHAR) || !self.i.limit.room(t.len() * 8) {
                        return;
                    }
                    let mut text = String::new();
                    for c in t.chars() {
                        let sp = matches!(c, ' ' | '\n' | '\t' | '\r');
                        if !sp || keep || !st.space {
                            text.push(if sp { ' ' } else { c });
                        }
                        st.space = sp;
                    }
                    if text.is_empty() {
                        continue;
                    }
                    // Le posizioni che avanzano valgono per le lettere dopo.
                    let n = text.chars().count();
                    let [x, y, dx, dy, turn] = st.at.each_mut().map(|v| {
                        let rest = v.split_off(n.min(v.len()));
                        core::mem::replace(v, rest)
                    });
                    let run = Run {
                        text, x, y, dx, dy, turn, face: self.i.face(s), size: s.font_size, gap: (s.letter_spacing, s.word_spacing),
                        anchor: s.ink.anchor, base: s.svg.baseline, ink: white(false), under: s.underline, along: along.cloned(),
                    };
                    out.push((run, s));
                }
                NodeData::Element(e) if matches!(e.name.as_str(), "tspan" | "a" | "textPath") => {
                    let Some(ks) = self.style(k, cx).filter(|s| s.display != Display::None && !s.visibility_hidden) else { continue };
                    if cx.depth > 100 {
                        continue;
                    }
                    let own = (e.name == "textPath").then(|| {
                        let t = href_id(e).and_then(|id| self.i.styles.ids.get(id)).and_then(|&t| Some((t, self.i.doc.element(t)?)));
                        let (t, pe) = t?;
                        let p = self.shape(pe, self.style(t, cx)?, cx)?.seen(&pe.attr("transform").map_or(ID, transform));
                        let at = e.attr("startOffset").unwrap_or("0");
                        Some((Rc::new(p), length(at, 1.0, s.font_size)?, at.trim().ends_with('%')))
                    });
                    if own == Some(None) {
                        continue;
                    }
                    self.runs(k, e, ks, &Cx { depth: cx.depth + 1, ..*cx }, st, own.flatten().as_ref().or(along), out);
                }
                _ => {}
            }
        }
    }
}

/// Stato mentre si raccoglie un testo: posizioni in attesa (`x`, `y`, `dx`, `dy`, `rotate`) e se
/// l'ultimo carattere era uno spazio.
#[derive(Default)]
struct Wait {
    at: [Vec<f32>; 5],
    space: bool,
}
