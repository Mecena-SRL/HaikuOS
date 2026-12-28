//! Il cliente e il Browser con una rete lenta: tante richieste insieme, chi parte prima, collegamenti che cadono, risposte
//! lasciate a metà, pagine che restano vive intanto. La rete finta va a scatti: ogni byte arriva quando lo dice l'orologio, e
//! nessuna chiamata aspetta.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use web::browser::Browser;
use web::layout::ApproxMeasure;
use web::http::{Client, Connector, HttpError, Request, Response, Stream, With};
use web::net::Context;
use web::url::Url;

/// Quello che è successo sulla rete, con l'ora.
#[derive(Default)]
struct Log {
    now: Cell<u32>,
    lines: RefCell<Vec<String>>,
    /// Collegamenti aperti adesso, e il massimo insieme.
    open: Cell<(usize, usize)>,
}
impl Log {
    fn say(&self, s: String) {
        self.lines.borrow_mut().push(format!("{} {s}", self.now.get()));
    }
    fn has(&self, s: &str) -> usize {
        self.lines.borrow().iter().filter(|l| l.contains(s)).count()
    }
}

/// Un collegamento: si apre dopo 2 scatti, e ogni risposta arriva a pezzi di 10 byte, uno per scatto, dopo altri 2 (e quelli
/// scritti dopo il `?`).
struct Slow {
    log: Rc<Log>,
    host: String,
    born: u32,
    inbox: Vec<u8>,
    out: VecDeque<(u32, u8)>,
    served: usize,
    dead: bool,
}
impl Slow {
    fn serve(&mut self) {
        while let Some(i) = self.inbox.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8(self.inbox[..i + 4].to_vec()).unwrap();
            let len: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().unwrap());
            if self.inbox.len() < i + 4 + len {
                return;
            }
            let body = String::from_utf8(self.inbox.drain(..i + 4 + len).skip(i + 4).collect()).unwrap();
            let mut first = head.split(' ');
            let (method, path) = (first.next().unwrap(), first.next().unwrap());
            let cookie = head.lines().find_map(|l| l.strip_prefix("Cookie: ")).unwrap_or("");
            self.log.say(format!("{method} {}{path} {body}{cookie}", self.host).trim_end().into());
            self.served += 1;
            let r = match path {
                // la seconda richiesta sullo stesso collegamento trova la porta chiusa
                "/uno-solo" | "/cade" if self.served > 1 => {
                    self.dead = true;
                    return;
                }
                "/sempre-giu" => {
                    self.dead = true;
                    return;
                }
                "/vai" => "HTTP/1.1 302 X\r\nLocation: http://b.test/arrivo\r\nContent-Length: 0\r\n\r\n".into(),
                "/meta" => "HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\nciao".into(),
                "/biscotto" => "HTTP/1.1 200 OK\r\nSet-Cookie: a=1\r\nContent-Length: 0\r\n\r\n".into(),
                "/due-volte" => "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nokHTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nfinto".into(),
                _ => {
                    let (kind, text) = PAGES.iter().find(|p| p.0 == path).map_or(("text/plain", path), |p| (p.1, p.2));
                    format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n{text}", text.len())
                }
            };
            let from = self.log.now.get() + 2 + path.split_once('?').map_or(0, |p| p.1.parse().unwrap());
            self.out.extend(r.bytes().enumerate().map(|(i, b)| (from + i as u32 / 10, b)));
        }
    }
}
impl Drop for Slow {
    fn drop(&mut self) {
        let (n, most) = self.log.open.get();
        self.log.open.set((n - 1, most));
    }
}
impl Stream for Slow {
    fn write_all(&mut self, _: &[u8]) -> Result<(), HttpError> {
        panic!("chi non aspetta non chiama write_all");
    }
    fn read(&mut self, _: &mut [u8]) -> Result<usize, HttpError> {
        panic!("chi non aspetta non chiama read");
    }
    fn ready(&mut self) -> Result<bool, HttpError> {
        match &*self.host {
            "giu.test" if self.log.now.get() >= self.born + 2 => Err(HttpError::Transport("rifiutato".into())),
            _ => Ok(self.log.now.get() >= self.born + 2),
        }
    }
    /// Il server prende 100 byte per volta.
    fn send(&mut self, d: &[u8]) -> Result<usize, HttpError> {
        assert!(self.log.now.get() >= self.born + 2, "ancora chiuso");
        let n = d.len().min(100);
        self.inbox.extend(&d[..n]);
        self.serve();
        Ok(n)
    }
    fn recv(&mut self, b: &mut [u8]) -> Result<Option<usize>, HttpError> {
        let n = self.out.iter().take(b.len()).take_while(|x| x.0 <= self.log.now.get()).count();
        for (x, y) in b.iter_mut().zip(self.out.drain(..n)) {
            *x = y.1;
        }
        Ok(if n == 0 && !(self.dead && self.out.is_empty()) { None } else { Some(n) })
    }
    fn quiet(&mut self) -> bool {
        !self.dead && self.out.is_empty()
    }
}

