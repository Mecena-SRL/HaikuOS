//! Elenchi che leggono il documento al momento: `NodeList`, `HTMLCollection`, `classList`, `dataset`, `attributes`.
use super::*;
use alloc::collections::BTreeSet;

pub struct List {
    pub of: NodeId,
    pub pick: Pick,
    /// Com'era il documento quando `v` è stato riempito.
    rev: u32,
    v: Vec<NodeId>,
}
/// Quali nodi sotto `of`.
pub enum Pick {
    /// Quelli già in elenco, per sempre.
    Still,
    Kids,
    Elems,
    Tag(String),
    Class(Vec<String>),
    Name(String),
    /// Quelli che passano una prova (documento, `of`, nodo).
    Has(fn(&Document, NodeId, NodeId) -> bool),
    /// I campi di un modulo.
    Fields,
    /// Le righe di una tabella.
    Rows,
}

impl List {
    pub fn new(of: NodeId, pick: Pick, v: Vec<NodeId>) -> List {
        List { of, pick, rev: u32::MAX, v }
    }
    pub fn mark(&self, h: &mut Host, st: &mut Marks) {
        match self.pick {
            Pick::Still => self.v.iter().for_each(|n| h.mark_tree(*n, st)),
            _ => h.mark_tree(self.of, st),
        }
    }
    pub fn items<'a>(&'a mut self, h: &'a Host) -> &'a [NodeId] {
        let d = &h.doc;
        // un elenco per nome di elemento cambia solo se cambia la forma dell'albero
        let rev = if let Pick::Tag(_) | Pick::Elems = self.pick { h.shape } else { h.rev };
        match &self.pick {
            Pick::Still => return &self.v,
            Pick::Kids => return d.children(self.of),
            _ if self.rev == rev => return &self.v,
            Pick::Elems => {
                self.v.clear();
                self.v.extend(d.children(self.of).iter().filter(|k| d.element(**k).is_some()));
            }
            Pick::Fields => self.v = d.controls(self.of).into_iter().filter(|n| !d.element(*n).is_some_and(|e| e.is_html("input") && crate::field::kind(e) == "image")).collect(),
            Pick::Rows => self.v = form::table_rows(d, self.of),
            p => {
                let ok = |n: &NodeId| match p {
                    Pick::Has(f) => f(d, self.of, *n),
                    p => d.element(*n).is_some_and(|e| match p {
                        Pick::Tag(t) => t == "*" || e.name.eq_ignore_ascii_case(t) || e.name.rsplit_once(':').is_some_and(|x| x.1 == t),
                        Pick::Class(c) => !c.is_empty() && e.attr("class").is_some_and(|v| c.iter().all(|c| v.split_ascii_whitespace().any(|x| x == c))),
                        Pick::Name(k) => e.attr("name") == Some(k),
                        _ => false,
                    }),
                };
                self.v.clear();
                self.v.extend(d.walk(self.of).filter(ok));
            }
        }
        self.rev = rev;
        &self.v
    }
}

impl Host {
    /// Le parole di un attributo, senza ripetizioni.
    fn words(&self, n: NodeId, a: &str) -> Vec<&str> {
        let v = self.attr(n, a).filter(|v| self.doc.fits(v.len() * 24)).unwrap_or("");
        let mut seen = BTreeSet::new();
        v.split_ascii_whitespace().filter(|w| seen.insert(*w)).collect()
    }
}
/// `dataset.fooBar` ↔ `data-foo-bar`
fn data_name(k: &str) -> String {
    let mut s = String::from("data-");
    for c in k.chars() {
        if c.is_ascii_uppercase() {
            s.push('-');
        }
        s.push(c.to_ascii_lowercase());
    }
    s
}
fn data_key(a: &str) -> Option<String> {
    let mut s = String::new();
    let mut cs = a.strip_prefix("data-")?.chars().peekable();
    while let Some(c) = cs.next() {
        match cs.peek() {
            Some(n) if c == '-' && n.is_ascii_lowercase() => s.push(cs.next()?.to_ascii_uppercase()),
            _ => s.push(c),
        }
    }
    Some(s)
}

