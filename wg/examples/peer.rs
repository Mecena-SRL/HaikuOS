//! Peer WireGuard di prova sull'host (boringtun) con dentro il tunnel, su 10.9.0.1, un server web
//! (porta 80, risponde con 2 MB) e un DNS (porta 53, ogni nome è 10.9.0.1). Chi chiede «zitto.casa» lo
//! fa tacere per 30 secondi, come un server caduto.
//! Uso: cargo run --example peer -- 127.0.0.1:51820
//! Chiavi fisse di prova: host = [1; 32], ospite = [2; 32], PSK = [9; 32].
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use haiku_net::{Lease, Link, Nic, TcpState, MTU};
use std::collections::VecDeque;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Tun(VecDeque<Vec<u8>>, VecDeque<Vec<u8>>);

impl Nic for Tun {
    fn mac(&self) -> [u8; 6] {
        [0; 6]
    }
    fn tx(&mut self, p: &[u8]) -> bool {
        self.1.push_back(p.to_vec());
        true
    }
    fn rx(&mut self, out: &mut [u8; MTU]) -> Option<usize> {
        let p = self.0.pop_front()?;
        out[..p.len()].copy_from_slice(&p);
        Some(p.len())
    }
    fn ip_only(&self) -> bool {
        true
    }
}

/// Risposta DNS: la stessa domanda, e un record A con 10.9.0.1.
fn dns(q: &[u8]) -> Vec<u8> {
    let mut r = q.to_vec();
    r[2..4].copy_from_slice(&[0x81, 0x80]);
    r[6..8].copy_from_slice(&[0, 1]);
    r.extend([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 10, 9, 0, 1]);
    r
}

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:51820".into());
    let sock = UdpSocket::bind(&addr).expect("bind");
    sock.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
    let peer = PublicKey::from(&StaticSecret::from([2u8; 32]));
    let mut t = Tunn::new(StaticSecret::from([1u8; 32]), peer, Some([9; 32]), None, 1, None);
    let mut l = Link::new(Tun::default(), 0, 1);
    l.set_static(Lease { ip: [10, 9, 0, 1], prefix: 24, router: None, dns: None });
    let udp = l.udp_bind(53).unwrap();
    let body: Vec<u8> = (0..2 << 20).map(|i: u32| (i % 251) as u8).collect();
    let page = [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body].concat();
    let mut web = vec![(l.tcp_listen(80).unwrap(), None::<usize>)];
    let (mut buf, mut out) = ([0u8; 2048], [0u8; 2048]);
    let (start, mut from, mut giro) = (Instant::now(), None, Instant::now());
    let mut zitto = Instant::now();
    loop {
        if let Ok((n, a)) = sock.recv_from(&mut buf) {
            if Instant::now() < zitto {
                continue;
            }
            from = Some(a);
            let mut r = t.decapsulate(Some(a.ip()), &buf[..n], &mut out);
            while let TunnResult::WriteToNetwork(d) = r {
                let _ = sock.send_to(d, a);
                r = t.decapsulate(None, &[], &mut out);
            }
            match r {
                TunnResult::WriteToTunnelV4(p, _) => l.nic.0.push_back(p.to_vec()),
                TunnResult::Err(e) => eprintln!("errore: {e:?}"),
                _ => {}
            }
        }
        if giro.elapsed() > Duration::from_millis(250) {
            giro = Instant::now();
            if let (TunnResult::WriteToNetwork(d), Some(a)) = (t.update_timers(&mut out), from) {
                let _ = sock.send_to(d, a);
            }
        }
        let ms = start.elapsed().as_millis() as i64;
        l.poll(ms);
        while let Some((n, ip, port)) = l.udp_recv(udp, &mut buf) {
            println!("dns dal tunnel");
            if buf[..n].windows(5).any(|w| w == b"zitto") {
                zitto = Instant::now() + Duration::from_secs(30);
                continue;
            }
            let _ = l.udp_send(udp, ip, port, &dns(&buf[..n]));
        }
        for (h, at) in &mut web {
            let s = l.tcp(*h);
            if at.is_none() && s.can_recv() {
                let n = s.recv_slice(&mut buf).unwrap();
                if buf[..n].starts_with(b"GET") {
                    println!("pagina chiesta dal tunnel");
                    *at = Some(0);
                }
            }
            if let Some(k) = at {
                if *k < page.len() && s.can_send() {
                    *k += s.send_slice(&page[*k..]).unwrap();
                }
                if *k == page.len() {
                    s.close();
                }
            }
        }
        web.retain(|w| l.tcp(w.0).state() != TcpState::Closed);
        if !web.iter().any(|w| l.tcp(w.0).state() == TcpState::Listen) {
            web.push((l.tcp_listen(80).unwrap(), None));
        }
        l.poll(ms);
        while let Some(p) = l.nic.1.pop_front() {
            if let (TunnResult::WriteToNetwork(d), Some(a)) = (t.encapsulate(&p, &mut out), from) {
                let _ = sock.send_to(d, a);
            }
        }
    }
}
