//! Albero dei frammenti: misure dei box, flusso a blocchi, margini che collassano, float, box
//! assoluti, elementi sostituiti e contorni degli elenchi.

use super::flex::Unit;
use super::{BulletKind, Face, Input, Rect};
use crate::css::cascade::{counter_text, number, Align, BgImage, ComputedStyle, Display, Justify, ListStyle, Position, Size, TextAlign, VAlign, WhiteSpace};
use crate::css::values::{Color, Lp};
use crate::dom::{Document, Element, Namespace, NodeData, NodeId, QuirksMode};
use crate::image::Pic;
use crate::math::ceil;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;

/// Misura non imposta o non definita.
pub(super) const FREE: f32 = -1.0;
/// Passi di un'impaginazione (circa un miliardesimo di secondo l'uno), e quanti ne chiede un riquadro.
pub(super) const WORK: usize = 1 << 30;
const BOX: usize = 1000;

/// Vincoli con cui si misura un box.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Cx {
    /// Blocco contenitore: larghezza e altezza (`FREE` = non definita).
    pub cbw: f32,
    pub cbh: f32,
    /// Bordo imposto da flex, griglia, tabella (`FREE` = lo decide lo stile).
    pub w: f32,
    pub h: f32,
    /// Con larghezza `auto` si adatta al contenuto invece di riempire.
    pub shrink: bool,
}

impl Cx {
    pub fn fill(cbw: f32, cbh: f32) -> Cx {
        Cx { cbw, cbh, w: FREE, h: FREE, shrink: false }
    }

    pub fn fit(cbw: f32, cbh: f32) -> Cx {
        Cx { shrink: true, ..Cx::fill(cbw, cbh) }
    }
}

/// Riquadro impaginato, immutabile e condiviso. Posizioni relative al suo bordo.
#[derive(Clone)]
pub(super) struct Frag {
    pub node: NodeId,
    pub kind: Kind,
    pub w: f32,
    pub h: f32,
    pub pad: [f32; 4],
    pub kids: Vec<Kid>,
    /// Prima e ultima linea di base.
    pub base: Option<(f32, f32)>,
    /// Fin dove arriva il contenuto (destra, basso), anche oltre il bordo.
    pub over: (f32, f32),
    pub clip: bool,
    /// Box assoluti in attesa del loro contenitore.
    pub oof: Vec<Oof>,
    /// Il contenuto dipende dall'altezza: non basta allungare il riquadro.
    pub hdep: bool,
}

#[derive(Clone)]
pub(super) enum Kind {
    Box,
    /// Pezzo di un elemento in linea su una riga: ha il lato iniziale, quello finale.
    Inline(bool, bool),
    /// Pezzo di un elemento in linea attorno a un blocco che contiene: ha un posto ma non uno sfondo.
    Cover,
    Text(Box<TextFrag>),
    Bullet(BulletKind, Color),
    /// `list-style-image`.
    Picture(Rc<BgImage>),
    /// Contenitore anonimo: niente sfondo né bordi.
    Anon,
}

#[derive(Clone)]
pub(super) struct TextFrag {
    pub text: String,
    pub face: Rc<Face>,
    /// Distanza della linea di base dal bordo alto.
    pub base: f32,
    pub deco: Deco,
    /// Spazio in più per ogni spazio (righe giustificate).
    pub space: f32,
    /// Segno di un elenco: ha lo stile di `::marker`.
    pub mark: bool,
}

/// Linee di decorazione del testo, propagate dagli antenati.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct Deco {
    pub under: bool,
    pub strike: bool,
    pub color: Option<Color>,
}

#[derive(Clone)]
pub(super) struct Kid {
    pub x: f32,
    pub y: f32,
    pub f: Rc<Frag>,
}

/// Box assoluto in attesa: posizione statica, e quale frazione del box cade in quel punto.
#[derive(Clone, Copy)]
pub(super) struct Oof {
    pub node: NodeId,
    pub x: f32,
    pub y: f32,
    pub ax: f32,
    pub ay: f32,
}

/// Spazio del contenuto di un box, nelle coordinate del suo bordo.
#[derive(Clone, Copy)]
pub(super) struct Space {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// Altezza definita, o `FREE`.
    pub h: f32,
    pub min_h: f32,
    pub max_h: f32,
}

/// Risultato dell'impaginazione di un contenuto.
#[derive(Default)]
pub(super) struct Out {
    pub kids: Vec<Kid>,
    pub h: f32,
    pub base: Option<(f32, f32)>,
    pub over: (f32, f32),
    pub oof: Vec<Oof>,
    pub hdep: bool,
}

impl Out {
    pub fn put(&mut self, x: f32, y: f32, f: Rc<Frag>) {
        let (r, b) = if f.clip { (f.w, f.h) } else { (f.w.max(f.over.0), f.h.max(f.over.1)) };
        self.over = (self.over.0.max(x + r), self.over.1.max(y + b));
        self.oof.extend(f.oof.iter().map(|o| Oof { x: o.x + x, y: o.y + y, ..*o }));
        self.kids.push(Kid { x, y, f });
    }

    /// Linee di base di un figlio a quota `y`.
    pub fn line(&mut self, b: Option<(f32, f32)>, y: f32) {
        if let Some((a, z)) = b {
            self.base = Some((self.base.map_or(y + a, |b| b.0), y + z));
        }
    }

    fn shift(&mut self, dy: f32) {
        self.kids.iter_mut().for_each(|k| k.y += dy);
        self.oof.iter_mut().for_each(|o| o.y += dy);
        self.base = self.base.map(|b| (b.0 + dy, b.1 + dy));
        self.over.1 += dy;
    }
}

/// Dimensioni proprie di un elemento sostituito o di un controllo.
#[derive(Clone, Copy)]
pub(super) struct Nat {
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub ratio: Option<f32>,
}

/// Segno di una voce d'elenco.
pub(super) struct Sign {
    pub f: Rc<Frag>,
    /// Quanto sta a sinistra del testo, se è fuori; quanto lo sposta, se è dentro.
    pub out: f32,
    pub step: f32,
    /// Quanto sale dalla linea di base.
    pub up: f32,
    /// Sopra e sotto la linea di base, la riga che gli serve.
    pub line: (f32, f32),
}

/// Margine che collassa: il più grande dei positivi e il più piccolo dei negativi (CSS 2.1 §8.3.1), poi il più grande
/// di quelli di serie, che nelle pagine senza doctype non contano ai bordi di `<body>` e delle celle.
#[derive(Clone, Copy, Default, PartialEq)]
struct Mar(f32, f32, f32);

impl Mar {
    fn of(v: f32, soft: bool) -> Mar {
        let p = v.max(0.0);
        if soft { Mar(0.0, v.min(0.0), p) } else { Mar(p, v.min(0.0), 0.0) }
    }

    fn join(self, o: Mar) -> Mar {
        Mar(self.0.max(o.0), self.1.min(o.1), self.2.max(o.2))
    }

    fn firm(self, on: bool) -> Mar {
        Mar(self.0, self.1, if on { 0.0 } else { self.2 })
    }

    fn sum(self) -> f32 {
        self.0.max(self.2) + self.1
    }
}

/// Blocchi e righe impilati finora.
pub(super) struct Pile {
    pub y: f32,
    /// Il margine in attesa di quello che segue.
    pend: Mar,
    /// Finché dura, i margini dei primi figli sono già in quello del genitore.
    fresh: bool,
    /// Non c'è ancora niente.
    pub first: bool,
    pub lines: u32,
}

impl Pile {
    pub fn new(y: f32, fresh: bool) -> Pile {
        Pile { y, pend: Mar::default(), fresh, first: true, lines: 0 }
    }

    /// Dove comincerebbe una riga.
    pub fn at(&self) -> f32 {
        self.y + if self.fresh { 0.0 } else { self.pend.sum() }
    }

    /// Adesso arriva fino a `y`.
    pub fn rest(&mut self, y: f32) {
        (self.y, self.pend, self.fresh, self.first) = (y, Mar::default(), false, false);
    }
}

/// Margini di un blocco dopo il collasso con i figli; `through`: vuoto, i due margini si fondono.
#[derive(Clone, Copy)]
struct Mg {
    top: Mar,
    bottom: Mar,
    through: bool,
}

/// Float già posizionato, nelle coordinate del contesto di formattazione.
#[derive(Clone, Copy)]
struct FloatBox {
    r: Rect,
    right: bool,
}

/// I float di un contesto di formattazione, in ordine di cima.
struct Floats {
    v: Vec<FloatBox>,
    /// Il fondo di ogni gruppo di `BUNCH`: in quelli già passati non si guarda.
    low: Vec<f32>,
    /// Il fondo di quelli a sinistra, e di quelli a destra.
    end: [f32; 2],
}

const BUNCH: usize = 64;

impl Floats {
    const NONE: Self = Floats { v: Vec::new(), low: Vec::new(), end: [f32::NEG_INFINITY; 2] };

    fn push(&mut self, f: FloatBox) {
        let b = f.r.bottom();
        if self.v.len() % BUNCH == 0 {
            self.low.push(b);
        }
        for e in self.low.last_mut().into_iter().chain([&mut self.end[f.right as usize]]) {
            *e = e.max(b);
        }
        self.v.push(f);
    }

