//! La finestra: le sue proprietà, dove va la pagina (indirizzi e cronologia), i nomi dei moduli, e le funzioni che
//! ricevono le classi scritte in JavaScript.
use super::*;
use crate::charset::{decode, label};
use crate::css::media::{media_matches, Viewport};
use crate::css::syntax::parse_values;
use crate::url::{form_urlencode, percent_decode, Url};
use alloc::format;

/// I pezzi in JavaScript, nell'ordine di `JS`.
pub const JS_NET: usize = 0;
pub const JS_WINDOW: usize = 1;
pub const JS_DOM: usize = 2;
pub const JS_STORAGE: usize = 3;
pub const JS_STREAM: usize = 4;
pub const JS_WORKER: usize = 5;
pub const JS_IDB: usize = 6;
pub const JS_TABS: usize = 7;
pub const JS_CANVAS: usize = 8;

/// Dove la pagina ha chiesto di andare.
pub enum Go {
    /// Un indirizzo; true = al posto di questa pagina.
    To(String, bool),
    /// Un modulo da mandare, e il bottone che lo manda.
    Form(NodeId, Option<NodeId>),
    /// Avanti o indietro di tante voci.
    Step(i32),
    Reload,
    /// In una scheda nuova.
    Tab(String),
    /// Da salvare: indirizzo e nome.
    Save(String, String),
}

/// Un posto della cronologia dentro la pagina.
pub struct Spot {
    pub url: String,
    pub state: Value,
    pub scroll: f32,
}

/// Mette la finestra al posto dell'oggetto globale.
pub fn install(it: &mut Interp) {
    let (g, win, target) = (it.global, it.face("Window"), it.face("EventTarget"));
    let named = it.heap.alloc(Obj::new(Some(target), Kind::Host(Ex::Named.into()), EXOTIC));
    it.heap[win].proto = Some(named);
    let o = &mut it.heap[g];
    (o.kind, o.proto) = (Kind::Host(Ex::Window.into()), Some(win));
    o.flags |= EXOTIC;
    open_table(it, g, OWN);
    open_table(it, g, WINDOW);
    it.put_ons(g, true);
}
/// Toglie dalla finestra quello che un worker non ha: la pagina, gli elementi, le misure.
pub fn bare(it: &mut Interp) -> Result<(), Value> {
    const KEEP: &[&str] = &["self", "origin", "isSecureContext", "crossOriginIsolated", "location", "name", "close", "fetch"];
    for k in OWN.iter().chain(WINDOW).map(|d| d.0.rsplit(' ').next().unwrap_or("")).chain(["Window"]).filter(|k| !KEEP.contains(k)) {
        let k = it.key(k);
        it.del_k(it.global, &k)?;
    }
    it.host.lazy.retain(|x| !matches!(x.1, Lazy::Face(_)) || matches!(x.0, "EventTarget" | "URL"));
    Ok(())
}