impl Interp {
    pub fn list_mut(&mut self, o: O) -> Option<(&mut List, &Host)> {
        let Kind::Host(x) = &mut self.heap[o].kind else { return None };
        let Ex::List(l) = &mut **x else { return None };
        Some((l, &self.host))
    }
    fn item(&mut self, o: O, i: usize) -> Option<NodeId> {
        let (l, h) = self.list_mut(o)?;
        l.items(h).get(i).copied()
    }
    /// L'elemento di un elenco con quell'`id` o quel `name`.
    pub fn named_item(&mut self, o: O, k: &str) -> Option<NodeId> {
        let (l, h) = self.list_mut(o)?;
        let v = l.items(h);
        let is = |n: &&NodeId, a: &str| h.attr(**n, a) == Some(k);
        v.iter().find(|n| is(n, "id")).or_else(|| v.iter().find(|n| is(n, "name"))).copied()
    }
    /// Quelli di `document.all` con un nome: uno solo, o un elenco.
    fn all_named(&mut self, k: &str) -> Option<Value> {
        let named = ["a", "button", "embed", "form", "frame", "frameset", "iframe", "img", "input", "map", "meta", "object", "select", "textarea"];
        let (l, h) = self.list_mut(ALL)?;
        let v: Vec<NodeId> = l.items(h).iter().copied().filter(|n| h.attr(*n, "id") == Some(k) || h.attr(*n, "name") == Some(k) && h.doc.element(*n).is_some_and(|e| named.contains(&&*e.name))).collect();
        Some(match v[..] {
            [] => return None,
            [n] => self.wrap(n).into(),
            _ => self.new_ex("HTMLCollection", Ex::List(List::new(Document::ROOT, Pick::Still, v))).into(),
        })
    }
    /// Una proprietà che il prototipo ha già: un elemento con quel nome non la copre.
    pub fn taken(&mut self, o: O, k: &Str) -> bool {
        let mut at = self.heap[o].proto;
        while let Some(p) = at {
            if self.heap[p].props.find(k).is_some() {
                return true;
            }
            at = self.heap[p].proto;
        }
        false
    }
    pub fn attr_node(&mut self, n: NodeId, k: &str) -> Value {
        match self.host.attr(n, k) {
            Some(_) => self.new_ex("Attr", Ex::Attr(Some(n), k.into(), String::new())).into(),
            None => Value::Null,
        }
    }
    pub fn put_attr(&mut self, n: NodeId, v: &Value) -> Res {
        let Some(Ex::Attr(of, k, x)) = self.ex(v) else { return self.fail("TypeError", "parameter 1 is not of type 'Attr'.") };
        let (k, x) = (k.clone(), of.and_then(|o| self.host.attr(o, k)).map_or_else(|| x.clone(), |x| x.into()));
        let old = self.attr_node(n, &k);
        self.set_attr(n, &k, Some(&x));
        if let Some(Kind::Host(e)) = v.obj().map(|o| &mut self.heap[o].kind) {
            **e = Ex::Attr(Some(n), k, String::new());
        }
        Ok(old)
    }

    pub fn list_own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        let Kind::Host(x) = &self.heap[o].kind else { return Ok(None) };
        Ok(match (&**x, k) {
            (Ex::List(_), Key::I(i)) => self.item(o, *i as usize).map(|n| (self.wrap(n).into(), E | C)),
            (Ex::List(_), Key::S(s)) => {
                // solo le `HTMLCollection` hanno i nomi
                let plain = self.face("NodeList");
                if s.is(SYM) || self.heap[o].proto == Some(plain) || self.taken(o, s) {
                    return Ok(None);
                }
                if o == ALL {
                    return Ok(self.all_named(s.as_str()).map(|v| (v, C)));
                }
                if let Some(v) = self.radios(o, s.as_str()) {
                    return Ok(Some((v, C)));
                }
                self.named_item(o, s.as_str()).map(|n| (self.wrap(n).into(), C))
            }
            (Ex::Tokens(n, a), Key::I(i)) => self.host.words(*n, a).get(*i as usize).map(|w| ((*w).into(), E | C)),
            (Ex::Data(n), k) => {
                let n = *n;
                let k = data_name(&self.key_text(k));
                self.host.attr(n, &k).map(|v| (v.into(), WEC))
            }
            (Ex::Attrs(n), Key::I(i)) => {
                let n = *n;
                let k = self.host.doc.element(n).and_then(|e| e.attrs.get(*i as usize)).map(|a| a.name.clone());
                k.map(|k| (self.attr_node(n, &k), E | C))
            }
            (Ex::Attrs(n), Key::S(s)) => {
                let n = *n;
                if self.host.attr(n, s.as_str()).is_none() || self.taken(o, s) {
                    return Ok(None);
                }
                Some((self.attr_node(n, s.as_str()), C))
            }
            _ => None,
        })
    }
    pub fn list_keys(&mut self, o: O) -> Vec<Key> {
        let Kind::Host(x) = &self.heap[o].kind else { return Vec::new() };
        let count = match &**x {
            Ex::Data(n) => {
                let v: Vec<String> = self.host.doc.element(*n).map_or(Vec::new(), |e| e.attrs.iter().filter_map(|a| data_key(&a.name)).collect());
                return v.iter().map(|k| self.key(k)).collect();
            }
            Ex::Tokens(n, a) => self.host.words(*n, a).len(),
            Ex::Attrs(n) => self.host.doc.element(*n).map_or(0, |e| e.attrs.len()),
            Ex::Style(n) => self.host.decls(*n).len(),
            Ex::List(_) => self.list_mut(o).map_or(0, |(l, h)| l.items(h).len()),
            _ => 0,
        };
        (0..count as u32).map(Key::I).collect()
    }
    pub fn data_set(&mut self, n: NodeId, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        if k.is_sym() {
            return Ok(None);
        }
        let k = self.key_text(k);
        if k.as_bytes().windows(2).any(|w| w[0] == b'-' && w[1].is_ascii_lowercase()) {
            return self.dom_error("SyntaxError", &brief!("Failed to set a named property '{k}' on 'DOMStringMap': '{k}' is not a valid property name."));
        }
        let v = self.to_str(v)?;
        self.set_attr(n, &data_name(&k), Some(v.as_str()));
        self.react()?;
        Ok(Some(true))
    }
    pub fn data_del(&mut self, n: NodeId, k: &Key) -> Result<Option<bool>, Value> {
        let k = data_name(&self.key_text(k));
        self.set_attr(n, &k, None);
        self.react()?;
        Ok(Some(true))
    }
}

