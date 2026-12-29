//! I nodi: come cambia il documento (e chi lo deve sapere), le ricerche, e le funzioni di `Node`, `Element` e
//! `Document`. Ogni cambio passa da `attach`, `detach`, `set_attr` e `set_data`.
use super::lists::{List, Pick};
use super::*;
use crate::css::selector::{parse_selectors, Matcher};
use crate::css::syntax::weight;
use crate::dom::{Element, Namespace, Steps};
use crate::html::tokenizer::Attribute;
use crate::mem::EACH;
use crate::url::Url;
use alloc::format;

/// Un nodo che un `MutationObserver` guarda.
pub struct Watch {
    pub who: O,
    pub node: NodeId,
    fl: u8,
    /// Solo questi attributi (vuoto = tutti).
    only: Vec<String>,
}
const W_KIDS: u8 = 1;
const W_ATTR: u8 = 2;
const W_DATA: u8 = 4;
const W_SUB: u8 = 8;
const W_OLD_ATTR: u8 = 16;
const W_OLD_DATA: u8 = 32;

enum Change<'a> {
    Kids { add: &'a [NodeId], del: &'a [NodeId], prev: Option<NodeId>, next: Option<NodeId> },
    Attr(&'a str, Option<String>),
    Data(String),
}

/// Un avviso per un elemento con una classe della pagina.
pub enum React {
    Make(NodeId),
    Join(NodeId),
    Leave(NodeId),
    Attr(NodeId, String, Option<String>, Option<String>),
    /// È cambiato lo `style` che un oggetto regola tiene per sé.
    Style(NodeId),
}
impl React {
    pub fn node(&self) -> NodeId {
        match self {
            React::Make(n) | React::Join(n) | React::Leave(n) | React::Attr(n, ..) | React::Style(n) => *n,
        }
    }
}
/// Una classe registrata con `customElements.define`.
pub struct Custom {
    /// L'elemento a cui si applica: il suo nome stesso, o uno di serie (`extends`).
    pub base: String,
    pub ctor: O,
    /// `connectedCallback`, `disconnectedCallback`, `attributeChangedCallback`
    pub calls: [Value; 3],
    pub attrs: Vec<String>,
}
impl Custom {
    pub fn mark(&self, st: &mut Marks) {
        st.push(self.ctor);
        st.extend(self.calls.iter().filter_map(|c| c.obj()));
    }
}

// ── Testo HTML ────────────────────────────────────────────────────────────────────────────────

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const RAW: &[&str] = &["script", "style", "xmp", "iframe", "noembed", "noframes", "plaintext"];

fn esc(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}
/// Scrive un nodo come HTML. I nodi aperti stanno in un elenco: un documento profondo non riempie la pila.
pub fn serialize(doc: &Document, id: NodeId, out: &mut String) {
    /// Se il testo deve raddoppiare, prima si guarda che ci stia.
    fn grows(doc: &Document, n: usize, out: &str) -> bool {
        doc.toil(2 + n / 64) && (out.len() + n < 1 << 16 || doc.fits(out.len() * 2 + n))
    }
    enum Do<'a> {
        Node(NodeId),
        End(&'a str),
    }
    let mut st = alloc::vec![Do::Node(id)];
    while let Some(x) = st.pop() {
        let n = match x {
            Do::Node(n) => n,
            Do::End(name) => {
                *out += "</";
                *out += name;
                out.push('>');
                continue;
            }
        };
        let mut kids = n;
        // un carattere può diventarne sei
        if !grows(doc, doc.nodes[n].data.size() * 6, out) {
            return;
        }
        match &doc.nodes[n].data {
            NodeData::Document | NodeData::DocumentFragment => {}
            NodeData::Doctype { name, .. } => {
                *out += "<!DOCTYPE ";
                *out += name;
                out.push('>');
            }
            NodeData::Text(t) => {
                if doc.parent(n).and_then(|p| doc.element(p)).is_some_and(|e| e.ns == Namespace::Html && RAW.contains(&&*e.name)) {
                    *out += t;
                } else {
                    esc(t, false, out);
                }
            }
            NodeData::Comment(c) => {
                *out += "<!--";
                *out += c;
                *out += "-->";
            }
            NodeData::Element(e) => {
                out.push('<');
                *out += &e.name;
                for at in &e.attrs {
                    out.push(' ');
                    *out += &at.name;
                    *out += "=\"";
                    esc(&at.value, true, out);
                    out.push('"');
                }
                out.push('>');
                if e.ns == Namespace::Html && VOID.contains(&&*e.name) {
                    continue;
                }
                kids = e.template_contents.unwrap_or(n);
                st.push(Do::End(&e.name));
            }
        }
        st.extend(doc.children(kids).iter().rev().map(|k| Do::Node(*k)));
    }
}
/// Il contenuto di un nodo come HTML.
pub fn inner(doc: &Document, id: NodeId) -> String {
    let mut s = String::new();
    let at = doc.element(id).and_then(|e| e.template_contents).unwrap_or(id);
    doc.children(at).iter().for_each(|k| serialize(doc, *k, &mut s));
    s
}

/// Legge `html` come contenuto di un elemento `ctx` (§13.4): avvolto negli antenati che servono, così `<tr>` in un
/// `tbody` e `<path>` in un `svg` restano tali. Torna i nodi, già nel documento ma staccati; `None` = non ci stanno.
pub fn fragment(doc: &mut Document, html: &str, ctx: Option<&Element>, free: Free) -> Option<Vec<NodeId>> {
    let (pre, name) = match ctx {
        Some(e) if e.ns == Namespace::Svg && e.name != "foreignObject" => ("<svg>", "svg"),
        Some(e) if e.ns == Namespace::MathMl => ("<math>", "math"),
        Some(e) => match &*e.name {
            "table" => ("<table>", "table"),
            "tbody" | "thead" | "tfoot" => ("<table><tbody>", "tbody"),
            "tr" => ("<table><tbody><tr>", "tr"),
            "colgroup" => ("<table><colgroup>", "colgroup"),
            "select" => ("<select>", "select"),
            "template" => ("<template>", "template"),
            "script" | "style" | "textarea" | "title" | "xmp" | "iframe" | "noembed" | "noframes" => return Some(if html.is_empty() { Vec::new() } else { alloc::vec![doc.create(NodeData::Text(html.into()))] }),
            _ => ("<body>", "body"),
        },
        None => ("<body>", "body"),
    };
    let (mut tmp, work) = crate::html::read(&format!("{pre}{html}"), true, free);
    doc.toil(work);
    if tmp.short {
        return None;
    }
    let Some(at) = tmp.walk(Document::ROOT).find(|n| tmp.element(*n).is_some_and(|e| e.name == name)) else { return Some(Vec::new()) };
    let at = tmp.element(at).and_then(|e| e.template_contents).unwrap_or(at);
    Some(adopt(&mut tmp, at, doc))
}
/// Porta i figli di `at` in un altro documento, senza copiare i testi.
pub fn adopt(from: &mut Document, at: NodeId, to: &mut Document) -> Vec<NodeId> {
    let mut top = Vec::new();
    let mut st: Vec<(NodeId, Option<NodeId>)> = from.children(at).iter().rev().map(|k| (*k, None)).collect();
    while let Some((n, up)) = st.pop() {
        let mut data = core::mem::replace(&mut from.nodes[n].data, NodeData::Document);
        let inside = if let NodeData::Element(e) = &mut data { e.template_contents.take() } else { None };
        let new = to.create(data);
        to.toil(8);
        if let Some(c) = inside {
            let f = to.create(NodeData::DocumentFragment);
            if let Some(e) = to.element_mut(new) {
                e.template_contents = Some(f);
            }
            st.extend(from.children(c).iter().rev().map(|k| (*k, Some(f))));
        }
        match up {
            Some(p) => {
                to.nodes[new].parent = Some(p);
                to.nodes[p].children.push(new);
            }
            None => top.push(new),
        }
        st.extend(from.children(n).iter().rev().map(|k| (*k, Some(new))));
    }
    top
}
/// Una copia staccata di un nodo; con `deep` anche di tutto quello che contiene.
fn copy(doc: &mut Document, id: NodeId, deep: bool) -> NodeId {
    let mut top = None;
    let mut st = alloc::vec![(id, None)];
    while let Some((n, up)) = st.pop() {
        let size = doc.nodes[n].data.size();
        if !doc.toil(16 + size / 64) || !doc.fits(size + EACH) {
            break;
        }
        let mut data = doc.nodes[n].data.clone();
        let inside = if let NodeData::Element(e) = &mut data { e.template_contents.take() } else { None };
        let new = doc.create(data);
        if let Some(f) = doc.fields.get(&n).cloned() {
            doc.fields.insert(new, f);
        }
        if let Some(c) = inside {
            let f = doc.create(NodeData::DocumentFragment);
            if let Some(e) = doc.element_mut(new) {
                e.template_contents = Some(f);
            }
            if deep {
                st.extend(doc.children(c).iter().rev().map(|k| (*k, Some(f))));
            }
        }
        match up {
            Some(p) => {
                doc.nodes[new].parent = Some(p);
                doc.nodes[p].children.push(new);
            }
            None => top = Some(new),
        }
        if deep {
            st.extend(doc.children(n).iter().rev().map(|k| (*k, Some(new))));
        }
    }
    top.unwrap_or(id)
}

/// Si può chiamare `document.nome`?
fn nameable(e: &Element) -> bool {
    matches!(&*e.name, "form" | "img" | "embed" | "object" | "iframe") && e.attrs.iter().any(|a| a.name == "name" && !a.value.is_empty())
}

impl Host {
    /// È cambiata la forma dell'albero.
    fn reshaped(&mut self) {
        self.rev += 1;
        self.shape += 1;
    }
    fn matcher<'a>(&'a mut self, st: &'a MatchState) -> Matcher<'a> {
        if self.places.0 != self.shape {
            self.places = (self.shape, Places::default());
        }
        Matcher::new(&self.doc, st, &self.places.1)
    }
    /// Un indirizzo scritto nella pagina, intero.
    pub fn resolve(&self, u: &str) -> Option<Url> {
        if u.len() > crate::layout::MOST && !u.trim_start().get(..5).is_some_and(|s| s.eq_ignore_ascii_case("data:")) {
            return None;
        }
        self.doc.toil(16 + u.len() / 4);
        let base = if u.starts_with('#') && !self.doc.based { Url::parse(&self.url).ok().map(Rc::new) } else { self.base() };
        // si legge lettera per lettera, e chi lo riceve ne fa più copie
        self.doc.fits((u.len() + crate::url::LONG) * 16).then(|| Url::parse_with_base(u, base.as_deref()).ok())?
    }
    /// Da dove partono gli indirizzi relativi.
    pub fn base(&self) -> Option<Rc<Url>> {
        let rev = self.doc.based.then_some(self.rev);
        let mut known = self.from.borrow_mut();
        if known.0 != rev || known.1 != self.url {
            let own = Url::parse(&self.url).ok();
            let tag = || self.doc.walk(Document::ROOT).take(4000).find_map(|n| self.doc.element(n).filter(|e| e.is_html("base"))?.attr("href"));
            let url = rev.and_then(|_| tag()).and_then(|b| Url::parse_with_base(b, own.as_ref()).ok()).or(own);
            *known = (rev, self.url.clone(), url.and_then(Url::into_base).map(Rc::new));
        }
        known.2.clone()
    }
    fn index(&mut self, n: NodeId, k: &str, on: bool) {
        if k.is_empty() {
            return;
        }
        if on {
            self.ids.entry(k.into()).or_default().push(n);
        } else if let Some(v) = self.ids.get_mut(k) {
            if let Some(i) = v.iter().position(|x| *x == n) {
                v.remove(i);
            }
            if v.is_empty() {
                self.ids.remove(k);
            }
        }
    }
    /// Un elemento entra o esce dall'elenco dei nomi.
    fn index_all(&mut self, n: NodeId, on: bool) {
        let Some(e) = self.doc.element(n) else { return };
        let v: Vec<String> = e.attrs.iter().filter(|a| a.name == "id" || a.name == "name").map(|a| a.value.clone()).collect();
        if nameable(e) {
            self.named = if on { self.named + 1 } else { self.named.saturating_sub(1) };
        }
        v.iter().for_each(|k| self.index(n, k, on));
    }
    /// Gli script letti da un testo non partono, nemmeno quando entrano nel documento.
    pub fn quiet(&mut self, v: &[NodeId]) {
        let scripts: Vec<NodeId> = v.iter().flat_map(|n| self.doc.descendants(*n)).filter(|n| self.doc.element(*n).is_some_and(|e| e.name == "script")).collect();
        scripts.into_iter().for_each(|n| self.set_mark(n, RAN, true));
    }
    pub fn is_el(&self, n: NodeId) -> bool {
        self.doc.element(n).is_some()
    }
    pub fn contains(&self, up: NodeId, mut n: NodeId) -> bool {
        loop {
            if n == up {
                return true;
            }
            match self.doc.parent(n) {
                Some(p) => n = p,
                None => return false,
            }
        }
    }
    pub fn root(&self, mut n: NodeId) -> NodeId {
        while let Some(p) = self.doc.parent(n) {
            n = p;
        }
        n
    }
    /// Il testo di un nodo e di quelli dentro.
    pub fn text(&self, n: NodeId) -> String {
        match &self.doc.nodes[n].data {
            NodeData::Text(t) | NodeData::Comment(t) if self.doc.fits(t.len() * 2) => t.clone(),
            NodeData::Text(_) | NodeData::Comment(_) => String::new(),
            _ => self.doc.text_content(n),
        }
    }
    /// Il testo di un testo o di un commento.
    pub fn data(&self, n: NodeId) -> &str {
        match &self.doc.nodes[n].data {
            NodeData::Text(t) | NodeData::Comment(t) => t,
            _ => "",
        }
    }
    pub fn body(&self) -> Option<NodeId> {
        let html = self.html()?;
        self.doc.children(html).iter().copied().find(|k| self.doc.element(*k).is_some_and(|e| matches!(&*e.name, "body" | "frameset")))
    }
    pub fn html(&self) -> Option<NodeId> {
        self.doc.children(Document::ROOT).iter().copied().find(|k| self.is_el(*k))
    }
    pub fn attr(&self, n: NodeId, k: &str) -> Option<&str> {
        self.doc.element(n)?.attr(k)
    }
    pub fn is_html(&self, n: NodeId, name: &str) -> bool {
        self.doc.element(n).is_some_and(|e| e.is_html(name))
    }
}

