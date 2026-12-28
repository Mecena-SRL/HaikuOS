//! Il cliente con una rete lenta: tante richieste insieme, chi parte prima, collegamenti che cadono, risposte lasciate a metà.
//! La rete finta va a scatti: ogni byte arriva quando lo dice l'orologio, e nessuna chiamata aspetta.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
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

/// Un collegamento: si apre dopo 2 scatti, e ogni risposta arriva a pezzi di 10 byte, uno per scatto, dopo altri 2.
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
            self.log.say(format!("{method} {}{path} {body}", self.host).trim_end().into());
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
                _ => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{path}", path.len()),
            };
            let from = self.log.now.get() + 2;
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
    (0..10).for_each(|i| drop(ask(&mut c, &format!("http://giu.test/{i}"), 1)));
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
