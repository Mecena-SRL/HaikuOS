//! Seconda passata: dai frammenti ai comandi di disegno, nell'ordine di impilamento (CSS 2.1
//! App. E), con le zone sensibili al puntatore e i riquadri degli elementi.

use crate::svg;
use super::flow::{inline_level, len, mar, Frag, Kind, Layout, TextFrag};
use super::{byte, direction, units, Edit, BulletKind, Hit, How, Item, LayerSpec, Link, Page, Paint, Pin, Place, Radii, Rect, Scroller, SHARP};
use crate::css::cascade::{BgImage, BgSize, BorderStyle, ComputedStyle, Display, Filter, Layers, Position, Size, TextAlign, WhiteSpace};
use crate::css::syntax::parse_values;
use crate::css::color::steps;
use crate::css::values::{parse_color, Color, Lp};
use crate::dom::{Document, Element, NodeId};
use crate::math::{floor, sqrt};
use crate::raster::{Gradient, Kind as Way};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// `Env::scroller`: scorre la pagina; o niente si muove (riquadro ritagliato che non scorre).
const PAGE: u32 = u32::MAX;
const STILL: u32 = u32::MAX - 1;

const BLUE: Color = Color::rgb(0x0b, 0x57, 0xd0);
const GREY: Color = Color::rgb(0x76, 0x76, 0x76);
const PALE: Color = Color::rgb(0xe3, 0xe3, 0xe3);
/// Dietro il testo scelto.
pub const CHOSEN: Color = Color { r: 0x0b, g: 0x57, b: 0xd0, a: 0x4d };

/// Strato con `z-index`: valore, posto nel documento, disegno.
type Z = (i32, u32, Vec<Item>);

/// Disegno di un contesto, diviso per fasi: sfondo proprio, sfondi dei blocchi, float, contenuto in
/// linea, strati posizionati.
#[derive(Default)]
struct Ctx {
    own: Vec<Item>,
    bg: Vec<Item>,
    floats: Vec<Item>,
    fg: Vec<Item>,
    z: Vec<Z>,
}

#[derive(Clone, Copy)]
enum Slot {
    Own,
    Bg,
    Fg,
}

/// Ciò che un elemento sa dei suoi antenati.
#[derive(Clone, Copy)]
struct Env {
    link: u32,
    /// Bordi alto e basso del contenitore (limiti di `sticky`).
    cb: (f32, f32),
    scroller: u32,
    /// Sfondo da ritagliare sul testo (indice da 1 in `fills`).
    fill: u32,
    /// Figlio di flex o griglia: si disegna intero, con `z-index` anche da statico.
    item: bool,
    /// Figlio della radice: un `fixed` segue la finestra.
    top: bool,
}

fn join(a: &mut Vec<Item>, mut b: Vec<Item>) {
    if a.is_empty() {
        *a = b;
    } else {
        a.append(&mut b);
    }
}

/// Chiude in un gruppo ciò che sta dopo `at`; un ritaglio che non taglia niente si salta.
fn group(v: &mut Vec<Item>, at: usize, open: &Item, close: &Item) {
    if v.len() == at {
        return;
    }
    if let Item::Clip { rect: Some((r, SHARP)) } = open {
        let r = r.inset([-0.5; 4]);
        let inside = |b: &Rect| b.x >= r.x && b.y >= r.y && b.right() <= r.right() && b.bottom() <= r.bottom();
        if v[at..].iter().all(|i| match i {
            Item::Hit { rect, .. } | Item::Clip { rect: Some((rect, _)) } => inside(rect),
            Item::Clip { rect: None } => true,
            i => i.bounds().is_some_and(|b| inside(&b)),
        }) {
            return;
        }
    }
    v.insert(at, open.clone());
    v.push(close.clone());
}

impl Ctx {
    /// Contesto di impilamento vero: tutto dentro, in ordine.
    fn flat(self) -> Vec<Item> {
        let Ctx { own: mut out, bg, floats, fg, mut z } = self;
        z.sort_by_key(|e| (e.0, e.1));
        let mut z = z.into_iter().peekable();
        while let Some(e) = z.next_if(|e| e.0 < 0) {
            join(&mut out, e.2);
        }
        [bg, floats, fg].into_iter().for_each(|v| join(&mut out, v));
        z.for_each(|e| join(&mut out, e.2));
        out
    }

    /// Box disegnato intero ma senza contesto suo: gli strati posizionati passano a chi sta fuori.
    fn whole(mut self, z: &mut Vec<Z>) -> Vec<Item> {
        z.append(&mut self.z);
        self.flat()
    }

    fn marks(&self) -> [usize; 4] {
        [self.bg.len(), self.floats.len(), self.fg.len(), self.z.len()]
    }

    /// Chiude in un gruppo ciò che si è aggiunto dopo i segni `m`.
    fn wrap(&mut self, m: [usize; 4], open: Item, close: Item) {
        for (v, at) in [(&mut self.bg, m[0]), (&mut self.floats, m[1]), (&mut self.fg, m[2])] {
            group(v, at, &open, &close);
        }
        self.z[m[3]..].iter_mut().for_each(|e| group(&mut e.2, 0, &open, &close));
    }
}

/// Raggi degli angoli di `r`, ridotti in proporzione se non ci stanno.
fn radii(s: &ComputedStyle, r: Rect) -> Radii {
    if s.radius == [(Lp::ZERO, Lp::ZERO); 4] {
        return SHARP;
    }
    let v = s.radius.map(|(x, y)| (x.resolve(r.w).max(0.0), y.resolve(r.h).max(0.0)));
    let k = [(v[0].0 + v[1].0, r.w), (v[1].1 + v[2].1, r.h), (v[2].0 + v[3].0, r.w), (v[3].1 + v[0].1, r.h)].iter().fold(1.0f32, |k, &(sum, side)| if sum > side { k.min(side / sum) } else { k });
    v.map(|(x, y)| (x * k, y * k))
}

/// Raggi del bordo interno, distante `e` (alto, destra, basso, sinistra).
fn inner(v: Radii, e: [f32; 4]) -> Radii {
    let t = |r: (f32, f32), x: f32, y: f32| ((r.0 - x).max(0.0), (r.1 - y).max(0.0));
    [t(v[0], e[3], e[0]), t(v[1], e[1], e[0]), t(v[2], e[1], e[2]), t(v[3], e[3], e[2])]
}

/// Raggi di un riquadro allargato di `by` su ogni lato; gli angoli vivi restano vivi.
fn outer(v: Radii, by: f32) -> Radii {
    v.map(|(x, y)| if x > 0.0 && y > 0.0 { ((x + by).max(0.0), (y + by).max(0.0)) } else { (0.0, 0.0) })
}

fn even(r: f32) -> Radii {
    [(r, r); 4]
}

fn fill(rect: Rect, radius: Radii, c: Color) -> Item {
    if radius == SHARP { Item::Rect { rect, color: c } } else { Item::Fill { rect, radius, paint: Paint::Color(c) } }
}

