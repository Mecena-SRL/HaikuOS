//! I nomi dei siti. Si chiedono al DNS cifrato: su TLS (RFC 7858), se la rete lo blocca su HTTPS (RFC 8484), e solo se non
//! passa nemmeno quello al DNS della rete, in chiaro e con un avviso. Tutte le domande viaggiano insieme sullo stesso
//! collegamento, che resta aperto un poco; chi chiede non aspetta: torna a guardare con [`Names::find`].
use crate::tls::Tls;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Reverse;
use core::mem::{replace, take};
use core::net::IpAddr;
use haiku_net::dnsmsg::{self, A, AAAA, DOT_PORT};
use rustls::ClientConfig;
use web::http::{Client, Connector, HttpError, Request, Stream, With};
use web::net::Context;

/// Un server cifrato: indirizzo, e nome nel suo certificato.
pub type Server = ([u8; 4], &'static str);

/// Quello che ci mette il sistema. `n` è il numero di una scheda di rete.
pub trait System: Clone {
    type Query: Copy;
    /// Millisecondi da un momento qualunque.
    fn now(&self) -> i64;
    /// Comincia ad aprire un flusso che non aspetta mai.
    fn tcp(&self, n: usize, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError>;
    /// Come si cifra: `dot` per il DNS su TLS, se no come per i siti.
    fn config(&self, dot: bool) -> Result<Arc<ClientConfig>, HttpError>;
    /// Fa una domanda al DNS della rete, guarda se ha risposto, la lascia perdere.
    fn ask(&self, n: usize, host: &str, v6: bool) -> Option<Self::Query>;
    fn told(&self, n: usize, q: Self::Query) -> Option<Option<IpAddr>>;
    fn forget(&self, n: usize, q: Self::Query);
    /// Da adesso i nomi vanno in chiaro, o non più.
    fn plain(&self, on: bool);
}

/// La strada che ha fatto una risposta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// Un indirizzo scritto a mano, o già saputo.
    Known,
    Tls,
    Https,
    Plain,
}

/// Dopo quanto silenzio si chiede anche a un altro server, e dopo quanto non si conta più su quello di prima.
const BESIDE: i64 = 1_000;
const LATE: i64 = 4_000;
/// Un collegamento che non serve si chiude; una domanda senza risposta si lascia perdere.
const IDLE: i64 = 20_000;
const LAST: i64 = 12_000;
/// Un server che non va si riprova dopo un minuto, poi due, poi quattro.
const PAUSE: i64 = 60_000;
/// Per quanto vale una risposta: quella cifrata dice lei (fra un minuto e un'ora); il DNS della rete no, e per IPv6 non
/// distingue «non c'è» da «non lo so». Un nome che non esiste, uno che nessuno sa.
const PLAIN_TTL: i64 = 300_000;
const NEVER_TTL: i64 = 60_000;
const LOST_TTL: i64 = 3_000;
const MANY: usize = 256;

struct Known {
    host: String,
    v6: bool,
    /// Vale solo per chi chiede al DNS di quella scheda (una VPN ha nomi suoi).
    only: Option<usize>,
    ip: Option<IpAddr>,
    until: i64,
    path: Path,
}

struct Ask<Q> {
    id: u16,
    host: String,
    v6: bool,
    n: usize,
    only: bool,
    born: i64,
    /// I server che non hanno saputo rispondere, un bit ciascuno.
    no: u32,
    /// La domanda in chiaro.
    query: Option<Q>,
}

enum Line<S: System> {
    /// Messaggi con la lunghezza davanti.
    Dot { s: Box<Tls>, out: Vec<u8>, inp: Vec<u8> },
    Doh(Box<Client<One<S>>>),
}

/// Il collegamento a un server.
struct Talk<S: System> {
    n: usize,
    /// Quale: prima tutti su TLS, poi tutti su HTTPS.
    k: usize,
    line: Line<S>,
    /// L'ultima volta che si è fatto sentire: quando si è aperto, o con una risposta.
    heard: Option<i64>,
    /// Le domande senza risposta: numero, richiesta HTTPS, quando.
    told: Vec<(u16, u32, i64)>,
}

/// Il DNS su HTTPS va sempre e solo al server scelto.
struct One<S> {
    sys: S,
    n: usize,
    to: Server,
}
impl<S: System> Connector for One<S> {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        if !tls || port != 443 || host != self.to.1 {
            return Err(HttpError::Transport("dns su https: destinazione inattesa".into()));
        }
        Ok(Box::new(Tls::new(host, self.sys.tcp(self.n, self.to.0.into(), 443)?, self.sys.config(false)?)?))
    }
}

