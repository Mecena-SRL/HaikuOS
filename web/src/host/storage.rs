//! Gli archivi dei siti visti dagli script: `localStorage` e `sessionStorage`, e le funzioni su cui `storage.js`
//! costruisce la Cache API e i service worker. I dati stanno nel Browser (`crate::storage`): qui c'è solo il blocco
//! dell'origine della pagina.
use super::*;
use crate::storage::{secure_origin, Cached, Origin, Shared, Worker, ACTIVE, QUOTA_CACHE, QUOTA_LOCAL};
use crate::url::Url;

/// `localStorage`, o `sessionStorage`.
pub fn area(it: &mut Interp, session: bool) -> Res {
    if block(it, session).is_none() {
        return it.dom_error("SecurityError", "Failed to read the 'localStorage' property from 'Window': Access is denied for this document.");
    }
    Ok(it.once(it.global, if session { "sessionStorage" } else { "localStorage" }, |it| it.new_ex("Storage", Ex::Store(session)).into()))
}
fn block(it: &Interp, session: bool) -> Option<Shared> {
    if session { it.host.session.clone() } else { it.host.store.clone() }
}
fn this(it: &mut Interp, t: &Value) -> Result<Shared, Value> {
    match it.ex(t) {
        Some(Ex::Store(s)) => block(it, *s),
        _ => None,
    }
    .map_or_else(|| it.fail("TypeError", "Illegal invocation"), Ok)
}
fn put(it: &mut Interp, b: &Shared, k: &str, v: &str) -> Result<(), Value> {
    let mut o = b.borrow_mut();
    let old = o.local.iter().position(|x| x.0 == k);
    if o.local_size() + v.len() + old.map_or(k.len(), |_| 0) - old.map_or(0, |i| o.local[i].1.len()) > QUOTA_LOCAL {
        drop(o);
        return it.dom_error("QuotaExceededError", &brief!("Failed to execute 'setItem' on 'Storage': Setting the value of '{k}' exceeded the quota."));
    }
    match old {
        Some(i) => o.local[i].1 = v.into(),
        None => o.local.push((k.into(), v.into())),
    }
    Ok(())
}
pub static STORE: &[Def] = &[
    Def("get length", 0, |it, t, _| { let b = this(it, t)?; let n = b.borrow().local.len(); Ok(n.into()) }),
    Def("key", 1, |it, t, a| { let (b, i) = (this(it, t)?, it.to_num(arg(a, 0))?); let k = b.borrow().local.get(i as usize).map(|x| Value::from(&*x.0)); Ok(k.unwrap_or(Value::Null)) }),
    Def("getItem", 1, |it, t, a| { let (b, k) = (this(it, t)?, it.arg_str(a, 0)?); let v = b.borrow().local.iter().find(|x| x.0 == k.as_str()).map(|x| Value::from(&*x.1)); Ok(v.unwrap_or(Value::Null)) }),
    Def("setItem", 2, |it, t, a| { let (b, k, v) = (this(it, t)?, it.arg_str(a, 0)?, it.arg_str(a, 1)?); put(it, &b, k.as_str(), v.as_str())?; Ok(Value::Undef) }),
    Def("removeItem", 1, |it, t, a| { let (b, k) = (this(it, t)?, it.arg_str(a, 0)?); b.borrow_mut().local.retain(|x| x.0 != k.as_str()); Ok(Value::Undef) }),
    Def("clear", 0, |it, t, _| { this(it, t)?.borrow_mut().local.clear(); Ok(Value::Undef) }),
];

