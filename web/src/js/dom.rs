//! Il DOM visto da JavaScript: `document`, elementi, eventi, `classList`, `style`, `innerHTML`.
//! Gli elementi sono oggetti `Kind::Host(id)`: le proprietà passano da `host_get`/`host_put`,
//! i metodi stanno sul prototipo comune. Il documento è `Interp::doc`.
use super::{Interp, Kind, Native, Obj, ObjRef, Res, Value};
use crate::css::selector::{parse_selectors, MatchState, Matcher, Selector};
use crate::dom::{Document, Element, Namespace, NodeData, NodeId};
use crate::html::tokenizer::Attribute;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

const STYLE: usize = 1 << 62;
/// Bit dell'oggetto `dataset` di un nodo.
pub(crate) const DATASET: usize = 1 << 61;
/// Identificatore di `window` fra i bersagli degli eventi.
pub const WINDOW: usize = usize::MAX;

pub struct Listener {
    pub node: usize,
    pub ty: String,
    pub f: Value,
    /// Impostato con `el.onclick = …` (se ne tiene uno solo per tipo).
    pub prop: bool,
    pub capture: bool,
    pub once: bool,
}

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}

// ---- serializzazione ----
const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const RAW: &[&str] = &["script", "style"];

fn esc(s: &str, attr: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' if !attr => out.push_str("&lt;"),
            '>' if !attr => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

pub fn serialize(doc: &Document, id: NodeId, out: &mut String) {
    match &doc.nodes[id].data {
        NodeData::Document | NodeData::DocumentFragment => {
            for &c in doc.children(id) {
                serialize(doc, c, out);
            }
        }
        NodeData::Doctype { name, .. } => {
            out.push_str("<!DOCTYPE ");
            out.push_str(name);
            out.push('>');
        }
        NodeData::Text(t) => {
            let raw = doc.parent(id).and_then(|p| doc.element(p)).is_some_and(|e| RAW.contains(&e.name.as_str()));
            if raw {
                out.push_str(t);
            } else {
                esc(t, false, out);
            }
        }
        NodeData::Comment(c) => {
            out.push_str("<!--");
            out.push_str(c);
            out.push_str("-->");
        }
        NodeData::Element(e) => {
            out.push('<');
            out.push_str(&e.name);
            for at in &e.attrs {
                out.push(' ');
                out.push_str(&at.name);
                out.push_str("=\"");
                esc(&at.value, true, out);
                out.push('"');
            }
            out.push('>');
            if e.ns == crate::dom::Namespace::Html && VOID.contains(&e.name.as_str()) {
                return;
            }
            let kids = e.template_contents.unwrap_or(id);
            for &c in doc.children(kids) {
                serialize(doc, c, out);
            }
            out.push_str("</");
            out.push_str(&e.name);
            out.push('>');
        }
    }
}

/// Copia profonda di `id` dentro lo stesso documento (senza clonare tutto il documento).
fn copy_within(doc: &mut Document, id: NodeId) -> NodeId {
    let mut data = doc.nodes[id].data.clone();
    let tpl = if let NodeData::Element(e) = &mut data { e.template_contents.take() } else { None };
    let n = doc.create(data);
    if let Some(t) = tpl {
        let c = copy_within(doc, t);
        if let Some(e) = doc.element_mut(n) {
            e.template_contents = Some(c);
        }
    }
    for c in doc.children(id).to_vec() {
        let k = copy_within(doc, c);
        doc.append(n, k);
    }
    n
}

fn copy_into(src: &Document, id: NodeId, dst: &mut Document) -> NodeId {
    let n = dst.create(src.nodes[id].data.clone());
    if let Some(t) = src.element(id).and_then(|e| e.template_contents) {
        let c = copy_into(src, t, dst);
        if let Some(e) = dst.element_mut(n) {
            e.template_contents = Some(c);
        }
    }
    for &c in src.children(id) {
        let k = copy_into(src, c, dst);
        dst.append(n, k);
    }
    n
}

/// Analizza `html` come contenuto di un elemento `ctx` (§13.4, frammenti): avvolto negli antenati
/// che servono, così `<tr>` dentro `tbody` e `<path>` dentro `svg` restano tali. Restituisce il
/// documento provvisorio e il nodo che contiene il risultato.
fn fragment(html: &str, ctx: Option<&Element>) -> Option<(Document, NodeId)> {
    let (pre, name) = match ctx {
        Some(e) if e.ns == Namespace::Svg && e.name != "foreignObject" => ("<svg>", "svg"),
        Some(e) => match e.name.as_str() {
            "table" => ("<table>", "table"),
            "tbody" | "thead" | "tfoot" => ("<table><tbody>", "tbody"),
            "tr" => ("<table><tbody><tr>", "tr"),
            "colgroup" => ("<table><colgroup>", "colgroup"),
            "select" => ("<select>", "select"),
            "template" => ("<template>", "template"),
            _ => ("<body>", "body"),
        },
        None => ("<body>", "body"),
    };
    let d = crate::html::parse(&format!("{pre}{html}"));
    let at = d.descendants(Document::ROOT).into_iter().find(|&n| d.element(n).is_some_and(|e| e.name == name))?;
    let at = d.element(at).and_then(|e| e.template_contents).unwrap_or(at);
    Some((d, at))
}

fn set_inner_html(doc: &mut Document, id: NodeId, html: &str) {
    let ctx = doc.element(id).cloned();
    let into = ctx.as_ref().and_then(|e| e.template_contents).unwrap_or(id);
    for c in doc.children(into).to_vec() {
        doc.detach(c);
    }
    if ctx.as_ref().is_some_and(|e| matches!(e.name.as_str(), "script" | "style" | "textarea" | "title")) {
        let t = doc.create(NodeData::Text(html.to_string()));
        return doc.append(into, t);
    }
    if let Some((tmp, at)) = fragment(html, ctx.as_ref()) {
        for &c in tmp.children(at) {
            let k = copy_into(&tmp, c, doc);
            doc.append(into, k);
        }
    }
}

// ---- stile in linea ----
fn decls(attr: &str) -> Vec<(String, String)> {
    attr.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).filter(|(k, _)| !k.is_empty()).collect()
}
fn kebab(k: &str) -> String {
    let mut o = String::new();
    for c in k.chars() {
        if c.is_ascii_uppercase() {
            o.push('-');
            o.push(c.to_ascii_lowercase());
        } else {
            o.push(c);
        }
    }
    o
}

// ---- attributi ----
fn attr(doc: &Document, id: NodeId, name: &str) -> Option<String> {
    doc.element(id)?.attr(name).map(|s| s.to_string())
}
fn set_attr(doc: &mut Document, id: NodeId, name: &str, v: &str) {
    if let Some(e) = doc.element_mut(id) {
        match e.attrs.iter_mut().find(|x| x.name == name) {
            Some(x) => x.value = v.to_string(),
            None => e.attrs.push(Attribute { name: name.to_string(), value: v.to_string() }),
        }
    }
}
fn del_attr(doc: &mut Document, id: NodeId, name: &str) {
    if let Some(e) = doc.element_mut(id) {
        e.attrs.retain(|x| x.name != name);
    }
}

