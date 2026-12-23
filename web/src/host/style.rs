//! `style` di un elemento e `getComputedStyle`. Le dichiarazioni stanno nel testo dell'attributo; si rileggono
//! quando servono e si riscrivono come fanno gli altri browser (`#f00` torna `rgb(255, 0, 0)`).
use super::*;
use crate::css::props;
use crate::css::syntax::{parse_declarations, parse_value, parse_values, weight, Cv, Declaration};
use crate::css::values::{text, write};
use alloc::borrow::Cow;
use alloc::format;

impl Host {
    /// Un testo CSS dato da uno script, vuoto se letto non sta in memoria. Il lavoro va nel conto.
    pub fn css<'a>(&self, s: &'a str) -> &'a str {
        self.doc.toil(s.len() / 4);
        if self.doc.fits(weight(s)) { s } else { "" }
    }
    /// Le dichiarazioni scritte su un elemento. Restano lette: chi ne cambia più d'una di seguito paga una volta sola.
    pub fn decls(&mut self, n: NodeId) -> &mut Vec<Declaration> {
        let s = self.attr(n, "style").unwrap_or("");
        if self.inline.0 != n || self.inline.1 != s {
            self.inline = (n, s.into(), parse_declarations(self.css(s)));
        }
        self.doc.toil(self.inline.2.len() + self.inline.1.len() / 1024);
        &mut self.inline.2
    }
}
/// I nomi delle proprietà scritte su un elemento, con le forme brevi aperte; di uno stile calcolato, tutte.
fn names(h: &mut Host, n: NodeId, live: bool) -> Vec<&str> {
    if live {
        return if h.live(n) { props::P::LONG.iter().map(|p| p.name()).collect() } else { Vec::new() };
    }
    let mut out = Vec::new();
    for d in h.decls(n) {
        match props::longhands(&d.name) {
            [] => out.push(d.name.as_str()),
            v => out.extend(v.iter().map(|p| p.name())),
        }
    }
    out
}
/// Le dichiarazioni come testo.
fn written(v: &[Declaration]) -> String {
    let mut s = String::with_capacity(32 * v.len());
    for d in v {
        s.extend([if s.is_empty() { "" } else { " " }, &d.name, ": "]);
        write(&d.value, &d.name, &mut s);
        s += if d.important { " !important;" } else { ";" };
    }
    s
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
fn find<'a>(v: &'a [Declaration], name: &str) -> Option<(Cow<'a, [Cv]>, bool)> {
    let id = props::known(name);
    v.iter().rev().find_map(|d| {
        if d.name == name || id.is_some() && props::known(&d.name) == id {
            return Some((d.value.as_slice().into(), d.important));
        }
        let id = id.filter(|p| props::longhands(&d.name).contains(p))?;
        let (_, x) = props::expand(&d.name, &d.value)?.into_iter().find(|x| x.0 == id)?;
        Some((x.into(), d.important))
    })
}
/// Le parti lunghe tutte uguali valgono come quella breve (`margin`).
fn short(v: &[Declaration], name: &str) -> Option<Vec<Cv>> {
    let parts = props::longhands(name);
    let all: Vec<Vec<Cv>> = parts.iter().map(|p| v.iter().rev().find(|d| props::known(&d.name) == Some(*p)).map(|d| d.value.clone())).collect::<Option<_>>()?;
    all.first().filter(|f| all.iter().all(|x| x == *f)).cloned()
}

/// Una dichiarazione da un nome e da un valore, se è giusta.
pub fn one(h: &mut Host, name: &str, value: &str) -> Option<Declaration> {
    let value = parse_value(h.css(value))?;
    let good = if name.starts_with("--") { name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | 128..)) } else { !value.is_empty() };
    let d = Declaration { name: name.into(), value, important: false };
    (good && h.probe.supported(&d)).then_some(d)
}

impl Interp {
    fn write_style(&mut self, n: NodeId, v: Vec<Declaration>) {
        let s = written(&v);
        self.host.doc.toil(s.len() / 16);
        self.set_attr(n, "style", Some(&s));
        self.host.inline = (n, s, v);
    }
    fn get_prop(&mut self, n: NodeId, name: &str) -> String {
        let v = self.host.decls(n);
        find(v, name).map(|x| x.0).or_else(|| short(v, name).map(Cow::Owned)).map_or(String::new(), |x| text(&x, name))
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
        let long = props::longhands(name).is_empty();
        if value.trim().is_empty() {
            return self.drop_style(n, name, long);
        }
        // `!important` si dà solo con `setProperty`
        let Some(mut d) = one(&mut self.host, name, value) else { return };
        d.important = important;
        let mut v = core::mem::take(self.host.decls(n));
        match v.iter().position(|x| x.name == name) {
            // lo stesso nome resta al suo posto
            Some(i) if long => v[i] = d,
            _ => {
                if !long {
                    Self::drop_prop(&mut v, name);
                }
                v.retain(|x| x.name != name);
                v.push(d);
            }
        }
        self.write_style(n, v);
    }
    /// Toglie una proprietà da un elemento. `all`: l'attributo si riscrive anche se non c'era.
    fn drop_style(&mut self, n: NodeId, name: &str, all: bool) {
        let mut v = core::mem::take(self.host.decls(n));
        let len = v.len();
        Self::drop_prop(&mut v, name);
        if all || v.len() != len {
            self.write_style(n, v);
        } else {
            self.host.inline.2 = v;
        }
    }

