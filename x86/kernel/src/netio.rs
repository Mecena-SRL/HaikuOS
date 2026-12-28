//! Rete del kernel: client HTTP e HTTPS (`tlsio`) sopra i socket TCP di `haiku-net` (smoltcp),
//! nomi risolti con il DNS cifrato (DNS su TLS) o, in ripiego, con quello della rete; download degli aggiornamenti (crate `haiku-updfetch`).
//! IPv6: con un indirizzo SLAAC si chiede anche l'AAAA e si prova prima IPv6, poi IPv4 (Happy Eyeballs in piccolo).
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use core::net::{IpAddr, Ipv6Addr};
use haiku_net::dnsmsg::{A, AAAA};
use haiku_net::{block, Handle, NetError, TcpState};
use haiku_updfetch::fetch;
use web::http::{Client, Connector, HttpError, Stream};

use crate::console::{put_dec, puts};
use crate::nic;
use haiku_router::fuse::{Class, Medium, Prefer};

const TIMEOUT_MS: i64 = 15_000;

fn err(e: NetError) -> HttpError {
    HttpError::Transport(format!("{:?}", e))
}

fn clock() -> i64 {
    nic::now_ms()
}

fn no_net() -> HttpError {
    HttpError::Transport(String::from("rete non attiva"))
}

/// Un socket TCP come flusso per `web::http::Client`. Resta sulla scheda dove è nato:
/// se cambia la rete predefinita, le connessioni aperte non si spostano.
struct KStream(usize, Handle);

/// Sul socket c'è qualcosa da leggere: byte, o la fine.
pub fn readable(n: usize, h: Handle) -> bool {
    nic::with(n, |i| {
        i.link.poll(clock());
        let s = i.link.tcp(h);
        s.can_recv() || !s.may_recv()
    })
    .unwrap_or(true)
}

impl Stream for KStream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        let (n, h) = (self.0, self.1);
        crate::ar9271::settle(n);
        nic::with(n, |i| block::write_all(&mut i.link, h, data, &clock, TIMEOUT_MS)).ok_or_else(no_net)?.map_err(err)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let (n, h) = (self.0, self.1);
        crate::ar9271::settle(n);
        nic::with(n, |i| block::read(&mut i.link, h, buf, &clock, TIMEOUT_MS)).ok_or_else(no_net)?.map_err(err)
    }
    fn ready(&mut self) -> bool {
        readable(self.0, self.1)
    }
}

impl Drop for KStream {
    fn drop(&mut self) {
        let (n, h) = (self.0, self.1);
        nic::with(n, |i| i.link.tcp_remove(h));
        nic::flow_close(n);
    }
}

/// Porta locale dell'ultima connessione del browser della scrivania.
static mut DESK_PORT: u16 = 40000;

/// Rete per il browser della scrivania (`haiku_desk::apps::web::set_net`): stesse regole di
/// `KConnector`, porte locali 40000..48999 per non incrociare gli aggiornamenti; `chi` è l'app.
pub fn desk_connect(chi: &str, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
    // SAFETY: un solo core, chiamata solo dal ciclo della scrivania.
    let p = unsafe {
        DESK_PORT = if DESK_PORT >= 48999 { 40000 } else { DESK_PORT + 1 };
        DESK_PORT
    };
    KConnector { next_port: p - 1, class: Class::Normal, prefer: prefer(chi), plain: false }.connect(host, port, tls)
}

