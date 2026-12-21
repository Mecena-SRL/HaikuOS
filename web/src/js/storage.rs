//! Memoria dei siti vista dagli script: `localStorage`/`sessionStorage`, Cache API (`caches`),
//! `navigator.serviceWorker`, `navigator.onLine`, `Response`/`Request`. I dati stanno nel `Browser`
//! (vedi `crate::storage`); l'interprete tiene solo i blocchi della propria origine.
use super::{fetch, Interp, Kind, Native, Res, Value};
use crate::storage::{secure_origin, Cached, Shared, Worker, QUOTA_CACHE, QUOTA_LOCAL};
use crate::url::Url;
use alloc::string::String;
use alloc::vec::Vec;

const METHODS: &[&str] = &["getItem", "setItem", "removeItem", "clear", "key"];

fn block(it: &Interp, sess: bool) -> Option<Shared> {
    if sess { it.session.clone() } else { it.store.clone() }
}

fn is_sess(this: &Value) -> bool {
    matches!(this, Value::Obj(o) if matches!(o.borrow().kind, Kind::Storage(true)))
}

/// `storage[chiave]` per chiavi che non sono metodi (e `length`).
pub fn prop_get(it: &mut Interp, sess: bool, key: &str) -> Option<Value> {
    let b = block(it, sess)?;
    let b = b.borrow();
    if key == "length" {
        return Some(Value::Num(b.local.len() as f64));
    }
    if METHODS.contains(&key) {
        return None;
    }
    b.local.iter().find(|(k, _)| k == key).map(|(_, v)| Interp::str(v))
}

pub fn prop_put(it: &mut Interp, sess: bool, key: &str, v: &Value) -> Option<Result<(), Value>> {
    if METHODS.contains(&key) || key == "length" {
        return Some(Ok(()));
    }
    let v = it.to_str(v);
    Some(v.and_then(|v| set(it, sess, key, &v)))
}

fn set(it: &mut Interp, sess: bool, k: &str, v: &str) -> Result<(), Value> {
    let Some(b) = block(it, sess) else { return Ok(()) };
    let mut b = b.borrow_mut();
    let old = b.local.iter().find(|x| x.0 == k).map_or(0, |x| x.1.len());
    if b.local_size() - old + v.len() + if old == 0 { k.len() } else { 0 } > QUOTA_LOCAL {
        drop(b);
        return Err(it.err("QuotaExceededError", "Il limite di 5 MB per questo sito è stato superato"));
    }
    match b.local.iter_mut().find(|x| x.0 == k) {
        Some(x) => x.1 = v.into(),
        None => b.local.push((k.into(), v.into())),
    }
    Ok(())
}

fn arg(it: &mut Interp, a: &[Value], i: usize) -> Result<String, Value> {
    match a.get(i) {
        Some(v) => it.to_str(v),
        None => Ok(String::from("undefined")),
    }
}

fn m_get(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let k = arg(it, a, 0)?;
    let b = block(it, is_sess(t));
    Ok(b.and_then(|b| b.borrow().local.iter().find(|x| x.0 == k).map(|x| Interp::str(&x.1))).unwrap_or(Value::Null))
}

fn m_set(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (k, v) = (arg(it, a, 0)?, arg(it, a, 1)?);
    set(it, is_sess(t), &k, &v).map(|_| Value::Undef)
}

fn m_remove(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let k = arg(it, a, 0)?;
    if let Some(b) = block(it, is_sess(t)) {
        b.borrow_mut().local.retain(|x| x.0 != k);
    }
    Ok(Value::Undef)
}

fn m_clear(it: &mut Interp, t: &Value, _a: &[Value]) -> Res {
    if let Some(b) = block(it, is_sess(t)) {
        b.borrow_mut().local.clear();
    }
    Ok(Value::Undef)
}

fn m_key(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let n = match a.first() {
        Some(v) => it.to_num(v),
        None => 0.0,
    };
    Ok(block(it, is_sess(t)).and_then(|b| b.borrow().local.get(n as usize).map(|x| Interp::str(&x.0))).filter(|_| n >= 0.0).unwrap_or(Value::Null))
}

