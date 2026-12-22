//! WireGuard sans-io: handshake Noise IKpsk2 e trasporto (protocollo di wireguard.com/protocol).
//! X25519 (curve25519-dalek), ChaCha20-Poly1305, BLAKE2s: crittografia di RustCrypto/dalek,
//! niente scritto a mano. Nessun I/O, nessun heap (tranne `conf`, che legge i file): il chiamante passa byte, casualità e tempo.
//! Il PSK è l'aggancio per lo scambio post-quantum (stile Rosenpass), da aggiungere.
//! Non c'è ancora la risposta "cookie" sotto carico: mac2 si accetta ma non si richiede.
#![no_std]

extern crate alloc;

pub mod conf;

use blake2::digest::consts::U16;
use blake2::digest::{FixedOutput, KeyInit, Update};
use blake2::{Blake2s256, Blake2sMac, Digest};
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use curve25519_dalek::montgomery::MontgomeryPoint;

const CONSTRUCTION: &[u8] = b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
const IDENTIFIER: &[u8] = b"WireGuard v1 zx2c4 Jason@zx2c4.com";
const LABEL_MAC1: &[u8] = b"mac1----";

/// Lunghezza del messaggio di avvio (tipo 1) e della risposta (tipo 2).
pub const INIT_LEN: usize = 148;
pub const RESP_LEN: usize = 92;
/// Byte aggiunti a ogni pacchetto: intestazione (16) e tag (16), più fino a 15 di padding.
pub const DATA_OVERHEAD: usize = 32 + 15;
const REKEY_AFTER_MS: u64 = 120_000;
const REJECT_AFTER_MS: u64 = 180_000;
const REJECT_AFTER_MESSAGES: u64 = u64::MAX - (1 << 13);
/// Finestra anti-replay (RFC 6479): 1024 contatori.
const WINDOW: u64 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WgError {
    Short,
    Type,
    Mac1,
    Decrypt,
    Replay,
    NoSession,
    Expired,
    Buffer,
    /// Chiave del peer non valida (punto di ordine basso) o diversa da quella attesa.
    PeerKey,
}

/// Chiave pubblica X25519 da una privata (32 byte casuali).
pub fn public_key(private: &[u8; 32]) -> [u8; 32] {
    MontgomeryPoint::mul_base_clamped(*private).to_bytes()
}

fn dh(private: &[u8; 32], public: &[u8; 32]) -> Result<[u8; 32], WgError> {
    let s = MontgomeryPoint(*public).mul_clamped(*private).to_bytes();
    if s == [0; 32] { Err(WgError::PeerKey) } else { Ok(s) }
}

fn hash(a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    Digest::update(&mut h, a);
    Digest::update(&mut h, b);
    h.finalize().into()
}

/// HMAC-BLAKE2s (blocco 64 byte).
fn hmac(key: &[u8; 32], a: &[u8], b: &[u8]) -> [u8; 32] {
    let (mut ipad, mut opad) = ([0x36u8; 64], [0x5cu8; 64]);
    for i in 0..32 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    let inner = {
        let mut h = Blake2s256::new();
        Digest::update(&mut h, ipad);
        Digest::update(&mut h, a);
        Digest::update(&mut h, b);
        h.finalize()
    };
    let mut h = Blake2s256::new();
    Digest::update(&mut h, opad);
    Digest::update(&mut h, inner);
    h.finalize().into()
}

/// KDF_n del protocollo: n chiavi da 32 byte.
fn kdf<const N: usize>(key: &[u8; 32], input: &[u8]) -> [[u8; 32]; N] {
    let t0 = hmac(key, input, &[]);
    let mut out = [[0u8; 32]; N];
    for i in 0..N {
        out[i] = if i == 0 { hmac(&t0, &[1], &[]) } else { hmac(&t0, &out[i - 1], &[i as u8 + 1]) };
    }
    out
}

