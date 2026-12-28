//! ADB (Android Debug Bridge), lato host, sopra USB. Nessun I/O; memoria dinamica solo in `client` e `rsakey`.
//!
//! Riferimento: `protocol.txt` e `OVERVIEW.TXT` del progetto AOSP (adb), da leggere dalle fonti
//! pubbliche. Tutto ciò che non è stato provato su un telefono è **da verificare**.
//!
//! - messaggi: intestazione di 24 byte (6 parole little-endian) + dati, con checksum e magic;
//! - connessione: CNXN, poi AUTH (TOKEN → SIGNATURE → RSAPUBLICKEY);
//! - flussi: OPEN / OKAY / WRTE / CLSE con id locale e remoto;
//! - USB: interfaccia classe 0xFF, sottoclasse 0x42, protocollo 1, con due endpoint bulk.
//!
//! La crittografia è del crate `rsa` (opzione `rsa`, modulo `rsakey`), dietro [`Signer`]. Senza firma il
//! telefono mostra comunque la richiesta di autorizzazione, se si manda la chiave pubblica.
//! [`client`] mette tutto insieme: un comando, un file preso o uno mandato.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod base64;
pub mod client;
pub mod key;
#[cfg(any(test, feature = "rsa"))]
pub mod rsakey;
pub mod usb;

pub const CNXN: u32 = 0x4e58_4e43;
pub const AUTH: u32 = 0x4854_5541;
pub const OPEN: u32 = 0x4e45_504f;
pub const OKAY: u32 = 0x5941_4b4f;
pub const CLSE: u32 = 0x4553_4c43;
pub const WRTE: u32 = 0x4554_5257;

/// Versione 1: checksum obbligatorio. Versione 2: il checksum non si controlla più.
pub const VERSION_CHECKSUM: u32 = 0x0100_0000;
pub const VERSION_NO_CHECKSUM: u32 = 0x0100_0001;
/// Massimo storico dei dati di un messaggio (4096) e quello moderno (256 KiB).
pub const MAX_DATA_OLD: u32 = 4096;
pub const MAX_DATA_NEW: u32 = 256 * 1024;

// Tipi di AUTH (arg0).
pub const AUTH_TOKEN: u32 = 1;
pub const AUTH_SIGNATURE: u32 = 2;
pub const AUTH_RSAPUBLICKEY: u32 = 3;

pub const HEADER_LEN: usize = 24;
/// Lunghezza del token di AUTH.
pub const TOKEN_LEN: usize = 20;
/// Una firma RSA a 2048 bit.
pub const SIGNATURE_LEN: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Il buffer di uscita è troppo piccolo.
    Full,
    /// Intestazione con magic sbagliato, o dati più lunghi del massimo concordato.
    Malformed,
    /// Checksum dei dati sbagliato.
    Checksum,
    /// Il messaggio non è valido in questo stato.
    State,
    /// Non c'è posto per un altro flusso, o l'id non esiste.
    Stream,
    /// La firma o la chiave pubblica non sono disponibili.
    Auth,
}

/// Somma dei byte, come `calculate_apacket_checksum` di adb.
pub fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |a, &b| a.wrapping_add(b as u32))
}

/// Intestazione di un messaggio (`amessage`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data_len: u32,
    pub data_checksum: u32,
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        for (i, w) in [self.command, self.arg0, self.arg1, self.data_len, self.data_checksum, !self.command].iter().enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        b
    }

    pub fn decode(b: &[u8]) -> Result<Header, Error> {
        if b.len() < HEADER_LEN {
            return Err(Error::Malformed);
        }
        let w = |i: usize| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        let h = Header { command: w(0), arg0: w(1), arg1: w(2), data_len: w(3), data_checksum: w(4) };
        if w(5) != !h.command {
            return Err(Error::Malformed);
        }
        Ok(h)
    }

    /// Controlla i dati ricevuti. Il checksum conta solo se la versione concordata lo richiede.
    pub fn verify(&self, payload: &[u8], version: u32) -> Result<(), Error> {
        if payload.len() != self.data_len as usize {
            return Err(Error::Malformed);
        }
        if version < VERSION_NO_CHECKSUM && checksum(payload) != self.data_checksum {
            return Err(Error::Checksum);
        }
        Ok(())
    }
}