/// Come `desk_connect`, ma il socket nudo (scheda, maniglia): per chi poi sceglie se e quando cifrare (`flussi`).
pub fn desk_socket(chi: &str, host: &str, port: u16) -> Result<(usize, Handle), HttpError> {
    // SAFETY: un solo core, chiamata solo dal ciclo della scrivania.
    let p = unsafe {
        DESK_PORT = if DESK_PORT >= 48999 { 40000 } else { DESK_PORT + 1 };
        DESK_PORT
    };
    let mut k = KConnector { next_port: p - 1, class: Class::Normal, prefer: prefer(chi), plain: false };
    let s = nic::con(k.prefer, || k.socket(host, port))?;
    nic::flow_open(s.0);
    Ok(s)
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

/// Apre connessioni TCP verso un nome, un IPv4 o un IPv6 (senza parentesi). Porte del client a rotazione.
struct KConnector {
    next_port: u16,
    /// Classe delle connessioni: decide su quale scheda della rete unica escono.
    class: Class,
    /// Preferenza dell'app.
    prefer: Prefer,
    /// Solo HTTP/1.1: chi scarica file enormi legge la risposta da sé, un po' alla volta.
    plain: bool,
}

/// Vantaggio di IPv6 prima di provare anche IPv4 (RFC 8305 consiglia 250 ms).
const HEAD_START_MS: i64 = 300;

impl Connector for KConnector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        nic::con(self.prefer, || self.apri(host, port, tls))
    }
}

impl KConnector {
    fn apri(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let (n, h) = self.socket(host, port)?;
        let s: Box<dyn Stream> = match tls {
            true if self.plain => crate::tlsio::wrap_plain(host, n, h)?,
            true => crate::tlsio::wrap(host, n, h)?,
            false => Box::new(KStream(n, h)),
        };
        nic::flow_open(n);
        Ok(s)
    }

    /// Il socket TCP verso `host`, con la scelta della rete.
    fn socket(&mut self, host: &str, port: u16) -> Result<(usize, Handle), HttpError> {
        let n = nic::uplink_for(self.class).ok_or_else(|| match self.prefer {
            Prefer::Only(Medium::Cable) => HttpError::Transport(String::from("cavo non collegato, e questa app usa solo il cavo (Impostazioni › Rete)")),
            Prefer::Only(Medium::Tunnel) => HttpError::Transport(String::from("VPN non collegata, e questa app usa solo la VPN (Impostazioni › Rete)")),
            Prefer::Only(_) => HttpError::Transport(String::from("Wi-Fi non collegato, e questa app usa solo il Wi-Fi (Impostazioni › Rete)")),
            _ => no_net(),
        })?;
        crate::ar9271::settle(n);
        let lit6 = host.parse::<Ipv6Addr>().ok().map(|a| a.octets());
        let v4 = if lit6.is_some() { None } else { resolve(host) };
        if self.prefer == Prefer::Only(Medium::Tunnel) && v4.is_some_and(|a| !crate::vpn::porta(a)) {
            return Err(HttpError::Transport(format!("{host} non è nelle reti della VPN, e questa app usa solo quella (Impostazioni › Rete)")));
        }
        // Una rete precisa della VPN (casa, ufficio): passa dal tunnel, che è solo IPv4.
        let n = v4.and_then(|a| crate::vpn::via(self.prefer, a)).unwrap_or(n);
        // AAAA solo se questa rete ha IPv6: senza, tutto come prima.
        let has6 = nic::with(n, |i| i.link.ipv6().is_some()).unwrap_or(false);
        let v6 = lit6.or_else(|| if has6 { resolve6(host) } else { None });
        if v4.is_none() && v6.is_none() {
            return Err(HttpError::Transport(format!("nome non risolto: {host}")));
        }
        self.next_port = if self.next_port >= 65000 { 49152 } else { self.next_port + 1 };
        let local = self.next_port;
        let h = nic::with(n, |i| race(&mut i.link, v6, v4, port, local)).ok_or_else(no_net)?.map_err(err)?;
        Ok((n, h))
    }
}