fn mac16(key: &[u8; 32], data: &[u8]) -> [u8; 16] {
    let mut m = <Blake2sMac<U16> as KeyInit>::new_from_slice(key).expect("chiave da 32 byte");
    Update::update(&mut m, data);
    m.finalize_fixed().into()
}

fn nonce(counter: u64) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&counter.to_le_bytes());
    n
}

/// Cifra `buf[..len]` sul posto e scrive il tag dopo. Ritorna `len + 16`.
fn seal(key: &[u8; 32], counter: u64, buf: &mut [u8], len: usize, aad: &[u8]) -> usize {
    let c = ChaCha20Poly1305::new(Key::from_slice(key));
    let tag = c.encrypt_in_place_detached(Nonce::from_slice(&nonce(counter)), aad, &mut buf[..len]).expect("lunghezza valida");
    buf[len..len + 16].copy_from_slice(&tag);
    len + 16
}

/// Decifra `buf` (testo cifrato e tag) sul posto. Ritorna la lunghezza in chiaro.
fn open(key: &[u8; 32], counter: u64, buf: &mut [u8], aad: &[u8]) -> Result<usize, WgError> {
    let len = buf.len().checked_sub(16).ok_or(WgError::Short)?;
    let (ct, tag) = buf.split_at_mut(len);
    let c = ChaCha20Poly1305::new(Key::from_slice(key));
    c.decrypt_in_place_detached(Nonce::from_slice(&nonce(counter)), aad, ct, Tag::from_slice(tag)).map_err(|_| WgError::Decrypt)?;
    Ok(len)
}

#[derive(Clone)]
struct Session {
    send: [u8; 32],
    recv: [u8; 32],
    local: u32,
    remote: u32,
    tx: u64,
    /// Contatore successivo al più alto ricevuto, e la finestra.
    next: u64,
    bits: [u64; (WINDOW / 64) as usize],
    born_ms: u64,
    /// Il responder non trasmette finché non riceve il primo pacchetto dell'initiator.
    confirmed: bool,
    initiator: bool,
}

impl Session {
    fn slot(c: u64) -> (usize, u64) {
        let i = (c % WINDOW) as usize;
        (i / 64, 1 << (i % 64))
    }
    fn fresh(&self, c: u64) -> bool {
        if c >= REJECT_AFTER_MESSAGES {
            return false;
        }
        if c >= self.next {
            return true;
        }
        let (w, b) = Self::slot(c);
        self.next - c < WINDOW && self.bits[w] & b == 0
    }
    fn mark(&mut self, c: u64) {
        if c >= self.next {
            if c + 1 - self.next >= WINDOW {
                self.bits = [0; (WINDOW / 64) as usize];
            } else {
                for k in self.next..=c {
                    let (w, b) = Self::slot(k);
                    self.bits[w] &= !b;
                }
            }
            self.next = c + 1;
        }
        let (w, b) = Self::slot(c);
        self.bits[w] |= b;
    }
}

struct Pending {
    local: u32,
    c: [u8; 32],
    h: [u8; 32],
    e_priv: [u8; 32],
    e_pub: [u8; 32],
}

