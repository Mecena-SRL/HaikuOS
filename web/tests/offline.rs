//! App offline: localStorage, IndexedDB, Cache API, service worker, manifest, archivio su disco, isolamento per origine,
//! schede dello stesso sito che si parlano.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use web::browser::Browser;
use web::http::{Client, Connector, HttpError, Stream};
use web::layout::ApproxMeasure;
use web::storage::{Storage, ACTIVE};
use web::vault::Disk;

struct Site(Rc<Cell<bool>>, Rc<Cell<u32>>);
struct Canned(Vec<u8>);

const SW: &str = "self.addEventListener('install', e => { e.waitUntil(caches.open('v1').then(c => c.addAll(['/', '/app.js']))); self.skipWaiting() });
self.addEventListener('activate', e => e.waitUntil(clients.claim()));
self.addEventListener('fetch', e => e.respondWith(caches.match(e.request).then(r => r || fetch(e.request))));";

/// Le pagine di `dati.test`: `out` scrive nella pagina, `apri` apre la base di dati `b` col magazzino `s` e l'indice `t`.
const COMMON: &str = "const out = (...a) => document.getElementById('p').append(a.join(' ') + ';'), fine = (t) => new Promise((ok) => { t.oncomplete = () => ok('fatta'); t.onabort = () => ok('annullata') });
const prendi = (q) => new Promise((ok, no) => { q.onsuccess = () => ok(q.result); q.onerror = (e) => { e.preventDefault(); no(q.error) } });
const apri = (v, f = (d) => d.createObjectStore('s').createIndex('t', 't')) => { const r = indexedDB.open('b', v); r.onupgradeneeded = () => f(r.result, r.transaction); r.onblocked = () => out('bloccata'); return prendi(r) };";
const DATI: &[(&str, &str)] = &[
    ("/copia", "const o = { d: new Date(5), m: new Map([[1, { a: 1 }]]), s: new Set('ab'), r: /a+/gi, u: undefined, n: -0, b: 12n, e: new TypeError('x'), a: [1, , 3], f: new File(['ciao'], 'f.txt') }; o.io = o;
        const c = structuredClone(o); out(c !== o && c.io === c, c.d.getTime(), c.m.get(1).a, [...c.s].join(''), c.r, 'u' in c, Object.is(c.n, -0), c.b, c.e.name + c.e.message, 1 in c.a, c.a.length, c.f.name, await c.f.text());
        const b = new ArrayBuffer(4), t = structuredClone({ b, v: new Uint8Array(b, 1) }, { transfer: [b] }); out(b.byteLength, t.v.buffer === t.b, t.v.length);
        try { structuredClone({ f() {} }) } catch (e) { out(e.name) }"),
    ("/scrivi", "const d = await apri(2), t = d.transaction('s', 'readwrite'), s = t.objectStore('s'); for (const k of [3, 'b', 1, new Date(7), [1, 'x'], 'a']) s.put({ t: typeof k, k }, k);
        out(await fine(t)); const u = d.transaction('s', 'readwrite'); u.objectStore('s').clear(); u.objectStore('s').add(1, 1); u.objectStore('s').add(2, 1); out(await fine(u));"),
    ("/leggi", "const d = await apri(2), s = d.transaction('s').objectStore('s'); out(d.version, (await prendi(s.getAllKeys())).map((k) => k instanceof Date ? 'data' : k).join('|'), (await prendi(s.index('t').getAll('string'))).map((v) => v.k).join(''));
        const v = []; let c = await prendi(s.openCursor(IDBKeyRange.bound(1, 'a', true), 'prev')); while (c) { v.push(c.value.t); c.continue(); c = await prendi(c.request) } out(v.join(' '));
        out((await indexedDB.databases()).map((b) => b.name + b.version).join(), (await prendi(s.get(new Date(7)))).k.getTime());"),
    ("/uno", "const c = new BroadcastChannel('c'), d = await apri(1); c.onmessage = (e) => { out('uno ha', e.data.x.getTime()); c.postMessage('ciao') }; d.onversionchange = (e) => { out('cambia', e.oldVersion, e.newVersion); d.close() };
        addEventListener('storage', (e) => out(e.key, e.oldValue, e.newValue)); navigator.locks.request('l', () => new Promise((ok) => setTimeout(ok, 150))).then(() => out('lasciata'));"),
    ("/due", "const c = new BroadcastChannel('c'); c.onmessage = (e) => out('due ha', e.data); c.postMessage({ x: new Date(9) }); localStorage.k = 1; localStorage.k = 2;
        out(await navigator.locks.request('l', { ifAvailable: true }, (l) => l === null)); navigator.locks.request('l', () => out('mia')); const d = await apri(2, (d) => d.createObjectStore('z')); out(d.version, [...d.objectStoreNames])"),
    ("/esce", "const d = await apri(1); addEventListener('pagehide', () => { const s = d.transaction('s', 'readwrite').objectStore('s'); s.put('uscendo', 1).onsuccess = () => s.put('ancora', 2) }); out('pronta')"),
    ("/uscita", "const d = await apri(1); out(await prendi(d.transaction('s').objectStore('s').getAll()))"),
    ("/insieme", "await navigator.serviceWorker.register('/insieme.js'); await navigator.serviceWorker.ready; const d = await apri(1), t = d.transaction('s', 'readwrite'), s = t.objectStore('s');
        const r = new Promise((ok) => s.put('della pagina', 1).onsuccess = () => { ok(fetch('/dal-worker').then((r) => r.text())); s.put('anche', 2) }); out(await fine(t), await r)"),
    ("/modulo", "out('intanto')</script><script type=module src=/manca.js onerror=\"out('non arriva')\" onload=\"out('caricato')\"></script><script type=module>import '/manca2.js'; out('mai')"),
];
const INSIEME: &str = "addEventListener('activate', (e) => e.waitUntil(clients.claim())); addEventListener('install', () => skipWaiting());
addEventListener('fetch', (e) => { if (e.request.url.endsWith('/dal-worker')) e.respondWith(apri(1).then((d) => prendi(d.transaction('s').objectStore('s').getAll())).then((v) => new Response(v.join()))) });";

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
            ("dati.test", "/insieme.js") => (200, "text/javascript", format!("{COMMON}\n{INSIEME}")),
            ("dati.test", p) if DATI.iter().any(|d| d.0 == p) => (200, "text/html", format!("<p id=p></p><script>{COMMON}</script><script type=module>{}</script>", DATI.iter().find(|d| d.0 == p).unwrap().1)),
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

/// Un disco che resta fra un avvio e l'altro.
#[derive(Default)]
struct Ram(RefCell<BTreeMap<String, Vec<u8>>>);
impl Disk for Ram {
    fn list(&self, head: &str) -> Vec<(String, u64)> {
        self.0.borrow().iter().filter(|f| f.0.starts_with(head)).map(|f| (f.0.clone(), f.1.len() as u64)).collect()
    }
    fn read(&self, name: &str, at: u64, n: usize) -> Option<Vec<u8>> {
        self.0.borrow().get(name)?.get(at as usize..at as usize + n).map(|b| b.to_vec())
    }
    fn write(&self, name: &str, at: u64, b: &[u8]) -> bool {
        let mut all = self.0.borrow_mut();
        let f = all.entry(name.into()).or_default();
        f.truncate(at as usize);
        f.extend_from_slice(b);
        true
    }
    fn remove(&self, name: &str) {
        self.0.borrow_mut().remove(name);
    }
    fn sync(&self) -> bool {
        true
    }
    fn room(&self) -> u64 {
        1 << 40
    }
}

/// Una finestra del Browser con gli archivi `s`.
fn window(s: &Storage) -> (Browser, Client<Site>, Rc<Cell<bool>>) {
    let (mut b, mut c, down) = setup();
    b.storage = s.clone();
    c.cookies = Some(s.jar());
    (b, c, down)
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
        let s = b.storage.get("https://app.test").unwrap();
        let s = s.borrow();
        assert!(s.workers.iter().any(|w| w.state == ACTIVE && w.scope == "/"));
        let urls: Vec<_> = s.replies(Some("v1")).map(|e| e.1).collect();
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
fn offline_sopravvive_allo_spegnimento() {
    let disk = Rc::new(Ram::default());
    let (mut b, mut c, _) = window(&Storage::on(disk.clone()));
    go(&mut b, &mut c, "https://app.test/");
    b.storage.save();
    // la corrente è andata via qui: quello che la finestra fa chiudendosi non conta
    let disk2 = Rc::new(Ram(disk.0.clone()));
    let (mut b, mut c, down) = window(&Storage::on(disk2.clone()));
    down.set(true);
    assert!(go(&mut b, &mut c, "https://app.test/").contains("da app.js"));
    // cancellare vale anche per la pagina aperta, e per il disco
    b.storage.clear("*");
    assert!(b.storage.get("https://app.test").unwrap().borrow().workers.is_empty() && disk2.0.borrow().is_empty());
    assert!(!go(&mut b, &mut c, "https://app.test/").contains("da app.js"));
}

#[test]
fn cookie_uguali_in_ogni_finestra_e_salvati() {
    let disk = Rc::new(Ram::default());
    let s = Storage::on(disk.clone());
    let u = web::url::Url::parse("https://a.test/").unwrap();
    let (_b, c, _) = window(&s);
    let bake = |line: &str| c.cookies.as_ref().unwrap().borrow_mut().bake(&u, line, 1000);
    assert!(bake("resta=1; max-age=500; SameSite=Strict") && bake("sessione=2") && bake("via=3; max-age=500") && bake("via=; max-age=0"));
    let (_b2, c2, _) = window(&s);
    let see = |c: &Client<Site>, now| c.cookies.as_ref().unwrap().borrow().header_for(&u, now, web::net::Context::SameSite);
    assert_eq!(see(&c2, 1100), "resta=1; sessione=2");
    s.save();
    let (_b3, c3, _) = window(&Storage::on(Rc::new(Ram(disk.0.clone()))));
    assert_eq!(see(&c3, 1100), "resta=1", "dopo un riavvio i cookie di sessione non ci sono più");
    assert_eq!(see(&c3, 1600), "", "scaduto");
    drop((_b, c, _b2, c2));
    assert_eq!(see(&window(&s).1, 1100), "resta=1", "chiuse tutte le finestre la sessione è finita");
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
    // un'altra finestra con gli stessi archivi
    let (mut b2, mut c2, _) = window(&b.storage);
    assert!(go(&mut b2, &mut c2, "https://a.test/leggi").contains("a=1 s=null"));
    assert!(go(&mut b2, &mut c2, "https://b.test/leggi").contains("a=null"));
}

#[test]
fn private_tabs_use_a_separate_discarded_store() {
    let disk = Rc::new(Ram::default());
    let (mut b, mut c, _) = window(&Storage::on(disk.clone()));
    b.new_private_tab();
    go(&mut b, &mut c, "https://a.test/");
    b.storage.save();
    assert!(disk.0.borrow().is_empty(), "niente sul disco");
    assert!(go(&mut b, &mut c, "https://a.test/leggi").contains("a=1"));
    let p = b.active;
    b.close_tab(p);
    assert!(b.private_storage.get("https://a.test").unwrap().borrow_mut().local().is_empty());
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


/// Il testo di una pagina di `dati.test`.
fn dati(b: &mut Browser, c: &mut Client<Site>, path: &str) -> String {
    go(b, c, &format!("https://dati.test{path}"))
}

#[test]
fn copia_strutturata() {
    let (mut b, mut c, _) = setup();
    assert_eq!(dati(&mut b, &mut c, "/copia"), "true 5 1 ab /a+/gi true true 12 TypeErrorx false 3 f.txt ciao;0 true 3;DataCloneError;");
}

#[test]
fn indexeddb_resta_dopo_un_riavvio() {
    let disk = Rc::new(Ram::default());
    let (mut b, mut c, _) = window(&Storage::on(disk.clone()));
    assert_eq!(dati(&mut b, &mut c, "/scrivi"), "fatta;annullata;");
    b.storage.save();
    let (mut b, mut c, _) = window(&Storage::on(Rc::new(Ram(disk.0.clone()))));
    assert_eq!(dati(&mut b, &mut c, "/leggi"), "2 1|3|data|a|b|1,x ab;string object number;b2 7;");
}

#[test]
fn due_finestre_dello_stesso_sito_si_parlano() {
    let (mut b, mut c, _) = setup();
    let (mut b2, mut c2, _) = window(&b.storage);
    assert_eq!(dati(&mut b, &mut c, "/uno"), "");
    // la seconda trova la serratura chiusa, e aspetta che la prima chiuda la base di dati
    let read = |b: &mut Browser| b.layout().unwrap().text();
    assert_eq!(dati(&mut b2, &mut c2, "/due"), "true;");
    b.settle(&mut c, 100.0);
    assert_eq!(read(&mut b), "uno ha 9;k 1;k 1 2;cambia 1 2;lasciata;");
    b2.settle(&mut c2, 100.0);
    assert_eq!(read(&mut b2), "true;due ha ciao;mia;2 s,z;");
}

#[test]
fn quello_che_si_scrive_uscendo_resta() {
    let (mut b, mut c, _) = setup();
    assert_eq!(dati(&mut b, &mut c, "/esce"), "pronta;");
    assert_eq!(dati(&mut b, &mut c, "/uscita"), "uscendo,ancora;");
}

#[test]
fn pagina_e_worker_sulla_stessa_base_di_dati() {
    let (mut b, mut c, _) = setup();
    assert_eq!(dati(&mut b, &mut c, "/insieme"), "fatta della pagina,anche;");
}

#[test]
fn un_modulo_che_non_arriva_da_un_errore() {
    let (mut b, mut c, _) = setup();
    assert_eq!(dati(&mut b, &mut c, "/modulo"), "intanto;non arriva;");
}
