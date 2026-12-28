//! Fogli di stile, letti una regola alla volta. Di un foglio si tiene il testo; di ogni regola, dove sono i suoi
//! selettori e le sue dichiarazioni, preparati la prima volta che servono (in una pagina ne serve una su dieci), e
//! quanto basta all'indice per trovarla.

use super::media::supports;
use super::motion::Ease;
use super::play::Key;
use super::props::{compile, Decl, P};
use super::selector::{parse_nested, parse_selector_list, token_hash, Selector, Simple, State};
use super::syntax::{parse_declarations, parse_values, weight, Cv, Item, Tok, Tokenizer, MAX_DEPTH};
use super::values::single;
use crate::mem::Free;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::OnceCell;
use core::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

/// Quanto può occupare, per ogni byte del testo, chi annuncia un blocco.
const HEAD: usize = 200;
/// Più lungo di così, il testo di una condizione non vale.
const LONG: usize = 20_000;

/// Le dichiarazioni di un testo, se stanno in memoria. `old`: di una pagina senza `<!doctype>`.
pub(super) fn declared(css: &str, free: Free, old: bool) -> Vec<Decl> {
    if free.room(weight(css)) { compile(parse_declarations(css), old) } else { Vec::new() }
}

/// Un pezzo del testo del foglio.
type Span = (u32, u32);
fn span(r: Range<usize>) -> Span {
    (r.start as u32, r.end as u32)
}

/// Una regola che è servita.
struct Ready {
    selectors: Vec<Selector>,
    decls: OnceCell<Vec<Decl>>,
}

pub(super) struct StyleRule {
    names: Span,
    body: Span,
    /// Regola che la contiene (`u32::MAX` = nessuna).
    up: u32,
    /// Condizione (indice in `conds`, 0 = sempre) e strato (indice in `layers`, 0 = nessuno).
    pub cond: u32,
    pub layer: u32,
    /// Può avere dichiarazioni `!important`.
    pub imp: bool,
    ready: OnceCell<Box<Ready>>,
}

/// Un selettore nell'indice.
#[derive(Clone, Copy)]
pub(super) struct Entry {
    /// Impronta di id, classe o tipo del composto soggetto; 0 = nessuno dei tre.
    pub key: u32,
    pub rule: u32,
    /// Posto nella lista della regola.
    pub sel: u16,
    /// Pseudo-elemento, dalla lista `PSEUDO`.
    pub kind: Option<u8>,
    pub spec: u32,
    /// Antenati richiesti.
    pub mask: u128,
}

pub(super) const PSEUDO: [&str; 6] = ["before", "after", "marker", "placeholder", "-webkit-scrollbar", "first-letter"];

/// `@media` o `@container`, valida solo insieme a quella che la contiene.
pub(super) struct Cond {
    pub parent: u32,
    pub container: bool,
    text: Span,
    pub prelude: Vec<Cv>,
}

pub struct Stylesheet {
    pub origin: Origin,
    /// Di una pagina senza `<!doctype>`.
    pub old: bool,
    text: Rc<str>,
    free: Free,
    pub(super) rules: Vec<StyleRule>,
    pub(super) entries: Vec<Entry>,
    /// Composti con `:hover` e con `:active`.
    pub(super) live: [Vec<Vec<Simple>>; 2],
    /// `@keyframes`.
    frames: Vec<(String, Span, OnceCell<Rc<Vec<Key>>>)>,
    pub(super) conds: Vec<Cond>,
    /// Nomi completi degli strati in ordine di apparizione (`a`, `a.b`); il primo è vuoto.
    pub(super) layers: Vec<String>,
    /// `@property`: nome, si eredita, valore iniziale, di un tipo che si mescola.
    pub(super) props: Vec<(String, bool, Option<Rc<Vec<Cv>>>, bool)>,
}

impl Stylesheet {
    pub fn parse(css: &str, origin: Origin) -> Self {
        Self::parse_media(css.into(), origin, "", false, Free::default())
    }