struct Net(Rc<Log>);
impl Connector for Net {
    fn connect(&mut self, host: &str, _: u16, _: bool) -> Result<Box<dyn Stream>, HttpError> {
        let n = self.0.open.get().0 + 1;
        self.0.open.set((n, self.0.open.get().1.max(n)));
        Ok(Box::new(Slow { log: self.0.clone(), host: host.into(), born: self.0.now.get(), inbox: vec![], out: VecDeque::new(), served: 0, dead: false }))
    }
}

fn setup() -> (Client<Net>, Rc<Log>) {
    let log = Rc::new(Log::default());
    (Client::new(Net(log.clone())).with_policies(), log)
}
fn with(c: &Client<Net>) -> With {
    With { cookies: c.cookies.clone(), cache: c.cache.clone(), context: Context::SameSite, route: 0 }
}
fn ask(c: &mut Client<Net>, url: &str, rank: u8) -> u32 {
    let w = with(c);
    c.start(Request::get(Url::parse(url).unwrap()), rank, w)
}
/// Scatti finché tutto è finito: ogni risposta con l'ora in cui è arrivata.
fn run(c: &mut Client<Net>, log: &Log) -> Vec<(u32, u32, Result<Response, HttpError>)> {
    let mut all = vec![];
    for _ in 0..1000 {
        all.extend(c.poll().into_iter().map(|(id, r)| (log.now.get(), id, r)));
        if c.busy() == 0 {
            return all;
        }
        log.now.set(log.now.get() + 1);
    }
    panic!("non finisce: {:?}", log.lines.borrow());
}

#[test]
fn sei_collegamenti_per_sito_e_prima_chi_serve_prima() {
    let (mut c, log) = setup();
    let ids: Vec<u32> = (0..20).map(|i| ask(&mut c, &format!("http://a.test/img{i:02}"), 4)).collect();
    let css = ask(&mut c, "http://a.test/stile", 0);
    let other = ask(&mut c, "http://b.test/altro", 4);
    let all = run(&mut c, &log);
    assert_eq!(all.len(), 22);
    assert_eq!(log.open.get().1, 7, "sei verso il primo sito, uno verso l'altro");
    assert_eq!(c.connections_opened, 7);
    // il foglio di stile, chiesto per ultimo, parte per primo; le immagini nell'ordine in cui sono state chieste
    let first = log.lines.borrow().iter().find(|l| l.contains("a.test")).unwrap().clone();
    assert!(first.contains("/stile"), "{first}");
    let at = |id: u32| all.iter().find(|x| x.1 == id).unwrap().0;
    assert!(at(css) <= at(ids[0]) && at(ids[0]) < at(ids[19]) && at(other) < at(ids[19]));
    assert!(at(ids[19]) < 60, "venti risposte lente insieme, non una dopo l'altra");
}

#[test]
fn redirect_verso_un_altro_sito_e_corpo_a_pezzi() {
    let (mut c, log) = setup();
    let w = with(&c);
    let long = "x".repeat(1000);
    let post = Request { method: "POST".into(), body: long.clone().into_bytes(), ..Request::get(Url::parse("http://a.test/manda").unwrap()) };
    let (a, b) = (ask(&mut c, "http://a.test/vai", 1), c.start(post, 1, w));
    let all = run(&mut c, &log);
    let get = |id: u32| all.iter().find(|x| x.1 == id).unwrap().2.as_ref().unwrap();
    assert_eq!((get(a).url.as_string(), &*get(a).body, get(a).redirects), ("http://b.test/arrivo".into(), &b"/arrivo"[..], 1));
    assert_eq!((&*get(b).body, log.has(&format!("POST a.test/manda {long}"))), (&b"/manda"[..], 1));
}

