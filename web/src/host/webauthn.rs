//! `navigator.credentials` per le passkey (WebAuthn). Il motore non tiene chiavi: le chiede al sistema con
//! `set_provider` (sulla scrivania è Password). Solo pagine https o localhost, e solo per il proprio sito.
use super::*;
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

/// Un sito può chiedere solo per sé o per un suo dominio padre, che deve avere almeno un punto (`com` è di tutti).
fn allowed(host: &str, rp: &str) -> bool {
    rp.eq_ignore_ascii_case(host) || rp.contains('.') && !rp.starts_with('.') && host.len() > rp.len() && host.ends_with(rp) && host.as_bytes()[host.len() - rp.len() - 1] == b'.'
}

/// La richiesta di una pagina, con le opzioni di `navigator.credentials.create` o `.get`. Torna i pezzi della
/// risposta (`id`, `clientDataJSON`, `authenticatorData`…) in byte.
pub fn ask(it: &mut Interp, create: bool, opt: &Value) -> Res {
    let deny = |it: &mut Interp, m: &str| it.dom_error("NotAllowedError", m);
    let origin = it.host.origin();
    let host = crate::url::Url::parse(&it.host.url).map_or(String::new(), |u| u.host_str());
    if !(origin.starts_with("https://") || host == "localhost") {
        return deny(it, "serve una pagina sicura (https)");
    }
    let pk = it.get(opt, "publicKey")?;
    if pk.obj().is_none() {
        return it.dom_error("NotSupportedError", "Only 'publicKey' credentials are supported.");
    }
    // i byte arrivano come buffer; qualche libreria manda ancora base64url
    let bytes = |it: &mut Interp, v: &Value| it.bytes_of(v).map(|b| b.to_vec()).or_else(|| v.str().and_then(|s| unb64url(s.as_str())));
    let ch = it.get(&pk, "challenge")?;
    let Some(challenge) = bytes(it, &ch) else { return it.fail("TypeError", "The 'challenge' member is not of type '(ArrayBuffer or ArrayBufferView)'.") };
    let rp = if create { it.get(&pk, "rp")? } else { pk.clone() };
    let rp_id = match it.get(&rp, if create { "id" } else { "rpId" })? {
        Value::Str(s) => s.as_str().to_string(),
        _ => host.clone(),
    };
    if !allowed(&host, &rp_id) {
        return it.dom_error("SecurityError", "The relying party ID is not a registrable domain suffix of, nor equal to the current domain.");
    }
    let (mut user, mut handle) = (String::new(), Vec::new());
    if create {
        let u = it.get(&pk, "user")?;
        if let Value::Str(s) = it.get(&u, "name")? {
            user = s.as_str().into();
        }
        let id = it.get(&u, "id")?;
        handle = bytes(it, &id).unwrap_or_default();
    }
    let Some(f) = provider() else { return deny(it, "nessun portachiavi") };
    let Some(c) = f(&Ask { create, rp_id: &rp_id, origin: &origin, challenge: &challenge, user: &user, handle: &handle }) else { return deny(it, "annullato o nessuna passkey") };
    let o = it.new_obj();
    it.hold(&o.into());
    let auth = if create { "attestationObject" } else { "authenticatorData" };
    for (k, b) in [("id", c.id), ("clientDataJSON", c.client_data.into_bytes()), (auth, c.auth), ("signature", c.sig), ("userHandle", c.handle)] {
        let v = it.new_view(typed::U8, b);
        it.set_raw(o, k, v, WEC);
    }
    Ok(o.into())
}

#[test]
fn siti_ammessi() {
    for (host, rp, ok) in [("a.esempio.it", "esempio.it", true), ("esempio.it", "esempio.it", true), ("esempio.it", "it", false), ("localhost", "localhost", true), ("maloesempio.it", "esempio.it", false), ("esempio.it", "a.esempio.it", false)] {
        assert_eq!(allowed(host, rp), ok, "{host} {rp}");
    }
}