    /// Foglio con l'attributo `media` di `<link>` o `<style>`. Le regole che non stanno in memoria si perdono.
    pub fn parse_media(text: Rc<str>, origin: Origin, media: &str, old: bool, free: Free) -> Self {
        let all = Cond { parent: 0, container: false, text: (0, 0), prelude: if media.len() < LONG { parse_values(media) } else { Vec::new() } };
        let s = Stylesheet {
            origin, old, text: text.clone(), free, rules: Vec::new(), entries: Vec::new(), live: Default::default(), frames: Vec::new(),
            conds: alloc::vec![all], layers: alloc::vec![String::new()], props: Vec::new(),
        };
        let mut r = Reader { t: Tokenizer::new(&text), css: &text, s };
        r.rules(At { cond: 0, layer: 0, up: None });
        let mut s = r.s;
        s.rules.shrink_to_fit();
        s.entries.shrink_to_fit();
        s
    }

    fn cut(&self, s: Span) -> &str {
        &self.text[s.0 as usize..s.1 as usize]
    }
    fn ready(&self, rule: u32) -> &Ready {
        let r = &self.rules[rule as usize];
        r.ready.get_or_init(|| {
            let v = parse_values(if self.free.room((r.names.1 - r.names.0) as usize * HEAD) { self.cut(r.names) } else { "" });
            let l = if r.up == u32::MAX { parse_selector_list(&v) } else { parse_nested(&v, self.selectors(r.up)) };
            Box::new(Ready { selectors: l.unwrap_or_default(), decls: OnceCell::new() })
        })
    }
    pub(super) fn selectors(&self, rule: u32) -> &[Selector] {
        &self.ready(rule).selectors
    }
    pub(super) fn decls(&self, rule: u32) -> &[Decl] {
        self.ready(rule).decls.get_or_init(|| declared(self.cut(self.rules[rule as usize].body), self.free, self.old))
    }
    pub(super) fn keyframes(&self, name: &str) -> Option<Rc<Vec<Key>>> {
        let (_, text, keys) = self.frames.iter().rev().find(|k| k.0 == name)?;
        Some(keys.get_or_init(|| Rc::new(frames(self.cut(*text), self.free, self.old))).clone())
    }

    fn layer(&mut self, parent: u32, name: &str) -> u32 {
        let mut full = self.layers[parent as usize].clone();
        let mut last = parent;
        // Anche gli strati che contengono (`a` di `a.b`) prendono il loro posto.
        for part in name.splitn(16, '.') {
            if !full.is_empty() {
                full.push('.');
            }
            full.push_str(part);
            last = match self.layers.iter().position(|l| *l == full) {
                Some(i) => i as u32,
                None if self.layers.len() > 999 => return last,
                None => {
                    self.layers.push(full.clone());
                    self.layers.len() as u32 - 1
                }
            };
        }
        last
    }
}

/// Dove ci si trova dentro un foglio: condizione, strato, regola che contiene con i suoi selettori.
#[derive(Clone, Copy)]
struct At<'a> {
    cond: u32,
    layer: u32,
    up: Option<(u32, &'a [Selector])>,
}

struct Reader<'a> {
    t: Tokenizer<'a>,
    css: &'a str,
    s: Stylesheet,
}

