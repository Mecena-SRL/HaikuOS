//! Layout (CSS 2.1 flusso normale + Flexbox 1, semplificati) e display list da disegnare.
//!
//! Implementati: blocchi con larghezza/altezza, min/max, `box-sizing`, margini `auto` (centratura),
//! margini verticali che collassano tra fratelli; contesto inline con interruzione di riga,
//! `white-space`, `text-align` (anche `justify`), `text-indent`, `text-transform`, decorazioni
//! propagate, sfondi degli elementi inline; `inline-block` con larghezza adattata al contenuto;
//! liste con marcatori; tabelle con colonne da min/max-content e `colspan`; flexbox (direzione,
//! wrap, grow/shrink, basis, justify-content, align-items/self, gap, order); immagini e controlli
//! di form come segnaposto; `position: relative`; `visibility: hidden`.
//!
//! Non implementati (vedi `docs/browser-roadmap.md`): float (in flusso normale), posizionamento
//! assoluto/fisso (in flusso normale), collasso dei margini genitore/figlio, grid (vera, `layout/grid.rs`),
//! baseline tipografica vera, `overflow` con ritaglio, `z-index`.

use crate::css::cascade::{
    Align, ComputedStyle, Display, FlexDirection, Gradient, Justify, ListStyle, Position, Size, Styles, TextAlign,
    TextTransform, WhiteSpace,
};
use crate::css::values::{Color, Lp};
use crate::dom::{Document, NodeData, NodeId};
use crate::image::ImageCache;
use crate::url::Url;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulletKind {
    Disc,
    Circle,
    Square,
}

/// Comando di disegno, in px della pagina (y = 0 in cima al documento).
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Rect { rect: Rect, color: Color },
    /// `y` è il bordo superiore della riga di testo alta `size`.
    Text {
        x: f32,
        y: f32,
        w: f32,
        text: String,
        color: Color,
        size: f32,
        bold: bool,
        italic: bool,
        mono: bool,
        underline: bool,
        strike: bool,
        /// Carattere web (indice da 1 in `ImageCache::fonts`), 0 = di sistema.
        font: u8,
    },
    Bullet { x: f32, y: f32, size: f32, kind: BulletKind, color: Color },
    /// Immagine non decodificata: rettangolo, sorgente risolta e testo alternativo.
    Image { rect: Rect, src: Option<String>, alt: String },
    /// Ritaglio (`overflow` diverso da visible): `Some` apre, `None` chiude l'ultimo aperto.
    Clip { rect: Option<Rect> },
    /// Riempimento con angoli arrotondati (`radius` px), sfumatura o immagine di sfondo.
    Fill { rect: Rect, radius: f32, paint: Paint },
    /// Bordo arrotondato largo `width`; `side` 0 = tutto, 1-4 = solo lo spicchio alto, destro,
    /// basso o sinistro (lati di colore diverso, come le rotelline di caricamento).
    Ring { rect: Rect, radius: f32, width: f32, color: Color, side: u8 },
    /// Ombra (`box-shadow`): rettangolo già spostato e allargato, sfocata di `blur` px.
    Shadow { rect: Rect, radius: f32, blur: f32, color: Color },
    /// Animazione CSS: `Some` apre il gruppo animato, `None` lo chiude (come `Clip`).
    Anim { spec: Option<alloc::boxed::Box<AnimSpec>> },
    /// Livello trasformato o filtrato: `Some` apre, `None` chiude.
    Layer { spec: Option<alloc::boxed::Box<LayerSpec>> },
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

/// Gruppo disegnato a parte e poi trasformato (`transform` non solo spostamento, `filter`).
#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec {
    /// Matrice 2×2 `[a, b, c, d]` attorno a `origin` (px della pagina).
    pub m: [f32; 4],
    pub origin: (f32, f32),
    pub filter: Option<crate::css::cascade::Filter>,
    /// Area che contiene il disegno del gruppo prima della trasformazione.
    pub bounds: Rect,
    /// Rotazione e scala prese dall'animazione che contiene il gruppo.
    pub anim: bool,
}

impl AnimSpec {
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
    Gradient(Gradient),
    /// `background-image`: sorgente risolta, `size` come in `ComputedStyle::background_size`,
    /// `wh` in px (-1 = auto), `pos` frazioni più `off` px, `repeat`.
    Image { src: String, size: u8, wh: (f32, f32), pos: (f32, f32), off: (f32, f32), repeat: bool },
}