// --- Cache API e worker: primitive native per il codice JS di `storage.js` ----------------------

fn store(it: &mut Interp) -> Result<Shared, Value> {
    it.store.clone().ok_or_else(|| it.err("SecurityError", "origine senza memoria"))
}

/// Indirizzo assoluto rispetto alla pagina, senza frammento.
fn h_abs(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let u = arg(it, a, 0)?;
    let base = Url::parse(&alloc::format!("{}/", it.origin)).ok();
    match Url::parse_with_base(&u, base.as_ref()) {
        Ok(mut u) if matches!(u.scheme(), "http" | "https") => {
            u.set_fragment(None);
            Ok(Interp::str(&u.as_string()))
        }
        _ => Err(it.err("TypeError", "indirizzo non valido")),
    }
}

fn h_resp(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let body = arg(it, a, 0)?;
    let st = a.get(1).map_or(200.0, |v| it.to_num(v)) as u16;
    let mut hs = Vec::new();
    if let Some(h @ Value::Obj(ho)) = a.get(2) {
        for k in it.own_keys(ho) {
            let v = it.get(h, &k)?;
            hs.push((String::from(&*k), it.to_str(&v)?));
        }
    }
    Ok(fetch::make_response(it, st, "", hs, &body))
}

fn cache_idx(o: &mut crate::storage::Origin, name: &str, create: bool) -> Option<usize> {
    let i = o.caches.iter().position(|c| c.0 == name);
    if i.is_none() && create {
        o.caches.push((name.into(), Vec::new()));
        return Some(o.caches.len() - 1);
    }
    i
}

fn h_copen(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (s, n) = (store(it)?, arg(it, a, 0)?);
    cache_idx(&mut s.borrow_mut(), &n, true);
    Ok(Value::Undef)
}

fn h_cdrop(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (s, n) = (store(it)?, arg(it, a, 0)?);
    let mut o = s.borrow_mut();
    let had = o.caches.len();
    o.caches.retain(|c| c.0 != n);
    Ok(Value::Bool(o.caches.len() != had))
}

fn h_cnames(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    let s = store(it)?;
    let v = s.borrow().caches.iter().map(|c| Interp::str(&c.0)).collect();
    Ok(it.new_array(v))
}

fn h_cput(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (s, n, url) = (store(it)?, arg(it, a, 0)?, arg(it, a, 1)?);
    let r = a.get(2).cloned().unwrap_or(Value::Undef);
    let Some((status, _, headers, body)) = fetch::parts(it, &r) else { return Err(it.err("TypeError", "serve una Response")) };
    let mut o = s.borrow_mut();
    let size = o.cache_size();
    let i = cache_idx(&mut o, &n, true).unwrap_or(0);
    let old = o.caches[i].1.iter().find(|e| e.url == url).map_or(0, |e| e.body.len() + e.url.len());
    if size - old + body.len() + url.len() > QUOTA_CACHE {
        drop(o);
        return Err(it.err("QuotaExceededError", "Cache piena per questo sito"));
    }
    let e = Cached { url: url.clone(), status, headers, body };
    let v = &mut o.caches[i].1;
    match v.iter_mut().find(|x| x.url == url) {
        Some(x) => *x = e,
        None => v.push(e),
    }
    Ok(Value::Undef)
}

/// Risposta salvata come oggetto, per una cache (`undefined` = la prima che la ha).
pub fn cached(it: &mut Interp, name: Option<&str>, url: &str) -> Option<Value> {
    let s = it.store.clone()?;
    let e = {
        let o = s.borrow();
        o.caches.iter().filter(|c| name.is_none_or(|n| c.0 == n)).find_map(|c| c.1.iter().find(|e| e.url == url).cloned())?
    };
    Some(fetch::make_response(it, e.status, &e.url, e.headers, &e.body))
}

fn h_cget(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let name = match a.first() {
        Some(Value::Str(s)) => Some(String::from(&**s)),
        _ => None,
    };
    let url = arg(it, a, 1)?;
    Ok(cached(it, name.as_deref(), &url).unwrap_or(Value::Undef))
}