impl Interp {
    // ── Cambiare il documento ─────────────────────────────────────────────────────────────

    /// Dice a chi guarda che cos'è cambiato.
    fn record(&mut self, n: NodeId, c: Change) {
        // un `<style>` che cambia testo perde le regole messe dagli script
        let style = if let Change::Data(_) = c { self.host.doc.parent(n) } else { Some(n) };
        if let Some(p) = style.filter(|p| *p != Document::ROOT && !matches!(c, Change::Attr(..))) {
            self.host.doc.sheets.remove(&p);
        }
        if self.host.watch.is_empty() {
            return;
        }
        let mut who: Vec<(O, bool)> = Vec::new();
        let mut at = Some(n);
        while let Some(x) = at {
            for w in &self.host.watch {
                let (want, old) = match &c {
                    Change::Kids { .. } => (W_KIDS, 0),
                    Change::Attr(k, _) if w.only.is_empty() || w.only.iter().any(|o| o == k) => (W_ATTR, W_OLD_ATTR),
                    Change::Attr(..) => (0, 0),
                    Change::Data(_) => (W_DATA, W_OLD_DATA),
                };
                if w.node == x && (x == n || w.fl & W_SUB != 0) && w.fl & want != 0 {
                    let old = w.fl & old != 0;
                    match who.iter_mut().find(|y| y.0 == w.who) {
                        Some(y) => y.1 |= old,
                        None => who.push((w.who, old)),
                    }
                }
            }
            at = self.host.doc.parent(x);
        }
        if who.is_empty() {
            return;
        }
        let (mut kind, mut add, mut del, mut near, mut name, mut was) = ("childList", Vec::new(), Vec::new(), (None, None), Value::Null, None);
        match c {
            Change::Kids { add: a, del: d, prev, next } => (add, del, near) = (a.to_vec(), d.to_vec(), (prev, next)),
            Change::Attr(k, old) => (kind, name, was) = ("attributes", k.into(), old),
            Change::Data(old) => (kind, was) = ("characterData", Some(old)),
        }
        let target = self.wrap(n);
        let (add, del) = (self.frozen(add), self.frozen(del));
        let (prev, next) = (self.node_val(near.0), self.node_val(near.1));
        for (o, old) in who {
            let p = self.face("MutationRecord");
            let r = self.alloc(Obj::new(Some(p), Kind::Plain, 0));
            let was = was.as_deref().filter(|_| old).map_or(Value::Null, Value::from);
            for (k, v) in [
                ("type", kind.into()), ("target", target.into()), ("addedNodes", add.clone()), ("removedNodes", del.clone()), ("previousSibling", prev.clone()), ("nextSibling", next.clone()), ("attributeName", name.clone()),
                ("attributeNamespace", Value::Null), ("oldValue", was),
            ] {
                self.set_raw(r, k, v, WEC);
            }
            let first = match &mut self.heap[o].kind {
                Kind::Host(x) => match &mut **x {
                    Ex::Watcher(_, v) => {
                        v.push(r.into());
                        v.len() == 1
                    }
                    _ => false,
                },
                _ => false,
            };
            if first {
                let f = self.new_clos("", 0, deliver, alloc::vec![o.into()]);
                self.jobs.push_back(promise::Job::Call(f.into(), Vec::new()));
            }
        }
    }
    /// Un `NodeList` che non cambia più.
    pub fn frozen(&mut self, v: Vec<NodeId>) -> Value {
        self.new_ex("NodeList", Ex::List(List::new(0, Pick::Still, v))).into()
    }

    /// Un albero entra nel documento: segni, nomi, avvisi. Torna gli script da far partire.
    pub fn join(&mut self, root: NodeId) -> Vec<NodeId> {
        let mut run = Vec::new();
        let mut w = Steps::new(root);
        while let Some(n) = w.next(&self.host.doc) {
            self.host.set_mark(n, LIVE, true);
            self.host.index_all(n, true);
            let Some(e) = self.host.doc.element(n) else { continue };
            if self.host.mark_of(n) & CUSTOM != 0 {
                self.host.todo.push(React::Join(n));
            } else if self.host.own_name(e).is_some() {
                self.host.todo.push(React::Make(n));
            }
            match &*e.name {
                "script" => run.push(n),
                "link" | "style" => self.start_link(n),
                "img" | "image" | "input" => self.start_image(n),
                "video" | "audio" => {
                    self.start_media(n, false);
                    self.start_image(n);
                }
                "source" => self.source_in(n),
                "body" | "frameset" => self.body_handlers(n),
                _ => {}
            }
        }
        run
    }
    /// Una sorgente nuova può servire al suo filmato.
    fn source_in(&mut self, n: NodeId) {
        if let Some(p) = self.host.doc.parent(n).filter(|p| ["video", "audio"].iter().any(|k| self.host.is_html(*p, k))) {
            self.start_media(p, false);
        }
    }
    fn leave(&mut self, root: NodeId) {
        let mut w = Steps::new(root);
        while let Some(n) = w.next(&self.host.doc) {
            self.pause_media(n);
            self.host.index_all(n, false);
            self.host.set_mark(n, LIVE, false);
            if self.host.mark_of(n) & CUSTOM != 0 {
                self.host.todo.push(React::Leave(n));
            }
            let h = &mut self.host;
            if h.doc.element(n).is_some_and(|e| matches!(&*e.name, "link" | "style")) {
                h.show.linked.remove(&n);
            }
            for x in [&mut h.focus, &mut h.target] {
                if *x == Some(n) {
                    *x = None;
                }
            }
            h.hover.retain(|x| *x != n);
            h.active.retain(|x| *x != n);
            h.doc.top.retain(|t| t.0 != n);
        }
    }
    /// Mette dei nodi staccati fra i figli di `p`, prima di `before`.
    pub fn attach(&mut self, p: NodeId, v: &[NodeId], before: Option<NodeId>) {
        if v.is_empty() {
            return;
        }
        let i = before.map_or(self.host.doc.children(p).len(), |b| self.host.place(b));
        self.host.doc.toil((self.host.doc.children(p).len() - i) / 64);
        let prev = i.checked_sub(1).map(|i| self.host.doc.children(p)[i]);
        self.host.doc.nodes[p].children.splice(i..i, v.iter().copied());
        for (j, n) in v.iter().enumerate() {
            self.host.doc.nodes[*n].parent = Some(p);
            self.host.hint(*n, i + j);
        }
        self.host.reshaped();
        // una voce già scelta che entra in un menu toglie la scelta alle altre
        for n in v.iter().filter(|n| self.host.doc.element(**n).is_some_and(|e| e.is_html("option"))).copied().collect::<Vec<_>>() {
            let doc = &mut self.host.doc;
            let menu = doc.select_of(n).filter(|s| doc.element(*s).is_some_and(|e| e.attr("multiple").is_none()));
            if let Some(s) = menu.filter(|_| doc.picked(n)) {
                doc.choose(s, Some(n));
            }
        }
        self.record(p, Change::Kids { add: v, del: &[], prev, next: before });
        if self.host.live(p) {
            let run: Vec<NodeId> = v.iter().flat_map(|n| self.join(*n)).collect();
            // anche uno script vuoto che riceve adesso il suo testo
            run.into_iter().chain(self.host.is_html(p, "script").then_some(p)).for_each(|n| self.start_script(n, false));
            if self.host.is_html(p, "style") {
                self.start_link(p);
            }
        }
    }
    /// Toglie un nodo dal suo posto.
    pub fn detach(&mut self, n: NodeId) {
        let Some(p) = self.host.doc.parent(n) else { return };
        let i = self.host.place(n);
        self.host.doc.toil((self.host.doc.children(p).len() - i) / 64);
        let kids = &mut self.host.doc.nodes[p].children;
        kids.remove(i);
        let (prev, next) = (i.checked_sub(1).map(|i| kids[i]), kids.get(i).copied());
        self.host.doc.nodes[n].parent = None;
        self.host.reshaped();
        self.record(p, Change::Kids { add: &[], del: &[n], prev, next });
        if self.host.live(n) {
            self.leave(n);
        }
    }
    /// Cambia tutti i figli di `p`.
    fn replace_all(&mut self, p: NodeId, v: &[NodeId]) {
        let old = core::mem::take(&mut self.host.doc.nodes[p].children);
        if old.is_empty() && v.is_empty() {
            return;
        }
        let live = self.host.live(p);
        for n in &old {
            self.host.doc.nodes[*n].parent = None;
            if live {
                self.leave(*n);
            }
        }
        self.host.reshaped();
        if v.is_empty() || !self.host.watch.is_empty() {
            self.record(p, Change::Kids { add: v, del: &old, prev: None, next: None });
        }
        let watch = core::mem::take(&mut self.host.watch);
        self.attach(p, v, None);
        self.host.watch.splice(0..0, watch);
    }
    /// `insertBefore`, con tutti i controlli; un frammento cede i suoi figli.
    pub fn insert(&mut self, p: NodeId, n: NodeId, before: Option<NodeId>) -> Result<(), Value> {
        let doc = &self.host.doc;
        let bad = match (&doc.nodes[p].data, &doc.nodes[n].data) {
            (NodeData::Text(_) | NodeData::Comment(_) | NodeData::Doctype { .. }, _) => Some("This node type does not support this method."),
            (_, NodeData::Document) => Some("Nodes of type '#document' may not be inserted inside nodes of this type."),
            (NodeData::Document, NodeData::Text(_)) => Some("Nodes of type '#text' may not be inserted inside nodes of type '#document'."),
            (NodeData::Document, NodeData::Element(_)) if self.host.html().is_some_and(|h| h != n) => Some("Only one element on document allowed."),
            _ if (n == p || !doc.children(n).is_empty()) && self.host.contains(n, p) => Some("The new child element contains the parent."),
            _ => None,
        };
        if let Some(m) = bad {
            return self.dom_error("HierarchyRequestError", m);
        }
        if before.is_some_and(|b| doc.parent(b) != Some(p)) {
            return self.dom_error("NotFoundError", "The node before which the new node is to be inserted is not a child of this node.");
        }
        let before = if before == Some(n) { self.host.sibling(n, 1, false) } else { before };
        let v = if let NodeData::DocumentFragment = self.host.doc.nodes[n].data {
            let v = self.host.doc.children(n).to_vec();
            self.replace_all(n, &[]);
            v
        } else {
            self.detach(n);
            alloc::vec![n]
        };
        self.attach(p, &v, before);
        Ok(())
    }
    /// Scrive un attributo; `None` lo toglie.
    pub fn set_attr(&mut self, n: NodeId, k: &str, v: Option<&str>) {
        let live = self.host.live(n);
        self.host.doc.toil(self.host.doc.element(n).map_or(0, |e| e.attrs.len() / 8));
        let Some(e) = self.host.doc.element_mut(n) else { return };
        let i = e.attrs.iter().position(|a| a.name == k);
        if i.is_none() && v.is_none() {
            return;
        }
        let name = matches!(k, "id" | "name");
        let was = name && nameable(e);
        let old = match (i, v) {
            (Some(i), Some(v)) => Some(core::mem::replace(&mut e.attrs[i].value, v.into())),
            (Some(i), None) => Some(e.attrs.remove(i).value),
            (None, v) => {
                e.attrs.push(Attribute { name: k.into(), value: v.unwrap_or("").into() });
                None
            }
        };
        let is = name && nameable(e);
        if old.as_deref() != v {
            self.host.rev += 1;
            if live && name {
                self.host.index(n, old.as_deref().unwrap_or(""), false);
                self.host.index(n, v.unwrap_or(""), true);
                self.host.named = self.host.named + is as usize - was as usize;
            }
            if let Some(t) = k.strip_prefix("on") {
                self.reset_handler(n, t);
            }
            self.attr_changed(n, k);
        }
        // la misura di un foglio, anche se è la stessa, lo fa ricominciare
        if matches!(k, "width" | "height") {
            self.renew_sheet(n);
        }
        if self.host.mark_of(n) & CUSTOM != 0 {
            self.host.todo.push(React::Attr(n, k.into(), old.clone(), v.map(|v| v.into())));
        }
        self.record(n, Change::Attr(k, old));
    }
    /// Quello che un elemento fa quando un suo attributo cambia.
    fn attr_changed(&mut self, n: NodeId, k: &str) {
        let Some(e) = self.host.doc.element(n) else { return };
        match (&*e.name, k) {
            ("script", "src") if self.host.live(n) && self.host.mark_of(n) & RAN == 0 => self.start_script(n, false),
            ("link", "href" | "rel" | "media" | "disabled") if self.host.live(n) => self.start_link(n),
            ("img", "src" | "srcset") | ("input", "src") | ("image", "href" | "xlink:href") => self.start_image(n),
            ("video" | "audio", "src") => self.start_media(n, true),
            ("video", "poster") => self.start_image(n),
            ("source", "src") => self.source_in(n),
            ("details", "open") => self.toggled(n),
            (_, "style") if self.host.mark_of(n) & RULE != 0 => self.host.todo.push(React::Style(n)),
            _ => {}
        }
    }
    pub fn set_data(&mut self, n: NodeId, v: String) {
        let (NodeData::Text(t) | NodeData::Comment(t)) = &mut self.host.doc.nodes[n].data else { return };
        let old = core::mem::replace(t, v);
        self.host.rev += 1;
        self.record(n, Change::Data(old));
    }
    pub fn set_text(&mut self, n: NodeId, t: &str) {
        match &self.host.doc.nodes[n].data {
            NodeData::Text(_) | NodeData::Comment(_) => self.set_data(n, t.into()),
            NodeData::Element(_) | NodeData::DocumentFragment => {
                let v = if t.is_empty() { Vec::new() } else { alloc::vec![self.host.doc.create(NodeData::Text(t.into()))] };
                self.replace_all(n, &v);
            }
            _ => {}
        }
    }
    /// Un elemento nuovo, senza passare dalle classi della pagina.
    pub fn new_el(&mut self, name: &str, ns: Namespace) -> NodeId {
        let template_contents = (ns == Namespace::Html && name == "template").then(|| self.host.doc.create(NodeData::DocumentFragment));
        self.host.doc.create(NodeData::Element(Element { name: name.into(), ns, attrs: Vec::new(), template_contents }))
    }
    pub fn new_text(&mut self, t: &str) -> NodeId {
        self.host.doc.create(NodeData::Text(t.into()))
    }
    /// I nodi letti da un testo HTML; se non stanno in memoria la pagina si ferma.
    fn read_html(&mut self, ctx: NodeId, html: &str) -> Result<Vec<NodeId>, Value> {
        let e = self.host.doc.element(ctx).map(|e| Element { name: e.name.clone(), ns: e.ns, attrs: Vec::new(), template_contents: None });
        let free = self.limit().free;
        match fragment(&mut self.host.doc, html, e.as_ref(), free) {
            Some(v) => Ok(v),
            None => self.stop(FULL).map(|()| Vec::new()),
        }
    }
    /// Lo stesso, ma i loro script non partiranno.
    pub fn parse_html(&mut self, ctx: NodeId, html: &str) -> Result<Vec<NodeId>, Value> {
        let v = self.read_html(ctx, html)?;
        self.host.quiet(&v);
        Ok(v)
    }
    /// Gli argomenti di `append` e simili: nodi, oppure testi. Più di uno finisce in un frammento.
    fn nodes_arg(&mut self, a: &[Value]) -> Result<NodeId, Value> {
        let mut v = Vec::with_capacity(a.len());
        for x in a {
            v.push(match self.node_of(x) {
                Some(n) => n,
                None => {
                    let s = self.to_str(x)?;
                    self.new_text(s.as_str())
                }
            });
        }
        if let [n] = v[..] {
            return Ok(n);
        }
        let f = self.host.doc.create(NodeData::DocumentFragment);
        self.wrap(f);
        for n in v {
            self.insert(f, n, None)?;
        }
        Ok(f)
    }

