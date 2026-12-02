//! Peer WireGuard di prova sull'host (boringtun): risponde ai ping dentro il tunnel.
//! Uso: cargo run --example peer -- 127.0.0.1:51820
//! Chiavi fisse di prova: host = [1; 32], ospite = [2; 32], PSK = [9; 32]. Indirizzo nel tunnel 10.9.0.1.
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use std::net::UdpSocket;

fn csum(d: &[u8]) -> u16 {
    let mut s = 0u32;
    for c in d.chunks(2) {
        s += u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]) as u32;
    }
    while s >> 16 != 0 {
        s = (s & 0xffff) + (s >> 16);
    }
    !(s as u16)
}

/// Eco ICMP: scambia gli indirizzi e cambia il tipo in risposta.
fn echo_reply(p: &[u8]) -> Option<Vec<u8>> {
    let h = ((p.first()? & 15) * 4) as usize;
    if p.len() < h + 8 || p[9] != 1 || p[h] != 8 {
        return None;
    }
    let mut r = p.to_vec();
    r[12..16].copy_from_slice(&p[16..20]);
    r[16..20].copy_from_slice(&p[12..16]);
    r[10..12].copy_from_slice(&[0, 0]);
    let c = csum(&r[..h]);
    r[10..12].copy_from_slice(&c.to_be_bytes());
    r[h] = 0;
    r[h + 2..h + 4].copy_from_slice(&[0, 0]);
    let c = csum(&r[h..]);
    r[h + 2..h + 4].copy_from_slice(&c.to_be_bytes());
    Some(r)
}

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:51820".into());
    let sock = UdpSocket::bind(&addr).expect("bind");
    let peer = PublicKey::from(&StaticSecret::from([2u8; 32]));
    let mut t = Tunn::new(StaticSecret::from([1u8; 32]), peer, Some([9; 32]), None, 1, None);
    let (mut buf, mut out) = ([0u8; 2048], [0u8; 2048]);
    loop {
        let (n, from) = sock.recv_from(&mut buf).expect("recv");
        let mut r = t.decapsulate(Some(from.ip()), &buf[..n], &mut out);
        loop {
            match r {
                TunnResult::WriteToNetwork(d) => {
                    let _ = sock.send_to(d, from);
                    // Svuota la coda di boringtun.
                    r = t.decapsulate(None, &[], &mut out);
                    continue;
                }
                TunnResult::WriteToTunnelV4(p, _) => {
                    if let Some(rep) = echo_reply(p) {
                        println!("ping dal tunnel, rispondo");
                        let mut o = [0u8; 2048];
                        if let TunnResult::WriteToNetwork(d) = t.encapsulate(&rep, &mut o) {
                            let _ = sock.send_to(d, from);
                        }
                    }
                }
                TunnResult::Err(e) => eprintln!("errore: {e:?}"),
                _ => {}
            }
            break;
        }
    }
}