impl<S: System> Talk<S> {
    fn open(sys: &S, servers: &[Server], n: usize, k: usize) -> Result<Self, HttpError> {
        let to = servers[k % servers.len()];
        let line = if k < servers.len() {
            Line::Dot { s: Box::new(Tls::new(to.1, sys.tcp(n, to.0.into(), DOT_PORT)?, sys.config(true)?)?), out: Vec::new(), inp: Vec::new() }
        } else {
            let mut c = Client::new(One { sys: sys.clone(), n, to });
            c.max_redirects = 0;
            Line::Doh(Box::new(c))
        };
        Ok(Self { n, k, line, heard: None, told: Vec::new() })
    }

    fn has(&self, id: u16) -> Option<i64> {
        self.told.iter().find(|q| q.0 == id).map(|q| q.2)
    }

    fn tell(&mut self, (id, host, v6): (u16, &str, bool), to: Server, now: i64) {
        let (mut m, t) = ([0; 512], if v6 { AAAA } else { A });
        // su HTTPS l'identificativo è 0, come chiede l'RFC, e niente dice che sistema siamo
        let wire = if let Line::Dot { .. } = self.line { id } else { 0 };
        let n = dnsmsg::query_as(wire, host, t, &mut m).unwrap_or(0);
        let mut rid = 0;
        match &mut self.line {
            Line::Dot { out, .. } => {
                out.extend_from_slice(&(n as u16).to_be_bytes());
                out.extend_from_slice(&m[..n]);
            }
            Line::Doh(c) => {
                let Ok(url) = web::url::Url::parse(&format!("https://{}/dns-query", to.1)) else { return };
                let mut r = Request::get(url);
                (r.method, r.body) = ("POST".into(), m[..n].to_vec());
                for (k, v) in [("Content-Type", "application/dns-message"), ("Accept", "application/dns-message"), ("Accept-Encoding", "identity"), ("Accept-Language", ""), ("User-Agent", "")] {
                    r.headers.set(k, v);
                }
                rid = c.start(r, 0, With { cookies: None, cache: None, context: Context::SameSite, route: 0 });
            }
        }
        self.told.push((id, rid, now));
    }

    /// Un passo: le risposte arrivate, col numero della domanda e quello che c'è scritto dentro.
    fn step(&mut self, now: i64) -> Result<Vec<(u16, u16, Vec<u8>)>, HttpError> {
        let mut got = Vec::new();
        match &mut self.line {
            Line::Dot { s, out, inp } => {
                if !s.ready()? {
                    return Ok(got);
                }
                self.heard.get_or_insert(now);
                while !out.is_empty() {
                    let n = s.send(out)?;
                    if n == 0 {
                        break;
                    }
                    out.drain(..n);
                }
                let mut b = [0; 2048];
                let shut = loop {
                    match s.recv(&mut b) {
                        Ok(None) => break None,
                        Ok(Some(0)) => break Some(HttpError::UnexpectedEof),
                        Ok(Some(n)) => inp.extend_from_slice(&b[..n]),
                        Err(e) => break Some(e),
                    }
                    while let Some(m) = inp.first_chunk::<2>().and_then(|l| inp.get(2..2 + u16::from_be_bytes(*l) as usize)) {
                        let (m, n) = (m.to_vec(), 2 + m.len());
                        inp.drain(..n);
                        if let Some(id) = m.first_chunk().map(|b| u16::from_be_bytes(*b)) {
                            got.push((id, id, m));
                        }
                    }
                };
                // quello che è arrivato prima della chiusura vale
                if let Some(e) = shut.filter(|_| got.is_empty()) {
                    return Err(e);
                }
            }
            Line::Doh(c) => {
                let ends = c.poll();
                if c.sent > 0 {
                    self.heard.get_or_insert(now);
                }
                for (rid, r) in ends {
                    let r = r?;
                    if r.status != 200 {
                        return Err(HttpError::UnexpectedEof);
                    }
                    if let Some(q) = self.told.iter().find(|q| q.1 == rid) {
                        got.push((q.0, 0, r.body));
                    }
                }
            }
        }
        Ok(got)
    }
}

/// Come va su una scheda: se i nomi vanno in chiaro, e fino a quando non provare un server (con la prossima pausa).
struct Card {
    n: usize,
    plain: bool,
    rest: Vec<(i64, i64)>,
}

