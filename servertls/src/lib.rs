#![no_std]
extern crate alloc;

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use ed25519_dalek::{Signer, SigningKey};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::time_provider::TimeProvider;
use rustls::ServerConfig;

/// Identità del NAS: chiave Ed25519 (dal generatore casuale del kernel) e certificato autofirmato.
pub struct Identity {
    pub cert: Vec<u8>,
    pub key_pkcs8: Vec<u8>,
}

fn tlv(tag: u8, body: &[u8], out: &mut Vec<u8>) {
    out.push(tag);
    let n = body.len();
    if n < 128 {
        out.push(n as u8);
    } else if n < 256 {
        out.extend_from_slice(&[0x81, n as u8]);
    } else {
        out.extend_from_slice(&[0x82, (n >> 8) as u8, n as u8]);
    }
    out.extend_from_slice(body);
}

fn seq(parts: &[&[u8]]) -> Vec<u8> {
    let body: Vec<u8> = parts.iter().flat_map(|p| p.iter().copied()).collect();
    let mut o = Vec::new();
    tlv(0x30, &body, &mut o);
    o
}

const ED25519: [u8; 5] = [0x06, 0x03, 0x2b, 0x65, 0x70];

fn name(cn: &str) -> Vec<u8> {
    let mut utf = Vec::new();
    tlv(0x0c, cn.as_bytes(), &mut utf);
    let atv = seq(&[&[0x06, 0x03, 0x55, 0x04, 0x03], &utf]);
    let mut set = Vec::new();
    tlv(0x31, &atv, &mut set);
    seq(&[&set])
}

impl Identity {
    /// `seed`: 32 byte casuali; `host`: nome del NAS (es. "haiku-server.local");
    /// `serial`: numero diverso per ogni certificato; date in formato `AAMMGGoommssZ`.
    pub fn new(seed: [u8; 32], host: &str, serial: u8, not_before: &str, not_after: &str) -> Identity {
        let sk = SigningKey::from_bytes(&seed);
        let pk = sk.verifying_key().to_bytes();
        let alg = seq(&[&ED25519]);
        let mut spki_bits = Vec::new();
        let mut bits = alloc::vec![0u8];
        bits.extend_from_slice(&pk);
        tlv(0x03, &bits, &mut spki_bits);
        let spki = seq(&[&alg, &spki_bits]);
        let mut ver = Vec::new();
        tlv(0xa0, &[0x02, 0x01, 0x02], &mut ver);
        let ser = [0x02, 0x01, serial & 0x7f];
        let (mut nb, mut na) = (Vec::new(), Vec::new());
        tlv(0x17, not_before.as_bytes(), &mut nb);
        tlv(0x17, not_after.as_bytes(), &mut na);
        let validity = seq(&[&nb, &na]);
        let n = name(host);
        // SAN: dNSName
        let mut dns = Vec::new();
        tlv(0x82, host.as_bytes(), &mut dns);
        let gn = seq(&[&dns]);
        let mut octet = Vec::new();
        tlv(0x04, &gn, &mut octet);
        let ext = seq(&[&[0x06, 0x03, 0x55, 0x1d, 0x11], &octet]);
        let exts = seq(&[&ext]);
        let mut e3 = Vec::new();
        tlv(0xa3, &exts, &mut e3);
        let tbs = seq(&[&ver, &ser, &alg, &n, &validity, &n, &spki, &e3]);
        let sig = sk.sign(&tbs).to_bytes();
        let mut sbits = alloc::vec![0u8];
        sbits.extend_from_slice(&sig);
        let mut sig_der = Vec::new();
        tlv(0x03, &sbits, &mut sig_der);
        let cert = seq(&[&tbs, &alg, &sig_der]);
        let mut key = alloc::vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
        key.extend_from_slice(&seed);
        Identity { cert, key_pkcs8: key }
    }

    /// Certificato DER del NAS (da mostrare o fissare sui client).
    pub fn cert(&self) -> &[u8] {
        &self.cert
    }

    pub fn config(&self, time: Arc<dyn TimeProvider>) -> Result<Arc<ServerConfig>, rustls::Error> {
        let provider = Arc::new(rustls_rustcrypto::provider());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8.clone()));
        let cfg = ServerConfig::builder_with_details(provider, time)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(alloc::vec![CertificateDer::from(self.cert.clone())], key)?;
        Ok(Arc::new(cfg))
    }
}

/// Una connessione TLS lato server che non blocca mai: i byte cifrati entrano con `feed`, quelli
/// da spedire escono con `take_cipher`, il testo in chiaro si legge con `take_plain` e si scrive
/// con `send`. Chi la usa (il kernel) pensa solo ai socket.
pub struct Session {
    conn: rustls::server::UnbufferedServerConnection,
    inc: Vec<u8>,
    out: Vec<u8>,
    plain: Vec<u8>,
    to_send: Vec<u8>,
    closing: bool,
    closed: bool,
    failed: Option<String>,
}

