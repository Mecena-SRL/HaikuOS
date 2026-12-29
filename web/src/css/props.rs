//! Proprietà CSS: tabella (nome, ereditarietà, campi dello stile), alias, shorthand e lettura dei valori.
//!
//! Una dichiarazione si legge una volta sola, quando si carica il foglio: nomi ignoti e valori non
//! validi si scartano lì (così vale quella precedente, come vuole la specifica), gli shorthand si
//! aprono in longhand. Solo i valori con `var()` aspettano la cascata.

use super::grid::{parse_areas, parse_auto_tracks, parse_line, parse_tracks, GridLine};
use super::motion::{Ease, Mix, Turn};
use super::style::*;
use super::syntax::{parse_value, Cv, Declaration, Tok};
use super::values::{keyword, parse_color, parse_lp, parse_num, single, split_commas, Color, Lp, UnitCtx};
use crate::font::Tag;
use crate::math::{cos, sin};
use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

macro_rules! props {
    ($($id:ident $name:literal $inh:literal {$($f:ident $([$i:literal])? $(. $t:tt $([$j:literal])?)?),*})*) => {
        /// Identificatore di proprietà, nell'ordine in cui i valori si applicano.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum P {
            $($id,)*
            /// Proprietà personalizzata (`--x`).
            Custom,
            /// Shorthand con `var()`, aperto dopo la sostituzione.
            Short,
            All,
        }

        impl P {
            /// Longhand, nell'ordine di applicazione.
            pub const LONG: &'static [P] = &[$(P::$id),*];

            pub fn by_name(n: &str) -> Option<P> {
                Some(match n {
                    $($name => P::$id,)*
                    _ => return None,
                })
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(P::$id => $name,)*
                    _ => "",
                }
            }

            pub fn inherited(self) -> bool {
                match self {
                    $(P::$id => $inh,)*
                    _ => true,
                }
            }

            /// Copia in `s` il valore che la proprietà ha in `p`.
            pub fn copy(self, s: &mut ComputedStyle, p: &ComputedStyle) {
                match self {
                    $(P::$id => { $(s.$f $([$i])? $(. $t $([$j])?)? = p.$f $([$i])? $(. $t $([$j])?)?.clone();)* })*
                    _ => {}
                }
            }

            /// Mette in `s` il valore fra quello di `a` e quello di `b`; falso se i due non si mescolano.
            pub(super) fn blend(self, a: &ComputedStyle, b: &ComputedStyle, k: f32, s: &mut ComputedStyle) -> bool {
                match self {
                    $(P::$id => {
                        $(match Mix::mix(&a.$f $([$i])? $(. $t $([$j])?)?, &b.$f $([$i])? $(. $t $([$j])?)?, k) {
                            Some(v) => s.$f $([$i])? $(. $t $([$j])?)? = v,
                            None => return false,
                        })*
                        true
                    })*
                    _ => false,
                }
            }

            /// `a` e `b` hanno lo stesso valore?
            pub(super) fn alike(self, a: &ComputedStyle, b: &ComputedStyle) -> bool {
                match self {
                    $(P::$id => true $(&& a.$f $([$i])? $(. $t $([$j])?)? == b.$f $([$i])? $(. $t $([$j])?)?)*,)*
                    _ => true,
                }
            }
        }

        impl ComputedStyle {
            /// Stile di partenza di un figlio: le proprietà ereditate passano, le altre tornano iniziali.
            pub fn inherit_from(init: &ComputedStyle, p: &ComputedStyle) -> Self {
                let mut s = init.clone();
                $(if $inh { $(s.$f $([$i])? $(. $t $([$j])?)? = p.$f $([$i])? $(. $t $([$j])?)?.clone();)* })*
                s.custom = p.custom.clone();
                s.room = p.room;
                s
            }
        }
    };
}

props! {
    // Prima quelle da cui dipendono le altre (em, currentcolor).
    FontSize "font-size" true {font_size, size_kw, mono13}
    Color "color" true {color}
    TextFill "text-fill-color" true {color}
    FontFamily "font-family" true {font_family}
    FontWeight "font-weight" true {font_weight}
    FontStyle "font-style" true {italic}
    FontStretch "font-stretch" true {font_stretch}
    FontVariationSettings "font-variation-settings" true {font_axes}
    FontVariantLigatures "font-variant-ligatures" true {font_features}
    FontVariantNumeric "font-variant-numeric" true {font_features}
    FontVariantCaps "font-variant-caps" true {font_features}
    FontVariantPosition "font-variant-position" true {font_features}
    FontKerning "font-kerning" true {font_features}
    TextRendering "text-rendering" true {font_features}
    FontFeatureSettings "font-feature-settings" true {font_features}
    LineHeight "line-height" true {line_height}
    Display "display" false {display, is_grid, flow_root}
    Position "position" false {position}
    Float "float" false {float, float_right}
    Clear "clear" false {clear}
    Visibility "visibility" true {visibility_hidden}
    BackgroundColor "background-color" false {background_color}
    BackgroundImage "background-image" false {bg.image}
    BackgroundSize "background-size" false {bg.size}
    BackgroundPosition "background-position" false {bg.pos}
    BackgroundPositionX "background-position-x" false {bg.pos}
    BackgroundPositionY "background-position-y" false {bg.pos}
    BackgroundRepeat "background-repeat" false {bg.repeat}
    BackgroundClip "background-clip" false {bg_clip}
    MaskImage "mask-image" false {mask.image}
    MaskSize "mask-size" false {mask.size}
    MaskPosition "mask-position" false {mask.pos}
    MaskRepeat "mask-repeat" false {mask.repeat}
    MaskClip "mask-clip" false {mask.clip}
    MaskComposite "mask-composite" false {mask.op}
    TextAlign "text-align" true {text_align, align_blocks}
    VerticalAlign "vertical-align" false {vertical_align}
    TextDecorationLine "text-decoration-line" false {underline, line_through}
    TextDecorationColor "text-decoration-color" false {deco_color}
    TextShadow "text-shadow" true {text_shadow}
    WhiteSpace "white-space" true {white_space}
    TextWrap "text-wrap" true {white_space, balance}
    TextTransform "text-transform" true {text_transform}
    TextIndent "text-indent" true {text_indent}
    LetterSpacing "letter-spacing" true {letter_spacing}
    WordSpacing "word-spacing" true {word_spacing}
    OverflowWrap "overflow-wrap" true {overflow_wrap}
    WordBreak "word-break" true {break_all}
    TextOverflow "text-overflow" false {ellipsis}
    LineClamp "line-clamp" false {line_clamp}
    MarginTop "margin-top" false {margin[0]}
    MarginRight "margin-right" false {margin[1]}
    MarginBottom "margin-bottom" false {margin[2]}
    MarginLeft "margin-left" false {margin[3]}
    PaddingTop "padding-top" false {padding[0]}
    PaddingRight "padding-right" false {padding[1]}
    PaddingBottom "padding-bottom" false {padding[2]}
    PaddingLeft "padding-left" false {padding[3]}
    BorderTopWidth "border-top-width" false {border_width[0]}
    BorderRightWidth "border-right-width" false {border_width[1]}
    BorderBottomWidth "border-bottom-width" false {border_width[2]}
    BorderLeftWidth "border-left-width" false {border_width[3]}
    BorderTopStyle "border-top-style" false {border_style[0]}
    BorderRightStyle "border-right-style" false {border_style[1]}
    BorderBottomStyle "border-bottom-style" false {border_style[2]}
    BorderLeftStyle "border-left-style" false {border_style[3]}
    BorderTopColor "border-top-color" false {border_color[0]}
    BorderRightColor "border-right-color" false {border_color[1]}
    BorderBottomColor "border-bottom-color" false {border_color[2]}
    BorderLeftColor "border-left-color" false {border_color[3]}
    RadiusTl "border-top-left-radius" false {radius[0]}
    RadiusTr "border-top-right-radius" false {radius[1]}
    RadiusBr "border-bottom-right-radius" false {radius[2]}
    RadiusBl "border-bottom-left-radius" false {radius[3]}
    OutlineWidth "outline-width" false {outline.0}
    OutlineStyle "outline-style" false {outline_style}
    OutlineOffset "outline-offset" false {outline.1}
    OutlineColor "outline-color" false {outline.2}
    Width "width" false {width}
    Height "height" false {height}
    MinWidth "min-width" false {min_width}
    MaxWidth "max-width" false {max_width}
    MinHeight "min-height" false {min_height}
    MaxHeight "max-height" false {max_height}
    AspectRatio "aspect-ratio" false {aspect}
    BoxSizing "box-sizing" false {border_box}
    FlexDirection "flex-direction" false {flex_direction}
    FlexWrap "flex-wrap" false {flex_wrap, wrap_reverse}
    JustifyContent "justify-content" false {justify_content}
    AlignContent "align-content" false {align_content}
    JustifyItems "justify-items" false {justify_items}
    AlignItems "align-items" false {align_items}
    JustifySelf "justify-self" false {justify_self}
    AlignSelf "align-self" false {align_self}
    FlexGrow "flex-grow" false {flex_grow}
    FlexShrink "flex-shrink" false {flex_shrink}
    FlexBasis "flex-basis" false {flex_basis}
    RowGap "row-gap" false {row_gap}
    ColumnGap "column-gap" false {column_gap}
    Order "order" false {order}
    GridTemplateColumns "grid-template-columns" false {grid.cols}
    GridTemplateRows "grid-template-rows" false {grid.rows}
    GridTemplateAreas "grid-template-areas" false {grid.areas}
    GridAutoColumns "grid-auto-columns" false {grid.auto_cols}
    GridAutoRows "grid-auto-rows" false {grid.auto_rows}
    GridAutoFlow "grid-auto-flow" false {grid.flow_column, grid.dense}
    GridColumnStart "grid-column-start" false {grid_item[0]}
    GridColumnEnd "grid-column-end" false {grid_item[1]}
    GridRowStart "grid-row-start" false {grid_item[2]}
    GridRowEnd "grid-row-end" false {grid_item[3]}
    ColumnCount "column-count" false {columns.0}
    ColumnWidth "column-width" false {columns.1}
    BorderCollapse "border-collapse" true {border_collapse}
    BorderSpacing "border-spacing" true {table_spacing}
    TableLayout "table-layout" false {table_fixed}
    CaptionSide "caption-side" true {caption_bottom}
    ListStyleType "list-style-type" true {list_style}
    ListStylePosition "list-style-position" true {list_inside}
    ListStyleImage "list-style-image" true {list_image}
    Top "top" false {top}
    Right "right" false {right}
    Bottom "bottom" false {bottom}
    Left "left" false {left}
    ZIndex "z-index" false {z_index}
    OverflowX "overflow-x" false {overflow[0]}
    OverflowY "overflow-y" false {overflow[1]}
    Opacity "opacity" false {opacity}
    Translate "translate" false {moved}
    Rotate "rotate" false {spun}
    Scale "scale" false {sized}
    Transform "transform" false {turns}
    TransformOrigin "transform-origin" false {origin}
    TransformBox "transform-box" false {svg.fill_box}
    TransformStyle "transform-style" false {preserve}
    BackfaceVisibility "backface-visibility" false {backface}
    Filter "filter" false {filter, filter_url}
    BoxShadow "box-shadow" false {shadows}
    ObjectFit "object-fit" false {object_fit}
    ImageRendering "image-rendering" true {rendering}
    ObjectPosition "object-position" false {object_pos}
    AnimationName "animation-name" false {anim.names}
    AnimationDuration "animation-duration" false {anim.dur}
    AnimationDelay "animation-delay" false {anim.delay}
    AnimationCount "animation-iteration-count" false {anim.iter}
    AnimationDirection "animation-direction" false {anim.dir}
    AnimationTiming "animation-timing-function" false {anim.ease}
    AnimationFill "animation-fill-mode" false {anim.fill}
    AnimationPlay "animation-play-state" false {anim.flag}
    TransitionProperty "transition-property" false {trans.names}
    TransitionDuration "transition-duration" false {trans.dur}
    TransitionDelay "transition-delay" false {trans.delay}
    TransitionTiming "transition-timing-function" false {trans.ease}
    TransitionBehavior "transition-behavior" false {trans.flag}
    Fill "fill" true {ink.fill}
    FillOpacity "fill-opacity" true {ink.fill_op}
    FillRule "fill-rule" true {ink.even}
    ClipRule "clip-rule" true {ink.clip_even}
    Stroke "stroke" true {ink.stroke}
    StrokeOpacity "stroke-opacity" true {ink.stroke_op}
    StrokeWidth "stroke-width" true {ink.width}
    StrokeLinecap "stroke-linecap" true {ink.cap}
    StrokeLinejoin "stroke-linejoin" true {ink.join}
    StrokeMiterlimit "stroke-miterlimit" true {ink.miter}
    StrokeDasharray "stroke-dasharray" true {ink.dash}
    StrokeDashoffset "stroke-dashoffset" true {ink.dash_at}
    TextAnchor "text-anchor" true {ink.anchor}
    PaintOrder "paint-order" true {ink.stroke_first}
    MarkerStart "marker-start" true {ink.markers[0]}
    MarkerMid "marker-mid" true {ink.markers[1]}
    MarkerEnd "marker-end" true {ink.markers[2]}
    MaskType "mask-type" false {svg.mask_alpha}
    StopColor "stop-color" false {svg.stop}
    StopOpacity "stop-opacity" false {svg.stop_op}
    FloodColor "flood-color" false {svg.flood}
    FloodOpacity "flood-opacity" false {svg.flood_op}
    VectorEffect "vector-effect" false {svg.fixed_stroke}
    DominantBaseline "dominant-baseline" true {svg.baseline}
    PointerEvents "pointer-events" true {pointer_none}
    ScrollbarWidth "scrollbar-width" false {bar_none}
    Cursor "cursor" true {cursor}
    CaretColor "caret-color" true {caret}
    AccentColor "accent-color" true {accent}
    UserSelect "user-select" true {no_select}
    Appearance "appearance" false {no_appearance, tick}
    Isolation "isolation" false {isolate}
    WillChange "will-change" false {isolate}
    MixBlend "mix-blend-mode" false {isolate, blend}
    Contain "contain" false {isolate, flow_root}
    ContentVisibility "content-visibility" false {skips}
    ContainerType "container-type" false {container}
    ContainerName "container-name" false {container_name}
    Clip "clip" false {clip_all}
    ClipPath "clip-path" false {clip_path}
    Content "content" false {content}
    CounterReset "counter-reset" false {counters[0]}
    CounterIncrement "counter-increment" false {counters[1]}
    CounterSet "counter-set" false {counters[2]}
}