/// Valori della finestra che la pagina può coprire con uno suo (`var parent = …`).
macro_rules! own {
    ($($name:literal |$it:ident| $x:expr;)*) => {
        &[$(Def(concat!("get ", $name), 0, |$it, _, _| { let r = $x; Ok(r.into()) }), Def(concat!("set ", $name), 1, |it, _, a| { it.set_raw(it.global, $name, arg(a, 0).clone(), WEC); Ok(Value::Undef) }),)*]
    };
}
static OWN: &[Def] = own! {
    "self" |it| it.global;
    "frames" |it| it.global;
    "parent" |it| it.global;
    "opener" |_it| Value::Null;
    "frameElement" |_it| Value::Null;
    "length" |_it| 0;
    "status" |_it| "";
    "event" |it| it.host.now.map_or(Value::Undef, |e| e.into());
    "origin" |it| it.host.origin();
    "innerWidth" |it| it.host.viewport.0 as i32;
    "innerHeight" |it| it.host.viewport.1 as i32;
    "outerWidth" |it| it.host.viewport.0 as i32;
    "outerHeight" |it| it.host.viewport.1 as i32;
    "devicePixelRatio" |_it| 1;
    "scrollX" |_it| 0;
    "pageXOffset" |_it| 0;
    "scrollY" |it| it.scroll_of(Document::ROOT).1;
    "pageYOffset" |it| it.scroll_of(Document::ROOT).1;
    "screenX" |_it| 0;
    "screenY" |_it| 0;
    "screenLeft" |_it| 0;
    "screenTop" |_it| 0;
    "isSecureContext" |it| crate::storage::secure_origin(&it.host.origin());
    "crossOriginIsolated" |_it| false;
    "external" |it| it.new_obj();
    "clientInformation" |it| it.get(&it.global.into(), "navigator")?;
};
fn nothing(_: &mut Interp, _: &Value, _: &[Value]) -> Res {
    Ok(Value::Undef)
}
fn scroll<const BY: bool>(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    it.scroll_args(None, a, BY)?;
    Ok(Value::Undef)
}
static WINDOW: &[Def] = &[
    Def("get window", 0, |it, _, _| Ok(it.global.into())),
    Def("get top", 0, |it, _, _| Ok(it.global.into())),
    Def("get document", 0, |it, _, _| Ok(it.wrap(Document::ROOT).into())),
    Def("get location", 0, |it, _, _| Ok(it.location())),
    Def("set location", 1, |it, _, a| { let s = it.arg_str(a, 0)?; it.navigate(s.as_str(), false)?; Ok(Value::Undef) }),
    Def("get name", 0, |it, _, _| Ok(it.host.name.as_str().into())),
    Def("set name", 1, |it, _, a| { it.host.name = it.arg_str(a, 0)?.as_str().into(); Ok(Value::Undef) }),
    Def("get closed", 0, |_, _, _| Ok(false.into())),
    Def("get localStorage", 0, |it, _, _| storage::area(it, false)),
    Def("get sessionStorage", 0, |it, _, _| storage::area(it, true)),
    Def("fetch", 1, |it, t, a| it.js(JS_NET, "fetch", t, a)),
    Def("getComputedStyle", 1, |it, _, a| {
        let n = it.el(arg(a, 0))?;
        let which = match arg(a, 1).str().map_or("", |s| s.as_str()).trim_start_matches(':') {
            "before" => 1,
            "after" => 2,
            _ => 0,
        };
        Ok(it.new_ex("CSSStyleDeclaration", Ex::Computed(n, which)).into())
    }),
    Def("matchMedia", 1, |it, t, a| it.js(JS_WINDOW, "matchMedia", t, a)),
    Def("scroll", 0, scroll::<false>),
    Def("scrollTo", 0, scroll::<false>),
    Def("scrollBy", 0, scroll::<true>),
    Def("alert", 0, |it, _, a| {
        let s = if a.is_empty() { "".into() } else { it.arg_str(a, 0)? };
        it.host.notice = Some((Document::ROOT, s.as_str().into()));
        Ok(Value::Undef)
    }),
    // senza una finestra che aspetta la risposta vale «Annulla»
    Def("confirm", 0, |_, _, _| Ok(false.into())),
    Def("prompt", 0, |_, _, _| Ok(Value::Null)),
    Def("open", 0, |it, _, a| {
        let s = if arg(a, 0).is_nil() { "".into() } else { it.arg_str(a, 0)? };
        // le finestre che nessuno ha chiesto non si aprono
        let asked = it.host.now.is_some_and(|e| it.ev(e).trusted());
        match (s.as_str(), arg(a, 1).str().map_or("", |t| t.as_str())) {
            ("", _) => {}
            (u, "_self" | "_top" | "_parent") => it.navigate(u, false)?,
            (u, _) if asked => it.host.go = it.host.resolve(u).map(|u| Go::Tab(u.as_string())),
            _ => {}
        }
        Ok(Value::Null)
    }),
    Def("close", 0, nothing),
    Def("stop", 0, nothing),
    Def("focus", 0, nothing),
    Def("blur", 0, nothing),
    Def("print", 0, nothing),
    Def("moveTo", 2, nothing),
    Def("moveBy", 2, nothing),
    Def("resizeTo", 2, nothing),
    Def("resizeBy", 2, nothing),
    Def("captureEvents", 0, nothing),
    Def("releaseEvents", 0, nothing),
    Def("find", 0, |_, _, _| Ok(false.into())),
    Def("postMessage", 1, |it, t, a| it.js(JS_WINDOW, "post", t, a)),
    Def("requestIdleCallback", 1, |it, t, a| it.js(JS_WINDOW, "idle", t, a)),
    Def("cancelIdleCallback", 1, |it, _, a| { let n = it.to_num(arg(a, 0))?; it.timers.retain(|t| t.id as f64 != n); Ok(Value::Undef) }),
    Def("getSelection", 0, |it, t, a| it.js(JS_DOM, "selection", t, a)),
];

/// L'indirizzo scritto in un modulo, intero: prima l'`importmap`, dove vince il nome più lungo.
pub fn resolve_module(it: &Interp, name: &str, base: &str) -> Option<String> {
    let near = ["./", "../", "/"].iter().any(|p| name.starts_with(p));
    let whole = if near { Url::parse_with_base(name, Url::parse(base).ok().as_ref()) } else { Url::parse(name) }.ok().map(|u| u.as_string());
    for (k, to) in &it.host.imports {
        let same = |n: &str| if k.ends_with('/') { n.strip_prefix(k.as_str()).map(|rest| format!("{to}{rest}")) } else { (n == k).then(|| to.clone()) };
        if let Some(to) = same(name).or_else(|| same(whole.as_deref()?)) {
            return it.host.resolve(&to).map(|u| u.as_string());
        }
    }
    whole
}

