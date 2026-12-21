//! Cascata, ereditarietà e valori calcolati (CSS Cascade 4, sottoinsieme di proprietà).
//!
//! Ordine: origine e importanza (UA normale < autore normale < autore !important < UA !important),
//! poi specificità, poi ordine di apparizione. L'attributo `style` vince su ogni selettore.
//! Shorthand espansi in longhand prima della cascata; `inherit`, `initial`, `unset`;
//! proprietà personalizzate (`--x`) ereditate e sostituite con `var()` prima del parsing.
//! `@media` valutato con tipo `screen`, larghezza/altezza della finestra e `prefers-color-scheme: light`.

use super::grid::{parse_areas, parse_auto_tracks, parse_line, parse_tracks, GridLine, GridStyle};
use super::selector::{parse_selector_list, MatchState, Matcher, Selector, Specificity};
use super::syntax::{parse_declarations, parse_rule_list, parse_stylesheet, Cv, Declaration, Rule, Tok};
use super::values::{parse_color, parse_lp, split_commas, unit_to_px, Color, Lp, UnitCtx};
use crate::dom::{Document, NodeData, NodeId};
use crate::image::svg::{cos, sin};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// --- Valori calcolati ---------------------------------------------------------------------------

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
    /// Gruppi di righe/colonne e didascalia: trattati come contenitori a blocco.
    TableGroup,
    Contents,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    Auto,
    Lp(Lp),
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
    Other,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Stretch,
    Start,
    End,
    Center,
    Baseline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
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

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub radial: bool,
    /// Gradi CSS (0 = verso l'alto, 180 = verso il basso).
    pub angle: f32,
    /// Fermate: posizione 0..1 e colore.
    pub stops: Vec<(f32, Color)>,
}

/// `animation` con i fotogrammi di `@keyframes` già calcolati (solo opacità e spostamento:
/// si animano nel disegno, senza rifare il layout, come fanno i compositori dei browser).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Anim {
    pub name: String,
    /// Millisecondi.
    pub dur: f32,
    pub delay: f32,
    /// Ripetizioni (`f32::INFINITY` = infinite).
    pub iter: f32,
    pub alternate: bool,
    /// `linear` (false) o curva morbida (`ease` e simili).
    pub ease: bool,
    /// `animation-fill-mode`: 1 forwards, 2 backwards, 3 both.
    pub fill: u8,
    pub frames: Vec<Frame>,
    /// Transizione (`transition`), non `@keyframes`: il browser mette nel primo fotogramma
    /// il valore che l'elemento aveva prima del nuovo layout.
    pub trans: bool,
}

/// `transition` su opacità e trasformazioni: durata e ritardo in ms, curva morbida.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Trans {
    pub dur: f32,
    pub delay: f32,
    pub ease: bool,
    /// Almeno una proprietà animabile nel disegno (`all`, `opacity`, `transform`…).
    pub moves: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub t: f32,
    pub opacity: f32,
    pub translate: (Lp, Lp),
    /// Rotazione (gradi) e scala dei fotogrammi.
    pub rot: f32,
    pub sc: f32,
}

/// `filter`: sfocatura in px e funzioni di colore (identità: 0 per blur/gray/sepia/invert, 1 per gli altri).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter {
    pub blur: f32,
    pub gray: f32,
    pub sepia: f32,
    pub invert: f32,
    pub bright: f32,
    pub contrast: f32,
    pub saturate: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// `linear-gradient(...)`/`radial-gradient(...)` (anche `repeating-`, trattate come semplici).
fn parse_gradient(f: &str, args: &[Cv], ctx: &UnitCtx, cur: Color) -> Option<Gradient> {
    let radial = f.contains("radial");
    let parts = super::values::split_commas(args);
    let mut angle = 180.0;
    let mut first = 0;
    if let Some(p) = parts.first() {
        let toks: Vec<&Cv> = p.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
        match toks.first() {
            Some(Cv::Tok(Tok::Dimension(n, u))) => {
                angle = match u.to_ascii_lowercase().as_str() {
                    "deg" => *n,
                    "turn" => n * 360.0,
                    "rad" => n * 57.29578,
                    "grad" => n * 0.9,
                    _ => 180.0,
                };
                first = 1;
            }
            Some(Cv::Tok(Tok::Ident(i))) if i.eq_ignore_ascii_case("to") || radial && parse_color(p, cur).is_none() => {
                let w: Vec<String> = toks.iter().filter_map(|c| match c { Cv::Tok(Tok::Ident(x)) => Some(x.to_ascii_lowercase()), _ => None }).collect();
                let has = |k: &str| w.iter().any(|x| x == k);
                angle = match (has("top"), has("bottom"), has("left"), has("right")) {
                    (true, _, true, _) => 315.0,
                    (true, _, _, true) => 45.0,
                    (_, true, true, _) => 225.0,
                    (_, true, _, true) => 135.0,
                    (true, ..) => 0.0,
                    (_, _, true, _) => 270.0,
                    (_, _, _, true) => 90.0,
                    _ => 180.0,
                };
                first = 1;
            }
            _ => {}
        }
    }
    let mut stops: Vec<(Option<f32>, Color)> = Vec::new();
    for p in &parts[first..] {
        let toks: Vec<Cv> = p.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).cloned().collect();
        let pos: Vec<f32> = toks.iter().filter_map(|c| match c {
            Cv::Tok(Tok::Percentage(x)) => Some(x / 100.0),
            c @ Cv::Tok(Tok::Dimension(..)) => parse_lp(c, ctx).map(|l| l.px / 400.0),
            _ => None,
        }).collect();
        let col: Vec<Cv> = toks.into_iter().filter(|c| !matches!(c, Cv::Tok(Tok::Percentage(_) | Tok::Dimension(..)))).collect();
        let Some(c) = parse_color(&col, cur) else { continue };
        stops.push((pos.first().copied(), c));
        if let Some(&p2) = pos.get(1) {
            stops.push((Some(p2), c));
        }
    }
    if stops.len() < 2 {
        return None;
    }
    // Posizioni mancanti: prima 0, ultima 1, le altre in mezzo a parti uguali (CSS Images §3.4.3).
    let n = stops.len();
    stops[0].0.get_or_insert(0.0);
    stops[n - 1].0.get_or_insert(1.0);
    let mut i = 1;
    while i < n {
        if stops[i].0.is_none() {
            let j = (i..n).find(|&j| stops[j].0.is_some()).unwrap_or(n - 1);
            let (a, b) = (stops[i - 1].0.unwrap_or(0.0), stops[j].0.unwrap_or(1.0));
            for k in i..j {
                stops[k].0 = Some(a + (b - a) * (k - i + 1) as f32 / (j - i + 1) as f32);
            }
            i = j;
        }
        i += 1;
    }
    let mut last = 0.0f32;
    let stops = stops.into_iter().map(|(p, c)| {
        last = p.unwrap_or(last).max(last);
        (last, c)
    }).collect();
    Some(Gradient { radial, angle, stops })
}

/// Prima ombra non `inset` di `box-shadow`.
fn parse_shadow(v: &[Cv], ctx: &UnitCtx, cur: Color) -> Option<Shadow> {
    for part in super::values::split_commas(v) {
        let toks: Vec<Cv> = part.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).cloned().collect();
        if toks.iter().any(|c| matches!(c, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("inset"))) {
            continue;
        }
        let lens: Vec<f32> = toks.iter().filter_map(|c| match c {
            Cv::Tok(Tok::Dimension(..)) | Cv::Tok(Tok::Number(..)) => parse_lp(c, ctx).map(|l| l.px),
            _ => None,
        }).collect();
        let col: Vec<Cv> = toks.into_iter().filter(|c| !matches!(c, Cv::Tok(Tok::Dimension(..) | Tok::Number(..)))).collect();
        if lens.len() < 2 {
            continue;
        }
        let color = if col.is_empty() { Color { r: 0, g: 0, b: 0, a: 64 } } else { parse_color(&col, cur)? };
        return Some(Shadow { dx: lens[0], dy: lens[1], blur: lens.get(2).copied().unwrap_or(0.0).max(0.0), spread: lens.get(3).copied().unwrap_or(0.0), color });
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub position: Position,
    pub float: bool,
    /// Float a destra (`float: right`), altrimenti a sinistra.
    pub float_right: bool,
    /// `clear`: (sinistra, destra).
    pub clear: (bool, bool),
    pub visibility_hidden: bool,
    pub color: Color,
    pub background_color: Color,
    pub background_image: Option<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub italic: bool,
    pub monospace: bool,
    pub font_family: Vec<String>,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub underline: bool,
    pub line_through: bool,
    pub white_space: WhiteSpace,
    pub text_transform: TextTransform,
    pub text_indent: Lp,
    pub letter_spacing: f32,
    /// Ordine: alto, destra, basso, sinistra.
    pub margin: [Size; 4],
    pub padding: [Lp; 4],
    pub border_width: [f32; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Color; 4],
    /// Raggio in px; negativo = percentuale del lato più corto.
    pub border_radius: f32,
    pub width: Size,
    pub height: Size,
    pub min_width: Lp,
    pub max_width: Option<Lp>,
    pub min_height: Lp,
    pub max_height: Option<Lp>,
    pub border_box: bool,
    pub flex_direction: FlexDirection,
    pub flex_wrap: bool,
    pub justify_content: Justify,
    pub align_items: Align,
    pub align_self: Option<Align>,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Size,
    pub row_gap: f32,
    pub column_gap: f32,
    /// `border-collapse: collapse` e `border-spacing` (ereditati).
    pub border_collapse: bool,
    pub table_spacing: f32,
    /// `z-index` (None = auto). Vale per i box assoluti/fissi.
    pub z_index: Option<i32>,
    /// `display: grid` (il tipo di visualizzazione resta `Flex`: il layout sceglie con questo).
    pub is_grid: bool,
    pub grid: GridStyle,
    /// Posizione dell'elemento nella griglia: colonna inizio/fine, riga inizio/fine.
    pub grid_item: [GridLine; 4],
    pub order: i32,
    pub list_style: ListStyle,
    pub opacity: f32,
    /// Sfumatura di sfondo (`linear-gradient`/`radial-gradient`), sopra il colore di fondo.
    pub background_gradient: Option<Gradient>,
    /// `background-size`: 0 auto, 1 cover, 2 contain, 3 misura (`background_wh`).
    pub background_size: u8,
    pub background_wh: (Lp, Lp),
    /// `background-position` come frazioni (0 = sinistra/alto, 1 = destra/basso).
    pub background_pos: (f32, f32),
    /// Spostamento in px di `background-position` (sprite: `0 -261px`).
    pub background_off: (f32, f32),
    pub background_repeat: bool,
    /// Prima ombra esterna di `box-shadow`.
    pub box_shadow: Option<Shadow>,
    pub anim: Option<alloc::boxed::Box<Anim>>,
    /// `background-clip: text`: lo sfondo colora il testo (lo si approssima con il suo colore).
    pub bg_clip_text: bool,
    /// `transform`: spostamento a parte, il resto come matrice 2×2 `[a, b, c, d]` attorno a
    /// `origin`; `rot`/`sc` sono rotazione (gradi) e scala per le animazioni.
    pub translate: (Lp, Lp),
    pub xform: [f32; 4],
    pub origin: (Lp, Lp),
    pub rot: f32,
    pub sc: f32,
    pub filter: Option<Filter>,
    pub trans: Option<Trans>,
    /// `fill` (ereditato): colore delle forme SVG dato dal foglio di stile.
    pub fill: Option<Color>,
    pub top: Size,
    pub left: Size,
    pub right: Size,
    pub bottom: Size,
    pub overflow_hidden: bool,
    /// `appearance: none`: caselle e pallini senza il disegno di sistema.
    pub no_appearance: bool,
    pub custom: Vec<(String, Vec<Cv>)>,
}