    /// Quelli che toccano la fascia `[y, y + h)`.
    fn near(&self, y: f32, h: f32) -> impl Iterator<Item = &FloatBox> {
        let n = self.v.partition_point(|f| f.r.y < y + h);
        self.v[..n].chunks(BUNCH).zip(&self.low).filter(move |g| *g.1 > y).flat_map(|g| g.0).filter(move |f| f.r.bottom() > y)
    }
}

pub(super) struct Layout<'a> {
    pub i: Input<'a>,
    cache: Vec<Vec<(Cx, Rc<Frag>)>>,
    widths: Vec<Option<(f32, f32)>>,
    margins: Vec<Option<(f32, Mg)>>,
    kids: Vec<Option<Rc<Vec<NodeId>>>>,
    pub runs: BTreeMap<NodeId, Rc<super::inline::Run<'a>>>,
    pub faces: Vec<Rc<Face>>,
    floats: Floats,
    /// Bordo del blocco corrente nelle coordinate dei float.
    org: (f32, f32),
    /// Numeri degli elenchi già contati, per voce.
    numbers: BTreeMap<NodeId, i32>,
    /// Colonne e righe di ogni griglia.
    pub tracks: BTreeMap<NodeId, [Vec<f32>; 2]>,
    /// Passi che restano.
    pub left: Cell<usize>,
    /// Qualcosa non ci stava, e al suo posto c'è `none`.
    pub short: bool,
    none: Rc<Frag>,
}

/// Margine fisso (gli `auto` valgono zero).
pub(super) fn mar(v: Size, base: f32) -> f32 {
    match v {
        Size::Lp(l) => l.resolve(base),
        _ => 0.0,
    }
}

/// Lunghezza definita: `None` per le parole chiave e per le percentuali di una base non definita.
pub(super) fn len(v: Size, base: f32) -> Option<f32> {
    match v {
        Size::Lp(l) if l.relative() && base == FREE => None,
        Size::Lp(l) => Some(l.resolve(base)),
        _ => None,
    }
}

pub(super) fn is_abs(s: &ComputedStyle) -> bool {
    matches!(s.position, Position::Absolute | Position::Fixed)
}

pub(super) fn inline_level(s: &ComputedStyle) -> bool {
    matches!(s.display, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineTable)
}

pub(super) fn collapses(ws: WhiteSpace) -> bool {
    matches!(ws, WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine)
}

/// `transform`, `filter` e simili: contengono anche i box fissi.
pub(super) fn turned(s: &ComputedStyle) -> bool {
    s.turned() || s.filter.is_some() || s.moving & 2 != 0
}