/// `document.all`: tutti gli elementi della pagina.
pub fn all(it: &mut Interp, _: &Value, _: &[Value]) -> Res {
    if let Kind::Plain = it.heap[ALL].kind {
        let p = it.face("HTMLAllCollection");
        it.heap[ALL] = Obj::new(Some(p), Kind::Host(Ex::List(List::new(Document::ROOT, Pick::Tag("*".into()), Vec::new())).into()), EXOTIC | CALL);
    }
    Ok(ALL.into())
}
/// `document.all("nome")`, `document.all(3)`.
pub fn all_call(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    if arg(a, 0).is_undef() || it.list_mut(ALL).is_none() {
        return Ok(Value::Null);
    }
    let k = it.to_key(arg(a, 0))?;
    Ok(it.list_own(ALL, &k)?.map_or(Value::Null, |v| v.0))
}

pub static ALL_NODES: &[Def] = &[Def("get length", 0, length), Def("item", 0, all_call), Def("namedItem", 1, all_call)];

// ── NodeList e HTMLCollection ─────────────────────────────────────────────────────────────────

fn this_list(it: &mut Interp, t: &Value) -> Result<O, Value> {
    match (it.ex(t), t) {
        (Some(Ex::List(_)), Value::Obj(o)) => Ok(*o),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
pub fn length(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = this_list(it, t)?;
    Ok(it.list_mut(o).map_or(0, |(l, h)| l.items(h).len()).into())
}
fn item(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let o = this_list(it, t)?;
    let i = it.to_num(arg(a, 0))?;
    let n = if i >= 0.0 || i.is_nan() { it.item(o, i as usize) } else { None };
    Ok(it.node_val(n))
}
pub static NODES: &[Def] = &[Def("get length", 0, length), Def("item", 1, item)];
pub static ELEMENTS: &[Def] = &[
    Def("get length", 0, length),
    Def("item", 1, item),
    Def("namedItem", 1, |it, t, a| {
        let o = this_list(it, t)?;
        let k = it.arg_str(a, 0)?;
        if let Some(v) = it.radios(o, k.as_str()) {
            return Ok(v);
        }
        let n = if k.units() == 0 { None } else { it.named_item(o, k.as_str()) };
        Ok(it.node_val(n))
    }),
];

// ── classList e simili ────────────────────────────────────────────────────────────────────────

/// Attributi che si leggono come elenco di parole.
pub static LISTS: &[&str] = &["class", "rel", "sizes", "for", "sandbox", "part"];

fn tokens(it: &mut Interp, t: &Value) -> Result<(NodeId, &'static str), Value> {
    match it.ex(t) {
        Some(Ex::Tokens(n, a)) => Ok((*n, a)),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
/// Una parola buona: non vuota e senza spazi.
fn word(it: &mut Interp, v: &Value) -> Result<Str, Value> {
    let s = it.to_str(v)?;
    if s.units() == 0 {
        return it.dom_error("SyntaxError", "The token provided must not be empty.");
    }
    if s.as_str().contains(|c: char| c.is_ascii_whitespace()) {
        return it.dom_error("InvalidCharacterError", &brief!("The token provided ('{s}') contains HTML space characters, which are not valid in tokens."));
    }
    Ok(s)
}
/// Aggiunge e toglie parole.
fn change(it: &mut Interp, n: NodeId, a: &'static str, add: &[Str], del: &[Str]) -> Res {
    let del: BTreeSet<&str> = del.iter().map(|s| s.as_str()).collect();
    let mut v = it.host.words(n, a);
    v.retain(|w| !del.contains(w));
    if !add.is_empty() {
        let mut seen: BTreeSet<&str> = v.iter().copied().collect();
        v.extend(add.iter().map(|s| s.as_str()).filter(|w| seen.insert(w)));
    }
    if it.host.attr(n, a).is_some() || !v.is_empty() {
        let s = v.join(" ");
        it.set_attr(n, a, Some(&s));
    }
    it.done()
}
pub static TOKENS: &[Def] = &[
    Def("get length", 0, |it, t, _| { let (n, a) = tokens(it, t)?; Ok(it.host.words(n, a).len().into()) }),
    Def("item", 1, |it, t, a| { let (n, k) = tokens(it, t)?; let i = it.to_num(arg(a, 0))?; Ok(it.host.words(n, k).get(i as usize).map_or(Value::Null, |w| (*w).into())) }),
    Def("contains", 1, |it, t, a| { let (n, k) = tokens(it, t)?; let w = it.arg_str(a, 0)?; Ok(it.host.attr(n, k).is_some_and(|v| v.split_ascii_whitespace().any(|x| x == w.as_str())).into()) }),
    Def("add", 0, |it, t, a| { let (n, k) = tokens(it, t)?; let v = a.iter().map(|x| word(it, x)).collect::<Result<Vec<_>, _>>()?; change(it, n, k, &v, &[]) }),
    Def("remove", 0, |it, t, a| { let (n, k) = tokens(it, t)?; let v = a.iter().map(|x| word(it, x)).collect::<Result<Vec<_>, _>>()?; change(it, n, k, &[], &v) }),
    Def("toggle", 1, |it, t, a| {
        let ((n, k), w) = (tokens(it, t)?, word(it, arg(a, 0))?);
        let has = it.host.attr(n, k).is_some_and(|v| v.split_ascii_whitespace().any(|x| x == w.as_str()));
        let want = if arg(a, 1).is_undef() { !has } else { truthy(&a[1]) };
        if want != has {
            change(it, n, k, if want { core::slice::from_ref(&w) } else { &[] }, if want { &[] } else { core::slice::from_ref(&w) })?;
        }
        Ok(want.into())
    }),
    Def("replace", 2, |it, t, a| {
        let ((n, k), old, new) = (tokens(it, t)?, word(it, arg(a, 0))?, word(it, arg(a, 1))?);
        let (v, old, new) = (it.host.words(n, k), old.as_str(), new.as_str());
        if !v.contains(&old) {
            return Ok(false.into());
        }
        // la nuova sta al posto della prima fra le due
        let mut done = false;
        let s = v.iter().map(|w| if *w == old { new } else { w }).filter(|w| *w != new || !core::mem::replace(&mut done, true)).collect::<Vec<_>>().join(" ");
        it.set_attr(n, k, Some(&s));
        it.react()?;
        Ok(true.into())
    }),
    Def("supports", 1, |it, t, a| {
        let (_, k) = tokens(it, t)?;
        let w = it.arg_str(a, 0)?.as_str().to_ascii_lowercase();
        match k {
            "rel" => Ok(matches!(&*w, "stylesheet" | "preload" | "modulepreload" | "icon" | "manifest" | "alternate" | "canonical" | "next" | "prev" | "noopener" | "noreferrer").into()),
            "sandbox" => Ok(w.starts_with("allow-").into()),
            _ => it.fail("TypeError", "Failed to execute 'supports' on 'DOMTokenList': DOMTokenList has no supported tokens."),
        }
    }),
    Def("get value", 0, text_of),
    Def("set value", 1, |it, t, a| { let (n, k) = tokens(it, t)?; let s = it.arg_str(a, 0)?; it.set_attr(n, k, Some(s.as_str())); it.done() }),
    Def("toString", 0, text_of),
];
fn text_of(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (n, k) = tokens(it, t)?;
    Ok(it.host.attr(n, k).unwrap_or("").into())
}

// ── attributes ────────────────────────────────────────────────────────────────────────────────

fn attrs(it: &mut Interp, t: &Value) -> Result<NodeId, Value> {
    match it.ex(t) {
        Some(Ex::Attrs(n)) => Ok(*n),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
fn get_named(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let n = attrs(it, t)?;
    let k = it.arg_str(a, a.len().min(2).max(1) - 1)?;
    Ok(it.attr_node(n, k.as_str()))
}
fn set_named(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let n = attrs(it, t)?;
    let r = it.put_attr(n, arg(a, 0))?;
    it.react()?;
    Ok(r)
}
fn remove_named(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let n = attrs(it, t)?;
    let k = it.arg_str(a, a.len().min(2).max(1) - 1)?;
    let Some(v) = it.host.attr(n, k.as_str()).map(|v| v.to_string()) else { return it.dom_error("NotFoundError", &brief!("No item with name '{k}' was found.")) };
    it.set_attr(n, k.as_str(), None);
    it.react()?;
    Ok(it.new_ex("Attr", Ex::Attr(None, k.as_str().into(), v)).into())
}
pub static ATTRS: &[Def] = &[
    Def("get length", 0, |it, t, _| { let n = attrs(it, t)?; Ok(it.host.doc.element(n).map_or(0, |e| e.attrs.len()).into()) }),
    Def("item", 1, |it, t, a| {
        let n = attrs(it, t)?;
        let i = it.to_num(arg(a, 0))?;
        let k = it.host.doc.element(n).and_then(|e| e.attrs.get(i as usize)).map(|a| a.name.clone());
        Ok(k.map_or(Value::Null, |k| it.attr_node(n, &k)))
    }),
    Def("getNamedItem", 1, get_named),
    Def("getNamedItemNS", 2, get_named),
    Def("setNamedItem", 1, set_named),
    Def("setNamedItemNS", 1, set_named),
    Def("removeNamedItem", 1, remove_named),
    Def("removeNamedItemNS", 2, remove_named),
];
fn attr(it: &mut Interp, t: &Value) -> Result<(Option<NodeId>, String, String), Value> {
    match it.ex(t) {
        Some(Ex::Attr(n, k, v)) => Ok((*n, k.clone(), n.and_then(|n| it.host.attr(n, k)).unwrap_or(v).into())),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
fn attr_name(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    Ok(attr(it, t)?.1.into())
}
fn attr_value(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    Ok(attr(it, t)?.2.into())
}
fn set_attr_value(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let ((n, k, _), v) = (attr(it, t)?, it.arg_str(a, 0)?);
    match (n, t.obj().map(|o| &mut it.heap[o].kind)) {
        (Some(n), _) => it.set_attr(n, &k, Some(v.as_str())),
        (None, Some(Kind::Host(x))) => **x = Ex::Attr(None, k, v.as_str().into()),
        _ => {}
    }
    it.done()
}
pub static ATTR: &[Def] = &[
    Def("get name", 0, attr_name),
    Def("get nodeName", 0, attr_name),
    Def("get localName", 0, |it, t, _| { let k = attr(it, t)?.1; Ok(k.rsplit(':').next().unwrap_or("").into()) }),
    Def("get prefix", 0, |it, t, _| Ok(attr(it, t)?.1.split_once(':').map_or(Value::Null, |p| p.0.into()))),
    Def("get namespaceURI", 0, |it, t, _| Ok(match attr(it, t)?.1.split_once(':') { Some(("xlink", _)) => "http://www.w3.org/1999/xlink".into(), Some(("xml", _)) => "http://www.w3.org/XML/1998/namespace".into(), _ => Value::Null })),
    Def("get value", 0, attr_value),
    Def("get nodeValue", 0, attr_value),
    Def("get textContent", 0, attr_value),
    Def("set value", 1, set_attr_value),
    Def("set nodeValue", 1, set_attr_value),
    Def("set textContent", 1, set_attr_value),
    Def("get ownerElement", 0, |it, t, _| { let n = attr(it, t)?.0; Ok(it.node_val(n)) }),
    Def("get ownerDocument", 0, |it, _, _| Ok(it.wrap(Document::ROOT).into())),
    Def("get specified", 0, |_, _, _| Ok(true.into())),
    Def("get nodeType", 0, |_, _, _| Ok(Value::Int(2))),
];
