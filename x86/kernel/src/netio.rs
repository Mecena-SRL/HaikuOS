//! Rete del kernel: client HTTP e HTTPS (`tlsio`) sopra i socket TCP di `haiku-net` (smoltcp),
//! nomi risolti con il DNS cifrato (DNS su TLS) o, in ripiego, con quello della rete; download degli aggiornamenti (crate `haiku-updfetch`).
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use haiku_net::{block, Handle, NetError};
use haiku_updfetch::fetch;
use web::http::{Client, Connector, HttpError, Stream};

use crate::console::{put_dec, puts};
use crate::nic;
use haiku_router::fuse::Class;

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

impl Stream for KStream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        let (n, h) = (self.0, self.1);
        nic::with(n, |i| block::write_all(&mut i.link, h, data, &clock, TIMEOUT_MS)).ok_or_else(no_net)?.map_err(err)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let (n, h) = (self.0, self.1);
        nic::with(n, |i| block::read(&mut i.link, h, buf, &clock, TIMEOUT_MS)).ok_or_else(no_net)?.map_err(err)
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
/// `KConnector`, porte locali 40000..48999 per non incrociare gli aggiornamenti.
pub fn desk_connect(host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
    // SAFETY: un solo core, chiamata solo dal ciclo della scrivania.
    let p = unsafe {
        DESK_PORT = if DESK_PORT >= 48999 { 40000 } else { DESK_PORT + 1 };
        DESK_PORT
    };
    KConnector { next_port: p - 1, class: Class::Normal }.connect(host, port, tls)
}

/// Rete unica per Impostazioni › Rete (`haiku_desk::net::set_fusione`).
pub fn desk_fusione() -> alloc::vec::Vec<haiku_desk::net::Via> {
    use haiku_router::fuse::Medium;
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

/// Schede con un indirizzo, per Impostazioni › Rete (`haiku_desk::net::set_stato`).
pub fn desk_stato() -> alloc::vec::Vec<haiku_desk::net::Scheda> {
    let n = crate::nic::all().len();
    (0..n)
        .filter_map(|k| {
            crate::nic::with(k, |i| {
                i.link.lease.map(|l| haiku_desk::net::Scheda { nome: i.name.into(), ip: l.ip, router: l.router, dns: l.dns })
            })
            .flatten()
        })
        .collect()
}

/// Apre connessioni TCP verso un nome o un IPv4. Porte del client a rotazione.
struct KConnector {
    next_port: u16,
    /// Classe delle connessioni: decide su quale scheda della rete unica escono.
    class: Class,
}

impl Connector for KConnector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let ip = resolve(host).ok_or_else(|| HttpError::Transport(format!("nome non risolto: {host}")))?;
        self.next_port = if self.next_port >= 65000 { 49152 } else { self.next_port + 1 };
        let local = self.next_port;
        let n = nic::uplink_for(self.class).ok_or_else(no_net)?;
        let h = nic::with(n, |i| -> Result<Handle, NetError> {
            let h = i.link.tcp_connect(ip, port, local)?;
            if let Err(e) = block::established(&mut i.link, h, &clock, TIMEOUT_MS) {
                i.link.tcp_remove(h);
                return Err(e);
            }
            Ok(h)
        })
        .ok_or_else(no_net)?
        .map_err(err)?;
        if tls {
            let t = crate::tlsio::wrap(host, n, h)?;
            nic::flow_open(n);
            return Ok(t);
        }
        nic::flow_open(n);
        Ok(Box::new(KStream(n, h)))
    }
}

/// Client HTTP(S) del kernel (aggiornamenti).
pub fn client() -> Client<impl Connector> {
    Client::new(connector())
}

pub fn connector() -> impl Connector {
    KConnector { next_port: 50152, class: Class::Bulk }
}

/// Nomi già risolti: (nome, IPv4, scadenza in ms). Con il DNS cifrato vale il TTL della
/// risposta (tra 1 minuto e 1 ora); in chiaro smoltcp non lo espone: 5 minuti fissi.
static mut DNS_CACHE: alloc::vec::Vec<(String, [u8; 4], i64)> = alloc::vec::Vec::new();
const DNS_TTL_MS: i64 = 300_000;

