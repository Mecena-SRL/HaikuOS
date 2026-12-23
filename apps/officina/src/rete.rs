//! HTTP quanto basta per scaricare, riusando la connessione. In chiaro solo l'archivio di Ubuntu: quello che
//! arriva si controlla con la sua firma (`catalogo`), non con chi lo porta. Tutto il resto in TLS.
use crate::Res;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

const TENTATIVI: u32 = 4;
const PAZIENZA: Duration = Duration::from_secs(20);
/// Un file più grande di così non si scarica.
const MAX: u64 = 4 << 30;

trait Filo: Read + Write {}
impl<T: Read + Write> Filo for T {}

#[derive(Default)]
pub struct Rete {
    /// La connessione aperta, e con chi.
    c: Option<(String, BufReader<Box<dyn Filo>>)>,
    tls: Option<Arc<rustls::ClientConfig>>,
}

/// `http`, `www.esempio.org`, 80, `/pagina`.
fn parti(url: &str) -> Res<(bool, &str, u16, &str)> {
    let (tls, r) = url.strip_prefix("https://").map(|r| (true, r)).or_else(|| url.strip_prefix("http://").map(|r| (false, r))).ok_or("L'indirizzo non è valido.")?;
    let k = r.find('/').unwrap_or(r.len());
    let (h, p) = r[..k].split_once(':').map_or(Ok((&r[..k], if tls { 443 } else { 80 })), |(h, p)| p.parse().map(|p| (h, p)).map_err(|_| "L'indirizzo non è valido."))?;
    Ok((tls, h, p, if k < r.len() { &r[k..] } else { "/" }))
}

/// Le reti con un proxy lo dicono così.
fn proxy(nome: &str) -> Option<String> {
    std::env::var(nome).ok().map(|p| p.trim_start_matches("http://").trim_end_matches('/').to_string()).filter(|p| !p.is_empty())
}

