//! L'uscita di rete dell'ospite: un router finto in questo processo (10.0.3.2). Dà l'indirizzo (DHCP),
//! risponde ai nomi (DNS) e chiude qui ogni connessione TCP, che il kernel riapre a suo nome: nessun
//! pacchetto dell'ospite arriva mai sulla rete vera. Niente UDP oltre a DHCP e DNS.
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Checksum, Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, EthernetFrame, EthernetProtocol, IpAddress, IpCidr, IpEndpoint, IpListenEndpoint, IpProtocol, Ipv4Address, Ipv4Packet, TcpPacket};

pub const ROUTER: [u8; 4] = [10, 0, 3, 2];
const OSPITE: [u8; 4] = [10, 0, 3, 15];
/// Connessioni insieme: ognuna costa due code da `CODA` byte.
const MAX: usize = 16;
const CODA: usize = 32 << 10;

/// Le connessioni vere, fatte da chi ospita.
pub trait Fuori {
    fn apri(&mut self, ip: [u8; 4], porta: u16) -> Option<u32>;
    /// 0 = si sta ancora connettendo; 1 = c'è da leggere (o è finita); 4 = si può scrivere; 8 = caduta.
    fn stato(&mut self, c: u32) -> u64;
    /// `None` = niente per ora; `Some(0)` = finita.
    fn leggi(&mut self, c: u32, buf: &mut [u8]) -> Option<usize>;
    /// Quanti byte ha preso.
    fn scrivi(&mut self, c: u32, dati: &[u8]) -> usize;
    /// L'ospite non manda altro.
    fn fine(&mut self, c: u32);
    fn chiudi(&mut self, c: u32);
    fn risolvi(&mut self, nome: &str) -> Option<[u8; 4]>;
}

#[derive(Default)]
struct Filo {
    dentro: VecDeque<Vec<u8>>,
    fuori: VecDeque<Vec<u8>>,
}

pub struct Preso(Vec<u8>);
pub struct Posto<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Preso {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Posto<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, n: usize, f: F) -> R {
        let mut b = alloc::vec![0; n];
        let r = f(&mut b);
        self.0.push_back(b);
        r
    }
}

impl Device for Filo {
    type RxToken<'a> = Preso;
    type TxToken<'a> = Posto<'a>;

    fn receive(&mut self, _: Instant) -> Option<(Preso, Posto<'_>)> {
        Some((Preso(self.dentro.pop_front()?), Posto(&mut self.fuori)))
    }

    fn transmit(&mut self, _: Instant) -> Option<Posto<'_>> {
        // Chi ospita svuota la coda man mano: oltre, si aspetta.
        (self.fuori.len() < 64).then_some(Posto(&mut self.fuori))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        (c.medium, c.max_transmission_unit) = (Medium::Ethernet, 1514);
        // Il filo è di memoria: le somme di controllo si scrivono, non si ricontrollano.
        (c.checksum.ipv4, c.checksum.tcp, c.checksum.udp) = (Checksum::Tx, Checksum::Tx, Checksum::Tx);
        c
    }
}

struct Conn {
    h: SocketHandle,
    c: u32,
    /// Porta dell'ospite e arrivo: per non aprirne due allo stesso SYN ripetuto.
    chiave: (u16, IpEndpoint),
    finita: bool,
}

pub struct Uscita {
    filo: Filo,
    iface: Interface,
    s: SocketSet<'static>,
    dhcp: SocketHandle,
    dns: SocketHandle,
    conn: Vec<Conn>,
}

fn udp_su(s: &mut SocketSet<'static>, porta: u16) -> SocketHandle {
    let coda = || udp::PacketBuffer::new(alloc::vec![udp::PacketMetadata::EMPTY; 8], alloc::vec![0; 4096]);
    let mut u = udp::Socket::new(coda(), coda());
    let _ = u.bind(porta);
    s.add(u)
}

