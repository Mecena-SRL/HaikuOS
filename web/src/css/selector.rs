//! Selettori (Selectors Level 3 e parte del Level 4) con specificità e corrispondenza sul DOM.
//!
//! Supportati: tipo, `*`, `#id`, `.classe`, attributi (`=`, `~=`, `|=`, `^=`, `$=`, `*=`, flag `i`),
//! combinatori discendente, `>`, `+`, `~`, pseudo-classi strutturali (`:root`, `:empty`,
//! `:first-child`, `:last-child`, `:only-child`, `:nth-child(An+B)`, `:nth-last-child`,
//! `:*-of-type`), `:not()`, `:is()`, `:where()`, `:link`/`:any-link`, e gli stati
//! `:hover`/`:focus`/`:active`/`:visited`/`:checked`/`:disabled` (dallo stato dato al matcher).
//! Pseudo-elementi (`::before`, `::after`, `::first-line`...): riconosciuti ma non generano
//! contenuto, quindi la regola viene scartata. `:has()` supporta selettori relativi (`> a`, `+ p`, `~ p`, `a b`).

use super::syntax::{tokenize, Cv, Tok};
use crate::dom::{Document, Element, NodeData, NodeId};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq)]
pub enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Simple {
    Type(String),
    Universal,
    Id(String),
    Class(String),
    Attr { name: String, op: AttrOp, value: String, ci: bool },
    Root,
    Empty,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    NthOfType(i32, i32),
    NthLastOfType(i32, i32),
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    /// Come `:is()` ma con specificità zero.
    Where(Vec<Selector>),
    /// `:has()`: selettori relativi (combinatore iniziale, `Descendant` se omesso).
    Has(Vec<(Combinator, Selector)>),
    Link,
    State(State),
    /// Pseudo-classe sconosciuta: non corrisponde mai.
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Hover,
    Focus,
    Active,
    Visited,
    Checked,
    Disabled,
    Enabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    SubsequentSibling,
}

/// Selettore complesso: composti da destra a sinistra. `parts[0]` è il soggetto.
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    pub parts: Vec<(Vec<Simple>, Option<Combinator>)>,
    /// Pseudo-elemento finale (`::before`...), se presente.
    pub pseudo_element: Option<String>,
}

/// Specificità (a, b, c) confrontabile in ordine lessicografico.
pub type Specificity = (u32, u32, u32);

impl Selector {
    pub fn specificity(&self) -> Specificity {
        let mut s = (0, 0, 0);
        for (compound, _) in &self.parts {
            for simple in compound {
                add_spec(&mut s, simple);
            }
        }
        if self.pseudo_element.is_some() {
            s.2 += 1;
        }
        s
    }
}

fn max_spec(list: &[Selector]) -> Specificity {
    list.iter().map(|s| s.specificity()).max().unwrap_or((0, 0, 0))
}

fn add_spec(s: &mut Specificity, simple: &Simple) {
    match simple {
        Simple::Id(_) => s.0 += 1,
        Simple::Type(_) => s.2 += 1,
        Simple::Universal | Simple::Where(_) => {}
        Simple::Has(l) => {
            let m = l.iter().map(|(_, x)| x.specificity()).max().unwrap_or((0, 0, 0));
            s.0 += m.0;
            s.1 += m.1;
            s.2 += m.2;
        }
        Simple::Not(l) | Simple::Is(l) => {
            let m = max_spec(l);
            s.0 += m.0;
            s.1 += m.1;
            s.2 += m.2;
        }
        _ => s.1 += 1,
    }
}

// --- Parsing -----------------------------------------------------------------------------------