const STR_ATTRS: &[(&str, &str)] = &[
    ("id", "id"), ("className", "class"), ("href", "href"), ("src", "src"), ("type", "type"), ("name", "name"), ("value", "value"), ("placeholder", "placeholder"),
    ("title", "title"), ("alt", "alt"), ("action", "action"), ("method", "method"), ("htmlFor", "for"), ("rel", "rel"), ("target", "target"), ("lang", "lang"),
];
const BOOL_ATTRS: &[&str] = &["checked", "disabled", "hidden", "selected", "readonly", "required", "autofocus"];

// ---- involucri ----
pub fn wrap(it: &mut Interp, id: NodeId) -> Value {
    if let Some(o) = it.wrappers.get(&id) {
        return Value::Obj(o.clone());
    }
    let o: ObjRef = Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: it.dom_proto.clone(), kind: Kind::Host(id) }));
    it.wrappers.insert(id, o.clone());
    Value::Obj(o)
}

fn host_style(it: &mut Interp, id: NodeId) -> Value {
    let proto = it.style_proto.clone().unwrap_or_else(|| it.protos.object.clone());
    let o: ObjRef = Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(proto), kind: Kind::Host(id | STYLE) }));
    Value::Obj(o)
}

fn host_dataset(it: &mut Interp, id: NodeId) -> Value {
    let o: ObjRef = Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(it.protos.object.clone()), kind: Kind::Host(id | DATASET) }));
    Value::Obj(o)
}

/// Chiavi di `dataset` (per `Object.keys`, `for…in`).
pub(crate) fn dataset_keys(doc: &Document, id: NodeId) -> Vec<String> {
    let Some(e) = doc.element(id) else { return Vec::new() };
    e.attrs.iter().filter_map(|a| a.name.strip_prefix("data-")).map(|k| {
        let mut o = String::new();
        let mut up = false;
        for c in k.chars() {
            if c == '-' {
                up = true;
            } else if up {
                o.push(c.to_ascii_uppercase());
                up = false;
            } else {
                o.push(c);
            }
        }
        o
    }).collect()
}

fn st_id(it: &mut Interp, this: &Value) -> Result<NodeId, Value> {
    if let Value::Obj(o) = this {
        if let Kind::Host(n) = o.borrow().kind {
            if n & STYLE != 0 && n != WINDOW {
                return Ok(n & !STYLE);
            }
        }
    }
    Err(it.err("TypeError", "Illegal invocation"))
}
fn st_set(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = st_id(it, this)?;
    let (k, v) = (s_arg(it, args, 0)?, match a(args, 1) { Value::Null | Value::Undef => String::new(), v => it.to_str(&v)? });
    let mut ds = attr(&it.doc, id, "style").map(|s| decls(&s)).unwrap_or_default();
    ds.retain(|(x, _)| *x != k);
    if !v.is_empty() {
        ds.push((k, v));
    }
    let s: Vec<String> = ds.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    set_attr(&mut it.doc, id, "style", &s.join("; "));
    Ok(Value::Undef)
}
fn st_get(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = st_id(it, this)?;
    let k = s_arg(it, args, 0)?;
    let v = attr(&it.doc, id, "style").map(|s| decls(&s)).and_then(|d| d.into_iter().find(|(x, _)| *x == k)).map(|(_, v)| v);
    Ok(Value::Str(v.unwrap_or_default().into()))
}
fn st_remove(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let old = st_get(it, this, args)?;
    st_set(it, this, &[a(args, 0), Value::Undef])?;
    Ok(old)
}
fn st_item(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = st_id(it, this)?;
    let i = it.to_num(&a(args, 0)) as usize;
    let v = attr(&it.doc, id, "style").map(|s| decls(&s)).and_then(|d| d.into_iter().nth(i)).map(|(k, _)| k);
    Ok(Value::Str(v.unwrap_or_default().into()))
}

fn wraps(it: &mut Interp, ids: Vec<NodeId>) -> Value {
    let v: Vec<Value> = ids.into_iter().map(|i| wrap(it, i)).collect();
    let r = it.new_array(v);
    if let (Value::Obj(o), Some(p)) = (&r, &it.nodelist_proto) {
        o.borrow_mut().proto = Some(p.clone());
    }
    r
}

fn opt_wrap(it: &mut Interp, id: Option<NodeId>) -> Value {
    id.map_or(Value::Null, |i| wrap(it, i))
}

fn elements_of(doc: &Document, ids: &[NodeId]) -> Vec<NodeId> {
    ids.iter().copied().filter(|&c| doc.element(c).is_some()).collect()
}

fn sibling(doc: &Document, id: NodeId, d: isize, only_el: bool) -> Option<NodeId> {
    let p = doc.parent(id)?;
    let kids = doc.children(p);
    let mut i = kids.iter().position(|&c| c == id)? as isize + d;
    while i >= 0 && (i as usize) < kids.len() {
        let k = kids[i as usize];
        if !only_el || doc.element(k).is_some() {
            return Some(k);
        }
        i += d;
    }
    None
}

fn query_all(it: &Interp, root: NodeId, sel: &str) -> Vec<NodeId> {
    let Some(sels) = parse_selectors(sel) else { return Vec::new() };
    let st = MatchState::default();
    let m = Matcher { doc: &it.doc, state: &st };
    it.doc.descendants(root).into_iter().filter(|&n| n != root && it.doc.element(n).is_some() && sels.iter().any(|s| m.matches(s, n))).collect()
}

fn matches_sel(it: &Interp, id: NodeId, sels: &[Selector]) -> bool {
    let st = MatchState::default();
    let m = Matcher { doc: &it.doc, state: &st };
    sels.iter().any(|s| m.matches(s, id))
}

