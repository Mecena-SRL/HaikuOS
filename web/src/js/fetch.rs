//! `fetch` senza rete propria: la chiamata mette la richiesta in `Interp::requests` e torna una
//! promessa; il browser la esegue con la sua rete (stesse regole di sicurezza e di blocco) e la
//! risolve con `respond`. Risposta: `ok`, `status`, `url`, `headers.get`, `text()`, `json()`.
use super::{Interp, Native, ObjRef, Res, Value};
use alloc::string::String;
use alloc::vec::Vec;

/// Una richiesta di `fetch`: indirizzo (come scritto dalla pagina), metodo, corpo, intestazioni.
pub struct Fetch {
    pub url: String,
    pub method: String,
    pub body: String,
    pub headers: Vec<(String, String)>,
    pub promise: ObjRef,
}

fn m_fetch(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let url = match args.first() {
        Some(v @ Value::Obj(_)) => {
            let u = it.get(v, "url")?;
            it.to_str(&u)?
        }
        Some(v) => it.to_str(v)?,
        None => String::new(),
    };
    let (mut method, mut body, mut headers) = (String::from("GET"), String::new(), Vec::new());
    if let Some(o @ Value::Obj(_)) = args.get(1) {
        let m = it.get(o, "method")?;
        if !matches!(m, Value::Undef) {
            method = it.to_str(&m)?.to_ascii_uppercase();
        }
        let b = it.get(o, "body")?;
        if !matches!(b, Value::Undef | Value::Null) {
            body = it.to_str(&b)?;
        }
        let h = it.get(o, "headers")?;
        if let Value::Obj(ho) = &h {
            let keys: Vec<String> = ho.borrow().props.iter().map(|p| String::from(&*p.0)).collect();
            for k in keys {
                let v = it.get(&h, &k)?;
                headers.push((k, it.to_str(&v)?));
            }
        }
    }
    let p = it.new_promise();
    it.requests.push(Fetch { url, method, body, headers, promise: p.clone() });
    Ok(Value::Obj(p))
}

fn body_of(it: &mut Interp, this: &Value) -> Result<String, Value> {
    let b = it.get(this, "__body")?;
    it.to_str(&b)
}

fn m_text(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let b = body_of(it, this)?;
    let p = it.new_promise();
    it.settle(&p, false, Interp::str(&b));
    Ok(Value::Obj(p))
}

fn m_json(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let b = body_of(it, this)?;
    let p = it.new_promise();
    match super::builtins::json_parse(it, &Value::Undef, &[Interp::str(&b)]) {
        Ok(v) => it.settle(&p, false, v),
        Err(e) => it.settle(&p, true, e),
    }
    Ok(Value::Obj(p))
}

fn m_header(it: &mut Interp, this: &Value, a: &[Value]) -> Res {
    let k = match a.first() {
        Some(v) => it.to_str(v)?.to_ascii_lowercase(),
        None => return Ok(Value::Null),
    };
    let v = it.get(this, &k)?;
    Ok(if matches!(v, Value::Undef) { Value::Null } else { v })
}

/// Risposta alla richiesta `f`: `None` = errore di rete (la promessa è rifiutata con TypeError).
pub fn respond(it: &mut Interp, f: &Fetch, res: Option<(u16, String, Vec<(String, String)>, String)>) {
    let Some((status, url, hdrs, body)) = res else {
        let e = it.err("TypeError", "Failed to fetch");
        return it.settle(&f.promise, true, e);
    };
    let r = make_response(it, status, &url, hdrs, &body);
    it.settle(&f.promise, false, r);
}

/// Oggetto risposta (`fetch`, Cache API, `new Response`): `ok`, `status`, `url`, `headers`, `text`, `json`, `clone`.
pub fn make_response(it: &mut Interp, status: u16, url: &str, hdrs: Vec<(String, String)>, body: &str) -> Value {
    let r = it.new_obj();
    let _ = it.put(&r, "ok", Value::Bool((200..300).contains(&status)));
    let _ = it.put(&r, "status", Value::Num(status as f64));
    let _ = it.put(&r, "url", Interp::str(url));
    let _ = it.put(&r, "__body", Interp::str(body));
    let h = it.new_obj();
    for (k, v) in hdrs {
        let _ = it.put(&h, &k.to_ascii_lowercase(), Interp::str(&v));
    }
    for (k, f) in [("get", m_header as Native), ("has", m_has)] {
        let g = it.make_fn(f);
        let _ = it.put(&h, k, g);
    }
    let _ = it.put(&r, "headers", h);
    for (k, f) in [("text", m_text as Native), ("json", m_json), ("clone", m_clone)] {
        let fv = it.make_fn(f);
        let _ = it.put(&r, k, fv);
    }
    r
}

