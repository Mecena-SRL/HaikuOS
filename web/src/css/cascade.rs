//! Cascata, ereditarietà e valori calcolati (CSS Cascade 5).
//!
//! Ordine: origine e importanza (UA < autore < `style` < autore !important < `style` !important < UA
//! !important), poi strati (`@layer`), specificità e ordine di apparizione. Le regole stanno in un
//! indice per id, classe e tipo del soggetto, con un filtro sugli antenati; gli elementi con lo
//! stesso genitore e le stesse regole condividono lo stesso stile calcolato.

pub use super::media::{media_matches, Viewport};
pub use super::props::rotation;
pub use super::style::*;
use super::media::{container_matches, container_name, supports};
use super::motion::Ease;
use super::play::{Fx, Key, Moves};
use super::props::{apply, compile, expand, global, Decl, P};
use super::selector::{bloom, parse_nested, parse_selector_list, sibling_index, token_hash, MatchState, Matcher, Selector, Simple, State};
use super::syntax::{parse_block, parse_declarations, parse_rule_list, parse_stylesheet, parse_values, Cv, Rule, Tok};
use super::values::{keyword, single, UnitCtx};
use crate::dom::{Document, Element, Namespace, NodeData, NodeId};
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// --- Fogli di stile -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

#[derive(Debug, Clone)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub decls: Rc<Vec<Decl>>,
    /// Condizione (indice in `conds`, 0 = sempre) e strato (indice in `layers`, 0 = nessuno).
    cond: u32,
    layer: u32,
}

/// `@media` o `@container`, valida solo insieme a quella che la contiene.
#[derive(Debug, Clone)]
struct Cond {
    parent: u32,
    container: bool,
    prelude: Vec<Cv>,
}

#[derive(Debug, Clone)]
pub struct Stylesheet {
    pub origin: Origin,
    pub rules: Vec<StyleRule>,
    /// URL di `@import` da caricare, con la loro condizione di `@media` (chi carica la rispetta).
    pub imports: Vec<(String, Vec<Cv>)>,
    /// `@keyframes`.
    pub keyframes: Vec<(String, Rc<Vec<Key>>)>,
    conds: Vec<Cond>,
    /// Nomi completi degli strati in ordine di apparizione (`a`, `a.b`); il primo è vuoto.
    layers: Vec<String>,
    /// `@property`: nome, si eredita, valore iniziale, di un tipo che si mescola.
    props: Vec<(String, bool, Option<Rc<Vec<Cv>>>, bool)>,
}

/// Dove ci si trova dentro un foglio: condizione, strato, selettori della regola che contiene.
#[derive(Clone, Copy)]
struct At<'a> {
    cond: u32,
    layer: u32,
    parents: Option<&'a [Selector]>,
}

impl Stylesheet {
    pub fn parse(css: &str, origin: Origin) -> Self {
        Self::parse_media(css, origin, None)
    }

    /// Foglio con l'attributo `media` di `<link>` o `<style>`.
    pub fn parse_media(css: &str, origin: Origin, media: Option<&str>) -> Self {
        let mut s = Stylesheet { origin, rules: Vec::new(), imports: Vec::new(), keyframes: Vec::new(), conds: Vec::new(), layers: alloc::vec![String::new()], props: Vec::new() };
        s.conds.push(Cond { parent: 0, container: false, prelude: media.map(parse_values).unwrap_or_default() });
        s.add_rules(parse_stylesheet(css), At { cond: 0, layer: 0, parents: None });
        s
    }

    fn layer(&mut self, parent: u32, name: &str) -> u32 {
        let mut full = self.layers[parent as usize].clone();
        let mut last = parent;
        // Anche gli strati che contengono (`a` di `a.b`) prendono il loro posto.
        for part in name.split('.') {
            if !full.is_empty() {
                full.push('.');
            }
            full.push_str(part);
            last = match self.layers.iter().position(|l| *l == full) {
                Some(i) => i as u32,
                None => {
                    self.layers.push(full.clone());
                    self.layers.len() as u32 - 1
                }
            };
        }
        last
    }

    fn push(&mut self, selectors: Vec<Selector>, decls: Vec<Decl>, at: At) {
        if !decls.is_empty() {
            self.rules.push(StyleRule { selectors, decls: Rc::new(decls), cond: at.cond, layer: at.layer });
        }
    }

    fn add_rules(&mut self, rules: Vec<Rule>, at: At) {
        for r in rules {
            match r {
                Rule::Style { prelude, decls, rules } => {
                    let sel = match at.parents {
                        Some(p) => parse_nested(&prelude, p),
                        None => parse_selector_list(&prelude),
                    };
                    if let Some(sel) = sel {
                        self.push(sel.clone(), compile(decls), at);
                        if !rules.is_empty() {
                            self.add_rules(rules, At { parents: Some(&sel), ..at });
                        }
                    }
                }
                Rule::At { name, prelude, block } => self.at_rule(&name, prelude, block, at),
            }
        }
    }

    /// Contenuto di una at-rule di gruppo: regole o, dentro una regola, dichiarazioni per il genitore.
    fn group(&mut self, block: Vec<Cv>, at: At) {
        match at.parents {
            Some(p) => {
                let (decls, rules) = parse_block(block);
                self.push(p.to_vec(), compile(decls), at);
                self.add_rules(rules, at);
            }
            None => self.add_rules(parse_rule_list(block), at),
        }
    }

    fn at_rule(&mut self, name: &str, prelude: Vec<Cv>, block: Option<Vec<Cv>>, at: At) {
        let word = |v: &[Cv]| v.iter().find_map(|c| match c { Cv::Tok(Tok::Ident(n) | Tok::Str(n)) => Some(n.clone()), _ => None });
        match (name, block) {
            ("media" | "container", Some(b)) => {
                self.conds.push(Cond { parent: at.cond, container: name == "container", prelude });
                let cond = self.conds.len() as u32 - 1;
                self.group(b, At { cond, ..at });
            }
            ("supports", Some(b)) => {
                if supports(&prelude) {
                    self.group(b, at);
                }
            }
            ("starting-style" | "-moz-document", _) => {}
            ("scope", Some(b)) => self.group(b, at),
            ("layer", None) => {
                for part in prelude.split(|c| *c == Cv::Tok(Tok::Comma)) {
                    self.layer(at.layer, &layer_name(part));
                }
            }
            ("layer", Some(b)) => {
                let n = layer_name(&prelude);
                let n = if n.is_empty() { alloc::format!("\0{}", self.layers.len()) } else { n };
                let layer = self.layer(at.layer, &n);
                self.group(b, At { layer, ..at });
            }
            ("property", Some(b)) => {
                let Some(name) = word(&prelude).filter(|n| n.starts_with("--")) else { return };
                let (mut inh, mut init, mut typed) = (true, None, false);
                for d in parse_block(b).0 {
                    match d.name.as_str() {
                        "inherits" => inh = word(&d.value).as_deref() != Some("false"),
                        "initial-value" => init = Some(Rc::new(d.value)),
                        "syntax" => typed = word(&d.value).is_some_and(|s| s.trim() != "*"),
                        _ => {}
                    }
                }
                self.props.push((name, inh, init, typed));
            }
            ("keyframes" | "-webkit-keyframes", Some(b)) => {
                let Some(name) = word(&prelude) else { return };
                let mut keys: Vec<Key> = Vec::new();
                for r in parse_rule_list(b) {
                    let Rule::Style { prelude, decls, .. } = r else { continue };
                    // qui `!important` non vale
                    let decls = compile(decls.into_iter().filter(|d| !d.important).collect());
                    let ease = decls.iter().rev().find(|d| d.id == P::AnimationTiming).and_then(|d| Ease::parse(single(&d.value)?));
                    for c in &prelude {
                        let at = match c {
                            Cv::Tok(Tok::Percentage(p)) if (0.0..=100.0).contains(p) => *p as f64 / 100.0,
                            Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("from") => 0.0,
                            Cv::Tok(Tok::Ident(k)) if k.eq_ignore_ascii_case("to") => 1.0,
                            _ => continue,
                        };
                        match keys.iter_mut().find(|k| k.at == at) {
                            Some(k) => {
                                Rc::make_mut(&mut k.decls).extend(decls.iter().cloned());
                                k.ease = ease.clone().or(k.ease.take());
                            }
                            None => keys.push(Key { at, ease: ease.clone(), decls: Rc::new(decls.clone()) }),
                        }
                    }
                }
                keys.sort_by(|a, b| a.at.total_cmp(&b.at));
                self.keyframes.retain(|k| k.0 != name);
                self.keyframes.push((name, Rc::new(keys)));
            }
            ("import", None) => {
                let is_url = |c: &Cv| match c {
                    Cv::Tok(Tok::Str(s) | Tok::Url(s)) => Some(s.clone()),
                    Cv::Func(f, a) if f == "url" => word(a),
                    _ => None,
                };
                if let Some(i) = prelude.iter().position(|c| is_url(c).is_some()) {
                    let rest = prelude[i + 1..].iter().filter(|c| !matches!(c, Cv::Func(f, _) if f == "layer" || f == "supports") && !matches!(c, Cv::Tok(Tok::Ident(i)) if i == "layer")).cloned().collect();
                    self.imports.extend(is_url(&prelude[i]).map(|u| (u, rest)));
                }
            }
            _ => {}
        }
    }
}