/// Lista di selettori separati da virgole. `None` se uno qualsiasi non è valido (regola scartata).
pub fn parse_selector_list(prelude: &[Cv]) -> Option<Vec<Selector>> {
    let mut out = Vec::new();
    for part in prelude.split(|c| *c == Cv::Tok(Tok::Comma)) {
        out.push(parse_complex(part)?);
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub fn parse_selectors(text: &str) -> Option<Vec<Selector>> {
    let toks = tokenize(text);
    let cvs: Vec<Cv> = toks.into_iter().map(Cv::Tok).collect();
    // Le funzioni (`:not(`) vanno raggruppate: si passa dal parser di sintassi.
    let sheet = super::syntax::parse_stylesheet(&alloc::format!("{} {{}}", text));
    match sheet.first() {
        Some(super::syntax::Rule::Style { prelude, .. }) => parse_selector_list(prelude),
        _ => parse_selector_list(&cvs),
    }
}

fn parse_complex(input: &[Cv]) -> Option<Selector> {
    let mut i = 0;
    let skip_ws = |i: &mut usize| {
        while input.get(*i) == Some(&Cv::Tok(Tok::Ws)) {
            *i += 1;
        }
    };
    skip_ws(&mut i);
    // Composti da sinistra a destra con il combinatore che li precede.
    let mut compounds: Vec<(Vec<Simple>, Option<Combinator>)> = Vec::new();
    let mut pending: Option<Combinator> = None;
    let mut pseudo_element = None;
    loop {
        if i >= input.len() {
            break;
        }
        if pseudo_element.is_some() {
            return None; // niente dopo uno pseudo-elemento
        }
        let (compound, pe) = parse_compound(input, &mut i)?;
        if compound.is_empty() && pe.is_none() {
            return None;
        }
        pseudo_element = pe;
        compounds.push((if compound.is_empty() { alloc::vec![Simple::Universal] } else { compound }, pending.take()));
        // Combinatore.
        let had_ws = input.get(i) == Some(&Cv::Tok(Tok::Ws));
        skip_ws(&mut i);
        if i >= input.len() {
            break;
        }
        let comb = match input.get(i) {
            Some(Cv::Tok(Tok::Delim('>'))) => Some(Combinator::Child),
            Some(Cv::Tok(Tok::Delim('+'))) => Some(Combinator::NextSibling),
            Some(Cv::Tok(Tok::Delim('~'))) => Some(Combinator::SubsequentSibling),
            _ => None,
        };
        if let Some(c) = comb {
            i += 1;
            skip_ws(&mut i);
            if i >= input.len() {
                return None;
            }
            pending = Some(c);
        } else if had_ws {
            pending = Some(Combinator::Descendant);
        } else {
            return None;
        }
    }
    if compounds.is_empty() || pending.is_some() {
        return None;
    }
    // Ordine da destra a sinistra: ogni voce porta il combinatore verso la sinistra.
    let mut parts = Vec::new();
    let n = compounds.len();
    for k in (0..n).rev() {
        let comb = if k > 0 { compounds[k].1 } else { None };
        parts.push((compounds[k].0.clone(), comb));
    }
    Some(Selector { parts, pseudo_element })
}

fn parse_compound(input: &[Cv], i: &mut usize) -> Option<(Vec<Simple>, Option<String>)> {
    let mut out = Vec::new();
    let mut first = true;
    loop {
        match input.get(*i) {
            Some(Cv::Tok(Tok::Ident(n))) if first => {
                out.push(Simple::Type(n.to_ascii_lowercase()));
                *i += 1;
            }
            Some(Cv::Tok(Tok::Delim('*'))) if first => {
                out.push(Simple::Universal);
                *i += 1;
            }
            Some(Cv::Tok(Tok::Hash(h, true))) => {
                out.push(Simple::Id(h.clone()));
                *i += 1;
            }
            Some(Cv::Tok(Tok::Delim('.'))) => match input.get(*i + 1) {
                Some(Cv::Tok(Tok::Ident(c))) => {
                    out.push(Simple::Class(c.clone()));
                    *i += 2;
                }
                _ => return None,
            },
            Some(Cv::Block('[', inner)) => {
                out.push(parse_attr(inner)?);
                *i += 1;
            }
            Some(Cv::Tok(Tok::Colon)) => {
                if input.get(*i + 1) == Some(&Cv::Tok(Tok::Colon)) {
                    let Some(Cv::Tok(Tok::Ident(pe))) = input.get(*i + 2) else { return None };
                    *i += 3;
                    return Some((out, Some(pe.to_ascii_lowercase())));
                }
                match input.get(*i + 1) {
                    Some(Cv::Tok(Tok::Ident(p))) => {
                        let p = p.to_ascii_lowercase();
                        // Pseudo-elementi CSS2 con un solo ':'.
                        if matches!(p.as_str(), "before" | "after" | "first-line" | "first-letter") {
                            *i += 2;
                            return Some((out, Some(p)));
                        }
                        out.push(pseudo_class(&p));
                        *i += 2;
                    }
                    Some(Cv::Func(f, args)) => {
                        out.push(pseudo_func(f, args)?);
                        *i += 2;
                    }
                    _ => return None,
                }
            }
            _ => return Some((out, None)),
        }
        first = false;
    }
}

fn pseudo_class(p: &str) -> Simple {
    match p {
        "root" => Simple::Root,
        "empty" => Simple::Empty,
        "first-child" => Simple::FirstChild,
        "last-child" => Simple::LastChild,
        "only-child" => Simple::OnlyChild,
        "first-of-type" => Simple::FirstOfType,
        "last-of-type" => Simple::LastOfType,
        "only-of-type" => Simple::OnlyOfType,
        "link" | "any-link" => Simple::Link,
        "hover" => Simple::State(State::Hover),
        "focus" | "focus-visible" | "focus-within" => Simple::State(State::Focus),
        "active" => Simple::State(State::Active),
        "visited" => Simple::State(State::Visited),
        "checked" => Simple::State(State::Checked),
        "disabled" => Simple::State(State::Disabled),
        "enabled" => Simple::State(State::Enabled),
        _ => Simple::Never,
    }
}

fn pseudo_func(f: &str, args: &[Cv]) -> Option<Simple> {
    match f {
        "not" => Some(Simple::Not(parse_selector_list(args)?)),
        "is" | "matches" | "-webkit-any" => Some(Simple::Is(parse_selector_list(args).unwrap_or_default())),
        "where" => Some(Simple::Where(parse_selector_list(args).unwrap_or_default())),
        "has" => {
            let mut out = Vec::new();
            for part in args.split(|c| *c == Cv::Tok(Tok::Comma)) {
                let mut part = part;
                while part.first() == Some(&Cv::Tok(Tok::Ws)) {
                    part = &part[1..];
                }
                let comb = match part.first() {
                    Some(Cv::Tok(Tok::Delim('>'))) => Combinator::Child,
                    Some(Cv::Tok(Tok::Delim('+'))) => Combinator::NextSibling,
                    Some(Cv::Tok(Tok::Delim('~'))) => Combinator::SubsequentSibling,
                    _ => Combinator::Descendant,
                };
                if comb != Combinator::Descendant {
                    part = &part[1..];
                }
                out.push((comb, parse_complex(part)?));
            }
            Some(Simple::Has(out))
        }
        "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
            let (a, b) = parse_anb(args)?;
            Some(match f {
                "nth-child" => Simple::NthChild(a, b),
                "nth-last-child" => Simple::NthLastChild(a, b),
                "nth-of-type" => Simple::NthOfType(a, b),
                _ => Simple::NthLastOfType(a, b),
            })
        }
        _ => Some(Simple::Never),
    }
}

/// Microsintassi An+B (CSS Syntax §6), ricostruita dal testo dei token.
pub fn parse_anb(args: &[Cv]) -> Option<(i32, i32)> {
    let mut s = String::new();
    for cv in args {
        match cv {
            Cv::Tok(Tok::Ident(x)) => s.push_str(x),
            Cv::Tok(Tok::Number(n, _)) => {
                // Il segno del numero si perde nel valore: lo si ricostruisce se manca un operatore.
                let last = s.trim_end().chars().last();
                if *n >= 0.0 && last.is_some() && !matches!(last, Some('+' | '-')) {
                    s.push('+');
                }
                s.push_str(&(*n as i32).to_string());
            }
            Cv::Tok(Tok::Dimension(n, u)) => {
                s.push_str(&(*n as i32).to_string());
                s.push_str(u);
            }
            Cv::Tok(Tok::Delim(c)) => s.push(*c),
            Cv::Tok(Tok::Ws) => s.push(' '),
            _ => return None,
        }
    }
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    match t.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Some(npos) = t.find('n') {
        let a_str = &t[..npos];
        let a = match a_str {
            "" | "+" => 1,
            "-" => -1,
            x => x.parse().ok()?,
        };
        let rest = &t[npos + 1..];
        let b = match rest {
            "" => 0,
            r if r.starts_with('+') => r[1..].parse().ok().filter(|_| !r[1..].starts_with(['+', '-']))?,
            r if r.starts_with('-') => r.parse().ok().filter(|_| !r[1..].starts_with(['+', '-']))?,
            _ => return None,
        };
        Some((a, b))
    } else {
        Some((0, t.trim_start_matches('+').parse().ok()?))
    }
}

fn parse_attr(inner: &[Cv]) -> Option<Simple> {
    let toks: Vec<&Cv> = inner.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let Some(Cv::Tok(Tok::Ident(name))) = toks.first() else { return None };
    let name = name.to_ascii_lowercase();
    if toks.len() == 1 {
        return Some(Simple::Attr { name, op: AttrOp::Exists, value: String::new(), ci: false });
    }
    let (op, rest) = match (toks.get(1), toks.get(2)) {
        (Some(Cv::Tok(Tok::Delim('='))), _) => (AttrOp::Equals, 2),
        (Some(Cv::Tok(Tok::Delim(c))), Some(Cv::Tok(Tok::Delim('=')))) => (
            match c {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                '*' => AttrOp::Substring,
                _ => return None,
            },
            3,
        ),
        _ => return None,
    };
    let value = match toks.get(rest) {
        Some(Cv::Tok(Tok::Ident(v))) | Some(Cv::Tok(Tok::Str(v))) => v.clone(),
        _ => return None,
    };
    let ci = match toks.get(rest + 1) {
        None => false,
        Some(Cv::Tok(Tok::Ident(f))) if f.eq_ignore_ascii_case("i") => true,
        Some(Cv::Tok(Tok::Ident(f))) if f.eq_ignore_ascii_case("s") => false,
        _ => return None,
    };
    Some(Simple::Attr { name, op, value, ci })
}

// --- Corrispondenza ----------------------------------------------------------------------------

/// Stato dinamico dell'interfaccia (elemento sotto il puntatore, con il fuoco, link visitati).
#[derive(Debug, Default, Clone)]
pub struct MatchState {
    pub hover: Vec<NodeId>,
    pub focus: Option<NodeId>,
    pub active: Option<NodeId>,
}

pub struct Matcher<'a> {
    pub doc: &'a Document,
    pub state: &'a MatchState,
}