#[test]
fn un_collegamento_morto_si_rifa_una_volta() {
    let (mut c, log) = setup();
    let a = ask(&mut c, "http://a.test/prima", 1);
    assert!(run(&mut c, &log)[0].2.is_ok() && a > 0);
    // il collegamento tenuto aperto cade appena gli si chiede altro: la richiesta riparte su uno nuovo
    ask(&mut c, "http://a.test/uno-solo", 1);
    assert_eq!(run(&mut c, &log)[0].2.as_ref().unwrap().body, b"/uno-solo");
    assert_eq!((c.connections_opened, log.has("/uno-solo")), (2, 2));
    // chi cade sempre dà errore, dopo due tentativi
    ask(&mut c, "http://a.test/sempre-giu", 1);
    assert_eq!(run(&mut c, &log)[0].2, Err(HttpError::UnexpectedEof));
    assert_eq!(log.has("/sempre-giu"), 2);
    // quello che cambia qualcosa sul server non si rimanda, se il collegamento era nuovo
    let w = with(&c);
    c.start(Request { method: "POST".into(), body: b"x".to_vec(), ..Request::get(Url::parse("http://c.test/sempre-giu").unwrap()) }, 1, w);
    assert!(run(&mut c, &log)[0].2.is_err() && log.has("POST c.test/sempre-giu") == 1);
}

#[test]
fn un_sito_giu_lo_dice_a_tutti_e_non_ferma_gli_altri() {
    let (mut c, log) = setup();
    (0..10).for_each(|i| { ask(&mut c, &format!("http://giu.test/{i}"), 1); });
    let ok = ask(&mut c, "http://a.test/su", 4);
    let all = run(&mut c, &log);
    assert_eq!(all.iter().filter(|x| x.2 == Err(HttpError::Transport("rifiutato".into()))).count(), 10);
    assert!(all.iter().any(|x| x.1 == ok && x.2.is_ok()));
}

#[test]
fn si_smette_di_aspettare() {
    let (mut c, log) = setup();
    let (a, b) = (ask(&mut c, "http://a.test/meta", 1), ask(&mut c, "http://a.test/altro", 1));
    (0..30).for_each(|_| {
        log.now.set(log.now.get() + 1);
        c.poll();
    });
    assert_eq!(c.busy(), 1);
    c.cancel(a);
    assert_eq!((c.busy(), log.open.get().0), (0, 1), "il collegamento a metà si chiude, l'altro resta");
    let _ = b;
    // chi non è ancora partito non parte
    let ids: Vec<u32> = (0..8).map(|i| ask(&mut c, &format!("http://a.test/n{i}"), 1)).collect();
    c.poll();
    ids.into_iter().for_each(|id| c.cancel(id));
    assert!(run(&mut c, &log).is_empty());
}

#[test]
fn cookie_e_cache_di_chi_chiede() {
    let (mut c, log) = setup();
    let alone = With { cookies: Some(Default::default()), cache: None, context: Context::SameSite, route: 0 };
    c.start(Request::get(Url::parse("http://a.test/biscotto").unwrap()), 1, alone.clone());
    run(&mut c, &log);
    assert!(c.cookies.as_ref().unwrap().borrow().cookies.is_empty() && alone.cookies.unwrap().borrow().cookies.len() == 1);
    // un altro percorso di rete non usa gli stessi collegamenti
    let n = c.connections_opened;
    let vpn = With { route: 1, ..with(&c) };
    c.start(Request::get(Url::parse("http://a.test/x").unwrap()), 1, vpn);
    run(&mut c, &log);
    assert_eq!(c.connections_opened, n + 1);
}

#[test]
fn una_risposta_in_piu_non_e_di_nessuno() {
    let (mut c, log) = setup();
    ask(&mut c, "http://a.test/due-volte", 1);
    assert_eq!(run(&mut c, &log)[0].2.as_ref().unwrap().body, b"ok");
    ask(&mut c, "http://a.test/vera", 1);
    assert_eq!(run(&mut c, &log)[0].2.as_ref().unwrap().body, b"/vera");
}

