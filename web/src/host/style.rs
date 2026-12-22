//! `style` di un elemento e `getComputedStyle`. Le dichiarazioni stanno nel testo dell'attributo; si rileggono
//! quando servono e si riscrivono come fanno gli altri browser (`#f00` torna `rgb(255, 0, 0)`).
use super::*;
use crate::css::props;
use crate::css::syntax::{parse_declarations, parse_values, Cv, Declaration};
use crate::css::values::text;
use alloc::format;

/// Le dichiarazioni scritte su un elemento.
pub fn decls(h: &Host, n: NodeId) -> Vec<Declaration> {
    h.attr(n, "style").map_or(Vec::new(), parse_declarations)
}
/// `backgroundColor` → `background-color`, `webkitMask` → `-webkit-mask`
fn kebab(k: &str) -> String {
    if k == "cssFloat" {
        return "float".into();
    }
    let mut s = String::new();
    if ["webkit", "moz", "ms"].iter().any(|p| k.strip_prefix(p).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase()))) {
        s.push('-');
    }
    for c in k.chars() {
        if c.is_ascii_uppercase() {
            s.push('-');
        }
        s.push(c.to_ascii_lowercase());
    }
    s
}
/// Il valore di una proprietà: scritta così, o dentro una forma breve.
fn find(v: &[Declaration], name: &str) -> Option<(Vec<Cv>, bool)> {
    let id = props::known(name);
    v.iter().rev().find_map(|d| {
        if d.name == name || id.is_some() && props::known(&d.name) == id {
            return Some((d.value.clone(), d.important));
        }
        let (_, x) = props::expand(&d.name, &d.value)?.into_iter().find(|x| Some(x.0) == id)?;
        Some((x, d.important))
    })
}
/// Le parti lunghe tutte uguali valgono come quella breve (`margin`).
fn short(v: &[Declaration], name: &str) -> Option<Vec<Cv>> {
    let parts = props::longhands(name);
    let all: Vec<Vec<Cv>> = parts.iter().map(|p| v.iter().rev().find(|d| props::known(&d.name) == Some(*p)).map(|d| d.value.clone())).collect::<Option<_>>()?;
    all.first().filter(|f| all.iter().all(|x| x == *f)).cloned()
}

impl Interp {
    fn write_style(&mut self, n: NodeId, v: &[Declaration]) {
        let s: Vec<String> = v.iter().map(|d| format!("{}: {}{};", d.name, text(&d.value, &d.name), if d.important { " !important" } else { "" })).collect();
        self.set_attr(n, "style", Some(&s.join(" ")));
    }
    fn get_prop(&mut self, n: NodeId, name: &str) -> String {
        let v = decls(&self.host, n);
        find(&v, name).map(|x| x.0).or_else(|| short(&v, name)).map_or(String::new(), |x| text(&x, name))
    }
    /// Toglie una proprietà e le sue parti; una forma breve che la contiene si apre.
    fn drop_prop(v: &mut Vec<Declaration>, name: &str) {
        let (id, parts) = (props::known(name), props::longhands(name));
        let mut out = Vec::with_capacity(v.len());
        for d in v.drain(..) {
            let own = props::known(&d.name);
            if d.name == name || own.is_some() && (own == id || own.is_some_and(|p| parts.contains(&p))) {
                continue;
            }
            let inside = props::longhands(&d.name);
            if !inside.is_empty() && !parts.is_empty() && inside.iter().all(|p| parts.contains(p)) {
                continue;
            }
            match id.filter(|p| inside.contains(p)).and_then(|p| Some((p, props::expand(&d.name, &d.value)?))) {
                Some((p, all)) => out.extend(all.into_iter().filter(|x| x.0 != p).map(|(p, value)| Declaration { name: p.name().into(), value, important: d.important })),
                None => out.push(d),
            }
        }
        *v = out;
    }
    fn set_prop(&mut self, n: NodeId, name: &str, value: &str, important: bool) {
        let mut v = decls(&self.host, n);
        if value.trim().is_empty() {
            let len = v.len();
            Self::drop_prop(&mut v, name);
            if v.len() != len || props::longhands(name).is_empty() {
                self.write_style(n, &v);
            }
            return;
        }
        // `!important` si dà solo con `setProperty`
        let Some(mut d) = parse_declarations(&format!("{name}:{value}")).pop().filter(|d| !d.important && d.name == name) else { return };
        d.important = important;
        if !props::supported(d.clone()) {
            return;
        }
        match v.iter().position(|x| x.name == name) {
            // lo stesso nome resta al suo posto
            Some(i) if props::longhands(name).is_empty() => v[i] = d,
            _ => {
                if !props::longhands(name).is_empty() {
                    Self::drop_prop(&mut v, name);
                }
                v.retain(|x| x.name != name);
                v.push(d);
            }
        }
        self.write_style(n, &v);
    }