pub fn host_get(it: &mut Interp, n: usize, key: &str) -> Option<Res> {
    if n & DATASET != 0 && n != WINDOW {
        let id = n & !DATASET;
        let v = attr(&it.doc, id, &format!("data-{}", kebab(key)));
        return v.map(|v| Ok(Value::Str(v.into())));
    }
    if n & STYLE != 0 && n != WINDOW {
        let id = n & !STYLE;
        if matches!(key, "setProperty" | "getPropertyValue" | "removeProperty" | "item") || key.starts_with("@@") || key.starts_with("__") {
            return None;
        }
        if key == "cssText" {
            return Some(Ok(Value::Str(attr(&it.doc, id, "style").unwrap_or_default().into())));
        }
        if key == "length" {
            return Some(Ok(Value::Num(attr(&it.doc, id, "style").map(|s| decls(&s).len()).unwrap_or(0) as f64)));
        }
        let want = if key.starts_with("--") { key.to_string() } else { kebab(key) };
        let v = attr(&it.doc, id, "style").map(|s| decls(&s)).and_then(|d| d.into_iter().find(|(k, _)| *k == want)).map(|(_, v)| v);
        return Some(Ok(Value::Str(v.unwrap_or_default().into())));
    }
    if n == WINDOW {
        return None;
    }
    let id = n;
    let d = &it.doc;
    let node = &d.nodes[id];
    let r = match key {
        "nodeType" => Value::Num(match node.data {
            NodeData::Element(_) => 1.0,
            NodeData::Text(_) => 3.0,
            NodeData::Comment(_) => 8.0,
            NodeData::Document => 9.0,
            _ => 11.0,
        }),
        "tagName" | "nodeName" => match &node.data {
            NodeData::Element(e) if e.ns != Namespace::Html => Value::Str(e.name.as_str().into()),
            NodeData::Element(e) => Value::Str(e.name.to_ascii_uppercase().into()),
            NodeData::Text(_) => Interp::str("#text"),
            NodeData::Document => Interp::str("#document"),
            _ => Interp::str("#node"),
        },
        "textContent" | "innerText" => match &node.data {
            NodeData::Text(t) | NodeData::Comment(t) => Value::Str(t.as_str().into()),
            _ => Value::Str(d.text_content(id).into()),
        },
        "data" | "nodeValue" => match &node.data {
            NodeData::Text(t) | NodeData::Comment(t) => Value::Str(t.as_str().into()),
            _ => Value::Null,
        },
        "innerHTML" => {
            let mut s = String::new();
            for &c in d.children(d.element(id).and_then(|e| e.template_contents).unwrap_or(id)) {
                serialize(d, c, &mut s);
            }
            Value::Str(s.into())
        }
        "outerHTML" => {
            let mut s = String::new();
            serialize(d, id, &mut s);
            Value::Str(s.into())
        }
        "parentNode" | "parentElement" => {
            let p = d.parent(id);
            return Some(Ok(opt_wrap(it, p)));
        }
        "children" => {
            let k = elements_of(d, d.children(id));
            return Some(Ok(wraps(it, k)));
        }
        "childNodes" => {
            let k = d.children(id).to_vec();
            return Some(Ok(wraps(it, k)));
        }
        "firstChild" => {
            let c = d.children(id).first().copied();
            return Some(Ok(opt_wrap(it, c)));
        }
        "lastChild" => {
            let c = d.children(id).last().copied();
            return Some(Ok(opt_wrap(it, c)));
        }
        "firstElementChild" => {
            let c = elements_of(d, d.children(id)).first().copied();
            return Some(Ok(opt_wrap(it, c)));
        }
        "lastElementChild" => {
            let c = elements_of(d, d.children(id)).last().copied();
            return Some(Ok(opt_wrap(it, c)));
        }
        "nextSibling" | "nextElementSibling" | "previousSibling" | "previousElementSibling" => {
            let s = sibling(d, id, if key.starts_with("next") { 1 } else { -1 }, key.ends_with("ElementSibling"));
            return Some(Ok(opt_wrap(it, s)));
        }
        "classList" => {
            let o = it.new_obj();
            let _ = it.put(&o, "__n", Value::Num(id as f64));
            for (k, f) in [("add", cl_add as Native), ("remove", cl_remove), ("toggle", cl_toggle), ("contains", cl_contains), ("replace", cl_replace), ("item", cl_item)] {
                let fv = it.make_fn(f);
                let _ = it.put(&o, k, fv);
            }
            let l = cl_list(it, id);
            let _ = it.put(&o, "length", Value::Num(l.len() as f64));
            let _ = it.put(&o, "value", Value::Str(l.join(" ").into()));
            for (i, c) in l.iter().enumerate() {
                let _ = it.put(&o, &i.to_string(), Value::Str(c.as_str().into()));
            }
            if let Value::Obj(ob) = &o {
                for k in ["__n", "add", "remove", "toggle", "contains", "replace", "item", "length", "value"] {
                    ob.borrow_mut().set_attr(k, super::props::NE);
                }
            }
            if let Some(p) = it.global_prop("%clproto") {
                if let (Value::Obj(ob), Value::Obj(p)) = (&o, p) {
                    ob.borrow_mut().proto = Some(p);
                }
            }
            return Some(Ok(o));
        }
        "style" if d.element(id).is_some() => return Some(Ok(host_style(it, id))),
        "dataset" if d.element(id).is_some() => return Some(Ok(host_dataset(it, id))),
        "content" if d.element(id).is_some_and(|e| e.template_contents.is_some()) => {
            let c = d.element(id).and_then(|e| e.template_contents);
            return Some(Ok(opt_wrap(it, c)));
        }
        "attributes" if d.element(id).is_some() => {
            let at: Vec<(String, String)> = d.element(id).map(|e| e.attrs.iter().map(|a| (a.name.clone(), a.value.clone())).collect()).unwrap_or_default();
            let mut v = Vec::new();
            for (k, x) in at {
                let o = it.new_obj();
                let _ = it.put(&o, "name", Value::Str(k.as_str().into()));
                let _ = it.put(&o, "localName", Value::Str(k.as_str().into()));
                let _ = it.put(&o, "value", Value::Str(x.as_str().into()));
                v.push(o);
            }
            return Some(Ok(it.new_array(v)));
        }
        "localName" if d.element(id).is_some() => Value::Str(d.element(id).map(|e| e.name.clone()).unwrap_or_default().into()),
        "childElementCount" => Value::Num(elements_of(d, d.children(id)).len() as f64),
        "isConnected" => {
            let mut c = id;
            while let Some(p) = d.parent(c) {
                c = p;
            }
            Value::Bool(c == Document::ROOT)
        }
        "body" | "documentElement" | "head" if matches!(node.data, NodeData::Document) => {
            let name = if key == "documentElement" { "html" } else { key };
            let f = d.find_all_in(id, name).first().copied();
            return Some(Ok(opt_wrap(it, f)));
        }
        "title" if id == Document::ROOT => Value::Str(d.title().unwrap_or_default().into()),
        "readyState" if matches!(node.data, NodeData::Document) => Interp::str("complete"),
        "document" if matches!(node.data, NodeData::Document) => return Some(Ok(wrap(it, id))),
        _ => {
            if let Some((_, at)) = STR_ATTRS.iter().find(|(k, _)| *k == key) {
                return Some(Ok(Value::Str(attr(d, id, at).unwrap_or_default().into())));
            }
            if BOOL_ATTRS.contains(&key) {
                return Some(Ok(Value::Bool(d.element(id).is_some_and(|e| e.attr(key).is_some()))));
            }
            if let Some(ty) = key.strip_prefix("on") {
                let f = it.listeners.iter().find(|l| l.node == id && l.prop && l.ty == ty).map(|l| l.f.clone());
                return Some(Ok(f.unwrap_or(Value::Null)));
            }
            return None;
        }
    };
    Some(Ok(r))
}