/// Scrive intestazione e dati uno dopo l'altro. Ritorna i byte scritti.
/// Su USB conviene mandarli come due trasferimenti bulk: [`HEADER_LEN`] byte, poi i dati.
pub fn message(out: &mut [u8], command: u32, arg0: u32, arg1: u32, payload: &[u8]) -> Result<usize, Error> {
    let n = HEADER_LEN + payload.len();
    if out.len() < n || payload.len() > u32::MAX as usize {
        return Err(Error::Full);
    }
    let h = Header { command, arg0, arg1, data_len: payload.len() as u32, data_checksum: checksum(payload) };
    out[..HEADER_LEN].copy_from_slice(&h.encode());
    out[HEADER_LEN..n].copy_from_slice(payload);
    Ok(n)
}

/// Firma e chiave pubblica. L'implementazione usa una chiave RSA a 2048 bit generata una volta
/// e conservata dal sistema.
pub trait Signer {
    /// Firma il token di 20 byte come fa adb: RSASSA-PKCS1-v1_5 con il prefisso SHA-1 sul token
    /// già "digerito" (il token NON si calcola di nuovo con SHA-1). **Da verificare** su un telefono.
    fn sign_token(&self, token: &[u8; TOKEN_LEN], out: &mut [u8; SIGNATURE_LEN]) -> bool;
    /// Chiave pubblica nel formato testo di adb (vedi [`key::encode_public_key`]).
    /// Ritorna i byte scritti, 0 se non c'è chiave.
    fn public_key(&self, out: &mut [u8]) -> usize;
}

/// Un [`Signer`] senza chiave: il telefono rifiuterà l'accesso a un host non autorizzato.
pub struct NoKey;

impl Signer for NoKey {
    fn sign_token(&self, _: &[u8; TOKEN_LEN], _: &mut [u8; SIGNATURE_LEN]) -> bool {
        false
    }
    fn public_key(&self, _: &mut [u8]) -> usize {
        0
    }
}

/// La chiave può arrivare dopo.
impl<S: Signer> Signer for Option<S> {
    fn sign_token(&self, t: &[u8; TOKEN_LEN], out: &mut [u8; SIGNATURE_LEN]) -> bool {
        self.as_ref().is_some_and(|s| s.sign_token(t, out))
    }
    fn public_key(&self, out: &mut [u8]) -> usize {
        self.as_ref().map_or(0, |s| s.public_key(out))
    }
}

pub const MAX_STREAMS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StreamState {
    Free,
    /// OPEN mandato, aspetto il primo OKAY.
    Opening,
    /// Aperto e posso scrivere.
    Ready,
    /// Ho mandato WRTE, aspetto OKAY.
    Waiting,
}

#[derive(Clone, Copy, Debug)]
struct Stream {
    state: StreamState,
    local: u32,
    remote: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Disconnected,
    /// CNXN mandato.
    Connecting,
    /// Il telefono chiede la firma.
    Authenticating,
    Online,
}

/// Cosa è successo dopo un messaggio ricevuto.
#[derive(Debug, PartialEq, Eq)]
pub enum Event<'a> {
    None,
    /// Siamo connessi: versione, dati massimi e banner del telefono ("device::ro.product.name=...").
    Connected { version: u32, max_data: u32, banner: &'a [u8] },
    /// Il flusso locale è aperto.
    Opened { local: u32 },
    /// Dati dal telefono sul flusso locale (OKAY già mandato).
    Data { local: u32, data: &'a [u8] },
    /// Il flusso si può usare di nuovo per scrivere.
    WriteDone { local: u32 },
    /// Flusso chiuso, o apertura rifiutata.
    Closed { local: u32 },
    /// Il telefono ha rifiutato la chiave pubblica o non c'è chiave: serve l'utente sul telefono.
    NeedsUserApproval,
}

/// Risultato di [`Host::handle`]: byte da mandare (0 = niente) ed evento.
#[derive(Debug, PartialEq, Eq)]
pub struct Reply<'a> {
    pub send: usize,
    pub event: Event<'a>,
}

