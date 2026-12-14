//! Noise_XX_25519_ChaChaPoly_SHA256 (noiseprotocol.org, revisione 34): ognuno prova chi è con la
//! sua chiave fissa, le chiavi di sessione nascono da chiavi effimere (riservatezza in avanti).
//!   -> e
//!   <- e, ee, s, es
//!   -> s, se
use alloc::vec::Vec;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

const NAME: &[u8] = b"Noise_XX_25519_ChaChaPoly_SHA256";
const TAG: usize = 16;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Messaggio fuori ordine o troppo corto.
    Malformed,
    /// Il controllo di autenticità non torna: messaggio alterato o chiave sbagliata.
    Auth,
    /// Contatore esaurito (2^64 messaggi): serve una nuova sessione.
    Exhausted,
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

fn hkdf2(ck: &[u8; 32], ikm: &[u8]) -> ([u8; 32], [u8; 32]) {
    let t = hmac(ck, &[ikm]);
    let o1 = hmac(&t, &[&[1]]);
    let o2 = hmac(&t, &[&o1, &[2]]);
    (o1, o2)
}

fn nonce(n: u64) -> Nonce {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(&n.to_le_bytes());
    Nonce::from(b)
}

struct Cipher {
    k: Option<[u8; 32]>,
    n: u64,
}

impl Cipher {
    fn encrypt(&mut self, ad: &[u8], pt: &[u8]) -> Result<Vec<u8>, Error> {
        let Some(k) = self.k else { return Ok(pt.to_vec()) };
        if self.n == u64::MAX {
            return Err(Error::Exhausted);
        }
        let c = ChaCha20Poly1305::new((&k).into()).encrypt(&nonce(self.n), Payload { msg: pt, aad: ad }).map_err(|_| Error::Auth)?;
        self.n += 1;
        Ok(c)
    }
    fn decrypt(&mut self, ad: &[u8], ct: &[u8]) -> Result<Vec<u8>, Error> {
        let Some(k) = self.k else { return Ok(ct.to_vec()) };
        if self.n == u64::MAX {
            return Err(Error::Exhausted);
        }
        if ct.len() < TAG {
            return Err(Error::Malformed);
        }
        let p = ChaCha20Poly1305::new((&k).into()).decrypt(&nonce(self.n), Payload { msg: ct, aad: ad }).map_err(|_| Error::Auth)?;
        self.n += 1;
        Ok(p)
    }
}

pub fn public_of(secret: &[u8; 32]) -> [u8; 32] {
    x25519_dalek::x25519(*secret, x25519_dalek::X25519_BASEPOINT_BYTES)
}

fn dh(secret: &[u8; 32], public: &[u8; 32]) -> Result<[u8; 32], Error> {
    let k = x25519_dalek::x25519(*secret, *public);
    // Punto di ordine piccolo: il risultato sarebbe prevedibile da chiunque.
    if k.iter().all(|b| *b == 0) {
        return Err(Error::Auth);
    }
    Ok(k)
}

/// Stretta di mano in corso.
pub struct Handshake {
    initiator: bool,
    step: u8,
    h: [u8; 32],
    ck: [u8; 32],
    c: Cipher,
    s: [u8; 32],
    e: [u8; 32],
    rs: Option<[u8; 32]>,
    re: Option<[u8; 32]>,
}

impl Handshake {
    /// `s`: chiave segreta fissa del NAS; `e`: 32 byte casuali freschi per questa sessione;
    /// `prologue`: dati che entrambi devono avere uguali (per esempio la versione del protocollo).
    pub fn new(initiator: bool, s: [u8; 32], e: [u8; 32], prologue: &[u8]) -> Handshake {
        let mut h = [0u8; 32];
        h[..NAME.len()].copy_from_slice(NAME);
        let mut hs = Handshake { initiator, step: 0, h, ck: h, c: Cipher { k: None, n: 0 }, s, e, rs: None, re: None };
        hs.mix_hash(prologue);
        hs
    }

    fn mix_hash(&mut self, d: &[u8]) {
        let mut x = Sha256::new();
        x.update(self.h);
        x.update(d);
        self.h = x.finalize().into();
    }

    fn mix_key(&mut self, ikm: &[u8; 32]) {
        let (ck, k) = hkdf2(&self.ck, ikm);
        self.ck = ck;
        self.c = Cipher { k: Some(k), n: 0 };
    }

    fn enc_hash(&mut self, pt: &[u8]) -> Result<Vec<u8>, Error> {
        let h = self.h;
        let c = self.c.encrypt(&h, pt)?;
        self.mix_hash(&c);
        Ok(c)
    }