pub fn host_put(it: &mut Interp, n: usize, key: &str, val: &Value) -> Option<Result<(), Value>> {
    if n & DATASET != 0 && n != WINDOW {
        let id = n & !DATASET;
        let v = match it.to_str(val) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        set_attr(&mut it.doc, id, &format!("data-{}", kebab(key)), &v);
        return Some(Ok(()));
    }
    if n & STYLE != 0 && n != WINDOW {
        let id = n & !STYLE;
        let v = match it.to_str(val) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        if key == "cssText" {
            set_attr(&mut it.doc, id, "style", &v);
            return Some(Ok(()));
        }
        let want = if key.starts_with("--") { key.to_string() } else { kebab(key) };
        let mut ds = attr(&it.doc, id, "style").map(|s| decls(&s)).unwrap_or_default();
        ds.retain(|(k, _)| *k != want);
        if !v.is_empty() {
            ds.push((want, v));
        }
        let s: Vec<String> = ds.iter().map(|(k, v)| format!("{k}: {v}")).collect();
        set_attr(&mut it.doc, id, "style", &s.join("; "));
        return Some(Ok(()));
    }
    let id = n;
    if id == WINDOW {
        return None;
    }
    if let Some(ty) = key.strip_prefix("on") {
        if !ty.is_empty() && (Interp::is_callable(val) || matches!(val, Value::Null)) {
            it.listeners.retain(|l| !(l.node == id && l.prop && l.ty == ty));
            if Interp::is_callable(val) {
                it.listeners.push(Listener { node: id, ty: ty.to_string(), f: val.clone(), prop: true, capture: false, once: false });
            }
            return Some(Ok(()));
        }
    }
    match key {
        "textContent" | "innerText" | "data" | "nodeValue" => {
            let t = match it.to_str(val) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            if let NodeData::Text(x) | NodeData::Comment(x) = &mut it.doc.nodes[id].data {
                *x = t;
            } else {
                for c in it.doc.children(id).to_vec() {
                    it.doc.detach(c);
                }
                if !t.is_empty() {
                    let tn = it.doc.create(NodeData::Text(t));
                    it.doc.append(id, tn);
                }
            }
            Some(Ok(()))
        }
        "innerHTML" => {
            let t = match it.to_str(val) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            set_inner_html(&mut it.doc, id, &t);
            let sc = it.doc.find_all_in(id, "script");
            it.started.extend(sc);
            Some(Ok(()))
        }
        "title" if matches!(it.doc.nodes[id].data, NodeData::Document) => None,
        _ => {
            if let Some((_, at)) = STR_ATTRS.iter().find(|(k, _)| *k == key) {
                let t = match it.to_str(val) {
                    Ok(t) => t,
                    Err(e) => return Some(Err(e)),
                };
                set_attr(&mut it.doc, id, at, &t);
                return Some(Ok(()));
            }
            if BOOL_ATTRS.contains(&key) {
                if Interp::truthy(val) {
                    set_attr(&mut it.doc, id, key, "");
                } else {
                    del_attr(&mut it.doc, id, key);
                }
                return Some(Ok(()));
            }
            None
        }
    }
}

// ---- metodi ----
fn nid(it: &mut Interp, this: &Value) -> Result<NodeId, Value> {
    if let Value::Obj(o) = this {
        if let Kind::Host(n) = o.borrow().kind {
            if n & STYLE == 0 {
                return Ok(n);
            }
        }
        if let Some((_, Value::Num(n))) = o.borrow().props.iter().find(|(k, _)| &**k == "__n") {
            return Ok(*n as usize);
        }
    }
    Err(it.err("TypeError", "Illegal invocation"))
}
fn arg_node(it: &mut Interp, v: &Value) -> Result<NodeId, Value> {
    nid(it, v)
}
fn s_arg(it: &mut Interp, args: &[Value], i: usize) -> Result<String, Value> {
    let v = a(args, i);
    it.to_str(&v)
}

/// Nome d'attributo: minuscolo negli elementi HTML, com'è scritto in SVG (`viewBox`).
fn attr_name(it: &mut Interp, id: NodeId, args: &[Value]) -> Result<String, Value> {
    let k = s_arg(it, args, 0)?;
    Ok(if it.doc.element(id).is_some_and(|e| e.ns != Namespace::Html) { k } else { k.to_ascii_lowercase() })
}
fn m_get_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let k = attr_name(it, id, args)?;
    Ok(attr(&it.doc, id, &k).map_or(Value::Null, |s| Value::Str(s.into())))
}
fn m_set_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let (k, v) = (attr_name(it, id, args)?, s_arg(it, args, 1)?);
    set_attr(&mut it.doc, id, &k, &v);
    Ok(Value::Undef)
}
fn m_remove_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let k = attr_name(it, id, args)?;
    del_attr(&mut it.doc, id, &k);
    Ok(Value::Undef)
}
fn m_has_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let k = attr_name(it, id, args)?;
    Ok(Value::Bool(attr(&it.doc, id, &k).is_some()))
}
fn m_append_child(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (p, c) = (nid(it, this)?, arg_node(it, &a(args, 0))?);
    if it.doc.descendants(c).contains(&p) {
        return Err(it.err("TypeError", "HierarchyRequestError: un nodo non può contenere se stesso"));
    }
    let kids = if matches!(it.doc.nodes[c].data, NodeData::DocumentFragment) { it.doc.children(c).to_vec() } else { alloc::vec![c] };
    if matches!(it.doc.nodes[c].data, NodeData::DocumentFragment) {
        it.doc.reparent_children(c, p);
    } else {
        it.doc.append(p, c);
    }
    inserted(it, &kids);
    Ok(a(args, 0))
}
/// Nodi appena messi nel documento: gli `<script>` che contengono partono (una volta sola).
fn inserted(it: &mut Interp, nodes: &[NodeId]) {
    for &n in nodes {
        if it.doc.element(n).is_none() || !connected(&it.doc, n) {
            continue;
        }
        let scripts: Vec<NodeId> = it.doc.find_all_in(n, "script").into_iter().filter(|s| !it.started.contains(s)).collect();
        for sc in scripts {
            it.started.insert(sc);
            if let Some(h) = it.global_prop("__scriptAdded") {
                let el = wrap(it, sc);
                if let Err(e) = it.call(&h, Value::Undef, alloc::vec![el]) {
                    let m = it.to_str(&e).unwrap_or_default();
                    it.log.push(format!("Uncaught {m}"));
                }
            }
        }
    }
}

fn connected(doc: &Document, mut n: NodeId) -> bool {
    while let Some(p) = doc.parent(n) {
        n = p;
    }
    n == Document::ROOT
}

/// `__exec(codice, elemento, indirizzo)`: esegue uno script aggiunto dalla pagina nell'ambito globale.
fn n_exec(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let code = s_arg(it, args, 0)?;
    let at = match a(args, 2) {
        Value::Str(s) => s.to_string(),
        _ => "script dinamico".into(),
    };
    let g = Value::Obj(it.gobj.clone().ok_or(Value::Undef)?);
    let old = it.get(&g, "__cs")?;
    it.put(&g, "__cs", a(args, 1))?;
    if let Err(e) = it.run_script(&code) {
        it.log.push(format!("Uncaught {e} ({at})"));
    }
    it.put(&g, "__cs", old)?;
    Ok(Value::Undef)
}

