//! Il cliente HTTP: tante richieste insieme, senza fermarsi ad aspettarne nessuna. Chi lo usa chiama [`Client::start`], poi
//! [`Client::poll`] a ogni giro del sistema, e raccoglie le risposte finite; [`Client::send`] è la stessa strada per chi può
//! aspettare. Il trasporto entra dal trait [`Connector`].
//!
//! - Verso ogni origine fino a [`EACH`] collegamenti HTTP/1.1 tenuti aperti, o uno solo condiviso con HTTP/2 ([`crate::h2`]). A un
//!   sito cifrato che non si conosce si comincia con uno: dice lui che lingua parla.
//! - Parte prima chi è più urgente. Chi trova un collegamento morto riprova una volta su uno nuovo.
//! - A ogni passo: redirect fino a [`MAX_REDIRECTS`] (col metodo cambiato in GET dove previsto), cookie, HSTS e cache ([`crate::net`]).
//! - Sicurezza: ogni risposta dice se tutta la catena era cifrata (`secure`) e se c'è stato un declassamento https→http
//!   (`downgraded`). La verifica dei certificati spetta a chi apre i collegamenti.

use crate::h2;
use crate::http::{decode_body, HttpError, Request, Response, ResponseParser, MAX_BODY_BYTES, MAX_REDIRECTS};
use crate::mem::Free;
use crate::net::{Context, Hsts, HttpCache, Jar, Lookup};
use crate::url::Url;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::mem::take;

/// Collegamenti HTTP/1.1 insieme verso la stessa origine, e collegamenti in tutto.
pub const EACH: usize = 6;
const ALL: usize = 40;
/// Secondi che un collegamento resta aperto senza fare niente.
const IDLE: u64 = 60;
/// Byte letti al massimo in un giro, e da un collegamento prima di passare al prossimo: intanto chi ospita disegna.
const TURN: usize = 512 << 10;
const SHARE: usize = 64 << 10;

/// Flusso di byte (TCP in chiaro o TLS). Chi si ferma ad aspettare la rete scrive `write_all` e `read`; chi non aspetta mai
/// scrive gli altri, e quei due vengono da sé. Chi avvolge un flusso inoltra tutto.
pub trait Stream {
    fn write_all(&mut self, mut data: &[u8]) -> Result<(), HttpError> {
        while !data.is_empty() {
            data = &data[self.send(data)?..];
        }
        Ok(())
    }
    /// 0 = chiusura ordinata.
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        loop {
            if let Some(n) = self.recv(buf)? {
                return Ok(n);
            }
        }
    }
    /// Protocollo negoziato con ALPN (`b"h2"` per HTTP/2).
    fn alpn(&self) -> Option<&[u8]> {
        None
    }

    /// Nome trovato, collegamento e cifratura fatti.
    fn ready(&mut self) -> Result<bool, HttpError> {
        Ok(true)
    }
    /// Quanti byte sono partiti, anche nessuno.
    fn send(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        self.write_all(data).map(|_| data.len())
    }
    /// `None` = per ora niente.
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        self.read(buf).map(Some)
    }
    /// Ancora aperto, e senza byte da leggere: quello che ci si aspetta da un collegamento a riposo.
    fn quiet(&mut self) -> bool {
        true
    }
}

/// Apre i collegamenti. `tls == true` per https: vanno verificati catena e nome host, con [`HttpError::Certificate`] se non
/// tornano.
pub trait Connector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError>;
    /// Come `connect`, ma su un percorso scelto dalla scheda (0 = diretto, altri = una VPN del sistema). Chi non ha altri
    /// percorsi non deve fare nulla.
    fn connect_via(&mut self, route: u32, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let _ = route;
        self.connect(host, port, tls)
    }
    /// Comincia ad aprire e torna subito: quando è fatto lo dice [`Stream::ready`].
    fn start(&mut self, route: u32, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        self.connect_via(route, host, port, tls)
    }
}

static TRACE: core::sync::atomic::AtomicPtr<()> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// Riga di diagnostica per ogni risposta finale (`web: h2 br 12345 byte URL`), per il seriale.
pub fn set_trace(f: fn(&str)) {
    TRACE.store(f as *mut (), core::sync::atomic::Ordering::Relaxed);
}

