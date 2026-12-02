//! Rete di HaikuOS: smoltcp (0BSD, no_std) avvolto in una API nostra.
//! Un [`Link`] per scheda: DHCP, indirizzi, rotte, socket TCP. Sans-io: il tempo arriva dal
//! chiamante (millisecondi), i frame dal trait [`Nic`]. Lo stesso codice gira nel kernel e
//! nei test sull'host.
#![no_std]

extern crate alloc;

use alloc::vec;
use smoltcp::iface::{Config, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::{self, Device, DeviceCapabilities, Medium};
use smoltcp::socket::{dhcpv4, tcp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address, Ipv4Cidr};

pub use smoltcp::iface::SocketHandle as Handle;
pub use smoltcp::socket::tcp::State as TcpState;

/// Frame Ethernet massimo (MTU 1500 + intestazione).
pub const MTU: usize = 1514;
/// Buffer di un socket TCP, per verso. 64 KB: finestra piena su LAN e VM.
pub const TCP_BUF: usize = 64 * 1024;

/// Una scheda di rete: invio e ricezione di frame, senza bloccare.
pub trait Nic {
    fn mac(&self) -> [u8; 6];
    fn tx(&mut self, frame: &[u8]) -> bool;
    fn rx(&mut self, out: &mut [u8; MTU]) -> Option<usize>;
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
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = MTU;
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
    pub lease: Option<Lease>,
}

fn v4(a: [u8; 4]) -> Ipv4Address {
    Ipv4Address::new(a[0], a[1], a[2], a[3])
}

impl<N: Nic> Link<N> {
    /// `seed`: casualità per ISN e porte (RFC 6528/6056); dal generatore del sistema.
    pub fn new(mut nic: N, now_ms: i64, seed: u64) -> Self {
        let mut cfg = Config::new(HardwareAddress::Ethernet(EthernetAddress(nic.mac())));
        cfg.random_seed = seed;
        let iface = Interface::new(cfg, &mut Dev { nic: &mut nic, rx: [0; MTU] }, Instant::from_millis(now_ms));
        Link { nic, iface, sockets: SocketSet::new(vec![]), dhcp: None, lease: None }
    }

    /// Chiede un indirizzo con DHCP (il risultato arriva con `poll`).
    pub fn start_dhcp(&mut self) {
        self.dhcp = Some(self.sockets.add(dhcpv4::Socket::new()));
    }

    /// Indirizzo statico.
    pub fn set_static(&mut self, l: Lease) {
        self.apply(Some(l));
    }

    fn apply(&mut self, l: Option<Lease>) {
        self.iface.update_ip_addrs(|a| {
            a.clear();
            if let Some(l) = l {
                let _ = a.push(IpCidr::Ipv4(Ipv4Cidr::new(v4(l.ip), l.prefix)));
            }
        });
        self.iface.routes_mut().remove_default_ipv4_route();
        if let Some(r) = l.and_then(|l| l.router) {
            let _ = self.iface.routes_mut().add_default_ipv4_route(v4(r));
        }
        self.lease = l;
    }

    /// Un giro: frame in ingresso e in uscita, timer, DHCP. `true` se qualcosa è cambiato.
    pub fn poll(&mut self, now_ms: i64) -> bool {
        let mut dev = Dev { nic: &mut self.nic, rx: [0; MTU] };
        let changed = self.iface.poll(Instant::from_millis(now_ms), &mut dev, &mut self.sockets) == PollResult::SocketStateChanged;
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
            if let Some(l) = ev {
                self.apply(l);
                return true;
            }
        }
        changed
    }

    /// Apre una connessione TCP verso `ip:port` dalla porta locale `local`.
    pub fn tcp_connect(&mut self, ip: [u8; 4], port: u16, local: u16) -> Result<SocketHandle, NetError> {
        let s = tcp::Socket::new(tcp::SocketBuffer::new(vec![0; TCP_BUF]), tcp::SocketBuffer::new(vec![0; TCP_BUF]));
        let h = self.sockets.add(s);
        let cx = self.iface.context();
        let r = self.sockets.get_mut::<tcp::Socket>(h).connect(cx, (IpAddress::Ipv4(v4(ip)), port), local);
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

    /// Chiude e libera il socket.
    pub fn tcp_remove(&mut self, h: SocketHandle) {
        self.sockets.get_mut::<tcp::Socket>(h).abort();
        self.sockets.remove(h);
    }
}

/// Operazioni bloccanti su un socket TCP: girano `poll` finché serve o scade `timeout_ms`.
/// `clock` restituisce i millisecondi correnti.
pub mod block {
    use super::*;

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
    }

    fn pair() -> (Link<Wire>, Link<Wire>) {
        let (ab, ba): (Q, Q) = Default::default();
        let a = Wire { mac: [2, 0, 0, 0, 0, 1], out: ab.clone(), inp: ba.clone() };
        let b = Wire { mac: [2, 0, 0, 0, 0, 2], out: ba, inp: ab };
        let mut la = Link::new(a, 0, 1);
        let mut lb = Link::new(b, 0, 2);
        la.set_static(Lease { ip: [10, 0, 0, 1], prefix: 24, router: None, dns: None });
        lb.set_static(Lease { ip: [10, 0, 0, 2], prefix: 24, router: None, dns: None });
        (la, lb)
    }

    #[test]
    fn tcp_trasferisce_200_kb_in_entrambi_i_versi() {
        let (mut a, mut b) = pair();
        let srv = b.tcp_listen(80).unwrap();
        let cli = a.tcp_connect([10, 0, 0, 2], 80, 49152).unwrap();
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
