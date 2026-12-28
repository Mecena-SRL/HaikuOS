//! Cookie, HSTS e cache HTTP nel client, con un trasporto simulato che registra le richieste.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use web::http::{Client, Connector, HttpError, Stream};
use web::net::{parse_http_date, Context, CookieJar, Hsts};
use web::url::Url;

#[derive(Default)]
struct Script {
    requests: Vec<String>,
    responses: VecDeque<String>,
}

struct Mock(Arc<Mutex<Script>>, Vec<u8>);

impl Stream for Mock {
    fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
        let mut s = self.0.lock().unwrap();
        s.requests.push(String::from_utf8_lossy(d).to_string());
        self.1 = s.responses.pop_front().expect("risposta mancante").into_bytes();
        Ok(())
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        let n = self.1.len().min(b.len());
        b[..n].copy_from_slice(&self.1[..n]);
        self.1.drain(..n);
        Ok(n)
    }
}

struct Net(Arc<Mutex<Script>>);

impl Connector for Net {
    fn connect(&mut self, _h: &str, _p: u16, _tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        Ok(Box::new(Mock(self.0.clone(), Vec::new())))
    }
}

fn setup(responses: &[&str]) -> (Client<Net>, Arc<Mutex<Script>>) {
    let sc = Arc::new(Mutex::new(Script { requests: vec![], responses: responses.iter().map(|s| s.to_string()).collect() }));
    (Client::new(Net(sc.clone())).with_policies(), sc)
}