/// `localStorage.nome`
impl Interp {
    fn store_of(&self, o: O) -> Option<Shared> {
        match self.ex(&o.into()) {
            Some(Ex::Store(s)) => block(self, *s),
            _ => None,
        }
    }
    pub fn store_own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        if k.is_sym() || matches!(k, Key::S(s) if self.taken(o, s)) {
            return Ok(None);
        }
        let (b, k) = (self.store_of(o), self.key_text(k));
        Ok(b.and_then(|b| b.borrow().local.iter().find(|x| x.0 == k).map(|x| (Value::from(&*x.1), WEC))))
    }
    pub fn store_set(&mut self, o: O, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        if k.is_sym() || matches!(k, Key::S(s) if self.taken(o, s)) {
            return Ok(None);
        }
        let (Some(b), k, v) = (self.store_of(o), self.key_text(k), self.to_str(v)?) else { return Ok(None) };
        put(self, &b, &k, v.as_str())?;
        Ok(Some(true))
    }
    pub fn store_del(&mut self, o: O, k: &Key) -> Result<Option<bool>, Value> {
        let (Some(b), k) = (self.store_of(o), self.key_text(k)) else { return Ok(None) };
        b.borrow_mut().local.retain(|x| x.0 != k);
        Ok(Some(true))
    }
    pub fn store_keys(&mut self, o: O) -> Vec<Key> {
        let v: Vec<String> = self.store_of(o).map_or(Vec::new(), |b| b.borrow().local.iter().map(|x| x.0.clone()).collect());
        v.iter().map(|k| self.key(k)).collect()
    }
}

// ── Cache API e service worker ────────────────────────────────────────────────────────────────

fn store(it: &mut Interp) -> Result<Shared, Value> {
    match it.host.store.clone() {
        Some(s) => Ok(s),
        None => it.dom_error("SecurityError", "Access to storage is not allowed from this context."),
    }
}
fn list(o: &mut Origin, name: &str) -> Option<usize> {
    o.caches.iter().position(|c| c.0 == name)
}
/// Una risposta salvata: codice, motivo, indirizzo, intestazioni a coppie, byte.
fn answer(it: &mut Interp, c: Cached) -> Value {
    let h = c.headers.iter().flat_map(|h| [Value::from(&*h.0), Value::from(&*h.1)]).collect();
    let h = it.new_array(h);
    it.hold(&h);
    let b = it.new_view(typed::U8, c.body);
    it.hold(&b);
    it.new_array(alloc::vec![Value::Int(c.status as i32), "".into(), c.url.into(), h, b])
}
const MAX_WORKER: usize = 512 * 1024;

