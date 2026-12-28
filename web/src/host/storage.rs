//! Gli archivi dei siti visti dagli script: `localStorage` e `sessionStorage`, e le funzioni su cui `storage.js`
//! costruisce la Cache API e i service worker. I dati stanno nel Browser (`crate::storage`): qui c'è solo il blocco
//! dell'origine della pagina.
use super::*;
use crate::common::Seat;
use crate::storage::{secure_origin, Cached, Shared, Worker, ACTIVE};
use crate::url::Url;
use crate::vault::Full;

/// `localStorage`, o `sessionStorage`.
pub fn area(it: &mut Interp, session: bool) -> Res {
    let Some(b) = block(it, session) else {
        return it.dom_error("SecurityError", "Failed to read the 'localStorage' property from 'Window': Access is denied for this document.");
    };
    // la prima volta arriva dal disco
    it.room(b.borrow().asleep(), FULL)?;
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
fn put(it: &mut Interp, b: &Shared, k: &str, v: Option<&str>) -> Res {
    it.room(4 * (k.len() + v.map_or(0, |v| v.len())), FULL)?;
    let old = heard(it, b).then(|| b.borrow_mut().local().get(k).map(Value::from)).flatten();
    let same = old.as_ref().and_then(|o| o.str()).map(|o| o.as_str()) == v;
    if b.borrow_mut().set_local(k, v).is_err() {
        return it.dom_error("QuotaExceededError", &brief!("Failed to execute 'setItem' on 'Storage': Setting the value of '{k}' exceeded the quota."));
    }
    if same { Ok(Value::Undef) } else { tell(it, b, [Some(k.into()), old, v.map(Value::from)]) }
}
fn wipe(it: &mut Interp, b: &Shared) -> Res {
    b.borrow_mut().clear_local();
    tell(it, b, [None, None, None])
}
/// Un'altra scheda vuole sapere quando `localStorage` cambia?
fn heard(it: &Interp, b: &Shared) -> bool {
    it.host.store.as_ref().is_some_and(|s| Rc::ptr_eq(s, b)) && b.borrow().common.heard(it.host.seat.as_ref().map_or(0, |s| s.id), "s")
}
/// Glielo dice: la chiave (niente = è stato svuotato), com'era, com'è.
fn tell(it: &mut Interp, b: &Shared, v: [Option<Value>; 3]) -> Res {
    if heard(it, b) {
        let mut v: Vec<Value> = v.into_iter().map(|v| v.unwrap_or(Value::Null)).collect();
        v.push(it.host.url.as_str().into());
        let v = it.new_array(v);
        let m = it.freeze(&v, &[], "")?;
        it.room(m.len(), FULL)?;
        b.borrow_mut().common.post(it.host.seat.as_ref().map_or(0, |s| s.id), "s", &m);
    }
    Ok(Value::Undef)
}
pub static STORE: &[Def] = &[
    Def("get length", 0, |it, t, _| Ok(this(it, t)?.borrow_mut().local().len().into())),
    Def("key", 1, |it, t, a| { let (b, i) = (this(it, t)?, it.to_num(arg(a, 0))?); let mut b = b.borrow_mut(); Ok(b.local().key(i as usize).map_or(Value::Null, Value::from)) }),
    Def("getItem", 1, |it, t, a| { let (b, k) = (this(it, t)?, it.arg_str(a, 0)?); let mut b = b.borrow_mut(); Ok(b.local().get(k.as_str()).map_or(Value::Null, Value::from)) }),
    Def("setItem", 2, |it, t, a| { let (b, k, v) = (this(it, t)?, it.arg_str(a, 0)?, it.arg_str(a, 1)?); put(it, &b, k.as_str(), Some(v.as_str())) }),
    Def("removeItem", 1, |it, t, a| { let (b, k) = (this(it, t)?, it.arg_str(a, 0)?); put(it, &b, k.as_str(), None) }),
    Def("clear", 0, |it, t, _| { let b = this(it, t)?; wipe(it, &b) }),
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
        Ok(b.and_then(|b| b.borrow_mut().local().get(&k).map(|v| (Value::from(v), WEC))))
    }
    pub fn store_set(&mut self, o: O, k: &Key, v: &Value) -> Result<Option<bool>, Value> {
        if k.is_sym() || matches!(k, Key::S(s) if self.taken(o, s)) {
            return Ok(None);
        }
        let (Some(b), k, v) = (self.store_of(o), self.key_text(k), self.to_str(v)?) else { return Ok(None) };
        put(self, &b, &k, Some(v.as_str()))?;
        Ok(Some(true))
    }
    pub fn store_del(&mut self, o: O, k: &Key) -> Result<Option<bool>, Value> {
        let (Some(b), k) = (self.store_of(o), self.key_text(k)) else { return Ok(None) };
        put(self, &b, &k, None)?;
        Ok(Some(true))
    }
    pub fn store_keys(&mut self, o: O) -> Vec<Key> {
        let v: Vec<String> = self.store_of(o).map_or(Vec::new(), |b| b.borrow_mut().local().keys().map(|k| k.into()).collect());
        v.iter().map(|k| self.key(k)).collect()
    }
}

