//! Stack di rete del kernel: ARP, frame Ethernet/IPv4/TCP e un socket bloccante.
//! Il TCP è quello sans-io di `haiku-alloc-sim` (buffer fissi). Qui: framing e attese con budget.
//! Il trasporto a basso livello (virtio-net) entra dal trait [`Link`]: sull'host, i test lo
//! sostituiscono con una coda in memoria.
#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use haiku_alloc_sim::csum::internet_checksum;
use haiku_alloc_sim::ip::{self, Packet, ETHERTYPE_IPV4, PROTO_TCP};
use haiku_alloc_sim::tcp::{ConnN, Segment, State, FLAG_SYN};

pub const ETHERTYPE_ARP: u16 = 0x0806;
pub const FRAME_MAX: usize = 1514;
/// Buffer RX/TX del socket (byte): profilo del kernel.
pub const RX: usize = 4096;

/// Trasporto: invio e ricezione di frame Ethernet, con tempo in µs.
pub trait Link {
    fn send(&mut self, frame: &[u8]) -> bool;
    /// Un frame entro `us` µs, copiato in `out`; `None` se scade.
    fn recv(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize>;
    fn now_us(&self) -> u64;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    /// Nessuna risposta ARP.
    Arp,
    /// Il trasporto non accetta il frame.
    Link,
    /// Scaduto il tempo (connessione, invio o lettura).
    Timeout,
    /// Il peer ha chiuso o reimpostato la connessione.
    Reset,
}

/// Indirizzi di questo host (dal DHCP).
#[derive(Clone, Copy, Debug)]
pub struct Host {
    pub mac: [u8; 6],
    pub ip: [u8; 4],
    pub mask: [u8; 4],
    pub router: [u8; 4],
}

/// Frame ARP (richiesta, op 1) per `target` da `h`.
pub fn arp_request(h: &Host, target: [u8; 4], out: &mut [u8; 42]) {
    eth_header(out, [0xFF; 6], h.mac, ETHERTYPE_ARP);
    let a = &mut out[14..42];
    a[0..2].copy_from_slice(&1u16.to_be_bytes()); // Ethernet
    a[2..4].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
    a[4] = 6;
    a[5] = 4;
    a[6..8].copy_from_slice(&1u16.to_be_bytes());
    a[8..14].copy_from_slice(&h.mac);
    a[14..18].copy_from_slice(&h.ip);
    a[18..24].fill(0);
    a[24..28].copy_from_slice(&target);
}

/// Se `frame` è una risposta ARP, restituisce (IP, MAC) del mittente.
pub fn arp_reply(frame: &[u8]) -> Option<([u8; 4], [u8; 6])> {
    if frame.len() < 42 || frame[12..14] != ETHERTYPE_ARP.to_be_bytes() || frame[20..22] != [0, 2] {
        return None;
    }
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&frame[22..28]);
    let mut ip4 = [0u8; 4];
    ip4.copy_from_slice(&frame[28..32]);
    Some((ip4, mac))
}

fn eth_header(out: &mut [u8], dst: [u8; 6], src: [u8; 6], ty: u16) {
    out[..6].copy_from_slice(&dst);
    out[6..12].copy_from_slice(&src);
    out[12..14].copy_from_slice(&ty.to_be_bytes());
}

/// Frame Ethernet + IPv4 + TCP per `seg`. `None` se non ci sta.
pub fn tcp_frame(h: &Host, dst_mac: [u8; 6], dst_ip: [u8; 4], seg: &Segment, out: &mut [u8]) -> Option<usize> {
    let mut tcp = [0u8; 1500];
    let mut tn = seg.encode(h.ip, dst_ip, &mut tcp).ok()?;
    if seg.flags & FLAG_SYN != 0 {
        tn = with_mss_option(&mut tcp, tn, h.ip, dst_ip);
    }
    let pkt = Packet { src: h.ip, dst: dst_ip, proto: PROTO_TCP, payload: &tcp[..tn] };
    let mut ipb = [0u8; 1520];
    let inn = pkt.encode_into(&mut ipb).ok()?;
    let n = 14 + inn;
    if out.len() < n {
        return None;
    }
    eth_header(out, dst_mac, h.mac, ETHERTYPE_IPV4);
    out[14..n].copy_from_slice(&ipb[..inn]);
    Some(n)
}

