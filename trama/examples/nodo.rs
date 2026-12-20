//! Nodo Fantasma: `cargo run --release --example nodo <seme-decimale> [porta]`.
//! Apre il suo strato di ogni cella e la passa al nodo dopo (dopo un ritardo casuale); l'ultimo
//! manda il datagramma al relay e rimanda le risposte lungo la stessa strada.
use haiku_trama::fantasma::{Node, NodeOut, CELL, TOKEN};
use haiku_trama::Identity;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn rnd() -> [u8; 32] {
    let mut r = [0u8; 32];
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    r[..16].copy_from_slice(&t.to_le_bytes());
    // Un po' di casualità del sistema (nessuna dipendenza: /dev/urandom).
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut r[16..]);
    }
    r
}

fn addr(ep: ([u8; 4], u16)) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::from(ep.0), ep.1))
}

fn delay() -> Duration {
    Duration::from_millis(u64::from(rnd()[0]) * 6) // 0-1,5 s
}

fn main() -> std::io::Result<()> {
    let mut a = std::env::args().skip(1);
    let seed: u8 = a.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let port: u16 = a.next().and_then(|s| s.parse().ok()).unwrap_or(4660);
    let me = Identity::new([seed; 32]);
    let sock = Arc::new(UdpSocket::bind(("0.0.0.0", port))?);
    let node = Arc::new(Mutex::new(Node::default()));
    eprintln!("nodo {seed} su {port}, chiave {}", me.public().agree.iter().map(|x| format!("{x:02x}")).collect::<String>());
    let mut buf = [0u8; 2048];
    loop {
        let (len, from) = sock.recv_from(&mut buf)?;
        let SocketAddr::V4(from4) = from else { continue };
        let now_s = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let dg = buf[..len].to_vec();
        if dg.first() == Some(&b'r') {
            // Risposta dal nodo dopo: torna indietro con un po' di ritardo.
            if let Some((to, out)) = node.lock().unwrap().on_reply(&dg, now_s) {
                let s = sock.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(delay());
                    let _ = s.send_to(&out, addr(to));
                });
            }
            continue;
        }
        if len != CELL + TOKEN {
            continue;
        }
        let out = node.lock().unwrap().on_cell(&me, (from4.ip().octets(), from4.port()), &dg, now_s, &rnd());
        match out {
            NodeOut::Forward { to, dg } => {
                let s = sock.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(delay());
                    let _ = s.send_to(&dg, addr(to));
                });
            }
            NodeOut::Exit { to, dg, route } => {
                // Un socket per richiesta: le risposte del relay sono di chi ha chiesto.
                let s2 = sock.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(delay());
                    let Ok(out) = UdpSocket::bind("0.0.0.0:0") else { return };
                    let _ = out.set_read_timeout(Some(Duration::from_millis(1500)));
                    if out.send_to(&dg, addr(to)).is_err() {
                        return;
                    }
                    let mut b = [0u8; 2048];
                    while let Ok((l, _)) = out.recv_from(&mut b) {
                        let (to, back) = Node::back(&route, &b[..l]);
                        std::thread::sleep(delay());
                        let _ = s2.send_to(&back, addr(to));
                    }
                });
            }
            NodeOut::Drop => {}
        }
    }
}