impl<'a> Matcher<'a> {
    pub fn matches(&self, sel: &Selector, node: NodeId) -> bool {
        if sel.pseudo_element.is_some() {
            return false;
        }
        self.match_from(sel, 0, node, None)
    }

    /// Come `matches`, ma per il pseudo-elemento `kind` (`before`/`after`) del selettore: il resto
    /// del selettore deve corrispondere all'elemento `node`.
    pub fn matches_pseudo(&self, sel: &Selector, node: NodeId, kind: &str) -> bool {
        sel.pseudo_element.as_deref().map_or(false, |p| p.trim_start_matches(':').eq_ignore_ascii_case(kind))
            && self.match_from(sel, 0, node, None)
    }

    /// Il soggetto `x` sta nella relazione `rc` con l'àncora di `:has()`?
    fn related(&self, x: NodeId, (anchor, rc): (NodeId, Combinator)) -> bool {
        match rc {
            Combinator::Child => self.parent_el(x) == Some(anchor),
            Combinator::Descendant => {
                let mut cur = self.parent_el(x);
                while let Some(p) = cur {
                    if p == anchor {
                        return true;
                    }
                    cur = self.parent_el(p);
                }
                false
            }
            Combinator::NextSibling => self.doc.prev_element_sibling(x) == Some(anchor),
            Combinator::SubsequentSibling => {
                let mut cur = self.doc.prev_element_sibling(x);
                while let Some(s) = cur {
                    if s == anchor {
                        return true;
                    }
                    cur = self.doc.prev_element_sibling(s);
                }
                false
            }
        }
    }