/// Aggiunge l'opzione MSS = MSS del modulo TCP a un SYN: il peer non deve mandare segmenti più
/// grandi di quelli che il parser accetta. Ricalcola il checksum. Ritorna la nuova lunghezza.
fn with_mss_option(tcp: &mut [u8; 1500], n: usize, src: [u8; 4], dst: [u8; 4]) -> usize {
    if n != 20 {
        return n;
    }
    let mut t = [0u8; 24];
    t[..20].copy_from_slice(&tcp[..20]);
    t[12] = 6 << 4; // intestazione di 24 byte
    t[20..22].copy_from_slice(&[2, 4]);
    t[22..24].copy_from_slice(&(haiku_alloc_sim::tcp::MSS as u16).to_be_bytes());
    t[16..18].fill(0);
    let mut pseudo = [0u8; 36];
    pseudo[0..4].copy_from_slice(&src);
    pseudo[4..8].copy_from_slice(&dst);
    pseudo[9] = PROTO_TCP;
    pseudo[10..12].copy_from_slice(&24u16.to_be_bytes());
    pseudo[12..36].copy_from_slice(&t);
    let c = internet_checksum(&pseudo);
    t[16..18].copy_from_slice(&c.to_be_bytes());
    tcp[..24].copy_from_slice(&t);
    24
}

/// Se `frame` è TCP indirizzato a `h`, restituisce (IP sorgente, segmento).
pub fn tcp_in(h: &Host, frame: &[u8]) -> Option<([u8; 4], Segment)> {
    if frame.len() < 14 + ip::HEADER || frame[12..14] != ETHERTYPE_IPV4.to_be_bytes() {
        return None;
    }
    let p = Packet::parse(&frame[14..]).ok()?;
    if p.proto != PROTO_TCP || p.dst != h.ip {
        return None;
    }
    let s = Segment::parse(p.payload, p.src, p.dst).ok()?;
    Some((p.src, s))
}

/// Socket TCP bloccante verso un peer IPv4. Una connessione, buffer fissi (`RX` byte).
pub struct Socket {
    h: Host,
    peer: [u8; 4],
    peer_mac: [u8; 6],
    conn: Box<ConnN<RX>>,
    port: u16,
}

const SLICE_US: u64 = 50_000;
/// Tempo massimo per un'operazione (connessione, invio completo, lettura).
const OP_US: u64 = 15_000_000;

impl Socket {
    /// Risolve il MAC del prossimo salto (peer o router) con ARP.
    pub fn resolve(link: &mut impl Link, h: &Host, peer: [u8; 4]) -> Result<[u8; 6], NetError> {
        let next = if (0..4).all(|i| (peer[i] & h.mask[i]) == (h.ip[i] & h.mask[i])) { peer } else { h.router };
        let mut req = [0u8; 42];
        arp_request(h, next, &mut req);
        let mut rx = [0u8; FRAME_MAX];
        for _ in 0..3 {
            if !link.send(&req) {
                return Err(NetError::Link);
            }
            let end = link.now_us() + 500_000;
            while link.now_us() < end {
                if let Some(n) = link.recv(&mut rx, SLICE_US) {
                    if let Some((ip4, mac)) = arp_reply(&rx[..n]) {
                        if ip4 == next {
                            return Ok(mac);
                        }
                    }
                }
            }
        }
        Err(NetError::Arp)
    }

