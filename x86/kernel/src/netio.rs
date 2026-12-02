//! Rete del kernel: client HTTP sopra i socket TCP di `haiku-net` (smoltcp) e download degli
//! aggiornamenti (crate `haiku-updfetch`). Solo http: https richiede il client TLS nel kernel,
//! non ancora collegato (vedi docs/rete-architettura.md).
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use haiku_net::{block, Handle, NetError};
use haiku_updfetch::fetch;
use web::http::{Client, Connector, HttpError, Stream};

use crate::console::{put_dec, puts};
use crate::nic;

const TIMEOUT_MS: i64 = 15_000;

fn err(e: NetError) -> HttpError {
    HttpError::Transport(format!("{:?}", e))
}

fn clock() -> i64 {
    nic::now_ms()
}

fn no_net() -> HttpError {
    HttpError::Transport(String::from("rete non attiva"))
}

/// Un socket TCP come flusso per `web::http::Client`. Resta sulla scheda dove è nato:
/// se cambia la rete predefinita, le connessioni aperte non si spostano.
struct KStream(usize, Handle);

impl Stream for KStream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        let (n, h) = (self.0, self.1);
        nic::with(n, |i| block::write_all(&mut i.link, h, data, &clock, TIMEOUT_MS)).ok_or_else(no_net)?.map_err(err)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let (n, h) = (self.0, self.1);
        nic::with(n, |i| block::read(&mut i.link, h, buf, &clock, TIMEOUT_MS)).ok_or_else(no_net)?.map_err(err)
    }
}

impl Drop for KStream {
    fn drop(&mut self) {
        let (n, h) = (self.0, self.1);
        nic::with(n, |i| i.link.tcp_remove(h));
    }
}

/// Porta locale dell'ultima connessione del browser della scrivania.
static mut DESK_PORT: u16 = 40000;

/// Rete per il browser della scrivania (`haiku_desk::apps::web::set_net`): stesse regole di
/// `KConnector`, porte locali 40000..48999 per non incrociare gli aggiornamenti.
pub fn desk_connect(host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
    // SAFETY: un solo core, chiamata solo dal ciclo della scrivania.
    let p = unsafe {
        DESK_PORT = if DESK_PORT >= 48999 { 40000 } else { DESK_PORT + 1 };
        DESK_PORT
    };
    KConnector { next_port: p - 1 }.connect(host, port, tls)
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
        self.next_port = if self.next_port >= 65000 { 49152 } else { self.next_port + 1 };
        let local = self.next_port;
        let n = nic::uplink().ok_or_else(no_net)?;
        let h = nic::with(n, |i| -> Result<Handle, NetError> {
            let h = i.link.tcp_connect(ip, port, local)?;
            if let Err(e) = block::established(&mut i.link, h, &clock, TIMEOUT_MS) {
                i.link.tcp_remove(h);
                return Err(e);
            }
            Ok(h)
        })
        .ok_or_else(no_net)?
        .map_err(err)?;
        Ok(Box::new(KStream(n, h)))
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

/// Prova di download: manifest e immagine da `base` (http), firma e digest verificati.
/// La feature `net-test` accetta la chiave di prova; altrimenti serve `HAIKU_RELEASE_PUBKEY`.
pub fn update_test(base: &str) {
    let key = if cfg!(feature = "net-test") { Some(haiku_updfetch::test_key()) } else { haiku_updfetch::release_key() };
    let Some(key) = key else {
        puts("[avviso] aggiornamento: nessuna chiave di rilascio, aggiornamenti disattivati\n");
        return;
    };
    let mut client = Client::new(KConnector { next_port: 49152 });
    let m = format!("{base}/manifest.txt");
    let i = format!("{base}/haiku.img");
    match fetch(&mut client, &m, &i, &key, 0) {
        Ok((man, img)) => {
            puts("[ok] aggiornamento: build ");
            put_dec(man.build);
            puts(", ");
            put_dec(img.len() as u32);
            puts(" byte, firma e SHA-256 verificati\n");
        }
        Err(e) => puts(&format!("[avviso] aggiornamento: {:?}\n", e)),
    }
}
