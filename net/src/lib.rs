//! Rete di HaikuOS: smoltcp (0BSD, no_std) avvolto in una API nostra.
//! Un [`Link`] per scheda: DHCP, indirizzi, rotte, socket TCP. Sans-io: il tempo arriva dal
//! chiamante (millisecondi), i frame dal trait [`Nic`]. Lo stesso codice gira nel kernel e
//! nei test sull'host. IPv6: indirizzo link-local e SLAAC (RFC 4862) sulle schede Ethernet.
#![no_std]

extern crate alloc;

use alloc::vec;
use smoltcp::iface::{Config, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::{self, Device, DeviceCapabilities, Medium};
use smoltcp::socket::{dhcpv4, dns, icmp, tcp, udp};
use smoltcp::wire::DnsQueryType;
use smoltcp::time::{Duration, Instant};
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address, Ipv4Cidr, Ipv6Address, Ipv6Cidr};

pub use core::net::IpAddr;

pub mod dnsmsg;

pub use smoltcp::iface::SocketHandle as Handle;
pub use smoltcp::socket::dns::QueryHandle;
pub use smoltcp::socket::tcp::State as TcpState;

/// Frame Ethernet massimo (MTU 1500 + intestazione).
pub const MTU: usize = 1514;
/// Buffer di un socket TCP, per verso. 64 KB: finestra piena su LAN e VM.
pub const TCP_BUF: usize = 64 * 1024;

/// MTU dentro un tunnel WireGuard (1500 - 80 di incapsulamento).
pub const TUN_MTU: usize = 1420;

/// Una scheda di rete: invio e ricezione di frame, senza bloccare.
/// `ip_only`: niente Ethernet, pacchetti IP nudi (tunnel VPN).
pub trait Nic {
    fn mac(&self) -> [u8; 6];
    fn tx(&mut self, frame: &[u8]) -> bool;
    fn rx(&mut self, out: &mut [u8; MTU]) -> Option<usize>;
    fn ip_only(&self) -> bool {
        false
    }
}

impl<T: Nic + ?Sized> Nic for alloc::boxed::Box<T> {
    fn mac(&self) -> [u8; 6] {
        (**self).mac()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        (**self).tx(frame)
    }
    fn rx(&mut self, out: &mut [u8; MTU]) -> Option<usize> {
        (**self).rx(out)
    }
    fn ip_only(&self) -> bool {
        (**self).ip_only()
    }
}

struct Dev<'n, N: Nic + ?Sized> {
    nic: &'n mut N,
    rx: [u8; MTU],
}

struct Rx<'a>(&'a [u8]);
struct Tx<'a, N: Nic + ?Sized>(&'a mut N);

impl phy::RxToken for Rx<'_> {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(self.0)
    }
}

impl<N: Nic + ?Sized> phy::TxToken for Tx<'_, N> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut b = [0u8; MTU];
        let n = len.min(MTU);
        let r = f(&mut b[..n]);
        self.0.tx(&b[..n]);
        r
    }
}

impl<N: Nic + ?Sized> Device for Dev<'_, N> {
    type RxToken<'a> = Rx<'a> where Self: 'a;
    type TxToken<'a> = Tx<'a, N> where Self: 'a;

    fn receive(&mut self, _: Instant) -> Option<(Rx<'_>, Tx<'_, N>)> {
        let n = self.nic.rx(&mut self.rx)?;
        Some((Rx(&self.rx[..n]), Tx(&mut *self.nic)))
    }
    fn transmit(&mut self, _: Instant) -> Option<Tx<'_, N>> {
        Some(Tx(&mut *self.nic))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        if self.nic.ip_only() {
            c.medium = Medium::Ip;
            c.max_transmission_unit = TUN_MTU;
        } else {
            c.medium = Medium::Ethernet;
            c.max_transmission_unit = MTU;
        }
        c
    }
}

/// Indirizzi ottenuti (DHCP o statici).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    pub ip: [u8; 4],
    pub prefix: u8,
    pub router: Option<[u8; 4]>,
    pub dns: Option<[u8; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    /// Connessione rifiutata, chiusa o reimpostata dal peer.
    Closed,
    /// Scaduto il tempo.
    Timeout,
    /// Parametri non validi (porta zero, indirizzo mancante, nessuna rotta).
    Invalid,
}

/// Una scheda con il suo stato IP e i suoi socket.
pub struct Link<N: Nic> {
    pub nic: N,
    iface: Interface,
    sockets: SocketSet<'static>,
    dhcp: Option<SocketHandle>,
    dns: Option<SocketHandle>,
    pub lease: Option<Lease>,
    /// L'indirizzo scritto a mano: finché c'è, il DHCP non conta.
    pub manual: Option<Lease>,
    /// L'ora dell'ultimo giro.
    now: Instant,
}

