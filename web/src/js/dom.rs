//! Il DOM visto da JavaScript: `document`, elementi, eventi, `classList`, `style`, `innerHTML`.
//! Gli elementi sono oggetti `Kind::Host(id)`: le proprietà passano da `host_get`/`host_put`,
//! i metodi stanno sul prototipo comune. Il documento è `Interp::doc`.
use super::{Interp, Kind, Native, Obj, ObjRef, Res, Value};
use crate::css::selector::{parse_selectors, MatchState, Matcher, Selector};
use crate::dom::{Document, Element, NodeData, NodeId};
use crate::html::tokenizer::Attribute;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

const STYLE: usize = 1 << 62;
/// Identificatore di `window` fra i bersagli degli eventi.
pub const WINDOW: usize = usize::MAX;

pub struct Listener {
    pub node: usize,
    pub ty: String,
    pub f: Value,
    /// Impostato con `el.onclick = …` (se ne tiene uno solo per tipo).
    pub prop: bool,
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

fn copy_into(src: &Document, id: NodeId, dst: &mut Document) -> NodeId {
    let n = dst.create(src.nodes[id].data.clone());
    for &c in src.children(id) {
        let k = copy_into(src, c, dst);
        dst.append(n, k);
    }
    n
}

fn set_inner_html(doc: &mut Document, id: NodeId, html: &str) {
    let tmp = crate::html::parse(&format!("<body>{html}"));
    let body = tmp.find("body");
    for c in doc.children(id).to_vec() {
        doc.detach(c);
    }
    if let Some(b) = body {
        for &c in tmp.children(b) {
            let k = copy_into(&tmp, c, doc);
            doc.append(id, k);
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
    if let Some((_, o)) = it.wrappers.iter().find(|(n, _)| *n == id) {
        return Value::Obj(o.clone());
    }
    let o: ObjRef = Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: it.dom_proto.clone(), kind: Kind::Host(id) }));
    it.wrappers.push((id, o.clone()));
    Value::Obj(o)
}

fn host_style(it: &mut Interp, id: NodeId) -> Value {
    let o: ObjRef = Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(it.protos.object.clone()), kind: Kind::Host(id | STYLE) }));
    Value::Obj(o)
}