fn collega(a: &str) -> Res<TcpStream> {
    let mut last = "nome non trovato".to_string();
    for a in a.to_socket_addrs().map_err(|e| e.to_string())? {
        match TcpStream::connect_timeout(&a, PAZIENZA) {
            Ok(c) => {
                let _ = (c.set_read_timeout(Some(PAZIENZA)), c.set_write_timeout(Some(PAZIENZA)), c.set_nodelay(true));
                return Ok(c);
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

fn riga(c: &mut impl BufRead) -> Res<String> {
    let mut l = String::new();
    c.take(16384).read_line(&mut l).map_err(|e| e.to_string())?;
    if l.ends_with('\n') { Ok(l.trim_end().into()) } else { Err("risposta interrotta".into()) }
}

/// Coi server finti delle prove (`HAIKU_GITHUB`): il certificato della rete in cui si prova.
pub fn di_prova() -> String {
    std::env::var("HAIKU_GITHUB").ok().and_then(|u| Rete::default().prendi(&format!("{u}/ca"), None, |_| {}).ok()).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
}

enum Risposta {
    Fatto,
    /// Sta da un'altra parte.
    Altrove(String),
    /// Il server dice di no: riprovare non serve.
    No(u16),
}

impl Rete {
    /// Il file a `url`, lungo `len` byte se si sa; `f` riceve i byte arrivati di volta in volta. `Err(Ok(404))`: il
    /// server ha risposto di no.
    pub fn prendi(&mut self, url: &str, len: Option<u64>, mut f: impl FnMut(u64)) -> Result<Vec<u8>, Result<u16, String>> {
        if let Some(n) = len.filter(|n| *n > MAX) {
            return Err(Err(format!("Un pezzo di questo programma pesa {} MB: qui si arriva a {}.", n >> 20, MAX >> 20)));
        }
        let (mut e, mut url, mut k, mut salti) = (String::new(), url.to_string(), 0, 0);
        while k < TENTATIVI {
            let mut b = Vec::new();
            match self.prova(&url, len, &mut b, &mut f) {
                Ok(Risposta::Fatto) => return Ok(b),
                Ok(Risposta::No(n)) if n < 500 && n != 429 => return Err(Ok(n)),
                Ok(Risposta::No(n)) => e = format!("risposta {n}"),
                // Da TLS non si torna in chiaro.
                Ok(Risposta::Altrove(u)) if salti < 6 && (u.starts_with("https://") || url.starts_with("http://")) => {
                    (url, salti) = (u, salti + 1);
                    continue;
                }
                Ok(Risposta::Altrove(_)) => return Err(Err("L'indirizzo porta fuori strada.".into())),
                Err(x) => e = x,
            }
            // Si ricomincia da capo, con una connessione nuova.
            self.c = None;
            f((b.len() as u64).wrapping_neg());
            std::thread::sleep(Duration::from_millis(300 << k));
            k += 1;
        }
        Err(Err(format!("La rete non risponde ({e}).")))
    }

    fn apri(&mut self, tls: bool, host: &str, porta: u16) -> Res<Box<dyn Filo>> {
        let via = proxy(if tls { "https_proxy" } else { "http_proxy" });
        let mut c = collega(&via.clone().unwrap_or(format!("{host}:{porta}")))?;
        if !tls {
            return Ok(Box::new(c));
        }
        if via.is_some() {
            c.write_all(format!("CONNECT {host}:{porta} HTTP/1.1\r\nHost: {host}:{porta}\r\n\r\n").as_bytes()).map_err(|e| e.to_string())?;
            // Un byte alla volta: dopo la risposta comincia TLS.
            let mut r = Vec::new();
            while !r.ends_with(b"\r\n\r\n") {
                let mut b = [0];
                c.read_exact(&mut b).map_err(|e| e.to_string())?;
                r.push(b[0]);
            }
            if !r.starts_with(b"HTTP/1.1 200") && !r.starts_with(b"HTTP/1.0 200") {
                return Err("il proxy dice di no".into());
            }
        }
        let cfg = match &self.tls {
            Some(c) => c.clone(),
            None => {
                let mut r = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
                // Chi controlla il traffico della sua rete aggiunge così il suo certificato.
                let t = std::env::var("SSL_CERT_FILE").ok().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default() + &di_prova();
                for c in t.split("-----BEGIN CERTIFICATE-----").skip(1).filter_map(|c| c.split("-----END").next()) {
                    let _ = r.add(crate::catalogo::base64(c.bytes()).into());
                }
                let c = rustls::ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider())).with_safe_default_protocol_versions().map_err(|e| e.to_string())?;
                self.tls.insert(Arc::new(c.with_root_certificates(r).with_no_client_auth())).clone()
            }
        };
        let nome = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|_| "nome non valido")?;
        let s = rustls::ClientConnection::new(cfg, nome).map_err(|e| e.to_string())?;
        Ok(Box::new(rustls::StreamOwned::new(s, c)))
    }

    fn prova(&mut self, url: &str, len: Option<u64>, out: &mut Vec<u8>, f: &mut impl FnMut(u64)) -> Res<Risposta> {
        let s = |e: std::io::Error| e.to_string();
        let (tls, host, porta, path) = parti(url)?;
        let chi = format!("{tls} {host}:{porta}");
        if self.c.as_ref().is_none_or(|c| c.0 != chi) {
            self.c = None;
            self.c = Some((chi, BufReader::with_capacity(65536, self.apri(tls, host, porta)?)));
        }
        let c = &mut self.c.as_mut().ok_or("chiusa")?.1;
        // A un proxy in chiaro si dà l'indirizzo intero.
        let cosa = if !tls && proxy("http_proxy").is_some() { url } else { path };
        c.get_mut().write_all(format!("GET {cosa} HTTP/1.1\r\nHost: {host}{}\r\nUser-Agent: HaikuOS\r\nAccept: */*\r\n\r\n", if porta == if tls { 443 } else { 80 } { String::new() } else { format!(":{porta}") }).as_bytes()).map_err(s)?;
        c.get_mut().flush().map_err(s)?;
        let stato = riga(c)?;
        let (mut n, mut chiude, mut pezzi, mut dove) = (None, false, false, None);
        loop {
            let l = riga(c)?;
            match l.split_once(':').map(|(k, v)| (k.to_ascii_lowercase(), v.trim())) {
                Some((k, v)) if k == "content-length" => n = v.parse::<u64>().ok(),
                Some((k, v)) if k == "connection" => chiude = v.eq_ignore_ascii_case("close"),
                Some((k, v)) if k == "transfer-encoding" => pezzi = v.eq_ignore_ascii_case("chunked"),
                Some((k, v)) if k == "location" => dove = Some(v.to_string()),
                _ if l.is_empty() => break,
                _ => {}
            }
        }
        let codice = stato.split(' ').nth(1).and_then(|c| c.parse::<u16>().ok()).ok_or("risposta strana")?;
        if codice != 200 {
            self.c = None; // il corpo non interessa
            return Ok(match dove {
                Some(d) if (300..400).contains(&codice) && d.starts_with('/') => Risposta::Altrove(format!("{}{d}", &url[..url.len() - path.len()])),
                Some(d) if (300..400).contains(&codice) => Risposta::Altrove(d),
                _ => Risposta::No(codice),
            });
        }
        if len.is_some_and(|l| n.is_some_and(|n| l != n)) || n.is_some_and(|n| n > MAX) {
            return Err("lunghezza sbagliata".into());
        }
        out.try_reserve_exact(n.unwrap_or(0) as usize).map_err(|_| "memoria finita")?;
        loop {
            // Con `chunked` ogni pezzo dice quanto è lungo; senza misura si legge fino alla fine.
            let fine = if pezzi {
                let k = u64::from_str_radix(riga(c)?.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "pezzo sbagliato")?;
                out.len() as u64 + k
            } else {
                n.unwrap_or(MAX)
            };
            if fine > MAX {
                return Err("troppo grande".into());
            }
            let prima = out.len() as u64;
            while (out.len() as u64) < fine {
                let b = c.fill_buf().map_err(s)?;
                if b.is_empty() {
                    if n.is_none() && !pezzi {
                        break;
                    }
                    return Err("connessione caduta".into());
                }
                let k = b.len().min(fine as usize - out.len());
                out.extend_from_slice(&b[..k]);
                c.consume(k);
                f(k as u64);
            }
            if pezzi {
                riga(c)?;
            }
            if !pezzi || fine == prima {
                break;
            }
        }
        if chiude || n.is_none() && !pezzi {
            self.c = None;
        }
        Ok(Risposta::Fatto)
    }
}
