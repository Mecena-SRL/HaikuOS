//! Rete del kernel: client HTTP e HTTPS sopra i socket TCP di `haiku-net` (smoltcp), nomi dal DNS cifrato o, in ripiego, da
//! quello della rete, IPv6 e IPv4 in gara (`haiku-conn`); download degli aggiornamenti (crate `haiku-updfetch`).
//! Quando a chiedere è il Browser niente qui ferma la scrivania: i byte li porta il ciclo principale. Gli altri aspettano.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use core::net::{IpAddr, Ipv6Addr};
use haiku_conn::names::{Names, Server, System};
use haiku_conn::{Conn, Way};
use haiku_net::{block, Handle, Link, NetError, QueryHandle, TcpState};
use haiku_updfetch::fetch;
use rustls::ClientConfig;
use web::http::{Client, Connector, HttpError, Stream};

use crate::console::{put_dec, puts};
use crate::nic;
use crate::tlsio::{config, Uso};
use haiku_router::fuse::{Class, Medium, Prefer};

pub use haiku_conn::names::Path as DnsPath;

/// Chi si ferma ad aspettare la rete si arrende dopo questo silenzio (ms).
const WAIT: i64 = 15_000;

fn clock() -> i64 {
    nic::now_ms()
}

fn no_net() -> HttpError {
    HttpError::Transport(String::from("rete non attiva"))
}

fn err(e: NetError) -> HttpError {
    HttpError::Transport(String::from(match e {
        NetError::Closed => "il collegamento si è chiuso",
        NetError::Timeout => "tempo scaduto",
        NetError::Invalid => "indirizzo non raggiungibile da questa rete",
    }))
}

/// Fa girare la scheda `n` per chi si è fermato ad aspettarla.
fn spin(n: usize) {
    crate::ar9271::settle(n);
    nic::with(n, |i| i.link.poll(clock()));
}

/// Porta locale della prossima connessione, a giro da una a caso: 50000..64999, fuori da quelle del NAT e dei programmi Linux.
fn local() -> u16 {
    static mut P: u16 = u16::MAX;
    // SAFETY: un solo core, ciclo principale.
    unsafe {
        P = if P == u16::MAX { crate::rng::u64() as u16 } else { P + 1 } % 15_000;
        50_000 + P
    }
}

/// Un socket TCP che non aspetta mai. Resta sulla scheda dove è nato: se cambia la rete predefinita, le connessioni aperte non
/// si spostano.
struct KStream {
    n: usize,
    h: Handle,
    /// Per chi si ferma ad aspettare: quanto silenzio sopporta (0 = non si ferma, la rete gira da sé).
    wait: i64,
    /// Quando si è mosso l'ultimo byte.
    last: i64,
}

impl KStream {
    fn open(n: usize, to: IpAddr, port: u16, wait: i64, rx: usize, tx: usize) -> Result<Box<dyn Stream>, HttpError> {
        let h = nic::with(n, |i| i.link.tcp_client(to, port, local(), rx, tx)).ok_or_else(no_net)?.map_err(err)?;
        nic::flow_open(n);
        Ok(Box::new(KStream { n, h, wait, last: clock() }))
    }
    /// `f` sul socket: quanti byte ha mosso. Se si è mosso qualcosa la scheda gira subito.
    fn on(&mut self, f: impl FnOnce(&mut Link<nic::PortNic>, Handle) -> Result<Option<usize>, NetError>) -> Result<Option<usize>, HttpError> {
        if self.wait > 0 {
            spin(self.n);
        }
        let (h, now) = (self.h, clock());
        let r = nic::with(self.n, |i| {
            let r = f(&mut i.link, h);
            if let Ok(Some(1..)) = r {
                i.link.poll(now);
            }
            r
        });
        let r = r.ok_or_else(no_net)?.map_err(err)?;
        if self.wait == 0 || r > Some(0) {
            self.last = now;
        }
        if now - self.last > self.wait { Err(err(NetError::Timeout)) } else { Ok(r) }
    }
}