impl ComputedStyle {
    /// Valori iniziali (stile del nodo radice prima delle regole).
    pub fn initial() -> Self {
        Self {
            display: Display::Inline,
            position: Position::Static,
            float: false,
            float_right: false,
            clear: (false, false),
            visibility_hidden: false,
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            background_image: None,
            font_size: 16.0,
            font_weight: 400,
            italic: false,
            monospace: false,
            font_family: Vec::new(),
            line_height: LineHeight::Normal,
            text_align: TextAlign::Left,
            underline: false,
            line_through: false,
            white_space: WhiteSpace::Normal,
            text_transform: TextTransform::None,
            text_indent: Lp::ZERO,
            letter_spacing: 0.0,
            margin: [Size::Lp(Lp::ZERO); 4],
            padding: [Lp::ZERO; 4],
            border_width: [3.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [Color::BLACK; 4],
            border_radius: 0.0,
            width: Size::Auto,
            height: Size::Auto,
            min_width: Lp::ZERO,
            max_width: None,
            min_height: Lp::ZERO,
            max_height: None,
            border_box: false,
            flex_direction: FlexDirection::Row,
            flex_wrap: false,
            justify_content: Justify::Start,
            align_items: Align::Stretch,
            align_self: None,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Size::Auto,
            row_gap: 0.0,
            column_gap: 0.0,
            border_collapse: false,
            table_spacing: 2.0,
            z_index: None,
            is_grid: false,
            grid: GridStyle::default(),
            grid_item: Default::default(),
            order: 0,
            list_style: ListStyle::Disc,
            opacity: 1.0,
            background_gradient: None,
            background_size: 0,
            background_wh: (Lp { px: 0.0, pct: 0.0 }, Lp { px: 0.0, pct: 0.0 }),
            background_pos: (0.0, 0.0),
            background_off: (0.0, 0.0),
            background_repeat: true,
            box_shadow: None,
            anim: None,
            bg_clip_text: false,
            translate: (Lp { px: 0.0, pct: 0.0 }, Lp { px: 0.0, pct: 0.0 }),
            xform: [1.0, 0.0, 0.0, 1.0],
            origin: (Lp { px: 0.0, pct: 50.0 }, Lp { px: 0.0, pct: 50.0 }),
            rot: 0.0,
            sc: 1.0,
            filter: None,
            trans: None,
            fill: None,
            top: Size::Auto,
            left: Size::Auto,
            right: Size::Auto,
            bottom: Size::Auto,
            overflow_hidden: false,
            no_appearance: false,
            custom: Vec::new(),
        }
    }

    /// Stile figlio: le proprietà ereditate passano, le altre tornano iniziali.
    pub fn inherit_from(p: &ComputedStyle) -> Self {
        let mut s = Self::initial();
        s.visibility_hidden = p.visibility_hidden;
        s.border_collapse = p.border_collapse;
        s.table_spacing = p.table_spacing;
        s.color = p.color;
        s.fill = p.fill;
        s.font_size = p.font_size;
        s.font_weight = p.font_weight;
        s.italic = p.italic;
        s.monospace = p.monospace;
        s.font_family = p.font_family.clone();
        s.line_height = p.line_height;
        s.text_align = p.text_align;
        s.white_space = p.white_space;
        s.text_transform = p.text_transform;
        s.text_indent = p.text_indent;
        s.letter_spacing = p.letter_spacing;
        s.list_style = p.list_style;
        s.custom = p.custom.clone();
        s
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

    pub fn bold(&self) -> bool {
        self.font_weight >= 600
    }
}

fn is_inherited(name: &str) -> bool {
    matches!(
        name,
        "color" | "font-size" | "font-weight" | "font-style" | "font-family" | "line-height" | "text-align"
            | "white-space" | "text-transform" | "text-indent" | "letter-spacing" | "list-style-type" | "visibility"
    ) || name.starts_with("--")
}

// --- Media query ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

/// Valuta una media query list (Media Queries 4, sottoinsieme). Sconosciuto = falso.
pub fn media_matches(prelude: &[Cv], vp: Viewport) -> bool {
    if prelude.iter().all(|c| *c == Cv::Tok(Tok::Ws)) {
        return true;
    }
    split_commas(prelude).iter().any(|q| media_query(q, vp))
}

fn media_query(q: &[Cv], vp: Viewport) -> bool {
    let items: Vec<&Cv> = q.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let mut negate = false;
    let mut ok = true;
    let mut i = 0;
    if let Some(Cv::Tok(Tok::Ident(w))) = items.first() {
        let w = w.to_ascii_lowercase();
        if w == "not" {
            negate = true;
            i = 1;
        } else if w == "only" {
            i = 1;
        }
    }
    while i < items.len() {
        match items[i] {
            Cv::Tok(Tok::Ident(w)) => match w.to_ascii_lowercase().as_str() {
                "and" => {}
                "all" | "screen" => {}
                "print" | "speech" | "tty" | "tv" | "projection" | "handheld" | "braille" | "embossed" | "aural" => {
                    ok = false
                }
                _ => return false,
            },
            Cv::Block('(', inner) => ok &= media_feature(inner, vp),
            _ => return false,
        }
        i += 1;
    }
    ok != negate
}

fn media_feature(inner: &[Cv], vp: Viewport) -> bool {
    let items: Vec<&Cv> = inner.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let ctx = UnitCtx { font_size: 16.0, root_font_size: 16.0, vw: vp.width, vh: vp.height };
    let px = |c: &Cv| match c {
        Cv::Tok(Tok::Dimension(v, u)) => unit_to_px(*v, u, &ctx),
        Cv::Tok(Tok::Number(v, _)) if *v == 0.0 => Some(0.0),
        _ => None,
    };
    match items.as_slice() {
        [Cv::Tok(Tok::Ident(name)), Cv::Tok(Tok::Colon), value] => {
            let name = name.to_ascii_lowercase();
            match name.as_str() {
                "min-width" => px(value).map_or(false, |v| vp.width >= v),
                "max-width" => px(value).map_or(false, |v| vp.width <= v),
                "width" => px(value).map_or(false, |v| vp.width == v),
                "min-height" => px(value).map_or(false, |v| vp.height >= v),
                "max-height" => px(value).map_or(false, |v| vp.height <= v),
                "orientation" => match value {
                    Cv::Tok(Tok::Ident(o)) => (o == "landscape") == (vp.width >= vp.height),
                    _ => false,
                },
                "prefers-color-scheme" => matches!(value, Cv::Tok(Tok::Ident(v)) if v == "light"),
                "prefers-reduced-motion" => matches!(value, Cv::Tok(Tok::Ident(v)) if v == "reduce"),
                "hover" => matches!(value, Cv::Tok(Tok::Ident(v)) if v == "hover"),
                "pointer" => matches!(value, Cv::Tok(Tok::Ident(v)) if v == "fine"),
                _ => false,
            }
        }
        // Sintassi a intervallo: (width >= 600px), (width < 40em).
        [Cv::Tok(Tok::Ident(name)), Cv::Tok(Tok::Delim(op)), rest @ ..] if name.eq_ignore_ascii_case("width") => {
            let (eq, val) = match rest {
                [Cv::Tok(Tok::Delim('=')), v] => (true, v),
                [v] => (false, v),
                _ => return false,
            };
            let Some(v) = px(val) else { return false };
            match (op, eq) {
                ('>', true) => vp.width >= v,
                ('>', false) => vp.width > v,
                ('<', true) => vp.width <= v,
                ('<', false) => vp.width < v,
                _ => false,
            }
        }
        [Cv::Tok(Tok::Ident(name))] => matches!(name.to_ascii_lowercase().as_str(), "color" | "hover"),
        _ => false,
    }
}

// --- Fogli di stile -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

#[derive(Debug, Clone)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub decls: Vec<Declaration>,
}

#[derive(Debug, Clone)]
pub struct Stylesheet {
    pub origin: Origin,
    pub rules: Vec<StyleRule>,
    /// URL di `@import` da caricare (il caricamento spetta a chi chiama).
    pub imports: Vec<String>,
    /// `@keyframes`: nome e fotogrammi (posizione 0..1, dichiarazioni).
    pub keyframes: Vec<(String, Vec<(f32, Vec<Declaration>)>)>,
}

impl Stylesheet {
    pub fn parse(css: &str, origin: Origin, vp: Viewport) -> Self {
        let mut s = Stylesheet { origin, rules: Vec::new(), imports: Vec::new(), keyframes: Vec::new() };
        s.add_rules(parse_stylesheet(css), vp, true);
        s
    }

    fn add_rules(&mut self, rules: Vec<Rule>, vp: Viewport, top: bool) {
        for r in rules {
            match r {
                Rule::Style { prelude, decls } => {
                    if let Some(selectors) = parse_selector_list(&prelude) {
                        // Gli shorthand si espandono nella cascata, dopo la sostituzione di var().
                        self.rules.push(StyleRule { selectors, decls });
                    }
                }
                Rule::At { name, prelude, block } => match name.as_str() {
                    "media" => {
                        if let Some(b) = block {
                            if media_matches(&prelude, vp) {
                                self.add_rules(parse_rule_list(&b), vp, false);
                            }
                        }
                    }
                    "supports" => {
                        // Senza valutare le condizioni: si accettano (meglio che scartare il blocco).
                        if let Some(b) = block {
                            self.add_rules(parse_rule_list(&b), vp, false);
                        }
                    }
                    "layer" | "container" => {
                        if let Some(b) = block {
                            self.add_rules(parse_rule_list(&b), vp, false);
                        }
                    }
                    "keyframes" | "-webkit-keyframes" => {
                        let name = prelude.iter().find_map(|c| match c {
                            Cv::Tok(Tok::Ident(n) | Tok::Str(n)) => Some(n.clone()),
                            _ => None,
                        });
                        if let (Some(name), Some(b)) = (name, block) {
                            let mut frames = Vec::new();
                            for r in parse_rule_list(&b) {
                                let Rule::Style { prelude, decls } = r else { continue };
                                for c in &prelude {
                                    let t = match c {
                                        Cv::Tok(Tok::Percentage(p)) => p / 100.0,
                                        Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("from") => 0.0,
                                        Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("to") => 1.0,
                                        _ => continue,
                                    };
                                    frames.push((t, decls.clone()));
                                }
                            }
                            frames.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal));
                            self.keyframes.retain(|k| k.0 != name);
                            self.keyframes.push((name, frames));
                        }
                    }
                    "import" if top => {
                        let url = prelude.iter().find_map(|c| match c {
                            Cv::Tok(Tok::Str(s)) | Cv::Tok(Tok::Url(s)) => Some(s.clone()),
                            Cv::Func(f, a) if f == "url" => a.iter().find_map(|x| match x {
                                Cv::Tok(Tok::Str(s)) => Some(s.clone()),
                                _ => None,
                            }),
                            _ => None,
                        });
                        if let Some(u) = url {
                            self.imports.push(u);
                        }
                    }
                    _ => {}
                },
            }
        }
    }
}

