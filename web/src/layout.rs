//! Layout: dal documento con gli stili calcolati alla pagina da disegnare.
//!
//! Due passate. La prima (`flow`, `inline`, `flex`, `grid`, `table`) costruisce un albero di
//! frammenti immutabili, ognuno misurato una volta per ogni vincolo (larghezza, altezza) e tenuto
//! da parte: contenitori annidati non rifanno i conti. La seconda (`paint`) percorre l'albero
//! nell'ordine di impilamento (CSS 2.1 App. E) e produce i comandi di disegno, le zone sensibili
//! al puntatore e i riquadri di ogni elemento, quelli che leggono gli script.
//!
//! Ciò che si muove senza rifare i conti sta in gruppi dentro la lista: `Pin` (fissi e
//! appiccicosi), `Scroll` (riquadri che scorrono), `Layer` (trasformazioni, opacità, animazioni).

use crate::css::cascade::{Anim, ComputedStyle, Filter, Styles};
use crate::css::values::Color;
use crate::dom::{Document, NodeId};
use crate::font::Face;
use crate::image::ImageCache;
use crate::math::{cos, sin};
use crate::raster::Gradient;
use crate::svg::{fx::Fx, Node, Svg};
use crate::url::Url;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

mod flex;
mod flow;
mod grid;
mod inline;
mod paint;
mod table;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Il più piccolo rettangolo che contiene entrambi.
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y }
    }

    /// Parte in comune, anche senza area se si toccano appena.
    pub fn touch(&self, o: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let r = Rect { x, y, w: self.right().min(o.right()) - x, h: self.bottom().min(o.bottom()) - y };
        (r.w >= 0.0 && r.h >= 0.0).then_some(r)
    }

    /// Parte in comune, se c'è.
    fn meet(&self, o: &Rect) -> Option<Rect> {
        self.touch(o).filter(|r| r.w > 0.0 && r.h > 0.0)
    }

    /// Ristretto di `[alto, destra, basso, sinistra]`.
    pub fn inset(&self, e: [f32; 4]) -> Rect {
        Rect { x: self.x + e[3], y: self.y + e[0], w: (self.w - e[1] - e[3]).max(0.0), h: (self.h - e[0] - e[2]).max(0.0) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulletKind {
    Disc,
    Circle,
    Square,
    /// Triangolo di `<summary>`, chiuso e aperto; freccia dei menu a tendina.
    Right,
    Down,
}

/// Raggi degli angoli (alto sinistra, alto destra, basso destra, basso sinistra), orizzontale e
/// verticale.
pub type Radii = [(f32, f32); 4];

pub const SHARP: Radii = [(0.0, 0.0); 4];

/// Comando di disegno, in px della pagina (y = 0 in cima al documento).
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Rect { rect: Rect, color: Color },
    /// `y` è il bordo superiore dell'area del testo, `base` la distanza della linea di base.
    Text {
        x: f32,
        y: f32,
        w: f32,
        text: String,
        color: Color,
        size: f32,
        face: Rc<Face>,
        base: f32,
        underline: bool,
        strike: bool,
        /// Colore di sottolineatura e barratura.
        line: Color,
        /// Spazio in più dopo ogni carattere e, in aggiunta, dopo ogni spazio.
        gap: (f32, f32),
        /// Sfondo ritagliato sul testo (`background-clip: text`).
        fill: Option<Rc<(Rect, Paint)>>,
    },
    Bullet { x: f32, y: f32, size: f32, kind: BulletKind, color: Color },
    /// Immagine: riquadro visibile, dove cade l'immagine intera (`object-fit`), sorgente risolta e
    /// testo alternativo.
    Image { rect: Rect, at: Rect, radius: Radii, src: Option<String>, alt: String },
    /// Disegno SVG scritto nella pagina.
    Vector { rect: Rect, radius: Radii, svg: Rc<Svg> },
    /// Ritaglio (`overflow`): `Some` apre, `None` chiude l'ultimo aperto.
    Clip { rect: Option<(Rect, Radii)> },
    /// Riempimento con angoli arrotondati.
    Fill { rect: Rect, radius: Radii, paint: Paint },
    /// Bordo: larghezza, colore e tratto (0 pieno, 1 tratteggiato, 2 a punti, 3 doppio) di ogni lato.
    Border { rect: Rect, radius: Radii, width: [f32; 4], color: [Color; 4], dash: [u8; 4] },
    /// Ombra (`box-shadow`): rettangolo già spostato e allargato, sfocata di `blur` px. Fuori dal
    /// riquadro `cut`, o dentro se `inset`.
    Shadow { rect: Rect, radius: Radii, blur: f32, color: Color, inset: bool, cut: (Rect, Radii) },
    /// Gruppo trasformato, filtrato, trasparente o animato: `Some` apre, `None` chiude.
    Layer { spec: Option<Box<LayerSpec>> },
    /// Gruppo fisso o appiccicoso (indice in `Page::pins`).
    Pin { pin: Option<u32> },
    /// Contenuto di un riquadro che scorre (indice in `Page::scrollers`), già ritagliato.
    Scroll { id: Option<u32> },
    /// Il cursore di scrittura.
    Caret { rect: Rect, color: Color },
    /// Zona di un elemento, solo mentre si costruisce la pagina: finisce in `hits` e `boxes`.
    #[doc(hidden)]
    Hit { rect: Rect, node: NodeId, link: u32, live: bool },
}

/// Animazione di opacità e spostamento, calcolata nel disegno senza rifare il layout.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimSpec {
    pub dur: f32,
    pub delay: f32,
    pub iter: f32,
    pub alternate: bool,
    pub ease: bool,
    /// 1 forwards, 2 backwards (come `Anim::fill`).
    pub fill: u8,
    /// Fotogrammi: posizione 0..1, opacità, spostamento in px.
    pub frames: Vec<(f32, f32, f32, f32)>,
    /// Opacità e spostamento del box fuori dall'animazione (il layout non li applica).
    pub base: (f32, f32, f32),
    /// Rotazione (gradi) e scala per fotogramma, vuoto se l'animazione non gira né scala;
    /// relative a `turn`, rotazione e scala proprie dell'elemento.
    pub spin: Vec<(f32, f32)>,
    pub turn: (f32, f32),
    /// Elemento di una transizione (`usize::MAX` per `@keyframes`).
    pub node: NodeId,
}

