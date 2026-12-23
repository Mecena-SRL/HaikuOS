//! Il documento ad arena: i nodi vivono in un elenco e si riferiscono per indice ([`NodeId`]). Niente conteggio
//! dei riferimenti: il posto di un nodo staccato torna libero quando la pagina dice che nessuno lo usa più.

use crate::html::tokenizer::Attribute;
use crate::js::value::Str;
use crate::mem::Free;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ops::{Index, IndexMut};

pub type NodeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Namespace {
    Html,
    Svg,
    MathMl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuirksMode {
    NoQuirks,
    LimitedQuirks,
    Quirks,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub ns: Namespace,
    pub attrs: Vec<Attribute>,
    /// Per `<template>`: il frammento che ne contiene i figli.
    pub template_contents: Option<NodeId>,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name == name).map(|a| a.value.as_str())
    }

    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.attr("class").map_or(false, |c| c.split_ascii_whitespace().any(|x| x == class))
    }

    pub fn is_html(&self, name: &str) -> bool {
        self.ns == Namespace::Html && self.name == name
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeData {
    Document,
    DocumentFragment,
    Doctype { name: String, public_id: String, system_id: String },
    Element(Element),
    Text(String),
    Comment(String),
}

impl NodeData {
    /// I byte dei suoi testi, più o meno.
    pub fn size(&self) -> usize {
        match self {
            NodeData::Text(t) | NodeData::Comment(t) => t.len(),
            NodeData::Element(e) => e.attrs.iter().fold(e.name.len(), |n, a| n + a.name.len() + a.value.len() + 4),
            _ => 64,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

/// Quello che chi guarda (o uno script) ha cambiato in un campo, diverso da quello scritto nella pagina.
#[derive(Debug, Clone, Default)]
pub struct Field {
    pub value: Option<String>,
    pub checked: Option<bool>,
    pub mixed: bool,
    /// Le cifre battute fin qui in una data non ancora finita.
    pub part: String,
    /// Testo scelto: inizio, fine (in caratteri UTF-16) e se è all'indietro.
    pub sel: (u32, u32, bool),
    /// Perché il campo non va bene, detto dalla pagina (`setCustomValidity`).
    pub error: String,
}

/// L'elenco dei nodi, a blocchi: crescendo non si copia, e nessuno chiede tanta memoria in un pezzo solo.
#[derive(Debug, Clone, Default)]
pub struct Nodes {
    parts: Vec<Vec<Node>>,
    len: usize,
}

const PART: usize = 512;

impl Nodes {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn get(&self, n: NodeId) -> Option<&Node> {
        self.parts.get(n / PART)?.get(n % PART)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Node> {
        self.parts.iter().flatten()
    }
    fn push(&mut self, node: Node) {
        if self.len % PART == 0 {
            // il primo blocco cresce da sé: i documenti piccoli sono tanti
            self.parts.push(Vec::with_capacity(if self.len == 0 { 0 } else { PART }));
        }
        self.parts[self.len / PART].push(node);
        self.len += 1;
    }
}

impl Index<NodeId> for Nodes {
    type Output = Node;
    #[inline]
    fn index(&self, n: NodeId) -> &Node {
        &self.parts[n / PART][n % PART]
    }
}

impl IndexMut<NodeId> for Nodes {
    #[inline]
    fn index_mut(&mut self, n: NodeId) -> &mut Node {
        &mut self.parts[n / PART][n % PART]
    }
}

#[derive(Debug, Clone)]
pub struct Document {
    pub nodes: Nodes,
    pub quirks: QuirksMode,
    pub fields: BTreeMap<NodeId, Field>,
    /// Sopra a tutto, nell'ordine in cui si sono aperti: finestre di dialogo (true = bloccano il resto) e riquadri.
    pub top: Vec<(NodeId, bool)>,
    /// Fogli cambiati dagli script: il testo che vale al posto di quello dell'elemento (0 = della pagina intera).
    pub sheets: BTreeMap<NodeId, Str>,
    /// Chi ha lasciato il suo posto dall'ultimo calcolo degli stili.
    pub cut: Vec<u32>,
    /// La memoria non bastava: il resto della pagina non c'è.
    pub short: bool,
    /// Posti liberi da riusare.
    vacant: Vec<u32>,
    /// I passi che lo script può fare prima di guardare l'ora: li spende anche chi percorre l'albero per conto suo.
    pub(crate) fuel: Cell<i64>,
    /// La memoria del sistema, e se una copia o un testo non ci stava: chi li ha chiesti si ferma.
    pub(crate) free: Free,
    pub(crate) dry: Cell<bool>,
}

/// Un lavoro più lungo di così non è di una pagina vera: chi cerca nell'albero si ferma dov'è.
pub(crate) const TIRED: i64 = 1 << 26;

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub const ROOT: NodeId = 0;

    pub fn new() -> Self {
        let mut nodes = Nodes::default();
        nodes.push(Node { parent: None, children: Vec::new(), data: NodeData::Document });
        Self {
            nodes,
            quirks: QuirksMode::NoQuirks,
            fields: BTreeMap::new(),
            top: Vec::new(),
            sheets: BTreeMap::new(),
            cut: Vec::new(),
            short: false,
            vacant: Vec::new(),
            fuel: Cell::new(0),
            free: Free::default(),
            dry: Cell::new(false),
        }
    }

    /// Altri `n` passi sull'albero. Falso: sono troppi, è ora di smettere.
    #[inline]
    pub fn toil(&self, n: usize) -> bool {
        self.fuel.set(self.fuel.get().saturating_sub_unsigned(n as u64));
        self.fuel.get() > -TIRED
    }
    /// C'è posto per altri `n` byte?
    #[inline]
    pub fn fits(&self, n: usize) -> bool {
        let ok = self.free.room(n);
        if !ok {
            self.dry.set(true);
            self.fuel.set(self.fuel.get().min(0));
        }
        ok
    }

    pub fn create(&mut self, data: NodeData) -> NodeId {
        let node = Node { parent: None, children: Vec::new(), data };
        match self.vacant.pop() {
            Some(n) => {
                self.nodes[n as usize] = node;
                n as usize
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() - 1
            }
        }
    }
    /// Quali posti sono liberi.
    pub fn vacant(&self) -> Vec<bool> {
        let mut v = alloc::vec![false; self.nodes.len()];
        self.vacant.iter().for_each(|n| v[*n as usize] = true);
        v
    }
    fn gone(&mut self, id: NodeId) {
        self.cut.push(id as u32);
        // chi va e viene ci sta una volta sola
        if self.cut.len() > self.nodes.len() * 2 {
            self.cut.sort_unstable();
            self.cut.dedup();
        }
    }
    /// Il posto di un nodo che nessuno usa più.
    pub fn recycle(&mut self, id: NodeId) {
        self.nodes[id] = Node { parent: None, children: Vec::new(), data: NodeData::Comment(String::new()) };
        self.fields.remove(&id);
        self.sheets.remove(&id);
        self.top.retain(|t| t.0 != id);
        self.gone(id);
        self.vacant.push(id as u32);
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id].data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        match &mut self.nodes[id].data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn detach(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id].parent.take() {
            let kids = &mut self.nodes[p].children;
            if let Some(i) = kids.iter().rposition(|&c| c == id) {
                kids.remove(i);
            }
            self.gone(id);
        }
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
    }

    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: NodeId) {
        self.detach(child);
        let pos = self.nodes[parent].children.iter().rposition(|&c| c == before).unwrap_or(self.nodes[parent].children.len());
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.insert(pos, child);
    }

    /// Sposta tutti i figli di `from` in coda a `to`.
    pub fn reparent_children(&mut self, from: NodeId, to: NodeId) {
        let kids = core::mem::take(&mut self.nodes[from].children);
        for k in kids {
            self.nodes[k].parent = Some(to);
            self.nodes[to].children.push(k);
        }
    }

    /// Fratello elemento precedente (per i selettori CSS).
    pub fn prev_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.parent(id)?;
        let kids = self.children(p);
        let i = kids.iter().position(|&c| c == id)?;
        kids[..i].iter().rev().copied().find(|&k| self.element(k).is_some())
    }

    pub fn next_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.parent(id)?;
        let kids = self.children(p);
        let i = kids.iter().position(|&c| c == id)?;
        kids[i + 1..].iter().copied().find(|&k| self.element(k).is_some())
    }

    /// Nodi in ordine di documento a partire da `root` (incluso).
    pub fn descendants(&self, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = alloc::vec![root];
        while let Some(n) = stack.pop() {
            out.push(n);
            for &c in self.nodes[n].children.iter().rev() {
                stack.push(c);
            }
        }
        self.toil(out.len());
        out
    }

    /// Come `descendants`, senza `root` e senza farne prima l'elenco.
    pub fn walk(&self, root: NodeId) -> Walk<'_> {
        Walk(self, alloc::vec![self.nodes[root].children.iter()])
    }

    /// Primo elemento HTML con questo nome, in ordine di documento.
    pub fn find(&self, name: &str) -> Option<NodeId> {
        self.descendants(Self::ROOT).into_iter().find(|&n| self.element(n).map_or(false, |e| e.is_html(name)))
    }

    pub fn find_all_in(&self, root: NodeId, name: &str) -> Vec<NodeId> {
        self.descendants(root).into_iter().filter(|&n| self.element(n).is_some_and(|e| e.name == name)).collect()
    }

    pub fn find_all(&self, name: &str) -> Vec<NodeId> {
        self.descendants(Self::ROOT).into_iter().filter(|&n| self.element(n).map_or(false, |e| e.is_html(name))).collect()
    }

    pub fn get_element_by_id(&self, id: &str) -> Option<NodeId> {
        self.descendants(Self::ROOT).into_iter().find(|&n| self.element(n).and_then(|e| e.id()) == Some(id))
    }

    /// Testo concatenato dei discendenti (come `textContent`).
    pub fn text_content(&self, id: NodeId) -> String {
        let texts = || core::iter::once(id).chain(self.walk(id)).filter_map(|n| if let NodeData::Text(t) = &self.nodes[n].data { Some(t.as_str()) } else { None });
        let (mut s, n) = (String::new(), texts().map(str::len).sum());
        if self.fits(n) {
            s.reserve_exact(n);
            texts().for_each(|t| s.push_str(t));
        }
        s
    }

    /// Titolo del documento con gli spazi compressi.
    pub fn title(&self) -> Option<String> {
        let t = self.find("title")?;
        let raw = self.text_content(t);
        let mut out = String::new();
        for w in raw.split_ascii_whitespace() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(w);
        }
        Some(out)
    }

    /// `<meta name="theme-color" content="#rrggbb">` (anche #rgb) come 0xFFRRGGBB: il colore che il
    /// sito chiede per la cornice del browser.
    pub fn theme_color(&self) -> Option<u32> {
        let m = self.find_all("meta").into_iter().filter_map(|m| self.element(m)).find(|e| e.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("theme-color")))?;
        let h = m.attr("content")?.trim().strip_prefix('#')?;
        let v = u32::from_str_radix(h, 16).ok()?;
        match h.len() {
            6 => Some(0xFF00_0000 | v),
            3 => Some(0xFF00_0000 | (v >> 8 & 15) * 0x11_0000 | (v >> 4 & 15) * 0x1100 | (v & 15) * 0x11),
            _ => None,
        }
    }

    /// Serializzazione nel formato degli alberi di html5lib-tests (`| <html>` ...).
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for &c in self.children(Self::ROOT) {
            self.dump_node(c, 0, &mut out);
        }
        out
    }

    fn dump_node(&self, id: NodeId, depth: usize, out: &mut String) {
        let pad = |out: &mut String, d: usize| {
            out.push_str("| ");
            for _ in 0..d {
                out.push_str("  ");
            }
        };
        pad(out, depth);
        match &self.nodes[id].data {
            NodeData::Document | NodeData::DocumentFragment => {}
            NodeData::Doctype { name, public_id, system_id } => {
                out.push_str("<!DOCTYPE ");
                out.push_str(name);
                if !public_id.is_empty() || !system_id.is_empty() {
                    out.push_str(&alloc::format!(" \"{}\" \"{}\"", public_id, system_id));
                }
                out.push('>');
            }
            NodeData::Text(t) => {
                out.push('"');
                out.push_str(t);
                out.push('"');
            }
            NodeData::Comment(c) => {
                out.push_str("<!-- ");
                out.push_str(c);
                out.push_str(" -->");
            }
            NodeData::Element(e) => {
                out.push('<');
                match e.ns {
                    Namespace::Svg => out.push_str("svg "),
                    Namespace::MathMl => out.push_str("math "),
                    Namespace::Html => {}
                }
                out.push_str(&e.name);
                out.push('>');
                let mut attrs: Vec<(String, &str)> = e
                    .attrs
                    .iter()
                    .map(|a| {
                        let n = match a.name.split_once(':') {
                            Some((p @ ("xlink" | "xml" | "xmlns"), l)) if e.ns != Namespace::Html => alloc::format!("{p} {l}"),
                            _ => a.name.clone(),
                        };
                        (n, a.value.as_str())
                    })
                    .collect();
                attrs.sort();
                for (n, v) in attrs {
                    out.push('\n');
                    pad(out, depth + 1);
                    out.push_str(&alloc::format!("{}=\"{}\"", n, v));
                }
            }
        }
        out.push('\n');
        if let Some(tc) = self.element(id).and_then(|e| e.template_contents) {
            pad(out, depth + 1);
            out.push_str("content\n");
            for &c in self.children(tc) {
                self.dump_node(c, depth + 2, out);
            }
        }
        for &c in &self.nodes[id].children {
            self.dump_node(c, depth + 1, out);
        }
    }
}

/// I discendenti di un nodo in ordine di documento, finché chi li chiede ha passi da spendere.
pub struct Walk<'a>(&'a Document, Vec<core::slice::Iter<'a, NodeId>>);

impl Iterator for Walk<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        loop {
            match self.1.last_mut()?.next() {
                Some(_) if !self.0.toil(1) => return None,
                Some(&n) => {
                    if !self.0.nodes[n].children.is_empty() {
                        self.1.push(self.0.nodes[n].children.iter());
                    }
                    return Some(n);
                }
                None => {
                    self.1.pop();
                }
            }
        }
    }
}