fn v4(a: [u8; 4]) -> Ipv4Address {
    Ipv4Address::new(a[0], a[1], a[2], a[3])
}

impl<N: Nic> Link<N> {
    /// `seed`: casualità per ISN e porte (RFC 6528/6056); dal generatore del sistema.
    pub fn new(mut nic: N, now_ms: i64, seed: u64) -> Self {
        let hw = if nic.ip_only() { HardwareAddress::Ip } else { HardwareAddress::Ethernet(EthernetAddress(nic.mac())) };
        let mut cfg = Config::new(hw);
        cfg.random_seed = seed;
        // SLAAC: sollecita il router, prende il prefisso dall'annuncio e la rotta predefinita.
        // L'identificativo è l'EUI-64 del MAC: stabile. Serve prima il link-local (fe80::/64).
        let ll = Ipv6Cidr::from_link_prefix(&Ipv6Cidr::new(Ipv6Address::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 64), hw);
        cfg.slaac = ll.is_some();
        let mut iface = Interface::new(cfg, &mut Dev { nic: &mut nic, rx: [0; MTU] }, Instant::from_millis(now_ms));
        if let Some(ll) = ll {
            iface.update_ip_addrs(|a| {
                let _ = a.push(IpCidr::Ipv6(ll));
            });
        }
        Link { nic, iface, sockets: SocketSet::new(vec![]), dhcp: None, dns: None, lease: None, manual: None, now: Instant::from_millis(now_ms) }
    }

    /// Chiede un indirizzo con DHCP (il risultato arriva con `poll`).
    pub fn start_dhcp(&mut self) {
        self.dhcp = Some(self.sockets.add(dhcpv4::Socket::new()));
    }

    /// La scheda se n'è andata, o al suo posto ce n'è un'altra: niente indirizzo, connessioni chiuse (chi
    /// le usa lo vede subito), DHCP da capo col MAC di adesso. I socket restano di chi li ha aperti.
    pub fn restart(&mut self) {
        for (_, s) in self.sockets.iter_mut() {
            if let smoltcp::socket::Socket::Tcp(t) = s {
                if t.state() != tcp::State::Listen {
                    t.abort();
                }
            }
        }
        self.apply(None);
        let hw = HardwareAddress::Ethernet(EthernetAddress(self.nic.mac()));
        self.iface.set_hardware_addr(hw);
        // IPv6: resta solo l'indirizzo locale, del MAC di adesso.
        let ll = Ipv6Cidr::from_link_prefix(&Ipv6Cidr::new(Ipv6Address::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 64), hw);
        self.iface.update_ip_addrs(|a| {
            a.clear();
            if let Some(ll) = ll {
                let _ = a.push(IpCidr::Ipv6(ll));
            }
        });
        if let Some(h) = self.dhcp {
            self.sockets.get_mut::<dhcpv4::Socket>(h).reset();
        }
        if self.manual.is_some() {
            self.apply(self.manual);
        }
    }

    /// Indirizzo statico.
    pub fn set_static(&mut self, l: Lease) {
        self.apply(Some(l));
    }

    /// Indirizzo scritto a mano, che vince sul DHCP; `None` lo richiede da capo.
    pub fn set_manual(&mut self, l: Option<Lease>) {
        self.manual = l;
        self.apply(l);
        if let (None, Some(h)) = (l, self.dhcp) {
            self.sockets.get_mut::<dhcpv4::Socket>(h).reset();
        }
    }

    /// Tunnel di un client VPN: indirizzo, DNS e tutto il traffico della scheda dentro il tunnel.
    /// `None` lo spegne. Il gateway non c'è (`Lease::router` vuoto): la scheda non è una rete in
    /// uscita come le altre.
    pub fn set_tunnel(&mut self, t: Option<([u8; 4], Option<[u8; 4]>)>) {
        self.apply(t.map(|(ip, dns)| Lease { ip, prefix: 32, router: None, dns }));
        if let Some((ip, dns)) = t {
            // Senza Ethernet il gateway della rotta non si usa: conta solo che la rotta ci sia.
            let _ = self.iface.routes_mut().add_default_ipv4_route(v4(ip));
            if dns.is_none() {
                self.set_dns(&[]);
            }
        }
    }

    fn apply(&mut self, l: Option<Lease>) {
        // Solo IPv4: gli indirizzi IPv6 (link-local, SLAAC) restano.
        self.iface.update_ip_addrs(|a| {
            a.retain(|c| !matches!(c, IpCidr::Ipv4(_)));
            if let Some(l) = l {
                let _ = a.push(IpCidr::Ipv4(Ipv4Cidr::new(v4(l.ip), l.prefix)));
            }
        });
        self.iface.routes_mut().remove_default_ipv4_route();
        if let Some(r) = l.and_then(|l| l.router) {
            let _ = self.iface.routes_mut().add_default_ipv4_route(v4(r));
        }
        self.lease = l;
        if let Some(d) = l.and_then(|l| l.dns) {
            self.set_dns(&[d]);
        }
    }