impl Stream for KStream {
    fn ready(&mut self) -> Result<bool, HttpError> {
        let mut s = TcpState::Closed;
        self.on(|l, h| {
            s = l.tcp(h).state();
            Ok(None)
        })?;
        match s {
            TcpState::SynSent | TcpState::SynReceived => Ok(false),
            TcpState::Closed | TcpState::TimeWait => Err(HttpError::Transport(String::from("il server rifiuta il collegamento"))),
            _ => Ok(true),
        }
    }
    fn send(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        self.on(|l, h| l.tcp(h).send_slice(data).map(Some).map_err(|_| NetError::Closed)).map(|n| n.unwrap_or(0))
    }
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        self.on(|l, h| {
            let s = l.tcp(h);
            // `may_recv` falso: il server ha chiuso, e non resta niente da leggere
            if !s.can_recv() { Ok((!s.may_recv()).then_some(0)) } else { s.recv_slice(buf).map(Some).map_err(|_| NetError::Closed) }
        })
    }
    fn quiet(&mut self) -> bool {
        let h = self.h;
        nic::with(self.n, |i| i.link.tcp(h).may_recv() && !i.link.tcp(h).can_recv()) == Some(true)
    }
}

impl Drop for KStream {
    fn drop(&mut self) {
        let (n, h) = (self.n, self.h);
        nic::with(n, |i| i.link.tcp_remove(h));
        nic::flow_close(n);
    }
}

/// Server DNS cifrati: IPv4 e nome atteso nel certificato. Quad9 (fondazione svizzera, niente log
/// degli indirizzi) per primo, poi Cloudflare. In prova: il server sull'host.
/// Escalation (scelta di Ivan): 1) DNS su TLS, porta 853 (RFC 7858); 2) se la rete la blocca,
/// DNS su HTTPS, porta 443 (RFC 8484); 3) solo se anche questo fallisce, il DNS della rete in
/// chiaro, con un avviso. Nessun mascheramento del traffico.
#[cfg(not(any(feature = "dns-test", feature = "ipv6-test")))]
const SERVERS: &[Server] = &[([9, 9, 9, 9], "dns.quad9.net"), ([1, 1, 1, 1], "cloudflare-dns.com")];
#[cfg(any(feature = "dns-test", feature = "ipv6-test"))]
const SERVERS: &[Server] = &[([10, 0, 2, 2], "dns.haiku.test")];

/// Quello che il kernel presta a chi cerca i nomi.
#[derive(Clone, Copy)]
struct KSys;

impl System for KSys {
    type Query = QueryHandle;
    fn now(&self) -> i64 {
        clock()
    }
    fn tcp(&self, n: usize, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError> {
        KStream::open(n, to, port, 0, 8 << 10, 4 << 10)
    }
    fn config(&self, dot: bool) -> Result<Arc<ClientConfig>, HttpError> {
        config(if dot { Uso::Dot } else { Uso::Web })
    }
    fn ask(&self, n: usize, host: &str, v6: bool) -> Option<QueryHandle> {
        nic::with(n, |i| i.link.resolve_start_as(host, v6).ok())?
    }
    fn told(&self, n: usize, q: QueryHandle) -> Option<Option<IpAddr>> {
        nic::with(n, |i| i.link.resolve_poll_ip(q))?.map(Result::ok)
    }
    fn forget(&self, n: usize, q: QueryHandle) {
        nic::with(n, |i| i.link.resolve_cancel(q));
    }
    fn plain(&self, on: bool) {
        if on {
            puts("[avviso] dns: i server cifrati non rispondono su questa rete, nomi risolti in chiaro\n");
        }
    }
}

fn names() -> &'static mut Names<KSys> {
    static mut NAMES: Names<KSys> = Names::new(KSys, SERVERS);
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(NAMES) }
}

/// Un giro, dal ciclo principale dopo `nic::poll_all`: chi cerca un nome va avanti anche se nessuno lo guarda.
pub fn poll() {
    let _t = crate::misure::qui(crate::misure::RETE);
    names().poll();
}