fn ok(extra: &str, body: &str) -> String {
    format!("HTTP/1.1 200 OK\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len())
}

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[test]
fn data_http_in_secondi_unix() {
    assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
    assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
    assert_eq!(parse_http_date("Sunday, 06-Nov-94 08:49:37 GMT"), Some(784_111_777));
    assert_eq!(parse_http_date("boh"), None);
}

#[test]
fn cookie_inviato_alla_richiesta_successiva() {
    let (mut c, sc) = setup(&[&ok("Set-Cookie: sid=abc; Path=/; HttpOnly\r\nSet-Cookie: tema=scuro; Max-Age=60\r\n", "a"), &ok("", "b")]);
    c.now = 1000;
    c.get(&u("http://esempio.test/login")).unwrap();
    c.get(&u("http://esempio.test/area")).unwrap();
    let r = sc.lock().unwrap().requests.clone();
    assert!(!r[0].contains("Cookie:"));
    assert!(r[1].contains("Cookie: sid=abc; tema=scuro"), "{}", r[1]);
    // Dopo la scadenza (Max-Age) resta solo il cookie di sessione.
    sc.lock().unwrap().responses.push_back(ok("", "c"));
    c.now = 1100;
    c.get(&u("http://esempio.test/area")).unwrap();
    assert!(sc.lock().unwrap().requests[2].contains("Cookie: sid=abc\r\n"));
}

#[test]
fn cookie_regole_di_sicurezza() {
    let mut j = CookieJar::new();
    let mut h = web::http::Headers::default();
    // Secure da http: rifiutato. SameSite=None senza Secure: rifiutato. Dominio di un altro sito: rifiutato.
    for line in ["a=1; Secure", "b=1; SameSite=None", "c=1; Domain=altro.test", "d=1; Domain=com", "__Host-e=1; Secure; Path=/"] {
        h.0.push(("Set-Cookie".into(), line.into()));
    }
    assert_eq!(j.store(&u("http://www.esempio.test/"), &h, 0, Context::SameSite), 0);
    let mut h = web::http::Headers::default();
    for line in ["a=1; Secure", "b=1; Domain=esempio.test", "c=1; SameSite=Strict", "d=1; SameSite=None; Secure"] {
        h.0.push(("Set-Cookie".into(), line.into()));
    }
    assert_eq!(j.store(&u("https://www.esempio.test/x"), &h, 0, Context::SameSite), 4);
    let url = u("https://www.esempio.test/z");
    // Stesso sito: tutti. Da altro sito con clic: non lo Strict. Da sotto-risorsa: solo SameSite=None.
    assert_eq!(j.header_for(&url, 0, Context::SameSite).matches('=').count(), 4);
    assert!(!j.header_for(&url, 0, Context::CrossTopLevel).contains("c=1"));
    assert_eq!(j.header_for(&url, 0, Context::CrossSite), "d=1");
    // Sottodominio: solo il cookie con Domain; mai su http (Secure).
    assert_eq!(j.header_for(&u("https://altro.esempio.test/"), 0, Context::SameSite), "b=1");
    assert_eq!(j.header_for(&u("http://www.esempio.test/z"), 0, Context::SameSite), "b=1; c=1");
    // Blocco delle terze parti.
    j.block_third_party = true;
    assert_eq!(j.header_for(&url, 0, Context::CrossSite), "");
    j.clear_site("esempio.test");
    assert!(j.cookies.is_empty());
}

#[test]
fn cookie_strani_e_troppi() {
    let mut j = CookieJar::new();
    let (a, b) = (u("https://a.test/"), u("https://x.b.test/"));
    assert!(j.bake(&a, "mio=1", 0));
    // un mese scritto con lettere accentate, caratteri di controllo
    assert!(j.bake(&a, "data=1; expires=Sun, 06 \u{e9}\u{e9} 1994 08:49:37 GMT", 0));
    assert!(!j.bake(&a, "a=1\u{1}2", 0));
    // un sito che ne mette troppi perde i suoi, non quelli degli altri; uno riscritto resta al suo posto
    (0..400).for_each(|i| assert!(j.bake(&b, &format!("n{i}=1; Domain=b.test"), 0)));
    assert!(j.bake(&b, "n300=2; Domain=b.test", 0));
    let v = j.visible(&b, 0);
    assert!(v.starts_with("n220=1; ") && v.ends_with("n399=1") && v.contains("n300=2; n301"), "{v}");
    assert_eq!(j.visible(&a, 0), "mio=1; data=1");
}

#[test]
fn hsts_porta_http_su_https() {
    let mut h = Hsts::default();
    let mut hd = web::http::Headers::default();
    hd.0.push(("Strict-Transport-Security".into(), "max-age=600; includeSubDomains".into()));
    h.store(&u("https://banca.test/"), &hd, 100);
    assert_eq!(h.upgrade(&u("http://banca.test/x"), 200).as_string(), "https://banca.test/x");
    assert_eq!(h.upgrade(&u("http://www.banca.test:80/x"), 200).as_string(), "https://www.banca.test/x");
    assert_eq!(h.upgrade(&u("http://banca.test/x"), 701).scheme(), "http"); // scaduto
    assert_eq!(h.upgrade(&u("http://altra.test/"), 200).scheme(), "http");
    // Da http l'intestazione si ignora.
    let mut h2 = Hsts::default();
    h2.store(&u("http://x.test/"), &hd, 0);
    assert!(!h2.is_known("x.test", 1));
}

#[test]
fn cache_fresca_senza_rete_e_rivalidazione() {
    let (mut c, sc) = setup(&[
        &ok("Cache-Control: max-age=60\r\nETag: \"v1\"\r\n", "corpo"),
        "HTTP/1.1 304 Not Modified\r\nCache-Control: max-age=60\r\nContent-Length: 0\r\n\r\n",
        &ok("Cache-Control: no-store\r\n", "x"),
        &ok("Cache-Control: no-store\r\n", "y"),
    ]);
    let url = u("http://esempio.test/r");
    c.now = 1000;
    assert_eq!(c.get(&url).unwrap().body, b"corpo");
    c.now = 1030;
    let r = c.get(&url).unwrap(); // fresca: nessuna richiesta
    assert_eq!(r.body, b"corpo");
    assert_eq!(sc.lock().unwrap().requests.len(), 1);
    c.now = 1100; // scaduta: richiesta condizionale, il 304 riusa il corpo
    let r = c.get(&url).unwrap();
    assert_eq!(r.body, b"corpo");
    let req = sc.lock().unwrap().requests[1].clone();
    assert!(req.contains("If-None-Match: \"v1\""), "{req}");
    c.now = 1110; // rinnovata dal 304: di nuovo fresca
    c.get(&url).unwrap();
    assert_eq!(sc.lock().unwrap().requests.len(), 2);
    // no-store: mai in cache.
    let nostore = u("http://esempio.test/n");
    c.get(&nostore).unwrap();
    c.get(&nostore).unwrap();
    assert_eq!(sc.lock().unwrap().requests.len(), 4);
}