impl Reader<'_> {
    /// Le regole fino alla fine del blocco. Fra le dichiarazioni c'è un `!`?
    fn rules(&mut self, at: At) -> bool {
        let mut bang = false;
        while let Some((it, r)) = self.t.item(at.up.is_some()) {
            // le liste crescono raddoppiando, e ne serviranno altrettante all'indice
            let full = || !self.s.free.room(r.len() * HEAD + (self.s.rules.len() + self.s.entries.len()) * 128);
            match it {
                Item::Decl => bang |= self.css[r].contains('!'),
                Item::Rule | Item::At(_, true) if self.t.depth() > MAX_DEPTH || full() => self.t.leave(),
                Item::At(..) if r.len() > LONG => {}
                Item::Rule => {
                    let v = parse_values(&self.css[r.clone()]);
                    let list = at.up.map_or_else(|| parse_selector_list(&v), |u| parse_nested(&v, u.1));
                    match list {
                        Some(l) => self.style(span(r), at.up.map_or(u32::MAX, |u| u.0), &l, at),
                        None => self.t.leave(),
                    }
                }
                Item::At(name, block) => self.at_rule(&name, r, block, at),
            }
        }
        bang
    }

    /// Il blocco di una regola, con quelle che contiene.
    fn style(&mut self, names: Span, up: u32, list: &[Selector], at: At) {
        let (rule, a) = (self.s.rules.len() as u32, self.t.here() as u32);
        self.s.rules.push(StyleRule { names, body: (a, a), up, cond: at.cond, layer: at.layer, imp: false, ready: OnceCell::new() });
        for (sel, s) in (0..=u16::MAX).zip(list) {
            s.stirred(State::Hover, &mut self.s.live[0]);
            s.stirred(State::Active, &mut self.s.live[1]);
            let kind = s.pseudo_element.as_ref().map(|p| PSEUDO.iter().position(|k| k == p));
            if kind == Some(None) {
                continue;
            }
            let own = |f: fn(&Simple) -> Option<u32>| s.parts[0].0.iter().find_map(f);
            let key = own(|x| if let Simple::Id(v) = x { Some(token_hash(2, v)) } else { None })
                .or_else(|| own(|x| if let Simple::Class(v) = x { Some(token_hash(1, v)) } else { None }))
                .or_else(|| own(|x| if let Simple::Type(v) = x { Some(token_hash(0, v)) } else { None }));
            let (a, b, c) = s.specificity();
            let spec = a.min(1023) << 20 | b.min(1023) << 10 | c.min(1023);
            self.s.entries.push(Entry { key: key.unwrap_or(0), rule, sel, kind: kind.flatten().map(|k| k as u8), spec, mask: s.ancestors() });
        }
        let imp = self.rules(At { up: Some((rule, list)), ..at });
        let r = &mut self.s.rules[rule as usize];
        (r.body.1, r.imp) = (self.t.last() as u32, imp);
    }

    /// Il blocco di una regola di gruppo; dentro una regola di stile, le sue dichiarazioni sono di quella.
    fn group(&mut self, at: At) {
        match at.up {
            Some((id, list)) => {
                let StyleRule { names, up, .. } = self.s.rules[id as usize];
                self.style(names, up, list, at);
            }
            None => {
                self.rules(at);
            }
        }
    }

    fn at_rule(&mut self, name: &str, r: Range<usize>, block: bool, at: At) {
        let css = self.css;
        let head = || parse_values(&css[r.clone()]);
        match (name, block) {
            ("media" | "container", true) => {
                // la stessa condizione torna spesso, a poche regole di distanza
                let (conds, container) = (&mut self.s.conds, name == "container");
                let old = conds.iter().enumerate().skip(1).rev().take(64).find(|(_, c)| c.parent == at.cond && c.container == container && css[c.text.0 as usize..c.text.1 as usize] == css[r.clone()]);
                let cond = old.map(|o| o.0).unwrap_or_else(|| {
                    conds.push(Cond { parent: at.cond, container, text: span(r.clone()), prelude: head() });
                    conds.len() - 1
                });
                self.group(At { cond: cond as u32, ..at });
            }
            ("supports", true) if supports(&head()) => self.group(at),
            ("scope", true) => self.group(at),
            ("layer", false) => {
                for part in head().split(|c| *c == Cv::Tok(Tok::Comma)) {
                    self.s.layer(at.layer, &layer_name(part));
                }
            }
            ("layer", true) => {
                let n = layer_name(&head());
                let n = if n.is_empty() { alloc::format!("\0{}", self.s.layers.len()) } else { n };
                let layer = self.s.layer(at.layer, &n);
                self.group(At { layer, ..at });
            }
            ("property", true) => {
                let a = self.t.here();
                self.t.leave();
                let Some(name) = word(&head()).filter(|n| n.starts_with("--")) else { return };
                let (mut inh, mut init, mut typed) = (true, None, false);
                for d in parse_declarations(&css[a..self.t.last()]) {
                    match d.name.as_str() {
                        "inherits" => inh = word(&d.value).as_deref() != Some("false"),
                        "initial-value" => init = Some(Rc::new(d.value)),
                        "syntax" => typed = word(&d.value).is_some_and(|s| s.trim() != "*"),
                        _ => {}
                    }
                }
                if self.s.props.len() < 5000 {
                    self.s.props.push((name, inh, init, typed));
                }
            }
            ("keyframes" | "-webkit-keyframes", true) => {
                let a = self.t.here();
                self.t.leave();
                let Some(name) = word(&head()) else { return };
                self.s.frames.push((name, span(a..self.t.last()), OnceCell::new()));
            }
            (_, true) => self.t.leave(),
            _ => {}
        }
    }
}

