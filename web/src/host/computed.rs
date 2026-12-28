//! `getComputedStyle`: i valori che un elemento ha davvero, scritti come fanno gli altri browser. Larghezza, altezza,
//! margini e posizioni sono quelli misurati; il resto viene dallo stile calcolato.
use super::*;
use crate::css::grid::{Bound, GridLine, Track, TrackSpec};
use crate::css::motion::{compose, nth, Ease, Plan, Turn};
use crate::css::props::{self, DIRECTIONS, FILLS, P};
use crate::css::style::*;
use crate::css::syntax::{Cv, Tok};
use crate::css::values::{color_text as color, text, Lp};
use alloc::format;
use alloc::string::ToString;

/// Un numero con sei cifre, senza zeri in fondo.
fn num(v: f32) -> String {
    let (mut a, mut digits) = (if v < 0.0 { -v } else { v }, 5usize);
    while a >= 10.0 && digits > 0 {
        (a, digits) = (a / 10.0, digits - 1);
    }
    while a > 0.0 && a < 1.0 && digits < 12 {
        (a, digits) = (a * 10.0, digits + 1);
    }
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s == "-0" { "0".into() } else { s.into() }
}
fn px(v: f32) -> String {
    num(v) + "px"
}
fn lp(l: Lp) -> String {
    match (l.pct == 0.0, l.px == 0.0) {
        (true, _) => px(l.px),
        (_, true) => num(l.pct) + "%",
        _ => format!("calc({}% {} {})", num(l.pct), if l.px < 0.0 { '-' } else { '+' }, px(if l.px < 0.0 { -l.px } else { l.px })),
    }
}
fn secs(ms: f32) -> String {
    num(ms / 1000.0) + "s"
}
/// La parola al posto `i` di un elenco.
fn word(list: &str, i: usize) -> String {
    list.split(' ').nth(i).unwrap_or("").into()
}
fn size(s: Size, auto: &str) -> String {
    match s {
        Size::Auto => auto.into(),
        Size::Lp(l) => lp(l),
        Size::Min => "min-content".into(),
        Size::Max => "max-content".into(),
        Size::Fit => "fit-content".into(),
        Size::Fill => "stretch".into(),
    }
}
fn pair(a: String, b: String) -> String {
    if a == b { a } else { format!("{a} {b}") }
}
/// Quattro lati: si dicono solo quelli che servono.
fn sides([a, b, c, d]: &[String; 4]) -> String {
    if a == c && b == d {
        pair(a.clone(), b.clone())
    } else if b == d {
        format!("{a} {b} {c}")
    } else {
        format!("{a} {b} {c} {d}")
    }
}
fn all<X>(v: &[X], none: &str, f: impl Fn(&X) -> String) -> String {
    if v.is_empty() { none.into() } else { v.iter().map(f).collect::<Vec<_>>().join(", ") }
}
fn shadow(s: &Shadow, text: bool) -> String {
    let mut o = format!("{} {} {} {}", color(s.color), px(s.dx), px(s.dy), px(s.blur));
    if !text {
        o += &format!(" {}{}", px(s.spread), if s.inset { " inset" } else { "" });
    }
    o
}
fn image(i: &BgImage, base: Option<&crate::url::Url>) -> String {
    let g = match i {
        BgImage::None => return "none".into(),
        BgImage::Url(u) => return format!("url(\"{}\")", crate::layout::resolve(base, u)),
        BgImage::Grad(g) => g,
    };
    let at = |x: Lp, y: Lp| format!("at {} {}", lp(x), lp(y));
    let mut v = alloc::vec![match g.kind {
        0 if g.angle == 180.0 => String::new(),
        0 => format!("{}deg", num(g.angle)),
        1 => format!("{} {}", if g.circle { "circle" } else { "ellipse" }, at(g.at.0, g.at.1)),
        _ => format!("from {}deg {}", num(g.angle), at(g.at.0, g.at.1)),
    }];
    v.extend(g.stops.iter().map(|(p, c)| color(*c) + &p.map_or(String::new(), |p| format!(" {}", lp(p)))));
    v.retain(|x| !x.is_empty());
    format!("{}{}-gradient({})", if g.repeat { "repeating-" } else { "" }, word("linear radial conic", g.kind as usize), v.join(", "))
}
fn paint(p: &SvgPaint, s: &ComputedStyle) -> String {
    match p {
        SvgPaint::None => "none".into(),
        SvgPaint::Current => color(s.color),
        SvgPaint::Color(c) => color(*c),
        SvgPaint::Url(u, _) => format!("url(\"{u}\")"),
        SvgPaint::Context(stroke) => if *stroke { "context-stroke" } else { "context-fill" }.into(),
    }
}
fn track(t: &Track) -> String {
    let one = |b: Bound| match b {
        Bound::Auto => "auto".into(),
        Bound::Min => "min-content".into(),
        Bound::Max => "max-content".into(),
        Bound::Lp(l) => lp(l),
        Bound::Fr(f) => num(f) + "fr",
        Bound::Fit(l) => format!("fit-content({})", lp(l)),
    };
    match (t.min, t.max) {
        (Bound::Auto, b @ (Bound::Fr(_) | Bound::Fit(_))) => one(b),
        (a, b) if a == b => one(a),
        (a, b) => format!("minmax({}, {})", one(a), one(b)),
    }
}
fn tracks(v: &[TrackSpec]) -> String {
    let one = |t: &TrackSpec| match t {
        TrackSpec::One(t) => track(t),
        TrackSpec::Names(n) => format!("[{}]", n.join(" ")),
        TrackSpec::Repeat { n, fit, tracks: v } => format!("repeat({}, {})", n.map_or(if *fit { "auto-fit".into() } else { "auto-fill".into() }, |n| n.to_string()), tracks(v)),
    };
    if v.is_empty() { "none".into() } else { v.iter().map(one).collect::<Vec<_>>().join(" ") }
}
fn line(l: &GridLine) -> String {
    match l {
        GridLine::Auto => "auto".into(),
        GridLine::Line(n) => n.to_string(),
        GridLine::Span(n) => format!("span {n}"),
        GridLine::Name(s) => s.clone(),
        GridLine::Nth(s, n) => format!("{n} {s}"),
    }
}
fn filter(f: &Filter) -> String {
    let mut v = Vec::new();
    for (name, x, none) in [("grayscale", f.gray, 0.0), ("sepia", f.sepia, 0.0), ("invert", f.invert, 0.0), ("brightness", f.bright, 1.0), ("contrast", f.contrast, 1.0), ("saturate", f.saturate, 1.0)] {
        if x != none {
            v.push(format!("{name}({})", num(x)));
        }
    }
    if f.blur > 0.0 {
        v.push(format!("blur({})", px(f.blur)));
    }
    if f.hue != 0.0 {
        v.push(format!("hue-rotate({}deg)", num(f.hue)));
    }
    if f.fade != 1.0 {
        v.push(format!("opacity({})", num(f.fade)));
    }
    if let Some(s) = &f.shadow {
        v.push(format!("drop-shadow({})", shadow(s, true)));
    }
    if v.is_empty() { "none".into() } else { v.join(" ") }
}
fn times(v: &[f32]) -> String {
    all(v, "0s", |t| secs(*t))
}
/// `transition` e `animation` scritte in breve: si dice solo quello che non è come di partenza.
fn plan(p: &Plan, moves: bool) -> String {
    let one = |i: usize| {
        let every = if moves { "none" } else { "all" };
        let name = nth(&p.names, i, every.into());
        let (t, wait) = (nth(&p.dur, i, 0.0), nth(&p.delay, i, 0.0));
        let mut v = Vec::new();
        if t != 0.0 || wait != 0.0 {
            v.push(secs(t));
        }
        v.extend(p.ease.get(i % p.ease.len().max(1)).filter(|e| **e != Ease::EASE).map(Ease::text));
        if wait != 0.0 {
            v.push(secs(wait));
        }
        let (n, dir, fill) = (nth(&p.iter, i, 1.0), nth(&p.dir, i, 0), nth(&p.fill, i, 0));
        if n != 1.0 {
            v.push(count(n));
        }
        if dir > 0 {
            v.push(DIRECTIONS[dir as usize].into());
        }
        if fill > 0 {
            v.push(FILLS[fill as usize].into());
        }
        if nth(&p.flag, i, false) {
            v.push(if moves { "paused" } else { "allow-discrete" }.into());
        }
        if v.is_empty() || name != every {
            v.insert(if moves { v.len() } else { 0 }, name);
        }
        v.join(" ")
    };
    (0..p.names.len().max(1)).map(one).collect::<Vec<_>>().join(", ")
}
/// Una forma di `clip-path`.
fn shape(c: &ClipShape) -> String {
    let at = |p: &(Lp, Lp)| if *p == (Lp::pct(50.0), Lp::pct(50.0)) { String::new() } else { format!(" at {} {}", lp(p.0), lp(p.1)) };
    let even = |e: bool| if e { "evenodd, " } else { "" };
    match c {
        ClipShape::Url(u) => format!("url(\"{u}\")"),
        ClipShape::Inset(e, r) => {
            let [x, y] = [0, 1].map(|k| sides(&r.map(|r| lp(if k == 0 { r.0 } else { r.1 }))));
            let round = if r.iter().all(|r| *r == (Lp::ZERO, Lp::ZERO)) { String::new() } else if x == y { format!(" round {x}") } else { format!(" round {x} / {y}") };
            format!("inset({}{round})", sides(&e.map(lp)))
        }
        ClipShape::Ellipse(r, round, p) => {
            let r = r.map(|r| r.map_or_else(|k| ["closest-side", "farthest-side"][k as usize].into(), lp));
            format!("{}({}{})", if *round { "circle" } else { "ellipse" }, if *round { r[0].clone() } else { r.join(" ") }, at(p))
        }
        ClipShape::Polygon(e, v) => format!("polygon({}{})", even(*e), v.iter().map(|p| lp(p.0) + " " + &lp(p.1)).collect::<Vec<_>>().join(", ")),
        ClipShape::Path(e, d) => format!("path({}\"{d}\")", even(*e)),
    }
}
fn count(n: f32) -> String {
    if n.is_finite() { num(n) } else { "infinite".into() }
}
fn display(s: &ComputedStyle) -> &'static str {
    match s.display {
        Display::None => "none",
        Display::Block if s.flow_root => "flow-root",
        Display::Block => "block",
        Display::Inline => "inline",
        Display::InlineBlock => "inline-block",
        Display::ListItem => "list-item",
        Display::Flex => if s.is_grid { "grid" } else { "flex" },
        Display::InlineFlex => if s.is_grid { "inline-grid" } else { "inline-flex" },
        Display::Table => "table",
        Display::TableRow => "table-row",
        Display::TableCell => "table-cell",
        Display::TableGroup => "table-row-group",
        Display::TableHead => "table-header-group",
        Display::TableFoot => "table-footer-group",
        Display::TableCol => "table-column",
        Display::Caption => "table-caption",
        Display::InlineTable => "inline-table",
        Display::Contents => "contents",
    }
}