fn m_remove_child(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (p, c) = (nid(it, this)?, arg_node(it, &a(args, 0))?);
    if it.doc.parent(c) != Some(p) {
        return Err(it.err("TypeError", "NotFoundError: il nodo non è un figlio"));
    }
    it.doc.detach(c);
    Ok(a(args, 0))
}
fn m_insert_before(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (p, c) = (nid(it, this)?, arg_node(it, &a(args, 0))?);
    let kids = if matches!(it.doc.nodes[c].data, NodeData::DocumentFragment) { it.doc.children(c).to_vec() } else { alloc::vec![c] };
    match a(args, 1) {
        Value::Null | Value::Undef => {
            for &k in &kids {
                it.doc.append(p, k);
            }
        }
        b => {
            let b = arg_node(it, &b)?;
            for &k in &kids {
                it.doc.insert_before(p, k, b);
            }
        }
    }
    inserted(it, &kids);
    Ok(a(args, 0))
}
fn m_remove(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let id = nid(it, this)?;
    it.doc.detach(id);
    Ok(Value::Undef)
}
fn m_query(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, s) = (nid(it, this)?, s_arg(it, args, 0)?);
    let r = query_all(it, id, &s).first().copied();
    Ok(opt_wrap(it, r))
}
fn m_query_all(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, s) = (nid(it, this)?, s_arg(it, args, 0)?);
    let r = query_all(it, id, &s);
    Ok(wraps(it, r))
}
fn m_by_id(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (at, s) = (nid(it, this).unwrap_or(Document::ROOT), s_arg(it, args, 0)?);
    let r = it.doc.descendants(at).into_iter().find(|&n| it.doc.element(n).and_then(|e| e.id()) == Some(s.as_str()));
    Ok(opt_wrap(it, r))
}
fn m_by_tag(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, s) = (nid(it, this)?, s_arg(it, args, 0)?.to_ascii_lowercase());
    let r: Vec<NodeId> = it.doc.descendants(id).into_iter().filter(|&n| n != id && it.doc.element(n).is_some_and(|e| s == "*" || e.name == s)).collect();
    Ok(wraps(it, r))
}
fn m_by_class(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, s) = (nid(it, this)?, s_arg(it, args, 0)?);
    let r: Vec<NodeId> = it.doc.descendants(id).into_iter().filter(|&n| n != id && it.doc.element(n).is_some_and(|e| s.split_whitespace().all(|c| e.has_class(c)))).collect();
    Ok(wraps(it, r))
}
fn m_matches(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, s) = (nid(it, this)?, s_arg(it, args, 0)?);
    Ok(Value::Bool(parse_selectors(&s).is_some_and(|sels| matches_sel(it, id, &sels))))
}
fn m_closest(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, s) = (nid(it, this)?, s_arg(it, args, 0)?);
    let Some(sels) = parse_selectors(&s) else { return Ok(Value::Null) };
    let mut cur = Some(id);
    while let Some(c) = cur {
        if it.doc.element(c).is_some() && matches_sel(it, c, &sels) {
            return Ok(wrap(it, c));
        }
        cur = it.doc.parent(c);
    }
    Ok(Value::Null)
}
fn create_element(it: &mut Interp, name: String, ns: Namespace) -> Res {
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')) || name.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
        return Err(it.err("TypeError", "InvalidCharacterError: nome di elemento non valido"));
    }
    let tpl = (ns == Namespace::Html && name == "template").then(|| it.doc.create(NodeData::DocumentFragment));
    let id = it.doc.create(NodeData::Element(Element { name, ns, attrs: Vec::new(), template_contents: tpl }));
    Ok(wrap(it, id))
}
fn m_create_element(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let name = s_arg(it, args, 0)?.to_ascii_lowercase();
    create_element(it, name, Namespace::Html)
}
/// `createElementNS(ns, nome)`: SVG e MathML tengono le maiuscole (`linearGradient`), il resto è HTML.
fn m_create_ns(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let name = s_arg(it, args, 1)?;
    let name = name.rsplit(':').next().unwrap_or("").to_string();
    match &a(args, 0) {
        Value::Str(s) if s.ends_with("/svg") => create_element(it, name, Namespace::Svg),
        Value::Str(s) if s.ends_with("/MathML") => create_element(it, name, Namespace::MathMl),
        _ => create_element(it, name.to_ascii_lowercase(), Namespace::Html),
    }
}
/// `__newdoc(html)`: documento staccato (`DOMParser`, `implementation.createHTMLDocument`); i suoi
/// script non partono mai.
fn n_newdoc(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let tmp = crate::html::parse(&s_arg(it, args, 0)?);
    let root = it.doc.create(NodeData::Document);
    for &c in tmp.children(Document::ROOT) {
        let k = copy_into(&tmp, c, &mut it.doc);
        it.doc.append(root, k);
    }
    let sc = it.doc.find_all_in(root, "script");
    it.started.extend(sc);
    Ok(wrap(it, root))
}
fn m_create_text(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let t = s_arg(it, args, 0)?;
    let id = it.doc.create(NodeData::Text(t));
    Ok(wrap(it, id))
}
fn m_clone(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let deep = Interp::truthy(&a(args, 0));
    let n = if deep {
        copy_within(&mut it.doc, id)
    } else {
        let d = it.doc.nodes[id].data.clone();
        it.doc.create(d)
    };
    Ok(wrap(it, n))
}
fn m_contains(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, o) = (nid(it, this)?, arg_node(it, &a(args, 0))?);
    Ok(Value::Bool(it.doc.descendants(id).contains(&o)))
}
fn m_create_fragment(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    let id = it.doc.create(NodeData::DocumentFragment);
    Ok(wrap(it, id))
}
fn m_create_comment(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let t = s_arg(it, args, 0)?;
    let id = it.doc.create(NodeData::Comment(t));
    Ok(wrap(it, id))
}
fn m_attr_names(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let id = nid(it, this)?;
    let v: Vec<Value> = it.doc.element(id).map(|e| e.attrs.iter().map(|a| Value::Str(a.name.as_str().into())).collect()).unwrap_or_default();
    Ok(it.new_array(v))
}
/// `insertAdjacentHTML(pos, html)`: analizza il frammento e lo mette nel posto chiesto.
fn m_adjacent_html(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let (pos, html) = (s_arg(it, args, 0)?.to_ascii_lowercase(), s_arg(it, args, 1)?);
    let tmp = it.doc.create(NodeData::DocumentFragment);
    set_inner_html(&mut it.doc, tmp, &html);
    let sc = it.doc.find_all_in(tmp, "script");
    it.started.extend(sc);
    let kids = it.doc.children(tmp).to_vec();
    match pos.as_str() {
        "beforebegin" | "afterend" => {
            let Some(p) = it.doc.parent(id) else { return Ok(Value::Undef) };
            let before = if pos == "beforebegin" { Some(id) } else { sibling(&it.doc, id, 1, false) };
            for k in kids {
                match before {
                    Some(b) => it.doc.insert_before(p, k, b),
                    None => it.doc.append(p, k),
                }
            }
        }
        "afterbegin" => {
            let first = it.doc.children(id).first().copied();
            for k in kids {
                match first {
                    Some(b) => it.doc.insert_before(id, k, b),
                    None => it.doc.append(id, k),
                }
            }
        }
        _ => {
            for k in kids {
                it.doc.append(id, k);
            }
        }
    }
    Ok(Value::Undef)
}
/// `__url(input, base)`: parti di un URL WHATWG (href, protocol, username, password, hostname,
/// port, pathname, search, hash, origin) o `null` se non è valido.
fn n_url(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let input = s_arg(it, args, 0)?;
    let base = match a(args, 1) {
        Value::Undef | Value::Null => None,
        b => {
            let b = it.to_str(&b)?;
            match crate::url::Url::parse(&b) {
                Ok(u) => Some(u),
                Err(_) => return Ok(Value::Null),
            }
        }
    };
    let Ok(u) = crate::url::Url::parse_with_base(&input, base.as_ref()) else { return Ok(Value::Null) };
    let port = u.port().map(|p| p.to_string()).unwrap_or_default();
    let q = u.query().filter(|q| !q.is_empty()).map(|q| format!("?{q}")).unwrap_or_default();
    let h = u.fragment().filter(|q| !q.is_empty()).map(|q| format!("#{q}")).unwrap_or_default();
    let origin = if u.is_special() && u.scheme() != "file" { u.origin() } else { "null".to_string() };
    let parts = [u.as_string(), format!("{}:", u.scheme()), u.username().to_string(), u.password().to_string(), u.host_str(), port, u.path(), q, h, origin];
    let v: Vec<Value> = parts.iter().map(|p| Value::Str(p.as_str().into())).collect();
    Ok(it.new_array(v))
}
fn n_href(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    let u = if !it.url.is_empty() { it.url.clone() } else if !it.origin.is_empty() { format!("{}/", it.origin) } else { "about:blank".to_string() };
    Ok(Value::Str(u.into()))
}
/// `__mq(query)`: la media query vale per la finestra della pagina?
fn n_mq(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let q = s_arg(it, args, 0)?;
    let rules = crate::css::syntax::parse_stylesheet(&format!("@media {q} {{}}"));
    let vp = crate::css::cascade::Viewport { width: it.viewport.0, height: it.viewport.1 };
    Ok(Value::Bool(match rules.first() {
        Some(crate::css::syntax::Rule::At { prelude, .. }) => crate::css::cascade::media_matches(prelude, vp),
        _ => false,
    }))
}
fn n_vp(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    let v = alloc::vec![Value::Num(it.viewport.0 as f64), Value::Num(it.viewport.1 as f64)];
    Ok(it.new_array(v))
}
fn m_noop(_: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    Ok(Value::Undef)
}