/// Due tentativi sulla stessa porta locale (i capi remoti sono diversi): IPv6 subito, IPv4 dopo
/// `HEAD_START_MS` o appena IPv6 fallisce. Vince il primo connesso, l'altro si chiude.
fn race(l: &mut haiku_net::Link<nic::PortNic>, v6: Option<[u8; 16]>, v4: Option<[u8; 4]>, port: u16, local: u16) -> Result<Handle, NetError> {
    let t0 = clock();
    let mut e = NetError::Closed;
    let go = |l: &mut haiku_net::Link<nic::PortNic>, ip: Option<IpAddr>, e: &mut NetError| l.tcp_connect_ip(ip?, port, local).map_err(|x| *e = x).ok();
    let mut c = [go(l, v6.map(IpAddr::from), &mut e), None];
    let mut v4 = v4;
    loop {
        let now = clock();
        if c[0].is_none() || now - t0 >= HEAD_START_MS {
            if let Some(a) = v4.take() {
                c[1] = go(l, Some(IpAddr::from(a)), &mut e);
            }
        }
        if c == [None, None] && v4.is_none() {
            return Err(e);
        }
        if now - t0 > TIMEOUT_MS {
            c.iter().flatten().for_each(|&h| l.tcp_remove(h));
            return Err(NetError::Timeout);
        }
        l.poll(clock());
        for k in 0..2 {
            let Some(h) = c[k] else { continue };
            match l.tcp(h).state() {
                TcpState::Established => {
                    if let Some(o) = c[1 - k] {
                        l.tcp_remove(o);
                    }
                    return Ok(h);
                }
                TcpState::Closed | TcpState::TimeWait => {
                    l.tcp_remove(h);
                    c[k] = None;
                }
                _ => {}
            }
        }
    }
}

/// Client HTTP(S) del kernel (aggiornamenti).
pub fn client() -> Client<impl Connector> {
    Client::new(connector())
}

pub fn connector() -> impl Connector {
    KConnector { next_port: 50152, class: Class::Bulk, prefer: prefer(haiku_desk::vie::AGGIORNAMENTI), plain: false }
}

/// Per i download enormi dell'app `chi`, sempre in secondo piano.
pub fn files(chi: &str) -> impl Connector {
    // SAFETY: un solo core, chiamata solo dal ciclo della scrivania.
    let p = unsafe {
        DESK_PORT = if DESK_PORT >= 48990 { 40000 } else { DESK_PORT + 8 };
        DESK_PORT - 8
    };
    KConnector { next_port: p, class: Class::Bulk, prefer: prefer(chi), plain: true }
}

/// Nomi già risolti, tutte e due le famiglie: (nome, AAAA?, indirizzo, scadenza in ms). Con il
/// DNS cifrato vale il TTL della risposta (tra 1 minuto e 1 ora); in chiaro smoltcp non lo
/// espone: 5 minuti fissi. Per AAAA si ricorda anche l'assenza (`None`): i siti solo IPv4 non
/// costano una domanda a ogni connessione.
/// L'ultimo dice se la risposta è del DNS della VPN: i suoi nomi non valgono fuori, né quelli di fuori dentro.
type Dns = (String, bool, Option<IpAddr>, i64, bool);
static mut DNS_CACHE: alloc::vec::Vec<Dns> = alloc::vec::Vec::new();
const DNS_TTL_MS: i64 = 300_000;
/// Un nome che non esiste si ricorda un minuto: un refuso o una pagina rotta non rifanno la domanda a ogni clic.
const NEG_TTL_MS: i64 = 60_000;

fn cache() -> &'static mut alloc::vec::Vec<Dns> {
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    let c = unsafe { &mut *core::ptr::addr_of_mut!(DNS_CACHE) };
    let now = clock();
    c.retain(|e| e.3 > now);
    c
}

fn cache_get(host: &str, v6: bool) -> Option<Option<IpAddr>> {
    let vpn = crate::vpn::dns().is_some();
    cache().iter().find(|e| e.1 == v6 && e.4 == vpn && e.0.eq_ignore_ascii_case(host)).map(|e| e.2)
}

fn cache_put(host: &str, v6: bool, ip: Option<IpAddr>, ttl_ms: i64) {
    let c = cache();
    if c.len() >= 64 {
        c.remove(0);
    }
    c.push((String::from(host), v6, ip, clock() + ttl_ms, crate::vpn::dns().is_some()));
}

/// Strada che ha funzionato per l'ultimo A: le domande AAAA la seguono senza ripetere l'escalation.
static mut LAST_PATH: DnsPath = DnsPath::Tls;