/// Foglio dello user agent, dal capitolo "Rendering" dello standard HTML (§15), ridotto.
pub const UA_CSS: &str = r#"
html, address, blockquote, body, center, dialog, div, figure, figcaption, footer, form, header, hr,
legend, listing, main, p, plaintext, pre, search, xmp, article, aside, h1, h2, h3, h4, h5, h6, hgroup,
nav, section, dir, dd, dl, dt, menu, ol, ul, details, summary, fieldset, optgroup { display: block; }
head, script, style, title, meta, link, base, template, area, datalist, noembed, noframes, param, rp,
[hidden], input[type=hidden], dialog:not([open]) { display: none; }
details:not([open]) > :not(summary) { display: none; }
li { display: list-item; }
table { display: table; border-spacing: 2px; }
caption, thead, tbody, tfoot, colgroup { display: block; }
col { display: none; }
tr { display: table-row; }
td, th { display: table-cell; padding: 1px; }
th { font-weight: bold; text-align: center; }
html { color: black; }
body { margin: 8px; }
p, blockquote, figure, listing, plaintext, pre, xmp, dl { margin-top: 1em; margin-bottom: 1em; }
blockquote, figure { margin-left: 40px; margin-right: 40px; }
dd { margin-left: 40px; }
h1 { font-size: 2em; margin-top: .67em; margin-bottom: .67em; font-weight: bold; }
h2 { font-size: 1.5em; margin-top: .83em; margin-bottom: .83em; font-weight: bold; }
h3 { font-size: 1.17em; margin-top: 1em; margin-bottom: 1em; font-weight: bold; }
h4 { margin-top: 1.33em; margin-bottom: 1.33em; font-weight: bold; }
h5 { font-size: .83em; margin-top: 1.67em; margin-bottom: 1.67em; font-weight: bold; }
h6 { font-size: .67em; margin-top: 2.33em; margin-bottom: 2.33em; font-weight: bold; }
ul, ol, menu, dir { margin-top: 1em; margin-bottom: 1em; padding-left: 40px; }
ul ul, ol ul, ul ol, ol ol { margin-top: 0; margin-bottom: 0; }
ul, menu, dir { list-style-type: disc; }
ol { list-style-type: decimal; }
ul ul, ol ul { list-style-type: circle; }
b, strong { font-weight: bold; }
i, cite, em, var, dfn, address { font-style: italic; }
u, ins { text-decoration: underline; }
s, strike, del { text-decoration: line-through; }
a:link { color: #0000ee; text-decoration: underline; }
pre, code, kbd, samp, tt, listing, xmp, plaintext { font-family: monospace; }
pre, listing, xmp, plaintext { white-space: pre; }
textarea { white-space: pre-wrap; }
small { font-size: smaller; }
big { font-size: larger; }
sub, sup { font-size: smaller; }
center { text-align: center; }
mark { background-color: yellow; color: black; }
hr { border-top: 1px inset gray; border-bottom: 1px inset gray; margin: .5em auto; color: gray; }
img, input, button, select, textarea { display: inline-block; }
input, button, select, textarea { border: 1px solid #767676; padding: 2px 4px; border-radius: 3px; background-color: white; color: black; }
button, input[type=submit], input[type=button], input[type=reset] { background-color: #efefef; padding: 2px 8px; text-align: center; }
input[type=checkbox], input[type=radio] { border: 0; padding: 0; margin: 3px 3px 3px 4px; background: none; }
nobr { white-space: nowrap; }
"#;

// --- Shorthand ------------------------------------------------------------------------------------

fn words(v: &[Cv]) -> Vec<Vec<Cv>> {
    v.split(|c| *c == Cv::Tok(Tok::Ws)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

fn decl(name: &str, value: Vec<Cv>, important: bool) -> Declaration {
    Declaration { name: name.to_string(), value, important }
}

fn is_keyword(v: &[Cv]) -> Option<String> {
    match v {
        [Cv::Tok(Tok::Ident(i))] => Some(i.to_ascii_lowercase()),
        _ => None,
    }
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

fn four(vals: &[Vec<Cv>]) -> Option<[Vec<Cv>; 4]> {
    Some(match vals.len() {
        1 => [vals[0].clone(), vals[0].clone(), vals[0].clone(), vals[0].clone()],
        2 => [vals[0].clone(), vals[1].clone(), vals[0].clone(), vals[1].clone()],
        3 => [vals[0].clone(), vals[1].clone(), vals[2].clone(), vals[1].clone()],
        4 => [vals[0].clone(), vals[1].clone(), vals[2].clone(), vals[3].clone()],
        _ => return None,
    })
}

fn looks_like_border_style(v: &[Cv]) -> bool {
    matches!(is_keyword(v).as_deref(), Some("none" | "hidden" | "dotted" | "dashed" | "solid" | "double" | "groove" | "ridge" | "inset" | "outset"))
}

fn looks_like_color(v: &[Cv]) -> bool {
    parse_color(v, Color::BLACK).is_some()
}

fn expand_shorthands(decls: Vec<Declaration>) -> Vec<Declaration> {
    let mut out = Vec::new();
    for d in decls {
        let imp = d.important;
        let w = words(&d.value);
        let kw = is_keyword(&d.value);
        // Parole chiave globali e var(): si propagano a tutti i longhand.
        let global = matches!(kw.as_deref(), Some("inherit" | "initial" | "unset" | "revert"));
        let name = d.name.as_str();
        let box_sides = |prefix: &str, suffix: &str, out: &mut Vec<Declaration>| {
            if global {
                for s in SIDES {
                    out.push(decl(&alloc::format!("{prefix}-{s}{suffix}"), d.value.clone(), imp));
                }
            } else if let Some(v) = four(&w) {
                for (i, s) in SIDES.iter().enumerate() {
                    out.push(decl(&alloc::format!("{prefix}-{s}{suffix}"), v[i].clone(), imp));
                }
            }
        };
        match name {
            "margin" | "padding" => box_sides(name, "", &mut out),
            "border-width" => box_sides("border", "-width", &mut out),
            "border-style" => box_sides("border", "-style", &mut out),
            "border-color" => box_sides("border", "-color", &mut out),
            "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
                let sides: Vec<&str> = if name == "border" { SIDES.to_vec() } else { alloc::vec![&name[7..]] };
                let (mut width, mut style, mut color) = (None, None, None);
                if global {
                    width = Some(d.value.clone());
                    style = Some(d.value.clone());
                    color = Some(d.value.clone());
                } else {
                    for part in &w {
                        if looks_like_border_style(part) {
                            style = Some(part.clone());
                        } else if looks_like_color(part) {
                            color = Some(part.clone());
                        } else {
                            width = Some(part.clone());
                        }
                    }
                }
                let ident = |s: &str| alloc::vec![Cv::Tok(Tok::Ident(s.to_string()))];
                for s in sides {
                    out.push(decl(&alloc::format!("border-{s}-width"), width.clone().unwrap_or_else(|| ident("medium")), imp));
                    out.push(decl(&alloc::format!("border-{s}-style"), style.clone().unwrap_or_else(|| ident("none")), imp));
                    out.push(decl(&alloc::format!("border-{s}-color"), color.clone().unwrap_or_else(|| ident("currentcolor")), imp));
                }
            }
            "background" => {
                let mut color = alloc::vec![Cv::Tok(Tok::Ident("transparent".into()))];
                let mut image = alloc::vec![Cv::Tok(Tok::Ident("none".into()))];
                // Resto: posizione [/ misura] e ripetizione.
                let (mut pos, mut size, mut rep, mut slash) = (Vec::new(), Vec::new(), Vec::new(), false);
                for part in &w {
                    if looks_like_color(part) {
                        color = part.clone();
                    } else if matches!(part.as_slice(), [Cv::Tok(Tok::Url(_))] | [Cv::Func(..)]) {
                        if matches!(&part[0], Cv::Tok(Tok::Url(_))) || matches!(&part[0], Cv::Func(f, _) if f == "url" || f.ends_with("gradient")) {
                            image = part.clone();
                        }
                    } else {
                        for c in part {
                            match c {
                                Cv::Tok(Tok::Delim('/')) => slash = true,
                                Cv::Tok(Tok::Ident(x)) if x.contains("repeat") || x == "space" || x == "round" => rep.push(c.clone()),
                                _ if slash => size.extend([c.clone(), Cv::Tok(Tok::Ws)]),
                                _ => pos.extend([c.clone(), Cv::Tok(Tok::Ws)]),
                            }
                        }
                    }
                }
                let or = |v: Vec<Cv>, def: &str| if v.is_empty() { alloc::vec![Cv::Tok(Tok::Ident(def.into()))] } else { v };
                let (mut pos, mut size, mut rep) = (or(pos, "left"), or(size, "auto"), or(rep, "repeat"));
                if global {
                    (color, image) = (d.value.clone(), d.value.clone());
                    (pos, size, rep) = (d.value.clone(), d.value.clone(), d.value.clone());
                }
                out.push(decl("background-color", color, imp));
                out.push(decl("background-image", image, imp));
                out.push(decl("background-position", pos, imp));
                out.push(decl("background-size", size, imp));
                out.push(decl("background-repeat", rep, imp));
            }
            "font" => {
                // [style] [weight] size[/line-height] family
                let mut i = 0;
                let mut size_idx = None;
                while i < w.len() {
                    if matches!(w[i].first(), Some(Cv::Tok(Tok::Dimension(..) | Tok::Percentage(_))))
                        || matches!(is_keyword(&w[i]).as_deref(), Some("small" | "medium" | "large" | "x-small" | "x-large" | "xx-small" | "xx-large" | "smaller" | "larger"))
                    {
                        size_idx = Some(i);
                        break;
                    }
                    match is_keyword(&w[i]).as_deref() {
                        Some("italic" | "oblique") => out.push(decl("font-style", w[i].clone(), imp)),
                        Some("bold" | "bolder" | "lighter") => out.push(decl("font-weight", w[i].clone(), imp)),
                        _ => {
                            if let [Cv::Tok(Tok::Number(..))] = w[i].as_slice() {
                                out.push(decl("font-weight", w[i].clone(), imp));
                            }
                        }
                    }
                    i += 1;
                }
                if let Some(si) = size_idx {
                    let sz = &w[si];
                    let mut j = si + 1;
                    if let Some(slash) = sz.iter().position(|c| *c == Cv::Tok(Tok::Delim('/'))) {
                        out.push(decl("font-size", sz[..slash].to_vec(), imp));
                        out.push(decl("line-height", sz[slash + 1..].to_vec(), imp));
                    } else {
                        out.push(decl("font-size", sz.clone(), imp));
                        if w.get(j).map_or(false, |x| *x == alloc::vec![Cv::Tok(Tok::Delim('/'))]) {
                            if let Some(lh) = w.get(j + 1) {
                                out.push(decl("line-height", lh.clone(), imp));
                            }
                            j += 2;
                        }
                    }
                    let fam: Vec<Cv> = w[j.min(w.len())..].join(&Cv::Tok(Tok::Ws));
                    if !fam.is_empty() {
                        out.push(decl("font-family", fam, imp));
                    }
                }
            }
            "flex" => {
                let (g, s, b) = match kw.as_deref() {
                    Some("none") => ("0", "0", "auto"),
                    Some("auto") => ("1", "1", "auto"),
                    Some("initial") => ("0", "1", "auto"),
                    _ => ("", "", ""),
                };
                if !g.is_empty() {
                    for (n, v) in [("flex-grow", g), ("flex-shrink", s)] {
                        out.push(decl(n, alloc::vec![Cv::Tok(Tok::Number(v.parse().unwrap(), true))], imp));
                    }
                    out.push(decl("flex-basis", alloc::vec![Cv::Tok(Tok::Ident(b.into()))], imp));
                } else {
                    let nums: Vec<&Vec<Cv>> = w.iter().filter(|x| matches!(x.as_slice(), [Cv::Tok(Tok::Number(..))])).collect();
                    let basis = w.iter().find(|x| !matches!(x.as_slice(), [Cv::Tok(Tok::Number(..))])).cloned();
                    out.push(decl("flex-grow", nums.first().map(|x| (*x).clone()).unwrap_or_else(|| alloc::vec![Cv::Tok(Tok::Number(1.0, true))]), imp));
                    out.push(decl("flex-shrink", nums.get(1).map(|x| (*x).clone()).unwrap_or_else(|| alloc::vec![Cv::Tok(Tok::Number(1.0, true))]), imp));
                    out.push(decl("flex-basis", basis.unwrap_or_else(|| alloc::vec![Cv::Tok(Tok::Percentage(0.0))]), imp));
                }
            }
            "flex-flow" => {
                for part in &w {
                    match is_keyword(part).as_deref() {
                        Some("row" | "row-reverse" | "column" | "column-reverse") => out.push(decl("flex-direction", part.clone(), imp)),
                        Some("wrap" | "nowrap" | "wrap-reverse") => out.push(decl("flex-wrap", part.clone(), imp)),
                        _ => {}
                    }
                }
            }
            "grid-column" | "grid-row" | "grid-area" => {
                let parts: Vec<Vec<Cv>> = d.value.split(|c| *c == Cv::Tok(Tok::Delim('/'))).map(|p| p.to_vec()).collect();
                let (a, b) = if name == "grid-row" { ("grid-row-start", "grid-row-end") } else { ("grid-column-start", "grid-column-end") };
                let none = || alloc::vec![Cv::Tok(Tok::Ident("auto".into()))];
                if name == "grid-area" {
                    // riga inizio / colonna inizio / riga fine / colonna fine; un solo nome vale per tutti.
                    let g = |i: usize| parts.get(i).cloned();
                    let r0 = g(0).unwrap_or_else(none);
                    let c0 = g(1).unwrap_or_else(|| if parts.len() == 1 { r0.clone() } else { none() });
                    let r1 = g(2).unwrap_or_else(|| if parts.len() == 1 { r0.clone() } else { none() });
                    let c1 = g(3).unwrap_or_else(|| if parts.len() == 1 { r0.clone() } else { c0.clone() });
                    for (n, v) in [("grid-row-start", r0), ("grid-column-start", c0), ("grid-row-end", r1), ("grid-column-end", c1)] {
                        out.push(decl(n, v, imp));
                    }
                } else {
                    let first = parts.first().cloned().unwrap_or_default();
                    let second = parts.get(1).cloned().unwrap_or_else(|| {
                        // "span 2" da solo = inizio automatico; un nome vale per i due lati.
                        if matches!(parse_line(&first), Some(GridLine::Name(_))) { first.clone() } else { none() }
                    });
                    out.push(decl(a, first, imp));
                    out.push(decl(b, second, imp));
                }
            }
            "gap" | "grid-gap" => {
                if let Some(r) = w.first() {
                    out.push(decl("row-gap", r.clone(), imp));
                    out.push(decl("column-gap", w.get(1).unwrap_or(r).clone(), imp));
                }
            }
            "text-decoration" => out.push(decl("text-decoration-line", d.value.clone(), imp)),
            "list-style" => {
                for part in &w {
                    if is_keyword(part).is_some() {
                        out.push(decl("list-style-type", part.clone(), imp));
                    }
                }
            }
            "overflow" => out.push(decl("overflow-x", w.first().cloned().unwrap_or_default(), imp)),
            "inset" => box_sides_inset(&w, imp, &mut out),
            "place-items" => {
                if let Some(a) = w.first() {
                    out.push(decl("align-items", a.clone(), imp));
                }
            }
            _ => out.push(d),
        }
    }
    out
}

fn box_sides_inset(w: &[Vec<Cv>], imp: bool, out: &mut Vec<Declaration>) {
    if let Some(v) = four(w) {
        for (i, s) in SIDES.iter().enumerate() {
            out.push(decl(s, v[i].clone(), imp));
        }
    }
}

// --- Cascata --------------------------------------------------------------------------------------

/// Risultato della cascata per tutto il documento: uno stile per nodo elemento.
pub struct Styles {
    pub styles: Vec<Option<ComputedStyle>>,
}

impl Styles {
    pub fn get(&self, n: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(n).and_then(|s| s.as_ref())
    }
}

/// Fogli `<style>` del documento, in ordine (i `<link>` vanno caricati da chi chiama).
pub fn document_stylesheets(doc: &Document, vp: Viewport) -> Vec<Stylesheet> {
    let mut out = Vec::new();
    for n in doc.find_all("style") {
        let media_ok = doc.element(n).and_then(|e| e.attr("media")).map_or(true, |m| {
            let toks: Vec<Cv> = super::syntax::tokenize(m).into_iter().map(Cv::Tok).collect();
            // Le parentesi vanno raggruppate: si passa dal parser.
            let sheet = parse_stylesheet(&alloc::format!("@media {m} {{}}"));
            match sheet.first() {
                Some(Rule::At { prelude, .. }) => media_matches(prelude, vp),
                _ => media_matches(&toks, vp),
            }
        });
        if media_ok {
            out.push(Stylesheet::parse(&doc.text_content(n), Origin::Author, vp));
        }
    }
    out
}

/// Calcola gli stili di tutti gli elementi. `sheets` comprende il foglio UA e quelli dell'autore.
/// Regole indicizzate per la chiave del composto soggetto (il più a destra, `parts[0]`) (id, classe, tipo): per ogni elemento
/// si provano solo quelle che possono combaciare, in ordine di foglio (come fanno i motori veri).
struct RuleIndex<'a> {
    rules: Vec<(Origin, &'a StyleRule)>,
    by: alloc::collections::BTreeMap<(u8, String), Vec<usize>>,
    any: Vec<usize>,
}

impl<'a> RuleIndex<'a> {
    fn new(sheets: &'a [Stylesheet], pseudo: bool) -> Self {
        use super::selector::Simple;
        let mut ix = RuleIndex { rules: Vec::new(), by: Default::default(), any: Vec::new() };
        for sheet in sheets {
            for rule in &sheet.rules {
                let i = ix.rules.len();
                ix.rules.push((sheet.origin, rule));
                for sel in rule.selectors.iter().filter(|s| s.pseudo_element.is_some() == pseudo || !pseudo) {
                    let last = sel.parts.first().map(|p| p.0.as_slice()).unwrap_or(&[]);
                    let key = last.iter().find_map(|x| match x { Simple::Id(v) => Some((0, v.clone())), _ => None })
                        .or_else(|| last.iter().find_map(|x| match x { Simple::Class(v) => Some((1, v.clone())), _ => None }))
                        .or_else(|| last.iter().find_map(|x| match x { Simple::Type(v) => Some((2, v.to_ascii_lowercase())), _ => None }));
                    match key {
                        Some(k) => ix.by.entry(k).or_default().push(i),
                        None => ix.any.push(i),
                    }
                }
            }
        }
        ix
    }

    /// Indici (in ordine) delle regole candidate per l'elemento.
    fn candidates(&self, e: &crate::dom::Element) -> Vec<usize> {
        let mut v = self.any.clone();
        let mut add = |k: (u8, String)| {
            if let Some(l) = self.by.get(&k) {
                v.extend_from_slice(l);
            }
        };
        if let Some(id) = e.attr("id") {
            add((0, String::from(id)));
        }
        for c in e.attr("class").unwrap_or("").split_ascii_whitespace() {
            add((1, String::from(c)));
        }
        add((2, e.name.to_ascii_lowercase()));
        v.sort_unstable();
        v.dedup();
        v
    }
}

pub fn compute_styles(doc: &Document, sheets: &[Stylesheet], state: &MatchState, vp: Viewport) -> Styles {
    let mut styles: Vec<Option<ComputedStyle>> = alloc::vec![None; doc.nodes.len()];
    let matcher = Matcher { doc, state };
    let ix = RuleIndex::new(sheets, false);
    let root_style = ComputedStyle::initial();
    let mut root_font = 16.0;
    // Visita in ordine di documento: il genitore è sempre calcolato prima dei figli.
    for n in doc.descendants(Document::ROOT) {
        let NodeData::Element(e) = &doc.node(n).data else { continue };
        let parent_style = doc.parent(n).and_then(|p| styles[p].as_ref()).unwrap_or(&root_style).clone();
        // Raccolta delle dichiarazioni con la loro priorità.
        let mut matched: Vec<((u8, Specificity, usize), &Declaration)> = Vec::new();
        for i in ix.candidates(e) {
            let (origin, rule) = ix.rules[i];
            let best = rule.selectors.iter().filter(|s| matcher.matches(s, n)).map(|s| s.specificity()).max();
            if let Some(spec) = best {
                for d in &rule.decls {
                    let rank = match (origin, d.important) {
                        (Origin::UserAgent, false) => 0,
                        (Origin::Author, false) => 1,
                        (Origin::Author, true) => 3,
                        (Origin::UserAgent, true) => 5,
                    };
                    matched.push(((rank, spec, i + 1), d));
                }
            }
        }
        let inline = e.attr("style").map(parse_declarations).unwrap_or_default();
        for d in &inline {
            let rank = if d.important { 4 } else { 2 };
            matched.push(((rank, (u32::MAX, 0, 0), usize::MAX), d));
        }
        // Attributi di presentazione HTML (§15.3): priorità più bassa tra quelle d'autore.
        let presentational = presentational_hints(e);
        for d in &presentational {
            matched.push(((1, (0, 0, 0), 0), d));
        }
        let is_root = doc.parent(n) == Some(Document::ROOT);
        let keep = if matched.iter().any(|(_, d)| d.name.contains("animation")) { matched.clone() } else { Vec::new() };
        let mut style = cascade(matched, &parent_style, is_root, &mut root_font, vp);
        if let Some(a) = style.anim.as_mut() {
            // Ogni fotogramma: le regole dell'elemento più quelle del fotogramma, sopra a tutto.
            let kf = sheets.iter().rev().find_map(|sh| sh.keyframes.iter().rev().find(|k| k.0 == a.name));
            for (t, decls) in kf.map(|k| k.1.as_slice()).unwrap_or(&[]) {
                let mut m = keep.clone();
                m.extend(decls.iter().map(|d| ((6, (0, 0, 0), 0), d)));
                let mut rf = root_font;
                let f = cascade(m, &parent_style, false, &mut rf, vp);
                a.frames.push(Frame { t: *t, opacity: f.opacity, translate: f.translate, rot: f.rot, sc: f.sc });
            }
        }
        let own = Frame { t: 0.0, opacity: style.opacity, translate: style.translate, rot: style.rot, sc: style.sc };
        if let Some(a) = style.anim.as_mut().filter(|a| !a.frames.is_empty()) {
            // Senza `from` o `to` vale lo stile dell'elemento.
            if a.frames[0].t > 0.0 {
                a.frames.insert(0, own);
            }
            if a.frames[a.frames.len() - 1].t < 1.0 {
                a.frames.push(Frame { t: 1.0, ..own });
            }
        }
        if style.anim.as_ref().is_some_and(|a| a.frames.len() < 2 || a.dur <= 0.0) {
            style.anim = None;
        }
        if let Some(t) = style.trans.filter(|t| t.dur > 0.0 && t.moves && style.anim.is_none()) {
            // Fotogrammi fermi: il browser cambia il primo se il valore è cambiato.
            let frames = alloc::vec![own, Frame { t: 1.0, ..own }];
            style.anim = Some(alloc::boxed::Box::new(Anim { dur: t.dur, delay: t.delay, iter: 1.0, ease: t.ease, fill: 3, frames, trans: true, ..Anim::default() }));
        }
        styles[n] = Some(style);
    }
    Styles { styles }
}

/// Valore di `content` come testo: stringhe, `attr(x)`; `none`/`normal`/altro = niente casella.
fn content_text(v: &[Cv], e: &crate::dom::Element) -> Option<String> {
    let mut out = String::new();
    let mut any = false;
    for c in v {
        match c {
            Cv::Tok(Tok::Str(t)) => {
                out.push_str(t);
                any = true;
            }
            Cv::Func(f, args) if f.eq_ignore_ascii_case("attr") => {
                if let Some(Cv::Tok(Tok::Ident(n))) = args.iter().find(|a| !matches!(a, Cv::Tok(Tok::Ws))) {
                    out.push_str(e.attr(n).unwrap_or(""));
                    any = true;
                }
            }
            Cv::Tok(Tok::Ws) => {}
            _ => return None,
        }
    }
    any.then_some(out)
}

/// Genera i pseudo-elementi `::before`/`::after` con `content`: ognuno diventa un `<span
/// data-hk-pseudo>` con il suo testo, primo o ultimo figlio dell'elemento, con lo stile delle regole
/// che lo riguardano. Va chiamata dopo `compute_styles` (i selettori non vedono i nodi generati).
pub fn generate_pseudos(doc: &mut Document, sheets: &[Stylesheet], state: &MatchState, vp: Viewport, styles: &mut Styles) {
    let root_font = doc.children(Document::ROOT).iter().find_map(|&c| styles.get(c)).map_or(16.0, |s| s.font_size);
    let ix = RuleIndex::new(sheets, true);
    if ix.by.is_empty() && ix.any.is_empty() {
        return;
    }
    for n in doc.descendants(Document::ROOT) {
        let Some(parent_style) = styles.get(n).cloned() else { continue };
        let Some(el) = doc.element(n).cloned() else { continue };
        for kind in ["before", "after"] {
            let matcher = Matcher { doc, state };
            let mut matched: Vec<((u8, Specificity, usize), Declaration)> = Vec::new();
            for i in ix.candidates(&el) {
                let (origin, rule) = ix.rules[i];
                let best = rule.selectors.iter().filter(|s| matcher.matches_pseudo(s, n, kind)).map(|s| s.specificity()).max();
                if let Some(spec) = best {
                    for d in &rule.decls {
                        let rank = match (origin, d.important) {
                            (Origin::UserAgent, false) => 0,
                            (Origin::Author, false) => 1,
                            (Origin::Author, true) => 3,
                            (Origin::UserAgent, true) => 5,
                        };
                        matched.push(((rank, spec, i + 1), d.clone()));
                    }
                }
            }
            if matched.is_empty() {
                continue;
            }
            let refs: Vec<_> = matched.iter().map(|(k, d)| (*k, d)).collect();
            let mut sorted = refs.clone();
            sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let Some(text) = sorted.iter().rev().find(|(_, d)| d.name == "content").and_then(|(_, d)| content_text(&d.value, &el)) else {
                continue;
            };
            let mut rf = root_font;
            let style = cascade(refs, &parent_style, false, &mut rf, vp);
            let node = doc.create(NodeData::Element(crate::dom::Element {
                name: "span".into(),
                ns: crate::dom::Namespace::Html,
                attrs: alloc::vec![crate::html::tokenizer::Attribute { name: "data-hk-pseudo".into(), value: kind.into() }],
                template_contents: None,
            }));
            if !text.is_empty() {
                let t = doc.create(NodeData::Text(text));
                doc.append(node, t);
            }
            match (kind, doc.children(n).first().copied()) {
                ("before", Some(first)) => doc.insert_before(n, node, first),
                _ => doc.append(n, node),
            }
            if styles.styles.len() < doc.nodes.len() {
                styles.styles.resize(doc.nodes.len(), None);
            }
            styles.styles[node] = Some(style);
        }
    }
}

/// Dalle dichiarazioni che corrispondono (con priorità) allo stile calcolato.
fn cascade(mut matched: Vec<((u8, Specificity, usize), &Declaration)>, parent_style: &ComputedStyle, is_root: bool, root_font: &mut f32, vp: Viewport) -> ComputedStyle {
        matched.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut style = ComputedStyle::inherit_from(parent_style);
        // Proprietà personalizzate prima di tutto (servono a var()).
        for (_, d) in &matched {
            if d.name.starts_with("--") {
                style.custom.retain(|(k, _)| *k != d.name);
                style.custom.push((d.name.clone(), d.value.clone()));
            }
        }
        // Ultima dichiarazione vincente per proprietà.
        let mut winners: Vec<(String, Vec<Cv>)> = Vec::new();
        for (_, d) in &matched {
            if d.name.starts_with("--") {
                continue;
            }
            let v = substitute_vars(&d.value, &style.custom, 0);
            for long in expand_shorthands(alloc::vec![Declaration { name: d.name.clone(), value: v, important: d.important }]) {
                winners.retain(|(k, _)| *k != long.name);
                winners.push((long.name, long.value));
            }
        }
        // font-size prima: le em delle altre proprietà dipendono da esso.
        winners.sort_by_key(|(k, _)| if k == "font-size" { 0 } else { 1 });
        for (name, value) in winners {
            let ctx = UnitCtx { font_size: style.font_size, root_font_size: *root_font, vw: vp.width, vh: vp.height };
            apply(&mut style, parent_style, &name, &value, &ctx);
            if is_root && name == "font-size" {
                *root_font = style.font_size;
            }
        }
        fixup(&mut style, parent_style, is_root);
    style
}

/// Correzioni dopo la cascata (CSS 2.1 §9.7 e Display 3: blockificazione).
fn fixup(s: &mut ComputedStyle, parent: &ComputedStyle, is_root: bool) {
    if s.bg_clip_text {
        // Testo colorato dallo sfondo: un colore pieno, quello centrale della sfumatura.
        let g = s.background_gradient.take().and_then(|g| g.stops.get(g.stops.len() / 2).map(|x| x.1));
        let c = g.unwrap_or(s.background_color);
        if s.color.a == 0 && c.a > 0 {
            s.color = Color { a: 255, ..c };
        }
        (s.background_color, s.background_image) = (Color::TRANSPARENT, None);
    }
    let blockify = is_root || s.float || matches!(s.position, Position::Absolute | Position::Fixed)
        || matches!(parent.display, Display::Flex | Display::InlineFlex);
    if blockify && s.display != Display::None {
        s.display = match s.display {
            Display::Inline | Display::InlineBlock | Display::TableCell | Display::TableRow | Display::TableGroup => {
                Display::Block
            }
            Display::InlineFlex => Display::Flex,
            d => d,
        };
    }
}

/// Attributi HTML che diventano stile: `bgcolor`, `color` di font, `width`/`height`, `align`.
fn presentational_hints(e: &crate::dom::Element) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut push = |name: &str, css: &str| {
        if let Some(d) = parse_declarations(&alloc::format!("{name}: {css}")).pop() {
            out.push(d);
        }
    };
    if let Some(c) = e.attr("bgcolor") {
        push("background-color", c);
    }
    if e.name == "font" {
        if let Some(c) = e.attr("color") {
            push("color", c);
        }
    }
    if matches!(e.name.as_str(), "img" | "table" | "td" | "th" | "iframe" | "video" | "canvas" | "hr") {
        for attr in ["width", "height"] {
            if let Some(v) = e.attr(attr) {
                let v = v.trim();
                if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    push(attr, &alloc::format!("{v}px"));
                } else if v.ends_with('%') {
                    push(attr, v);
                }
            }
        }
    }
    if e.name == "table" {
        if let Some(cs) = e.attr("cellspacing").map(str::trim).filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())) {
            push("border-spacing", &alloc::format!("{cs}px"));
        }
    }
    if let Some(a) = e.attr("align") {
        if matches!(e.name.as_str(), "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th") {
            push("text-align", a);
        }
    }
    if e.name == "table" {
        if let Some(b) = e.attr("border") {
            let px = b.trim().parse::<f32>().unwrap_or(1.0);
            if px > 0.0 {
                push("border", &alloc::format!("{px}px outset gray"));
                out.extend(expand_shorthands(out.clone()));
            }
        }
    }
    out
}

/// Sostituisce `var(--x, fallback)` con il valore della proprietà personalizzata.
fn substitute_vars(v: &[Cv], custom: &[(String, Vec<Cv>)], depth: u32) -> Vec<Cv> {
    if depth > 16 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for cv in v {
        match cv {
            Cv::Func(f, args) if f == "var" => {
                let name = args.iter().find_map(|a| match a {
                    Cv::Tok(Tok::Ident(n)) if n.starts_with("--") => Some(n.clone()),
                    _ => None,
                });
                let fallback: Option<Vec<Cv>> =
                    args.iter().position(|a| *a == Cv::Tok(Tok::Comma)).map(|i| args[i + 1..].to_vec());
                let found = name.and_then(|n| custom.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()));
                if let Some(val) = found.or(fallback) {
                    let mut val = substitute_vars(&val, custom, depth + 1);
                    while val.first() == Some(&Cv::Tok(Tok::Ws)) {
                        val.remove(0);
                    }
                    out.extend(val);
                }
            }
            Cv::Func(f, args) => out.push(Cv::Func(f.clone(), substitute_vars(args, custom, depth + 1))),
            Cv::Block(c, inner) => out.push(Cv::Block(*c, substitute_vars(inner, custom, depth + 1))),
            other => out.push(other.clone()),
        }
    }
    out
}