fn trace(r: &Response, raw: usize) {
    let p = TRACE.load(core::sync::atomic::Ordering::Relaxed);
    if !p.is_null() {
        // SAFETY: `p` arriva solo da `set_trace`, che vi scrive un `fn(&str)`.
        let f: fn(&str) = unsafe { core::mem::transmute::<*mut (), fn(&str)>(p) };
        let v = if r.version.0 == 2 { "h2" } else { "http/1.1" };
        let e = r.headers.get("content-encoding").unwrap_or("identity");
        f(&alloc::format!("web: {v} {e} {raw}->{} byte {} {}\n", r.body.len(), r.status, r.url.as_string()));
    }
}

/// Quello che una richiesta porta con sé: una scheda privata ha i suoi cookie e la sua cache.
#[derive(Clone)]
pub struct With {
    /// `None` = né mandati né salvati.
    pub cookies: Option<Jar>,
    pub cache: Option<Rc<RefCell<HttpCache>>>,
    /// Chi la chiede: lo stesso sito, una navigazione da un altro, una sotto-risorsa.
    pub context: Context,
    /// Percorso di rete (vedi [`Connector::connect_via`]).
    pub route: u32,
}

/// Una richiesta in corso, da un redirect all'altro.
struct Job {
    id: u32,
    /// 0 = la più urgente.
    rank: u8,
    req: Rc<Request>,
    with: With,
    /// Percorso, schema, host e porta: chi li ha uguali usa gli stessi collegamenti.
    key: String,
    /// L'indirizzo chiesto all'inizio, e se di lui c'è già una copia da confermare.
    first: Url,
    stale: bool,
    secure: bool,
    downgraded: bool,
    redirects: usize,
    /// I cookie li ha messi il cliente: a ogni passo si rifanno.
    baked: bool,
    /// Ha già riprovato.
    again: bool,
    /// Il collegamento che la porta; `None` = aspetta.
    on: Option<u32>,
}

/// Una richiesta finita: la risposta, o l'errore e se il server aveva già risposto qualcosa.
pub(crate) type End = (u32, Result<ResponseParser, (HttpError, bool)>);

struct Line {
    id: u32,
    key: String,
    stream: Box<dyn Stream>,
    open: bool,
    /// Ha già portato una risposta.
    used: bool,
    /// Finito quello che sta facendo si chiude.
    last: bool,
    /// HTTP/2: tante richieste insieme…
    h2: Option<h2::Conn>,
    /// …se no una alla volta.
    work: Option<Work>,
    done: Vec<End>,
    /// L'ultima volta che ha fatto qualcosa.
    at: u64,
}

/// Una richiesta HTTP/1.1 sul suo collegamento.
struct Work {
    job: u32,
    req: Rc<Request>,
    /// Le intestazioni, col corpo se è piccolo; `skip` = quanti byte del corpo ci sono.
    out: Vec<u8>,
    skip: usize,
    sent: usize,
    got: bool,
    p: ResponseParser,
}

impl Work {
    /// Quello che resta da mandare.
    fn rest(&self) -> &[u8] {
        match self.sent.checked_sub(self.out.len()) {
            Some(n) => &self.req.body[self.skip + n..],
            None => &self.out[self.sent..],
        }
    }
}

/// Byte che un corpo può avere.
fn most(free: Free, whole: Option<usize>) -> usize {
    whole.unwrap_or_else(|| free.share(4).min(MAX_BODY_BYTES))
}

impl Line {
    fn idle(&self) -> bool {
        self.work.is_none() && self.h2.as_ref().is_none_or(|h| h.idle())
    }
    /// Non prende altre richieste.
    fn going(&self) -> bool {
        self.last || self.h2.as_ref().is_some_and(|h| !h.alive)
    }
    fn free(&self) -> bool {
        self.open && !self.going() && self.h2.as_ref().map_or(self.work.is_none(), |h| h.room())
    }

    fn take(&mut self, j: &Job, free: Free, whole: Option<usize>) {
        let mut p = ResponseParser::new(j.req.method == "HEAD");
        // il corpo cresce raddoppiando, e quello decodificato anche
        (p.most, p.free, p.whole) = (most(free, whole), free, whole.is_some());
        if let Some(h) = &mut self.h2 {
            return h.open(j.id, j.req.clone(), j.rank, p);
        }
        let mut out = j.req.head();
        let skip = if j.req.body.len() <= SHARE { j.req.body.len() } else { 0 };
        out.extend_from_slice(&j.req.body[..skip]);
        self.work = Some(Work { job: j.id, req: j.req.clone(), out, skip, sent: 0, got: false, p });
    }

