//! Selettori (Selectors Level 3 e parte del Level 4) con specificità e corrispondenza sul DOM.
//!
//! Supportati: tipo, `*`, `#id`, `.classe`, attributi (`=`, `~=`, `|=`, `^=`, `$=`, `*=`, flag `i`),
//! combinatori discendente, `>`, `+`, `~`, pseudo-classi strutturali (`:root`, `:empty`,
//! `:first-child`, `:last-child`, `:only-child`, `:nth-child(An+B)`, `:nth-last-child`,
//! `:*-of-type`), `:not()`, `:is()`, `:where()`, `:link`/`:any-link`, e gli stati
//! `:hover`/`:focus`/`:active`/`:visited`/`:checked`/`:disabled` (dallo stato dato al matcher).
//! Pseudo-elementi (`::before`, `::after`, `::first-line`...): riconosciuti ma non generano
//! contenuto, quindi la regola viene scartata. `:has()` supporta selettori relativi (`> a`, `+ p`, `~ p`, `a b`).

use super::syntax::{Cv, Tok};
use crate::dom::{Document, Element, NodeData, NodeId};
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::OnceCell;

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
    Scope,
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
    /// `:nth-child(An+B of S)`; vero = contando dal fondo.
    NthOf(i32, i32, bool, Vec<Selector>),
    /// `&`: il genitore di una regola annidata (sostituito in `parse_nested`).
    Nest,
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
    Indeterminate,
    FocusVisible,
    FocusWithin,
    Target,
    PlaceholderShown,
    Required,
    Optional,
    Valid,
    Invalid,
    ReadOnly,
    ReadWrite,
    Open,
    PopoverOpen,
    Modal,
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
    /// Quanti selettori semplici contiene.
    fn size(&self) -> usize {
        let all = |l: &[Selector]| l.iter().map(Selector::size).sum::<usize>();
        self.parts.iter().flat_map(|p| &p.0).map(|s| 1 + match s {
            Simple::Not(l) | Simple::Is(l) | Simple::Where(l) | Simple::NthOf(.., l) => all(l),
            Simple::Has(l) => l.iter().map(|x| x.1.size()).sum(),
            _ => 0,
        }).sum()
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

/// Oltre tanti composti in fila un selettore non vale.
const MANY: usize = 200;

/// Lista di selettori separati da virgole. `None` se uno qualsiasi non è valido (regola scartata).
pub fn parse_selector_list(prelude: &[Cv]) -> Option<Vec<Selector>> {
    let out: Option<Vec<Selector>> = prelude.split(|c| *c == Cv::Tok(Tok::Comma)).map(parse_complex).collect();
    out.filter(|o| !o.is_empty())
}

/// Come `parse_selector_list`, per una regola annidata: `&` vale i selettori `parents`; dove manca,
/// la regola riguarda i discendenti.
pub fn parse_nested(prelude: &[Cv], parents: &[Selector]) -> Option<Vec<Selector>> {
    fn has_nest(v: &[Cv]) -> bool {
        v.iter().any(|c| match c {
            Cv::Tok(t) => *t == Tok::Delim('&'),
            Cv::Func(_, i) | Cv::Block(_, i) => has_nest(i),
        })
    }
    let mut out = Vec::new();
    // Un elenco dentro l'altro si moltiplica: oltre questi semplici la regola non vale.
    let mut room = 20_000usize;
    for part in prelude.split(|c| *c == Cv::Tok(Tok::Comma)) {
        let mut v = Vec::new();
        if !has_nest(part) {
            v.extend([Cv::Tok(Tok::Delim('&')), Cv::Tok(Tok::Ws)]);
        }
        v.extend_from_slice(part);
        let mut sel = parse_complex(&v)?;
        let left = sel.parts.len() - 1;
        // `&` nel composto più a sinistra: si attacca direttamente il genitore (così l'indice delle
        // regole vede le sue classi).
        if parents.len() <= 8 && sel.parts[left].0.contains(&Simple::Nest) {
            sel.parts[left].0.retain(|x| *x != Simple::Nest);
            sel.parts.iter_mut().for_each(|p| fill_nest(&mut p.0, parents));
            for par in parents.iter().filter(|p| p.pseudo_element.is_none()) {
                let mut one = sel.clone();
                one.parts[left].0.extend(par.parts[0].0.iter().cloned());
                one.parts[left].1 = par.parts[0].1;
                one.parts.extend(par.parts[1..].iter().cloned());
                room = room.checked_sub(one.size()).filter(|_| one.parts.len() <= MANY)?;
                out.push(one);
            }
        } else {
            sel.parts.iter_mut().for_each(|p| fill_nest(&mut p.0, parents));
            room = room.checked_sub(sel.size())?;
            out.push(sel);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn fill_nest(c: &mut [Simple], parents: &[Selector]) {
    for x in c {
        match x {
            Simple::Nest => *x = Simple::Is(parents.to_vec()),
            Simple::Not(l) | Simple::Is(l) | Simple::Where(l) | Simple::NthOf(.., l) => l.iter_mut().for_each(|s| s.parts.iter_mut().for_each(|p| fill_nest(&mut p.0, parents))),
            Simple::Has(l) => l.iter_mut().for_each(|(_, s)| s.parts.iter_mut().for_each(|p| fill_nest(&mut p.0, parents))),
            _ => {}
        }
    }
}

pub fn parse_selectors(text: &str) -> Option<Vec<Selector>> {
    parse_selector_list(&super::syntax::parse_values(text))
}

/// Selettori di `:is()` e `:where()`: quelli non validi si ignorano.
fn forgiving(args: &[Cv]) -> Vec<Selector> {
    args.split(|c| *c == Cv::Tok(Tok::Comma)).filter_map(parse_complex).collect()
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
        if compounds.len() == MANY {
            return None;
        }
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
            Some(Cv::Tok(Tok::Delim('&'))) => {
                out.push(Simple::Nest);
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
                    let (Some(Cv::Tok(Tok::Ident(pe))) | Some(Cv::Func(pe, _))) = input.get(*i + 2) else { return None };
                    let pe = match pe.to_ascii_lowercase() { p if p == "-webkit-input-placeholder" => "placeholder".into(), p => p };
                    let known = matches!(pe.as_str(), "before" | "after" | "first-line" | "first-letter" | "selection" | "placeholder" | "marker" | "backdrop"
                        | "file-selector-button" | "part" | "slotted" | "cue" | "highlight" | "details-content" | "target-text");
                    if !known && !pe.starts_with("-webkit-") && !pe.starts_with("view-transition") {
                        return None;
                    }
                    *i += 3;
                    return Some((out, Some(pe)));
                }
                match input.get(*i + 1) {
                    Some(Cv::Tok(Tok::Ident(p))) => {
                        let p = p.to_ascii_lowercase();
                        // Pseudo-elementi CSS2 con un solo ':'.
                        if matches!(p.as_str(), "before" | "after" | "first-line" | "first-letter") {
                            *i += 2;
                            return Some((out, Some(p)));
                        }
                        out.push(pseudo_class(&p)?);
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

/// `None` = sconosciuta: la regola intera non vale (come vuole la specifica).
fn pseudo_class(p: &str) -> Option<Simple> {
    Some(match p {
        "root" => Simple::Root,
        "scope" => Simple::Scope,
        "empty" => Simple::Empty,
        "first-child" => Simple::FirstChild,
        "last-child" => Simple::LastChild,
        "only-child" => Simple::OnlyChild,
        "first-of-type" => Simple::FirstOfType,
        "last-of-type" => Simple::LastOfType,
        "only-of-type" => Simple::OnlyOfType,
        "link" | "any-link" | "-webkit-any-link" => Simple::Link,
        "hover" => Simple::State(State::Hover),
        "focus" => Simple::State(State::Focus),
        "focus-visible" => Simple::State(State::FocusVisible),
        "focus-within" => Simple::State(State::FocusWithin),
        "active" => Simple::State(State::Active),
        "visited" => Simple::State(State::Visited),
        "checked" => Simple::State(State::Checked),
        "disabled" => Simple::State(State::Disabled),
        "indeterminate" => Simple::State(State::Indeterminate),
        "enabled" => Simple::State(State::Enabled),
        "target" => Simple::State(State::Target),
        "placeholder-shown" => Simple::State(State::PlaceholderShown),
        "required" => Simple::State(State::Required),
        "optional" => Simple::State(State::Optional),
        "valid" => Simple::State(State::Valid),
        "invalid" => Simple::State(State::Invalid),
        "read-only" => Simple::State(State::ReadOnly),
        "read-write" => Simple::State(State::ReadWrite),
        "open" => Simple::State(State::Open),
        "popover-open" => Simple::State(State::PopoverOpen),
        "modal" => Simple::State(State::Modal),
        "defined" => Simple::Universal,
        "autofill" | "-webkit-autofill" | "fullscreen" | "-webkit-full-screen" | "host" | "default" | "blank" | "user-valid" | "user-invalid"
        | "in-range" | "out-of-range" | "target-within" | "picture-in-picture" | "playing" | "paused" | "muted" | "seeking" | "buffering" | "stalled"
        | "volume-locked" | "current" | "past" | "future" | "local-link" | "left" | "right" | "first" => Simple::Never,
        _ => return None,
    })
}

fn pseudo_func(f: &str, args: &[Cv]) -> Option<Simple> {
    match f {
        "not" => Some(Simple::Not(parse_selector_list(args)?)),
        "is" | "matches" | "-webkit-any" => Some(Simple::Is(forgiving(args))),
        "where" => Some(Simple::Where(forgiving(args))),
        // Pagine solo da sinistra a destra.
        "dir" => Some(if matches!(super::values::single(args), Some(Cv::Tok(Tok::Ident(d))) if d == "ltr") { Simple::Universal } else { Simple::Never }),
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
            if let Some(of) = args.iter().position(|c| matches!(c, Cv::Tok(Tok::Ident(i)) if i == "of")) {
                let (a, b) = parse_anb(&args[..of])?;
                return Some(Simple::NthOf(a, b, f == "nth-last-child", parse_selector_list(&args[of + 1..])?));
            }
            let (a, b) = parse_anb(args)?;
            Some(match f {
                "nth-child" => Simple::NthChild(a, b),
                "nth-last-child" => Simple::NthLastChild(a, b),
                "nth-of-type" => Simple::NthOfType(a, b),
                _ => Simple::NthLastOfType(a, b),
            })
        }
        "lang" | "host" | "host-context" | "state" | "active-view-transition-type" => Some(Simple::Never),
        _ => None,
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
    /// Il fuoco si è mosso con la tastiera: si vede dov'è.
    pub ring: bool,
    /// Sotto il tasto premuto.
    pub active: Vec<NodeId>,
    /// Elemento indicato dal frammento dell'indirizzo (`:target`).
    pub target: Option<NodeId>,
    /// Da dove parte la ricerca di uno script (`:scope`); nei fogli è la radice.
    pub scope: Option<NodeId>,
}

/// Posizione fra i fratelli elemento: indice da 1, quanti sono, fratello precedente (0 = nessuno).
pub type Sib = (u32, u32, u32);

/// Le posizioni di tutto il documento, fra tutti i fratelli e fra quelli con lo stesso nome: si calcolano la prima
/// volta che servono.
pub type Places = [OnceCell<Vec<Sib>>; 2];

/// Posizioni di tutto il documento, in una passata sola.
fn sibling_index(doc: &Document) -> Vec<Sib> {
    if !doc.fits(doc.nodes.len() * 12) {
        return Vec::new();
    }
    let mut out = alloc::vec![(1, 1, 0); doc.nodes.len()];
    for nd in doc.nodes.iter() {
        let (mut i, mut prev) = (0, 0);
        let els = nd.children.iter().copied().filter(|&k| doc.element(k).is_some());
        for k in els.clone() {
            i += 1;
            out[k] = (i, 0, prev as u32);
            prev = k;
        }
        els.for_each(|k| out[k].1 = i);
    }
    out
}
/// Lo stesso, contando solo i fratelli con lo stesso nome.
fn kind_index(doc: &Document) -> Vec<Sib> {
    if !doc.fits(doc.nodes.len() * 12) {
        return Vec::new();
    }
    let mut out = alloc::vec![(1, 1, 0); doc.nodes.len()];
    for nd in doc.nodes.iter() {
        let els = || nd.children.iter().filter_map(|k| Some((*k, doc.element(*k).map(|e| (&*e.name, e.ns as u8))?)));
        let mut seen: BTreeMap<(&str, u8), u32> = BTreeMap::new();
        for (k, e) in els() {
            let n = seen.entry(e).or_insert(0);
            *n += 1;
            out[k].0 = *n;
        }
        els().for_each(|(k, e)| out[k].1 = seen[&e]);
    }
    out
}

/// Impronta di un tipo (0), una classe (1) o un id (2), per l'indice e il filtro degli antenati.
pub fn token_hash(kind: u8, name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5 ^ kind as u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// Bit dell'impronta nel filtro degli antenati.
pub fn bloom(h: u32) -> u128 {
    1 << ((h ^ h >> 15) & 127)
}

/// Un composto che guarda lo stato `st`, anche dentro `:not()`, `:is()` e `:has()`.
fn looks(c: &[Simple], st: State) -> bool {
    let any = |s: &Selector| s.parts.iter().any(|p| looks(&p.0, st));
    c.iter().any(|s| match s {
        Simple::State(x) => *x == st,
        Simple::Not(l) | Simple::Is(l) | Simple::Where(l) | Simple::NthOf(.., l) => l.iter().any(any),
        Simple::Has(l) => l.iter().any(|x| any(&x.1)),
        _ => false,
    })
}

impl Selector {
    /// I composti che un elemento smuove entrando nello stato `st` o uscendone.
    pub fn stirred(&self, st: State, out: &mut Vec<Vec<Simple>>) {
        for (c, _) in &self.parts {
            if looks(c, st) {
                out.push(c.clone());
            }
            for s in c {
                // quelli annidati possono riguardare un altro elemento
                match s {
                    Simple::Not(l) | Simple::Is(l) | Simple::Where(l) | Simple::NthOf(.., l) => l.iter().filter(|x| x.parts.len() > 1).for_each(|x| x.stirred(st, out)),
                    Simple::Has(l) => l.iter().for_each(|x| x.1.stirred(st, out)),
                    _ => {}
                }
            }
        }
    }
    /// Tipi, classi e id che devono trovarsi fra gli antenati del soggetto.
    pub fn ancestors(&self) -> u128 {
        let mut m = 0;
        for k in 1..self.parts.len() {
            if matches!(self.parts[k - 1].1, Some(Combinator::Descendant | Combinator::Child)) {
                for s in &self.parts[k].0 {
                    m |= match s {
                        Simple::Type(t) => bloom(token_hash(0, t)),
                        Simple::Class(c) => bloom(token_hash(1, c)),
                        Simple::Id(i) => bloom(token_hash(2, i)),
                        _ => 0,
                    };
                }
            }
        }
        m
    }
}

pub struct Matcher<'a> {
    pub doc: &'a Document,
    pub state: &'a MatchState,
    places: &'a Places,
}

/// Com'è andato il confronto con un elemento. Chi non va dice da dove vale la pena riprovare: così non si provano tutte
/// le combinazioni di antenati e fratelli.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Yes,
    /// Un altro qualunque, fratello o antenato.
    Next,
    /// I fratelli sono finiti: solo un altro antenato.
    Up,
    Never,
}

impl<'a> Matcher<'a> {
    pub fn new(doc: &'a Document, state: &'a MatchState, places: &'a Places) -> Self {
        Matcher { doc, state, places }
    }
    /// Le posizioni di tutti, per chi le chiede a ogni elemento.
    pub fn all(self) -> Self {
        self.places[0].get_or_init(|| sibling_index(self.doc));
        self
    }

    /// Indice da 1 fra i fratelli (con `kind`, fra quelli col suo nome), quanti sono, e quello prima (0 = nessuno).
    fn pos(&self, n: NodeId, kind: bool) -> (i32, i32, NodeId) {
        let Some(p) = self.doc.parent(n) else { return (1, 1, 0) };
        let (kids, all) = (self.doc.children(p), &self.places[kind as usize]);
        // pochi fratelli si contano al momento
        if all.get().is_none() && kids.len() <= 32 {
            let own = self.doc.element(n);
            let (mut me, mut last, mut tot) = ((1, 0), 0, 0);
            for &k in kids.iter().filter(|k| self.doc.element(**k).is_some_and(|e| !kind || own.is_some_and(|o| o.name == e.name && o.ns == e.ns))) {
                tot += 1;
                if k == n {
                    me = (tot, last);
                }
                last = k;
            }
            return (me.0, tot, me.1);
        }
        let all = all.get_or_init(|| {
            self.doc.toil(self.doc.nodes.len());
            if kind { kind_index(self.doc) } else { sibling_index(self.doc) }
        });
        all.get(n).map_or((1, 1, 0), |s| (s.0 as i32, s.1 as i32, s.2 as NodeId))
    }

    fn prev(&self, n: NodeId) -> Option<NodeId> {
        Some(self.pos(n, false).2).filter(|p| *p != 0)
    }

    pub fn matches(&self, sel: &Selector, node: NodeId) -> bool {
        sel.pseudo_element.is_none() && self.fit(sel, 0, node, None) == Fit::Yes
    }

    /// Come `matches`, ma per il pseudo-elemento `kind` (`before`/`after`) del selettore: il resto
    /// del selettore deve corrispondere all'elemento `node`.
    pub fn matches_pseudo(&self, sel: &Selector, node: NodeId, kind: &str) -> bool {
        sel.pseudo_element.as_deref().map_or(false, |p| p.trim_start_matches(':').eq_ignore_ascii_case(kind))
            && self.fit(sel, 0, node, None) == Fit::Yes
    }

    /// Il soggetto `x` sta nella relazione `rc` con l'àncora di `:has()`?
    fn related(&self, x: NodeId, (anchor, rc): (NodeId, Combinator)) -> bool {
        match rc {
            Combinator::Child => self.parent_el(x) == Some(anchor),
            Combinator::Descendant => {
                let mut cur = self.parent_el(x);
                while let Some(p) = cur.filter(|p| *p != anchor && self.doc.toil(1)) {
                    cur = self.parent_el(p);
                }
                cur == Some(anchor)
            }
            Combinator::NextSibling => self.prev(x) == Some(anchor),
            Combinator::SubsequentSibling => self.doc.parent(x) == self.doc.parent(anchor) && self.pos(x, false).0 > self.pos(anchor, false).0,
        }
    }

    fn has(&self, rels: &[(Combinator, Selector)], node: NodeId) -> bool {
        rels.iter().filter(|r| r.1.pseudo_element.is_none()).any(|(rc, sel)| {
            let ok = |c: NodeId| self.doc.element(c).is_some() && self.fit(sel, 0, c, Some((node, *rc))) == Fit::Yes;
            // un composto solo riguarda i vicini, non quello che contengono
            let near = sel.parts.len() == 1;
            match rc {
                Combinator::Child if near => self.doc.children(node).iter().any(|k| ok(*k)),
                Combinator::Descendant | Combinator::Child => self.doc.walk(node).any(ok),
                _ => {
                    let kids = self.doc.parent(node).map_or(&[][..], |p| self.doc.children(p));
                    let i = kids.iter().position(|k| *k == node).unwrap_or(kids.len());
                    self.doc.toil(i / 16);
                    let next = kids[i..].iter().skip(1).copied().filter(|k| self.doc.element(*k).is_some());
                    next.take(if near && *rc == Combinator::NextSibling { 1 } else { usize::MAX }).any(|k| ok(k) || !near && self.doc.walk(k).any(ok))
                }
            }
        })
    }

    /// `node` va bene per il composto `k` e, da lì verso sinistra, per il resto del selettore?
    fn fit(&self, sel: &Selector, k: usize, node: NodeId, rel: Option<(NodeId, Combinator)>) -> Fit {
        if !self.doc.toil(1) {
            return Fit::Never;
        }
        let (compound, comb) = &sel.parts[k];
        if !self.compound(compound, node) {
            return Fit::Next;
        }
        let Some(comb) = comb else { return if rel.map_or(true, |r| self.related(node, r)) { Fit::Yes } else { Fit::Next } };
        let side = matches!(comb, Combinator::NextSibling | Combinator::SubsequentSibling);
        let mut at = node;
        loop {
            // se manca un antenato, più in alto mancherà di nuovo
            let Some(next) = (if side { self.prev(at) } else { self.parent_el(at) }) else { return if side { Fit::Up } else { Fit::Never } };
            at = next;
            match (self.fit(sel, k + 1, at, rel), comb) {
                (r @ (Fit::Yes | Fit::Never), _) | (r, Combinator::NextSibling) => return r,
                (_, Combinator::Child) | (Fit::Up, Combinator::SubsequentSibling) => return Fit::Up,
                _ => {}
            }
        }
    }

    fn parent_el(&self, n: NodeId) -> Option<NodeId> {
        self.doc.parent(n).filter(|&p| self.doc.element(p).is_some())
    }

    pub fn compound(&self, c: &[Simple], node: NodeId) -> bool {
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
            Simple::Class(c) => {
                let v = e.attr("class").unwrap_or("");
                self.doc.toil(v.len() / 32);
                v.split_ascii_whitespace().any(|x| x == c)
            }
            Simple::Attr { name, op, value, ci } => {
                let Some(v) = e.attr(name) else { return false };
                self.doc.toil(v.len() / 32);
                let low;
                let (v, value) = if *ci {
                    low = (v.to_ascii_lowercase(), value.to_ascii_lowercase());
                    (low.0.as_str(), low.1.as_str())
                } else {
                    (v, value.as_str())
                };
                match op {
                    AttrOp::Exists => true,
                    AttrOp::Equals => v == value,
                    AttrOp::Includes => !value.is_empty() && v.split_ascii_whitespace().any(|w| w == value),
                    AttrOp::DashMatch => v.strip_prefix(value).is_some_and(|r| r.is_empty() || r.starts_with('-')),
                    AttrOp::Prefix => !value.is_empty() && v.starts_with(value),
                    AttrOp::Suffix => !value.is_empty() && v.ends_with(value),
                    AttrOp::Substring => !value.is_empty() && v.contains(value),
                }
            }
            Simple::Scope if self.state.scope.is_some() => self.state.scope == Some(node),
            Simple::Root | Simple::Scope => self.doc.parent(node).map_or(false, |p| matches!(self.doc.node(p).data, NodeData::Document)),
            Simple::Empty => self.doc.children(node).iter().all(|&k| match &self.doc.node(k).data {
                NodeData::Comment(_) => true,
                NodeData::Text(t) => t.is_empty(),
                _ => false,
            }),
            Simple::FirstChild | Simple::LastChild | Simple::OnlyChild | Simple::NthChild(..) | Simple::NthLastChild(..) => {
                let (i, n, _) = self.pos(node, false);
                match s {
                    Simple::FirstChild => i == 1,
                    Simple::LastChild => i == n,
                    Simple::NthChild(a, b) => nth(*a, *b, i),
                    Simple::NthLastChild(a, b) => nth(*a, *b, n - i + 1),
                    _ => n == 1,
                }
            }
            Simple::NthOf(a, b, last, list) => {
                let ok = |x: NodeId| list.iter().any(|s| self.matches(s, x));
                let sib: Vec<NodeId> = self.siblings(node).into_iter().filter(|&x| ok(x)).collect();
                sib.iter().position(|&x| x == node).is_some_and(|i| nth(*a, *b, if *last { sib.len() - i } else { i + 1 } as i32))
            }
            Simple::Nest => false,
            Simple::FirstOfType | Simple::LastOfType | Simple::OnlyOfType | Simple::NthOfType(..) | Simple::NthLastOfType(..) => {
                let (i, n, _) = self.pos(node, true);
                match s {
                    Simple::FirstOfType => i == 1,
                    Simple::LastOfType => i == n,
                    Simple::NthOfType(a, b) => nth(*a, *b, i),
                    Simple::NthLastOfType(a, b) => nth(*a, *b, n - i + 1),
                    _ => n == 1,
                }
            }
            Simple::Not(list) => !list.iter().any(|x| self.matches(x, node)),
            Simple::Is(list) | Simple::Where(list) => list.iter().any(|x| self.matches(x, node)),
            Simple::Has(rels) => self.has(rels, node),
            Simple::Link => matches!(e.name.as_str(), "a" | "area") && e.attr("href").is_some(),
            Simple::State(st) => match st {
                State::Hover => self.state.hover.contains(&node),
                State::Focus => self.state.focus == Some(node),
                // Con il puntatore solo sui campi in cui si scrive.
                State::FocusVisible => self.state.focus == Some(node) && (self.state.ring || crate::field::typed(e) || e.attr("contenteditable").is_some()),
                State::FocusWithin => {
                    let mut cur = self.state.focus;
                    while let Some(n) = cur.filter(|&n| n != node) {
                        cur = self.doc.parent(n);
                    }
                    cur.is_some()
                }
                State::Active => self.state.active.contains(&node),
                State::Visited => false,
                State::Target => self.state.target == Some(node),
                State::Checked => match e.name.as_str() {
                    "option" => self.doc.selected(node),
                    "input" => matches!(crate::field::kind(e), "checkbox" | "radio") && self.doc.checked(node),
                    _ => false,
                },
                State::Disabled | State::Enabled => {
                    let form = matches!(e.name.as_str(), "input" | "button" | "select" | "textarea" | "option" | "optgroup" | "fieldset");
                    form && self.doc.disabled(node) == (*st == State::Disabled)
                }
                State::Indeterminate => match e.name.as_str() {
                    "progress" => e.attr("value").is_none(),
                    "input" if crate::field::kind(e) == "radio" => !self.doc.checked(node) && self.doc.group(node).iter().all(|k| !self.doc.checked(*k)),
                    "input" => self.doc.fields.get(&node).is_some_and(|f| f.mixed),
                    _ => false,
                },
                State::PlaceholderShown => e.attr("placeholder").is_some() && self.doc.value(node).is_empty(),
                State::Required => e.attr("required").is_some(),
                State::Optional => matches!(e.name.as_str(), "input" | "select" | "textarea") && e.attr("required").is_none(),
                State::Valid | State::Invalid => {
                    let bad = match e.name.as_str() {
                        "input" | "select" | "textarea" | "button" => self.doc.problem(node) != 0,
                        "form" | "fieldset" => self.doc.walk(node).any(|n| self.doc.problem(n) != 0),
                        _ => return false,
                    };
                    bad == (*st == State::Invalid)
                }
                State::ReadOnly | State::ReadWrite => {
                    let rw = matches!(e.name.as_str(), "input" | "textarea") && e.attr("readonly").is_none() && e.attr("disabled").is_none();
                    (rw || e.attr("contenteditable").is_some()) == (*st == State::ReadWrite)
                }
                State::Open => e.attr("open").is_some(),
                State::PopoverOpen => self.doc.top.contains(&(node, false)),
                State::Modal => self.doc.top.contains(&(node, true)),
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
        let places = Places::default();
        let m = Matcher::new(&doc, &st, &places);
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
        let places = Places::default();
        let m = Matcher::new(&doc, &st, &places);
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
        assert_eq!(all("p:nth-child(2 of p)"), ["2"]);
        assert_eq!(all("p:nth-last-child(1 of .x)"), ["2"]);
        assert_eq!(all(":is(span, ::boh, .x)"), ["2", "3"], "in :is() l'errore non rovina gli altri");
        assert!(parse_selectors("p, a:-moz-boh").is_none(), "pseudo-classe sconosciuta: regola intera scartata");
        // Regole annidate: `&` esplicito, discendente sottinteso, combinatore iniziale.
        let par = parse_selectors("div.a, body").unwrap();
        let nested = |s: &str| -> Vec<String> {
            let sl = parse_nested(&crate::css::syntax::parse_values(s), &par).unwrap();
            doc.descendants(Document::ROOT).into_iter().filter(|&n| sl.iter().any(|x| m.matches(x, n))).map(|n| doc.text_content(n)).collect()
        };
        assert_eq!(nested("span"), ["3"]);
        assert_eq!(nested("> .x"), ["2"]);
        assert_eq!(nested("&.b > p + p"), ["2"]);
        assert_eq!(nested("p:not(& .x)"), ["1", "4"]);
    }

    #[test]
    fn hover_state() {
        let doc = parse("<p>a</p>");
        let p = doc.find("p").unwrap();
        let st = MatchState { hover: alloc::vec![p], ..Default::default() };
        let places = Places::default();
        let m = Matcher::new(&doc, &st, &places);
        assert!(m.matches(&sel("p:hover"), p));
    }
}