impl Uscita {
    pub fn new(ms: u64) -> Self {
        let mut filo = Filo::default();
        let mut iface = Interface::new(Config::new(EthernetAddress([0x52, 0x54, 0, 0x12, 0x34, 1]).into()), &mut filo, Instant::from_millis(ms as i64));
        let ip = Ipv4Address::from(ROUTER);
        iface.update_ip_addrs(|a| _ = a.push(IpCidr::new(ip.into(), 24)));
        // Ogni indirizzo è «nostro»: l'ospite crede di parlare con internet.
        iface.set_any_ip(true);
        let _ = iface.routes_mut().add_default_ipv4_route(ip);
        let mut s = SocketSet::new(Vec::new());
        let (dhcp, dns) = (udp_su(&mut s, 67), udp_su(&mut s, 53));
        Self { filo, iface, s, dhcp, dns, conn: Vec::new() }
    }

    fn poll(&mut self, ms: u64) {
        self.iface.poll(Instant::from_millis(ms as i64), &mut self.filo, &mut self.s);
    }

    /// Un pacchetto dall'ospite.
    pub fn dal_ospite(&mut self, p: &[u8], ms: u64, f: &mut dyn Fuori) {
        if let Some((porta, a)) = syn(p) {
            if self.conn.len() < MAX && !self.conn.iter().any(|c| c.chiave == (porta, a)) {
                let coda = || tcp::SocketBuffer::new(alloc::vec![0; CODA]);
                let mut t = tcp::Socket::new(coda(), coda());
                // Conferme subito: a chiusura fatta il posto si libera senza aspettare.
                t.set_ack_delay(None);
                let IpAddress::Ipv4(ip) = a.addr;
                if let (Ok(()), Some(c)) = (t.listen(IpListenEndpoint { addr: Some(a.addr), port: a.port }), f.apri(ip.octets(), a.port)) {
                    self.conn.push(Conn { h: self.s.add(t), c, chiave: (porta, a), finita: false });
                }
            }
        }
        self.filo.dentro.push_back(p.to_vec());
        self.poll(ms);
    }

    /// Il prossimo pacchetto per l'ospite, da togliere con `preso` se c'è posto.
    pub fn per_ospite(&self) -> Option<&[u8]> {
        self.filo.fuori.front().map(Vec::as_slice)
    }

    pub fn preso(&mut self) {
        self.filo.fuori.pop_front();
    }

    /// Muove i dati fra l'ospite e le connessioni vere.
    pub fn giro(&mut self, ms: u64, f: &mut dyn Fuori) {
        // Due volte: la seconda manda le ultime conferme prima di togliere le connessioni chiuse.
        self.poll(ms);
        self.poll(ms);
        self.dhcp();
        self.dns(f);
        let mut buf = [0u8; 4096];
        self.conn.retain_mut(|c| {
            let t = self.s.get_mut::<tcp::Socket>(c.h);
            let stato = f.stato(c.c);
            if stato & 8 != 0 {
                t.abort();
            } else if stato != 0 {
                if stato & 4 != 0 && t.can_recv() {
                    let _ = t.recv(|b| (f.scrivi(c.c, b), ()));
                }
                // L'ospite ha chiuso la sua metà e tutto è partito.
                if !c.finita && t.state() == tcp::State::CloseWait && !t.can_recv() {
                    f.fine(c.c);
                    c.finita = true;
                }
                while stato & 1 != 0 && t.can_send() {
                    let n = buf.len().min(t.send_capacity() - t.send_queue());
                    match f.leggi(c.c, &mut buf[..n]) {
                        Some(0) => t.close(),
                        Some(k) => _ = t.send_slice(&buf[..k]),
                        None => break,
                    }
                }
            }
            let via = matches!(t.state(), tcp::State::Closed | tcp::State::TimeWait);
            if via {
                f.chiudi(c.c);
                self.s.remove(c.h);
            }
            !via
        });
        self.poll(ms);
    }

    fn dhcp(&mut self) {
        let u = self.s.get_mut::<udp::Socket>(self.dhcp);
        let mut r = [0u8; 300];
        while let Ok((d, _)) = u.recv() {
            let Some(o) = risposta_dhcp(d, &mut r) else { continue };
            let _ = u.send_slice(&r[..o], IpEndpoint::new(Ipv4Address::BROADCAST.into(), 68));
        }
    }