/// L'indirizzo senza il frammento.
fn page(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

impl Host {
    /// Il testo del foglio di un `<style>` o `<link>`; `None` = non è ancora arrivato.
    pub fn sheet_text(&self, n: NodeId) -> Option<Str> {
        Some(match self.doc.sheets.get(&n) {
            Some(s) => s.clone(),
            None if self.is_html(n, "link") => {
                let t = self.show.linked.get(&n)?.iter().find(|p| p.main)?.text.as_deref()?;
                if self.doc.fits(t.len()) { t.into() } else { Str::default() }
            }
            None => self.doc.text_content(n).into(),
        })
    }
    pub fn origin(&self) -> String {
        Url::parse(&self.url).map_or("null".into(), |u| u.origin())
    }
    /// La voce di questa pagina a `d` posti da dove siamo.
    pub fn spot(&self, d: i32) -> Option<usize> {
        self.here.checked_add_signed(d as isize).filter(|i| *i < self.past.len())
    }
    /// Uno script ha scritto `document.cookie`.
    pub fn set_cookie(&mut self, s: &str) {
        // come gli altri browser: 4 KB l'uno e non più di 180
        if s.len() > 8192 || s.split(';').next().is_some_and(|c| c.len() > 4096) {
            return;
        }
        let mut parts = s.split(';').map(|p| p.trim());
        let first = parts.next().unwrap_or("");
        let name = first.split('=').next().unwrap_or("").trim().to_string();
        let off = parts.any(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            k.eq_ignore_ascii_case("max-age") && v.trim().parse::<f64>().is_ok_and(|x| x <= 0.0) || k.eq_ignore_ascii_case("expires") && v.contains("1970")
        });
        let mut all: Vec<&str> = self.cookies.split("; ").filter(|c| !c.is_empty() && c.split('=').next() != Some(&name)).collect();
        if !off {
            all.push(first);
        }
        self.cookies = all[all.len().saturating_sub(180)..].join("; ");
        if self.baked.len() < 1000 {
            self.baked.push(s.into());
        }
    }
}

impl Interp {
    pub fn location(&mut self) -> Value {
        self.once(self.global, "location", |it| it.new_ex("Location", Ex::Location).into())
    }
    /// Chiama `f` dopo lo script in corso.
    pub fn soon(&mut self, f: Native, args: Vec<Value>) {
        args.iter().for_each(|v| self.hold(v));
        let f = self.new_clos("", 0, f, args);
        self.set_timer(0.0, f.into(), Vec::new(), None);
    }
    /// La pagina chiede di andare a un indirizzo. Se cambia solo il frammento resta qui.
    pub fn navigate(&mut self, to: &str, replace: bool) -> Result<(), Value> {
        let Some(u) = self.host.resolve(to.trim()) else { return self.dom_error("SyntaxError", &brief!("'{to}' is not a valid URL.")) };
        let to = u.as_string();
        if let Some(code) = to.strip_prefix("javascript:") {
            if self.host.mute {
                return Ok(());
            }
            let code = String::from_utf8_lossy(&percent_decode(code)).into_owned();
            self.soon(|it, _, _| {
                let code = it.bound(0);
                let url = it.host.url.clone();
                it.run_source(code.str().map_or("", |s| s.as_str()), &url, false)
            }, alloc::vec![code.into()]);
        } else if to.contains('#') && page(&to) == page(&self.host.url) {
            self.jump(to, replace);
        } else {
            self.host.go = Some(Go::To(to, replace));
        }
        Ok(())
    }
    /// Un clic su un collegamento.
    pub fn open_link(&mut self, href: &str, new: bool, save: Option<String>) {
        let Some(u) = self.host.resolve(href) else { return };
        let own = matches!(u.scheme(), "blob" | "data") || u.origin() == self.host.origin();
        let u = u.as_string();
        match save.filter(|_| own) {
            Some(name) => self.host.go = Some(Go::Save(u, name)),
            None if new && !u.starts_with("javascript:") => self.host.go = Some(Go::Tab(u)),
            None => drop(self.navigate(&u, false)),
        }
    }
    /// Aggiunge una voce alla cronologia della pagina, o cambia quella di adesso.
    pub fn new_spot(&mut self, url: String, state: Value, replace: bool) {
        let h = &mut self.host;
        let old = h.show.scroll;
        let spot = Spot { url: url.clone(), state, scroll: old };
        h.url = url;
        if replace {
            h.past[h.here] = spot;
        } else {
            h.past[h.here].scroll = old;
            h.past.truncate(h.here + 1);
            h.after = 0;
            h.past.push(spot);
            h.here += 1;
        }
    }
    /// Un altro punto della stessa pagina.
    fn jump(&mut self, to: String, replace: bool) {
        let old = self.host.url.clone();
        if to != old {
            self.new_spot(to.clone(), Value::Null, replace);
            self.hash_changed(old, to);
        }
        self.show_target();
    }
    fn hash_changed(&mut self, old: String, new: String) {
        self.soon(|it, _, _| {
            let init = [("oldURL", it.bound(0)), ("newURL", it.bound(1))];
            it.tell_window("HashChangeEvent", "hashchange", &init);
            Ok(Value::Undef)
        }, alloc::vec![old.into(), new.into()]);
    }
    /// Porta in vista l'elemento indicato dal frammento dell'indirizzo.
    pub fn show_target(&mut self) {
        let Some((_, raw)) = self.host.url.split_once('#') else { return };
        let name = String::from_utf8_lossy(&percent_decode(raw)).into_owned();
        let h = &self.host;
        let n = h.by_id(raw).or_else(|| h.by_id(&name)).or_else(|| h.by_name(&name, |e| e.is_html("a") && e.attr("name") == Some(&name)));
        self.host.target = n;
        self.host.touch();
        match n {
            Some(n) => self.scroll_into_view(n, "start"),
            None if name.is_empty() || name == "top" => self.scroll_to(None, None, Some(0.0)),
            None => {}
        }
    }
    /// Avanti o indietro fra le voci di questa pagina; falso = la voce è di un altro documento.
    pub fn travel(&mut self, d: i32) -> bool {
        let Some(i) = self.host.spot(d) else { return false };
        let h = &mut self.host;
        h.past[h.here].scroll = h.show.scroll;
        h.here = i;
        let Spot { url, state, scroll } = &h.past[i];
        let (url, state, scroll) = (url.clone(), state.clone(), *scroll);
        let old = core::mem::replace(&mut h.url, url.clone());
        self.tell_window("PopStateEvent", "popstate", &[("state", state)]);
        if page(&old) == page(&url) && old != url {
            self.hash_changed(old, url);
        }
        self.rest();
        if !self.host.own_scroll {
            self.scroll_to(None, None, Some(scroll as f64));
        }
        true
    }
}