fn m_has(it: &mut Interp, this: &Value, a: &[Value]) -> Res {
    let v = m_header(it, this, a)?;
    Ok(Value::Bool(!matches!(v, Value::Null)))
}

fn m_clone(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(match parts(it, this) {
        Some((s, u, h, b)) => make_response(it, s, &u, h, &b),
        None => Value::Undef,
    })
}

/// Stato, url, intestazioni e corpo di un oggetto risposta (`None` se non lo è).
pub fn parts(it: &mut Interp, r: &Value) -> Option<(u16, String, Vec<(String, String)>, String)> {
    let Value::Num(st) = it.get(r, "status").ok()? else { return None };
    let url = it.get(r, "url").ok().and_then(|u| it.to_str(&u).ok()).unwrap_or_default();
    let body = body_of(it, r).ok()?;
    let h = it.get(r, "headers").ok()?;
    let mut hdrs = Vec::new();
    if let Value::Obj(ho) = &h {
        for k in it.own_keys(ho) {
            if let Ok(Value::Str(v)) = it.get(&h, &k) {
                hdrs.push((String::from(&*k), String::from(&*v)));
            }
        }
    }
    Some((st as u16, url, hdrs, body))
}

/// `XMLHttpRequest` asincrono scritto sopra `fetch` (le richieste sincrone non esistono qui).
const XHR: &str = r#"function XMLHttpRequest(){this.readyState=0;this.status=0;this.statusText="";this.responseText="";this.response="";this.responseType="";this.responseURL="";this.withCredentials=false;this.timeout=0;this._h={};this._l={};this.upload={addEventListener:function(){},removeEventListener:function(){}}}
(function(){var P=XMLHttpRequest.prototype;XMLHttpRequest.UNSENT=0;XMLHttpRequest.OPENED=1;XMLHttpRequest.HEADERS_RECEIVED=2;XMLHttpRequest.LOADING=3;XMLHttpRequest.DONE=4;
P.open=function(m,u){this._m=String(m).toUpperCase();this._u=String(u);this.readyState=1;this._x=0};
P.setRequestHeader=function(k,v){this._h[k]=v};P.getResponseHeader=function(k){return this._r?this._r.headers.get(k):null};
P.getAllResponseHeaders=function(){var h=this._r&&this._r.headers,s="";if(h)for(var k in h)if(typeof h[k]=="string")s+=k+": "+h[k]+"
";return s};
P.overrideMimeType=function(){};
P.addEventListener=function(t,f){(this._l[t]||(this._l[t]=[])).push(f)};
P.removeEventListener=function(t,f){if(this._l[t])this._l[t]=this._l[t].filter(function(x){return x!==f})};
P._fire=function(t){var e={type:t,target:this,currentTarget:this,loaded:this.responseText.length,total:this.responseText.length,lengthComputable:true,preventDefault:function(){},stopPropagation:function(){}};
var h=this["on"+t];if(typeof h=="function")h.call(this,e);var l=(this._l[t]||[]).slice();for(var i=0;i<l.length;i++)l[i].call(this,e)};
P.dispatchEvent=function(e){this._fire(e.type);return true};
P.abort=function(){this._x=1;this.readyState=0;this._fire("abort")};
P.send=function(b){var x=this;fetch(x._u,{method:x._m,body:b==null?undefined:b,headers:x._h}).then(function(r){x._r=r;x.status=r.status;x.statusText=r.ok?"OK":"";x.responseURL=r.url;return r.text()}).then(function(t){if(x._x)return;x.responseText=t;
var rt=x.responseType;try{x.response=rt=="json"?JSON.parse(t):rt=="document"?new DOMParser().parseFromString(t,"text/html"):t}catch(e){x.response=null}
x.readyState=4;x._fire("readystatechange");x._fire("load");x._fire("loadend")},function(e){if(x._x)return;x.readyState=4;x.status=0;x._fire("readystatechange");x._fire("error");x._fire("loadend")})}})();"#;

pub fn install(it: &mut Interp) {
    let f = it.make_fn(m_fetch);
    it.global.declare("fetch", f.clone(), true);
    if let Some(w) = it.global.get("window") {
        let _ = it.put(&w, "fetch", f);
    }
    let _ = it.eval_source(XHR);
    if let (Some(w), Some(x)) = (it.global.get("window"), it.global.get("XMLHttpRequest")) {
        let _ = it.put(&w, "XMLHttpRequest", x);
    }
}