/// Dichiarazione pronta per la cascata.
#[derive(Debug, Clone)]
pub struct Decl {
    pub id: P,
    pub imp: bool,
    /// Contiene `var()` o `env()`.
    pub var: bool,
    /// Nome della proprietà personalizzata, o dello shorthand con `var()`.
    pub name: String,
    pub value: Rc<Vec<Cv>>,
}

/// Contesto fittizio per controllare la validità di un valore.
pub(super) const PROBE: UnitCtx = UnitCtx { font_size: 16.0, root_font_size: 16.0, vw: 1000.0, vh: 1000.0, room: (1000.0, 1000.0) };

/// Dove si provano i valori prima di accettarli: lo stile iniziale e una sua copia da rovinare.
pub struct Probe(Box<[ComputedStyle; 2]>);
impl Default for Probe {
    fn default() -> Self {
        Self(Box::new([ComputedStyle::initial(), ComputedStyle::initial()]))
    }
}
impl Probe {
    fn takes(&mut self, id: P, v: &[Cv]) -> bool {
        let [init, s] = &mut *self.0;
        let good = global(v) || apply(s, init, id, v, &PROBE).is_some();
        id.copy(s, init);
        good
    }
    /// Le parti di una forma breve, se sono tutte giuste.
    fn parts(&mut self, name: &str, v: &[Cv]) -> Option<Vec<(P, Vec<Cv>)>> {
        expand(name, v).filter(|l| l.iter().all(|(id, v)| self.takes(*id, v)))
    }
    /// `@supports (nome: valore)`: la sappiamo leggere?
    pub fn supported(&mut self, d: &Declaration) -> bool {
        let name = canonical(&d.name);
        match P::by_name(&name) {
            _ if name.starts_with("--") => true,
            Some(id) => has_var(&d.value) || self.takes(id, &d.value),
            None if name == "all" => global(&d.value),
            None => !longhands(&name).is_empty() && (has_var(&d.value) || self.parts(&name, &d.value).is_some()),
        }
    }
}

/// Le pagine senza `<!doctype>` accettano misure senza unità e colori senza cancelletto (Quirks Mode §3.1 e §3.2).
fn odd(name: &str, v: &mut [Cv]) {
    let one = |s: &str| ["margin", "padding", "border"].iter().any(|b| name.strip_prefix(b).is_some_and(|r| ["", "-top", "-right", "-bottom", "-left"].iter().any(|k| r.strip_prefix(k) == Some(s))));
    let size = matches!(name, "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" | "font-size" | "top" | "right" | "bottom" | "left" | "letter-spacing" | "word-spacing" | "text-indent" | "vertical-align" | "border-spacing")
        || !name.starts_with("border") && one("") || one("-width");
    let color = matches!(name, "color" | "background-color") || one("-color");
    for c in v {
        let hex = match c {
            Cv::Tok(Tok::Number(n, _)) if size => {
                *c = Cv::Tok(Tok::Dimension(*n, "px".into()));
                continue;
            }
            Cv::Tok(Tok::Ident(i)) if color => i.clone(),
            Cv::Tok(Tok::Number(n, true)) if color => alloc::format!("{:06}", *n as u32),
            Cv::Tok(Tok::Dimension(n, u)) if color => alloc::format!("{:0>6}", alloc::format!("{}{u}", *n as u32)),
            _ => continue,
        };
        if matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            *c = Cv::Tok(Tok::Hash(hex, false));
        }
    }
}

/// Dichiarazioni del foglio → longhand validi. `old`: di una pagina senza `<!doctype>`.
pub fn compile(decls: Vec<Declaration>, old: bool) -> Vec<Decl> {
    let mut out = Vec::with_capacity(decls.len());
    if decls.is_empty() {
        return out;
    }
    let mut probe = Probe::default();
    for mut d in decls {
        let (imp, var) = (d.important, has_var(&d.value));
        if d.name.starts_with("--") {
            out.push(Decl { id: P::Custom, imp, var, name: d.name, value: Rc::new(d.value) });
            continue;
        }
        let name = canonical(&d.name);
        if old {
            odd(&name, &mut d.value);
        }
        let long = |id: P, value: Vec<Cv>| Decl { id, imp, var, name: String::new(), value: Rc::new(value) };
        match P::by_name(&name) {
            Some(id) if var || probe.takes(id, &d.value) => out.push(long(id, d.value)),
            Some(_) => {}
            None if name == "all" => if global(&d.value) { out.push(long(P::All, d.value)) },
            None if longhands(&name).is_empty() => {}
            None if var => out.push(Decl { id: P::Short, imp, var, name: name.into(), value: Rc::new(d.value) }),
            None => out.extend(probe.parts(&name, &d.value).into_iter().flatten().map(|(id, v)| long(id, v))),
        }
    }
    out
}

/// Lo stile di un carattere scritto come in `font`, con `size` per le misure relative; `None` se non va.
pub fn font(v: Vec<Cv>, size: f32) -> Option<ComputedStyle> {
    let all = compile(alloc::vec![Declaration { name: "font".into(), value: v, important: false }], false);
    let init = ComputedStyle { font_size: size, ..ComputedStyle::initial() };
    let (mut s, mut ctx) = (init.clone(), PROBE);
    (ctx.font_size, ctx.root_font_size) = (size, 16.0);
    for d in &all {
        if d.var || global(&d.value) {
            return None;
        }
        apply(&mut s, &init, d.id, &d.value, &ctx)?;
    }
    (!all.is_empty()).then_some(s)
}
/// Cambia una proprietà sola con quello che c'è scritto in `text`; falso se non va.
pub fn say(s: &mut ComputedStyle, id: P, text: &str) -> bool {
    let (v, p, mut ctx) = (parse_value(text).unwrap_or_default(), s.clone(), PROBE);
    ctx.font_size = s.font_size;
    !v.is_empty() && !has_var(&v) && !global(&v) && apply(s, &p, id, &v, &ctx).is_some()
}

fn has_var(v: &[Cv]) -> bool {
    v.iter().any(|c| match c {
        Cv::Func(f, a) => matches!(f.as_str(), "var" | "env") || has_var(a),
        Cv::Block(_, a) => has_var(a),
        _ => false,
    })
}

/// `inherit`, `initial`, `unset`, `revert`, `revert-layer`.
pub fn global(v: &[Cv]) -> bool {
    matches!(keyword(v, &mut [0; 40]), "inherit" | "initial" | "unset" | "revert" | "revert-layer")
}

/// La proprietà con questo nome, anche scritta con un prefisso o un altro nome.
pub fn known(name: &str) -> Option<P> {
    if name.starts_with("--") { None } else { P::by_name(&canonical(name)) }
}
/// Un nome che `style` conosce, anche se il disegno non lo usa.
pub fn exists(name: &str) -> bool {
    const MORE: &[&str] = &["clip", "clear", "contain", "columns", "all", "will-change", "touch-action", "appearance", "tap-highlight-color", "overflow-scrolling", "scroll-behavior", "resize",
        "quotes", "orphans", "widows", "page-break-after", "page-break-before", "page-break-inside", "break-after", "break-before", "break-inside", "font-smoothing", "text-size-adjust", "color-scheme", "perspective",
        "scroll-snap-type", "scroll-snap-align", "overscroll-behavior", "mix-blend-mode", "isolation", "hyphens", "zoom", "border-image", "outline-offset", "caption-side",
        "direction", "unicode-bidi", "writing-mode", "text-decoration-style", "text-decoration-thickness", "text-underline-offset"];
    known(name).is_some() || !longhands(name).is_empty() || MORE.contains(&name.strip_prefix("-webkit-").unwrap_or(name))
}

/// Nome senza prefissi né alias, con i lati logici tradotti (testo da sinistra a destra).
fn canonical(name: &str) -> Cow<'_, str> {
    let n = name.strip_prefix("-webkit-").unwrap_or(name);
    let n = match n {
        "word-wrap" => "overflow-wrap",
        "margin-start" => "margin-inline-start",
        "margin-end" => "margin-inline-end",
        "margin-before" => "margin-block-start",
        "margin-after" => "margin-block-end",
        "padding-start" => "padding-inline-start",
        "padding-end" => "padding-inline-end",
        "padding-before" => "padding-block-start",
        "padding-after" => "padding-block-end",
        "grid-gap" => "gap",
        "grid-row-gap" => "row-gap",
        "grid-column-gap" => "column-gap",
        "text-wrap-mode" => "text-wrap",
        "font-width" => "font-stretch",
        "white-space-collapse" => "white-space",
        "inline-size" => "width",
        "block-size" => "height",
        "min-inline-size" => "min-width",
        "max-inline-size" => "max-width",
        "min-block-size" => "min-height",
        "max-block-size" => "max-height",
        "overflow-inline" => "overflow-x",
        "overflow-block" => "overflow-y",
        "border-start-start-radius" => "border-top-left-radius",
        "border-start-end-radius" => "border-top-right-radius",
        "border-end-end-radius" => "border-bottom-right-radius",
        "border-end-start-radius" => "border-bottom-left-radius",
        n => n,
    };
    if !(n.contains("-inline-") || n.contains("-block-")) {
        return n.into();
    }
    let n = n.replace("inline-start", "left").replace("inline-end", "right").replace("block-start", "top").replace("block-end", "bottom");
    n.strip_prefix("inset-").filter(|r| !r.contains('-')).map(String::from).unwrap_or(n).into()
}

