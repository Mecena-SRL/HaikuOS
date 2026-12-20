//! Relay di Trama come programma: `cargo run --release --example relay [porta]` (predefinita 4651).
//! Tiene le buste sigillate nelle cassette (14 giorni) e le dà a chi le ritira con la richiesta firmata.
use haiku_trama::relay::Relay;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::net::UdpSocket;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() -> std::io::Result<()> {
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(4651);
    let sock = UdpSocket::bind(("0.0.0.0", port))?;
    let mut relay = Relay::default();
    let mut buf = [0u8; 2048];
    eprintln!("relay in ascolto su {port}");
    loop {
        let (n, from) = sock.recv_from(&mut buf)?;
        // Orologio di Trama: secondi dal 1/1/2000, come la scrivania.
        let now_min = ((SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 946_684_800) / 60) as u32;
        let mut h = DefaultHasher::new();
        from.hash(&mut h);
        for r in relay.serve(h.finish(), now_min, &buf[..n]) {
            sock.send_to(&r, from)?;
        }
        if buf[0] == b'P' {
            eprintln!("buste in attesa: {}", relay.waiting());
        }
    }
}