// ── Il Browser su questa rete ─────────────────────────────────────────────────────────────────

/// Indirizzo, tipo e testo.
const PAGES: &[(&str, &str, &str)] = &[
    ("/conta", "text/html", "<title>Conta</title><p id=p>0</p><script>setInterval(() => p.textContent++, 16)</script>"),
    ("/due", "text/html", "<title>Due</title>due"),
    ("/tre", "text/html", "<title>Tre</title>tre"),
    ("/file", "application/zip", "PK"),
    ("/tante", "text/html", "<link rel=stylesheet href=/1.css?30><p id=p>x</p><script src=/2.js></script><script src=/3.js></script><img src=/4.png><img src=/5.png>"),
    ("/2.js", "text/javascript", "p.textContent = 'due'"),
    ("/3.js", "text/javascript", "p.textContent += ' tre'"),
    ("/aspetta", "text/html", "<title>Aspetta</title><p id=p></p><script>fetch('/dati?60').then((r) => r.text()).then((t) => { p.textContent = t })</script>"),
    ("/saluta", "text/html", "<script>onpagehide = () => { navigator.sendBeacon('/ciao', 'x'); fetch('/perso') }; setTimeout(() => { document.cookie = 'k=1'; location.href = '/due' })</script>"),
    ("/smetti", "text/html", "<p id=p></p><script>const a = new AbortController(); fetch('/dati?500', { signal: a.signal }).catch((e) => { p.textContent = e.name }); setTimeout(() => a.abort(), 50)</script>"),
    ("/app", "text/html", "<p id=p></p><script>(async () => { const w = navigator.serviceWorker, get = async (u) => (await fetch(u)).text(), t = performance.now(); w.register('/sw.js');
        await new Promise((ok) => { w.oncontrollerchange = ok }); const r = [await get('/dati?0')], n = performance.now(); r.push(await get('/dati?900'), Math.round((performance.now() - n) / 100)); p.textContent = r })()</script>"),
    ("/sw.js", "text/javascript", "importScripts('/uno.js', '/quattro.js'); addEventListener('install', (e) => { skipWaiting(); e.waitUntil(caches.open('v').then((c) => c.put('/dati', new Response('salvati ' + uno + quattro)))) });
        addEventListener('activate', (e) => e.waitUntil(clients.claim())); addEventListener('fetch', (e) => { const late = new Promise((ok) => setTimeout(ok, 500)).then(() => caches.match('/dati')); e.respondWith(Promise.race([fetch(e.request), late])) })"),
    ("/uno.js", "text/javascript", "var uno = 1"),
    ("/quattro.js", "text/javascript", "importScripts('/uno.js'); var quattro = uno + 3"),
];
const M: ApproxMeasure = ApproxMeasure;

struct Win(Browser, Client<Net>, Rc<Log>);
impl Win {
    fn new() -> Self {
        let (c, log) = setup();
        Win(Browser::new((480.0, 272.0), &M), c, log)
    }
    /// Un giro, di un sessantesimo di secondo: anche la rete fa uno scatto.
    fn turn(&mut self, n: usize) {
        for _ in 0..n {
            self.2.now.set(self.2.now.get() + 1);
            let t = self.0.now + 16.0;
            self.0.tick(&mut self.1, t);
        }
    }
    fn go(&mut self, url: &str) {
        self.0.navigate(&mut self.1, Url::parse(url).unwrap());
    }
    /// Va avanti finché la pagina è arrivata.
    fn wait(&mut self) {
        (0..2000).take_while(|_| { self.turn(1); self.0.busy() }).count();
        assert!(!self.0.busy(), "{:?}", self.2.lines.borrow());
    }
    fn open(&mut self, url: &str) {
        self.go(url);
        self.wait();
    }
    fn text(&self) -> String {
        self.0.layout().unwrap().text()
    }
    fn at(&self, path: &str) -> u32 {
        self.2.lines.borrow().iter().find(|l| l.ends_with(path)).unwrap_or_else(|| panic!("{path}")).split(' ').next().unwrap().parse().unwrap()
    }
}