// --- Shorthand ------------------------------------------------------------------------------------

/// Longhand di uno shorthand (vuoto = non è uno shorthand che conosciamo).
pub fn longhands(n: &str) -> &'static [P] {
    use P::*;
    match n {
        "margin" => &[MarginTop, MarginRight, MarginBottom, MarginLeft],
        "padding" => &[PaddingTop, PaddingRight, PaddingBottom, PaddingLeft],
        "inset" => &[Top, Right, Bottom, Left],
        "border-width" => &[BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth],
        "border-style" => &[BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle],
        "border-color" => &[BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor],
        "border-radius" => &[RadiusTl, RadiusTr, RadiusBr, RadiusBl],
        "border-top" => &[BorderTopWidth, BorderTopStyle, BorderTopColor],
        "border-right" => &[BorderRightWidth, BorderRightStyle, BorderRightColor],
        "border-bottom" => &[BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
        "border-left" => &[BorderLeftWidth, BorderLeftStyle, BorderLeftColor],
        "border-inline" => &[BorderLeftWidth, BorderLeftStyle, BorderLeftColor, BorderRightWidth, BorderRightStyle, BorderRightColor],
        "border-block" => &[BorderTopWidth, BorderTopStyle, BorderTopColor, BorderBottomWidth, BorderBottomStyle, BorderBottomColor],
        "border" => &[
            BorderTopWidth, BorderTopStyle, BorderTopColor, BorderRightWidth, BorderRightStyle, BorderRightColor,
            BorderBottomWidth, BorderBottomStyle, BorderBottomColor, BorderLeftWidth, BorderLeftStyle, BorderLeftColor,
        ],
        "outline" => &[OutlineWidth, OutlineStyle, OutlineColor],
        "margin-inline" => &[MarginLeft, MarginRight],
        "margin-block" => &[MarginTop, MarginBottom],
        "padding-inline" => &[PaddingLeft, PaddingRight],
        "padding-block" => &[PaddingTop, PaddingBottom],
        "inset-inline" => &[Left, Right],
        "inset-block" => &[Top, Bottom],
        "border-inline-width" => &[BorderLeftWidth, BorderRightWidth],
        "border-inline-style" => &[BorderLeftStyle, BorderRightStyle],
        "border-inline-color" => &[BorderLeftColor, BorderRightColor],
        "border-block-width" => &[BorderTopWidth, BorderBottomWidth],
        "border-block-style" => &[BorderTopStyle, BorderBottomStyle],
        "border-block-color" => &[BorderTopColor, BorderBottomColor],
        "gap" => &[RowGap, ColumnGap],
        "overflow" => &[OverflowX, OverflowY],
        "place-items" => &[AlignItems, JustifyItems],
        "place-content" => &[AlignContent, JustifyContent],
        "place-self" => &[AlignSelf, JustifySelf],
        "background" => &[BackgroundColor, BackgroundImage, BackgroundPosition, BackgroundSize, BackgroundRepeat, BackgroundClip],
        "font" => &[FontStyle, FontWeight, FontSize, LineHeight, FontFamily, FontStretch, FontVariantCaps, FontVariantLigatures, FontVariantNumeric, FontVariantPosition, FontKerning, FontFeatureSettings, FontVariationSettings],
        "font-variant" => &[FontVariantLigatures, FontVariantNumeric, FontVariantCaps, FontVariantPosition],
        "flex" => &[FlexGrow, FlexShrink, FlexBasis],
        "flex-flow" => &[FlexDirection, FlexWrap],
        "grid-column" => &[GridColumnStart, GridColumnEnd],
        "grid-row" => &[GridRowStart, GridRowEnd],
        "grid-area" => &[GridRowStart, GridColumnStart, GridRowEnd, GridColumnEnd],
        "grid-template" => &[GridTemplateRows, GridTemplateColumns, GridTemplateAreas],
        "grid" => &[GridTemplateRows, GridTemplateColumns, GridTemplateAreas, GridAutoRows, GridAutoColumns, GridAutoFlow],
        "text-decoration" => &[TextDecorationLine, TextDecorationColor],
        "list-style" => &[ListStyleType, ListStylePosition, ListStyleImage],
        "columns" => &[ColumnWidth, ColumnCount],
        "mask" => &[MaskImage, MaskPosition, MaskSize, MaskRepeat, MaskClip, MaskComposite],
        "container" => &[ContainerName, ContainerType],
        "animation" => &[AnimationDuration, AnimationTiming, AnimationDelay, AnimationCount, AnimationDirection, AnimationFill, AnimationPlay, AnimationName],
        "transition" => &[TransitionProperty, TransitionDuration, TransitionTiming, TransitionDelay, TransitionBehavior],
        _ => &[],
    }
}

/// Valore diviso agli spazi.
fn words(v: &[Cv]) -> Vec<&[Cv]> {
    v.split(|c| *c == Cv::Tok(Tok::Ws)).filter(|w| !w.is_empty()).collect()
}

fn id(k: &str) -> Vec<Cv> {
    alloc::vec![Cv::Tok(Tok::Ident(k.into()))]
}

fn num(n: f32) -> Vec<Cv> {
    alloc::vec![Cv::Tok(Tok::Number(n, true))]
}

fn is_word(v: &[Cv], list: &[&str]) -> bool {
    let mut b = [0; 40];
    let k = keyword(v, &mut b);
    !k.is_empty() && list.contains(&k)
}

/// Unione degli strati di una maschera: a coppie, nome attuale e nomi di WebKit.
const COMPOSITE: &[&str] = &["add", "subtract", "intersect", "exclude", "source-over", "source-out", "source-in", "xor"];
const LINE_STYLES: &[&str] = &["none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset", "auto", "-hk-control"];

pub const DIRECTIONS: [&str; 4] = ["normal", "reverse", "alternate", "alternate-reverse"];
pub const FILLS: [&str; 4] = ["none", "forwards", "backwards", "both"];

/// Un elenco di voci separate da virgole, ognuna con le sue parti in ordine libero: `place` dice le parti che una parola
/// può prendere (vale la prima ancora vuota); chi manca ha il valore di partenza.
fn lists(v: &[Cv], start: &[&str], place: impl Fn(&Cv) -> &'static [usize]) -> Option<Vec<Vec<Cv>>> {
    let mut out = alloc::vec![Vec::new(); start.len()];
    for part in split_commas(v) {
        let mut one: Vec<Option<Cv>> = alloc::vec![None; start.len()];
        let mut any = false;
        for c in part.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
            let i = place(c).iter().find(|i| one[**i].is_none())?;
            (one[*i], any) = (Some(c.clone()), true);
        }
        if !any {
            return None;
        }
        for ((l, c), d) in out.iter_mut().zip(one).zip(start) {
            if !l.is_empty() {
                l.push(Cv::Tok(Tok::Comma));
            }
            match c {
                Some(c) => l.push(c),
                None => l.extend(super::syntax::parse_values(d)),
            }
        }
    }
    Some(out)
}

/// Uno, due, tre o quattro valori per i quattro lati (o angoli).
fn four(w: &[&[Cv]]) -> Option<Vec<Vec<Cv>>> {
    let i = match w.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return None,
    };
    Some(i.iter().map(|&i| w[i].to_vec()).collect())
}