// ── Per le classi scritte in JavaScript ───────────────────────────────────────────────────────

/// I byte di un argomento, copiati.
fn bytes(it: &mut Interp, a: &[Value], i: usize) -> Result<Vec<u8>, Value> {
    it.room(it.bytes_of(arg(a, i)).map_or(0, |b| b.len()), "memoria esaurita")?;
    Ok(it.bytes_of(arg(a, i)).map_or(Vec::new(), |b| b.to_vec()))
}
/// Un testo di nomi e valori codificati (`+` è uno spazio).
fn unform(it: &mut Interp, s: &str) -> Res {
    it.room(s.len() * 8, "memoria esaurita")?;
    let b = percent_decode(&s.replace('+', " "));
    Ok(inside(String::from_utf8(b).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())).into())
}
pub static TOOLS: &[Def] = &[
    // nomi globali e pezzi che si caricano dopo
    Def("give", 1, |it, _, a| {
        let Value::Obj(o) = arg(a, 0) else { return Ok(Value::Undef) };
        let (tools, tag) = (it.tools(), it.atom("@@toStringTag"));
        for k in it.own_keys(*o)? {
            let (v, Key::S(name)) = (it.get_v(&a[0], &k)?, &k) else { continue };
            if it.is_ctor(&v) {
                let p = it.get(&v, "prototype")?.obj();
                if let Some(p) = p.filter(|p| it.heap[*p].props.find(&tag).is_none()) {
                    it.set_raw(p, "@@toStringTag", name.as_str().into(), C);
                }
            }
            it.set_raw(tools, name.as_str(), v.clone(), WC);
            it.expose(name.as_str(), v);
        }
        Ok(Value::Undef)
    }),
    Def("use", 1, |it, _, a| { let i = it.to_num(arg(a, 0))?; it.load_js(i as usize)?; Ok(Value::Undef) }),
    Def("face", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(it.face(s.as_str()).into()) }),
    // eventi: le proprietà `on…`, e un evento del browser (oggetto, classe, tipo, proprietà, segni)
    Def("ons", 2, |it, _, a| {
        let s = it.arg_str(a, 1)?;
        if let Value::Obj(o) = arg(a, 0) {
            s.as_str().split(' ').for_each(|ty| it.put_on(*o, ty));
        }
        Ok(Value::Undef)
    }),
    Def("emit", 5, |it, _, a| {
        let (class, ty, fl) = (it.arg_str(a, 1)?, it.arg_str(a, 2)?, it.to_num(arg(a, 4))?);
        let Value::Obj(t) = arg(a, 0) else { return Ok(false.into()) };
        let e = it.new_event(class.as_str(), ty.as_str(), fl as u16, &[]);
        if arg(a, 3).obj().is_some() {
            it.fill(e, &a[3])?;
        }
        Ok(it.dispatch(e, *t).into())
    }),
    // una funzione da chiamare dopo lo script in corso
    Def("task", 1, |it, _, a| { it.set_timer(0.0, arg(a, 0).clone(), a.get(1..).unwrap_or(&[]).to_vec(), None); Ok(Value::Undef) }),
    // rete
    Def("send", 7, |it, _, a| {
        let (method, url) = (it.arg_str(a, 0)?, it.arg_str(a, 1)?);
        let Value::Obj(to) = arg(a, 6) else { return Ok(Value::Undef) };
        let mut headers = Vec::new();
        for h in it.list(arg(a, 2))?.chunks_exact(2) {
            let (k, v) = (it.to_str(&h[0])?, it.to_str(&h[1])?);
            it.fits(k.bytes() + v.bytes())?;
            headers.push((k.as_str().into(), v.as_str().into()));
        }
        let f = net::Fetch { id: 0, url: url.as_str().into(), method: method.as_str().into(), headers, body: bytes(it, a, 3)?, sort: crate::adblock::Kind::Xhr, cors: truthy(arg(a, 4)), creds: truthy(arg(a, 5)), keep: truthy(arg(a, 7)) };
        Ok(it.send_js(f, *to).into())
    }),
    Def("abort", 1, |it, _, a| { let n = it.to_num(arg(a, 0))?; it.cancel(n as u32); Ok(Value::Undef) }),
    Def("encode", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(it.new_view(typed::U8, outside(s.as_str().into()).into_bytes())) }),
    Def("decode", 2, |it, _, a| {
        let set = if arg(a, 1).is_undef() { "utf-8".into() } else { it.arg_str(a, 1)? };
        let b = it.bytes_of(arg(a, 0)).unwrap_or(&[]);
        // un byte può diventare un carattere di tre
        let n = b.len() * if core::str::from_utf8(b).is_ok() { 2 } else { 8 };
        it.room(n, "memoria esaurita")?;
        let b = it.bytes_of(arg(a, 0)).unwrap_or(&[]);
        // un carattere per byte
        let one = set.as_str() == "x-user-defined-bytes";
        Ok(if one { b.iter().map(|b| *b as char).collect::<String>() } else { inside(decode(b, Some(set.as_str()))) }.into())
    }),
    Def("charset", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(label(s.as_str()).map_or(Value::Undef, Value::from)) }),
    // i campi di un indirizzo (`a=1&b=2`), letti e scritti: nomi e valori in fila
    Def("readForm", 1, |it, _, a| {
        let s = outside(it.arg_str(a, 0)?.as_str().into());
        let mut out = Vec::new();
        for p in s.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            it.more(&out)?;
            out.push(unform(it, k)?);
            it.more(&out)?;
            out.push(unform(it, v)?);
        }
        Ok(it.new_array(out))
    }),
    Def("writeForm", 1, |it, _, a| {
        let mut out = String::new();
        for (i, x) in it.list(arg(a, 0))?.into_iter().enumerate() {
            let s = it.to_str(&x)?;
            it.tick()?;
            it.fits(out.len() + s.bytes() * 3 + 1)?;
            if i > 0 {
                out.push(if i % 2 == 0 { '&' } else { '=' });
            }
            form_urlencode(&mut out, &outside(s.as_str().into()));
        }
        Ok(out.into())
    }),
    Def("resolve", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(it.host.resolve(s.as_str()).map_or(Value::Undef, |u| u.as_string().into())) }),
    Def("originOf", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(Url::parse(s.as_str()).map_or("null".into(), |u| u.origin()).into()) }),
    Def("setQuery", 2, |it, _, a| {
        let s = it.arg_str(a, 1)?;
        if let Some(Kind::Host(x)) = arg(a, 0).obj().map(|o| &mut it.heap[o].kind) {
            if let Ex::Url(u) = &mut **x {
                u.set_query(Some(s.as_str()).filter(|s| !s.is_empty()));
            }
        }
        Ok(Value::Undef)
    }),
    Def("blobPut", 2, |it, _, a| {
        let (kind, b, own) = (it.arg_str(a, 0)?, bytes(it, a, 1)?, it.host.origin());
        Ok(it.keep_blob(&own, kind.as_str(), b).into())
    }),
    Def("blobGet", 1, |it, _, a| {
        let s = it.arg_str(a, 0)?;
        let n = it.host.blobs.get(s.as_str()).map_or(0, |b| b.1.len());
        it.room(n, "memoria esaurita")?;
        let Some((kind, b)) = it.host.blobs.get(s.as_str()).cloned() else { return Ok(Value::Undef) };
        let b = it.new_view(typed::U8, b);
        Ok(it.new_array(alloc::vec![kind.into(), b]))
    }),
    // campi di un modulo: nome, valore e, per i file, il campo
    Def("entries", 2, |it, _, a| {
        let (f, by) = (it.arg_node(a, 0)?, it.node_of(arg(a, 1)));
        let mut out = Vec::new();
        for (k, v, n) in it.host.doc.entries(f, by) {
            let file = it.host.doc.element(n).is_some_and(|e| e.is_html("input") && crate::field::kind(e) == "file");
            out.extend([k.into(), v.into(), if file { it.wrap(n).into() } else { Value::Null }]);
        }
        Ok(it.new_array(out))
    }),
    // i file scelti in un campo: nome, tipo e byte, o solo i nomi
    Def("chosen", 2, |it, _, a| {
        let (n, names) = (it.arg_node(a, 0)?, truthy(arg(a, 1)));
        if names {
            let v = it.host.files.get(&n).into_iter().flatten().map(|f| Value::from(&*f.0)).collect();
            return Ok(it.new_array(v));
        }
        let mut out = Vec::new();
        for (name, kind, b) in it.host.files.get(&n).cloned().unwrap_or_default() {
            let b = it.new_view(typed::U8, b);
            it.hold(&b);
            out.extend([name.into(), kind.into(), b]);
        }
        Ok(it.new_array(out))
    }),
    // finestra
    Def("media", 1, |it, _, a| {
        let (s, v) = (it.arg_str(a, 0)?, it.host.viewport);
        Ok((s.as_str().trim().is_empty() || media_matches(&parse_values(it.host.css(s.as_str())), Viewport { width: v.0, height: v.1 })).into())
    }),
    Def("supports", 1, style::supports),
    Def("size", 0, |it, _, _| { let v = it.host.viewport; Ok(it.new_array(alloc::vec![Value::num(v.0 as f64), Value::num(v.1 as f64)])) }),
    Def("online", 0, |it, _, _| Ok(it.host.online.into())),
    Def("visit", 3, |it, _, a| {
        let (state, replace) = (arg(a, 0).clone(), truthy(arg(a, 2)));
        let u = if arg(a, 1).is_nil() { Url::parse(&it.host.url).ok() } else { let s = it.arg_str(a, 1)?; it.host.resolve(s.as_str()) };
        match u {
            Some(u) if u.origin() == it.host.origin() => {
                it.room(u.size() * 3, "memoria esaurita")?;
                it.new_spot(u.as_string(), state, replace);
            }
            u => return it.dom_error("SecurityError", &brief!("Failed to execute '{}' on 'History': A history state object with URL '{}' cannot be created in a document with origin '{}' and URL '{}'.", if replace { "replaceState" } else { "pushState" }, u.map_or_else(|| arg(a, 1).str().map_or(String::new(), |s| s.as_str().into()), |u| u.as_string()), it.host.origin(), it.host.url)),
        }
        Ok(Value::Undef)
    }),
    Def("state", 0, |it, _, _| Ok(it.host.past[it.host.here].state.clone())),
    Def("depth", 0, |it, _, _| Ok((it.host.before + it.host.past.len() + it.host.after).into())),
    Def("step", 1, |it, _, a| { let n = it.to_num(arg(a, 0))?; it.host.go = Some(if n == 0.0 || n.is_nan() { Go::Reload } else { Go::Step(n as i32) }); Ok(Value::Undef) }),
    Def("ownScroll", 1, |it, _, a| { if let Some(v) = a.first() { it.host.own_scroll = truthy(v) } Ok(it.host.own_scroll.into()) }),
    Def("random", 1, |it, _, a| { let n = it.to_num(arg(a, 0))?; let b = random(it, n as usize); Ok(it.new_view(typed::U8, b)) }),
    Def("uuid", 0, |it, _, _| Ok(uuid(it).into())),
    Def("digest", 2, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(sha::digest(s.as_str(), it.bytes_of(arg(a, 1)).unwrap_or(&[])).map_or(Value::Undef, |b| it.new_view(typed::U8, b))) }),
    // il testo scelto in un campo (`null` = non è un campo), e come cambiarlo
    Def("marked", 1, |it, _, a| Ok(match it.node_of(arg(a, 0)).filter(|n| it.host.doc.element(*n).is_some_and(crate::field::typed)) {
        Some(n) if it.host.doc.element(n).is_some_and(|e| crate::field::kind(e) == "password") => "".into(),
        Some(n) => {
            let (s, t) = (form::selection(it, n), it.host.doc.written(n));
            t[crate::layout::byte(&t, s.0)..crate::layout::byte(&t, s.1)].into()
        }
        None => Value::Null,
    })),
    Def("write", 3, |it, _, a| {
        let (n, s, ty) = (it.arg_node(a, 0)?, it.arg_str(a, 1)?, it.arg_str(a, 2)?);
        it.put_chosen(n, s.as_str(), ty.as_str());
        Ok(Value::Undef)
    }),
    Def("copy", 1, |it, _, a| { it.host.clip = Some(outside(it.arg_str(a, 0)?.as_str().into())); Ok(Value::Undef) }),
    // il testo scelto: nodo e posto da cui comincia, nodo e posto in cui finisce
    Def("selected", 1, |it, _, a| {
        let v = if arg(a, 0).is_nil() { Vec::new() } else { it.list(&a[0])? };
        let at = |i: usize| Some((it.node_of(v.get(i)?)?, v.get(i + 1)?.as_num()? as usize));
        it.host.chosen = at(0).zip(at(2)).map(|(a, b)| [a, b]);
        Ok(Value::Undef)
    }),
    // misure: quanto si vede di un elemento, il suo contenuto, un pezzo di testo
    Def("wake", 0, |it, _, _| { it.host.awake = true; Ok(Value::Undef) }),
    Def("meet", 3, |it, _, a| {
        let (n, root, m) = (it.arg_node(a, 0)?, it.node_of(arg(a, 1)), it.list(arg(a, 2))?);
        let m: Vec<f64> = m.iter().map(|v| v.as_num().unwrap_or(0.0)).collect();
        let (all, seen, area) = it.meet(n, root, &m);
        let part = seen.unwrap_or_default();
        let v = [all, part, area].into_iter().flat_map(|r| [r.x, r.y, r.w, r.h]).map(|x| Value::num(x as f64));
        let v = core::iter::once(Value::Int(seen.is_some() as i32)).chain(v).collect();
        Ok(it.new_array(v))
    }),
    Def("measure", 1, |it, _, a| { let n = it.arg_node(a, 0)?; let v = it.sizes(n).map(|x| Value::num(x as f64)).to_vec(); Ok(it.new_array(v)) }),
    Def("textRects", 3, |it, _, a| {
        let n = it.arg_node(a, 0)?;
        let Some(p) = it.host.doc.parent(n) else { return Ok(it.new_array(Vec::new())) };
        let r = it.rect(p);
        let r = it.new_rect(r)?;
        Ok(it.new_array(alloc::vec![r]))
    }),
    Def("svgBox", 1, |it, _, a| { let n = it.arg_node(a, 0)?; let b = it.drawn(n, false).map_or([0.0; 4], |d| d.1); Ok(it.new_array(b.map(|x| Value::num(x as f64)).to_vec())) }),
    Def("svgMatrix", 2, |it, _, a| { let n = it.arg_node(a, 0)?; let m = it.drawn(n, truthy(arg(a, 1))).map_or(crate::raster::ID, |d| d.0); Ok(it.new_array(m.map(|x| Value::num(x as f64)).to_vec())) }),
    // un contorno come punti in fila; fra un pezzo e l'altro due NaN
    Def("flatPath", 1, |it, _, a| {
        let n = it.arg_node(a, 0)?;
        let path = it.drawn(n, false).and_then(|d| d.2).or_else(|| it.host.attr(n, "d").map(|d| crate::svg::path::parse(d, it.host.limit))).unwrap_or_default();
        it.room(path.cost() * 6, "path too long")?;
        let mut v: Vec<Value> = Vec::new();
        for p in path.flatten(64.0) {
            if !v.is_empty() {
                v.extend([Value::Num(f64::NAN), Value::Num(f64::NAN)]);
            }
            v.extend(p.pts.iter().chain(p.pts.first().filter(|_| p.closed)).flat_map(|p| [Value::num(p.0 as f64), Value::num(p.1 as f64)]));
        }
        Ok(it.new_array(v))
    }),
    // elementi della pagina con una classe loro
    Def("define", 5, |it, _, a| {
        let (name, v, base) = (it.arg_str(a, 0)?, it.list(arg(a, 2))?, it.arg_str(a, 4)?);
        let mut attrs = Vec::new();
        for x in it.list(arg(a, 3))? {
            let s = it.to_str(&x)?;
            it.fits(s.bytes())?;
            attrs.push(s.as_str().into());
        }
        let Value::Obj(ctor) = arg(a, 1) else { return Ok(Value::Undef) };
        let call = |i: usize| v.get(i).cloned().unwrap_or_default();
        it.host.custom.insert(name.as_str().into(), node::Custom { base: base.as_str().into(), ctor: *ctor, calls: [call(0), call(1), call(2)], attrs });
        let v: Vec<NodeId> = it.host.doc.walk(Document::ROOT).filter(|n| it.host.doc.element(*n).is_some_and(|e| e.name == base.as_str())).collect();
        v.into_iter().for_each(|n| it.make_custom(n));
        it.done()
    }),
    Def("defined", 1, |it, _, a| { let s = it.arg_str(a, 0)?; Ok(it.host.custom.get(s.as_str()).map_or(Value::Undef, |c| c.ctor.into())) }),
    Def("upgrade", 1, |it, _, a| { let n = it.arg_node(a, 0)?; it.make_all(n); it.done() }),
    // fogli di stile: il testo di un `<style>` o `<link>` (niente = quelli aggiunti al documento), e le sue regole
    Def("sheetText", 1, |it, _, a| {
        let n = it.node_of(arg(a, 0)).unwrap_or(Document::ROOT);
        if a.len() > 1 {
            let s = it.arg_str(a, 1)?;
            it.host.doc.sheets.insert(n, s);
            it.host.touch();
            return Ok(Value::Undef);
        }
        let Some(t) = it.host.sheet_text(n) else { return Ok(Value::Undef) };
        // resta da parte: uno script lo chiede a ogni regola che guarda
        it.host.doc.sheets.insert(n, t.clone());
        Ok(t.into())
    }),
    Def("fonting", 0, |it, _, _| { it.host.layout(); Ok((it.host.load.fonting() || !it.host.show.images.fonts.wanted().is_empty()).into()) }),
    Def("rules", 1, |it, _, a| {
        let s = it.arg_str(a, 0)?;
        it.fits(s.bytes() * 2)?;
        it.host.doc.toil(s.units() / 8);
        let s = s.as_str();
        let v = rules(s).flat_map(|(a, b, c)| [clean(&s[a..b.unwrap_or(c)]).into(), b.map_or(Value::Null, |b| s[b + 1..c].trim().into())]).collect();
        Ok(it.new_array(v))
    }),
    // il testo di un foglio con una regola in più al posto `i`, o senza quella che c'è
    Def("ruled", 3, |it, _, a| {
        let (s, i) = (it.arg_str(a, 0)?, arg(a, 1).as_num().unwrap_or(0.0) as usize);
        let new = arg(a, 2).str().cloned();
        it.fits((s.bytes() + new.as_ref().map_or(0, |n| n.bytes())) * 2)?;
        it.host.doc.toil(s.bytes() / 32);
        let s = s.as_str();
        let (from, to) = rules(s).nth(i).map_or((s.len(), s.len()), |r| (r.0, (r.2 + 1).min(s.len())));
        Ok([&s[..from], new.as_ref().map_or("", |n| n.as_str()), &s[if new.is_some() { from } else { to }..]].concat().into())
    }),
    // chiama una funzione a ogni cambio dello `style` di un elemento
    Def("watchStyle", 2, |it, _, a| {
        let n = it.arg_node(a, 0)?;
        let o = it.wrap(n);
        it.host.set_mark(n, RULE, true);
        it.set_slot(o, "rule", arg(a, 1).clone());
        Ok(Value::Undef)
    }),
    Def("fontFace", 1, |it, _, a| { let s = it.arg_str(a, 0)?; it.fits(it.host.show.faces.len() + s.bytes())?; it.host.show.faces += s.as_str(); it.host.show.renew = true; it.host.touch(); Ok(Value::Undef) }),
    // documenti e pezzi di HTML letti da un testo
    Def("parse", 2, |it, _, a| {
        let (s, xml) = (it.arg_str(a, 0)?, truthy(arg(a, 1)));
        it.fits(s.units() * 8)?;
        let (mut tmp, work) = crate::html::read(s.as_str(), false, it.limit().free);
        it.host.doc.toil(work);
        if tmp.short {
            it.stop(FULL)?;
        }
        let top = tmp.find("body").filter(|_| xml).unwrap_or(Document::ROOT);
        let v = node::adopt(&mut tmp, top, &mut it.host.doc);
        it.host.quiet(&v);
        Ok(it.loose(v, NodeData::Document, if xml { "XMLDocument" } else { "HTMLDocument" }))
    }),
    Def("fragment", 2, |it, _, a| {
        let (s, ctx) = (it.arg_str(a, 0)?, it.node_of(arg(a, 1)));
        it.fits(s.units() * 8)?;
        let v = it.parse_html(ctx.unwrap_or(Document::ROOT), s.as_str())?;
        Ok(it.loose(v, NodeData::DocumentFragment, "DocumentFragment"))
    }),
    Def("html", 1, |it, _, a| { let n = it.arg_node(a, 0)?; let mut s = String::new(); node::serialize(&it.host.doc, n, &mut s); Ok(s.into()) }),
    Def("credential", 2, |it, _, a| webauthn::ask(it, truthy(arg(a, 0)), arg(a, 1))),
];

