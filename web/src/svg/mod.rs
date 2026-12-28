//! SVG: scena pronta da disegnare, dalla pagina o da un file. `build` la costruisce con gli stili
//! della cascata, `draw` la porta in pixel a qualunque misura, `fx` applica i filtri.

mod build;
pub(crate) mod draw;
pub mod fx;
pub mod path;

pub use build::{clip, filter, inline, measure, Sprite, WORK};
pub use draw::cover;

use crate::css::style::Filter;
use crate::css::values::Color;
use crate::dom::Element;
use crate::image::Pic;
use crate::font::Face;
use crate::raster::{mul, put, Gradient, ID, M};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use fx::Fx;
use path::{Path, Pen, Scan};

/// Disegno in unità della sua finestra: vale a ogni misura.
#[derive(Clone, Debug, PartialEq)]
pub struct Svg {
    /// Larghezza e altezza dichiarate, in px CSS.
    pub size: (Option<f32>, Option<f32>),
    pub view: View,
    /// `overflow: visible`: il disegno può uscire dal riquadro.
    pub open: bool,
    /// Passi serviti a leggerlo: due disegni uguali ne hanno altrettanti.
    pub cost: usize,
    pub kids: Vec<Node>,
}

/// Parte del disegno che si vede (`viewBox`) e come sta nel riquadro (`preserveAspectRatio`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Angolo, larghezza e altezza.
    pub b: [f32; 4],
    /// Dove va lo spazio che avanza: 0 inizio, 0,5 centro, 1 fine.
    pub align: (f32, f32),
    pub fit: Fit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Tutto dentro.
    Meet,
    /// Copre il riquadro.
    Slice,
    /// Stirato.
    None,
}

impl View {
    /// `viewBox` di un elemento, se ce n'è uno valido.
    pub fn of(e: &Element) -> Option<View> {
        let v = Scan::new(e.attr("viewBox")?).list();
        let b: [f32; 4] = v.try_into().ok()?;
        (b[2] > 0.0 && b[3] > 0.0).then(|| View::new(b, e))
    }

    fn new(b: [f32; 4], e: &Element) -> View {
        let p = e.attr("preserveAspectRatio").unwrap_or("");
        let at = |lo: &str, hi: &str| if p.contains(lo) { 0.0 } else if p.contains(hi) { 1.0 } else { 0.5 };
        let fit = if p.contains("none") { Fit::None } else if p.contains("slice") { Fit::Slice } else { Fit::Meet };
        View { b, align: (at("xMin", "xMax"), at("YMin", "YMax")), fit }
    }

    /// Matrice dal disegno a un riquadro `w`×`h` con l'angolo nell'origine.
    pub fn place(&self, w: f32, h: f32) -> M {
        let [x, y, vw, vh] = self.b;
        let (mut sx, mut sy) = (w / vw, h / vh);
        match self.fit {
            Fit::Meet => (sx, sy) = (sx.min(sy), sx.min(sy)),
            Fit::Slice => (sx, sy) = (sx.max(sy), sx.max(sy)),
            Fit::None => {}
        }
        [sx, 0.0, 0.0, sy, (w - vw * sx) * self.align.0 - x * sx, (h - vh * sy) * self.align.1 - y * sy]
    }
}

/// Pezzo del disegno. Le matrici portano tutte allo spazio della scena.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Shape(Shape),
    Text(Box<Text>),
    /// Immagine: `m` porta il suo riquadro `size` nella scena.
    Image { m: M, size: (f32, f32), pic: Pic },
    Group(Box<Group>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub m: M,
    pub path: Rc<Path>,
    /// Riquadro del contorno, nel suo spazio.
    pub area: Option<[f32; 4]>,
    pub ink: Ink,
}

impl Shape {
    fn new(m: M, path: Path, ink: Ink) -> Node {
        Node::Shape(Shape { m, area: path.extent(&ID), path: Rc::new(path), ink })
    }
}

/// Con che cosa si riempie e si traccia una forma.
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub fill: Paint,
    /// Regola pari-dispari.
    pub even: bool,
    pub stroke: Paint,
    pub pen: Pen,
    /// Il tratto sta sotto.
    pub stroke_first: bool,
    /// Il tratto non cambia spessore quando il disegno si ingrandisce.
    pub fixed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    None,
    Flat(Color),
    /// Nello spazio della forma.
    Gradient(Rc<Gradient>),
    Pattern(Rc<Pattern>),
    Tile(Rc<Tile>),
}