/// Da quale scheda si chiedono i nomi, e se solo al suo DNS, in chiaro.
fn dns() -> Option<(usize, bool)> {
    // Chi esce solo dalla VPN chiede i nomi al DNS del suo file: la domanda viaggia nel tunnel, e se lui non risponde non la si
    // ripete ad altri. Un DNS scritto a mano si usa com'è, e solo lui.
    let hand = || nic::uplink().filter(|&n| nic::with(n, |i| i.link.manual.is_some_and(|l| l.dns.is_some())) == Some(true));
    crate::vpn::dns().or_else(hand).map(|n| (n, true)).or_else(|| Some((nic::uplink_for(Class::Interactive)?, false)))
}

/// L'indirizzo di un nome (o uno già scritto), senza aspettare: `None` = si sta ancora cercando.
pub fn find(host: &str, v6: bool) -> Option<Option<(IpAddr, DnsPath)>> {
    let Some((n, only)) = dns() else { return Some(None) };
    names().find(host, v6, n, only)
}

/// Come `find`, aspettando la risposta: arriva sempre, al più tardi dopo una dozzina di secondi.
fn wait(host: &str, v6: bool) -> Option<(IpAddr, DnsPath)> {
    let (n, only) = dns()?;
    loop {
        if let Some(r) = names().find(host, v6, n, only) {
            return r;
        }
        spin(n);
    }
}

pub fn resolve(host: &str) -> Option<[u8; 4]> {
    resolve_info(host).map(|r| r.0)
}

/// Come `resolve`, più la strada seguita.
pub fn resolve_info(host: &str) -> Option<([u8; 4], DnsPath)> {
    let (ip, path) = wait(host, false)?;
    if let IpAddr::V4(a) = ip { Some((a.octets(), path)) } else { None }
}

pub fn resolve6(host: &str) -> Option<[u8; 16]> {
    if let IpAddr::V6(a) = wait(host, true)?.0 { Some(a.octets()) } else { None }
}

/// La strada di un collegamento: la scheda scelta dalla rete unica, con le regole di chi lo chiede.
struct KWay {
    n: usize,
    /// Per IPv4: la stessa, o il tunnel della VPN.
    n4: usize,
    dns: (usize, bool),
    /// Questa rete ha IPv6.
    six: bool,
    prefer: Prefer,
    wait: i64,
    uso: Uso,
}

impl Way for KWay {
    fn now(&self) -> i64 {
        clock()
    }
    fn find(&mut self, host: &str) -> Result<[Option<Option<IpAddr>>; 2], HttpError> {
        let (n, only) = self.dns;
        if self.wait > 0 {
            spin(n);
        }
        let ask = |v6| names().find(host, v6, n, only).map(|r| r.map(|r| r.0));
        let v4 = ask(false);
        let v6 = if self.six || host.contains(':') { ask(true) } else { Some(None) };
        match v4 {
            // le regole della VPN sono sugli indirizzi IPv4: prima di partire si aspetta quello
            None => return Ok([None, None]),
            Some(Some(IpAddr::V4(a))) => {
                if self.prefer == Prefer::Only(Medium::Tunnel) && !crate::vpn::porta(a.octets()) {
                    return Err(HttpError::Transport(format!("{host} non è nelle reti della VPN, e questa app usa solo quella (Impostazioni › Rete)")));
                }
                // Una rete precisa della VPN (casa, ufficio): passa dal tunnel, che è solo IPv4.
                if let Some(t) = crate::vpn::via(self.prefer, a.octets()) {
                    self.n4 = t;
                    return Ok([Some(None), v4]);
                }
            }
            _ => {}
        }
        Ok([v6, v4])
    }
    fn tcp(&mut self, to: IpAddr, port: u16) -> Result<Box<dyn Stream>, HttpError> {
        // Più posto = più byte in viaggio insieme: 256 KB riempiono una linea da 60 Mbit/s con 30 ms di ritardo.
        let rx = if crate::mem::heap_free() > 48 << 20 { 256 << 10 } else { 64 << 10 };
        KStream::open(if to.is_ipv4() { self.n4 } else { self.n }, to, port, self.wait, rx, 64 << 10)
    }
    fn config(&self) -> Result<Arc<ClientConfig>, HttpError> {
        config(self.uso)
    }
}

