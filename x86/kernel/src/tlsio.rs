//! Connessioni sicure (https) nel kernel: rustls in modalità senza buffer sopra i socket TCP di
//! `haiku-net`. Crittografia RustCrypto (provider `rustls-rustcrypto`, ancora alfa: **da verificare**
//! prima dell'uso in produzione), radici Mozilla (`webpki-roots`), ora dall'RTC.
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::time::Duration;

use haiku_net::{block, Handle};
use rustls::client::UnbufferedClientConnection;
use rustls::pki_types::{ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{AppDataRecord, ConnectionState, EncodeError, EncryptError, UnbufferedStatus};
use rustls::{ClientConfig, RootCertStore};
use web::http::{HttpError, Stream};

use crate::{nic, rtc};

const TIMEOUT_MS: i64 = 15_000;
/// Attesa per ogni passo di una domanda DNS cifrata: un resolver sano risponde in decine di ms.
const DNS_WAIT_MS: i64 = 4_000;

#[derive(Debug)]
struct RtcTime;

impl TimeProvider for RtcTime {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(rtc::unix())))
    }
}

/// Che cosa si parla sopra TLS.
#[derive(Clone, Copy)]
pub enum Alpn {
    Web,
    /// Solo HTTP/1.1.
    Plain,
    /// DNS su TLS (RFC 7858), mai h2 verso un resolver.
    Dot,
}
static mut CONFIG: [Option<Arc<ClientConfig>>; 3] = [const { None }; 3];

