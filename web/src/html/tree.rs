//! Costruzione dell'albero (§13.2.6) con scripting disattivato (non c'è JavaScript).
//!
//! Implementati: tutte le modalità di inserimento (tabelle, select, template, frameset compresi),
//! elementi di formattazione attivi con la "clausola di Noah", algoritmo dell'agenzia di adozione,
//! foster parenting, modalità quirks dal DOCTYPE, contenuto estraneo SVG/MathML con correzione di
//! nomi e attributi e punti di integrazione.
//! Non implementati: parsing di frammenti (`innerHTML`), `document.write`, codifiche diverse da UTF-8
//! (lo sniffing e la decodifica spettano a chi chiama).

use super::tokenizer::{Attribute, State, Token, Tokenizer, ATTRS};
use crate::dom::{Document, Element, Namespace, NodeData, NodeId, QuirksMode};
use crate::mem::{Free, EACH};
use alloc::string::String;
use alloc::vec::Vec;

/// Più in fondo di così gli elementi diventano fratelli, come in Chromium.
const DEEP: usize = 512;
/// Con tanti elementi aperti un altro tag non conta.
const OPEN: usize = 1024;
/// Elementi di formattazione che si riaprono in ogni paragrafo.
const AGAIN: usize = 256;
/// Passi nelle pile (di pochi nanosecondi): una pagina fatta apposta ne chiede il quadrato della sua lunghezza.
const WORK: i64 = 1 << 28;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    InSelectInTable,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Clone)]
enum Afe {
    Marker,
    El(NodeId, String, Vec<Attribute>),
}

/// Analizza un documento HTML completo.
pub fn parse(input: &str) -> Document {
    parse_with_errors(input).0
}

/// Come [`parse`] per una pagina con gli script accesi: quello che sta in `<noscript>` è solo testo.
pub fn parse_live(input: &str) -> Document {
    parse_within(input, true, Free::default())
}

/// Come [`parse`] o [`parse_live`], finché c'è memoria: una pagina che non ci sta resta a metà (`Document::short`).
pub fn parse_within(input: &str, scripts: bool, free: Free) -> Document {
    read(input, scripts, free).0
}

/// Come [`parse_within`], e quanto lavoro è costato (per il conto dello script che lo chiede).
pub(crate) fn read(input: &str, scripts: bool, free: Free) -> (Document, usize) {
    let mut b = Builder::new(input);
    (b.scripts, b.free) = (scripts, free);
    b.run();
    (b.doc, input.len() / 4 + b.work)
}

/// Come [`parse`], restituendo anche il numero di errori di costruzione dell'albero.
pub fn parse_with_errors(input: &str) -> (Document, usize) {
    let mut b = Builder::new(input);
    b.run();
    let errs = b.errors + b.tok.errors.len();
    (b.doc, errs)
}

struct Builder<'a> {
    tok: Tokenizer<'a>,
    doc: Document,
    mode: Mode,
    original_mode: Mode,
    template_modes: Vec<Mode>,
    open: Vec<NodeId>,
    afe: Vec<Afe>,
    head: Option<NodeId>,
    form: Option<NodeId>,
    frameset_ok: bool,
    foster: bool,
    skip_lf: bool,
    pending_table_text: String,
    errors: usize,
    stopped: bool,
    /// Gli script della pagina partiranno.
    scripts: bool,
    free: Free,
    /// Il lavoro fatto, in passi di script.
    work: usize,
}

// --- Categorie di elementi ---------------------------------------------------------------------

const SPECIAL: &[&str] = &[
    "address", "applet", "area", "article", "aside", "base", "basefont", "bgsound", "blockquote", "body", "br",
    "button", "caption", "center", "col", "colgroup", "dd", "details", "dir", "div", "dl", "dt", "embed", "fieldset",
    "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head",
    "header", "hgroup", "hr", "html", "iframe", "img", "input", "keygen", "li", "link", "listing", "main", "marquee",
    "menu", "meta", "nav", "noembed", "noframes", "noscript", "object", "ol", "p", "param", "plaintext", "pre",
    "script", "search", "section", "select", "source", "style", "summary", "table", "tbody", "td", "template",
    "textarea", "tfoot", "th", "thead", "title", "tr", "track", "ul", "wbr", "xmp",
];

const FORMATTING: &[&str] = &["a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u"];

const IMPLIED_END: &[&str] = &["dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc"];
const IMPLIED_END_THOROUGH: &[&str] = &[
    "caption", "colgroup", "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc", "tbody", "td",
    "tfoot", "th", "thead", "tr",
];

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Default,
    ListItem,
    Button,
    Table,
    Select,
}

fn is_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' ')
}

/// Nomi SVG in camelCase (§13.2.6.5).
const SVG_TAGS: &[(&str, &str)] = &[
    ("altglyph", "altGlyph"), ("altglyphdef", "altGlyphDef"), ("altglyphitem", "altGlyphItem"),
    ("animatecolor", "animateColor"), ("animatemotion", "animateMotion"), ("animatetransform", "animateTransform"),
    ("clippath", "clipPath"), ("feblend", "feBlend"), ("fecolormatrix", "feColorMatrix"),
    ("fecomponenttransfer", "feComponentTransfer"), ("fecomposite", "feComposite"),
    ("feconvolvematrix", "feConvolveMatrix"), ("fediffuselighting", "feDiffuseLighting"),
    ("fedisplacementmap", "feDisplacementMap"), ("fedistantlight", "feDistantLight"), ("fedropshadow", "feDropShadow"),
    ("feflood", "feFlood"), ("fefunca", "feFuncA"), ("fefuncb", "feFuncB"), ("fefuncg", "feFuncG"),
    ("fefuncr", "feFuncR"), ("fegaussianblur", "feGaussianBlur"), ("feimage", "feImage"), ("femerge", "feMerge"),
    ("femergenode", "feMergeNode"), ("femorphology", "feMorphology"), ("feoffset", "feOffset"),
    ("fepointlight", "fePointLight"), ("fespecularlighting", "feSpecularLighting"), ("fespotlight", "feSpotLight"),
    ("fetile", "feTile"), ("feturbulence", "feTurbulence"), ("foreignobject", "foreignObject"),
    ("glyphref", "glyphRef"), ("lineargradient", "linearGradient"), ("radialgradient", "radialGradient"),
    ("textpath", "textPath"),
];

const SVG_ATTRS: &[(&str, &str)] = &[
    ("attributename", "attributeName"), ("attributetype", "attributeType"), ("basefrequency", "baseFrequency"),
    ("baseprofile", "baseProfile"), ("calcmode", "calcMode"), ("clippathunits", "clipPathUnits"),
    ("diffuseconstant", "diffuseConstant"), ("edgemode", "edgeMode"), ("filterunits", "filterUnits"),
    ("glyphref", "glyphRef"), ("gradienttransform", "gradientTransform"), ("gradientunits", "gradientUnits"),
    ("kernelmatrix", "kernelMatrix"), ("kernelunitlength", "kernelUnitLength"), ("keypoints", "keyPoints"),
    ("keysplines", "keySplines"), ("keytimes", "keyTimes"), ("lengthadjust", "lengthAdjust"),
    ("limitingconeangle", "limitingConeAngle"), ("markerheight", "markerHeight"), ("markerunits", "markerUnits"),
    ("markerwidth", "markerWidth"), ("maskcontentunits", "maskContentUnits"), ("maskunits", "maskUnits"),
    ("numoctaves", "numOctaves"), ("pathlength", "pathLength"), ("patterncontentunits", "patternContentUnits"),
    ("patterntransform", "patternTransform"), ("patternunits", "patternUnits"), ("pointsatx", "pointsAtX"),
    ("pointsaty", "pointsAtY"), ("pointsatz", "pointsAtZ"), ("preservealpha", "preserveAlpha"),
    ("preserveaspectratio", "preserveAspectRatio"), ("primitiveunits", "primitiveUnits"), ("refx", "refX"),
    ("refy", "refY"), ("repeatcount", "repeatCount"), ("repeatdur", "repeatDur"),
    ("requiredextensions", "requiredExtensions"), ("requiredfeatures", "requiredFeatures"),
    ("specularconstant", "specularConstant"), ("specularexponent", "specularExponent"),
    ("spreadmethod", "spreadMethod"), ("startoffset", "startOffset"), ("stddeviation", "stdDeviation"),
    ("stitchtiles", "stitchTiles"), ("surfacescale", "surfaceScale"), ("systemlanguage", "systemLanguage"),
    ("tablevalues", "tableValues"), ("targetx", "targetX"), ("targety", "targetY"), ("textlength", "textLength"),
    ("viewbox", "viewBox"), ("viewtarget", "viewTarget"), ("xchannelselector", "xChannelSelector"),
    ("ychannelselector", "yChannelSelector"), ("zoomandpan", "zoomAndPan"),
];