    /// Indirizzo IPv6 utile per uscire (non link-local) e router, se c'è anche la rotta predefinita.
    pub fn ipv6(&mut self) -> Option<([u8; 16], [u8; 16])> {
        let a = self.iface.ip_addrs().iter().find_map(|c| match c {
            IpCidr::Ipv6(c) if !c.address().is_unicast_link_local() && !c.address().is_loopback() => Some(c.address().octets()),
            _ => None,
        })?;
        let mut gw = None;
        self.iface.routes_mut().update(|r| {
            gw = r.iter().find_map(|r| match (r.cidr, r.via_router) {
                (IpCidr::Ipv6(c), IpAddress::Ipv6(v)) if c.prefix_len() == 0 => Some(v.octets()),
                _ => None,
            })
        });
        Some((a, gw?))
    }

    /// Server DNS da usare (di solito quello del DHCP).
    pub fn set_dns(&mut self, servers: &[[u8; 4]]) {
        let list: alloc::vec::Vec<IpAddress> = servers.iter().map(|s| IpAddress::Ipv4(v4(*s))).collect();
        match self.dns {
            Some(h) => self.sockets.get_mut::<dns::Socket>(h).update_servers(&list),
            None => self.dns = Some(self.sockets.add(dns::Socket::new(&list, vec![None, None, None, None]))),
        }
    }

    /// Avvia la risoluzione di un nome (record A).
    pub fn resolve_start(&mut self, name: &str) -> Result<QueryHandle, NetError> {
        self.resolve_start_as(name, false)
    }

    /// Come `resolve_start`; `v6`: record AAAA.
    pub fn resolve_start_as(&mut self, name: &str, v6: bool) -> Result<QueryHandle, NetError> {
        let h = self.dns.ok_or(NetError::Invalid)?;
        let cx = self.iface.context();
        let t = if v6 { DnsQueryType::Aaaa } else { DnsQueryType::A };
        self.sockets.get_mut::<dns::Socket>(h).start_query(cx, name, t).map_err(|_| NetError::Invalid)
    }

    /// Risultato della risoluzione (IPv4): `None` finché è in corso.
    pub fn resolve_poll(&mut self, q: QueryHandle) -> Option<Result<[u8; 4], NetError>> {
        self.resolve_poll_ip(q).map(|r| match r? {
            IpAddr::V4(v) => Ok(v.octets()),
            IpAddr::V6(_) => Err(NetError::Closed),
        })
    }

    /// Risultato della risoluzione, qualunque famiglia.
    pub fn resolve_poll_ip(&mut self, q: QueryHandle) -> Option<Result<IpAddr, NetError>> {
        let h = self.dns?;
        match self.sockets.get_mut::<dns::Socket>(h).get_query_result(q) {
            Err(dns::GetQueryResultError::Pending) => None,
            Err(dns::GetQueryResultError::Failed) => Some(Err(NetError::Closed)),
            Ok(list) => Some(list.first().map(|a| IpAddr::from(*a)).ok_or(NetError::Closed)),
        }
    }

    /// Nessuno aspetta più quella risposta.
    pub fn resolve_cancel(&mut self, q: QueryHandle) {
        if let Some(h) = self.dns {
            self.sockets.get_mut::<dns::Socket>(h).cancel_query(q);
        }
    }

    fn turn(&mut self) -> bool {
        let mut dev = Dev { nic: &mut self.nic, rx: [0; MTU] };
        self.iface.poll(self.now, &mut dev, &mut self.sockets) == PollResult::SocketStateChanged
    }

    /// Fa partire subito quello che i socket hanno da mandare, senza leggere niente.
    pub fn manda(&mut self, now_ms: i64) {
        self.now = Instant::from_millis(now_ms);
        let mut dev = Dev { nic: &mut self.nic, rx: [0; MTU] };
        self.iface.poll_egress(self.now, &mut dev, &mut self.sockets);
    }