impl Item {
    fn rect(&self) -> Option<Rect> {
        match self {
            Item::Rect { rect, .. } | Item::Image { rect, .. } | Item::Fill { rect, .. } | Item::Ring { rect, .. } | Item::Shadow { rect, .. } => Some(*rect),
            _ => None,
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Item::Rect { rect, .. } | Item::Image { rect, .. } | Item::Fill { rect, .. } | Item::Ring { rect, .. } | Item::Shadow { rect, .. } | Item::Clip { rect: Some(rect) } => {
                rect.x += dx;
                rect.y += dy;
            }
            Item::Text { x, y, .. } | Item::Bullet { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Item::Layer { spec: Some(l) } => {
                l.bounds.x += dx;
                l.bounds.y += dy;
                l.origin.0 += dx;
                l.origin.1 += dy;
            }
            Item::Clip { rect: None } | Item::Anim { .. } | Item::Layer { spec: None } => {}
        }
    }

    /// `opacity`: moltiplica l'alfa di ogni colore.
    pub fn fade(&mut self, f: f32) {
        let m = |c: &mut Color| c.a = (c.a as f32 * f + 0.5) as u8;
        match self {
            Item::Rect { color, .. } | Item::Text { color, .. } | Item::Bullet { color, .. } | Item::Ring { color, .. } | Item::Shadow { color, .. } | Item::Fill { paint: Paint::Color(color), .. } => m(color),
            Item::Fill { paint: Paint::Gradient(g), .. } => g.stops.iter_mut().for_each(|(_, c)| m(c)),
            _ => {}
        }
    }

    fn right(&self) -> f32 {
        match self {
            Item::Text { x, w, .. } => x + w,
            Item::Bullet { x, size, .. } => x + size,
            _ => self.rect().map_or(0.0, |r| r.x + r.w),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub href: String,
}

/// Pagina impaginata: display list, zone dei collegamenti, dimensioni del documento.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub items: Vec<Item>,
    pub links: Vec<Link>,
    pub width: f32,
    pub height: f32,
    pub background: Color,
    /// Ancore della pagina: id (o `name` dei link) e posizione verticale.
    pub anchors: Vec<(String, f32)>,
    /// Box `position: fixed` e `sticky`, tolti dal flusso dei disegni: si spostano con lo
    /// scorrimento (`Pin::dy`) e si disegnano sopra il resto.
    pub pins: Vec<Pin>,
}

impl Page {
    /// Transizioni CSS: dove un elemento ha cambiato opacità o trasformazione rispetto a `old`
    /// (com'era disegnato al tempo `now`), la sua transizione parte dal valore vecchio.
    pub fn carry_transitions(&mut self, old: &Page, now: f32) {
        let specs = |p: &Page| p.items.iter().chain(p.pins.iter().flat_map(|p| p.items.iter())).filter_map(|i| match i {
            Item::Anim { spec: Some(a) } if a.node != usize::MAX => Some(a.clone()),
            _ => None,
        }).collect::<Vec<_>>();
        let was: Vec<(NodeId, [f32; 5])> = specs(old).into_iter().map(|a| {
            let (o, x, y) = a.at(now).unwrap_or(a.base);
            let (r, k) = a.spin_at(now).unwrap_or((0.0, 1.0));
            (a.node, [o, x, y, a.turn.0 + r, a.turn.1 * k])
        }).collect();
        if was.is_empty() {
            return;
        }
        let items = self.items.iter_mut().chain(self.pins.iter_mut().flat_map(|p| p.items.iter_mut()));
        for i in items {
            let Item::Anim { spec: Some(a) } = i else { continue };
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
        self.items.iter().chain(self.pins.iter().flat_map(|p| p.items.iter())).filter_map(|i| match i {
            Item::Anim { spec: Some(a) } => Some(a.end()),
            _ => None,
        }).reduce(f32::max)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub items: Vec<Item>,
    pub links: Vec<Link>,
    /// Bordo alto nella pagina, altezza, distanza `top` da tenere e limite del contenitore
    /// (y massima del bordo alto, `NAN` finché il contenitore non è chiuso).
    pub top: f32,
    pub h: f32,
    pub stick: f32,
    pub until: f32,
    pub fixed: bool,
    parent: Option<NodeId>,
}

impl Pin {
    /// Spostamento da aggiungere ai disegni con la pagina scorsa di `scroll`.
    pub fn dy(&self, scroll: f32) -> f32 {
        if self.fixed {
            return scroll;
        }
        let lim = if self.until.is_nan() { f32::MAX } else { self.until };
        (scroll + self.stick).min(lim).max(self.top) - self.top
    }
}

impl Page {
    /// Collegamento sotto il punto (coordinate della pagina).
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        self.link_at_scrolled(x, y, 0.0)
    }

    /// Come `link_at`, con i box fissi e appiccicosi spostati per lo scorrimento `scroll`.
    pub fn link_at_scrolled(&self, x: f32, y: f32, scroll: f32) -> Option<&str> {
        let pin = self.pins.iter().rev().find_map(|p| {
            let d = p.dy(scroll);
            p.links.iter().rev().find(|l| l.rect.contains(x, y - d))
        });
        pin.or_else(|| self.links.iter().rev().find(|l| l.rect.contains(x, y))).map(|l| l.href.as_str())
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
        for it in self.items.iter().chain(self.pins.iter().flat_map(|p| &p.items)) {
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

/// Misura del testo: la fornisce il backend grafico (font vettoriale); [`ApproxMeasure`] per i test.
pub trait TextMeasure {
    fn width(&self, text: &str, size: f32, bold: bool, mono: bool) -> f32;
    /// Larghezza con un carattere web (byte sfnt); di base come il carattere di sistema.
    fn width_in(&self, _font: &[u8], text: &str, size: f32, bold: bool) -> f32 {
        self.width(text, size, bold, false)
    }
}

/// Larghezza media: 0,5 em per carattere (0,6 monospazio), +5% in grassetto.
pub struct ApproxMeasure;

impl TextMeasure for ApproxMeasure {
    fn width(&self, text: &str, size: f32, bold: bool, mono: bool) -> f32 {
        let per = if mono { 0.6 } else { 0.5 };
        let w = text.chars().count() as f32 * size * per;
        if bold {
            w * 1.05
        } else {
            w
        }
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Opts {
    /// Larghezza del bordo imposta (celle, elementi flex).
    width: Option<f32>,
    /// Altezza del bordo imposta (stretch).
    height: Option<f32>,
    /// Adatta la larghezza al contenuto (inline-block).
    shrink: bool,
}

#[derive(Clone)]
struct TextStyle {
    color: Color,
    size: f32,
    bold: bool,
    italic: bool,
    mono: bool,
    underline: bool,
    strike: bool,
    line_h: f32,
    bg: Option<Color>,
    link: Option<String>,
    hidden: bool,
    letter_spacing: f32,
    /// Carattere web (indice da 1 in `ImageCache::fonts`), 0 = di sistema.
    font: u8,
}

enum AtomKind {
    Word(String),
    /// Spazio (n caratteri; 1 se collassabile).
    Space,
    Break,
    /// Spazio orizzontale; con un id porta un'ancora (`<a id>` in linea).
    Gap(Option<String>),
    Boxed(Vec<Item>, Vec<Link>, f32),
}

/// Float già posizionato (coordinate assolute del contesto di formattazione a blocco).
#[derive(Clone, Copy)]
struct FloatBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    right: bool,
}

/// Box assoluto/fisso in attesa del suo blocco contenitore, con la posizione statica.
#[derive(Clone, Copy)]
struct AbsPending {
    node: NodeId,
    sx: f32,
    sy: f32,
    /// Posizione nei disegni quando il box era nel flusso (ordine dell'albero).
    at: usize,
}

struct Atom {
    kind: AtomKind,
    w: f32,
    ts: TextStyle,
}

mod grid;

pub struct Layout<'a> {
    doc: &'a Document,
    styles: &'a Styles,
    measure: &'a dyn TextMeasure,
    base: Option<&'a Url>,
    images: Option<&'a ImageCache>,
    vh: f32,
    items: Vec<Item>,
    links: Vec<Link>,
    /// Misura del contenuto: allineamento forzato a sinistra.
    measuring: bool,
    /// Larghezza del bordo dell'ultimo `block_box` (per gli inline-block).
    last_border_w: f32,
    /// Float del contesto di formattazione a blocco corrente.
    floats: Vec<FloatBox>,
    /// Box assoluti in attesa dell'antenato posizionato.
    abs: Vec<AbsPending>,
    /// Ancore (id, y) per la navigazione con `#frammento`.
    anchors: Vec<(String, f32)>,
    /// Il prossimo `content` apre un nuovo contesto di formattazione (niente collasso col figlio).
    bfc_flag: bool,
    /// Box assoluti con `z-index` esplicito, già disegnati: (z, ordine, elementi).
    zlayers: Vec<(i32, usize, Vec<Item>)>,
    pins: Vec<Pin>,
    /// Profondità di `buffered`: i box con z-index dentro un buffer restano dove sono.
    buf_depth: u32,
}

/// Impagina il documento alla larghezza `viewport_w` (px CSS).
pub fn layout_document(
    doc: &Document,
    styles: &Styles,
    measure: &dyn TextMeasure,
    base: Option<&Url>,
    viewport_w: f32,
    viewport_h: f32,
) -> Page {
    layout_document_with_images(doc, styles, measure, base, None, viewport_w, viewport_h)
}

/// Come [`layout_document`], con le immagini già decodificate (dimensioni intrinseche).
pub fn layout_document_with_images(
    doc: &Document,
    styles: &Styles,
    measure: &dyn TextMeasure,
    base: Option<&Url>,
    images: Option<&ImageCache>,
    viewport_w: f32,
    viewport_h: f32,
) -> Page {
    let mut l = Layout { doc, styles, measure, base, images, vh: viewport_h, items: Vec::new(), links: Vec::new(), measuring: false, last_border_w: 0.0, floats: Vec::new(), abs: Vec::new(), anchors: Vec::new(), bfc_flag: false, zlayers: Vec::new(), pins: Vec::new(), buf_depth: 0 };
    let mut height = 0.0;
    let mut background = Color::WHITE;
    if let Some(html) = doc.children(Document::ROOT).iter().copied().find(|&n| doc.element(n).is_some()) {
        if let Some(st) = styles.get(html) {
            // Lo sfondo di html (o, se trasparente, di body) copre tutta la tela (CSS 2.1 §14.2).
            let body_bg = doc.find("body").and_then(|b| styles.get(b)).map(|s| s.background_color);
            let bg = if !st.background_color.is_transparent() { Some(st.background_color) } else { body_bg };
            if let Some(c) = bg.filter(|c| !c.is_transparent()) {
                background = c;
            }
            if st.display != Display::None {
                let mt = l.margin(st, 0, viewport_w);
                let mb = l.margin(st, 2, viewport_w);
                let h = l.block_box(html, 0.0, viewport_w, mt, Opts::default(), true);
                height = mt + h + mb;
                // Assoluti senza antenato posizionato e fissi: blocco contenitore iniziale.
                let icb = Rect { x: 0.0, y: 0.0, w: viewport_w, h: viewport_h };
                let pending = core::mem::take(&mut l.abs);
                for a in pending {
                    l.layout_abs(a, icb);
                }
                let bottom = l.items.iter().filter_map(|i| match i {
                    Item::Text { y, size, .. } => Some(y + size * 1.3),
                    Item::Bullet { y, size, .. } => Some(y + size),
                    Item::Shadow { .. } | Item::Anim { .. } => None,
                    _ => i.rect().map(|r| r.y + r.h),
                }).fold(0.0f32, f32::max);
                height = height.max(bottom);
            }
        }
    }
    // Strati con z-index: i negativi sotto tutto, gli altri sopra, in ordine di z e poi di apparizione.
    if !l.zlayers.is_empty() {
        let mut layers = core::mem::take(&mut l.zlayers);
        layers.sort_by_key(|(z, seq, _)| (*z, *seq));
        let (neg, pos): (Vec<_>, Vec<_>) = layers.into_iter().partition(|(z, _, _)| *z < 0);
        let mut all: Vec<Item> = neg.into_iter().flat_map(|(_, _, v)| v).collect();
        all.append(&mut l.items);
        all.extend(pos.into_iter().flat_map(|(_, _, v)| v));
        l.items = all;
    }
    let width = l.items.iter().map(|i| i.right()).fold(viewport_w, f32::max);
    Page { items: l.items, links: l.links, width, height: height.max(viewport_h), background, anchors: l.anchors, pins: l.pins }
}

impl<'a> Layout<'a> {
    fn style(&self, n: NodeId) -> Option<&'a ComputedStyle> {
        self.styles.get(n)
    }

    fn margin(&self, s: &ComputedStyle, side: usize, cb_w: f32) -> f32 {
        match s.margin[side] {
            Size::Auto => 0.0,
            Size::Lp(lp) => lp.resolve(cb_w),
        }
    }

    /// Figli che partecipano al layout (salta `display: none`, espande `display: contents`).
    fn flow_children(&self, n: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let kids = match self.doc.element(n).and_then(|e| e.template_contents) {
            Some(_) => return out,
            None => self.doc.children(n),
        };
        for &k in kids {
            match &self.doc.node(k).data {
                NodeData::Text(_) => out.push(k),
                NodeData::Element(_) => match self.style(k).map(|s| s.display) {
                    Some(Display::None) | None => {}
                    Some(Display::Contents) => out.extend(self.flow_children(k)),
                    _ => out.push(k),
                },
                _ => {}
            }
        }
        out
    }

    fn is_inline_level(&self, n: NodeId) -> bool {
        match &self.doc.node(n).data {
            NodeData::Text(_) => true,
            NodeData::Element(_) => {
                matches!(self.style(n).map(|s| s.display), Some(Display::Inline | Display::InlineBlock | Display::InlineFlex))
            }
            _ => false,
        }
    }

    /// Esegue `f` raccogliendo i comandi in buffer separati invece che nella pagina.
    fn buffered<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (Vec<Item>, Vec<Link>, R) {
        let saved_i = core::mem::take(&mut self.items);
        let saved_l = core::mem::take(&mut self.links);
        let saved_f = core::mem::take(&mut self.floats);
        let saved_a = core::mem::take(&mut self.abs);
        let saved_n = core::mem::take(&mut self.anchors);
        self.buf_depth += 1;
        let r = f(self);
        self.buf_depth -= 1;
        let items = core::mem::replace(&mut self.items, saved_i);
        let links = core::mem::replace(&mut self.links, saved_l);
        self.floats = saved_f;
        self.abs = saved_a;
        self.anchors = saved_n;
        (items, links, r)
    }

    /// Larghezze min-content e max-content del contenuto di `n` (senza padding/bordi propri).
    fn content_widths(&mut self, n: NodeId) -> (f32, f32) {
        let was = self.measuring;
        self.measuring = true;
        let ext = |this: &mut Self, w: f32| {
            let (items, _, _) = this.buffered(|t| t.content(n, 0.0, 0.0, w, None));
            items.iter().map(|i| i.right()).fold(0.0f32, f32::max)
        };
        let min = ext(self, 0.0);
        let max = ext(self, 1.0e5);
        self.measuring = was;
        (min, max.max(min))
    }

    /// Larghezza dichiarata; mentre si misura il contenuto le percentuali valgono `auto`
    /// (CSS Sizing 3 §5.2.1), altrimenti un campo largo il 100% riempirebbe lo spazio di prova.
    fn def_width(&self, s: &ComputedStyle) -> Option<Lp> {
        match s.width {
            Size::Lp(w) if !(self.measuring && w.pct != 0.0) => Some(w),
            _ => None,
        }
    }

    fn hbox(&self, s: &ComputedStyle, cb_w: f32) -> (f32, f32) {
        let pl = s.padding[3].resolve(cb_w);
        let pr = s.padding[1].resolve(cb_w);
        (pl + s.border(3), pr + s.border(1))
    }

    fn vbox(&self, s: &ComputedStyle, cb_w: f32) -> (f32, f32) {
        let pt = s.padding[0].resolve(cb_w);
        let pb = s.padding[2].resolve(cb_w);
        (pt + s.border(0), pb + s.border(2))
    }

    fn clamp_w(&self, s: &ComputedStyle, content_w: f32, cb_w: f32) -> f32 {
        let mut w = content_w;
        if let Some(mx) = s.max_width {
            w = w.min(mx.resolve(cb_w));
        }
        w.max(s.min_width.resolve(cb_w)).max(0.0)
    }

    /// Box a blocco: posiziona il bordo in `y`, calcola larghezza e margini orizzontali nel
    /// blocco contenitore (`cb_x`, `cb_w`), disegna sfondo e bordi, impagina il contenuto.
    /// Restituisce l'altezza del bordo.
    fn block_box(&mut self, n: NodeId, cb_x: f32, cb_w: f32, y: f32, o: Opts, _root: bool) -> f32 {
        let Some(s) = self.style(n) else { return 0.0 };
        let (hl, hr) = self.hbox(s, cb_w);
        let (vt, vb) = self.vbox(s, cb_w);
        let ml_auto = s.margin[3] == Size::Auto;
        let mr_auto = s.margin[1] == Size::Auto;
        let ml = self.margin(s, 3, cb_w);
        let mr = self.margin(s, 1, cb_w);

        // Larghezza del contenuto.
        let replaced = self.replaced_size(n, s, cb_w);
        let content_w = if let Some(bw) = o.width {
            (bw - hl - hr).max(0.0)
        } else if let Some(w) = self.def_width(s) {
            let mut cw = w.resolve(cb_w);
            if s.border_box {
                cw -= hl + hr;
            }
            self.clamp_w(s, cw, cb_w)
        } else if let Some((rw, _)) = replaced {
            rw
        } else if o.shrink {
            let avail = (cb_w - ml - mr - hl - hr).max(0.0);
            let (min, max) = self.content_widths(n);
            self.clamp_w(s, max.min(avail).max(min), cb_w)
        } else {
            self.clamp_w(s, cb_w - ml - mr - hl - hr, cb_w)
        };
        let border_w = content_w + hl + hr;
        // Margini auto: centratura o spinta (solo in flusso a blocco, non per i box adattati).
        let left = if o.width.is_none() && !o.shrink {
            let free = cb_w - border_w - ml - mr;
            match (ml_auto && !self.measuring, mr_auto) {
                (true, true) => cb_x + (cb_w - border_w) / 2.0,
                (true, false) => cb_x + free + ml,
                _ => cb_x + ml,
            }
        } else {
            cb_x + ml
        };
        let content_x = left + hl;
        let content_y = y + vt;

        // Altezza imposta (px; le percentuali richiedono un contenitore definito: ignorate).
        let fixed_h = match (o.height, s.height) {
            (Some(bh), _) => Some((bh - vt - vb).max(0.0)),
            (None, Size::Lp(Lp { px, pct })) if pct == 0.0 => Some(if s.border_box { (px - vt - vb).max(0.0) } else { px }),
            (None, Size::Lp(lp)) if replaced.is_none() && lp.px == 0.0 && n == self.root_like(n) => {
                Some(lp.resolve(self.vh))
            }
            _ => replaced.map(|(_, h)| h),
        };

        if let Some(id) = self.doc.element(n).and_then(|e| e.id()) {
            self.anchors.push((id.to_string(), y));
        }
        // Contesto di formattazione a blocco: contiene i propri float (CSS 2.1 §9.4.1).
        let bfc = _root
            || o.shrink
            || o.width.is_some()
            || s.float
            || matches!(s.position, Position::Absolute | Position::Fixed)
            || s.overflow_hidden
            || !matches!(s.display, Display::Block | Display::ListItem);
        let saved_floats = if bfc { Some(core::mem::take(&mut self.floats)) } else { None };
        let positioned = s.position != Position::Static;
        let abs_start = self.abs.len();
        // Sfondo e bordi vanno sotto il contenuto: si riserva il posto e si riempie dopo.
        let bg_index = self.items.len();
        let link_start = self.links.len();
        self.bfc_flag = bfc;
        let mut content_h = self.content(n, content_x, content_y, content_w, fixed_h);
        if let Some(saved) = saved_floats {
            let fb = self.floats.iter().map(|f| f.y + f.h).fold(content_y, f32::max);
            content_h = content_h.max(fb - content_y);
            self.floats = saved;
        }
        if self.doc.element(n).is_some_and(|e| e.name == "button") && fixed_h.is_some_and(|h| h > content_h + 0.5) {
            // Il testo di un pulsante più alto del contenuto sta al centro (HTML, «button layout»).
            let dy = (fixed_h.unwrap() - content_h) / 2.0;
            self.items[bg_index..].iter_mut().for_each(|i| i.translate(0.0, dy));
        }
        let mut h = fixed_h.unwrap_or(content_h);
        if let Some(mx) = s.max_height {
            if mx.pct == 0.0 {
                h = h.min(mx.px);
            }
        }
        if s.min_height.pct == 0.0 {
            h = h.max(s.min_height.px);
        }
        let border_h = h + vt + vb;
        self.last_border_w = border_w;
        let rect = Rect { x: left, y, w: border_w, h: border_h };
        if self.measuring && self.def_width(s).is_none() && replaced.is_none() && o.width.is_none() {
            // Misura della larghezza naturale: conta il contenuto più il padding destro, non lo
            // sfondo (largo quanto lo spazio di prova).
            let r = self.items[bg_index..].iter().map(|i| i.right()).fold(left + hl, f32::max);
            self.items.push(Item::Rect { rect: Rect { x: r, y, w: hr + mr, h: 0.0 }, color: Color::TRANSPARENT });
        } else if self.measuring {
            self.items.push(Item::Rect { rect: Rect { x: left, y, w: border_w + mr, h: 0.0 }, color: Color::TRANSPARENT });
        } else if !s.visibility_hidden {
            let mut deco = Vec::new();
            self.backdrop(s, rect, &mut deco);
            if s.display == Display::ListItem && s.list_style != ListStyle::None {
                self.marker(n, s, content_x, content_y, &mut deco);
            }
            let tail = self.items.split_off(bg_index);
            self.items.extend(deco);
            if s.overflow_hidden && !tail.is_empty() {
                // Il contenuto non esce dal padding box (CSS Overflow §3).
                let inner = Rect { x: left + s.border(3), y: y + s.border(0), w: border_w - s.border(3) - s.border(1), h: border_h - s.border(0) - s.border(2) };
                self.items.push(Item::Clip { rect: Some(inner) });
                self.items.extend(tail);
                self.items.push(Item::Clip { rect: None });
            } else {
                self.items.extend(tail);
            }
            let spins = s.anim.as_ref().map_or(false, |a| a.trans || a.frames.iter().any(|f| f.rot != 0.0 || f.sc != 1.0));
            if (s.xform != [1.0, 0.0, 0.0, 1.0] || s.filter.is_some() || spins) && bg_index < self.items.len() {
                // Disegno del gruppo: unione dei rettangoli, più il margine della sfocatura.
                let (mut x0, mut y0, mut x1, mut y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
                for i in &self.items[bg_index..] {
                    let r = match i {
                        Item::Text { x, y, w, size, .. } => Rect { x: *x, y: *y, w: *w, h: size * 1.3 },
                        _ => match i.rect() { Some(r) => r, None => continue },
                    };
                    (x0, y0, x1, y1) = (x0.min(r.x), y0.min(r.y), x1.max(r.x + r.w), y1.max(r.y + r.h));
                }
                let b = s.filter.map_or(0.0, |f| f.blur * 2.0);
                let bounds = Rect { x: x0 - b, y: y0 - b, w: x1 - x0 + 2.0 * b, h: y1 - y0 + 2.0 * b };
                let origin = (rect.x + s.origin.0.resolve(border_w), rect.y + s.origin.1.resolve(border_h));
                let spec = LayerSpec { m: s.xform, origin, filter: s.filter, bounds, anim: spins };
                self.items.insert(bg_index, Item::Layer { spec: Some(alloc::boxed::Box::new(spec)) });
                self.items.push(Item::Layer { spec: None });
            }
            if let Some(a) = &s.anim {
                let frames = a.frames.iter().map(|f| (f.t, f.opacity, f.translate.0.resolve(border_w), f.translate.1.resolve(border_h))).collect();
                let base = (s.opacity, s.translate.0.resolve(border_w), s.translate.1.resolve(border_h));
                // La matrice statica resta nel livello: i fotogrammi la sostituiscono.
                let spin = if spins { a.frames.iter().map(|f| (f.rot - s.rot, f.sc / s.sc.max(0.001))).collect() } else { Vec::new() };
                let node = if a.trans { n } else { usize::MAX };
                let spec = AnimSpec { dur: a.dur, delay: a.delay, iter: a.iter, alternate: a.alternate, ease: a.ease, fill: a.fill, frames, base, spin, turn: (s.rot, s.sc), node };
                self.items.insert(bg_index, Item::Anim { spec: Some(alloc::boxed::Box::new(spec)) });
                self.items.push(Item::Anim { spec: None });
            }
            if s.opacity < 1.0 && s.anim.is_none() {
                self.items[bg_index..].iter_mut().for_each(|i| i.fade(s.opacity));
            }
            let (tx, ty) = (s.translate.0.resolve(border_w), s.translate.1.resolve(border_h));
            if (tx != 0.0 || ty != 0.0) && s.anim.is_none() {
                self.items[bg_index..].iter_mut().for_each(|i| i.translate(tx, ty));
            }
        }
        // `display: block` dentro un <a href>: tutta l'area è cliccabile.
        if let Some(href) = self.link_of(n) {
            if self.doc.element(n).map_or(false, |e| e.name == "a" || e.attr("data-hk").is_some()) {
                self.links.push(Link { rect, href });
            }
        }
        // Discendenti assoluti che hanno questo box come contenitore (bordo interno = padding box).
        if positioned && !_root {
            let cb = Rect { x: left + s.border(3), y: y + s.border(0), w: border_w - s.border(3) - s.border(1), h: border_h - s.border(0) - s.border(2) };
            let mine: Vec<AbsPending> = self.abs.split_off(abs_start.min(self.abs.len()));
            let (keep, own): (Vec<AbsPending>, Vec<AbsPending>) = mine
                .into_iter()
                .partition(|a| self.style(a.node).map_or(false, |st| st.position == Position::Fixed));
            self.abs.extend(keep);
            for a in own {
                self.layout_abs(a, cb);
            }
        }
        if self.buf_depth == 0 {
            // Appiccicosi figli di questo box: ora si sa fin dove possono scendere.
            let bottom = y + border_h - s.border(2);
            for p in self.pins.iter_mut().filter(|p| p.parent == Some(n) && p.until.is_nan()) {
                p.until = bottom - p.h;
            }
            if let (Position::Sticky, Size::Lp(t)) = (s.position, s.top) {
                let (items, links) = (self.items.split_off(bg_index), self.links.split_off(link_start.min(self.links.len())));
                let parent = self.doc.parent(n);
                self.pins.push(Pin { items, links, top: y, h: border_h, stick: t.px, until: f32::NAN, fixed: false, parent });
            }
        }
        if s.position == Position::Relative {
            let dx = match (s.left, s.right) {
                (Size::Lp(l), _) => l.resolve(cb_w),
                (Size::Auto, Size::Lp(r)) => -r.resolve(cb_w),
                _ => 0.0,
            };
            let dy = match (s.top, s.bottom) {
                (Size::Lp(l), _) => l.px,
                (Size::Auto, Size::Lp(b)) => -b.px,
                _ => 0.0,
            };
            if dx != 0.0 || dy != 0.0 {
                for it in &mut self.items[bg_index..] {
                    it.translate(dx, dy);
                }
            }
        }
        border_h
    }

    fn root_like(&self, n: NodeId) -> NodeId {
        // Solo html e body accettano altezze percentuali (riferite alla finestra).
        if self.doc.element(n).map_or(false, |e| e.name == "html" || e.name == "body") {
            n
        } else {
            usize::MAX
        }
    }

    /// Dimensioni intrinseche degli elementi sostituiti (immagini e controlli come segnaposto).
    fn replaced_size(&mut self, n: NodeId, s: &ComputedStyle, cb_w: f32) -> Option<(f32, f32)> {
        let e = self.doc.element(n)?;
        let w = self.def_width(s).map(|l| l.resolve(cb_w));
        let h = match s.height {
            Size::Lp(l) if l.pct == 0.0 => Some(l.px),
            _ => None,
        };
        let lh = s.line_height_px();
        match e.name.as_str() {
            "img" | "video" | "canvas" | "iframe" | "embed" | "object" | "svg" => {
                let (dw, dh) = match e.name.as_str() {
                    "img" if crate::img_src(e).and_then(|src| self.images?.get(&self.resolve(src))).is_some() => {
                        let img = self.images.unwrap().get(&self.resolve(crate::img_src(e).unwrap())).unwrap();
                        (img.width as f32, img.height as f32)
                    }
                    "img" => {
                        let alt = e.attr("alt").unwrap_or("");
                        if alt.is_empty() {
                            (16.0, 16.0)
                        } else {
                            (self.measure.width(alt, s.font_size, false, false) + 4.0, lh)
                        }
                    }
                    "video" => match crate::video_src(self.doc, n).and_then(|v| self.images?.get(&self.resolve(v))) {
                        Some(img) => (img.width as f32, img.height as f32),
                        None => (300.0, 150.0),
                    },
                    "iframe" | "canvas" | "embed" | "object" => (300.0, 150.0),
                    _ => match self.images.and_then(|c| c.get(&alloc::format!("svg:{n}"))) {
                        Some(img) => (img.width as f32, img.height as f32),
                        None => (24.0, 24.0),
                    },
                };
                let (mut rw, mut rh) = match (w, h) {
                    (Some(w), Some(h)) => (w, h),
                    (Some(w), None) => (w, w * dh / dw),
                    (None, Some(h)) => (h * dw / dh, h),
                    (None, None) => (dw, dh),
                };
                // `max-width` (`w-full max-w-sm`): l'altezza segue se non è imposta.
                if let Some(mx) = s.max_width.map(|m| m.resolve(cb_w)).filter(|&m| rw > m) {
                    rh = if h.is_none() { rh * mx / rw } else { rh };
                    rw = mx;
                }
                Some((rw, rh))
            }
            "input" => {
                let t = e.attr("type").unwrap_or("text").to_ascii_lowercase();
                let (dw, dh) = match t.as_str() {
                    "checkbox" | "radio" => (13.0, 13.0),
                    "submit" | "button" | "reset" => {
                        let label = e.attr("value").unwrap_or(if t == "reset" { "Reset" } else { "Invia" });
                        (self.measure.width(label, s.font_size, false, false) + 8.0, lh)
                    }
                    _ => {
                        let size: f32 = e.attr("size").and_then(|v| v.parse().ok()).unwrap_or(20.0);
                        (size * s.font_size * 0.5, lh)
                    }
                };
                Some((w.unwrap_or(dw), h.unwrap_or(dh)))
            }
            "textarea" => {
                let cols: f32 = e.attr("cols").and_then(|v| v.parse().ok()).unwrap_or(20.0);
                let rows: f32 = e.attr("rows").and_then(|v| v.parse().ok()).unwrap_or(2.0);
                Some((w.unwrap_or(cols * s.font_size * 0.5), h.unwrap_or(rows * lh)))
            }
            _ => None,
        }
    }

    /// Casella o pallino di sistema: bordo grigio, pieno di blu con la spunta quando è scelto.
    fn tick(&mut self, r: Rect, round: bool, on: bool) {
        let radius = if round { r.w / 2.0 } else { 2.5 };
        let blue = Color::rgb(0x0b, 0x57, 0xd0);
        if !on || round {
            self.items.push(Item::Fill { rect: r, radius, paint: Paint::Color(Color::WHITE) });
            self.items.push(Item::Ring { rect: r, radius, width: 1.0, color: if on { blue } else { Color::rgb(0x76, 0x76, 0x76) }, side: 0 });
            if on {
                let k = r.w * 0.24;
                self.items.push(Item::Fill { rect: Rect { x: r.x + k, y: r.y + k, w: r.w - 2.0 * k, h: r.h - 2.0 * k }, radius, paint: Paint::Color(blue) });
            }
            return;
        }
        self.items.push(Item::Fill { rect: r, radius, paint: Paint::Color(blue) });
        // Spunta: due tratti a gradini, un pixel per volta.
        let u = r.w / 13.0;
        for (i, (cx, cy)) in [(3.0, 6.0), (4.0, 7.0), (5.0, 8.0), (6.0, 7.0), (7.0, 6.0), (8.0, 5.0), (9.0, 4.0)].into_iter().enumerate() {
            let _ = i;
            self.items.push(Item::Rect { rect: Rect { x: r.x + cx * u, y: r.y + cy * u, w: u, h: 2.0 * u }, color: Color::WHITE });
        }
    }

    /// Contenuto di un box: flex, tabella, sostituito o flusso normale. Restituisce l'altezza.
    fn content(&mut self, n: NodeId, x: f32, y: f32, w: f32, fixed_h: Option<f32>) -> f32 {
        let bfc = core::mem::take(&mut self.bfc_flag);
        let Some(s) = self.style(n) else { return 0.0 };
        if let Some(e) = self.doc.element(n) {
            match e.name.as_str() {
                "img" | "video" | "canvas" | "iframe" | "embed" | "object" | "svg" => {
                    let h = fixed_h.unwrap_or(0.0);
                    // SVG in linea: già disegnato dal browser con chiave `svg:<nodo>`; senza, niente segnaposto.
                    let src = if e.name == "svg" {
                        let k = alloc::format!("svg:{n}");
                        self.images.and_then(|c| c.get(&k)).map(|_| k)
                    } else {
                        if e.name == "video" { crate::video_src(self.doc, n) } else { crate::img_src(e) }.map(|v| self.resolve(v))
                    };
                    if e.name == "video" {
                        // Clic sul video: parte o si ferma (lo gestisce il browser).
                        if let Some(v) = &src {
                            self.links.push(Link { rect: Rect { x, y, w, h }, href: alloc::format!("video:{v}") });
                        }
                    }
                    if !s.visibility_hidden && (src.is_some() || e.name != "svg") {
                        self.items.push(Item::Image {
                            rect: Rect { x, y, w, h },
                            src,
                            alt: e.attr("alt").unwrap_or("").to_string(),
                        });
                    }
                    return h;
                }
                "input" | "textarea" | "select" if e.name != "select" => {
                    let label = match e.attr("type").map(|t| t.to_ascii_lowercase()).as_deref() {
                        Some("submit") => e.attr("value").unwrap_or("Invia").to_string(),
                        Some("reset") => e.attr("value").unwrap_or("Reset").to_string(),
                        Some("file") => e.attr("value").unwrap_or("Scegli un file…").to_string(),
                        Some(t @ ("checkbox" | "radio")) => {
                            if !s.visibility_hidden && !self.measuring && !s.no_appearance {
                                self.tick(Rect { x, y, w, h: fixed_h.unwrap_or(w) }, t == "radio", e.attr("checked").is_some());
                            }
                            return fixed_h.unwrap_or(13.0);
                        }
                        Some("password") => "•".repeat(e.attr("value").unwrap_or("").chars().count()),
                        _ if e.name == "textarea" => self.doc.text_content(n),
                        _ => e.attr("value").unwrap_or("").to_string(),
                    };
                    let guide = label.is_empty();
                    let label = if guide { e.attr("placeholder").unwrap_or("").to_string() } else { label };
                    let label: String = label.lines().next().unwrap_or("").to_string();
                    if !label.is_empty() && !s.visibility_hidden && !self.measuring {
                        let tw = self.measure.width(&label, s.font_size, s.bold(), s.monospace);
                        // Una riga sola: al centro del campo; i pulsanti anche in orizzontale.
                        let h = if e.name == "textarea" { s.line_height_px() } else { fixed_h.unwrap_or(s.line_height_px()) };
                        let button = matches!(e.attr("type").map(|t| t.to_ascii_lowercase()).as_deref(), Some("submit" | "reset" | "button"));
                        let mut color = s.color;
                        if guide {
                            color.a = (color.a as u32 * 54 / 100) as u8;
                        }
                        self.items.push(Item::Text {
                            x: if button { x + (w - tw).max(0.0) / 2.0 } else { x },
                            y: y + (h - s.font_size) / 2.0,
                            w: tw.min(w),
                            text: label,
                            color,
                            size: s.font_size,
                            bold: s.bold(),
                            italic: s.italic,
                            mono: s.monospace,
                            underline: false,
                            strike: false,
                            font: 0,
                        });
                    }
                    return fixed_h.unwrap_or(s.line_height_px());
                }
                "select" => {
                    // Mostra l'opzione selezionata (o la prima) come testo.
                    let opts: Vec<NodeId> = self.doc.descendants(n).into_iter().filter(|&k| {
                        self.doc.element(k).map_or(false, |o| o.name == "option")
                    }).collect();
                    let sel = opts.iter().copied().find(|&o| self.doc.element(o).unwrap().attr("selected").is_some()).or(opts.first().copied());
                    let label = sel.map(|o| self.doc.text_content(o)).unwrap_or_default();
                    let label = String::from(label.trim());
                    if !s.visibility_hidden {
                        // Dopo il testo una freccia in giù fatta di righe (il carattere non ha ▾).
                        let tw = self.measure.width(&label, s.font_size, false, s.monospace);
                        let (k, ty) = (s.font_size * 0.3, y + (s.line_height_px() - s.font_size * 0.3) / 2.0);
                        let ax = x + tw + s.font_size * 0.4;
                        self.items.push(Item::Text {
                            x, y, w: tw, text: label, color: s.color, size: s.font_size, bold: false,
                            italic: false, mono: s.monospace, underline: false, strike: false, font: 0,
                        });
                        let rows = k.max(2.0) as i32;
                        for i in 0..rows {
                            let f = i as f32 / rows as f32;
                            self.items.push(Item::Rect { rect: Rect { x: ax + k * f, y: ty + i as f32, w: (2.0 * k * (1.0 - f)).max(1.0), h: 1.0 }, color: s.color });
                        }
                    }
                    return s.line_height_px();
                }
                _ => {}
            }
        }
        match s.display {
            Display::Flex | Display::InlineFlex if s.is_grid => self.grid(n, s, x, y, w, fixed_h),
            Display::Flex | Display::InlineFlex => self.flex(n, s, x, y, w, fixed_h),
            Display::Table => self.table(n, x, y, w),
            _ => self.flow(n, x, y, w, bfc),
        }
    }

    /// Flusso normale: blocchi impilati e sequenze inline in righe. Restituisce l'altezza.
    /// Gestisce float (fuori flusso, il testo scorre attorno), box assoluti (rimandati al blocco
    /// contenitore), `clear` e il collasso dei margini con il primo e l'ultimo figlio.
    fn flow(&mut self, n: NodeId, x: f32, y0: f32, w: f32, bfc: bool) -> f32 {
        let kids = self.flow_children(n);
        let collapse_top = !bfc && self.can_collapse(n, true);
        let collapse_bottom = !bfc && self.can_collapse(n, false);
        let mut y = y0;
        let mut prev_mb: Option<f32> = None;
        let mut run: Vec<NodeId> = Vec::new();
        let mut first_line = true;
        let mut seen = false;
        let flush = |this: &mut Self, run: &mut Vec<NodeId>, y: &mut f32, prev_mb: &mut Option<f32>, first: &mut bool, seen: &mut bool| {
            if run.is_empty() {
                return;
            }
            let start = *y + prev_mb.unwrap_or(0.0);
            let h = this.inline_run(n, run, x, start, w, *first);
            run.clear();
            if h > 0.0 {
                *y = start + h;
                *prev_mb = None;
                *first = false;
                *seen = true;
            }
        };
        for k in kids {
            if let Some(ks) = self.style(k).filter(|_| self.doc.element(k).is_some()) {
                if matches!(ks.position, Position::Absolute | Position::Fixed) {
                    self.abs.push(AbsPending { node: k, sx: x, sy: y + prev_mb.unwrap_or(0.0), at: self.items.len() });
                    continue;
                }
                if ks.float {
                    let fy = y + if run.is_empty() { prev_mb.unwrap_or(0.0) } else { 0.0 };
                    self.place_float(k, x, w, fy);
                    continue;
                }
            }
            if self.is_inline_level(k) {
                run.push(k);
                continue;
            }
            flush(self, &mut run, &mut y, &mut prev_mb, &mut first_line, &mut seen);
            let Some(ks) = self.style(k) else { continue };
            let mt = self.eff_margin(k, true, w);
            let mb = self.eff_margin(k, false, w);
            let gap = match prev_mb {
                Some(p) => collapse(p, mt),
                // Primo figlio: il suo margine è già nel margine (collassato) del genitore.
                None if collapse_top && !seen => 0.0,
                None => mt,
            };
            let mut top = y + gap;
            if ks.clear.0 || ks.clear.1 {
                top = top.max(self.clear_y(ks.clear));
            }
            // Le tabelle con larghezza auto si adattano al contenuto (CSS 2.1 §17.5.2).
            let shrink = ks.display == Display::Table && ks.width == Size::Auto;
            let h = self.block_box(k, x, w, top, Opts { shrink, ..Opts::default() }, false);
            y = top + h;
            prev_mb = Some(mb);
            first_line = false;
            seen = true;
        }
        flush(self, &mut run, &mut y, &mut prev_mb, &mut first_line, &mut seen);
        if !collapse_bottom {
            y += prev_mb.unwrap_or(0.0);
        }
        y - y0
    }

    /// Il margine (alto o basso) di `n` può fondersi con quello del primo/ultimo figlio.
    fn can_collapse(&self, n: NodeId, top: bool) -> bool {
        let Some(s) = self.style(n) else { return false };
        let Some(e) = self.doc.element(n) else { return false };
        let side = if top { 0 } else { 2 };
        matches!(s.display, Display::Block | Display::ListItem)
            && e.name != "html"
            && self.doc.parent(n) != Some(Document::ROOT)
            && s.border(side) == 0.0
            && s.padding[side] == Lp::ZERO
            && !s.float
            && matches!(s.position, Position::Static | Position::Relative)
            && !s.overflow_hidden
            && (top || s.height == Size::Auto)
            && !matches!(e.name.as_str(), "img" | "input" | "textarea" | "select" | "video" | "canvas" | "iframe")
    }

    /// Margine effettivo dopo il collasso con il primo (alto) o l'ultimo (basso) figlio a blocco.
    fn eff_margin(&self, n: NodeId, top: bool, cb_w: f32) -> f32 {
        let Some(s) = self.style(n) else { return 0.0 };
        let own = self.margin(s, if top { 0 } else { 2 }, cb_w);
        if !self.can_collapse(n, top) {
            return own;
        }
        let kids = self.flow_children(n);
        let mut it: alloc::boxed::Box<dyn Iterator<Item = &NodeId>> = if top { alloc::boxed::Box::new(kids.iter()) } else { alloc::boxed::Box::new(kids.iter().rev()) };
        let child = it.find(|&&k| match &self.doc.node(k).data {
            NodeData::Text(t) => !t.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')),
            _ => self.style(k).map_or(false, |ks| !ks.float && !matches!(ks.position, Position::Absolute | Position::Fixed)),
        });
        match child {
            Some(&k) if !self.is_inline_level(k) => collapse(own, self.eff_margin(k, top, cb_w)),
            _ => own,
        }
    }

    /// Fondo dei float da superare con `clear`.
    fn clear_y(&self, clear: (bool, bool)) -> f32 {
        self.floats
            .iter()
            .filter(|f| (f.right && clear.1) || (!f.right && clear.0))
            .map(|f| f.y + f.h)
            .fold(f32::NEG_INFINITY, f32::max)
    }

    /// Spazio orizzontale libero dai float nella fascia `[y, y + h)` dentro `[x, x + w]`.
    fn line_space(&self, x: f32, w: f32, y: f32, h: f32) -> (f32, f32) {
        let (mut l, mut r) = (x, x + w);
        for f in &self.floats {
            if f.y < y + h && f.y + f.h > y && f.x < x + w && f.x + f.w > x {
                if f.right {
                    r = r.min(f.x);
                } else {
                    l = l.max(f.x + f.w);
                }
            }
        }
        (l, (r - l).max(0.0))
    }

    /// Primo fondo di float sotto `y` che si sovrappone alla fascia (per scendere oltre).
    fn next_float_bottom(&self, x: f32, w: f32, y: f32, h: f32) -> Option<f32> {
        self.floats
            .iter()
            .filter(|f| f.y < y + h && f.y + f.h > y && f.x < x + w && f.x + f.w > x)
            .map(|f| f.y + f.h)
            .fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b))))
    }

    /// Posiziona un float (CSS 2.1 §9.5.1, semplificato): il più in alto possibile, a sinistra o
    /// a destra, scendendo sotto gli altri float se non c'è spazio.
    fn place_float(&mut self, k: NodeId, x: f32, w: f32, y: f32) {
        let Some(s) = self.style(k) else { return };
        let (ml, mr, mt, mb) = (self.margin(s, 3, w), self.margin(s, 1, w), self.margin(s, 0, w), self.margin(s, 2, w));
        let shrink = s.width == Size::Auto;
        let (_, _, bh) = self.buffered(|t| t.block_box(k, 0.0, w, 0.0, Opts { shrink, ..Opts::default() }, false));
        let bw = self.last_border_w;
        let (ow, oh) = (ml + bw + mr, mt + bh + mb);
        let mut fy = y;
        if s.clear.0 || s.clear.1 {
            fy = fy.max(self.clear_y(s.clear));
        }
        // Un float non sta più in alto dei float precedenti.
        fy = self.floats.iter().map(|f| f.y).fold(fy, f32::max);
        for _ in 0..64 {
            let (_, lw) = self.line_space(x, w, fy, oh.max(1.0));
            if lw + 0.01 >= ow {
                break;
            }
            match self.next_float_bottom(x, w, fy, oh.max(1.0)) {
                Some(b) if b > fy => fy = b,
                _ => break,
            }
        }
        let (lx, lw) = self.line_space(x, w, fy, oh.max(1.0));
        let fx = if s.float_right { lx + lw - ow } else { lx };
        self.block_box(k, fx, ow, fy + mt, Opts { width: Some(bw), ..Opts::default() }, false);
        self.floats.push(FloatBox { x: fx, y: fy, w: ow, h: oh, right: s.float_right });
    }

    /// Box assoluto nel suo blocco contenitore `cb` (CSS 2.1 §10.3.7, §10.6.4, semplificati).
    fn layout_abs(&mut self, a: AbsPending, cb: Rect) {
        let Some(s) = self.style(a.node) else { return };
        let side = |v: Size, base: f32| match v {
            Size::Lp(l) => Some(l.resolve(base)),
            Size::Auto => None,
        };
        let (l, r, t, b) = (side(s.left, cb.w), side(s.right, cb.w), side(s.top, cb.h), side(s.bottom, cb.h));
        let (ml, mr, mt, mb) = (self.margin(s, 3, cb.w), self.margin(s, 1, cb.w), self.margin(s, 0, cb.w), self.margin(s, 2, cb.w));
        let (hl, hr) = self.hbox(s, cb.w);
        let width = match (s.width, l, r) {
            (Size::Lp(wd), _, _) => Some(wd.resolve(cb.w) + if s.border_box { 0.0 } else { hl + hr }),
            (Size::Auto, Some(l), Some(r)) => Some((cb.w - l - r - ml - mr).max(0.0)),
            _ => None,
        };
        let (vt, vb) = self.vbox(s, cb.w);
        let height = match (s.height, t, b) {
            (Size::Auto, Some(t), Some(b)) => Some((cb.h - t - b - mt - mb).max(0.0)),
            _ => None,
        };
        let opts = Opts { width, height, shrink: width.is_none() };
        let (_, _, bh) = self.buffered(|tt| tt.block_box(a.node, 0.0, cb.w, 0.0, opts, false));
        let bw = self.last_border_w;
        let x = match (l, r) {
            (Some(l), _) => cb.x + l,
            (None, Some(r)) => cb.x + cb.w - r - mr - bw - ml,
            _ => a.sx,
        };
        let y = match (t, b) {
            (Some(t), _) => cb.y + t + mt,
            (None, Some(b)) => cb.y + cb.h - b - mb - bh,
            _ => a.sy + mt,
        };
        let _ = (vt, vb);
        let (start, lstart) = (self.items.len(), self.links.len());
        self.block_box(a.node, x, ml + bw + mr, y, Opts { width: Some(bw), height: opts.height, shrink: false }, false);
        if s.position == Position::Fixed && self.buf_depth == 0 {
            let (items, links) = (self.items.split_off(start), self.links.split_off(lstart));
            self.pins.push(Pin { items, links, top: y, h: bh, stick: 0.0, until: f32::NAN, fixed: true, parent: None });
        } else if s.z_index.is_none() && a.at < start && self.positioned_after(a.node) {
            // Un fratello posizionato che viene dopo nell'albero si disegna sopra (CSS 2.1 App. E):
            // l'assoluto torna al suo posto nell'ordine dei disegni.
            let mine: Vec<Item> = self.items.split_off(start);
            self.items.splice(a.at..a.at, mine);
        } else if let Some(z) = s.z_index {
            if self.buf_depth == 0 {
                let layer = self.items.split_off(start);
                let seq = self.zlayers.len();
                self.zlayers.push((z, seq, layer));
            }
        }
    }

    fn positioned_after(&self, n: NodeId) -> bool {
        let Some(p) = self.doc.parent(n) else { return false };
        self.doc.children(p).iter().skip_while(|&&k| k != n).skip(1).any(|&k| {
            self.style(k).is_some_and(|ks| ks.display != Display::None && matches!(ks.position, Position::Relative | Position::Absolute | Position::Sticky))
        })
    }

    fn link_of(&self, n: NodeId) -> Option<String> {
        let mut cur = Some(n);
        while let Some(c) = cur {
            if let Some(e) = self.doc.element(c) {
                // Elementi vivi della pagina (pulsanti, campi, ascoltatori di clic): «hk:id».
                if let Some(k) = e.attr("data-hk") {
                    return Some(alloc::format!("hk:{k}"));
                }
                if e.name == "a" {
                    if let Some(h) = e.attr("href") {
                        return Some(self.resolve(h));
                    }
                }
            }
            cur = self.doc.parent(c);
        }
        None
    }

    /// Ombra, sfondo (colore, sfumatura, immagine) e bordi del box `r`.
    fn backdrop(&self, s: &ComputedStyle, r: Rect, out: &mut Vec<Item>) {
        let rad = if s.border_radius < 0.0 { -s.border_radius / 100.0 * r.w.min(r.h) } else { s.border_radius };
        let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        if let Some(sh) = s.box_shadow.filter(|sh| sh.color.a > 0) {
            let sp = sh.spread;
            let rect = Rect { x: r.x + sh.dx - sp, y: r.y + sh.dy - sp, w: r.w + 2.0 * sp, h: r.h + 2.0 * sp };
            out.push(Item::Shadow { rect, radius: (rad + sp).max(0.0), blur: sh.blur, color: sh.color });
        }
        if !s.background_color.is_transparent() {
            out.push(if rad > 0.0 { Item::Fill { rect: r, radius: rad, paint: Paint::Color(s.background_color) } } else { Item::Rect { rect: r, color: s.background_color } });
        }
        if let Some(g) = &s.background_gradient {
            out.push(Item::Fill { rect: r, radius: rad, paint: Paint::Gradient(g.clone()) });
        } else if let Some(u) = &s.background_image {
            let (w, h) = s.background_wh;
            let h = if h.px < 0.0 && h.pct == 0.0 { -1.0 } else { h.resolve(r.h) };
            let paint = Paint::Image { src: self.resolve(u), size: s.background_size, wh: (w.resolve(r.w), h), pos: s.background_pos, off: s.background_off, repeat: s.background_repeat };
            out.push(Item::Fill { rect: r, radius: rad, paint });
        }
        let w = s.border(0);
        if rad > 0.0 && w > 0.0 && (0..4).all(|i| s.border(i) == w) {
            let c = s.border_color;
            if (0..4).all(|i| c[i] == c[0]) {
                if !c[0].is_transparent() {
                    out.push(Item::Ring { rect: r, radius: rad, width: w, color: c[0], side: 0 });
                }
            } else {
                for i in (0..4).filter(|&i| !c[i].is_transparent()) {
                    out.push(Item::Ring { rect: r, radius: rad, width: w, color: c[i], side: i as u8 + 1 });
                }
            }
        } else {
            border_items(s, r, out);
        }
    }

    fn resolve(&self, href: &str) -> String {
        match self.base {
            Some(b) => b.join(href.trim()).map(|u| u.to_string()).unwrap_or_else(|_| href.to_string()),
            None => href.to_string(),
        }
    }

    fn text_style(&self, s: &ComputedStyle, inherited: &TextStyle) -> TextStyle {
        TextStyle {
            color: s.color,
            size: s.font_size,
            bold: s.bold(),
            italic: s.italic,
            mono: s.monospace,
            underline: inherited.underline || s.underline,
            strike: inherited.strike || s.line_through,
            line_h: s.line_height_px(),
            bg: if s.background_color.is_transparent() { inherited.bg } else { Some(s.background_color) },
            link: inherited.link.clone(),
            hidden: s.visibility_hidden,
            letter_spacing: s.letter_spacing,
            font: self.font_of(s),
        }
    }

    fn font_of(&self, s: &ComputedStyle) -> u8 {
        match self.images {
            Some(c) if !c.fonts.is_empty() && !s.monospace => crate::font::choose(&c.fonts, &s.font_family, s.bold(), s.italic),
            _ => 0,
        }
    }

    /// Larghezza di un testo con lo stile `ts` (carattere web se c'è).
    fn text_w(&self, t: &str, ts: &TextStyle) -> f32 {
        match self.images.and_then(|c| c.fonts.get((ts.font as usize).wrapping_sub(1))) {
            Some(f) => self.measure.width_in(&f.data, t, ts.size, ts.bold),
            None => self.measure.width(t, ts.size, ts.bold, ts.mono),
        }
    }

    /// Contesto di formattazione inline per una sequenza di nodi fratelli.
    fn inline_run(&mut self, container: NodeId, nodes: &[NodeId], x: f32, y: f32, w: f32, first: bool) -> f32 {
        let Some(cs) = self.style(container) else { return 0.0 };
        let base = TextStyle {
            color: cs.color,
            size: cs.font_size,
            bold: cs.bold(),
            italic: cs.italic,
            mono: cs.monospace,
            underline: cs.underline,
            strike: cs.line_through,
            line_h: cs.line_height_px(),
            bg: None,
            link: self.link_of(container),
            hidden: cs.visibility_hidden,
            letter_spacing: cs.letter_spacing,
            font: self.font_of(cs),
        };
        let mut atoms: Vec<Atom> = Vec::new();
        for &k in nodes {
            self.collect_atoms(k, cs, &base, w, &mut atoms);
        }
        // Una sequenza fatta solo di spazi collassabili non genera righe.
        if atoms.iter().all(|a| matches!(a.kind, AtomKind::Space) && collapsible(cs.white_space)) {
            return 0.0;
        }
        let indent = if first { cs.text_indent.resolve(w) } else { 0.0 };
        self.lines(atoms, cs, x, y, w, indent)
    }

    fn collect_atoms(&mut self, n: NodeId, parent_style: &ComputedStyle, inherited: &TextStyle, avail: f32, out: &mut Vec<Atom>) {
        match &self.doc.node(n).data {
            NodeData::Text(t) => {
                let ts = inherited.clone();
                self.text_atoms(t, parent_style, ts, out);
            }
            NodeData::Element(e) => {
                let Some(s) = self.style(n) else { return };
                if e.name == "br" {
                    out.push(Atom { kind: AtomKind::Break, w: 0.0, ts: self.text_style(s, inherited) });
                    return;
                }
                let mut ts = self.text_style(s, inherited);
                if let Some(id) = e.id().or_else(|| if e.name == "a" { e.attr("name") } else { None }) {
                    out.push(Atom { kind: AtomKind::Gap(Some(id.to_string())), w: 0.0, ts: ts.clone() });
                }
                if let Some(k) = e.attr("data-hk") {
                    ts.link = Some(alloc::format!("hk:{k}"));
                } else if e.name == "a" {
                    if let Some(h) = e.attr("href") {
                        ts.link = Some(self.resolve(h));
                    }
                }
                if s.display == Display::Inline && !matches!(e.name.as_str(), "img" | "input" | "textarea" | "select" | "svg" | "iframe" | "video" | "canvas") {
                    let (hl, hr) = self.hbox(s, avail);
                    let ml = self.margin(s, 3, avail);
                    let mr = self.margin(s, 1, avail);
                    if hl + ml > 0.0 {
                        out.push(Atom { kind: AtomKind::Gap(None), w: hl + ml, ts: ts.clone() });
                    }
                    for k in self.flow_children(n) {
                        if self.is_inline_level(k) {
                            self.collect_atoms(k, s, &ts, avail, out);
                        } else {
                            // Blocco dentro un inline: lo si tratta come inline-block a tutta riga.
                            out.push(Atom { kind: AtomKind::Break, w: 0.0, ts: ts.clone() });
                            self.boxed_atom(k, avail, &ts, out, false);
                            out.push(Atom { kind: AtomKind::Break, w: 0.0, ts: ts.clone() });
                        }
                    }
                    if hr + mr > 0.0 {
                        out.push(Atom { kind: AtomKind::Gap(None), w: hr + mr, ts });
                    }
                } else {
                    self.boxed_atom(n, avail, &ts, out, true);
                }
            }
            _ => {}
        }
    }

    fn boxed_atom(&mut self, n: NodeId, avail: f32, ts: &TextStyle, out: &mut Vec<Atom>, shrink: bool) {
        let Some(s) = self.style(n) else { return };
        let ml = self.margin(s, 3, avail);
        let mr = self.margin(s, 1, avail);
        let mt = self.margin(s, 0, avail);
        let mb = self.margin(s, 2, avail);
        let (items, links, h) =
            self.buffered(|t| t.block_box(n, 0.0, avail, mt, Opts { shrink, ..Opts::default() }, false));
        let width = ml + self.last_border_w + mr;
        let mut ts2 = ts.clone();
        ts2.line_h = h + mt + mb;
        out.push(Atom { kind: AtomKind::Boxed(items, links, mt), w: width.max(0.0), ts: ts2 });
    }

    fn text_atoms(&self, text: &str, s: &ComputedStyle, ts: TextStyle, out: &mut Vec<Atom>) {
        let ws = s.white_space;
        let text: String = match s.text_transform {
            TextTransform::Uppercase => text.to_uppercase(),
            TextTransform::Lowercase => text.to_lowercase(),
            TextTransform::Capitalize => {
                let mut o = String::new();
                let mut start = true;
                for c in text.chars() {
                    if start && c.is_alphabetic() {
                        o.extend(c.to_uppercase());
                        start = false;
                    } else {
                        if c.is_whitespace() {
                            start = true;
                        }
                        o.push(c);
                    }
                }
                o
            }
            TextTransform::None => text.to_string(),
        };
        let space_w = self.text_w(" ", &ts) + ts.letter_spacing;
        let mut word = String::new();
        let push_word = |word: &mut String, out: &mut Vec<Atom>| {
            if !word.is_empty() {
                let w = self.text_w(word, &ts) + ts.letter_spacing * word.chars().count() as f32;
                out.push(Atom { kind: AtomKind::Word(core::mem::take(word)), w, ts: ts.clone() });
            }
        };
        for c in text.chars() {
            match c {
                '\n' if matches!(ws, WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine) => {
                    push_word(&mut word, out);
                    out.push(Atom { kind: AtomKind::Break, w: 0.0, ts: ts.clone() });
                }
                ' ' | '\t' | '\n' | '\r' | '\u{c}' => {
                    if matches!(ws, WhiteSpace::Pre) {
                        // Spazi preservati e nessun punto di a capo.
                        let n = if c == '\t' { 8 } else { 1 };
                        for _ in 0..n {
                            word.push(' ');
                        }
                        continue;
                    }
                    push_word(&mut word, out);
                    if collapsible(ws) {
                        if !matches!(out.last().map(|a| &a.kind), Some(AtomKind::Space)) {
                            out.push(Atom { kind: AtomKind::Space, w: space_w, ts: ts.clone() });
                        }
                    } else {
                        let n = if c == '\t' { 8 } else { 1 };
                        out.push(Atom { kind: AtomKind::Space, w: space_w * n as f32, ts: ts.clone() });
                    }
                }
                _ => word.push(c),
            }
        }
        push_word(&mut word, out);
    }

    /// Spezza gli atomi in righe e le emette una alla volta: ogni riga usa lo spazio lasciato
    /// libero dai float alla sua altezza. Restituisce l'altezza totale.
    fn lines(&mut self, atoms: Vec<Atom>, cs: &ComputedStyle, x: f32, y: f32, w: f32, indent: f32) -> f32 {
        let wrap = !matches!(cs.white_space, WhiteSpace::Pre | WhiteSpace::Nowrap);
        let collapse_ws = collapsible(cs.white_space);
        let base_h = cs.line_height_px();
        let mut ly = y;
        let mut first = true;
        let (mut lx, mut lw) = self.line_space(x, w, ly, base_h);
        let mut cur: Vec<Atom> = Vec::new();
        let mut cur_w = indent;
        let mut atoms = atoms.into_iter().peekable();
        while let Some(a) = atoms.next() {
            match a.kind {
                AtomKind::Break => {
                    if cur.is_empty() {
                        cur.push(Atom { kind: AtomKind::Gap(None), w: 0.0, ts: a.ts });
                    }
                    let line = core::mem::take(&mut cur);
                    ly += self.emit_line(line, true, cs, lx + if first { indent } else { 0.0 }, lw - if first { indent } else { 0.0 }, ly);
                    first = false;
                    (lx, lw) = self.line_space(x, w, ly, base_h);
                    cur_w = 0.0;
                    continue;
                }
                AtomKind::Space if collapse_ws && cur.iter().all(|x| matches!(x.kind, AtomKind::Gap(_))) && cur_w <= if first { indent } else { 0.0 } => {
                    continue; // spazio a inizio riga
                }
                _ => {}
            }
            // Riga vuota troppo stretta accanto a un float: si scende sotto il float.
            if wrap && cur.iter().all(|x| matches!(x.kind, AtomKind::Gap(_))) && a.w > lw && lw < w {
                while a.w > lw && lw < w {
                    match self.next_float_bottom(x, w, ly, base_h) {
                        Some(b) if b > ly => {
                            ly = b;
                            (lx, lw) = self.line_space(x, w, ly, base_h);
                        }
                        _ => break,
                    }
                }
            }
            let breakable = wrap && !matches!(a.kind, AtomKind::Space) && !cur.is_empty();
            if breakable && cur_w + a.w > lw + 0.01 {
                // Opportunità: dopo uno spazio, oppure prima/dopo un box atomico (CSS Text 3 §5).
                let atomic = |k: &AtomKind| matches!(k, AtomKind::Boxed(..));
                let mut cut = None;
                if atomic(&a.kind) {
                    cut = Some(cur.len());
                }
                for i in (1..=cur.len()).rev() {
                    if cut.is_some() {
                        break;
                    }
                    let prev = &cur[i - 1].kind;
                    let next_atomic = i < cur.len() && atomic(&cur[i].kind);
                    if matches!(prev, AtomKind::Space) || atomic(prev) || next_atomic {
                        cut = Some(i);
                    }
                }
                if let Some(pos) = cut.filter(|&p| p > 0 && !cur[..p].iter().all(|x| matches!(x.kind, AtomKind::Gap(_)))) {
                    let tail: Vec<Atom> = cur.split_off(pos);
                    let line = core::mem::take(&mut cur);
                    ly += self.emit_line(line, false, cs, lx + if first { indent } else { 0.0 }, lw - if first { indent } else { 0.0 }, ly);
                    first = false;
                    (lx, lw) = self.line_space(x, w, ly, base_h);
                    cur = tail;
                    if collapse_ws {
                        while matches!(cur.first().map(|a| &a.kind), Some(AtomKind::Space)) {
                            cur.remove(0);
                        }
                    }
                    cur_w = cur.iter().map(|x| x.w).sum();
                }
            }
            cur_w += a.w;
            cur.push(a);
            let _ = atoms.peek();
        }
        if !cur.is_empty() {
            ly += self.emit_line(cur, true, cs, lx + if first { indent } else { 0.0 }, lw - if first { indent } else { 0.0 }, ly);
        }
        ly - y
    }

    /// Emette una riga in `[start_x, start_x + avail]` alla quota `ly`. Restituisce l'altezza.
    fn emit_line(&mut self, mut line: Vec<Atom>, forced: bool, cs: &ComputedStyle, start_x: f32, avail: f32, ly: f32) -> f32 {
        if collapsible(cs.white_space) {
            while matches!(line.last().map(|a| &a.kind), Some(AtomKind::Space)) {
                line.pop();
            }
        }
        let used: f32 = line.iter().map(|a| a.w).sum();
        let line_h = line.iter().map(|a| a.ts.line_h).fold(cs.line_height_px(), f32::max);
        let free = (avail - used).max(0.0);
        let align = if self.measuring { TextAlign::Left } else { cs.text_align };
        let spaces = line.iter().filter(|a| matches!(a.kind, AtomKind::Space)).count();
        // Le righe spezzate da un a capo morbido non sono mai l'ultima: si giustificano.
        let (mut cx, extra) = match align {
            TextAlign::Left => (start_x, 0.0),
            TextAlign::Right => (start_x + free, 0.0),
            TextAlign::Center => (start_x + free / 2.0, 0.0),
            TextAlign::Justify if !forced && spaces > 0 => (start_x, free / spaces as f32),
            TextAlign::Justify => (start_x, 0.0),
        };
        for a in line {
            let aw = a.w + if matches!(a.kind, AtomKind::Space) { extra } else { 0.0 };
            if !a.ts.hidden {
                if let Some(bg) = a.ts.bg {
                    if !matches!(a.kind, AtomKind::Boxed(..) | AtomKind::Gap(Some(_))) {
                        let th = a.ts.size * 1.2;
                        self.items.push(Item::Rect { rect: Rect { x: cx, y: ly + (line_h - th) / 2.0, w: aw, h: th }, color: bg });
                    }
                }
            }
            match a.kind {
                AtomKind::Word(t) => {
                    if !a.ts.hidden {
                        self.items.push(Item::Text {
                            x: cx,
                            y: ly + (line_h - a.ts.size) / 2.0,
                            w: a.w,
                            text: t,
                            color: a.ts.color,
                            size: a.ts.size,
                            bold: a.ts.bold,
                            italic: a.ts.italic,
                            mono: a.ts.mono,
                            underline: a.ts.underline,
                            strike: a.ts.strike,
                            font: a.ts.font,
                        });
                    }
                }
                AtomKind::Space => {
                    // Le decorazioni continuano sugli spazi interni.
                    if a.ts.underline && !a.ts.hidden {
                        let ty = ly + (line_h - a.ts.size) / 2.0;
                        self.items.push(Item::Rect { rect: Rect { x: cx, y: ty + a.ts.size * 0.95, w: aw, h: (a.ts.size / 14.0).max(1.0) }, color: a.ts.color });
                    }
                }
                AtomKind::Boxed(mut items, mut links, _mt) => {
                    // Il bordo del margine inferiore poggia sul fondo della riga.
                    let dy = ly + line_h - a.ts.line_h;
                    for it in &mut items {
                        it.translate(cx, dy);
                    }
                    for l in &mut links {
                        l.rect.x += cx;
                        l.rect.y += dy;
                    }
                    self.items.extend(items);
                    self.links.extend(links);
                }
                AtomKind::Gap(Some(id)) => self.anchors.push((id, ly)),
                AtomKind::Gap(None) | AtomKind::Break => {}
            }
            if let Some(href) = &a.ts.link {
                if aw > 0.0 {
                    let rect = Rect { x: cx, y: ly, w: aw, h: line_h };
                    match self.links.last_mut() {
                        Some(l) if l.href == *href && (l.rect.x + l.rect.w - cx).abs() < 0.5 && l.rect.y == ly => l.rect.w += aw,
                        _ => self.links.push(Link { rect, href: href.clone() }),
                    }
                }
            }
            cx += aw;
        }
        line_h
    }

    fn marker(&self, n: NodeId, s: &ComputedStyle, x: f32, y: f32, out: &mut Vec<Item>) {
        let size = s.font_size;
        let lh = s.line_height_px();
        let ty = y + (lh - size) / 2.0;
        let kind = match s.list_style {
            ListStyle::Disc => Some(BulletKind::Disc),
            ListStyle::Circle => Some(BulletKind::Circle),
            ListStyle::Square => Some(BulletKind::Square),
            _ => None,
        };
        if let Some(kind) = kind {
            let b = size * 0.35;
            out.push(Item::Bullet { x: x - size * 0.9, y: ty + (size - b) / 2.0, size: b, kind, color: s.color });
            return;
        }
        // Numero: posizione tra i fratelli list-item, più l'attributo start di <ol>.
        let mut idx: i64 = 1;
        if let Some(p) = self.doc.parent(n) {
            if let Some(st) = self.doc.element(p).and_then(|e| e.attr("start")).and_then(|v| v.trim().parse::<i64>().ok()) {
                idx = st;
            }
            for &k in self.doc.children(p) {
                if k == n {
                    break;
                }
                if self.style(k).map_or(false, |ks| ks.display == Display::ListItem) {
                    idx += 1;
                }
            }
        }
        if let Some(v) = self.doc.element(n).and_then(|e| e.attr("value")).and_then(|v| v.trim().parse::<i64>().ok()) {
            idx = v;
        }
        let label = alloc::format!("{}.", counter_text(idx, s.list_style));
        let w = self.measure.width(&label, size, false, s.monospace);
        out.push(Item::Text {
            x: x - w - size * 0.4,
            y: ty,
            w,
            text: label,
            color: s.color,
            size,
            bold: false,
            italic: false,
            mono: s.monospace,
            underline: false,
            strike: false,
            font: 0,
        });
    }

    // --- Flexbox --------------------------------------------------------------------------------

    /// Figli che partecipano a flex e griglia: senza testo vuoto; gli assoluti vanno in attesa
    /// con la posizione statica all'inizio del contenitore.
    fn item_children(&mut self, n: NodeId, x: f32, y: f32) -> Vec<NodeId> {
        let mut out = Vec::new();
        for k in self.flow_children(n) {
            match &self.doc.node(k).data {
                NodeData::Text(t) if t.trim().is_empty() => {}
                NodeData::Element(_) if self.style(k).is_some_and(|ks| matches!(ks.position, Position::Absolute | Position::Fixed)) => {
                    self.abs.push(AbsPending { node: k, sx: x, sy: y, at: self.items.len() });
                }
                _ => out.push(k),
            }
        }
        out
    }

    fn flex(&mut self, n: NodeId, s: &ComputedStyle, x: f32, y: f32, w: f32, fixed_h: Option<f32>) -> f32 {
        let mut kids = self.item_children(n, x, y);
        kids.sort_by_key(|&k| self.style(k).map_or(0, |ks| ks.order));
        let row = matches!(s.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
        let reverse = matches!(s.flex_direction, FlexDirection::RowReverse | FlexDirection::ColumnReverse);
        if reverse {
            kids.reverse();
        }
        if !row {
            return self.flex_column(n, s, &kids, x, y, w, fixed_h);
        }
        let gap = s.column_gap;
        // Dimensione di base (bordo) e fattori di ogni elemento.
        struct It {
            node: NodeId,
            base: f32,
            min: f32,
            grow: f32,
            shrink: f32,
            ml: f32,
            mr: f32,
            mt: f32,
            mb: f32,
            size: f32,
        }
        let mut items: Vec<It> = Vec::new();
        for &k in &kids {
            if matches!(self.doc.node(k).data, NodeData::Text(_)) {
                // Testo diretto: elemento anonimo (lo si impagina come riga inline).
                let tw = self.text_width(k);
                items.push(It { node: k, base: tw.min(w), min: 0.0, grow: 0.0, shrink: 1.0, ml: 0.0, mr: 0.0, mt: 0.0, mb: 0.0, size: 0.0 });
                continue;
            }
            let Some(ks) = self.style(k) else { continue };
            let (hl, hr) = self.hbox(ks, w);
            let (cmin, cmax) = self.content_widths(k);
            let replaced = self.replaced_size(k, ks, w).map(|r| r.0);
            let base = match (ks.flex_basis, ks.width) {
                (Size::Lp(b), _) => b.resolve(w) + if ks.border_box { 0.0 } else { hl + hr },
                (Size::Auto, Size::Lp(wd)) => wd.resolve(w) + if ks.border_box { 0.0 } else { hl + hr },
                _ => replaced.unwrap_or(cmax) + hl + hr,
            };
            // Un elemento sostituito largo in percentuale si può stringere fino a zero (CSS Sizing 3 §5.2.2).
            let squeeze = replaced.is_some() && matches!(ks.width, Size::Lp(l) if l.pct != 0.0);
            let min_auto = if squeeze { 0.0 } else { replaced.unwrap_or(cmin).min(base) } + hl + hr;
            items.push(It {
                node: k,
                base,
                min: ks.min_width.resolve(w).max(if ks.overflow_hidden { 0.0 } else { min_auto.min(base.max(hl + hr)) }),
                grow: ks.flex_grow,
                shrink: ks.flex_shrink,
                ml: self.margin(ks, 3, w),
                mr: self.margin(ks, 1, w),
                mt: self.margin(ks, 0, w),
                mb: self.margin(ks, 2, w),
                size: 0.0,
            });
        }
        // Righe flex.
        let mut lines: Vec<core::ops::Range<usize>> = Vec::new();
        let mut start = 0;
        let mut used = 0.0;
        for i in 0..items.len() {
            let outer = items[i].base + items[i].ml + items[i].mr;
            if s.flex_wrap && i > start && used + gap + outer > w {
                lines.push(start..i);
                start = i;
                used = 0.0;
            }
            used += outer + if i > start { gap } else { 0.0 };
        }
        if start < items.len() {
            lines.push(start..items.len());
        }
        let mut cy = y;
        let row_gap = s.row_gap;
        for (li, r) in lines.iter().enumerate() {
            let line = &mut items[r.clone()];
            let gaps = gap * (line.len().saturating_sub(1)) as f32;
            let sum: f32 = line.iter().map(|i| i.base + i.ml + i.mr).sum::<f32>() + gaps;
            // Mentre si misura non c'è spazio da distribuire: conta solo la larghezza naturale.
            let free = if self.measuring { (w - sum).min(0.0) } else { w - sum };
            let total_grow: f32 = line.iter().map(|i| i.grow).sum();
            for it in line.iter_mut() {
                it.size = it.base;
            }
            if free > 0.0 && total_grow > 0.0 {
                for it in line.iter_mut() {
                    it.size += free * it.grow / total_grow.max(1.0).max(total_grow);
                }
            } else if free < 0.0 {
                // Riduzione proporzionale a shrink × base, rispettando i minimi (una passata con congelamento).
                let mut deficit = -free;
                for _ in 0..3 {
                    let scaled: f32 = line.iter().filter(|i| i.size > i.min).map(|i| i.shrink * i.base).sum();
                    if scaled <= 0.0 || deficit <= 0.01 {
                        break;
                    }
                    let mut taken = 0.0;
                    for it in line.iter_mut().filter(|i| i.size > i.min) {
                        let want = deficit * it.shrink * it.base / scaled;
                        let new = (it.size - want).max(it.min);
                        taken += it.size - new;
                        it.size = new;
                    }
                    deficit -= taken;
                }
            }
            // Altezze: prima passata in buffer per misurare.
            let mut heights = Vec::new();
            for it in line.iter() {
                let h = if matches!(self.doc.node(it.node).data, NodeData::Text(_)) {
                    let (_, _, h) = self.buffered(|t| t.inline_run(n, &[it.node], 0.0, 0.0, it.size, false));
                    h
                } else {
                    let (_, _, h) = self.buffered(|t| t.block_box(it.node, 0.0, it.size, 0.0, Opts { width: Some(it.size), ..Opts::default() }, false));
                    h
                };
                heights.push(h);
            }
            let cross = match fixed_h {
                Some(h) if lines.len() == 1 => h,
                _ => line.iter().zip(&heights).map(|(i, h)| h + i.mt + i.mb).fold(0.0, f32::max),
            };
            let used: f32 = line.iter().map(|i| i.size + i.ml + i.mr).sum::<f32>() + gaps;
            let free = if self.measuring { 0.0 } else { (w - used).max(0.0) };
            let k = line.len() as f32;
            let (mut cx, between) = match s.justify_content {
                Justify::Start => (x, 0.0),
                Justify::End => (x + free, 0.0),
                Justify::Center => (x + free / 2.0, 0.0),
                Justify::SpaceBetween if k > 1.0 => (x, free / (k - 1.0)),
                Justify::SpaceBetween => (x, 0.0),
                Justify::SpaceAround => (x + free / k / 2.0, free / k),
                Justify::SpaceEvenly => (x + free / (k + 1.0), free / (k + 1.0)),
            };
            if reverse && s.justify_content == Justify::Start {
                cx = x + free;
            }
            for (it, h) in line.iter().zip(heights) {
                cx += it.ml;
                let ks = self.style(it.node);
                let align = ks.and_then(|ks| ks.align_self).unwrap_or(s.align_items);
                let auto_h = ks.map_or(true, |ks| ks.height == Size::Auto);
                let (top, force) = match align {
                    Align::Stretch if auto_h => (cy + it.mt, Some(cross - it.mt - it.mb)),
                    Align::End => (cy + cross - h - it.mb, None),
                    Align::Center => (cy + (cross - h - it.mt - it.mb) / 2.0 + it.mt, None),
                    _ => (cy + it.mt, None),
                };
                if matches!(self.doc.node(it.node).data, NodeData::Text(_)) {
                    self.inline_run(n, &[it.node], cx, top, it.size, false);
                } else {
                    self.block_box(it.node, cx, it.size, top, Opts { width: Some(it.size), height: force, shrink: false }, false);
                }
                cx += it.size + it.mr + gap + between;
            }
            cy += cross;
            if li + 1 < lines.len() {
                cy += row_gap;
            }
        }
        fixed_h.unwrap_or(cy - y)
    }

    fn flex_column(&mut self, n: NodeId, s: &ComputedStyle, kids: &[NodeId], x: f32, y: f32, w: f32, fixed_h: Option<f32>) -> f32 {
        let gap = s.row_gap;
        // Altezze naturali, poi distribuzione di grow se l'altezza del contenitore è definita.
        let mut heights = Vec::new();
        let mut widths = Vec::new();
        for &k in kids {
            if matches!(self.doc.node(k).data, NodeData::Text(_)) {
                let (_, _, h) = self.buffered(|t| t.inline_run(n, &[k], 0.0, 0.0, w, false));
                heights.push(h);
                widths.push(w);
                continue;
            }
            let ks = self.style(k).unwrap();
            let align = ks.align_self.unwrap_or(s.align_items);
            let bw = if align == Align::Stretch && ks.width == Size::Auto {
                w - self.margin(ks, 3, w) - self.margin(ks, 1, w)
            } else {
                let (hl, hr) = self.hbox(ks, w);
                match ks.width {
                    Size::Lp(l) => l.resolve(w) + if ks.border_box { 0.0 } else { hl + hr },
                    Size::Auto => {
                        let (_, max) = self.content_widths(k);
                        (max + hl + hr).min(w)
                    }
                }
            };
            let base = match ks.flex_basis {
                Size::Lp(b) if b.pct == 0.0 => Some(b.px),
                _ => None,
            };
            // `min-height: auto`: una base più piccola del contenuto (`flex: 1` = base 0) non
            // lo schiaccia, salvo `overflow` diverso da visible.
            let content = |t: &mut Self| t.buffered(|t| t.block_box(k, 0.0, bw, 0.0, Opts { width: Some(bw), ..Opts::default() }, false)).2;
            let h = match base {
                Some(b) if ks.overflow_hidden => b,
                Some(b) => b.max(content(self)),
                None => content(self),
            };
            heights.push(h);
            widths.push(bw);
        }
        let margins: Vec<(f32, f32)> = kids
            .iter()
            .map(|&k| self.style(k).filter(|_| self.doc.element(k).is_some()).map_or((0.0, 0.0), |ks| (self.margin(ks, 0, w), self.margin(ks, 2, w))))
            .collect();
        let used: f32 = heights.iter().sum::<f32>() + margins.iter().map(|m| m.0 + m.1).sum::<f32>() + gap * kids.len().saturating_sub(1) as f32;
        // `min-height` più alta del contenuto (`min-h-screen`): lo spazio in più va a chi cresce,
        // così il piè di pagina resta in fondo. Bordi e padding li toglie già il box.
        let min = s.min_height.px - if s.border_box { let (t, b) = self.vbox(s, w); t + b } else { 0.0 };
        let fixed_h = fixed_h.or_else(|| (s.min_height.pct == 0.0 && min > used).then_some(min));
        if let Some(fh) = fixed_h {
            let free = fh - used;
            let grows: Vec<f32> = kids.iter().map(|&k| self.style(k).filter(|_| self.doc.element(k).is_some()).map_or(0.0, |ks| ks.flex_grow)).collect();
            let tg: f32 = grows.iter().sum();
            if free > 0.0 && tg > 0.0 {
                for (h, g) in heights.iter_mut().zip(&grows) {
                    *h += free * g / tg;
                }
            }
        }
        let total: f32 = heights.iter().sum::<f32>() + margins.iter().map(|m| m.0 + m.1).sum::<f32>() + gap * kids.len().saturating_sub(1) as f32;
        let free = fixed_h.map_or(0.0, |fh| (fh - total).max(0.0));
        let mut cy = match s.justify_content {
            Justify::End => y + free,
            Justify::Center => y + free / 2.0,
            _ => y,
        };
        for (i, &k) in kids.iter().enumerate() {
            cy += margins[i].0;
            if matches!(self.doc.node(k).data, NodeData::Text(_)) {
                self.inline_run(n, &[k], x, cy, w, false);
            } else {
                let ks = self.style(k).unwrap();
                let align = ks.align_self.unwrap_or(s.align_items);
                let ml = self.margin(ks, 3, w);
                let bx = match align {
                    Align::Center => x + (w - widths[i]) / 2.0,
                    Align::End => x + w - widths[i],
                    _ => x + ml,
                };
                self.block_box(k, bx, widths[i], cy, Opts { width: Some(widths[i]), height: Some(heights[i]), shrink: false }, false);
            }
            cy += heights[i] + margins[i].1 + gap;
        }
        if !kids.is_empty() {
            cy -= gap;
        }
        fixed_h.unwrap_or(cy - y)
    }

    fn text_width(&self, n: NodeId) -> f32 {
        let s = self.doc.parent(n).and_then(|p| self.style(p));
        let (Some(s), NodeData::Text(t)) = (s, &self.doc.node(n).data) else { return 0.0 };
        // Parola per parola come la riga inline: la misura intera può essere più stretta
        // (arrotondamenti) e far andare a capo il testo diretto di un flex.
        let m = |w: &str| self.measure.width(w, s.font_size, s.bold(), s.monospace);
        let words = t.split_ascii_whitespace();
        let n = words.clone().count();
        words.map(m).sum::<f32>() + m(" ") * n.saturating_sub(1) as f32 + 0.5
    }

    // --- Tabelle --------------------------------------------------------------------------------

    fn table(&mut self, n: NodeId, x: f32, y: f32, w: f32) -> f32 {
        let ts = self.style(n).unwrap();
        let spacing = if ts.border_collapse { 0.0 } else { ts.table_spacing };
        let mut rows: Vec<NodeId> = Vec::new();
        let mut captions: Vec<NodeId> = Vec::new();
        for k in self.flow_children(n) {
            let Some(ks) = self.style(k) else { continue };
            if self.doc.element(k).map_or(false, |e| e.name == "caption") {
                captions.push(k);
                continue;
            }
            match ks.display {
                Display::TableRow => rows.push(k),
                Display::TableGroup | Display::Block => {
                    for r in self.flow_children(k) {
                        if self.style(r).map_or(false, |rs| rs.display == Display::TableRow) {
                            rows.push(r);
                        }
                    }
                }
                _ => {}
            }
        }
        // Celle con la loro posizione (riga, colonna, estensioni): `rowspan` occupa le righe sotto.
        struct Cell {
            node: NodeId,
            r: usize,
            c: usize,
            cs: usize,
            rs: usize,
        }
        let attr_n = |this: &Self, c: NodeId, k: &str| this.doc.element(c).and_then(|e| e.attr(k)).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
        let mut cells: Vec<Cell> = Vec::new();
        let mut occ: Vec<Vec<bool>> = alloc::vec![Vec::new(); rows.len()];
        for (ri, &r) in rows.iter().enumerate() {
            let mut col = 0;
            for c in self.flow_children(r).into_iter().filter(|&c| self.doc.element(c).is_some()) {
                while occ[ri].get(col).copied().unwrap_or(false) {
                    col += 1;
                }
                let (cs, rs) = (attr_n(self, c, "colspan"), attr_n(self, c, "rowspan").min(rows.len() - ri));
                for rr in ri..ri + rs {
                    if occ[rr].len() < col + cs {
                        occ[rr].resize(col + cs, false);
                    }
                    for cc in col..col + cs {
                        occ[rr][cc] = true;
                    }
                }
                cells.push(Cell { node: c, r: ri, c: col, cs, rs });
                col += cs;
            }
        }
        let ncols = cells.iter().map(|c| c.c + c.cs).max().unwrap_or(0);
        let mut y_cur = y;
        for c in captions {
            y_cur += self.block_box(c, x, w, y_cur, Opts::default(), false);
        }
        if ncols == 0 {
            return y_cur - y;
        }
        let mut cmin = alloc::vec![0.0f32; ncols];
        let mut cmax = alloc::vec![0.0f32; ncols];
        let mut contrib: Vec<(f32, f32)> = Vec::new();
        for cell in &cells {
            let cs = self.style(cell.node).unwrap();
            let (hl, hr) = self.hbox(cs, w);
            let (mn, mx) = self.content_widths(cell.node);
            let (mut mn, mut mx) = (mn + hl + hr, mx + hl + hr);
            if let Size::Lp(l) = cs.width {
                if l.pct == 0.0 {
                    mx = (l.px + hl + hr).max(mn);
                    mn = mn.max(mx.min(mn));
                }
            }
            contrib.push((mn, mx));
            if cell.cs == 1 {
                cmin[cell.c] = cmin[cell.c].max(mn);
                cmax[cell.c] = cmax[cell.c].max(mx);
            }
        }
        // Celle su più colonne: l'eccesso si divide in parti uguali.
        for (cell, &(mn, mx)) in cells.iter().zip(&contrib).filter(|(c, _)| c.cs > 1) {
            let span = cell.c..cell.c + cell.cs;
            let gaps = spacing * (cell.cs - 1) as f32;
            let k = cell.cs as f32;
            let (hmin, hmax): (f32, f32) = (cmin[span.clone()].iter().sum::<f32>() + gaps, cmax[span.clone()].iter().sum::<f32>() + gaps);
            for i in span {
                if mn > hmin {
                    cmin[i] += (mn - hmin) / k;
                }
                if mx > hmax {
                    cmax[i] += (mx - hmax) / k;
                }
            }
        }
        let spacing_total = spacing * (ncols + 1) as f32;
        let avail = (w - spacing_total).max(0.0);
        let specified = match ts.width {
            Size::Lp(l) => Some((l.resolve(w) - spacing_total).max(0.0)),
            Size::Auto => None,
        };
        let sum_min: f32 = cmin.iter().sum();
        let sum_max: f32 = cmax.iter().sum();
        let target = specified.unwrap_or(sum_max.min(avail)).max(sum_min);
        let widths: Vec<f32> = if sum_max <= target {
            let extra = target - sum_max;
            cmax.iter().map(|m| m + if sum_max > 0.0 { extra * m / sum_max } else { extra / ncols as f32 }).collect()
        } else {
            let span = (sum_max - sum_min).max(0.001);
            cmin.iter().zip(&cmax).map(|(a, b)| a + (target - sum_min) * (b - a) / span).collect()
        };
        let col_x = |col: usize| x + spacing + widths[..col].iter().sum::<f32>() + spacing * col as f32;
        let col_w = |c: &Cell| {
            let end = (c.c + c.cs).min(ncols);
            widths[c.c..end].iter().sum::<f32>() + spacing * (end - c.c).saturating_sub(1) as f32
        };
        // Altezze: prima le celle di una sola riga, poi l'eccesso di quelle su più righe va all'ultima.
        let mut heights = alloc::vec![0.0f32; rows.len()];
        let mut natural: Vec<f32> = Vec::new();
        for cell in &cells {
            let cw = col_w(cell);
            let (_, _, h) = self.buffered(|t| t.block_box(cell.node, 0.0, cw, 0.0, Opts { width: Some(cw), ..Opts::default() }, false));
            natural.push(h);
            if cell.rs == 1 {
                heights[cell.r] = heights[cell.r].max(h);
            }
        }
        for (cell, &h) in cells.iter().zip(&natural).filter(|(c, _)| c.rs > 1) {
            let have: f32 = heights[cell.r..cell.r + cell.rs].iter().sum::<f32>() + spacing * (cell.rs - 1) as f32;
            if h > have {
                heights[cell.r + cell.rs - 1] += h - have;
            }
        }
        y_cur += spacing;
        let mut row_y = Vec::with_capacity(rows.len());
        for &h in &heights {
            row_y.push(y_cur);
            y_cur += h + spacing;
        }
        for (ri, &r) in rows.iter().enumerate() {
            if let Some(rs) = self.style(r) {
                if !rs.background_color.is_transparent() {
                    self.items.push(Item::Rect { rect: Rect { x, y: row_y[ri], w: w.min(target + spacing_total), h: heights[ri] }, color: rs.background_color });
                }
            }
        }
        for cell in &cells {
            let h = heights[cell.r..cell.r + cell.rs].iter().sum::<f32>() + spacing * (cell.rs - 1) as f32;
            let cw = col_w(cell);
            self.block_box(cell.node, col_x(cell.c), cw, row_y[cell.r], Opts { width: Some(cw), height: Some(h), shrink: false }, false);
        }
        y_cur - y
    }
}

/// Collasso di due margini adiacenti (CSS 2.1 §8.3.1).
fn collapse(a: f32, b: f32) -> f32 {
    if a >= 0.0 && b >= 0.0 {
        a.max(b)
    } else if a < 0.0 && b < 0.0 {
        a.min(b)
    } else {
        a + b
    }
}

fn collapsible(ws: WhiteSpace) -> bool {
    matches!(ws, WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine)
}

fn border_items(s: &ComputedStyle, r: Rect, out: &mut Vec<Item>) {
    let (t, rt, b, l) = (s.border(0), s.border(1), s.border(2), s.border(3));
    let c = s.border_color;
    if t > 0.0 && !c[0].is_transparent() {
        out.push(Item::Rect { rect: Rect { x: r.x, y: r.y, w: r.w, h: t }, color: c[0] });
    }
    if b > 0.0 && !c[2].is_transparent() {
        out.push(Item::Rect { rect: Rect { x: r.x, y: r.y + r.h - b, w: r.w, h: b }, color: c[2] });
    }
    if l > 0.0 && !c[3].is_transparent() {
        out.push(Item::Rect { rect: Rect { x: r.x, y: r.y, w: l, h: r.h }, color: c[3] });
    }
    if rt > 0.0 && !c[1].is_transparent() {
        out.push(Item::Rect { rect: Rect { x: r.x + r.w - rt, y: r.y, w: rt, h: r.h }, color: c[1] });
    }
}

/// Testo del contatore di lista (CSS Counter Styles: decimal, alfabetici, romani).
pub fn counter_text(n: i64, style: ListStyle) -> String {
    match style {
        ListStyle::LowerAlpha | ListStyle::UpperAlpha if n > 0 => {
            let mut v = n;
            let mut s = Vec::new();
            while v > 0 {
                v -= 1;
                s.push((b'a' + (v % 26) as u8) as char);
                v /= 26;
            }
            let t: String = s.into_iter().rev().collect();
            if style == ListStyle::UpperAlpha {
                t.to_uppercase()
            } else {
                t
            }
        }
        ListStyle::LowerRoman | ListStyle::UpperRoman if n > 0 && n < 4000 => {
            const R: [(i64, &str); 13] = [
                (1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"),
                (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i"),
            ];
            let mut v = n;
            let mut s = String::new();
            for (k, r) in R {
                while v >= k {
                    s.push_str(r);
                    v -= k;
                }
            }
            if style == ListStyle::UpperRoman {
                s.to_uppercase()
            } else {
                s
            }
        }
        _ => n.to_string(),
    }
}