/// Gruppo disegnato a parte e poi composto sulla pagina.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec {
    /// Matrice 2×2 `[a, b, c, d]` attorno a `origin` (px della pagina).
    pub m: [f32; 4],
    pub origin: (f32, f32),
    pub opacity: f32,
    /// Fusione con ciò che sta sotto (indice in `css::style::BLENDS`).
    pub blend: u8,
    /// Dentro c'è chi si fonde: deve vedere solo questo gruppo.
    pub apart: bool,
    pub filter: Option<Filter>,
    /// Filtro `url(#…)`, in px della pagina.
    pub fx: Option<Rc<Fx>>,
    /// `clip-path`: forme in px della pagina.
    pub clip: Option<Rc<Vec<Node>>>,
    /// Area che contiene il disegno del gruppo prima della trasformazione.
    pub bounds: Rect,
    /// Maschera: strati dal più vicino (riquadro, disegno di cui conta l'alfa, unione con quelli
    /// sotto come in `Layers::op`).
    pub mask: Vec<(Rect, Paint, u8)>,
    pub anim: Option<AnimSpec>,
}

impl AnimSpec {
    /// Animazione `a` di un elemento con lo stile `s`, spostato da fermo di `shift` px; `size`: riquadro
    /// su cui valgono le percentuali.
    pub fn new(a: &Anim, s: &ComputedStyle, shift: (f32, f32), size: (f32, f32), node: NodeId) -> AnimSpec {
        AnimSpec {
            dur: a.dur, delay: a.delay, iter: a.iter, alternate: a.alternate, ease: a.ease, fill: a.fill,
            frames: a.frames.iter().map(|f| (f.t, f.opacity, f.translate.0.resolve(size.0), f.translate.1.resolve(size.1))).collect(),
            base: (s.opacity, shift.0, shift.1),
            // La matrice ferma resta nel gruppo: rotazioni e scale dei fotogrammi si sommano a quella.
            spin: if a.trans || a.frames.iter().any(|f| f.rot != 0.0 || f.sc != 1.0) { a.frames.iter().map(|f| (f.rot - s.rot, f.sc / s.sc.max(0.001))).collect() } else { Vec::new() },
            turn: (s.rot, s.sc),
            node: if a.trans { node } else { usize::MAX },
        }
    }