    /// Un giro: frame in ingresso e in uscita, timer, DHCP. `true` se qualcosa è cambiato.
    pub fn poll(&mut self, now_ms: i64) -> bool {
        self.now = Instant::from_millis(now_ms);
        let changed = self.turn();
        if let Some(h) = self.dhcp {
            let ev = self.sockets.get_mut::<dhcpv4::Socket>(h).poll().map(|e| match e {
                dhcpv4::Event::Configured(c) => Some(Lease {
                    ip: c.address.address().octets(),
                    prefix: c.address.prefix_len(),
                    router: c.router.map(|r| r.octets()),
                    dns: c.dns_servers.first().map(|d| d.octets()),
                }),
                dhcpv4::Event::Deconfigured => None,
            });
            if let Some(l) = ev.filter(|_| self.manual.is_none()) {
                self.apply(l);
                return true;
            }
        }
        changed
    }

    /// Apre una connessione TCP verso `ip:port` dalla porta locale `local`.
    pub fn tcp_connect(&mut self, ip: [u8; 4], port: u16, local: u16) -> Result<SocketHandle, NetError> {
        self.tcp_connect_ip(IpAddr::from(ip), port, local)
    }

    /// Come `tcp_connect`, IPv4 o IPv6.
    pub fn tcp_connect_ip(&mut self, ip: IpAddr, port: u16, local: u16) -> Result<SocketHandle, NetError> {
        self.tcp_open(ip, port, local, TCP_BUF, TCP_BUF)
    }

    /// Come `tcp_connect_ip`, per un cliente che non aspetta: `rx` e `tx` byte di posto, quello che si scrive parte subito, e se
    /// dall'altra parte non c'è più nessuno ce ne si accorge in poco più di un minuto.
    pub fn tcp_client(&mut self, ip: IpAddr, port: u16, local: u16, rx: usize, tx: usize) -> Result<SocketHandle, NetError> {
        let h = self.tcp_open(ip, port, local, rx, tx)?;
        let s = self.tcp(h);
        s.set_nagle_enabled(false);
        s.set_keep_alive(Some(Duration::from_secs(30)));
        s.set_timeout(Some(Duration::from_secs(75)));
        Ok(h)
    }

    fn tcp_open(&mut self, ip: IpAddr, port: u16, local: u16, rx: usize, tx: usize) -> Result<SocketHandle, NetError> {
        let s = tcp::Socket::new(tcp::SocketBuffer::new(vec![0; rx]), tcp::SocketBuffer::new(vec![0; tx]));
        let h = self.sockets.add(s);
        let cx = self.iface.context();
        let r = self.sockets.get_mut::<tcp::Socket>(h).connect(cx, (IpAddress::from(ip), port), local);
        if r.is_err() {
            self.sockets.remove(h);
            return Err(NetError::Invalid);
        }
        Ok(h)
    }

    /// Socket TCP in ascolto sulla porta `port`.
    pub fn tcp_listen(&mut self, port: u16) -> Result<SocketHandle, NetError> {
        let s = tcp::Socket::new(tcp::SocketBuffer::new(vec![0; TCP_BUF]), tcp::SocketBuffer::new(vec![0; TCP_BUF]));
        let h = self.sockets.add(s);
        self.sockets.get_mut::<tcp::Socket>(h).listen(port).map_err(|_| NetError::Invalid)?;
        Ok(h)
    }