    // ── Elementi con una classe della pagina ──────────────────────────────────────────────

    /// Manda gli avvisi rimasti in coda.
    pub fn react(&mut self) -> Result<(), Value> {
        while !self.host.todo.is_empty() {
            for r in core::mem::take(&mut self.host.todo) {
                let n = r.node();
                if let React::Make(n) = r {
                    self.make_custom(n);
                    continue;
                }
                if let React::Style(n) = r {
                    let o = self.wrap(n);
                    if let Some(f) = self.slot(o, "rule") {
                        self.call(&f, &Value::Undef, &[])?;
                    }
                    continue;
                }
                let Some(c) = self.host.doc.element(n).and_then(|e| self.host.own_name(e)).and_then(|k| self.host.custom.get(k)) else { continue };
                let (f, args) = match r {
                    React::Join(n) if self.host.live(n) => (c.calls[0].clone(), Vec::new()),
                    React::Leave(_) => (c.calls[1].clone(), Vec::new()),
                    React::Attr(_, k, old, new) if c.attrs.contains(&k) => (c.calls[2].clone(), alloc::vec![k.into(), old.map_or(Value::Null, Value::from), new.map_or(Value::Null, Value::from), Value::Null]),
                    _ => continue,
                };
                if self.is_callable(&f) {
                    let this = self.wrap(n);
                    if let Err(e) = self.call(&f, &this.into(), &args) {
                        self.report(&e);
                    }
                }
            }
        }
        Ok(())
    }
    pub fn done(&mut self) -> Res {
        self.react()?;
        Ok(Value::Undef)
    }
    /// Un elemento che c'era già riceve la sua classe.
    pub fn make_custom(&mut self, n: NodeId) {
        let Some(e) = self.host.doc.element(n).filter(|_| self.host.mark_of(n) & CUSTOM == 0) else { return };
        let attrs: Vec<_> = e.attrs.iter().map(|a| (a.name.clone(), a.value.clone())).collect();
        let Some(c) = self.host.own_name(e).and_then(|k| self.host.custom.get(k)).map(|c| c.ctor) else { return };
        self.host.set_mark(n, CUSTOM, true);
        let o = self.wrap(n);
        self.host.making.push((c, Some(n)));
        let r = self.construct(&c.into(), &[], None);
        self.host.making.pop();
        match r {
            Ok(v) if v.obj() == Some(o) => {
                self.host.todo.extend(attrs.into_iter().map(|(k, v)| React::Attr(n, k, None, Some(v))));
                if self.host.live(n) {
                    self.host.todo.push(React::Join(n));
                }
            }
            Ok(_) => {
                let e = self.err("TypeError", "The custom element constructor did not produce the element being upgraded.");
                self.report(&e);
            }
            Err(e) => {
                self.host.set_mark(n, CUSTOM, false);
                self.report(&e);
            }
        }
    }
    /// `document.createElement`
    fn create_el(&mut self, name: &str, is: Option<&str>) -> Res {
        if let Some(c) = self.host.custom.get(is.unwrap_or(name)).filter(|c| c.base == name).map(|c| c.ctor) {
            match self.construct(&c.into(), &[], None) {
                Ok(v) if self.node_of(&v).is_some() => return Ok(v),
                Ok(_) => {
                    let e = self.err("TypeError", "The result must implement HTMLElement interface");
                    self.report(&e);
                }
                Err(e) => self.report(&e),
            }
        }
        let n = self.new_el(name, Namespace::Html);
        if let Some(k) = is {
            self.set_attr(n, "is", Some(k));
        }
        if name == "script" {
            self.host.set_mark(n, FORCE, true);
        }
        Ok(self.wrap(n).into())
    }

    // ── Ricerche ──────────────────────────────────────────────────────────────────────────

    pub fn selectors(&mut self, s: &Str) -> Result<Rc<Vec<Selector>>, Value> {
        if let Some(x) = self.host.sels.iter().find(|x| x.0.same(s) || x.0.as_str() == s.as_str()) {
            return Ok(x.1.clone());
        }
        // un elenco di selettori pesa più del testo da cui viene
        let text = if self.host.doc.fits(weight(s.as_str()) * 2) { self.host.css(s.as_str()) } else { "" };
        let Some(v) = parse_selectors(text).filter(|v| !v.is_empty()) else {
            return self.dom_error("SyntaxError", &brief!("'{s}' is not a valid selector."));
        };
        let v = Rc::new(v);
        if self.host.sels.len() > 63 {
            self.host.sels.clear();
        }
        self.host.sels.push((s.clone(), v.clone()));
        Ok(v)
    }
    /// Gli elementi dentro `root` che passano un selettore; al massimo `max`.
    fn query(&mut self, root: NodeId, s: &Str, max: usize) -> Result<Vec<NodeId>, Value> {
        // un `id` da solo ha già il suo elenco
        if let Some(id) = s.as_str().strip_prefix('#').filter(|i| max == 1 && self.host.live(root) && !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && !i.as_bytes()[0].is_ascii_digit()) {
            let n = self.host.by_id(id).filter(|n| *n != root && self.host.contains(root, *n));
            if n.is_some() || self.host.ids.get(id).is_none_or(|v| v.len() < 2) {
                return Ok(n.into_iter().collect());
            }
        }
        let v = self.selectors(s)?;
        let st = MatchState { scope: Some(root), ..self.host.state() };
        let m = self.host.matcher(&st);
        let doc = m.doc;
        Ok(doc.walk(root).filter(|n| doc.element(*n).is_some() && v.iter().any(|x| m.matches(x, *n))).take(max).collect())
    }
    fn matches(&mut self, n: NodeId, s: &Str) -> Result<bool, Value> {
        let v = self.selectors(s)?;
        let st = MatchState { scope: Some(n), ..self.host.state() };
        let m = self.host.matcher(&st);
        Ok(v.iter().any(|x| m.matches(x, n)))
    }
    fn live_list(&mut self, face: &str, of: NodeId, pick: Pick) -> Value {
        self.new_ex(face, Ex::List(List::new(of, pick, Vec::new()))).into()
    }

    // ── `document.nome`, `form.nome` ──────────────────────────────────────────────────────

    pub fn node_own(&mut self, n: NodeId, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        if n != Document::ROOT {
            return self.form_own(n, k);
        }
        let Key::S(s) = k else { return Ok(None) };
        if self.host.named == 0 {
            return Ok(None);
        }
        let hit = self.host.by_name(s.as_str(), |e| nameable(e) && (e.attr("name") == Some(s.as_str()) || matches!(&*e.name, "img" | "object") && e.id() == Some(s.as_str())));
        Ok(hit.map(|n| (self.wrap(n).into(), E | C)))
    }
}

// ── MutationObserver ──────────────────────────────────────────────────────────────────────────