/// Server DNS cifrati: IPv4 e nome atteso nel certificato. Quad9 (fondazione svizzera, niente log
/// degli indirizzi) per primo, poi Cloudflare. In prova: il server sull'host.
/// Escalation (scelta di Ivan): 1) DNS su TLS, porta 853 (RFC 7858); 2) se la rete la blocca,
/// DNS su HTTPS, porta 443 (RFC 8484); 3) solo se anche questo fallisce, il DNS della rete in
/// chiaro, con un avviso. Nessun mascheramento del traffico.
#[cfg(not(any(feature = "dns-test", feature = "ipv6-test")))]
const DOT_SERVERS: &[([u8; 4], &str)] = &[([9, 9, 9, 9], "dns.quad9.net"), ([1, 1, 1, 1], "cloudflare-dns.com")];
#[cfg(any(feature = "dns-test", feature = "ipv6-test"))]
const DOT_SERVERS: &[([u8; 4], &str)] = &[([10, 0, 2, 2], "dns.haiku.test")];
/// Falso: se nessun server cifrato risponde si ripiega sul DNS della rete, con un avviso.
const DOT_STRICT: bool = false;

/// Come è stato risolto un nome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DnsPath {
    /// Letterale o già in cache.
    Known,
    Tls,
    Https,
    Plain,
}
const DOT_CONNECT_MS: i64 = 3000;
static mut DOT_PORT: u16 = 39000;
static mut PLAIN_WARNED: bool = false;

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

/// Da nome (o IPv4 letterale) a indirizzo: prima la cache, poi il DNS cifrato, poi (se ammesso)
/// il DNS della rete in uscita.
pub fn resolve(host: &str) -> Option<[u8; 4]> {
    resolve_info(host).map(|r| r.0)
}

/// Come `resolve`, più la strada seguita.
pub fn resolve_info(host: &str) -> Option<([u8; 4], DnsPath)> {
    if let Some(ip) = parse_ip(host) {
        return Some((ip, DnsPath::Known));
    }
    if let Some(Some(IpAddr::V4(a))) = cache_get(host, false) {
        return Some((a.octets(), DnsPath::Known));
    }
    if let Some(None) = cache_get(host, false) {
        return None; // nome inesistente, ricordato
    }
    // Chi esce solo dalla VPN chiede i nomi al DNS del suo file: la domanda viaggia nel tunnel, e se lui
    // non risponde non la si ripete ad altri.
    if let Some(n) = crate::vpn::dns() {
        let ip = nic::with(n, |i| block::resolve(&mut i.link, host, &clock, 5000))?.ok()?;
        cache_put(host, false, Some(IpAddr::from(ip)), DNS_TTL_MS);
        return Some((ip, DnsPath::Plain));
    }
    // Un DNS scritto a mano si usa com'è, in chiaro, e solo lui.
    if let Some(n) = nic::uplink().filter(|&n| nic::with(n, |i| i.link.manual.is_some_and(|l| l.dns.is_some())) == Some(true)) {
        let ip = nic::with(n, |i| block::resolve(&mut i.link, host, &clock, 5000))?.ok()?;
        cache_put(host, false, Some(IpAddr::from(ip)), DNS_TTL_MS);
        return Some((ip, DnsPath::Plain));
    }
    let a = |(m, id): (alloc::vec::Vec<u8>, u16)| haiku_net::dnsmsg::answer_a_opt(&m, id);
    // Un server che risponde «non esiste» chiude la ricerca: niente altri server, niente chiaro.
    let enc = DOT_SERVERS
        .iter()
        .find_map(|&(ip, name)| dot_query(ip, name, host, A).and_then(a).map(|r| (r, DnsPath::Tls)))
        .or_else(|| DOT_SERVERS.iter().find_map(|&(ip, name)| doh_query(ip, name, host, A).and_then(a).map(|r| (r, DnsPath::Https))));
    let enc = match enc {
        Some((Some(r), path)) => Some((r, path)),
        Some((None, path)) => {
            // SAFETY: come sopra.
            unsafe { *core::ptr::addr_of_mut!(LAST_PATH) = path };
            cache_put(host, false, None, NEG_TTL_MS);
            return None;
        }
        None => None,
    };
    let (ip, ttl_ms, path) = match enc {
        Some(((ip, ttl), path)) => (ip, (ttl.clamp(60, 3600) as i64) * 1000, path),
        None if DOT_STRICT => return None,
        None => {
            // SAFETY: come sopra.
            if !unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(PLAIN_WARNED), true) } {
                puts("[avviso] dns: i server cifrati non rispondono su questa rete, nomi risolti in chiaro\n");
            }
            let n = nic::uplink_for(Class::Interactive)?;
            (nic::with(n, |i| block::resolve(&mut i.link, host, &clock, 5000))?.ok()?, DNS_TTL_MS, DnsPath::Plain)
        }
    };
    if path != DnsPath::Plain {
        // SAFETY: come sopra. Torna a funzionare: un nuovo ripiego verrà segnalato di nuovo.
        unsafe { *core::ptr::addr_of_mut!(PLAIN_WARNED) = false };
    }
    // SAFETY: come sopra.
    unsafe { *core::ptr::addr_of_mut!(LAST_PATH) = path };
    cache_put(host, false, Some(IpAddr::from(ip)), ttl_ms);
    Some((ip, path))
}