fn wraps(it: &mut Interp, ids: Vec<NodeId>) -> Value {
    let v: Vec<Value> = ids.into_iter().map(|i| wrap(it, i)).collect();
    it.new_array(v)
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
    if n & STYLE != 0 {
        let id = n & !STYLE;
        let want = kebab(key);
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
            for &c in d.children(id) {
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
            for (k, f) in [("add", cl_add as Native), ("remove", cl_remove), ("toggle", cl_toggle), ("contains", cl_contains)] {
                let fv = it.make_fn(f);
                let _ = it.put(&o, k, fv);
            }
            return Some(Ok(o));
        }
        "style" if d.element(id).is_some() => return Some(Ok(host_style(it, id))),
        "body" | "documentElement" | "head" if matches!(node.data, NodeData::Document) => {
            let name = if key == "documentElement" { "html" } else { key };
            let f = d.find(name);
            return Some(Ok(opt_wrap(it, f)));
        }
        "title" if matches!(node.data, NodeData::Document) => Value::Str(d.title().unwrap_or_default().into()),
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
    if n & STYLE != 0 {
        let id = n & !STYLE;
        let v = match it.to_str(val) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let want = kebab(key);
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
                it.listeners.push(Listener { node: id, ty: ty.to_string(), f: val.clone(), prop: true });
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

fn m_get_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let k = s_arg(it, args, 0)?.to_ascii_lowercase();
    Ok(attr(&it.doc, id, &k).map_or(Value::Null, |s| Value::Str(s.into())))
}
fn m_set_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let (k, v) = (s_arg(it, args, 0)?.to_ascii_lowercase(), s_arg(it, args, 1)?);
    set_attr(&mut it.doc, id, &k, &v);
    Ok(Value::Undef)
}
fn m_remove_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let k = s_arg(it, args, 0)?.to_ascii_lowercase();
    del_attr(&mut it.doc, id, &k);
    Ok(Value::Undef)
}
fn m_has_attr(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let k = s_arg(it, args, 0)?.to_ascii_lowercase();
    Ok(Value::Bool(attr(&it.doc, id, &k).is_some()))
}
fn m_append_child(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (p, c) = (nid(it, this)?, arg_node(it, &a(args, 0))?);
    if it.doc.descendants(c).contains(&p) {
        return Err(it.err("TypeError", "HierarchyRequestError: un nodo non può contenere se stesso"));
    }
    it.doc.append(p, c);
    Ok(a(args, 0))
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
    match a(args, 1) {
        Value::Null | Value::Undef => it.doc.append(p, c),
        b => {
            let b = arg_node(it, &b)?;
            it.doc.insert_before(p, c, b);
        }
    }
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
fn m_by_id(it: &mut Interp, _this: &Value, args: &[Value]) -> Res {
    let s = s_arg(it, args, 0)?;
    let r = it.doc.get_element_by_id(&s);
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
fn m_create_element(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let name = s_arg(it, args, 0)?.to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(it.err("TypeError", "InvalidCharacterError: nome di elemento non valido"));
    }
    let id = it.doc.create(NodeData::Element(Element { name, ns: crate::dom::Namespace::Html, attrs: Vec::new(), template_contents: None }));
    Ok(wrap(it, id))
}
fn m_create_text(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let t = s_arg(it, args, 0)?;
    let id = it.doc.create(NodeData::Text(t));
    Ok(wrap(it, id))
}
fn m_clone(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = nid(it, this)?;
    let deep = Interp::truthy(&a(args, 0));
    let src = it.doc.clone();
    let n = if deep {
        copy_into(&src, id, &mut it.doc)
    } else {
        it.doc.create(src.nodes[id].data.clone())
    };
    Ok(wrap(it, n))
}
fn m_contains(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let (id, o) = (nid(it, this)?, arg_node(it, &a(args, 0))?);
    Ok(Value::Bool(it.doc.descendants(id).contains(&o)))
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
fn m_add_listener(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = target_id(it, this)?;
    let (ty, f) = (s_arg(it, args, 0)?, a(args, 1));
    if Interp::is_callable(&f) && !it.listeners.iter().any(|l| l.node == id && l.ty == ty && !l.prop && Interp::strict_eq(&l.f, &f)) {
        it.listeners.push(Listener { node: id, ty, f, prop: false });
    }
    Ok(Value::Undef)
}
fn m_remove_listener(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let id = target_id(it, this)?;
    let (ty, f) = (s_arg(it, args, 0)?, a(args, 1));
    it.listeners.retain(|l| !(l.node == id && l.ty == ty && !l.prop && Interp::strict_eq(&l.f, &f)));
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

/// Manda un evento: cattura nulla, bersaglio, poi risale i genitori fino a `window`.
/// Restituisce `false` se un ascoltatore ha chiamato `preventDefault`.
pub fn dispatch(it: &mut Interp, target: usize, ty: &str, ev: Option<Value>) -> bool {
    let ev = ev.unwrap_or_else(|| it.new_obj());
    let tv = if target == WINDOW { Value::Undef } else { wrap(it, target) };
    let _ = it.put(&ev, "type", Interp::str(ty));
    let _ = it.put(&ev, "target", tv);
    let _ = it.put(&ev, "bubbles", Value::Bool(true));
    let _ = it.put(&ev, "defaultPrevented", Value::Bool(false));
    for (k, f) in [("preventDefault", ev_prevent as Native), ("stopPropagation", ev_stop), ("stopImmediatePropagation", ev_stop)] {
        let fv = it.make_fn(f);
        let _ = it.put(&ev, k, fv);
    }
    let mut path = Vec::new();
    let mut cur = if target == WINDOW { None } else { Some(target) };
    while let Some(c) = cur {
        path.push(c);
        cur = it.doc.parent(c);
    }
    path.push(WINDOW);
    for node in path {
        let fs: Vec<Value> = it.listeners.iter().filter(|l| l.node == node && l.ty == ty).map(|l| l.f.clone()).collect();
        let cv = if node == WINDOW { it.global.get("window").unwrap_or(Value::Undef) } else { wrap(it, node) };
        let _ = it.put(&ev, "currentTarget", cv.clone());
        for f in fs {
            if let Err(e) = it.call(&f, cv.clone(), alloc::vec![ev.clone()]) {
                let m = it.to_str(&e).unwrap_or_default();
                it.log.push(format!("Uncaught {m}"));
            }
        }
        if matches!(it.get(&ev, "__stop"), Ok(Value::Bool(true))) {
            break;
        }
    }
    !matches!(it.get(&ev, "defaultPrevented"), Ok(Value::Bool(true)))
}

/// Prepara `document`, `window` e il prototipo degli elementi.
pub fn install(it: &mut Interp) {
    let proto = it.new_obj();
    let Value::Obj(po) = &proto else { return };
    it.dom_proto = Some(po.clone());
    let methods: [(&str, Native); 27] = [
        ("getAttribute", m_get_attr), ("setAttribute", m_set_attr), ("removeAttribute", m_remove_attr), ("hasAttribute", m_has_attr),
        ("appendChild", m_append_child), ("removeChild", m_remove_child), ("insertBefore", m_insert_before), ("remove", m_remove),
        ("querySelector", m_query), ("querySelectorAll", m_query_all), ("getElementById", m_by_id), ("getElementsByTagName", m_by_tag),
        ("getElementsByClassName", m_by_class), ("matches", m_matches), ("closest", m_closest), ("createElement", m_create_element),
        ("createTextNode", m_create_text), ("cloneNode", m_clone), ("contains", m_contains), ("addEventListener", m_add_listener),
        ("removeEventListener", m_remove_listener), ("dispatchEvent", m_dispatch), ("click", m_click), ("focus", m_noop), ("blur", m_noop),
        ("append", m_append_child), ("scrollIntoView", m_noop),
    ];
    for (k, f) in methods {
        let fv = it.make_fn(f);
        let _ = it.put(&proto, k, fv);
    }
    let doc = wrap(it, Document::ROOT);
    it.global.declare("document", doc.clone(), true);
    let w = it.new_obj();
    let _ = it.put(&w, "__window", Value::Bool(true));
    let _ = it.put(&w, "document", doc);
    for k in ["setTimeout", "clearTimeout", "console", "JSON", "Math", "parseInt", "parseFloat", "isNaN", "Object", "Array", "String", "Number"] {
        if let Some(v) = it.global.get(k) {
            let _ = it.put(&w, k, v);
        }
    }
    for (k, f) in [("addEventListener", m_add_listener as Native), ("removeEventListener", m_remove_listener), ("dispatchEvent", m_dispatch)] {
        let fv = it.make_fn(f);
        let _ = it.put(&w, k, fv);
    }
    let _ = it.put(&w, "window", w.clone());
    it.global.declare("window", w.clone(), true);
    it.global.declare("globalThis", w.clone(), true);
    it.global.declare("self", w, true);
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

/// Esegue gli script del documento di `it` (pagina preparata con `live`), poi `DOMContentLoaded`,
/// `load` e i timer.
pub fn run_in(it: &mut Interp, fetch: &mut dyn FnMut(&str) -> Option<String>) {
    let scripts: Vec<NodeId> = it.doc.find_all("script");
    for s in scripts {
        let (src, ty) = match it.doc.element(s) {
            Some(e) => (e.attr("src").map(|x| x.to_string()), e.attr("type").unwrap_or("").to_ascii_lowercase()),
            None => continue,
        };
        if !(ty.is_empty() || ty == "text/javascript" || ty == "application/javascript") {
            continue;
        }
        let code = match src {
            Some(u) => match fetch(&u) {
                Some(c) => c,
                None => continue,
            },
            None => it.doc.text_content(s),
        };
        if let Err(e) = it.eval_source(&code) {
            it.log.push(format!("Uncaught {e}"));
        }
    }
    dispatch(it, Document::ROOT, "DOMContentLoaded", None);
    dispatch(it, WINDOW, "load", None);
    if let Err(e) = it.run_timers(200) {
        let m = it.to_str(&e).unwrap_or_default();
        it.log.push(format!("Uncaught {m}"));
    }
}