fn cl_list(it: &Interp, id: NodeId) -> Vec<String> {
    attr(&it.doc, id, "class").map(|s| s.split_whitespace().map(|x| x.to_string()).collect()).unwrap_or_default()
}
fn cl_store(it: &mut Interp, id: NodeId, v: Vec<String>) {
    set_attr(&mut it.doc, id, "class", &v.join(" "));
}
fn cl_add(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let mut l = cl_list(it, id);
    for x in args {
        let c = it.to_str(x)?;
        if !l.contains(&c) {
            l.push(c);
        }
    }
    cl_store(it, id, l);
    Ok(Value::Undef)
}
fn cl_remove(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let mut l = cl_list(it, id);
    for x in args {
        let c = it.to_str(x)?;
        l.retain(|y| *y != c);
    }
    cl_store(it, id, l);
    Ok(Value::Undef)
}
fn cl_replace(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let (x, y) = (s_arg(it, args, 0)?, s_arg(it, args, 1)?);
    let mut l = cl_list(it, id);
    let Some(i) = l.iter().position(|c| *c == x) else { return Ok(Value::Bool(false)) };
    l[i] = y;
    let mut seen = Vec::new();
    l.retain(|c| if seen.contains(c) { false } else { seen.push(c.clone()); true });
    cl_store(it, id, l);
    Ok(Value::Bool(true))
}
fn cl_item(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let i = it.to_num(&a(args, 0)) as usize;
    Ok(cl_list(it, id).get(i).map_or(Value::Null, |c| Value::Str(c.as_str().into())))
}
fn cl_contains(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let c = s_arg(it, args, 0)?;
    Ok(Value::Bool(cl_list(it, id).contains(&c)))
}
fn cl_toggle(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let c = s_arg(it, args, 0)?;
    let mut l = cl_list(it, id);
    let has = l.contains(&c);
    let want = if args.len() > 1 { Interp::truthy(&a(args, 1)) } else { !has };
    if want && !has {
        l.push(c);
    } else if !want {
        l.retain(|y| *y != c);
    }
    cl_store(it, id, l);
    Ok(Value::Bool(want))
}

// ---- eventi ----
fn target_id(it: &mut Interp, this: &Value) -> Result<usize, Value> {
    if let Value::Obj(o) = this {
        if matches!(o.borrow().kind, Kind::Plain) && it.get(this, "__window").is_ok_and(|v| matches!(v, Value::Bool(true))) {
            return Ok(WINDOW);
        }
    }
    nid(it, this)
}
/// Terzo argomento di `addEventListener`: `true` o `{capture, once, signal}`.
fn m_add_listener(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = target_id(it, this)?;
    let (ty, f, o) = (s_arg(it, args, 0)?, a(args, 1), a(args, 2));
    let (mut capture, mut once) = (matches!(o, Value::Bool(true)), false);
    if let Value::Obj(_) = &o {
        let (c, n, sig) = (it.get(&o, "capture")?, it.get(&o, "once")?, it.get(&o, "signal")?);
        (capture, once) = (Interp::truthy(&c), Interp::truthy(&n));
        if let Value::Obj(_) = &sig {
            if Interp::truthy(&it.get(&sig, "aborted")?) {
                return Ok(Value::Undef);
            }
            if let Some(h) = it.global_prop("__offOnAbort") {
                it.call(&h, Value::Undef, alloc::vec![sig, this.clone(), a(args, 0), f.clone(), Value::Bool(capture)])?;
            }
        }
    }
    if matches!(f, Value::Obj(_)) && !it.listeners.iter().any(|l| l.node == id && l.ty == ty && !l.prop && l.capture == capture && Interp::strict_eq(&l.f, &f)) {
        it.listeners.push(Listener { node: id, ty, f, prop: false, capture, once });
    }
    Ok(Value::Undef)
}
fn m_remove_listener(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = target_id(it, this)?;
    let (ty, f, o) = (s_arg(it, args, 0)?, a(args, 1), a(args, 2));
    let capture = match &o {
        Value::Obj(_) => Interp::truthy(&it.get(&o, "capture")?),
        o => Interp::truthy(o),
    };
    it.listeners.retain(|l| !(l.node == id && l.ty == ty && !l.prop && l.capture == capture && Interp::strict_eq(&l.f, &f)));
    Ok(Value::Undef)
}
fn ev_prevent(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    it.put(this, "defaultPrevented", Value::Bool(true))?;
    Ok(Value::Undef)
}
fn ev_stop(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    it.put(this, "__stop", Value::Bool(true))?;
    Ok(Value::Undef)
}
/// `stopImmediatePropagation`: `__stop` numerico, ferma anche gli ascoltatori dello stesso nodo.
fn ev_stop_now(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    it.put(this, "__stop", Value::Num(1.0))?;
    Ok(Value::Undef)
}
fn m_dispatch(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = target_id(it, this)?;
    let ev = a(args, 0);
    let ty = it.get(&ev, "type")?;
    let ty = it.to_str(&ty)?;
    Ok(Value::Bool(dispatch(it, id, &ty, Some(ev))))
}
fn m_click(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let id = nid(it, this)?;
    dispatch(it, id, "click", None);
    Ok(Value::Undef)
}