fn h_cdel(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (s, n, url) = (store(it)?, arg(it, a, 0)?, arg(it, a, 1)?);
    let mut o = s.borrow_mut();
    let Some(i) = cache_idx(&mut o, &n, false) else { return Ok(Value::Bool(false)) };
    let before = o.caches[i].1.len();
    o.caches[i].1.retain(|e| e.url != url);
    Ok(Value::Bool(o.caches[i].1.len() != before))
}

fn h_ckeys(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (s, n) = (store(it)?, arg(it, a, 0)?);
    let v = s.borrow().caches.iter().find(|c| c.0 == n).map(|c| c.1.iter().map(|e| Interp::str(&e.url)).collect()).unwrap_or_default();
    Ok(it.new_array(v))
}

const MAX_WORKER: usize = 512 * 1024;

/// `register`: controlla origine sicura, stessa origine, ambito sotto la cartella dello script.
fn h_swreg(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (url, text) = (arg(it, a, 0)?, arg(it, a, 2)?);
    let s = store(it)?;
    let deny = |it: &mut Interp, m: &str| Err(it.err("SecurityError", m));
    if !secure_origin(&it.origin) {
        return deny(it, "i service worker richiedono https (o localhost)");
    }
    let Ok(script) = Url::parse(&url) else { return deny(it, "indirizzo non valido") };
    if script.origin() != it.origin {
        return deny(it, "lo script deve avere la stessa origine della pagina");
    }
    if text.len() > MAX_WORKER {
        return deny(it, "script troppo grande");
    }
    let path = script.path();
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let scope = match a.get(1) {
        Some(Value::Str(sc)) => match Url::parse_with_base(sc, Some(&script)) {
            Ok(u) if u.origin() == it.origin => u.path(),
            _ => return deny(it, "ambito non valido"),
        },
        _ => String::from(dir),
    };
    if !scope.starts_with(dir) {
        return deny(it, "l'ambito deve stare sotto la cartella dello script");
    }
    let mut o = s.borrow_mut();
    o.workers.retain(|w| w.scope != scope);
    o.workers.push(Worker { scope: scope.clone(), script: text, ready: false });
    Ok(Interp::str(&scope))
}

fn h_swunreg(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (s, sc) = (store(it)?, arg(it, a, 0)?);
    let mut o = s.borrow_mut();
    let n = o.workers.len();
    o.workers.retain(|w| w.scope != sc);
    Ok(Value::Bool(o.workers.len() != n))
}

/// Ambito del worker più specifico dell'origine (`undefined` se nessuno).
fn h_swscope(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    let s = store(it)?;
    let o = s.borrow();
    Ok(o.workers.iter().filter(|w| w.ready).max_by_key(|w| w.scope.len()).map_or(Value::Undef, |w| Interp::str(&w.scope)))
}

fn get_online(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    Ok(Value::Bool(it.online))
}

fn storage_obj(it: &mut Interp, sess: bool) -> Value {
    let o = it.new_obj();
    if let Value::Obj(r) = &o {
        r.borrow_mut().kind = Kind::Storage(sess);
    }
    for (k, f) in [("getItem", m_get as Native), ("setItem", m_set), ("removeItem", m_remove), ("clear", m_clear), ("key", m_key)] {
        // direttamente nelle proprietà: `put` su uno Storage scriverebbe una chiave
        let fv = it.make_fn(f);
        if let Value::Obj(r) = &o {
            r.borrow_mut().props.push((k.into(), fv));
        }
    }
    o
}

fn global(it: &mut Interp, name: &str, v: Value) {
    it.global.declare(name, v.clone(), true);
    if let Some(w) = it.global.get("window") {
        let _ = it.put(&w, name, v);
    }
}