/// Indirizzo IPv6 di un nome (o letterale senza parentesi), per la strada dell'ultimo A. `None`
/// anche se il nome non ha AAAA (ricordato) o se il server non risponde (non ricordato).
pub fn resolve6(host: &str) -> Option<[u8; 16]> {
    if let Ok(a) = host.parse::<Ipv6Addr>() {
        return Some(a.octets());
    }
    if parse_ip(host).is_some() {
        return None;
    }
    if let Some(e) = cache_get(host, true) {
        return e.and_then(|a| if let IpAddr::V6(a) = a { Some(a.octets()) } else { None });
    }
    let q = |(m, id): (alloc::vec::Vec<u8>, u16)| haiku_net::dnsmsg::answer_aaaa(&m, id);
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    let r = match unsafe { LAST_PATH } {
        DnsPath::Tls | DnsPath::Known => DOT_SERVERS.iter().find_map(|&(ip, name)| dot_query(ip, name, host, AAAA).and_then(q)),
        DnsPath::Https => DOT_SERVERS.iter().find_map(|&(ip, name)| doh_query(ip, name, host, AAAA).and_then(q)),
        DnsPath::Plain => {
            let n = nic::uplink_for(Class::Interactive)?;
            let r = nic::with(n, |i| block::resolve_as(&mut i.link, host, true, &clock, 5000))?;
            // smoltcp non distingue "nessun AAAA" da "scaduto": si ricorda comunque, 5 minuti.
            Some(match r {
                Ok(IpAddr::V6(a)) => Some((a.octets(), (DNS_TTL_MS / 1000) as u32)),
                _ => None,
            })
        }
    }?;
    let ttl = r.map_or(300, |x| x.1.clamp(60, 3600)) as i64 * 1000;
    cache_put(host, true, r.map(|x| IpAddr::from(x.0)), ttl);
    r.map(|x| x.0)
}

/// Porta locale per le connessioni del DNS cifrato: 39000..39999.
fn dns_port() -> u16 {
    // SAFETY: un solo core, ciclo principale.
    unsafe {
        DOT_PORT = if DOT_PORT >= 39999 { 39000 } else { DOT_PORT + 1 };
        DOT_PORT
    }
}

/// TCP verso `ip:port` con attesa breve, poi TLS verificato per `name`.
fn dns_tls(ip: [u8; 4], port: u16, name: &str) -> Option<Box<dyn Stream>> {
    let local = dns_port();
    let n = nic::uplink_for(Class::Interactive)?;
    let h = nic::with(n, |i| -> Result<Handle, NetError> {
        let h = i.link.tcp_connect(ip, port, local)?;
        if let Err(e) = block::established(&mut i.link, h, &clock, DOT_CONNECT_MS) {
            i.link.tcp_remove(h);
            return Err(e);
        }
        Ok(h)
    })?
    .ok()?;
    let t = if port == 443 { crate::tlsio::wrap_doh(name, n, h).ok()? } else { crate::tlsio::wrap_dot(name, n, h).ok()? };
    nic::flow_open(n);
    Some(t)
}

