//! Service worker minimo. Ogni evento (`install`, `activate`, `fetch`) gira in un interprete
//! nuovo e isolato: senza DOM, senza `localStorage`, con la sola memoria della sua origine
//! (Cache API) e una rete limitata alla stessa origine. Stessi tetti di passi delle pagine.
//! Il worker non tiene stato tra un evento e l'altro: quello che deve restare va nella cache.
//! Le risposte sono testo (i corpi binari si perdono: limite noto).
use crate::browser::pump_once;
use crate::http::{Client, Connector, Headers, Response};
use crate::js::{Interp, Value};
use crate::storage::Shared;
use crate::url::Url;
use alloc::string::String;
use alloc::vec::Vec;

/// Stato, indirizzo, intestazioni, corpo.
pub type Parts = (u16, String, Vec<(String, String)>, String);

const ROUNDS: usize = 8;

/// Esegue un evento. `Err` = script rotto o `waitUntil` rifiutato; `Ok(None)` = nessuna `respondWith`.
fn run<C: Connector>(client: &mut Client<C>, store: &Shared, script: &str, ev: &str, url: &str, method: &str) -> Result<Option<Parts>, ()> {
    let origin = store.borrow().name.clone();
    let base = Url::parse(&alloc::format!("{origin}/")).map_err(|_| ())?;
    let mut it = Interp::new();
    it.origin = origin.clone();
    crate::js::fetch::install(&mut it);
    crate::js::storage::attach_worker(&mut it, store.clone());
    for (k, v) in [("__et", ev), ("__eu", url), ("__em", method)] {
        it.global.declare(k, Interp::str(v), true);
    }
    it.eval_source(script).map_err(|_| ())?;
    it.eval_source("__run()").map_err(|_| ())?;
    let secure = base.scheme() == "https";
    let mut none = None;
    for _ in 0..ROUNDS {
        if !matches!(it.eval_source("__done"), Ok(Value::Num(n)) if n == 0.0) {
            break;
        }
        // sandbox: la rete del worker è solo la sua origine
        for f in core::mem::take(&mut it.requests) {
            if Url::parse_with_base(&f.url, Some(&base)).is_ok_and(|u| u.origin() == origin) {
                it.requests.push(f);
            } else {
                crate::js::fetch::respond(&mut it, &f, None);
            }
        }
        pump_once(client, &mut none, &mut it, &base, secure, None);
        let _ = it.run_micro();
        let _ = it.run_timers(50);
    }
    match it.eval_source("__done") {
        Ok(Value::Num(n)) if n == 1.0 => match it.eval_source("__out") {
            Ok(v @ Value::Obj(_)) => Ok(crate::js::fetch::parts(&mut it, &v)),
            _ => Ok(None),
        },
        _ => Err(()),
    }
}

/// Fa girare `install` e `activate` dei worker appena registrati; quelli che falliscono si tolgono.
pub fn install_pending<C: Connector>(client: &mut Client<C>, store: &Shared) {
    let todo: Vec<(String, String)> = store.borrow().workers.iter().filter(|w| !w.ready).map(|w| (w.scope.clone(), w.script.clone())).collect();
    for (scope, script) in todo {
        let ok = run(client, store, &script, "install", "", "").is_ok() && run(client, store, &script, "activate", "", "").is_ok();
        let mut o = store.borrow_mut();
        if ok {
            o.workers.iter_mut().filter(|w| w.scope == scope).for_each(|w| w.ready = true);
        } else {
            o.workers.retain(|w| w.scope != scope);
        }
    }
}

/// Chiede al worker che copre `url` (stessa origine, GET) di rispondere; `None` = va in rete.
pub fn dispatch<C: Connector>(client: &mut Client<C>, store: &Shared, url: &Url, method: &str) -> Option<Parts> {
    if method != "GET" || url.origin() != store.borrow().name {
        return None;
    }
    let script = store.borrow().worker_for(&url.path()).map(|w| w.script.clone())?;
    run(client, store, &script, "fetch", &url.as_string(), method).ok().flatten()
}

/// Come `dispatch`, ma come risposta HTTP (per navigazioni e risorse della pagina).
pub fn respond<C: Connector>(client: &mut Client<C>, store: &Shared, url: &Url, method: &str) -> Option<Response> {
    let (status, u, mut headers, body) = dispatch(client, store, url, method)?;
    let url = Url::parse(&u).ok().filter(|x| x.origin() == url.origin()).unwrap_or_else(|| url.clone());
    // il corpo è già testo UTF-8: il vecchio `charset` non vale più
    headers.retain(|h| !["content-length", "content-encoding", "transfer-encoding"].contains(&h.0.to_ascii_lowercase().as_str()));
    for h in headers.iter_mut().filter(|h| h.0.eq_ignore_ascii_case("content-type")) {
        h.1 = alloc::format!("{}; charset=utf-8", h.1.split(';').next().unwrap_or(""));
    }
    Some(Response { status, reason: String::from("OK"), version: (1, 1), headers: Headers(headers), body: body.into_bytes(), secure: url.scheme() == "https", url, downgraded: false, redirects: 0 })
}