    /// Ms dopo l'inizio in cui l'animazione finisce (`INFINITY` se non finisce).
    pub fn end(&self) -> f32 {
        self.delay + self.dur * self.iter
    }

    /// Fotogramma (indice del successivo) e avanzamento al tempo `t`; `None` fuori dall'animazione.
    fn pos(&self, t: f32) -> Option<(usize, f32)> {
        let mut n = (t - self.delay) / self.dur;
        let mut p;
        if n < 0.0 {
            if self.fill & 2 == 0 {
                return None;
            }
            (n, p) = (0.0, 0.0);
        } else if n >= self.iter {
            if self.fill & 1 == 0 || !self.iter.is_finite() {
                return None;
            }
            // Resta sull'ultimo fotogramma: fine dell'ultima ripetizione.
            let f = self.iter - (self.iter as u64) as f32;
            (n, p) = if f == 0.0 { ((self.iter - 1.0).max(0.0), 1.0) } else { (self.iter, f) };
        } else {
            p = n - (n as u64) as f32;
        }
        if self.alternate && (n as u64) % 2 == 1 {
            p = 1.0 - p;
        }
        let f = &self.frames;
        let i = f.iter().position(|x| x.0 >= p).unwrap_or(f.len() - 1);
        let (a, b) = (f[i.saturating_sub(1)], f[i]);
        let mut k = if b.0 > a.0 { ((p - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
        if self.ease {
            k = k * k * (3.0 - 2.0 * k);
        }
        Some((i, k))
    }

    /// Opacità e spostamento al tempo `t` ms; `None` fuori dall'animazione (vale `base`).
    pub fn at(&self, t: f32) -> Option<(f32, f32, f32)> {
        let (i, k) = self.pos(t)?;
        let (a, b) = (self.frames[i.saturating_sub(1)], self.frames[i]);
        let l = |x: f32, y: f32| x + (y - x) * k;
        Some((l(a.1, b.1), l(a.2, b.2), l(a.3, b.3)))
    }

    /// Rotazione e scala al tempo `t` (`None` fuori dall'animazione o se non ce ne sono).
    pub fn spin_at(&self, t: f32) -> Option<(f32, f32)> {
        let (i, k) = self.pos(t).filter(|_| !self.spin.is_empty())?;
        let (a, b) = (self.spin[i.saturating_sub(1)], self.spin[i]);
        Some((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Color(Color),
    /// Sfumatura in px della pagina; mattonella e ripetizione (orizzontale, verticale) se non copre
    /// tutto il riquadro.
    Gradient(Gradient, Option<(Rect, (bool, bool))>),
    /// Immagine ripetuta (orizzontale, verticale) a partire dalla mattonella `tile`.
    Image { src: String, tile: Rect, repeat: (bool, bool) },
}

impl Item {
    /// Riquadro occupato dal disegno (`None` per i gruppi).
    pub fn bounds(&self) -> Option<Rect> {
        Some(match self {
            Item::Rect { rect, .. } | Item::Image { rect, .. } | Item::Fill { rect, .. } | Item::Border { rect, .. } | Item::Caret { rect, .. } => *rect,
            Item::Vector { rect, svg, .. } if svg.open => {
                let b = svg.extent((rect.w, rect.h));
                Rect { x: rect.x + b[0], y: rect.y + b[1], w: b[2] - b[0], h: b[3] - b[1] }
            }
            Item::Vector { rect, .. } => *rect,
            Item::Text { x, y, w, size, .. } => Rect { x: *x, y: *y, w: *w, h: size * 1.3 },
            Item::Bullet { x, y, size, .. } => Rect { x: *x, y: *y, w: *size, h: *size },
            Item::Shadow { rect, blur, .. } => rect.inset([-blur, -blur, -blur, -blur]),
            _ => return None,
        })
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        let m = |r: &mut Rect| {
            r.x += dx;
            r.y += dy;
        };
        let paint = |p: &mut Paint| match p {
            Paint::Color(_) => {}
            Paint::Gradient(g, tile) => {
                (g.m[4], g.m[5]) = (g.m[4] + dx, g.m[5] + dy);
                if let Some((t, _)) = tile {
                    (t.x, t.y) = (t.x + dx, t.y + dy);
                }
            }
            Paint::Image { tile, .. } => {
                tile.x += dx;
                tile.y += dy;
            }
        };
        match self {
            Item::Rect { rect, .. } | Item::Border { rect, .. } | Item::Clip { rect: Some((rect, _)) } | Item::Hit { rect, .. } | Item::Vector { rect, .. } | Item::Caret { rect, .. } => m(rect),
            Item::Image { rect, at, .. } => {
                m(rect);
                m(at);
            }
            Item::Shadow { rect, cut, .. } => {
                m(rect);
                m(&mut cut.0);
            }
            Item::Fill { rect, paint: p, .. } => {
                m(rect);
                paint(p);
            }
            Item::Text { x, y, fill, .. } => {
                *x += dx;
                *y += dy;
                if let Some(f) = fill {
                    let f = Rc::make_mut(f);
                    m(&mut f.0);
                    paint(&mut f.1);
                }
            }
            Item::Bullet { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::Layer { spec: Some(l) } => {
                m(&mut l.bounds);
                l.origin = (l.origin.0 + dx, l.origin.1 + dy);
                if let Some(c) = &mut l.clip {
                    crate::svg::shift(Rc::<Vec<Node>>::make_mut(c), &[1.0, 0.0, 0.0, 1.0, dx, dy]);
                }
                if let Some(f) = &mut l.fx {
                    let f = Rc::make_mut(f);
                    (f.m[4], f.m[5]) = (f.m[4] + dx, f.m[5] + dy);
                }
            }
            Item::Clip { rect: None } | Item::Layer { spec: None } | Item::Pin { .. } | Item::Scroll { .. } => {}
        }
    }
}

/// Dove si trova un disegno o una zona: catena di gruppi, dal più interno (`up` = quello fuori).
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub up: u32,
    pub how: How,
}

#[derive(Debug, Clone, PartialEq)]
pub enum How {
    Page,
    Clip(Rect),
    Pin(u32),
    Scroll(u32),
    /// Matrice attorno a un punto, poi uno spostamento.
    Turn([f32; 4], (f32, f32), (f32, f32)),
}

/// Zona di un elemento, in ordine di disegno: l'ultima che contiene il punto sta sopra.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rect: Rect,
    pub node: NodeId,
    /// Collegamento che la contiene (indice da 1 in `Page::hrefs`), 0 = nessuno.
    pub link: u32,
    pub place: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub href: String,
    pub place: u32,
}

/// Riquadro che scorre da solo (`overflow: auto` o `scroll`).
#[derive(Debug, Clone, PartialEq)]
pub struct Scroller {
    pub node: NodeId,
    /// Parte visibile e dimensioni del contenuto.
    pub rect: Rect,
    pub content: (f32, f32),
    /// Assi che si muovono col puntatore (orizzontale, verticale); `overflow: hidden` solo da script.
    pub axes: (bool, bool),
    /// Con le barre (la pagina può nasconderle).
    pub bars: bool,
    pub place: u32,
}

impl Scroller {
    /// Scorrimento massimo.
    pub fn max(&self) -> (f32, f32) {
        ((self.content.0 - self.rect.w).max(0.0), (self.content.1 - self.rect.h).max(0.0))
    }
}

/// Box `position: fixed` o `sticky`: si sposta con lo scorrimento.
#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub fixed: bool,
    /// Bordo alto nella pagina e altezza.
    pub top: f32,
    pub h: f32,
    /// Distanze da tenere dal bordo alto e da quello basso (`top`, `bottom`).
    pub stick: (Option<f32>, Option<f32>),
    /// Limiti del bordo alto dentro il contenitore.
    pub range: (f32, f32),
    /// Riquadro che scorre a cui si appiccica (`None` = la pagina).
    pub scroller: Option<u32>,
}

/// Scorrimento con cui si guarda la pagina: della pagina, dei riquadri (per nodo), altezza visibile.
#[derive(Debug, Clone, Copy, Default)]
pub struct View<'a> {
    pub scroll: f32,
    pub inner: &'a [(NodeId, f32, f32)],
    pub height: f32,
    /// Il cursore di scrittura lampeggia: adesso è spento.
    pub off: bool,
}

/// Il testo di un campo in cui si scrive: dove cade ogni carattere.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub node: NodeId,
    /// Righe: primo carattere (UTF-16), testo, angolo in alto a sinistra.
    pub lines: Vec<(u32, String, f32, f32)>,
    /// Altezza di una riga e delle lettere.
    pub lh: f32,
    pub h: f32,
    face: Rc<Face>,
    size: f32,
    gap: (f32, f32),
}

/// Byte a cui comincia il carattere UTF-16 `k` di un testo.
pub fn byte(t: &str, mut k: u32) -> usize {
    for (i, c) in t.char_indices() {
        if k == 0 {
            return i;
        }
        k = k.saturating_sub(c.len_utf16() as u32);
    }
    t.len()
}

impl Edit {
    fn to(&self, t: &str) -> f32 {
        self.face.width(t, self.size, self.gap)
    }
    /// Riga in cui sta il carattere `k`.
    pub fn line(&self, k: u32) -> usize {
        self.lines.iter().rposition(|l| l.0 <= k).unwrap_or(0)
    }
    /// Posto del cursore prima del carattere `k` (angolo in alto a sinistra).
    pub fn place(&self, k: u32) -> (f32, f32) {
        let l = &self.lines[self.line(k)];
        (l.2 + self.to(&l.1[..byte(&l.1, k - l.0)]), l.3)
    }
    /// Il posto fra due caratteri più vicino a un punto.
    pub fn at(&self, x: f32, y: f32) -> u32 {
        let i = self.lines.iter().rposition(|l| l.3 <= y).unwrap_or(0);
        let (from, t, left, _) = &self.lines[i];
        let mut ends: Vec<usize> = t.char_indices().map(|c| c.0).chain([t.len()]).collect();
        // in fondo a una riga spezzata il cursore sta prima dell'ultimo spazio: dopo, sarebbe sulla riga sotto
        if self.lines.get(i + 1).is_some_and(|l| l.0 == from + units(t)) && ends.len() > 1 {
            ends.pop();
        }
        let k = ends.partition_point(|e| self.to(&t[..*e]) <= x - left);
        let (a, b) = (ends[k.saturating_sub(1)], ends[k.min(ends.len() - 1)]);
        let near = if x - left - self.to(&t[..a]) > self.to(&t[..b]) - (x - left) { b } else { a };
        from + units(&t[..near])
    }
}

/// Lunghezza di un testo in caratteri UTF-16.
pub fn units(t: &str) -> u32 {
    t.chars().map(|c| c.len_utf16() as u32).sum()
}

impl View<'_> {
    /// Scorrimento del riquadro `s`.
    pub fn of(&self, s: &Scroller) -> (f32, f32) {
        let m = s.max();
        self.inner.iter().find(|i| i.0 == s.node).map_or((0.0, 0.0), |i| (i.1.clamp(0.0, m.0), i.2.clamp(0.0, m.1)))
    }
}

/// Pagina impaginata: comandi di disegno, zone, dimensioni del documento.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub items: Vec<Item>,
    pub links: Vec<Link>,
    pub hits: Vec<Hit>,
    pub hrefs: Vec<String>,
    /// Riquadro di ogni elemento (bordo compreso), ordinati per nodo.
    pub boxes: Vec<(NodeId, Rect, u32)>,
    pub places: Vec<Place>,
    pub scrollers: Vec<Scroller>,
    pub pins: Vec<Pin>,
    pub width: f32,
    pub height: f32,
    pub background: Color,
    /// Ancore della pagina: id (o `name` dei link) e posizione verticale.
    pub anchors: Vec<(String, f32)>,
    /// I campi in cui si scrive; `caret`: uno ha il cursore.
    pub edits: Vec<Edit>,
    pub caret: bool,
    /// Misure di colonne e righe di ogni griglia.
    pub tracks: BTreeMap<NodeId, [Vec<f32>; 2]>,
}