impl Interp {
    /// Tiene dei byte sotto un indirizzo `blob:` di quell'origine.
    pub fn keep_blob(&mut self, origin: &str, kind: &str, b: Vec<u8>) -> String {
        let url = format!("blob:{origin}/{}", uuid(self));
        self.host.blobs.insert(url.clone(), (kind.into(), b));
        url
    }
    /// Un frammento o un documento con questi figli, che si presenta come `face`.
    fn loose(&mut self, v: Vec<NodeId>, kind: NodeData, face: &str) -> Value {
        let f = self.host.doc.create(kind);
        for n in v {
            self.host.doc.nodes[n].parent = Some(f);
            self.host.doc.nodes[f].children.push(n);
        }
        let o = self.wrap(f);
        self.heap[o].proto = Some(self.face(face));
        o.into()
    }
}

/// Byte a caso: dal sistema, se li dà.
pub fn random(it: &mut Interp, n: usize) -> Vec<u8> {
    let mut b = alloc::vec![0; n.min(65_536)];
    match it.host.random {
        Some(f) => f(&mut b),
        None => b.iter_mut().for_each(|b| {
            it.rng = it.rng.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            *b = (it.rng >> 56) as u8;
        }),
    }
    b
}
fn uuid(it: &mut Interp) -> String {
    let mut b = random(it, 16);
    (b[6], b[8]) = (b[6] & 15 | 64, b[8] & 63 | 128);
    let s: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &s[..8], &s[8..12], &s[12..16], &s[16..20], &s[20..])
}

