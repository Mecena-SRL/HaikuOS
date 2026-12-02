//! Rete del kernel: socket TCP sopra virtio-net (crate `haiku-netstack`) e download degli
//! aggiornamenti (crate `haiku-updfetch`). Solo http: https richiede il client TLS nel kernel,
//! non ancora collegato (vedi docs/rete-aggiornamenti.md).
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use haiku_netstack::{Link, NetError, Socket, FRAME_MAX};
use haiku_updfetch::fetch;
use web::http::{Client, Connector, HttpError, Stream};

use crate::console::{put_dec, puts};
use crate::{timer, vnet};

/// Trasporto: il driver virtio-net del kernel.
struct Wire;

impl Link for Wire {
    fn send(&mut self, frame: &[u8]) -> bool {
        vnet::with_net(|n| n.send_frame(frame)).unwrap_or(false)
    }
    fn recv(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        vnet::with_net(|n| n.recv_frame(out, us)).flatten()
    }
    fn now_us(&self) -> u64 {
        timer::now_us()
    }
}

fn err(e: NetError) -> HttpError {
    HttpError::Transport(format!("{:?}", e))
}

/// Un socket TCP come flusso per `web::http::Client`.
struct KStream(Socket);

impl Stream for KStream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        self.0.send_all(&mut Wire, data).map_err(err)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        self.0.recv(&mut Wire, buf).map_err(err)
    }
}

/// Apre connessioni TCP verso un IPv4 letterale (senza DNS). Porte del client a rotazione.
struct KConnector {
    next_port: u16,
}

impl Connector for KConnector {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        if tls {
            return Err(HttpError::Certificate(String::from("TLS nel kernel non ancora collegato")));
        }
        let ip = parse_ip(host).ok_or_else(|| HttpError::Transport(String::from("serve un IPv4 letterale")))?;
        let h = vnet::with_net(|n| n.host()).flatten().ok_or_else(|| HttpError::Transport(String::from("rete non attiva")))?;
        self.next_port = if self.next_port >= 65000 { 49152 } else { self.next_port + 1 };
        let s = Socket::connect(&mut Wire, h, ip, port, self.next_port).map_err(err)?;
        Ok(Box::new(KStream(s)))
    }
}

fn parse_ip(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = s.split('.');
    for b in out.iter_mut() {
        *b = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Prova di download: manifest e immagine da `base` (http), digest verificato.
pub fn update_test(base: &str) {
    let mut client = Client::new(KConnector { next_port: 49152 });
    let m = format!("{base}/manifest.txt");
    let i = format!("{base}/haiku.img");
    match fetch(&mut client, &m, &i) {
        Ok((man, img)) => {
            puts("[ok] aggiornamento: build ");
            put_dec(man.build);
            puts(", ");
            put_dec(img.len() as u32);
            puts(" byte, SHA-256 verificato\n");
        }
        Err(e) => puts(&format!("[avviso] aggiornamento: {:?}\n", e)),
    }
}
