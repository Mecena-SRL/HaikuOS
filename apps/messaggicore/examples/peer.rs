//! Bob di prova sull'host (prova in QEMU `x86/scripts/test-trama.sh`).
//! Uso: cargo run --example peer -- 127.0.0.1:4650
//! Chiavi fisse: Alice (ospite) seme [1; 32], Bob (qui) seme [2; 32]. Il primo messaggio arriva come
//! datagramma «T»+busta in esadecimale (il relay finto), poi si parla nel tunnel diretto.
use haiku_messaggi::cifra::{hex, Cassaforte};
use haiku_messaggi::{Messaggi, K_SYS};
use std::net::UdpSocket;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:4650".into());
    let sock = UdpSocket::bind(&addr).expect("bind");
    let mut bob = Messaggi::new();
    bob.vault = Some(Cassaforte::new([2; 32]));
    bob.key(K_SYS | 800 << 12 | 500);
    bob.sync_min = 1;
    let mut buf = [0u8; 4096];
    let mut seen = 0usize;
    let mut re = haiku_trama::frag::Reasm::default();
    loop {
        let (n, from) = sock.recv_from(&mut buf).expect("recv");
        let d = &buf[..n];
        let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        if d.first() == Some(&b'T') {
            let Some(blob) = re.push(&d[1..]) else { continue };
            if bob.receive_wire(&hex(&blob)) {
                println!("primo messaggio ricevuto: è una richiesta, accetto");
                bob.accept();
                let alice = bob.chats[0].peer.clone();
                bob.seen_at(&alice, &from.to_string(), 1);
                bob.go(&alice);
                for c in "ricevuto".chars() {
                    bob.key(c as u32);
                }
                bob.key(13);
                for (_, _, wire) in bob.out.drain(..) {
                    let blob = haiku_messaggi::cifra::unhex(&wire).unwrap();
                    for p in haiku_trama::frag::split(2, &blob) {
                        sock.send_to([b"T".as_slice(), &p].concat().as_slice(), from).unwrap();
                    }
                }
                println!("risposto con una busta cifrata");
            }
        } else if let Some((_, sends)) = {
            println!("datagramma tipo {} lunghezza {}", d[0], d.len());
            bob.link_in_from(ms, d)
        } {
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