const BREAKOUT: &[&str] = &[
    "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "h1", "h2",
    "h3", "h4", "h5", "h6", "head", "hr", "i", "img", "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre",
    "ruby", "s", "small", "span", "strong", "strike", "sub", "sup", "table", "tt", "u", "ul", "var",
];

fn adjust_foreign_attrs(attrs: &mut [Attribute], ns: Namespace) {
    for a in attrs.iter_mut() {
        if ns == Namespace::Svg {
            if let Some((_, v)) = SVG_ATTRS.iter().find(|(k, _)| *k == a.name) {
                a.name = String::from(*v);
            }
        } else if ns == Namespace::MathMl && a.name == "definitionurl" {
            a.name = String::from("definitionURL");
        }
    }
}

/// Identificatori pubblici che attivano la modalità quirks (§13.2.6.4.1).
const QUIRKS_PREFIXES: &[&str] = &[
    "+//silmaril//dtd html pro v0r11 19970101//", "-//as//dtd html 3.0 aswedit + extensions//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//", "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//", "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//", "-//ietf//dtd html 2.0 strict//", "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//", "-//ietf//dtd html 3.0//", "-//ietf//dtd html 3.2 final//", "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//", "-//ietf//dtd html level 0//", "-//ietf//dtd html level 1//", "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//", "-//ietf//dtd html strict level 0//", "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//", "-//ietf//dtd html strict level 3//", "-//ietf//dtd html strict//",
    "-//ietf//dtd html//", "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//", "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//", "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//", "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//", "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//", "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//", "-//spyglass//dtd html 2.0 extended//",
    "-//sun microsystems corp.//dtd hotjava html//", "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//", "-//w3c//dtd html 3.2 draft//", "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//", "-//w3c//dtd html 3.2s draft//", "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//", "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//", "-//w3c//dtd w3 html//", "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//", "-//webtechs//dtd mozilla html//",
];

fn doctype_quirks(name: &Option<String>, public: &Option<String>, system: &Option<String>, force: bool) -> QuirksMode {
    let p = public.as_deref().map(|s| s.to_ascii_lowercase());
    let s = system.as_deref().map(|s| s.to_ascii_lowercase());
    let pp = p.as_deref().unwrap_or("");
    if force
        || name.as_deref() != Some("html")
        || matches!(pp, "-//w3o//dtd w3 html strict 3.0//en//" | "-/w3c/dtd html 4.0 transitional/en" | "html")
        || s.as_deref() == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
        || QUIRKS_PREFIXES.iter().any(|q| pp.starts_with(q))
        || (s.is_none()
            && (pp.starts_with("-//w3c//dtd html 4.01 frameset//") || pp.starts_with("-//w3c//dtd html 4.01 transitional//")))
    {
        return QuirksMode::Quirks;
    }
    if pp.starts_with("-//w3c//dtd xhtml 1.0 frameset//")
        || pp.starts_with("-//w3c//dtd xhtml 1.0 transitional//")
        || (s.is_some()
            && (pp.starts_with("-//w3c//dtd html 4.01 frameset//") || pp.starts_with("-//w3c//dtd html 4.01 transitional//")))
    {
        return QuirksMode::LimitedQuirks;
    }
    QuirksMode::NoQuirks
}