    fn dns(&mut self, f: &mut dyn Fuori) {
        let u = self.s.get_mut::<udp::Socket>(self.dns);
        let mut r = [0u8; 512];
        while let Ok((d, m)) = u.recv() {
            let Some(o) = risposta_dns(d, &mut r, f) else { continue };
            let _ = u.send_slice(&r[..o], m);
        }
    }
}

/// `p` apre una connessione TCP: (porta dell'ospite, arrivo).
fn syn(p: &[u8]) -> Option<(u16, IpEndpoint)> {
    let e = EthernetFrame::new_checked(p).ok()?;
    if e.ethertype() != EthernetProtocol::Ipv4 {
        return None;
    }
    let ip = Ipv4Packet::new_checked(e.payload()).ok()?;
    if ip.next_header() != IpProtocol::Tcp {
        return None;
    }
    let t = TcpPacket::new_checked(ip.payload()).ok()?;
    (t.syn() && !t.ack()).then(|| (t.src_port(), IpEndpoint::new(ip.dst_addr().into(), t.dst_port())))
}

/// Offerta o conferma dell'unico indirizzo.
fn risposta_dhcp(d: &[u8], r: &mut [u8; 300]) -> Option<usize> {
    let mut opzioni = d.get(240..)?;
    let tipo = loop {
        match *opzioni {
            [53, 1, t, ..] => break t,
            [0, ..] => opzioni = &opzioni[1..],
            [c, n, ..] if c != 255 => opzioni = opzioni.get(2 + usize::from(n)..)?,
            _ => return None,
        }
    };
    let tipo = match tipo {
        1 => 2, // DISCOVER -> OFFER
        3 => 5, // REQUEST -> ACK
        _ => return None,
    };
    r.fill(0);
    r[..3].copy_from_slice(&[2, 1, 6]);
    r[4..12].copy_from_slice(&d[4..12]);
    r[16..20].copy_from_slice(&OSPITE);
    r[20..24].copy_from_slice(&ROUTER);
    r[28..44].copy_from_slice(&d[28..44]);
    r[236..240].copy_from_slice(&[99, 130, 83, 99]);
    let [a, b, c, e] = ROUTER;
    let o = [53, 1, tipo, 54, 4, a, b, c, e, 51, 4, 0, 1, 0x51, 0x80, 1, 4, 255, 255, 255, 0, 3, 4, a, b, c, e, 6, 4, a, b, c, e, 255];
    r[240..240 + o.len()].copy_from_slice(&o);
    Some(300)
}

/// Risponde a una domanda: l'indirizzo IPv4 per le `A`, niente per il resto.
fn risposta_dns(d: &[u8], r: &mut [u8; 512], f: &mut dyn Fuori) -> Option<usize> {
    let mut nome = [0u8; 255];
    let (mut i, mut n) = (12, 0);
    loop {
        let l = usize::from(*d.get(i)?);
        i += 1;
        if l == 0 {
            break;
        }
        if n > 0 {
            *nome.get_mut(n)? = b'.';
            n += 1;
        }
        nome.get_mut(n..n + l)?.copy_from_slice(d.get(i..i + l)?);
        (i, n) = (i + l, n + l);
    }
    let tipo = d.get(i..i + 4)?;
    let fine = i + 4;
    let ip = if tipo == [0, 1, 0, 1] { core::str::from_utf8(&nome[..n]).ok().and_then(|n| f.risolvi(n)) } else { None };
    r.get_mut(..fine)?.copy_from_slice(&d[..fine]);
    r[2..12].copy_from_slice(&[0x81, 0x80, 0, 1, 0, u8::from(ip.is_some()), 0, 0, 0, 0]);
    let Some([a, b, c, e]) = ip else { return Some(fine) };
    let voce = [0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, a, b, c, e];
    r.get_mut(fine..fine + 16)?.copy_from_slice(&voce);
    Some(fine + 16)
}