impl Session {
    pub fn new(cfg: Arc<ServerConfig>) -> Result<Session, rustls::Error> {
        let conn = rustls::server::UnbufferedServerConnection::new(cfg)?;
        Ok(Session { conn, inc: Vec::new(), out: Vec::new(), plain: Vec::new(), to_send: Vec::new(), closing: false, closed: false, failed: None })
    }

    /// Byte cifrati ricevuti dal socket.
    pub fn feed(&mut self, data: &[u8]) {
        self.inc.extend_from_slice(data);
        self.pump();
    }

    /// Testo in chiaro da mandare al client (dopo la stretta di mano).
    pub fn send(&mut self, data: &[u8]) {
        self.to_send.extend_from_slice(data);
        self.pump();
    }

    /// Manda il saluto di chiusura TLS e finisce.
    pub fn close(&mut self) {
        self.closing = true;
        self.pump();
    }

    pub fn take_cipher(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.out)
    }

    pub fn take_plain(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.plain)
    }

    /// La connessione è finita (chiusa dal client o da noi, o per errore).
    pub fn done(&self) -> bool {
        self.closed || self.failed.is_some()
    }

    pub fn error(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    fn pump(&mut self) {
        use rustls::unbuffered::{AppDataRecord, ConnectionState, EncodeError, EncryptError, UnbufferedStatus};
        if self.failed.is_some() {
            return;
        }
        loop {
            let Self { conn, inc, out, plain, to_send, closing, closed, failed } = self;
            let UnbufferedStatus { mut discard, state } = conn.process_tls_records(&mut inc[..]);
            let mut stop = false;
            match state {
                Err(e) => {
                    *failed = Some(alloc::format!("{e:?}"));
                    stop = true;
                }
                Ok(ConnectionState::ReadTraffic(mut r)) => {
                    while let Some(rec) = r.next_record() {
                        match rec {
                            Ok(AppDataRecord { discard: d, payload }) => {
                                discard += d;
                                plain.extend_from_slice(payload);
                            }
                            Err(e) => {
                                *failed = Some(alloc::format!("{e:?}"));
                                stop = true;
                                break;
                            }
                        }
                    }
                }
                Ok(ConnectionState::EncodeTlsData(mut e)) => {
                    let at = out.len();
                    let mut need = 1024;
                    loop {
                        out.resize(at + need, 0);
                        match e.encode(&mut out[at..]) {
                            Ok(n) => {
                                out.truncate(at + n);
                                break;
                            }
                            Err(EncodeError::InsufficientSize(s)) => need = s.required_size,
                            Err(EncodeError::AlreadyEncoded) => {
                                out.truncate(at);
                                break;
                            }
                        }
                    }
                }
                Ok(ConnectionState::TransmitTlsData(t)) => t.done(),
                Ok(ConnectionState::WriteTraffic(mut w)) => {
                    if !to_send.is_empty() {
                        let at = out.len();
                        let mut need = to_send.len() + 64;
                        loop {
                            out.resize(at + need, 0);
                            match w.encrypt(to_send, &mut out[at..]) {
                                Ok(n) => {
                                    out.truncate(at + n);
                                    to_send.clear();
                                    break;
                                }
                                Err(EncryptError::InsufficientSize(s)) => need = s.required_size,
                                Err(e) => {
                                    *failed = Some(alloc::format!("{e:?}"));
                                    stop = true;
                                    break;
                                }
                            }
                        }
                    } else if *closing {
                        let at = out.len();
                        let mut need = 64;
                        loop {
                            out.resize(at + need, 0);
                            match w.queue_close_notify(&mut out[at..]) {
                                Ok(n) => {
                                    out.truncate(at + n);
                                    *closing = false;
                                    *closed = true;
                                    break;
                                }
                                Err(EncryptError::InsufficientSize(s)) => need = s.required_size,
                                Err(_) => {
                                    out.truncate(at);
                                    *closed = true;
                                    break;
                                }
                            }
                        }
                        stop = true;
                    } else {
                        stop = true;
                    }
                }
                Ok(ConnectionState::PeerClosed) | Ok(ConnectionState::Closed) => {
                    *closed = true;
                    stop = true;
                }
                Ok(_) => stop = true,
            }
            if discard > 0 {
                inc.drain(..discard);
            }
            if stop || self.failed.is_some() {
                // Se restano byte da leggere dopo uno `stop` per WriteTraffic non ne arrivano: il
                // prossimo `feed` richiama `pump`.
                return;
            }
        }
    }
}