/// Apre uno shorthand (senza `var()`): coppie longhand e valore; `None` = non valido.
pub fn expand(name: &str, v: &[Cv]) -> Option<Vec<(P, Vec<Cv>)>> {
    let ids = longhands(name);
    if global(v) {
        return Some(ids.iter().map(|&p| (p, v.to_vec())).collect());
    }
    let w = words(v);
    let is_color = |v: &[Cv]| parse_color(v, Color::BLACK).is_some();
    let vals: Vec<Vec<Cv>> = match name {
        "margin" | "padding" | "inset" | "border-width" | "border-style" | "border-color" => four(&w)?,
        "border-radius" => {
            // Raggi orizzontali / verticali.
            let mut p = v.split(|c| *c == Cv::Tok(Tok::Delim('/')));
            let mut out = four(&words(p.next()?))?;
            if let Some(v) = p.next() {
                for (h, mut v) in out.iter_mut().zip(four(&words(v))?) {
                    h.push(Cv::Tok(Tok::Ws));
                    h.append(&mut v);
                }
            }
            out
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" | "border-inline" | "border-block" | "outline" => {
            let mut t = [id("medium"), id("none"), id("currentcolor")];
            for p in &w {
                let i = if is_word(p, LINE_STYLES) { 1 } else if is_color(p) { 2 } else { 0 };
                t[i] = p.to_vec();
            }
            (0..ids.len()).map(|i| t[i % 3].clone()).collect()
        }
        "background" | "mask" => {
            let (mut color, mut out) = (id("transparent"), <[Vec<Cv>; 6]>::default());
            for layer in split_commas(v) {
                // immagine, posizione, misura, ripetizione, ritaglio, unione
                let mut l: [Vec<Cv>; 6] = Default::default();
                let mut slash = false;
                for c in layer.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
                    let one = core::slice::from_ref(c);
                    let i = if is_color(one) {
                        color = one.to_vec();
                        continue;
                    } else if matches!(c, Cv::Tok(Tok::Url(_))) || matches!(c, Cv::Func(f, _) if f == "url" || f.ends_with("gradient") || f.ends_with("image-set")) || is_word(one, &["none"]) {
                        0
                    } else if *c == Cv::Tok(Tok::Delim('/')) {
                        slash = true;
                        continue;
                    } else if is_word(one, &["scroll", "fixed", "local", "alpha", "luminance", "match-source"]) {
                        continue;
                    } else if is_word(one, COMPOSITE) {
                        5
                    } else if is_word(one, &["border-box", "padding-box", "content-box", "text"]) {
                        l[4].clear();
                        4
                    } else if is_word(one, &["repeat", "repeat-x", "repeat-y", "no-repeat", "space", "round"]) {
                        3
                    } else if slash && l[2].len() < 4 && (is_word(one, &["cover", "contain", "auto"]) || !matches!(c, Cv::Tok(Tok::Ident(_)))) {
                        2
                    } else {
                        1
                    };
                    l[i].extend([c.clone(), Cv::Tok(Tok::Ws)]);
                }
                for (i, def) in ["none", "", "auto", "repeat", "border-box", "add"].iter().enumerate() {
                    if !out[i].is_empty() {
                        out[i].push(Cv::Tok(Tok::Comma));
                    }
                    if l[i].is_empty() {
                        l[i] = if i == 1 { alloc::vec![Cv::Tok(Tok::Percentage(0.0)), Cv::Tok(Tok::Ws), Cv::Tok(Tok::Percentage(0.0))] } else { id(def) };
                    }
                    out[i].append(&mut l[i]);
                }
            }
            let [image, pos, size, rep, clip, op] = out;
            if name == "mask" { alloc::vec![image, pos, size, rep, clip, op] } else { alloc::vec![color, image, pos, size, rep, clip] }
        }
        "font" => {
            // [style] [weight] size[/line-height] family; le parole di sistema valgono il carattere di sistema.
            let sizes = ["xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large", "smaller", "larger"];
            if is_word(v, &["caption", "icon", "menu", "message-box", "small-caption", "status-bar"]) {
                return expand(name, &super::syntax::parse_values("13.333px sans-serif"));
            }
            let mut t = alloc::vec![id("normal"); ids.len()];
            let is_size = |c: &Cv| matches!(c, Cv::Tok(Tok::Percentage(_)) | Cv::Func(..)) || matches!(c, Cv::Tok(Tok::Dimension(_, u)) if !["deg", "rad", "grad", "turn"].contains(&&*u.to_ascii_lowercase())) || is_word(core::slice::from_ref(c), &sizes);
            let at = v.iter().position(is_size)?;
            for p in words(&v[..at]) {
                if is_word(p, &["italic", "oblique"]) {
                    t[0] = p.to_vec();
                } else if is_word(p, &["bold", "bolder", "lighter"]) || matches!(p, [Cv::Tok(Tok::Number(..))]) {
                    t[1] = p.to_vec();
                } else if is_word(p, &["small-caps"]) {
                    t[6] = p.to_vec();
                } else if single(p).and_then(crate::font::stretch).is_some() {
                    t[5] = p.to_vec();
                } else if !is_word(p, &["normal"]) && !matches!(p, [Cv::Tok(Tok::Dimension(..))]) {
                    // resta solo l'angolo di `oblique`
                    return None;
                }
            }
            // `12px/1.5`, `12px / 1.5`.
            let rest = &v[at..];
            t[2] = alloc::vec![rest[0].clone()];
            let mut i = 1;
            let skip = |i: &mut usize| while rest.get(*i) == Some(&Cv::Tok(Tok::Ws)) { *i += 1 };
            skip(&mut i);
            if rest.get(i) == Some(&Cv::Tok(Tok::Delim('/'))) {
                i += 1;
                skip(&mut i);
                t[3] = alloc::vec![rest.get(i)?.clone()];
                i += 1;
                skip(&mut i);
            }
            t[4] = rest[i.min(rest.len())..].to_vec();
            if t[4].is_empty() {
                return None;
            }
            t
        }
        "font-variant" => {
            let mut t = alloc::vec![Vec::new(); 4];
            for p in w.iter().filter(|p| !is_word(p, &["normal"])) {
                let [Cv::Tok(Tok::Ident(i))] = p else { return None };
                t[variant(&i.to_ascii_lowercase())?.0].extend([p[0].clone(), Cv::Tok(Tok::Ws)]);
            }
            t.into_iter().map(|v| if v.is_empty() { id("normal") } else { v }).collect()
        }
        "flex" => match keyword(v, &mut [0; 40]) {
            "none" => alloc::vec![num(0.0), num(0.0), id("auto")],
            "auto" => alloc::vec![num(1.0), num(1.0), id("auto")],
            _ => {
                let is_num = |x: &[Cv]| x.len() == 1 && parse_num(&x[0], &PROBE).is_some();
                let nums: Vec<&&[Cv]> = w.iter().filter(|x| is_num(x)).collect();
                let basis = w.iter().find(|x| !is_num(x)).or(nums.get(2).copied());
                let g = |i: usize| nums.get(i).map_or(num(1.0), |x| x.to_vec());
                alloc::vec![g(0), g(1), basis.map_or(alloc::vec![Cv::Tok(Tok::Percentage(0.0))], |b| b.to_vec())]
            }
        },
        "flex-flow" => {
            let mut t = [id("row"), id("nowrap")];
            for p in &w {
                t[is_word(p, &["wrap", "nowrap", "wrap-reverse"]) as usize] = p.to_vec();
            }
            t.into()
        }
        "grid-column" | "grid-row" | "grid-area" => {
            let parts: Vec<&[Cv]> = v.split(|c| *c == Cv::Tok(Tok::Delim('/'))).collect();
            // Il lato che manca: lo stesso nome, altrimenti automatico.
            let named = |p: &[Cv]| if matches!(parse_line(p), Some(GridLine::Name(_))) { p.to_vec() } else { id("auto") };
            let mut t: Vec<Vec<Cv>> = parts.iter().map(|p| p.to_vec()).collect();
            while t.len() < ids.len() {
                t.push(named(&t[t.len().saturating_sub(2)]));
            }
            t
        }
        "grid-template" | "grid" => {
            let flow = |p: &[Cv]| p.iter().any(|c| matches!(c, Cv::Tok(Tok::Ident(i)) if i == "auto-flow"));
            let mut half = v.split(|c| *c == Cv::Tok(Tok::Delim('/')));
            let (a, b) = (half.next()?, half.next().unwrap_or(&[]));
            let rest = |p: &[Cv]| -> Vec<Cv> { p.iter().filter(|c| !matches!(c, Cv::Tok(Tok::Ident(i)) if i == "auto-flow" || i == "dense")).cloned().collect() };
            let or = |v: Vec<Cv>, d: &str| if v.iter().all(|c| *c == Cv::Tok(Tok::Ws)) { id(d) } else { v };
            let mut t = [id("none"), id("none"), id("none"), id("auto"), id("auto"), id("row")];
            let dense = |mut f: Vec<Cv>, p: &[Cv]| {
                if p.iter().any(|c| matches!(c, Cv::Tok(Tok::Ident(i)) if i == "dense")) {
                    f.extend([Cv::Tok(Tok::Ws), Cv::Tok(Tok::Ident("dense".into()))]);
                }
                f
            };
            if flow(a) {
                (t[3], t[1], t[5]) = (or(rest(a), "auto"), or(b.to_vec(), "none"), dense(id("row"), a));
            } else if flow(b) {
                (t[0], t[4], t[5]) = (or(a.to_vec(), "none"), or(rest(b), "auto"), dense(id("column"), b));
            } else if a.iter().any(|c| matches!(c, Cv::Tok(Tok::Str(_)))) {
                // Righe con le aree: `"a b" 40px "c d" 1fr / colonne`.
                let (mut areas, mut rows, mut open) = (Vec::new(), Vec::new(), false);
                for c in a.iter().filter(|c| **c != Cv::Tok(Tok::Ws)) {
                    match c {
                        Cv::Tok(Tok::Str(_)) => {
                            if open {
                                rows.extend(id("auto"));
                            }
                            areas.push(c.clone());
                            open = true;
                        }
                        Cv::Block('[', _) => {}
                        c => {
                            rows.push(c.clone());
                            open = false;
                        }
                    }
                }
                if open {
                    rows.extend(id("auto"));
                }
                (t[0], t[1], t[2]) = (rows, or(b.to_vec(), "none"), areas);
            } else {
                (t[0], t[1]) = (or(a.to_vec(), "none"), or(b.to_vec(), "none"));
            }
            t[..ids.len()].to_vec()
        }
        "text-decoration" => {
            let mut line: Vec<Cv> = Vec::new();
            let mut color = id("currentcolor");
            for p in &w {
                if is_word(p, &["none", "underline", "overline", "line-through", "blink"]) {
                    line.extend(p.iter().cloned().chain([Cv::Tok(Tok::Ws)]));
                } else if is_color(p) {
                    color = p.to_vec();
                }
            }
            alloc::vec![if line.is_empty() { id("none") } else { line }, color]
        }
        "list-style" => {
            let mut t = [id("disc"), id("outside"), id("none")];
            for p in &w {
                if is_word(p, &["inside", "outside"]) {
                    t[1] = p.to_vec();
                } else if matches!(p, [Cv::Tok(Tok::Url(_)) | Cv::Func(..)]) {
                    t[2] = p.to_vec();
                } else if matches!(p, [Cv::Tok(Tok::Ident(_) | Tok::Str(_))]) {
                    t[0] = p.to_vec();
                }
            }
            t.into()
        }
        "columns" => {
            let mut t = [id("auto"), id("auto")];
            for p in &w {
                t[matches!(p, [Cv::Tok(Tok::Number(..))]) as usize] = p.to_vec();
            }
            t.into()
        }
        "animation" => lists(v, &["0s", "ease", "0s", "1", "normal", "none", "running", "none"], |c| {
            let one = core::slice::from_ref(c);
            match c {
                _ if millis(c).is_some() => &[0, 2],
                _ if Ease::parse(c).is_some() => &[1, 7],
                Cv::Tok(Tok::Number(..)) => &[3],
                Cv::Tok(Tok::Str(_)) => &[7],
                Cv::Tok(Tok::Ident(_)) if is_word(one, &["infinite"]) => &[3, 7],
                Cv::Tok(Tok::Ident(_)) if is_word(one, &DIRECTIONS) => &[4, 7],
                Cv::Tok(Tok::Ident(_)) if is_word(one, &FILLS) => &[5, 7],
                Cv::Tok(Tok::Ident(_)) if is_word(one, &["running", "paused"]) => &[6, 7],
                Cv::Tok(Tok::Ident(_)) => &[7],
                Cv::Func(..) if parse_num(c, &PROBE).is_some() => &[3],
                _ => &[],
            }
        })?,
        "transition" => {
            let l = lists(v, &["all", "0s", "ease", "0s", "normal"], |c| match c {
                _ if millis(c).is_some() => &[1, 3],
                _ if Ease::parse(c).is_some() => &[2, 0],
                Cv::Tok(Tok::Ident(_)) if is_word(core::slice::from_ref(c), &["normal", "allow-discrete"]) => &[4, 0],
                Cv::Tok(Tok::Ident(_)) => &[0],
                _ => &[],
            })?;
            // `none` vale solo da solo
            if l[0].len() > 1 && l[0].iter().any(|c| is_word(core::slice::from_ref(c), &["none"])) {
                return None;
            }
            l
        }
        "container" => {
            let mut p = v.split(|c| *c == Cv::Tok(Tok::Delim('/')));
            alloc::vec![p.next()?.to_vec(), p.next().map_or(id("normal"), |t| t.to_vec())]
        }
        // Coppie: un valore vale per entrambi.
        _ => match w.as_slice() {
            [a] => alloc::vec![a.to_vec(), a.to_vec()],
            [a, b] => alloc::vec![a.to_vec(), b.to_vec()],
            _ => return None,
        },
    };
    Some(ids.iter().copied().zip(vals).collect())
}

// --- Lettura dei valori -----------------------------------------------------------------------------

/// Angolo in gradi (`deg`, `turn`, `rad`, `grad`; 0 senza unità).
pub(super) fn angle(c: &Cv) -> Option<f32> {
    match c {
        Cv::Tok(Tok::Dimension(n, u)) => Some(match u.to_ascii_lowercase().as_str() {
            "deg" => *n,
            "turn" => n * 360.0,
            "rad" => n * 57.29578,
            "grad" => n * 0.9,
            _ => return None,
        }),
        Cv::Tok(Tok::Number(n, _)) if *n == 0.0 => Some(0.0),
        // `calc(45deg * -1)`: angoli in radianti dentro `calc()`.
        Cv::Func(..) => parse_num(c, &PROBE).map(|r| r * 57.29578),
        _ => None,
    }
}

/// Rotazione di `a` gradi attorno a un vettore: conta l'asse più vicino.
fn spin(v: &[f32], a: f32) -> Turn {
    let [x, y, z] = [v[0].abs(), v[1].abs(), v[2].abs()];
    if z >= x.max(y) { Turn::Spin(2, if v[2] < 0.0 { -a } else { a }) } else { Turn::Spin((x <= y) as u8, a) }
}

/// Matrice 2×2 di rotazione di `d` gradi.
pub fn rotation(d: f32) -> [f32; 4] {
    let (s, c) = (sin(d.to_radians()), cos(d.to_radians()));
    [c, s, -s, c]
}

/// Indirizzo di `url(…)`, `"…"` o del primo candidato di `image-set()`.
fn url_of(c: &Cv) -> Option<String> {
    match c {
        Cv::Tok(Tok::Url(u) | Tok::Str(u)) => Some(u.clone()),
        Cv::Func(f, a) if f == "url" || f.ends_with("image-set") => a.iter().find_map(url_of),
        _ => None,
    }
}

