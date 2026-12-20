//! Bob di prova sull'host (prova in QEMU `x86/scripts/test-trama.sh`).
//! Uso: cargo run --example peer -- 127.0.0.1:4650 127.0.0.1:4651
//! Chiavi fisse: Alice (ospite) seme [1; 32], Bob (qui) seme [2; 32]. Il primo messaggio arriva dal
//! relay vero (`trama/examples/relay.rs`), Bob risponde dal relay, poi si parla nel tunnel diretto.
use haiku_messaggi::cifra::{hex, unhex, Cassaforte};
use haiku_messaggi::relayc::Client;
use haiku_messaggi::{Messaggi, K_SYS};
use std::net::UdpSocket;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn main() {
    let mut args = std::env::args().skip(1);
    let addr = args.next().unwrap_or_else(|| "127.0.0.1:4650".into());
    let relay = args.next().unwrap_or_else(|| "127.0.0.1:4651".into());
    let sock = UdpSocket::bind(&addr).expect("bind");
    sock.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    let rs = UdpSocket::bind("0.0.0.0:0").expect("bind relay");
    rs.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    let mut bob = Messaggi::new();
    bob.vault = Some(Cassaforte::new([2; 32]));
    bob.key(K_SYS | 800 << 12 | 500);
    bob.sync_min = 1;
    let mut cl = Client::default();
    let mut buf = [0u8; 4096];
    let mut seen = 0usize;
    loop {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let (ms, now_s) = (now.as_millis() as u64, now.as_secs() - 946_684_800);
        if let Some(g) = cl.poll(bob.vault.as_ref().unwrap(), now_s, 3) {
            rs.send_to(&g, &relay).unwrap();
        }
        if let Ok((n, _)) = rs.recv_from(&mut buf) {
            if let Some(blob) = cl.recv(&buf[..n]) {
                if bob.receive_wire(&hex(&blob)) {
                    println!("primo messaggio ricevuto dal relay: è una richiesta, accetto");
                    bob.accept();
                    let alice = bob.chats[0].peer.clone();
                    // Dove sta Alice non si sa dal relay: ci risponde il tunnel quando lei apre la finestra.
                    bob.seen_at(&alice, "10.0.2.15:4650", 1);
                    bob.go(&alice);
                    for c in "ricevuto".chars() {
                        bob.key(c as u32);
                    }
                    bob.key(13);
                    for (_, to, wire) in bob.out.drain(..) {
                        let (mb, blob) = (unhex(&to).unwrap(), unhex(&wire).unwrap());
                        for d in cl.put(mb.try_into().unwrap(), &blob) {
                            rs.send_to(&d, &relay).unwrap();
                        }
                    }
                    println!("risposto dal relay con una busta cifrata");
                }
            }
        }
        let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
        let d = &buf[..n];
        println!("datagramma tipo {} lunghezza {}", d[0], d.len());
        if let Some((_, sends)) = bob.link_in_from(ms, d) {
            println!("  -> {} risposte", sends.len());
            for s in sends {
                sock.send_to(&s, from).unwrap();
            }
            let total: usize = bob.chats.iter().map(|c| c.msgs.len()).sum();
            if total > seen {
                seen = total;
                let last = bob.chats[0].msgs.last().unwrap();
                println!("DIRETTO: {}", last.text);
            }
        }
    }
}