    /// Manda e legge quello che si può; vero se qualcosa si è mosso. Dopo un errore il collegamento non serve più.
    fn step(&mut self, buf: &mut [u8], left: &mut usize) -> Result<bool, HttpError> {
        if !self.open {
            self.open = self.stream.ready()?;
            if self.open && self.stream.alpn() == Some(b"h2") {
                self.h2 = Some(h2::Conn::default());
            }
            return Ok(self.open);
        }
        let (mut moved, mut quota) = (false, (*left).min(SHARE));
        let all = quota;
        if let Some(h) = &mut self.h2 {
            loop {
                h.pump();
                while !h.out.is_empty() {
                    let n = self.stream.send(&h.out)?;
                    if n == 0 {
                        break;
                    }
                    h.out.drain(..n);
                    moved = true;
                }
                if quota == 0 || h.idle() && self.stream.quiet() {
                    break;
                }
                match self.stream.recv(buf)? {
                    None => break,
                    Some(0) => return Err(HttpError::UnexpectedEof),
                    Some(n) => {
                        h.push(&buf[..n])?;
                        quota = quota.saturating_sub(n);
                    }
                }
            }
            self.done.append(&mut h.done);
        } else if let Some(w) = &mut self.work {
            while !w.rest().is_empty() {
                let n = self.stream.send(w.rest())?;
                if n == 0 {
                    break;
                }
                w.sent += n;
                moved = true;
            }
            while quota > 0 && !w.p.is_done() {
                match self.stream.recv(buf)? {
                    None => break,
                    Some(0) => {
                        w.p.finish()?;
                        self.last = true;
                    }
                    Some(n) => {
                        w.got = true;
                        // byte in più: il prossimo non saprebbe di chi sono
                        self.last |= w.p.push(&buf[..n])? < n;
                        quota = quota.saturating_sub(n);
                    }
                }
            }
            if w.p.is_done() {
                self.last |= !w.p.keep_alive() || !w.rest().is_empty();
                self.done.extend(self.work.take().map(|w| (w.job, Ok(w.p))));
            }
        } else if !self.stream.quiet() {
            // ha chiuso, o parla senza che nessuno gli abbia chiesto niente
            return Err(HttpError::UnexpectedEof);
        }
        *left -= all - quota;
        self.used |= !self.done.is_empty();
        Ok(moved || quota < all || !self.done.is_empty())
    }
}

pub struct Client<C: Connector> {
    pub connector: C,
    lines: Vec<Line>,
    jobs: Vec<Job>,
    done: Vec<(u32, Result<Response, HttpError>)>,
    /// Quanti collegamenti vuole un'origine, per quelle di cui si è scoperto.
    known: Vec<(String, usize)>,
    /// L'ultimo numero dato, a una richiesta o a un collegamento.
    last: u32,
    buf: Vec<u8>,
    pub max_redirects: usize,
    /// Collegamenti aperti in totale (utile nelle prove).
    pub connections_opened: usize,
    /// Richieste andate davvero in rete.
    pub sent: usize,
    /// Politiche opzionali (vedi [`crate::net`]) di chi non ne porta di sue. `None` = spente.
    pub cookies: Option<Jar>,
    pub hsts: Option<Hsts>,
    pub cache: Option<Rc<RefCell<HttpCache>>>,
    /// Ora corrente in secondi Unix (la dà il sistema).
    pub now: u64,
    /// Memoria che c'è per le risposte.
    pub free: Free,
    /// Per un file che serve intero, come un aggiornamento: fino a tanti byte se in memoria ci stanno, invece del quarto
    /// di quella libera che può avere una pagina qualunque.
    pub whole: Option<usize>,
}

impl<C: Connector> Client<C> {
    pub fn new(connector: C) -> Self {
        Self {
            connector,
            lines: Vec::new(),
            jobs: Vec::new(),
            done: Vec::new(),
            known: Vec::new(),
            last: 0,
            buf: alloc::vec![0; 16 << 10],
            max_redirects: MAX_REDIRECTS,
            connections_opened: 0,
            sent: 0,
            cookies: None,
            hsts: None,
            cache: None,
            now: 0,
            free: Free::default(),
            whole: None,
        }
    }