fn setup(it: &mut Interp, store: Shared, session: Shared, online: bool, worker: bool) {
    it.store = Some(store);
    it.session = Some(session);
    it.online = online;
    let hk = it.new_obj();
    let fns: [(&str, Native); 12] = [("abs", h_abs), ("resp", h_resp), ("copen", h_copen), ("cdrop", h_cdrop), ("cnames", h_cnames), ("cput", h_cput), ("cget", h_cget), ("cdel", h_cdel), ("ckeys", h_ckeys), ("swreg", h_swreg), ("swunreg", h_swunreg), ("swscope", h_swscope)];
    for (k, f) in fns {
        let fv = it.make_fn(f);
        let _ = it.put(&hk, k, fv);
    }
    let _ = it.put(&hk, "secure", Value::Bool(secure_origin(&it.origin)));
    let _ = it.put(&hk, "worker", Value::Bool(worker));
    it.global.declare("__hk", hk, true);
    if !worker {
        let (l, s) = (storage_obj(it, false), storage_obj(it, true));
        global(it, "localStorage", l);
        global(it, "sessionStorage", s);
    }
    let nav = it.global.get("navigator").unwrap_or_else(|| it.new_obj());
    let g = it.make_fn(get_online);
    if let Value::Obj(n) = &nav {
        it.define_accessor(n, "onLine", Some(g), None);
    }
    global(it, "navigator", nav);
    if let Err(e) = it.eval_source(include_str!("storage.js")) {
        it.log.push(alloc::format!("storage.js: {e}"));
    }
}

/// Dà alla pagina viva la memoria della sua origine e della sua scheda (chiamare prima degli script).
pub fn attach(it: &mut Interp, store: Shared, session: Shared) {
    let online = store.borrow().online;
    setup(it, store, session, online, false);
}

/// Ambiente del service worker: niente DOM né `localStorage`, `self` e gli eventi `install`/`activate`/`fetch`.
pub fn attach_worker(it: &mut Interp, store: Shared) {
    let online = store.borrow().online;
    let sess = crate::storage::new_shared("");
    setup(it, store, sess, online, true);
}

/// Legge `manifest.json` (già scaricato) in un oggetto: nome, start_url, colori, icone.
pub fn parse_manifest(json: &str, base: &Url) -> Option<crate::storage::Manifest> {
    let mut it = Interp::new();
    let v = super::builtins::json_parse(&mut it, &Value::Undef, &[Interp::str(json)]).ok()?;
    let s = |it: &mut Interp, o: &Value, k: &str| match it.get(o, k) {
        Ok(Value::Str(x)) => Some(String::from(&*x)),
        _ => None,
    };
    let abs = |u: &str| Url::parse_with_base(u, Some(base)).ok().map(|u| u.as_string());
    let mut m = crate::storage::Manifest::default();
    m.short_name = s(&mut it, &v, "short_name").unwrap_or_default();
    m.name = s(&mut it, &v, "name").unwrap_or_else(|| m.short_name.clone());
    if m.short_name.is_empty() {
        m.short_name = m.name.clone();
    }
    // start_url e scope devono stare sulla stessa origine del manifest
    let same = |u: String| Url::parse(&u).ok().filter(|x| x.origin() == base.origin()).map(|_| u);
    m.start_url = s(&mut it, &v, "start_url").and_then(|u| abs(&u)).and_then(same).unwrap_or_default();
    m.scope = s(&mut it, &v, "scope").and_then(|u| abs(&u)).and_then(same).unwrap_or_default();
    m.theme_color = s(&mut it, &v, "theme_color");
    m.background_color = s(&mut it, &v, "background_color");
    m.display = s(&mut it, &v, "display").unwrap_or_else(|| "browser".into());
    let icons = it.get(&v, "icons").ok()?;
    if let Ok(list) = it.iterate(&icons) {
        for i in list.into_iter().take(16) {
            if let Some(src) = s(&mut it, &i, "src").and_then(|u| abs(&u)) {
                let (sizes, ty) = (s(&mut it, &i, "sizes").unwrap_or_default(), s(&mut it, &i, "type").unwrap_or_default());
                m.icons.push(crate::storage::Icon { src, sizes, kind: ty });
            }
        }
    }
    Some(m)
}