impl Host {
    /// Lo stile di un elemento, anche dentro una parte nascosta; con `which` quello di `::before` (1) o `::after` (2).
    fn style_of(&mut self, n: NodeId, which: u8) -> Option<Rc<ComputedStyle>> {
        self.layout();
        if which > 0 {
            return self.show.pseudo.get(&(n, which == 2)).or_else(|| self.show.styles.extra.get(&(n, which - 1))).cloned();
        }
        if let Some(Some(s)) = self.show.styles.styles.get(n) {
            return Some(s.clone());
        }
        if !self.live(n) {
            return None;
        }
        let state = self.state();
        let Host { doc, show, .. } = self;
        if !show.unseen.contains_key(&n) {
            let s = show.engine.as_ref()?.hidden(doc, &state, &show.styles, n)?;
            show.unseen.insert(n, s);
        }
        show.unseen.get(&n).cloned()
    }
    /// Larghezza e altezza del contenuto di chi contiene `n`: la base delle percentuali.
    pub fn room(&self, n: NodeId, s: &ComputedStyle) -> [f32; 4] {
        let mut up = self.doc.parent(n);
        let out = matches!(s.position, Position::Absolute | Position::Fixed);
        while let Some(p) = up {
            let q = self.show.styles.get(p);
            if let (Some(q), Some(r)) = (q, self.bare(p)) {
                let pad = |i: usize| if out { 0.0 } else { q.padding[i].resolve(r.w) } + q.border(i);
                if q.display != Display::Inline && (!out || s.position == Position::Absolute && q.position != Position::Static) {
                    return [r.x + pad(3), r.y + pad(0), r.w - pad(1) - pad(3), r.h - pad(0) - pad(2)];
                }
            }
            up = self.doc.parent(p);
        }
        [0.0, 0.0, self.viewport.0, self.viewport.1]
    }
    pub(super) fn long(&self, n: NodeId, s: &ComputedStyle, p: P) -> String {
        use P::*;
        let r = self.bare(n).filter(|_| !matches!(s.display, crate::css::style::Display::Inline | crate::css::style::Display::Contents));
        let base = self.base();
        let i4 = |list: [P; 4]| list.iter().position(|x| *x == p).unwrap_or(0);
        let yes = |v: bool, a: &str, b: &str| if v { a } else { b }.to_string();
        let bg = |l: &Layers, p: P| match p {
            BackgroundImage | MaskImage => all(&l.image, "none", |i| image(i, base.as_deref())),
            BackgroundSize | MaskSize => all(&l.size, "auto", |z| match z {
                BgSize::Fit(cover) => yes(*cover, "cover", "contain"),
                BgSize::Wh(w, h) => {
                    let one = |v: &Option<Lp>| v.map_or("auto".into(), lp);
                    if h.is_none() { one(w) } else { format!("{} {}", one(w), one(h)) }
                }
            }),
            BackgroundRepeat | MaskRepeat => all(&l.repeat, "repeat", |r| match r { (true, true) => "repeat", (true, false) => "repeat-x", (false, true) => "repeat-y", _ => "no-repeat" }.into()),
            BackgroundPositionX => all(&l.pos, "0%", |p| lp(p.0)),
            BackgroundPositionY => all(&l.pos, "0%", |p| lp(p.1)),
            _ => all(&l.pos, "0% 0%", |p| if *p == (Lp::ZERO, Lp::ZERO) { "0% 0%".into() } else { format!("{} {}", lp(p.0), lp(p.1)) }),
        };
        let justify = |j: Justify| word("flex-start flex-end center space-between space-around space-evenly normal", j as usize);
        let align = |a: Align| word("normal flex-start flex-end center baseline", a as usize);
        let own = |a: Option<Align>| a.map_or("auto".into(), |a| word("stretch flex-start flex-end center baseline", a as usize));
        let border = |b: BorderStyle| word("none solid dashed dotted double groove ridge inset outset inset", b as usize);
        match p {
            FontSize => px(s.font_size),
            Color | TextFill => color(s.color),
            FontFamily => all(&s.font_family, "serif", |f| if f.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') { f.clone() } else { format!("\"{f}\"") }),
            FontWeight => s.font_weight.to_string(),
            FontStyle => yes(s.italic, "italic", "normal"),
            FontStretch => num(s.font_stretch) + "%",
            FontKerning | TextRendering => "auto".into(),
            FontVariationSettings | FontFeatureSettings | FontVariantLigatures | FontVariantNumeric | FontVariantCaps | FontVariantPosition => "normal".into(),
            LineHeight => if s.line_height == crate::css::style::LineHeight::Normal { "normal".into() } else { px(s.line_height_px()) },
            Display => display(s).into(),
            Position => word("static relative absolute fixed sticky", s.position as usize),
            Float => if s.float { yes(s.float_right, "right", "left") } else { "none".into() },
            Clear => match s.clear { (true, true) => "both", (true, _) => "left", (_, true) => "right", _ => "none" }.into(),
            Visibility => yes(s.visibility_hidden, "hidden", "visible"),
            BackgroundColor => color(s.background_color),
            BackgroundImage | BackgroundSize | BackgroundPosition | BackgroundPositionX | BackgroundPositionY | BackgroundRepeat => bg(&s.bg, p),
            MaskImage | MaskSize | MaskPosition | MaskRepeat => bg(&s.mask, p),
            BackgroundClip => word("border-box padding-box content-box text", s.bg_clip as usize),
            MaskClip => "border-box".into(),
            MaskComposite => "add".into(),
            TextAlign => match s.align_blocks { 1 => "-webkit-center".into(), 2 => "-webkit-right".into(), _ => word("start right center justify", s.text_align as usize) },
            VerticalAlign => match s.vertical_align {
                VAlign::Baseline => "baseline".into(),
                VAlign::Sub => "sub".into(),
                VAlign::Super => "super".into(),
                VAlign::Middle => "middle".into(),
                VAlign::TextTop => "text-top".into(),
                VAlign::TextBottom => "text-bottom".into(),
                VAlign::Top => "top".into(),
                VAlign::Bottom => "bottom".into(),
                VAlign::Len(l) => lp(l),
            },
            TextDecorationLine => match (s.underline, s.line_through) { (true, true) => "underline line-through", (true, _) => "underline", (_, true) => "line-through", _ => "none" }.into(),
            TextDecorationColor => color(s.deco_color.unwrap_or(s.color)),
            TextShadow => s.text_shadow.as_ref().map_or("none".into(), |x| shadow(x, true)),
            WhiteSpace => word("normal pre nowrap pre-wrap pre-line", s.white_space as usize),
            TextWrap => if s.balance { "balance".into() } else { yes(s.white_space == crate::css::style::WhiteSpace::Nowrap, "nowrap", "wrap") },
            TextTransform => word("none uppercase lowercase capitalize", s.text_transform as usize),
            TextIndent => lp(s.text_indent),
            LetterSpacing => if s.letter_spacing == 0.0 { "normal".into() } else { px(s.letter_spacing) },
            WordSpacing => px(s.word_spacing),
            OverflowWrap => word("normal break-word anywhere", s.overflow_wrap as usize),
            WordBreak => yes(s.break_all, "break-all", "normal"),
            TextOverflow => yes(s.ellipsis, "ellipsis", "clip"),
            LineClamp => if s.line_clamp == 0 { "none".into() } else { s.line_clamp.to_string() },
            MarginTop | MarginRight | MarginBottom | MarginLeft => {
                let i = i4([MarginTop, MarginRight, MarginBottom, MarginLeft]);
                match (s.margin[i], r) {
                    (Size::Lp(l), r) if r.is_none() || !l.relative() => lp(l),
                    (Size::Lp(l), _) => px(l.resolve(self.room(n, s)[2])),
                    (_, Some(r)) if i % 2 == 1 && s.position == crate::css::style::Position::Static && !s.float => {
                        let c = self.room(n, s);
                        px((if i == 3 { r.x - c[0] } else { c[0] + c[2] - r.x - r.w }).max(0.0))
                    }
                    (_, Some(_)) => "0px".into(),
                    _ => "auto".into(),
                }
            }
            PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => {
                let l = s.padding[i4([PaddingTop, PaddingRight, PaddingBottom, PaddingLeft])];
                if l.relative() && r.is_some() { px(l.resolve(self.room(n, s)[2])) } else { lp(l) }
            }
            BorderTopWidth | BorderRightWidth | BorderBottomWidth | BorderLeftWidth => px(s.border(i4([BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth]))),
            BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle => border(s.border_style[i4([BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle])]),
            BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => color(s.border_color[i4([BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor])]),
            RadiusTl | RadiusTr | RadiusBr | RadiusBl => { let (a, b) = s.radius[i4([RadiusTl, RadiusTr, RadiusBr, RadiusBl])]; pair(lp(a), lp(b)) }
            OutlineWidth => px(s.outline.0),
            OutlineStyle => border(s.outline_style),
            OutlineOffset => px(s.outline.1),
            OutlineColor => color(s.outline.2),
            Width | Height => {
                let side = (p == Width) as usize;
                match r {
                    // misura del contenuto, o del riquadro intero con `box-sizing: border-box`
                    Some(r) => {
                        let room = self.room(n, s)[2];
                        let edge = if s.border_box { 0.0 } else { s.border(side) + s.border(side + 2) + s.padding[side].resolve(room) + s.padding[side + 2].resolve(room) };
                        px((if p == Width { r.w } else { r.h } - edge).max(0.0))
                    }
                    None => size(if p == Width { s.width } else { s.height }, "auto"),
                }
            }
            MinWidth => size(s.min_width, "0px"),
            MinHeight => size(s.min_height, "0px"),
            MaxWidth => size(s.max_width, "none"),
            MaxHeight => size(s.max_height, "none"),
            AspectRatio => s.aspect.map_or("auto".into(), |a| {
                // la frazione più semplice con quel valore
                let q = (1..100).map(|q| q as f32).find(|q| { let p = a * q; (p - crate::math::floor(p + 0.5)).abs() < 1e-5 * q }).unwrap_or(1.0);
                format!("{} / {}", num(if q > 1.0 { crate::math::floor(a * q + 0.5) } else { a }), num(q))
            }),
            BoxSizing => yes(s.border_box, "border-box", "content-box"),
            FlexDirection => word("row row-reverse column column-reverse", s.flex_direction as usize),
            FlexWrap => if s.flex_wrap { yes(s.wrap_reverse, "wrap-reverse", "wrap") } else { "nowrap".into() },
            JustifyContent => justify(s.justify_content),
            AlignContent => justify(s.align_content),
            JustifyItems => align(s.justify_items),
            AlignItems => align(s.align_items),
            JustifySelf => own(s.justify_self),
            AlignSelf => own(s.align_self),
            FlexGrow => num(s.flex_grow),
            FlexShrink => num(s.flex_shrink),
            FlexBasis => size(s.flex_basis, "auto"),
            RowGap | ColumnGap => { let g = if p == RowGap { s.row_gap } else { s.column_gap }; if g == Lp::ZERO { "normal".into() } else { lp(g) } }
            Order => s.order.to_string(),
            GridTemplateColumns | GridTemplateRows => match self.show.page.tracks.get(&n) {
                Some(t) => t[(p == GridTemplateRows) as usize].iter().map(|w| px(*w)).collect::<Vec<_>>().join(" "),
                None => tracks(if p == GridTemplateColumns { &s.grid.cols } else { &s.grid.rows }),
            },
            GridTemplateAreas => if s.grid.areas.is_empty() { "none".into() } else { s.grid.areas.iter().map(|r| format!("\"{}\"", r.join(" "))).collect::<Vec<_>>().join(" ") },
            GridAutoColumns | GridAutoRows => { let v = if p == GridAutoColumns { &s.grid.auto_cols } else { &s.grid.auto_rows }; if v.is_empty() { "auto".into() } else { v.iter().map(track).collect::<Vec<_>>().join(" ") } }
            GridAutoFlow => yes(s.grid.flow_column, "column", "row") + if s.grid.dense { " dense" } else { "" },
            GridColumnStart | GridColumnEnd | GridRowStart | GridRowEnd => line(&s.grid_item[i4([GridColumnStart, GridColumnEnd, GridRowStart, GridRowEnd])]),
            ColumnCount => if s.columns.0 == 0 { "auto".into() } else { s.columns.0.to_string() },
            ColumnWidth => if s.columns.1 == 0.0 { "auto".into() } else { px(s.columns.1) },
            BorderCollapse => yes(s.border_collapse, "collapse", "separate"),
            BorderSpacing => format!("{} {}", px(s.table_spacing.0), px(s.table_spacing.1)),
            TableLayout => yes(s.table_fixed, "fixed", "auto"),
            CaptionSide => yes(s.caption_bottom, "bottom", "top"),
            ListStyleType => match s.list_style {
                ListStyle::None => "none".into(),
                ListStyle::Disc => "disc".into(),
                ListStyle::Circle => "circle".into(),
                ListStyle::Square => "square".into(),
                ListStyle::Decimal => "decimal".into(),
                ListStyle::LowerAlpha => "lower-alpha".into(),
                ListStyle::UpperAlpha => "upper-alpha".into(),
                ListStyle::LowerRoman => "lower-roman".into(),
                ListStyle::UpperRoman => "upper-roman".into(),
                ListStyle::Disclosure(open) => yes(open, "disclosure-open", "disclosure-closed"),
                ListStyle::Mark(c) => format!("\"{c}\""),
            },
            ListStylePosition => yes(s.list_inside, "inside", "outside"),
            Top | Right | Bottom | Left => {
                let (i, v) = (i4([Top, Right, Bottom, Left]), [s.top, s.right, s.bottom, s.left]);
                match (s.position, r) {
                    (crate::css::style::Position::Static, _) | (_, None) => size(v[i], "auto"),
                    (crate::css::style::Position::Sticky, _) if v[i] == Size::Auto => "auto".into(),
                    (q, Some(r)) => {
                        let c = self.room(n, s);
                        let whole = c[3 - i % 2];
                        match (v[i], v[(i + 2) % 4]) {
                            (Size::Lp(l), _) => px(l.resolve(whole)),
                            (_, o) if matches!(q, crate::css::style::Position::Relative | crate::css::style::Position::Sticky) => match o { Size::Lp(l) => px(-l.resolve(whole)), _ => "0px".into() },
                            _ => {
                                let m = match s.margin[i] { Size::Lp(l) => l.resolve(c[2]), _ => 0.0 };
                                px([r.y - c[1], c[0] + c[2] - r.x - r.w, c[1] + c[3] - r.y - r.h, r.x - c[0]][i] - m)
                            }
                        }
                    }
                }
            }
            ZIndex => s.z_index.map_or("auto".into(), |z| z.to_string()),
            OverflowX | OverflowY => word("visible hidden auto scroll", s.overflow[(p == OverflowY) as usize] as usize),
            Opacity => num(s.opacity),
            Translate | Rotate | Scale => match if p == Translate { &s.moved } else if p == Rotate { &s.spun } else { &s.sized } {
                Some(Turn::Move(x, y)) => if *y == Lp::ZERO { lp(*x) } else { format!("{} {}", lp(*x), lp(*y)) },
                Some(Turn::Spin(axis, a)) => format!("{}{}deg", ["x ", "y ", ""][*axis as usize], num(*a)),
                Some(Turn::Size(x, y)) => pair(num(*x), num(*y)),
                _ => "none".into(),
            },
            Transform => {
                let (w, h) = r.map_or((0.0, 0.0), |r| (r.w, r.h));
                if s.turns.is_empty() { "none".into() } else { format!("matrix({})", compose(&*s.turns, w, h).map(num).join(", ")) }
            }
            TransformStyle => yes(s.preserve, "preserve-3d", "flat"),
            TransformOrigin => { let (w, h) = r.map_or((0.0, 0.0), |r| (r.w, r.h)); format!("{} {}", px(s.origin.0.resolve(w)), px(s.origin.1.resolve(h))) }
            TransformBox => yes(s.svg.fill_box, "fill-box", "view-box"),
            BackfaceVisibility => yes(s.backface, "hidden", "visible"),
            Filter => match (&s.filter_url, &s.filter) { (Some(u), _) => format!("url(\"{u}\")"), (_, Some(f)) => filter(f), _ => "none".into() },
            BoxShadow => all(&s.shadows, "none", |x| shadow(x, false)),
            ObjectFit => word("fill contain cover none scale-down", s.object_fit as usize),
            ObjectPosition => format!("{} {}", lp(s.object_pos.0), lp(s.object_pos.1)),
            AnimationName => all(&s.anim.names, "none", String::clone),
            AnimationDuration => times(&s.anim.dur),
            AnimationDelay => times(&s.anim.delay),
            AnimationCount => all(&s.anim.iter, "1", |n| count(*n)),
            AnimationDirection => all(&s.anim.dir, "normal", |d| DIRECTIONS[*d as usize].into()),
            AnimationTiming => all(&s.anim.ease, "ease", Ease::text),
            AnimationFill => all(&s.anim.fill, "none", |f| FILLS[*f as usize].into()),
            AnimationPlay => all(&s.anim.flag, "running", |p| yes(*p, "paused", "running")),
            TransitionProperty => all(&s.trans.names, "all", String::clone),
            TransitionDuration => times(&s.trans.dur),
            TransitionDelay => times(&s.trans.delay),
            TransitionTiming => all(&s.trans.ease, "ease", Ease::text),
            TransitionBehavior => all(&s.trans.flag, "normal", |d| yes(*d, "allow-discrete", "normal")),
            Fill => paint(&s.ink.fill, s),
            Stroke => paint(&s.ink.stroke, s),
            FillOpacity => num(s.ink.fill_op),
            StrokeOpacity => num(s.ink.stroke_op),
            FillRule | ClipRule => yes(if p == FillRule { s.ink.even } else { s.ink.clip_even }, "evenodd", "nonzero"),
            StrokeWidth => lp(s.ink.width),
            StrokeLinecap => word("butt round square", s.ink.cap as usize),
            StrokeLinejoin => word("miter round bevel", s.ink.join as usize),
            StrokeMiterlimit => num(s.ink.miter),
            StrokeDasharray => all(&s.ink.dash, "none", |l| lp(*l)),
            StrokeDashoffset => lp(s.ink.dash_at),
            TextAnchor => word("start middle end", s.ink.anchor as usize),
            PaintOrder => yes(s.ink.stroke_first, "stroke", "normal"),
            MarkerStart | MarkerMid | MarkerEnd => s.ink.markers[[MarkerStart, MarkerMid, MarkerEnd].iter().position(|x| *x == p).unwrap_or(0)].as_ref().map_or("none".into(), |m| format!("url(\"#{m}\")")),
            MaskType => yes(s.svg.mask_alpha, "alpha", "luminance"),
            StopColor => color(s.svg.stop),
            StopOpacity => num(s.svg.stop_op),
            FloodColor => color(s.svg.flood),
            FloodOpacity => num(s.svg.flood_op),
            VectorEffect => yes(s.svg.fixed_stroke, "non-scaling-stroke", "none"),
            PointerEvents => yes(s.pointer_none, "none", "auto"),
            ScrollbarWidth => yes(s.bar_none, "none", "auto"),
            Cursor => word("auto pointer text default move not-allowed", s.cursor as usize),
            CaretColor => color(s.caret.unwrap_or(s.color)),
            AccentColor => s.accent.map_or("auto".into(), color),
            UserSelect => yes(s.no_select, "none", "auto"),
            Appearance => yes(s.no_appearance, "none", "auto"),
            Isolation => yes(s.isolate, "isolate", "auto"),
            MixBlend => crate::css::style::BLENDS[s.blend as usize].into(),
            ContainerType => word("normal inline-size size", s.container as usize),
            ContainerName => if s.container_name.is_empty() { "none".into() } else { s.container_name.join(" ") },
            Content => s.content.as_ref().map_or("normal".into(), |c| text(c, "content")),
            CounterReset | CounterIncrement | CounterSet => {
                let c = &s.counters[[CounterReset, CounterIncrement, CounterSet].iter().position(|x| *x == p).unwrap_or(0)];
                c.as_ref().map_or("none".into(), |c| c.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(" "))
            }
            WillChange | DominantBaseline | Clip => "auto".into(),
            ClipPath => s.clip_path.as_ref().map_or("none".into(), |c| shape(c)),
            Contain => "none".into(),
            _ => String::new(),
        }
    }
}

impl Interp {
    /// Il valore calcolato di una proprietà.
    pub fn computed(&mut self, n: NodeId, which: u8, name: &str) -> String {
        let Some(s) = self.host.style_of(n, which) else { return if which > 0 && name == "content" { "none" } else { "" }.into() };
        if name.starts_with("--") {
            return s.custom.get(name).map_or(String::new(), |v| text(v, name).trim().into());
        }
        let h = &self.host;
        // le caselle di `::before` non hanno un riquadro loro: valgono i valori scritti
        let own = n;
        let n = if which > 0 { NodeId::MAX } else { n };
        if let (true, Some(c), Some(e)) = (name == "content" && which > 0, &s.content, h.doc.element(own)) {
            // stringhe e `attr()` diventano un testo solo
            let v: Option<String> = c.iter().map(|c| match c {
                Cv::Tok(Tok::Str(s)) => Some(s.as_str()),
                Cv::Tok(Tok::Ws) => Some(""),
                Cv::Func(f, a) if f == "attr" => a.iter().find_map(|a| match a { Cv::Tok(Tok::Ident(k)) => Some(e.attr(k).unwrap_or("")), _ => None }),
                _ => None,
            }).collect();
            if let Some(v) = v {
                return text(&[Cv::Tok(Tok::Str(v))], name);
            }
        }
        if let Some(p) = props::known(name) {
            return h.long(n, &s, p);
        }
        let parts: Vec<String> = props::longhands(name).iter().map(|p| h.long(n, &s, *p)).collect();
        let join = |k: &str| parts.join(k);
        match (name, &parts[..]) {
            (_, []) => match name.strip_prefix("-webkit-").unwrap_or(name) {
                "touch-action" | "scroll-behavior" | "will-change" | "resize" => "auto",
                "perspective" => "none",
                "text-decoration-style" => "solid",
                "direction" => "ltr",
                "writing-mode" => "horizontal-tb",
                "color-scheme" | "zoom" | "hyphens" | "unicode-bidi" | "mix-blend-mode" => "normal",
                _ => "",
            }
            .into(),
            ("margin" | "padding" | "inset" | "border-width" | "border-style" | "border-color" | "border-radius", v) if v.len() == 4 => sides(v.first_chunk().unwrap_or(&Default::default())),
            ("transition", _) => plan(&s.trans, false),
            ("animation", _) => plan(&s.anim, true),
            ("outline", [w, style, c]) => format!("{c} {style} {w}"),
            ("border", v) => if v.chunks(3).all(|x| x == &v[..3]) { v[..3].join(" ") } else { String::new() },
            ("background", [c, i, p, z, r, _]) => format!("{c} {i} {r} scroll {p} / {z} padding-box border-box"),
            ("font", [style, weight, size, line, family, ..]) => {
                let mut o = String::new();
                for (v, none) in [(style, "normal"), (weight, "400")] {
                    if v != none {
                        o += &format!("{v} ");
                    }
                }
                o + size + &if line == "normal" { String::new() } else { format!(" / {line}") } + " " + family
            }
            ("overflow" | "gap" | "place-items" | "place-content" | "place-self" | "margin-inline" | "margin-block" | "padding-inline" | "padding-block", [a, b]) => pair(a.clone(), b.clone()),
            ("grid-column" | "grid-row" | "grid-area" | "grid-template", _) => join(" / "),
            _ => join(" "),
        }
    }
}