/// Manda un evento: discesa (ascoltatori `capture`) da `window` al bersaglio, poi risalita.
/// Restituisce `false` se un ascoltatore ha chiamato `preventDefault`.
pub fn dispatch(it: &mut Interp, target: usize, ty: &str, ev: Option<Value>) -> bool {
    let ev = match ev {
        Some(e) => e,
        None => {
            // evento del browser: `__mkev` sceglie la classe (MouseEvent, KeyboardEvent, …)
            let made = it.global_prop("__mkev").and_then(|f| it.call(&f, Value::Undef, alloc::vec![Interp::str(ty)]).ok());
            made.unwrap_or_else(|| it.new_obj())
        }
    };
    let bubbles = !matches!(it.get(&ev, "bubbles"), Ok(Value::Bool(false)));
    let window = |it: &mut Interp| it.global.get("window").unwrap_or(Value::Undef);
    let tv = if target == WINDOW { window(it) } else { wrap(it, target) };
    for (k, v) in [("type", Interp::str(ty)), ("target", tv), ("bubbles", Value::Bool(bubbles)), ("defaultPrevented", Value::Bool(false)), ("__stop", Value::Undef)] {
        let _ = it.put(&ev, k, v);
    }
    if !Interp::is_callable(&it.get(&ev, "preventDefault").unwrap_or(Value::Undef)) {
        for (k, f) in [("preventDefault", ev_prevent as Native), ("stopPropagation", ev_stop), ("stopImmediatePropagation", ev_stop_now)] {
            let fv = it.make_fn(f);
            let _ = it.put(&ev, k, fv);
        }
    }
    let mut path = alloc::vec![target];
    let mut cur = if target == WINDOW { None } else { it.doc.parent(target) };
    while let Some(c) = cur {
        path.push(c);
        cur = it.doc.parent(c);
    }
    if target != WINDOW && ty != "load" && path.last() == Some(&Document::ROOT) {
        path.push(WINDOW);
    }
    let up = if bubbles { path.len() } else { 1 };
    // (nodo, fase): cattura dall'alto, bersaglio, risalita
    let steps: Vec<(usize, u8)> = path[1..].iter().rev().map(|&n| (n, 1)).chain(path[..up].iter().enumerate().map(|(i, &n)| (n, if i == 0 { 2 } else { 3 }))).collect();
    for (node, phase) in steps {
        inline_handler(it, node, ty);
        let mut fs: Vec<(Value, bool, bool)> = it.listeners.iter().filter(|l| l.node == node && l.ty == ty && (phase == 2 || l.capture == (phase == 1))).map(|l| (l.f.clone(), l.once, l.capture)).collect();
        if fs.is_empty() {
            continue;
        }
        fs.sort_by_key(|f| !f.2);
        let cv = if node == WINDOW { window(it) } else { wrap(it, node) };
        let _ = it.put(&ev, "currentTarget", cv.clone());
        let _ = it.put(&ev, "eventPhase", Value::Num(phase as f64));
        for (f, once, capture) in fs {
            if once {
                it.listeners.retain(|l| !(l.node == node && l.ty == ty && l.once && l.capture == capture && Interp::strict_eq(&l.f, &f)));
            }
            let (f, this) = if Interp::is_callable(&f) { (f, cv.clone()) } else { (it.get(&f, "handleEvent").unwrap_or(Value::Undef), f) };
            match it.call(&f, this, alloc::vec![ev.clone()]) {
                // `return false` in un `onclick` vale preventDefault
                Ok(Value::Bool(false)) if it.listeners.iter().any(|l| l.node == node && l.ty == ty && l.prop && Interp::strict_eq(&l.f, &f)) => {
                    let _ = it.put(&ev, "defaultPrevented", Value::Bool(true));
                }
                Ok(_) => {}
                Err(e) => {
                    let m = it.to_str(&e).unwrap_or_default();
                    it.log.push(format!("Uncaught {m}"));
                }
            }
            if matches!(it.get(&ev, "__stop"), Ok(Value::Num(_))) {
                break;
            }
        }
        if Interp::truthy(&it.get(&ev, "__stop").unwrap_or(Value::Undef)) {
            break;
        }
    }
    let _ = it.put(&ev, "currentTarget", Value::Null);
    !matches!(it.get(&ev, "defaultPrevented"), Ok(Value::Bool(true)))
}

/// Gestore scritto nell'HTML (`onclick="…"`; per la finestra quello di `<body>`): si compila la
/// prima volta che l'evento arriva e resta tra gli ascoltatori come `el.onclick`.
fn inline_handler(it: &mut Interp, node: usize, ty: &str) {
    let at = if node == WINDOW { it.doc.find("body") } else { Some(node) };
    let Some(code) = at.and_then(|n| attr(&it.doc, n, &format!("on{ty}"))) else { return };
    if it.listeners.iter().any(|l| l.node == node && l.ty == ty && l.prop) {
        return;
    }
    if let Ok(f) = it.eval_in(&format!("(function(event){{{code}\n}})"), &it.global.clone()) {
        it.listeners.push(Listener { node, ty: ty.to_string(), f, prop: true, capture: false, once: false });
    }
}

