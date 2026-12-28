//! I nomi dei siti. Si chiedono al DNS cifrato: su TLS (RFC 7858), se la rete lo blocca su HTTPS (RFC 8484), e solo se non
//! passa nemmeno quello al DNS della rete, in chiaro e con un avviso. Tutte le domande viaggiano insieme sullo stesso
//! collegamento, che resta aperto un poco; chi chiede non aspetta: torna a guardare con [`Names::find`].
use crate::tls::Tls;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::mem::take;
use core::net::IpAddr;
use haiku_net::dnsmsg::{self, A, AAAA, DOT_PORT};
use rustls::ClientConfig;
use web::http::{Client, Connector, HttpError, Request, Stream};
use web::net::Context;

/// Un server cifrato: indirizzo, e nome nel suo certificato.
pub type Server = ([u8; 4], &'static str);

/// Quello che ci mette il sistema. `n` è il numero di una scheda di rete.
pub trait System: Clone {
    type Query: Copy;
    /// Millisecondi da un momento qualunque.
    fn now(&self) -> i64;
    fn random(&self) -> u16;
    /// Comincia ad aprire un collegamento, che non aspetta mai.
    fn tcp(&self, n: usize, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError>;
    /// Come si cifra: `dot` per il DNS su TLS, se no come per i siti.
    fn config(&self, dot: bool) -> Result<Arc<ClientConfig>, HttpError>;
    /// Comincia una domanda al DNS della rete, e guarda se ha risposto.
    fn ask(&self, n: usize, host: &str, v6: bool) -> Option<Self::Query>;
    fn told(&self, n: usize, q: Self::Query) -> Option<Option<IpAddr>>;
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

/// Quanto si aspetta un server: la prima risposta (poi si prova un altro), un'altra (poi si chiede ad altri), prima di
/// mettergliene uno accanto, prima di chiudere un collegamento che non serve; e quanto si insiste in tutto.
const FIRST: i64 = 4_000;
const NEXT: i64 = 4_000;
const BESIDE: i64 = 1_000;
const IDLE: i64 = 20_000;
const LAST: i64 = 20_000;
/// Un server che non va si riprova dopo un minuto, poi due, poi quattro.
const PAUSE: i64 = 60_000;
/// Per quanto vale una risposta: del DNS cifrato quello che dice lui, fra un minuto e un'ora.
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
    /// I server che non hanno saputo rispondere.
    no: u32,
    /// La domanda in chiaro.
    query: Option<Q>,
}

/// Il collegamento a un server: i suoi messaggi, con la lunghezza davanti; o richieste HTTPS.
enum Line<S: System> {
    Dot { s: Box<Tls>, out: Vec<u8>, inp: Vec<u8> },
    Doh(Box<Client<One<S>>>),
}

struct Talk<S: System> {
    n: usize,
    /// Quale server: prima tutti su TLS, poi tutti su HTTPS.
    k: usize,
    line: Line<S>,
    born: i64,
    /// L'ultima risposta (0 = mai).
    heard: i64,
    /// Le domande fatte: numero, richiesta HTTPS, quando.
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
    fn open(sys: &S, servers: &[Server], n: usize, k: usize, now: i64) -> Result<Self, HttpError> {
        let to = servers[k % servers.len()];
        let line = if k < servers.len() {
            Line::Dot { s: Box::new(Tls::new(to.1, sys.tcp(n, to.0.into(), DOT_PORT)?, sys.config(true)?)?), out: Vec::new(), inp: Vec::new() }
        } else {
            let mut c = Client::new(One { sys: sys.clone(), n, to });
            c.max_redirects = 0;
            Line::Doh(Box::new(c))
        };
        Ok(Self { n, k, line, born: now, heard: 0, told: Vec::new() })
    }
    fn tell<Q>(&mut self, a: &Ask<Q>, to: Server, now: i64) {
        let (mut m, t) = ([0; 512], if a.v6 { AAAA } else { A });
        let rid = match &mut self.line {
            Line::Dot { out, .. } => {
                let n = dnsmsg::query_as(a.id, &a.host, t, &mut m).unwrap_or(0);
                out.extend_from_slice(&(n as u16).to_be_bytes());
                out.extend_from_slice(&m[..n]);
                0
            }
            Line::Doh(c) => {
                // identificativo 0 come chiede l'RFC, e niente che dica che sistema siamo
                let n = dnsmsg::query_as(0, &a.host, t, &mut m).unwrap_or(0);
                let Ok(url) = web::url::Url::parse(&format!("https://{}/dns-query", to.1)) else { return };
                let mut r = Request::get(url);
                (r.method, r.body) = ("POST".into(), m[..n].to_vec());
                for (k, v) in [("Content-Type", "application/dns-message"), ("Accept", "application/dns-message"), ("Accept-Encoding", "identity"), ("User-Agent", "")] {
                    r.headers.set(k, v);
                }
                c.start(r, 0, web::http::With { cookies: None, cache: None, context: Context::SameSite, route: 0 })
            }
        };
        self.told.push((a.id, rid, now));
    }
    /// Un passo: le risposte arrivate, col numero della domanda e quello che c'è scritto dentro.
    fn step(&mut self) -> Result<Vec<(u16, u16, Vec<u8>)>, HttpError> {
        let mut got = Vec::new();
        match &mut self.line {
            Line::Dot { s, out, inp } => {
                if !s.ready()? {
                    return Ok(got);
                }
                while !out.is_empty() {
                    let n = s.send(out)?;
                    if n == 0 {
                        break;
                    }
                    out.drain(..n);
                }
                let mut b = [0; 1024];
                while let Some(n) = s.recv(&mut b)? {
                    if n == 0 {
                        return if got.is_empty() { Err(HttpError::UnexpectedEof) } else { Ok(got) };
                    }
                    inp.extend_from_slice(&b[..n]);
                    while let Some(m) = inp.first_chunk::<2>().map(|l| u16::from_be_bytes(*l) as usize).and_then(|n| inp.get(2..2 + n)) {
                        let (m, n) = (m.to_vec(), m.len());
                        inp.drain(..2 + n);
                        let Some(id) = m.first_chunk().map(|b| u16::from_be_bytes(*b)) else { continue };
                        got.push((id, id, m));
                    }
                }
            }
            Line::Doh(c) => {
                for (rid, r) in c.poll() {
                    let r = r?;
                    let Some(t) = self.told.iter().find(|t| t.1 == rid) else { continue };
                    if r.status != 200 {
                        return Err(HttpError::UnexpectedEof);
                    }
                    got.push((t.0, 0, r.body));
                }
            }
        }
        Ok(got)
    }
}

/// Come va su una scheda: se i nomi stanno andando in chiaro, e i server da non provare per ora (fino a quando, e di quanto
/// sarà la prossima pausa).
struct Way {
    n: usize,
    plain: bool,
    rest: Vec<(i64, i64)>,
}

pub struct Names<S: System> {
    pub sys: S,
    servers: &'static [Server],
    known: Vec<Known>,
    asks: Vec<Ask<S::Query>>,
    talks: Vec<Talk<S>>,
    ways: Vec<Way>,
}

impl<S: System> Names<S> {
    pub fn new(sys: S, servers: &'static [Server]) -> Self {
        Self { sys, servers, known: Vec::new(), asks: Vec::new(), talks: Vec::new(), ways: Vec::new() }
    }

    /// L'indirizzo di un nome (o uno già scritto), chiedendo dalla scheda `n`: `None` = si sta ancora cercando, `Some(None)` =
    /// non c'è. Con `only` si chiede solo al DNS di quella scheda.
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
            dnsmsg::query(0, host, &mut [0; 512])?;
            let id = core::iter::repeat_with(|| self.sys.random()).find(|id| !self.asks.iter().any(|a| a.id == *id)).unwrap_or(0);
            self.asks.push(Ask { id, host: host.into(), v6, n, only, born: self.sys.now(), no: 0, query: None });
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
        if self.known.len() >= MANY {
            self.known.remove(0);
        }
        self.known.push(Known { host: a.host, v6: a.v6, only: a.only.then_some(a.n), ip, until: self.sys.now() + ttl, path });
    }

    fn way(&mut self, n: usize) -> &mut Way {
        let i = self.ways.iter().position(|w| w.n == n).unwrap_or_else(|| {
            self.ways.push(Way { n, plain: false, rest: alloc::vec![(0, PAUSE); self.servers.len() * 2] });
            self.ways.len() - 1
        });
        &mut self.ways[i]
    }

    /// Un server ha parlato: la risposta alla domanda `id`.
    fn heard(&mut self, n: usize, k: usize, (id, wire, m): (u16, u16, Vec<u8>)) {
        let w = self.way(n);
        w.rest[k] = (0, PAUSE);
        if take(&mut w.plain) {
            self.sys.plain(false);
        }
        let Some(i) = self.asks.iter().position(|a| a.id == id && a.n == n && !a.only) else { return };
        let r = if self.asks[i].v6 { dnsmsg::answer_aaaa(&m, wire).map(|r| r.map(|(ip, t)| (IpAddr::from(ip), t))) } else { dnsmsg::answer_a_opt(&m, wire).map(|r| r.map(|(ip, t)| (IpAddr::from(ip), t))) };
        let path = if k < self.servers.len() { Path::Tls } else { Path::Https };
        match r {
            // «non esiste» chiude la ricerca: niente altri server, niente chiaro
            Some(r) => self.learn(i, r.map(|r| r.0), r.map_or(NEVER_TTL, |r| r.1.clamp(60, 3600) as i64 * 1000), path),
            None => self.refused(i, k),
        }
    }
    /// Il server `k` non sa rispondere: si chiede a un altro, ma due bastano.
    fn refused(&mut self, i: usize, k: usize) {
        self.asks[i].no |= 1 << (k % self.servers.len());
        if self.asks[i].no.count_ones() > 1 {
            self.learn(i, None, LOST_TTL, Path::Tls);
        }
    }

    /// Un giro: ascolta i server, manda le domande nuove, cambia strada se serve.
    pub fn poll(&mut self) {
        let now = self.sys.now();
        let mut talks = take(&mut self.talks);
        talks.retain_mut(|t| {
            let ok = match t.step() {
                Ok(got) => {
                    for g in got {
                        t.heard = now;
                        self.heard(t.n, t.k, g);
                    }
                    t.told.retain(|q| self.asks.iter().any(|a| a.id == q.0 && a.n == t.n));
                    let late = t.told.iter().find(|q| now - q.2 > NEXT).copied();
                    if let Some(q) = late.filter(|q| t.heard > q.2) {
                        // risponde agli altri ma non a questa
                        t.told.retain(|x| x.0 != q.0);
                        if let Some(i) = self.asks.iter().position(|a| a.id == q.0) {
                            self.refused(i, t.k);
                        }
                        true
                    } else {
                        late.is_none() && if t.heard == 0 { now - t.born < FIRST } else { !t.told.is_empty() || now - t.heard < IDLE }
                    }
                }
                Err(_) => false,
            };
            if !ok && t.heard == 0 {
                let w = &mut self.way(t.n).rest[t.k];
                *w = (now + w.1, (w.1 * 2).min(4 * PAUSE));
            }
            ok
        });
        let mut cards: Vec<usize> = self.asks.iter().filter(|a| !a.only).map(|a| a.n).collect();
        cards.sort_unstable();
        cards.dedup();
        for n in cards {
            self.send(n, &mut talks, now);
        }
        self.talks = talks;
        let mut i = 0;
        while i < self.asks.len() {
            let a = &mut self.asks[i];
            if a.query.is_none() && (a.only || self.ways.iter().any(|w| w.n == a.n && w.plain)) {
                a.query = self.sys.ask(a.n, &a.host, a.v6);
                if a.query.is_none() {
                    a.born = i64::MIN / 2;
                }
            }
            // il DNS della rete non distingue «non c'è» da «non risponde»: per IPv6, che spesso non c'è, vale lo stesso
            let (v6, told) = (a.v6, a.query.and_then(|q| self.sys.told(a.n, q)));
            match told {
                Some(ip) => self.learn(i, ip, if ip.is_some() || v6 { PLAIN_TTL } else { LOST_TTL }, Path::Plain),
                None if now - self.asks[i].born > LAST => self.learn(i, None, LOST_TTL, Path::Plain),
                None => i += 1,
            }
        }
    }

    /// Le domande della scheda `n` ai server che ci sono, o a uno nuovo.
    fn send(&mut self, n: usize, talks: &mut Vec<Talk<S>>, now: i64) {
        let many = self.servers.len();
        let good = talks.iter().any(|t| t.n == n && t.heard > 0);
        let mut alone = false;
        for a in self.asks.iter().filter(|a| a.n == n && !a.only) {
            let mut mine = 0;
            for t in talks.iter_mut().filter(|t| t.n == n && a.no >> (t.k % many) & 1 == 0 && (!good || t.heard > 0 || a.no > 0)) {
                mine = mine.max(if t.heard > 0 { now } else { t.born });
                if !t.told.iter().any(|q| q.0 == a.id) {
                    t.tell(a, self.servers[t.k % many], now);
                }
            }
            alone |= now - mine >= BESIDE;
        }
        if !alone {
            return;
        }
        let no = self.asks.iter().filter(|a| a.n == n && !a.only).fold(!0, |no, a| no & a.no);
        let rest = self.way(n).rest.clone();
        let next = (0..many * 2).find(|&k| rest[k].0 <= now && no >> (k % many) & 1 == 0 && !talks.iter().any(|t| t.n == n && t.k == k));
        match next.map(|k| (k, Talk::open(&self.sys, self.servers, n, k, now))) {
            Some((_, Ok(t))) => {
                talks.push(t);
                self.send(n, talks, now);
            }
            Some((k, Err(_))) => {
                self.way(n).rest[k] = (now + PAUSE, 2 * PAUSE);
                self.send(n, talks, now);
            }
            // finiti: chi è rimasto ha ancora il suo tempo, poi si va in chiaro
            None if !talks.iter().any(|t| t.n == n) => {
                let w = self.way(n);
                if !core::mem::replace(&mut w.plain, true) {
                    self.sys.plain(true);
                }
            }
            None => {}
        }
    }
}