/// Configurazione unica: radici Mozilla (più la CA di prova con `tls-test`), ALPN h2 e http/1.1.
fn config(alpn: Alpn) -> Result<Arc<ClientConfig>, HttpError> {
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    let slot = unsafe { &mut (*core::ptr::addr_of_mut!(CONFIG))[alpn as usize] };
    if let Some(c) = slot {
        return Ok(c.clone());
    }
    #[allow(unused_mut)]
    let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    #[cfg(any(feature = "tls-test", feature = "posta-test"))]
    roots
        .add(rustls::pki_types::CertificateDer::from(&include_bytes!("../../build/tlstest/ca.der")[..]))
        .map_err(|e| HttpError::Certificate(format!("{e:?}")))?;
    let mut c = ClientConfig::builder_with_details(Arc::new(rustls_rustcrypto::provider()), Arc::new(RtcTime))
        .with_safe_default_protocol_versions()
        .map_err(|e| HttpError::Transport(format!("{e:?}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    // ALPN: HTTP/2 se il sito lo offre (web::h2), altrimenti HTTP/1.1.
    c.alpn_protocols = match alpn {
        Alpn::Web => vec![b"h2".to_vec(), b"http/1.1".to_vec()],
        Alpn::Plain => vec![b"http/1.1".to_vec()],
        Alpn::Dot => vec![b"dot".to_vec()],
    };
    let c = Arc::new(c);
    *slot = Some(c.clone());
    Ok(c)
}

fn clock() -> i64 {
    nic::now_ms()
}

fn tls_err(e: rustls::Error) -> HttpError {
    match e {
        rustls::Error::InvalidCertificate(c) => HttpError::Certificate(format!("{c:?}")),
        other => HttpError::Transport(format!("{other:?}")),
    }
}

/// La parte TCP: scheda, socket, byte cifrati in uscita.
struct Io {
    idx: usize,
    h: Handle,
    out: Vec<u8>,
    used: usize,
    /// Attesa massima per ogni lettura/scrittura.
    wait: i64,
}

impl Io {
    fn flush(&mut self) -> Result<(), HttpError> {
        let (n, h) = (self.idx, self.h);
        let data = &self.out[..self.used];
        crate::ar9271::settle(n);
        nic::with(n, |i| block::write_all(&mut i.link, h, data, &clock, self.wait))
            .ok_or_else(|| HttpError::Transport(String::from("rete non attiva")))?
            .map_err(|e| HttpError::Transport(format!("{e:?}")))?;
        self.used = 0;
        Ok(())
    }

    /// Legge altri byte cifrati in `inc[used..]`. 0 = connessione chiusa.
    fn recv(&mut self, inc: &mut Vec<u8>, used: &mut usize) -> Result<usize, HttpError> {
        if *used == inc.len() {
            inc.resize(inc.len() * 2, 0);
        }
        let (n, h, wait) = (self.idx, self.h, self.wait);
        crate::ar9271::settle(n);
        let buf = &mut inc[*used..];
        let got = nic::with(n, |i| block::read(&mut i.link, h, buf, &clock, wait))
            .ok_or_else(|| HttpError::Transport(String::from("rete non attiva")))?
            .map_err(|e| HttpError::Transport(format!("{e:?}")))?;
        *used += got;
        Ok(got)
    }

    fn room(&mut self, need: usize) {
        if self.out.len() < self.used + need {
            self.out.resize(self.used + need, 0);
        }
    }
}

pub struct TlsStream {
    conn: UnbufferedClientConnection,
    io: Io,
    inc: Vec<u8>,
    inc_used: usize,
    plain: VecDeque<u8>,
    closed: bool,
}

impl TlsStream {
    /// Handshake sopra un socket TCP già connesso sulla scheda `idx`.
    pub fn open(host: &str, idx: usize, h: Handle, alpn: Alpn, wait: i64) -> Result<TlsStream, HttpError> {
        Self::open_with(host, config(alpn), idx, h, wait)
    }

    /// Per la posta: niente ALPN (un server che non conosce «http/1.1» rifiuterebbe).
    pub fn open_mail(host: &str, idx: usize, h: Handle) -> Result<TlsStream, HttpError> {
        let c = config(Alpn::Dot).map(|c| {
            let mut c = (*c).clone();
            c.alpn_protocols.clear();
            Arc::new(c)
        });
        Self::open_with(host, c, idx, h, 10_000)
    }

    fn open_with(host: &str, c: Result<Arc<ClientConfig>, HttpError>, idx: usize, h: Handle, wait: i64) -> Result<TlsStream, HttpError> {
        let conn = match ServerName::try_from(String::from(host)) {
            Ok(name) => c.and_then(|c| UnbufferedClientConnection::new(c, name).map_err(tls_err)),
            Err(_) => Err(HttpError::Certificate(String::from("nome host non valido"))),
        };
        let conn = match conn {
            Ok(c) => c,
            Err(e) => {
                nic::with(idx, |i| i.link.tcp_remove(h));
                return Err(e);
            }
        };
        // Da qui in poi il socket lo chiude `Drop`, anche se l'handshake fallisce.
        let mut s = TlsStream { conn, io: Io { idx, h, out: vec![0; 4096], used: 0, wait }, inc: vec![0; 16 * 1024 + 256], inc_used: 0, plain: VecDeque::new(), closed: false };
        s.run(None, false)?;
        Ok(s)
    }

    /// Quel che c'è adesso, senza aspettare. `Err` = connessione chiusa o guasta.
    pub fn poll_read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        if self.plain.is_empty() && !self.closed && nic::with(self.io.idx, |i| {
            i.link.poll(clock());
            i.link.tcp(self.io.h).recv_queue() > 0
        }) == Some(true)
        {
            // I biglietti di sessione di TLS 1.3 arrivano senza dati: allora non si aspetta altro.
            let wait = core::mem::replace(&mut self.io.wait, 0);
            let r = self.run(None, true);
            self.io.wait = wait;
            if let Err(e) = r {
                if !format!("{e:?}").contains("Timeout") {
                    return Err(e);
                }
            }
        }
        let n = buf.len().min(self.plain.len());
        for (b, v) in buf.iter_mut().zip(self.plain.drain(..n)) {
            *b = v;
        }
        let finita = n == 0 && (self.closed || nic::with(self.io.idx, |i| !i.link.tcp(self.io.h).may_recv()) == Some(true));
        if finita { Err(HttpError::Transport(String::from("connessione chiusa"))) } else { Ok(n) }
    }

    /// Fa avanzare la connessione: handshake, invio di `send`, ricezione se `need_read` e non
    /// c'è ancora testo in chiaro. Si ferma quando non c'è altro da fare.
    fn run(&mut self, mut send: Option<&[u8]>, need_read: bool) -> Result<(), HttpError> {
        loop {
            let Self { conn, io, inc, inc_used, plain, closed } = self;
            let UnbufferedStatus { mut discard, state } = conn.process_tls_records(&mut inc[..*inc_used]);
            let mut done = false;
            let mut read_more = false;
            match state.map_err(tls_err)? {
                ConnectionState::ReadTraffic(mut r) => {
                    while let Some(rec) = r.next_record() {
                        let AppDataRecord { discard: d, payload } = rec.map_err(tls_err)?;
                        discard += d;
                        plain.extend(payload);
                    }
                }
                ConnectionState::EncodeTlsData(mut e) => loop {
                    match e.encode(&mut io.out[io.used..]) {
                        Ok(n) => {
                            io.used += n;
                            break;
                        }
                        Err(EncodeError::InsufficientSize(s)) => io.room(s.required_size),
                        Err(EncodeError::AlreadyEncoded) => break,
                    }
                },
                ConnectionState::TransmitTlsData(t) => {
                    io.flush()?;
                    t.done();
                }
                ConnectionState::BlockedHandshake => read_more = true,
                ConnectionState::WriteTraffic(mut w) => {
                    if let Some(data) = send.take() {
                        loop {
                            match w.encrypt(data, &mut io.out[io.used..]) {
                                Ok(n) => {
                                    io.used += n;
                                    break;
                                }
                                Err(EncryptError::InsufficientSize(s)) => io.room(s.required_size),
                                Err(e) => return Err(HttpError::Transport(format!("{e:?}"))),
                            }
                        }
                        io.flush()?;
                    } else if need_read && plain.is_empty() && !*closed {
                        read_more = true;
                    } else {
                        done = true;
                    }
                }
                ConnectionState::PeerClosed | ConnectionState::Closed => {
                    *closed = true;
                    done = send.is_none();
                    if send.is_some() {
                        return Err(HttpError::Transport(String::from("connessione chiusa")));
                    }
                }
                _ => done = true,
            }
            if discard > 0 {
                inc.copy_within(discard..*inc_used, 0);
                *inc_used -= discard;
            }
            if read_more && io.recv(inc, inc_used)? == 0 {
                // TCP chiuso senza close_notify: per HTTP/1.0 è la fine del corpo.
                *closed = true;
                done = true;
            }
            if done {
                return Ok(());
            }
        }
    }
}

impl Stream for TlsStream {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        self.run(Some(data), false)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        if self.plain.is_empty() && !self.closed {
            self.run(None, true)?;
        }
        let n = buf.len().min(self.plain.len());
        for (b, v) in buf.iter_mut().zip(self.plain.drain(..n)) {
            *b = v;
        }
        Ok(n)
    }
    fn ready(&mut self) -> bool {
        // Un pezzo di record già arrivato non basta: serve ancora la rete, ma il resto è per strada.
        !self.plain.is_empty() || self.closed || crate::netio::readable(self.io.idx, self.io.h)
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.conn.alpn_protocol()
    }
}

impl Drop for TlsStream {
    fn drop(&mut self) {
        let (n, h) = (self.io.idx, self.io.h);
        nic::with(n, |i| i.link.tcp_remove(h));
        nic::flow_close(n);
    }
}

/// Per `netio`: avvolge un socket TCP aperto in una connessione TLS verificata.
pub fn wrap(host: &str, idx: usize, h: Handle) -> Result<Box<dyn Stream>, HttpError> {
    Ok(Box::new(TlsStream::open(host, idx, h, Alpn::Web, TIMEOUT_MS)?))
}

/// Come `wrap`, solo HTTP/1.1.
pub fn wrap_plain(host: &str, idx: usize, h: Handle) -> Result<Box<dyn Stream>, HttpError> {
    Ok(Box::new(TlsStream::open(host, idx, h, Alpn::Plain, TIMEOUT_MS)?))
}

/// Come `wrap` per il DNS su HTTPS: un server che tace si lascia dopo `DNS_WAIT_MS`, non dopo 15 s.
pub fn wrap_doh(host: &str, idx: usize, h: Handle) -> Result<Box<dyn Stream>, HttpError> {
    Ok(Box::new(TlsStream::open(host, idx, h, Alpn::Web, DNS_WAIT_MS)?))
}

/// Come `wrap`, per il DNS su TLS (porta 853).
pub fn wrap_dot(host: &str, idx: usize, h: Handle) -> Result<Box<dyn Stream>, HttpError> {
    Ok(Box::new(TlsStream::open(host, idx, h, Alpn::Dot, DNS_WAIT_MS)?))
}

/// Identità TLS del NAS: il seme resta nel pool (creato al primo uso), il certificato è
/// autofirmato e vale fino al 2049. I client devono fidarsi dell'impronta, come con SSH.
pub fn nas_identity() -> Option<haiku_servertls::Identity> {
    const FILE: &str = "/nas-tls.seed";
    let seed: [u8; 32] = match crate::kfs::read(FILE).and_then(|v| v.try_into().ok()) {
        Some(s) => s,
        None => {
            let s = crate::rng::bytes32();
            if !crate::kfs::write(FILE, &s) {
                return None;
            }
            s
        }
    };
    Some(haiku_servertls::Identity::new(seed, "haiku-server.local", 1, "261201000000Z", "491201000000Z"))
}

/// Configurazione rustls del server con l'ora dell'RTC.
pub fn nas_config(id: &haiku_servertls::Identity) -> Option<Arc<rustls::ServerConfig>> {
    id.config(Arc::new(RtcTime)).ok()
}