fn layer_name(v: &[Cv]) -> String {
    v.iter().filter_map(|c| match c { Cv::Tok(Tok::Ident(n)) => Some(n.as_str()), Cv::Tok(Tok::Delim('.')) => Some("."), _ => None }).collect()
}

macro_rules! svg_css {
    () => {
        "svg, symbol, marker, pattern { overflow: hidden; }
g, path, circle, ellipse, rect, line, polyline, polygon, text, tspan, use, image { transform-origin: 0 0; }"
    };
}

/// Foglio di sistema per gli elementi SVG, nella pagina e nei file.
pub const SVG_CSS: &str = svg_css!();

/// Foglio dello user agent, dal capitolo "Rendering" dello standard HTML (§15), ridotto.
pub const UA_CSS: &str = concat!(r#"
html, address, blockquote, body, center, dialog, div, figure, figcaption, footer, form, header, hr,
legend, listing, main, p, plaintext, pre, search, xmp, article, aside, h1, h2, h3, h4, h5, h6, hgroup,
nav, section, dir, dd, dl, dt, menu, ol, ul, details, summary, fieldset, optgroup { display: block; }
head, script, style, title, meta, link, base, template, area, datalist, noembed, noframes, param, rp,
[hidden], input[type=hidden], dialog:not([open]) { display: none; }
details:not([open]) > :not(summary) { display: none !important; }
li { display: list-item; }
table { display: table; border-spacing: 2px; border-collapse: separate; box-sizing: border-box; text-indent: 0; }
caption { display: table-caption; text-align: center; }
thead { display: table-header-group; }
tbody { display: table-row-group; }
tfoot { display: table-footer-group; }
col, colgroup { display: table-column; }
tr { display: table-row; }
td, th { display: table-cell; padding: 1px; }
thead, tbody, tfoot, table > tr { vertical-align: middle; }
tr, td, th { vertical-align: inherit; }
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
a:link { color: #0000ee; text-decoration: underline; cursor: pointer; }
summary { display: list-item; list-style: disclosure-closed inside; cursor: default; }
details[open] > summary { list-style-type: disclosure-open; }
pre, code, kbd, samp, tt, listing, xmp, plaintext { font-family: monospace; }
pre, listing, xmp, plaintext { white-space: pre; }
textarea { white-space: pre-wrap; }
textarea[wrap=off] { white-space: pre; }
:focus-visible { outline: 2px solid #0b57d0; }
small { font-size: smaller; }
big { font-size: larger; }
sub, sup { font-size: smaller; }
sub { vertical-align: sub; }
sup { vertical-align: super; }
center { text-align: -webkit-center; }
mark { background-color: yellow; color: black; }
hr { border: 1px solid; border-color: #9a9a9a #eee #eee #9a9a9a; margin: .5em auto; color: gray; overflow: hidden; }
fieldset { border: 2px groove #c0c0c0; margin: 0 2px; padding: .35em .75em .625em; min-width: min-content; }
legend { padding: 0 2px; }
img, input, button, select, textarea, video, canvas, iframe, object, embed, svg { display: inline-block; }
iframe { border: 2px inset #c0c0c0; }
dialog { position: absolute; left: 0; right: 0; width: fit-content; margin: auto; border: 2px solid black; padding: 1em; background-color: white; color: black; }
dialog:modal { position: fixed; top: 0; bottom: 0; height: fit-content; max-width: calc(100% - 38px); max-height: calc(100% - 38px); overflow: auto; }
[popover]:not(:popover-open):not(dialog[open]) { display: none; }
[popover] { position: fixed; inset: 0; width: fit-content; height: fit-content; margin: auto; border: solid; padding: .25em; overflow: auto; color: black; background-color: white; }
input, button, select, textarea { font: 13.333px sans-serif; letter-spacing: normal; word-spacing: normal; text-transform: none; text-indent: 0; text-shadow: none; text-align: start; cursor: default; }
input, textarea { cursor: text; }
button, select, input:is([type=submit], [type=button], [type=reset], [type=checkbox], [type=radio], [type=search], [type=color]) { box-sizing: border-box; }
input, button, select, textarea { border: 2px -hk-control #767676; padding: 1px 2px; border-radius: 3px; background-color: white; color: black; }
button, input[type=submit], input[type=button], input[type=reset] { background-color: #efefef; padding: 1px 6px; text-align: center; }
select { border-width: 1px; padding: 0; }
select[multiple], select[size]:not([size="0"], [size="1"]) { vertical-align: text-bottom; }
textarea { border-width: 1px; padding: 2px; font-family: monospace; }
input[type=checkbox], input[type=radio] { border: 0; padding: 0; margin: 3px 3px 3px 4px; background: none; }
input[type=radio] { margin: 3px 3px 0 5px; }
input[type=file], input[type=image], input[type=range] { border: 0; padding: 0; background: none; cursor: default; }
input[type=range] { margin: 2px; }
progress, meter { vertical-align: -.2em; }
nobr { white-space: nowrap; }
"#, svg_css!());

// --- Cascata --------------------------------------------------------------------------------------

/// Risultato della cascata: uno stile per elemento, condiviso fra elementi uguali. Mancano gli
/// elementi dentro un `display: none`.
pub struct Styles {
    pub styles: Vec<Option<Rc<ComputedStyle>>>,
    /// Elementi SVG con un nome, anche quelli che non si vedono.
    pub ids: BTreeMap<String, NodeId>,
    /// Per ogni `<use>`, gli stili di quello a cui rimanda.
    pub uses: BTreeMap<NodeId, Shadow>,
    /// `::marker` (2), `::placeholder` (3) e `::-webkit-scrollbar` (4), dove una regola li tocca; `::before` (0) e
    /// `::after` (1) se non si vedono.
    pub extra: BTreeMap<(NodeId, u8), Rc<ComputedStyle>>,
    /// Stile iniziale, per ciò che non ha un elemento suo.
    pub plain: ComputedStyle,
    /// Caselle aggiunte al documento per `::before` e `::after`: nodo, elemento, è `::after`.
    pub made: Vec<(NodeId, NodeId, bool)>,
}

impl Default for Styles {
    fn default() -> Self {
        Styles { styles: Vec::new(), ids: BTreeMap::new(), uses: BTreeMap::new(), extra: BTreeMap::new(), plain: ComputedStyle::initial(), made: Vec::new() }
    }
}

/// Copia di una parte di SVG messa da un `<use>`: gli elementi sono gli stessi, gli stili ereditano
/// da lui.
#[derive(Default)]
pub struct Shadow {
    pub styles: BTreeMap<NodeId, Rc<ComputedStyle>>,
    pub uses: BTreeMap<NodeId, Shadow>,
}

/// Elemento a cui rimanda un `<use>` (o una sfumatura che ne copia un'altra).
pub fn href_id(e: &Element) -> Option<&str> {
    e.attr("href").or_else(|| e.attr("xlink:href"))?.trim().strip_prefix('#')
}

/// Quello che il `<use>` `n` copia; chi rimanda a un proprio antenato non si disegna.
fn aim(m: &Matcher, st: &Styles, n: NodeId) -> Option<NodeId> {
    let t = *st.ids.get(href_id(m.doc.element(n)?)?)?;
    (!core::iter::successors(Some(n), |&p| m.doc.parent(p)).any(|p| p == t)).then_some(t)
}

impl Styles {
    pub fn get(&self, n: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(n)?.as_deref()
    }
}

/// Fogli `<style>` del documento, in ordine (i `<link>` vanno caricati da chi chiama).
pub fn document_stylesheets(doc: &Document) -> Vec<Rc<Stylesheet>> {
    doc.find_all_in(Document::ROOT, "style").into_iter().map(|n| Rc::new(Stylesheet::parse_media(&doc.text_content(n), Origin::Author, doc.element(n).and_then(|e| e.attr("media"))))).collect()
}

const PSEUDO: [&str; 5] = ["before", "after", "marker", "placeholder", "-webkit-scrollbar"];

/// Selettore nell'indice: regola, posizione nella lista, specificità, antenati richiesti.
#[derive(Clone, Copy)]
struct Entry {
    rule: u32,
    sel: u32,
    spec: u32,
    mask: u128,
}

/// Selettori raggruppati per la chiave del composto soggetto (id, classe o tipo).
#[derive(Default)]
struct Index {
    by: BTreeMap<u32, Vec<Entry>>,
    any: Vec<Entry>,
}

/// Regola in vigore: foglio, posizione, livello (0 = UA, poi gli strati, `u32::MAX` = fuori dagli
/// strati), se ha dichiarazioni `!important`, condizione di `@container` da valutare sull'elemento.
struct Active {
    sheet: u32,
    rule: u32,
    level: u32,
    imp: bool,
    container: u32,
}

/// Stile già calcolato per un genitore e un elenco di regole, con quello che serve a rifarlo.
#[derive(Clone)]
pub struct Shared {
    parent: Rc<ComputedStyle>,
    order: Vec<u32>,
    extra: String,
    /// Dichiarazioni degli attributi, e di `style`.
    own: [Vec<Decl>; 2],
    root_font: f32,
    is_root: bool,
    pub style: Rc<ComputedStyle>,
}

type Cache = BTreeMap<u64, Vec<Rc<Shared>>>;

/// Provenienze che non sono regole di un foglio, nell'elenco ordinato (`regola << 1 | important`).
const HINTS: u32 = 0xffff_fff0;
const INLINE: u32 = 0xffff_fff2;

/// Priorità di una regola trovata: rango, strato, specificità, ordine; poi la provenienza.
type Hit = (u8, u32, u32, u32, u32);

/// Motore degli stili di una pagina: si tiene fra un ricalcolo e l'altro (cambia solo con i fogli o
/// con la finestra).
pub struct StyleEngine {
    sheets: Vec<Rc<Stylesheet>>,
    vp: Viewport,
    rules: Vec<Active>,
    normal: Index,
    pseudo: Index,
    /// Pseudo-elementi per cui esiste almeno una regola.
    kinds: [bool; 5],
    /// Composti con `:hover` e con `:active`.
    live: [Vec<Vec<Simple>>; 2],
    init: Rc<ComputedStyle>,
    /// Proprietà registrate che non si ereditano, con il valore iniziale.
    fixed: Vec<(String, Option<Rc<Vec<Cv>>>)>,
    /// Proprietà registrate con un tipo.
    typed: Vec<String>,
    cache: Cache,
    cached: usize,
    /// Interno dei contenitori (`container-type`), dall'ultima impaginazione.
    pub containers: BTreeMap<NodeId, (f32, f32)>,
    /// Stile in comune e stile con le sue misure di ogni contenitore: chi sta dentro eredita dal secondo.
    rooms: BTreeMap<NodeId, (Rc<Shared>, Rc<Shared>)>,
}

impl StyleEngine {
    pub fn new(sheets: Vec<Rc<Stylesheet>>, vp: Viewport) -> Self {
        let mut init = ComputedStyle::initial();
        let (mut custom, mut fixed, mut typed) = (Custom::new(), Vec::new(), Vec::new());
        for (name, inh, v, t) in sheets.iter().flat_map(|s| &s.props) {
            typed.retain(|n| n != name);
            typed.extend(t.then(|| name.clone()));
            if let Some(v) = v {
                custom.insert(name.clone(), v.clone());
            }
            if !inh {
                fixed.retain(|(n, _)| n != name);
                fixed.push((name.clone(), v.clone()));
            }
        }
        init.custom = Rc::new(custom);
        init.room = (vp.width, vp.height);
        let mut e = StyleEngine {
            sheets, vp, rules: Vec::new(), normal: Index::default(), pseudo: Index::default(), kinds: [false; 5], live: Default::default(),
            init: Rc::new(init), fixed, typed, cache: BTreeMap::new(), cached: 0, containers: BTreeMap::new(), rooms: BTreeMap::new(),
        };
        e.index();
        e
    }

    pub fn viewport(&self) -> Viewport {
        self.vp
    }

    fn index(&mut self) {
        // Ordine degli strati, comune a tutti i fogli: prima quelli interni, poi chi li contiene.
        fn visit(names: &[String], prefix: &str, out: &mut Vec<String>) {
            for n in names {
                let child = match prefix {
                    "" => !n.contains('.'),
                    p => n.strip_prefix(p).and_then(|r| r.strip_prefix('.')).is_some_and(|r| !r.contains('.')),
                };
                if child && !n.is_empty() {
                    visit(names, n, out);
                    out.push(n.clone());
                }
            }
        }
        // Gli strati senza nome sono diversi in ogni foglio.
        let own = |i: usize, l: &str| if l.starts_with('\0') { alloc::format!("{i}{l}") } else { l.to_string() };
        let (mut names, mut ranked) = (Vec::new(), Vec::new());
        for (i, sh) in self.sheets.iter().enumerate() {
            for l in &sh.layers {
                let l = own(i, l);
                if !names.contains(&l) {
                    names.push(l);
                }
            }
        }
        visit(&names, "", &mut ranked);
        for (si, sh) in self.sheets.iter().enumerate() {
            let levels: Vec<u32> = sh.layers.iter().map(|l| if l.is_empty() { u32::MAX } else { ranked.iter().position(|r| *r == own(si, l)).unwrap_or(0) as u32 + 1 }).collect();
            // Condizioni della pagina valutate adesso; quelle dei contenitori restano da guardare.
            let mut ok: Vec<(bool, u32)> = Vec::new();
            for (i, c) in sh.conds.iter().enumerate() {
                let (up, dynamic) = if i == 0 { (true, 0) } else { ok[c.parent as usize] };
                ok.push(if c.container { (up, i as u32) } else { (up && media_matches(&c.prelude, self.vp), dynamic) });
            }
            for (ri, r) in sh.rules.iter().enumerate() {
                let (on, container) = ok[r.cond as usize];
                if !on {
                    continue;
                }
                let level = if sh.origin == Origin::UserAgent { 0 } else { levels[r.layer as usize] };
                let rule = self.rules.len() as u32;
                self.rules.push(Active { sheet: si as u32, rule: ri as u32, level, imp: r.decls.iter().any(|d| d.imp), container });
                for (i, sel) in r.selectors.iter().enumerate() {
                    sel.stirred(State::Hover, &mut self.live[0]);
                    sel.stirred(State::Active, &mut self.live[1]);
                    let ix = match &sel.pseudo_element {
                        None => &mut self.normal,
                        Some(p) => match PSEUDO.iter().position(|k| k == p) {
                            Some(k) => {
                                self.kinds[k] = true;
                                &mut self.pseudo
                            }
                            None => continue,
                        },
                    };
                    let (a, b, c) = sel.specificity();
                    let e = Entry { rule, sel: i as u32, spec: a.min(1023) << 20 | b.min(1023) << 10 | c.min(1023), mask: sel.ancestors() };
                    let last = &sel.parts[0].0;
                    let key = last.iter().find_map(|x| match x { Simple::Id(v) => Some(token_hash(2, v)), _ => None })
                        .or_else(|| last.iter().find_map(|x| match x { Simple::Class(v) => Some(token_hash(1, v)), _ => None }))
                        .or_else(|| last.iter().find_map(|x| match x { Simple::Type(v) => Some(token_hash(0, v)), _ => None }));
                    match key {
                        Some(k) => ix.by.entry(k).or_default().push(e),
                        None => ix.any.push(e),
                    }
                }
            }
        }
    }

    /// Il puntatore che arriva su questi elementi o li lascia (con `press`: il tasto) può cambiare qualche stile?
    pub fn reacts(&self, doc: &Document, state: &MatchState, nodes: &[NodeId], press: bool) -> bool {
        let with = |v: &[NodeId]| {
            let mut s = state.clone();
            *(if press { &mut s.active } else { &mut s.hover }) = v.to_vec();
            s
        };
        let (on, off) = (with(nodes), with(&[]));
        let (on, off) = (Matcher::new(doc, &on), Matcher::new(doc, &off));
        self.live[press as usize].iter().any(|c| nodes.iter().any(|n| on.compound(c, *n) != off.compound(c, *n)))
    }

    /// Le condizioni di `@container` valgono per l'elemento? Si guarda il contenitore più vicino.
    fn container_ok(&self, doc: &Document, st: &Styles, n: NodeId, sheet: &Stylesheet, mut c: u32) -> bool {
        while c != 0 {
            let cond = &sheet.conds[c as usize];
            if cond.container {
                let name = container_name(&cond.prelude);
                let mut cur = doc.parent(n);
                while let Some(p) = cur {
                    if st.get(p).is_some_and(|s| s.container > 0 && name.map_or(true, |w| s.container_name.iter().any(|x| x == w))) {
                        break;
                    }
                    cur = doc.parent(p);
                }
                let Some(p) = cur else { return false };
                let size = self.containers.get(&p).map_or(self.vp, |s| Viewport { width: s.0, height: s.1 });
                if !container_matches(&cond.prelude, size) {
                    return false;
                }
            }
            c = cond.parent;
        }
        true
    }

    /// Regole che riguardano l'elemento (o un suo pseudo-elemento), con la loro priorità.
    fn find(&self, m: &Matcher, st: &Styles, e: &Element, n: NodeId, anc: u128, pseudo: Option<usize>, hits: &mut Vec<Hit>) {
        let ix = if pseudo.is_some() { &self.pseudo } else { &self.normal };
        let mut run = |l: &[Entry]| {
            for x in l.iter().filter(|x| x.mask & !anc == 0) {
                let r = &self.rules[x.rule as usize];
                let sheet = &self.sheets[r.sheet as usize];
                let sel = &sheet.rules[r.rule as usize].selectors[x.sel as usize];
                let ok = match pseudo {
                    None => m.matches(sel, n),
                    Some(k) => m.matches_pseudo(sel, n, PSEUDO[k]),
                };
                if !ok || (r.container != 0 && !self.container_ok(m.doc, st, n, sheet, r.container)) {
                    continue;
                }
                let ua = r.level == 0;
                hits.push((if ua { 0 } else { 2 }, r.level, x.spec, x.rule, x.rule << 1));
                if r.imp {
                    // Fra le importanti gli strati contano al contrario.
                    hits.push((if ua { 7 } else { 5 }, u32::MAX - r.level, x.spec, x.rule, x.rule << 1 | 1));
                }
            }
        };
        run(&ix.any);
        let mut key = |k: u32| {
            if let Some(l) = ix.by.get(&k) {
                run(l);
            }
        };
        key(token_hash(0, &e.name));
        if let Some(id) = e.id() {
            key(token_hash(2, id));
        }
        for c in e.attr("class").unwrap_or("").split_ascii_whitespace() {
            key(token_hash(1, c));
        }
    }

    /// Stile per un elenco ordinato di provenienze, dalla memoria se è già stato calcolato.
    fn style(&self, cache: &mut Cache, order: Vec<u32>, hints: String, inline: &str, parent: &Rc<ComputedStyle>, root_font: f32, is_root: bool) -> (Rc<Shared>, bool) {
        let mut extra = hints;
        let split = extra.len();
        extra.push_str(inline);
        let mut h = Rc::as_ptr(parent) as usize as u64 ^ (split as u64) << 48;
        for x in order.iter().copied().chain(extra.bytes().map(u32::from)) {
            h = (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        let slot = cache.entry(h).or_default();
        if let Some(s) = slot.iter().find(|s| Rc::ptr_eq(&s.parent, parent) && s.order == order && s.extra == extra) {
            return (s.clone(), false);
        }
        let own = [&extra[..split], &extra[split..]].map(|t| compile(parse_declarations(t)));
        let mut new = Shared { parent: parent.clone(), order, extra, own, root_font, is_root, style: self.init.clone() };
        new.style = Rc::new(self.again(&new, parent, &[], None));
        let new = Rc::new(new);
        slot.push(new.clone());
        (new, true)
    }

    /// Le dichiarazioni di uno stile, dalla più debole; vero = del foglio di sistema.
    fn list<'a>(&'a self, sh: &'a Shared) -> Vec<(&'a Decl, bool)> {
        let mut list: Vec<(&Decl, bool)> = Vec::new();
        for &o in &sh.order {
            let imp = o & 1 == 1;
            let (l, ua): (&[Decl], bool) = match o & !1 {
                HINTS => (&sh.own[0], false),
                INLINE => (&sh.own[1], false),
                r if r > HINTS - 32 => continue,
                r => {
                    let a = &self.rules[(r >> 1) as usize];
                    (&self.sheets[a.sheet as usize].rules[a.rule as usize].decls, a.level == 0)
                }
            };
            list.extend(l.iter().filter(|d| d.imp == imp).map(|d| (d, ua)));
        }
        list
    }

    /// Rifà uno stile dentro un altro genitore, con altre dichiarazioni in cima e i valori in movimento.
    pub(super) fn again(&self, sh: &Shared, parent: &ComputedStyle, more: &[Decl], fx: Option<&Fx>) -> ComputedStyle {
        let mut list = self.list(sh);
        list.extend(more.iter().chain(fx.iter().flat_map(|f| &f.vars)).map(|d| (d, false)));
        self.cascade(&list, parent, sh.root_font, sh.is_root, fx)
    }

    /// Un `!important` fissa questa proprietà?
    pub(super) fn hard(&self, sh: &Shared, p: P) -> bool {
        self.list(sh).iter().any(|(d, _)| d.imp && d.id == p)
    }

    pub(super) fn keyframes(&self, name: &str) -> Option<Rc<Vec<Key>>> {
        self.sheets.iter().rev().find_map(|s| s.keyframes.iter().find(|k| k.0 == name)).map(|k| k.1.clone())
    }

    /// Le variabili registrate con un tipo: i loro valori si mescolano.
    pub(super) fn all_typed(&self) -> impl Iterator<Item = &str> {
        self.typed.iter().map(String::as_str)
    }
    pub(super) fn typed(&self, name: &str) -> bool {
        self.typed.iter().any(|n| n == name)
    }

    /// Proprietà personalizzate dell'elemento: quelle del genitore, le registrate che non si
    /// ereditano, quelle dichiarate (con i loro `var()` risolti).
    fn customs(&self, list: &[(&Decl, bool)], parent: &ComputedStyle) -> Rc<Custom> {
        let decls: BTreeMap<&str, &Decl> = list.iter().filter(|(d, _)| d.id == P::Custom).map(|(d, _)| (d.name.as_str(), *d)).collect();
        let same = |a: Option<&Rc<Vec<Cv>>>, b: Option<&Rc<Vec<Cv>>>| match (a, b) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let reset: Vec<_> = self.fixed.iter().filter(|(n, v)| !decls.contains_key(n.as_str()) && !same(parent.custom.get(n), v.as_ref())).collect();
        if reset.is_empty() && decls.values().all(|d| !d.var && same(parent.custom.get(&d.name), Some(&d.value))) {
            return parent.custom.clone();
        }
        let mut out = (*parent.custom).clone();
        for (n, v) in reset {
            match v {
                Some(v) => out.insert(n.clone(), v.clone()),
                None => out.remove(n),
            };
        }
        let mut state = BTreeMap::new();
        for n in decls.keys() {
            self.resolve(n, &decls, &mut out, &mut state);
        }
        Rc::new(out)
    }

    fn resolve<'a>(&self, name: &'a str, decls: &BTreeMap<&'a str, &'a Decl>, out: &mut Custom, state: &mut BTreeMap<&'a str, bool>) {
        match state.get(name) {
            Some(true) => return,
            Some(false) => {
                // Giro chiuso: nessun valore.
                out.remove(name);
                return;
            }
            None => {}
        }
        let d = decls[name];
        state.insert(name, false);
        if d.var {
            let mut refs = Vec::new();
            var_names(&d.value, &mut refs);
            for r in refs {
                if let Some((k, _)) = decls.get_key_value(r) {
                    self.resolve(k, decls, out, state);
                }
            }
            match substitute(&d.value, out) {
                Some(v) => out.insert(name.to_string(), Rc::new(v)),
                None => out.remove(name),
            };
        } else if !global(&d.value) {
            out.insert(name.to_string(), d.value.clone());
        } else if keyword(&d.value, &mut [0; 40]) == "initial" {
            match self.init.custom.get(name) {
                Some(v) => out.insert(name.to_string(), v.clone()),
                None => out.remove(name),
            };
        }
        state.insert(name, true);
    }

    /// Dalle dichiarazioni in ordine di priorità allo stile calcolato; `fx`: i valori in movimento, al loro posto.
    fn cascade(&self, list: &[(&Decl, bool)], parent: &ComputedStyle, root_font: f32, is_root: bool, fx: Option<&Fx>) -> ComputedStyle {
        let custom = self.customs(list, parent);
        let mut win: Vec<Option<Rc<Vec<Cv>>>> = alloc::vec![None; P::LONG.len()];
        let mut hard = alloc::vec![false; if fx.is_some() { P::LONG.len() } else { 0 }];
        let mut set = |id: P, v: Option<Rc<Vec<Cv>>>, ua: bool, imp: bool| {
            // `revert`: il valore del foglio di sistema.
            let v = if !ua && v.as_ref().is_some_and(|v| keyword(v, &mut [0; 40]) == "revert") {
                list.iter().rev().find(|(d, ua)| *ua && d.id == id).map(|(d, _)| d.value.clone())
            } else {
                v
            };
            if id == P::BackgroundPosition {
                win[P::BackgroundPositionX as usize..=P::BackgroundPositionY as usize].fill(None);
            }
            win[id as usize] = v;
            if let Some(h) = hard.get_mut(id as usize) {
                *h = imp;
            }
        };
        for (d, ua) in list {
            match d.id {
                P::Custom => {}
                P::All => P::LONG.iter().for_each(|&p| set(p, Some(d.value.clone()), *ua, d.imp)),
                P::Short => {
                    // Shorthand con `var()`: si apre adesso; se non è valido, le proprietà tornano come non dichiarate.
                    let v = substitute(&d.value, &custom).and_then(|v| expand(&d.name, &v));
                    match v {
                        Some(l) => l.into_iter().for_each(|(p, v)| set(p, Some(Rc::new(v)), *ua, d.imp)),
                        None => expand(&d.name, &unset()).into_iter().flatten().for_each(|(p, _)| set(p, None, *ua, d.imp)),
                    }
                }
                id if d.var => set(id, substitute(&d.value, &custom).map(Rc::new), *ua, d.imp),
                id => set(id, Some(d.value.clone()), *ua, d.imp),
            }
        }
        let mut s = ComputedStyle::inherit_from(&self.init, parent);
        s.custom = custom;
        let mut rf = root_font;
        for (i, &id) in P::LONG.iter().enumerate() {
            if id == P::Display {
                // Da qui `currentcolor` e le em sono note.
                s.border_color = [s.color; 4];
                s.outline.2 = s.color;
                if is_root {
                    rf = s.font_size;
                }
            }
            if let Some(v) = &win[i] {
                let ctx = UnitCtx { font_size: s.font_size, root_font_size: rf, vw: self.vp.width, vh: self.vp.height, room: parent.room };
                let current = matches!(id, P::BorderTopColor | P::BorderRightColor | P::BorderBottomColor | P::BorderLeftColor | P::OutlineColor);
                match keyword(v, &mut [0; 40]) {
                    "inherit" => id.copy(&mut s, parent),
                    "initial" | "unset" | "revert" | "revert-layer" if current => {}
                    "initial" => id.copy(&mut s, &self.init),
                    "unset" | "revert" | "revert-layer" => id.copy(&mut s, if id.inherited() { parent } else { &self.init }),
                    _ => {
                        apply(&mut s, parent, id, v, &ctx);
                    }
                }
            }
            if let Some(f) = fx {
                f.put(id, hard[i], &mut s);
            }
        }
        fixup(&mut s, parent, is_root);
        s.moving = fx.map_or(0, |f| f.moving);
        s
    }

    /// Calcola gli stili di tutti gli elementi; con `moves` si muovono: gli stili sono quelli di questo momento.
    pub fn compute(&mut self, doc: &Document, state: &MatchState, mut moves: Option<&mut Moves>) -> Styles {
        let sib = sibling_index(doc);
        let m = Matcher { doc, state, sib: &sib };
        let mut st = Styles { styles: alloc::vec![None; doc.nodes.len()], ..Styles::default() };
        let mut anc = alloc::vec![0u128; doc.nodes.len()];
        let mut cache = core::mem::take(&mut self.cache);
        if self.cached > 20_000 {
            cache.clear();
            self.cached = 0;
        }
        let quirks = doc.quirks == crate::dom::QuirksMode::Quirks;
        let mut root_font = 16.0;
        let mut uses = Vec::new();
        // Lo stile di ognuno senza movimento, da cui ereditano gli altri senza movimento; chi sente quello di chi lo
        // contiene; e questi già fatti (regole, genitore).
        let mut base: Vec<Option<Rc<Shared>>> = alloc::vec![None; doc.nodes.len()];
        let mut flows = alloc::vec![false; if moves.is_some() { doc.nodes.len() } else { 0 }];
        let mut again: BTreeMap<(usize, usize), Rc<ComputedStyle>> = BTreeMap::new();
        // Visita in ordine di documento: il genitore è sempre calcolato prima dei figli.
        for n in doc.descendants(Document::ROOT) {
            let NodeData::Element(e) = &doc.node(n).data else { continue };
            let up = doc.parent(n).unwrap_or(0);
            let is_root = up == Document::ROOT;
            let svg = e.ns == Namespace::Svg;
            anc[n] = anc[up] | own_tokens(e);
            if let Some(id) = e.id().filter(|_| svg) {
                st.ids.entry(id.into()).or_insert(n);
            }
            let shown = match st.styles[up].clone() {
                // Sfumature e ritagli servono anche dentro un SVG nascosto.
                Some(p) if p.display != Display::None || (svg && e.name != "svg") => p,
                None if is_root => self.init.clone(),
                _ => continue,
            };
            let parent = base[up].as_ref().map_or(&self.init, |b| &b.style).clone();
            let quirk = if quirks && e.name == "table" { QUIRKS_TABLE } else { "" };
            let (mut own, new) = self.element(&m, &st, &mut cache, n, e, anc[up], quirk, &parent, root_font, is_root);
            self.cached += new as usize;
            if own.style.container > 0 {
                own = self.room(n, own);
            }
            let mut style = own.style.clone();
            if let Some(mv) = moves.as_deref_mut() {
                let old = mv.base.get_mut(n).and_then(Option::take);
                let fx = mv.meet(self, (n, 0), &own, old.as_ref(), &shown);
                if let Some(f) = &fx {
                    style = Rc::new(self.again(&own, &shown, &[], Some(f)));
                    flows[n] = flows[up] || f.flows(&style);
                } else if flows[up] {
                    let k = (Rc::as_ptr(&own) as usize, Rc::as_ptr(&shown) as usize);
                    style = again.entry(k).or_insert_with(|| Rc::new(self.again(&own, &shown, &[], None))).clone();
                    flows[n] = true;
                }
                if style.room != own.style.room {
                    Rc::make_mut(&mut style).room = own.style.room;
                }
            }
            base[n] = Some(own);
            if is_root {
                root_font = style.font_size;
            }
            if svg && e.name == "use" && style.display != Display::None {
                uses.push((n, style.clone()));
            }
            st.styles[n] = Some(style);
        }
        // Le copie dei `<use>` hanno un tetto: possono contenersi a catena.
        let mut left = 50_000;
        for (n, style) in uses {
            if let Some(t) = aim(&m, &st, n) {
                let copy = self.copy(&m, &st, &mut cache, &anc, t, &style, root_font, &mut left, 0);
                st.uses.insert(n, copy);
            }
        }
        self.cache = cache;
        if let Some(mv) = moves {
            mv.base = base;
            mv.settle(false);
        }
        // `overflow` della radice (o, se lì è visibile, di `<body>`) vale per la finestra.
        let root = doc.children(Document::ROOT).iter().copied().find(|&n| doc.element(n).is_some_and(|e| e.name == "html"));
        let body = root.and_then(|r| doc.children(r).iter().copied().find(|&n| doc.element(n).is_some_and(|e| e.name == "body")));
        if let Some(n) = root.into_iter().chain(body).find(|&n| st.get(n).is_some_and(|s| s.clips())) {
            st.styles[n].as_mut().map(Rc::make_mut).unwrap().overflow = [0, 0];
        }
        st
    }

    /// Lo stile di un contenitore con le sue misure, per le unità `cq*` di chi ci sta dentro.
    fn room(&mut self, n: NodeId, own: Rc<Shared>) -> Rc<Shared> {
        let (mut room, size) = (own.style.room, self.containers.get(&n).copied().unwrap_or((self.vp.width, self.vp.height)));
        room.0 = size.0;
        if own.style.container == 2 {
            room.1 = size.1;
        }
        match self.rooms.get(&n) {
            Some((o, s)) if Rc::ptr_eq(o, &own) && s.style.room == room => s.clone(),
            _ => {
                let mut s = (*own).clone();
                Rc::make_mut(&mut s.style).room = room;
                let s = Rc::new(s);
                self.rooms.insert(n, (own, s.clone()));
                s
            }
        }
    }

    /// Lo stile di un elemento che `compute` ha saltato perché sta dentro un `display: none`.
    pub fn hidden(&self, doc: &Document, state: &MatchState, st: &Styles, n: NodeId) -> Option<Rc<ComputedStyle>> {
        let sib = sibling_index(doc);
        let m = Matcher { doc, state, sib: &sib };
        let mut line: Vec<NodeId> = core::iter::successors(Some(n), |n| doc.parent(*n)).filter(|n| *n != Document::ROOT).collect();
        let root_font = line.last().and_then(|r| st.get(*r)).map_or(16.0, |s| s.font_size);
        let (mut cache, mut anc, mut up) = (BTreeMap::new(), 0, self.init.clone());
        while let Some(n) = line.pop() {
            let e = doc.element(n)?;
            up = match st.styles.get(n) {
                Some(Some(s)) => s.clone(),
                _ => self.element(&m, st, &mut cache, n, e, anc, "", &up, root_font, false).0.style.clone(),
            };
            anc |= own_tokens(e);
        }
        Some(up)
    }

    /// Stile di un elemento: regole, attributi di presentazione, `style`. Dice anche se è nuovo.
    #[allow(clippy::too_many_arguments)]
    fn element(&self, m: &Matcher, st: &Styles, cache: &mut Cache, n: NodeId, e: &Element, anc: u128, quirk: &str, parent: &Rc<ComputedStyle>, root_font: f32, is_root: bool) -> (Rc<Shared>, bool) {
        let mut hits: Vec<Hit> = Vec::new();
        self.find(m, st, e, n, anc, None, &mut hits);
        let mut hints = hints(m.doc, n, e);
        hints.insert_str(0, quirk);
        let inline = e.attr("style").unwrap_or("");
        // Attributi di presentazione HTML (§15.3): prima di ogni regola d'autore.
        if !hints.is_empty() {
            hits.push((1, 0, 0, 0, HINTS));
        }
        if !inline.is_empty() {
            hits.extend([(3, 0, 0, 0, INLINE), (6, 0, 0, 0, INLINE | 1)]);
        }
        hits.sort_unstable();
        self.style(cache, hits.iter().map(|h| h.4).collect(), hints, inline, parent, root_font, is_root)
    }

    /// Stili dell'elemento `t` di un altro documento, figli di uno stile di questo.
    pub fn graft(&self, doc: &Document, st: &Styles, t: NodeId, parent: &Rc<ComputedStyle>) -> Shadow {
        let (state, sib) = (MatchState::default(), sibling_index(doc));
        // Impronte piene: il filtro degli antenati lascia passare tutto.
        let anc = alloc::vec![u128::MAX; doc.nodes.len()];
        self.copy(&Matcher { doc, state: &state, sib: &sib }, st, &mut BTreeMap::new(), &anc, t, parent, 16.0, &mut 5_000, 0)
    }

    /// Stili di `t`, a cui rimanda un `<use>`, e di ciò che contiene: figli dello stile del `<use>`.
    #[allow(clippy::too_many_arguments)]
    fn copy(&self, m: &Matcher, st: &Styles, cache: &mut Cache, anc: &[u128], t: NodeId, style: &Rc<ComputedStyle>, root_font: f32, left: &mut u32, depth: u32) -> Shadow {
        let mut out = Shadow::default();
        for k in m.doc.descendants(t) {
            let NodeData::Element(e) = &m.doc.node(k).data else { continue };
            let up = m.doc.parent(k).unwrap_or(0);
            let parent = if k == t { style.clone() } else {
                match out.styles.get(&up) {
                    Some(p) if p.display != Display::None => p.clone(),
                    _ => continue,
                }
            };
            if *left == 0 {
                break;
            }
            *left -= 1;
            let s = self.element(m, st, cache, k, e, anc[up], "", &parent, root_font, false).0.style.clone();
            if let Some(t) = aim(m, st, k).filter(|_| e.name == "use" && s.display != Display::None && depth < 8) {
                let inner = self.copy(m, st, cache, anc, t, &s, root_font, left, depth + 1);
                out.uses.insert(k, inner);
            }
            out.styles.insert(k, s);
        }
        out
    }

    /// Genera i pseudo-elementi: `::before`/`::after` con `content` diventano uno `<span
    /// data-hk-pseudo>` con il suo testo, primo o ultimo figlio dell'elemento; `::marker` e
    /// `::placeholder` solo uno stile. Va chiamata dopo `compute` (i selettori non vedono i nodi generati).
    pub fn pseudos(&mut self, doc: &mut Document, state: &MatchState, st: &mut Styles, mut moves: Option<&mut Moves>) {
        let mut counters = Counters::default();
        let counting = st.styles.iter().flatten().any(|s| s.counters.iter().any(Option::is_some));
        let mut old = moves.as_deref_mut().map_or(BTreeMap::new(), |m| core::mem::take(&mut m.side));
        if !counting && self.kinds == [false; 5] {
            if let Some(m) = moves {
                m.settle(true);
            }
            return;
        }
        let root_font = doc.children(Document::ROOT).iter().find_map(|&c| st.get(c)).map_or(16.0, |s| s.font_size);
        let sib = sibling_index(doc);
        let mut cache = core::mem::take(&mut self.cache);
        let mut anc = alloc::vec![0u128; doc.nodes.len()];
        // Prima si trovano le regole (documento fermo), poi si aggiungono i nodi.
        let nodes = doc.descendants(Document::ROOT);
        let mut found: Vec<(NodeId, usize, Rc<ComputedStyle>)> = Vec::new();
        {
            let m = Matcher { doc, state, sib: &sib };
            let mut hits: Vec<Hit> = Vec::new();
            for &n in &nodes {
                let (Some(e), Some(shown)) = (doc.element(n), st.styles[n].clone()) else { continue };
                let parent = moves.as_ref().and_then(|m| Some(m.base.get(n)?.as_ref()?.style.clone())).unwrap_or_else(|| shown.clone());
                let up = anc[doc.parent(n).unwrap_or(0)];
                anc[n] = up | own_tokens(e);
                if shown.display == Display::None || e.ns == Namespace::Svg {
                    continue;
                }
                hits.clear();
                for kind in (0..PSEUDO.len()).filter(|&k| self.kinds[k]) {
                    let box_ = kind < 2;
                    let input = e.name == "input" && !matches!(e.attr("type"), Some("checkbox" | "radio"));
                    let skip = match kind {
                        2 => parent.display != Display::ListItem,
                        3 => !matches!(e.name.as_str(), "input" | "textarea"),
                        4 => !parent.scrolls(),
                        _ => input || matches!(e.name.as_str(), "img" | "textarea" | "select" | "video" | "canvas" | "iframe" | "br" | "svg"),
                    };
                    if skip {
                        continue;
                    }
                    hits.clear();
                    self.find(&m, st, e, n, up, Some(kind), &mut hits);
                    let decls = |h: &Hit| {
                        let a = &self.rules[h.3 as usize];
                        self.sheets[a.sheet as usize].rules[a.rule as usize].decls.clone()
                    };
                    // Senza `content` non c'è casella.
                    if hits.is_empty() || (box_ && !hits.iter().any(|h| decls(h).iter().any(|d| d.id == P::Content))) {
                        continue;
                    }
                    hits.sort_unstable();
                    let mut order: Vec<u32> = hits.iter().map(|h| h.4).collect();
                    // Distingue in memoria lo pseudo-elemento dall'elemento.
                    order.push(HINTS - 16 + 2 * kind as u32);
                    let (own, new) = self.style(&mut cache, order, String::new(), "", &parent, root_font, false);
                    self.cached += new as usize;
                    let mut style = own.style.clone();
                    if let Some(mv) = moves.as_deref_mut() {
                        let who = (n, kind as u8 + 1);
                        let fx = if box_ { mv.meet(self, who, &own, old.remove(&who).as_ref(), &shown) } else { None };
                        if fx.is_some() || !Rc::ptr_eq(&parent, &shown) {
                            style = Rc::new(self.again(&own, &shown, &[], fx.as_ref()));
                        }
                        if box_ {
                            mv.side.insert(who, own);
                        }
                    }
                    if !box_ || (style.content.is_some() && style.display == Display::None) {
                        st.extra.insert((n, kind as u8), style);
                    } else if style.content.is_some() {
                        found.push((n, kind, style));
                    }
                }
            }
        }
        self.cache = cache;
        if let Some(m) = moves {
            m.settle(true);
        }
        let mut next = found.into_iter().peekable();
        // I contatori seguono l'ordine del documento: dopo i discendenti di un elemento viene il suo `::after`.
        let mut open: Vec<(NodeId, Rc<ComputedStyle>)> = Vec::new();
        let mut path: Vec<NodeId> = Vec::new();
        for n in nodes.into_iter().map(Some).chain([None]) {
            let up = n.and_then(|n| doc.parent(n));
            while path.last().is_some_and(|&l| Some(l) != up) {
                let left = path.pop();
                if open.last().is_some_and(|o| Some(o.0) == left) {
                    let (o, s) = open.pop().unwrap();
                    counters.enter(&path, o, &s);
                    pseudo_node(doc, st, o, "after", s, &counters);
                }
            }
            let Some(n) = n else { break };
            if let Some(s) = st.styles.get(n).cloned().flatten() {
                counters.enter(&path, n, &s);
            }
            path.push(n);
            while let Some((_, kind, s)) = next.next_if(|f| f.0 == n) {
                if kind == 0 {
                    counters.enter(&path, n, &s);
                    pseudo_node(doc, st, n, "before", s, &counters);
                } else {
                    open.push((n, s));
                }
            }
        }
    }
}

fn unset() -> Vec<Cv> {
    alloc::vec![Cv::Tok(Tok::Ident("unset".into()))]
}

/// Tipo, id e classi di un elemento nel filtro degli antenati.
fn own_tokens(e: &Element) -> u128 {
    let mut m = bloom(token_hash(0, &e.name));
    if let Some(id) = e.id() {
        m |= bloom(token_hash(2, id));
    }
    for c in e.attr("class").unwrap_or("").split_ascii_whitespace() {
        m |= bloom(token_hash(1, c));
    }
    m
}

/// Contatori CSS: per nome, una pila di ambiti (genitore di chi li ha creati, con la profondità) e valori.
#[derive(Default)]
struct Counters {
    m: BTreeMap<String, Vec<(usize, NodeId, i32)>>,
}

impl Counters {
    fn enter(&mut self, path: &[NodeId], _n: NodeId, s: &ComputedStyle) {
        if s.counters.iter().all(Option::is_none) {
            return;
        }
        let (depth, up) = (path.len(), path.last().copied().unwrap_or(0));
        for stack in self.m.values_mut() {
            while stack.last().is_some_and(|l| l.0 > 0 && path.get(l.0 - 1) != Some(&l.1)) {
                stack.pop();
            }
        }
        for (name, v) in s.counters[0].iter().flat_map(|l| l.iter()) {
            let stack = self.m.entry(name.clone()).or_default();
            if stack.last().is_some_and(|l| l.0 == depth && l.1 == up) {
                stack.pop();
            }
            stack.push((depth, up, *v));
        }
        for i in 1..3 {
            for (name, v) in s.counters[i].iter().flat_map(|l| l.iter()) {
                let stack = self.m.entry(name.clone()).or_default();
                if stack.is_empty() {
                    stack.push((depth, up, 0));
                }
                let l = stack.last_mut().unwrap();
                l.2 = if i == 1 { l.2 + v } else { *v };
            }
        }
    }

    /// Testo di `content`: stringhe, `attr(x)`, contatori, virgolette.
    fn text(&self, v: &[Cv], e: &Element) -> String {
        let mut out = String::new();
        let words = |a: &[Cv]| -> Vec<String> { a.iter().filter_map(|c| match c { Cv::Tok(Tok::Ident(s) | Tok::Str(s)) => Some(s.clone()), _ => None }).collect() };
        let num = |n: i32, style: Option<&String>| match style.map(String::as_str) {
            Some("decimal-leading-zero") => alloc::format!("{n:02}"),
            Some(k) => counter_text(match k { "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha, "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha, "lower-roman" => ListStyle::LowerRoman, "upper-roman" => ListStyle::UpperRoman, _ => ListStyle::Decimal }, n),
            None => n.to_string(),
        };
        for c in v {
            match c {
                Cv::Tok(Tok::Str(t)) => out.push_str(t),
                // Dopo la barra viene il testo per i lettori di schermo.
                Cv::Tok(Tok::Delim('/')) => break,
                Cv::Tok(Tok::Ident(i)) if i == "open-quote" => out.push('“'),
                Cv::Tok(Tok::Ident(i)) if i == "close-quote" => out.push('”'),
                Cv::Func(f, a) if f == "attr" => out.push_str(words(a).first().and_then(|n| e.attr(n)).unwrap_or("")),
                Cv::Func(f, a) if f == "counter" => {
                    let w = words(a);
                    let n = w.first().and_then(|n| self.m.get(n)?.last()).map_or(0, |l| l.2);
                    out.push_str(&num(n, w.get(1)));
                }
                Cv::Func(f, a) if f == "counters" => {
                    let w = words(a);
                    for (i, l) in w.first().and_then(|n| self.m.get(n)).into_iter().flatten().enumerate() {
                        if i > 0 {
                            out.push_str(w.get(1).map_or(".", String::as_str));
                        }
                        out.push_str(&num(l.2, w.get(2)));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// Aggiunge al documento la casella di uno pseudo-elemento.
fn pseudo_node(doc: &mut Document, st: &mut Styles, n: NodeId, kind: &str, style: Rc<ComputedStyle>, counters: &Counters) {
    let attr = |name: &str, value: &str| crate::html::tokenizer::Attribute { name: name.into(), value: value.into() };
    let el = |name: &str, attrs| NodeData::Element(Element { name: name.into(), ns: crate::dom::Namespace::Html, attrs, template_contents: None });
    let content = style.content.clone().unwrap_or_default();
    let Some(e) = doc.element(n) else { return };
    let text = counters.text(&content, e);
    let url = content.iter().find_map(|c| match c {
        Cv::Tok(Tok::Url(u)) => Some(u.clone()),
        Cv::Func(f, a) if f == "url" => a.iter().find_map(|c| match c { Cv::Tok(Tok::Str(u)) => Some(u.clone()), _ => None }),
        _ => None,
    });
    let node = doc.create(el("span", alloc::vec![attr("data-hk-pseudo", kind)]));
    st.styles.resize(doc.nodes.len(), None);
    if let Some(u) = url {
        // `content: url(…)`: un'immagine dentro la casella.
        let img = doc.create(el("img", alloc::vec![attr("src", &u)]));
        doc.append(node, img);
        st.styles.resize(doc.nodes.len(), None);
        st.styles[img] = Some(Rc::new(ComputedStyle { display: Display::InlineBlock, ..ComputedStyle::inherit_from(&ComputedStyle::initial(), &style) }));
    }
    if !text.is_empty() {
        let t = doc.create(NodeData::Text(text));
        doc.append(node, t);
    }
    match (kind, doc.children(n).first().copied()) {
        ("before", Some(first)) => doc.insert_before(n, node, first),
        _ => doc.append(n, node),
    }
    st.styles.resize(doc.nodes.len(), None);
    st.styles[node] = Some(style);
    st.made.push((node, n, kind == "after"));
}

/// Correzioni dopo la cascata (CSS 2.1 §9.7 e Display 3: blockificazione).
fn fixup(s: &mut ComputedStyle, parent: &ComputedStyle, is_root: bool) {
    // Un asse che ritaglia rende l'altro almeno `auto`.
    if s.overflow[0] != 0 && s.overflow[1] == 0 {
        s.overflow[1] = s.overflow[0].min(2);
    } else if s.overflow[1] != 0 && s.overflow[0] == 0 {
        s.overflow[0] = s.overflow[1].min(2);
    }
    if s.line_clamp > 0 && s.display == Display::Flex && !s.is_grid {
        s.display = Display::Block;
    }
    s.flip = s.flips() ^ (parent.preserve && parent.flip);
    // il retro che non si mostra, e `inset(50%)`: testo per i soli lettori di schermo
    s.clip_all |= (s.backface && s.flip) || matches!(s.clip_path.as_deref(), Some(ClipShape::Inset(e, _)) if e[0].pct + e[2].pct >= 100.0 || e[1].pct + e[3].pct >= 100.0);
    s.was_inline = matches!(s.display, Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineTable);
    let blockify = is_root || s.float || matches!(s.position, Position::Absolute | Position::Fixed) || parent.blockify;
    if blockify {
        s.display = match s.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::TableCell | Display::TableRow | Display::TableGroup | Display::TableHead | Display::TableFoot | Display::Caption => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineTable => Display::Table,
            d => d,
        };
    }
    s.blockify = match s.display {
        Display::Flex | Display::InlineFlex => true,
        Display::Contents => parent.blockify,
        _ => false,
    };
}

/// Le tabelle delle pagine senza `<!doctype>` non ereditano il carattere.
const QUIRKS_TABLE: &str = "font-size:medium;font-weight:normal;font-style:normal;line-height:normal;white-space:normal;text-align:start;";

/// Attributi HTML che diventano stile (`bgcolor`, `width`, `align`, `cellpadding`…), come testo CSS.
fn hints(doc: &Document, n: NodeId, e: &Element) -> String {
    let mut out = String::new();
    let cell = matches!(e.name.as_str(), "td" | "th");
    if e.attrs.is_empty() && !cell {
        return out;
    }
    let name = e.name.as_str();
    let svg = e.ns == Namespace::Svg;
    let mut push = |p: &str, v: &str| {
        // Il valore resta dentro la sua dichiarazione.
        if !v.contains([';', '{', '}']) {
            out.push_str(p);
            out.push(':');
            out.push_str(v);
            out.push(';');
        }
    };
    if svg {
        for a in &e.attrs {
            match a.name.as_str() {
                // Qui i numeri sono unità del disegno.
                k @ ("font-size" | "letter-spacing" | "word-spacing") if a.value.trim().ends_with(|c: char| c.is_ascii_digit() || c == '.') => push(k, &alloc::format!("{}px", a.value.trim())),
                k @ ("fill" | "fill-opacity" | "fill-rule" | "stroke" | "stroke-width" | "stroke-opacity" | "stroke-linecap" | "stroke-linejoin" | "stroke-miterlimit"
                | "stroke-dasharray" | "stroke-dashoffset" | "stop-color" | "stop-opacity" | "flood-color" | "flood-opacity" | "color" | "opacity" | "display" | "visibility"
                | "overflow" | "clip-path" | "clip-rule" | "mask" | "mask-type" | "filter" | "font-family" | "font-size" | "font-weight" | "font-style" | "letter-spacing"
                | "word-spacing" | "text-anchor" | "text-decoration" | "dominant-baseline" | "vector-effect" | "paint-order" | "marker-start" | "marker-mid" | "marker-end"
                | "transform-origin" | "pointer-events" | "cursor") => push(k, &a.value),
                "alignment-baseline" => push("dominant-baseline", &a.value),
                _ => {}
            }
        }
        // Le misure degli elementi interni le legge chi costruisce il disegno.
        if name != "svg" {
            return out;
        }
    }
    // `ff6600` senza cancelletto vale come colore.
    let color = |v: &str| if matches!(v.len(), 3 | 6) && v.bytes().all(|b| b.is_ascii_hexdigit()) { alloc::format!("#{v}") } else { v.trim().to_string() };
    let dim = |v: &str| {
        let v = v.trim();
        let num = v.trim_end_matches('%').trim_end_matches("px");
        let ok = !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        ok.then(|| if v.ends_with('%') { v.to_string() } else { alloc::format!("{num}px") })
    };
    let table = matches!(name, "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th");
    if let Some(c) = e.attr("bgcolor").filter(|_| table || name == "body") {
        push("background-color", &color(c));
    }
    if let Some(u) = e.attr("background").filter(|_| table || name == "body") {
        push("background-image", &alloc::format!("url(\"{u}\")"));
    }
    if name == "body" {
        if let Some(c) = e.attr("text") {
            push("color", &color(c));
        }
        for (a, p) in [("marginheight", "margin-top"), ("topmargin", "margin-top"), ("marginwidth", "margin-left"), ("leftmargin", "margin-left")] {
            if let Some(v) = e.attr(a).and_then(dim) {
                push(p, &v);
            }
        }
    }
    if name == "font" {
        if let Some(c) = e.attr("color") {
            push("color", &color(c));
        }
        if let Some(f) = e.attr("face") {
            push("font-family", f);
        }
        if let Some(z) = e.attr("size").map(str::trim) {
            let v = z.trim_start_matches(['+', '-']).parse::<i32>().unwrap_or(3);
            let v = if z.starts_with('+') { 3 + v } else if z.starts_with('-') { 3 - v } else { v };
            push("font-size", ["x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"][(v.clamp(1, 7) - 1) as usize]);
        }
    }
    let media = matches!(name, "img" | "video" | "canvas" | "iframe" | "object" | "embed" | "svg") || (name == "input" && e.attr("type") == Some("image"));
    if media || matches!(name, "table" | "td" | "th" | "hr" | "col" | "colgroup" | "tr") {
        let (w, h) = (e.attr("width"), e.attr("height"));
        if let Some(v) = w {
            push("width", &dim(v).unwrap_or_else(|| v.to_string()));
        }
        if let Some(v) = h.filter(|_| !matches!(name, "col" | "colgroup")) {
            push("height", &dim(v).unwrap_or_else(|| v.to_string()));
        }
        // Le proporzioni valgono anche prima che arrivi l'immagine.
        if let (true, Some(w), Some(h)) = (matches!(name, "img" | "video" | "canvas"), w.and_then(|v| v.trim().parse::<f32>().ok()), h.and_then(|v| v.trim().parse::<f32>().ok())) {
            if w > 0.0 && h > 0.0 {
                push("aspect-ratio", &alloc::format!("{w} / {h}"));
            }
        }
    }
    if name == "hr" {
        if let Some(v) = e.attr("size").and_then(dim) {
            push("height", &v);
        }
        if e.attr("noshade").is_some() || e.attr("color").is_some() {
            push("border-style", "solid");
            push("background-color", "currentcolor");
        }
        if let Some(c) = e.attr("color") {
            push("color", &color(c));
        }
    }
    if let Some(a) = e.attr("align").map(|a| a.trim().to_ascii_lowercase()) {
        let side = matches!(a.as_str(), "left" | "right");
        match name {
            "table" | "hr" if a == "center" => push("margin-inline", "auto"),
            "table" | "iframe" | "img" | "object" | "embed" if side => push("float", &a),
            "hr" if side => push(if a == "left" { "margin-left" } else { "margin-right" }, "0"),
            "img" | "iframe" | "object" | "embed" | "input" => push("vertical-align", match a.as_str() { "top" => "top", "middle" | "center" | "absmiddle" => "middle", _ => "baseline" }),
            "div" | "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" => push("text-align", match a.as_str() { "center" | "middle" => "-webkit-center", "right" => "-webkit-right", "left" => "-webkit-left", k => k }),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "caption" | "legend" => push("text-align", &a),
            _ => {}
        }
    }
    if let Some(v) = e.attr("valign").filter(|_| table) {
        push("vertical-align", v);
    }
    if cell && e.attr("nowrap").is_some() {
        push("white-space", "nowrap");
    }
    if name == "table" {
        if let Some(v) = e.attr("cellspacing").and_then(dim) {
            push("border-spacing", &v);
        }
        if let Some(b) = e.attr("border").map(|b| b.trim().parse::<f32>().unwrap_or(1.0)).filter(|b| *b > 0.0) {
            push("border", &alloc::format!("{b}px outset"));
        }
        if let Some(c) = e.attr("bordercolor") {
            push("border-color", &color(c));
        }
    }
    if cell {
        // Bordo e spazio interno delle celle li decide la tabella.
        let mut cur = doc.parent(n);
        while let Some(p) = cur.filter(|&p| !doc.element(p).map_or(true, |x| x.name == "table")) {
            cur = doc.parent(p);
        }
        if let Some(t) = cur.and_then(|t| doc.element(t)) {
            if t.attr("border").is_some_and(|b| b.trim().parse::<f32>().unwrap_or(1.0) > 0.0) {
                push("border", "1px inset");
            }
            if let Some(v) = t.attr("cellpadding").and_then(dim) {
                push("padding", &v);
            }
        }
    }
    if media {
        if let Some(v) = e.attr("border").and_then(dim) {
            push("border", &alloc::format!("{v} solid"));
        }
        if e.attr("frameborder").is_some_and(|v| matches!(v, "0" | "no")) {
            push("border", "0");
        }
        for (a, p) in [("hspace", "margin-inline"), ("vspace", "margin-block")] {
            if let Some(v) = e.attr(a).and_then(dim) {
                push(p, &v);
            }
        }
    }
    if name == "br" {
        if let Some(c) = e.attr("clear") {
            push("clear", if c.eq_ignore_ascii_case("all") { "both" } else { c });
        }
    }
    if let Some(t) = e.attr("type").filter(|_| matches!(name, "ol" | "ul" | "li")) {
        push("list-style-type", match t { "1" => "decimal", "a" => "lower-alpha", "A" => "upper-alpha", "i" => "lower-roman", "I" => "upper-roman", t => t });
    }
    out
}

/// Nomi citati dai `var()` di un valore.
fn var_names<'a>(v: &'a [Cv], out: &mut Vec<&'a str>) {
    for c in v {
        match c {
            Cv::Func(f, a) => {
                if let (true, Some(Cv::Tok(Tok::Ident(n)))) = (f == "var", a.iter().find(|c| **c != Cv::Tok(Tok::Ws))) {
                    out.push(n);
                }
                var_names(a, out);
            }
            Cv::Block(_, a) => var_names(a, out),
            _ => {}
        }
    }
}

/// Sostituisce `var(--x, ripiego)` ed `env(…)`. `None` = un nome senza valore né ripiego (la
/// proprietà vale come non dichiarata).
fn substitute(v: &[Cv], custom: &Custom) -> Option<Vec<Cv>> {
    let mut out = Vec::with_capacity(v.len());
    for cv in v {
        match cv {
            Cv::Func(f, args) if f == "var" || f == "env" => {
                let name = match args.iter().find(|a| **a != Cv::Tok(Tok::Ws)) {
                    Some(Cv::Tok(Tok::Ident(n))) => n.as_str(),
                    _ => return None,
                };
                if let (true, Some(v)) = (f == "var", custom.get(name)) {
                    out.extend(v.iter().cloned());
                } else if let Some(i) = args.iter().position(|a| *a == Cv::Tok(Tok::Comma)) {
                    let mut v = substitute(&args[i + 1..], custom)?;
                    let lead = v.iter().take_while(|c| **c == Cv::Tok(Tok::Ws)).count();
                    out.extend(v.drain(lead..));
                } else if f == "env" {
                    // `safe-area-inset-*` e simili: nessun margine da rispettare.
                    out.push(Cv::Tok(Tok::Dimension(0.0, "px".into())));
                } else {
                    return None;
                }
            }
            Cv::Func(f, a) => out.push(Cv::Func(f.clone(), substitute(a, custom)?)),
            Cv::Block(c, a) => out.push(Cv::Block(*c, substitute(a, custom)?)),
            other => out.push(other.clone()),
        }
        // Contro i valori che si moltiplicano da soli.
        if out.len() > 20_000 {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::values::{Color, Lp};
    use crate::html::parse;

    const VP: Viewport = Viewport { width: 800.0, height: 600.0 };

    fn styles_for(html: &str) -> (Document, Styles) {
        let doc = parse(html);
        let mut sheets = alloc::vec![Rc::new(Stylesheet::parse(UA_CSS, Origin::UserAgent))];
        sheets.extend(document_stylesheets(&doc));
        let st = StyleEngine::new(sheets, VP).compute(&doc, &MatchState::default(), None);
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
        assert!(b.italic && b.bold() && b.font_family[1] == "monospace");
        assert_eq!(b.font_size, 12.0);
        assert_eq!(b.line_height_px(), 24.0);
        let c = style_of(&doc, &st, "c");
        assert_eq!((c.flex_grow, c.flex_shrink, c.flex_basis), (1.0, 1.0, Size::Lp(Lp::ZERO)));
        let d = style_of(&doc, &st, "d");
        assert_eq!(d.border(3), 3.0);
        assert_eq!(d.border_color[3], Color::BLACK, "currentcolor");
        assert_eq!(d.background_color, Color::rgb(255, 0, 0));
        assert_eq!(d.bg.image, [BgImage::Url("x.png".into())]);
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