/// Le regole in cima a un foglio: dove comincia ognuna, dove si apre la graffa (`None` per chi non ne ha, come `@import`)
/// e dove si chiude. In fondo al testo si chiude tutto da sé.
fn rules(css: &str) -> impl Iterator<Item = (usize, Option<usize>, usize)> + '_ {
    let (b, mut i) = (css.as_bytes(), 0);
    core::iter::from_fn(move || {
        let (from, mut deep, mut open, mut head) = (i, 0, None, 0);
        while i < b.len() {
            let c = b[i];
            i += 1;
            if c == b'/' && b.get(i) == Some(&b'*') {
                i = css[i + 1..].find("*/").map_or(b.len(), |e| i + e + 3);
                continue;
            }
            if head == 0 && !c.is_ascii_whitespace() {
                head = c;
            }
            match c {
                b'\\' => i += 1,
                b'"' | b'\'' => {
                    while i < b.len() && b[i] != c {
                        i += 1 + (b[i] == b'\\') as usize;
                    }
                    i += 1;
                }
                b'{' => {
                    open = open.or(Some(i - 1));
                    deep += 1;
                }
                b'}' if deep > 0 => {
                    deep -= 1;
                    if deep == 0 {
                        return Some((from, open, i - 1));
                    }
                }
                b';' if deep == 0 && head == b'@' => return Some((from, None, i - 1)),
                _ => {}
            }
        }
        i = b.len();
        (open.is_some() || head == b'@').then_some((from, open, i))
    })
}

/// Senza commenti e spazi intorno.
fn clean(s: &str) -> String {
    let (mut t, mut rest) = (String::new(), s);
    while let Some(i) = rest.find("/*") {
        t += &rest[..i];
        rest = rest[i..].find("*/").map_or("", |e| &rest[i + e + 2..]);
    }
    (t + rest).trim().to_string()
}