#[test]
fn la_pagina_di_prima_resta_viva_finche_arriva_la_nuova() {
    let mut w = Win::new();
    w.open("http://a.test/conta");
    let n: u32 = w.text().parse().unwrap();
    w.go("http://a.test/due");
    w.turn(5);
    assert_eq!((w.0.tab().title(), w.0.tab().going(), w.0.loading()), ("Conta", Some("http://a.test/due"), true));
    assert!(w.text().parse::<u32>().unwrap() >= n + 4, "continua a contare");
    w.wait();
    assert_eq!((w.0.tab().title(), w.0.tab().going(), w.0.tab().entries.len()), ("Due", None, 2));
    // il tasto per fermare: resta la pagina, col suo indirizzo, e la rete torna libera
    w.go("http://a.test/tre");
    w.turn(2);
    w.0.stop();
    assert_eq!((w.0.loading(), w.0.tab().address.as_str()), (false, "http://a.test/due"));
    w.turn(40);
    assert_eq!((w.0.tab().title(), w.1.busy()), ("Due", 0));
    // una scelta nuova toglie quella di prima
    w.go("http://a.test/conta");
    w.turn(2);
    w.open("http://a.test/tre");
    w.turn(20);
    assert_eq!((w.0.tab().title(), w.0.tab().entries.len()), ("Tre", 3));
    // un file si salva, e la pagina resta
    w.open("http://a.test/file");
    assert_eq!((w.0.tab().title(), w.0.tab().address.as_str(), w.0.downloads.len()), ("Tre", "http://a.test/tre", 1));
    // tornare indietro ferma quello che stava arrivando
    w.go("http://a.test/conta");
    w.turn(1);
    assert!(w.0.back(&mut w.1) && !w.0.loading());
    w.turn(40);
    assert_eq!((w.0.tab().title(), w.0.tab().index, w.0.tab().entries.len()), ("Due", 1, 3));
}

#[test]
fn una_pagina_chiede_tutto_insieme() {
    let mut w = Win::new();
    w.go("http://a.test/tante");
    while w.2.has("/5.png") == 0 {
        w.turn(1);
    }
    let all: Vec<u32> = ["/1.css?30", "/2.js", "/3.js", "/4.png", "/5.png"].map(|p| w.at(p)).into();
    assert!(all.iter().max().unwrap() - all.iter().min().unwrap() <= 3, "{all:?}");
    // il primo fotogramma e gli script aspettano il foglio di stile
    w.turn(20);
    assert!(w.0.layout().unwrap().items.is_empty());
    w.wait();
    assert_eq!(w.text(), "due tre");
}

#[test]
fn chi_lascia_la_pagina_non_perde_le_risposte() {
    let mut w = Win::new();
    w.go("http://a.test/aspetta");
    while w.2.has("/dati?60") == 0 {
        w.turn(1);
    }
    w.go("http://a.test/due");
    w.turn(100);
    assert_eq!(w.0.tab().title(), "Due");
    assert!(w.0.back(&mut w.1));
    w.turn(3);
    assert_eq!((w.0.tab().title(), w.text().as_str()), ("Aspetta", "/dati?60"));
    // un cookie scritto un attimo prima parte già con la pagina nuova; il saluto arriva, il resto no
    w.open("http://a.test/saluta");
    w.wait();
    w.turn(40);
    assert_eq!((w.0.tab().title(), w.2.has("GET a.test/due k=1"), w.2.has("POST a.test/ciao xk=1"), w.2.has("/perso")), ("Due", 1, 1, 0));
    // chi non vuole più una risposta libera la rete
    w.open("http://a.test/smetti");
    w.turn(5);
    assert_eq!((w.text().as_str(), w.1.busy()), ("AbortError", 0));
}

#[test]
fn il_service_worker_non_aspetta_una_rete_lenta() {
    let mut w = Win::new();
    w.open("https://a.test/app");
    w.turn(200);
    // la prima dalla rete; la seconda dopo mezzo secondo da quello che aveva salvato
    assert_eq!(w.text(), "/dati?0,salvati 14,5", "{:?} {:?}", w.0.console, w.2.lines.borrow());
}
