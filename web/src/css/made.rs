//! Nodi che stanno nel documento solo mentre lo si impagina: le caselle di `::before` e `::after`, la lettera di
//! `::first-letter`, e quello che si vede al posto di un'immagine che manca.

use super::cascade::Styles;
use super::style::*;
use super::values::{Color, Lp};
use crate::dom::{Document, Element, Namespace, NodeData, NodeId, QuirksMode};
use crate::html::tokenizer::Attribute;
use crate::js::uni;
use crate::mem::Limit;
use alloc::collections::BTreeSet;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::OnceCell;

/// Un nodo aggiunto, il suo elemento, e che cos'è: 0 `::before`, 1 `::after`, 2 il resto.
pub type Made = (NodeId, NodeId, u8);

/// Com'era quello che si cambia solo per impaginare.
pub enum Was {
    Look(Rc<ComputedStyle>),
    Text(String),
}

/// Il segno di un'immagine che manca, fra le immagini della pagina: una foto strappata.
pub const LOST: &str = "about:broken";
pub const SIGN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" stroke="#7c8798"><path d="M1.5 9V1.5h13V8l-3 2.5-3-3L5 11z" fill="#d6e5f7"/><circle cx="5" cy="5" r="1.2" fill="#f2b632" stroke="none"/><path d="M1.5 12v2.5h13V11l-3 2.5-3-3L5 14z" fill="#8cc48a"/></svg>"##;

/// Un elemento aggiunto alla pagina.
pub(super) fn made(name: &str, kind: &str, src: Option<&str>) -> NodeData {
    let attr = |name: &str, value: &str| Attribute { name: name.into(), value: value.into() };
    let attrs = [attr("data-hk-pseudo", kind)].into_iter().chain(src.map(|s| attr("src", s))).collect();
    NodeData::Element(Element { name: name.into(), ns: Namespace::Html, attrs, template_contents: None })
}

/// Elementi che non mostrano i loro figli.
fn solid(name: &str) -> bool {
    matches!(name, "img" | "input" | "select" | "textarea" | "button" | "video" | "canvas" | "iframe" | "object" | "embed" | "svg" | "br" | "wbr")
}

impl Styles {
    /// Mette un nodo in fondo a `up`, o prima di `next`.
    pub(super) fn add(&mut self, doc: &mut Document, up: NodeId, next: Option<NodeId>, data: NodeData, style: Option<Rc<ComputedStyle>>) -> NodeId {
        let n = doc.create(data);
        match next {
            Some(k) => doc.insert_before(up, n, k),
            None => doc.append(up, n),
        }
        self.styles.resize(doc.nodes.len(), None);
        self.styles[n] = style;
        n
    }
    /// Al posto di ogni immagine persa: il segno e il testo alternativo, che va a capo come l'altro testo; se testo non
    /// ce n'è e la misura si sa, un riquadro vuoto. Senza né testo né indirizzo, niente.
    pub fn stand_in(&mut self, doc: &mut Document, lost: &BTreeSet<NodeId>, lim: Limit) {
        for &n in lost {
            let (Some(s), Some(e)) = (self.styles.get(n).cloned().flatten(), doc.element(n)) else { continue };
            let alt = e.attr("alt").or_else(|| e.attr("title"));
            let text = alt.unwrap_or("");
            self.short |= !lim.room(text.len() + self.styles.len() * 16 + 4 * size_of::<ComputedStyle>());
            if self.short {
                return;
            }
            let src = crate::img_src(e).is_some_and(|u| !u.trim().is_empty());
            let sized = s.width != Size::Auto && s.height != Size::Auto;
            let boxed = sized && (text.is_empty() || doc.quirks == QuirksMode::Quirks);
            // un riquadro più piccolo del segno rimane vuoto
            let big = ![s.width, s.height].iter().any(|z| matches!(z, Size::Lp(l) if l.pct == 0.0 && l.px < 18.0));
            let sign = if boxed { src && big } else { !text.is_empty() || (src && alt.is_none()) };
            let text = (!text.is_empty()).then(|| NodeData::Text(text.into()));
            let mut own = (*s).clone();
            (own.stand, own.flow_root) = (true, true);
            if s.display == Display::Inline {
                own.display = Display::InlineBlock;
                if !boxed {
                    (own.width, own.height, own.aspect) = (Size::Auto, Size::Auto, None);
                }
            }
            if sized && !boxed && s.display != Display::Inline {
                own.overflow = [1, 1];
            }
            let kid = ComputedStyle { display: Display::Block, ..ComputedStyle::inherit_from(&self.plain, &s) };
            self.styles[n] = Some(Rc::new(own));
            self.was.push((n, Was::Look(s)));
            let mut up = n;
            if boxed && big {
                let (all, one) = (Size::Lp(Lp::new(0.0, 100.0)), Lp::px(1.0));
                let look = ComputedStyle {
                    display: Display::InlineBlock, overflow: [1, 1], width: all, height: all, border_box: true, padding: [one; 4],
                    border_width: [1.0; 4], border_style: [BorderStyle::Solid; 4], border_color: [Color::rgb(192, 192, 192); 4], ..kid.clone()
                };
                up = self.add(doc, n, None, made("span", "lost", None), Some(Rc::new(look)));
                self.made.push((up, n, 2));
            }
            for (data, look) in [(sign.then(|| made("img", "lost", Some(LOST))), Some(Rc::new(ComputedStyle { float: true, ..kid }))), (text, None)] {
                if let Some(d) = data {
                    let k = self.add(doc, up, None, d, look);
                    self.made.extend((up == n).then_some((k, n, 2)));
                }
            }
        }
    }
}