/// Prepara `document`, `window` e il prototipo degli elementi.
pub fn install(it: &mut Interp) {
    let proto = it.new_obj();
    let Value::Obj(po) = &proto else { return };
    it.dom_proto = Some(po.clone());
    let methods: [(&str, Native); 31] = [
        ("getAttribute", m_get_attr), ("setAttribute", m_set_attr), ("removeAttribute", m_remove_attr), ("hasAttribute", m_has_attr),
        ("appendChild", m_append_child), ("removeChild", m_remove_child), ("insertBefore", m_insert_before), ("remove", m_remove),
        ("querySelector", m_query), ("querySelectorAll", m_query_all), ("getElementById", m_by_id), ("getElementsByTagName", m_by_tag),
        ("getElementsByClassName", m_by_class), ("matches", m_matches), ("closest", m_closest), ("createElement", m_create_element), ("createElementNS", m_create_ns),
        ("createTextNode", m_create_text), ("cloneNode", m_clone), ("contains", m_contains), ("addEventListener", m_add_listener),
        ("removeEventListener", m_remove_listener), ("dispatchEvent", m_dispatch), ("click", m_click), ("focus", m_noop), ("blur", m_noop),
        ("scrollIntoView", m_noop), ("createDocumentFragment", m_create_fragment), ("createComment", m_create_comment),
        ("getAttributeNames", m_attr_names), ("insertAdjacentHTML", m_adjacent_html),
    ];
    for (k, f) in methods {
        let fv = it.make_fn(f);
        let _ = it.put(&proto, k, fv);
    }
    let sp = it.new_obj();
    for (k, f) in [("setProperty", st_set as Native), ("getPropertyValue", st_get), ("removeProperty", st_remove), ("item", st_item)] {
        let fv = it.make_fn(f);
        let _ = it.put(&sp, k, fv);
    }
    if let Value::Obj(o) = &sp {
        it.style_proto = Some(o.clone());
    }
    let doc = wrap(it, Document::ROOT);
    it.global.declare("document", doc.clone(), true);
    // `window` è l'oggetto globale stesso.
    let w = it.global.get("globalThis").unwrap_or_else(|| it.new_obj());
    let _ = it.put(&w, "__window", Value::Bool(true));
    if let Value::Obj(o) = &w {
        o.borrow_mut().set_attr("__window", super::props::NE);
    }
    for (k, f) in [("addEventListener", m_add_listener as Native), ("removeEventListener", m_remove_listener), ("dispatchEvent", m_dispatch)] {
        let fv = it.make_fn(f);
        let _ = it.put(&w, k, fv);
    }
    let _ = it.put(&w, "window", w.clone());
    it.global.declare("window", w.clone(), true);
    it.global.declare("self", w, true);
    if it.global.get("navigator").is_none() {
        let nav = it.new_obj();
        it.global.declare("navigator", nav, true);
    }
    for (k, f) in [("__url", n_url as Native), ("__href", n_href), ("__mq", n_mq), ("__vp", n_vp), ("__exec", n_exec), ("__newdoc", n_newdoc)] {
        let fv = it.make_fn(f);
        it.global.declare(k, fv, true);
    }
    if let Ok(p) = super::parse::parse_program(include_str!("dom_prelude.js")) {
        let g = it.global.clone();
        let (steps, max) = (it.steps, it.max_steps);
        it.max_steps = u64::MAX;
        for s in &p {
            if let Err(e) = it.exec_top(s, &g) {
                let m = it.to_str(&e).unwrap_or_default();
                it.log.push(format!("dom_prelude: {m}"));
            }
        }
        it.steps = steps;
        it.max_steps = max;
    }
    if let Some(Value::Obj(p)) = it.global_prop("%nlproto") {
        it.nodelist_proto = Some(p);
    }
}

/// Esegue gli `<script>` della pagina in ordine, poi `DOMContentLoaded`, `load` e i timer.
/// `fetch(url)` serve gli script esterni (None = non caricabile o bloccato).
/// Restituisce il documento modificato, lo strumento ancora vivo e l'uscita di `console`.
pub fn run_scripts(doc: Document, fetch: &mut dyn FnMut(&str) -> Option<String>) -> Interp {
    run_scripts_at(doc, "", fetch)
}

/// Pagina viva senza script (moduli e pulsanti): solo `document` e `window`, nessun codice eseguito.
pub fn live(doc: Document, origin: &str) -> Interp {
    let mut it = Interp::new();
    it.doc = doc;
    it.origin = origin.into();
    install(&mut it);
    super::webauthn::install(&mut it);
    super::fetch::install(&mut it);
    it
}

/// Come `run_scripts`, per una pagina di questa origine (abilita `navigator.credentials` su https).
pub fn run_scripts_at(doc: Document, origin: &str, fetch: &mut dyn FnMut(&str) -> Option<String>) -> Interp {
    let mut it = live(doc, origin);
    run_in(&mut it, fetch);
    it
}

fn src_load(it: &Interp, s: NodeId) -> bool {
    it.doc.element(s).is_some_and(|e| e.attr("src").is_some()) && it.listeners.iter().any(|l| l.node == s && l.ty == "load")
}

/// Esegue gli script del documento di `it` (pagina preparata con `live`), poi `DOMContentLoaded`,
/// `load` e i timer.
pub fn run_in(it: &mut Interp, fetch: &mut dyn FnMut(&str) -> Option<String>) {
    let all: Vec<NodeId> = it.doc.find_all("script");
    // prima quelli normali (e `async`), poi i `defer` con `src`, come a fine analisi
    let deferred = |it: &Interp, s: NodeId| it.doc.element(s).is_some_and(|e| e.attr("defer").is_some() && e.attr("src").is_some() && e.attr("async").is_none());
    let mut scripts: Vec<NodeId> = all.iter().copied().filter(|&s| !deferred(it, s)).collect();
    scripts.extend(all.iter().copied().filter(|&s| deferred(it, s)));
    for s in scripts {
        if !it.started.insert(s) || !connected(&it.doc, s) {
            continue;
        }
        let (src, ty) = match it.doc.element(s) {
            // `nomodule`: i browser con i moduli lo saltano (sono polyfill per i vecchi)
            Some(e) if e.attr("nomodule").is_some() => continue,
            Some(e) => (e.attr("src").map(|x| x.to_string()), e.attr("type").unwrap_or("").to_ascii_lowercase()),
            None => continue,
        };
        if !(ty.is_empty() || ty == "text/javascript" || ty == "application/javascript") {
            continue;
        }
        let cur = wrap(it, s);
        let _ = it.put(&Value::Obj(it.gobj.clone().unwrap()), "__cs", cur);
        let at = src.clone().unwrap_or_else(|| format!("script #{s}"));
        let code = match src {
            Some(u) => match fetch(&u) {
                Some(c) => c,
                None => continue,
            },
            None => it.doc.text_content(s),
        };
        if let Err(e) = it.eval_source(&code) {
            it.log.push(format!("Uncaught {e} ({at})"));
        }
        if src_load(it, s) {
            let ev = it.new_obj();
            let _ = it.put(&ev, "bubbles", Value::Bool(false));
            dispatch(it, s, "load", Some(ev));
        }
    }
    if let Some(g) = it.gobj.clone() {
        let _ = it.put(&Value::Obj(g), "__cs", Value::Null);
    }
    dispatch(it, Document::ROOT, "DOMContentLoaded", None);
    dispatch(it, WINDOW, "load", None);
    if let Err(e) = it.run_timers(200) {
        let m = it.to_str(&e).unwrap_or_default();
        it.log.push(format!("Uncaught {m}"));
    }
}