    /// Apre la connessione (SYN, SYN-ACK, ACK) verso `peer:port`. `local` è la porta del client.
    pub fn connect(link: &mut impl Link, h: Host, peer: [u8; 4], port: u16, local: u16) -> Result<Socket, NetError> {
        let peer_mac = Socket::resolve(link, &h, peer)?;
        let (conn, syn) = ConnN::<RX>::connect(local, port, 0x1000_0000 ^ link.now_us() as u32);
        let mut s = Socket { h, peer, peer_mac, conn: Box::new(conn), port: local };
        s.out(link, &syn)?;
        let end = link.now_us() + OP_US;
        while s.conn.state != State::Established {
            if link.now_us() > end {
                return Err(NetError::Timeout);
            }
            s.pump(link)?;
        }
        Ok(s)
    }

    fn out(&mut self, link: &mut impl Link, seg: &Segment) -> Result<(), NetError> {
        let mut f = [0u8; FRAME_MAX];
        let n = tcp_frame(&self.h, self.peer_mac, self.peer, seg, &mut f).ok_or(NetError::Link)?;
        if link.send(&f[..n]) { Ok(()) } else { Err(NetError::Link) }
    }

    /// Un giro: ascolta un frame (o scade), lo passa alla connessione, ritrasmette se serve.
    fn pump(&mut self, link: &mut impl Link) -> Result<(), NetError> {
        let mut rx = [0u8; FRAME_MAX];
        if let Some(n) = link.recv(&mut rx, SLICE_US) {
            if let Some((src, seg)) = tcp_in(&self.h, &rx[..n]) {
                if src == self.peer && seg.dst_port == self.port && seg.src_port == self.conn_remote() {
                    if let Some(reply) = self.conn.on_segment(&seg) {
                        self.out(link, &reply)?;
                    }
                }
            }
        }
        if let Some(seg) = self.conn.tick() {
            self.out(link, &seg)?;
        }
        if self.conn.state == State::Closed {
            return Err(NetError::Reset);
        }
        Ok(())
    }

    fn conn_remote(&self) -> u16 {
        self.conn.remote_port()
    }

    /// Invia tutto `data`, attendendo le conferme. Restituisce `Timeout` se scade il tempo.
    pub fn send_all(&mut self, link: &mut impl Link, mut data: &[u8]) -> Result<(), NetError> {
        let end = link.now_us() + OP_US;
        while !data.is_empty() || self.conn.in_flight() > 0 {
            if link.now_us() > end {
                return Err(NetError::Timeout);
            }
            if !data.is_empty() {
                let k = data.len().min(haiku_alloc_sim::tcp::MSS);
                if let Some(seg) = self.conn.send(&data[..k]) {
                    self.out(link, &seg)?;
                    data = &data[k..];
                }
            }
            self.pump(link)?;
        }
        Ok(())
    }

    /// Legge fino a `out.len()` byte. `Ok(0)` = il peer ha chiuso e non c'è altro.
    pub fn recv(&mut self, link: &mut impl Link, out: &mut [u8]) -> Result<usize, NetError> {
        let end = link.now_us() + OP_US;
        loop {
            if !self.conn.received().is_empty() || matches!(self.conn.state, State::CloseWait | State::Closed) {
                let (n, ack) = self.conn.read(out);
                if let Some(a) = ack {
                    self.out(link, &a)?;
                }
                if n > 0 || matches!(self.conn.state, State::CloseWait | State::Closed) {
                    return Ok(n);
                }
            }
            if link.now_us() > end {
                return Err(NetError::Timeout);
            }
            match self.pump(link) {
                Err(NetError::Reset) if self.conn.received().is_empty() => return Ok(0),
                r => r?,
            }
        }
    }
}