    /// Accende cookie, HSTS e cache con i valori di base.
    pub fn with_policies(mut self) -> Self {
        self.cookies = Some(Default::default());
        self.hsts = Some(Hsts::default());
        self.cache = Some(Default::default());
        self
    }

    /// Le prossime richieste aprono collegamenti nuovi.
    pub fn close_idle(&mut self) {
        self.lines.retain(|l| !l.idle());
        self.lines.iter_mut().for_each(|l| l.last = true);
    }

    pub fn get(&mut self, url: &Url) -> Result<Response, HttpError> {
        self.send(Request::get(url.clone()))
    }

    /// Una richiesta fino in fondo, redirect compresi: chi la chiede resta fermo.
    pub fn send(&mut self, req: Request) -> Result<Response, HttpError> {
        let with = With { cookies: self.cookies.clone(), cache: self.cache.clone(), context: Context::SameSite, route: 0 };
        let id = self.start(req, 0, with);
        loop {
            let mut all = self.poll();
            let mine = all.iter().position(|d| d.0 == id).map(|i| all.remove(i).1);
            // le altre restano per chi le aspetta
            self.done = all;
            if let Some(r) = mine {
                return r;
            }
        }
    }

    /// Comincia una richiesta: la risposta arriverà da `poll`, con questo numero. Fra chi aspetta un collegamento parte prima chi
    /// ha `rank` più basso.
    pub fn start(&mut self, mut req: Request, rank: u8, with: With) -> u32 {
        self.last += 1;
        let id = self.last;
        let mut stale = false;
        // una risposta ancora valida non tocca la rete; una scaduta si fa confermare
        let cached = req.method == "GET" && !req.headers.get("cache-control").is_some_and(|c| c.contains("no-"));
        match with.cache.as_ref().filter(|_| cached).map(|c| c.borrow_mut().lookup(&req.url, self.now)) {
            Some(Lookup::Fresh(r)) => {
                self.done.push((id, Ok(r)));
                return id;
            }
            Some(Lookup::Stale { etag, last_modified }) => {
                for (name, v) in [("If-None-Match", etag), ("If-Modified-Since", last_modified)] {
                    v.iter().for_each(|v| req.headers.set(name, v));
                }
                stale = true;
            }
            _ => {}
        }
        let first = req.url.clone();
        let mut j = Job { id, rank, req: Rc::new(req), with, key: String::new(), first, stale, secure: true, downgraded: false, redirects: 0, baked: false, again: false, on: None };
        match self.aim(&mut j) {
            Ok(()) => self.jobs.push(j),
            Err(e) => self.done.push((id, Err(e))),
        }
        id
    }

    /// Nessuno aspetta più questa risposta.
    pub fn cancel(&mut self, id: u32) {
        self.done.retain(|d| d.0 != id);
        let Some(i) = self.jobs.iter().position(|j| j.id == id) else { return };
        let on = self.jobs.remove(i).on;
        if let Some(i) = self.lines.iter().position(|l| Some(l.id) == on) {
            match &mut self.lines[i].h2 {
                Some(h) => h.reset(id),
                None => drop(self.lines.swap_remove(i)),
            }
        }
    }

    /// Quante richieste sono in corso.
    pub fn busy(&self) -> usize {
        self.jobs.len() + self.done.len()
    }

    /// Un passo di tutto quello che è in corso, senza aspettare; torna le richieste finite.
    pub fn poll(&mut self) -> Vec<(u32, Result<Response, HttpError>)> {
        let (mut left, mut moved) = (TURN, true);
        while take(&mut moved) && left > 0 {
            self.place();
            let mut i = 0;
            while i < self.lines.len() {
                let l = &mut self.lines[i];
                let new = !l.open;
                let r = l.step(&mut self.buf, &mut left);
                if r != Ok(false) {
                    (l.at, moved) = (self.now, true);
                }
                if new && l.open && l.key.contains("https:") {
                    let (key, n) = (l.key.clone(), if l.h2.is_some() { 1 } else { EACH });
                    self.learn(key, n);
                }
                let l = &mut self.lines[i];
                let ends = take(&mut l.done);
                if r.is_err() || l.idle() && (l.going() || l.open && self.now.saturating_sub(l.at) > IDLE) {
                    let l = self.lines.swap_remove(i);
                    if let Err(e) = r {
                        self.broken(l, e);
                    }
                } else {
                    i += 1;
                }
                ends.into_iter().for_each(|(id, r)| self.landed(id, r));
            }
        }
        take(&mut self.done)
    }