impl Page {
    fn anims(&self) -> impl Iterator<Item = &AnimSpec> {
        self.items.iter().filter_map(|i| match i {
            Item::Layer { spec: Some(l) } => l.anim.as_ref(),
            _ => None,
        })
    }

    /// Transizioni CSS: dove un elemento ha cambiato opacità o trasformazione rispetto a `old`
    /// (com'era disegnato al tempo `now`), la sua transizione parte dal valore vecchio.
    pub fn carry_transitions(&mut self, old: &Page, now: f32) {
        let was: Vec<(NodeId, [f32; 5])> = old.anims().filter(|a| a.node != usize::MAX).map(|a| {
            let (o, x, y) = a.at(now).unwrap_or(a.base);
            let (r, k) = a.spin_at(now).unwrap_or((0.0, 1.0));
            (a.node, [o, x, y, a.turn.0 + r, a.turn.1 * k])
        }).collect();
        if was.is_empty() {
            return;
        }
        for i in &mut self.items {
            let Item::Layer { spec: Some(l) } = i else { continue };
            let Some(a) = l.anim.as_mut() else { continue };
            let Some((_, v)) = was.iter().find(|w| w.0 == a.node) else { continue };
            let now = [a.base.0, a.base.1, a.base.2, a.turn.0, a.turn.1];
            if v.iter().zip(now).all(|(p, q)| (p - q).abs() < 0.01) {
                continue;
            }
            a.frames[0] = (0.0, v[0], v[1], v[2]);
            if let Some(f) = a.spin.first_mut() {
                *f = (v[3] - a.turn.0, v[4] / a.turn.1.max(0.001));
            }
        }
    }