    pub fn tcp(&mut self, h: SocketHandle) -> &mut tcp::Socket<'static> {
        self.sockets.get_mut::<tcp::Socket>(h)
    }

    /// Chiude e libera il socket, dicendolo all'altro capo.
    pub fn tcp_remove(&mut self, h: SocketHandle) {
        self.sockets.get_mut::<tcp::Socket>(h).abort();
        self.turn();
        self.sockets.remove(h);
    }

    /// Il nostro indirizzo IPv4 su questa scheda.
    pub fn ip4(&self) -> Option<[u8; 4]> {
        self.iface.ipv4_addr().map(|a| a.octets())
    }

    /// Socket UDP sulla porta locale `port`.
    pub fn udp_bind(&mut self, port: u16) -> Result<SocketHandle, NetError> {
        self.udp_bind_n(port, 16)
    }

    /// Come `udp_bind`, con posto per `n` datagrammi per verso.
    pub fn udp_bind_n(&mut self, port: u16, n: usize) -> Result<SocketHandle, NetError> {
        let meta = || vec![udp::PacketMetadata::EMPTY; n];
        let s = udp::Socket::new(udp::PacketBuffer::new(meta(), vec![0; n * 1536]), udp::PacketBuffer::new(meta(), vec![0; n * 1536]));
        let h = self.sockets.add(s);
        self.sockets.get_mut::<udp::Socket>(h).bind(port).map_err(|_| NetError::Invalid)?;
        Ok(h)
    }

    pub fn udp_send(&mut self, h: SocketHandle, ip: [u8; 4], port: u16, data: &[u8]) -> Result<(), NetError> {
        self.sockets.get_mut::<udp::Socket>(h).send_slice(data, (IpAddress::Ipv4(v4(ip)), port)).map_err(|_| NetError::Invalid)
    }

    /// Un datagramma ricevuto: lunghezza, mittente e porta.
    pub fn udp_recv(&mut self, h: SocketHandle, buf: &mut [u8]) -> Option<(usize, [u8; 4], u16)> {
        let (n, m) = self.sockets.get_mut::<udp::Socket>(h).recv_slice(buf).ok()?;
        match m.endpoint.addr {
            IpAddress::Ipv4(a) => Some((n, a.octets(), m.endpoint.port)),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    pub fn udp_remove(&mut self, h: SocketHandle) {
        self.sockets.get_mut::<udp::Socket>(h).close();
        self.sockets.remove(h);
    }

    /// Socket per il ping (eco ICMP) con identificatore `ident`.
    pub fn icmp_bind(&mut self, ident: u16) -> Result<SocketHandle, NetError> {
        let meta = || vec![icmp::PacketMetadata::EMPTY; 4];
        let s = icmp::Socket::new(icmp::PacketBuffer::new(meta(), vec![0; 2048]), icmp::PacketBuffer::new(meta(), vec![0; 2048]));
        let h = self.sockets.add(s);
        self.sockets.get_mut::<icmp::Socket>(h).bind(icmp::Endpoint::Ident(ident)).map_err(|_| NetError::Invalid)?;
        Ok(h)
    }

    /// Manda una richiesta di eco a `ip`.
    pub fn ping(&mut self, h: SocketHandle, ip: [u8; 4], ident: u16, seq: u16) -> Result<(), NetError> {
        let mut p = [8, 0, 0, 0, 0, 0, 0, 0, b'h', b'a', b'i', b'k', b'u', b'!', b'!', b'!'];
        p[4..6].copy_from_slice(&ident.to_be_bytes());
        p[6..8].copy_from_slice(&seq.to_be_bytes());
        let mut s = 0u32;
        for w in p.chunks(2) {
            s += u16::from_be_bytes([w[0], w[1]]) as u32;
        }
        while s >> 16 != 0 {
            s = (s & 0xffff) + (s >> 16);
        }
        p[2..4].copy_from_slice(&(!(s as u16)).to_be_bytes());
        self.sockets.get_mut::<icmp::Socket>(h).send_slice(&p, IpAddress::Ipv4(v4(ip))).map_err(|_| NetError::Invalid)
    }

    /// Numero di sequenza di una risposta di eco arrivata, se c'è.
    pub fn pong(&mut self, h: SocketHandle) -> Option<u16> {
        let mut b = [0u8; 64];
        let (n, _) = self.sockets.get_mut::<icmp::Socket>(h).recv_slice(&mut b).ok()?;
        (n >= 8 && b[0] == 0).then(|| u16::from_be_bytes([b[6], b[7]]))
    }
}

/// Operazioni bloccanti su un socket TCP: girano `poll` finché serve o scade `timeout_ms`.
/// `clock` restituisce i millisecondi correnti.
pub mod ppp;

pub mod block {
    use super::*;

    /// Risolve un nome in un IPv4 (bloccante).
    pub fn resolve<N: Nic>(l: &mut Link<N>, name: &str, clock: &dyn Fn() -> i64, timeout_ms: i64) -> Result<[u8; 4], NetError> {
        match resolve_as(l, name, false, clock, timeout_ms)? {
            IpAddr::V4(a) => Ok(a.octets()),
            IpAddr::V6(_) => Err(NetError::Closed),
        }
    }

    /// Come `resolve`; `v6`: record AAAA.
    pub fn resolve_as<N: Nic>(l: &mut Link<N>, name: &str, v6: bool, clock: &dyn Fn() -> i64, timeout_ms: i64) -> Result<IpAddr, NetError> {
        let q = l.resolve_start_as(name, v6)?;
        let end = clock() + timeout_ms;
        loop {
            l.poll(clock());
            if let Some(r) = l.resolve_poll_ip(q) {
                return r;
            }
            if clock() > end {
                return Err(NetError::Timeout);
            }
        }
    }

    pub fn established<N: Nic>(l: &mut Link<N>, h: SocketHandle, clock: &dyn Fn() -> i64, timeout_ms: i64) -> Result<(), NetError> {
        let end = clock() + timeout_ms;
        loop {
            l.poll(clock());
            match l.tcp(h).state() {
                TcpState::Established => return Ok(()),
                TcpState::Closed | TcpState::TimeWait => return Err(NetError::Closed),
                _ if clock() > end => return Err(NetError::Timeout),
                _ => {}
            }
        }
    }

    pub fn write_all<N: Nic>(l: &mut Link<N>, h: SocketHandle, mut data: &[u8], clock: &dyn Fn() -> i64, timeout_ms: i64) -> Result<(), NetError> {
        let end = clock() + timeout_ms;
        while !data.is_empty() {
            let s = l.tcp(h);
            if !s.may_send() {
                return Err(NetError::Closed);
            }
            let n = s.send_slice(data).map_err(|_| NetError::Closed)?;
            data = &data[n..];
            l.poll(clock());
            if n == 0 && clock() > end {
                return Err(NetError::Timeout);
            }
        }
        Ok(())
    }

    /// Legge fino a `buf.len()` byte. `Ok(0)` = il peer ha chiuso.
    pub fn read<N: Nic>(l: &mut Link<N>, h: SocketHandle, buf: &mut [u8], clock: &dyn Fn() -> i64, timeout_ms: i64) -> Result<usize, NetError> {
        let end = clock() + timeout_ms;
        loop {
            let s = l.tcp(h);
            if s.can_recv() {
                return s.recv_slice(buf).map_err(|_| NetError::Closed);
            }
            if !s.may_recv() {
                return Ok(0);
            }
            if clock() > end {
                return Err(NetError::Timeout);
            }
            l.poll(clock());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use alloc::vec::Vec;
    use core::cell::{Cell, RefCell};

    type Q = Rc<RefCell<VecDeque<Vec<u8>>>>;

    /// Cavo in memoria: quello che A trasmette, B lo riceve.
    struct Wire {
        mac: [u8; 6],
        out: Q,
        inp: Q,
        ip: bool,
    }

    impl Nic for Wire {
        fn mac(&self) -> [u8; 6] {
            self.mac
        }
        fn tx(&mut self, f: &[u8]) -> bool {
            self.out.borrow_mut().push_back(f.to_vec());
            true
        }
        fn rx(&mut self, out: &mut [u8; MTU]) -> Option<usize> {
            let f = self.inp.borrow_mut().pop_front()?;
            out[..f.len()].copy_from_slice(&f);
            Some(f.len())
        }
        fn ip_only(&self) -> bool {
            self.ip
        }
    }

    fn pair() -> (Link<Wire>, Link<Wire>) {
        pair_of(false)
    }

    fn pair_of(ip: bool) -> (Link<Wire>, Link<Wire>) {
        let (ab, ba): (Q, Q) = Default::default();
        let a = Wire { mac: [2, 0, 0, 0, 0, 1], out: ab.clone(), inp: ba.clone(), ip };
        let b = Wire { mac: [2, 0, 0, 0, 0, 2], out: ba, inp: ab, ip };
        let mut la = Link::new(a, 0, 1);
        let mut lb = Link::new(b, 0, 2);
        la.set_static(Lease { ip: [10, 0, 0, 1], prefix: 24, router: None, dns: None });
        lb.set_static(Lease { ip: [10, 0, 0, 2], prefix: 24, router: None, dns: None });
        (la, lb)
    }

    #[test]
    fn udp_e_ping_anche_senza_ethernet() {
        for ip in [false, true] {
            let (mut a, mut b) = pair_of(ip);
            let ua = a.udp_bind(5000).unwrap();
            let ub = b.udp_bind(6000).unwrap();
            let pa = a.icmp_bind(7).unwrap();
            let pb = b.icmp_bind(7).unwrap();
            let (mut got, mut echo, mut pong) = (None, None, None);
            let mut buf = [0u8; 64];
            for t in (0..3000).step_by(10) {
                if t == 10 {
                    a.udp_send(ua, [10, 0, 0, 2], 6000, b"ciao").unwrap();
                }
                // Come un ping vero: si ripete (il primo può perdersi mentre si risolve l'ARP).
                if t % 500 == 20 && echo.is_none() {
                    a.ping(pa, [10, 0, 0, 2], 7, 1).unwrap();
                }
                a.poll(t);
                b.poll(t);
                if let Some(r) = b.udp_recv(ub, &mut buf) {
                    got = Some((buf[..r.0].to_vec(), r.1, r.2));
                }
                if let Ok((n, _)) = b.sockets.get_mut::<icmp::Socket>(pb).recv_slice(&mut buf) {
                    echo = Some(buf[..n].to_vec());
                }
                pong = pong.or(a.pong(pa));
            }
            assert_eq!(got, Some((b"ciao".to_vec(), [10, 0, 0, 1], 5000)), "ip_only={ip}");
            let e = echo.expect("eco ricevuto");
            assert_eq!((e[0], &e[4..8]), (8, &[0, 7, 0, 1][..]));
            // Profilo minimo: nessuna risposta automatica ai ping.
            assert_eq!(pong, None);
            // Con `manda` parte senza aspettare il giro, e quello che è arrivato resta da leggere.
            a.nic.inp.borrow_mut().push_back(vec![0; 60]);
            a.udp_send(ua, [10, 0, 0, 2], 6000, b"subito").unwrap();
            a.manda(3000);
            assert_eq!((a.nic.out.borrow().len(), a.nic.inp.borrow().len()), (1, 1));
        }
    }

    /// Risposta DNS minima a una domanda A o AAAA: stesso id e domanda, un record.
    fn dns_answer(q: &[u8], ip: &[u8]) -> Vec<u8> {
        let mut end = 12;
        while q[end] != 0 {
            end += 1 + q[end] as usize;
        }
        end += 5; // zero finale, tipo, classe
        let mut r = q[..end].to_vec();
        r[2..4].copy_from_slice(&[0x81, 0x80]);
        r[6..8].copy_from_slice(&[0, 1]);
        let t = if ip.len() == 16 { 28 } else { 1 };
        r.extend_from_slice(&[0xc0, 12, 0, t, 0, 1, 0, 0, 0, 60, 0, ip.len() as u8]);
        r.extend_from_slice(ip);
        r
    }

    #[test]
    fn dns_risolve_un_nome() {
        let (mut a, mut b) = pair();
        a.set_dns(&[[10, 0, 0, 2]]);
        let srv = b.udp_bind(53).unwrap();
        let q = a.resolve_start("aggiornamenti.haiku.test").unwrap();
        let mut res = None;
        let mut buf = [0u8; 512];
        for t in (0..3000).step_by(10) {
            a.poll(t);
            b.poll(t);
            if let Some((n, ip, port)) = b.udp_recv(srv, &mut buf) {
                assert!(buf[12..n].windows(14).any(|w| w == b"\x0daggiornamenti"));
                b.udp_send(srv, ip, port, &dns_answer(&buf[..n], &[93, 184, 216, 34])).unwrap();
            }
            if let Some(r) = a.resolve_poll(q) {
                res = Some(r);
                break;
            }
        }
        assert_eq!(res, Some(Ok([93, 184, 216, 34])));
    }

    #[test]
    fn dns_aaaa() {
        let (mut a, mut b) = pair();
        a.set_dns(&[[10, 0, 0, 2]]);
        let srv = b.udp_bind(53).unwrap();
        let q = a.resolve_start_as("v6.haiku.test", true).unwrap();
        let ip6 = [0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x42];
        let mut buf = [0u8; 512];
        let mut res = None;
        for t in (0..3000).step_by(10) {
            a.poll(t);
            b.poll(t);
            if let Some((n, ip, port)) = b.udp_recv(srv, &mut buf) {
                assert_eq!(&buf[n - 4..n], &[0, 28, 0, 1], "domanda AAAA");
                b.udp_send(srv, ip, port, &dns_answer(&buf[..n], &ip6)).unwrap();
            }
            if let Some(r) = a.resolve_poll_ip(q) {
                res = Some(r);
                break;
            }
        }
        assert_eq!(res, Some(Ok(IpAddr::from(ip6))));
    }

    /// Annuncio del router fe80::1 (RFC 4861) con il prefisso 2001:db8:1::/64 per SLAAC.
    fn router_advert() -> Vec<u8> {
        let src = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let dst = [0xff, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let mut icmp = vec![134, 0, 0, 0, 64, 0, 0x07, 0x08, 0, 0, 0, 0, 0, 0, 0, 0];
        icmp.extend_from_slice(&[3, 4, 64, 0xc0, 0, 1, 0x51, 0x80, 0, 0, 0x38, 0x40, 0, 0, 0, 0]);
        icmp.extend_from_slice(&[0x20, 1, 0xd, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut sum = 58u32 + icmp.len() as u32;
        for w in src.chunks(2).chain(dst.chunks(2)).chain(icmp.chunks(2)) {
            sum += u16::from_be_bytes([w[0], w[1]]) as u32;
        }
        while sum >> 16 != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        icmp[2..4].copy_from_slice(&(!(sum as u16)).to_be_bytes());
        let mut f = vec![0x33, 0x33, 0, 0, 0, 1, 2, 0, 0, 0, 0, 0xfe, 0x86, 0xdd];
        f.extend_from_slice(&[0x60, 0, 0, 0, 0, icmp.len() as u8, 58, 255]);
        f.extend_from_slice(&src);
        f.extend_from_slice(&dst);
        f.extend_from_slice(&icmp);
        f
    }

    #[test]
    fn slaac_indirizzo_rotta_e_tcp_su_ipv6() {
        let (mut a, mut b) = pair();
        assert_eq!(a.ipv6(), None, "solo link-local prima dell'annuncio");
        a.poll(0);
        // Sollecitazione del router (ICMPv6 133) verso ff02::2.
        let rs = a.nic.out.borrow().iter().any(|f| f[12..14] == [0x86, 0xdd] && f[20] == 58 && f[54] == 133 && f[38..40] == [0xff, 2]);
        assert!(rs, "router solicitation");
        a.nic.inp.borrow_mut().push_back(router_advert());
        b.nic.inp.borrow_mut().push_back(router_advert());
        for t in 1..50 {
            a.poll(t);
            b.poll(t);
        }
        let pfx = [0x20, 1, 0xd, 0xb8, 0, 1, 0, 0];
        let gw = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
        let eui = |m: u8| [pfx[0], pfx[1], pfx[2], pfx[3], pfx[4], pfx[5], pfx[6], pfx[7], 0, 0, 0, 0xff, 0xfe, 0, 0, m];
        assert_eq!(a.ipv6(), Some((eui(1), gw)), "prefisso + EUI-64 del MAC, rotta via il router");
        assert_eq!(b.ipv6().map(|x| x.0), Some(eui(2)));
        // Un rinnovo DHCP tocca solo IPv4.
        a.set_static(Lease { ip: [10, 0, 0, 1], prefix: 24, router: Some([10, 0, 0, 254]), dns: None });
        assert_eq!(a.ipv6(), Some((eui(1), gw)));
        let srv = b.tcp_listen(80).unwrap();
        let cli = a.tcp_connect_ip(IpAddr::from(eui(2)), 80, 49152).unwrap();
        let mut got = Vec::new();
        for t in 50..3000 {
            a.poll(t);
            b.poll(t);
            if a.tcp(cli).may_send() && got.is_empty() {
                a.tcp(cli).send_slice(b"ciao v6").unwrap();
            }
            if b.tcp(srv).can_recv() {
                let mut buf = [0u8; 64];
                let n = b.tcp(srv).recv_slice(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                assert_eq!(b.tcp(srv).remote_endpoint().map(|e| IpAddr::from(e.addr)), Some(IpAddr::from(eui(1))));
                break;
            }
        }
        assert_eq!(got, b"ciao v6");
    }

    #[test]
    fn tunnel_senza_ipv6() {
        let (mut a, _) = pair_of(true);
        a.poll(0);
        assert!(a.nic.out.borrow().is_empty(), "niente sollecitazioni su un tunnel");
        assert_eq!(a.ipv6(), None);
    }

    #[test]
    fn tcp_trasferisce_200_kb_in_entrambi_i_versi() {
        let (mut a, mut b) = pair();
        let srv = b.tcp_listen(80).unwrap();
        let cli = a.tcp_client(IpAddr::from([10, 0, 0, 2]), 80, 49152, 4 * TCP_BUF, TCP_BUF).unwrap();
        let data: Vec<u8> = (0..200_000u32).map(|i| (i * 31 % 251) as u8).collect();
        let (mut sent, mut got, mut back, mut got_back) = (0, Vec::new(), 0, Vec::new());
        let now = Cell::new(0i64);
        for _ in 0..200_000 {
            now.set(now.get() + 1);
            a.poll(now.get());
            b.poll(now.get());
            if a.tcp(cli).may_send() && sent < data.len() {
                sent += a.tcp(cli).send_slice(&data[sent..]).unwrap();
            }
            if b.tcp(srv).can_recv() {
                let mut buf = [0u8; 4096];
                let n = b.tcp(srv).recv_slice(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
            }
            if b.tcp(srv).may_send() && back < data.len() {
                back += b.tcp(srv).send_slice(&data[back..]).unwrap();
            }
            if a.tcp(cli).can_recv() {
                let mut buf = [0u8; 4096];
                let n = a.tcp(cli).recv_slice(&mut buf).unwrap();
                got_back.extend_from_slice(&buf[..n]);
            }
            if got.len() == data.len() && got_back.len() == data.len() {
                break;
            }
        }
        assert!(got == data, "client -> server: {} byte", got.len());
        assert!(got_back == data, "server -> client: {} byte", got_back.len());
        a.tcp_remove(cli);
        b.poll(now.get());
        assert_eq!(b.tcp(srv).state(), TcpState::Closed, "chi lascia lo dice");
    }

    #[test]
    fn connessione_rifiutata_senza_ascolto() {
        let (mut a, mut b) = pair();
        let cli = a.tcp_connect([10, 0, 0, 2], 81, 49153).unwrap();
        let mut r = Err(NetError::Timeout);
        for t in 1..2000 {
            a.poll(t);
            b.poll(t);
            match a.tcp(cli).state() {
                TcpState::Closed => {
                    r = Err(NetError::Closed);
                    break;
                }
                TcpState::Established => {
                    r = Ok(());
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(r, Err(NetError::Closed), "RST dal peer senza socket in ascolto");
    }
}