fn single(v: &[Cv]) -> Option<&Cv> {
    let items: Vec<&Cv> = v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    if items.len() == 1 {
        Some(items[0])
    } else {
        None
    }
}

fn ident(v: &[Cv]) -> Option<String> {
    match single(v)? {
        Cv::Tok(Tok::Ident(i)) => Some(i.to_ascii_lowercase()),
        _ => None,
    }
}

fn size(v: &[Cv], ctx: &UnitCtx) -> Option<Size> {
    if ident(v).as_deref() == Some("auto") {
        return Some(Size::Auto);
    }
    parse_lp(single(v)?, ctx).map(Size::Lp)
}

/// Angolo in gradi (`deg`, `turn`, `rad`, `grad`; 0 senza unità).
fn angle(c: &Cv) -> Option<f32> {
    match c {
        Cv::Tok(Tok::Dimension(n, u)) => Some(match u.to_ascii_lowercase().as_str() {
            "deg" => *n,
            "turn" => n * 360.0,
            "rad" => n * 57.29578,
            "grad" => n * 0.9,
            _ => return None,
        }),
        Cv::Tok(Tok::Number(n, _)) if *n == 0.0 => Some(0.0),
        _ => None,
    }
}

/// Matrice 2×2 di rotazione di `d` gradi.
pub fn rotation(d: f32) -> [f32; 4] {
    let (s, c) = (sin(d.to_radians()), cos(d.to_radians()));
    [c, s, -s, c]
}

