//! Valori calcolati di CSS: tipi, stile di un elemento, lettura di sfumature, posizioni e ombre.

use super::grid::{GridLine, GridStyle};
use super::motion::{Plan, Turn};
use super::props::angle;
use super::syntax::{Cv, Tok};
use super::color::{method, modern, How, Space};
use super::values::{parse_color, parse_lp, split_commas, Color, Lp, UnitCtx};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use crate::font::Tag;

/// Proprietà personalizzate (`--x`) con i valori già sostituiti.
pub type Custom = BTreeMap<String, Rc<Vec<Cv>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    None,
    Block,
    Inline,
    InlineBlock,
    ListItem,
    Flex,
    InlineFlex,
    Table,
    TableRow,
    TableCell,
    /// `tbody`, `thead`, `tfoot`.
    TableGroup,
    TableHead,
    TableFoot,
    /// `col` e `colgroup`: solo larghezze.
    TableCol,
    Caption,
    InlineTable,
    Contents,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    /// `auto` (per `max-*`: nessun limite; per `min-*` dei figli flex: il minimo del contenuto).
    Auto,
    Lp(Lp),
    /// `min-content`, `max-content`, `fit-content`.
    Min,
    Max,
    Fit,
    /// `stretch`, `-webkit-fill-available`.
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    Pre,
    Nowrap,
    PreWrap,
    PreLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
    /// Controlli non ritoccati dalla pagina: una linea sola di 1 px, qualunque sia la larghezza.
    Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
    /// `stretch` e `normal` di `align-content` e della griglia.
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Stretch,
    Start,
    End,
    Center,
    Baseline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    /// `01`, `02`…
    Zero,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    /// Triangolo di `<summary>`: chiuso (false) o aperto.
    Disclosure(bool),
    LowerGreek,
    /// Segno dato come testo (`"– "`).
    Mark(Rc<str>),
}

