//! Prova del relay nel kernel (QEMU `x86/scripts/test-relay.sh`): lascia una busta nella cassetta
//! di Bob e la ritira con la richiesta firmata. Uso: relaycheck 127.0.0.1:4651
use haiku_messaggi::cifra::Cassaforte;
use haiku_messaggi::relayc::Client;
use std::net::UdpSocket;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn main() {
    let relay = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:4651".into());
    let s = UdpSocket::bind("0.0.0.0:0").unwrap();
    s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let bob = Cassaforte::new([2; 32]);
    let mut cl = Client::default();
    let blob: Vec<u8> = (0..1500u32).map(|i| (i * 7) as u8).collect();
    let now_s = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 946_684_800;
    let mut buf = [0u8; 2048];
    // Aspetta che il kernel sia pronto: ritenta finché il relay risponde alla richiesta (E).
    for _ in 0..120 {
        s.send_to(&bob.get_request((now_s() / 60) as u32), &relay).unwrap();
        if s.recv_from(&mut buf).is_ok() {
            break;
        }
    }
    for d in cl.put(bob.mailbox(), &blob) {
        s.send_to(&d, &relay).unwrap();
    }
    std::thread::sleep(Duration::from_millis(500));
    s.send_to(&bob.get_request((now_s() / 60) as u32), &relay).unwrap();
    for _ in 0..10 {
        let Ok((n, _)) = s.recv_from(&mut buf) else { continue };
        if let Some(b) = cl.recv(&buf[..n]) {
            println!("{}", if b == blob { "RITIRATA: la busta è uguale" } else { "RITIRATA: diversa!" });
            return;
        }
    }
    println!("NESSUNA busta ritirata");
}
