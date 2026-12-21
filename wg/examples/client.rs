//! Client WireGuard di prova sull'host (boringtun) per il server VPN del NAS (prova in QEMU).
//! Uso: cargo run --example client -- 127.0.0.1:51821
//! Chiavi di prova: client = [1; 32] (abbinato in HaikuNet), NAS = [5; 32]. Indirizzo nel tunnel 10.9.0.2.
//! Prova: (eco ICMP, informativo), SYN a una porta con servizio (443) e a una senza (81).
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use std::net::UdpSocket;
use std::time::{Duration, Instant};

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

const ME: [u8; 4] = [10, 9, 0, 2];
const NAS: [u8; 4] = [10, 9, 0, 1];

fn ip(proto: u8, body: &[u8]) -> Vec<u8> {
    let mut p = vec![0x45, 0, 0, 0, 0, 1, 0, 0, 64, proto, 0, 0];
    p.extend_from_slice(&ME);
    p.extend_from_slice(&NAS);
    p[2..4].copy_from_slice(&((20 + body.len()) as u16).to_be_bytes());
    let c = csum(&p[..20]);
    p[10..12].copy_from_slice(&c.to_be_bytes());
    p.extend_from_slice(body);
    p
}

fn echo() -> Vec<u8> {
    let mut b = vec![8, 0, 0, 0, 0x4b, 0x1d, 0, 1, b'h', b'i'];
    let c = csum(&b);
    b[2..4].copy_from_slice(&c.to_be_bytes());
    ip(1, &b)
}

fn syn(port: u16) -> Vec<u8> {
    let mut t = vec![0u8; 20];
    t[0..2].copy_from_slice(&40000u16.to_be_bytes());
    t[2..4].copy_from_slice(&port.to_be_bytes());
    t[4..8].copy_from_slice(&1000u32.to_be_bytes());
    t[12] = 5 << 4;
    t[13] = 2;
    t[14..16].copy_from_slice(&4096u16.to_be_bytes());
    let mut ps = Vec::new();
    ps.extend_from_slice(&ME);
    ps.extend_from_slice(&NAS);
    ps.extend_from_slice(&[0, 6]);
    ps.extend_from_slice(&20u16.to_be_bytes());
    ps.extend_from_slice(&t);
    let c = csum(&ps);
    t[16..18].copy_from_slice(&c.to_be_bytes());
    ip(6, &t)
}

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:51821".into());
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let server = PublicKey::from(&StaticSecret::from([5u8; 32]));
    let mut t = Tunn::new(StaticSecret::from([1u8; 32]), server, None, Some(25), 1, None);
    let (mut buf, mut out) = ([0u8; 2048], [0u8; 2048]);
    let (mut eco, mut s443, mut s81) = (false, false, false);
    let start = Instant::now();
    let mut sent = Instant::now() - Duration::from_secs(10);
    let sock_send = |d: &[u8]| {
        let _ = sock.send_to(d, &addr);
    };
    while start.elapsed() < Duration::from_secs(90) && !(s443 && s81) {
        if sent.elapsed() > Duration::from_secs(2) {
            sent = Instant::now();
            for p in [echo(), syn(443), syn(81)] {
                if let TunnResult::WriteToNetwork(d) = t.encapsulate(&p, &mut out) {
                    sock_send(d);
                }
            }
        }
        if let TunnResult::WriteToNetwork(d) = t.update_timers(&mut out) {
            sock_send(d);
        }
        let Ok((n, _)) = sock.recv_from(&mut buf) else { continue };
        let mut r = t.decapsulate(None, &buf[..n], &mut out);
        loop {
            match r {
                TunnResult::WriteToNetwork(d) => {
                    sock_send(d);
                    r = t.decapsulate(None, &[], &mut out);
                    continue;
                }
                TunnResult::WriteToTunnelV4(p, _) => {
                    let h = (p[0] & 15) as usize * 4;
                    match p[9] {
                        1 if p[h] == 0 => eco = true,
                        6 => match p[h + 13] {
                            0x12 if u16::from_be_bytes([p[h], p[h + 1]]) == 443 => s443 = true,
                            f if f & 4 != 0 && u16::from_be_bytes([p[h], p[h + 1]]) == 81 => s81 = true,
                            _ => {}
                        },
                        _ => {}
                    }
                }
                TunnResult::Err(e) => eprintln!("errore: {e:?}"),
                _ => {}
            }
            break;
        }
    }
    println!("eco ICMP (solo informativo): {}", if eco { "risposto" } else { "nessuna risposta" });
    println!("SYN-ACK porta 443 (servizio acceso) {}", if s443 { "OK" } else { "FALLITO" });
    println!("RST porta 81 (nessun servizio) {}", if s81 { "OK" } else { "FALLITO" });
}