/// Connessioni del DNS su HTTPS: sempre verso il server scelto, mai altrove (niente redirect).
struct DohConnector {
    ip: [u8; 4],
    name: &'static str,
}

impl Connector for DohConnector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        if !tls || port != 443 || !host.eq_ignore_ascii_case(self.name) {
            return Err(HttpError::Transport(String::from("dns su https: destinazione inattesa")));
        }
        dns_tls(self.ip, 443, self.name).ok_or_else(|| HttpError::Transport(String::from("dns su https non raggiungibile")))
    }
}

/// Una domanda di tipo `t` con DNS su HTTPS (POST, `application/dns-message`, identificativo 0
/// come chiede RFC 8484). Intestazioni minime: niente User-Agent che riveli il sistema.
/// Ritorna la risposta grezza e l'identificativo.
fn doh_query(ip: [u8; 4], name: &'static str, host: &str, t: u16) -> Option<(alloc::vec::Vec<u8>, u16)> {
    let mut q = [0u8; 512];
    let len = haiku_net::dnsmsg::query_as(0, host, t, &mut q)?;
    let url = web::url::Url::parse(&format!("https://{name}/dns-query")).ok()?;
    let mut req = web::http::Request::get(url);
    req.method = String::from("POST");
    req.body = q[..len].to_vec();
    req.headers.set("Content-Type", "application/dns-message");
    req.headers.set("Accept", "application/dns-message");
    req.headers.set("Accept-Encoding", "identity");
    req.headers.set("User-Agent", "");
    req.headers.set("Connection", "close");
    let mut c = Client::new(DohConnector { ip, name });
    c.max_redirects = 0;
    let r = c.send(req).ok()?;
    if r.status != 200 {
        return None;
    }
    Some((r.body, 0))
}

/// Una domanda di tipo `t` al server DNS su TLS `ip` (certificato per `name`): risposta grezza e
/// identificativo. `None` se non risponde o se il certificato non torna.
fn dot_query(ip: [u8; 4], name: &str, host: &str, t: u16) -> Option<(alloc::vec::Vec<u8>, u16)> {
    let id = crate::rng::u64() as u16;
    let mut q = [0u8; 514];
    let len = haiku_net::dnsmsg::query_as(id, host, t, &mut q[2..])?;
    q[..2].copy_from_slice(&(len as u16).to_be_bytes());
    let mut s = dns_tls(ip, haiku_net::dnsmsg::DOT_PORT, name)?;
    s.write_all(&q[..2 + len]).ok()?;
    let mut l = [0u8; 2];
    read_exact(&mut *s, &mut l)?;
    let mut r = alloc::vec![0u8; u16::from_be_bytes(l) as usize];
    read_exact(&mut *s, &mut r)?;
    Some((r, id))
}

fn read_exact(s: &mut dyn Stream, mut buf: &mut [u8]) -> Option<()> {
    while !buf.is_empty() {
        let n = s.read(buf).ok()?;
        if n == 0 {
            return None;
        }
        buf = &mut buf[n..];
    }
    Some(())
}

fn parse_ip(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = s.split('.');
    for b in out.iter_mut() {
        *b = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Prova di download: manifest e immagine da `base` (http), firma e digest verificati.
/// La feature `net-test` accetta la chiave di prova; altrimenti serve `HAIKU_RELEASE_PUBKEY`.
pub fn update_test(base: &str) {
    let key = if cfg!(feature = "net-test") { Some(haiku_updfetch::test_key()) } else { haiku_updfetch::release_key() };
    let Some(key) = key else {
        puts("[avviso] aggiornamento: nessuna chiave di rilascio, aggiornamenti disattivati\n");
        return;
    };
    let mut client = Client::new(KConnector { next_port: 49152, class: Class::Bulk, prefer: Prefer::Any, plain: false });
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
    let mut client = Client::new(KConnector { next_port: 60000, class: Class::Normal, prefer: Prefer::Any, plain: false });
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