/// Checksum Internet dell'intestazione IPv4 già scritta: deve dare 0 (utile ai test).
pub fn ipv4_header_ok(hdr: &[u8]) -> bool {
    internet_checksum(hdr) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: Host = Host { mac: [0x52, 0x54, 0, 0x12, 0x34, 0x56], ip: [10, 0, 2, 15], mask: [255, 255, 255, 0], router: [10, 0, 2, 2] };

    #[test]
    fn arp_richiesta_e_risposta() {
        let mut req = [0u8; 42];
        arp_request(&H, [10, 0, 2, 2], &mut req);
        assert_eq!(&req[..6], &[0xFF; 6]);
        assert_eq!(&req[38..42], &[10, 0, 2, 2]);
        // Risposta fittizia del router.
        let mut rep = req;
        rep[20..22].copy_from_slice(&[0, 2]);
        rep[22..28].copy_from_slice(&[0x52, 0x55, 10, 0, 2, 2]);
        rep[28..32].copy_from_slice(&[10, 0, 2, 2]);
        assert_eq!(arp_reply(&rep), Some(([10, 0, 2, 2], [0x52, 0x55, 10, 0, 2, 2])));
        assert_eq!(arp_reply(&req), None, "una richiesta non è una risposta");
    }

    #[test]
    fn syn_fa_il_giro_del_frame() {
        // Il router (10.0.2.2) manda un segmento a H: il parser lo deve riconoscere.
        let peer = Host { mac: [0x52, 0x55, 10, 0, 2, 2], ip: [10, 0, 2, 2], ..H };
        let (_c, syn) = ConnN::<RX>::connect(80, 40000, 1234);
        let mut f = [0u8; FRAME_MAX];
        let n = tcp_frame(&peer, H.mac, H.ip, &syn, &mut f).unwrap();
        assert!(ipv4_header_ok(&f[14..34]));
        let (src, s) = tcp_in(&H, &f[..n]).expect("TCP per H");
        assert_eq!(src, [10, 0, 2, 2]);
        assert_eq!(s.dst_port, 40000);
        assert_eq!(s.flags, syn.flags);
    }

    #[test]
    fn frame_altrui_scartato() {
        let mut f = [0u8; 60];
        f[12..14].copy_from_slice(&ETHERTYPE_ARP.to_be_bytes());
        assert!(tcp_in(&H, &f).is_none());
        assert!(tcp_in(&H, &f[..10]).is_none());
    }

    /// Peer in memoria: router ARP e un server TCP (ConnN in ascolto) che manda una risposta.
    struct Loop {
        srv: Host,
        cli: Host,
        conn: ConnN<RX>,
        listening: bool,
        req: alloc::vec::Vec<u8>,
        body: alloc::vec::Vec<u8>,
        sent: usize,
        fin: bool,
        q: alloc::collections::VecDeque<alloc::vec::Vec<u8>>,
        clock: u64,
    }

    impl Loop {
        fn new(body: alloc::vec::Vec<u8>) -> Loop {
            let srv = Host { mac: [0x52, 0x55, 10, 0, 2, 2], ip: [10, 0, 2, 2], mask: H.mask, router: [10, 0, 2, 2] };
            Loop { srv, cli: H, conn: ConnN::listen(80), listening: true, req: alloc::vec::Vec::new(), body, sent: 0, fin: false, q: Default::default(), clock: 0 }
        }
        fn push_seg(&mut self, seg: &Segment) {
            let mut f = [0u8; FRAME_MAX];
            let n = tcp_frame(&self.srv, self.cli.mac, self.cli.ip, seg, &mut f).unwrap();
            self.q.push_back(f[..n].to_vec());
        }
        fn pump(&mut self) {
            if self.conn.state == State::Established && self.req.windows(4).any(|w| w == b"\r\n\r\n") && self.sent < self.body.len() {
                let k = (self.body.len() - self.sent).min(MSS_T);
                if let Some(seg) = self.conn.send(&self.body[self.sent..self.sent + k]) {
                    self.sent += k;
                    self.push_seg(&seg);
                }
            }
            if self.sent == self.body.len() && !self.fin && self.conn.state == State::Established && !self.req.is_empty() {
                if let Some(seg) = self.conn.close() {
                    self.fin = true;
                    self.push_seg(&seg);
                }
            }
            if let Some(seg) = self.conn.tick() {
                self.push_seg(&seg);
            }
        }
    }

    const MSS_T: usize = 512;

    impl Link for Loop {
        fn send(&mut self, frame: &[u8]) -> bool {
            if frame[12..14] == ETHERTYPE_ARP.to_be_bytes() {
                // Richiesta ARP per il router: risposta con il MAC del server.
                if frame[38..42] == self.srv.ip {
                    let mut r = [0u8; 42];
                    eth_header(&mut r, self.cli.mac, self.srv.mac, ETHERTYPE_ARP);
                    r[14..16].copy_from_slice(&1u16.to_be_bytes());
                    r[16..18].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
                    r[18] = 6;
                    r[19] = 4;
                    r[20..22].copy_from_slice(&2u16.to_be_bytes());
                    r[22..28].copy_from_slice(&self.srv.mac);
                    r[28..32].copy_from_slice(&self.srv.ip);
                    r[32..38].copy_from_slice(&self.cli.mac);
                    r[38..42].copy_from_slice(&self.cli.ip);
                    self.q.push_back(r.to_vec());
                }
                return true;
            }
            if let Some((_, seg)) = tcp_in(&self.srv, frame) {
                if let Some(reply) = self.conn.on_segment(&seg) {
                    self.push_seg(&reply);
                }
                if self.conn.received().len() > 0 {
                    let got = self.conn.received().to_vec();
                    let _ = self.conn.read(&mut [0u8; RX]);
                    self.req.extend_from_slice(&got);
                }
                self.listening = false;
            }
            true
        }
        fn recv(&mut self, out: &mut [u8; FRAME_MAX], _us: u64) -> Option<usize> {
            self.clock += 1000;
            self.pump();
            let f = self.q.pop_front()?;
            out[..f.len()].copy_from_slice(&f);
            Some(f.len())
        }
        fn now_us(&self) -> u64 {
            self.clock
        }
    }

    #[test]
    fn scarica_risposta_completa() {
        let body: alloc::vec::Vec<u8> = (0..20000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut link = Loop::new(body.clone());
        let mut s = Socket::connect(&mut link, H, [10, 0, 2, 2], 80, 49152).expect("connessione");
        s.send_all(&mut link, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").expect("invio");
        let mut got = alloc::vec::Vec::new();
        let mut buf = [0u8; 512];
        loop {
            match s.recv(&mut link, &mut buf) {
                Ok(0) => break,
                Ok(n) => got.extend_from_slice(&buf[..n]),
                Err(e) => panic!("lettura: {:?} dopo {} byte", e, got.len()),
            }
        }
        assert_eq!(got.len(), body.len(), "byte ricevuti");
        assert!(got == body, "contenuto diverso");
    }
}

#[cfg(test)]
mod mss_tests {
    use super::*;

    #[test]
    fn syn_con_opzione_mss_checksum_valido() {
        let h = Host { mac: [1; 6], ip: [10, 0, 2, 15], mask: [255, 255, 255, 0], router: [10, 0, 2, 2] };
        let (_c, syn) = ConnN::<RX>::connect(49152, 80, 77);
        let mut f = [0u8; FRAME_MAX];
        let n = tcp_frame(&h, [2; 6], [10, 0, 2, 2], &syn, &mut f).unwrap();
        assert_eq!(n, 14 + 20 + 24);
        let (src, s) = tcp_in(&Host { ip: [10, 0, 2, 2], ..h }, &{
            let mut g = f;
            // Stesso frame visto dal lato peer: destinazione 10.0.2.2, sorgente 10.0.2.15.
            g[26..30].copy_from_slice(&[10, 0, 2, 15]);
            g[30..34].copy_from_slice(&[10, 0, 2, 2]);
            g[24..26].fill(0);
            let c = internet_checksum(&g[14..34]);
            g[24..26].copy_from_slice(&c.to_be_bytes());
            g
        }[..n]).expect("il parser accetta il SYN con opzione MSS");
        assert_eq!(src, [10, 0, 2, 15]);
        assert_eq!(s.flags, syn.flags);
    }
}
