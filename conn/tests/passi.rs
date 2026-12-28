//! Nomi, gara e cifratura sopra una rete finta: niente socket, e l'ora la decide la prova.
use haiku_conn::names::{Names, Path, Server, System};
use haiku_conn::tls::Tls;
use haiku_conn::{Conn, Way};
use haiku_servertls::{Identity, Session};
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::{ClientConfig, RootCertStore};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::rc::Rc;
use std::sync::Arc;
use web::http::{HttpError, Stream};

/// Come sta un server.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mood {
    Fine,
    /// Rifiuta i collegamenti.
    Shut,
    /// Non risponde nemmeno a quelli.
    Mute,
    /// Si apre e poi tace.
    Dumb,
}

/// Un collegamento: quello che sale e quello che scende.
struct Cable {
    to: (IpAddr, u16),
    born: i64,
    up: VecDeque<u8>,
    down: VecDeque<u8>,
    /// Chiuso dal server; lasciato dal cliente.
    shut: bool,
    left: bool,
    tls: Session,
    /// Quello che ha chiesto il cliente, e le risposte che aspettano la loro ora.
    asked: Vec<u8>,
    late: Vec<(i64, Vec<u8>)>,
}

struct Net {
    now: Cell<i64>,
    moods: RefCell<Vec<((IpAddr, u16), Mood)>>,
    cables: RefCell<Vec<Rc<RefCell<Cable>>>>,
    /// Quanti byte passano per volta.
    bit: usize,
    id: Identity,
    client: Arc<ClientConfig>,
    /// I nomi chiesti in chiaro (e la scheda), e gli avvisi.
    clear: RefCell<Vec<(usize, String, bool)>>,
    warned: RefCell<Vec<bool>>,
    /// Il DNS della rete sa rispondere.
    dns: Cell<bool>,
}

#[derive(Debug)]
struct Now;
impl rustls::time_provider::TimeProvider for Now {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::now())
    }
}

const DOT1: ([u8; 4], u16) = ([9, 9, 9, 9], 853);
const DOT2: ([u8; 4], u16) = ([1, 1, 1, 1], 853);
const DOH1: ([u8; 4], u16) = ([9, 9, 9, 9], 443);
const DOH2: ([u8; 4], u16) = ([1, 1, 1, 1], 443);
const SERVERS: &[Server] = &[(DOT1.0, "dns.test"), (DOT2.0, "dns.test")];
const LAG: i64 = 20;

fn net(bit: usize) -> Sys {
    let id = Identity::new([7; 32], "dns.test", 1, "261201000000Z", "491201000000Z");
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(id.cert().to_vec())).unwrap();
    let client = ClientConfig::builder_with_details(Arc::new(rustls_rustcrypto::provider()), Arc::new(Now)).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
    let n = Net { now: Cell::new(1000), moods: RefCell::default(), cables: RefCell::default(), bit, id, client: Arc::new(client), clear: RefCell::default(), warned: RefCell::default(), dns: Cell::new(true) };
    Sys(Rc::new(n))
}

/// L'indirizzo di un nome di prova: `a7.it` è 10.0.0.7, `s7.it` anche ma dopo due secondi e mezzo.
fn answer(q: &[u8]) -> Option<(i64, Vec<u8>)> {
    let n = q[12] as usize;
    let name = std::str::from_utf8(&q[13..13 + n]).unwrap();
    let end = 13 + n + 4;
    let v6 = q[end + 1] == 28;
    let mut r = q[..end + 4].to_vec();
    r[2..12].copy_from_slice(&[0x81, 0x80, 0, 1, 0, 0, 0, 0, 0, 0]);
    let mut wait = 0;
    match name.split_at(1) {
        ("n", _) => r[3] |= 3,
        ("f", _) => r[3] |= 2,
        ("m", _) => return None,
        (c, k) => {
            wait = if c == "s" { 2500 } else { 0 };
            if !v6 || c == "x" {
                r[7] = 1;
                let len = if v6 { 16 } else { 4 };
                r.extend([0xc0, 12, 0, if v6 { 28 } else { 1 }, 0, 1, 0, 0, 0, 100, 0, len]);
                r.extend(if v6 { vec![0; 15] } else { vec![10, 0, 0] });
                r.push(k.parse().unwrap());
            }
        }
    }
    Some((wait, r))
}