fn word(v: &[Cv]) -> Option<String> {
    v.iter().find_map(|c| match c {
        Cv::Tok(Tok::Ident(n) | Tok::Str(n)) => Some(n.clone()),
        _ => None,
    })
}

fn layer_name(v: &[Cv]) -> String {
    v.iter().filter_map(|c| match c { Cv::Tok(Tok::Ident(n)) => Some(n.as_str()), Cv::Tok(Tok::Delim('.')) => Some("."), _ => None }).collect()
}

/// Gli indirizzi di `@import` in testa a un foglio, con la loro condizione di `@media` (chi carica la rispetta).
pub fn imports(css: &str) -> Vec<(String, Vec<Cv>)> {
    let url = |c: &Cv| match c {
        Cv::Tok(Tok::Str(s) | Tok::Url(s)) => Some(s.clone()),
        Cv::Func(f, a) if f == "url" => word(a),
        _ => None,
    };
    let other = |c: &Cv| matches!(c, Cv::Func(f, _) if f == "layer" || f == "supports") || matches!(c, Cv::Tok(Tok::Ident(i)) if i == "layer");
    let (mut t, mut out) = (Tokenizer::new(css), Vec::new());
    while let Some((Item::At(name, false), r)) = t.item(false) {
        match name.as_str() {
            "import" if r.len() < LONG => {
                let v = parse_values(&css[r]);
                let Some((i, u)) = v.iter().enumerate().find_map(|(i, c)| Some((i, url(c)?))) else { continue };
                out.push((u, v[i + 1..].iter().filter(|c| !other(c)).cloned().collect()));
            }
            "import" | "charset" | "layer" => {}
            _ => break,
        }
    }
    out
}

/// I fotogrammi scritti in un `@keyframes`, in ordine.
fn frames(css: &str, free: Free, old: bool) -> Vec<Key> {
    let (mut t, mut keys) = (Tokenizer::new(css), Vec::<Key>::new());
    while let Some((it, r)) = t.item(false) {
        if !free.room(keys.len() * 128 + r.len().min(LONG) * HEAD) {
            break;
        }
        let a = t.here();
        match it {
            Item::Rule => t.leave(),
            Item::At(_, true) => {
                t.leave();
                continue;
            }
            _ => continue,
        }
        // qui `!important` non vale
        let mut decls = declared(&css[a..t.last()], free, old);
        decls.retain(|d| !d.imp);
        let ease = decls.iter().rev().find(|d| d.id == P::AnimationTiming).and_then(|d| Ease::parse(single(&d.value)?));
        let decls = Rc::new(decls);
        for c in &parse_values(if r.len() < LONG { &css[r] } else { "" }) {
            let at = match c {
                Cv::Tok(Tok::Percentage(p)) if (0.0..=100.0).contains(p) => *p as f64 / 100.0,
                Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("from") => 0.0,
                Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("to") => 1.0,
                _ => continue,
            };
            keys.push(Key { at, ease: ease.clone(), decls: decls.clone() });
        }
    }
    // chi è scritto due volte vale per tutte e due
    keys.sort_by(|a, b| a.at.total_cmp(&b.at));
    keys.dedup_by(|b, a| {
        let same = a.at == b.at;
        if same {
            Rc::make_mut(&mut a.decls).extend(b.decls.iter().cloned());
            a.ease = b.ease.take().or(a.ease.take());
        }
        same
    });
    keys
}