/// Prodotto di matrici 2×2 per colonne (`m` poi `f`).
pub fn mul(m: [f32; 4], f: [f32; 4]) -> [f32; 4] {
    [m[0] * f[0] + m[2] * f[1], m[1] * f[0] + m[3] * f[1], m[0] * f[2] + m[2] * f[3], m[1] * f[2] + m[3] * f[3]]
}

fn number(v: &[Cv]) -> Option<f32> {
    match single(v)? {
        Cv::Tok(Tok::Number(n, _)) => Some(*n),
        _ => None,
    }
}

fn side_index(name: &str) -> Option<usize> {
    SIDES.iter().position(|s| name.contains(s))
}

/// Applica una dichiarazione già vincente. I valori non validi vengono ignorati.
fn apply(s: &mut ComputedStyle, p: &ComputedStyle, name: &str, v: &[Cv], ctx: &UnitCtx) {
    if v.is_empty() {
        return;
    }
    match ident(v).as_deref() {
        Some("inherit") => return inherit_one(s, p, name),
        Some("initial") => return initial_one(s, name),
        Some("unset") | Some("revert") | Some("revert-layer") => {
            return if is_inherited(name) { inherit_one(s, p, name) } else { initial_one(s, name) }
        }
        _ => {}
    }
    let kw = ident(v);
    let k = kw.as_deref().unwrap_or("");
    match name {
        "display" => {
            s.is_grid = matches!(k, "grid" | "inline-grid");
            s.display = match k {
                "none" => Display::None,
                "block" | "flow-root" => Display::Block,
                "inline" => Display::Inline,
                "inline-block" | "inline-table" => Display::InlineBlock,
                "list-item" => Display::ListItem,
                "flex" | "grid" => Display::Flex,
                "inline-flex" | "inline-grid" => Display::InlineFlex,
                "table" => Display::Table,
                "table-row" => Display::TableRow,
                "table-cell" => Display::TableCell,
                "table-row-group" | "table-header-group" | "table-footer-group" | "table-caption" => Display::TableGroup,
                "contents" => Display::Contents,
                _ => {
                    // Sintassi a due valori: "block flex", "inline flow-root".
                    let w: Vec<String> = words(v).iter().filter_map(|x| is_keyword(x)).collect();
                    match (w.first().map(String::as_str), w.get(1).map(String::as_str)) {
                        (Some("block"), Some("flex" | "grid")) => Display::Flex,
                        (Some("inline"), Some("flex" | "grid")) => Display::InlineFlex,
                        (Some("inline"), Some("flow-root")) => Display::InlineBlock,
                        (Some("block"), Some("flow" | "flow-root")) => Display::Block,
                        _ => return,
                    }
                }
            }
        }
        "position" => {
            s.position = match k {
                "static" => Position::Static,
                "relative" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                "sticky" => Position::Sticky,
                _ => return,
            }
        }
        "float" => {
            s.float = matches!(k, "left" | "right" | "inline-start" | "inline-end");
            s.float_right = matches!(k, "right" | "inline-end");
        }
        "clear" => {
            s.clear = match k {
                "left" | "inline-start" => (true, false),
                "right" | "inline-end" => (false, true),
                "both" => (true, true),
                _ => (false, false),
            }
        }
        "visibility" => s.visibility_hidden = matches!(k, "hidden" | "collapse"),
        "color" => {
            if let Some(c) = parse_color(v, p.color) {
                s.color = c;
            }
        }
        "background-color" => {
            if let Some(c) = parse_color(v, s.color) {
                s.background_color = c;
            }
        }
        "background-image" => {
            s.background_gradient = v.iter().find_map(|c| match c {
                Cv::Func(f, a) if f.ends_with("gradient") => parse_gradient(&f.to_ascii_lowercase(), a, ctx, s.color),
                _ => None,
            });
            s.background_image = v.iter().find_map(|c| match c {
                Cv::Tok(Tok::Url(u)) => Some(u.clone()),
                Cv::Func(f, a) if f == "url" => a.iter().find_map(|x| match x {
                    Cv::Tok(Tok::Str(u)) => Some(u.clone()),
                    _ => None,
                }),
                _ => None,
            })
        }
        "font-size" => {
            let pf = p.font_size;
            let new = match k {
                "xx-small" => Some(9.0),
                "x-small" => Some(10.0),
                "small" => Some(13.0),
                "medium" => Some(16.0),
                "large" => Some(18.0),
                "x-large" => Some(24.0),
                "xx-large" => Some(32.0),
                "xxx-large" => Some(48.0),
                "smaller" => Some(pf / 1.2),
                "larger" => Some(pf * 1.2),
                _ => {
                    // em e % sono relativi al font del genitore.
                    let pctx = UnitCtx { font_size: pf, ..*ctx };
                    single(v).and_then(|c| parse_lp(c, &pctx)).map(|lp| lp.resolve(pf))
                }
            };
            if let Some(f) = new {
                if f >= 0.0 {
                    s.font_size = f;
                }
            }
        }
        "font-weight" => {
            s.font_weight = match k {
                "normal" => 400,
                "bold" => 700,
                "bolder" => if p.font_weight < 350 { 400 } else if p.font_weight < 550 { 700 } else { 900 },
                "lighter" => if p.font_weight < 550 { 100 } else if p.font_weight < 750 { 400 } else { 700 },
                _ => match number(v) {
                    Some(n) if (1.0..=1000.0).contains(&n) => n as u16,
                    _ => return,
                },
            }
        }
        "font-style" => s.italic = matches!(k, "italic" | "oblique"),
        "font-family" => {
            let fams: Vec<String> = split_commas(v)
                .iter()
                .filter_map(|f| {
                    let mut name = String::new();
                    for c in f.iter() {
                        match c {
                            Cv::Tok(Tok::Str(x)) => name.push_str(x),
                            Cv::Tok(Tok::Ident(x)) => {
                                if !name.is_empty() {
                                    name.push(' ');
                                }
                                name.push_str(x);
                            }
                            _ => {}
                        }
                    }
                    (!name.is_empty()).then_some(name)
                })
                .collect();
            if !fams.is_empty() {
                s.monospace = fams.iter().any(|f| {
                    let l = f.to_ascii_lowercase();
                    l == "monospace" || l.contains("mono") || l.contains("courier") || l == "consolas" || l == "menlo"
                });
                s.font_family = fams;
            }
        }
        "line-height" => {
            if k == "normal" {
                s.line_height = LineHeight::Normal;
            } else if let Some(n) = number(v) {
                s.line_height = LineHeight::Number(n);
            } else if let Some(lp) = single(v).and_then(|c| parse_lp(c, ctx)) {
                // Le percentuali si riferiscono al font dell'elemento.
                s.line_height = LineHeight::Px(lp.resolve(s.font_size));
            }
        }
        "text-align" => {
            s.text_align = match k {
                "left" | "start" | "-webkit-left" => TextAlign::Left,
                "right" | "end" | "-webkit-right" => TextAlign::Right,
                "center" | "-webkit-center" => TextAlign::Center,
                "justify" => TextAlign::Justify,
                _ => return,
            }
        }
        "text-decoration-line" => {
            let w: Vec<String> = words(v).iter().filter_map(|x| is_keyword(x)).collect();
            s.underline = w.iter().any(|x| x == "underline");
            s.line_through = w.iter().any(|x| x == "line-through");
        }
        "white-space" | "white-space-collapse" => {
            s.white_space = match k {
                "normal" => WhiteSpace::Normal,
                "pre" | "preserve" => WhiteSpace::Pre,
                "nowrap" => WhiteSpace::Nowrap,
                "pre-wrap" | "break-spaces" => WhiteSpace::PreWrap,
                "pre-line" | "preserve-breaks" => WhiteSpace::PreLine,
                _ => return,
            }
        }
        "text-transform" => {
            s.text_transform = match k {
                "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase,
                "capitalize" => TextTransform::Capitalize,
                _ => TextTransform::None,
            }
        }
        "text-indent" => {
            if let Some(lp) = single(v).and_then(|c| parse_lp(c, ctx)) {
                s.text_indent = lp;
            }
        }
        "letter-spacing" => {
            if k == "normal" {
                s.letter_spacing = 0.0;
            } else if let Some(lp) = single(v).and_then(|c| parse_lp(c, ctx)) {
                s.letter_spacing = lp.px;
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            if let (Some(i), Some(sz)) = (side_index(name), size(v, ctx)) {
                s.margin[i] = sz;
            }
        }
        "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            if let (Some(i), Some(lp)) = (side_index(name), single(v).and_then(|c| parse_lp(c, ctx))) {
                if lp.px >= 0.0 && lp.pct >= 0.0 {
                    s.padding[i] = lp;
                }
            }
        }
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            let w = match k {
                "thin" => Some(1.0),
                "medium" => Some(3.0),
                "thick" => Some(5.0),
                _ => single(v).and_then(|c| parse_lp(c, ctx)).map(|l| l.px),
            };
            if let (Some(i), Some(w)) = (side_index(name), w) {
                s.border_width[i] = w.max(0.0);
            }
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            if let Some(i) = side_index(name) {
                s.border_style[i] = match k {
                    "none" | "hidden" => BorderStyle::None,
                    "solid" => BorderStyle::Solid,
                    "dashed" => BorderStyle::Dashed,
                    "dotted" => BorderStyle::Dotted,
                    "double" => BorderStyle::Double,
                    "groove" | "ridge" | "inset" | "outset" => BorderStyle::Other,
                    _ => return,
                };
            }
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            if let (Some(i), Some(c)) = (side_index(name), parse_color(v, s.color)) {
                s.border_color[i] = c;
            }
        }
        "border-radius" => {
            if let Some(lp) = v.iter().find_map(|c| parse_lp(c, ctx)) {
                // Percentuale salvata in negativo: la risolve il layout sul box.
                s.border_radius = if lp.pct > 0.0 { -lp.pct } else { lp.px };
            }
        }
        "width" | "height" => {
            if let Some(sz) = size(v, ctx) {
                if name == "width" {
                    s.width = sz;
                } else {
                    s.height = sz;
                }
            }
        }
        "min-width" | "min-height" => {
            if let Some(lp) = single(v).and_then(|c| parse_lp(c, ctx)) {
                if name == "min-width" {
                    s.min_width = lp;
                } else {
                    s.min_height = lp;
                }
            }
        }
        "max-width" | "max-height" => {
            let val = if k == "none" { None } else { single(v).and_then(|c| parse_lp(c, ctx)) };
            if k == "none" || val.is_some() {
                if name == "max-width" {
                    s.max_width = val;
                } else {
                    s.max_height = val;
                }
            }
        }
        "box-sizing" => s.border_box = k == "border-box",
        "flex-direction" => {
            s.flex_direction = match k {
                "row" => FlexDirection::Row,
                "row-reverse" => FlexDirection::RowReverse,
                "column" => FlexDirection::Column,
                "column-reverse" => FlexDirection::ColumnReverse,
                _ => return,
            }
        }
        "flex-wrap" => s.flex_wrap = matches!(k, "wrap" | "wrap-reverse"),
        "justify-content" => {
            s.justify_content = match k {
                "flex-start" | "start" | "left" | "normal" => Justify::Start,
                "flex-end" | "end" | "right" => Justify::End,
                "center" => Justify::Center,
                "space-between" => Justify::SpaceBetween,
                "space-around" => Justify::SpaceAround,
                "space-evenly" => Justify::SpaceEvenly,
                _ => return,
            }
        }
        "align-items" | "align-self" => {
            let a = match k {
                "stretch" | "normal" => Align::Stretch,
                "flex-start" | "start" | "self-start" => Align::Start,
                "flex-end" | "end" | "self-end" => Align::End,
                "center" => Align::Center,
                "baseline" => Align::Baseline,
                "auto" if name == "align-self" => {
                    s.align_self = None;
                    return;
                }
                _ => return,
            };
            if name == "align-items" {
                s.align_items = a;
            } else {
                s.align_self = Some(a);
            }
        }
        "flex-grow" => {
            if let Some(n) = number(v).filter(|n| *n >= 0.0) {
                s.flex_grow = n;
            }
        }
        "flex-shrink" => {
            if let Some(n) = number(v).filter(|n| *n >= 0.0) {
                s.flex_shrink = n;
            }
        }
        "flex-basis" => {
            if matches!(k, "content" | "auto") {
                s.flex_basis = Size::Auto;
            } else if let Some(sz) = size(v, ctx) {
                s.flex_basis = sz;
            }
        }
        "row-gap" | "column-gap" => {
            let g = if k == "normal" { Some(0.0) } else { single(v).and_then(|c| parse_lp(c, ctx)).map(|l| l.px) };
            if let Some(g) = g {
                if name == "row-gap" {
                    s.row_gap = g;
                } else {
                    s.column_gap = g;
                }
            }
        }
        "border-collapse" => s.border_collapse = k == "collapse",
        "border-spacing" => {
            if let Some(l) = words(v).first().and_then(|w| single(w)).and_then(|c| parse_lp(c, ctx)) {
                s.table_spacing = l.px;
            }
        }
        "background-size" => {
            let t: Vec<&Cv> = v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
            s.background_size = match k {
                "cover" => 1,
                "contain" => 2,
                _ => match (t.first().and_then(|c| parse_lp(c, ctx)), t.get(1).and_then(|c| parse_lp(c, ctx))) {
                    (Some(w), h) => {
                        s.background_wh = (w, h.unwrap_or(Lp { px: -1.0, pct: 0.0 }));
                        3
                    }
                    _ => 0,
                },
            };
        }
        "background-repeat" => s.background_repeat = !k.starts_with("no-repeat"),
        "background-position" => {
            let (mut pos, mut off) = ((0.0, 0.0), (0.0, 0.0));
            let mut i = 0;
            for c in v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
                let f = match c {
                    Cv::Tok(Tok::Ident(x)) => match x.to_ascii_lowercase().as_str() {
                        "left" | "top" => Some(0.0),
                        "center" => Some(0.5),
                        "right" | "bottom" => Some(1.0),
                        _ => None,
                    },
                    Cv::Tok(Tok::Percentage(p)) => Some(p / 100.0),
                    c => {
                        // Lunghezza: frazione 0 più lo spostamento in px.
                        if let Some(l) = parse_lp(c, ctx).filter(|_| i < 2) {
                            if i == 0 { off.0 = l.px } else { off.1 = l.px }
                        }
                        Some(0.0).filter(|_| parse_lp(c, ctx).is_some())
                    }
                };
                if let Some(f) = f {
                    match (c, i) {
                        (Cv::Tok(Tok::Ident(x)), _) if x.eq_ignore_ascii_case("top") || x.eq_ignore_ascii_case("bottom") => pos.1 = f,
                        (_, 0) => pos.0 = f,
                        _ => pos.1 = f,
                    }
                    if i == 0 && f == 0.5 {
                        pos.1 = 0.5;
                    }
                    i += 1;
                }
            }
            (s.background_pos, s.background_off) = (pos, off);
        }
        "animation" | "animation-name" | "animation-duration" | "animation-delay" | "animation-iteration-count" | "animation-direction" | "animation-timing-function" | "animation-fill-mode" | "-webkit-animation" => {
            if k == "none" {
                s.anim = None;
                return;
            }
            let a = s.anim.get_or_insert_with(|| alloc::boxed::Box::new(Anim { iter: 1.0, ease: true, ..Anim::default() }));
            let mut times = 0;
            // Solo la prima animazione dell'elenco.
            for c in v.iter().take_while(|c| !matches!(c, Cv::Tok(Tok::Comma))) {
                match c {
                    Cv::Tok(Tok::Dimension(n, u)) => {
                        let ms = if u.eq_ignore_ascii_case("s") { n * 1000.0 } else if u.eq_ignore_ascii_case("ms") { *n } else { continue };
                        if name == "animation-delay" || times == 1 { a.delay = ms } else { a.dur = ms }
                        times += 1;
                    }
                    Cv::Tok(Tok::Number(n, _)) => a.iter = *n,
                    Cv::Tok(Tok::Ident(x)) => match x.to_ascii_lowercase().as_str() {
                        "infinite" => a.iter = f32::INFINITY,
                        "alternate" | "alternate-reverse" => a.alternate = true,
                        "linear" | "step-start" | "step-end" => a.ease = false,
                        "forwards" => a.fill |= 1,
                        "backwards" => a.fill |= 2,
                        "both" => a.fill = 3,
                        "ease" | "ease-in" | "ease-out" | "ease-in-out" | "normal" | "reverse" | "running" | "paused" | "initial" | "none" => {}
                        _ => a.name = x.clone(),
                    },
                    Cv::Tok(Tok::Str(x)) => a.name = x.clone(),
                    _ => {}
                }
            }
        }
        "transition" | "transition-property" | "transition-duration" | "transition-delay" | "transition-timing-function" | "-webkit-transition" => {
            let t = s.trans.get_or_insert(Trans { ease: true, moves: true, ..Trans::default() });
            // Proprietà che il disegno sa animare; le altre (colori, misure) cambiano subito.
            let moves = |p: &str| matches!(p, "all" | "opacity" | "transform" | "translate" | "rotate" | "scale" | "filter");
            let (mut dur, mut delay, mut any) = (0.0f32, 0.0f32, false);
            for part in split_commas(v) {
                let (mut times, mut prop) = (0, None);
                for c in part {
                    match c {
                        Cv::Tok(Tok::Dimension(n, u)) => {
                            let ms = if u.eq_ignore_ascii_case("s") { n * 1000.0 } else if u.eq_ignore_ascii_case("ms") { *n } else { continue };
                            if name == "transition-delay" || times == 1 { delay = delay.max(ms) } else { dur = dur.max(ms) }
                            times += 1;
                        }
                        Cv::Tok(Tok::Ident(x)) => match x.to_ascii_lowercase().as_str() {
                            "linear" | "step-start" | "step-end" => t.ease = false,
                            p if name != "transition-timing-function" && !p.starts_with("ease") => prop = Some(moves(p)),
                            _ => {}
                        },
                        _ => {}
                    }
                }
                // Senza proprietà vale `all`.
                any |= prop.unwrap_or(true);
            }
            match name {
                "transition-property" => t.moves = any,
                "transition-duration" => t.dur = dur,
                "transition-delay" => t.delay = delay,
                "transition-timing-function" => {}
                _ => (t.dur, t.delay, t.moves) = (dur, delay, any),
            }
            if k == "none" {
                s.trans = None;
            }
        }
        "fill" => {
            if let Some(c) = parse_color(v, s.color) {
                s.fill = Some(c);
            }
        }
        "background-clip" | "-webkit-background-clip" => s.bg_clip_text = k.contains("text"),
        "-webkit-text-fill-color" => {
            if let Some(c) = parse_color(v, s.color) {
                s.color = c;
            }
        }
        "box-shadow" => s.box_shadow = if k == "none" { None } else { parse_shadow(v, ctx, s.color) },
        "transform" => {
            (s.translate, s.xform, s.rot, s.sc) = ((Lp::ZERO, Lp::ZERO), [1.0, 0.0, 0.0, 1.0], 0.0, 1.0);
            for c in v {
                let Cv::Func(f, a) = c else { continue };
                let args: Vec<&Cv> = a.iter().filter(|c| !matches!(c, Cv::Tok(Tok::Ws | Tok::Comma))).collect();
                let lp = |i: usize| args.get(i).and_then(|c| parse_lp(c, ctx));
                let num = |i: usize| match args.get(i) {
                    Some(Cv::Tok(Tok::Number(n, _))) => Some(*n),
                    Some(Cv::Tok(Tok::Percentage(p))) => Some(p / 100.0),
                    _ => None,
                };
                let ang = |i: usize| args.get(i).and_then(|c| angle(c)).unwrap_or(0.0);
                let f = f.to_ascii_lowercase();
                let m = match f.as_str() {
                    "translate" | "translate3d" => {
                        s.translate.0 = lp(0).unwrap_or(s.translate.0);
                        s.translate.1 = lp(1).unwrap_or(s.translate.1);
                        continue;
                    }
                    "translatex" => {
                        s.translate.0 = lp(0).unwrap_or(s.translate.0);
                        continue;
                    }
                    "translatey" => {
                        s.translate.1 = lp(0).unwrap_or(s.translate.1);
                        continue;
                    }
                    "rotate" | "rotatez" => {
                        s.rot += ang(0);
                        rotation(ang(0))
                    }
                    "scale" | "scale3d" => {
                        let x = num(0).unwrap_or(1.0);
                        if num(1).map_or(true, |y| y == x) {
                            s.sc *= x;
                        }
                        [x, 0.0, 0.0, num(1).unwrap_or(x)]
                    }
                    "scalex" => [num(0).unwrap_or(1.0), 0.0, 0.0, 1.0],
                    "scaley" => [1.0, 0.0, 0.0, num(0).unwrap_or(1.0)],
                    "skew" | "skewx" | "skewy" => {
                        let t = |d: f32| sin(d.to_radians()) / cos(d.to_radians());
                        let (x, y) = if f == "skewy" { (0.0, ang(0)) } else { (ang(0), if f == "skew" { ang(1) } else { 0.0 }) };
                        [1.0, t(y), t(x), 1.0]
                    }
                    "matrix" => {
                        let n: Vec<f32> = (0..6).filter_map(num).collect();
                        if n.len() < 6 {
                            continue;
                        }
                        (s.translate.0.px, s.translate.1.px) = (s.translate.0.px + n[4], s.translate.1.px + n[5]);
                        [n[0], n[1], n[2], n[3]]
                    }
                    _ => continue,
                };
                s.xform = mul(s.xform, m);
            }
        }
        "rotate" => {
            if let Some(a) = single(v).and_then(angle) {
                s.rot += a;
                s.xform = mul(s.xform, rotation(a));
            }
        }
        "scale" => {
            if let Some(Cv::Tok(Tok::Number(n, _))) = single(v) {
                s.sc *= n;
                s.xform = mul(s.xform, [*n, 0.0, 0.0, *n]);
            }
        }
        "transform-origin" => {
            let mut o = (Lp { px: 0.0, pct: 50.0 }, Lp { px: 0.0, pct: 50.0 });
            let mut i = 0;
            for c in v.iter().filter(|c| !matches!(c, Cv::Tok(Tok::Ws))) {
                let pct = |p: f32| Lp { px: 0.0, pct: p };
                match c {
                    Cv::Tok(Tok::Ident(k)) => match k.to_ascii_lowercase().as_str() {
                        "left" => o.0 = pct(0.0),
                        "right" => o.0 = pct(100.0),
                        "top" => o.1 = pct(0.0),
                        "bottom" => o.1 = pct(100.0),
                        _ => {}
                    },
                    _ => {
                        if let Some(l) = parse_lp(c, ctx) {
                            if i == 0 { o.0 = l } else if i == 1 { o.1 = l }
                        }
                    }
                }
                i += 1;
            }
            s.origin = o;
        }
        "filter" => {
            let mut f = Filter { blur: 0.0, gray: 0.0, sepia: 0.0, invert: 0.0, bright: 1.0, contrast: 1.0, saturate: 1.0 };
            for c in v {
                let Cv::Func(name, a) = c else { continue };
                let x = a.iter().find_map(|c| match c {
                    Cv::Tok(Tok::Number(n, _)) => Some(*n),
                    Cv::Tok(Tok::Percentage(p)) => Some(p / 100.0),
                    c => parse_lp(c, ctx).map(|l| l.px),
                });
                match name.to_ascii_lowercase().as_str() {
                    "blur" => f.blur = x.unwrap_or(0.0).max(0.0),
                    "grayscale" => f.gray = x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "sepia" => f.sepia = x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "invert" => f.invert = x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "brightness" => f.bright = x.unwrap_or(1.0).max(0.0),
                    "contrast" => f.contrast = x.unwrap_or(1.0).max(0.0),
                    "saturate" => f.saturate = x.unwrap_or(1.0).max(0.0),
                    "opacity" => s.opacity *= x.unwrap_or(1.0).clamp(0.0, 1.0),
                    _ => {}
                }
            }
            s.filter = (f != Filter { blur: 0.0, gray: 0.0, sepia: 0.0, invert: 0.0, bright: 1.0, contrast: 1.0, saturate: 1.0 }).then_some(f);
        }
        "z-index" => {
            s.z_index = if k == "auto" { None } else { number(v).map(|n| n as i32) };
        }
        "grid-template-columns" => {
            if let Some(t) = parse_tracks(v, ctx) {
                s.grid.cols = t;
            }
        }
        "grid-template-rows" => {
            if let Some(t) = parse_tracks(v, ctx) {
                s.grid.rows = t;
            }
        }
        "grid-template-areas" => {
            if let Some(a) = parse_areas(v) {
                s.grid.areas = a;
            }
        }
        "grid-auto-columns" => {
            if let Some(t) = parse_auto_tracks(v, ctx) {
                s.grid.auto_cols = t;
            }
        }
        "grid-auto-rows" => {
            if let Some(t) = parse_auto_tracks(v, ctx) {
                s.grid.auto_rows = t;
            }
        }
        "grid-auto-flow" => s.grid.flow_column = words(v).iter().any(|w| is_keyword(w).as_deref() == Some("column")),
        "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
            if let Some(l) = parse_line(v) {
                let i = match name {
                    "grid-column-start" => 0,
                    "grid-column-end" => 1,
                    "grid-row-start" => 2,
                    _ => 3,
                };
                s.grid_item[i] = l;
            }
        }
        "order" => {
            if let Some(n) = number(v) {
                s.order = n as i32;
            }
        }
        "list-style-type" => {
            s.list_style = match k {
                "none" => ListStyle::None,
                "disc" => ListStyle::Disc,
                "circle" => ListStyle::Circle,
                "square" => ListStyle::Square,
                "decimal" | "decimal-leading-zero" => ListStyle::Decimal,
                "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha,
                "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha,
                "lower-roman" => ListStyle::LowerRoman,
                "upper-roman" => ListStyle::UpperRoman,
                _ => return,
            }
        }
        "opacity" => {
            let o = match single(v) {
                Some(Cv::Tok(Tok::Number(n, _))) => Some(*n),
                Some(Cv::Tok(Tok::Percentage(p))) => Some(p / 100.0),
                _ => None,
            };
            if let Some(o) = o {
                s.opacity = o.clamp(0.0, 1.0);
            }
        }
        "top" | "left" | "right" | "bottom" => {
            if let Some(sz) = size(v, ctx) {
                match name {
                    "top" => s.top = sz,
                    "left" => s.left = sz,
                    "right" => s.right = sz,
                    _ => s.bottom = sz,
                }
            }
        }
        "appearance" | "-webkit-appearance" | "-moz-appearance" => s.no_appearance = k == "none",
        "overflow-x" => s.overflow_hidden = matches!(k, "hidden" | "clip" | "scroll" | "auto"),
        _ => {}
    }
}