#[derive(Clone)]
struct Sys(Rc<Net>);

impl Sys {
    fn mood(&self, to: impl Into<IpAddr>, port: u16, m: Mood) {
        self.0.moods.borrow_mut().insert(0, ((to.into(), port), m));
    }
    fn is(&self, to: (IpAddr, u16)) -> Mood {
        self.0.moods.borrow().iter().find(|m| m.0 == to).map_or(Mood::Fine, |m| m.1)
    }
    /// Quanti collegamenti sono stati aperti verso un server.
    fn opened(&self, (ip, port): ([u8; 4], u16)) -> usize {
        self.0.cables.borrow().iter().filter(|c| c.borrow().to == (ip.into(), port)).count()
    }
    fn live(&self) -> usize {
        self.0.cables.borrow().iter().filter(|c| !c.borrow().left).count()
    }
    /// Passano dieci millisecondi: i server fanno la loro parte.
    fn turn(&self) {
        let n = &self.0;
        n.now.set(n.now.get() + 10);
        for c in n.cables.borrow().iter() {
            let c = &mut *c.borrow_mut();
            if c.left || c.shut || self.is(c.to) != Mood::Fine || n.now.get() - c.born < LAG {
                continue;
            }
            let up: Vec<u8> = c.up.drain(..).collect();
            c.tls.feed(&up);
            c.asked.extend(c.tls.take_plain());
            match c.to.1 {
                853 => {
                    while c.asked.len() > 1 {
                        let len = 2 + u16::from_be_bytes([c.asked[0], c.asked[1]]) as usize;
                        if c.asked.len() < len {
                            break;
                        }
                        let q: Vec<u8> = c.asked.drain(..len).skip(2).collect();
                        if let Some((w, r)) = answer(&q) {
                            c.late.push((n.now.get() + w, [&(r.len() as u16).to_be_bytes()[..], &r].concat()));
                        }
                    }
                }
                443 => {
                    // una richiesta HTTP/1.1 col corpo in fondo
                    if let Some(i) = c.asked.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8(c.asked[..i].to_vec()).unwrap().to_lowercase();
                        assert!(head.starts_with("post /dns-query http/1.1") && !head.contains("haiku") && !head.contains("it-it"), "{head}");
                        let len: usize = head.split("content-length: ").nth(1).unwrap().split("\r\n").next().unwrap().parse().unwrap();
                        if c.asked.len() >= i + 4 + len {
                            let q: Vec<u8> = c.asked.drain(..i + 4 + len).skip(i + 4).collect();
                            assert_eq!(q[..2], [0, 0], "identificativo 0 su HTTPS");
                            if let Some((w, r)) = answer(&q) {
                                let h = format!("HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\n\r\n", r.len());
                                c.late.push((n.now.get() + w, [h.as_bytes(), &r].concat()));
                            }
                        }
                    }
                }
                // eco
                _ => {
                    let t = std::mem::take(&mut c.asked);
                    c.late.push((0, t));
                }
            }
            let now = n.now.get();
            for (_, r) in c.late.extract_if(.., |l| l.0 <= now) {
                c.tls.send(&r);
            }
            c.down.extend(c.tls.take_cipher());
        }
    }
    fn until<T>(&self, ms: i64, mut f: impl FnMut() -> Option<T>) -> Option<T> {
        let end = self.0.now.get() + ms;
        loop {
            if let Some(x) = f() {
                return Some(x);
            }
            if self.0.now.get() >= end {
                return None;
            }
            self.turn();
        }
    }
}

struct End(Sys, Rc<RefCell<Cable>>);

impl Stream for End {
    fn ready(&mut self) -> Result<bool, HttpError> {
        let c = self.1.borrow();
        match self.0.is(c.to) {
            Mood::Shut => Err(HttpError::Transport("rifiutato".into())),
            Mood::Mute => Ok(false),
            _ => Ok(self.0.0.now.get() - c.born >= LAG),
        }
    }
    fn send(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        let mut c = self.1.borrow_mut();
        let n = data.len().min(self.0.0.bit.saturating_sub(c.up.len()));
        c.up.extend(&data[..n]);
        Ok(n)
    }
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        let mut c = self.1.borrow_mut();
        let n = buf.len().min(self.0.0.bit).min(c.down.len());
        for (b, v) in buf.iter_mut().zip(c.down.drain(..n)) {
            *b = v;
        }
        Ok((n > 0 || c.shut).then_some(n))
    }
}
impl Drop for End {
    fn drop(&mut self) {
        self.1.borrow_mut().left = true;
    }
}