/// Una sfumatura o l'indirizzo di un'immagine.
fn picture(c: &Cv, ctx: &UnitCtx, cur: Color) -> Option<BgImage> {
    Some(match c {
        Cv::Func(f, a) if f.ends_with("gradient") => BgImage::Grad(parse_gradient(f, a, ctx, cur).filter(|_| !f.starts_with("-moz") && !f.starts_with("-o-") && !f.starts_with("-ms-"))?),
        c => BgImage::Url(url_of(c)?),
    })
}

fn layers<T>(v: &[Cv], f: impl Fn(&[Cv]) -> Option<T>) -> Option<Vec<T>> {
    split_commas(v).into_iter().map(f).collect()
}

/// Parole di `font-variant`: proprietà (0 legature, 1 cifre, 2 maiuscole, 3 posizione) e funzioni
/// OpenType che accendono o spengono.
fn variant(word: &str) -> Option<(usize, &'static [(&'static Tag, u16)])> {
    Some(match word {
        "none" => (0, &[(b"liga", 0), (b"clig", 0), (b"calt", 0)]),
        "common-ligatures" => (0, &[(b"liga", 1), (b"clig", 1)]),
        "no-common-ligatures" => (0, &[(b"liga", 0), (b"clig", 0)]),
        "discretionary-ligatures" => (0, &[(b"dlig", 1)]),
        "historical-ligatures" => (0, &[(b"hlig", 1)]),
        "no-discretionary-ligatures" | "no-historical-ligatures" => (0, &[]),
        "contextual" => (0, &[(b"calt", 1)]),
        "no-contextual" => (0, &[(b"calt", 0)]),
        "lining-nums" => (1, &[(b"lnum", 1)]),
        "oldstyle-nums" => (1, &[(b"onum", 1)]),
        "proportional-nums" => (1, &[(b"pnum", 1)]),
        "tabular-nums" => (1, &[(b"tnum", 1)]),
        "diagonal-fractions" => (1, &[(b"frac", 1)]),
        "stacked-fractions" => (1, &[(b"afrc", 1)]),
        "ordinal" => (1, &[(b"ordn", 1)]),
        "slashed-zero" => (1, &[(b"zero", 1)]),
        "small-caps" | "petite-caps" | "all-petite-caps" => (2, &[(b"smcp", 1)]),
        "all-small-caps" => (2, &[(b"smcp", 1), (b"c2sc", 1)]),
        "titling-caps" => (2, &[(b"titl", 1)]),
        "unicase" => (2, &[(b"unic", 1)]),
        "sub" => (3, &[(b"subs", 1)]),
        "super" => (3, &[(b"sups", 1)]),
        _ => return None,
    })
}

/// Coppie `"nome" valore` separate da virgole; senza valore vale 1.
fn tagged(v: &[Cv]) -> Option<Vec<(Tag, f32)>> {
    split_commas(v).into_iter().map(|c| {
        let mut c = c.iter().filter(|c| **c != Cv::Tok(Tok::Ws));
        let Some(Cv::Tok(Tok::Str(t))) = c.next() else { return None };
        let n = match c.next() {
            None => 1.0,
            Some(Cv::Tok(Tok::Number(n, _))) => *n,
            Some(Cv::Tok(Tok::Ident(i))) => !i.eq_ignore_ascii_case("off") as u8 as f32,
            _ => return None,
        };
        Some((t.as_bytes().try_into().ok()?, n))
    }).collect()
}

/// Mette al posto delle funzioni di una proprietà quelle nuove. Le ultime vincono.
fn features(s: &mut ComputedStyle, from: u8, new: impl Iterator<Item = (Tag, u16)>) {
    let l = Rc::make_mut(&mut s.font_features);
    l.retain(|f| f.2 != from);
    l.extend(new.map(|(t, v)| (t, v, from)));
    l.sort_by_key(|f| f.2);
}