    fn has(&self, rels: &[(Combinator, Selector)], node: NodeId) -> bool {
        fn walk(m: &Matcher, n: NodeId, out: &mut Vec<NodeId>) {
            for &k in m.doc.children(n) {
                if m.doc.element(k).is_some() {
                    out.push(k);
                    walk(m, k, out);
                }
            }
        }
        rels.iter().any(|(rc, sel)| {
            if sel.pseudo_element.is_some() {
                return false;
            }
            let mut cands = Vec::new();
            match rc {
                Combinator::Descendant | Combinator::Child => walk(self, node, &mut cands),
                _ => {
                    let mut cur = self.doc.next_element_sibling(node);
                    while let Some(sb) = cur {
                        cands.push(sb);
                        walk(self, sb, &mut cands);
                        cur = self.doc.next_element_sibling(sb);
                    }
                }
            }
            cands.into_iter().any(|c| self.match_from(sel, 0, c, Some((node, *rc))))
        })
    }

    fn match_from(&self, sel: &Selector, k: usize, node: NodeId, rel: Option<(NodeId, Combinator)>) -> bool {
        let (compound, comb) = &sel.parts[k];
        if !self.compound(compound, node) {
            return false;
        }
        let Some(comb) = comb else { return rel.map_or(true, |r| self.related(node, r)) };
        match comb {
            Combinator::Child => self.parent_el(node).map_or(false, |p| self.match_from(sel, k + 1, p, rel)),
            Combinator::Descendant => {
                let mut cur = self.parent_el(node);
                while let Some(p) = cur {
                    if self.match_from(sel, k + 1, p, rel) {
                        return true;
                    }
                    cur = self.parent_el(p);
                }
                false
            }
            Combinator::NextSibling => {
                self.doc.prev_element_sibling(node).map_or(false, |s| self.match_from(sel, k + 1, s, rel))
            }
            Combinator::SubsequentSibling => {
                let mut cur = self.doc.prev_element_sibling(node);
                while let Some(s) = cur {
                    if self.match_from(sel, k + 1, s, rel) {
                        return true;
                    }
                    cur = self.doc.prev_element_sibling(s);
                }
                false
            }
        }
    }