    /// Ms dopo il caricamento in cui finiscono le animazioni (`None` se non ce ne sono).
    pub fn anim_end(&self) -> Option<f32> {
        self.anims().map(|a| a.end()).reduce(f32::max)
    }

    /// Spostamento del gruppo `pin` con la pagina guardata da `v`.
    pub fn pin_dy(&self, pin: u32, v: &View) -> f32 {
        let p = &self.pins[pin as usize];
        if p.fixed {
            return v.scroll;
        }
        // Finestra da cui si guarda: la pagina o il riquadro che scorre.
        let (top, h) = match p.scroller.map(|s| &self.scrollers[s as usize]) {
            Some(s) => (s.rect.y + v.of(s).1, s.rect.h),
            None => (v.scroll, v.height),
        };
        let mut y = p.top;
        if let (Some(b), true) = (p.stick.1, h > 0.0) {
            y = y.min(top + h - b - p.h).max(p.range.0);
        }
        if let Some(t) = p.stick.0 {
            y = y.max(top + t).min(p.range.1.max(p.top));
        }
        y - p.top
    }

    /// Il punto della pagina `(x, y)` nelle coordinate di ogni gruppo (`None` = fuori dal ritaglio).
    fn points(&self, x: f32, y: f32, v: &View) -> Vec<Option<(f32, f32)>> {
        let mut out: Vec<Option<(f32, f32)>> = Vec::with_capacity(self.places.len());
        for p in &self.places {
            let up = if matches!(p.how, How::Page) { Some((x, y)) } else { out[p.up as usize] };
            out.push(up.and_then(|(x, y)| match &p.how {
                How::Page => Some((x, y)),
                How::Clip(r) => r.contains(x, y).then_some((x, y)),
                How::Pin(i) => Some((x, y - self.pin_dy(*i, v))),
                How::Scroll(i) => {
                    let s = &self.scrollers[*i as usize];
                    let (sx, sy) = v.of(s);
                    s.rect.contains(x, y).then_some((x + sx, y + sy))
                }
                How::Turn(m, o, d) => {
                    // All'indietro: prima lo spostamento, poi la matrice inversa.
                    let (u, w) = (x - d.0 - o.0, y - d.1 - o.1);
                    let det = m[0] * m[3] - m[1] * m[2];
                    (det.abs() > 1e-6).then(|| (o.0 + (m[3] * u - m[2] * w) / det, o.1 + (m[0] * w - m[1] * u) / det))
                }
            }));
        }
        out
    }

