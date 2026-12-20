//! Nodo Fantasma: `cargo run --release --example nodo <seme-decimale> [porta]`.
//! Apre il suo strato di ogni cella e la passa: al nodo dopo (cella nuova, stessa lunghezza) o,
//! se è l'ultimo, manda il datagramma dentro (ip(4) porta(2) datagramma) al relay.
use haiku_trama::fantasma::{peel, Peeled, CELL};
use haiku_trama::Identity;
use std::net::UdpSocket;

fn main() -> std::io::Result<()> {
    let mut a = std::env::args().skip(1);
    let seed: u8 = a.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let port: u16 = a.next().and_then(|s| s.parse().ok()).unwrap_or(4660);
    let me = Identity::new([seed; 32]);
    let sock = UdpSocket::bind(("0.0.0.0", port))?;
    eprintln!("nodo {seed} su {port}, chiave {}", haiku_messaggi_hex(&me.public().agree));
    let mut buf = [0u8; 2048];
    let mut n = 0u64;
    loop {
        let (len, _) = sock.recv_from(&mut buf)?;
        if len != CELL {
            continue;
        }
        n += 1;
        let mut rnd = [0u8; 32];
        rnd[..8].copy_from_slice(&n.to_le_bytes());
        rnd[8] = seed;
        rnd[16..24].copy_from_slice(&std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos().to_le_bytes()[..8]);
        match peel(&me, &buf[..len], &rnd) {
            Ok(Peeled::Forward { next, cell }) => {
                sock.send_to(&cell, (std::net::Ipv4Addr::from(next.0), next.1))?;
            }
            Ok(Peeled::Deliver(p)) if p.len() > 6 => {
                let to = (std::net::Ipv4Addr::new(p[0], p[1], p[2], p[3]), u16::from_le_bytes([p[4], p[5]]));
                sock.send_to(&p[6..], to)?;
            }
            _ => {}
        }
    }
}

fn haiku_messaggi_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