    fn parent_el(&self, n: NodeId) -> Option<NodeId> {
        self.doc.parent(n).filter(|&p| self.doc.element(p).is_some())
    }

    fn compound(&self, c: &[Simple], node: NodeId) -> bool {
        let Some(e) = self.doc.element(node) else { return false };
        c.iter().all(|s| self.simple(s, e, node))
    }

    fn siblings(&self, node: NodeId) -> Vec<NodeId> {
        match self.doc.parent(node) {
            Some(p) => self.doc.children(p).iter().copied().filter(|&k| self.doc.element(k).is_some()).collect(),
            None => alloc::vec![node],
        }
    }

    fn simple(&self, s: &Simple, e: &Element, node: NodeId) -> bool {
        match s {
            Simple::Type(t) => e.name.eq_ignore_ascii_case(t),
            Simple::Universal => true,
            Simple::Id(id) => e.id() == Some(id.as_str()),
            Simple::Class(c) => e.has_class(c),
            Simple::Attr { name, op, value, ci } => {
                let Some(v) = e.attr(name) else { return false };
                let (v, value): (String, String) = if *ci {
                    (v.to_ascii_lowercase(), value.to_ascii_lowercase())
                } else {
                    (v.to_string(), value.clone())
                };
                match op {
                    AttrOp::Exists => true,
                    AttrOp::Equals => v == value,
                    AttrOp::Includes => !value.is_empty() && v.split_ascii_whitespace().any(|w| w == value),
                    AttrOp::DashMatch => v == value || v.starts_with(&alloc::format!("{value}-")),
                    AttrOp::Prefix => !value.is_empty() && v.starts_with(&value),
                    AttrOp::Suffix => !value.is_empty() && v.ends_with(&value),
                    AttrOp::Substring => !value.is_empty() && v.contains(&value),
                }
            }
            Simple::Root => self.doc.parent(node).map_or(false, |p| matches!(self.doc.node(p).data, NodeData::Document)),
            Simple::Empty => self.doc.children(node).iter().all(|&k| match &self.doc.node(k).data {
                NodeData::Comment(_) => true,
                NodeData::Text(t) => t.is_empty(),
                _ => false,
            }),
            Simple::FirstChild => self.doc.prev_element_sibling(node).is_none(),
            Simple::LastChild => self.doc.next_element_sibling(node).is_none(),
            Simple::OnlyChild => {
                self.doc.prev_element_sibling(node).is_none() && self.doc.next_element_sibling(node).is_none()
            }
            Simple::NthChild(a, b) | Simple::NthLastChild(a, b) => {
                let sib = self.siblings(node);
                let i = sib.iter().position(|&x| x == node).unwrap_or(0) as i32;
                let idx = if matches!(s, Simple::NthChild(..)) { i + 1 } else { sib.len() as i32 - i };
                nth(*a, *b, idx)
            }
            Simple::FirstOfType | Simple::LastOfType | Simple::OnlyOfType | Simple::NthOfType(..) | Simple::NthLastOfType(..) => {
                let sib: Vec<NodeId> = self
                    .siblings(node)
                    .into_iter()
                    .filter(|&x| self.doc.element(x).map_or(false, |o| o.name == e.name && o.ns == e.ns))
                    .collect();
                let i = sib.iter().position(|&x| x == node).unwrap_or(0) as i32;
                let n = sib.len() as i32;
                match s {
                    Simple::FirstOfType => i == 0,
                    Simple::LastOfType => i == n - 1,
                    Simple::OnlyOfType => n == 1,
                    Simple::NthOfType(a, b) => nth(*a, *b, i + 1),
                    Simple::NthLastOfType(a, b) => nth(*a, *b, n - i),
                    _ => unreachable!(),
                }
            }
            Simple::Not(list) => !list.iter().any(|x| self.matches(x, node)),
            Simple::Is(list) | Simple::Where(list) => list.iter().any(|x| self.matches(x, node)),
            Simple::Has(rels) => self.has(rels, node),
            Simple::Link => matches!(e.name.as_str(), "a" | "area") && e.attr("href").is_some(),
            Simple::State(st) => match st {
                State::Hover => self.state.hover.contains(&node),
                State::Focus => self.state.focus == Some(node),
                State::Active => self.state.active == Some(node),
                State::Visited => false,
                State::Checked => e.attr("checked").is_some() || e.attr("selected").is_some(),
                State::Disabled => e.attr("disabled").is_some(),
                State::Enabled => {
                    matches!(e.name.as_str(), "input" | "button" | "select" | "textarea") && e.attr("disabled").is_none()
                }
            },
            Simple::Never => false,
        }
    }
}

