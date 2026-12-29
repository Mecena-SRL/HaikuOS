//! Un telefono minimo sull'host, per provare contro un server vero (`sip/prova.sh`):
//! `prova server:porta utente password [numero]`. Senza numero aspetta una chiamata e risponde.
//! Manda un fischio a 1 kHz, conta la voce che torna, riattacca dopo 3 secondi.
use haiku_sip::{rtp, Conto, Evento, Sip};
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let server: SocketAddr = a[0].parse().expect("ip:porta");
    let conto = Conto { server: a[0].clone(), utente: a[1].clone(), password: a[2].clone() };
    let presa = |p| {
        let s = UdpSocket::bind(("127.0.0.1", p)).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        s
    };
    let (s, v) = (presa(0), presa(0));
    let inizio = Instant::now();
    let mut sip = Sip::new(conto, ([127, 0, 0, 1], s.local_addr().unwrap().port()), v.local_addr().unwrap().port(), std::process::id() as u64 * 7919);
    sip.registra();
    let (mut media, mut su, mut voce, mut forte, mut rtp, mut pross) = (None, None, 0, 0, rtp::Rtp::new(99), 0);
    let mut b = [0u8; 4096];
    while inizio.elapsed() < Duration::from_secs(20) {
        let ora = inizio.elapsed().as_millis() as u64;
        sip.tick(ora);
        for m in std::mem::take(&mut sip.fuori) {
            s.send_to(m.as_bytes(), server).unwrap();
        }
        if let Ok(n) = s.recv(&mut b) {
            sip.ricevi(std::str::from_utf8(&b[..n]).unwrap_or(""));
        }
        for e in std::mem::take(&mut sip.eventi) {
            println!("evento: {e:?}");
            match e {
                Evento::Registrato if a.len() > 3 => assert!(sip.chiama(&a[3])),
                Evento::Squilla(_) => sip.rispondi(),
                Evento::Risposto(m) => (media, su) = (Some(m), Some(ora)),
                Evento::Chiuso(perche) => {
                    println!("fine: {perche} voce={voce} forte={forte}");
                    std::process::exit(!perche.is_empty() as i32);
                }
                Evento::Fallito(_) => std::process::exit(1),
                _ => {}
            }
        }
        // A metà chiamata, un secondo d'attesa: il centralino deve accettarla e la voce riprendere.
        if let Some(t) = su.filter(|_| a.len() > 3) {
            sip.attesa((t + 1000..t + 2000).contains(&ora));
        }
        if let (Some(m), Some(t)) = (media, su) {
            while pross <= ora {
                let f: Vec<i16> = (0..rtp::PASSO).map(|i| [0, 8000, 0, -8000][i % 4] * 1).collect();
                let dove = SocketAddr::from((m.ip, m.porta));
                v.send_to(&rtp.voce(&f, m.a), dove).unwrap();
                pross = if pross == 0 { ora + 20 } else { pross + 20 };
            }
            while let Ok(n) = v.recv(&mut b) {
                if let Some(x) = rtp::ascolta(&b[..n]) {
                    voce += 1;
                    forte += x.iter().any(|&x| x > 4000) as u32;
                }
            }
            if a.len() > 3 && ora > t + 3000 {
                sip.chiudi();
                for m in std::mem::take(&mut sip.fuori) {
                    s.send_to(m.as_bytes(), server).unwrap();
                }
                println!("chiusa: voce={voce} forte={forte}");
                std::process::exit((forte < 50) as i32);
            }
        }
    }
    println!("tempo scaduto");
    std::process::exit(1);
}