/// Bordi: rettangoli semplici quando bastano, altrimenti un disegno con gli angoli in diagonale.
fn borders(s: &ComputedStyle, r: Rect, radius: Radii, w: [f32; 4], out: &mut Vec<Item>) {
    use BorderStyle::*;
    let on = |i: &usize| w[*i] > 0.0;
    let Some(first) = (0..4).find(on) else { return };
    let (mut c, b) = (s.border_color, s.border_style);
    if (0..4).filter(on).all(|i| b[i] == Control) {
        out.push(Item::Border { rect: r, radius, width: w.map(|v| v.min(1.0)), color: c, dash: [0; 4] });
        return;
    }
    // Rilievo: i lati in ombra sono in alto e a sinistra (`inset`) o in basso e a destra. Un solco
    // sono due rilievi opposti, uno dentro l'altro.
    if (0..4).any(|i| matches!(b[i], Groove | Ridge)) {
        let half = w.map(|v| v / 2.0);
        for (rect, radius, turn) in [(r, radius, false), (r.inset(half), inner(radius, half), true)] {
            let color = [0, 1, 2, 3].map(|i| match b[i] {
                Groove | Ridge => relief(c[i], (i % 3 == 0) == ((b[i] == Groove) != turn)),
                _ => c[i],
            });
            out.push(Item::Border { rect, radius, width: half, color, dash: [0; 4] });
        }
        return;
    }
    for i in 0..4 {
        if matches!(b[i], Inset | Outset) {
            c[i] = relief(c[i], (i % 3 == 0) == (b[i] == Inset));
        }
    }
    if (0..4).filter(on).all(|i| c[i].is_transparent()) {
        return;
    }
    if radius == SHARP && (0..4).filter(on).all(|i| c[i] == c[first] && !matches!(b[i], Dashed | Dotted | Double)) {
        // Un colore trasparente non si somma due volte negli angoli.
        let (t, b) = if c[first].a < 255 { (w[0], w[2]) } else { (0.0, 0.0) };
        let sides = [Rect::new(r.x, r.y, r.w, w[0]), Rect::new(r.x, r.bottom() - w[2], r.w, w[2]), Rect::new(r.x, r.y + t, w[3], r.h - t - b), Rect::new(r.right() - w[1], r.y + t, w[1], r.h - t - b)];
        out.extend(sides.into_iter().filter(|q| q.w > 0.0 && q.h > 0.0).map(|rect| Item::Rect { rect, color: c[first] }));
        return;
    }
    out.push(Item::Border { rect: r, radius, width: w, color: c, dash: b.map(dash) });
}

fn dash(b: BorderStyle) -> u8 {
    match b {
        BorderStyle::Dashed => 1,
        BorderStyle::Dotted => 2,
        BorderStyle::Double => 3,
        _ => 0,
    }
}

/// Colore di un lato in rilievo: un terzo più scuro se è in ombra, un terzo più chiaro se è in luce.
/// Un colore quasi nero prima si schiarisce, uno quasi bianco in luce resta com'è.
fn relief(c: Color, shade: bool) -> Color {
    let step = |c: Color, d: f32| {
        let m = c.r.max(c.g).max(c.b) as f32 / 255.0;
        if m == 0.0 {
            return Color { a: c.a, ..Color::rgb(84, 84, 84) };
        }
        let k = (m + d).clamp(0.0, 1.0) / m * (255.999 / 255.0);
        let f = |v: u8| (v as f32 * k) as u8;
        Color { r: f(c.r), g: f(c.g), b: f(c.b), a: c.a }
    };
    let sq = |v: u8| v as f32 * v as f32 / 65025.0;
    let light = 0.2126 * sq(c.r) + 0.7152 * sq(c.g) + 0.0722 * sq(c.b);
    let c = if light < 0.0165 { step(c, 0.33) } else { c };
    match shade {
        true if light < 0.0165 => c,
        true => step(c, -0.33),
        false if light > 0.851 => c,
        false => step(c, 0.33),
    }
}

/// Fermate di una sfumatura lunga `len` px: posizioni in 0..1, crescenti, quelle mancanti a metà strada.
fn stops(g: &crate::css::cascade::Gradient, len: f32) -> Vec<(f32, Color)> {
    let n = g.stops.len();
    let mut p: Vec<Option<f32>> = g.stops.iter().map(|s| s.0.map(|l| l.resolve(len) / len)).collect();
    p[0].get_or_insert(0.0);
    p[n - 1].get_or_insert(1.0);
    let mut most = f32::MIN;
    for v in p.iter_mut().flatten() {
        most = most.max(*v);
        *v = most;
    }
    let mut last = 0;
    for i in 1..n {
        let Some(b) = p[i] else { continue };
        let a = p[last].unwrap_or(0.0);
        for k in last + 1..i {
            p[k] = Some(a + (b - a) * (k - last) as f32 / (i - last) as f32);
        }
        last = i;
    }
    let all = p.into_iter().zip(&g.stops).map(|(p, s)| (p.unwrap_or(0.0), s.1)).collect();
    match g.how { Some(h) => steps(all, h), None => all }
}

/// Sfumatura distesa sulla mattonella `t`.
fn gradient(g: &crate::css::cascade::Gradient, t: Rect) -> Gradient {
    let at = (t.x + g.at.0.resolve(t.w), t.y + g.at.1.resolve(t.h));
    let make = |kind: Way, m: [f32; 4], o: (f32, f32), len: f32| Gradient { kind, m: [m[0], m[1], m[2], m[3], o.0, o.1], spread: g.repeat as u8, stops: stops(g, len), raw: false };
    match g.kind {
        0 => {
            let (mut dx, mut dy) = direction(g.angle);
            if g.corner {
                // Verso un angolo: la metà della sfumatura passa per gli altri due.
                let l = sqrt(t.w * t.w + t.h * t.h).max(0.001);
                (dx, dy) = (t.h / l * if dx < 0.0 { -1.0 } else { 1.0 }, t.w / l * if dy < 0.0 { -1.0 } else { 1.0 });
            }
            let len = ((t.w * dx).abs() + (t.h * dy).abs()).max(0.001);
            let (cx, cy, h) = (t.x + t.w / 2.0, t.y + t.h / 2.0, len / 2.0);
            make(Way::Line, [dx * len, dy * len, -dy * len, dx * len], (cx - dx * h, cy - dy * h), len)
        }
        1 => {
            let (l, r, u, d) = ((at.0 - t.x).abs(), (t.right() - at.0).abs(), (at.1 - t.y).abs(), (t.bottom() - at.1).abs());
            let near = (l.min(r), u.min(d));
            let far = (l.max(r), u.max(d));
            let hyp = |p: (f32, f32)| sqrt(p.0 * p.0 + p.1 * p.1);
            let k = core::f32::consts::SQRT_2;
            let (rx, ry) = match (g.extent, g.circle) {
                (4, true) => (g.radii.0.resolve(t.w), g.radii.0.resolve(t.w)),
                (4, _) => (g.radii.0.resolve(t.w), g.radii.1.resolve(t.h)),
                (1, true) => (near.0.min(near.1), near.0.min(near.1)),
                (1, _) => near,
                (2, true) => (hyp(near), hyp(near)),
                (2, _) => (near.0 * k, near.1 * k),
                (3, true) => (far.0.max(far.1), far.0.max(far.1)),
                (3, _) => far,
                (_, true) => (hyp(far), hyp(far)),
                _ => (far.0 * k, far.1 * k),
            };
            let rx = rx.max(0.001);
            make(Way::Ring((0.0, 0.0)), [rx, 0.0, 0.0, ry.max(0.001)], at, rx)
        }
        _ => {
            let (sn, cs) = crate::math::sincos(g.angle.to_radians());
            make(Way::Turn, [cs, sn, -sn, cs], at, 1.0)
        }
    }
}