/// Consegna a un osservatore quello che ha visto.
fn deliver(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    let Value::Obj(o) = it.bound(0) else { return Ok(Value::Undef) };
    let Kind::Host(x) = &mut it.heap[o].kind else { return Ok(Value::Undef) };
    let Ex::Watcher(f, v) = &mut **x else { return Ok(Value::Undef) };
    let (f, v) = (f.clone(), core::mem::take(v));
    if v.is_empty() {
        return Ok(Value::Undef);
    }
    let v = it.new_array(v);
    if let Err(e) = it.call(&f, &o.into(), &[v, o.into()]) {
        it.report(&e);
    }
    Ok(Value::Undef)
}
pub fn watcher(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Failed to construct 'MutationObserver': Please use the 'new' operator, this DOM object constructor cannot be called as a function.") };
    if !it.is_callable(arg(a, 0)) {
        return it.fail("TypeError", "Failed to construct 'MutationObserver': parameter 1 is not of type 'Function'.");
    }
    let o = it.new_ex("MutationObserver", Ex::Watcher(a[0].clone(), Vec::new()));
    let p = it.heap[o].proto.unwrap_or(it.p.object);
    it.heap[o].proto = Some(it.proto_or(nt, p)?);
    Ok(o.into())
}
fn who(it: &mut Interp, t: &Value) -> Result<O, Value> {
    match (it.ex(t), t) {
        (Some(Ex::Watcher(..)), Value::Obj(o)) => Ok(*o),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
pub static WATCHER: &[Def] = &[
    Def("observe", 1, |it, t, a| {
        let (who, node, o) = (who(it, t)?, it.arg_node(a, 0)?, arg(a, 1).clone());
        let mut fl = 0;
        let mut given = |it: &mut Interp, k: &str, bit: u8| -> Result<Option<bool>, Value> {
            let v = if o.is_nil() { Value::Undef } else { it.get(&o, k)? };
            if truthy(&v) {
                fl |= bit;
            }
            Ok((!v.is_undef()).then(|| truthy(&v)))
        };
        given(it, "childList", W_KIDS)?;
        given(it, "subtree", W_SUB)?;
        let (attrs, data) = (given(it, "attributes", W_ATTR)?, given(it, "characterData", W_DATA)?);
        let (old_attr, old_data) = (given(it, "attributeOldValue", W_OLD_ATTR)?, given(it, "characterDataOldValue", W_OLD_DATA)?);
        let f = if o.is_nil() { Value::Undef } else { it.get(&o, "attributeFilter")? };
        let mut only = Vec::new();
        if !f.is_undef() {
            for x in it.list(&f)? {
                only.push(it.to_str(&x)?.as_str().into());
            }
        }
        if attrs.is_none() && (old_attr.is_some() || !f.is_undef()) {
            fl |= W_ATTR;
        }
        if data.is_none() && old_data.is_some() {
            fl |= W_DATA;
        }
        if fl & (W_KIDS | W_ATTR | W_DATA) == 0 {
            return it.fail("TypeError", "Failed to execute 'observe' on 'MutationObserver': The options object must set at least one of 'attributes', 'characterData', or 'childList' to true.");
        }
        it.host.watch.retain(|w| w.who != who || w.node != node);
        it.host.watch.push(Watch { who, node, fl, only });
        Ok(Value::Undef)
    }),
    Def("disconnect", 0, |it, t, _| {
        let o = who(it, t)?;
        it.host.watch.retain(|w| w.who != o);
        records(it, o);
        Ok(Value::Undef)
    }),
    Def("takeRecords", 0, |it, t, _| {
        let o = who(it, t)?;
        let v = records(it, o);
        Ok(it.new_array(v))
    }),
];
fn records(it: &mut Interp, o: O) -> Vec<Value> {
    match &mut it.heap[o].kind {
        Kind::Host(x) => match &mut **x {
            Ex::Watcher(_, v) => core::mem::take(v),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

// ── Costruttori ───────────────────────────────────────────────────────────────────────────────

/// `class X extends HTMLElement`: il costruttore di tutti gli elementi.
pub fn html_ctor(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    let found = it.nt.and_then(|nt| it.host.custom.iter().find(|c| c.1.ctor == nt).map(|c| (nt, c.0.clone(), c.1.base.clone())));
    let Some((nt, name, base)) = found else { return faces::illegal(it, &Value::Undef, &[]) };
    let p = it.face("HTMLElement");
    let p = it.proto_or(nt, p)?;
    let n = match it.host.making.iter_mut().rev().find(|m| m.0 == nt && m.1.is_some()).and_then(|m| m.1.take()) {
        Some(n) => n,
        None => {
            let n = it.new_el(&base, Namespace::Html);
            if base != name {
                it.set_attr(n, "is", Some(&name));
            }
            it.host.set_mark(n, CUSTOM, true);
            n
        }
    };
    let o = it.wrap(n);
    it.set_proto(o, Some(p))?;
    Ok(o.into())
}
fn made(it: &mut Interp, data: NodeData) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Please use the 'new' operator, this DOM object constructor cannot be called as a function.") };
    let n = it.host.doc.create(data);
    let o = it.wrap(n);
    let p = it.heap[o].proto.unwrap_or(it.p.object);
    let p = it.proto_or(nt, p)?;
    it.heap[o].proto = Some(p);
    Ok(o.into())
}
fn opt_text(it: &mut Interp, a: &[Value]) -> Result<String, Value> {
    Ok(if arg(a, 0).is_undef() { String::new() } else { it.arg_str(a, 0)?.as_str().into() })
}
pub fn text_ctor(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let s = opt_text(it, a)?;
    made(it, NodeData::Text(s))
}
pub fn comment_ctor(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let s = opt_text(it, a)?;
    made(it, NodeData::Comment(s))
}
pub fn fragment_ctor(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    made(it, NodeData::DocumentFragment)
}
/// Un documento senza finestra: qui è un frammento con le stesse funzioni.
pub fn document_ctor(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    let o = made(it, NodeData::DocumentFragment)?;
    if let Value::Obj(o) = o {
        it.heap[o].proto = Some(it.face("Document"));
    }
    Ok(o)
}

// ── Node ──────────────────────────────────────────────────────────────────────────────────────

fn kind(d: &NodeData) -> i32 {
    match d {
        NodeData::Element(_) => 1,
        NodeData::Text(_) => 3,
        NodeData::Comment(_) => 8,
        NodeData::Document => 9,
        NodeData::Doctype { .. } => 10,
        NodeData::DocumentFragment => 11,
    }
}
/// `tagName`: maiuscolo per l'HTML.
fn tag(e: &Element) -> String {
    if e.ns == Namespace::Html { e.name.to_ascii_uppercase() } else { e.name.clone() }
}
/// Un nodo o niente, per gli argomenti che possono essere `null`.
fn opt_node(it: &mut Interp, a: &[Value], i: usize) -> Result<Option<NodeId>, Value> {
    if arg(a, i).is_nil() { Ok(None) } else { it.arg_node(a, i).map(Some) }
}
/// I due nodi con lo stesso contenuto?
fn equal(d: &Document, a: NodeId, b: NodeId) -> bool {
    let mut st = alloc::vec![(a, b)];
    while let Some((a, b)) = st.pop() {
        let same = match (&d.nodes[a].data, &d.nodes[b].data) {
            (NodeData::Element(x), NodeData::Element(y)) => x.name == y.name && x.ns == y.ns && x.attrs.len() == y.attrs.len() && x.attrs.iter().all(|p| y.attr(&p.name) == Some(&p.value)),
            (x, y) => x == y,
        };
        let (x, y) = (d.children(a), d.children(b));
        if !same || x.len() != y.len() || !d.toil(2) {
            return false;
        }
        st.extend(x.iter().copied().zip(y.iter().copied()));
    }
    true
}

pub static NODE: &[Def] = &[
    def!(get node "nodeType" |it, n| kind(&it.host.doc.nodes[n].data)),
    def!(get node "nodeName" |it, n| match &it.host.doc.nodes[n].data {
        NodeData::Element(e) => tag(e),
        NodeData::Text(_) => "#text".into(),
        NodeData::Comment(_) => "#comment".into(),
        NodeData::Document => "#document".into(),
        NodeData::Doctype { name, .. } => name.clone(),
        NodeData::DocumentFragment => "#document-fragment".into(),
    }),
    def!(get node "nodeValue" |it, n| match &it.host.doc.nodes[n].data {
        NodeData::Text(t) | NodeData::Comment(t) => Value::from(&**t),
        _ => Value::Null,
    }),
    def!(set node "nodeValue" |it, n, v| {
        let s = if v.is_nil() { "".into() } else { it.to_str(v)? };
        it.set_data(n, s.as_str().into())
    }),
    def!(get node "parentNode" |it, n| { let p = it.host.doc.parent(n); it.node_val(p) }),
    def!(get node "parentElement" |it, n| { let p = it.host.doc.parent(n).filter(|p| it.host.is_el(*p)); it.node_val(p) }),
    def!(get node "childNodes" |it, n| { let o = it.wrap(n); it.once(o, "childNodes", |it| it.live_list("NodeList", n, Pick::Kids)) }),
    def!(get node "firstChild" |it, n| { let k = it.host.doc.children(n).first().copied(); it.node_val(k) }),
    def!(get node "lastChild" |it, n| { let k = it.host.doc.children(n).last().copied(); it.node_val(k) }),
    def!(get node "previousSibling" |it, n| { let k = it.host.sibling(n, -1, false); it.node_val(k) }),
    def!(get node "nextSibling" |it, n| { let k = it.host.sibling(n, 1, false); it.node_val(k) }),
    def!(get node "ownerDocument" |it, n| {
        // un nodo di un documento letto a parte ha il suo
        let doc = |k: usize| matches!(it.host.doc.nodes[k].data, NodeData::Document);
        let mut at = n;
        while let Some(p) = it.host.doc.parent(at).filter(|_| !it.host.live(n)) {
            at = p;
        }
        if doc(n) { Value::Null } else { it.wrap(if doc(at) { at } else { Document::ROOT }).into() }
    }),
    def!(get node "isConnected" |it, n| it.host.live(n)),
    def!(get node "baseURI" |it, _n| it.host.base().map_or("about:blank".into(), |u| u.as_string())),
    def!(get node "textContent" |it, n| match &it.host.doc.nodes[n].data {
        NodeData::Document | NodeData::Doctype { .. } => Value::Null,
        _ => it.host.text(n).into(),
    }),
    def!(set node "textContent" |it, n, v| {
        let s = if v.is_nil() { "".into() } else { it.to_str(v)? };
        it.set_text(n, s.as_str())
    }),
    def!(fun node "appendChild" 1 |it, n, a| { let k = it.arg_node(a, 0)?; it.insert(n, k, None)?; a[0].clone() }),
    def!(fun node "insertBefore" 2 |it, n, a| { let (k, b) = (it.arg_node(a, 0)?, opt_node(it, a, 1)?); it.insert(n, k, b)?; a[0].clone() }),
    def!(fun node "removeChild" 1 |it, n, a| {
        let k = it.arg_node(a, 0)?;
        if it.host.doc.parent(k) != Some(n) {
            return it.dom_error("NotFoundError", "Failed to execute 'removeChild' on 'Node': The node to be removed is not a child of this node.");
        }
        it.detach(k);
        a[0].clone()
    }),
    def!(fun node "replaceChild" 2 |it, n, a| {
        let (new, old) = (it.arg_node(a, 0)?, it.arg_node(a, 1)?);
        if it.host.doc.parent(old) != Some(n) {
            return it.dom_error("NotFoundError", "Failed to execute 'replaceChild' on 'Node': The node to be replaced is not a child of this node.");
        }
        if new != old {
            it.insert(n, new, Some(old))?;
            it.detach(old);
        }
        a[1].clone()
    }),
    def!(fun node "cloneNode" 0 |it, n, a| {
        let k = copy(&mut it.host.doc, n, truthy(arg(a, 0)));
        let o = it.wrap(k);
        it.make_all(k);
        o
    }),
    def!(fun node "contains" 1 |it, n, a| opt_node(it, a, 0)?.is_some_and(|k| it.host.contains(n, k))),
    def!(fun node "hasChildNodes" 0 |it, n, _a| !it.host.doc.children(n).is_empty()),
    def!(fun node "isSameNode" 1 |it, n, a| it.node_of(arg(a, 0)) == Some(n)),
    def!(fun node "isEqualNode" 1 |it, n, a| opt_node(it, a, 0)?.is_some_and(|k| equal(&it.host.doc, n, k))),
    def!(fun node "getRootNode" 0 |it, n, _a| { let r = it.host.root(n); it.wrap(r) }),
    def!(fun node "normalize" 0 |it, n, _a| {
        let texts: Vec<NodeId> = it.host.doc.walk(n).filter(|k| matches!(it.host.doc.nodes[*k].data, NodeData::Text(_))).collect();
        let mut last: Option<NodeId> = None;
        for k in texts {
            let s = it.host.text(k);
            let prev = last.filter(|p| it.host.sibling(k, -1, false) == Some(*p));
            if s.is_empty() {
                it.detach(k);
            } else if let Some(p) = prev {
                let t = it.host.text(p) + &s;
                it.set_data(p, t);
                it.detach(k);
            } else {
                last = Some(k);
            }
        }
    }),
    def!(fun node "compareDocumentPosition" 1 |it, n, a| {
        let k = it.arg_node(a, 0)?;
        let h = &mut it.host;
        if n == k {
            0
        } else if h.root(n) != h.root(k) {
            // staccati: un ordine qualunque, ma sempre lo stesso
            1 | 32 | if k < n { 2 } else { 4 }
        } else if h.contains(n, k) {
            20
        } else if h.contains(k, n) {
            10
        } else if h.doc.walk(h.root(n)).find(|x| *x == n || *x == k) == Some(n) {
            4
        } else {
            2
        }
    }),
    def!(fun node "lookupNamespaceURI" 1 |it, n, a| if arg(a, 0).is_nil() { let n = if it.host.is_el(n) { Some(n) } else { it.host.html() }; n.map_or(Value::Null, |n| space(it.host.doc.element(n).map(|e| e.ns)).into()) } else { Value::Null }),
    def!(fun node "lookupPrefix" 1 |_it, _n, _a| Value::Null),
    def!(fun node "isDefaultNamespace" 1 |it, _n, a| arg(a, 0).str().is_some_and(|s| s.as_str() == HTML_NS) | arg(a, 0).is_nil() & it.host.html().is_none()),
];

impl Host {
    /// Il nome con cui un elemento è registrato fra quelli della pagina: il suo, o quello scritto in `is`.
    fn own_name(&self, e: &Element) -> Option<&str> {
        if self.custom.is_empty() {
            return None;
        }
        let k = if e.name.contains('-') { e.name.as_str() } else { e.attr("is")? };
        self.custom.get_key_value(k).filter(|c| c.1.base == e.name).map(|c| c.0.as_str())
    }
}
impl Interp {
    /// Le classi della pagina per un albero appena copiato o letto.
    pub fn make_all(&mut self, root: NodeId) {
        if self.host.custom.is_empty() {
            return;
        }
        let mut w = Steps::new(root);
        while let Some(n) = w.next(&self.host.doc) {
            if self.host.doc.element(n).is_some_and(|e| self.host.own_name(e).is_some()) {
                self.host.todo.push(React::Make(n));
            }
        }
    }
}

pub const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
const SVG_NS: &str = "http://www.w3.org/2000/svg";
fn space(ns: Option<Namespace>) -> &'static str {
    match ns {
        Some(Namespace::Svg) => SVG_NS,
        Some(Namespace::MathMl) => "http://www.w3.org/1998/Math/MathML",
        _ => HTML_NS,
    }
}
/// Il nome con cui sta nel documento un attributo di uno spazio dei nomi.
fn ns_name(it: &mut Interp, ns: &Value, name: &str) -> Result<String, Value> {
    let ns = if ns.is_nil() { "".into() } else { it.to_str(ns)? };
    let local = name.rsplit(':').next().unwrap_or(name);
    Ok(match ns.as_str() {
        "http://www.w3.org/1999/xlink" => format!("xlink:{local}"),
        "http://www.w3.org/XML/1998/namespace" => format!("xml:{local}"),
        "http://www.w3.org/2000/xmlns/" if local != "xmlns" => format!("xmlns:{local}"),
        _ => name.into(),
    })
}

// ── Testi e commenti ──────────────────────────────────────────────────────────────────────────

/// Cambia un pezzo di testo, contando in UTF-16.
fn splice(it: &mut Interp, n: NodeId, at: &Value, del: &Value, new: &str) -> Result<(), Value> {
    let (at, del) = (it.to_num(at)?, it.to_num(del)?);
    it.room((it.host.data(n).len() + new.len()) * 4, FULL)?;
    let s: Str = it.host.data(n).into();
    if !(0.0..=s.units() as f64).contains(&at) {
        return it.dom_error("IndexSizeError", &brief!("The offset {} is greater than the node's length ({}).", num_str(at), s.units()));
    }
    let at = at as usize;
    let end = (at as f64 + del.max(0.0)).min(s.units() as f64) as usize;
    it.set_data(n, format!("{}{new}{}", s.sub(0, at), s.sub(end, s.units())));
    Ok(())
}
pub static CHARS: &[Def] = &[
    def!(get node "data" |it, n| it.host.text(n)),
    def!(set node "data" |it, n, v| { let s = if let Value::Null = v { "".into() } else { it.to_str(v)? }; it.set_data(n, s.as_str().into()) }),
    def!(get node "length" |it, n| units(it.host.data(n))),
    def!(fun node "substringData" 2 |it, n, a| {
        let s: Str = it.host.text(n).into();
        let (at, len) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?);
        if at > s.units() as f64 {
            return it.dom_error("IndexSizeError", "The offset is greater than the node's length.");
        }
        s.sub(at as usize, (at + len).min(s.units() as f64) as usize)
    }),
    def!(fun node "appendData" 1 |it, n, a| { let s = it.arg_str(a, 0)?; let t = it.host.text(n) + s.as_str(); it.set_data(n, t) }),
    def!(fun node "insertData" 2 |it, n, a| { let s = it.arg_str(a, 1)?; splice(it, n, arg(a, 0), &Value::Int(0), s.as_str())? }),
    def!(fun node "deleteData" 2 |it, n, a| splice(it, n, arg(a, 0), arg(a, 1), "")?),
    def!(fun node "replaceData" 3 |it, n, a| { let s = it.arg_str(a, 2)?; splice(it, n, arg(a, 0), arg(a, 1), s.as_str())? }),
    def!(get node "previousElementSibling" |it, n| { let k = it.host.sibling(n, -1, true); it.node_val(k) }),
    def!(get node "nextElementSibling" |it, n| { let k = it.host.sibling(n, 1, true); it.node_val(k) }),
    BEFORE, AFTER, REPLACE_WITH, REMOVE,
];
pub static TEXT: &[Def] = &[
    def!(get node "wholeText" |it, n| {
        let mut at = n;
        while let Some(p) = it.host.sibling(at, -1, false).filter(|p| matches!(it.host.doc.nodes[*p].data, NodeData::Text(_))) {
            at = p;
        }
        let mut s = it.host.text(at);
        while let Some(p) = it.host.sibling(at, 1, false).filter(|p| matches!(it.host.doc.nodes[*p].data, NodeData::Text(_))) {
            at = p;
            s += &it.host.text(at);
        }
        s
    }),
    def!(fun node "splitText" 1 |it, n, a| {
        let s: Str = it.host.text(n).into();
        let at = it.to_num(arg(a, 0))?;
        if !(0.0..=s.units() as f64).contains(&at) {
            return it.dom_error("IndexSizeError", "The offset is larger than the Text node's length.");
        }
        let k = it.new_text(s.sub(at as usize, s.units()).as_str());
        let o = it.wrap(k);
        if let Some(p) = it.host.doc.parent(n) {
            let next = it.host.sibling(n, 1, false);
            it.insert(p, k, next)?;
        }
        it.set_data(n, s.sub(0, at as usize).as_str().into());
        o
    }),
];
pub static DOCTYPE: &[Def] = &[
    def!(get node "name" |it, n| if let NodeData::Doctype { name, .. } = &it.host.doc.nodes[n].data { name.clone() } else { String::new() }),
    def!(get node "publicId" |it, n| if let NodeData::Doctype { public_id, .. } = &it.host.doc.nodes[n].data { public_id.clone() } else { String::new() }),
    def!(get node "systemId" |it, n| if let NodeData::Doctype { system_id, .. } = &it.host.doc.nodes[n].data { system_id.clone() } else { String::new() }),
    BEFORE, AFTER, REPLACE_WITH, REMOVE,
];

// ── Chi sta fra dei fratelli, chi ha dei figli ────────────────────────────────────────────────

const BEFORE: Def = def!(fun node "before" 0 |it, n, a| if let Some(p) = it.host.doc.parent(n) { let f = it.nodes_arg(a)?; it.insert(p, f, Some(n))? });
const AFTER: Def = def!(fun node "after" 0 |it, n, a| if let Some(p) = it.host.doc.parent(n) {
    let f = it.nodes_arg(a)?;
    let next = it.host.sibling(n, 1, false).filter(|x| *x != f);
    it.insert(p, f, next)?
});
const REPLACE_WITH: Def = def!(fun node "replaceWith" 0 |it, n, a| if let Some(p) = it.host.doc.parent(n) {
    let f = it.nodes_arg(a)?;
    if f != n {
        it.insert(p, f, Some(n))?;
        // può essere finito dentro il nodo nuovo
        if it.host.doc.parent(n) == Some(p) {
            it.detach(n);
        }
    }
});
const REMOVE: Def = def!(fun node "remove" 0 |it, n, _a| it.detach(n));

pub static PARENT: &[Def] = &[KIDS, FIRST, LAST, COUNT, APPEND, PREPEND, REPLACE, QUERY, QUERY_ALL, BY_ID];
const KIDS: Def = def!(get node "children" |it, n| { let o = it.wrap(n); it.once(o, "children", |it| it.live_list("HTMLCollection", n, Pick::Elems)) });
const FIRST: Def = def!(get node "firstElementChild" |it, n| { let k = it.host.doc.children(n).iter().copied().find(|k| it.host.is_el(*k)); it.node_val(k) });
const LAST: Def = def!(get node "lastElementChild" |it, n| { let k = it.host.doc.children(n).iter().rev().copied().find(|k| it.host.is_el(*k)); it.node_val(k) });
const COUNT: Def = def!(get node "childElementCount" |it, n| it.host.doc.children(n).iter().filter(|k| it.host.is_el(**k)).count());
const APPEND: Def = def!(fun node "append" 0 |it, n, a| { let f = it.nodes_arg(a)?; it.insert(n, f, None)? });
const PREPEND: Def = def!(fun node "prepend" 0 |it, n, a| { let f = it.nodes_arg(a)?; let k = it.host.doc.children(n).first().copied(); it.insert(n, f, k)? });
const REPLACE: Def = def!(fun node "replaceChildren" 0 |it, n, a| { let f = it.nodes_arg(a)?; it.wrap(f); it.replace_all(n, &[]); it.insert(n, f, None)? });
const QUERY: Def = def!(fun node "querySelector" 1 |it, n, a| { let s = it.arg_str(a, 0)?; let k = it.query(n, &s, 1)?.first().copied(); it.node_val(k) });
const QUERY_ALL: Def = def!(fun node "querySelectorAll" 1 |it, n, a| { let s = it.arg_str(a, 0)?; let v = it.query(n, &s, usize::MAX)?; it.frozen(v) });
const BY_ID: Def = def!(fun node "getElementById" 1 |it, n, a| {
    let s = it.arg_str(a, 0)?;
    let k = if n == Document::ROOT { it.host.by_id(s.as_str()) } else { it.host.doc.walk(n).find(|k| it.host.attr(*k, "id") == Some(s.as_str())) };
    it.node_val(k)
});
const BY_TAG: Def = def!(fun node "getElementsByTagName" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.live_list("HTMLCollection", n, Pick::Tag(s.as_str().into())) });
const BY_TAG_NS: Def = def!(fun node "getElementsByTagNameNS" 2 |it, n, a| { let s = it.arg_str(a, 1)?; it.live_list("HTMLCollection", n, Pick::Tag(s.as_str().into())) });
const BY_CLASS: Def = def!(fun node "getElementsByClassName" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.room(s.bytes() * 48, "memoria esaurita")?; it.live_list("HTMLCollection", n, Pick::Class(s.as_str().split_ascii_whitespace().map(|c| c.into()).collect())) });