/// La punteggiatura che sta con la prima lettera; `more` = quella fuori dall'ASCII, letta al primo bisogno.
fn mark(c: char, more: &OnceCell<Vec<(u32, u32)>>) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation() && !"$+<=>^`|~-_".contains(c);
    }
    let all = || ["gc=Ps", "gc=Pe", "gc=Pi", "gc=Pf", "gc=Po"].iter().filter_map(|k| uni::property(k)).flatten().collect();
    !c.is_alphanumeric() && more.get_or_init(all).iter().any(|r| (r.0..=r.1).contains(&(c as u32)))
}

/// Quanti byte di `t` prende la prima lettera: spazi, punteggiatura, un carattere coi suoi segni, altra punteggiatura.
/// Zero se uno spazio viene prima della lettera.
fn initial(t: &str, more: &OnceCell<Vec<(u32, u32)>>) -> usize {
    let space = |c: char| c.is_ascii_whitespace() || c == '\u{a0}';
    let rest = t.trim_start_matches(space).trim_start_matches(|c| mark(c, more));
    match rest.chars().next() {
        Some(c) if space(c) => 0,
        c => {
            let rest = &rest[c.map_or(0, char::len_utf8)..];
            let rest = rest.trim_start_matches(|c| uni::combining(c) > 0 || matches!(c, '\u{200d}' | '\u{20e3}' | '\u{fe00}'..='\u{fe0f}'));
            t.len() - rest.trim_start_matches(|c| mark(c, more)).len()
        }
    }
}

/// Il testo che comincia la prima riga di un blocco, se non viene prima un'immagine o un controllo.
fn first(doc: &Document, st: &Styles, n: NodeId) -> Option<NodeId> {
    let mut path = alloc::vec![(n, 0)];
    while let Some((up, i)) = path.last_mut() {
        let Some(&k) = doc.children(*up).get(*i) else {
            path.pop();
            continue;
        };
        *i += 1;
        if !doc.toil(1) {
            return None;
        }
        match &doc.node(k).data {
            NodeData::Text(t) if !t.trim().is_empty() => return Some(k),
            NodeData::Element(e) => {
                let Some(s) = st.get(k).filter(|s| s.display != Display::None && !s.float && !matches!(s.position, Position::Absolute | Position::Fixed)) else { continue };
                // la lettera di un blocco di dentro è sua
                if solid(&e.name) || e.attr("data-hk-pseudo") == Some("letter") || matches!(s.display, Display::InlineBlock | Display::InlineFlex | Display::InlineTable) {
                    return None;
                }
                if s.display != Display::Flex {
                    path.push((k, 0));
                }
            }
            _ => {}
        }
    }
    None
}

impl Styles {
    /// `::first-letter`: la lettera esce dal suo testo e sta in una casella sua. `look`: lo stile, dato quello intorno.
    pub(super) fn letter(&mut self, doc: &mut Document, n: NodeId, more: &OnceCell<Vec<(u32, u32)>>, lim: Limit, look: impl FnOnce(&Rc<ComputedStyle>) -> Rc<ComputedStyle>) {
        let Some(t) = first(doc, self, n) else { return };
        let (Some(up), NodeData::Text(text)) = (doc.parent(t), &doc.node(t).data) else { return };
        let Some(around) = self.styles[up].clone() else { return };
        let at = initial(text, more);
        self.short |= !lim.room(text.len() + self.styles.len() * 16 + size_of::<ComputedStyle>()) || !doc.toil(text.len() / 64);
        if at == 0 || self.short {
            return;
        }
        let (head, rest) = (String::from(&text[..at]), String::from(&text[at..]));
        let mut s = look(&around);
        let display = if s.float { Display::Block } else { Display::Inline };
        if s.display != display || s.position != Position::Static {
            s = Rc::new(ComputedStyle { display, position: Position::Static, ..(*s).clone() });
        }
        if let NodeData::Text(old) = core::mem::replace(&mut doc.nodes[t].data, NodeData::Text(rest)) {
            self.was.push((t, Was::Text(old)));
        }
        let b = self.add(doc, up, Some(t), made("span", "letter", None), Some(s));
        self.add(doc, b, None, NodeData::Text(head), None);
        self.made.push((b, up, 2));
    }
}