/// Server DNS cifrati: IPv4 e nome atteso nel certificato. Quad9 (fondazione svizzera, niente log
/// degli indirizzi) per primo, poi Cloudflare. In prova: il server sull'host.
/// Escalation (scelta di Ivan): 1) DNS su TLS, porta 853 (RFC 7858); 2) se la rete la blocca,
/// DNS su HTTPS, porta 443 (RFC 8484); 3) solo se anche questo fallisce, il DNS della rete in
/// chiaro, con un avviso. Nessun mascheramento del traffico.
#[cfg(not(feature = "dns-test"))]
const DOT_SERVERS: &[([u8; 4], &str)] = &[([9, 9, 9, 9], "dns.quad9.net"), ([1, 1, 1, 1], "cloudflare-dns.com")];
#[cfg(feature = "dns-test")]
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
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    let cache = unsafe { &mut *core::ptr::addr_of_mut!(DNS_CACHE) };
    let now = clock();
    cache.retain(|e| e.2 > now);
    if let Some(e) = cache.iter().find(|e| e.0.eq_ignore_ascii_case(host)) {
        return Some((e.1, DnsPath::Known));
    }
    let enc = DOT_SERVERS
        .iter()
        .find_map(|&(ip, name)| dot_query(ip, name, host).map(|r| (r, DnsPath::Tls)))
        .or_else(|| DOT_SERVERS.iter().find_map(|&(ip, name)| doh_query(ip, name, host).map(|r| (r, DnsPath::Https))));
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
    if cache.len() >= 64 {
        cache.remove(0);
    }
    cache.push((String::from(host), ip, now + ttl_ms));
    Some((ip, path))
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
    let t = crate::tlsio::wrap(name, n, h).ok()?;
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

/// Una domanda A con DNS su HTTPS (POST, `application/dns-message`, identificativo 0 come
/// chiede RFC 8484). Intestazioni minime: niente User-Agent che riveli il sistema.
fn doh_query(ip: [u8; 4], name: &'static str, host: &str) -> Option<([u8; 4], u32)> {
    let mut q = [0u8; 512];
    let len = haiku_net::dnsmsg::query(0, host, &mut q)?;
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
    haiku_net::dnsmsg::answer_a(&r.body, 0)
}

/// Una domanda A al server DNS su TLS `ip` (certificato per `name`). `None` se non risponde,
/// se il certificato non torna o se il nome non esiste.
fn dot_query(ip: [u8; 4], name: &str, host: &str) -> Option<([u8; 4], u32)> {
    let id = crate::rng::u64() as u16;
    let mut q = [0u8; 514];
    let len = haiku_net::dnsmsg::query(id, host, &mut q[2..])?;
    q[..2].copy_from_slice(&(len as u16).to_be_bytes());
    let mut s = dns_tls(ip, haiku_net::dnsmsg::DOT_PORT, name)?;
    s.write_all(&q[..2 + len]).ok()?;
    let mut l = [0u8; 2];
    read_exact(&mut *s, &mut l)?;
    let mut r = alloc::vec![0u8; u16::from_be_bytes(l) as usize];
    read_exact(&mut *s, &mut r)?;
    haiku_net::dnsmsg::answer_a(&r, id)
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
    let mut client = Client::new(KConnector { next_port: 49152, class: Class::Bulk });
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
    let mut client = Client::new(KConnector { next_port: 60000, class: Class::Normal });
    let Ok(u) = web::url::Url::parse(url) else { return };
    match client.get(&u) {
        Err(HttpError::Certificate(_)) => puts("[ok] tls: certificato non fidato rifiutato\n"),
        Err(e) => puts(&format!("[avviso] tls: errore inatteso {e:?}\n")),
        Ok(_) => puts("[avviso] tls: certificato non fidato ACCETTATO\n"),
    }
}