pub static TOOLS: &[Def] = &[
    Def("secure", 0, |it, _, _| Ok((it.host.store.is_some() && secure_origin(&it.host.origin())).into())),
    Def("cacheOpen", 1, |it, _, a| {
        let (s, n) = (store(it)?, it.arg_str(a, 0)?);
        let mut o = s.borrow_mut();
        if list(&mut o, n.as_str()).is_none() {
            if o.cache_size() + n.bytes() > QUOTA_CACHE {
                drop(o);
                return it.dom_error("QuotaExceededError", "Quota exceeded.");
            }
            o.caches.push((n.as_str().into(), Vec::new()));
        }
        Ok(Value::Undef)
    }),
    Def("cacheDrop", 1, |it, _, a| {
        let (s, n) = (store(it)?, it.arg_str(a, 0)?);
        let mut o = s.borrow_mut();
        let had = o.caches.len();
        o.caches.retain(|c| c.0 != n.as_str());
        Ok((o.caches.len() != had).into())
    }),
    Def("cacheNames", 0, |it, _, _| { let s = store(it)?; it.room(s.borrow().cache_size(), FULL)?; let v = s.borrow().caches.iter().map(|c| Value::from(&*c.0)).collect(); Ok(it.new_array(v)) }),
    // nome, indirizzo, codice, intestazioni, byte
    Def("cachePut", 5, |it, _, a| {
        let (s, n, url, status, h) = (store(it)?, it.arg_str(a, 0)?, it.arg_str(a, 1)?, it.to_num(arg(a, 2))?, it.list(arg(a, 3))?);
        let mut headers = Vec::new();
        for p in h.chunks_exact(2) {
            headers.push((it.to_str(&p[0])?.as_str().into(), it.to_str(&p[1])?.as_str().into()));
        }
        let e = Cached { url: url.as_str().into(), status: status as u16, headers, body: it.bytes_of(arg(a, 4)).map_or(Vec::new(), |b| b.to_vec()) };
        let mut o = s.borrow_mut();
        let Some(i) = list(&mut o, n.as_str()) else { return Ok(Value::Undef) };
        let (size, at) = (o.cache_size(), o.caches[i].1.iter().position(|x| x.url == e.url));
        if size + e.size() - at.map_or(0, |k| o.caches[i].1[k].size()) > QUOTA_CACHE {
            drop(o);
            return it.dom_error("QuotaExceededError", "Quota exceeded.");
        }
        match at {
            Some(k) => o.caches[i].1[k] = e,
            None => o.caches[i].1.push(e),
        }
        Ok(Value::Undef)
    }),
    // nome (niente = la prima che ce l'ha), indirizzo, e se la parte dopo `?` non conta
    Def("cacheGet", 3, |it, _, a| {
        let (s, name, url, loose) = (store(it)?, arg(a, 0).str().cloned(), it.arg_str(a, 1)?, truthy(arg(a, 2)));
        let bare = |u: &str| u.split('?').next().unwrap_or("").to_string();
        let same = |u: &str| u == url.as_str() || loose && bare(u) == bare(url.as_str());
        it.room(s.borrow().cache_size() * 2, FULL)?;
        let e = s.borrow().caches.iter().filter(|c| name.as_ref().is_none_or(|n| c.0 == n.as_str())).find_map(|c| c.1.iter().find(|e| same(&e.url)).cloned());
        Ok(e.map_or(Value::Undef, |e| answer(it, e)))
    }),
    Def("cacheDel", 2, |it, _, a| {
        let (s, n, url) = (store(it)?, it.arg_str(a, 0)?, it.arg_str(a, 1)?);
        let mut o = s.borrow_mut();
        let Some(i) = list(&mut o, n.as_str()) else { return Ok(false.into()) };
        let had = o.caches[i].1.len();
        o.caches[i].1.retain(|e| e.url != url.as_str());
        Ok((o.caches[i].1.len() != had).into())
    }),
    Def("cacheKeys", 1, |it, _, a| {
        let (s, n) = (store(it)?, it.arg_str(a, 0)?);
        it.room(s.borrow().cache_size(), FULL)?;
        let v = s.borrow().caches.iter().filter(|c| c.0 == n.as_str()).flat_map(|c| c.1.iter().map(|e| Value::from(&*e.url))).collect();
        Ok(it.new_array(v))
    }),
    // un worker nuovo: indirizzo dello script, ambito, testo, e se è un modulo. Torna l'ambito
    // indirizzo, ambito, testo, è un modulo, cartella permessa, è cambiato qualcosa che importa
    Def("workerAdd", 6, |it, _, a| {
        let (s, url, text) = (store(it)?, it.arg_str(a, 0)?, it.arg_str(a, 2)?);
        let own = it.host.origin();
        let script = Url::parse(url.as_str()).ok().filter(|u| u.origin() == own && secure_origin(&own));
        let Some(script) = script else { return it.dom_error("SecurityError", "Failed to register a ServiceWorker: The origin of the provided scriptURL does not match the current origin, or it is not secure.") };
        if text.units() > MAX_WORKER {
            return it.dom_error("SecurityError", "Failed to register a ServiceWorker: The script is too large.");
        }
        // vale solo per gli indirizzi sotto la cartella dello script, o sotto quella che dice il server
        let dir = script.join(it.arg_str(a, 4)?.as_str()).map_or(String::new(), |u| u.path());
        let scope = Url::parse(it.arg_str(a, 1)?.as_str()).ok().filter(|u| u.origin() == own).map(|u| u.path());
        let Some(scope) = scope.filter(|s| s.starts_with(&dir)) else { return it.dom_error("SecurityError", "Failed to register a ServiceWorker: The path of the provided scope is not under the max scope allowed.") };
        // quello che risponde adesso resta finché il nuovo non è pronto
        let mut o = s.borrow_mut();
        if truthy(arg(a, 5)) || !o.workers.iter().any(|w| w.scope == scope && w.script == text.as_str() && w.url == url.as_str()) {
            o.workers.retain(|w| w.scope != scope || w.state == ACTIVE);
            o.enrol(Worker { scope: scope.clone(), script: text.as_str().into(), url: url.as_str().into(), module: truthy(arg(a, 3)), ..Worker::default() });
        }
        Ok(scope.into())
    }),
    Def("workerDel", 1, |it, _, a| {
        let (s, scope) = (store(it)?, it.arg_str(a, 0)?);
        let mut o = s.borrow_mut();
        let had = o.workers.len();
        o.workers.retain(|w| w.scope != scope.as_str());
        Ok((o.workers.len() != had).into())
    }),
    // gli script che un worker importa: indirizzo e testo
    Def("workerParts", 1, |it, _, a| {
        let (s, n) = (store(it)?, it.to_num(arg(a, 0))?);
        let v = s.borrow().workers.iter().filter(|w| w.id as f64 == n).flat_map(|w| &w.imports).flat_map(|i| [Value::from(&*i.0), Value::from(&*i.1)]).collect();
        Ok(it.new_array(v))
    }),
    // ogni worker: numero, ambito, indirizzo, stato, e se è un modulo
    Def("workersNow", 0, |it, _, _| {
        let s = store(it)?;
        let v = s.borrow().workers.iter().flat_map(|w| [Value::Int(w.id as i32), Value::from(&*w.scope), Value::from(&*w.url), Value::Int(w.state as i32), w.module.into()]).collect();
        Ok(it.new_array(v))
    }),
    Def("controlled", 0, |it, _, _| Ok(it.host.ruled.into())),
    // le pagine aperte del sito, per un worker: numero, indirizzo, se le serve un worker, se sono in vista
    Def("pages", 0, |it, _, _| {
        let v = it.host.pages.iter().flat_map(|p| [Value::Int(p.id as i32), Value::from(&*p.url), p.ruled.into(), p.shown.into()]).collect();
        Ok(it.new_array(v))
    }),
    // posta: dalla pagina a un worker, o da un worker a una pagina (il numero di chi la riceve)
    Def("mail", 2, |it, _, a| { let (n, s) = (it.to_num(arg(a, 0))?, it.arg_str(a, 1)?); it.host.mail.push((n as u32, s.as_str().into())); Ok(Value::Undef) }),
    // dentro un worker: chi è, non vuole aspettare, gli script che importa
    Def("me", 0, |it, _, _| Ok(Value::Int(it.host.worker as i32))),
    Def("skip", 0, |it, _, _| { it.host.skip = true; Ok(Value::Undef) }),
    Def("imported", 1, |it, _, a| {
        let (s, u, me) = (store(it)?, it.arg_str(a, 0)?, it.host.worker);
        let t = s.borrow().workers.iter().find(|w| w.id == me).and_then(|w| w.imports.iter().find(|i| i.0 == u.as_str())).map(|i| Value::from(&*i.1));
        if t.is_none() {
            it.host.missing = Some(u.as_str().into());
        }
        Ok(t.unwrap_or(Value::Undef))
    }),
    Def("runText", 2, |it, _, a| { let (t, u) = (it.arg_str(a, 0)?, it.arg_str(a, 1)?); it.run_source(&outside(t.as_str().into()), u.as_str(), false) }),
];