    fn dec_hash(&mut self, ct: &[u8]) -> Result<Vec<u8>, Error> {
        let h = self.h;
        let p = self.c.decrypt(&h, ct)?;
        self.mix_hash(ct);
        Ok(p)
    }

    /// Chi è il prossimo a scrivere (passi 0 e 2 l'iniziatore, 1 chi risponde).
    pub fn my_turn(&self) -> bool {
        self.step < 3 && (self.step % 2 == 0) == self.initiator
    }

    pub fn finished(&self) -> bool {
        self.step == 3
    }

    /// Prossimo messaggio da mandare, con un testo (`payload`) cifrato quando le chiavi ci sono già.
    pub fn write(&mut self, payload: &[u8]) -> Result<Vec<u8>, Error> {
        if !self.my_turn() {
            return Err(Error::Malformed);
        }
        let mut out = Vec::new();
        match self.step {
            0 => {
                let e = public_of(&self.e);
                self.mix_hash(&e);
                out.extend_from_slice(&e);
            }
            1 => {
                let e = public_of(&self.e);
                self.mix_hash(&e);
                out.extend_from_slice(&e);
                let re = self.re.ok_or(Error::Malformed)?;
                self.mix_key(&dh(&self.e, &re)?);
                let s = public_of(&self.s);
                out.extend(self.enc_hash(&s)?);
                let re = self.re.ok_or(Error::Malformed)?;
                self.mix_key(&dh(&self.s, &re)?);
            }
            _ => {
                let s = public_of(&self.s);
                out.extend(self.enc_hash(&s)?);
                let re = self.re.ok_or(Error::Malformed)?;
                self.mix_key(&dh(&self.s, &re)?);
            }
        }
        out.extend(self.enc_hash(payload)?);
        self.step += 1;
        Ok(out)
    }

    /// Messaggio ricevuto; restituisce il testo che portava.
    pub fn read(&mut self, msg: &[u8]) -> Result<Vec<u8>, Error> {
        if self.my_turn() || self.step >= 3 {
            return Err(Error::Malformed);
        }
        let mut m = msg;
        let take = |m: &mut &[u8], n: usize| -> Result<Vec<u8>, Error> {
            if m.len() < n {
                return Err(Error::Malformed);
            }
            let (a, b) = m.split_at(n);
            *m = b;
            Ok(a.to_vec())
        };
        match self.step {
            0 => {
                let re: [u8; 32] = take(&mut m, 32)?.try_into().unwrap();
                self.mix_hash(&re);
                self.re = Some(re);
            }
            1 => {
                let re: [u8; 32] = take(&mut m, 32)?.try_into().unwrap();
                self.mix_hash(&re);
                self.re = Some(re);
                self.mix_key(&dh(&self.e, &re)?);
                let enc_s = take(&mut m, 32 + TAG)?;
                let rs: [u8; 32] = self.dec_hash(&enc_s)?.try_into().map_err(|_| Error::Malformed)?;
                self.rs = Some(rs);
                self.mix_key(&dh(&self.e, &rs)?);
            }
            _ => {
                let enc_s = take(&mut m, 32 + TAG)?;
                let rs: [u8; 32] = self.dec_hash(&enc_s)?.try_into().map_err(|_| Error::Malformed)?;
                self.rs = Some(rs);
                self.mix_key(&dh(&self.e, &rs)?);
            }
        }
        let p = self.dec_hash(m)?;
        self.step += 1;
        Ok(p)
    }

    /// Chiave fissa dell'altro NAS (nota dopo il secondo messaggio).
    pub fn remote_static(&self) -> Option<[u8; 32]> {
        self.rs
    }

    /// Fine: da qui si parla cifrato. `code` è il codice da confrontare sui due schermi.
    pub fn split(self) -> Result<(Transport, [u8; 32]), Error> {
        if !self.finished() {
            return Err(Error::Malformed);
        }
        let (k1, k2) = hkdf2(&self.ck, &[]);
        let (send, recv) = if self.initiator { (k1, k2) } else { (k2, k1) };
        Ok((Transport { send: Cipher { k: Some(send), n: 0 }, recv: Cipher { k: Some(recv), n: 0 } }, self.h))
    }
}

pub struct Transport {
    send: Cipher,
    recv: Cipher,
}

impl Transport {
    pub fn encrypt(&mut self, pt: &[u8]) -> Result<Vec<u8>, Error> {
        self.send.encrypt(&[], pt)
    }
    pub fn decrypt(&mut self, ct: &[u8]) -> Result<Vec<u8>, Error> {
        self.recv.decrypt(&[], ct)
    }
}