impl ListStyle {
    pub const NAMES: [(&'static str, ListStyle); 15] = [
        ("none", ListStyle::None), ("disc", ListStyle::Disc), ("circle", ListStyle::Circle), ("square", ListStyle::Square), ("decimal", ListStyle::Decimal),
        ("decimal-leading-zero", ListStyle::Zero), ("lower-alpha", ListStyle::LowerAlpha), ("lower-latin", ListStyle::LowerAlpha), ("upper-alpha", ListStyle::UpperAlpha),
        ("upper-latin", ListStyle::UpperAlpha), ("lower-roman", ListStyle::LowerRoman), ("upper-roman", ListStyle::UpperRoman), ("lower-greek", ListStyle::LowerGreek),
        ("disclosure-closed", ListStyle::Disclosure(false)), ("disclosure-open", ListStyle::Disclosure(true)),
    ];

    /// Il tipo che si chiama così; gli altri contatori con un nome contano in cifre.
    pub fn named(k: &str) -> ListStyle {
        Self::NAMES.into_iter().find(|n| n.0 == k).map_or(ListStyle::Decimal, |n| n.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Absolute,
    Fixed,
    Sticky,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineHeight {
    Normal,
    Number(f32),
    Px(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextTransform {
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

/// Sfumatura come dichiarata: posizioni delle fermate risolte dal layout sulla sua lunghezza.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    /// 0 lineare, 1 radiale, 2 conica.
    pub kind: u8,
    /// Gradi CSS (0 = verso l'alto, 180 = verso il basso).
    pub angle: f32,
    /// Verso un angolo (`to top right`): la direzione segue le proporzioni del riquadro.
    pub corner: bool,
    /// Centro delle radiali e delle coniche.
    pub at: (Lp, Lp),
    pub circle: bool,
    /// 0 angolo più lontano, 1 lato più vicino, 2 angolo più vicino, 3 lato più lontano, 4 raggi dati.
    pub extent: u8,
    pub radii: (Lp, Lp),
    pub repeat: bool,
    pub stops: Vec<(Option<Lp>, Color)>,
    /// Lo spazio in cui si sfuma, se non è sRGB.
    pub how: Option<How>,
}

/// Strato di `background-image`.
#[derive(Debug, Clone, PartialEq)]
pub enum BgImage {
    None,
    Grad(Gradient),
    Url(String),
}

/// Strati di uno sfondo o di una maschera; gli elenchi più corti si ripetono.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layers {
    pub image: Vec<BgImage>,
    pub size: Vec<BgSize>,
    pub pos: Vec<(Lp, Lp)>,
    pub repeat: Vec<(bool, bool)>,
    /// Solo per le maschere: ritaglio (0 bordo, 1 padding, 2 contenuto) e unione con gli strati
    /// sotto (0 somma, 1 sottrae, 2 interseca, 3 esclude).
    pub clip: Vec<u8>,
    pub op: Vec<u8>,
}

/// `background-size`: `Fit(true)` = cover, `Fit(false)` = contain; `None` nelle misure = auto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BgSize {
    Fit(bool),
    Wh(Option<Lp>, Option<Lp>),
}

/// Con che cosa si riempie o si traccia una forma SVG.
#[derive(Debug, Clone, PartialEq)]
pub enum SvgPaint {
    None,
    /// `currentcolor`.
    Current,
    Color(Color),
    /// `url(#id)` e il colore di riserva.
    Url(String, Option<Color>),
    /// Riempimento (o tratto, se vero) della linea di cui si disegna la freccia.
    Context(bool),
}

/// Proprietà delle forme SVG che si ereditano.
#[derive(Debug, Clone, PartialEq)]
pub struct Ink {
    pub fill: SvgPaint,
    pub stroke: SvgPaint,
    pub fill_op: f32,
    pub stroke_op: f32,
    /// `fill-rule` e `clip-rule`: pari-dispari.
    pub even: bool,
    pub clip_even: bool,
    pub width: Lp,
    /// `butt`, `round`, `square`; `miter`, `round`, `bevel`.
    pub cap: u8,
    pub join: u8,
    pub miter: f32,
    pub dash: Vec<Lp>,
    pub dash_at: Lp,
    /// `text-anchor`: 0 inizio, 1 centro, 2 fine.
    pub anchor: u8,
    /// `paint-order`: prima il tratto, poi il riempimento.
    pub stroke_first: bool,
    /// `marker-start`, `marker-mid`, `marker-end`: riferimenti.
    pub markers: [Option<Rc<str>>; 3],
}

/// Proprietà delle forme SVG che non si ereditano.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgOwn {
    pub stop: Color,
    pub stop_op: f32,
    pub flood: Color,
    pub flood_op: f32,
    /// `vector-effect: non-scaling-stroke`.
    pub fixed_stroke: bool,
    /// `dominant-baseline`: 0 alfabetica, 1 a metà della x, 2 centrale, 3 appesa, 4 in cima, 5 in fondo.
    pub baseline: u8,
    /// `transform-box: fill-box`.
    pub fill_box: bool,
    /// `mask-type: alpha`.
    pub mask_alpha: bool,
}

/// `clip-path`.
#[derive(Debug, Clone, PartialEq)]
pub enum ClipShape {
    Url(String),
    /// Distanze dai lati (alto, destra, basso, sinistra) e raggi.
    Inset([Lp; 4], [(Lp, Lp); 4]),
    /// Raggi (`None`: 0 lato più vicino, 1 più lontano) e centro.
    Ellipse([Result<Lp, u8>; 2], bool, (Lp, Lp)),
    /// Regola pari-dispari e vertici.
    Polygon(bool, Vec<(Lp, Lp)>),
    Path(bool, String),
}

/// `vertical-align`; `Len`: percentuale dell'interlinea.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VAlign {
    Baseline,
    Sub,
    Super,
    Middle,
    TextTop,
    TextBottom,
    Top,
    Bottom,
    Len(Lp),
}

/// Valore condiviso, che si copia solo quando uno lo cambia.
#[derive(Debug, Clone, Default)]
pub struct Own<T>(Rc<T>);

impl<T> core::ops::Deref for Own<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> core::ops::DerefMut for Own<T> {
    fn deref_mut(&mut self) -> &mut T {
        Rc::make_mut(&mut self.0)
    }
}

impl<T: PartialEq> PartialEq for Own<T> {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.0, &o.0) || self.0 == o.0
    }
}