impl System for Sys {
    type Query = (bool, u8);
    fn now(&self) -> i64 {
        self.0.now.get()
    }
    fn tcp(&self, _: usize, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError> {
        let tls = Session::new(self.0.id.config(Arc::new(Now)).unwrap()).unwrap();
        let c = Rc::new(RefCell::new(Cable { to: (to, port), born: self.now(), up: VecDeque::new(), down: VecDeque::new(), shut: false, left: false, tls, asked: Vec::new(), late: Vec::new() }));
        self.0.cables.borrow_mut().push(c.clone());
        Ok(Box::new(End(self.clone(), c)))
    }
    fn config(&self, _: bool) -> Result<Arc<ClientConfig>, HttpError> {
        Ok(self.0.client.clone())
    }
    fn ask(&self, n: usize, host: &str, v6: bool) -> Option<(bool, u8)> {
        self.0.clear.borrow_mut().push((n, host.into(), v6));
        self.0.dns.get().then_some((v6, 200))
    }
    fn told(&self, _: usize, q: (bool, u8)) -> Option<Option<IpAddr>> {
        Some((!q.0).then_some([10, 0, 0, q.1].into()))
    }
    fn forget(&self, _: usize, _: (bool, u8)) {}
    fn plain(&self, on: bool) {
        self.0.warned.borrow_mut().push(on);
    }
}

type Found = Option<(IpAddr, Path)>;

fn find(s: &Sys, n: &mut Names<Sys>, host: &str) -> (Found, i64) {
    let t = s.now();
    let r = s.until(30_000, || n.find(host, false, 0, false)).expect("una risposta arriva sempre");
    (r, s.now() - t)
}
fn ip(k: u8) -> IpAddr {
    [10, 0, 0, k].into()
}

#[test]
fn cifrare_un_byte_alla_volta() {
    for bit in [1, 7, 1500, 1 << 20] {
        let s = net(bit);
        let mut t = Tls::new("dns.test", s.tcp(0, ip(1), 7).unwrap(), s.config(false).unwrap()).unwrap();
        assert_eq!(t.recv(&mut [0; 9]).unwrap(), None, "niente da leggere prima di aprirsi");
        s.until(100_000, || t.ready().unwrap().then_some(())).expect("aperto");
        // testo da più record, in una volta sola
        let text: Vec<u8> = (0..if bit < 1500 { 900 } else { 100_000u32 }).map(|i| (i * 7 >> 3) as u8).collect();
        let (mut sent, mut back) = (0, Vec::new());
        s.until(1_000_000, || {
            sent += t.send(&text[sent..]).unwrap();
            let mut b = [0; 5000];
            while let Some(n) = t.recv(&mut b).unwrap() {
                back.extend_from_slice(&b[..n]);
            }
            (back.len() >= text.len()).then_some(())
        })
        .expect("torna tutto");
        assert!(back == text);
        // a riposo; poi il server saluta e chiude
        assert!(t.quiet());
        let c = s.0.cables.borrow()[0].clone();
        c.borrow_mut().tls.close();
        assert_eq!(s.until(10_000, || t.recv(&mut [0; 9]).unwrap()), Some(0));
        assert!(!t.quiet());
        assert_eq!(t.recv(&mut [0; 9]).unwrap(), Some(0), "e resta chiuso");
    }
}

#[test]
fn chiuso_a_meta() {
    // durante la stretta di mano è un errore, dopo è la fine del testo
    let s = net(1 << 20);
    let mut t = Tls::new("dns.test", s.tcp(0, ip(1), 7).unwrap(), s.config(false).unwrap()).unwrap();
    s.0.cables.borrow()[0].borrow_mut().shut = true;
    assert_eq!(s.until(100, || t.ready().map(|r| assert!(!r)).err()), Some(HttpError::UnexpectedEof));
    let mut t = Tls::new("dns.test", s.tcp(0, ip(1), 7).unwrap(), s.config(false).unwrap()).unwrap();
    s.until(1000, || t.ready().unwrap().then_some(())).unwrap();
    s.0.cables.borrow()[1].borrow_mut().shut = true;
    assert_eq!(s.until(100, || t.recv(&mut [0; 9]).unwrap()), Some(0));
}

#[test]
fn il_certificato_di_un_altro() {
    let s = net(1 << 20);
    let mut t = Tls::new("altro.test", s.tcp(0, ip(1), 443).unwrap(), s.config(false).unwrap()).unwrap();
    let e = s.until(1000, || t.ready().err());
    assert!(matches!(e, Some(HttpError::Certificate(_))), "{e:?}");
}

#[test]
fn i_nomi_viaggiano_insieme() {
    let s = net(1 << 20);
    let mut n = Names::new(s.clone(), SERVERS);
    // quello lento non ferma gli altri
    assert_eq!(n.find("s1.it", false, 0, false), None);
    assert_eq!(find(&s, &mut n, "a2.it").0, Some((ip(2), Path::Tls)));
    assert_eq!(find(&s, &mut n, "a3.it").0, Some((ip(3), Path::Tls)));
    assert_eq!(find(&s, &mut n, "A3.it"), (Some((ip(3), Path::Known)), 0), "già saputo");
    assert_eq!(find(&s, &mut n, "n1.it").0, None, "un nome che non esiste");
    let (r, t) = find(&s, &mut n, "s1.it");
    assert_eq!(r, Some((ip(1), Path::Tls)));
    assert!(t < 3000);
    assert_eq!((s.opened(DOT1), s.opened(DOH1), s.opened(DOH2)), (1, 0, 0), "un collegamento solo per server");
    // AAAA: c'è, o si sa che non c'è
    assert_eq!(s.until(500, || n.find("x9.it", true, 0, false)).unwrap().unwrap().0, "::9".parse::<IpAddr>().unwrap());
    assert_eq!(s.until(500, || n.find("a9.it", true, 0, false)), Some(None));
    // indirizzi scritti a mano e nomi storti non chiedono a nessuno
    assert_eq!(n.find("10.0.0.5", false, 0, false), Some(Some((ip(5), Path::Known))));
    assert_eq!(n.find("::1", false, 0, false), Some(None));
    assert_eq!(n.find("a..it", false, 0, false), Some(None));
    // la risposta scade quando dice lei, e chi non serve si chiude
    s.until(25_000, || (n.poll(), None::<()>).1);
    assert_eq!(s.live(), 0, "dopo un poco si chiude");
    assert_eq!(find(&s, &mut n, "a2.it").0.unwrap().1, Path::Known);
    s.until(80_000, || None::<()>);
    assert_eq!(find(&s, &mut n, "a2.it").0.unwrap().1, Path::Tls, "scaduto: si chiede di nuovo");
    assert!(s.0.clear.borrow().is_empty() && s.0.warned.borrow().is_empty(), "niente in chiaro");
}

#[test]
fn un_server_muto_non_ferma_nessuno() {
    for mood in [Mood::Mute, Mood::Dumb] {
        let s = net(1 << 20);
        s.mood(DOT1.0, 853, mood);
        let mut n = Names::new(s.clone(), SERVERS);
        let (r, t) = find(&s, &mut n, "a1.it");
        assert_eq!(r, Some((ip(1), Path::Tls)));
        assert!((1000..1200).contains(&t), "dopo un secondo si chiede a un altro: {t}");
        assert!(find(&s, &mut n, "a2.it").1 < 100, "e poi si va da quello");
        // quello muto si lascia stare per un minuto
        s.until(30_000, || (n.poll(), None::<()>).1);
        assert!(find(&s, &mut n, "a3.it").1 < 100);
        assert_eq!((s.opened(DOT1), s.opened(DOT2)), (1, 2));
    }
}

#[test]
fn caduto_dopo_aver_risposto() {
    let s = net(1 << 20);
    let mut n = Names::new(s.clone(), SERVERS);
    find(&s, &mut n, "a1.it");
    // chiuso dal server mentre nessuno chiede: se ne apre un altro
    s.0.cables.borrow()[0].borrow_mut().shut = true;
    assert!(find(&s, &mut n, "a2.it").1 < 200);
    assert_eq!(s.opened(DOT1), 2);
    // il cavo si stacca: si chiede altrove dopo un secondo
    s.mood(DOT1.0, 853, Mood::Dumb);
    let (r, t) = find(&s, &mut n, "a3.it");
    assert_eq!(r, Some((ip(3), Path::Tls)));
    assert!(t < 1200, "{t}");
}

#[test]
fn se_la_rete_blocca_si_passa_da_https() {
    let s = net(1 << 20);
    s.mood(DOT1.0, 853, Mood::Shut);
    s.mood(DOT2.0, 853, Mood::Shut);
    let mut n = Names::new(s.clone(), SERVERS);
    let (r, t) = find(&s, &mut n, "a1.it");
    assert_eq!(r, Some((ip(1), Path::Https)));
    assert!(t < 300, "{t}");
    assert_eq!(find(&s, &mut n, "n1.it").0, None);
    assert_eq!(find(&s, &mut n, "a2.it").0.unwrap().1, Path::Https);
    assert_eq!((s.opened(DOH1), s.opened(DOH2)), (1, 0));
    assert!(s.0.clear.borrow().is_empty());
}

#[test]
fn in_chiaro_solo_se_non_resta_altro() {
    let s = net(1 << 20);
    for (ip, port) in [DOT1, DOT2, DOH1, DOH2] {
        s.mood(ip, port, Mood::Mute);
    }
    let mut n = Names::new(s.clone(), SERVERS);
    let (r, t) = find(&s, &mut n, "a1.it");
    assert_eq!(r, Some((ip(200), Path::Plain)));
    assert!(t < 8000, "{t}");
    assert_eq!(*s.0.warned.borrow(), [true], "un avviso");
    // da qui in poi subito in chiaro, senza altri avvisi
    assert_eq!(find(&s, &mut n, "a2.it"), (Some((ip(200), Path::Plain)), 0));
    // dopo un minuto si riprova, senza far aspettare; e appena un server torna si torna da lui
    s.until(60_000, || (n.poll(), None::<()>).1);
    s.mood(DOT1.0, 853, Mood::Fine);
    assert_eq!(find(&s, &mut n, "a3.it"), (Some((ip(200), Path::Plain)), 0));
    s.until(500, || (n.poll(), None::<()>).1);
    assert_eq!(*s.0.warned.borrow(), [true, false]);
    assert_eq!(find(&s, &mut n, "a4.it").0, Some((ip(4), Path::Tls)));
    // senza DNS sulla scheda non si aspetta
    let s = net(1 << 20);
    for (ip, port) in [DOT1, DOT2, DOH1, DOH2] {
        s.mood(ip, port, Mood::Shut);
    }
    s.0.dns.set(false);
    assert!(matches!(find(&s, &mut Names::new(s.clone(), SERVERS), "a1.it"), (None, 0..100)));
}

#[test]
fn un_nome_rotto_non_va_in_chiaro() {
    // due server non lo sanno: basta così, e gli altri nomi restano cifrati
    let s = net(1 << 20);
    let mut n = Names::new(s.clone(), SERVERS);
    let (r, t) = find(&s, &mut n, "f1.it");
    assert!(r.is_none() && t < 300, "{t}");
    // nessuno risponde a questo, ma agli altri sì
    let (r, t) = find(&s, &mut n, "m1.it");
    assert!(r.is_none() && t < 9_100, "{t}");
    assert_eq!(find(&s, &mut n, "a1.it").0, Some((ip(1), Path::Tls)));
    // anche se è il primo che si chiede
    let s = net(1 << 20);
    let mut n = Names::new(s.clone(), SERVERS);
    assert!(find(&s, &mut n, "m1.it").1 < 6000);
    assert_eq!(find(&s, &mut n, "a1.it").0, Some((ip(1), Path::Tls)));
    // o se il secondo server è bloccato
    let s = net(1 << 20);
    s.mood(DOT2.0, 853, Mood::Shut);
    s.mood(DOH2.0, 443, Mood::Shut);
    let mut n = Names::new(s.clone(), SERVERS);
    assert!(find(&s, &mut n, "f1.it").0.is_none());
    assert_eq!(find(&s, &mut n, "a1.it").0, Some((ip(1), Path::Tls)));
    assert!(s.0.clear.borrow().is_empty() && s.0.warned.borrow().is_empty());
}

#[test]
fn il_dns_della_vpn_resta_nella_vpn() {
    let s = net(1 << 20);
    let mut n = Names::new(s.clone(), SERVERS);
    assert_eq!(n.find("casa.vpn", false, 3, true), Some(Some((ip(200), Path::Plain))));
    assert_eq!(*s.0.clear.borrow(), [(3, "casa.vpn".to_string(), false)]);
    assert_eq!(s.live(), 0, "nessun altro lo sa");
    // e fuori quel nome non vale
    assert_eq!(n.find("a1.it", false, 3, true).unwrap().unwrap().0, ip(200));
    assert_eq!(find(&s, &mut n, "a1.it").0, Some((ip(1), Path::Tls)));
}

/// La strada di prova: gli indirizzi si sanno quando dice la prova.
struct Road {
    s: Sys,
    v6: (i64, Option<IpAddr>),
    v4: (i64, Option<IpAddr>),
}
impl Way for Road {
    fn now(&self) -> i64 {
        self.s.now()
    }
    fn find(&mut self, _: &str) -> Result<[Option<Option<IpAddr>>; 2], HttpError> {
        Ok([self.v6, self.v4].map(|(t, ip)| (self.now() >= 1000 + t).then_some(ip)))
    }
    fn tcp(&mut self, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError> {
        self.s.tcp(0, to, port)
    }
    fn config(&self) -> Result<Arc<ClientConfig>, HttpError> {
        self.s.config(false)
    }
}

#[test]
fn gara_fra_ipv6_e_ipv4() {
    let six: IpAddr = "2001:db8::1".parse().unwrap();
    // chi vince, dopo quanto, e quanti collegamenti si sono aperti
    let run = |v6: (i64, bool), v4: (i64, bool), mood6: Mood, mood4: Mood, tls: bool| {
        let s = net(1 << 20);
        s.mood(six, 7, mood6);
        s.mood(ip(1), 7, mood4);
        let mut c = match Conn::new(Road { s: s.clone(), v6: (v6.0, v6.1.then_some(six)), v4: (v4.0, v4.1.then_some(ip(1))) }, "dns.test", 7, tls) {
            Ok(c) => c,
            Err(e) => return (Err(e), 0, 0),
        };
        let r = s.until(20_000, || c.ready().map(|r| r.then_some(())).transpose()).unwrap();
        let t = s.now() - 1000;
        if r.is_ok() {
            assert!(c.quiet() && s.live() == 1, "chi ha perso è chiuso");
        }
        let won = r.map(|_| s.0.cables.borrow().iter().find(|c| !c.borrow().left).unwrap().borrow().to.0.is_ipv6());
        let n = s.0.cables.borrow().len();
        (won, t, n)
    };
    use Mood::*;
    assert_eq!(run((0, true), (0, true), Fine, Fine, false), (Ok(true), LAG, 1), "IPv6 basta");
    assert_eq!(run((0, true), (0, true), Mute, Fine, false), (Ok(false), 300 + LAG, 2), "IPv6 muto");
    assert_eq!(run((0, true), (0, true), Shut, Fine, false), (Ok(false), LAG, 2), "IPv6 chiuso");
    assert_eq!(run((0, false), (0, true), Fine, Fine, false), (Ok(false), LAG, 1), "senza IPv6");
    assert_eq!(run((30, true), (0, true), Fine, Fine, false), (Ok(true), 30 + LAG, 1), "IPv6 si sa un attimo dopo");
    assert_eq!(run((900, true), (0, true), Fine, Fine, false), (Ok(false), 50 + LAG, 1), "o troppo dopo");
    assert_eq!(run((0, true), (500, true), Mute, Fine, false), (Ok(false), 500 + LAG, 2), "IPv4 si sa dopo, e serve");
    assert_eq!(run((0, true), (0, true), Fine, Fine, true).0, Ok(true));
    assert_eq!(run((0, false), (0, false), Fine, Fine, false).0, Err(HttpError::Transport("il sito «dns.test» non si trova".into())));
    assert_eq!(run((0, true), (0, true), Shut, Shut, false).0, Err(HttpError::Transport("rifiutato".into())));
    let (r, t, _) = run((0, true), (0, true), Mute, Mute, false);
    assert_eq!(r, Err(HttpError::Transport("tempo scaduto".into())));
    assert!((15_000..15_100).contains(&t));
    let (r, t, _) = run((0, true), (0, true), Dumb, Dumb, true);
    assert!(r.is_err() && t < 15_100, "aperto ma la stretta di mano non arriva");
}