pub struct Names<S: System> {
    sys: S,
    servers: &'static [Server],
    known: Vec<Known>,
    asks: Vec<Ask<S::Query>>,
    talks: Vec<Talk<S>>,
    cards: Vec<Card>,
    /// L'ultimo numero dato a una domanda.
    last: u16,
}

impl<S: System> Names<S> {
    pub const fn new(sys: S, servers: &'static [Server]) -> Self {
        Self { sys, servers, known: Vec::new(), asks: Vec::new(), talks: Vec::new(), cards: Vec::new(), last: 0 }
    }

    /// L'indirizzo di un nome (o uno già scritto), chiedendo dalla scheda `n`: `None` = si sta ancora cercando, `Some(None)` =
    /// non c'è. Con `only` si chiede solo al DNS di quella scheda, in chiaro.
    pub fn find(&mut self, host: &str, v6: bool, n: usize, only: bool) -> Option<Option<(IpAddr, Path)>> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Some((ip.is_ipv6() == v6).then_some((ip, Path::Known)));
        }
        let key = only.then_some(n);
        if let Some(k) = self.look(host, v6, key) {
            return Some(k.map(|k| (k.0, Path::Known)));
        }
        if !self.asks.iter().any(|a| a.v6 == v6 && a.n == n && a.only == only && a.host.eq_ignore_ascii_case(host)) {
            // un nome scritto male non parte nemmeno
            if dnsmsg::query(0, host, &mut [0; 512]).is_none() {
                return Some(None);
            }
            self.last = self.last.wrapping_add(1);
            self.asks.push(Ask { id: self.last, host: host.into(), v6, n, only, born: self.sys.now(), no: 0, query: None });
        }
        self.poll();
        self.look(host, v6, key)
    }
    fn look(&mut self, host: &str, v6: bool, only: Option<usize>) -> Option<Option<(IpAddr, Path)>> {
        let now = self.sys.now();
        self.known.retain(|k| k.until > now);
        self.known.iter().find(|k| k.v6 == v6 && k.only == only && k.host.eq_ignore_ascii_case(host)).map(|k| k.ip.map(|ip| (ip, k.path)))
    }

    /// La domanda `i` ha la sua risposta.
    fn learn(&mut self, i: usize, ip: Option<IpAddr>, ttl: i64, path: Path) {
        let a = self.asks.swap_remove(i);
        if let Some(q) = a.query {
            self.sys.forget(a.n, q);
        }
        if self.known.len() >= MANY {
            self.known.remove(0);
        }
        self.known.push(Known { host: a.host, v6: a.v6, only: a.only.then_some(a.n), ip, until: self.sys.now() + ttl, path });
    }

    fn card(&mut self, n: usize) -> &mut Card {
        let i = self.cards.iter().position(|c| c.n == n).unwrap_or_else(|| {
            self.cards.push(Card { n, plain: false, rest: vec![(i64::MIN, PAUSE); self.servers.len() * 2] });
            self.cards.len() - 1
        });
        &mut self.cards[i]
    }

    /// Un giro: ascolta i server, porta le domande a chi le sa, cambia strada se serve. Da chiamare ogni tanto anche quando
    /// nessuno chiede niente: chiude i collegamenti che non servono.
    pub fn poll(&mut self) {
        let now = self.sys.now();
        let mut talks = take(&mut self.talks);
        talks.retain_mut(|t| self.hear(t, now));
        self.talks = talks;
        let mut i = 0;
        while i < self.asks.len() {
            // chi ha avuto risposta è uscito dall'elenco, e al suo posto ce n'è un altro
            i += !((!self.asks[i].only && self.tell(i, now)) || self.clear(i, now)) as usize;
        }
    }

    /// Quello che dice un server; falso se il collegamento va chiuso.
    fn hear(&mut self, t: &mut Talk<S>, now: i64) -> bool {
        let (new, got) = (t.heard.is_none(), t.step(now));
        if new && t.heard.is_some() {
            // si raggiunge: i nomi tornano cifrati
            let c = self.card(t.n);
            c.rest[t.k] = (i64::MIN, PAUSE);
            if take(&mut c.plain) {
                self.sys.plain(false);
            }
        }
        let mut fine = got.is_ok();
        for (id, wire, m) in got.unwrap_or_default() {
            t.heard = Some(now);
            t.told.retain(|q| q.0 != id);
            let Some(i) = self.asks.iter().position(|a| a.id == id) else { continue };
            let r = if self.asks[i].v6 { dnsmsg::answer_aaaa(&m, wire).map(|r| r.map(|(ip, s)| (ip.into(), s))) } else { dnsmsg::answer_a_opt(&m, wire).map(|r| r.map(|(ip, s)| (ip.into(), s))) };
            match r {
                // «non esiste» chiude la ricerca: niente altri server, niente chiaro
                Some(r) => self.learn(i, r.map(|r| r.0), r.map_or(NEVER_TTL, |r| r.1.clamp(60, 3600) as i64 * 1000), if t.k < self.servers.len() { Path::Tls } else { Path::Https }),
                None => self.refuse(id, t.k),
            }
        }
        let heard = t.heard;
        t.told.retain(|q| {
            let late = now - q.2 > LATE;
            if late && heard > Some(q.2) {
                // risponde alle altre e non a questa
                self.refuse(q.0, t.k);
                return false;
            }
            fine &= !late;
            true
        });
        if !fine && heard.is_none() {
            self.rest(t.n, t.k, now);
        }
        fine && (!t.told.is_empty() || heard.is_some_and(|h| now - h < IDLE))
    }
    /// Il server `k` non sa rispondere a una domanda. Due bastano: di solito il nome è rotto, e in chiaro non si chiede.
    fn refuse(&mut self, id: u16, k: usize) {
        let many = self.servers.len();
        let Some(i) = self.asks.iter().position(|a| a.id == id) else { return };
        self.asks[i].no |= 1 << (k % many);
        if self.asks[i].no.count_ones() as usize >= many.min(2) {
            self.learn(i, None, LOST_TTL, Path::Tls);
        }
    }
    /// Il server `k` non si raggiunge.
    fn rest(&mut self, n: usize, k: usize, now: i64) {
        let r = &mut self.card(n).rest[k];
        *r = (now + r.1, (r.1 * 2).min(4 * PAUSE));
    }

    /// Porta la domanda `i` a un server, e dopo un poco di silenzio anche a un altro. Vero se non c'è più niente da fare.
    fn tell(&mut self, i: usize, now: i64) -> bool {
        let many = self.servers.len();
        let (id, n, no) = (self.asks[i].id, self.asks[i].n, self.asks[i].no);
        loop {
            let last = self.talks.iter().filter_map(|t| t.has(id)).max();
            if last.is_some_and(|l| now - l < BESIDE) {
                return false;
            }
            let able = |k: usize| no >> (k % many) & 1 == 0;
            // prima chi è già aperto, poi chi si sta aprendo, poi un server nuovo
            if let Some(t) = self.talks.iter_mut().filter(|t| t.n == n && able(t.k) && t.has(id).is_none()).max_by_key(|t| (t.heard.is_some(), Reverse(t.k))) {
                t.tell((id, &self.asks[i].host, self.asks[i].v6), self.servers[t.k % many], now);
                return false;
            }
            let rest = &self.card(n).rest;
            let idle: Vec<usize> = (0..many * 2).filter(|&k| rest[k].0 <= now && able(k)).collect();
            // su HTTPS non serve chiedere a chi risponde già su TLS
            let next = idle.into_iter().find(|&k| !self.talks.iter().any(|t| t.n == n && (t.k == k || t.k % many == k % many && t.heard.is_some())));
            match next.map(|k| (k, Talk::open(&self.sys, self.servers, n, k))) {
                Some((_, Ok(t))) => self.talks.push(t),
                Some((k, Err(_))) => self.rest(n, k, now),
                None if last.is_some() => return false,
                None if no != 0 => {
                    self.learn(i, None, LOST_TTL, Path::Tls);
                    return true;
                }
                None => {
                    if !replace(&mut self.card(n).plain, true) {
                        self.sys.plain(true);
                    }
                    return false;
                }
            }
        }
    }

    /// La domanda `i` in chiaro, se si deve. Vero se non c'è più niente da fare.
    fn clear(&mut self, i: usize, now: i64) -> bool {
        let a = &mut self.asks[i];
        if a.query.is_none() && (a.only || self.cards.iter().any(|c| c.n == a.n && c.plain)) {
            a.query = self.sys.ask(a.n, &a.host, a.v6);
            // questa scheda non ha un DNS
            a.born = if a.query.is_none() { i64::MIN / 2 } else { a.born };
        }
        let v6 = a.v6;
        match a.query.and_then(|q| self.sys.told(a.n, q)) {
            Some(ip) => {
                a.query = None;
                self.learn(i, ip, if ip.is_some() || v6 { PLAIN_TTL } else { LOST_TTL }, Path::Plain);
            }
            None if now - a.born > LAST => self.learn(i, None, LOST_TTL, Path::Plain),
            None => return false,
        }
        true
    }
}