/// Applica un valore (già senza `var()` né parole globali). `None` = non valido: lo stile non cambia.
pub(super) fn apply(s: &mut ComputedStyle, p: &ComputedStyle, prop: P, v: &[Cv], ctx: &UnitCtx) -> Option<()> {
    use P::*;
    let mut buf = [0; 40];
    let k = keyword(v, &mut buf);
    let lp = || parse_lp(single(v)?, ctx);
    let len = || lp().filter(|l| !l.relative()).map(|l| l.px);
    let nr = || parse_num(single(v)?, ctx);
    // Numero o percentuale come frazione.
    let frac = |c: &Cv| match c {
        Cv::Tok(Tok::Percentage(p)) => Some(p / 100.0),
        c => parse_num(c, ctx).or_else(|| parse_lp(c, ctx).filter(|l| l.px == 0.0).map(|l| l.pct / 100.0)),
    };
    let toks = || v.iter().filter(|c| **c != Cv::Tok(Tok::Ws));
    let has = |w: &str| v.iter().any(|c| matches!(c, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case(w)));
    let side = |base: P| prop as usize - base as usize;
    // Misura non negativa, con le parole di contenuto.
    let size = || {
        Some(match k {
            "auto" | "none" => Size::Auto,
            "min-content" | "-webkit-min-content" => Size::Min,
            "max-content" | "-webkit-max-content" | "intrinsic" => Size::Max,
            "fit-content" | "-webkit-fit-content" => Size::Fit,
            "stretch" | "-webkit-fill-available" => Size::Fill,
            _ => match single(v)? {
                Cv::Func(f, _) if f == "fit-content" => Size::Fit,
                c => Size::Lp(parse_lp(c, ctx).filter(|l| !matches!(c, Cv::Tok(_)) || (l.px >= 0.0 && l.pct >= 0.0))?),
            },
        })
    };
    match prop {
        FontSize => {
            let pf = p.font_size;
            let abs = match k {
                "xx-small" => Some(9.0),
                "x-small" => Some(10.0),
                "small" => Some(13.0),
                "medium" => Some(16.0),
                "large" => Some(18.0),
                "x-large" => Some(24.0),
                "xx-large" => Some(32.0),
                "xxx-large" => Some(48.0),
                _ => None,
            };
            let rel = match k {
                "smaller" => Some(pf / 1.2),
                "larger" => Some(pf * 1.2),
                _ => None,
            };
            if let Some(a) = abs {
                (s.font_size, s.size_kw, s.mono13) = (a, true, false);
            } else {
                // em e % sono relativi al font del genitore.
                let c = single(v)?;
                let new = match rel {
                    Some(r) => r,
                    None => parse_lp(c, &UnitCtx { font_size: pf, ..*ctx })?.resolve(pf),
                };
                if new < 0.0 {
                    return None;
                }
                s.font_size = new;
                s.size_kw = p.size_kw && (rel.is_some() || matches!(c, Cv::Tok(Tok::Percentage(_))) || matches!(c, Cv::Tok(Tok::Dimension(_, u)) if u.eq_ignore_ascii_case("em")));
            }
        }
        Color => s.color = parse_color(v, p.color)?,
        TextFill => s.color = parse_color(v, s.color)?,
        FontFamily => {
            let mut fams = Vec::new();
            for f in split_commas(v) {
                let mut name = String::new();
                for c in f {
                    match c {
                        // un nome fra virgolette sta da solo
                        Cv::Tok(Tok::Str(_)) if f.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).count() > 1 => return None,
                        Cv::Tok(Tok::Ident(i) | Tok::Str(i)) => {
                            if !name.is_empty() {
                                name.push(' ');
                            }
                            name.push_str(i);
                        }
                        Cv::Tok(Tok::Ws) => {}
                        _ => return None,
                    }
                }
                if !name.is_empty() {
                    fams.push(name);
                }
            }
            if fams.is_empty() {
                return None;
            }
            // Il solo `monospace` riduce la misura predefinita da 16 a 13 px, come tutti i browser.
            let only = fams.len() == 1 && fams[0].eq_ignore_ascii_case("monospace");
            if s.size_kw && only != s.mono13 {
                s.font_size *= if only { 13.0 / 16.0 } else { 16.0 / 13.0 };
                s.mono13 = only;
            }
            s.font_family = Rc::new(fams);
        }
        FontWeight => {
            s.font_weight = match k {
                "normal" => 400,
                "bold" => 700,
                "bolder" => if p.font_weight < 350 { 400 } else if p.font_weight < 550 { 700 } else { 900 },
                "lighter" => if p.font_weight < 550 { 100 } else if p.font_weight < 750 { 400 } else { 700 },
                _ => nr().filter(|n| (1.0..=1000.0).contains(n))? as u16,
            }
        }
        FontStyle => s.italic = match toks().next()? { Cv::Tok(Tok::Ident(i)) => match i.to_ascii_lowercase().as_str() { "normal" => false, "italic" | "oblique" => true, _ => return None }, _ => return None },
        FontStretch => s.font_stretch = crate::font::stretch(single(v)?)?,
        FontVariationSettings => s.font_axes = Rc::new(if k == "normal" { Vec::new() } else { tagged(v)? }),
        FontVariantLigatures | FontVariantNumeric | FontVariantCaps | FontVariantPosition => {
            let mut new = Vec::new();
            for c in toks().filter(|_| k != "normal") {
                let Cv::Tok(Tok::Ident(i)) = c else { return None };
                new.extend(variant(&i.to_ascii_lowercase())?.1);
            }
            features(s, prop as u8, new.into_iter().map(|(t, v)| (*t, v)));
        }
        FontKerning | TextRendering => {
            let off = if prop == FontKerning { k == "none" } else { k.eq_ignore_ascii_case("optimizespeed") };
            let plain: &[Tag] = if prop == FontKerning { &[*b"kern"] } else { &[*b"kern", *b"liga", *b"clig", *b"calt"] };
            features(s, prop as u8, plain.iter().filter(|_| off).map(|t| (*t, 0)));
        }
        FontFeatureSettings => {
            let new = if k == "normal" { Vec::new() } else { tagged(v)? };
            features(s, prop as u8, new.into_iter().map(|(t, v)| (t, v as u16)));
        }
        LineHeight => {
            s.line_height = if k == "normal" {
                super::style::LineHeight::Normal
            } else if let Some(n) = nr() {
                super::style::LineHeight::Number(n.max(0.0))
            } else {
                // Le percentuali si riferiscono al font dell'elemento.
                super::style::LineHeight::Px(lp()?.resolve(s.font_size).max(0.0))
            }
        }
        Display => {
            use super::style::Display as D;
            // Sintassi a due valori: `block flex`, `inline flow-root`.
            let two = words(v).len() == 2;
            let (inline, inner) = (two && has("inline"), ["flex", "grid", "flow-root", "table", "flow", "list-item"].into_iter().find(|w| two && has(w)));
            let k = match inner {
                Some("flex") => if inline { "inline-flex" } else { "flex" },
                Some("grid") => if inline { "inline-grid" } else { "grid" },
                Some("table") => if inline { "inline-table" } else { "table" },
                Some("flow-root") => if inline { "inline-block" } else { "flow-root" },
                Some("list-item") => "list-item",
                Some(_) => if inline { "inline" } else { "block" },
                None => k,
            };
            let d = match k {
                "none" => D::None,
                "block" | "flow-root" | "-webkit-inline-box" => D::Block,
                "inline" | "ruby" | "ruby-text" => D::Inline,
                "inline-block" => D::InlineBlock,
                "list-item" => D::ListItem,
                "flex" | "grid" | "-webkit-flex" | "-webkit-box" => D::Flex,
                "inline-flex" | "inline-grid" | "-webkit-inline-flex" => D::InlineFlex,
                "table" => D::Table,
                "inline-table" => D::InlineTable,
                "table-row" => D::TableRow,
                "table-cell" => D::TableCell,
                "table-row-group" => D::TableGroup,
                "table-header-group" => D::TableHead,
                "table-footer-group" => D::TableFoot,
                "table-column" | "table-column-group" => D::TableCol,
                "table-caption" => D::Caption,
                "contents" => D::Contents,
                _ => return None,
            };
            (s.display, s.is_grid, s.flow_root) = (d, k.ends_with("grid"), k == "flow-root");
        }
        Position => {
            use super::style::Position as Q;
            s.position = match k {
                "static" => Q::Static,
                "relative" => Q::Relative,
                "absolute" => Q::Absolute,
                "fixed" => Q::Fixed,
                "sticky" | "-webkit-sticky" => Q::Sticky,
                _ => return None,
            }
        }
        Float => {
            (s.float, s.float_right) = match k {
                "none" => (false, false),
                "left" | "inline-start" => (true, false),
                "right" | "inline-end" => (true, true),
                _ => return None,
            }
        }
        Clear => {
            s.clear = match k {
                "none" => (false, false),
                "left" | "inline-start" => (true, false),
                "right" | "inline-end" => (false, true),
                "both" => (true, true),
                _ => return None,
            }
        }
        Visibility => s.visibility_hidden = match k { "visible" => false, "hidden" | "collapse" => true, _ => return None },
        BackgroundColor => s.background_color = parse_color(v, s.color)?,
        BackgroundImage | MaskImage => {
            let cur = s.color;
            let mut image = layers(v, |l| {
                match single(l)? {
                    Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(BgImage::None),
                    c => picture(c, ctx, cur),
                }
            })?;
            if image.iter().all(|i| *i == BgImage::None) {
                image.clear();
            }
            if prop == MaskImage { s.mask.image = image } else { s.bg.image = image }
        }
        BackgroundSize | MaskSize => {
            let size = layers(v, |l| {
                let t: Vec<&Cv> = l.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
                let one = |c: &Cv| match c {
                    Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto") => Some(None),
                    c => parse_lp(c, ctx).map(Some),
                };
                match t.as_slice() {
                    [Cv::Tok(Tok::Ident(i))] if i.eq_ignore_ascii_case("cover") => Some(BgSize::Fit(true)),
                    [Cv::Tok(Tok::Ident(i))] if i.eq_ignore_ascii_case("contain") => Some(BgSize::Fit(false)),
                    [a] => Some(BgSize::Wh(one(a)?, None)),
                    [a, b] => Some(BgSize::Wh(one(a)?, one(b)?)),
                    _ => None,
                }
            })?;
            if prop == MaskSize { s.mask.size = size } else { s.bg.size = size }
        }
        BackgroundPosition | MaskPosition | ObjectPosition => {
            let pos = layers(v, |l| {
                let t: Vec<&Cv> = l.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
                let ok = |c: &Cv| is_word(core::slice::from_ref(c), &["left", "right", "top", "bottom", "center"]) || parse_lp(c, ctx).is_some();
                (!t.is_empty() && t.len() <= 4 && t.iter().all(|c| ok(c))).then(|| parse_pos(&t, ctx))
            })?;
            match prop {
                ObjectPosition => s.object_pos = pos[0],
                MaskPosition => s.mask.pos = pos,
                _ => s.bg.pos = pos,
            }
        }
        BackgroundPositionX | BackgroundPositionY => {
            let x = prop == BackgroundPositionX;
            let l = match k {
                "left" | "top" => Lp::ZERO,
                "center" => Lp::pct(50.0),
                "right" | "bottom" => Lp::pct(100.0),
                _ => parse_lp(single(split_commas(v)[0])?, ctx)?,
            };
            if s.bg.pos.is_empty() {
                s.bg.pos.push((Lp::ZERO, Lp::ZERO));
            }
            s.bg.pos.iter_mut().for_each(|q| if x { q.0 = l } else { q.1 = l });
        }
        BackgroundRepeat | MaskRepeat => {
            let repeat = layers(v, |l| {
                let one = |w: &[Cv]| match keyword(w, &mut [0; 40]) {
                    "repeat" | "space" | "round" => Some((true, true)),
                    "no-repeat" => Some((false, false)),
                    "repeat-x" => Some((true, false)),
                    "repeat-y" => Some((false, true)),
                    _ => None,
                };
                match words(l).as_slice() {
                    [a] => one(a),
                    [a, b] => Some((one(a)?.0, one(b)?.1)),
                    _ => None,
                }
            })?;
            if prop == MaskRepeat { s.mask.repeat = repeat } else { s.bg.repeat = repeat }
        }
        MaskClip => {
            s.mask.clip = layers(v, |l| Some(match keyword(l, &mut [0; 40]) {
                "padding-box" => 1,
                "content-box" => 2,
                _ => 0,
            }))?
        }
        MaskComposite => s.mask.op = layers(v, |l| COMPOSITE.iter().position(|c| is_word(l, &[c])).map(|i| i as u8 % 4))?,
        BackgroundClip => {
            s.bg_clip = match keyword(split_commas(v)[0], &mut [0; 40]) {
                "border-box" => 0,
                "padding-box" => 1,
                "content-box" => 2,
                "text" => 3,
                _ => return None,
            }
        }
        TextAlign => {
            use super::style::TextAlign as T;
            (s.text_align, s.align_blocks) = match k {
                "left" | "start" | "match-parent" | "-webkit-left" => (T::Left, 0),
                "right" | "end" => (T::Right, 0),
                "-webkit-right" => (T::Right, 2),
                "center" => (T::Center, 0),
                "-webkit-center" => (T::Center, 1),
                "justify" => (T::Justify, 0),
                _ => return None,
            }
        }
        VerticalAlign => {
            s.vertical_align = match k {
                "baseline" => VAlign::Baseline,
                "sub" => VAlign::Sub,
                "super" => VAlign::Super,
                "middle" | "-webkit-baseline-middle" => VAlign::Middle,
                "text-top" => VAlign::TextTop,
                "text-bottom" => VAlign::TextBottom,
                "top" => VAlign::Top,
                "bottom" => VAlign::Bottom,
                _ => VAlign::Len(lp()?),
            }
        }
        TextDecorationLine => {
            if !toks().all(|c| matches!(c, Cv::Tok(Tok::Ident(_)))) {
                return None;
            }
            (s.underline, s.line_through) = (has("underline"), has("line-through"));
        }
        TextDecorationColor => s.deco_color = if k == "currentcolor" { None } else { Some(parse_color(v, s.color)?) },
        TextShadow => s.text_shadow = if k == "none" { None } else { parse_shadows(v, ctx, s.color)?.first().copied() },
        WhiteSpace => {
            use super::style::WhiteSpace as W;
            s.white_space = match k {
                "normal" | "collapse" => W::Normal,
                "pre" => W::Pre,
                "nowrap" => W::Nowrap,
                "pre-wrap" | "break-spaces" | "preserve" => W::PreWrap,
                "pre-line" | "preserve-breaks" => W::PreLine,
                _ => return None,
            }
        }
        TextWrap => {
            use super::style::WhiteSpace as W;
            s.balance = k == "balance";
            s.white_space = match (k, s.white_space) {
                ("nowrap", W::PreWrap) => W::Pre,
                ("nowrap", W::Normal) => W::Nowrap,
                ("wrap" | "balance" | "pretty" | "stable" | "auto", W::Nowrap) => W::Normal,
                ("nowrap" | "wrap" | "balance" | "pretty" | "stable" | "auto", w) => w,
                _ => return None,
            }
        }
        TextTransform => {
            use super::style::TextTransform as T;
            s.text_transform = match k {
                "none" => T::None,
                "uppercase" => T::Uppercase,
                "lowercase" => T::Lowercase,
                "capitalize" => T::Capitalize,
                _ => return None,
            }
        }
        TextIndent => s.text_indent = parse_lp(toks().next()?, ctx)?,
        LetterSpacing => s.letter_spacing = if k == "normal" { 0.0 } else { lp()?.resolve(s.font_size) },
        WordSpacing => s.word_spacing = if k == "normal" { 0.0 } else { lp()?.resolve(s.font_size) },
        OverflowWrap => s.overflow_wrap = match k { "normal" => 0, "break-word" => 1, "anywhere" => 2, _ => return None },
        WordBreak => match k {
            "normal" | "keep-all" | "auto-phrase" => s.break_all = false,
            "break-all" => s.break_all = true,
            "break-word" => s.overflow_wrap = 2,
            _ => return None,
        },
        TextOverflow => s.ellipsis = match words(v).last().map(|w| keyword(w, &mut [0; 40]) == "clip") { Some(clip) => !clip, None => return None },
        LineClamp => s.line_clamp = if matches!(k, "none" | "auto") { 0 } else { nr().filter(|n| *n >= 1.0)? as u32 },
        MarginTop | MarginRight | MarginBottom | MarginLeft => {
            let i = side(MarginTop);
            s.margin[i] = if k == "auto" { Size::Auto } else { Size::Lp(lp()?) };
            if i % 2 == 0 {
                s.soft[i / 2] = matches!(v, [Cv::Tok(Tok::Dimension(_, u))] if u == "qem");
            }
        }
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => {
            s.padding[side(PaddingTop)] = lp().filter(|l| l.px >= 0.0 && l.pct >= 0.0 || matches!(single(v), Some(Cv::Func(..))))?;
        }
        BorderTopWidth | BorderRightWidth | BorderBottomWidth | BorderLeftWidth | OutlineWidth => {
            let w = match k {
                "thin" => 1.0,
                "medium" => 3.0,
                "thick" => 5.0,
                _ => len().filter(|w| *w >= 0.0)?,
            };
            // Bordi sottili ma non nulli: almeno un pixel; gli altri interi (come fanno i browser).
            let w = if w > 0.0 && w < 1.0 { 1.0 } else { w as u32 as f32 };
            if prop == OutlineWidth { s.outline.0 = w } else { s.border_width[side(BorderTopWidth)] = w }
        }
        BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle | OutlineStyle => {
            let b = match k {
                "none" | "hidden" => BorderStyle::None,
                "solid" | "auto" => BorderStyle::Solid,
                "dashed" => BorderStyle::Dashed,
                "dotted" => BorderStyle::Dotted,
                "double" => BorderStyle::Double,
                "groove" => BorderStyle::Groove,
                "ridge" => BorderStyle::Ridge,
                "inset" => BorderStyle::Inset,
                "outset" => BorderStyle::Outset,
                "-hk-control" => BorderStyle::Control,
                _ => return None,
            };
            if prop == OutlineStyle { s.outline_style = b } else { s.border_style[side(BorderTopStyle)] = b }
        }
        BorderTopColor | BorderRightColor | BorderBottomColor | BorderLeftColor => s.border_color[side(BorderTopColor)] = parse_color(v, s.color)?,
        RadiusTl | RadiusTr | RadiusBr | RadiusBl => {
            let one = |c: &Cv| parse_lp(c, ctx).filter(|l| l.px >= 0.0 && l.pct >= 0.0);
            let mut t = toks();
            let x = one(t.next()?)?;
            s.radius[side(RadiusTl)] = (x, t.next().map_or(Some(x), one)?);
        }
        OutlineOffset => s.outline.1 = len()?,
        OutlineColor => s.outline.2 = if matches!(k, "invert" | "auto") { s.color } else { parse_color(v, s.color)? },
        Width => s.width = size()?,
        Height => s.height = size()?,
        MinWidth => s.min_width = size()?,
        MaxWidth => s.max_width = size()?,
        MinHeight => s.min_height = size()?,
        MaxHeight => s.max_height = size()?,
        AspectRatio => {
            let n: Vec<f32> = toks().filter_map(|c| parse_num(c, ctx)).collect();
            s.aspect = match n.as_slice() {
                [] if k == "auto" => None,
                [a] if *a > 0.0 => Some(*a),
                [a, b] if *a > 0.0 && *b > 0.0 => Some(a / b),
                [_, _] => None,
                _ => return None,
            }
        }
        BoxSizing => s.border_box = match k { "border-box" => true, "content-box" => false, _ => return None },
        FlexDirection => {
            use super::style::FlexDirection as F;
            s.flex_direction = match k {
                "row" => F::Row,
                "row-reverse" => F::RowReverse,
                "column" => F::Column,
                "column-reverse" => F::ColumnReverse,
                _ => return None,
            }
        }
        FlexWrap => (s.flex_wrap, s.wrap_reverse) = match k { "nowrap" => (false, false), "wrap" => (true, false), "wrap-reverse" => (true, true), _ => return None },
        JustifyContent | AlignContent => {
            let last = words(v).last().copied()?;
            let j = match keyword(last, &mut [0; 40]) {
                "normal" | "stretch" => Justify::Stretch,
                "flex-start" | "start" | "left" | "baseline" => Justify::Start,
                "flex-end" | "end" | "right" => Justify::End,
                "center" => Justify::Center,
                "space-between" => Justify::SpaceBetween,
                "space-around" => Justify::SpaceAround,
                "space-evenly" => Justify::SpaceEvenly,
                _ => return None,
            };
            if prop == JustifyContent { s.justify_content = j } else { s.align_content = j }
        }
        AlignItems | AlignSelf | JustifyItems | JustifySelf => {
            let last = words(v).last().copied()?;
            let a = match keyword(last, &mut [0; 40]) {
                "stretch" | "normal" | "legacy" => Some(Align::Stretch),
                "flex-start" | "start" | "self-start" | "left" => Some(Align::Start),
                "flex-end" | "end" | "self-end" | "right" => Some(Align::End),
                "center" | "anchor-center" => Some(Align::Center),
                "baseline" => Some(Align::Baseline),
                "auto" if matches!(prop, AlignSelf | JustifySelf) => None,
                _ => return None,
            };
            match prop {
                AlignItems => s.align_items = a?,
                JustifyItems => s.justify_items = a?,
                AlignSelf => s.align_self = a,
                _ => s.justify_self = a,
            }
        }
        FlexGrow => s.flex_grow = nr().filter(|n| *n >= 0.0)?,
        FlexShrink => s.flex_shrink = nr().filter(|n| *n >= 0.0)?,
        FlexBasis => s.flex_basis = if k == "content" { Size::Max } else { size()? },
        RowGap | ColumnGap => {
            let g = if k == "normal" { Lp::ZERO } else { lp()? };
            if prop == RowGap { s.row_gap = g } else { s.column_gap = g }
        }
        Order => s.order = nr()? as i32,
        GridTemplateColumns => s.grid.cols = parse_tracks(v, ctx)?,
        GridTemplateRows => s.grid.rows = parse_tracks(v, ctx)?,
        GridTemplateAreas => s.grid.areas = parse_areas(v)?,
        GridAutoColumns => s.grid.auto_cols = parse_auto_tracks(v, ctx)?,
        GridAutoRows => s.grid.auto_rows = parse_auto_tracks(v, ctx)?,
        GridAutoFlow => {
            (s.grid.flow_column, s.grid.dense) = (has("column"), has("dense"));
        }
        GridColumnStart | GridColumnEnd | GridRowStart | GridRowEnd => s.grid_item[side(GridColumnStart)] = parse_line(v)?,
        ColumnCount => s.columns.0 = if k == "auto" { 0 } else { nr().filter(|n| *n >= 1.0)? as u32 },
        ColumnWidth => s.columns.1 = if k == "auto" { 0.0 } else { len()?.max(1.0) },
        BorderCollapse => s.border_collapse = match k { "collapse" => true, "separate" => false, _ => return None },
        BorderSpacing => {
            let mut t = toks().map(|c| parse_lp(c, ctx).map(|l| l.px.max(0.0)));
            let h = t.next()??;
            s.table_spacing = (h, t.next().unwrap_or(Some(h))?);
        }
        TableLayout => s.table_fixed = match k { "fixed" => true, "auto" => false, _ => return None },
        CaptionSide => s.caption_bottom = match k { "bottom" | "block-end" => true, "top" | "block-start" => false, _ => return None },
        ListStyleType => {
            s.list_style = match single(v)? {
                Cv::Tok(Tok::Str(t)) => ListStyle::Mark(t.as_str().into()),
                _ if k.is_empty() => return None,
                _ => ListStyle::named(k),
            }
        }
        ListStylePosition => s.list_inside = match k { "inside" => true, "outside" => false, _ => return None },
        ListStyleImage => s.list_image = if k == "none" { None } else { Some(Rc::new(picture(single(v)?, ctx, s.color)?)) },
        Top | Right | Bottom | Left => {
            let z = if k == "auto" { Size::Auto } else { Size::Lp(lp()?) };
            match prop { Top => s.top = z, Right => s.right = z, Bottom => s.bottom = z, _ => s.left = z }
        }
        ZIndex => s.z_index = if k == "auto" { None } else { Some(nr()? as i32) },
        OverflowX | OverflowY => {
            s.overflow[side(OverflowX)] = match k {
                "visible" => 0,
                "hidden" | "clip" => 1,
                "auto" | "overlay" => 2,
                "scroll" => 3,
                _ => return None,
            }
        }
        Opacity => s.opacity = frac(single(v)?)?.clamp(0.0, 1.0),
        Translate => {
            s.moved = if k == "none" { None } else {
                let mut t = toks().map(|c| parse_lp(c, ctx));
                Some(Turn::Move(t.next()??, t.next().unwrap_or(Some(Lp::ZERO))?))
            }
        }
        Rotate => {
            s.spun = if k == "none" { None } else {
                // prima o dopo l'angolo, l'asse: una lettera o tre numeri
                let n: Vec<f32> = toks().filter_map(|c| parse_num(c, ctx)).collect();
                let a = toks().filter(|c| !matches!(c, Cv::Tok(Tok::Number(..)))).find_map(angle).or_else(|| angle(single(v)?))?;
                Some(if n.len() == 3 { spin(&n, a) } else { Turn::Spin(if has("x") { 0 } else if has("y") { 1 } else { 2 }, a) })
            }
        }
        Scale => {
            s.sized = if k == "none" { None } else {
                let n: Vec<f32> = toks().map(frac).collect::<Option<_>>()?;
                Some(Turn::Size(*n.first()?, *n.get(1).unwrap_or(&n[0])))
            }
        }
        Transform => {
            let mut out = Vec::new();
            for c in toks().filter(|_| k != "none") {
                let Cv::Func(f, a) = c else { return None };
                let args: Vec<&Cv> = a.iter().filter(|c| !matches!(c, Cv::Tok(Tok::Ws | Tok::Comma))).collect();
                let l = |i: usize| args.get(i).and_then(|c| parse_lp(c, ctx));
                let n = |i: usize| args.get(i).and_then(|c| frac(c));
                let ang = |i: usize| args.get(i).and_then(|c| angle(c));
                let nums = || (0..args.len()).map(n).collect::<Option<Vec<f32>>>();
                out.push(match f.as_str() {
                    "translate" | "translate3d" => Turn::Move(l(0)?, l(1).unwrap_or(Lp::ZERO)),
                    "translatex" => Turn::Move(l(0)?, Lp::ZERO),
                    "translatey" => Turn::Move(Lp::ZERO, l(0)?),
                    // di fronte la profondità non si vede
                    "translatez" | "perspective" | "scalez" => Turn::Move(Lp::ZERO, Lp::ZERO),
                    "rotate" | "rotatez" => Turn::Spin(2, ang(0)?),
                    "rotatex" => Turn::Spin(0, ang(0)?),
                    "rotatey" => Turn::Spin(1, ang(0)?),
                    "rotate3d" => spin(&[n(0)?, n(1)?, n(2)?], ang(3)?),
                    "scale" | "scale3d" => Turn::Size(n(0)?, n(1).or(n(0))?),
                    "scalex" => Turn::Size(n(0)?, 1.0),
                    "scaley" => Turn::Size(1.0, n(0)?),
                    "skew" => Turn::Skew(ang(0)?, ang(1).unwrap_or(0.0)),
                    "skewx" => Turn::Skew(ang(0)?, 0.0),
                    "skewy" => Turn::Skew(0.0, ang(0)?),
                    "matrix" => Turn::Matrix(nums()?.try_into().ok()?),
                    "matrix3d" => {
                        let m: [f32; 16] = nums()?.try_into().ok()?;
                        Turn::Matrix([m[0], m[1], m[4], m[5], m[12], m[13]])
                    }
                    _ => return None,
                });
            }
            s.turns = out.into();
        }
        TransformStyle => s.preserve = match k { "preserve-3d" => true, "flat" => false, _ => return None },
        TransformBox => s.svg.fill_box = matches!(k, "fill-box" | "content-box"),
        TransformOrigin => s.origin = parse_pos(&toks().take(2).collect::<Vec<_>>(), ctx),
        BackfaceVisibility => s.backface = match k { "hidden" => true, "visible" => false, _ => return None },
        Filter => {
            let mut f = super::style::Filter::NONE;
            s.filter_url = None;
            for c in toks().filter(|_| k != "none") {
                if let Some(u) = url_of(c) {
                    s.filter_url = Some(u);
                    continue;
                }
                let Cv::Func(name, a) = c else { return None };
                let x = a.iter().find_map(|c| frac(c).or_else(|| parse_lp(c, ctx).map(|l| l.px)));
                match name.as_str() {
                    "blur" => f.blur = x.unwrap_or(0.0).max(0.0),
                    "grayscale" => f.gray = x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "sepia" => f.sepia = x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "invert" => f.invert = x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "brightness" => f.bright = x.unwrap_or(1.0).max(0.0),
                    "contrast" => f.contrast = x.unwrap_or(1.0).max(0.0),
                    "saturate" => f.saturate = x.unwrap_or(1.0).max(0.0),
                    "opacity" => f.fade *= x.unwrap_or(1.0).clamp(0.0, 1.0),
                    "hue-rotate" => f.hue = a.iter().find_map(angle).unwrap_or(0.0),
                    "drop-shadow" => f.shadow = parse_shadows(a, ctx, s.color)?.first().copied(),
                    _ => return None,
                }
            }
            s.filter = (k != "none").then_some(f);
        }
        BoxShadow => s.shadows = if k == "none" { Vec::new() } else { parse_shadows(v, ctx, s.color)? },
        ImageRendering => s.rendering = ["auto", "-webkit-optimize-contrast", "crisp-edges", "pixelated"].iter().position(|w| *w == k)? as u8,
        ObjectFit => s.object_fit = match k { "fill" => 0, "contain" => 1, "cover" => 2, "none" => 3, "scale-down" => 4, _ => return None },
        AnimationName | TransitionProperty => {
            let l = layers(v, |l| match single(l)? {
                // ogni movimento ne tiene una copia
                Cv::Tok(Tok::Ident(n) | Tok::Str(n)) if n.len() > super::play::LONG => Some(String::new()),
                Cv::Tok(Tok::Ident(n)) if prop == AnimationName || n.starts_with("--") => Some(n.clone()),
                Cv::Tok(Tok::Ident(n)) => Some(n.to_ascii_lowercase()),
                Cv::Tok(Tok::Str(n)) if prop == AnimationName => Some(n.clone()),
                _ => None,
            })?;
            if prop == AnimationName { s.anim.names = if k == "none" { Vec::new() } else { l } } else { s.trans.names = l }
        }
        AnimationDuration | AnimationDelay | TransitionDuration | TransitionDelay => {
            let l = layers(v, |l| if prop == AnimationDuration && is_word(l, &["auto"]) { Some(0.0) } else { millis(single(l)?) })?;
            if matches!(prop, AnimationDuration | TransitionDuration) && l.iter().any(|t| *t < 0.0) {
                return None;
            }
            *match prop { AnimationDuration => &mut s.anim.dur, AnimationDelay => &mut s.anim.delay, TransitionDuration => &mut s.trans.dur, _ => &mut s.trans.delay } = l;
        }
        AnimationTiming => s.anim.ease = layers(v, |l| Ease::parse(single(l)?))?,
        TransitionTiming => s.trans.ease = layers(v, |l| Ease::parse(single(l)?))?,
        AnimationCount => s.anim.iter = layers(v, |l| if is_word(l, &["infinite"]) { Some(f32::INFINITY) } else { parse_num(single(l)?, ctx).filter(|n| *n >= 0.0) })?,
        AnimationDirection => s.anim.dir = layers(v, |l| DIRECTIONS.iter().position(|w| is_word(l, &[w])).map(|i| i as u8))?,
        AnimationFill => s.anim.fill = layers(v, |l| FILLS.iter().position(|w| is_word(l, &[w])).map(|i| i as u8))?,
        AnimationPlay => s.anim.flag = layers(v, |l| is_word(l, &["running", "paused"]).then(|| is_word(l, &["paused"])))?,
        TransitionBehavior => s.trans.flag = layers(v, |l| is_word(l, &["normal", "allow-discrete"]).then(|| is_word(l, &["allow-discrete"])))?,
        Fill | Stroke => {
            let c = match toks().next().and_then(url_of) {
                _ if k == "none" => SvgPaint::None,
                _ if k == "currentcolor" => SvgPaint::Current,
                _ if matches!(k, "context-fill" | "context-stroke") => SvgPaint::Context(k == "context-stroke"),
                Some(u) => SvgPaint::Url(u, words(v).get(1).and_then(|w| parse_color(w, s.color))),
                None => SvgPaint::Color(parse_color(v, s.color)?),
            };
            if prop == Fill { s.ink.fill = c } else { s.ink.stroke = c }
        }
        FillOpacity | StrokeOpacity | StopOpacity | FloodOpacity => {
            let o = frac(single(v)?)?.clamp(0.0, 1.0);
            match prop { FillOpacity => s.ink.fill_op = o, StrokeOpacity => s.ink.stroke_op = o, StopOpacity => s.svg.stop_op = o, _ => s.svg.flood_op = o }
        }
        FillRule | ClipRule => {
            let even = match k { "evenodd" => true, "nonzero" => false, _ => return None };
            if prop == FillRule { s.ink.even = even } else { s.ink.clip_even = even }
        }
        StrokeWidth => s.ink.width = nr().map(Lp::px).or_else(lp).filter(|l| l.px >= 0.0 && l.pct >= 0.0)?,
        StrokeLinecap => s.ink.cap = match k { "butt" => 0, "round" => 1, "square" => 2, _ => return None },
        StrokeLinejoin => s.ink.join = match k { "miter" | "miter-clip" | "arcs" => 0, "round" => 1, "bevel" => 2, _ => return None },
        StrokeMiterlimit => s.ink.miter = nr().filter(|n| *n >= 1.0)?,
        StrokeDasharray => {
            let l = v.iter().filter(|c| !matches!(c, Cv::Tok(Tok::Ws | Tok::Comma)));
            s.ink.dash = if k == "none" { Vec::new() } else { l.map(|c| parse_num(c, ctx).map(Lp::px).or_else(|| parse_lp(c, ctx))).collect::<Option<_>>()? };
        }
        StrokeDashoffset => s.ink.dash_at = nr().map(Lp::px).or_else(lp)?,
        TextAnchor => s.ink.anchor = match k { "start" => 0, "middle" => 1, "end" => 2, _ => return None },
        PaintOrder => s.ink.stroke_first = matches!(toks().next()?, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("stroke")),
        MarkerStart | MarkerMid | MarkerEnd => {
            let i = match prop { MarkerStart => 0, MarkerMid => 1, _ => 2 };
            s.ink.markers[i] = toks().next().and_then(url_of).map(Rc::from);
        }
        MaskType => s.svg.mask_alpha = k == "alpha",
        StopColor => s.svg.stop = parse_color(v, s.color)?,
        FloodColor => s.svg.flood = parse_color(v, s.color)?,
        VectorEffect => s.svg.fixed_stroke = k == "non-scaling-stroke",
        DominantBaseline => {
            s.svg.baseline = match k {
                "middle" => 1,
                "central" => 2,
                "hanging" => 3,
                "text-before-edge" | "text-top" => 4,
                "text-after-edge" | "text-bottom" | "ideographic" => 5,
                _ => 0,
            }
        }
        PointerEvents => s.pointer_none = k == "none",
        ScrollbarWidth => s.bar_none = k == "none",
        Cursor => {
            s.cursor = match words(v.rsplit(|c| *c == Cv::Tok(Tok::Comma)).next()?).last().map_or("", |w| if is_word(w, &["pointer"]) { "pointer" } else if is_word(w, &["text", "vertical-text"]) { "text" } else if is_word(w, &["default", "context-menu"]) { "default" } else if is_word(w, &["move", "grab", "grabbing", "all-scroll"]) { "move" } else if is_word(w, &["not-allowed", "no-drop"]) { "no" } else { "" }) {
                "pointer" => 1,
                "text" => 2,
                "default" => 3,
                "move" => 4,
                "no" => 5,
                _ => 0,
            }
        }
        CaretColor => s.caret = if k == "auto" { None } else { Some(parse_color(v, s.color)?) },
        AccentColor => s.accent = if k == "auto" { None } else { Some(parse_color(v, s.color)?) },
        UserSelect => s.no_select = k == "none",
        Appearance => (s.no_appearance, s.tick) = (k == "none", k == "-hk-tick"),
        Isolation => s.isolate |= k == "isolate",
        WillChange => s.isolate |= ["transform", "opacity", "filter", "scale", "rotate", "translate"].iter().any(|w| has(w)),
        MixBlend => {
            s.blend = BLENDS.iter().position(|b| *b == k)? as u8;
            s.isolate |= s.blend != 0;
        }
        Contain => {
            let strong = has("strict") || has("content");
            s.isolate |= strong || has("paint") || has("layout");
            s.flow_root |= strong || has("paint") || has("layout");
        }
        ContentVisibility => s.skips = ["visible", "auto", "hidden"].iter().position(|w| *w == k)? as u8,
        ContainerType => {
            s.container = match k { "normal" => 0, "inline-size" => 1, "size" => 2, _ => return None };
            s.flow_root |= s.container > 0;
        }
        ContainerName => s.container_name = toks().filter_map(|c| match c { Cv::Tok(Tok::Ident(n)) if n != "none" => Some(n.clone()), _ => None }).collect(),
        Clip => {
            // `rect(0 0 0 0)`, `rect(1px,1px,1px,1px)`: niente da vedere.
            s.clip_all = matches!(single(v)?, Cv::Func(f, a) if f == "rect" && {
                let n: Vec<f32> = a.iter().filter_map(|c| parse_lp(c, ctx)).map(|l| l.px).collect();
                n.len() == 4 && (n[2] <= n[0] || n[1] <= n[3])
            });
        }
        ClipPath => {
            s.clip_path = if k == "none" { None } else { Some(Rc::new(toks().find_map(|c| clip_shape(c, ctx))?)) };
        }
        Content => s.content = if matches!(k, "none" | "normal") { None } else { Some(Rc::new(v.to_vec())) },
        CounterReset | CounterIncrement | CounterSet => {
            let i = side(CounterReset);
            let mut l: Vec<(String, i32)> = Vec::new();
            for c in toks().filter(|_| k != "none") {
                match c {
                    Cv::Tok(Tok::Ident(n)) => l.push((n.clone(), (i == 1) as i32)),
                    c => l.last_mut()?.1 = parse_num(c, ctx)? as i32,
                }
            }
            s.counters[i] = (!l.is_empty()).then(|| Rc::new(l));
        }
        Custom | Short | All => return None,
    }
    Some(())
}