    /// Spostamento sullo schermo di ciò che sta in `place` (matrici escluse).
    pub fn shift(&self, mut place: u32, v: &View) -> (f32, f32) {
        let mut d = (0.0, 0.0);
        while let Some(p) = self.places.get(place as usize) {
            match p.how {
                How::Page => break,
                How::Pin(i) => d.1 += self.pin_dy(i, v),
                How::Scroll(i) => {
                    let (sx, sy) = v.of(&self.scrollers[i as usize]);
                    d = (d.0 - sx, d.1 - sy);
                }
                How::Turn(_, _, t) => d = (d.0 + t.0, d.1 + t.1),
                How::Clip(_) => {}
            }
            place = p.up;
        }
        d
    }

    /// Il testo di un campo, e di quanto è spostato sulla pagina.
    pub fn edit(&self, n: NodeId, v: &View) -> Option<(&Edit, (f32, f32))> {
        let e = self.edits.iter().find(|e| e.node == n)?;
        let i = self.boxes.binary_search_by_key(&n, |b| b.0).ok()?;
        let d = self.shift(self.boxes[i].2, v);
        let own = self.scrollers.iter().find(|s| s.node == n).map_or((0.0, 0.0), |s| v.of(s));
        Some((e, (d.0 - own.0, d.1 - own.1)))
    }