/// Lato host di una connessione ADB.
pub struct Host {
    state: State,
    version: u32,
    max_data: u32,
    ours_max: u32,
    sent_signature: bool,
    sent_key: bool,
    streams: [Stream; MAX_STREAMS],
    next_local: u32,
}

impl Host {
    /// `max_data`: dati massimi per messaggio che l'host accetta ([`MAX_DATA_NEW`] di solito).
    pub fn new(max_data: u32) -> Host {
        Host {
            state: State::Disconnected,
            version: VERSION_NO_CHECKSUM,
            max_data: MAX_DATA_OLD,
            ours_max: max_data.max(MAX_DATA_OLD),
            sent_signature: false,
            sent_key: false,
            streams: [Stream { state: StreamState::Free, local: 0, remote: 0 }; MAX_STREAMS],
            next_local: 1,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }
    /// Dati massimi per messaggio che il telefono accetta (valido da Online).
    pub fn device_max_data(&self) -> u32 {
        self.max_data
    }

    /// Primo messaggio: CNXN con la nostra versione e il banner "host::".
    pub fn connect(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        self.state = State::Connecting;
        self.sent_signature = false;
        self.sent_key = false;
        self.streams.iter_mut().for_each(|s| s.state = StreamState::Free);
        message(out, CNXN, VERSION_NO_CHECKSUM, self.ours_max, b"host::features=shell_v2,cmd\0")
    }

    /// Apre un flusso verso un servizio ("shell:ls", "sync:", "tcp:8080"...).
    /// Ritorna l'id locale e i byte da mandare.
    pub fn open(&mut self, service: &str, out: &mut [u8]) -> Result<(u32, usize), Error> {
        if self.state != State::Online {
            return Err(Error::State);
        }
        let i = self.streams.iter().position(|s| s.state == StreamState::Free).ok_or(Error::Stream)?;
        // Il servizio finisce con un NUL, come nel protocollo.
        let n = HEADER_LEN + service.len() + 1;
        if out.len() < n || service.len() + 1 > self.max_data as usize {
            return Err(Error::Full);
        }
        out[HEADER_LEN..HEADER_LEN + service.len()].copy_from_slice(service.as_bytes());
        out[HEADER_LEN + service.len()] = 0;
        let local = self.next_local;
        self.next_local = self.next_local.wrapping_add(1).max(1);
        let payload_len = service.len() + 1;
        let h = Header { command: OPEN, arg0: local, arg1: 0, data_len: payload_len as u32, data_checksum: checksum(&out[HEADER_LEN..n]) };
        out[..HEADER_LEN].copy_from_slice(&h.encode());
        self.streams[i] = Stream { state: StreamState::Opening, local, remote: 0 };
        Ok((local, n))
    }

    /// Scrive dati su un flusso aperto. Un solo WRTE alla volta: aspetta `WriteDone`.
    pub fn write(&mut self, local: u32, data: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        if data.len() > self.max_data as usize {
            return Err(Error::Full);
        }
        let s = self.stream_mut(local).ok_or(Error::Stream)?;
        if s.state != StreamState::Ready {
            return Err(Error::State);
        }
        let remote = s.remote;
        let n = message(out, WRTE, local, remote, data)?;
        self.stream_mut(local).unwrap().state = StreamState::Waiting;
        Ok(n)
    }

    /// Chiude un flusso.
    pub fn close(&mut self, local: u32, out: &mut [u8]) -> Result<usize, Error> {
        let s = self.stream_mut(local).ok_or(Error::Stream)?;
        let remote = s.remote;
        s.state = StreamState::Free;
        message(out, CLSE, local, remote, &[])
    }

    fn stream_mut(&mut self, local: u32) -> Option<&mut Stream> {
        self.streams.iter_mut().find(|s| s.state != StreamState::Free && s.local == local)
    }

    /// Elabora un messaggio ricevuto. `out` serve per l'eventuale risposta.
    pub fn handle<'a>(&mut self, h: &Header, payload: &'a [u8], signer: &dyn Signer, out: &mut [u8]) -> Result<Reply<'a>, Error> {
        if self.state == State::Disconnected {
            return Err(Error::State);
        }
        if h.data_len > self.ours_max {
            return Err(Error::Malformed);
        }
        let version = if self.state == State::Connecting { VERSION_CHECKSUM } else { self.version };
        h.verify(payload, version)?;
        let none = |send| Ok(Reply { send, event: Event::None });
        match h.command {
            CNXN => {
                self.version = h.arg0;
                self.max_data = h.arg1.clamp(MAX_DATA_OLD, self.ours_max);
                self.state = State::Online;
                Ok(Reply { send: 0, event: Event::Connected { version: h.arg0, max_data: self.max_data, banner: payload } })
            }
            AUTH if h.arg0 == AUTH_TOKEN && self.state != State::Online => {
                self.state = State::Authenticating;
                if !self.sent_signature {
                    self.sent_signature = true;
                    let token: &[u8; TOKEN_LEN] = payload.try_into().map_err(|_| Error::Malformed)?;
                    let mut sig = [0u8; SIGNATURE_LEN];
                    if signer.sign_token(token, &mut sig) {
                        return none(message(out, AUTH, AUTH_SIGNATURE, 0, &sig)?);
                    }
                }
                // Firma rifiutata (o assente): si manda la chiave pubblica, il telefono chiede all'utente.
                if !self.sent_key {
                    self.sent_key = true;
                    let mut buf = [0u8; key::PUBLIC_KEY_TEXT_MAX];
                    let n = signer.public_key(&mut buf);
                    if n == 0 {
                        return Err(Error::Auth);
                    }
                    return Ok(Reply { send: message(out, AUTH, AUTH_RSAPUBLICKEY, 0, &buf[..n])?, event: Event::NeedsUserApproval });
                }
                // Terzo TOKEN: l'utente non ha ancora accettato.
                Ok(Reply { send: 0, event: Event::NeedsUserApproval })
            }
            OKAY if self.state == State::Online => {
                let s = self.stream_mut(h.arg1).ok_or(Error::Stream)?;
                match s.state {
                    StreamState::Opening => {
                        s.state = StreamState::Ready;
                        s.remote = h.arg0;
                        Ok(Reply { send: 0, event: Event::Opened { local: s.local } })
                    }
                    StreamState::Waiting => {
                        s.state = StreamState::Ready;
                        Ok(Reply { send: 0, event: Event::WriteDone { local: s.local } })
                    }
                    _ => none(0),
                }
            }
            WRTE if self.state == State::Online => {
                let s = self.stream_mut(h.arg1).ok_or(Error::Stream)?;
                if s.state == StreamState::Opening {
                    return Err(Error::State);
                }
                let (local, remote) = (s.local, s.remote);
                let send = message(out, OKAY, local, remote, &[])?;
                Ok(Reply { send, event: Event::Data { local, data: payload } })
            }
            CLSE if self.state == State::Online => {
                let Some(s) = self.stream_mut(h.arg1) else { return none(0) };
                let (local, remote, was_open) = (s.local, s.remote, s.state != StreamState::Opening);
                s.state = StreamState::Free;
                // Se era aperto si conferma con un CLSE; se l'apertura è stata rifiutata (arg0 = 0) no.
                let send = if was_open { message(out, CLSE, local, remote, &[])? } else { 0 };
                Ok(Reply { send, event: Event::Closed { local } })
            }
            _ => Err(Error::State),
        }
    }
}

#[cfg(test)]
mod tests;