/// `r` trasformato da `m` attorno a `o`: il rettangolo che lo contiene.
pub(super) fn turn(r: &Rect, m: &[f32; 4], o: (f32, f32)) -> Rect {
    let p = [(r.x, r.y), (r.right(), r.y), (r.x, r.bottom()), (r.right(), r.bottom())].map(|(x, y)| {
        let (u, v) = (x - o.0, y - o.1);
        (o.0 + m[0] * u + m[2] * v, o.1 + m[1] * u + m[3] * v)
    });
    let lo = p.iter().fold((f32::MAX, f32::MAX), |a, b| (a.0.min(b.0), a.1.min(b.1)));
    let hi = p.iter().fold((f32::MIN, f32::MIN), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    Rect::new(lo.0, lo.1, hi.0 - lo.0, hi.1 - lo.1)
}

/// C'è qualcuno che si fonde con ciò che ha sotto e non sta già in un gruppo suo?
fn blended(v: &[Item]) -> bool {
    let mut deep = 0;
    v.iter().any(|i| match i {
        Item::Layer { spec: Some(l) } => {
            deep += 1;
            deep == 1 && l.blend != 0
        }
        Item::Layer { spec: None } => {
            deep -= 1;
            false
        }
        _ => false,
    })
}

/// Rende trasparente un disegno semplice; `false` se serve un gruppo.
fn fade(i: &mut Item, k: f32) -> bool {
    let f = |c: &mut Color| c.a = (c.a as f32 * k + 0.5) as u8;
    match i {
        Item::Rect { color, .. } | Item::Bullet { color, .. } | Item::Fill { paint: Paint::Color(color), .. } => f(color),
        Item::Text { color, line, fill: None, .. } => {
            f(color);
            f(line);
        }
        _ => return false,
    }
    true
}

/// L'elemento forma un contesto di impilamento; `item`: è figlio di flex o griglia.
fn stacks(s: &ComputedStyle, item: bool) -> bool {
    s.opacity < 1.0 || s.moving > 0 || s.turned() || s.filter.is_some() || s.filter_url.is_some() || !s.mask.image.is_empty() || s.clip_path.is_some()
        || s.blend != 0 || s.isolate || matches!(s.position, Position::Fixed | Position::Sticky) || (s.z_index.is_some() && (item || s.position != Position::Static))
}

struct Painter<'l, 'a> {
    l: &'l mut Layout<'a>,
    page: Page,
    /// Posto di ogni nodo nel documento.
    order: Vec<u32>,
    /// Elemento il cui sfondo copre tutta la pagina.
    canvas: Option<NodeId>,
    fills: Vec<Rc<(Rect, Paint)>>,
    /// Qualcuno si fonde con ciò che ha sotto.
    blends: bool,
    /// Assoluti da disegnare dentro un contesto di impilamento che non è il loro contenitore.
    strays: BTreeMap<NodeId, Vec<(Rc<Frag>, f32, f32, Env)>>,
}

pub(super) fn paint(l: &mut Layout, root: Rc<Frag>) -> Page {
    let doc = l.i.doc;
    let mut order = alloc::vec![0; doc.nodes.len()];
    for (i, n) in doc.descendants(Document::ROOT).enumerate() {
        order[n] = i as u32;
    }
    // Lo sfondo di `<html>`, o di `<body>` se manca, copre tutta la tela (CSS 2.1 §14.2).
    let html = root.kids.first().map(|k| k.f.node);
    let shows = |n: &NodeId| l.i.styles.get(*n).is_some_and(|s| !s.background_color.is_transparent() || !s.bg.image.is_empty());
    let canvas = html.filter(shows).or_else(|| doc.find("body").filter(shows));
    let (vw, vh) = l.i.viewport;
    let page = Page { height: root.h, tracks: core::mem::take(&mut l.tracks), ..Page::default() };
    let mut p = Painter { l, page, order, canvas, fills: Vec::new(), blends: false, strays: BTreeMap::new() };
    let mut cx = Ctx::default();
    let env = Env { link: 0, cb: (0.0, root.h.max(vh)), scroller: PAGE, fill: 0, item: false, top: true };
    p.kids(&root, 0.0, 0.0, env, &mut cx);
    for k in &root.kids {
        if p.l.style(k.f.node).position != Position::Fixed {
            p.page.width = p.page.width.max(k.x + k.f.w.max(k.f.over.0));
            p.page.height = p.page.height.max(k.y + k.f.h.max(k.f.over.1));
        }
    }
    let mut items = cx.flat();
    p.page.background = Color::WHITE;
    if let (Some(n), Some(k)) = (canvas, root.kids.first()) {
        let s = p.l.style(n);
        let c = s.background_color;
        let mix = |a: u8, b: u8| ((a as u32 * c.a as u32 + b as u32 * (255 - c.a as u32)) / 255) as u8;
        p.page.background = Color::rgb(mix(c.r, 255), mix(c.g, 255), mix(c.b, 255));
        let mut v = Vec::new();
        let all = Rect::new(0.0, 0.0, p.page.width.max(vw), p.page.height.max(vh));
        p.images(s, all, SHARP, Rect::new(k.x, k.y, k.f.w, k.f.h), &mut v);
        items.splice(0..0, v);
    }
    p.finish(items)
}

impl<'a> Painter<'_, 'a> {
    fn frag(&mut self, f: &Frag, mut x: f32, mut y: f32, mut env: Env, cx: &mut Ctx) {
        if self.l.full(100) {
            return;
        }
        let n = f.node;
        match &f.kind {
            Kind::Text(t) => return self.text(f, t, x, y, env, &mut cx.fg),
            Kind::Bullet(kind, color) => {
                if !self.l.style(n).visibility_hidden {
                    cx.fg.push(Item::Bullet { x, y, size: f.w, kind: *kind, color: *color });
                }
                return;
            }
            Kind::Picture(i) => {
                let (r, b) = (Rect::new(x, y, f.w, f.h), Layers { image: alloc::vec![(**i).clone()], ..Layers::default() });
                if let Some(paint) = self.layer(&b, 0, r, false).filter(|_| !self.l.style(n).visibility_hidden) {
                    cx.fg.push(Item::Fill { rect: r, radius: SHARP, paint });
                }
                return;
            }
            Kind::Anon => return f.kids.iter().for_each(|k| self.frag(&k.f, x + k.x, y + k.y, env, cx)),
            _ => {}
        }
        let s = self.l.style(n);
        let turn = s.matrix(f.w, f.h);
        if s.moving & 2 == 0 {
            // Uno spostamento fermo si applica subito alle coordinate.
            (x, y) = (x + turn[4], y + turn[5]);
        }
        let r = Rect::new(x, y, f.w, f.h);
        let placed = s.position != Position::Static;
        let fixed = s.position == Position::Fixed && env.top;
        let sticky = s.position == Position::Sticky && (s.top, s.bottom) != (Size::Auto, Size::Auto) && env.scroller != STILL;
        let zi = s.z_index.filter(|_| placed || env.item);
        let flat = turn[..4] == [1.0, 0.0, 0.0, 1.0] && s.filter.is_none_or(|f| f.clear()) && s.filter_url.is_none() && s.mask.image.is_empty() && s.clip_path.is_none() && s.blend == 0;
        let opacity = s.opacity * s.filter.map_or(1.0, |f| f.fade);
        let layer = !flat || opacity < 1.0 || s.moving > 0;
        let stack = stacks(s, env.item);
        let (cb, scroller) = (env.cb, env.scroller);
        if fixed {
            env.scroller = STILL;
        }
        if !(stack || placed || s.float || env.item || (matches!(f.kind, Kind::Box) && inline_level(s))) {
            return self.body(f, s, r, env, cx, if matches!(f.kind, Kind::Inline(..)) { Slot::Fg } else { Slot::Bg });
        }
        let mut c = Ctx::default();
        self.body(f, s, r, env, &mut c, Slot::Own);
        for (k, x, y, e) in if stack { self.strays.remove(&n).unwrap_or_default() } else { Vec::new() } {
            // Dentro un fisso si è già fermi.
            let top = e.top && env.scroller != STILL;
            self.frag(&k, x, y, Env { top, scroller: env.scroller, ..e }, &mut c);
        }
        let mut v = if stack { c.flat() } else { c.whole(&mut cx.z) };
        if s.clip_all {
            // Non se ne vede niente, ma un posto ce l'ha.
            v.retain_mut(|i| match i {
                Item::Hit { node, live, .. } => {
                    *live = false;
                    *node != NodeId::MAX
                }
                _ => false,
            });
        }
        let apart = stack && self.blends && blended(&v);
        if layer || apart {
            let plain = flat && !apart && s.moving == 0;
            // Un disegno solo: l'opacità va nel suo colore, senza un gruppo.
            let faded = plain && opacity > 0.0 && {
                let mut seen = v.iter_mut().filter(|i| !matches!(i, Item::Hit { .. }));
                match (seen.next(), seen.next()) {
                    (Some(i), None) => fade(i, opacity),
                    (first, _) => first.is_none(),
                }
            };
            if plain && opacity <= 0.0 {
                // Invisibile, ma si può ancora toccare.
                v.retain(|i| i.bounds().is_none());
            } else if !faded {
                let b = self.extent(&v).unwrap_or(r);
                let spec = LayerSpec { apart, ..self.spec(n, s, r, b) };
                self.blends |= s.blend != 0;
                group(&mut v, 0, &Item::Layer { spec: Some(Box::new(spec)) }, &Item::Layer { spec: None });
            }
        }
        if fixed || sticky {
            let vh = self.l.i.viewport.1;
            let pin = Pin {
                fixed, top: r.y, h: r.h, stick: (len(s.top, vh), len(s.bottom, vh)),
                range: (cb.0, (cb.1 - r.h - mar(s.margin[2], 0.0)).max(r.y)),
                scroller: (scroller < STILL).then_some(scroller),
            };
            self.page.pins.push(pin);
            group(&mut v, 0, &Item::Pin { pin: Some(self.page.pins.len() as u32 - 1) }, &Item::Pin { pin: None });
        }
        if stack || placed {
            cx.z.push((zi.unwrap_or(0), self.order[n], v));
        } else {
            join(if s.float { &mut cx.floats } else { &mut cx.fg }, v);
        }
    }

    /// Disegna i figli di `f`, che sta in `(x, y)`; gli assoluti nel contesto a cui appartengono.
    fn kids(&mut self, f: &Frag, x: f32, y: f32, env: Env, cx: &mut Ctx) {
        let homes: Vec<_> = f.kids.iter().map(|k| self.home(&k.f, f.node)).collect();
        for (k, home) in f.kids.iter().zip(&homes) {
            if let Some(h) = home {
                self.strays.entry(*h).or_default().push((k.f.clone(), x + k.x, y + k.y, env));
            }
        }
        for (k, home) in f.kids.iter().zip(&homes) {
            if home.is_none() {
                self.frag(&k.f, x + k.x, y + k.y, env, cx);
            }
        }
        // Un contesto senza riquadri non ha disegnato niente.
        for h in homes.into_iter().flatten() {
            for (k, x, y, env) in self.strays.remove(&h).unwrap_or_default() {
                self.frag(&k, x, y, env, cx);
            }
        }
    }

    /// Contesto di impilamento fra l'assoluto `f` e il suo contenitore `top`, se c'è. Con un
    /// ritaglio in mezzo si lascia perdere: taglierebbe anche lui.
    fn home(&self, f: &Frag, top: NodeId) -> Option<NodeId> {
        let doc = self.l.i.doc;
        if !matches!(f.kind, Kind::Box) || !matches!(self.l.style(f.node).position, Position::Absolute | Position::Fixed) {
            return None;
        }
        let (mut home, mut up) = (None, doc.parent(f.node)?);
        while up != top {
            let (s, over) = (self.l.style(up), doc.parent(up)?);
            if home.is_some() && s.clips() {
                return None;
            }
            let item = over != Document::ROOT && matches!(self.l.style(over).display, Display::Flex | Display::InlineFlex);
            home = home.or((s.display != Display::Contents && stacks(s, item)).then_some(up));
            up = over;
        }
        home
    }

    /// Gruppo di un elemento trasformato, trasparente, filtrato o in movimento, che disegna in `b`.
    fn spec(&self, n: NodeId, s: &ComputedStyle, r: Rect, b: Rect) -> LayerSpec {
        let i = self.l.i;
        let side = [r.x, r.y, r.w, r.h];
        let clip = s.clip_path.as_ref().and_then(|c| svg::clip(i, c, side, &self.l.left));
        let fx = s.filter_url.as_ref().and_then(|u| svg::filter(i, u, side, &self.l.left));
        let more = fx.as_ref().map_or([0.0; 4], |f| f.spread());
        let pad = [s.border(0), s.border(1), s.border(2), s.border(3)];
        let clips = [r, r.inset(pad), r.inset([0, 1, 2, 3].map(|i| pad[i] + s.padding[i].resolve(r.w)))];
        let nth = |v: &[u8], i: usize| if v.is_empty() { 0 } else { v[i % v.len()] };
        let mask = (0..s.mask.image.len()).filter_map(|i| Some((clips[nth(&s.mask.clip, i) as usize], self.layer(&s.mask, i, r, s.rendering > 1)?, nth(&s.mask.op, i)))).collect();
        let who = if s.moving > 0 { n } else { NodeId::MAX };
        let mut l = LayerSpec { who, roams: s.moving & 2 != 0, rect: r, mask, clip, fx, blend: s.blend, bounds: b.inset([1, 2, 3, 0].map(|i| -more[i])), ..LayerSpec::default() };
        l.pose(s);
        l
    }

    /// Riquadro che contiene tutto il disegno di `v`.
    fn extent(&self, v: &[Item]) -> Option<Rect> {
        let mut stack: Vec<(Option<Rect>, Option<&Item>)> = alloc::vec![(None, None)];
        for i in v {
            let b = match i {
                Item::Clip { rect: Some(_) } | Item::Layer { spec: Some(_) } | Item::Scroll { id: Some(_) } => {
                    stack.push((None, Some(i)));
                    continue;
                }
                Item::Clip { rect: None } | Item::Layer { spec: None } | Item::Scroll { id: None } => {
                    let Some((r, g)) = stack.pop() else { continue };
                    r.and_then(|r| match g {
                        Some(Item::Clip { rect: Some((c, _)) }) => r.meet(c),
                        Some(Item::Scroll { id: Some(s) }) => Some(self.page.scrollers[*s as usize].rect),
                        // Dove arriva chi si sposta non si sa.
                        Some(Item::Layer { spec: Some(l) }) => Some(if l.roams { Rect::new(-1e6, -1e6, 2e6, 2e6) } else { turn(&l.bounds, &l.m, l.origin) }),
                        _ => Some(r),
                    })
                }
                i => i.bounds(),
            };
            if let (Some(b), Some(top)) = (b, stack.last_mut()) {
                top.0 = Some(top.0.map_or(b, |u| u.union(&b)));
            }
        }
        stack.pop()?.0
    }

    /// Indirizzo a cui porta un elemento.
    fn href(&self, e: &Element) -> Option<String> {
        matches!(e.name.as_str(), "a" | "area").then(|| e.attr("href")).flatten().map(|h| self.l.resolve(h))
    }

    /// Sfondo, contenuto ritagliato e contorno di un elemento; `slot`: dove va lo sfondo.
    fn body(&mut self, f: &Frag, s: &'a ComputedStyle, r: Rect, mut env: Env, cx: &mut Ctx, slot: Slot) {
        let n = f.node;
        let e = self.l.i.doc.element(n);
        let shown = !s.visibility_hidden;
        let mut own: Vec<Item> = Vec::new();
        let href = e.and_then(|e| self.href(e));
        if let Some(h) = href {
            // I pezzi dello stesso elemento su più righe hanno lo stesso indirizzo.
            if self.page.hrefs.last() != Some(&h) || env.link as usize == self.page.hrefs.len() {
                self.page.hrefs.push(h);
            }
            env.link = self.page.hrefs.len() as u32;
            let cover = f.kids.iter().filter(|k| !matches!(k.f.kind, Kind::Text(_))).fold(r, |u, k| u.union(&Rect::new(r.x + k.x, r.y + k.y, k.f.w, k.f.h)));
            own.push(Item::Hit { rect: cover, node: NodeId::MAX, link: env.link, live: true });
        }
        own.push(Item::Hit { rect: r, node: n, link: env.link, live: shown && !s.pointer_none });
        if let Some(e) = e {
            for id in e.id().into_iter().chain(e.attr("name").filter(|_| e.name == "a")) {
                if !self.page.anchors.iter().rev().take(4).any(|a| a.0 == id) {
                    self.page.anchors.push((id.into(), r.y));
                }
            }
        }
        let mut bw = [0, 1, 2, 3].map(|i| s.border(i));
        let mut rad = radii(s, r);
        if let Kind::Inline(first, last) = f.kind {
            // Elemento spezzato su più righe: i lati stanno solo al primo e all'ultimo pezzo.
            if !first {
                (bw[3], rad[0], rad[3]) = (0.0, (0.0, 0.0), (0.0, 0.0));
            }
            if !last {
                (bw[1], rad[1], rad[2]) = (0.0, (0.0, 0.0), (0.0, 0.0));
            }
        }
        let part = matches!(s.display, Display::TableRow | Display::TableGroup | Display::TableHead | Display::TableFoot);
        if part {
            bw = [0.0; 4];
        }
        let pb = r.inset(bw);
        if shown && !matches!(f.kind, Kind::Cover) {
            if part { self.strip(f, s, r, &mut own) } else {
                // Il bordo di sopra di un `<fieldset>` passa a metà del titolo, e lì si interrompe.
                let title = self.l.legend(n).and_then(|t| f.kids.iter().rev().find(|k| k.f.node == t));
                let low = title.map_or(r, |k| r.inset([((k.y + k.f.h - bw[0]) / 2.0).max(0.0), 0.0, 0.0, 0.0]));
                let gap = title.filter(|_| bw[0] > 0.0).map(|k| Rect::new(r.x + k.x, r.y, k.f.w, (k.y + k.f.h).max(bw[0])));
                self.decor(s, low, gap, bw, rad, f.pad, self.canvas == Some(n), &mut own);
            }
        }
        join(match slot { Slot::Own => &mut cx.own, Slot::Bg => &mut cx.bg, Slot::Fg => &mut cx.fg }, own);
        if matches!(f.kind, Kind::Box) && !part {
            let c = pb.inset(f.pad);
            env.cb = (c.y, c.bottom());
        }
        env.item = matches!(s.display, Display::Flex | Display::InlineFlex);
        env.top = false;
        if s.bg_clip == 3 {
            let paint = (0..s.bg.image.len()).find_map(|i| self.layer(&s.bg, i, pb, s.rendering > 1)).unwrap_or(Paint::Color(s.background_color));
            self.fills.push(Rc::new((r, paint)));
            env.fill = self.fills.len() as u32;
        }
        let m = cx.marks();
        if matches!(f.kind, Kind::Box) && self.l.natural(n, s).is_some() {
            if shown {
                self.control(n, s, pb.inset(f.pad), pb, inner(rad, [0, 1, 2, 3].map(|i| bw[i] + f.pad[i])), &mut cx.fg);
            }
        } else {
            let clip = s.clips() && matches!(f.kind, Kind::Box);
            let (w, h) = (f.over.0 - bw[3], f.over.1 - bw[0]);
            let more = (w > pb.w + 0.5, h > pb.h + 0.5);
            let scroll = clip && (more.0 || more.1);
            if scroll {
                let hidden = self.l.i.styles.extra.get(&(n, 4)).is_some_and(|b| b.display == Display::None || len(b.width, 0.0) == Some(0.0) || len(b.height, 0.0) == Some(0.0));
                self.page.scrollers.push(Scroller { node: n, bars: !s.bar_none && !hidden, rect: pb, content: (w.max(pb.w), h.max(pb.h)), axes: (more.0 && s.overflow[0] > 1, more.1 && s.overflow[1] > 1), place: 0 });
            }
            let id = self.page.scrollers.len() as u32;
            if clip {
                env.scroller = if scroll { id - 1 } else { STILL };
            }
            self.kids(f, r.x, r.y, env, cx);
            if scroll {
                cx.wrap(m, Item::Scroll { id: Some(id - 1) }, Item::Scroll { id: None });
            }
            if clip && (!scroll || rad != SHARP) {
                cx.wrap(m, Item::Clip { rect: Some((pb, inner(rad, bw))) }, Item::Clip { rect: None });
            }
        }
        let (w, off, c) = s.outline;
        if shown && s.outline_style != BorderStyle::None && w > 0.0 && !c.is_transparent() {
            let d = w + off;
            cx.fg.push(Item::Border { rect: r.inset([-d; 4]), radius: outer(rad, d), width: [w; 4], color: [c; 4], dash: [dash(s.outline_style); 4] });
        }
    }

    // --- Sfondi ------------------------------------------------------------------------------------

    /// Ombre, sfondo e bordi del riquadro `r`; `bare`: lo sfondo copre già tutta la pagina.
    #[allow(clippy::too_many_arguments)]
    fn decor(&self, s: &ComputedStyle, r: Rect, gap: Option<Rect>, bw: [f32; 4], rad: Radii, pad: [f32; 4], bare: bool, out: &mut Vec<Item>) {
        let pb = r.inset(bw);
        for h in s.shadows.iter().rev().filter(|h| !h.inset) {
            let rect = Rect { x: r.x + h.dx, y: r.y + h.dy, ..r }.inset([-h.spread; 4]);
            out.push(Item::Shadow { rect, radius: outer(rad, h.spread), blur: h.blur, color: h.color, inset: false, cut: (r, rad) });
        }
        if s.bg_clip != 3 && !bare {
            let (area, ar) = match s.bg_clip {
                0 => (r, rad),
                1 => (pb, inner(rad, bw)),
                _ => (pb.inset(pad), inner(rad, [0, 1, 2, 3].map(|i| bw[i] + pad[i]))),
            };
            if !s.background_color.is_transparent() && area.w > 0.0 && area.h > 0.0 {
                out.push(fill(area, ar, s.background_color));
            }
            self.images(s, area, ar, pb, out);
        }
        for h in s.shadows.iter().rev().filter(|h| h.inset) {
            let rect = Rect { x: pb.x + h.dx, y: pb.y + h.dy, ..pb }.inset([h.spread; 4]);
            let ir = inner(rad, bw);
            out.push(Item::Shadow { rect, radius: outer(ir, -h.spread), blur: h.blur, color: h.color, inset: true, cut: (pb, ir) });
        }
        let Some(g) = gap else { return borders(s, r, rad, bw, out) };
        for c in [Rect { w: g.x - r.x, ..r }, Rect { x: g.right(), w: r.right() - g.right(), ..r }, Rect { y: g.bottom(), h: r.bottom() - g.bottom(), ..g }] {
            if c.w > 0.0 && c.h > 0.0 {
                out.push(Item::Clip { rect: Some((c, SHARP)) });
                borders(s, r, rad, bw, out);
                out.push(Item::Clip { rect: None });
            }
        }
    }

    /// Immagini e sfumature di sfondo, dalla più lontana: ritagliate in `clip`, distese su `area`.
    fn images(&self, s: &ComputedStyle, clip: Rect, radius: Radii, area: Rect, out: &mut Vec<Item>) {
        if clip.w > 0.0 && clip.h > 0.0 {
            out.extend((0..s.bg.image.len()).rev().filter_map(|i| self.layer(&s.bg, i, area, s.rendering > 1)).map(|paint| Item::Fill { rect: clip, radius, paint }));
        }
    }

    /// Strato `i` di uno sfondo o di una maschera, disteso su `a`.
    fn layer(&self, b: &Layers, i: usize, a: Rect, near: bool) -> Option<Paint> {
        let size = if b.size.is_empty() { BgSize::Wh(None, None) } else { b.size[i % b.size.len()] };
        let pos = if b.pos.is_empty() { (Lp::ZERO, Lp::ZERO) } else { b.pos[i % b.pos.len()] };
        let repeat = if b.repeat.is_empty() { (true, true) } else { b.repeat[i % b.repeat.len()] };
        let (src, nat) = match &b.image[i] {
            BgImage::None => return None,
            BgImage::Grad(_) => (String::new(), None),
            BgImage::Url(u) => {
                let k = self.l.resolve(u);
                let Some(img) = self.l.i.images.find(&k) else {
                    // Non ancora caricata: il browser legge da qui cosa scaricare.
                    return Some(Paint::Image { src: k, tile: a, repeat, near });
                };
                (k, Some(img.natural(a.w, a.h)))
            }
        };
        let (w, h) = match (size, nat) {
            (BgSize::Fit(cover), Some((w, h))) => {
                let (x, y) = (a.w / w, a.h / h);
                let k = if cover { x.max(y) } else { x.min(y) };
                (w * k, h * k)
            }
            (BgSize::Fit(_), None) => (a.w, a.h),
            (BgSize::Wh(x, y), nat) => match (x.map(|l| l.resolve(a.w)), y.map(|l| l.resolve(a.h)), nat) {
                (Some(x), Some(y), _) => (x, y),
                (Some(x), None, Some((w, h))) => (x, x * h / w),
                (None, Some(y), Some((w, h))) => (y * w / h, y),
                (None, None, Some(n)) => n,
                (x, y, None) => (x.unwrap_or(a.w), y.unwrap_or(a.h)),
            },
        };
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let tile = Rect::new(a.x + pos.0.resolve(a.w - w), a.y + pos.1.resolve(a.h - h), w, h);
        Some(match &b.image[i] {
            BgImage::Grad(g) => {
                let whole = (w - a.w).abs() < 0.01 && (h - a.h).abs() < 0.01;
                Paint::Gradient(gradient(g, tile), (!whole).then_some((tile, repeat)))
            }
            _ => Paint::Image { src, tile, repeat, near },
        })
    }

    /// Sfondo di una riga o di un gruppo di righe: solo sotto le celle, se sono distanziate.
    fn strip(&self, f: &Frag, s: &ComputedStyle, r: Rect, out: &mut Vec<Item>) {
        let one = |c: Rect, out: &mut Vec<Item>| {
            if !s.background_color.is_transparent() {
                out.push(Item::Rect { rect: c, color: s.background_color });
            }
            self.images(s, c, SHARP, r, out);
        };
        if s.border_collapse || s.table_spacing == (0.0, 0.0) {
            one(r, out);
        } else if !s.background_color.is_transparent() || !s.bg.image.is_empty() {
            let row = s.display == Display::TableRow;
            for k in &f.kids {
                let (x, y) = (r.x + k.x, r.y + k.y);
                if row {
                    one(Rect::new(x, y, k.f.w, k.f.h), out);
                } else {
                    k.f.kids.iter().for_each(|c| one(Rect::new(x + c.x, y + c.y, c.f.w, c.f.h), out));
                }
            }
        }
        if s.border_collapse {
            borders(s, r, SHARP, [0, 1, 2, 3].map(|i| s.border(i)), out);
        }
    }

    // --- Testo -------------------------------------------------------------------------------------

    fn text(&mut self, f: &Frag, t: &TextFrag, x: f32, y: f32, env: Env, out: &mut Vec<Item>) {
        let own = self.l.style(f.node);
        let s = if t.mark { self.l.i.styles.extra.get(&(f.node, 2)).map_or(own, |m| m) } else { own };
        let lines = t.deco.under || t.deco.strike;
        if s.visibility_hidden || (!lines && t.text.bytes().all(|b| b == b' ')) || !self.l.room(t.text.len() * 2) {
            return;
        }
        let fill = self.fills.get((env.fill as usize).wrapping_sub(1)).filter(|_| s.color.a == 0).cloned();
        let it = Item::Text {
            x, y, w: f.w, text: t.text.clone(), color: s.color, size: s.font_size, face: t.face.clone(), base: t.base, underline: t.deco.under, strike: t.deco.strike,
            line: t.deco.color.unwrap_or(s.color), gap: (s.letter_spacing, s.word_spacing + t.space), fill,
        };
        if let Some(h) = s.text_shadow.filter(|h| !h.color.is_transparent()) {
            let mut sh = it.clone();
            sh.translate(h.dx, h.dy);
            if let Item::Text { color, line, fill, .. } = &mut sh {
                (*color, *line, *fill) = (h.color, h.color, None);
            }
            let at = out.len();
            let b = sh.bounds().unwrap_or_default().inset([-h.blur * 1.5; 4]);
            out.push(sh);
            if h.blur > 1.0 {
                let filter = Filter { blur: h.blur / 2.0, ..Filter::NONE };
                let spec = LayerSpec { filter: Some(filter), bounds: b, ..LayerSpec::default() };
                group(out, at, &Item::Layer { spec: Some(Box::new(spec)) }, &Item::Layer { spec: None });
            }
        }
        if !matches!(&it, Item::Text { color, fill: None, .. } if color.a == 0) {
            out.push(it);
        }
    }

    /// Testo di un controllo su una riga; ne restituisce la larghezza.
    #[allow(clippy::too_many_arguments)]
    fn label(&mut self, n: NodeId, s: &'a ComputedStyle, t: String, x: f32, y: f32, color: Color, out: &mut Vec<Item>) -> f32 {
        let f = self.l.text_frag(n, s, t);
        if let Kind::Text(t) = f.kind {
            if !t.text.is_empty() {
                out.push(Item::Text { x, y, w: f.w, text: t.text, color, size: s.font_size, face: t.face, base: t.base, underline: false, strike: false, line: color, gap: (s.letter_spacing, s.word_spacing), fill: None });
            }
        }
        f.w
    }

    // --- Immagini e controlli ------------------------------------------------------------------------

    /// Contenuto di un elemento sostituito o di un controllo nel riquadro `c`; `pb`: tutto quello dentro il bordo.
    fn control(&mut self, n: NodeId, s: &'a ComputedStyle, c: Rect, pb: Rect, radius: Radii, out: &mut Vec<Item>) {
        let Some(e) = self.l.i.doc.element(n) else { return };
        let blue = s.accent.unwrap_or(BLUE);
        let kind = e.attr("type").unwrap_or("").to_ascii_lowercase();
        let num = |k: &str, d: f32| e.attr(k).and_then(|v| v.trim().parse::<f32>().ok()).unwrap_or(d);
        let mid = c.y + self.l.mid(c.h, s);
        match (e.name.as_str(), kind.as_str()) {
            ("svg", _) => {
                let svg = svg::inline(self.l.i, n, c.w, c.h, &self.l.left);
                if !svg.kids.is_empty() {
                    out.push(Item::Vector { node: n, rect: c, radius, svg: Rc::new(svg) });
                }
            }
            ("img" | "video" | "canvas" | "object", _) | ("input", "image") => {
                let Some((key, img)) = self.l.picture(n) else { return };
                let alt = e.attr("alt").unwrap_or("").trim();
                let Some(img) = img else {
                    if matches!(e.name.as_str(), "img" | "input") {
                        out.push(Item::Image { rect: c, at: c, radius, src: Some(key), alt: alt.into(), near: false });
                    }
                    if e.name == "input" {
                        let (at, (a, d), lh) = (out.len(), self.l.metrics(s), self.l.line_h(s));
                        self.label(n, s, alt.into(), c.x, c.y + (lh - a - d) / 2.0, s.color, out);
                        group(out, at, &Item::Clip { rect: Some((c, SHARP)) }, &Item::Clip { rect: None });
                    }
                    return;
                };
                let (w, h) = img.natural(c.w, c.h);
                let (kx, ky) = (c.w / w.max(0.01), c.h / h.max(0.01));
                let k = match s.object_fit {
                    0 => None,
                    1 => Some(kx.min(ky)),
                    2 => Some(kx.max(ky)),
                    3 => Some(1.0),
                    _ => Some(kx.min(ky).min(1.0)),
                };
                let at = k.map_or(c, |k| {
                    let (w, h) = (w * k, h * k);
                    Rect::new(c.x + s.object_pos.0.resolve(c.w - w), c.y + s.object_pos.1.resolve(c.h - h), w, h)
                });
                out.push(Item::Image { rect: c, at, radius, src: Some(key), alt: alt.into(), near: s.rendering > 1 });
            }
            ("input", "checkbox" | "radio") => {
                if !s.no_appearance {
                    let d = c.w.min(c.h);
                    tick(Rect::new(c.x + (c.w - d) / 2.0, c.y + (c.h - d) / 2.0, d, d), kind == "radio", self.l.i.doc.checked(n), blue, out);
                }
            }
            ("input", "range") if !s.no_appearance => {
                let (lo, hi) = (num("min", 0.0), num("max", 100.0));
                let v = self.l.i.doc.value(n).parse().unwrap_or(lo);
                let k = ((v - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
                let (y, x) = (c.y + c.h / 2.0, c.x + 8.0 + (c.w - 16.0).max(0.0) * k);
                out.push(fill(Rect::new(c.x, y - 2.0, c.w, 4.0), even(2.0), PALE));
                out.push(fill(Rect::new(c.x, y - 2.0, x - c.x, 4.0), even(2.0), blue));
                out.push(fill(Rect::new(x - 8.0, y - 8.0, 16.0, 16.0), even(8.0), blue));
            }
            ("input", "color") => out.push(fill(c, even(2.0), parse_color(&parse_values(&self.l.i.doc.value(n)), Color::BLACK).unwrap_or(Color::BLACK))),
            ("input", "submit" | "button" | "reset") => {
                let t = e.attr("value").unwrap_or(match kind.as_str() { "submit" => "Invia", "reset" => "Reset", _ => "" });
                let w = self.l.measure_in(t, s);
                self.label(n, s, t.into(), c.x + ((c.w - w) / 2.0).max(0.0), mid, s.color, out);
            }
            ("input", "file") => {
                let r = Rect { w: self.l.measure_in(super::flow::PICK, s) + 16.0, ..c };
                out.push(fill(r, even(3.0), Color::rgb(0xef, 0xef, 0xef)));
                out.push(Item::Border { rect: r, radius: even(3.0), width: [1.0; 4], color: [GREY; 4], dash: [0; 4] });
                self.label(n, s, super::flow::PICK.into(), c.x + 8.0, mid, Color::BLACK, out);
                let t = self.l.i.doc.value(n);
                self.label(n, s, if t.is_empty() { super::flow::NO_FILE.into() } else { t.into_owned() }, r.right() + 5.0, mid, s.color, out);
            }
            ("input" | "textarea", _) if kind != "range" => self.field(n, s, e, &kind, c, if e.name == "textarea" { pb } else { c }, out),
            ("select", _) => self.select(n, s, e, c, out),
            ("progress" | "meter", _) => {
                let (lo, hi) = (if e.name == "meter" { num("min", 0.0) } else { 0.0 }, num("max", 1.0));
                let k = ((num("value", lo) - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0);
                // Senza ritocchi della pagina: una linea spessa al centro.
                let own = s.no_appearance || !s.background_color.is_transparent();
                let c = if own { c } else { Rect { y: c.y + (c.h - 8.0).max(0.0) / 2.0, h: c.h.min(8.0), ..c } };
                let rad = radius[0].0.max(if own { 0.0 } else { c.h / 2.0 });
                if s.background_color.is_transparent() {
                    out.push(fill(c, even(rad), PALE));
                }
                if k > 0.0 {
                    let c = Rect { w: c.w * k, ..c };
                    out.push(fill(c, even(rad.min(c.w / 2.0)), if e.name == "meter" { Color::rgb(0x1e, 0x8e, 0x3e) } else { blue }));
                }
            }
            _ => {}
        }
    }

    /// Campo di testo: valore, o indicazione se è vuoto, con la scelta e il cursore se ci si scrive. Quello che non ci sta
    /// scorre dentro `view`.
    #[allow(clippy::too_many_arguments)]
    fn field(&mut self, n: NodeId, s: &'a ComputedStyle, e: &Element, kind: &str, c: Rect, view: Rect, out: &mut Vec<Item>) {
        let doc = self.l.i.doc;
        let (area, own) = (e.name == "textarea", doc.fields.get(&n));
        let date = crate::field::date(kind, &doc.value(n), own.map_or("", |f| &f.part));
        let value = doc.written(n);
        if !self.l.room(value.len() * 16) {
            return;
        }
        let empty = value.is_empty();
        // ogni carattere di una password è un punto, uno per unità: così i posti restano gli stessi
        let value = date.clone().unwrap_or_else(|| if kind == "password" { "•".repeat(units(&value) as usize) } else { value.into_owned() });
        let (a, d) = self.l.metrics(s);
        let lh = self.l.line_h(s);
        let top = if area { floor((lh - a - d) / 2.0) } else { self.l.mid(c.h, s) };
        let wide = if s.white_space == WhiteSpace::Pre || !area { f32::MAX } else { c.w };
        let rows = if area { self.wrap(&value, s, wide) } else { alloc::vec![(0, value.replace('\n', " "))] };
        let mut w = 0.0f32;
        let lines: Vec<(u32, String, f32, f32)> = rows.into_iter().enumerate().map(|(i, (from, t))| {
            let full = self.l.measure_in(&t, s);
            w = w.max(full + 1.0);
            let free = (c.w - full).max(0.0);
            (from, t, c.x + match s.text_align { TextAlign::Right => free, TextAlign::Center => free / 2.0, _ => 0.0 }, c.y + top + lh * i as f32)
        }).collect();
        let tall = if area { c.y - view.y + lh * lines.len() as f32 + view.bottom() - c.bottom() } else { 0.0 };
        let at = out.len();
        let color = if date.is_some() && empty { Color { a: (s.color.a as u32 * 54 / 100) as u8, ..s.color } } else { s.color };
        let hint = e.attr("placeholder").filter(|h| empty && date.is_none() && !h.is_empty());
        if let Some(h) = hint {
            let st: &'a ComputedStyle = self.l.i.styles.extra.get(&(n, 3)).map_or(s, |p| p);
            let faint = if core::ptr::eq(st, s) { Color { a: (s.color.a as u32 * 54 / 100) as u8, ..s.color } } else { st.color };
            let (a, d) = self.l.metrics(st);
            let lh = self.l.line_h(st);
            let mut y = c.y + if area { floor((lh - a - d) / 2.0) } else { self.l.mid(c.h, st) };
            for (_, t) in if area { self.wrap(h, st, wide) } else { alloc::vec![(0, h.replace('\n', " "))] } {
                let free = (c.w - self.l.measure_in(&t, st)).max(0.0);
                self.label(n, st, t, c.x + match s.text_align { TextAlign::Right => free, TextAlign::Center => free / 2.0, _ => 0.0 }, y, faint, out);
                y += lh;
            }
        }
        let face = self.l.i.face(s);
        let edit = Edit { node: n, lines, lh, h: a + d, face, size: s.font_size, gap: (s.letter_spacing, s.word_spacing) };
        let on = self.l.i.focus == Some(n) && !doc.disabled(n);
        let end = units(&value);
        let sel = own.filter(|_| on && date.is_none()).map_or((0, 0), |f| (f.sel.0.min(end), f.sel.1.min(end)));
        for (i, (from, t, x, y)) in edit.lines.iter().enumerate() {
            let len = units(t);
            if sel.0 < sel.1 && sel.0 <= from + len && sel.1 > *from {
                let to = |k: u32| edit.to(&t[..byte(t, k.clamp(*from, from + len) - from)]);
                // un a capo scelto si vede come un pezzetto in più
                let (l, r) = (to(sel.0), to(sel.1) + if sel.1 > from + len && edit.lines.get(i + 1).is_some_and(|l| l.0 > from + len) { a / 3.0 } else { 0.0 });
                out.push(Item::Rect { rect: Rect::new(x + l, *y, r - l, a + d), color: CHOSEN });
            }
            self.label(n, s, t.clone(), *x, *y, color, out);
        }
        if on && date.is_none() && sel.0 == sel.1 && e.attr("readonly").is_none() {
            let (x, y) = edit.place(sel.0);
            out.push(Item::Caret { rect: Rect::new(x, y, 1.0, a + d), color: s.caret.unwrap_or(s.color) });
            self.page.caret = true;
        }
        if date.is_none() {
            self.page.edits.push(edit);
        }
        if (!area && w > c.w) || w > c.w + 1.0 || tall > view.h + 0.5 {
            self.page.scrollers.push(Scroller {
                node: n, rect: view, bars: area && !s.bar_none, axes: (area && s.overflow[0] != 1, area && s.overflow[1] != 1), place: 0,
                content: (if area { (view.w + w - c.w).max(view.w) } else { w }, tall.max(view.h)),
            });
            let id = self.page.scrollers.len() as u32 - 1;
            group(out, at, &Item::Scroll { id: Some(id) }, &Item::Scroll { id: None });
        } else {
            group(out, at, &Item::Clip { rect: Some((view, SHARP)) }, &Item::Clip { rect: None });
        }
    }

    /// Righe di un'area di testo larga `w`: il primo carattere di ognuna (UTF-16) e il suo testo.
    fn wrap(&mut self, text: &str, s: &ComputedStyle, w: f32) -> Vec<(u32, String)> {
        let (mut out, mut at) = (Vec::new(), 0);
        // di ogni riga serviranno il testo, il posto e il disegno
        let lim = self.l.i.limit.part(8);
        for l in text.split('\n') {
            if !lim.push(&mut out, (at, String::new())) {
                self.l.short = true;
                break;
            }
            out.pop();
            let (mut line, mut from, mut used) = (String::new(), at, 0.0);
            for word in l.split_inclusive(' ') {
                let bare = self.l.measure_in(word.trim_end_matches(' '), s);
                if used + bare > w && !line.is_empty() {
                    out.push((from, core::mem::take(&mut line)));
                    (from, used) = (at, 0.0);
                }
                if bare > w {
                    // più lunga della riga: si spezza dove arriva
                    for c in word.chars() {
                        let cw = self.l.measure_in(c.encode_utf8(&mut [0; 4]), s);
                        if used + cw > w && c != ' ' && !line.is_empty() {
                            if !lim.push(&mut out, (from, core::mem::take(&mut line))) {
                                self.l.short = true;
                                return out;
                            }
                            (from, used) = (at, 0.0);
                        }
                        line.push(c);
                        used += cw;
                        at += c.len_utf16() as u32;
                    }
                } else {
                    line.push_str(word);
                    used += self.l.measure_in(word, s);
                    at += units(word);
                }
            }
            out.push((from, line));
            at += 1;
        }
        out
    }

    /// Menu a tendina: la scelta e una freccia; o l'elenco, se mostra più righe.
    fn select(&mut self, n: NodeId, s: &'a ComputedStyle, e: &Element, c: Rect, out: &mut Vec<Item>) {
        let doc = self.l.i.doc;
        let opts = self.l.options(n);
        let chosen = doc.chosen(n);
        let (a, d) = self.l.metrics(s);
        let at = out.len();
        let clip = Item::Clip { rect: Some((c, SHARP)) };
        if super::flow::rows(e).is_some() {
            let lh = super::flow::list_h(self.l.line_h(s), s);
            for (i, o) in opts.into_iter().enumerate() {
                let y = c.y + lh * i as f32;
                if y > c.bottom() {
                    break;
                }
                if chosen.contains(&o) {
                    out.push(Item::Rect { rect: Rect::new(c.x, y, c.w, lh), color: Color::rgb(0xcf, 0xe0, 0xfc) });
                }
                out.push(Item::Hit { rect: Rect::new(c.x, y, c.w, lh), node: o, link: 0, live: true });
                self.label(n, s, doc.text_content(o).trim().into(), c.x + 2.0, y + (lh - 1.0 - a - d) / 2.0, s.color, out);
            }
            group(out, at, &clip, &Item::Clip { rect: None });
            return;
        }
        let text = chosen.first().map(|o| doc.element(*o).and_then(|e| e.attr("label")).map_or_else(|| doc.text_content(*o), String::from)).unwrap_or_default();
        let y = c.y + self.l.mid(c.h, s);
        self.label(n, s, text.trim().into(), c.x + if s.no_appearance { 0.0 } else { 4.0 }, y, s.color, out);
        group(out, at, &clip, &Item::Clip { rect: None });
        if !s.no_appearance {
            let k = (s.font_size * 0.6).min(10.0);
            out.push(Item::Bullet { x: c.right() - k - 4.0, y: c.y + (c.h - k) / 2.0, size: k, kind: BulletKind::Arrow, color: s.color });
        }
    }

    // --- Chiusura ------------------------------------------------------------------------------------

    /// Toglie le zone dal disegno e ne fa gli elenchi della pagina, ognuna con il gruppo in cui sta.
    fn finish(self, items: Vec<Item>) -> Page {
        let mut page = self.page;
        page.places.push(Place { up: 0, how: How::Page });
        page.items = Vec::with_capacity(items.len());
        let (mut at, mut stack) = (0u32, Vec::new());
        for mut i in items {
            let how = match &i {
                Item::Hit { rect, node: NodeId::MAX, link, .. } => {
                    page.links.push(Link { rect: *rect, link: *link, place: at });
                    continue;
                }
                Item::Hit { rect, node, link, live } => {
                    if *live {
                        page.hits.push(Hit { rect: *rect, node: *node, link: *link, place: at });
                    }
                    page.boxes.push((*node, *rect, at));
                    continue;
                }
                Item::Clip { rect: None } | Item::Pin { pin: None } | Item::Scroll { id: None } | Item::Layer { spec: None } => {
                    at = stack.pop().unwrap_or(0);
                    // Un gruppo rimasto vuoto non serve, se sta fermo.
                    let empty = match page.items.last() {
                        Some(Item::Clip { rect: Some(_) } | Item::Pin { pin: Some(_) } | Item::Scroll { id: Some(_) }) => true,
                        Some(Item::Layer { spec: Some(l) }) => l.who == NodeId::MAX,
                        _ => false,
                    };
                    if empty { drop(page.items.pop()) } else { page.items.push(i) }
                    continue;
                }
                Item::Clip { rect: Some((r, _)) } => How::Clip(*r),
                Item::Pin { pin: Some(p) } => How::Pin(*p),
                Item::Scroll { id: Some(s) } => {
                    page.scrollers[*s as usize].place = at;
                    How::Scroll(*s)
                }
                Item::Layer { spec: Some(l) } => How::Turn(l.m, l.origin, l.shift),
                _ => {
                    page.items.push(i);
                    continue;
                }
            };
            stack.push(at);
            let moves = matches!(&i, Item::Layer { spec: Some(l) } if l.who != NodeId::MAX);
            if moves || !matches!(how, How::Turn([1.0, 0.0, 0.0, 1.0], _, (0.0, 0.0))) {
                page.places.push(Place { up: at, how });
                at = page.places.len() as u32 - 1;
            }
            if let Item::Layer { spec: Some(l) } = &mut i {
                l.place = at;
            }
            page.items.push(i);
        }
        // Un elemento su più righe ha un riquadro solo, quello che contiene tutti i pezzi non vuoti.
        page.boxes.sort_by_key(|b| b.0);
        page.boxes.dedup_by(|b, a| {
            if a.0 != b.0 {
                return false;
            }
            let empty = |r: &Rect| r.w <= 0.0 || r.h <= 0.0;
            if empty(&a.1) {
                *a = *b;
            } else if a.2 == b.2 && !empty(&b.1) {
                a.1 = a.1.union(&b.1);
            }
            true
        });
        page
    }
}

/// Casella o pallino di sistema: bordo grigio, pieno di blu quando è scelto.
fn tick(r: Rect, round: bool, on: bool, blue: Color, out: &mut Vec<Item>) {
    let radius = even(if round { r.w / 2.0 } else { 2.5 });
    if !on || round {
        out.push(fill(r, radius, Color::WHITE));
        out.push(Item::Border { rect: r, radius, width: [1.0; 4], color: [if on { blue } else { GREY }; 4], dash: [0; 4] });
        if on {
            let k = r.w * 0.24;
            out.push(fill(r.inset([k; 4]), even(r.w / 2.0 - k), blue));
        }
        return;
    }
    out.push(fill(r, radius, blue));
    // Spunta: due tratti a gradini, un pixel per volta.
    let u = r.w / 13.0;
    for (x, y) in [(3.0, 6.0), (4.0, 7.0), (5.0, 8.0), (6.0, 7.0), (7.0, 6.0), (8.0, 5.0), (9.0, 4.0)] {
        out.push(Item::Rect { rect: Rect::new(r.x + x * u, r.y + y * u, u, 2.0 * u), color: Color::WHITE });
    }
}