    /// Zona più in alto sotto il punto (coordinate della pagina, scorrimento già sommato).
    pub fn hit(&self, x: f32, y: f32, v: &View) -> Option<&Hit> {
        let pts = self.points(x, y, v);
        self.hits.iter().rev().find(|h| pts[h.place as usize].is_some_and(|(x, y)| h.rect.contains(x, y)))
    }

    /// Tutti gli elementi sotto il punto, dal più in alto.
    pub fn all_at(&self, x: f32, y: f32, v: &View) -> Vec<NodeId> {
        let pts = self.points(x, y, v);
        let mut out = Vec::new();
        for h in self.hits.iter().rev().filter(|h| pts[h.place as usize].is_some_and(|(x, y)| h.rect.contains(x, y))) {
            if !out.contains(&h.node) {
                out.push(h.node);
            }
        }
        out
    }

    /// Riquadro che scorre più interno sotto il punto che può ancora muoversi di `(dx, dy)`.
    pub fn scroller_at(&self, x: f32, y: f32, v: &View, dx: f32, dy: f32) -> Option<&Scroller> {
        let pts = self.points(x, y, v);
        self.scrollers.iter().rev().find(|s| {
            let ((sx, sy), m) = (v.of(s), s.max());
            let moves = |a: bool, d: f32, s: f32, m: f32| a && ((d > 0.0 && s < m - 0.5) || (d < 0.0 && s > 0.5));
            (moves(s.axes.0, dx, sx, m.0) || moves(s.axes.1, dy, sy, m.1)) && pts[s.place as usize].is_some_and(|(x, y)| s.rect.contains(x, y))
        })
    }