/// Contenuto spostato in verticale quando il box è più alto: frazione dello spazio libero.
fn sink(name: &str, s: &ComputedStyle) -> f32 {
    match s.display {
        Display::TableCell => match s.vertical_align {
            VAlign::Middle => 0.5,
            VAlign::Bottom => 1.0,
            _ => 0.0,
        },
        Display::Block | Display::InlineBlock | Display::ListItem => match s.align_content {
            Justify::Center | Justify::SpaceEvenly | Justify::SpaceAround => 0.5,
            Justify::End => 1.0,
            _ if name == "button" => 0.5,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

impl<'a> Layout<'a> {
    pub fn new(i: Input<'a>) -> Self {
        let n = i.doc.nodes.len();
        Layout {
            i, cache: alloc::vec![Vec::new(); n], widths: alloc::vec![None; n], margins: alloc::vec![None; n], kids: alloc::vec![None; n],
            runs: BTreeMap::new(), faces: Vec::new(), floats: Floats::NONE, org: (0.0, 0.0), numbers: BTreeMap::new(), tracks: BTreeMap::new(),
            left: Cell::new(WORK), short: false, none: Rc::new(Frag { node: Document::ROOT, kind: Kind::Anon, w: 0.0, h: 0.0, pad: [0.0; 4], kids: Vec::new(), base: None, over: (0.0, 0.0), clip: false, oof: Vec::new(), hdep: false }),
        }
    }

    /// Conta `n` passi, e quelli per guardare i float. Vero se bisogna fermarsi: sono troppi, o non c'è più pila o memoria.
    pub fn full(&mut self, n: usize) -> bool {
        self.step(n);
        let end = self.left.get() == 0 || self.i.limit.deep() || !self.i.limit.room(0);
        self.short |= end;
        end
    }

    fn step(&self, n: usize) {
        self.left.set(self.left.get().saturating_sub(n + self.floats.v.len() / 16));
    }

    /// C'è posto per altri `n` byte?
    pub fn room(&mut self, n: usize) -> bool {
        let ok = self.i.limit.room(n);
        self.short |= !ok;
        ok
    }

    pub fn style(&self, n: NodeId) -> &'a ComputedStyle {
        self.i.styles.get(n).unwrap_or(&self.i.styles.plain)
    }

    pub fn is_text(&self, n: NodeId) -> bool {
        matches!(self.i.doc.node(n).data, NodeData::Text(_))
    }

    pub fn name(&self, n: NodeId) -> &'a str {
        self.i.doc.element(n).map_or("", |e| e.name.as_str())
    }

    /// Figli che partecipano al layout: senza `display: none`, con `display: contents` espanso.
    pub fn kids(&mut self, n: NodeId) -> Rc<Vec<NodeId>> {
        if let Some(k) = &self.kids[n] {
            return k.clone();
        }
        let mut out = Vec::new();
        if self.i.doc.element(n).map_or(true, |e| e.template_contents.is_none()) {
            self.gather(n, &mut out);
        }
        if self.shut(n) {
            let first = out.iter().copied().find(|k| self.name(*k) == "summary");
            out.retain(|k| Some(*k) == first || self.i.doc.element(*k).is_some_and(|e| e.attr("data-hk-pseudo").is_some()));
        }
        if let Some(t) = self.legend(n) {
            out.retain(|k| *k != t);
        }
        let k = Rc::new(out);
        self.kids[n] = Some(k.clone());
        k
    }

    /// Titolo di un `<fieldset>`: sta a cavallo del bordo di sopra, fuori dal contenuto.
    pub fn legend(&self, n: NodeId) -> Option<NodeId> {
        if self.name(n) != "fieldset" {
            return None;
        }
        self.i.doc.children(n).iter().copied().find(|&k| self.name(k) == "legend" && self.i.styles.get(k).is_some_and(|s| !s.float && !is_abs(s) && s.display != Display::None))
    }

    /// `<details>` chiuso: se ne vede solo il titolo, e il resto (vuoto) gli sta comunque sotto.
    fn shut(&self, n: NodeId) -> bool {
        self.name(n) == "details" && self.i.doc.element(n).is_some_and(|e| e.attr("open").is_none())
    }

    fn gather(&self, n: NodeId, out: &mut Vec<NodeId>) {
        for &k in self.i.doc.children(n) {
            match &self.i.doc.node(k).data {
                NodeData::Text(t) if !t.is_empty() => out.push(k),
                NodeData::Element(_) => match self.i.styles.get(k).map(|s| s.display) {
                    None | Some(Display::None) => {}
                    Some(Display::Contents) if self.i.limit.deep() => {}
                    Some(Display::Contents) => self.gather(k, out),
                    _ => out.push(k),
                },
                _ => {}
            }
        }
    }

    /// Radice della pagina: `<html>` e i box assoluti e fissi senza altro contenitore.
    pub fn root(&mut self) -> Rc<Frag> {
        let (vw, vh) = self.i.viewport;
        let mut out = Out::default();
        let html = self.i.doc.children(Document::ROOT).iter().copied().find(|&n| self.i.styles.get(n).is_some_and(|s| s.display != Display::None));
        if let Some(html) = html {
            let s = self.style(html);
            let f = self.layout(html, Cx::fill(vw, vh));
            let (x, y) = (self.block_x(s, s, vw, f.w), mar(s.margin[0], vw));
            out.h = y + f.h + mar(s.margin[2], vw);
            out.put(x, y, f);
            let oof = core::mem::take(&mut out.oof);
            self.absolutes(oof, Rect::new(0.0, 0.0, vw, vh), true, &mut out);
        }
        Rc::new(Frag { node: Document::ROOT, kind: Kind::Anon, w: vw, h: out.h, pad: [0.0; 4], kids: out.kids, base: None, over: out.over, clip: false, oof: Vec::new(), hdep: true })
    }

    /// Il box forma un contesto di formattazione proprio (contiene i suoi float, margini chiusi).
    pub fn new_context(&self, n: NodeId, s: &ComputedStyle) -> bool {
        s.flow_root || s.clips() || s.float || is_abs(s) || !matches!(s.display, Display::Block | Display::ListItem) || s.columns != (0, 0.0)
            || (s.align_content != Justify::Stretch && s.align_content != Justify::Start) || self.i.doc.parent(n) == Some(Document::ROOT)
            || matches!(self.name(n), "button" | "fieldset")
    }

    /// Impagina il box di `n` con i vincoli `c`; i risultati si tengono e si riusano.
    pub fn layout(&mut self, n: NodeId, mut c: Cx) -> Rc<Frag> {
        let s = self.style(n);
        if c.cbh != FREE && self.i.doc.quirks != QuirksMode::Quirks && ![s.height, s.min_height, s.max_height].iter().any(|v| matches!(v, Size::Lp(l) if l.relative())) {
            // L'altezza del contenitore non conta: un solo risultato vale per tutte.
            c.cbh = FREE;
        }
        let own = c.w != FREE || c.shrink || self.new_context(n, s);
        let clean = own || self.floats.v.is_empty();
        if clean {
            if let Some((_, f)) = self.cache[n].iter().find(|e| e.0 == c) {
                return f.clone();
            }
            // Altezza imposta su un contenuto che non ne dipende: basta allungare il riquadro.
            if c.h != FREE && s.aspect.is_none() && matches!(s.display, Display::Block | Display::ListItem | Display::InlineBlock | Display::TableCell) && self.natural(n, s).is_none() {
                let f = self.layout(n, Cx { h: FREE, ..c });
                if !f.hdep {
                    let f = Rc::new(self.stretch(n, s, &f, c.h));
                    self.remember(n, c, &f);
                    return f;
                }
            }
        }
        if self.full(BOX) {
            return self.none.clone();
        }
        let before = self.floats.v.len();
        let mut f = if own { self.alone(|l| l.layout_box(n, s, c, true)) } else { self.layout_box(n, s, c, false) };
        if matches!(s.display, Display::Table | Display::InlineTable) {
            f = self.captions(n, f);
        }
        // Un assoluto si ripete in ogni riquadro fra lui e il suo contenitore.
        if !f.oof.is_empty() && self.full(f.oof.len()) {
            f.oof = Vec::new();
        }
        let f = Rc::new(f);
        if clean && (own || self.floats.v.len() == before) {
            self.remember(n, c, &f);
        }
        f
    }

    /// Esegue `f` con l'origine dei float spostata in `(x, y)`.
    pub fn at<R>(&mut self, x: f32, y: f32, f: impl FnOnce(&mut Self) -> R) -> R {
        let org = self.org;
        self.org = (org.0 + x, org.1 + y);
        let r = f(self);
        self.org = org;
        r
    }

    /// Esegue `f` in un contesto di formattazione nuovo, senza i float di fuori.
    pub fn alone<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = (core::mem::replace(&mut self.floats, Floats::NONE), core::mem::replace(&mut self.org, (0.0, 0.0)));
        let r = f(self);
        (self.floats, self.org) = saved;
        r
    }

    fn remember(&mut self, n: NodeId, c: Cx, f: &Rc<Frag>) {
        let v = &mut self.cache[n];
        if v.len() >= 4 {
            v.remove(0);
        }
        v.push((c, f.clone()));
    }

    fn stretch(&self, n: NodeId, s: &ComputedStyle, f: &Frag, h: f32) -> Frag {
        let mut f = f.clone();
        let dy = (h - f.h).max(0.0) * sink(self.name(n), s);
        if dy != 0.0 {
            f.kids.iter_mut().for_each(|k| k.y += dy);
            f.oof.iter_mut().for_each(|o| o.y += dy);
            f.base = f.base.map(|b| (b.0 + dy, b.1 + dy));
            f.over.1 += dy;
        }
        f.h = h.max(f.pad[0] + f.pad[2] + s.border(0) + s.border(2));
        f
    }

    /// Limiti di larghezza (minimo e massimo) del contenuto; `edge` = padding e bordi.
    pub fn width_limits(&mut self, n: NodeId, s: &ComputedStyle, cbw: f32, edge: f32) -> (f32, f32) {
        let inner = |v: f32| (v - if s.border_box { edge } else { 0.0 }).max(0.0);
        let mut one = |v: Size, auto: f32| match v {
            Size::Auto => auto,
            Size::Lp(l) if l.relative() && cbw == FREE => auto,
            Size::Lp(l) => inner(l.resolve(cbw)),
            Size::Min => self.intrinsic(n).0,
            Size::Max => self.intrinsic(n).1,
            Size::Fit | Size::Fill => auto,
        };
        let (mut lo, mut hi) = (one(s.min_width, 0.0), one(s.max_width, f32::MAX));
        if let (Some(k), Size::Auto, Size::Auto) = (s.aspect, s.width, s.height) {
            // La proporzione porta sulla larghezza anche i limiti dell'altezza.
            let (a, z) = self.height_limits(s, FREE, 0.0);
            hi = hi.min(z * k);
            lo = lo.max((a * k).min(hi));
        }
        (lo, hi)
    }

    /// Limiti di altezza del contenuto (percentuali di una base non definita: nessun limite).
    pub fn height_limits(&self, s: &ComputedStyle, cbh: f32, edge: f32) -> (f32, f32) {
        let inner = |v: f32| (v - if s.border_box { edge } else { 0.0 }).max(0.0);
        (len(s.min_height, cbh).map_or(0.0, inner), len(s.max_height, cbh).map_or(f32::MAX, inner))
    }

    fn layout_box(&mut self, n: NodeId, s: &'a ComputedStyle, c: Cx, own: bool) -> Frag {
        let pad = [0, 1, 2, 3].map(|i| s.padding[i].resolve(c.cbw));
        let e = [0, 1, 2, 3].map(|i| pad[i] + s.border(i));
        let (ex, ey) = (e[1] + e[3], e[0] + e[2]);
        let inner = |v: f32, edge: f32| (v - if s.border_box { edge } else { 0.0 }).max(0.0);
        let avail = (c.cbw - mar(s.margin[1], c.cbw) - mar(s.margin[3], c.cbw) - ex).max(0.0);
        let (min_w, max_w) = if c.w == FREE { self.width_limits(n, s, c.cbw, ex) } else { (0.0, f32::MAX) };
        let (mut min_h, max_h) = if c.h == FREE { self.height_limits(s, c.cbh, ey) } else { (0.0, f32::MAX) };
        let quirks = self.i.doc.quirks == QuirksMode::Quirks;
        if quirks && c.cbh != FREE && matches!(s.height, Size::Auto) && self.name(n) == "body" {
            // Nelle pagine senza doctype `<body>` riempie la finestra.
            let g = self.margins(n, c.cbw);
            min_h = min_h.max(c.cbh - ey - g.top.sum() - g.bottom.sum());
        }
        let mut h = if c.h != FREE { (c.h - ey).max(0.0) } else {
            // nelle pagine senza doctype l'altezza di una cella comprende i bordi
            len(s.height, c.cbh).map_or(FREE, |v| if quirks && s.display == Display::TableCell { (v - ey).max(0.0) } else { inner(v, ey) })
        };
        let nat = self.natural(n, s);
        // Altezza data dalle proporzioni: il contenuto può allungarla.
        let mut soft = false;
        let w;
        if let Some(nat) = nat {
            let sw = if c.w != FREE { Some((c.w - ex).max(0.0)) } else {
                match s.width {
                    Size::Lp(l) => Some(inner(l.resolve(c.cbw), ex)),
                    Size::Fill => Some(avail),
                    _ => None,
                }
            };
            let sh = (h != FREE).then_some(h);
            let r = nat.ratio.or(s.aspect).filter(|r| *r > 0.0);
            let (mut rw, mut rh) = match (sw, sh) {
                (Some(w), Some(h)) => (w, h),
                (Some(w), None) => (w, r.map_or(nat.h.unwrap_or(150.0), |r| w / r)),
                (None, Some(h)) => (r.map_or(nat.w.unwrap_or(300.0), |r| h * r), h),
                (None, None) => match (nat.w, nat.h) {
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, r.map_or(150.0, |r| w / r)),
                    (None, Some(h)) => (r.map_or(300.0, |r| h * r), h),
                    // Solo proporzioni (SVG senza misure): riempie la larghezza.
                    (None, None) => (avail, r.map_or(150.0, |r| avail / r)),
                },
            };
            // Limiti, tenendo le proporzioni del lato che nessuno ha deciso (CSS 2.1 §10.4).
            for (lim, down) in [(max_w, true), (min_w, false)] {
                if (down && rw > lim) || (!down && rw < lim) {
                    rw = lim;
                    if let (None, Some(r)) = (sh, r) {
                        rh = rw / r;
                    }
                }
            }
            for (lim, down) in [(max_h, true), (min_h, false)] {
                if (down && rh > lim) || (!down && rh < lim) {
                    rh = lim;
                    if let (None, Some(r)) = (sw, r) {
                        rw = (rh * r).clamp(min_w, max_w.max(min_w));
                    }
                }
            }
            w = rw;
            h = rh;
        } else {
            let fit = |l: &mut Self| {
                let (a, b) = l.intrinsic(n);
                b.min(avail).max(a)
            };
            let mut v = if c.w != FREE { (c.w - ex).max(0.0) } else {
                match s.width {
                    Size::Lp(l) => inner(l.resolve(c.cbw), ex),
                    Size::Min => self.intrinsic(n).0,
                    Size::Max => self.intrinsic(n).1,
                    Size::Fit => fit(self),
                    Size::Fill => avail,
                    Size::Auto => match s.aspect {
                        Some(r) if h != FREE => if s.border_box { (h + ey) * r - ex } else { h * r },
                        _ if c.shrink || self.snug(n, s) => fit(self),
                        _ => avail,
                    },
                }
            };
            if c.w == FREE {
                v = v.min(max_w).max(min_w);
                // Una tabella non è mai più stretta del suo contenuto.
                if matches!(s.display, Display::Table | Display::InlineTable) && !s.table_fixed {
                    v = v.max(self.intrinsic(n).0);
                }
            }
            w = v;
            if h == FREE {
                if let Some(r) = s.aspect.filter(|r| *r > 0.0) {
                    h = if s.border_box { ((w + ex) / r - ey).max(0.0) } else { w / r };
                    soft = !s.clips();
                }
            }
            if h != FREE {
                h = h.min(max_h).max(min_h);
                // `height` di celle e tabelle è un minimo.
                soft |= c.h == FREE && matches!(s.display, Display::TableCell | Display::Table | Display::InlineTable);
            }
        }
        // Nelle pagine senza doctype le percentuali attraversano i blocchi con altezza `auto`.
        let quirk = quirks && h == FREE && matches!(s.display, Display::Block | Display::TableCell) && c.cbh != FREE;
        // Il titolo di un `<fieldset>` sta in mezzo al bordo di sopra, e il contenuto comincia sotto.
        let title = self.legend(n).map(|k| {
            let ks = self.style(k);
            let f = self.layout(k, Cx::fit(w, FREE));
            let (l, r) = (mar(ks.margin[3], w), mar(ks.margin[1], w));
            let side = match (ks.margin[3] == Size::Auto, ks.margin[1] == Size::Auto, ks.text_align) {
                (true, true, _) | (false, false, TextAlign::Center) => 0.5,
                (true, false, _) | (false, false, TextAlign::Right) => 1.0,
                _ => 0.0,
            };
            let y = ((s.border(0) - f.h) / 2.0).max(0.0);
            let down = (y + f.h + mar(ks.margin[2], w) - s.border(0)).max(0.0);
            let (dx, dy) = self.nudge(ks, w, FREE);
            (e[3] + l + (w - f.w - l - r).max(0.0) * side + dx, y + dy, f, down)
        });
        let down = title.as_ref().map_or(0.0, |t| t.3);
        let less = |v: f32| if v == FREE || v == f32::MAX { v } else { (v - down).max(0.0) };
        let sp = Space { x: e[3], y: e[0] + down, w, h: less(if quirk { (c.cbh - ey).max(0.0) } else { h }), min_h: less(min_h), max_h: less(max_h) };
        let mut out = Out::default();
        if nat.is_some() {
            out.h = h;
            out.hdep = true;
            if self.name(n) == "img" && nat.is_some_and(|x| x.ratio.is_none() && x.h == Some(h)) && h > 0.0 {
                // Al posto di un'immagine che manca c'è il suo testo, in riga con quello intorno.
                let (a, d) = self.metrics(s);
                let y = e[0] + (h - a - d) / 2.0 + a;
                out.base = Some((y, y));
            }
            if matches!(self.name(n), "input" | "select") && s.display != Display::None {
                let y = match self.i.doc.element(n).and_then(|x| x.attr("type")).unwrap_or("") {
                    "checkbox" | "radio" | "range" => Some(e[0] + h + e[2]),
                    "color" => Some(e[0] + h + e[2] - 6.0),
                    "date" | "time" | "month" | "week" | "datetime-local" => Some(e[0] + ceil(self.mid(h, s)) + self.metrics(s).0),
                    "image" => None,
                    _ => Some(e[0] + self.mid(h, s) + self.metrics(s).0),
                };
                out.base = y.map(|y| (y, y));
            }
        } else {
            // Il segno sta accanto al testo anche quando un float lo sposta.
            let left = self.line_space(sp.x, w, sp.y, 1.0).0;
            match s.display {
                Display::Flex | Display::InlineFlex if s.is_grid => self.grid(n, s, &sp, &mut out),
                Display::Flex | Display::InlineFlex => self.flex(n, s, &sp, &mut out),
                Display::Table | Display::InlineTable => {
                    let kids = self.kids(n);
                    self.table(n, s, &kids, &sp, &mut out);
                }
                _ if s.columns != (0, 0.0) => self.columns(n, s, &sp, &mut out),
                _ => {
                    let kids = self.kids(n);
                    self.flow(n, s, &kids, &sp, own, &mut out);
                }
            }
            if s.display == Display::ListItem && !s.list_inside {
                self.marker(n, s, &Space { x: left, ..sp }, &mut out);
            }
        }
        out.h += down;
        let mut ch = if h != FREE { h } else { out.h.min(max_h).max(min_h) };
        if soft && out.h > h {
            ch = out.h.min(max_h);
        }
        if nat.is_none() {
            let dy = (ch - out.h).max(0.0) * sink(self.name(n), s);
            if dy > 0.0 {
                out.shift(dy);
            }
        }
        if let Some((x, y, f, _)) = title {
            out.put(x, y, f);
        }
        if out.base.is_none() && self.name(n) == "button" {
            out.base = Some((e[0] + ch, e[0] + ch));
        }
        let (bw, bh) = (w + ex, ch + ey);
        if s.clips() && nat.is_none() {
            // Lo spazio interno fa parte dell'area che scorre.
            out.over = (out.over.0 + pad[1], out.over.1 + pad[2]);
        }
        if s.position != Position::Static || turned(s) {
            let cb = Rect { x: s.border(3), y: s.border(0), w: bw - s.border(1) - s.border(3), h: bh - s.border(0) - s.border(2) };
            let oof = core::mem::take(&mut out.oof);
            self.absolutes(oof, cb, turned(s), &mut out);
        }
        if s.clips() && s.overflow == [1, 1] && s.line_clamp == 0 && out.kids.is_empty() {
            out.over = (0.0, 0.0);
        }
        Frag { node: n, kind: Kind::Box, w: bw, h: bh, pad, kids: out.kids, base: out.base, over: out.over, clip: s.clips(), oof: out.oof, hdep: out.hdep }
    }

    /// Spostamento di `position: relative` nel contenitore `(w, h)`.
    pub fn nudge(&self, s: &ComputedStyle, w: f32, h: f32) -> (f32, f32) {
        if s.position != Position::Relative {
            return (0.0, 0.0);
        }
        let one = |a: Size, b: Size, base: f32| len(a, base).or_else(|| len(b, base).map(|v| -v)).unwrap_or(0.0);
        (one(s.left, s.right, w), one(s.top, s.bottom, h))
    }

    /// Posizione orizzontale di un blocco largo `w` nel contenitore largo `cbw`: margini `auto`,
    /// allineamento dei blocchi di `<center>` e `align`.
    pub fn block_x(&self, parent: &ComputedStyle, s: &ComputedStyle, cbw: f32, w: f32) -> f32 {
        let (ml, mr) = (mar(s.margin[3], cbw), mar(s.margin[1], cbw));
        let free = cbw - w - ml - mr;
        match (s.margin[3] == Size::Auto, s.margin[1] == Size::Auto) {
            (true, true) => (free / 2.0).max(0.0),
            (true, false) => free.max(0.0),
            (false, true) => ml,
            _ => ml + match parent.align_blocks {
                1 => (free / 2.0).max(0.0),
                2 => free.max(0.0),
                _ => 0.0,
            },
        }
    }

    // --- Flusso a blocchi ------------------------------------------------------------------------

    /// Solo spazi che collassano, o elementi in linea vuoti: non genera righe.
    pub fn blank(&mut self, n: NodeId, parent: &ComputedStyle) -> bool {
        if let NodeData::Text(t) = &self.i.doc.node(n).data {
            return match parent.white_space {
                WhiteSpace::PreLine => t.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r')),
                w => collapses(w) && t.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0xc)),
            };
        }
        let s = self.style(n);
        if is_abs(s) || s.float {
            return true;
        }
        self.thin(n, s) && self.kids(n).iter().all(|&k| self.blank(k, s))
    }

    /// Elemento in linea che di suo non occupa posto.
    fn thin(&self, n: NodeId, s: &ComputedStyle) -> bool {
        s.display == Display::Inline && self.name(n) != "br" && [1, 3].iter().all(|&i| s.border(i) == 0.0 && s.padding[i] == Lp::ZERO && mar(s.margin[i], 0.0) == 0.0) && !self.i.limit.deep()
    }

    /// Passa a `f` i blocchi che toccano il bordo di sopra (di sotto, con `back`), anche dentro elementi in linea, finché
    /// torna vero. Falso se si è fermato, o se in mezzo c'è del testo.
    fn edge(&mut self, kids: &[NodeId], s: &'a ComputedStyle, back: bool, f: &mut dyn FnMut(&mut Self, NodeId) -> bool) -> bool {
        (0..kids.len()).all(|i| {
            let k = kids[if back { kids.len() - 1 - i } else { i }];
            let ks = self.style(k);
            if self.is_text(k) || is_abs(ks) || ks.float {
                self.blank(k, s)
            } else if self.thin(k, ks) && self.natural(k, ks).is_none() {
                let kids = self.kids(k);
                self.edge(&kids, ks, back, f)
            } else {
                !inline_level(ks) && f(self, k)
            }
        })
    }

    /// Ai bordi di questo riquadro i margini di serie non contano.
    fn quirky(&self, n: NodeId, s: &ComputedStyle) -> bool {
        self.i.doc.quirks == QuirksMode::Quirks && (s.display == Display::TableCell || self.name(n) == "body")
    }

    fn margins(&mut self, n: NodeId, cbw: f32) -> Mg {
        if let Some((w, m)) = self.margins[n] {
            if w == cbw {
                return m;
            }
        }
        let s = self.style(n);
        let quirky = self.quirky(n, s);
        let mut g = Mg { top: Mar::of(mar(s.margin[0], cbw), s.soft[0]), bottom: Mar::of(mar(s.margin[2], cbw), s.soft[1]), through: false };
        if !self.new_context(n, s) && self.natural(n, s).is_none() && !self.i.limit.deep() {
            let shut = self.shut(n);
            let open = |i: usize| s.border(i) == 0.0 && s.padding[i] == Lp::ZERO && !(i == 2 && shut);
            let zero = |v: Size| match v {
                Size::Auto => true,
                Size::Lp(l) => l.relative() || l.px == 0.0,
                _ => false,
            };
            let kids = self.kids(n);
            let mut empty = open(0) && open(2) && zero(s.height) && zero(s.min_height) && s.aspect.is_none();
            if open(0) {
                empty &= self.edge(&kids, s, false, &mut |l, k| l.style(k).clear == (false, false) && {
                    let m = l.margins(k, cbw);
                    g.top = g.top.join(m.top.firm(quirky));
                    m.through
                });
            }
            if empty {
                g.top = g.top.join(g.bottom);
                g.bottom = g.top;
                g.through = true;
            } else if open(2) && matches!(s.height, Size::Auto) && zero(s.min_height) && s.aspect.is_none() {
                self.edge(&kids, s, true, &mut |l, k| {
                    let m = l.margins(k, cbw);
                    g.bottom = g.bottom.join(m.bottom);
                    m.through
                });
            }
        }
        self.margins[n] = Some((cbw, g));
        g
    }

    /// Flusso normale: blocchi impilati e sequenze in linea. `own`: contesto di formattazione proprio.
    pub fn flow(&mut self, n: NodeId, s: &'a ComputedStyle, kids: &[NodeId], sp: &Space, own: bool, out: &mut Out) {
        let (x, w) = (sp.x, sp.w);
        let mut p = Pile::new(sp.y, !own && s.border(0) == 0.0 && s.padding[0] == Lp::ZERO);
        let mut run: Vec<NodeId> = Vec::new();
        let mut i = 0;
        while i <= kids.len() {
            let k = kids.get(i).copied();
            i += 1;
            self.step(10);
            if let Some(k) = k {
                let ks = self.style(k);
                let text = self.is_text(k);
                let out_of_flow = !text && (is_abs(ks) || ks.float);
                if run.is_empty() && (text || out_of_flow) {
                    if text && self.blank(k, s) {
                        continue;
                    }
                    if !text && ks.float && !is_abs(ks) {
                        self.float(k, x, w, p.at(), sp.h, out);
                        continue;
                    }
                    // Un assoluto in linea in un testo centrato o a destra segue l'allineamento della riga.
                    if !text && !(ks.was_inline && matches!(s.text_align, TextAlign::Center | TextAlign::Right)) {
                        out.oof.push(Oof { node: k, x, y: p.at(), ax: 0.0, ay: 0.0 });
                        continue;
                    }
                }
                if text || out_of_flow || inline_level(ks) {
                    run.push(k);
                    continue;
                }
            }
            if !run.is_empty() {
                self.inline(n, s, &run, sp, &mut p, out);
                run.clear();
            }
            let Some(k) = k else { break };
            if s.line_clamp > 0 && p.lines >= s.line_clamp {
                break;
            }
            let part = |l: &Self, k: NodeId| matches!(l.style(k).display, Display::TableCell | Display::TableRow | Display::TableGroup | Display::TableHead | Display::TableFoot | Display::TableCol);
            if part(self, k) {
                // Pezzi di tabella senza tabella: se ne crea una anonima attorno.
                let mut end = i;
                while end < kids.len() && if self.is_text(kids[end]) { self.blank(kids[end], s) } else { part(self, kids[end]) } {
                    end += 1;
                }
                let part = &kids[i - 1..end];
                i = end;
                let start = p.at();
                let (a, b) = self.table_widths(n, s, part);
                let tsp = Space { x: 0.0, y: 0.0, w: b.min(w).max(a), h: FREE, min_h: 0.0, max_h: f32::MAX };
                let mut t = Out::default();
                self.table(n, s, part, &tsp, &mut t);
                let f = Frag { kids: t.kids, base: t.base, over: t.over, oof: t.oof, hdep: true, ..plain(n, tsp.w, t.h) };
                out.line(f.base, start);
                p.rest(start + f.h);
                out.put(x, start, Rc::new(f));
                continue;
            }
            self.block(n, s, k, sp, &mut p, out);
        }
        let open = !own && s.border(2) == 0.0 && s.padding[2] == Lp::ZERO && s.height == Size::Auto && !self.shut(n);
        if !open && !p.fresh {
            p.y += p.pend.firm(self.quirky(n, s)).sum();
        }
        if own {
            p.y = self.floats.end.iter().map(|e| e - self.org.1).fold(p.y, f32::max);
        }
        out.h = (p.y - sp.y).max(0.0);
    }

    /// Posa il blocco `k` sotto quello che `n` ha già; torna la sua cima.
    pub fn block(&mut self, n: NodeId, s: &'a ComputedStyle, k: NodeId, sp: &Space, p: &mut Pile, out: &mut Out) -> f32 {
        let (x, w, org, ks) = (sp.x, sp.w, self.org, self.style(k));
        let mut g = self.margins(k, w);
        if p.first {
            let quirky = self.quirky(n, s);
            (g.top, g.bottom) = (g.top.firm(quirky), g.bottom.firm(quirky && g.through));
        }
        let joined = if p.fresh { Mar::default() } else { p.pend.join(g.top) };
        let mut top = p.y + joined.sum();
        let mut cleared = false;
        if ks.clear != (false, false) {
            let cy = self.clear_here(ks.clear);
            if cy > top {
                (top, cleared) = (cy, true);
            }
        }
        out.hdep |= [ks.height, ks.min_height, ks.max_height].iter().any(|v| matches!(v, Size::Lp(l) if l.relative()));
        let mut c = Cx::fill(w, sp.h);
        let mut bx = x;
        let f;
        if !self.floats.v.is_empty() && (self.new_context(k, ks) || self.natural(k, ks).is_some()) {
            // Un contesto proprio non passa sotto i float: si restringe o scende.
            let auto = ks.width == Size::Auto && !self.snug(k, ks);
            let (ml, mr) = (mar(ks.margin[3], w), mar(ks.margin[1], w));
            let mut got;
            let mut tries = 0;
            loop {
                let (lx, lw) = self.gap(org.0 + x, w, org.1 + top, 1.0);
                let narrow = lw < w;
                if auto && narrow {
                    c = Cx { w: (lw - ml.max(0.0) - mr.max(0.0)).max(0.0), ..Cx::fill(w, sp.h) };
                    let (_, most) = self.width_limits(k, ks, w, 0.0);
                    c.w = c.w.min(most);
                }
                got = self.layout(k, c);
                let need = if auto { self.outer_widths(k).0 } else { got.w + ml + mr };
                let (lx2, lw2) = self.gap(org.0 + x, w, org.1 + top, got.h.max(1.0));
                if !narrow && lw2 >= w {
                    break;
                }
                tries += 1;
                if need <= lw2 + 0.01 || tries > 64 {
                    bx = lx2.max(lx) - org.0;
                    if !auto {
                        bx += self.block_x(s, ks, lw2, got.w) - ml;
                    }
                    break;
                }
                match self.below(org.0 + x, w, org.1 + top, got.h.max(1.0)) {
                    Some(b) if b - org.1 > top => {
                        top = b - org.1;
                        c = Cx::fill(w, sp.h);
                    }
                    _ => break,
                }
            }
            f = got;
            bx += if bx > x || c.w != FREE { ml } else { self.block_x(s, ks, w, f.w) };
        } else {
            // La posizione orizzontale serve prima, per i float del contesto condiviso.
            let own_w = (!self.floats.v.is_empty() || ks.width != Size::Auto).then(|| self.border_width(k, ks, w));
            bx += match own_w {
                Some(bw) => self.block_x(s, ks, w, bw),
                None => mar(ks.margin[3], w),
            };
            f = self.at(bx, top, |l| l.layout(k, c));
            if own_w.is_none() {
                bx = x + self.block_x(s, ks, w, f.w);
            }
        }
        let (dx, dy) = self.nudge(ks, w, sp.h);
        out.line(f.base, top + dy);
        let h = f.h;
        out.put(bx + dx, top + dy, f);
        if g.through && h == 0.0 {
            if cleared {
                (p.y, p.pend, p.fresh) = (top, g.bottom, false);
            } else if !p.fresh {
                p.pend = joined.join(g.bottom);
            }
        } else {
            p.rest(top + h);
            p.pend = g.bottom;
        }
        top
    }

    /// Larghezza del bordo che avrà un blocco nel flusso.
    fn border_width(&mut self, k: NodeId, s: &'a ComputedStyle, w: f32) -> f32 {
        let edge = s.padding[1].resolve(w) + s.padding[3].resolve(w) + s.border(1) + s.border(3);
        if self.snug(k, s) || matches!(s.width, Size::Min | Size::Max | Size::Fit) {
            return self.layout(k, Cx::fill(w, FREE)).w;
        }
        let (min, max) = self.width_limits(k, s, w, edge);
        let v = match s.width {
            Size::Lp(l) => (l.resolve(w) - if s.border_box { edge } else { 0.0 }).max(0.0),
            _ => (w - mar(s.margin[1], w) - mar(s.margin[3], w) - edge).max(0.0),
        };
        v.min(max).max(min) + edge
    }

    // --- Float -----------------------------------------------------------------------------------

    /// Fondo dei float da superare con `clear`.
    fn clear_y(&self, clear: (bool, bool)) -> f32 {
        let side = |on: bool, i: usize| if on { self.floats.end[i] } else { f32::NEG_INFINITY };
        side(clear.0, 0).max(side(clear.1, 1))
    }

    /// Come `clear_y`, nelle coordinate del blocco corrente.
    pub fn clear_here(&self, clear: (bool, bool)) -> f32 {
        self.clear_y(clear) - self.org.1
    }

    /// Spazio orizzontale libero dai float nella fascia `[y, y + h)` dentro `[x, x + w]`.
    fn gap(&self, x: f32, w: f32, y: f32, h: f32) -> (f32, f32) {
        let (mut l, mut r) = (x, x + w);
        for f in self.floats.near(y, h) {
            if f.right {
                r = r.min(f.r.x);
            } else {
                l = l.max(f.r.right());
            }
        }
        (l, (r - l).max(0.0))
    }

    /// Come `gap`, nelle coordinate del blocco corrente.
    pub fn line_space(&self, x: f32, w: f32, y: f32, h: f32) -> (f32, f32) {
        if self.floats.v.is_empty() {
            return (x, w);
        }
        let (l, r) = self.gap(self.org.0 + x, w, self.org.1 + y, h);
        (l - self.org.0, r)
    }

    /// Primo fondo di float sotto `y` che tocca la fascia.
    fn below(&self, x: f32, w: f32, y: f32, h: f32) -> Option<f32> {
        self.floats.near(y, h).filter(|f| f.r.x < x + w && f.r.right() > x).map(|f| f.r.bottom()).reduce(f32::min)
    }

    /// Come `below`, nelle coordinate del blocco corrente.
    pub fn line_below(&self, x: f32, w: f32, y: f32, h: f32) -> Option<f32> {
        Some(self.below(self.org.0 + x, w, self.org.1 + y, h)? - self.org.1)
    }

    /// Larghezza, margini compresi, di un float.
    pub fn float_width(&mut self, k: NodeId, w: f32, cbh: f32) -> f32 {
        let s = self.style(k);
        self.layout(k, Cx::fit(w, cbh)).w + mar(s.margin[1], w) + mar(s.margin[3], w)
    }

    /// Posiziona un float (CSS 2.1 §9.5.1): il più in alto possibile da `y` in giù.
    pub fn float(&mut self, k: NodeId, x: f32, w: f32, y: f32, cbh: f32, out: &mut Out) {
        let s = self.style(k);
        let f = self.layout(k, Cx::fit(w, cbh));
        let m = s.margin.map(|v| mar(v, w));
        let (ow, oh) = (f.w + m[1] + m[3], f.h + m[0] + m[2]);
        let org = self.org;
        let mut fy = org.1 + y;
        if s.clear != (false, false) {
            fy = fy.max(self.clear_y(s.clear));
        }
        // Un float non sta più in alto dei precedenti.
        fy = self.floats.v.last().map_or(fy, |f| fy.max(f.r.y));
        let probe = oh.max(1.0);
        for _ in 0..256 {
            if self.gap(org.0 + x, w, fy, probe).1 + 0.01 >= ow || self.full(4) {
                break;
            }
            match self.below(org.0 + x, w, fy, probe) {
                Some(b) if b > fy => fy = b,
                _ => break,
            }
        }
        let (lx, lw) = self.gap(org.0 + x, w, fy, probe);
        let fx = if s.float_right { lx + lw - ow } else { lx };
        self.floats.push(FloatBox { r: Rect::new(fx, fy, ow, oh), right: s.float_right });
        let (dx, dy) = self.nudge(s, w, cbh);
        out.put(fx - org.0 + m[3] + dx, fy - org.1 + m[0] + dy, f);
    }

    // --- Box assoluti ----------------------------------------------------------------------------

    /// Posiziona gli assoluti di `oof` nel contenitore `cb` (CSS 2.1 §10.3.7, §10.6.4); quelli che
    /// aspettano un antenato più lontano (i fissi, se non `fixed`) restano in attesa.
    pub fn absolutes(&mut self, oof: Vec<Oof>, cb: Rect, fixed: bool, out: &mut Out) {
        for o in oof {
            let s = self.style(o.node);
            if s.position == Position::Fixed && !fixed {
                out.oof.push(o);
                continue;
            }
            out.hdep = true;
            let (l, r, t, b) = (len(s.left, cb.w), len(s.right, cb.w), len(s.top, cb.h), len(s.bottom, cb.h));
            let m = s.margin.map(|v| mar(v, cb.w));
            let auto = s.margin.map(|v| v == Size::Auto);
            let nat = self.replaced(&Unit::Node(o.node), s);
            let tall = t.is_some() && b.is_some();
            let mut c = Cx::fit(cb.w, cb.h);
            if s.width == Size::Auto && !nat {
                if let (Some(l), Some(r)) = (l, r) {
                    if s.justify_self.map_or(true, |a| a == Align::Stretch) && !(s.aspect.is_some() && s.height != Size::Auto) {
                        let edge = s.padding[1].resolve(cb.w) + s.padding[3].resolve(cb.w) + s.border(1) + s.border(3);
                        let (min, max) = self.width_limits(o.node, s, cb.w, edge);
                        c.w = ((cb.w - l - r - m[1] - m[3] - edge).max(0.0).min(max).max(min)) + edge;
                    }
                } else {
                    // Spazio che resta dal lato dato, o dalla posizione statica.
                    c.cbw = cb.w;
                    let room = cb.w - l.or(r).unwrap_or(if o.ax == 0.0 { (o.x - cb.x).clamp(0.0, cb.w) } else { 0.0 }) - m[1] - m[3];
                    let edge = s.padding[1].resolve(cb.w) + s.padding[3].resolve(cb.w) + s.border(1) + s.border(3);
                    let (min, max) = self.width_limits(o.node, s, cb.w, edge);
                    let (a, z) = self.intrinsic(o.node);
                    if s.aspect.is_none() || (s.height == Size::Auto && !tall) {
                        c.w = z.min((room - edge).max(0.0)).max(a).min(max).max(min) + edge;
                    }
                }
            }
            if let (Size::Auto, Some(t), Some(b), false) = (s.height, t, b, nat) {
                if s.aspect.is_none() || (s.width == Size::Auto && c.w == FREE) {
                    let edge = s.padding[0].resolve(cb.w) + s.padding[2].resolve(cb.w) + s.border(0) + s.border(2);
                    let (min, max) = self.height_limits(s, cb.h, edge);
                    c.h = (cb.h - t - b - m[0] - m[2] - edge).max(0.0).min(max).max(min) + edge;
                }
            }
            let f = self.layout(o.node, c);
            // Una posizione per asse: lati, margini `auto`, posizione statica.
            let place = |lo: Option<f32>, hi: Option<f32>, at: f32, size: f32, len: f32, ma: f32, mb: f32, aa: bool, ab: bool, st: f32, frac: f32, least: f32| match (lo, hi) {
                (Some(a), Some(z)) => {
                    let free = size - a - z - len - ma - mb;
                    at + a + ma + match (aa, ab) {
                        // Solo in verticale può sporgere da tutte e due le parti.
                        (true, true) => (free / 2.0).max(least),
                        (true, false) => free,
                        _ => 0.0,
                    }
                }
                (Some(a), None) => at + a + ma,
                (None, Some(z)) => at + size - z - mb - len,
                (None, None) => st + ma - frac * (len + ma + mb),
            };
            let x = place(l, r, cb.x, cb.w, f.w, m[3], m[1], auto[3], auto[1], o.x, o.ax, 0.0);
            let y = place(t, b, cb.y, cb.h, f.h, m[0], m[2], auto[0], auto[2], o.y, o.ay, f32::MIN);
            out.put(x, y, f);
        }
        if fixed && !out.oof.is_empty() {
            // I fissi che stavano dentro gli assoluti appena posati.
            let more = core::mem::take(&mut out.oof);
            self.absolutes(more, cb, true, out);
        }
    }

    // --- Larghezze intrinseche ---------------------------------------------------------------------

    /// Larghezza minima e massima del contenuto di `n` (senza padding né bordi).
    pub fn intrinsic(&mut self, n: NodeId) -> (f32, f32) {
        if let Some(w) = self.widths[n] {
            return w;
        }
        if self.full(BOX) {
            return (0.0, 0.0);
        }
        let s = self.style(n);
        let w = if let Some(nat) = self.natural(n, s) {
            let h = len(s.height, FREE);
            let v = match (h, nat.ratio.or(s.aspect)) {
                (Some(h), Some(r)) => h * r,
                _ => nat.w.unwrap_or(300.0),
            };
            (v, v)
        } else {
            match s.display {
                Display::Flex | Display::InlineFlex if s.is_grid => self.grid_widths(n, s),
                Display::Flex | Display::InlineFlex => self.flex_widths(n, s),
                Display::Table | Display::InlineTable => {
                    let kids = self.kids(n);
                    self.table_widths(n, s, &kids)
                }
                _ => {
                    let kids = self.kids(n);
                    let (a, b) = self.flow_widths(n, s, &kids);
                    match s.columns {
                        (0, w) if w > 0.0 => (a.min(w), b.max(w)),
                        (c, _) if c > 1 => {
                            let g = s.column_gap.px * (c - 1) as f32;
                            (a * c as f32 + g, b * c as f32 + g)
                        }
                        _ => (a, b),
                    }
                }
            }
        };
        let t = self.legend(n).map_or((0.0, 0.0), |k| self.outer_widths(k));
        let w = (w.0.max(t.0), w.1.max(w.0).max(t.1));
        self.widths[n] = Some(w);
        w
    }

    /// Contributo di `n` alla larghezza del genitore: bordi e margini compresi.
    pub fn outer_widths(&mut self, n: NodeId) -> (f32, f32) {
        let s = self.style(n);
        let edge = [1, 3].iter().map(|&i| s.border(i) + s.padding[i].px).sum::<f32>();
        let m = [1, 3].iter().map(|&i| if let Size::Lp(l) = s.margin[i] { l.px } else { 0.0 }).sum::<f32>();
        let nat = self.natural(n, s).is_some();
        let fixed = |v: f32| (v - if s.border_box { edge } else { 0.0 }).max(0.0);
        let (mut a, mut b) = match s.width {
            Size::Lp(l) if !l.relative() => (fixed(l.px), fixed(l.px)),
            Size::Min => (self.intrinsic(n).0, self.intrinsic(n).0),
            Size::Max => (self.intrinsic(n).1, self.intrinsic(n).1),
            _ => match (s.aspect, len(s.height, FREE)) {
                (Some(r), Some(h)) if !nat => (h * r, h * r),
                _ => self.intrinsic(n),
            },
        };
        let pct = |v: Size| matches!(v, Size::Lp(l) if l.relative());
        if nat && (pct(s.width) || pct(s.max_width)) {
            // Un elemento sostituito largo in percentuale si può stringere fino a zero (Sizing 3 §5.2.2).
            a = 0.0;
        }
        let (lo, hi) = self.width_limits(n, s, FREE, edge);
        (a, b) = (a.min(hi).max(lo), b.min(hi).max(lo));
        (a + edge + m, b + edge + m)
    }

    pub fn flow_widths(&mut self, n: NodeId, s: &'a ComputedStyle, kids: &[NodeId]) -> (f32, f32) {
        let (mut min, mut max) = (0.0f32, 0.0f32);
        // Float affiancati in attesa di un `clear`, a cui si somma il contenuto accanto.
        let mut side = 0.0f32;
        let mut run: Vec<NodeId> = Vec::new();
        let mut first = true;
        for i in 0..=kids.len() {
            let k = kids.get(i).copied();
            if let Some(k) = k {
                let ks = self.style(k);
                if self.is_text(k) {
                    if !run.is_empty() || !self.blank(k, s) {
                        run.push(k);
                    }
                    continue;
                }
                if is_abs(ks) {
                    // La riga misurata è la stessa che poi si impagina: tiene anche chi non conta.
                    if !run.is_empty() {
                        run.push(k);
                    }
                    continue;
                }
                if ks.float && run.is_empty() {
                    let (a, b) = self.outer_widths(k);
                    if ks.clear != (false, false) {
                        side = 0.0;
                    }
                    side += b;
                    (min, max) = (min.max(a), max.max(side));
                    continue;
                }
                if ks.float || inline_level(ks) {
                    run.push(k);
                    continue;
                }
            }
            if !run.is_empty() {
                let (a, b) = self.run_widths(n, s, &run, first);
                (min, max) = (min.max(a), max.max(b + side));
                run.clear();
            }
            let Some(k) = k else { break };
            let ks = self.style(k);
            if ks.clear != (false, false) {
                side = 0.0;
            }
            let (a, b) = if matches!(ks.display, Display::TableCell | Display::TableRow | Display::TableGroup) { self.table_widths(n, s, &[k]) } else { self.outer_widths(k) };
            let near = side > 0.0 && self.new_context(k, ks);
            (min, max) = (min.max(a), max.max(if near { b + side } else { b }));
            first = false;
        }
        (min, max)
    }

    // --- Colonne ---------------------------------------------------------------------------------

    /// `columns`: si impagina alla larghezza di una colonna e si spezza fra i figli (o fra le righe).
    fn columns(&mut self, n: NodeId, s: &'a ComputedStyle, sp: &Space, out: &mut Out) {
        let gap = if s.column_gap == Lp::ZERO { s.font_size } else { s.column_gap.resolve(sp.w) };
        let fit = if s.columns.1 > 0.0 { (((sp.w + gap) / (s.columns.1 + gap)) as u32).max(1) } else { u32::MAX };
        let count = match s.columns.0 {
            0 => fit,
            c => c.min(fit),
        }.max(1) as usize;
        let cw = ((sp.w - gap * (count - 1) as f32) / count as f32).max(0.0);
        let kids = self.kids(n);
        let mut all = Out::default();
        self.flow(n, s, &kids, &Space { w: cw, h: FREE, ..*sp }, true, &mut all);
        if count == 1 {
            *out = all;
            return;
        }
        // Pezzi che non si spezzano: i figli, o quelli del figlio unico senza decorazioni.
        let mut parts: Vec<Kid> = Vec::new();
        for k in all.kids {
            let plain = matches!(k.f.kind, Kind::Box) && k.f.kids.len() > 1 && k.f.h > all.h / count as f32 * 0.9 && !k.f.clip && {
                let ks = self.style(k.f.node);
                matches!(ks.display, Display::Block | Display::ListItem) && (0..4).all(|i| ks.border(i) == 0.0) && ks.background_color.is_transparent() && ks.position == Position::Static
            };
            if plain {
                parts.extend(k.f.kids.iter().map(|c| Kid { x: c.x + k.x, y: c.y + k.y, f: c.f.clone() }));
            } else {
                parts.push(k);
            }
        }
        // Altezza più piccola con cui i pezzi stanno nelle colonne.
        let tallest = parts.iter().map(|k| k.f.h).fold(0.0, f32::max);
        let fill = |limit: f32| {
            let (mut c, mut top, mut most) = (0, sp.y, 0.0f32);
            for k in &parts {
                if k.y + k.f.h - top > limit + 0.01 && k.y > top {
                    c += 1;
                    top = k.y;
                }
                most = most.max(k.y + k.f.h - top);
            }
            (c + 1, most)
        };
        let (mut lo, mut hi) = ((all.h / count as f32).max(tallest), all.h.max(tallest));
        if sp.h != FREE {
            hi = hi.min(sp.h.max(tallest));
            lo = lo.min(hi);
        }
        for _ in 0..12 {
            let mid = (lo + hi) / 2.0;
            if fill(mid).0 <= count { hi = mid } else { lo = mid }
        }
        out.h = fill(hi).1;
        let (mut c, mut top) = (0, sp.y);
        for k in parts {
            if k.y + k.f.h - top > hi + 0.01 && k.y > top {
                c += 1;
                top = k.y;
            }
            let y = k.y - top + sp.y;
            out.line(k.f.base, y);
            out.put(k.x + (cw + gap) * c as f32, y, k.f);
        }
        out.oof.extend(all.oof);
        out.hdep = all.hdep;
    }

    // --- Elenchi ---------------------------------------------------------------------------------

    /// Il segno della voce `n`, con le misure di Chromium.
    pub fn sign(&mut self, n: NodeId, s: &'a ComputedStyle) -> Option<Sign> {
        let ms: &'a ComputedStyle = self.i.styles.extra.get(&(n, 2)).map_or(s, |m| m);
        let (em, a) = (ms.font_size, self.metrics(ms).0);
        let line = self.above(ms);
        // Il pallino è un mezzo di due terzi della parte alta del carattere, tutto in pixel interi.
        let two = (a as i32) * 2 / 3;
        let dot = ((two + 1) / 2) as f32;
        let mark = |kind: BulletKind| {
            let f = |b: f32| Rc::new(Frag { kind: Kind::Bullet(kind, ms.color), ..plain(n, b, b) });
            match kind {
                BulletKind::Right | BulletKind::Down => Sign { f: f(em * 0.66), out: em * 0.66 + 8.0, step: em * 1.06, up: em * 0.66, line },
                _ => Sign { f: f(dot), out: two as f32 + 7.0, step: dot + 1.0 + em, up: a - (3 * (a as i32 - two) / 2) as f32, line },
            }
        };
        let text = |l: &mut Self, t: String| {
            let f = l.text_frag(n, ms, t);
            Sign { out: f.w, step: f.w, up: a, line, f: Rc::new(f) }
        };
        if let Some(t) = self.i.styles.marks.get(&n) {
            return (!t.is_empty()).then(|| text(self, t.clone()));
        }
        let mut wait = None;
        if let Some(i) = &s.list_image {
            let size = match &**i {
                BgImage::Url(u) => self.i.images.find(&self.resolve(u)).map(|p| p.natural(a / 2.0, a / 2.0)),
                _ => Some((a / 2.0, a / 2.0)),
            };
            let (w, h) = size.unwrap_or_default();
            let f = Rc::new(Frag { kind: Kind::Picture(i.clone()), ..plain(n, w, h) });
            if size.is_some() {
                return Some(Sign { f, out: w + 7.0, step: w + 7.0, up: h, line: (line.0.max(h), line.1) });
            }
            // Finché non c'è vale il segno di sempre, e questo dice che cosa scaricare.
            wait = Some(f);
        }
        let m = match &s.list_style {
            ListStyle::None => None,
            ListStyle::Disc => Some(mark(BulletKind::Disc)),
            ListStyle::Circle => Some(mark(BulletKind::Circle)),
            ListStyle::Square => Some(mark(BulletKind::Square)),
            ListStyle::Disclosure(open) => Some(mark(if *open { BulletKind::Down } else { BulletKind::Right })),
            ListStyle::Mark(t) => Some(text(self, String::from(&**t))),
            l => {
                let v = number(self.i.doc, self.i.styles, n, &mut self.numbers);
                Some(text(self, counter_text(l, v) + ". "))
            }
        };
        let Some(w) = wait else { return m };
        let mut m = m.unwrap_or(Sign { f: w.clone(), out: 0.0, step: 0.0, up: 0.0, line: (0.0, 0.0) });
        let kids = [&w, &m.f].map(|f| Kid { x: 0.0, y: 0.0, f: f.clone() });
        m.f = Rc::new(Frag { kids: kids.into(), ..plain(n, m.f.w, m.f.h) });
        Some(m)
    }

    /// Mette il segno accanto alla prima riga; se gli serve più posto sopra, il contenuto scende.
    fn marker(&mut self, n: NodeId, s: &'a ComputedStyle, sp: &Space, out: &mut Out) {
        let Some(m) = self.sign(n, s) else { return };
        let base = match out.base {
            Some(b) => {
                let down = (m.line.0 - b.0 + sp.y).max(0.0);
                out.shift(down);
                out.h += down;
                b.0 + down
            }
            None => {
                out.h = out.h.max(m.line.0 + m.line.1);
                sp.y + m.line.0
            }
        };
        out.put(sp.x - m.out, base - m.up, m.f);
    }

    // --- Elementi sostituiti e controlli ------------------------------------------------------------

    /// Immagine già caricata dell'elemento, con la sua chiave.
    pub fn picture(&self, n: NodeId) -> Option<(String, Option<&'a Pic>)> {
        let e = self.i.doc.element(n)?;
        let key = match e.name.as_str() {
            "canvas" => alloc::format!("canvas:{n}"),
            // il fotogramma di adesso, o la locandina
            "video" => {
                let mut film = crate::host::media::sources(self.i.doc, n).into_iter().map(|s| self.resolve(s));
                film.find(|k| self.i.images.find(k).is_some()).or_else(|| Some(self.resolve(e.attr("poster")?)))?
            }
            "object" => self.resolve(e.attr("data")?),
            _ => self.resolve(crate::img_src(e)?),
        };
        let img = self.i.images.find(&key);
        Some((key, img))
    }

    pub fn resolve(&self, href: &str) -> String {
        self.step(16 + href.len() / 4);
        if self.i.limit.room(super::weight(href)) { super::resolve(self.i.base, href) } else { String::new() }
    }

    /// Immagini, filmati e cornici tengono la loro misura anche dove c'è più posto; i campi dei moduli si allungano.
    pub fn replaced(&mut self, u: &Unit, s: &'a ComputedStyle) -> bool {
        let Unit::Node(n) = *u else { return false };
        self.natural(n, s).is_some_and(|x| x.ratio.is_some() || !matches!(self.name(n), "input" | "select" | "textarea" | "progress" | "meter"))
    }

    /// Con `width: auto` è largo quanto quello che contiene, non quanto il posto che ha.
    fn snug(&mut self, n: NodeId, s: &'a ComputedStyle) -> bool {
        matches!(s.display, Display::Table | Display::InlineTable) || self.name(n) == "button" || self.natural(n, s).is_some()
    }

    pub fn natural(&mut self, n: NodeId, s: &'a ComputedStyle) -> Option<Nat> {
        let e = self.i.doc.element(n)?;
        let num = |k: &str| e.attr(k).and_then(|v| v.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|v| *v >= 0.0);
        let fix = |w: f32, h: f32| Some(Nat { w: Some(w), h: Some(h), ratio: (w > 0.0 && h > 0.0).then(|| w / h) });
        let pic = |p: &Pic| {
            let (w, h, ratio) = p.size();
            Some(Nat { w, h, ratio })
        };
        let ctl = |w: f32, h: f32| Some(Nat { w: Some(w), h: Some(h), ratio: None });
        let lh = self.line_h(s);
        match e.name.as_str() {
            "svg" if e.ns == Namespace::Svg => {
                let (w, h) = (num("width"), num("height"));
                let r = crate::svg::View::of(e).map(|v| v.b[2] / v.b[3]).or_else(|| Some(w? / h?)).filter(|r| r.is_finite() && *r > 0.0);
                Some(Nat { w: w.or_else(|| Some(h? * r?)).or(if r.is_none() { Some(300.0) } else { None }), h: h.or_else(|| Some(w? / r?)).or(if r.is_none() { Some(150.0) } else { None }), ratio: r })
            }
            "img" => match self.picture(n).and_then(|p| p.1) {
                Some(i) => pic(i),
                None => {
                    // Non caricata: il testo alternativo, o niente.
                    let alt = e.attr("alt").unwrap_or("").trim();
                    let w = if alt.is_empty() { 0.0 } else { self.measure_in(alt, s) + 4.0 };
                    Some(Nat { w: Some(w), h: Some(if alt.is_empty() { 0.0 } else { lh }), ratio: s.aspect })
                }
            },
            "video" => match self.picture(n).and_then(|p| p.1) {
                Some(i) => pic(i),
                None => ctl(300.0, 150.0),
            },
            "canvas" => fix(num("width").unwrap_or(300.0), num("height").unwrap_or(150.0)),
            "object" if self.picture(n).map_or(true, |p| p.1.is_none()) => None,
            "object" => self.picture(n).and_then(|p| p.1).and_then(pic),
            "iframe" | "embed" => ctl(300.0, 150.0),
            "audio" => ctl(300.0, 40.0),
            // La loro misura sta nel foglio di sistema.
            "progress" | "meter" => ctl(0.0, 0.0),
            "input" => {
                let t = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                match t.as_str() {
                    "checkbox" | "radio" if s.no_appearance => ctl(0.0, 0.0),
                    "checkbox" | "radio" => ctl(13.0, 13.0),
                    "range" => ctl(129.0, 16.0),
                    "color" => ctl(6.0, 10.0),
                    "submit" | "button" | "reset" => {
                        let label = e.attr("value").unwrap_or(match t.as_str() { "reset" => "Reset", "submit" => "Invia", _ => "" });
                        ctl(self.measure_in(label, s), lh)
                    }
                    "image" => match self.picture(n).and_then(|p| p.1) {
                        Some(i) => pic(i),
                        None => ctl(self.measure_in(e.attr("alt").unwrap_or("Invia"), s), lh + 1.0),
                    },
                    "file" => {
                        let v = self.i.doc.value(n);
                        let text = self.measure_in(PICK, s) + 20.0 + self.measure_in(if v.is_empty() { NO_FILE } else { &v }, s);
                        ctl(ceil(text.max(self.measure_in("0", s) * 34.0)), lh + 6.0)
                    }
                    k => match crate::field::date(k, "", "") {
                        Some(t) => ctl(self.measure_in(&t, s) + 45.0, self.field_h(s) + 5.0),
                        None => ctl(self.field_w(num("size").filter(|v| *v > 0.0).unwrap_or(20.0), s, true), self.field_h(s)),
                    },
                }
            }
            // Accanto alle lettere, il posto della barra per scorrere.
            "textarea" => ctl(self.field_w(num("cols").filter(|v| *v > 0.0).unwrap_or(20.0), s, false) + 15.0, num("rows").filter(|v| *v > 0.0).unwrap_or(2.0) * lh),
            "select" => {
                let opts: Vec<NodeId> = self.options(n);
                let w = opts.iter().take(300).map(|&o| self.measure_in(self.i.doc.text_content(o).trim(), s)).fold(0.0, f32::max);
                match rows(e) {
                    Some(r) => ctl(w + 4.0, list_h(lh, s) * r),
                    None if s.no_appearance => ctl(ceil(w), lh),
                    None => {
                        let (a, d) = self.metrics(s);
                        ctl(ceil(w) + ARROW, a + d + 2.0)
                    }
                }
            }
            _ => None,
        }
    }

    pub fn options(&self, n: NodeId) -> Vec<NodeId> {
        self.i.doc.descendants(n).into_iter().filter(|&k| self.i.doc.element(k).is_some_and(|o| o.name == "option")).collect()
    }
}

/// Righe mostrate da un elenco sempre aperto; niente per un menu a tendina.
pub(super) fn rows(e: &Element) -> Option<f32> {
    let n = e.attr("size").and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| *n > 0);
    let many = e.attr("multiple").is_some();
    (many || n.is_some_and(|n| n > 1)).then(|| n.unwrap_or(4).min(1000) as f32)
}

/// Altezza di una voce di un elenco sempre aperto.
pub(super) fn list_h(lh: f32, s: &ComputedStyle) -> f32 {
    lh.max(s.font_size * 1.2) + 1.0
}

/// Quello che un menu a tendina aggiunge alla scritta: 4 px prima, poi la freccia.
const ARROW: f32 = 20.0;

/// Scritte di un campo per scegliere un file.
pub(super) const PICK: &str = "Scegli file";
pub(super) const NO_FILE: &str = "Nessun file scelto";

/// Un riquadro senza niente dentro.
pub(super) fn plain(node: NodeId, w: f32, h: f32) -> Frag {
    Frag { node, kind: Kind::Anon, w, h, pad: [0.0; 4], kids: Vec::new(), base: None, over: (w, h), clip: false, oof: Vec::new(), hdep: false }
}