/// Apre connessioni verso un nome, un IPv4 o un IPv6 (senza parentesi): tornano subito, e si aprono da sé.
pub struct KConnector {
    /// Classe delle connessioni: decide su quale scheda della rete unica escono.
    class: Class,
    /// Preferenza dell'app.
    prefer: Prefer,
    /// Come in `KStream`.
    wait: i64,
    uso: Uso,
}

impl KConnector {
    /// Per l'app `chi`, che aspetta ferma.
    pub fn new(class: Class, chi: &str) -> Self {
        Self { class, prefer: prefer(chi), wait: WAIT, uso: Uso::Web }
    }

    /// Per chi non aspetta mai, e torna a guardare a ogni giro.
    pub fn svelto(self) -> Self {
        Self { wait: 0, ..self }
    }

    /// Come `svelto`, verso un server di posta.
    pub fn posta(self) -> Self {
        Self { wait: 0, uso: Uso::Posta, ..self }
    }
}

impl Connector for KConnector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        nic::con(self.prefer, || {
            let n = nic::uplink_for(self.class).ok_or_else(|| match self.prefer {
                Prefer::Only(Medium::Cable) => HttpError::Transport(String::from("cavo non collegato, e questa app usa solo il cavo (Impostazioni › Rete)")),
                Prefer::Only(Medium::Tunnel) => HttpError::Transport(String::from("VPN non collegata, e questa app usa solo la VPN (Impostazioni › Rete)")),
                Prefer::Only(_) => HttpError::Transport(String::from("Wi-Fi non collegato, e questa app usa solo il Wi-Fi (Impostazioni › Rete)")),
                _ => no_net(),
            })?;
            let six = nic::with(n, |i| i.link.ipv6().is_some()) == Some(true);
            let way = KWay { n, n4: n, dns: dns().unwrap_or((n, false)), six, prefer: self.prefer, wait: self.wait, uso: self.uso };
            Ok(Box::new(Conn::new(way, host, port, tls)?) as Box<dyn Stream>)
        })
    }
}

/// Rete per le app della scrivania (`haiku_desk::apps::web::set_net`); `chi` è l'app. Solo il Browser non aspetta.
pub fn desk_connect(chi: &str, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
    let c = KConnector::new(Class::Normal, chi);
    (if chi == haiku_desk::vie::BROWSER { c.svelto() } else { c }).connect(host, port, tls)
}

/// Preferenza di rete dell'app `chi` (Impostazioni › Rete › Rete per app).
pub fn prefer(chi: &str) -> Prefer {
    use haiku_desk::vie::{self, Via};
    match vie::get(chi) {
        // VPN «per tutte le app»: se cade, niente rete (mai fuori di nascosto).
        Via::Tutte if haiku_desk::vpn::tutto() => Prefer::Only(Medium::Tunnel),
        Via::Tutte => Prefer::Any,
        Via::Vpn => Prefer::Only(Medium::Tunnel),
        Via::Cavo => Prefer::Only(Medium::Cable),
        Via::Wifi => Prefer::Only(Medium::Wifi),
        Via::NoModem => Prefer::NoModem,
    }
}

/// Rete unica per Impostazioni › Rete (`haiku_desk::net::set_fusione`).
pub fn desk_fusione() -> alloc::vec::Vec<haiku_desk::net::Via> {
    crate::nic::fusion()
        .into_iter()
        .map(|f| haiku_desk::net::Via {
            nome: f.name.into(),
            tipo: match f.medium {
                Medium::Cable => "cavo",
                Medium::Wifi => "Wi-Fi",
                Medium::Usb => "USB",
                Medium::Cellular => "cellulare",
                Medium::Tunnel => "tunnel",
            },
            sana: f.healthy,
            ritardo_ms: f.rtt_ms,
            velocita: f.rate_bps,
            capacita: f.cap_bps,
            flussi: f.flows,
        })
        .collect()
}