/// Esito di un datagramma ricevuto.
#[derive(Debug, PartialEq, Eq)]
pub enum Recv<'o> {
    /// Da rimandare al peer (risposta all'handshake, o keepalive di conferma).
    Reply(&'o [u8]),
    /// Pacchetto IP in chiaro.
    Packet(&'o [u8]),
    /// Keepalive (pacchetto vuoto).
    Keepalive,
}

/// Un peer WireGuard: chiavi, handshake in corso, sessione corrente e precedente.
pub struct Peer {
    private: [u8; 32],
    public: [u8; 32],
    peer: [u8; 32],
    psk: [u8; 32],
    mac1_peer: [u8; 32],
    mac1_me: [u8; 32],
    next_index: u32,
    hs: Option<Pending>,
    cur: Option<Session>,
    prev: Option<Session>,
    /// Timestamp TAI64N più recente visto negli avvii del peer (anti-replay degli handshake).
    last_ts: [u8; 12],
}

impl Peer {
    /// `index`: base per gli indici locali delle sessioni (casuale).
    pub fn new(private: [u8; 32], peer_public: [u8; 32], psk: Option<[u8; 32]>, index: u32) -> Peer {
        let public = public_key(&private);
        Peer {
            private,
            public,
            peer: peer_public,
            psk: psk.unwrap_or([0; 32]),
            mac1_peer: hash(LABEL_MAC1, &peer_public),
            mac1_me: hash(LABEL_MAC1, &public),
            next_index: index,
            hs: None,
            cur: None,
            prev: None,
            last_ts: [0; 12],
        }
    }

    fn index(&mut self) -> u32 {
        self.next_index = self.next_index.wrapping_add(0x9E37_79B9);
        self.next_index
    }

    fn start(&self) -> ([u8; 32], [u8; 32]) {
        let c = hash(CONSTRUCTION, &[]);
        let h = hash(&c, IDENTIFIER);
        (c, h)
    }

    /// Sessione attiva e confermata.
    pub fn established(&self, now_ms: u64) -> bool {
        self.cur.as_ref().is_some_and(|s| s.confirmed && now_ms - s.born_ms < REJECT_AFTER_MS)
    }

    /// L'initiator deve rinnovare le chiavi (dopo 120 s).
    pub fn needs_rekey(&self, now_ms: u64) -> bool {
        match &self.cur {
            Some(s) => s.initiator && now_ms - s.born_ms >= REKEY_AFTER_MS && self.hs.is_none(),
            None => self.hs.is_none(),
        }
    }

    /// Messaggio di avvio (tipo 1). `ephemeral`: 32 byte casuali; `ts`: TAI64N corrente.
    pub fn initiate(&mut self, ephemeral: [u8; 32], ts: [u8; 12], out: &mut [u8]) -> Result<usize, WgError> {
        if out.len() < INIT_LEN {
            return Err(WgError::Buffer);
        }
        let m = &mut out[..INIT_LEN];
        m.fill(0);
        let (c, h) = self.start();
        let h = hash(&h, &self.peer);
        let e_pub = public_key(&ephemeral);
        let [c] = kdf::<1>(&c, &e_pub);
        let h = hash(&h, &e_pub);
        let [c, k] = kdf::<2>(&c, &dh(&ephemeral, &self.peer)?);
        let local = self.index();
        m[0] = 1;
        m[4..8].copy_from_slice(&local.to_le_bytes());
        m[8..40].copy_from_slice(&e_pub);
        m[40..72].copy_from_slice(&self.public);
        seal(&k, 0, &mut m[40..88], 32, &h);
        let h = hash(&h, &m[40..88]);
        let [c, k] = kdf::<2>(&c, &dh(&self.private, &self.peer)?);
        m[88..100].copy_from_slice(&ts);
        seal(&k, 0, &mut m[88..116], 12, &h);
        let h = hash(&h, &m[88..116]);
        let mac = mac16(&self.mac1_peer, &m[..116]);
        m[116..132].copy_from_slice(&mac);
        self.hs = Some(Pending { local, c, h, e_priv: ephemeral, e_pub });
        Ok(INIT_LEN)
    }

    /// Elabora un datagramma del peer. `ephemeral`: 32 byte casuali (servono se si risponde a un avvio).
    pub fn receive<'o>(&mut self, ephemeral: [u8; 32], now_ms: u64, msg: &[u8], out: &'o mut [u8]) -> Result<Recv<'o>, WgError> {
        if msg.len() < 4 || msg[1..4] != [0, 0, 0] {
            return Err(WgError::Short);
        }
        match msg[0] {
            1 => self.on_init(ephemeral, now_ms, msg, out),
            2 => self.on_response(now_ms, msg, out),
            4 => self.on_data(now_ms, msg, out),
            _ => Err(WgError::Type),
        }
    }

    fn check_mac1(&self, m: &[u8]) -> Result<(), WgError> {
        let at = m.len() - 32;
        if mac16(&self.mac1_me, &m[..at]) != m[at..at + 16] {
            return Err(WgError::Mac1);
        }
        Ok(())
    }

    fn on_init<'o>(&mut self, ephemeral: [u8; 32], now_ms: u64, msg: &[u8], out: &'o mut [u8]) -> Result<Recv<'o>, WgError> {
        if msg.len() != INIT_LEN {
            return Err(WgError::Short);
        }
        self.check_mac1(msg)?;
        let mut m = [0u8; INIT_LEN];
        m.copy_from_slice(msg);
        let remote = u32::from_le_bytes(m[4..8].try_into().unwrap());
        let e_i: [u8; 32] = m[8..40].try_into().unwrap();
        let (c, h) = self.start();
        let h = hash(&h, &self.public);
        let [c] = kdf::<1>(&c, &e_i);
        let h = hash(&h, &e_i);
        let [c, k] = kdf::<2>(&c, &dh(&self.private, &e_i)?);
        let h2 = hash(&h, &m[40..88]);
        open(&k, 0, &mut m[40..88], &h)?;
        if m[40..72] != self.peer {
            return Err(WgError::PeerKey);
        }
        let h = h2;
        let [c, k] = kdf::<2>(&c, &dh(&self.private, &self.peer)?);
        let h2 = hash(&h, &m[88..116]);
        open(&k, 0, &mut m[88..116], &h)?;
        let ts: [u8; 12] = m[88..100].try_into().unwrap();
        if ts <= self.last_ts {
            return Err(WgError::Replay);
        }
        self.last_ts = ts;
        let h = h2;
        // Risposta (tipo 2).
        if out.len() < RESP_LEN {
            return Err(WgError::Buffer);
        }
        let r = &mut out[..RESP_LEN];
        r.fill(0);
        let e_pub = public_key(&ephemeral);
        let [c] = kdf::<1>(&c, &e_pub);
        let h = hash(&h, &e_pub);
        let [c] = kdf::<1>(&c, &dh(&ephemeral, &e_i)?);
        let [c] = kdf::<1>(&c, &dh(&ephemeral, &self.peer)?);
        let [c, tau, k] = kdf::<3>(&c, &self.psk);
        let h = hash(&h, &tau);
        let local = self.index();
        r[0] = 2;
        r[4..8].copy_from_slice(&local.to_le_bytes());
        r[8..12].copy_from_slice(&remote.to_le_bytes());
        r[12..44].copy_from_slice(&e_pub);
        seal(&k, 0, &mut r[44..60], 0, &h);
        let mac = mac16(&self.mac1_peer, &r[..60]);
        r[60..76].copy_from_slice(&mac);
        let [recv, send] = kdf::<2>(&c, &[]);
        self.install(Session { send, recv, local, remote, tx: 0, next: 0, bits: [0; 16], born_ms: now_ms, confirmed: false, initiator: false });
        Ok(Recv::Reply(&out[..RESP_LEN]))
    }

    fn on_response<'o>(&mut self, now_ms: u64, msg: &[u8], out: &'o mut [u8]) -> Result<Recv<'o>, WgError> {
        if msg.len() != RESP_LEN {
            return Err(WgError::Short);
        }
        self.check_mac1(msg)?;
        let hs = self.hs.as_ref().ok_or(WgError::NoSession)?;
        let mut m = [0u8; RESP_LEN];
        m.copy_from_slice(msg);
        if u32::from_le_bytes(m[8..12].try_into().unwrap()) != hs.local {
            return Err(WgError::NoSession);
        }
        let remote = u32::from_le_bytes(m[4..8].try_into().unwrap());
        let e_r: [u8; 32] = m[12..44].try_into().unwrap();
        let [c] = kdf::<1>(&hs.c, &e_r);
        let h = hash(&hs.h, &e_r);
        let [c] = kdf::<1>(&c, &dh(&hs.e_priv, &e_r)?);
        let [c] = kdf::<1>(&c, &dh(&self.private, &e_r)?);
        let [c, tau, k] = kdf::<3>(&c, &self.psk);
        let h = hash(&h, &tau);
        open(&k, 0, &mut m[44..60], &h)?;
        let _ = hs.e_pub;
        let [send, recv] = kdf::<2>(&c, &[]);
        let local = hs.local;
        self.hs = None;
        self.install(Session { send, recv, local, remote, tx: 0, next: 0, bits: [0; 16], born_ms: now_ms, confirmed: true, initiator: true });
        // Keepalive: conferma la sessione al responder.
        let n = self.encrypt(now_ms, &[], out)?;
        Ok(Recv::Reply(&out[..n]))
    }

    fn install(&mut self, s: Session) {
        self.prev = self.cur.take();
        self.cur = Some(s);
    }

    fn on_data<'o>(&mut self, now_ms: u64, msg: &[u8], out: &'o mut [u8]) -> Result<Recv<'o>, WgError> {
        if msg.len() < 32 {
            return Err(WgError::Short);
        }
        let idx = u32::from_le_bytes(msg[4..8].try_into().unwrap());
        let counter = u64::from_le_bytes(msg[8..16].try_into().unwrap());
        let s = [self.cur.as_mut(), self.prev.as_mut()].into_iter().flatten().find(|s| s.local == idx).ok_or(WgError::NoSession)?;
        if now_ms - s.born_ms >= REJECT_AFTER_MS {
            return Err(WgError::Expired);
        }
        if !s.fresh(counter) {
            return Err(WgError::Replay);
        }
        let body = &msg[16..];
        if out.len() < body.len() {
            return Err(WgError::Buffer);
        }
        out[..body.len()].copy_from_slice(body);
        let n = open(&s.recv, counter, &mut out[..body.len()], &[])?;
        s.mark(counter);
        s.confirmed = true;
        if n == 0 {
            return Ok(Recv::Keepalive);
        }
        Ok(Recv::Packet(&out[..ip_len(&out[..n])]))
    }

    /// Cifra un pacchetto IP (o vuoto = keepalive) in un messaggio di trasporto (tipo 4).
    pub fn encrypt(&mut self, now_ms: u64, packet: &[u8], out: &mut [u8]) -> Result<usize, WgError> {
        let s = self.cur.as_mut().ok_or(WgError::NoSession)?;
        if !s.confirmed {
            return Err(WgError::NoSession);
        }
        if now_ms - s.born_ms >= REJECT_AFTER_MS || s.tx >= REJECT_AFTER_MESSAGES {
            return Err(WgError::Expired);
        }
        let padded = (packet.len() + 15) & !15;
        if out.len() < 16 + padded + 16 {
            return Err(WgError::Buffer);
        }
        out[..16].fill(0);
        out[0] = 4;
        out[4..8].copy_from_slice(&s.remote.to_le_bytes());
        out[8..16].copy_from_slice(&s.tx.to_le_bytes());
        out[16..16 + packet.len()].copy_from_slice(packet);
        out[16 + packet.len()..16 + padded].fill(0);
        let n = seal(&s.send, s.tx, &mut out[16..], padded, &[]);
        s.tx += 1;
        Ok(16 + n)
    }
}

/// Lunghezza vera di un pacchetto IP (toglie il padding di WireGuard).
fn ip_len(p: &[u8]) -> usize {
    let n = match p.first().map(|b| b >> 4) {
        Some(4) if p.len() >= 20 => u16::from_be_bytes([p[2], p[3]]) as usize,
        Some(6) if p.len() >= 40 => 40 + u16::from_be_bytes([p[4], p[5]]) as usize,
        _ => p.len(),
    };
    n.min(p.len())
}

/// Timestamp TAI64N da secondi Unix e nanosecondi.
pub fn tai64n(unix_secs: u64, nanos: u32) -> [u8; 12] {
    let mut t = [0u8; 12];
    t[..8].copy_from_slice(&(unix_secs + (1 << 62) + 10).to_be_bytes());
    t[8..].copy_from_slice(&nanos.to_be_bytes());
    t
}