/// Mattonella che si ripete: `m` porta il suo spazio (0..larghezza, 0..altezza) in quello della forma.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub m: M,
    pub size: (f32, f32),
    pub kids: Vec<Node>,
    pub opacity: f32,
}

/// Pixel già pronti: `m` porta i loro nello spazio della forma.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub px: Rc<Vec<u32>>,
    /// Il primo pixel, quanti ce ne sono in una riga del foglio, e la parte che serve.
    pub at: usize,
    pub stride: usize,
    pub size: (i32, i32),
    pub m: M,
    /// Vedi `raster::Sampler`.
    pub wrap: [u8; 2],
    pub near: bool,
}

/// Elemento con opacità, ritaglio, maschera o filtri: si disegna a parte.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Spazio dell'elemento, per le misure di filtri.
    pub m: M,
    pub kids: Vec<Node>,
    pub opacity: f32,
    /// Indice in `css::style::BLENDS`.
    pub blend: u8,
    pub clip: Option<Rc<Vec<Node>>>,
    /// Maschera; `true`: conta l'alfa invece della luminosità.
    pub mask: Option<(Rc<Vec<Node>>, bool)>,
    pub filter: Option<Filter>,
    pub fx: Option<Rc<Fx>>,
}

/// Elemento `text`: pezzi con lo stesso stile, uno dopo l'altro.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub m: M,
    pub runs: Vec<Run>,
    /// `textLength` e se si stirano anche le lettere.
    pub length: Option<(f32, bool)>,
    /// Riquadro stimato, nello spazio del testo.
    pub area: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    /// Posizioni assolute e spostamenti, lettera per lettera (di solito uno solo o nessuno).
    pub x: Vec<f32>,
    pub y: Vec<f32>,
    pub dx: Vec<f32>,
    pub dy: Vec<f32>,
    pub turn: Vec<f32>,
    pub face: Rc<Face>,
    pub size: f32,
    /// Spazio in più dopo ogni lettera e dopo ogni spazio.
    pub gap: (f32, f32),
    pub anchor: u8,
    /// Come `SvgOwn::baseline`.
    pub base: u8,
    pub ink: Ink,
    pub under: bool,
    /// `textPath`: linea da seguire e punto di partenza (frazione se `true`).
    pub along: Option<(Rc<Path>, f32, bool)>,
}

/// Riquadro `[x0, y0, x1, y1]` trasformato: quello che lo contiene.
pub fn turned(b: [f32; 4], m: &M) -> [f32; 4] {
    let mut o = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])] {
        let q = put(m, p);
        o = [o[0].min(q.0), o[1].min(q.1), o[2].max(q.0), o[3].max(q.1)];
    }
    o
}

fn join(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> Option<[f32; 4]> {
    match (a, b) {
        (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]),
        (a, b) => a.or(b),
    }
}

/// Riquadro delle forme viste da `m`, senza contare tratti e filtri.
pub fn bounds(nodes: &[Node], m: &M) -> Option<[f32; 4]> {
    nodes.iter().fold(None, |a, n| {
        join(a, match n {
            Node::Shape(s) => s.area.map(|b| turned(b, &mul(m, &s.m))),
            Node::Text(t) => Some(turned(t.area, &mul(m, &t.m))),
            Node::Image { m: im, size, .. } => Some(turned([0.0, 0.0, size.0, size.1], &mul(m, im))),
            Node::Group(g) => bounds(&g.kids, m),
        })
    })
}

/// Sposta i pezzi già pronti con `a`, che agisce nello spazio della scena.
pub fn shift(nodes: &mut [Node], a: &M) {
    let rc = |v: &mut Rc<Vec<Node>>| shift(Rc::<Vec<Node>>::make_mut(v), a);
    for n in nodes {
        match n {
            Node::Shape(s) => s.m = mul(a, &s.m),
            Node::Text(t) => t.m = mul(a, &t.m),
            Node::Image { m, .. } => *m = mul(a, m),
            Node::Group(g) => {
                g.m = mul(a, &g.m);
                shift(&mut g.kids, a);
                g.clip.iter_mut().for_each(rc);
                g.mask.iter_mut().for_each(|k| rc(&mut k.0));
            }
        }
    }
}