// ── Element ───────────────────────────────────────────────────────────────────────────────────

/// Il nome di un attributo come sta nel documento: minuscolo per l'HTML.
fn attr_name(it: &mut Interp, n: NodeId, a: &[Value]) -> Result<Str, Value> {
    let s = it.arg_str(a, 0)?;
    let html = it.host.doc.element(n).is_some_and(|e| e.ns == Namespace::Html);
    Ok(if html && s.as_str().bytes().any(|b| b.is_ascii_uppercase()) { s.as_str().to_ascii_lowercase().into() } else { s })
}
fn check_name(it: &mut Interp, s: &str) -> Result<(), Value> {
    if s.is_empty() || s.contains(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/' | '=')) {
        return it.dom_error("InvalidCharacterError", &brief!("'{s}' is not a valid attribute name."));
    }
    Ok(())
}
/// Il posto indicato da `beforebegin`, `afterend`…: il padre e il nodo che viene dopo.
fn place_at(it: &mut Interp, n: NodeId, w: &str) -> Result<Option<(NodeId, Option<NodeId>)>, Value> {
    Ok(match &*w.to_ascii_lowercase() {
        "beforebegin" => it.host.doc.parent(n).map(|p| (p, Some(n))),
        "afterend" => it.host.doc.parent(n).map(|p| (p, it.host.sibling(n, 1, false))),
        "afterbegin" => Some((n, it.host.doc.children(n).first().copied())),
        "beforeend" => Some((n, None)),
        w => return it.dom_error("SyntaxError", &brief!("The value provided ('{w}') is not one of 'beforebegin', 'afterbegin', 'beforeend', or 'afterend'.")),
    })
}
fn style_attr(it: &mut Interp, t: &Value) -> Res {
    let n = it.el(t)?;
    let o = it.wrap(n);
    Ok(it.once(o, "style", |it| it.new_ex("CSSStyleDeclaration", Ex::Style(n)).into()))
}
fn dataset(it: &mut Interp, t: &Value) -> Res {
    let n = it.el(t)?;
    let o = it.wrap(n);
    Ok(it.once(o, "dataset", |it| it.new_ex("DOMStringMap", Ex::Data(n)).into()))
}