// ── Cache API e service worker ────────────────────────────────────────────────────────────────

pub(super) fn store(it: &mut Interp) -> Result<Shared, Value> {
    match it.host.store.clone() {
        Some(s) => Ok(s),
        None => it.dom_error("SecurityError", "Access to storage is not allowed from this context."),
    }
}
/// L'archivio del sito e il posto della pagina, che lo prende la prima volta.
pub(super) fn seat(it: &mut Interp) -> Result<(Shared, u32), Value> {
    let (st, page) = (store(it)?, it.host.worker == 0);
    let s = it.host.seat.get_or_insert_with(|| Seat::new(st.clone(), page));
    Ok((st, s.id))
}
/// L'archivio, per chi ne guarda tutte le connessioni o tutte le file: con tante, costa.
pub(super) fn crowd(it: &mut Interp) -> Result<Shared, Value> {
    let st = seat(it)?.0;
    it.host.doc.toil(st.borrow().common.crowd());
    Ok(st)
}
/// Qualcuno ascolta un evento `ty`: `storage` arriva dalle altre schede.
pub(super) fn keen(it: &mut Interp, ty: &str) {
    if ty == "storage" && it.host.store.is_some() && it.load_js(window::JS_TABS).is_ok() {
        seat(it).into_iter().for_each(|(st, me)| st.borrow_mut().common.join(me, "s", true));
    }
}
/// Fatto, o non c'era posto.
pub(super) fn done(it: &mut Interp, r: Result<(), Full>) -> Res {
    if r.is_ok() { Ok(Value::Undef) } else { it.dom_error("QuotaExceededError", "Quota exceeded.") }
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
    // byte occupati, tetto, e se restano dopo lo spegnimento
    Def("usage", 0, |it, _, _| { let s = store(it)?; let (n, most, last) = { let v = &s.borrow().vault; (v.size().0, v.size().1, v.lasting()) }; Ok(it.new_array(alloc::vec![Value::Num(n as f64), Value::Num(most as f64), last.into()])) }),
    Def("cacheOpen", 1, |it, _, a| { let (s, n) = (store(it)?, it.arg_str(a, 0)?); let r = s.borrow_mut().open_cache(n.as_str()); done(it, r) }),
    Def("cacheDrop", 1, |it, _, a| { let (s, n) = (store(it)?, it.arg_str(a, 0)?); let r = s.borrow_mut().drop_cache(n.as_str()); Ok(r.into()) }),
    Def("cacheNames", 0, |it, _, _| { let s = store(it)?; it.room(s.borrow().caches().map(|c| c.1.len() + 64).sum(), FULL)?; let v = s.borrow().caches().map(|c| Value::from(c.1)).collect(); Ok(it.new_array(v)) }),
    // nome, indirizzo, codice, intestazioni, byte
    Def("cachePut", 5, |it, _, a| {
        let (s, n, url, status, h) = (store(it)?, it.arg_str(a, 0)?, it.arg_str(a, 1)?, it.to_num(arg(a, 2))?, it.list(arg(a, 3))?);
        let mut headers = Vec::new();
        for p in h.chunks_exact(2) {
            headers.push((it.to_str(&p[0])?.as_str().into(), it.to_str(&p[1])?.as_str().into()));
        }
        let size = it.bytes_of(arg(a, 4)).map_or(0, |b| b.len());
        it.room(size * 3, FULL)?;
        let e = Cached { url: url.as_str().into(), status: status as u16, headers, body: it.bytes_of(arg(a, 4)).map_or(Vec::new(), |b| b.to_vec()) };
        let r = s.borrow_mut().keep(n.as_str(), &e);
        done(it, r)
    }),
    // nome (niente = la prima che ce l'ha), indirizzo, e se la parte dopo `?` non conta
    Def("cacheGet", 3, |it, _, a| {
        let (s, name, url, loose) = (store(it)?, arg(a, 0).str().cloned(), it.arg_str(a, 1)?, truthy(arg(a, 2)));
        let bare = |u: &'_ str| u.split('?').next().map_or(0, |b| b.len());
        let same = |u: &str| u == url.as_str() || loose && u[..bare(u)] == url.as_str()[..bare(url.as_str())];
        let hit = s.borrow().replies(name.as_ref().map(|n| n.as_str())).find(|x| same(x.1)).map(|x| (x.1.to_string(), x.2));
        let Some((url, at)) = hit else { return Ok(Value::Undef) };
        it.room(at.len as usize * 2, FULL)?;
        let e = s.borrow().reply(&url, at);
        Ok(e.map_or(Value::Undef, |e| answer(it, e)))
    }),
    Def("cacheDel", 2, |it, _, a| { let (s, n, url) = (store(it)?, it.arg_str(a, 0)?, it.arg_str(a, 1)?); let r = s.borrow_mut().forget(n.as_str(), url.as_str()); Ok(r.into()) }),
    Def("cacheKeys", 1, |it, _, a| {
        let (s, n) = (store(it)?, it.arg_str(a, 0)?);
        it.room(s.borrow().replies(Some(n.as_str())).map(|x| x.1.len() + 64).sum(), FULL)?;
        let v = s.borrow().replies(Some(n.as_str())).map(|x| Value::from(x.1)).collect();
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
    // fra le schede: ascoltare una stanza (o smettere), scrivere a chi l'ascolta, leggere quello che è arrivato (stanza, byte…).
    // Un'origine opaca è da sola
    Def("roomJoin", 2, |it, _, a| {
        let r = it.arg_str(a, 0)?;
        it.room(r.bytes() * 2 + 128, FULL)?;
        if it.host.store.is_some() {
            let (st, me) = seat(it)?;
            st.borrow_mut().common.join(me, r.as_str(), truthy(arg(a, 1)));
        }
        Ok(Value::Undef)
    }),
    Def("roomPost", 2, |it, _, a| {
        let r = it.arg_str(a, 0)?;
        it.room(it.bytes_of(arg(a, 1)).map_or(0, |b| b.len()), FULL)?;
        if it.host.store.is_some() {
            let (st, me) = seat(it)?;
            st.borrow_mut().common.post(me, r.as_str(), it.bytes_of(arg(a, 1)).unwrap_or(&[]));
        }
        Ok(Value::Undef)
    }),
    Def("roomMail", 0, |it, _, _| {
        let (st, me) = seat(it)?;
        let (post, base) = (st.borrow_mut().common.letters(me), it.temps.len());
        let mut v = Vec::new();
        for (room, b) in post {
            it.room(b.len(), FULL)?;
            let b = it.new_view(typed::U8, b.to_vec());
            it.hold(&b);
            v.extend([Value::from(&*room), b]);
        }
        it.temps.truncate(base);
        Ok(it.new_array(v))
    }),
    // serrature: nome, se si può tenere in tanti, se la toglie a chi ce l'ha. Torna un numero, come una transazione
    Def("lockAsk", 3, |it, _, a| {
        let n = it.arg_str(a, 0)?;
        it.room(n.bytes() + 128, FULL)?;
        let (st, me) = seat(it)?;
        let id = st.borrow_mut().common.lock(me, n.as_str(), truthy(arg(a, 1)), truthy(arg(a, 2)));
        Ok(Value::num(id as f64))
    }),
    // ognuna: nome, se si può tenere in tanti, di chi è, se ce l'ha già
    Def("lockList", 0, |it, _, _| {
        let st = crowd(it)?;
        it.room(st.borrow().common.locks().map(|l| l.0.len() + 256).sum(), FULL)?;
        let v = st.borrow().common.locks().flat_map(|l| [Value::from(l.0), l.1.into(), Value::from(&*l.2.to_string()), l.3.into()]).collect();
        Ok(it.new_array(v))
    }),
    Def("controlled", 0, |it, _, _| Ok(it.host.ruled.into())),
    // le pagine aperte del sito, per un worker: numero, indirizzo, se le serve un worker, se sono in vista
    Def("pages", 0, |it, _, _| {
        let v = it.host.pages.iter().flat_map(|p| [Value::Int(p.id as i32), Value::from(&*p.url), p.ruled.into(), p.shown.into()]).collect();
        Ok(it.new_array(v))
    }),
    // posta: dalla pagina a un worker, o da un worker a una pagina (il numero di chi la riceve)
    Def("mail", 2, |it, _, a| { let (n, b) = (it.to_num(arg(a, 0))?, it.bytes_of(arg(a, 1)).unwrap_or(b"c").to_vec()); it.host.mail.push((n as u32, b)); Ok(Value::Undef) }),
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