    pub fn style_own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        let Kind::Host(x) = &self.heap[o].kind else { return Ok(None) };
        let (n, live) = match **x {
            Ex::Style(n) => (n, None),
            Ex::Computed(n, which) => (n, Some(which)),
            _ => return Ok(None),
        };
        let k = match k {
            Key::I(i) => return Ok(names(&mut self.host, n, live.is_some()).get(*i as usize).map(|d| ((*d).into(), E | C))),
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
        let v = match live {
            Some(w) => self.computed(n, w, &name),
            None => self.get_prop(n, &name),
        };
        Ok(Some((v.into(), WEC)))
    }
    pub fn style_set(&mut self, n: Option<NodeId>, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        let Key::S(s) = k else { return Ok(None) };
        if s.is(SYM) || s.as_str() == "cssText" {
            return Ok(None);
        }
        let name = if s.as_str().contains('-') { s.as_str().into() } else { kebab(s.as_str()) };
        if name.starts_with("--") || !props::exists(&name) {
            return Ok(None);
        }
        let Some(n) = n else { return fixed(self, &format!("set a named property '{name}'"), &name) };
        let v = if let Value::Null = v { "".into() } else { self.to_str(v)? };
        self.set_prop(n, &name, v.as_str(), false);
        self.react()?;
        Ok(Some(true))
    }
}

/// L'elemento, e quale stile calcolato è (`None` = quello scritto su di lui).
fn this(it: &mut Interp, t: &Value) -> Result<(NodeId, Option<u8>), Value> {
    match it.ex(t) {
        Some(Ex::Style(n)) => Ok((*n, None)),
        Some(Ex::Computed(n, which)) => Ok((*n, Some(*which))),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
/// Il nome di una proprietà: minuscolo, tranne quelle della pagina (`--x`).
fn prop(it: &mut Interp, a: &[Value]) -> Result<String, Value> {
    let s = it.arg_str(a, 0)?;
    Ok(if s.as_str().starts_with("--") { s.as_str().into() } else { s.as_str().to_ascii_lowercase() })
}
fn fixed<X>(it: &mut Interp, how: &str, name: &str) -> Result<X, Value> {
    it.dom_error("NoModificationAllowedError", &format!("Failed to {how} on 'CSSStyleDeclaration': These styles are computed, and therefore the '{name}' property is read-only."))
}
pub static STYLE: &[Def] = &[
    Def("get cssText", 0, |it, t, _| {
        let (n, live) = this(it, t)?;
        Ok(if live.is_some() { "".into() } else { written(it.host.decls(n)).into() })
    }),
    Def("set cssText", 1, |it, t, a| {
        let ((n, live), s) = (this(it, t)?, it.arg_str(a, 0)?);
        if live.is_some() {
            return fixed(it, "set the 'cssText' property", "cssText");
        }
        let v: Vec<Declaration> = parse_declarations(it.host.css(s.as_str())).into_iter().filter(|d| it.host.probe.supported(d)).collect();
        it.write_style(n, v);
        it.done()
    }),
    Def("get length", 0, |it, t, _| { let (n, live) = this(it, t)?; Ok(names(&mut it.host, n, live.is_some()).len().into()) }),
    Def("item", 1, |it, t, a| { let (n, live) = this(it, t)?; let i = it.to_num(arg(a, 0))?; Ok((*names(&mut it.host, n, live.is_some()).get(i as usize).unwrap_or(&"")).into()) }),
    Def("getPropertyValue", 1, |it, t, a| { let ((n, live), k) = (this(it, t)?, prop(it, a)?); Ok(match live { Some(w) => it.computed(n, w, &k), None => it.get_prop(n, &k) }.into()) }),
    Def("getPropertyPriority", 1, |it, t, a| { let ((n, _), k) = (this(it, t)?, prop(it, a)?); let v = it.host.decls(n); Ok(if find(v, &k).is_some_and(|x| x.1) { "important" } else { "" }.into()) }),
    Def("setProperty", 2, |it, t, a| {
        let ((n, live), k) = (this(it, t)?, prop(it, a)?);
        if live.is_some() {
            return fixed(it, "execute 'setProperty'", &k);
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
        if live.is_some() {
            return fixed(it, "execute 'removeProperty'", &k);
        }
        let old = it.get_prop(n, &k);
        let all = it.host.attr(n, "style").is_some();
        it.drop_style(n, &k, all);
        it.react()?;
        Ok(old.into())
    }),
    Def("get parentRule", 0, |_, _, _| Ok(Value::Null)),
];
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
        let d = parse_declarations(it.host.css(&format!("{s}:{v}"))).pop();
        return Ok(d.is_some_and(|d| !d.important && it.host.probe.supported(&d)).into());
    }
    let s = s.as_str().trim();
    let whole = if s.starts_with('(') || s.starts_with("not") || s.starts_with("selector") { s.into() } else { format!("({s})") };
    Ok(crate::css::media::supports(&parse_values(it.host.css(&whole))).into())
}