/// Forma di `clip-path`.
fn clip_shape(c: &Cv, ctx: &UnitCtx) -> Option<ClipShape> {
    if let Some(u) = url_of(c) {
        return Some(ClipShape::Url(u));
    }
    let Cv::Func(f, a) = c else { return None };
    let half = Lp::pct(50.0);
    let args: Vec<&Cv> = a.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let word = |c: &Cv, w: &str| matches!(c, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case(w));
    let parts = split_commas(a);
    let even = parts.first().is_some_and(|p| is_word(p, &["evenodd"]));
    let skip = (even || parts.first().is_some_and(|p| is_word(p, &["nonzero"]))) as usize;
    Some(match f.as_str() {
        "inset" | "rect" | "xywh" => {
            let cut = args.iter().position(|c| word(c, "round")).unwrap_or(args.len());
            let four = |l: &[Lp]| Some([*l.first()?, *l.get(1).unwrap_or(&l[0]), *l.get(2).unwrap_or(&l[0]), *l.get(3).unwrap_or(l.get(1).unwrap_or(&l[0]))]);
            let lens = |l: &[&Cv]| l.iter().map(|c| if word(c, "auto") { Some(Lp::ZERO) } else { parse_lp(c, ctx) }).collect::<Option<Vec<_>>>();
            let e = four(&lens(&args[..cut])?)?;
            let r = lens(args.get(cut + 1..).unwrap_or(&[])).and_then(|l| four(&l)).unwrap_or([Lp::ZERO; 4]);
            let far = |a: Lp, b: Lp| Lp::new(-a.px - b.px, 100.0 - a.pct - b.pct);
            let e = match f.as_str() {
                "inset" => e,
                // Distanze dall'angolo in alto a sinistra, oppure posizione e misura.
                "rect" => [e[0], far(e[1], Lp::ZERO), far(e[2], Lp::ZERO), e[3]],
                _ => [e[1], far(e[0], e[2]), far(e[1], e[3]), e[0]],
            };
            ClipShape::Inset(e, r.map(|r| (r, r)))
        }
        "circle" | "ellipse" => {
            let at = args.iter().position(|c| word(c, "at"));
            let r: Vec<Result<Lp, u8>> = args[..at.unwrap_or(args.len())].iter().map(|c| parse_lp(c, ctx).ok_or(word(c, "farthest-side") as u8)).collect();
            let a = r.first().copied().unwrap_or(Err(0));
            let pos = at.map_or((half, half), |i| parse_pos(&args[i + 1..], ctx));
            ClipShape::Ellipse([a, r.get(1).copied().unwrap_or(a)], f == "circle", pos)
        }
        "polygon" => {
            let point = |p: &&[Cv]| {
                let l: Vec<Lp> = p.iter().filter_map(|c| parse_lp(c, ctx)).collect();
                Some((*l.first()?, *l.get(1)?))
            };
            ClipShape::Polygon(even, parts[skip..].iter().map(point).collect::<Option<_>>()?)
        }
        "path" => ClipShape::Path(even, args.iter().find_map(|c| if let Cv::Tok(Tok::Str(s)) = c { Some(s.clone()) } else { None })?),
        _ => return None,
    })
}

/// Un conto fra tempi?
fn timed(v: &[Cv]) -> bool {
    v.iter().any(|c| match c {
        Cv::Tok(Tok::Dimension(_, u)) => matches!(u.as_str(), "s" | "ms"),
        Cv::Func(_, a) | Cv::Block(_, a) => timed(a),
        _ => false,
    })
}

/// Durata in millisecondi.
fn millis(c: &Cv) -> Option<f32> {
    match c {
        Cv::Tok(Tok::Dimension(n, u)) if u.eq_ignore_ascii_case("s") => Some(n * 1000.0),
        Cv::Tok(Tok::Dimension(n, u)) if u.eq_ignore_ascii_case("ms") => Some(*n),
        Cv::Func(f, a) if f != "var" && timed(a) => parse_num(c, &PROBE),
        _ => None,
    }
}