/// `idx` (da 1) è della forma a·n + b per qualche n ≥ 0.
fn nth(a: i32, b: i32, idx: i32) -> bool {
    if a == 0 {
        return idx == b;
    }
    let d = idx - b;
    d % a == 0 && d / a >= 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::parse;

    fn sel(s: &str) -> Selector {
        parse_selectors(s).unwrap_or_else(|| panic!("selettore non valido: {s}")).remove(0)
    }

    #[test]
    fn specificity_examples_from_spec() {
        // Esempi di Selectors Level 3 §9 e Level 4 §17.
        assert_eq!(sel("*").specificity(), (0, 0, 0));
        assert_eq!(sel("li").specificity(), (0, 0, 1));
        assert_eq!(sel("ul li").specificity(), (0, 0, 2));
        assert_eq!(sel("ul ol+li").specificity(), (0, 0, 3));
        assert_eq!(sel("h1 + *[rel=up]").specificity(), (0, 1, 1));
        assert_eq!(sel("ul ol li.red").specificity(), (0, 1, 3));
        assert_eq!(sel("li.red.level").specificity(), (0, 2, 1));
        assert_eq!(sel("#x34y").specificity(), (1, 0, 0));
        assert_eq!(sel("#s12:not(FOO)").specificity(), (1, 0, 1));
        assert_eq!(sel(":is(em, #foo)").specificity(), (1, 0, 0));
        assert_eq!(sel(":where(em, #foo)").specificity(), (0, 0, 0));
        assert_eq!(sel("p::before").specificity(), (0, 0, 2));
    }

    #[test]
    fn invalid_selectors_are_rejected() {
        for s in ["a >", "> a", "a..b", "a[", "a[x=]", "p::before span", ".", "#1a", "a,"] {
            assert!(parse_selectors(s).is_none(), "doveva essere invalido: {s}");
        }
    }

    #[test]
    fn anb_microsyntax() {
        for (s, want) in [
            ("odd", (2, 1)), ("even", (2, 0)), ("3", (0, 3)), ("n", (1, 0)), ("-n+3", (-1, 3)), ("2n+1", (2, 1)),
            ("2n + 1", (2, 1)), ("-2n-1", (-2, -1)), ("+n", (1, 0)), ("10n-1", (10, -1)),
        ] {
            let sl = sel(&alloc::format!("li:nth-child({s})"));
            match &sl.parts[0].0[1] {
                Simple::NthChild(a, b) => assert_eq!((*a, *b), want, "{s}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn has_con_selettori_relativi() {
        let doc = parse(
            "<ul><li id=a><b>1</b></li><li id=b><i><b>2</b></i></li><li id=c>3</li></ul><p id=p><img>x</p><p id=q>y</p><h2 id=h>t</h2><p id=r>z</p>",
        );
        let st = MatchState::default();
        let m = Matcher { doc: &doc, state: &st };
        let ids = |s: &str| -> Vec<String> {
            let sl = parse_selectors(s).unwrap();
            doc.descendants(Document::ROOT)
                .into_iter()
                .filter(|&n| sl.iter().any(|x| m.matches(x, n)))
                .filter_map(|n| doc.element(n).and_then(|e| e.id().map(|i| i.to_string())))
                .collect()
        };
        assert_eq!(ids("li:has(b)"), ["a", "b"]);
        assert_eq!(ids("li:has(> b)"), ["a"]);
        assert_eq!(ids("li:has(i b)"), ["b"]);
        assert_eq!(ids("p:has(> img)"), ["p"]);
        assert_eq!(ids("h2:has(+ p)"), ["h"]);
        assert_eq!(ids("p:has(~ h2)"), ["p", "q"]);
        assert_eq!(ids("li:not(:has(b))"), ["c"]);
        assert_eq!(ids("li:has(img, i)"), ["b"]);
        assert_eq!(sel("li:has(.x)").specificity(), (0, 1, 1));
    }

    #[test]
    fn matching_on_dom() {
        let doc = parse(
            "<div id=main class='a b'><p lang=en-US>1</p><p class=x>2</p><span>3</span><p>4</p></div><a href=/x>l</a><a>n</a>",
        );
        let st = MatchState::default();
        let m = Matcher { doc: &doc, state: &st };
        let all = |s: &str| -> Vec<String> {
            let sl = parse_selectors(s).unwrap();
            doc.descendants(Document::ROOT)
                .into_iter()
                .filter(|&n| sl.iter().any(|x| m.matches(x, n)))
                .map(|n| doc.text_content(n))
                .collect()
        };
        assert_eq!(all("div > p"), ["1", "2", "4"]);
        assert_eq!(all("p + p"), ["2"]);
        assert_eq!(all("p ~ p"), ["2", "4"]);
        assert_eq!(all("span + p"), ["4"]);
        assert_eq!(all(".a.b p.x"), ["2"]);
        assert_eq!(all("#main :first-child"), ["1"]);
        assert_eq!(all("div :last-child"), ["4"]);
        assert_eq!(all("p:nth-child(2n+1)"), ["1"]);
        assert_eq!(all("p:nth-of-type(odd)"), ["1", "4"]);
        assert_eq!(all("p:last-of-type"), ["4"]);
        assert_eq!(all("span:only-of-type"), ["3"]);
        assert_eq!(all("[lang|=en]"), ["1"]);
        assert_eq!(all("[class~=b]").len(), 1);
        assert_eq!(all("[class^=a]").len(), 1);
        assert_eq!(all("[CLASS=X i]"), ["2"]);
        assert_eq!(all("p:not(.x):not([lang])"), ["4"]);
        assert_eq!(all("a:link"), ["l"]);
        assert_eq!(all(":is(span, .x)"), ["2", "3"]);
        assert_eq!(all("html:root").len(), 1);
        assert_eq!(all("p:hover"), Vec::<String>::new());
        assert_eq!(all("p::before"), Vec::<String>::new());
    }

    #[test]
    fn hover_state() {
        let doc = parse("<p>a</p>");
        let p = doc.find("p").unwrap();
        let st = MatchState { hover: alloc::vec![p], ..Default::default() };
        let m = Matcher { doc: &doc, state: &st };
        assert!(m.matches(&sel("p:hover"), p));
    }
}
