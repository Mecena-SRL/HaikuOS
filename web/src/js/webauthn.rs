//! `navigator.credentials.create/get` (WebAuthn) per le passkey. Il motore non tiene chiavi: chiede al
//! sistema con `set_provider` (sulla scrivania è Password). Le risposte seguono `PublicKeyCredential.toJSON()`:
//! i byte viaggiano in base64url, come nelle librerie diffuse (SimpleWebAuthn); la sfida si accetta in
//! base64url o come elenco di numeri. Solo pagine https (o localhost), come vuole lo standard.
use super::{Interp, Native, Res, Value};
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Richiesta al sistema: creazione o accesso, sito (rpId), origine, sfida, utente (nome, id) alla creazione.
pub struct Ask<'a> {
    pub create: bool,
    pub rp_id: &'a str,
    pub origin: &'a str,
    pub challenge: &'a [u8],
    pub user: &'a str,
    pub handle: &'a [u8],
}

/// Risposta: id della credenziale, clientDataJSON, e authenticatorData + firma (accesso) o
/// attestationObject (creazione) in `auth`; `sig` e `handle` vuoti alla creazione.
pub struct Cred {
    pub id: Vec<u8>,
    pub client_data: String,
    pub auth: Vec<u8>,
    pub sig: Vec<u8>,
    pub handle: Vec<u8>,
}

pub type Provider = fn(&Ask) -> Option<Cred>;
static PROVIDER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

pub fn set_provider(f: Provider) {
    PROVIDER.store(f as *mut (), Ordering::Relaxed);
}

fn provider() -> Option<Provider> {
    let p = PROVIDER.load(Ordering::Relaxed);
    // SAFETY: `p` arriva solo da `set_provider`, che vi scrive un `Provider`.
    (!p.is_null()).then(|| unsafe { core::mem::transmute::<*mut (), Provider>(p) })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn b64url(b: &[u8]) -> String {
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..=c.len() {
            s.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    s
}

pub fn unb64url(s: &str) -> Option<Vec<u8>> {
    let (mut o, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'+' => 62,
            b'/' => 63,
            _ => B64.iter().position(|&x| x == c)? as u32,
        };
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            o.push((acc >> bits) as u8);
        }
    }
    Some(o)
}

/// Byte da un valore JS: stringa base64url o elenco di numeri.
fn bytes(it: &mut Interp, v: &Value) -> Option<Vec<u8>> {
    match v {
        Value::Str(s) => unb64url(s),
        Value::Obj(_) => {
            let n = match it.get(v, "length").ok()? {
                Value::Num(n) => n as usize,
                _ => return None,
            };
            (0..n.min(4096)).map(|i| match it.get(v, &alloc::format!("{i}")).ok()? { Value::Num(x) => Some(x as u8), _ => None }).collect()
        }
        _ => None,
    }
}

fn host(origin: &str) -> &str {
    let h = origin.split_once("://").map_or(origin, |p| p.1);
    h.split([':', '/']).next().unwrap_or(h)
}

fn call(it: &mut Interp, args: &[Value], create: bool) -> Res {
    let p = it.new_promise();
    let r = ask(it, args, create);
    match r {
        Ok(v) => it.resolve_with(&p, v),
        Err(m) => {
            let e = it.err("NotAllowedError", m);
            it.settle(&p, true, e);
        }
    }
    Ok(Value::Obj(p))
}

fn ask(it: &mut Interp, args: &[Value], create: bool) -> Result<Value, &'static str> {
    let origin = it.origin.clone();
    let h = host(&origin);
    if !(origin.starts_with("https://") || h == "localhost") {
        return Err("serve una pagina sicura (https)");
    }
    let opt = args.first().cloned().unwrap_or(Value::Undef);
    let pk = it.get(&opt, "publicKey").map_err(|_| "opzioni mancanti")?;
    let ch = it.get(&pk, "challenge").map_err(|_| "sfida mancante")?;
    let challenge = bytes(it, &ch).ok_or("sfida non valida")?;
    let rp = if create { it.get(&pk, "rp").unwrap_or(Value::Undef) } else { pk.clone() };
    let key = if create { "id" } else { "rpId" };
    let rp_id = match it.get(&rp, key) {
        Ok(Value::Str(s)) => String::from(&*s),
        _ => String::from(h),
    };
    // Il sito può chiedere solo per sé o per un suo dominio padre.
    let ok = rp_id.eq_ignore_ascii_case(h) || (h.len() > rp_id.len() && h.ends_with(rp_id.as_str()) && h.as_bytes()[h.len() - rp_id.len() - 1] == b'.');
    if !ok {
        return Err("sito non valido per questa pagina");
    }
    let (mut user, mut handle) = (String::new(), Vec::new());
    if create {
        let u = it.get(&pk, "user").unwrap_or(Value::Undef);
        if let Ok(Value::Str(s)) = it.get(&u, "name") {
            user = String::from(&*s);
        }
        let id = it.get(&u, "id").unwrap_or(Value::Undef);
        handle = bytes(it, &id).unwrap_or_default();
    }
    let f = provider().ok_or("nessun portachiavi")?;
    let c = f(&Ask { create, rp_id: &rp_id, origin: &origin, challenge: &challenge, user: &user, handle: &handle }).ok_or("annullato o nessuna passkey")?;
    let resp = it.new_obj();
    let put = |it: &mut Interp, o: &Value, k: &str, b: &[u8]| {
        let _ = it.put(o, k, Value::Str(b64url(b).as_str().into()));
    };
    put(it, &resp, "clientDataJSON", c.client_data.as_bytes());
    if create {
        put(it, &resp, "attestationObject", &c.auth);
    } else {
        put(it, &resp, "authenticatorData", &c.auth);
        put(it, &resp, "signature", &c.sig);
        put(it, &resp, "userHandle", &c.handle);
    }
    let out = it.new_obj();
    put(it, &out, "id", &c.id);
    put(it, &out, "rawId", &c.id);
    let _ = it.put(&out, "type", Value::Str("public-key".into()));
    let _ = it.put(&out, "authenticatorAttachment", Value::Str("platform".into()));
    let _ = it.put(&out, "response", resp);
    let tj = it.make_fn(to_json);
    let _ = it.put(&out, "toJSON", tj);
    Ok(out)
}

fn to_json(_: &mut Interp, this: &Value, _: &[Value]) -> Res {
    Ok(this.clone())
}

fn m_create(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    call(it, a, true)
}

fn m_get(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    call(it, a, false)
}

/// `navigator.credentials` (e `window.PublicKeyCredential`, per chi controlla se c'è).
pub fn install(it: &mut Interp) {
    let creds = it.new_obj();
    for (k, f) in [("create", m_create as Native), ("get", m_get)] {
        let fv = it.make_fn(f);
        let _ = it.put(&creds, k, fv);
    }
    let nav = it.global.get("navigator").unwrap_or_else(|| it.new_obj());
    let _ = it.put(&nav, "credentials", creds);
    it.global.declare("navigator", nav.clone(), true);
    let pkc = it.new_obj();
    it.global.declare("PublicKeyCredential", pkc.clone(), true);
    if let Some(w) = it.global.get("window") {
        let _ = it.put(&w, "navigator", nav);
        let _ = it.put(&w, "PublicKeyCredential", pkc);
    }
}