    pub fn style_own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        let Kind::Host(x) = &self.heap[o].kind else { return Ok(None) };
        let (n, live) = match **x {
            Ex::Style(n) => (n, false),
            Ex::Computed(n) => (n, true),
            _ => return Ok(None),
        };
        let k = match k {
            Key::I(i) => return Ok(decls(&self.host, n).get(*i as usize).filter(|_| !live).map(|d| (d.name.as_str().into(), E | C))),
            Key::S(s) if s.is(SYM) => return Ok(None),
            Key::S(s) => s.clone(),
        };
        let first = k.as_str().as_bytes().first().copied().unwrap_or(0);
        if !(first.is_ascii_alphabetic() || first == b'-') || self.taken(o, &k) {
            return Ok(None);
        }
        let name = if k.as_str().contains('-') { k.as_str().into() } else { kebab(k.as_str()) };
        if name.starts_with("--") || !props::exists(&name) {
            return Ok(None);
        }
        let v = if live { self.computed(n, &name) } else { self.get_prop(n, &name) };
        Ok(Some((v.into(), WEC)))
    }
    pub fn style_set(&mut self, n: NodeId, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        let Key::S(s) = k else { return Ok(None) };
        if s.is(SYM) || s.as_str() == "cssText" {
            return Ok(None);
        }
        let name = if s.as_str().contains('-') { s.as_str().into() } else { kebab(s.as_str()) };
        if name.starts_with("--") || !props::exists(&name) {
            return Ok(None);
        }
        let v = if let Value::Null = v { "".into() } else { self.to_str(v)? };
        self.set_prop(n, &name, v.as_str(), false);
        self.react()?;
        Ok(Some(true))
    }
    /// Il valore che un elemento ha davvero. Per ora: quello scritto su di lui, o quello di partenza.
    fn computed(&mut self, n: NodeId, name: &str) -> String {
        let v = self.get_prop(n, name);
        if !v.is_empty() {
            return v;
        }
        let tag = self.host.doc.element(n).map_or("", |e| &*e.name);
        match name {
            "display" => match tag {
                _ if self.host.attr(n, "hidden").is_some() => "none",
                "head" | "script" | "style" | "template" | "title" | "meta" | "link" | "noscript" => "none",
                "span" | "a" | "b" | "i" | "em" | "strong" | "small" | "code" | "label" | "img" | "svg" | "br" | "abbr" | "cite" | "sub" | "sup" | "time" | "mark" | "u" | "s" | "q" | "picture" | "video" | "canvas" | "iframe" => "inline",
                "button" | "input" | "select" | "textarea" | "meter" | "progress" => "inline-block",
                "li" | "summary" => "list-item",
                "table" => "table",
                "tr" => "table-row",
                "td" | "th" => "table-cell",
                "tbody" => "table-row-group",
                "thead" => "table-header-group",
                _ => "block",
            },
            "visibility" | "overflow" | "overflow-x" | "overflow-y" => "visible",
            "opacity" => "1",
            "position" => "static",
            "z-index" | "width" | "height" | "top" | "left" | "right" | "bottom" | "pointer-events" | "cursor" => "auto",
            "transform" | "float" | "clear" | "background-image" | "box-shadow" | "filter" | "content" | "max-width" | "max-height" | "border-top-style" | "border-style" | "animation-name" => "none",
            "font-size" => "16px",
            "line-height" | "letter-spacing" | "white-space" | "font-style" => "normal",
            "font-weight" => "400",
            "color" => "rgb(0, 0, 0)",
            "background-color" => "rgba(0, 0, 0, 0)",
            "direction" => "ltr",
            "box-sizing" => "content-box",
            "flex-direction" => "row",
            "text-align" => "start",
            "transition-property" => "all",
            n if n.ends_with("-duration") || n.ends_with("-delay") => "0s",
            n if n.starts_with("margin") || n.starts_with("padding") || n.starts_with("border") || n.starts_with("min-") => "0px",
            _ => "",
        }
        .into()
    }
}