fn inherit_one(s: &mut ComputedStyle, p: &ComputedStyle, name: &str) {
    let i = side_index(name).unwrap_or(0);
    match name {
        "display" => s.display = p.display,
        "color" => s.color = p.color,
        "background-color" => s.background_color = p.background_color,
        "font-size" => s.font_size = p.font_size,
        "font-weight" => s.font_weight = p.font_weight,
        "font-style" => s.italic = p.italic,
        "font-family" => {
            s.font_family = p.font_family.clone();
            s.monospace = p.monospace;
        }
        "line-height" => s.line_height = p.line_height,
        "text-align" => s.text_align = p.text_align,
        "white-space" => s.white_space = p.white_space,
        "width" => s.width = p.width,
        "height" => s.height = p.height,
        n if n.starts_with("margin-") => s.margin[i] = p.margin[i],
        n if n.starts_with("padding-") => s.padding[i] = p.padding[i],
        n if n.ends_with("-width") && n.starts_with("border-") => s.border_width[i] = p.border_width[i],
        n if n.ends_with("-style") && n.starts_with("border-") => s.border_style[i] = p.border_style[i],
        n if n.ends_with("-color") && n.starts_with("border-") => s.border_color[i] = p.border_color[i],
        "text-decoration-line" => {
            s.underline = p.underline;
            s.line_through = p.line_through;
        }
        "visibility" => s.visibility_hidden = p.visibility_hidden,
        "list-style-type" => s.list_style = p.list_style,
        _ => {}
    }
}