pub static ELEMENT: &[Def] = &[
    def!(get el "tagName" |it, n| it.host.doc.element(n).map_or(String::new(), tag)),
    def!(get el "localName" |it, n| it.host.doc.element(n).map_or("", |e| e.name.rsplit(':').next().unwrap_or(""))),
    def!(get el "namespaceURI" |it, n| space(it.host.doc.element(n).map(|e| e.ns))),
    def!(get el "prefix" |it, n| it.host.doc.element(n).and_then(|e| e.name.split_once(':')).map_or(Value::Null, |p| p.0.into())),
    def!(get el "attributes" |it, n| { let o = it.wrap(n); it.once(o, "attributes", |it| it.new_ex("NamedNodeMap", Ex::Attrs(n)).into()) }),
    def!(fun el "getAttribute" 1 |it, n, a| { let k = attr_name(it, n, a)?; it.host.attr(n, k.as_str()).map_or(Value::Null, Value::from) }),
    def!(fun el "setAttribute" 2 |it, n, a| {
        let k = attr_name(it, n, a)?;
        let v = it.arg_str(a, 1)?;
        check_name(it, k.as_str())?;
        it.set_attr(n, k.as_str(), Some(v.as_str()))
    }),
    def!(fun el "removeAttribute" 1 |it, n, a| { let k = attr_name(it, n, a)?; it.set_attr(n, k.as_str(), None) }),
    def!(fun el "hasAttribute" 1 |it, n, a| { let k = attr_name(it, n, a)?; it.host.attr(n, k.as_str()).is_some() }),
    def!(fun el "toggleAttribute" 1 |it, n, a| {
        let k = attr_name(it, n, a)?;
        check_name(it, k.as_str())?;
        let has = it.host.attr(n, k.as_str()).is_some();
        let want = if arg(a, 1).is_undef() { !has } else { truthy(&a[1]) };
        if want != has {
            it.set_attr(n, k.as_str(), want.then_some(""));
        }
        want
    }),
    def!(fun el "hasAttributes" 0 |it, n, _a| it.host.doc.element(n).is_some_and(|e| !e.attrs.is_empty())),
    def!(fun el "getAttributeNames" 0 |it, n, _a| { let v = it.host.doc.element(n).map_or(Vec::new(), |e| e.attrs.iter().map(|a| Value::from(&*a.name)).collect()); it.new_array(v) }),
    def!(fun el "getAttributeNS" 2 |it, n, a| { let s = it.arg_str(a, 1)?; let k = ns_name(it, arg(a, 0), s.as_str())?; it.host.attr(n, &k).map_or(Value::Null, Value::from) }),
    def!(fun el "hasAttributeNS" 2 |it, n, a| { let s = it.arg_str(a, 1)?; let k = ns_name(it, arg(a, 0), s.as_str())?; it.host.attr(n, &k).is_some() }),
    def!(fun el "setAttributeNS" 3 |it, n, a| { let (s, v) = (it.arg_str(a, 1)?, it.arg_str(a, 2)?); let k = ns_name(it, arg(a, 0), s.as_str())?; check_name(it, &k)?; it.set_attr(n, &k, Some(v.as_str())) }),
    def!(fun el "removeAttributeNS" 2 |it, n, a| { let s = it.arg_str(a, 1)?; let k = ns_name(it, arg(a, 0), s.as_str())?; it.set_attr(n, &k, None) }),
    def!(fun el "getAttributeNode" 1 |it, n, a| { let k = attr_name(it, n, a)?; it.attr_node(n, k.as_str()) }),
    def!(fun el "setAttributeNode" 1 |it, n, a| it.put_attr(n, arg(a, 0))?),
    def!(fun el "setAttributeNodeNS" 1 |it, n, a| it.put_attr(n, arg(a, 0))?),
    def!(fun el "removeAttributeNode" 1 |it, n, a| { if let Some(Ex::Attr(_, k, _)) = it.ex(arg(a, 0)) { let k = k.clone(); it.set_attr(n, &k, None) }; arg(a, 0).clone() }),
    def!(fun el "matches" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.matches(n, &s)? }),
    def!(fun el "webkitMatchesSelector" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.matches(n, &s)? }),
    def!(fun el "closest" 1 |it, n, a| {
        let s = it.arg_str(a, 0)?;
        let v = it.selectors(&s)?;
        let st = MatchState { scope: Some(n), ..it.host.state() };
        let m = it.host.matcher(&st);
        let at = core::iter::successors(Some(n), |x| m.doc.parent(*x)).take_while(|x| m.doc.element(*x).is_some()).find(|x| v.iter().any(|s| m.matches(s, *x)));
        it.node_val(at)
    }),
    def!(get el "innerHTML" |it, n| { let s = inner(&it.host.doc, n); it.fits(s.len())?; s }),
    def!(set el "innerHTML" |it, n, v| { let s = if let Value::Null = v { "".into() } else { it.to_str(v)? }; it.set_html(n, s.as_str())? }),
    def!(fun el "setHTMLUnsafe" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.set_html(n, s.as_str())? }),
    def!(fun el "getHTML" 0 |it, n, _a| inner(&it.host.doc, n)),
    def!(get el "outerHTML" |it, n| { let mut s = String::new(); serialize(&it.host.doc, n, &mut s); it.fits(s.len())?; s }),
    def!(set el "outerHTML" |it, n, v| {
        let s = if let Value::Null = v { "".into() } else { it.to_str(v)? };
        if let Some(p) = it.host.doc.parent(n) {
            it.fits(s.units() * 8)?;
            let v = it.parse_html(p, s.as_str())?;
            it.attach(p, &v, Some(n));
            it.detach(n)
        }
    }),
    def!(fun el "insertAdjacentHTML" 2 |it, n, a| {
        let (w, s) = (it.arg_str(a, 0)?, it.arg_str(a, 1)?);
        if let Some((p, next)) = place_at(it, n, w.as_str())? {
            it.fits(s.units() * 8)?;
            let v = it.parse_html(p, s.as_str())?;
            it.attach(p, &v, next)
        }
    }),
    def!(fun el "insertAdjacentElement" 2 |it, n, a| {
        let (w, k) = (it.arg_str(a, 0)?, it.arg_node(a, 1)?);
        match place_at(it, n, w.as_str())? {
            Some((p, next)) => { it.insert(p, k, next)?; a[1].clone() }
            None => Value::Null,
        }
    }),
    def!(fun el "insertAdjacentText" 2 |it, n, a| {
        let (w, s) = (it.arg_str(a, 0)?, it.arg_str(a, 1)?);
        if let Some((p, next)) = place_at(it, n, w.as_str())? {
            let k = it.new_text(s.as_str());
            it.insert(p, k, next)?
        }
    }),
    def!(get el "previousElementSibling" |it, n| { let k = it.host.sibling(n, -1, true); it.node_val(k) }),
    def!(get el "nextElementSibling" |it, n| { let k = it.host.sibling(n, 1, true); it.node_val(k) }),
    BEFORE, AFTER, REPLACE_WITH, REMOVE, KIDS, FIRST, LAST, COUNT, APPEND, PREPEND, REPLACE, QUERY, QUERY_ALL, BY_TAG, BY_TAG_NS, BY_CLASS,
    // geometria
    def!(fun el "getBoundingClientRect" 0 |it, n, _a| { let r = it.rect(n); it.new_rect(r)? }),
    def!(fun el "getClientRects" 0 |it, n, _a| { let v = if it.shown(n) { let r = it.rect(n); alloc::vec![it.new_rect(r)?] } else { Vec::new() }; it.new_array(v) }),
    def!(get el "clientWidth" |it, n| it.client(n).0),
    def!(get el "clientHeight" |it, n| it.client(n).1),
    def!(get el "clientTop" |it, n| it.edge(n, 0)),
    def!(get el "clientLeft" |it, n| it.edge(n, 3)),
    def!(get el "scrollWidth" |it, n| it.content(n).0),
    def!(get el "scrollHeight" |it, n| it.content(n).1),
    def!(get el "scrollTop" |it, n| it.scroll_of(n).1),
    def!(get el "scrollLeft" |it, n| it.scroll_of(n).0),
    def!(set el "scrollTop" |it, n, v| { let y = it.to_num(v)?; it.scroll_to(Some(n), None, Some(y)) }),
    def!(set el "scrollLeft" |it, n, v| { let x = it.to_num(v)?; it.scroll_to(Some(n), Some(x), None) }),
    def!(fun el "scrollTo" 0 |it, n, a| it.scroll_args(Some(n), a, false)?),
    def!(fun el "scroll" 0 |it, n, a| it.scroll_args(Some(n), a, false)?),
    def!(fun el "scrollBy" 0 |it, n, a| it.scroll_args(Some(n), a, true)?),
    def!(fun el "scrollIntoView" 0 |it, n, a| {
        let how = match arg(a, 0) {
            Value::Obj(_) => { let b = it.get(&a[0], "block")?; if b.is_undef() { "start".into() } else { it.to_str(&b)? } }
            Value::Bool(false) => "end".into(),
            _ => "start".into(),
        };
        it.scroll_into_view(n, how.as_str())
    }),
    def!(fun el "checkVisibility" 0 |it, n, _a| it.shown(n)),
    def!(fun el "setPointerCapture" 1 |it, n, _a| it.capture(n, true)),
    def!(fun el "releasePointerCapture" 1 |it, n, _a| it.capture(n, false)),
    def!(fun el "hasPointerCapture" 1 |it, n, _a| it.host.hand.caught == Some(n)),
    Def("requestFullscreen", 0, |it, t, a| it.js(window::JS_DOM, "fullscreen", t, a)),
    Def("animate", 1, |it, t, a| it.js(window::JS_DOM, "animate", t, a)),
    Def("getAnimations", 0, |it, t, a| it.js(window::JS_DOM, "animations", t, a)),
    Def("computedStyleMap", 0, |it, t, a| it.js(window::JS_DOM, "styleMap", t, a)),
    Def("attachShadow", 1, |it, t, a| it.js(window::JS_DOM, "attachShadow", t, a)),
    Def("get shadowRoot", 0, |it, t, a| it.js(window::JS_DOM, "shadowRoot", t, a)),
    def!(get el "assignedSlot" |_it, _n| Value::Null),
];

impl Interp {
    pub fn set_html(&mut self, n: NodeId, s: &str) -> Result<(), Value> {
        // un testo HTML diventa molti nodi piccoli
        self.fits(s.len() * 8)?;
        let v = self.parse_html(n, s)?;
        let to = self.host.doc.element(n).and_then(|e| e.template_contents).unwrap_or(n);
        self.replace_all(to, &v);
        Ok(())
    }
}

/// `innerText`: il testo con gli a capo che si vedrebbero.
fn inner_text(d: &Document, n: NodeId) -> String {
    const BLOCK: &[&str] = &["p", "div", "ul", "ol", "li", "h1", "h2", "h3", "h4", "h5", "h6", "table", "tr", "section", "article", "header", "footer", "main", "nav", "aside", "pre", "blockquote", "form", "dl", "dt", "dd", "hr", "figure", "fieldset"];
    let mut out = String::new();
    // i nodi da leggere, e quelli già letti da chiudere
    let mut st: Vec<(NodeId, bool)> = alloc::vec![(n, false)];
    while let Some((k, end)) = st.pop() {
        let data = &d.nodes[k].data;
        if !d.toil(1 + data.size() / 16) || !d.fits(out.len() * 2 + data.size()) {
            break;
        }
        let name = match data {
            NodeData::Text(t) => {
                for c in t.chars() {
                    if !c.is_ascii_whitespace() {
                        out.push(c);
                    } else if !out.is_empty() && !out.ends_with([' ', '\n']) {
                        out.push(' ');
                    }
                }
                continue;
            }
            NodeData::Element(e) if k != n => &*e.name,
            _ => "",
        };
        match name {
            "br" => out.push('\n'),
            "script" | "style" | "noscript" | "template" | "head" | "title" => {}
            "textarea" | "pre" => out += &d.text_content(k),
            _ => {
                if BLOCK.contains(&name) {
                    out.truncate(out.trim_end_matches(' ').len());
                    if !out.is_empty() {
                        let have = out.chars().rev().take(2).take_while(|c| *c == '\n').count();
                        (have..1 + (name == "p") as usize).for_each(|_| out.push('\n'));
                    }
                } else if end && matches!(name, "td" | "th") {
                    out.push('\t');
                }
                if !end {
                    st.push((k, true));
                    st.extend(d.children(k).iter().rev().map(|k| (*k, false)));
                }
            }
        }
    }
    out.truncate(out.trim_end().len());
    out
}