impl<'a> Builder<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            tok: Tokenizer::new(input),
            doc: Document::new(),
            mode: Mode::Initial,
            original_mode: Mode::Initial,
            template_modes: Vec::new(),
            open: Vec::new(),
            afe: Vec::new(),
            head: None,
            form: None,
            frameset_ok: true,
            foster: false,
            skip_lf: false,
            pending_table_text: String::new(),
            errors: 0,
            stopped: false,
            scripts: false,
            free: Free::default(),
            work: 0,
        }
    }

    fn run(&mut self) {
        while !self.stopped && self.doc.fuel.get() > -WORK {
            self.tok.allow_cdata = self.adjusted_current().map_or(false, |n| self.ns(n) != Namespace::Html);
            let t = self.tok.next_token();
            if self.skip_lf {
                self.skip_lf = false;
                if t == Token::Char('\n') {
                    continue;
                }
            }
            if self.open.len() > OPEN && matches!(t, Token::StartTag { .. }) {
                continue;
            }
            let eof = t == Token::Eof;
            self.dispatch(t);
            if eof {
                break;
            }
        }
        self.work = self.doc.fuel.replace(0).unsigned_abs() as usize / 16;
    }

    fn err(&mut self) {
        self.errors += 1;
    }

    fn spend(&self, n: usize) {
        self.doc.toil(n);
    }

    // --- Accesso ai nodi ----------------------------------------------------------------------

    fn el(&self, n: NodeId) -> &Element {
        self.doc.element(n).expect("nodo elemento")
    }

    fn name(&self, n: NodeId) -> &str {
        &self.el(n).name
    }

    fn ns(&self, n: NodeId) -> Namespace {
        self.el(n).ns
    }

    fn is_html(&self, n: NodeId, name: &str) -> bool {
        self.doc.element(n).map_or(false, |e| e.is_html(name))
    }

    fn is_html_in(&self, n: NodeId, names: &[&str]) -> bool {
        self.doc.element(n).map_or(false, |e| e.ns == Namespace::Html && names.contains(&e.name.as_str()))
    }

    fn is_special(&self, n: NodeId) -> bool {
        let e = self.el(n);
        match e.ns {
            Namespace::Html => SPECIAL.binary_search(&e.name.as_str()).is_ok(),
            Namespace::MathMl => matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml"),
            Namespace::Svg => matches!(e.name.as_str(), "foreignObject" | "desc" | "title"),
        }
    }

    fn current(&self) -> Option<NodeId> {
        self.open.last().copied()
    }

    fn cur(&self) -> NodeId {
        *self.open.last().expect("pila non vuota")
    }

    fn adjusted_current(&self) -> Option<NodeId> {
        self.current()
    }

    fn is_open(&self, n: NodeId) -> bool {
        self.open.iter().rev().any(|&k| {
            self.spend(1);
            k == n
        })
    }

    fn in_open(&self, name: &str) -> bool {
        self.spend(self.open.len());
        self.open.iter().any(|&n| self.is_html(n, name))
    }

    // --- Ambiti ---------------------------------------------------------------------------------

    fn is_scope_boundary(&self, n: NodeId, scope: Scope) -> bool {
        let e = self.el(n);
        if scope == Scope::Select {
            return !(e.ns == Namespace::Html && matches!(e.name.as_str(), "optgroup" | "option"));
        }
        if scope == Scope::Table {
            return e.ns == Namespace::Html && matches!(e.name.as_str(), "html" | "table" | "template");
        }
        let base = match e.ns {
            Namespace::Html => matches!(
                e.name.as_str(),
                "applet" | "caption" | "html" | "table" | "td" | "th" | "marquee" | "object" | "template"
            ),
            Namespace::MathMl => matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml"),
            Namespace::Svg => matches!(e.name.as_str(), "foreignObject" | "desc" | "title"),
        };
        base || (scope == Scope::ListItem && e.ns == Namespace::Html && matches!(e.name.as_str(), "ol" | "ul"))
            || (scope == Scope::Button && e.is_html("button"))
    }

    fn in_scope_where(&self, scope: Scope, pred: impl Fn(&Self, NodeId) -> bool) -> bool {
        for &n in self.open.iter().rev() {
            self.spend(1);
            if pred(self, n) {
                return true;
            }
            if self.is_scope_boundary(n, scope) {
                return false;
            }
        }
        false
    }

    fn in_scope(&self, name: &str, scope: Scope) -> bool {
        self.in_scope_where(scope, |b, n| b.is_html(n, name))
    }

    fn node_in_scope(&self, target: NodeId, scope: Scope) -> bool {
        self.in_scope_where(scope, |_, n| n == target)
    }

    // --- Inserimento ----------------------------------------------------------------------------

    /// Posto appropriato per inserire un nodo: (genitore, prima di quale figlio).
    fn insertion_place(&self, override_target: Option<NodeId>) -> (NodeId, Option<NodeId>) {
        let target = override_target.unwrap_or_else(|| self.cur());
        let (parent, before) = if self.foster && self.is_html_in(target, &["table", "tbody", "tfoot", "thead", "tr"]) {
            self.spend(self.open.len() * 2);
            let last_template = self.open.iter().rposition(|&n| self.is_html(n, "template"));
            let last_table = self.open.iter().rposition(|&n| self.is_html(n, "table"));
            match (last_template, last_table) {
                (Some(tp), lt) if lt.map_or(true, |t| tp > t) => (self.open[tp], None),
                (_, None) => (self.open[0], None),
                (_, Some(t)) => {
                    let table = self.open[t];
                    match self.doc.parent(table) {
                        Some(p) => (p, Some(table)),
                        None => (self.open[t - 1], None),
                    }
                }
            }
        } else {
            (target, None)
        };
        // Dentro un template si inserisce nel suo contenuto.
        match self.doc.element(parent).and_then(|e| e.template_contents) {
            Some(tc) => (tc, None),
            None => (parent, before),
        }
    }

    fn insert_at(&mut self, place: (NodeId, Option<NodeId>), node: NodeId) {
        match place.1 {
            Some(b) => self.doc.insert_before(place.0, node, b),
            None => self.doc.append(place.0, node),
        }
    }

    fn create_element(&mut self, name: &str, ns: Namespace, attrs: Vec<Attribute>) -> NodeId {
        if !self.free.room(self.doc.nodes.len() * EACH) {
            (self.stopped, self.doc.short) = (true, true);
        }
        let id = self.doc.create(NodeData::Element(Element {
            name: String::from(name),
            ns,
            attrs,
            template_contents: None,
        }));
        if ns == Namespace::Html && name == "template" {
            let frag = self.doc.create(NodeData::DocumentFragment);
            self.doc.element_mut(id).unwrap().template_contents = Some(frag);
        }
        id
    }

    fn insert_element(&mut self, name: &str, ns: Namespace, attrs: Vec<Attribute>) -> NodeId {
        let mut place = self.insertion_place(None);
        if let (Some(up), true, None) = (self.doc.parent(place.0), self.open.len() > DEEP, place.1) {
            place.0 = up;
        }
        let id = self.create_element(name, ns, attrs);
        self.insert_at(place, id);
        self.open.push(id);
        id
    }

    fn insert_html(&mut self, name: &str, attrs: Vec<Attribute>) -> NodeId {
        self.insert_element(name, Namespace::Html, attrs)
    }

    fn insert_char(&mut self, c: char) {
        let (parent, before) = self.insertion_place(None);
        if parent == Document::ROOT {
            return;
        }
        let kids = self.doc.children(parent);
        let prev = match before {
            Some(b) => kids.iter().rposition(|&k| k == b).and_then(|i| i.checked_sub(1)).map(|i| kids[i]),
            None => kids.last().copied(),
        };
        if let Some(p) = prev {
            if let NodeData::Text(t) = &mut self.doc.nodes[p].data {
                t.push(c);
                return;
            }
        }
        let t = self.doc.create(NodeData::Text(String::from(c)));
        self.insert_at((parent, before), t);
    }

    fn insert_comment(&mut self, text: String, place: Option<(NodeId, Option<NodeId>)>) {
        let place = place.unwrap_or_else(|| self.insertion_place(None));
        let c = self.doc.create(NodeData::Comment(text));
        self.insert_at(place, c);
    }

    fn pop_until(&mut self, name: &str) {
        while let Some(n) = self.open.pop() {
            if self.is_html(n, name) {
                break;
            }
        }
    }

    fn pop_until_one_of(&mut self, names: &[&str]) {
        while let Some(n) = self.open.pop() {
            if self.is_html_in(n, names) {
                break;
            }
        }
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        while let Some(n) = self.current() {
            let e = self.el(n);
            if e.ns == Namespace::Html && IMPLIED_END.contains(&e.name.as_str()) && Some(e.name.as_str()) != except {
                self.open.pop();
            } else {
                break;
            }
        }
    }

    fn generate_all_implied_end_tags(&mut self) {
        while let Some(n) = self.current() {
            if self.is_html_in(n, IMPLIED_END_THOROUGH) {
                self.open.pop();
            } else {
                break;
            }
        }
    }

    fn close_p(&mut self) {
        self.generate_implied_end_tags(Some("p"));
        if !self.is_html(self.cur(), "p") {
            self.err();
        }
        self.pop_until("p");
    }

    fn close_p_if_in_button_scope(&mut self) {
        if self.in_scope("p", Scope::Button) {
            self.close_p();
        }
    }

    // --- Elementi di formattazione attivi --------------------------------------------------------

    fn push_afe(&mut self, n: NodeId, name: &str, attrs: Vec<Attribute>) {
        // Clausola di Noah: al massimo tre elementi uguali dopo l'ultimo marcatore.
        let mut same = Vec::new();
        for (i, e) in self.afe.iter().enumerate().rev() {
            match e {
                Afe::Marker => break,
                Afe::El(_, n2, a2) => {
                    self.spend(1 + attrs.len());
                    if n2 == name && a2.len() == attrs.len() && a2.iter().all(|a| attrs.contains(a)) {
                        same.push(i);
                    }
                }
            }
        }
        if same.len() >= 3 {
            self.afe.remove(*same.last().unwrap());
        } else if self.afe.len() >= AGAIN {
            self.afe.remove(0);
        }
        self.afe.push(Afe::El(n, String::from(name), attrs));
    }

    fn reconstruct_afe(&mut self) {
        let Some(last) = self.afe.last() else { return };
        match last {
            Afe::Marker => return,
            Afe::El(n, ..) if self.is_open(*n) => return,
            _ => {}
        }
        let mut i = self.afe.len() - 1;
        while i > 0 {
            match &self.afe[i - 1] {
                Afe::Marker => break,
                Afe::El(n, ..) if self.is_open(*n) => break,
                _ => i -= 1,
            }
        }
        for j in i..self.afe.len() {
            if let Afe::El(_, name, attrs) = self.afe[j].clone() {
                let new = self.insert_html(&name, attrs.clone());
                self.afe[j] = Afe::El(new, name, attrs);
            }
        }
    }

    fn clear_afe_to_marker(&mut self) {
        while let Some(e) = self.afe.pop() {
            if matches!(e, Afe::Marker) {
                break;
            }
        }
    }

    fn afe_index(&self, n: NodeId) -> Option<usize> {
        self.afe.iter().position(|e| matches!(e, Afe::El(x, ..) if *x == n))
    }

    /// Algoritmo dell'agenzia di adozione (§13.2.6.4.7). `true` = gestito.
    fn adoption_agency(&mut self, subject: &str) -> bool {
        let cur = self.cur();
        if self.is_html(cur, subject) && self.afe_index(cur).is_none() {
            self.open.pop();
            return true;
        }
        for _outer in 0..8 {
            self.spend(self.open.len());
            // Elemento di formattazione: l'ultimo con quel nome dopo l'ultimo marcatore.
            let mut fe_idx = None;
            for (i, e) in self.afe.iter().enumerate().rev() {
                match e {
                    Afe::Marker => break,
                    Afe::El(_, name, _) if name == subject => {
                        fe_idx = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(fe_idx) = fe_idx else { return false };
            let Afe::El(fe, _, _) = self.afe[fe_idx].clone() else { unreachable!() };
            let Some(fe_stack) = self.open.iter().position(|&n| n == fe) else {
                self.err();
                self.afe.remove(fe_idx);
                return true;
            };
            if !self.node_in_scope(fe, Scope::Default) {
                self.err();
                return true;
            }
            if fe != self.cur() {
                self.err();
            }
            let furthest = self.open[fe_stack + 1..].iter().position(|&n| self.is_special(n)).map(|i| fe_stack + 1 + i);
            let Some(fb_stack) = furthest else {
                self.open.truncate(fe_stack);
                self.afe.remove(fe_idx);
                return true;
            };
            let furthest_block = self.open[fb_stack];
            let common = self.open[fe_stack - 1];
            let mut bookmark = fe_idx;
            let mut node_stack = fb_stack;
            let mut last = furthest_block;
            let mut inner = 0;
            loop {
                inner += 1;
                node_stack -= 1;
                let node = self.open[node_stack];
                if node == fe {
                    break;
                }
                let mut node_afe = self.afe_index(node);
                if inner > 3 {
                    if let Some(i) = node_afe {
                        self.afe.remove(i);
                        if i < bookmark {
                            bookmark -= 1;
                        }
                        node_afe = None;
                    }
                }
                let Some(ni) = node_afe else {
                    self.open.remove(node_stack);
                    continue;
                };
                let Afe::El(_, name, attrs) = self.afe[ni].clone() else { unreachable!() };
                let new = self.create_element(&name, Namespace::Html, attrs.clone());
                self.afe[ni] = Afe::El(new, name, attrs);
                self.open[node_stack] = new;
                if last == furthest_block {
                    bookmark = ni + 1;
                }
                self.doc.append(new, last);
                last = new;
            }
            let place = self.insertion_place(Some(common));
            self.insert_at(place, last);
            let fe_now = self.afe_index(fe).unwrap();
            let Afe::El(_, fname, fattrs) = self.afe[fe_now].clone() else { unreachable!() };
            let new = self.create_element(&fname, Namespace::Html, fattrs.clone());
            self.doc.reparent_children(furthest_block, new);
            self.doc.append(furthest_block, new);
            self.afe.remove(fe_now);
            if fe_now < bookmark {
                bookmark -= 1;
            }
            self.afe.insert(bookmark.min(self.afe.len()), Afe::El(new, fname, fattrs));
            self.open.retain(|&n| n != fe);
            let fb_pos = self.open.iter().position(|&n| n == furthest_block).unwrap();
            self.open.insert(fb_pos + 1, new);
        }
        true
    }

    // --- Reset della modalità --------------------------------------------------------------------

    fn reset_mode(&mut self) {
        for i in (0..self.open.len()).rev() {
            let node = self.open[i];
            let last = i == 0;
            let e = self.el(node);
            if e.ns != Namespace::Html {
                if last {
                    self.mode = Mode::InBody;
                    return;
                }
                continue;
            }
            let m = match e.name.as_str() {
                "select" => {
                    for &anc in self.open[..i].iter().rev() {
                        if self.is_html(anc, "template") {
                            break;
                        }
                        if self.is_html(anc, "table") {
                            self.mode = Mode::InSelectInTable;
                            return;
                        }
                    }
                    Some(Mode::InSelect)
                }
                "td" | "th" if !last => Some(Mode::InCell),
                "tr" => Some(Mode::InRow),
                "tbody" | "thead" | "tfoot" => Some(Mode::InTableBody),
                "caption" => Some(Mode::InCaption),
                "colgroup" => Some(Mode::InColumnGroup),
                "table" => Some(Mode::InTable),
                "template" => Some(*self.template_modes.last().unwrap_or(&Mode::InTemplate)),
                "head" if !last => Some(Mode::InHead),
                "body" => Some(Mode::InBody),
                "frameset" => Some(Mode::InFrameset),
                "html" => Some(if self.head.is_none() { Mode::BeforeHead } else { Mode::AfterHead }),
                _ => None,
            };
            if let Some(m) = m {
                self.mode = m;
                return;
            }
            if last {
                self.mode = Mode::InBody;
                return;
            }
        }
        self.mode = Mode::InBody;
    }

    // --- Dispatcher ---------------------------------------------------------------------------

    fn is_mathml_text_ip(&self, n: NodeId) -> bool {
        let e = self.el(n);
        e.ns == Namespace::MathMl && matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext")
    }

    fn is_html_ip(&self, n: NodeId) -> bool {
        let e = self.el(n);
        match e.ns {
            Namespace::Svg => matches!(e.name.as_str(), "foreignObject" | "desc" | "title"),
            Namespace::MathMl => {
                e.name == "annotation-xml"
                    && e.attr("encoding").map_or(false, |v| {
                        v.eq_ignore_ascii_case("text/html") || v.eq_ignore_ascii_case("application/xhtml+xml")
                    })
            }
            Namespace::Html => false,
        }
    }

    fn dispatch(&mut self, t: Token) {
        let Some(acn) = self.adjusted_current() else {
            return self.process(self.mode, t);
        };
        let e = self.el(acn);
        let html_rules = e.ns == Namespace::Html
            || (self.is_mathml_text_ip(acn)
                && match &t {
                    Token::StartTag { name, .. } => name != "mglyph" && name != "malignmark",
                    Token::Char(_) => true,
                    _ => false,
                })
            || (e.ns == Namespace::MathMl
                && e.name == "annotation-xml"
                && matches!(&t, Token::StartTag { name, .. } if name == "svg"))
            || (self.is_html_ip(acn) && matches!(t, Token::StartTag { .. } | Token::Char(_)))
            || t == Token::Eof;
        if html_rules {
            self.process(self.mode, t)
        } else {
            self.foreign(t)
        }
    }

    /// Regole per il contenuto estraneo (§13.2.6.5).
    fn foreign(&mut self, t: Token) {
        match t {
            Token::Char('\0') => {
                self.err();
                self.insert_char('\u{fffd}');
            }
            Token::Char(c) => {
                if !is_ws(c) {
                    self.frameset_ok = false;
                }
                self.insert_char(c);
            }
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, ref attrs, .. }
                if BREAKOUT.contains(&name.as_str())
                    || (name == "font" && attrs.iter().any(|a| matches!(a.name.as_str(), "color" | "face" | "size"))) =>
            {
                self.err();
                while let Some(n) = self.current() {
                    let e = self.el(n);
                    if e.ns == Namespace::Html || self.is_mathml_text_ip(n) || self.is_html_ip(n) {
                        break;
                    }
                    self.open.pop();
                }
                self.process(self.mode, t);
            }
            Token::StartTag { mut name, mut attrs, self_closing } => {
                let ns = self.ns(self.adjusted_current().unwrap());
                if ns == Namespace::Svg {
                    if let Some((_, v)) = SVG_TAGS.iter().find(|(k, _)| *k == name) {
                        name = String::from(*v);
                    }
                }
                adjust_foreign_attrs(&mut attrs, ns);
                self.insert_element(&name, ns, attrs);
                if self_closing {
                    self.open.pop();
                }
            }
            Token::EndTag { ref name } if name == "br" || name == "p" => {
                self.err();
                while let Some(n) = self.current() {
                    let e = self.el(n);
                    if e.ns == Namespace::Html || self.is_mathml_text_ip(n) || self.is_html_ip(n) {
                        break;
                    }
                    self.open.pop();
                }
                self.process(self.mode, t);
            }
            Token::EndTag { ref name } => {
                let mut i = self.open.len() - 1;
                if !self.name(self.open[i]).eq_ignore_ascii_case(name) {
                    self.err();
                }
                loop {
                    if i == 0 {
                        return;
                    }
                    let node = self.open[i];
                    if self.name(node).eq_ignore_ascii_case(name) {
                        self.open.truncate(i);
                        return;
                    }
                    i -= 1;
                    if self.ns(self.open[i]) == Namespace::Html {
                        return self.process(self.mode, t);
                    }
                }
            }
            Token::Eof => self.process(self.mode, t),
        }
    }

    fn process(&mut self, mode: Mode, t: Token) {
        match mode {
            Mode::Initial => self.initial(t),
            Mode::BeforeHtml => self.before_html(t),
            Mode::BeforeHead => self.before_head(t),
            Mode::InHead => self.in_head(t),
            Mode::InHeadNoscript => self.in_head_noscript(t),
            Mode::AfterHead => self.after_head(t),
            Mode::InBody => self.in_body(t),
            Mode::Text => self.text(t),
            Mode::InTable => self.in_table(t),
            Mode::InTableText => self.in_table_text(t),
            Mode::InCaption => self.in_caption(t),
            Mode::InColumnGroup => self.in_column_group(t),
            Mode::InTableBody => self.in_table_body(t),
            Mode::InRow => self.in_row(t),
            Mode::InCell => self.in_cell(t),
            Mode::InSelect => self.in_select(t),
            Mode::InSelectInTable => self.in_select_in_table(t),
            Mode::InTemplate => self.in_template(t),
            Mode::AfterBody => self.after_body(t),
            Mode::InFrameset => self.in_frameset(t),
            Mode::AfterFrameset => self.after_frameset(t),
            Mode::AfterAfterBody => self.after_after_body(t),
            Mode::AfterAfterFrameset => self.after_after_frameset(t),
        }
    }

    fn reprocess(&mut self, mode: Mode, t: Token) {
        self.mode = mode;
        self.process(mode, t);
    }

    // --- Modalità -----------------------------------------------------------------------------

    fn initial(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => {}
            Token::Comment(s) => self.insert_comment(s, Some((Document::ROOT, None))),
            Token::Doctype { name, public_id, system_id, force_quirks } => {
                let quirks = doctype_quirks(&name, &public_id, &system_id, force_quirks);
                let d = self.doc.create(NodeData::Doctype {
                    name: name.unwrap_or_default(),
                    public_id: public_id.unwrap_or_default(),
                    system_id: system_id.unwrap_or_default(),
                });
                self.doc.append(Document::ROOT, d);
                self.doc.quirks = quirks;
                self.mode = Mode::BeforeHtml;
            }
            t => {
                self.err();
                self.doc.quirks = QuirksMode::Quirks;
                self.reprocess(Mode::BeforeHtml, t);
            }
        }
    }

    fn before_html(&mut self, t: Token) {
        match t {
            Token::Doctype { .. } => self.err(),
            Token::Comment(s) => self.insert_comment(s, Some((Document::ROOT, None))),
            Token::Char(c) if is_ws(c) => {}
            Token::StartTag { ref name, ref attrs, .. } if name == "html" => {
                let h = self.create_element("html", Namespace::Html, attrs.clone());
                self.doc.append(Document::ROOT, h);
                self.open.push(h);
                self.mode = Mode::BeforeHead;
            }
            Token::EndTag { ref name } if !matches!(name.as_str(), "head" | "body" | "html" | "br") => self.err(),
            t => {
                let h = self.create_element("html", Namespace::Html, Vec::new());
                self.doc.append(Document::ROOT, h);
                self.open.push(h);
                self.reprocess(Mode::BeforeHead, t);
            }
        }
    }

    fn before_head(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => {}
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { ref name, ref attrs, .. } if name == "head" => {
                let h = self.insert_html("head", attrs.clone());
                self.head = Some(h);
                self.mode = Mode::InHead;
            }
            Token::EndTag { ref name } if !matches!(name.as_str(), "head" | "body" | "html" | "br") => self.err(),
            t => {
                let h = self.insert_html("head", Vec::new());
                self.head = Some(h);
                self.reprocess(Mode::InHead, t);
            }
        }
    }

    fn generic_text(&mut self, name: &str, attrs: Vec<Attribute>, state: State) {
        self.insert_html(name, attrs);
        self.tok.state = state;
        self.original_mode = self.mode;
        self.mode = Mode::Text;
    }

    fn in_head(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => self.insert_char(c),
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { name, attrs, .. }
                if matches!(name.as_str(), "base" | "basefont" | "bgsound" | "link" | "meta") =>
            {
                self.insert_html(&name, attrs);
                self.open.pop();
            }
            Token::StartTag { name, attrs, .. } if name == "title" => self.generic_text(&name, attrs, State::Rcdata),
            Token::StartTag { name, attrs, .. } if matches!(name.as_str(), "noframes" | "style") || (self.scripts && name == "noscript") => {
                self.generic_text(&name, attrs, State::Rawtext)
            }
            Token::StartTag { name, attrs, .. } if name == "noscript" => {
                // Scripting disattivato: il contenuto di noscript si analizza come HTML.
                self.insert_html(&name, attrs);
                self.mode = Mode::InHeadNoscript;
            }
            Token::StartTag { name, attrs, .. } if name == "script" => self.generic_text(&name, attrs, State::ScriptData),
            Token::EndTag { ref name } if name == "head" => {
                self.open.pop();
                self.mode = Mode::AfterHead;
            }
            Token::StartTag { name, attrs, .. } if name == "template" => {
                self.insert_html(&name, attrs);
                self.afe.push(Afe::Marker);
                self.frameset_ok = false;
                self.mode = Mode::InTemplate;
                self.template_modes.push(Mode::InTemplate);
            }
            Token::EndTag { ref name } if name == "template" => {
                if !self.in_open("template") {
                    self.err();
                    return;
                }
                self.generate_all_implied_end_tags();
                if !self.is_html(self.cur(), "template") {
                    self.err();
                }
                self.pop_until("template");
                self.clear_afe_to_marker();
                self.template_modes.pop();
                self.reset_mode();
            }
            Token::StartTag { ref name, .. } if name == "head" => self.err(),
            Token::EndTag { ref name } if !matches!(name.as_str(), "body" | "html" | "br") => self.err(),
            t => {
                self.open.pop();
                self.reprocess(Mode::AfterHead, t);
            }
        }
    }

    fn in_head_noscript(&mut self, t: Token) {
        match t {
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::EndTag { ref name } if name == "noscript" => {
                self.open.pop();
                self.mode = Mode::InHead;
            }
            Token::Char(c) if is_ws(c) => self.in_head(t),
            Token::Comment(_) => self.in_head(t),
            Token::StartTag { ref name, .. }
                if matches!(name.as_str(), "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style") =>
            {
                self.in_head(t)
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "head" | "noscript") => self.err(),
            Token::EndTag { ref name } if name != "br" => self.err(),
            t => {
                self.err();
                self.open.pop();
                self.reprocess(Mode::InHead, t);
            }
        }
    }

    fn after_head(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => self.insert_char(c),
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { name, attrs, .. } if name == "body" => {
                self.insert_html(&name, attrs);
                self.frameset_ok = false;
                self.mode = Mode::InBody;
            }
            Token::StartTag { name, attrs, .. } if name == "frameset" => {
                self.insert_html(&name, attrs);
                self.mode = Mode::InFrameset;
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template" | "title"
                ) =>
            {
                self.err();
                let head = self.head.unwrap();
                self.open.push(head);
                self.in_head(t);
                self.open.retain(|&n| n != head);
            }
            Token::EndTag { ref name } if name == "template" => self.in_head(t),
            Token::StartTag { ref name, .. } if name == "head" => self.err(),
            Token::EndTag { ref name } if !matches!(name.as_str(), "body" | "html" | "br") => self.err(),
            t => {
                self.insert_html("body", Vec::new());
                self.reprocess(Mode::InBody, t);
            }
        }
    }

    fn text(&mut self, t: Token) {
        match t {
            Token::Char(c) => self.insert_char(c),
            Token::Eof => {
                self.err();
                self.open.pop();
                let m = self.original_mode;
                self.reprocess(m, t);
            }
            _ => {
                // Fine dello script o di altro testo grezzo: nessuna esecuzione.
                self.open.pop();
                self.mode = self.original_mode;
            }
        }
    }

    fn stop_parsing(&mut self) {
        self.open.clear();
        self.stopped = true;
    }

    fn in_body(&mut self, t: Token) {
        match t {
            Token::Char('\0') => self.err(),
            Token::Char(c) => {
                self.reconstruct_afe();
                self.insert_char(c);
                if !is_ws(c) {
                    self.frameset_ok = false;
                }
            }
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { name, attrs, self_closing } => self.in_body_start(name, attrs, self_closing),
            Token::EndTag { name } => self.in_body_end(name),
            Token::Eof => {
                if !self.template_modes.is_empty() {
                    return self.in_template(Token::Eof);
                }
                self.stop_parsing();
            }
        }
    }

    fn in_body_start(&mut self, name: String, attrs: Vec<Attribute>, self_closing: bool) {
        let n = name.as_str();
        match n {
            "html" => {
                self.err();
                if self.in_open("template") {
                    return;
                }
                let html = self.open[0];
                let e = self.doc.element_mut(html).unwrap();
                for a in attrs {
                    if e.attrs.len() < ATTRS && e.attr(&a.name).is_none() {
                        e.attrs.push(a);
                    }
                }
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template" | "title" => {
                self.in_head(Token::StartTag { name, attrs, self_closing })
            }
            "body" => {
                self.err();
                if self.open.len() == 1 || !self.is_html(self.open[1], "body") || self.in_open("template") {
                    return;
                }
                self.frameset_ok = false;
                let body = self.open[1];
                let e = self.doc.element_mut(body).unwrap();
                for a in attrs {
                    if e.attrs.len() < ATTRS && e.attr(&a.name).is_none() {
                        e.attrs.push(a);
                    }
                }
            }
            "frameset" => {
                self.err();
                if self.open.len() == 1 || !self.is_html(self.open[1], "body") || !self.frameset_ok {
                    return;
                }
                let body = self.open[1];
                self.doc.detach(body);
                self.open.truncate(1);
                self.insert_html(n, attrs);
                self.mode = Mode::InFrameset;
            }
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog" | "dir" | "div" | "dl"
            | "fieldset" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "main" | "menu" | "nav" | "ol"
            | "p" | "search" | "section" | "summary" | "ul" => {
                self.close_p_if_in_button_scope();
                self.insert_html(n, attrs);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p_if_in_button_scope();
                if self.is_html_in(self.cur(), HEADINGS) {
                    self.err();
                    self.open.pop();
                }
                self.insert_html(n, attrs);
            }
            "pre" | "listing" => {
                self.close_p_if_in_button_scope();
                self.insert_html(n, attrs);
                self.skip_lf = true;
                self.frameset_ok = false;
            }
            "form" => {
                let in_template = self.in_open("template");
                if self.form.is_some() && !in_template {
                    self.err();
                    return;
                }
                self.close_p_if_in_button_scope();
                let f = self.insert_html(n, attrs);
                if !in_template {
                    self.form = Some(f);
                }
            }
            "li" | "dd" | "dt" => {
                self.frameset_ok = false;
                let stop: &[&str] = if n == "li" { &["li"] } else { &["dd", "dt"] };
                for i in (0..self.open.len()).rev() {
                    let node = self.open[i];
                    if self.is_html_in(node, stop) {
                        let nn = String::from(self.name(node));
                        self.generate_implied_end_tags(Some(&nn));
                        if !self.is_html(self.cur(), &nn) {
                            self.err();
                        }
                        self.pop_until(&nn);
                        break;
                    }
                    if self.is_special(node) && !self.is_html_in(node, &["address", "div", "p"]) {
                        break;
                    }
                }
                self.close_p_if_in_button_scope();
                self.insert_html(n, attrs);
            }
            "plaintext" => {
                self.close_p_if_in_button_scope();
                self.insert_html(n, attrs);
                self.tok.state = State::Plaintext;
            }
            "button" => {
                if self.in_scope("button", Scope::Default) {
                    self.err();
                    self.generate_implied_end_tags(None);
                    self.pop_until("button");
                }
                self.reconstruct_afe();
                self.insert_html(n, attrs);
                self.frameset_ok = false;
            }
            "a" => {
                let mut existing = None;
                for e in self.afe.iter().rev() {
                    match e {
                        Afe::Marker => break,
                        Afe::El(x, nm, _) if nm == "a" => {
                            existing = Some(*x);
                            break;
                        }
                        _ => {}
                    }
                }
                if let Some(x) = existing {
                    self.err();
                    self.adoption_agency("a");
                    if let Some(i) = self.afe_index(x) {
                        self.afe.remove(i);
                    }
                    self.open.retain(|&o| o != x);
                }
                self.reconstruct_afe();
                let el = self.insert_html(n, attrs.clone());
                self.push_afe(el, n, attrs);
            }
            "b" | "big" | "code" | "em" | "font" | "i" | "s" | "small" | "strike" | "strong" | "tt" | "u" => {
                self.reconstruct_afe();
                let el = self.insert_html(n, attrs.clone());
                self.push_afe(el, n, attrs);
            }
            "nobr" => {
                self.reconstruct_afe();
                if self.in_scope("nobr", Scope::Default) {
                    self.err();
                    self.adoption_agency("nobr");
                    self.reconstruct_afe();
                }
                let el = self.insert_html(n, attrs.clone());
                self.push_afe(el, n, attrs);
            }
            "applet" | "marquee" | "object" => {
                self.reconstruct_afe();
                self.insert_html(n, attrs);
                self.afe.push(Afe::Marker);
                self.frameset_ok = false;
            }
            "table" => {
                if self.doc.quirks != QuirksMode::Quirks {
                    self.close_p_if_in_button_scope();
                }
                self.insert_html(n, attrs);
                self.frameset_ok = false;
                self.mode = Mode::InTable;
            }
            "area" | "br" | "embed" | "img" | "keygen" | "wbr" => {
                self.reconstruct_afe();
                self.insert_html(n, attrs);
                self.open.pop();
                self.frameset_ok = false;
            }
            "input" => {
                self.reconstruct_afe();
                let hidden = attrs.iter().any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden"));
                self.insert_html(n, attrs);
                self.open.pop();
                if !hidden {
                    self.frameset_ok = false;
                }
            }
            "param" | "source" | "track" => {
                self.insert_html(n, attrs);
                self.open.pop();
            }
            "hr" => {
                self.close_p_if_in_button_scope();
                self.insert_html(n, attrs);
                self.open.pop();
                self.frameset_ok = false;
            }
            "image" => {
                self.err();
                self.in_body_start(String::from("img"), attrs, self_closing);
            }
            "textarea" => {
                self.insert_html(n, attrs);
                self.skip_lf = true;
                self.tok.state = State::Rcdata;
                self.original_mode = self.mode;
                self.frameset_ok = false;
                self.mode = Mode::Text;
            }
            "xmp" => {
                self.close_p_if_in_button_scope();
                self.reconstruct_afe();
                self.frameset_ok = false;
                self.generic_text(n, attrs, State::Rawtext);
            }
            "iframe" => {
                self.frameset_ok = false;
                self.generic_text(n, attrs, State::Rawtext);
            }
            "noembed" => self.generic_text(n, attrs, State::Rawtext),
            "noscript" if self.scripts => self.generic_text(n, attrs, State::Rawtext),
            "select" => {
                self.reconstruct_afe();
                self.insert_html(n, attrs);
                self.frameset_ok = false;
                self.mode = if matches!(
                    self.mode,
                    Mode::InTable | Mode::InCaption | Mode::InTableBody | Mode::InRow | Mode::InCell
                ) {
                    Mode::InSelectInTable
                } else {
                    Mode::InSelect
                };
            }
            "optgroup" | "option" => {
                if self.is_html(self.cur(), "option") {
                    self.open.pop();
                }
                self.reconstruct_afe();
                self.insert_html(n, attrs);
            }
            "rb" | "rtc" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end_tags(None);
                    if !self.is_html(self.cur(), "ruby") {
                        self.err();
                    }
                }
                self.insert_html(n, attrs);
            }
            "rp" | "rt" => {
                if self.in_scope("ruby", Scope::Default) {
                    self.generate_implied_end_tags(Some("rtc"));
                    if !self.is_html_in(self.cur(), &["ruby", "rtc"]) {
                        self.err();
                    }
                }
                self.insert_html(n, attrs);
            }
            "math" | "svg" => {
                self.reconstruct_afe();
                let ns = if n == "math" { Namespace::MathMl } else { Namespace::Svg };
                let mut attrs = attrs;
                adjust_foreign_attrs(&mut attrs, ns);
                self.insert_element(n, ns, attrs);
                if self_closing {
                    self.open.pop();
                }
            }
            "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr" => {
                self.err()
            }
            _ => {
                self.reconstruct_afe();
                self.insert_html(n, attrs);
            }
        }
    }

    fn in_body_end(&mut self, name: String) {
        let n = name.as_str();
        match n {
            "template" => self.in_head(Token::EndTag { name }),
            "body" | "html" => {
                if !self.in_scope("body", Scope::Default) {
                    self.err();
                    return;
                }
                self.mode = Mode::AfterBody;
                if n == "html" {
                    self.after_body(Token::EndTag { name });
                }
            }
            "address" | "article" | "aside" | "blockquote" | "button" | "center" | "details" | "dialog" | "dir"
            | "div" | "dl" | "fieldset" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "listing"
            | "main" | "menu" | "nav" | "ol" | "pre" | "search" | "section" | "summary" | "ul" => {
                if !self.in_scope(n, Scope::Default) {
                    self.err();
                    return;
                }
                self.generate_implied_end_tags(None);
                if !self.is_html(self.cur(), n) {
                    self.err();
                }
                self.pop_until(n);
            }
            "form" => {
                if !self.in_open("template") {
                    let node = self.form.take();
                    match node {
                        Some(f) if self.node_in_scope(f, Scope::Default) => {
                            self.generate_implied_end_tags(None);
                            if self.cur() != f {
                                self.err();
                            }
                            self.open.retain(|&x| x != f);
                        }
                        _ => self.err(),
                    }
                } else {
                    if !self.in_scope("form", Scope::Default) {
                        self.err();
                        return;
                    }
                    self.generate_implied_end_tags(None);
                    if !self.is_html(self.cur(), "form") {
                        self.err();
                    }
                    self.pop_until("form");
                }
            }
            "p" => {
                if !self.in_scope("p", Scope::Button) {
                    self.err();
                    self.insert_html("p", Vec::new());
                }
                self.close_p();
            }
            "li" => {
                if !self.in_scope("li", Scope::ListItem) {
                    self.err();
                    return;
                }
                self.generate_implied_end_tags(Some("li"));
                if !self.is_html(self.cur(), "li") {
                    self.err();
                }
                self.pop_until("li");
            }
            "dd" | "dt" => {
                if !self.in_scope(n, Scope::Default) {
                    self.err();
                    return;
                }
                self.generate_implied_end_tags(Some(n));
                if !self.is_html(self.cur(), n) {
                    self.err();
                }
                self.pop_until(n);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if !self.in_scope_where(Scope::Default, |b, x| b.is_html_in(x, HEADINGS)) {
                    self.err();
                    return;
                }
                self.generate_implied_end_tags(None);
                if !self.is_html(self.cur(), n) {
                    self.err();
                }
                self.pop_until_one_of(HEADINGS);
            }
            _ if FORMATTING.contains(&n) => {
                if !self.adoption_agency(n) {
                    self.any_other_end_tag(n);
                }
            }
            "applet" | "marquee" | "object" => {
                if !self.in_scope(n, Scope::Default) {
                    self.err();
                    return;
                }
                self.generate_implied_end_tags(None);
                if !self.is_html(self.cur(), n) {
                    self.err();
                }
                self.pop_until(n);
                self.clear_afe_to_marker();
            }
            "br" => {
                self.err();
                self.in_body_start(String::from("br"), Vec::new(), false);
            }
            _ => self.any_other_end_tag(n),
        }
    }

    fn any_other_end_tag(&mut self, name: &str) {
        for i in (0..self.open.len()).rev() {
            self.spend(8);
            let node = self.open[i];
            if self.is_html(node, name) {
                self.generate_implied_end_tags(Some(name));
                if self.cur() != node {
                    self.err();
                }
                self.open.truncate(i);
                return;
            }
            if self.is_special(node) {
                self.err();
                return;
            }
        }
    }

    fn clear_to_table_context(&mut self, names: &[&str]) {
        while let Some(n) = self.current() {
            if self.is_html_in(n, names) {
                break;
            }
            self.open.pop();
        }
    }

    fn in_table(&mut self, t: Token) {
        match t {
            Token::Char(_) if self.is_html_in(self.cur(), &["table", "tbody", "template", "tfoot", "thead", "tr"]) => {
                self.pending_table_text.clear();
                self.original_mode = self.mode;
                self.reprocess(Mode::InTableText, t);
            }
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { name, attrs, self_closing } => match name.as_str() {
                "caption" => {
                    self.clear_to_table_context(&["table", "template", "html"]);
                    self.afe.push(Afe::Marker);
                    self.insert_html(&name, attrs);
                    self.mode = Mode::InCaption;
                }
                "colgroup" => {
                    self.clear_to_table_context(&["table", "template", "html"]);
                    self.insert_html(&name, attrs);
                    self.mode = Mode::InColumnGroup;
                }
                "col" => {
                    self.clear_to_table_context(&["table", "template", "html"]);
                    self.insert_html("colgroup", Vec::new());
                    self.reprocess(Mode::InColumnGroup, Token::StartTag { name, attrs, self_closing });
                }
                "tbody" | "tfoot" | "thead" => {
                    self.clear_to_table_context(&["table", "template", "html"]);
                    self.insert_html(&name, attrs);
                    self.mode = Mode::InTableBody;
                }
                "td" | "th" | "tr" => {
                    self.clear_to_table_context(&["table", "template", "html"]);
                    self.insert_html("tbody", Vec::new());
                    self.reprocess(Mode::InTableBody, Token::StartTag { name, attrs, self_closing });
                }
                "table" => {
                    self.err();
                    if !self.in_scope("table", Scope::Table) {
                        return;
                    }
                    self.pop_until("table");
                    self.reset_mode();
                    let m = self.mode;
                    self.process(m, Token::StartTag { name, attrs, self_closing });
                }
                "style" | "script" | "template" => self.in_head(Token::StartTag { name, attrs, self_closing }),
                "input"
                    if attrs.iter().any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden")) =>
                {
                    self.err();
                    self.insert_html(&name, attrs);
                    self.open.pop();
                }
                "form" => {
                    self.err();
                    if self.in_open("template") || self.form.is_some() {
                        return;
                    }
                    let f = self.insert_html(&name, attrs);
                    self.form = Some(f);
                    self.open.pop();
                }
                _ => self.in_table_anything_else(Token::StartTag { name, attrs, self_closing }),
            },
            Token::EndTag { ref name } if name == "table" => {
                if !self.in_scope("table", Scope::Table) {
                    self.err();
                    return;
                }
                self.pop_until("table");
                self.reset_mode();
            }
            Token::EndTag { ref name }
                if matches!(
                    name.as_str(),
                    "body" | "caption" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
                ) =>
            {
                self.err()
            }
            Token::EndTag { ref name } if name == "template" => self.in_head(t),
            Token::Eof => self.in_body(t),
            t => self.in_table_anything_else(t),
        }
    }

    fn in_table_anything_else(&mut self, t: Token) {
        self.err();
        self.foster = true;
        self.in_body(t);
        self.foster = false;
    }

    fn in_table_text(&mut self, t: Token) {
        match t {
            Token::Char('\0') => self.err(),
            Token::Char(c) => self.pending_table_text.push(c),
            t => {
                let chars = core::mem::take(&mut self.pending_table_text);
                if chars.chars().any(|c| !is_ws(c)) {
                    self.err();
                    self.foster = true;
                    for c in chars.chars() {
                        self.in_body(Token::Char(c));
                    }
                    self.foster = false;
                } else {
                    for c in chars.chars() {
                        self.insert_char(c);
                    }
                }
                let m = self.original_mode;
                self.reprocess(m, t);
            }
        }
    }

    fn close_caption(&mut self) -> bool {
        if !self.in_scope("caption", Scope::Table) {
            self.err();
            return false;
        }
        self.generate_implied_end_tags(None);
        if !self.is_html(self.cur(), "caption") {
            self.err();
        }
        self.pop_until("caption");
        self.clear_afe_to_marker();
        self.mode = Mode::InTable;
        true
    }

    fn in_caption(&mut self, t: Token) {
        match t {
            Token::EndTag { ref name } if name == "caption" => {
                self.close_caption();
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
                ) =>
            {
                if self.close_caption() {
                    self.in_table(t);
                }
            }
            Token::EndTag { ref name } if name == "table" => {
                if self.close_caption() {
                    self.in_table(t);
                }
            }
            Token::EndTag { ref name }
                if matches!(
                    name.as_str(),
                    "body" | "col" | "colgroup" | "html" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
                ) =>
            {
                self.err()
            }
            t => self.in_body(t),
        }
    }

    fn in_column_group(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => self.insert_char(c),
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { name, attrs, .. } if name == "col" => {
                self.insert_html(&name, attrs);
                self.open.pop();
            }
            Token::EndTag { ref name } if name == "colgroup" => {
                if !self.is_html(self.cur(), "colgroup") {
                    self.err();
                    return;
                }
                self.open.pop();
                self.mode = Mode::InTable;
            }
            Token::EndTag { ref name } if name == "col" => self.err(),
            Token::StartTag { ref name, .. } | Token::EndTag { ref name } if name == "template" => self.in_head(t),
            Token::Eof => self.in_body(t),
            t => {
                if !self.is_html(self.cur(), "colgroup") {
                    self.err();
                    return;
                }
                self.open.pop();
                self.reprocess(Mode::InTable, t);
            }
        }
    }

    fn in_table_body(&mut self, t: Token) {
        match t {
            Token::StartTag { name, attrs, self_closing } if name == "tr" => {
                let _ = self_closing;
                self.clear_to_table_context(&["tbody", "tfoot", "thead", "template", "html"]);
                self.insert_html(&name, attrs);
                self.mode = Mode::InRow;
            }
            Token::StartTag { ref name, .. } if name == "th" || name == "td" => {
                self.err();
                self.clear_to_table_context(&["tbody", "tfoot", "thead", "template", "html"]);
                self.insert_html("tr", Vec::new());
                self.reprocess(Mode::InRow, t);
            }
            Token::EndTag { ref name } if matches!(name.as_str(), "tbody" | "tfoot" | "thead") => {
                if !self.in_scope(name, Scope::Table) {
                    self.err();
                    return;
                }
                self.clear_to_table_context(&["tbody", "tfoot", "thead", "template", "html"]);
                self.open.pop();
                self.mode = Mode::InTable;
            }
            Token::StartTag { ref name, .. }
                if matches!(name.as_str(), "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead") =>
            {
                self.table_body_exit(t)
            }
            Token::EndTag { ref name } if name == "table" => self.table_body_exit(t),
            Token::EndTag { ref name }
                if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr") =>
            {
                self.err()
            }
            t => self.in_table(t),
        }
    }

    fn table_body_exit(&mut self, t: Token) {
        if !self.in_scope_where(Scope::Table, |b, n| b.is_html_in(n, &["tbody", "thead", "tfoot"])) {
            self.err();
            return;
        }
        self.clear_to_table_context(&["tbody", "tfoot", "thead", "template", "html"]);
        self.open.pop();
        self.reprocess(Mode::InTable, t);
    }

    fn close_row(&mut self) -> bool {
        if !self.in_scope("tr", Scope::Table) {
            self.err();
            return false;
        }
        self.clear_to_table_context(&["tr", "template", "html"]);
        self.open.pop();
        self.mode = Mode::InTableBody;
        true
    }

    fn in_row(&mut self, t: Token) {
        match t {
            Token::StartTag { name, attrs, .. } if name == "th" || name == "td" => {
                self.clear_to_table_context(&["tr", "template", "html"]);
                self.insert_html(&name, attrs);
                self.mode = Mode::InCell;
                self.afe.push(Afe::Marker);
            }
            Token::EndTag { ref name } if name == "tr" => {
                self.close_row();
            }
            Token::StartTag { ref name, .. }
                if matches!(name.as_str(), "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr") =>
            {
                if self.close_row() {
                    self.in_table_body(t);
                }
            }
            Token::EndTag { ref name } if name == "table" => {
                if self.close_row() {
                    self.in_table_body(t);
                }
            }
            Token::EndTag { ref name } if matches!(name.as_str(), "tbody" | "tfoot" | "thead") => {
                if !self.in_scope(name, Scope::Table) {
                    self.err();
                    return;
                }
                if self.close_row() {
                    self.in_table_body(t);
                }
            }
            Token::EndTag { ref name }
                if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th") =>
            {
                self.err()
            }
            t => self.in_table(t),
        }
    }

    fn close_cell(&mut self) {
        self.generate_implied_end_tags(None);
        if !self.is_html_in(self.cur(), &["td", "th"]) {
            self.err();
        }
        self.pop_until_one_of(&["td", "th"]);
        self.clear_afe_to_marker();
        self.mode = Mode::InRow;
    }

    fn in_cell(&mut self, t: Token) {
        match t {
            Token::EndTag { ref name } if name == "td" || name == "th" => {
                if !self.in_scope(name, Scope::Table) {
                    self.err();
                    return;
                }
                self.generate_implied_end_tags(None);
                if !self.is_html(self.cur(), name) {
                    self.err();
                }
                self.pop_until(name);
                self.clear_afe_to_marker();
                self.mode = Mode::InRow;
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
                ) =>
            {
                if !self.in_scope_where(Scope::Table, |b, n| b.is_html_in(n, &["td", "th"])) {
                    self.err();
                    return;
                }
                self.close_cell();
                self.in_row(t);
            }
            Token::EndTag { ref name } if matches!(name.as_str(), "body" | "caption" | "col" | "colgroup" | "html") => {
                self.err()
            }
            Token::EndTag { ref name } if matches!(name.as_str(), "table" | "tbody" | "tfoot" | "thead" | "tr") => {
                if !self.in_scope(name, Scope::Table) {
                    self.err();
                    return;
                }
                self.close_cell();
                self.in_row(t);
            }
            t => self.in_body(t),
        }
    }

    fn in_select(&mut self, t: Token) {
        match t {
            Token::Char('\0') => self.err(),
            Token::Char(c) => self.insert_char(c),
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { name, attrs, .. } if name == "option" => {
                if self.is_html(self.cur(), "option") {
                    self.open.pop();
                }
                self.insert_html(&name, attrs);
            }
            Token::StartTag { name, attrs, .. } if name == "optgroup" => {
                if self.is_html(self.cur(), "option") {
                    self.open.pop();
                }
                if self.is_html(self.cur(), "optgroup") {
                    self.open.pop();
                }
                self.insert_html(&name, attrs);
            }
            Token::StartTag { name, attrs, .. } if name == "hr" => {
                if self.is_html(self.cur(), "option") {
                    self.open.pop();
                }
                if self.is_html(self.cur(), "optgroup") {
                    self.open.pop();
                }
                self.insert_html(&name, attrs);
                self.open.pop();
            }
            Token::EndTag { ref name } if name == "optgroup" => {
                let len = self.open.len();
                if self.is_html(self.cur(), "option") && len >= 2 && self.is_html(self.open[len - 2], "optgroup") {
                    self.open.pop();
                }
                if self.is_html(self.cur(), "optgroup") {
                    self.open.pop();
                } else {
                    self.err();
                }
            }
            Token::EndTag { ref name } if name == "option" => {
                if self.is_html(self.cur(), "option") {
                    self.open.pop();
                } else {
                    self.err();
                }
            }
            Token::EndTag { ref name } if name == "select" => {
                if !self.in_scope("select", Scope::Select) {
                    self.err();
                    return;
                }
                self.pop_until("select");
                self.reset_mode();
            }
            Token::StartTag { ref name, .. } if name == "select" => {
                self.err();
                if self.in_scope("select", Scope::Select) {
                    self.pop_until("select");
                    self.reset_mode();
                }
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "input" | "keygen" | "textarea") => {
                self.err();
                if !self.in_scope("select", Scope::Select) {
                    return;
                }
                self.pop_until("select");
                self.reset_mode();
                let m = self.mode;
                self.process(m, t);
            }
            Token::StartTag { ref name, .. } if name == "script" || name == "template" => self.in_head(t),
            Token::EndTag { ref name } if name == "template" => self.in_head(t),
            Token::Eof => self.in_body(t),
            _ => self.err(),
        }
    }

    fn in_select_in_table(&mut self, t: Token) {
        const T: &[&str] = &["caption", "table", "tbody", "tfoot", "thead", "tr", "td", "th"];
        match t {
            Token::StartTag { ref name, .. } if T.contains(&name.as_str()) => {
                self.err();
                self.pop_until("select");
                self.reset_mode();
                let m = self.mode;
                self.process(m, t);
            }
            Token::EndTag { ref name } if T.contains(&name.as_str()) => {
                self.err();
                if !self.in_scope(name, Scope::Table) {
                    return;
                }
                self.pop_until("select");
                self.reset_mode();
                let m = self.mode;
                self.process(m, t);
            }
            t => self.in_select(t),
        }
    }

    fn in_template(&mut self, t: Token) {
        match t {
            Token::Char(_) | Token::Comment(_) | Token::Doctype { .. } => self.in_body(t),
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "base" | "basefont" | "bgsound" | "link" | "meta" | "noframes" | "script" | "style" | "template" | "title"
                ) =>
            {
                self.in_head(t)
            }
            Token::EndTag { ref name } if name == "template" => self.in_head(t),
            Token::StartTag { ref name, .. } => {
                let m = match name.as_str() {
                    "caption" | "colgroup" | "tbody" | "tfoot" | "thead" => Mode::InTable,
                    "col" => Mode::InColumnGroup,
                    "tr" => Mode::InTableBody,
                    "td" | "th" => Mode::InRow,
                    _ => Mode::InBody,
                };
                self.template_modes.pop();
                self.template_modes.push(m);
                self.reprocess(m, t);
            }
            Token::EndTag { .. } => self.err(),
            Token::Eof => {
                if !self.in_open("template") {
                    self.stop_parsing();
                    return;
                }
                self.err();
                self.pop_until("template");
                self.clear_afe_to_marker();
                self.template_modes.pop();
                self.reset_mode();
                let m = self.mode;
                self.process(m, t);
            }
        }
    }

    fn after_body(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => self.in_body(t),
            Token::Comment(s) => {
                let html = self.open[0];
                self.insert_comment(s, Some((html, None)));
            }
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::EndTag { ref name } if name == "html" => self.mode = Mode::AfterAfterBody,
            Token::Eof => self.stop_parsing(),
            t => {
                self.err();
                self.reprocess(Mode::InBody, t);
            }
        }
    }

    fn in_frameset(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => self.insert_char(c),
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { name, attrs, .. } if name == "frameset" => {
                self.insert_html(&name, attrs);
            }
            Token::EndTag { ref name } if name == "frameset" => {
                if self.open.len() == 1 {
                    self.err();
                    return;
                }
                self.open.pop();
                if !self.is_html(self.cur(), "frameset") {
                    self.mode = Mode::AfterFrameset;
                }
            }
            Token::StartTag { name, attrs, .. } if name == "frame" => {
                self.insert_html(&name, attrs);
                self.open.pop();
            }
            Token::StartTag { ref name, .. } if name == "noframes" => self.in_head(t),
            Token::Eof => self.stop_parsing(),
            _ => self.err(),
        }
    }

    fn after_frameset(&mut self, t: Token) {
        match t {
            Token::Char(c) if is_ws(c) => self.insert_char(c),
            Token::Comment(s) => self.insert_comment(s, None),
            Token::Doctype { .. } => self.err(),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::EndTag { ref name } if name == "html" => self.mode = Mode::AfterAfterFrameset,
            Token::StartTag { ref name, .. } if name == "noframes" => self.in_head(t),
            Token::Eof => self.stop_parsing(),
            _ => self.err(),
        }
    }

    fn after_after_body(&mut self, t: Token) {
        match t {
            Token::Comment(s) => self.insert_comment(s, Some((Document::ROOT, None))),
            Token::Doctype { .. } => self.in_body(t),
            Token::Char(c) if is_ws(c) => self.in_body(t),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::Eof => self.stop_parsing(),
            t => {
                self.err();
                self.reprocess(Mode::InBody, t);
            }
        }
    }

    fn after_after_frameset(&mut self, t: Token) {
        match t {
            Token::Comment(s) => self.insert_comment(s, Some((Document::ROOT, None))),
            Token::Doctype { .. } => self.in_body(t),
            Token::Char(c) if is_ws(c) => self.in_body(t),
            Token::StartTag { ref name, .. } if name == "html" => self.in_body(t),
            Token::StartTag { ref name, .. } if name == "noframes" => self.in_head(t),
            Token::Eof => self.stop_parsing(),
            _ => self.err(),
        }
    }
}
