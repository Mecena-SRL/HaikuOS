//! TLS sopra un flusso che non aspetta: rustls senza buffer, un passo alla volta.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use rustls::client::UnbufferedClientConnection;
use rustls::pki_types::ServerName;
use rustls::unbuffered::{AppDataRecord, ConnectionState, UnbufferedStatus};
use rustls::ClientConfig;
use web::http::{HttpError, Stream};

/// Quanto testo porta al massimo un record, e quanto posto vuole in più da cifrato.
const RECORD: usize = 16 << 10;
const EXTRA: usize = 1 << 10;

pub struct Tls {
    io: Box<dyn Stream>,
    conn: UnbufferedClientConnection,
    /// Byte arrivati e non ancora letti: `inc[at..end]`.
    inc: Vec<u8>,
    at: usize,
    end: usize,
    /// Byte da mandare, da `sent` in poi.
    out: Vec<u8>,
    sent: usize,
    /// Testo che nessuno ha ancora preso, da `taken` in poi.
    plain: Vec<u8>,
    taken: usize,
    /// Il flusso sotto è pronto; la stretta di mano è finita; dall'altra parte non arriva più niente.
    up: bool,
    open: bool,
    closed: bool,
}

fn fail(e: rustls::Error) -> HttpError {
    match e {
        rustls::Error::InvalidCertificate(c) => HttpError::Certificate(format!("{c:?}")),
        e => HttpError::Transport(format!("{e:?}")),
    }
}

/// Scrive in fondo a `out`.
fn put<E: core::fmt::Debug>(out: &mut Vec<u8>, f: impl FnOnce(&mut [u8]) -> Result<usize, E>) -> Result<(), HttpError> {
    let n = out.len();
    out.resize(n + RECORD + EXTRA, 0);
    let k = f(&mut out[n..]).map_err(|e| HttpError::Transport(format!("{e:?}")))?;
    out.truncate(n + k);
    Ok(())
}

impl Tls {
    /// `host` è il nome che il certificato deve avere.
    pub fn new(host: &str, io: Box<dyn Stream>, config: Arc<ClientConfig>) -> Result<Self, HttpError> {
        let name = ServerName::try_from(String::from(host)).map_err(|_| HttpError::Certificate("nome host non valido".into()))?;
        let conn = UnbufferedClientConnection::new(config, name).map_err(fail)?;
        Ok(Self { io, conn, inc: alloc::vec![0; 2 * RECORD], at: 0, end: 0, out: Vec::new(), sent: 0, plain: Vec::new(), taken: 0, up: false, open: false, closed: false })
    }

    /// Manda quello che è pronto; vero se non resta niente.
    fn flush(&mut self) -> Result<bool, HttpError> {
        while self.sent < self.out.len() {
            match self.io.send(&self.out[self.sent..])? {
                0 => return Ok(false),
                n => self.sent += n,
            }
        }
        self.out.clear();
        self.sent = 0;
        Ok(true)
    }

    /// Prende altri byte; falso se per ora non ce ne sono.
    fn more(&mut self) -> Result<bool, HttpError> {
        if self.at > 0 && (self.at == self.end || self.end == self.inc.len()) {
            self.inc.copy_within(self.at..self.end, 0);
            (self.at, self.end) = (0, self.end - self.at);
        }
        if self.end == self.inc.len() {
            // un messaggio più lungo di così: rustls ne accetta fino a 64 KB
            self.inc.resize(self.end * 2, 0);
        }
        let n = self.io.recv(&mut self.inc[self.end..])?;
        self.end += n.unwrap_or(0);
        // chiuso senza salutare: per HTTP/1.0 è la fine del corpo
        self.closed |= n == Some(0);
        Ok(n.is_some())
    }

    /// Va avanti finché può: legge finché non ha del testo, o cifra e manda `send`.
    fn run(&mut self, mut send: Option<&[u8]>) -> Result<(), HttpError> {
        let sending = send.is_some();
        loop {
            let UnbufferedStatus { mut discard, state } = self.conn.process_tls_records(&mut self.inc[self.at..self.end]);
            // c'è altro da fare coi byte che ci sono
            let mut on = true;
            match state.map_err(fail)? {
                ConnectionState::ReadTraffic(mut r) => {
                    while let Some(rec) = r.next_record() {
                        let AppDataRecord { discard: d, payload } = rec.map_err(fail)?;
                        discard += d;
                        self.plain.extend_from_slice(payload);
                    }
                }
                ConnectionState::EncodeTlsData(mut e) => put(&mut self.out, |o| e.encode(o))?,
                ConnectionState::TransmitTlsData(t) => t.done(),
                ConnectionState::PeerClosed => self.closed = true,
                ConnectionState::WriteTraffic(mut w) => {
                    self.open = true;
                    match send.take() {
                        Some(data) => put(&mut self.out, |o| w.encrypt(data, o))?,
                        None => on = false,
                    }
                }
                _ => on = false,
            }
            self.at += discard;
            if on {
                continue;
            }
            self.flush()?;
            if sending || !self.plain.is_empty() || self.closed || !self.more()? {
                return if send.is_some() || self.closed && !self.open { Err(HttpError::UnexpectedEof) } else { Ok(()) };
            }
        }
    }

    /// Il testo da prendere; se non ce n'è guarda se ne è arrivato.
    fn fill(&mut self) -> Result<&[u8], HttpError> {
        if self.taken == self.plain.len() {
            self.plain.clear();
            self.taken = 0;
            if !self.closed {
                self.run(None)?;
            }
        }
        Ok(&self.plain[self.taken..])
    }
}

impl Stream for Tls {
    fn ready(&mut self) -> Result<bool, HttpError> {
        self.up = self.up || self.io.ready()?;
        if self.up && !self.open {
            self.run(None)?;
        }
        Ok(self.open)
    }
    fn send(&mut self, data: &[u8]) -> Result<usize, HttpError> {
        if data.is_empty() || !self.flush()? {
            return Ok(0);
        }
        let n = data.len().min(RECORD);
        self.run(Some(&data[..n]))?;
        Ok(n)
    }
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        let t = self.fill()?;
        let n = buf.len().min(t.len());
        buf[..n].copy_from_slice(&t[..n]);
        self.taken += n;
        Ok((n > 0 || self.closed).then_some(n))
    }
    fn quiet(&mut self) -> bool {
        self.fill().is_ok_and(|t| t.is_empty()) && !self.closed
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.conn.alpn_protocol()
    }
}
