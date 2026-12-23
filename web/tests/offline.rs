//! App offline: localStorage, Cache API, service worker, manifest, esportazione, isolamento per origine.

use std::cell::Cell;
use std::rc::Rc;
use web::browser::Browser;
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::ApproxMeasure;
use web::storage::ACTIVE;

struct Site(Rc<Cell<bool>>, Rc<Cell<u32>>);
struct Canned(Vec<u8>);

const SW: &str = "self.addEventListener('install', e => { e.waitUntil(caches.open('v1').then(c => c.addAll(['/', '/app.js']))); self.skipWaiting() });
self.addEventListener('activate', e => e.waitUntil(clients.claim()));
self.addEventListener('fetch', e => e.respondWith(caches.match(e.request).then(r => r || fetch(e.request))));";

impl Stream for Canned {
    fn write_all(&mut self, req: &[u8]) -> Result<(), HttpError> {
        let line = String::from_utf8_lossy(req);
        let path = line.split(' ').nth(1).unwrap_or("/").to_string();
        let host = line.lines().find_map(|l| l.strip_prefix("Host: ")).unwrap_or("").to_string();
        let (status, ctype, body): (u16, &str, String) = match (host.as_str(), path.as_str()) {
            ("app.test", "/") => (200, "text/html", "<title>App</title><link rel=manifest href=/m.json><p id=p>rete</p><script src=/app.js></script><script>navigator.serviceWorker.register('/sw.js')</script>".into()),
            ("app.test", "/app.js") => (200, "text/javascript", "document.getElementById('p').textContent = 'da app.js ' + navigator.onLine".into()),
            ("app.test", "/sw.js") => (200, "text/javascript", SW.into()),
            ("app.test", "/m.json") => (200, "application/manifest+json", r##"{"name":"Mia App","short_name":"Mia","start_url":"/?s=1","theme_color":"#123456","icons":[{"src":"i/192.png","sizes":"192x192","type":"image/png"}]}"##.into()),
            ("x.test", "/") => (200, "text/html", "<p id=p>x</p><script>navigator.serviceWorker.register('https://evil.test/sw.js').then(() => document.getElementById('p').textContent = 'reg', e => document.getElementById('p').textContent = e.name)</script>".into()),
            ("evil.test", "/sw.js") => (200, "text/javascript", SW.into()),
            ("plain.test", "/sw.js") => (200, "text/javascript", SW.into()),
            ("plain.test", "/") => (200, "text/html", "<p id=p>x</p><script>navigator.serviceWorker.register('/sw.js').then(() => document.getElementById('p').textContent = 'reg', e => document.getElementById('p').textContent = e.name)</script>".into()),
            ("local.test", "/") => (200, "text/html", "<p id=p>x</p><script>document.getElementById('p').textContent = 'sw=' + ('serviceWorker' in navigator)</script>".into()),
            ("a.test", "/") => (200, "text/html", "<p id=p>x</p><script>localStorage.setItem('a', '1'); localStorage.b = '2'; sessionStorage.setItem('s', 'x'); document.getElementById('p').textContent = localStorage.getItem('a') + localStorage.b + localStorage.length + localStorage.nulla + sessionStorage.s</script>".into()),
            ("a.test", "/leggi") => (200, "text/html", "<p id=p>x</p><script>document.getElementById('p').textContent = 'a=' + localStorage.getItem('a') + ' s=' + sessionStorage.getItem('s')</script>".into()),
            ("b.test", "/leggi") => (200, "text/html", "<p id=p>x</p><script>document.getElementById('p').textContent = 'a=' + localStorage.getItem('a') + ' n=' + localStorage.length</script>".into()),
            ("quota.test", "/") => (200, "text/html", "<p id=p>x</p><script>var r = 'ok', i; try { var s = 'x'; for (var k = 0; k < 20; k++) s += s; for (var i = 0; i < 6; i++) localStorage.setItem('k' + i, s) } catch (e) { r = e.name + i } document.getElementById('p').textContent = r + localStorage.length</script>".into()),
            ("cache.test", "/") => (200, "text/html", "<p id=p>x</p><script>caches.open('c').then(c => c.put('/x', new Response('ciao', {status: 201, headers: {'x-k': 'v'}})).then(() => c.match('/x')).then(r => r.text().then(t => { document.getElementById('p').textContent = r.status + t + r.headers.get('x-k'); return caches.keys() })).then(k => { document.getElementById('p').textContent += k.join() }))</script>".into()),
            _ => (404, "text/html", "<title>404</title>".into()),
        };
        self.0 = format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes();
        Ok(())
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        let n = b.len().min(self.0.len());
        b[..n].copy_from_slice(&self.0[..n]);
        self.0.drain(..n);
        Ok(n)
    }
}

impl Connector for Site {
    fn connect(&mut self, host: &str, _p: u16, _tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        self.1.set(self.1.get() + 1);
        if self.0.get() {
            return Err(HttpError::Transport("offline".into()));
        }
        let _ = host;
        Ok(Box::new(Canned(Vec::new())))
    }
}

const M: ApproxMeasure = ApproxMeasure;

fn setup() -> (Browser, Client<Site>, Rc<Cell<bool>>) {
    let down = Rc::new(Cell::new(false));
    (Browser::new((480.0, 272.0), &M), Client::new(Site(down.clone(), Rc::new(Cell::new(0)))), down)
}

fn go(b: &mut Browser, c: &mut Client<Site>, url: &str) -> String {
    b.tabs[b.active].address = url.to_string();
    b.submit_address(c);
    b.settle(c, 100.0);
    b.layout().map(|p| p.text()).unwrap_or_default()
}

#[test]
fn offline_app_renders_from_service_worker_cache() {
    let (mut b, mut c, down) = setup();
    assert!(go(&mut b, &mut c, "https://app.test/").contains("da app.js true"));
    {
        let s = b.storage.origins.get("https://app.test").unwrap().borrow();
        assert!(s.workers.iter().any(|w| w.state == ACTIVE && w.scope == "/"));
        let urls: Vec<_> = s.caches[0].1.iter().map(|e| e.url.as_str()).collect();
        assert_eq!(urls, ["https://app.test/", "https://app.test/app.js"]);
    }
    // rete giù: la pagina e il suo script arrivano dalla cache del worker
    down.set(true);
    b.set_online(false);
    let t = go(&mut b, &mut c, "https://app.test/");
    assert!(t.contains("da app.js false"), "{t}");
    // senza worker la stessa pagina offline non si carica
    let t = go(&mut b, &mut c, "https://plain.test/");
    assert!(!t.contains("reg"));
}

#[test]
fn offline_survives_export_import() {
    let (mut b, mut c, down) = setup();
    go(&mut b, &mut c, "https://app.test/");
    let dump = b.export_storage();
    let (mut b2, mut c2, down2) = setup();
    b2.import_storage(&dump);
    down2.set(true);
    assert!(go(&mut b2, &mut c2, "https://app.test/").contains("da app.js"));
    let _ = down;
}

#[test]
fn manifest_is_parsed() {
    let (mut b, mut c, _) = setup();
    go(&mut b, &mut c, "https://app.test/");
    let m = b.manifest(&mut c).expect("manifest");
    assert_eq!((m.name.as_str(), m.short_name.as_str()), ("Mia App", "Mia"));
    assert_eq!(m.start_url, "https://app.test/?s=1");
    assert_eq!(m.theme_color.as_deref(), Some("#123456"));
    assert_eq!(m.icons[0].src, "https://app.test/i/192.png");
    assert_eq!(m.icons[0].sizes, "192x192");
}

#[test]
fn service_worker_needs_secure_origin() {
    let (mut b, mut c, _) = setup();
    assert!(go(&mut b, &mut c, "https://x.test/").contains("SecurityError"), "script di un'altra origine");
    assert!(go(&mut b, &mut c, "https://plain.test/").contains("reg"));
    assert!(go(&mut b, &mut c, "http://local.test/").contains("sw=false"));
}

#[test]
fn local_storage_persists_and_is_isolated() {
    let (mut b, mut c, _) = setup();
    assert!(go(&mut b, &mut c, "https://a.test/").contains("122undefinedx"), "chiavi come proprietà");
    assert!(go(&mut b, &mut c, "https://a.test/").contains("122undefinedx"), "ricarica");
    assert!(go(&mut b, &mut c, "https://a.test/leggi").contains("a=1 s=x"));
    // altra origine (anche stesso host con schema diverso): niente
    assert!(go(&mut b, &mut c, "https://b.test/leggi").contains("a=null n=0"));
    assert!(go(&mut b, &mut c, "http://a.test/leggi").contains("a=null s=null"));
    // altra scheda: sessionStorage separato, localStorage condiviso
    b.new_tab();
    assert!(go(&mut b, &mut c, "https://a.test/leggi").contains("a=1 s=null"));
    // esporta/importa
    let dump = b.export_storage();
    let (mut b2, mut c2, _) = setup();
    b2.import_storage(&dump);
    assert!(go(&mut b2, &mut c2, "https://a.test/leggi").contains("a=1 s=null"));
    assert!(go(&mut b2, &mut c2, "https://b.test/leggi").contains("a=null"));
}

#[test]
fn private_tabs_use_a_separate_discarded_store() {
    let (mut b, mut c, _) = setup();
    b.new_private_tab();
    go(&mut b, &mut c, "https://a.test/");
    assert!(b.export_storage().lines().all(|l| !l.starts_with("L ")), "niente nell'export");
    assert!(go(&mut b, &mut c, "https://a.test/leggi").contains("a=1"));
    let p = b.active;
    b.close_tab(p);
    assert!(b.private_storage.origins.is_empty());
    assert!(go(&mut b, &mut c, "https://a.test/leggi").contains("a=null"));
}

#[test]
fn quota_is_enforced() {
    let (mut b, mut c, _) = setup();
    let t = go(&mut b, &mut c, "https://quota.test/");
    assert!(t.contains("QuotaExceededError4"), "{t}");
    assert!(t.ends_with("4"), "{t}");
}

#[test]
fn cache_api_roundtrip() {
    let (mut b, mut c, _) = setup();
    let t = go(&mut b, &mut c, "https://cache.test/");
    assert!(t.contains("201civ") || t.contains("201ciaov"), "{t}");
    assert!(t.ends_with('c'), "{t}");
}