    /// Collegamento sotto il punto (coordinate della pagina).
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        self.link_in(x, y, &View::default())
    }

    /// Come `link_at`, guardando la pagina da `v`.
    pub fn link_in(&self, x: f32, y: f32, v: &View) -> Option<&str> {
        let h = self.hit(x, y, v)?;
        self.hrefs.get((h.link as usize).wrapping_sub(1)).map(|s| s.as_str())
    }

    /// Riquadro (bordo) dell'elemento nella pagina, come appare con lo scorrimento `v`.
    pub fn box_of(&self, n: NodeId, v: &View) -> Option<Rect> {
        self.seen_of(n, None, v).map(|r| r.0)
    }

    /// Come `box_of`, con la parte che resta dentro i riquadri che ritagliano, fino a quello di `root`.
    pub fn seen_of(&self, n: NodeId, root: Option<NodeId>, v: &View) -> Option<(Rect, Option<Rect>)> {
        let at = |n: NodeId| self.boxes.binary_search_by_key(&n, |b| b.0).ok().map(|i| self.boxes[i]);
        let (_, mut r, mut place) = at(n)?;
        let (mut c, mut cuts, end) = (Some(r), true, root.and_then(at).map(|b| b.2));
        while let Some(p) = self.places.get(place as usize) {
            cuts &= Some(place) != end;
            let mut all = |f: &dyn Fn(&mut Rect)| {
                f(&mut r);
                c.iter_mut().for_each(f);
            };
            match &p.how {
                How::Page => break,
                How::Clip(b) if cuts => c = c.and_then(|c| c.touch(b)),
                How::Clip(_) => {}
                How::Pin(i) => all(&|r| r.y += self.pin_dy(*i, v)),
                How::Scroll(i) => {
                    let (sx, sy) = v.of(&self.scrollers[*i as usize]);
                    all(&|r| (r.x, r.y) = (r.x - sx, r.y - sy));
                }
                How::Turn(m, o, d) => all(&|r| {
                    *r = paint::turn(r, m, *o);
                    (r.x, r.y) = (r.x + d.0, r.y + d.1);
                }),
            }
            place = p.up;
        }
        Some((r, c))
    }

    /// Posizione verticale dell'ancora `frag` (frammento dell'URL, percent-decodificato).
    pub fn anchor_y(&self, frag: &str) -> Option<f32> {
        let dec = String::from_utf8_lossy(&crate::url::percent_decode(frag)).into_owned();
        if dec.is_empty() || dec.eq_ignore_ascii_case("top") {
            return Some(0.0);
        }
        self.anchors.iter().find(|(id, _)| *id == dec).map(|(_, y)| *y)
    }

    /// Testo visibile in ordine di disegno (utile nei test e per la ricerca nella pagina).
    pub fn text(&self) -> String {
        let mut s = String::new();
        for it in &self.items {
            if let Item::Text { text, .. } = it {
                if !s.is_empty() {
                    s.push(' ');
                }
                s.push_str(text);
            }
        }
        s
    }
}

/// Chi usa il motore gli dà i caratteri di sistema, e quindi la misura del testo.
pub trait TextMeasure {
    fn families(&self) -> &'static [crate::font::Family] {
        &[]
    }
}

/// Nessun carattere: ogni lettera è larga 0,5 em (0,6 monospazio), +5% in grassetto. Per le prove.
pub struct ApproxMeasure;

impl TextMeasure for ApproxMeasure {}

/// Indirizzo completo di una risorsa: è anche la chiave di `ImageCache`.
pub fn resolve(base: Option<&Url>, href: &str) -> String {
    let href = href.trim();
    match base.filter(|_| !href.starts_with("data:")) {
        Some(b) => b.join(href).map_or_else(|_| href.into(), |u| alloc::string::ToString::to_string(&u)),
        None => href.into(),
    }
}

/// Tutto quello che serve per impaginare.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub doc: &'a Document,
    pub styles: &'a Styles,
    pub measure: &'a dyn TextMeasure,
    pub base: Option<&'a Url>,
    pub images: &'a ImageCache,
    pub viewport: (f32, f32),
    /// Il campo in cui si sta scrivendo.
    pub focus: Option<NodeId>,
}

impl Input<'_> {
    /// Caratteri che scrivono un testo con lo stile `s`.
    pub fn face(&self, s: &ComputedStyle) -> Rc<Face> {
        self.images.fonts.face(self.measure, crate::font::Want::of(s))
    }
}

/// Impagina il documento alla larghezza della finestra (px CSS). Con `sizes` riceve anche le
/// dimensioni interne dei contenitori interrogati da `@container`.
pub fn layout_document(i: Input, sizes: Option<&mut alloc::collections::BTreeMap<NodeId, (f32, f32)>>) -> Page {
    let mut l = flow::Layout::new(i);
    let root = l.root();
    let mut page = paint::paint(&mut l, root);
    if let Some(s) = sizes {
        for (n, r, _) in &page.boxes {
            let Some(st) = i.styles.get(*n).filter(|s| s.container > 0) else { continue };
            let e = [0, 1, 2, 3].map(|k| st.border(k) + st.padding[k].resolve(r.w));
            let c = r.inset(e);
            s.insert(*n, (c.w, c.h));
        }
    }
    page.width = page.width.max(i.viewport.0);
    page.height = page.height.max(i.viewport.1);
    page
}

/// Lunghezza della linea di una sfumatura e direzione, per il layout degli sfondi.
fn direction(angle: f32) -> (f32, f32) {
    (sin(angle.to_radians()), -cos(angle.to_radians()))
}