    /// Dà un collegamento a chi aspetta: uno libero, o se ne apre un altro.
    fn place(&mut self) {
        let mut wait: Vec<usize> = (0..self.jobs.len()).filter(|&i| self.jobs[i].on.is_none()).collect();
        wait.sort_unstable_by_key(|&i| (self.jobs[i].rank, self.jobs[i].id));
        for (k, &i) in wait.iter().enumerate() {
            let j = &mut self.jobs[i];
            if let Some(l) = self.lines.iter_mut().find(|l| l.key == j.key && l.free()) {
                l.take(j, self.free, self.whole);
                j.on = Some(l.id);
                self.sent += !j.again as usize;
                continue;
            }
            let j = &self.jobs[i];
            let same = |l: &&Line| l.key == j.key && !l.going();
            let (all, coming) = (self.lines.iter().filter(same).count(), self.lines.iter().filter(same).filter(|l| !l.open).count());
            // quelli che si stanno aprendo sono di chi è più urgente
            let ahead = wait[..k].iter().filter(|&&w| self.jobs[w].on.is_none() && self.jobs[w].key == j.key).count();
            if ahead < coming || all >= self.most(&j.key) {
                continue;
            }
            if self.lines.len() >= ALL {
                let old = (0..self.lines.len()).filter(|&i| self.lines[i].open && self.lines[i].idle()).min_by_key(|&i| self.lines[i].at);
                let Some(old) = old else { break };
                self.lines.swap_remove(old);
            }
            let u = &j.req.url;
            let tls = u.scheme() == "https";
            let (host, key) = (u.host_str(), j.key.clone());
            // un indirizzo IPv6 è fra parentesi solo dentro un URL
            match self.connector.start(j.with.route, host.trim_matches(['[', ']']), u.port_or_default().unwrap_or(if tls { 443 } else { 80 }), tls) {
                Ok(stream) => {
                    self.connections_opened += 1;
                    self.last += 1;
                    self.lines.push(Line { id: self.last, key, stream, open: false, used: false, last: false, h2: None, work: None, done: Vec::new(), at: self.now });
                }
                Err(e) => {
                    self.shut(key, e);
                    // l'elenco di chi aspetta è cambiato
                    return self.place();
                }
            }
        }
    }

    fn most(&self, key: &str) -> usize {
        self.known.iter().find(|k| k.0 == key).map_or(if key.contains("https:") { 1 } else { EACH }, |k| k.1)
    }
    fn learn(&mut self, key: String, n: usize) {
        self.known.retain(|k| k.0 != key);
        if self.known.len() > 200 {
            self.known.remove(0);
        }
        self.known.push((key, n));
    }

    /// Un collegamento non si è aperto: chi aspetta si accontenta degli altri verso la stessa origine, se ce ne sono.
    fn shut(&mut self, key: String, e: HttpError) {
        let n = self.lines.iter().filter(|l| l.key == key && !l.going()).count();
        if n > 0 {
            return self.learn(key, n);
        }
        let lost = self.jobs.extract_if(.., |j| j.on.is_none() && j.key == key);
        self.done.extend(lost.map(|j| (j.id, Err(e.clone()))));
    }

    /// Un collegamento è caduto, con quello che portava.
    fn broken(&mut self, l: Line, e: HttpError) {
        if !l.open {
            return self.shut(l.key, e);
        }
        if l.used {
            // gli altri lasciati a riposo insieme a lui di solito sono morti anche loro
            self.lines.retain(|x| x.key != l.key || !x.open || !x.idle());
        }
        let used = l.used;
        let flows = l.h2.into_iter().flat_map(|h| h.left()).chain(l.work.map(|w| (w.job, w.got)));
        for (id, got) in flows.collect::<Vec<_>>() {
            // quello che cambia qualcosa sul server non si rifà alla cieca
            let safe = used || self.jobs.iter().any(|j| j.id == id && matches!(&*j.req.method, "GET" | "HEAD"));
            self.landed(id, Err((e.clone(), got || !safe)));
        }
    }