pub static HTML: &[Def] = &[
    Def("get style", 0, |it, t, _| style_attr(it, t)),
    def!(set el "style" |it, n, v| { let s = it.to_str(v)?; it.set_attr(n, "style", Some(s.as_str())) }),
    Def("get dataset", 0, |it, t, _| dataset(it, t)),
    def!(get el "innerText" |it, n| inner_text(&it.host.doc, n)),
    def!(set el "innerText" |it, n, v| it.lines(n, v)?),
    def!(get el "outerText" |it, n| inner_text(&it.host.doc, n)),
    def!(get el "tabIndex" |it, n| it.tab_index(n)),
    def!(set el "tabIndex" |it, n, v| { let i = to_i32(it.to_num(v)?); it.set_attr(n, "tabindex", Some(&i.to_string())) }),
    def!(get el "draggable" |it, n| it.host.doc.element(n).is_some_and(|e| match e.attr("draggable") { Some(v) => v == "true", None => e.is_html("img") || e.is_html("a") && e.attr("href").is_some() })),
    def!(set el "draggable" |it, n, v| it.set_attr(n, "draggable", Some(if truthy(v) { "true" } else { "false" }))),
    def!(get el "hidden" |it, n| match it.host.attr(n, "hidden") { Some(v) if v.eq_ignore_ascii_case("until-found") => Value::from("until-found"), v => v.is_some().into() }),
    def!(set el "hidden" |it, n, v| {
        let found = matches!(v, Value::Str(s) if s.as_str().eq_ignore_ascii_case("until-found"));
        it.set_attr(n, "hidden", truthy(v).then_some(if found { "until-found" } else { "" }))
    }),
    def!(get el "spellcheck" |it, n| it.host.attr(n, "spellcheck") != Some("false")),
    def!(set el "spellcheck" |it, n, v| it.set_attr(n, "spellcheck", Some(if truthy(v) { "true" } else { "false" }))),
    def!(get el "translate" |it, n| it.host.attr(n, "translate") != Some("no")),
    def!(set el "translate" |it, n, v| it.set_attr(n, "translate", Some(if truthy(v) { "yes" } else { "no" }))),
    def!(get el "contentEditable" |it, n| match it.host.attr(n, "contenteditable") { Some("" | "true") => "true", Some("plaintext-only") => "plaintext-only", Some("false") => "false", _ => "inherit" }),
    def!(set el "contentEditable" |it, n, v| { let s = it.to_str(v)?; it.set_attr(n, "contenteditable", Some(s.as_str()).filter(|s| *s != "inherit")) }),
    def!(get el "isContentEditable" |it, n| it.host.editable(n)),
    def!(get el "offsetWidth" |it, n| it.size(n).0),
    def!(get el "offsetHeight" |it, n| it.size(n).1),
    def!(get el "offsetTop" |it, n| it.offset(n).1),
    def!(get el "offsetLeft" |it, n| it.offset(n).0),
    def!(get el "offsetParent" |it, n| { let p = it.offset_parent(n); it.node_val(p) }),
    def!(fun el "click" 0 |it, n, _a| it.click(n)),
    def!(fun el "focus" 0 |it, n, a| it.focus(n, arg(a, 0))?),
    def!(fun el "blur" 0 |it, n, _a| if it.host.focus == Some(n) { it.set_focus(None) }),
    def!(get el "popover" |it, n| it.host.attr(n, "popover").map_or(Value::Null, |v| if v == "manual" || v == "hint" { v } else { "auto" }.into())),
    def!(set el "popover" |it, n, v| { let s = if v.is_nil() { None } else { Some(it.to_str(v)?) }; it.set_attr(n, "popover", s.as_ref().map(|s| s.as_str())) }),
    def!(fun el "showPopover" 0 |it, n, _a| it.popover(n, Some(true))),
    def!(fun el "hidePopover" 0 |it, n, _a| it.popover(n, Some(false))),
    def!(fun el "togglePopover" 0 |it, n, a| { let w = (!arg(a, 0).is_undef()).then(|| truthy(&a[0])); it.popover(n, w) }),
    Def("attachInternals", 0, |it, t, a| it.js(window::JS_WINDOW, "internals", t, a)),
];

impl Host {
    pub fn editable(&self, n: NodeId) -> bool {
        let mut at = Some(n);
        while let Some(x) = at {
            match self.attr(x, "contenteditable") {
                Some("false") => return false,
                Some("" | "true" | "plaintext-only") => return true,
                _ => at = self.doc.parent(x),
            }
        }
        false
    }
}
impl Interp {
    /// `innerText = …`: gli a capo diventano `<br>`.
    fn lines(&mut self, n: NodeId, v: &Value) -> Result<(), Value> {
        let s = if let Value::Null = v { "".into() } else { self.to_str(v)? };
        self.room(s.bytes() + s.as_str().bytes().filter(|b| matches!(b, 10 | 13)).count() * 2 * EACH, "memoria esaurita")?;
        let mut kids = Vec::new();
        for (i, l) in s.as_str().replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
            self.tick()?;
            if i > 0 {
                kids.push(self.new_el("br", Namespace::Html));
            }
            if !l.is_empty() {
                kids.push(self.new_text(l));
            }
        }
        self.replace_all(n, &kids);
        Ok(())
    }
    /// `elemento.focus()`: porta l'elemento in vista, se non si chiede il contrario.
    fn focus(&mut self, n: NodeId, o: &Value) -> Result<(), Value> {
        if self.focusable(n) {
            let stay = o.obj().is_some() && truthy(&self.get(o, "preventScroll")?);
            self.set_focus(Some(n));
            if !stay && self.host.focus == Some(n) {
                self.scroll_into_view(n, "nearest");
            }
        }
        Ok(())
    }
    pub fn tab_index(&self, n: NodeId) -> i32 {
        let Some(e) = self.host.doc.element(n) else { return -1 };
        let own = matches!(&*e.name, "a" | "area" | "button" | "input" | "select" | "textarea" | "iframe" | "frame" | "summary") || e.attr("contenteditable").is_some_and(|v| v != "false");
        e.attr("tabindex").and_then(faces::int).unwrap_or(if own { 0 } else { -1 })
    }
    /// Un elemento che può avere il fuoco.
    pub fn focusable(&self, n: NodeId) -> bool {
        let Some(e) = self.host.doc.element(n).filter(|_| self.host.live(n)) else { return false };
        let bare = matches!(&*e.name, "a" | "area") && e.attr("href").is_none();
        !self.disabled(n) && (e.attr("tabindex").and_then(faces::int).is_some() || !bare && self.tab_index(n) >= 0) && !(e.is_html("input") && e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("hidden")))
    }
}

/// Un attributo di SVG come `SVGAnimated…`: `el.width.baseVal`.
macro_rules! animated {
    ($k:literal) => {
        Def(concat!("get ", $k), 0, |it, t, _| it.js(window::JS_DOM, "animated", t, &[$k.into()]))
    };
}
pub static SVG: &[Def] = &[
    Def("get style", 0, |it, t, _| style_attr(it, t)),
    Def("get dataset", 0, |it, t, _| dataset(it, t)),
    def!(get el "tabIndex" |it, n| it.tab_index(n)),
    def!(fun el "focus" 0 |it, n, a| it.focus(n, arg(a, 0))?),
    def!(fun el "blur" 0 |it, n, _a| if it.host.focus == Some(n) { it.set_focus(None) }),
    def!(get el "ownerSVGElement" |it, n| {
        let mut at = it.host.doc.parent(n);
        while let Some(x) = at.filter(|x| it.host.doc.element(*x).is_none_or(|e| e.name != "svg")) {
            at = it.host.doc.parent(x);
        }
        it.node_val(at)
    }),
    Def("get className", 0, |it, t, _| it.js(window::JS_DOM, "animated", t, &["class".into()])),
    Def("getBBox", 0, |it, t, a| it.js(window::JS_DOM, "bbox", t, a)),
    Def("getCTM", 0, |it, t, _| it.js(window::JS_DOM, "ctm", t, &[])),
    Def("getScreenCTM", 0, |it, t, _| it.js(window::JS_DOM, "ctm", t, &[true.into()])),
    Def("getTotalLength", 0, |it, t, a| it.js(window::JS_DOM, "pathLength", t, a)),
    Def("getPointAtLength", 1, |it, t, a| it.js(window::JS_DOM, "pathPoint", t, a)),
    Def("getComputedTextLength", 0, |it, t, a| it.js(window::JS_DOM, "textLength", t, a)),
    animated!("href"),
    animated!("width"),
    animated!("height"),
    animated!("x"),
    animated!("y"),
    animated!("x1"),
    animated!("y1"),
    animated!("x2"),
    animated!("y2"),
    animated!("r"),
    animated!("rx"),
    animated!("ry"),
    animated!("cx"),
    animated!("cy"),
    animated!("viewBox"),
    animated!("transform"),
];
pub static SVG_ROOT: &[Def] = &[
    Def("createSVGPoint", 0, |it, _, _| it.js(window::JS_DOM, "shape", &Value::Undef, &["Point".into()])),
    Def("createSVGMatrix", 0, |it, _, _| it.js(window::JS_DOM, "shape", &Value::Undef, &["Matrix".into()])),
    Def("createSVGRect", 0, |it, _, _| it.js(window::JS_DOM, "shape", &Value::Undef, &["Rect".into()])),
    Def("createSVGLength", 0, |it, _, _| it.js(window::JS_DOM, "shape", &Value::Undef, &["Length".into()])),
    Def("createSVGNumber", 0, |it, _, _| it.js(window::JS_DOM, "shape", &Value::Undef, &["Number".into()])),
    Def("createSVGTransform", 0, |it, _, _| it.js(window::JS_DOM, "shape", &Value::Undef, &["Transform".into()])),
    Def("createSVGTransformFromMatrix", 1, |it, _, a| it.js(window::JS_DOM, "shape", &Value::Undef, &["Transform".into(), arg(a, 0).clone()])),
    def!(fun el "getElementById" 1 |it, n, a| {
        let id = it.arg_str(a, 0)?;
        let d = &it.host.doc;
        let k = d.descendants(n).find(|k| *k != n && d.element(*k).is_some_and(|e| e.id() == Some(id.as_str())));
        it.node_val(k)
    }),
];

pub static SCRIPT: &[Def] = &[
    // uno script fatto da uno script parte appena arriva, finché nessuno dice altro
    def!(get el "async" |it, n| it.host.attr(n, "async").is_some() || it.host.mark_of(n) & FORCE != 0),
    def!(set el "async" |it, n, v| { it.host.set_mark(n, FORCE, false); it.set_attr(n, "async", truthy(v).then_some("")) }),
    def!(get el "text" |it, n| it.host.text(n)),
    def!(set el "text" |it, n, v| { let s = it.to_str(v)?; it.set_text(n, s.as_str()) }),
];
pub static TITLE: &[Def] = &[
    def!(get el "text" |it, n| it.host.text(n)),
    def!(set el "text" |it, n, v| { let s = it.to_str(v)?; it.set_text(n, s.as_str()) }),
];
pub static TEMPLATE: &[Def] = &[def!(get el "content" |it, n| {
    let c = it.host.doc.element(n).and_then(|e| e.template_contents);
    let o = it.wrap(n);
    it.once(o, "content", |it| it.node_val(c))
})];
pub static SLOT: &[Def] = &[
    Def("assignedNodes", 0, |it, t, a| it.js(window::JS_DOM, "assigned", t, a)),
    Def("assignedElements", 0, |it, t, a| it.js(window::JS_DOM, "assignedElements", t, a)),
    def!(fun el "assign" 0 |_it, _n, _a| ()),
];

// ── Document ──────────────────────────────────────────────────────────────────────────────────

fn named(name: &'static str) -> Pick {
    Pick::Tag(name.into())
}
/// Un elenco del documento, sempre lo stesso oggetto.
fn listed(it: &mut Interp, t: &Value, key: &'static str, p: Pick) -> Res {
    let n = it.node(t)?;
    let o = it.wrap(n);
    Ok(it.once(o, key, |it| it.live_list("HTMLCollection", n, p)))
}

