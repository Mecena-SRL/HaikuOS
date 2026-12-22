//! HTTP quanto basta per scaricare da un archivio di pacchetti, riusando la connessione. Niente TLS: quello
//! che arriva si controlla con la firma di Ubuntu (`catalogo`), non con chi lo porta.
use crate::Res;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const SITO: &str = "archive.ubuntu.com";
const TENTATIVI: u32 = 4;
const PAZIENZA: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Rete {
    c: Option<BufReader<TcpStream>>,
}

impl Rete {
    /// Il file `path` dell'archivio, lungo `len` byte se si sa; `f` riceve i byte arrivati di volta in volta.
    pub fn prendi(&mut self, path: &str, len: Option<u64>, mut f: impl FnMut(u64)) -> Res<Vec<u8>> {
        let mut e = String::new();
        for k in 0..TENTATIVI {
            let mut b = Vec::new();
            match self.prova(path, len, &mut b, &mut f) {
                Ok(()) => return Ok(b),
                Err(x) => e = x,
            }
            // Si ricomincia da capo, con una connessione nuova.
            self.c = None;
            f((b.len() as u64).wrapping_neg());
            std::thread::sleep(Duration::from_millis(300 << k));
        }
        Err(format!("La rete non risponde ({e})."))
    }

    fn prova(&mut self, path: &str, len: Option<u64>, out: &mut Vec<u8>, f: &mut impl FnMut(u64)) -> Res<()> {
        let s = |e: std::io::Error| e.to_string();
        // Le reti con un proxy lo dicono così.
        let proxy = std::env::var("http_proxy").ok().map(|p| p.trim_start_matches("http://").trim_end_matches('/').to_string()).filter(|p| !p.is_empty());
        if self.c.is_none() {
            let a = proxy.clone().unwrap_or(format!("{SITO}:80"));
            let mut last = "nome non trovato".to_string();
            for a in a.to_socket_addrs().map_err(s)? {
                match TcpStream::connect_timeout(&a, PAZIENZA) {
                    Ok(c) => {
                        let _ = (c.set_read_timeout(Some(PAZIENZA)), c.set_write_timeout(Some(PAZIENZA)), c.set_nodelay(true));
                        self.c = Some(BufReader::with_capacity(65536, c));
                        break;
                    }
                    Err(e) => last = e.to_string(),
                }
            }
            if self.c.is_none() {
                return Err(last);
            }
        }
        let c = self.c.as_mut().ok_or("chiusa")?;
        let base = if proxy.is_some() { format!("http://{SITO}") } else { String::new() };
        c.get_mut().write_all(format!("GET {base}/ubuntu/{path} HTTP/1.1\r\nHost: {SITO}\r\nUser-Agent: HaikuOS\r\n\r\n").as_bytes()).map_err(s)?;
        let mut riga = || -> Res<String> {
            let mut l = String::new();
            c.by_ref().take(8192).read_line(&mut l).map_err(s)?;
            if l.ends_with('\n') { Ok(l.trim_end().into()) } else { Err("risposta interrotta".into()) }
        };
        let stato = riga()?;
        let (mut n, mut chiude) = (None, false);
        loop {
            let l = riga()?.to_ascii_lowercase();
            match l.split_once(':').map(|(k, v)| (k, v.trim())) {
                Some(("content-length", v)) => n = v.parse::<u64>().ok(),
                Some(("connection", "close")) => chiude = true,
                _ if l.is_empty() => break,
                _ => {}
            }
        }
        if stato.split(' ').nth(1) != Some("200") {
            return Err(stato);
        }
        let n = n.ok_or("risposta senza lunghezza")?;
        if len.is_some_and(|l| l != n) || n > 1 << 30 {
            return Err("lunghezza sbagliata".into());
        }
        out.try_reserve_exact(n as usize).map_err(|_| "memoria finita")?;
        while (out.len() as u64) < n {
            let b = c.fill_buf().map_err(s)?;
            if b.is_empty() {
                return Err("connessione caduta".into());
            }
            let k = b.len().min(n as usize - out.len());
            out.extend_from_slice(&b[..k]);
            c.consume(k);
            f(k as u64);
        }
        if chiude {
            self.c = None;
        }
        Ok(())
    }
}
