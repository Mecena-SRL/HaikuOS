//! WebDAV (RFC 4918, la parte che usano Finder, Esplora risorse e le app): richiesta in,
//! risposta fuori, senza rete. Tutto passa da `Gate`, quindi vale la stessa sicurezza degli
//! altri protocolli. Le password viaggiano solo su HTTPS: in chiaro si rifiutano.
use crate::vfs::{Entry, FsError, Gate, Store};
use crate::services::Registry;
use crate::shares::Shares;
use crate::users::{Accounts, Error, Uid};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub struct Request<'a> {
    pub method: &'a str,
    /// Percorso della richiesta, ancora con i %xx.
    pub path: &'a str,
    pub authorization: Option<&'a str>,
    pub depth: Option<&'a str>,
    /// Intestazione Destination (MOVE): URL o percorso.
    pub destination: Option<&'a str>,
    pub body: &'a [u8],
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn reply(status: u16, body: &str) -> Response {
    Response { status, headers: Vec::new(), body: body.as_bytes().to_vec() }
}

fn unauthorized() -> Response {
    let mut r = reply(401, "Serve l'accesso");
    r.headers.push(("WWW-Authenticate".into(), "Basic realm=\"HaikuOS\", charset=\"UTF-8\"".into()));
    r
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Toglie i %xx. `None` se non è UTF-8 valido.
pub fn unescape(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = core::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn escape_href(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn status_of(e: FsError) -> Response {
    match e {
        FsError::NotFound => reply(404, "Non trovato"),
        FsError::Forbidden => reply(403, "Sola lettura"),
        FsError::BadPath => reply(400, "Percorso non valido"),
        FsError::Exists => reply(405, "Esiste già"),
        FsError::Full => reply(507, "Spazio finito"),
        FsError::Failed => reply(500, "Errore sul disco"),
    }
}

fn prop(href: &str, e: &Entry, name: &str) -> String {
    let mut h = escape_href(href);
    if e.dir && !h.ends_with('/') {
        h.push('/');
    }
    let kind = if e.dir { "<D:resourcetype><D:collection/></D:resourcetype>".to_string() } else { format!("<D:resourcetype/><D:getcontentlength>{}</D:getcontentlength>", e.size) };
    format!("<D:response><D:href>{h}</D:href><D:propstat><D:prop><D:displayname>{}</D:displayname>{kind}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>", xml(name))
}

/// Gestisce una richiesta. `secure`: la connessione è HTTPS. `reg`: se c'è, vale «chi può usare» il servizio `webdav`.
pub fn handle<S: Store>(acc: &mut Accounts, shares: &Shares, store: &mut S, req: &Request, now: u32, secure: bool, reg: Option<&Registry>) -> Response {
    // Chi è: utente con Basic, oppure ospite.
    let mut who: Option<Uid> = None;
    if let Some(h) = req.authorization {
        if !secure {
            return reply(403, "Usa HTTPS: le password non viaggiano in chiaro");
        }
        let Some(cred) = h.strip_prefix("Basic ").and_then(b64).and_then(|d| String::from_utf8(d).ok()) else { return unauthorized() };
        let Some((u, p)) = cred.split_once(':') else { return unauthorized() };
        match acc.login(u, p, now) {
            Ok(id) if reg.is_some_and(|r| !r.may_use(acc, id, "webdav")) => return reply(403, "Servizio non permesso a questo utente"),
            Ok(id) => who = Some(id),
            Err(Error::Wait(ms)) => {
                let mut r = reply(429, "Troppi tentativi");
                r.headers.push(("Retry-After".into(), format!("{}", ms.div_ceil(1000))));
                return r;
            }
            Err(_) => return unauthorized(),
        }
    }
    // Se il servizio è limitato a certi utenti, un ospite non entra.
    if who.is_none() && reg.is_some_and(|r| !r.only("webdav").is_empty()) {
        return unauthorized();
    }
    let Some(path) = unescape(req.path.split('?').next().unwrap_or("")) else { return reply(400, "Percorso non valido") };
    let mut g = Gate::new(acc, shares, store, who);
    let r = run(&mut g, req, &path);
    // Un ospite che non può nulla riceve la richiesta di accesso, non un 404.
    if who.is_none() && matches!(r.status, 403 | 404) && req.authorization.is_none() && req.method != "OPTIONS" {
        return unauthorized();
    }
    r
}

fn run<S: Store>(g: &mut Gate<S>, req: &Request, path: &str) -> Response {
    match req.method {
        "OPTIONS" => {
            let mut r = reply(200, "");
            r.headers.push(("DAV".into(), "1".into()));
            r.headers.push(("Allow".into(), "OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, MOVE, PROPFIND".into()));
            r
        }
        "GET" | "HEAD" => match g.read(path) {
            Ok(d) => {
                let mut r = Response { status: 200, headers: vec![("Content-Length".into(), d.len().to_string())], body: d };
                if req.method == "HEAD" {
                    r.body.clear();
                }
                r
            }
            Err(e) => status_of(e),
        },
        "PUT" => {
            let existed = g.stat(path).is_ok();
            match g.write(path, req.body) {
                Ok(()) => reply(if existed { 204 } else { 201 }, ""),
                Err(FsError::NotFound) => reply(409, "Manca la cartella"),
                Err(e) => status_of(e),
            }
        }
        "MKCOL" => match g.mkdir(path) {
            Ok(()) => reply(201, ""),
            Err(e) => status_of(e),
        },
        "DELETE" => match g.remove(path) {
            Ok(()) => reply(204, ""),
            Err(e) => status_of(e),
        },
        "MOVE" => {
            let Some(dest) = req.destination else { return reply(400, "Manca Destination") };
            let dest = dest.find("://").map_or(dest, |i| dest[i + 3..].find('/').map_or("/", |j| &dest[i + 3 + j..]));
            let Some(dest) = unescape(dest) else { return reply(400, "Destination non valida") };
            match g.rename(path, &dest) {
                Ok(()) => reply(201, ""),
                Err(FsError::Exists) => reply(412, "La destinazione esiste"),
                Err(e) => status_of(e),
            }
        }
        "PROPFIND" => {
            let e = match g.stat(path) {
                Ok(e) => e,
                Err(e) => return status_of(e),
            };
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            let mut body = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\">");
            body.push_str(&prop(path, &e, name));
            // Profondità infinita non si offre: costerebbe un giro intero del disco.
            if e.dir && req.depth != Some("0") {
                if req.depth == Some("infinity") {
                    return reply(403, "Profondità infinita non permessa");
                }
                for c in g.list(path).unwrap_or_default() {
                    body.push_str(&prop(&format!("{}/{}", path.trim_end_matches('/'), c.name), &c, &c.name));
                }
            }
            body.push_str("</D:multistatus>");
            let mut r = reply(207, &body);
            r.headers.push(("Content-Type".into(), "application/xml; charset=utf-8".into()));
            r
        }
        _ => reply(405, "Metodo non gestito"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::tests::{setup, Mem};

    fn req<'a>(m: &'a str, p: &'a str, auth: Option<&'a str>) -> Request<'a> {
        Request { method: m, path: p, authorization: auth, depth: None, destination: None, body: b"" }
    }
    // mamma:pw
    const MAMMA: &str = "Basic bWFtbWE6cHc=";

    fn run1(m: &str, p: &str, auth: Option<&str>, secure: bool) -> (Response, Mem) {
        let (mut a, sh, mut st, ..) = setup();
        let r = handle(&mut a, &sh, &mut st, &req(m, p, auth), 0, secure, None);
        (r, st)
    }

    #[test]
    fn chi_puo_usare_webdav() {
        let (mut a, sh, mut st, adm, mamma, _) = setup();
        let mut r = Registry::default();
        r.set_enabled(&a, adm, "webdav", true).unwrap();
        r.set_only(&a, adm, "webdav", alloc::vec![crate::services::Who::User(adm)]).unwrap();
        let mut go = |a: &mut Accounts, auth| handle(a, &sh, &mut st, &req("GET", "/Foto/mare.jpg", auth), 0, true, Some(&r)).status;
        assert_eq!(go(&mut a, Some(MAMMA)), 403, "mamma non è nella lista");
        assert_eq!(go(&mut a, None), 401, "l'ospite non entra");
        r.set_only(&a, adm, "webdav", alloc::vec![crate::services::Who::User(mamma)]).unwrap();
        let mut go = |a: &mut Accounts| handle(a, &sh, &mut st, &req("GET", "/Foto/mare.jpg", Some(MAMMA)), 0, true, Some(&r)).status;
        assert_eq!(go(&mut a), 200);
    }

    #[test]
    fn password_solo_su_https() {
        assert_eq!(run1("GET", "/Foto/mare.jpg", Some(MAMMA), false).0.status, 403);
        let (r, _) = run1("GET", "/Foto/mare.jpg", Some(MAMMA), true);
        assert_eq!((r.status, r.body.as_slice()), (200, &b"JPG"[..]));
        assert_eq!(run1("GET", "/Foto/mare.jpg", Some("Basic bWFtbWE6c2JhZw=="), true).0.status, 401, "password sbagliata");
        assert_eq!(run1("GET", "/Foto/mare.jpg", Some("Basic ###"), true).0.status, 401);
    }

    #[test]
    fn senza_accesso_chiede_il_login() {
        let (r, _) = run1("GET", "/Foto/mare.jpg", None, true);
        assert_eq!(r.status, 401);
        assert!(r.headers.iter().any(|h| h.0 == "WWW-Authenticate"));
        assert_eq!(run1("GET", "/Segreti/pin.txt", Some(MAMMA), true).0.status, 404, "chi è dentro non sa che esiste");
    }

    #[test]
    fn scrittura_e_spostamento() {
        let (mut a, sh, mut st, ..) = setup();
        let mut go = |m: &str, p: &str, d: Option<&str>, body: &[u8]| {
            let rq = Request { method: m, path: p, authorization: Some(MAMMA), depth: None, destination: d, body };
            handle(&mut a, &sh, &mut st, &rq, 0, true, None).status
        };
        assert_eq!(go("MKCOL", "/Foto/Estate", None, b""), 201);
        assert_eq!(go("MKCOL", "/Foto/Estate", None, b""), 405);
        assert_eq!(go("PUT", "/Foto/Estate/Mare%20blu.txt", None, b"x"), 201);
        assert_eq!(go("PUT", "/Foto/Estate/Mare%20blu.txt", None, b"yy"), 204);
        assert_eq!(go("MOVE", "/Foto/Estate/Mare%20blu.txt", Some("https://nas.local/Foto/blu.txt"), b""), 201);
        assert_eq!(go("MOVE", "/Foto/blu.txt", Some("/Foto/mare.jpg"), b""), 412);
        assert_eq!(go("GET", "/Foto/blu.txt", None, b""), 200);
        assert_eq!(go("DELETE", "/Foto/blu.txt", None, b""), 204);
        assert_eq!(go("DELETE", "/Foto/blu.txt", None, b""), 404);
        assert_eq!(go("GET", "/Foto/%2e%2e/Segreti/pin.txt", None, b""), 400, "%2e%2e non scavalca la condivisione");
    }

    #[test]
    fn sola_lettura_per_il_figlio() {
        // figlio:x
        let c = "Basic ZmlnbGlvOng=";
        assert_eq!(run1("PUT", "/Foto/x.txt", Some(c), true).0.status, 403);
        assert_eq!(run1("GET", "/Foto/mare.jpg", Some(c), true).0.status, 200);
    }

    #[test]
    fn elenco_propfind() {
        let (mut a, sh, mut st, ..) = setup();
        let rq = Request { method: "PROPFIND", path: "/", authorization: Some(MAMMA), depth: Some("1"), destination: None, body: b"" };
        let r = handle(&mut a, &sh, &mut st, &rq, 0, true, None);
        let t = String::from_utf8(r.body).unwrap();
        assert_eq!(r.status, 207);
        assert!(t.contains("<D:href>/Foto/</D:href>") && !t.contains("Segreti"));
        let rq = Request { method: "PROPFIND", path: "/Foto", authorization: Some(MAMMA), depth: Some("1"), destination: None, body: b"" };
        let t = String::from_utf8(handle(&mut a, &sh, &mut st, &rq, 0, true, None).body).unwrap();
        assert!(t.contains("mare.jpg") && t.contains("<D:getcontentlength>3</D:getcontentlength>"));
        let rq = Request { method: "PROPFIND", path: "/Foto", authorization: Some(MAMMA), depth: Some("infinity"), destination: None, body: b"" };
        assert_eq!(handle(&mut a, &sh, &mut st, &rq, 0, true, None).status, 403);
    }

    #[test]
    fn troppi_tentativi() {
        let (mut a, sh, mut st, ..) = setup();
        for _ in 0..3 {
            handle(&mut a, &sh, &mut st, &req("GET", "/Foto/mare.jpg", Some("Basic bWFtbWE6bm8=")), 0, true, None);
        }
        let r = handle(&mut a, &sh, &mut st, &req("GET", "/Foto/mare.jpg", Some(MAMMA)), 0, true, None);
        assert_eq!(r.status, 429);
        assert!(r.headers.iter().any(|h| h.0 == "Retry-After"));
    }

    #[test]
    fn nomi_con_caratteri_speciali() {
        assert_eq!(unescape("/a%20b%C3%A8").unwrap(), "/a bè");
        assert!(unescape("/a%zz").is_none() && unescape("/a%C3").is_none());
        assert_eq!(escape_href("/Foto/a b&c"), "/Foto/a%20b%26c");
        assert_eq!(xml("a<b&c"), "a&lt;b&amp;c");
    }
}