/// Mette sulle schede gli indirizzi scritti a mano (Impostazioni › Rete), o le rimette al DHCP.
pub fn manuali() {
    for k in 0..crate::nic::all().len() {
        crate::nic::with(k, |i| {
            let l = haiku_desk::net::manuale(i.name).map(|m| haiku_net::Lease { ip: m.ip, prefix: m.prefix, router: m.router, dns: m.dns });
            if l != i.link.manual {
                i.link.set_manual(l);
            }
        });
    }
}

/// Le schede, per Impostazioni › Rete (`haiku_desk::net::set_stato`): senza indirizzo è 0.0.0.0.
pub fn desk_stato() -> alloc::vec::Vec<haiku_desk::net::Scheda> {
    let n = crate::nic::all().len();
    (0..n)
        .filter_map(|k| {
            crate::nic::with(k, |i| {
                let mano = !i.link.nic.port.ip_only();
                let l = i.link.lease;
                (mano || l.is_some()).then(|| haiku_desk::net::Scheda { nome: i.name.into(), ip: l.map_or([0; 4], |l| l.ip), router: l.and_then(|l| l.router), dns: l.and_then(|l| l.dns), mano })
            })
            .flatten()
        })
        .collect()
}

/// Client HTTP(S) del kernel (aggiornamenti).
pub fn client() -> Client<KConnector> {
    Client::new(connector())
}

pub fn connector() -> KConnector {
    KConnector::new(Class::Bulk, haiku_desk::vie::AGGIORNAMENTI)
}

/// Prova in QEMU (`test-rete-app.sh`): per ogni scelta di Impostazioni › Rete per app apre 4
/// connessioni come il Browser verso l'host e stampa da quali schede sono uscite davvero.
pub fn vie_test() {
    use haiku_desk::vie::{self, SCELTE};
    for (v, _, nome) in SCELTE {
        vie::set(vie::BROWSER, v);
        let prima: alloc::vec::Vec<u32> = nic::fusion().iter().map(|f| f.flows).collect();
        let r: alloc::vec::Vec<_> = (0..4).map(|_| desk_connect(vie::BROWSER, "10.0.2.2", 8099, false)).collect();
        puts(&format!("[ok] vie {nome}: "));
        for (f, p) in nic::fusion().iter().zip(prima) {
            puts(&format!("{} {} ", f.name, f.flows - p));
        }
        if let Some(Err(e)) = r.iter().find(|x| x.is_err()) {
            puts(&format!("errore {e:?}"));
        }
        puts("\n");
    }
    vie::set(vie::BROWSER, vie::Via::Tutte);
}

/// Prova delle schede USB: `GET /` a `ip:port` dalla scheda `n`. Quanti byte del corpo sono giusti (i % 251).
pub fn fetch_test(n: usize, ip: [u8; 4], port: u16) -> usize {
    nic::with(n, |i| {
        let Ok(h) = i.link.tcp_connect(ip, port, 50_000 + (crate::rng::u64() % 10_000) as u16) else { return 0 };
        let (mut good, mut head, mut b) = (0usize, 0usize, alloc::vec![0u8; 16384]);
        if block::established(&mut i.link, h, &clock, 5000).is_ok() && block::write_all(&mut i.link, h, b"GET / HTTP/1.0\r\n\r\n", &clock, 5000).is_ok() {
            while let Ok(k @ 1..) = block::read(&mut i.link, h, &mut b, &clock, 5000) {
                for &x in &b[..k] {
                    if head < 4 {
                        head = if x == b"\r\n\r\n"[head] { head + 1 } else { (x == b'\r') as usize };
                    } else if x as usize == good % 251 {
                        good += 1;
                    }
                }
            }
        }
        i.link.tcp_remove(h);
        good
    })
    .unwrap_or(0)
}