/// Nomi di `mix-blend-mode`, nell'ordine usato dal disegno.
pub const BLENDS: [&str; 17] = [
    "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion",
    "hue", "saturation", "color", "luminosity", "plus-lighter",
];

/// `filter`: sfocatura in px, funzioni di colore e opacità (identità: 0 per blur/gray/sepia/invert, 1 per gli altri).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter {
    pub blur: f32,
    pub gray: f32,
    pub sepia: f32,
    pub invert: f32,
    pub bright: f32,
    pub contrast: f32,
    pub saturate: f32,
    /// `hue-rotate`, gradi.
    pub hue: f32,
    pub fade: f32,
    /// `drop-shadow`: la sfocatura è la deviazione.
    pub shadow: Option<Shadow>,
}

impl Filter {
    pub const NONE: Filter = Filter { blur: 0.0, gray: 0.0, sepia: 0.0, invert: 0.0, bright: 1.0, contrast: 1.0, saturate: 1.0, hue: 0.0, fade: 1.0, shadow: None };

    /// Cambia al più la trasparenza.
    pub fn clear(&self) -> bool {
        Filter { fade: 1.0, ..*self } == Filter::NONE
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub inset: bool,
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// Posizione a uno o due valori (`center`, `right 10px`, `50% 20%`): percentuali sullo spazio libero.
pub(super) fn parse_pos(v: &[&Cv], ctx: &UnitCtx) -> (Lp, Lp) {
    let pct = Lp::pct;
    let (mut x, mut y): (Option<Lp>, Option<Lp>) = (None, None);
    let mut last: Option<(bool, bool)> = None; // ultimo lato nominato: (orizzontale, dalla fine)
    for c in v {
        if let Cv::Tok(Tok::Ident(i)) = c {
            match i.to_ascii_lowercase().as_str() {
                "left" => (x, last) = (Some(pct(0.0)), Some((true, false))),
                "right" => (x, last) = (Some(pct(100.0)), Some((true, true))),
                "top" => (y, last) = (Some(pct(0.0)), Some((false, false))),
                "bottom" => (y, last) = (Some(pct(100.0)), Some((false, true))),
                "center" => {
                    if x.is_none() && !matches!(last, Some((false, _))) { x = Some(pct(50.0)) } else if y.is_none() { y = Some(pct(50.0)) } else { x.get_or_insert(pct(50.0)); }
                    last = None;
                }
                _ => {}
            }
        } else if let Some(l) = parse_lp(c, ctx) {
            match last.take() {
                // Distanza dal lato nominato (sintassi a tre o quattro valori).
                Some((h, end)) if v.len() > 2 => {
                    let l = if end { Lp::new(-l.px, 100.0 - l.pct) } else { l };
                    if h { x = Some(l) } else { y = Some(l) }
                }
                Some((false, _)) => x = Some(l),
                _ if x.is_none() => x = Some(l),
                _ => y = Some(l),
            }
        }
    }
    (x.unwrap_or(pct(50.0)), y.unwrap_or(pct(50.0)))
}

/// `linear-gradient(...)`, `radial-gradient(...)`, `conic-gradient(...)` e le forme `repeating-`.
pub(super) fn parse_gradient(f: &str, args: &[Cv], ctx: &UnitCtx, cur: Color) -> Option<Gradient> {
    let kind = if f.contains("radial") { 1 } else if f.contains("conic") { 2 } else { 0 };
    let half = Lp::pct(50.0);
    let mut g = Gradient { kind, angle: if kind == 2 { 0.0 } else { 180.0 }, corner: false, at: (half, half), circle: false, extent: 0, radii: (Lp::ZERO, Lp::ZERO), repeat: f.contains("repeating"), stops: Vec::new(), how: None };
    let parts = split_commas(args);
    let mut first = 0;
    if let Some(p) = parts.first() {
        let toks: Vec<&Cv> = p.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
        let at = toks.iter().position(|c| matches!(c, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("at")));
        if let Some(i) = at {
            let at = &toks[i + 1..];
            g.at = parse_pos(at.split(|c| matches!(c, Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("in"))).next().unwrap_or(at), ctx);
            first = 1;
        }
        let head = &toks[..at.unwrap_or(toks.len())];
        let word = |k: &str| head.iter().any(|c| matches!(c, Cv::Tok(Tok::Ident(x)) if x.eq_ignore_ascii_case(k)));
        if kind == 1 {
            let lens: Vec<Lp> = head.iter().filter_map(|c| parse_lp(c, ctx)).collect();
            g.circle = word("circle") || (lens.len() == 1 && !word("ellipse"));
            if let Some(&a) = lens.first().filter(|_| parse_color(p, cur).is_none() && head.iter().all(|c| !matches!(c, Cv::Func(..)) || parse_lp(c, ctx).is_some())) {
                g.extent = 4;
                g.radii = (a, lens.get(1).copied().unwrap_or(a));
                first = 1;
            }
            for (i, k) in ["farthest-corner", "closest-side", "closest-corner", "farthest-side"].iter().enumerate() {
                if word(k) {
                    g.extent = i as u8;
                    first = 1;
                }
            }
            if word("circle") || word("ellipse") {
                first = 1;
            }
        } else if let Some(a) = head.iter().find_map(|c| angle(c)).filter(|_| head.len() == 1 || word("from") || word("in")) {
            g.angle = a;
            first = 1;
        } else if word("to") {
            g.angle = match (word("top"), word("bottom"), word("left"), word("right")) {
                (true, _, true, _) => 315.0,
                (true, _, _, true) => 45.0,
                (_, true, true, _) => 225.0,
                (_, true, _, true) => 135.0,
                (true, ..) => 0.0,
                (_, _, true, _) => 270.0,
                (_, _, _, true) => 90.0,
                _ => 180.0,
            };
            g.corner = g.angle % 90.0 != 0.0;
            first = 1;
        } else if kind == 0 && head.len() == 1 {
            // Vecchia sintassi `-webkit-linear-gradient(top, …)`: dal lato nominato.
            for (k, a) in [("top", 180.0), ("bottom", 0.0), ("left", 90.0), ("right", 270.0)] {
                if word(k) {
                    g.angle = a;
                    first = 1;
                }
            }
        }
        g.how = method(p);
        if g.how.is_some() {
            first = 1;
        }
    }
    for p in &parts[first..] {
        let mut pos: Vec<Lp> = Vec::new();
        let mut col: Vec<Cv> = Vec::new();
        for c in p.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
            let deg = if kind == 2 { angle(c).map(|a| Lp::pct(a / 3.6)) } else { None };
            match deg.or_else(|| parse_lp(c, ctx)) {
                Some(l) => pos.push(l),
                None => col.push(c.clone()),
            }
        }
        let Some(c) = parse_color(&col, cur) else { continue };
        if g.how.is_none() {
            g.how = modern(&col, cur);
        }
        g.stops.push((pos.first().copied(), c));
        if let Some(&p2) = pos.get(1) {
            g.stops.push((Some(p2), c));
        }
    }
    g.how = g.how.filter(|h| *h != (Space::Srgb, 0));
    (g.stops.len() >= 2).then_some(g)
}

/// Tutte le ombre di `box-shadow`, dalla prima (quella sopra); quelle invisibili si saltano.
pub(super) fn parse_shadows(v: &[Cv], ctx: &UnitCtx, cur: Color) -> Option<Vec<Shadow>> {
    let mut out = Vec::new();
    for part in split_commas(v) {
        let mut col: Vec<Cv> = Vec::new();
        let (mut lens, mut inset) = (Vec::new(), false);
        for c in part.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
            match c {
                Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("inset") => inset = true,
                c => match parse_lp(c, ctx) {
                    Some(l) => lens.push(l.px),
                    None => col.push(c.clone()),
                },
            }
        }
        let g = |i: usize| lens.get(i).copied().unwrap_or(0.0);
        let color = if col.is_empty() { cur } else { parse_color(&col, cur)? };
        if lens.len() < 2 {
            return None;
        }
        if color.a > 0 {
            out.push(Shadow { inset, dx: g(0), dy: g(1), blur: g(2).max(0.0), spread: g(3), color });
        }
    }
    Some(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    /// Contesto di formattazione proprio (`display: flow-root`, `contain`…).
    pub flow_root: bool,
    pub position: Position,
    pub float: bool,
    /// Float a destra (`float: right`), altrimenti a sinistra.
    pub float_right: bool,
    /// `clear`: (sinistra, destra).
    pub clear: (bool, bool),
    pub visibility_hidden: bool,
    pub color: Color,
    pub background_color: Color,
    /// Strati dello sfondo, dal primo (quello sopra); le altre liste si ripetono se più corte.
    pub bg: Layers,
    /// `background-clip`: 0 bordo, 1 padding, 2 contenuto, 3 testo.
    pub bg_clip: u8,
    pub mask: Layers,
    pub font_size: f32,
    /// La misura viene ancora dal `medium` iniziale; e se vi è applicata la riduzione del monospazio.
    pub size_kw: bool,
    pub mono13: bool,
    pub font_weight: u16,
    pub italic: bool,
    pub font_family: Rc<Vec<String>>,
    /// `font-stretch`, in percento.
    pub font_stretch: f32,
    /// `font-variation-settings`.
    pub font_axes: Rc<Vec<(Tag, f32)>>,
    /// Funzioni OpenType accese (1) o spente (0), in ordine di importanza: il terzo numero dice da
    /// quale proprietà vengono.
    pub font_features: Rc<Vec<(Tag, u16, u8)>>,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    /// Allineamento dei blocchi figli (`<center>`, `align=…`): 0 nessuno, 1 centro, 2 destra.
    pub align_blocks: u8,
    pub vertical_align: VAlign,
    pub underline: bool,
    pub line_through: bool,
    /// `text-decoration-color` (None = colore del testo).
    pub deco_color: Option<Color>,
    pub text_shadow: Option<Shadow>,
    pub white_space: WhiteSpace,
    /// `text-wrap: balance`: righe di lunghezza simile.
    pub balance: bool,
    pub text_transform: TextTransform,
    pub text_indent: Lp,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    /// `overflow-wrap`: 0 normale, 1 break-word, 2 anywhere.
    pub overflow_wrap: u8,
    pub break_all: bool,
    pub ellipsis: bool,
    /// `-webkit-line-clamp` (0 = nessuno).
    pub line_clamp: u32,
    /// Ordine: alto, destra, basso, sinistra.
    pub margin: [Size; 4],
    pub padding: [Lp; 4],
    pub border_width: [f32; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Color; 4],
    /// Raggi: alto a sinistra, alto a destra, basso a destra, basso a sinistra.
    /// Raggi degli angoli, orizzontale e verticale.
    pub radius: [(Lp, Lp); 4],
    /// `outline`: larghezza, distanza, colore.
    pub outline: (f32, f32, Color),
    pub outline_style: BorderStyle,
    pub width: Size,
    pub height: Size,
    /// `aspect-ratio` (larghezza / altezza).
    pub aspect: Option<f32>,
    pub min_width: Size,
    pub max_width: Size,
    pub min_height: Size,
    pub max_height: Size,
    pub border_box: bool,
    pub flex_direction: FlexDirection,
    pub flex_wrap: bool,
    pub wrap_reverse: bool,
    pub justify_content: Justify,
    pub align_content: Justify,
    pub justify_items: Align,
    pub justify_self: Option<Align>,
    pub align_items: Align,
    pub align_self: Option<Align>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Size,
    pub row_gap: Lp,
    pub column_gap: Lp,
    /// `border-collapse: collapse` e `border-spacing` (ereditati).
    pub border_collapse: bool,
    /// Orizzontale e verticale.
    pub table_spacing: (f32, f32),
    pub table_fixed: bool,
    pub caption_bottom: bool,
    /// `z-index` (None = auto). Vale per i box assoluti/fissi.
    pub z_index: Option<i32>,
    /// `display: grid` (il tipo di visualizzazione resta `Flex`: il layout sceglie con questo).
    pub is_grid: bool,
    pub grid: Own<GridStyle>,
    /// Posizione dell'elemento nella griglia: colonna inizio/fine, riga inizio/fine.
    pub grid_item: [GridLine; 4],
    pub order: i32,
    pub list_style: ListStyle,
    pub list_inside: bool,
    pub list_image: Option<Rc<BgImage>>,
    /// I margini sopra e sotto sono quelli di serie, che le celle e le pagine vecchie ignorano (`qem`).
    pub soft: [bool; 2],
    /// `content-visibility`: 0 visible, 1 auto, 2 hidden (dentro è come vuoto).
    pub skips: u8,
    /// Un'immagine che manca: al suo posto si impagina quello che ha dentro (`made::stand_in`).
    pub stand: bool,
    pub opacity: f32,
    pub shadows: Vec<Shadow>,
    pub anim: Own<Plan>,
    pub trans: Own<Plan>,
    /// `translate`, `rotate`, `scale`, e le funzioni di `transform`, attorno a `origin`.
    pub moved: Option<Turn>,
    pub spun: Option<Turn>,
    pub sized: Option<Turn>,
    pub turns: Rc<[Turn]>,
    pub origin: (Lp, Lp),
    /// `backface-visibility: hidden`; `transform-style: preserve-3d`; mostra il retro (contando chi la contiene).
    pub backface: bool,
    pub preserve: bool,
    pub flip: bool,
    /// Un movimento in corso vuole un gruppo suo (1), e muove anche la posizione (2).
    pub moving: u8,
    pub filter: Option<Filter>,
    /// `filter: url(#id)`.
    pub filter_url: Option<String>,
    /// `mix-blend-mode`, come indice in `BLENDS`.
    pub blend: u8,
    pub ink: Ink,
    pub svg: SvgOwn,
    pub top: Size,
    pub left: Size,
    pub right: Size,
    pub bottom: Size,
    /// `overflow` orizzontale e verticale: 0 visibile, 1 nascosto, 2 auto, 3 sempre con le barre.
    pub overflow: [u8; 2],
    /// `object-fit`: 0 fill, 1 contain, 2 cover, 3 none, 4 scale-down.
    pub object_fit: u8,
    /// `image-rendering`: da 2 in su si vedono i quadretti di un'immagine ingrandita.
    pub rendering: u8,
    pub object_pos: (Lp, Lp),
    /// `pointer-events: none` e `cursor` (0 auto, 1 mano, 2 testo, 3 freccia, 4 spostamento, 5 vietato).
    /// `scrollbar-width: none`.
    pub bar_none: bool,
    pub pointer_none: bool,
    pub cursor: u8,
    /// Colore del cursore di scrittura e dei controlli scelti (`None` = quello di sempre).
    pub caret: Option<Color>,
    pub accent: Option<Color>,
    pub no_select: bool,
    /// Contesto di impilamento proprio (`isolation`, `will-change`, `contain`…).
    pub isolate: bool,
    /// `columns`: numero (0 = auto) e larghezza (0 = auto).
    pub columns: (u32, f32),
    /// Era in linea prima di diventare blocco (`float`, `position: absolute`): posizione statica.
    pub was_inline: bool,
    /// I figli diventano blocchi (contenitori flex e griglia, anche attraverso `display: contents`).
    pub blockify: bool,
    /// `container-type`: 0 nessuno, 1 larghezza, 2 entrambe; e i suoi nomi.
    pub container: u8,
    pub container_name: Vec<String>,
    /// Interno del contenitore più vicino, per larghezza e per altezza: lo sentono i figli.
    pub room: (f32, f32),
    /// `clip`/`clip-path` che non lascia vedere nulla (testo per i soli lettori di schermo).
    pub clip_all: bool,
    pub clip_path: Option<Rc<ClipShape>>,
    /// `content` degli pseudo-elementi (None = `normal`).
    pub content: Option<Rc<Vec<Cv>>>,
    /// `counter-reset`, `counter-increment`, `counter-set`.
    pub counters: [Option<Rc<Vec<(String, i32)>>>; 3],
    /// `appearance: none`: caselle e pallini senza il disegno di sistema.
    pub no_appearance: bool,
    /// Casella o pallino disegnati dal sistema: spazio interno e bordo non contano.
    pub tick: bool,
    pub custom: Rc<Custom>,
}

impl ComputedStyle {
    /// Valori iniziali (stile del nodo radice prima delle regole).
    pub fn initial() -> Self {
        Self {
            display: Display::Inline,
            flow_root: false,
            position: Position::Static,
            float: false,
            float_right: false,
            clear: (false, false),
            visibility_hidden: false,
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            bg: Layers::default(),
            bg_clip: 0,
            mask: Layers::default(),
            font_size: 16.0,
            size_kw: true,
            mono13: false,
            font_weight: 400,
            italic: false,
            font_family: Rc::default(),
            font_stretch: 100.0,
            font_axes: Rc::default(),
            font_features: Rc::default(),
            line_height: LineHeight::Normal,
            text_align: TextAlign::Left,
            align_blocks: 0,
            vertical_align: VAlign::Baseline,
            underline: false,
            line_through: false,
            deco_color: None,
            text_shadow: None,
            white_space: WhiteSpace::Normal,
            balance: false,
            text_transform: TextTransform::None,
            text_indent: Lp::ZERO,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            overflow_wrap: 0,
            break_all: false,
            ellipsis: false,
            line_clamp: 0,
            margin: [Size::Lp(Lp::ZERO); 4],
            padding: [Lp::ZERO; 4],
            border_width: [3.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [Color::BLACK; 4],
            radius: [(Lp::ZERO, Lp::ZERO); 4],
            outline: (3.0, 0.0, Color::BLACK),
            outline_style: BorderStyle::None,
            width: Size::Auto,
            height: Size::Auto,
            aspect: None,
            min_width: Size::Auto,
            max_width: Size::Auto,
            min_height: Size::Auto,
            max_height: Size::Auto,
            border_box: false,
            flex_direction: FlexDirection::Row,
            flex_wrap: false,
            wrap_reverse: false,
            justify_content: Justify::Stretch,
            align_content: Justify::Stretch,
            justify_items: Align::Stretch,
            justify_self: None,
            align_items: Align::Stretch,
            align_self: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Size::Auto,
            row_gap: Lp::ZERO,
            column_gap: Lp::ZERO,
            border_collapse: false,
            table_spacing: (0.0, 0.0),
            table_fixed: false,
            caption_bottom: false,
            z_index: None,
            is_grid: false,
            grid: Own::default(),
            grid_item: Default::default(),
            order: 0,
            list_style: ListStyle::Disc,
            list_image: None,
            soft: [false; 2],
            skips: 0,
            stand: false,
            list_inside: false,
            opacity: 1.0,
            shadows: Vec::new(),
            anim: Own::default(),
            trans: Own::default(),
            moved: None,
            spun: None,
            sized: None,
            turns: Rc::from([]),
            origin: (Lp::pct(50.0), Lp::pct(50.0)),
            backface: false,
            preserve: false,
            flip: false,
            moving: 0,
            filter: None,
            filter_url: None,
            blend: 0,
            ink: Ink {
                fill: SvgPaint::Color(Color::BLACK),
                stroke: SvgPaint::None,
                fill_op: 1.0,
                stroke_op: 1.0,
                even: false,
                clip_even: false,
                width: Lp::px(1.0),
                cap: 0,
                join: 0,
                miter: 4.0,
                dash: Vec::new(),
                dash_at: Lp::ZERO,
                anchor: 0,
                stroke_first: false,
                markers: [None, None, None],
            },
            svg: SvgOwn { stop: Color::BLACK, stop_op: 1.0, flood: Color::BLACK, flood_op: 1.0, fixed_stroke: false, baseline: 0, fill_box: false, mask_alpha: false },
            top: Size::Auto,
            left: Size::Auto,
            right: Size::Auto,
            bottom: Size::Auto,
            overflow: [0; 2],
            object_fit: 0,
            rendering: 0,
            object_pos: (Lp::pct(50.0), Lp::pct(50.0)),
            bar_none: false,
            pointer_none: false,
            cursor: 0,
            caret: None,
            accent: None,
            no_select: false,
            isolate: false,
            columns: (0, 0.0),
            was_inline: false,
            blockify: false,
            container: 0,
            container_name: Vec::new(),
            room: (0.0, 0.0),
            clip_all: false,
            clip_path: None,
            content: None,
            counters: [None, None, None],
            no_appearance: false,
            tick: false,
            custom: Rc::default(),
        }
    }

    /// Bordo effettivo (0 se lo stile è `none`).
    pub fn border(&self, side: usize) -> f32 {
        if self.border_style[side] == BorderStyle::None {
            0.0
        } else {
            self.border_width[side]
        }
    }

    pub fn line_height_px(&self) -> f32 {
        match self.line_height {
            LineHeight::Normal => self.font_size * 1.2,
            LineHeight::Number(n) => self.font_size * n,
            LineHeight::Px(p) => p,
        }
    }

    /// Ritaglia il contenuto (`overflow` diverso da visible)?
    pub fn clips(&self) -> bool {
        self.overflow != [0, 0]
    }

    /// Contenitore che scorre (`auto` o `scroll`)?
    pub fn scrolls(&self) -> bool {
        self.overflow.iter().any(|&o| o >= 2)
    }

    pub fn bold(&self) -> bool {
        self.font_weight >= 600
    }
}

/// Testo del contatore di un elenco (`3`, `c`, `iii`).
pub fn counter_text(style: &ListStyle, n: i32) -> String {
    use alloc::string::ToString;
    let alpha = |set: &str| {
        let (mut n, mut out, len) = (n as usize, Vec::new(), set.chars().count());
        while n > 0 {
            n -= 1;
            out.extend(set.chars().nth(n % len));
            n /= len;
        }
        out.into_iter().rev().collect()
    };
    let roman = || {
        const T: [(i32, &str); 13] = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
        let (mut n, mut out) = (n, String::new());
        for (v, t) in T {
            while n >= v {
                out.push_str(t);
                n -= v;
            }
        }
        out
    };
    match style {
        ListStyle::None => String::new(),
        ListStyle::Disc => "•".into(),
        ListStyle::Circle => "◦".into(),
        ListStyle::Square => "▪".into(),
        ListStyle::LowerAlpha if n > 0 => alpha("abcdefghijklmnopqrstuvwxyz"),
        ListStyle::UpperAlpha if n > 0 => alpha("ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        ListStyle::LowerGreek if n > 0 => alpha("αβγδεζηθικλμνξοπρστυφχψω"),
        ListStyle::Zero => alloc::format!("{n:02}"),
        ListStyle::LowerRoman if (1..4000).contains(&n) => roman(),
        ListStyle::UpperRoman if (1..4000).contains(&n) => roman().to_uppercase(),
        _ => n.to_string(),
    }
}