fn initial_one(s: &mut ComputedStyle, name: &str) {
    let init = ComputedStyle::initial();
    inherit_one(s, &init, name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse;

    const VP: Viewport = Viewport { width: 800.0, height: 600.0 };

    fn styles_for(html: &str) -> (Document, Styles) {
        let doc = parse(html);
        let mut sheets = alloc::vec![Stylesheet::parse(UA_CSS, Origin::UserAgent, VP)];
        sheets.extend(document_stylesheets(&doc, VP));
        let st = compute_styles(&doc, &sheets, &MatchState::default(), VP);
        (doc, st)
    }

    fn style_of<'a>(doc: &Document, st: &'a Styles, id: &str) -> &'a ComputedStyle {
        st.get(doc.get_element_by_id(id).unwrap()).unwrap()
    }

    #[test]
    fn ua_defaults() {
        let (doc, st) = styles_for("<h1 id=h>T</h1><p id=p>x <b id=b>y</b></p><div id=d hidden></div><a id=a href=#>l</a>");
        let h = style_of(&doc, &st, "h");
        assert_eq!(h.display, Display::Block);
        assert_eq!(h.font_size, 32.0);
        assert!(h.bold());
        assert_eq!(h.margin[0], Size::Lp(Lp::px(32.0 * 0.67)));
        assert_eq!(style_of(&doc, &st, "b").font_weight, 700);
        assert_eq!(style_of(&doc, &st, "b").display, Display::Inline);
        assert_eq!(style_of(&doc, &st, "d").display, Display::None);
        let a = style_of(&doc, &st, "a");
        assert_eq!(a.color, Color::rgb(0, 0, 0xee));
        assert!(a.underline);
        let body = st.get(doc.find("body").unwrap()).unwrap();
        assert_eq!(body.margin[3], Size::Lp(Lp::px(8.0)));
    }

    #[test]
    fn specificity_order_and_importance() {
        let (doc, st) = styles_for(
            "<style>#x { color: red } p.c { color: blue } p { color: green !important } .c { background: yellow } .c { background-color: navy }</style>\
             <p id=x class=c>a</p><p id=y class=c style='color: purple'>b</p><p id=z style='color: purple'>c</p>",
        );
        assert_eq!(style_of(&doc, &st, "x").color, Color::rgb(0, 128, 0), "!important batte l'id");
        assert_eq!(style_of(&doc, &st, "x").background_color, Color::rgb(0, 0, 128), "a parità vince l'ultima");
        assert_eq!(style_of(&doc, &st, "z").color, Color::rgb(0, 128, 0), "!important batte style normale");
        let (doc2, st2) = styles_for("<style>p { color: red }</style><p id=q style='color: blue !important'>x</p>");
        assert_eq!(style_of(&doc2, &st2, "q").color, Color::rgb(0, 0, 255));
        let (doc3, st3) = styles_for("<style>#i.j { color: red } p { color: blue }</style><p id=i class=j style='color: lime'>x</p>");
        assert_eq!(style_of(&doc3, &st3, "i").color, Color::rgb(0, 255, 0), "style batte qualsiasi selettore");
    }

    #[test]
    fn inheritance_and_keywords() {
        let (doc, st) = styles_for(
            "<style>div { color: red; border: 2px solid blue; font-size: 20px } span { border-color: inherit } em { color: initial } i { font-size: 1.5em; padding: 1em }</style>\
             <div><span id=s>a</span><em id=e>b</em><i id=i>c</i></div>",
        );
        let s = style_of(&doc, &st, "s");
        assert_eq!(s.color, Color::rgb(255, 0, 0), "color si eredita");
        assert_eq!(s.border(0), 0.0, "border non si eredita");
        assert_eq!(s.border_color[0], Color::rgb(0, 0, 255), "inherit esplicito");
        assert_eq!(style_of(&doc, &st, "e").color, Color::BLACK);
        let i = style_of(&doc, &st, "i");
        assert_eq!(i.font_size, 30.0, "em del font-size relativa al genitore");
        assert_eq!(i.padding[0], Lp::px(30.0), "em delle altre proprietà relativa al proprio font");
    }

    #[test]
    fn shorthands_expand() {
        let (doc, st) = styles_for(
            "<style>#a { margin: 1px 2px 3px; padding: 4px 5px; border: thin dashed #f00 } #b { font: italic bold 12px/2 Courier, monospace } #c { flex: 1; display: flex } #d { border-left: 3px solid; background: red url(x.png) }</style>\
             <p id=a>x</p><p id=b>x</p><div id=c></div><p id=d>x</p>",
        );
        let a = style_of(&doc, &st, "a");
        assert_eq!(a.margin, [Size::Lp(Lp::px(1.0)), Size::Lp(Lp::px(2.0)), Size::Lp(Lp::px(3.0)), Size::Lp(Lp::px(2.0))]);
        assert_eq!(a.padding[3], Lp::px(5.0));
        assert_eq!(a.border(1), 1.0);
        assert_eq!(a.border_style[2], BorderStyle::Dashed);
        assert_eq!(a.border_color[3], Color::rgb(255, 0, 0));
        let b = style_of(&doc, &st, "b");
        assert!(b.italic && b.bold() && b.monospace);
        assert_eq!(b.font_size, 12.0);
        assert_eq!(b.line_height_px(), 24.0);
        let c = style_of(&doc, &st, "c");
        assert_eq!((c.flex_grow, c.flex_shrink, c.flex_basis), (1.0, 1.0, Size::Lp(Lp::ZERO)));
        let d = style_of(&doc, &st, "d");
        assert_eq!(d.border(3), 3.0);
        assert_eq!(d.border_color[3], Color::BLACK, "currentcolor");
        assert_eq!(d.background_color, Color::rgb(255, 0, 0));
        assert_eq!(d.background_image.as_deref(), Some("x.png"));
    }

    #[test]
    fn custom_properties_and_var() {
        let (doc, st) = styles_for(
            "<style>:root { --main: #00f; --gap: 10px } div { color: var(--main); padding: var(--gap) calc(var(--gap) * 2) } p { color: var(--nope, green) } </style>\
             <div id=d><p id=p>x</p></div>",
        );
        let d = style_of(&doc, &st, "d");
        assert_eq!(d.color, Color::rgb(0, 0, 255));
        assert_eq!(d.padding[0], Lp::px(10.0));
        assert_eq!(d.padding[1], Lp::px(20.0));
        assert_eq!(style_of(&doc, &st, "p").color, Color::rgb(0, 128, 0));
        // Shorthand con var(): si espande dopo la sostituzione.
        let (doc2, st2) = styles_for("<style>:root{--bg:#123456} p{background:var(--bg);border:var(--b, 2px solid red)}</style><p id=p>x</p>");
        let p = style_of(&doc2, &st2, "p");
        assert_eq!(p.background_color, Color::rgb(0x12, 0x34, 0x56));
        assert_eq!((p.border(0), p.border_color[0]), (2.0, Color::rgb(255, 0, 0)));
    }

    #[test]
    fn media_queries() {
        let (doc, st) = styles_for(
            "<style>p { color: red } @media (min-width: 600px) { p { color: blue } } @media print { p { color: green } } \
             @media screen and (max-width: 500px) { p { font-size: 1px } } @media not print { p { font-weight: bold } } \
             @media (width >= 700px) { p { font-style: italic } }</style><p id=p>x</p>",
        );
        let p = style_of(&doc, &st, "p");
        assert_eq!(p.color, Color::rgb(0, 0, 255));
        assert_eq!(p.font_size, 16.0);
        assert!(p.bold());
        assert!(p.italic);
    }

    #[test]
    fn blockification_and_presentational_hints() {
        let (doc, st) = styles_for(
            "<div style='display:flex'><span id=s>a</span></div><table bgcolor=red width=200><tr><td id=td align=center>x</td></tr></table><font color=green id=f>t</font>",
        );
        assert_eq!(style_of(&doc, &st, "s").display, Display::Block);
        let table = st.get(doc.find("table").unwrap()).unwrap();
        assert_eq!(table.background_color, Color::rgb(255, 0, 0));
        assert_eq!(table.width, Size::Lp(Lp::px(200.0)));
        assert_eq!(style_of(&doc, &st, "td").text_align, TextAlign::Center);
        assert_eq!(style_of(&doc, &st, "f").color, Color::rgb(0, 128, 0));
    }
}