/// Prova di download: manifest e immagine da `base` (http), firma e digest verificati.
/// La feature `net-test` accetta la chiave di prova; altrimenti serve `HAIKU_RELEASE_PUBKEY`.
pub fn update_test(base: &str) {
    let key = if cfg!(feature = "net-test") { Some(haiku_updfetch::test_key()) } else { haiku_updfetch::release_key() };
    let Some(key) = key else {
        puts("[avviso] aggiornamento: nessuna chiave di rilascio, aggiornamenti disattivati\n");
        return;
    };
    let mut client = Client::new(KConnector { prefer: Prefer::Any, ..connector() });
    let m = format!("{base}/manifest.txt");
    let i = format!("{base}/haiku.img");
    match fetch(&mut client, &m, &i, &key, 0) {
        Ok((man, img)) => {
            puts("[ok] aggiornamento: build ");
            put_dec(man.build);
            puts(", ");
            put_dec(img.len() as u32);
            puts(" byte, firma e SHA-256 verificati\n");
        }
        Err(e) => puts(&format!("[avviso] aggiornamento: {:?}\n", e)),
    }
}

/// Prova: un server con certificato di una CA non fidata deve essere rifiutato.
pub fn tls_reject_test(url: &str) {
    let mut client = Client::new(KConnector { class: Class::Normal, prefer: Prefer::Any, ..connector() });
    let Ok(u) = web::url::Url::parse(url) else { return };
    match client.get(&u) {
        Err(HttpError::Certificate(_)) => puts("[ok] tls: certificato non fidato rifiutato\n"),
        Err(e) => puts(&format!("[avviso] tls: errore inatteso {e:?}\n")),
        Ok(_) => puts("[avviso] tls: certificato non fidato ACCETTATO\n"),
    }
}

/// Prova in QEMU (feature `ipv6-test`, scripts/test-ipv6.sh): indirizzo SLAAC, poi la pagina del
/// server sull'host (`::`, porta 8086) per IPv6 (fec0::2) e per IPv4 (10.0.2.2), poi un nome con
/// A e AAAA (vince IPv6) e uno con un AAAA irraggiungibile (ripiego su IPv4). Il server risponde
/// con l'indirizzo che vede: `::1` se è arrivato per IPv6, `::ffff:127.0.0.1` per IPv4.
pub fn ipv6_test() {
    let end = clock() + 10_000;
    let mut a = None;
    while a.is_none() && clock() < end {
        nic::poll_all();
        a = nic::with_default(|i| i.link.ipv6()).flatten();
    }
    let Some((ip, gw)) = a else { return puts("[avviso] ipv6: nessun indirizzo SLAAC\n") };
    puts(&format!("[ok] ipv6: slaac {} via {}\n", Ipv6Addr::from(ip), Ipv6Addr::from(gw)));
    nic::with_default(|i| i.link.set_dns(&[[10, 0, 2, 2]]));
    let mut c = client();
    for u in ["http://[fec0::2]:8086/", "http://10.0.2.2:8086/", "http://doppio.haiku.test:8086/", "http://rotto6.haiku.test:8086/"] {
        let t = clock();
        let Ok(url) = web::url::Url::parse(u) else { continue };
        match c.get(&url) {
            Ok(r) => {
                let b = String::from_utf8_lossy(&r.body);
                puts(&format!("[ok] ipv6-test: {u} -> {} in {} ms: {}\n", r.status, clock() - t, b.trim()));
            }
            Err(e) => puts(&format!("[avviso] ipv6-test: {u} -> {e:?}\n")),
        }
    }
    puts("[ok] ipv6-test: fine\n");
}

/// Prova di qualità del DNS (test-dns-qualita.sh): tempi e comportamento su nomi diversi.
pub fn dns_bench() {
    for name in ["a.haiku.test", "a.haiku.test", "nx.haiku.test", "nx.haiku.test", "cn.haiku.test", "slow.haiku.test", "dead.haiku.test", "spoof.haiku.test"] {
        let t = clock();
        let r = resolve_info(name);
        let ms = clock() - t;
        puts(&format!("[dns-bench] {name} -> {:?} in {ms} ms\n", r.map(|x| (x.0, x.1))));
    }
    let t = clock();
    let r6 = resolve6("a.haiku.test");
    puts(&format!("[dns-bench] aaaa a.haiku.test -> {r6:?} in {} ms\n", clock() - t));
    puts("[dns-bench] fine\n");
}