/// Il manifest di una web app; gli indirizzi diventano interi.
pub fn parse_manifest(text: &str, base: &Url) -> Option<crate::storage::Manifest> {
    let mut it = Interp::new();
    let m = it.json_parse(text).ok()?;
    m.obj()?;
    let text = |it: &mut Interp, o: &Value, k: &str| it.get(o, k).ok().and_then(|v| v.str().map(|s| s.as_str().to_string()));
    let whole = |s: String| base.join(&s).map(|u| u.as_string()).unwrap_or_default();
    let icons = it.get(&m, "icons").ok().filter(|v| v.obj().is_some()).and_then(|v| it.list(&v).ok()).unwrap_or_default();
    let icons = icons.iter().map(|i| crate::storage::Icon { src: whole(text(&mut it, i, "src").unwrap_or_default()), sizes: text(&mut it, i, "sizes").unwrap_or_default(), kind: text(&mut it, i, "type").unwrap_or_default() }).collect();
    Some(crate::storage::Manifest {
        name: text(&mut it, &m, "name").unwrap_or_default(),
        short_name: text(&mut it, &m, "short_name").unwrap_or_default(),
        start_url: text(&mut it, &m, "start_url").map_or(String::new(), whole),
        scope: text(&mut it, &m, "scope").map_or(String::new(), whole),
        theme_color: text(&mut it, &m, "theme_color"),
        background_color: text(&mut it, &m, "background_color"),
        display: text(&mut it, &m, "display").unwrap_or_default(),
        icons,
    })
}