    /// Una richiesta è finita: riparte (redirect, collegamento morto) o è di chi l'ha chiesta.
    fn landed(&mut self, id: u32, r: Result<ResponseParser, (HttpError, bool)>) {
        let Some(i) = self.jobs.iter().position(|j| j.id == id) else { return };
        let mut j = self.jobs.remove(i);
        j.on = None;
        let r = match r {
            Err((HttpError::UnexpectedEof | HttpError::Transport(_), false)) if !j.again => {
                j.again = true;
                Ok(None)
            }
            Err((e, _)) => Err(e),
            Ok(p) => self.answer(&mut j, p),
        };
        match r {
            Ok(None) => self.jobs.push(j),
            Ok(Some(r)) => self.done.push((id, Ok(r))),
            Err(e) => self.done.push((id, Err(e))),
        }
    }

    /// Prepara il prossimo passo: l'indirizzo cifrato se il sito lo vuole, i cookie, da chi andare.
    fn aim(&self, j: &mut Job) -> Result<(), HttpError> {
        let r = Rc::make_mut(&mut j.req);
        if let Some(h) = &self.hsts {
            r.url = h.upgrade(&r.url, self.now);
        }
        if take(&mut j.baked) {
            r.headers.0.retain(|h| !h.0.eq_ignore_ascii_case("cookie"));
        }
        if let Some(jar) = j.with.cookies.as_ref().filter(|_| r.headers.get("cookie").is_none()) {
            let v = jar.borrow().header_for(&r.url, self.now, j.with.context);
            if !v.is_empty() {
                r.headers.set("Cookie", &v);
                j.baked = true;
            }
        }
        match r.url.scheme() {
            "https" => {}
            "http" => {
                j.downgraded |= j.secure && j.redirects > 0;
                j.secure = false;
            }
            _ => return Err(HttpError::UnsupportedScheme),
        }
        j.key = alloc::format!("{}:{}://{}:{}", j.with.route, r.url.scheme(), r.url.host_str(), r.url.port_or_default().unwrap_or(0));
        Ok(())
    }

    /// Una risposta: quella giusta, o `None` se manda altrove.
    fn answer(&mut self, j: &mut Job, p: ResponseParser) -> Result<Option<Response>, HttpError> {
        let (now, url) = (self.now, j.req.url.clone());
        if let Some(jar) = &j.with.cookies {
            jar.borrow_mut().store(&url, &p.headers, now, j.with.context);
        }
        if let Some(h) = &mut self.hsts {
            h.store(&url, &p.headers, now);
        }
        if p.status == 304 && j.stale {
            if let Some(mut r) = j.with.cache.as_ref().and_then(|c| c.borrow_mut().revalidated(&j.first, &p.headers, now)) {
                r.secure = j.secure;
                return Ok(Some(r));
            }
        }
        if let Some(to) = p.headers.get("location").filter(|_| matches!(p.status, 301 | 302 | 303 | 307 | 308)) {
            j.redirects += 1;
            if j.redirects > self.max_redirects {
                return Err(HttpError::TooManyRedirects);
            }
            let mut next = url.join(to).map_err(|_| HttpError::BadRedirect)?;
            if next.fragment().is_none() {
                // il frammento si eredita se il Location non ne ha (RFC 9110 §10.2.2)
                next.set_fragment(url.fragment());
            }
            let r = Rc::make_mut(&mut j.req);
            let mut drop = |names: &[&str]| r.headers.0.retain(|h| !names.iter().any(|n| h.0.eq_ignore_ascii_case(n)));
            drop(&["host"]);
            if next.origin() != url.origin() {
                drop(&["authorization", "cookie"]);
            }
            if p.status == 303 && r.method != "HEAD" || matches!(p.status, 301 | 302) && r.method == "POST" {
                drop(&["content-type", "content-length"]);
                (r.method, r.body) = (String::from("GET"), Vec::new());
            }
            r.url = next;
            j.again = false;
            return self.aim(j).map(|_| None);
        }
        let raw = p.body.len();
        let body = decode_body(&p.headers, p.body, most(self.free, self.whole))?;
        let r = Response { status: p.status, reason: p.reason, version: p.version, headers: p.headers, body, url, secure: j.secure, downgraded: j.downgraded, redirects: j.redirects };
        trace(&r, raw);
        if j.req.method == "GET" && !j.downgraded && self.free.room(r.body.len() * 4) {
            if let Some(c) = &j.with.cache {
                c.borrow_mut().store(&r, now);
            }
        }
        Ok(Some(r))
    }
}