pub static DOCUMENT: &[Def] = &[
    KIDS, FIRST, LAST, COUNT, APPEND, PREPEND, REPLACE, QUERY, QUERY_ALL, BY_ID, BY_TAG, BY_TAG_NS, BY_CLASS,
    def!(fun node "getElementsByName" 1 |it, n, a| { let s = it.arg_str(a, 0)?; it.live_list("NodeList", n, Pick::Name(s.as_str().into())) }),
    def!(get node "documentElement" |it, n| { let k = if n == 0 { it.host.html() } else { it.host.doc.children(n).iter().copied().find(|k| it.host.is_el(*k)) }; it.node_val(k) }),
    def!(get node "head" |it, n| { let k = it.host.doc.walk(n).take(64).find(|k| it.host.is_html(*k, "head")); it.node_val(k) }),
    def!(get node "body" |it, n| { let k = if n == 0 { it.host.body() } else { it.host.doc.walk(n).find(|k| it.host.is_html(*k, "body")) }; it.node_val(k) }),
    def!(set node "body" |it, n, v| if let (0, Some(b), Some(h)) = (n, it.node_of(v), it.host.html()) {
        let old = it.host.body();
        it.insert(h, b, old)?;
        if let Some(o) = old.filter(|o| *o != b) {
            it.detach(o)
        }
    }),
    def!(get node "doctype" |it, n| { let k = it.host.doc.children(n).iter().copied().find(|k| matches!(it.host.doc.nodes[*k].data, NodeData::Doctype { .. })); it.node_val(k) }),
    def!(get node "scrollingElement" |it, _n| { let k = it.host.html(); it.node_val(k) }),
    def!(get node "title" |it, n| { let k = it.host.doc.walk(n).find(|k| it.host.is_html(*k, "title")); k.map_or(String::new(), |k| it.host.text(k).split_ascii_whitespace().collect::<Vec<_>>().join(" ")) }),
    def!(set node "title" |it, n, v| {
        let s = it.to_str(v)?;
        let [title, head] = ["title", "head"].map(|t| it.host.doc.walk(n).find(|k| it.host.is_html(*k, t)));
        let k = title.or_else(|| head.map(|h| { let k = it.new_el("title", Namespace::Html); it.attach(h, &[k], None); k }));
        if let Some(k) = k {
            it.set_text(k, s.as_str())
        }
    }),
    Def("get all", 0, lists::all),
    Def("get images", 0, |it, t, _| listed(it, t, "images", named("img"))),
    Def("get forms", 0, |it, t, _| listed(it, t, "forms", named("form"))),
    Def("get scripts", 0, |it, t, _| listed(it, t, "scripts", named("script"))),
    Def("get embeds", 0, |it, t, _| listed(it, t, "embeds", named("embed"))),
    Def("get plugins", 0, |it, t, _| listed(it, t, "embeds", named("embed"))),
    Def("get links", 0, |it, t, _| listed(it, t, "links", Pick::Has(|d, _, n| d.element(n).is_some_and(|e| (e.is_html("a") || e.is_html("area")) && e.attr("href").is_some())))),
    Def("get anchors", 0, |it, t, _| listed(it, t, "anchors", Pick::Has(|d, _, n| d.element(n).is_some_and(|e| e.is_html("a") && e.attr("name").is_some())))),
    def!(fun node "createElement" 1 |it, _n, a| {
        let s = it.arg_str(a, 0)?;
        if s.units() == 0 || !s.as_str().starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == ':' || !c.is_ascii()) || s.as_str().contains(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '<' | '/')) {
            return it.dom_error("InvalidCharacterError", &brief!("Failed to execute 'createElement' on 'Document': The tag name provided ('{s}') is not a valid name."));
        }
        it.room(s.bytes() * 4, FULL)?;
        let s = s.as_str().to_ascii_lowercase();
        let is = if arg(a, 1).obj().is_some() { it.get(&a[1], "is")? } else { Value::Undef };
        let is = if is.is_undef() { None } else { Some(it.to_str(&is)?) };
        it.create_el(&s, is.as_deref().map(|s| s.as_str()))?
    }),
    def!(fun node "createElementNS" 2 |it, _n, a| {
        let ns = if arg(a, 0).is_nil() { "".into() } else { it.arg_str(a, 0)? };
        let s = it.arg_str(a, 1)?;
        match ns.as_str() {
            SVG_NS => { let n = it.new_el(s.as_str(), Namespace::Svg); it.wrap(n).into() }
            "http://www.w3.org/1998/Math/MathML" => { let n = it.new_el(s.as_str(), Namespace::MathMl); it.wrap(n).into() }
            _ => it.create_el(s.as_str(), None)?,
        }
    }),
    def!(fun node "createTextNode" 1 |it, _n, a| { let s = it.arg_str(a, 0)?; let k = it.new_text(s.as_str()); it.wrap(k) }),
    def!(fun node "createComment" 1 |it, _n, a| { let s = it.arg_str(a, 0)?; let k = it.host.doc.create(NodeData::Comment(s.as_str().into())); it.wrap(k) }),
    def!(fun node "createDocumentFragment" 0 |it, _n, _a| { let k = it.host.doc.create(NodeData::DocumentFragment); it.wrap(k) }),
    def!(fun node "createAttribute" 1 |it, _n, a| { let s = it.arg_str(a, 0)?; it.new_ex("Attr", Ex::Attr(None, s.as_str().to_ascii_lowercase(), String::new())) }),
    def!(fun node "createAttributeNS" 2 |it, _n, a| { let s = it.arg_str(a, 1)?; it.new_ex("Attr", Ex::Attr(None, s.as_str().into(), String::new())) }),
    def!(fun node "importNode" 1 |it, _n, a| { let k = it.arg_node(a, 0)?; let k = copy(&mut it.host.doc, k, truthy(arg(a, 1))); let o = it.wrap(k); it.make_all(k); o }),
    def!(fun node "adoptNode" 1 |it, _n, a| { let k = it.arg_node(a, 0)?; it.detach(k); a[0].clone() }),
    Def("createEvent", 1, event::create_event),
    Def("createRange", 0, |it, t, a| it.js(window::JS_DOM, "range", t, a)),
    Def("createTreeWalker", 1, |it, t, a| it.js(window::JS_DOM, "walker", t, a)),
    Def("createNodeIterator", 1, |it, t, a| it.js(window::JS_DOM, "iterator", t, a)),
    Def("createExpression", 1, |it, t, a| it.js(window::JS_DOM, "xpath", t, a)),
    Def("evaluate", 1, |it, t, a| it.js(window::JS_DOM, "xpath", t, a)),
    Def("getSelection", 0, |it, t, a| it.js(window::JS_DOM, "selection", t, a)),
    Def("get implementation", 0, |it, t, a| it.js(window::JS_DOM, "implementation", t, a)),
    Def("get fonts", 0, |it, t, a| it.js(window::JS_WINDOW, "fonts", t, a)),
    Def("get styleSheets", 0, |it, t, a| it.js(window::JS_WINDOW, "sheets", t, a)),
    Def("get adoptedStyleSheets", 0, |it, t, a| it.js(window::JS_WINDOW, "adopted", t, a)),
    Def("set adoptedStyleSheets", 1, |it, t, a| it.js(window::JS_WINDOW, "adopt", t, a)),
    Def("startViewTransition", 0, |it, t, a| it.js(window::JS_WINDOW, "viewTransition", t, a)),
    Def("get timeline", 0, |it, t, a| it.js(window::JS_DOM, "timeline", t, a)),
    Def("getAnimations", 0, |it, t, a| it.js(window::JS_DOM, "animations", t, a)),
    def!(fun node "write" 0 |it, _n, a| it.doc_write(a, "")?),
    def!(fun node "writeln" 0 |it, _n, a| it.doc_write(a, "\n")?),
    def!(fun node "open" 0 |it, n, _a| it.wrap(n)),
    def!(fun node "close" 0 |_it, _n, _a| ()),
    def!(fun node "hasFocus" 0 |_it, _n, _a| true),
    def!(fun node "execCommand" 1 |it, _n, a| it.js(window::JS_DOM, "exec", &Value::Undef, a)?),
    def!(fun node "queryCommandSupported" 1 |_it, _n, a| arg(a, 0).str().is_some_and(|s| matches!(s.as_str().to_ascii_lowercase().as_str(), "copy" | "cut" | "selectall" | "inserttext" | "delete"))),
    def!(fun node "elementFromPoint" 2 |it, _n, a| { let (x, y) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?); let k = it.hit(x, y).first().copied(); it.node_val(k) }),
    def!(fun node "elementsFromPoint" 2 |it, _n, a| { let (x, y) = (it.to_num(arg(a, 0))?, it.to_num(arg(a, 1))?); let mut v = Vec::new(); for k in it.hit(x, y) { it.more(&v)?; v.push(it.wrap(k).into()); } it.new_array(v) }),
    def!(fun node "exitFullscreen" 0 |it, _n, _a| { let p = it.new_promise(); it.settle(p, true, Value::Undef); p }),
    def!(fun node "hasStorageAccess" 0 |it, _n, _a| { let p = it.new_promise(); it.settle(p, true, true.into()); p }),
    def!(get node "activeElement" |it, _n| { let k = it.host.focus.or(it.host.body()); it.node_val(k) }),
    def!(get node "currentScript" |it, _n| { let k = it.host.script; it.node_val(k) }),
    def!(get node "readyState" |it, _n| ["loading", "interactive", "interactive", "complete"][it.host.ready.min(3) as usize]),
    def!(get node "defaultView" |it, n| if n == Document::ROOT { it.global.into() } else { Value::Null }),
    def!(get node "location" |it, n| if n == Document::ROOT { it.location() } else { Value::Null }),
    def!(set node "location" |it, _n, v| { let s = it.to_str(v)?; it.navigate(s.as_str(), false)? }),
    def!(get node "URL" |it, _n| it.host.url.clone()),
    def!(get node "documentURI" |it, _n| it.host.url.clone()),
    def!(get node "domain" |it, _n| crate::url::Url::parse(&it.host.url).map_or(String::new(), |u| u.host_str())),
    def!(set node "domain" |_it, _n, _v| ()),
    def!(get node "referrer" |_it, _n| ""),
    def!(get node "cookie" |it, _n| it.host.cookies.clone()),
    def!(set node "cookie" |it, _n, v| { let s = it.to_str(v)?; it.host.set_cookie(s.as_str()) }),
    def!(get node "lastModified" |_it, _n| "01/01/1970 00:00:00"),
    def!(get node "characterSet" |_it, _n| "UTF-8"),
    def!(get node "charset" |_it, _n| "UTF-8"),
    def!(get node "inputEncoding" |_it, _n| "UTF-8"),
    def!(get node "contentType" |_it, _n| "text/html"),
    def!(get node "compatMode" |it, _n| if it.host.doc.quirks == crate::dom::QuirksMode::Quirks { "BackCompat" } else { "CSS1Compat" }),
    def!(get node "designMode" |_it, _n| "off"),
    def!(set node "designMode" |_it, _n, _v| ()),
    def!(get node "dir" |it, _n| it.host.html().and_then(|h| it.host.attr(h, "dir")).unwrap_or("")),
    def!(set node "dir" |it, _n, v| if let Some(h) = it.host.html() { let s = it.to_str(v)?; it.set_attr(h, "dir", Some(s.as_str())) }),
    def!(get node "hidden" |it, _n| !it.host.front()),
    def!(get node "visibilityState" |it, _n| if it.host.front() { "visible" } else { "hidden" }),
    def!(get node "fullscreenElement" |_it, _n| Value::Null),
    def!(get node "fullscreenEnabled" |_it, _n| false),
    def!(get node "pointerLockElement" |_it, _n| Value::Null),
    def!(get node "pictureInPictureElement" |_it, _n| Value::Null),
];

impl Interp {
    /// `document.write`: dopo lo script in corso, o in fondo alla pagina.
    fn doc_write(&mut self, a: &[Value], end: &str) -> Result<(), Value> {
        let mut v = Vec::new();
        for x in a {
            v.push(self.to_str(x)?);
        }
        let mut s = self.text(v.iter().map(|s| s.bytes()).sum::<usize>() + 1)?;
        v.iter().for_each(|x| s += x.as_str());
        s += end;
        let at = self.host.script.filter(|n| self.host.live(*n)).and_then(|n| self.host.doc.parent(n).map(|p| (p, self.host.sibling(n, 1, false))));
        let Some((p, next)) = at.or_else(|| self.host.body().map(|b| (b, None))) else { return Ok(()) };
        self.fits(s.len() * 8)?;
        let v = self.read_html(p, &s)?;
        self.host.load.writing = true;
        self.attach(p, &v, next);
        self.host.load.writing = false;
        Ok(())
    }
}