fn this(it: &mut Interp, t: &Value) -> Result<(NodeId, bool), Value> {
    match it.ex(t) {
        Some(Ex::Style(n)) => Ok((*n, false)),
        Some(Ex::Computed(n)) => Ok((*n, true)),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
/// Il nome di una proprietà: minuscolo, tranne quelle della pagina (`--x`).
fn prop(it: &mut Interp, a: &[Value]) -> Result<String, Value> {
    let s = it.arg_str(a, 0)?;
    Ok(if s.as_str().starts_with("--") { s.as_str().into() } else { s.as_str().to_ascii_lowercase() })
}
fn fixed<X>(it: &mut Interp) -> Result<X, Value> {
    it.dom_error("NoModificationAllowedError", "These styles are computed, and therefore the properties are read-only.")
}
pub static STYLE: &[Def] = &[
    Def("get cssText", 0, |it, t, _| {
        let (n, live) = this(it, t)?;
        let v = if live { Vec::new() } else { decls(&it.host, n) };
        Ok(v.iter().map(|d| format!("{}: {}{};", d.name, text(&d.value, &d.name), if d.important { " !important" } else { "" })).collect::<Vec<_>>().join(" ").into())
    }),
    Def("set cssText", 1, |it, t, a| {
        let ((n, live), s) = (this(it, t)?, it.arg_str(a, 0)?);
        if live {
            return fixed(it);
        }
        let v: Vec<Declaration> = parse_declarations(s.as_str()).into_iter().filter(|d| props::supported(d.clone())).collect();
        it.write_style(n, &v);
        it.done()
    }),
    Def("get length", 0, |it, t, _| { let (n, live) = this(it, t)?; Ok(if live { 0 } else { decls(&it.host, n).len() }.into()) }),
    Def("item", 1, |it, t, a| { let (n, _) = this(it, t)?; let i = it.to_num(arg(a, 0))?; Ok(decls(&it.host, n).get(i as usize).map_or("", |d| &d.name).into()) }),
    Def("getPropertyValue", 1, |it, t, a| { let ((n, live), k) = (this(it, t)?, prop(it, a)?); Ok(if live && k.starts_with("--") { it.inherited(n, &k) } else if live { it.computed(n, &k) } else { it.get_prop(n, &k) }.into()) }),
    Def("getPropertyPriority", 1, |it, t, a| { let ((n, _), k) = (this(it, t)?, prop(it, a)?); let v = decls(&it.host, n); Ok(if find(&v, &k).is_some_and(|x| x.1) { "important" } else { "" }.into()) }),
    Def("setProperty", 2, |it, t, a| {
        let ((n, live), k) = (this(it, t)?, prop(it, a)?);
        if live {
            return fixed(it);
        }
        let v = if arg(a, 1).is_nil() { "".into() } else { it.arg_str(a, 1)? };
        let p = if arg(a, 2).is_nil() { "".into() } else { it.arg_str(a, 2)? };
        if p.units() == 0 || p.as_str().eq_ignore_ascii_case("important") {
            it.set_prop(n, &k, v.as_str(), p.units() > 0);
        }
        it.done()
    }),
    Def("removeProperty", 1, |it, t, a| {
        let ((n, live), k) = (this(it, t)?, prop(it, a)?);
        if live {
            return fixed(it);
        }
        let old = it.get_prop(n, &k);
        let mut v = decls(&it.host, n);
        Interp::drop_prop(&mut v, &k);
        if it.host.attr(n, "style").is_some() {
            it.write_style(n, &v);
        }
        it.react()?;
        Ok(old.into())
    }),
    Def("get parentRule", 0, |_, _, _| Ok(Value::Null)),
];
impl Interp {
    /// Una proprietà della pagina (`--x`): dall'elemento o da chi lo contiene.
    fn inherited(&mut self, n: NodeId, k: &str) -> String {
        let mut at = Some(n);
        while let Some(x) = at {
            if let Some(d) = decls(&self.host, x).iter().rev().find(|d| d.name == k) {
                return text(&d.value, k);
            }
            at = self.host.doc.parent(x);
        }
        String::new()
    }
}
/// Il foglio di `<style>` e `<link>`.
pub static SHEET: &[Def] = &[
    Def("get sheet", 0, |it, t, a| it.js(window::JS_WINDOW, "sheet", t, a)),
    def!(get el "disabled" |it, n| it.host.attr(n, "disabled").is_some() || it.host.attr(n, "media") == Some("not all")),
    def!(set el "disabled" |it, n, v| if it.host.is_html(n, "link") { it.set_attr(n, "disabled", truthy(v).then_some("")) } else { it.set_attr(n, "media", truthy(v).then_some("not all")) }),
];
/// `CSS.supports`
pub fn supports(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let s = it.arg_str(a, 0)?;
    if a.len() > 1 {
        let v = it.arg_str(a, 1)?;
        let d = parse_declarations(&format!("{s}:{v}")).pop();
        return Ok(d.is_some_and(|d| !d.important && props::supported(d)).into());
    }
    let s = s.as_str().trim();
    let whole = if s.starts_with('(') || s.starts_with("not") || s.starts_with("selector") { s.into() } else { format!("({s})") };
    Ok(crate::css::media::supports(&parse_values(&whole)).into())
}
