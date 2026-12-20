//! Trama (docs/messaggi-sicuri.md): identità a chiavi, accordo 3DH con prechiave firmata e Double
//! Ratchet. Crittografia di RustCrypto/dalek (X25519, Ed25519, ChaCha20-Poly1305, BLAKE2s), niente
//! scritto a mano; sans-io: il chiamante passa la casualità (32 byte freschi dove serve).
//! Da aggiungere: parte post-quantum (ML-KEM nel segreto iniziale), intestazione cifrata, mittente sigillato.
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use blake2::digest::{FixedOutput, KeyInit, Update};
use blake2::{Blake2s256, Blake2sMac256, Digest};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use curve25519_dalek::montgomery::MontgomeryPoint;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

/// Messaggi saltati che si tengono per chi arriva in disordine.
pub mod fantasma;
pub mod finestre;
pub mod merkle;
pub mod frag;
pub mod pq;
pub mod relay;
pub mod senderkey;
pub mod tunnel;

pub const MAX_SKIP: usize = 64;
/// Intestazione di un messaggio: chiave DH (32), messaggi della catena precedente (4), numero (4).
pub const HEADER: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Firma della prechiave sbagliata o chiave non valida.
    Bundle,
    /// Messaggio corto, alterato, di troppo avanti o già visto.
    Message,
    /// Bob non può scrivere prima di aver ricevuto.
    NoSendChain,
}

pub(crate) fn mac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <Blake2sMac256 as KeyInit>::new_from_slice(key).expect("chiave da 32 byte");
    for p in parts {
        Update::update(&mut m, p);
    }
    m.finalize_fixed().into()
}

pub(crate) fn dh(secret: &[u8; 32], public: &[u8; 32]) -> Result<[u8; 32], Error> {
    let s = MontgomeryPoint(*public).mul_clamped(*secret).to_bytes();
    if s == [0; 32] { Err(Error::Message) } else { Ok(s) }
}

/// Chiave pubblica X25519 da una privata.
pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

/// Chiavi pubbliche di una persona: firma (Ed25519) e accordo (X25519).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Public {
    pub sign: [u8; 32],
    pub agree: [u8; 32],
}

impl Public {
    /// Indirizzo: hash delle due chiavi, niente numero di telefono.
    pub fn address(&self) -> [u8; 32] {
        let mut h = Blake2s256::new();
        Digest::update(&mut h, b"trama-address");
        Digest::update(&mut h, self.sign);
        Digest::update(&mut h, self.agree);
        h.finalize().into()
    }
}

/// Identità: un seme di 32 byte da cui escono la chiave di firma e quella di accordo.
pub struct Identity {
    sign: SigningKey,
    agree: [u8; 32],
    pq: (<ml_kem::MlKem768 as ml_kem::KemCore>::DecapsulationKey, <ml_kem::MlKem768 as ml_kem::KemCore>::EncapsulationKey),
}

impl Identity {
    /// Richiesta di ritiro dal relay: «G» + mie chiavi + minuto + firma. Il relay verifica che le
    /// chiavi diano l'indirizzo della cassetta, così solo il proprietario la svuota.
    pub fn get_request(&self, now_min: u32) -> Vec<u8> {
        let p = self.public();
        let sig = ed25519_dalek::Signer::sign(&self.sign, &[b"trama-get".as_slice(), &now_min.to_le_bytes()].concat());
        [&[b'G'][..], &p.sign, &p.agree, &now_min.to_le_bytes(), &sig.to_bytes()].concat()
    }
    /// Ritiro da una cassetta di gruppo: «H» + chiavi + minuto + da quale numero + firma. Chi ha la
    /// chiave del gruppo (l'identità derivata dal segreto del gruppo) legge il registro senza svuotarlo.
    pub fn group_get_request(&self, now_min: u32, since: u32) -> Vec<u8> {
        let p = self.public();
        let sig = self.sign_msg(&[b"trama-hget".as_slice(), &now_min.to_le_bytes(), &since.to_le_bytes()].concat());
        [&[b'H'][..], &p.sign, &p.agree, &now_min.to_le_bytes(), &since.to_le_bytes(), &sig].concat()
    }
    /// Firma `m` con la chiave di firma di questa identità.
    pub fn sign_msg(&self, m: &[u8]) -> [u8; 64] {
        Signer::sign(&self.sign, m).to_bytes()
    }
    /// Chiave privata di accordo, solo per il tunnel della conversazione (resta nel crate).
    pub(crate) fn agree_secret(&self) -> [u8; 32] {
        self.agree
    }
    /// Apre una busta sigillata per me (`seal_for`): chi la porta non sa da chi viene né cosa dice.
    pub fn open_sealed(&self, blob: &[u8]) -> Result<Vec<u8>, Error> {
        match blob.first() {
            Some(2) => pq::open_pq(self, blob),
            Some(1) => {
                let eph: [u8; 32] = blob.get(1..33).and_then(|e| e.try_into().ok()).ok_or(Error::Message)?;
                let k = mac(&dh(&self.agree, &eph)?, &[b"trama-sealed", &eph]);
                open(&k, &blob[..33], &[], &blob[33..])
            }
            _ => Err(Error::Message),
        }
    }
    pub fn new(seed: [u8; 32]) -> Identity {
        Identity { sign: SigningKey::from_bytes(&mac(&seed, &[b"sign"])), agree: mac(&seed, &[b"agree"]), pq: pq::keypair(&seed) }
    }
    pub fn public(&self) -> Public {
        Public { sign: self.sign.verifying_key().to_bytes(), agree: public_key(&self.agree) }
    }
}

/// Busta sigillata: cifra `pt` per la chiave di accordo del destinatario con una chiave effimera
/// fresca `eph` (mai riusata). Dentro ci può stare anche chi scrive: fuori non si vede.
pub fn seal_for(to_agree: &[u8; 32], eph: &[u8; 32], pt: &[u8]) -> Result<Vec<u8>, Error> {
    let k = mac(&dh(eph, to_agree)?, &[b"trama-sealed", &public_key(eph)]);
    Ok(seal(&k, &[&[1u8][..], &public_key(eph)].concat(), &[], pt))
}

/// Controlla la firma `sig` di `m` fatta dalla chiave di firma `sign`.
pub fn verify_sig(sign: &[u8; 32], m: &[u8], sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(sign).is_ok_and(|k| k.verify(m, &Signature::from_bytes(sig)).is_ok())
}

/// Controlla un ritiro da cassetta di gruppo: (cassetta, minuto, da quale numero).
pub fn check_hget(req: &[u8]) -> Option<([u8; 32], u32, u32)> {
    if req.len() != 137 || req[0] != b'H' {
        return None;
    }
    let id = Public { sign: req.get(1..33)?.try_into().ok()?, agree: req.get(33..65)?.try_into().ok()? };
    let (t, since) = (u32::from_le_bytes(req.get(65..69)?.try_into().ok()?), u32::from_le_bytes(req.get(69..73)?.try_into().ok()?));
    let sig: [u8; 64] = req.get(73..137)?.try_into().ok()?;
    verify_sig(&id.sign, &[b"trama-hget".as_slice(), &t.to_le_bytes(), &since.to_le_bytes()].concat(), &sig).then(|| (id.address(), t, since))
}

/// Controlla una richiesta di ritiro: la cassetta (indirizzo) e il minuto, se la firma è giusta.
pub fn check_get(req: &[u8]) -> Option<([u8; 32], u32)> {
    if req.len() != 133 || req[0] != b'G' {
        return None;
    }
    let (sign, agree) = (req.get(1..33)?, req.get(33..65)?);
    let id = Public { sign: sign.try_into().ok()?, agree: agree.try_into().ok()? };
    let t = u32::from_le_bytes(req.get(65..69)?.try_into().ok()?);
    let sig = Signature::from_bytes(req.get(69..133)?.try_into().ok()?);
    let k = VerifyingKey::from_bytes(&id.sign).ok()?;
    k.verify(&[b"trama-get".as_slice(), &t.to_le_bytes()].concat(), &sig).ok()?;
    Some((id.address(), t))
}

/// Prechiave firmata che si lascia sulla cassetta per chi vuole iniziare una conversazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub id: Public,
    pub spk: [u8; 32],
    pub sig: [u8; 64],
}

impl Bundle {
    /// `spk_secret`: prechiave privata fresca, da tenere finché non arriva il primo messaggio.
    pub fn new(me: &Identity, spk_secret: &[u8; 32]) -> Bundle {
        let spk = public_key(spk_secret);
        Bundle { id: me.public(), spk, sig: me.sign.sign(&[b"trama-spk".as_slice(), &spk].concat()).to_bytes() }
    }
    pub fn verify(&self) -> Result<(), Error> {
        let k = VerifyingKey::from_bytes(&self.id.sign).map_err(|_| Error::Bundle)?;
        k.verify(&[b"trama-spk".as_slice(), &self.spk].concat(), &Signature::from_bytes(&self.sig)).map_err(|_| Error::Bundle)
    }
}

fn secret(parts: [[u8; 32]; 3]) -> [u8; 32] {
    mac(&[0x54; 32], &[&parts[0], &parts[1], &parts[2]])
}

/// Chi scrive per primo: 3DH con la prechiave firmata; `eph` = segreto effimero fresco.
/// Torna il segreto condiviso e la chiave effimera pubblica, da mandare col primo messaggio.
pub fn start(me: &Identity, eph: &[u8; 32], to: &Bundle) -> Result<([u8; 32], [u8; 32]), Error> {
    to.verify()?;
    let s = secret([dh(&me.agree, &to.spk)?, dh(eph, &to.id.agree)?, dh(eph, &to.spk)?]);
    Ok((s, public_key(eph)))
}

/// Chi riceve: stesso segreto da identità di chi scrive e sua chiave effimera.
pub fn accept(me: &Identity, spk_secret: &[u8; 32], from: &Public, eph: &[u8; 32]) -> Result<[u8; 32], Error> {
    Ok(secret([dh(spk_secret, &from.agree)?, dh(&me.agree, eph)?, dh(spk_secret, eph)?]))
}

/// Numero di sicurezza: 12 gruppi da 5 cifre e 4 segni (0..16), uguali sui due telefoni.
pub fn safety_number(a: &Public, b: &Public) -> ([u32; 12], [u8; 4]) {
    let (x, y) = (a.address(), b.address());
    let (lo, hi) = if x <= y { (x, y) } else { (y, x) };
    let mut h: [u8; 32] = Blake2s256::new().chain_update(b"trama-safety").chain_update(lo).chain_update(hi).finalize().into();
    for _ in 0..1024 {
        h = Blake2s256::new().chain_update(h).chain_update(lo).chain_update(hi).finalize().into();
    }
    let h2: [u8; 32] = Blake2s256::new().chain_update(h).chain_update([1]).finalize().into();
    let (mut g, mut s) = ([0u32; 12], [0u8; 4]);
    for (i, g) in g.iter_mut().enumerate() {
        let b = if i < 8 { &h[i * 4..i * 4 + 4] } else { &h2[(i - 8) * 4..(i - 8) * 4 + 4] };
        *g = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) % 100_000;
    }
    for (i, s) in s.iter_mut().enumerate() {
        *s = h2[16 + i] % 16;
    }
    (g, s)
}

/// Un lato della conversazione (Double Ratchet).
#[derive(Clone)]
pub struct Session {
    dhs: [u8; 32],
    dhr: Option<[u8; 32]>,
    rk: [u8; 32],
    cks: Option<[u8; 32]>,
    ckr: Option<[u8; 32]>,
    ns: u32,
    nr: u32,
    pn: u32,
    skipped: Vec<([u8; 32], u32, [u8; 32])>,
}

fn kdf_rk(rk: &[u8; 32], dh: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    (mac(rk, &[dh, &[1]]), mac(rk, &[dh, &[2]]))
}

fn kdf_ck(ck: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    (mac(ck, &[&[2]]), mac(ck, &[&[1]]))
}

pub(crate) fn seal(mk: &[u8; 32], header: &[u8], ad: &[u8], pt: &[u8]) -> Vec<u8> {
    let c = ChaCha20Poly1305::new(Key::from_slice(mk));
    let mut out = header.to_vec();
    out.extend(c.encrypt(Nonce::from_slice(&[0; 12]), chacha20poly1305::aead::Payload { msg: pt, aad: &[ad, header].concat() }).expect("cifratura"));
    out
}

pub(crate) fn open(mk: &[u8; 32], header: &[u8], ad: &[u8], ct: &[u8]) -> Result<Vec<u8>, Error> {
    let c = ChaCha20Poly1305::new(Key::from_slice(mk));
    c.decrypt(Nonce::from_slice(&[0; 12]), chacha20poly1305::aead::Payload { msg: ct, aad: &[ad, header].concat() }).map_err(|_| Error::Message)
}

impl Session {
    /// Chi ha scritto per primo: conosce la prechiave di chi riceve; `fresh` = segreto DH nuovo.
    pub fn alice(sk: [u8; 32], bob_spk: [u8; 32], fresh: [u8; 32]) -> Result<Session, Error> {
        let (rk, cks) = kdf_rk(&sk, &dh(&fresh, &bob_spk)?);
        Ok(Session { dhs: fresh, dhr: Some(bob_spk), rk, cks: Some(cks), ckr: None, ns: 0, nr: 0, pn: 0, skipped: Vec::new() })
    }
    /// Chi riceve: usa la propria prechiave privata come prima chiave DH.
    pub fn bob(sk: [u8; 32], spk_secret: [u8; 32]) -> Session {
        Session { dhs: spk_secret, dhr: None, rk: sk, cks: None, ckr: None, ns: 0, nr: 0, pn: 0, skipped: Vec::new() }
    }

    /// Stato da salvare su disco (contiene segreti: va tenuto cifrato).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.extend(self.dhs);
        o.extend(self.rk);
        for k in [&self.dhr, &self.cks, &self.ckr] {
            match k {
                Some(k) => {
                    o.push(1);
                    o.extend(k);
                }
                None => o.push(0),
            }
        }
        for n in [self.ns, self.nr, self.pn] {
            o.extend(n.to_le_bytes());
        }
        o.extend((self.skipped.len() as u16).to_le_bytes());
        for (a, n, k) in &self.skipped {
            o.extend(a);
            o.extend(n.to_le_bytes());
            o.extend(k);
        }
        o
    }

    pub fn from_bytes(b: &[u8]) -> Option<Session> {
        let mut at = 0usize;
        let mut take = |n: usize| {
            let r = b.get(at..at + n);
            at += n;
            r
        };
        let k32 = |s: &[u8]| -> [u8; 32] { s.try_into().expect("32") };
        let dhs = k32(take(32)?);
        let rk = k32(take(32)?);
        let mut opt = [None; 3];
        for o in &mut opt {
            *o = match take(1)?[0] {
                0 => None,
                _ => Some(k32(take(32)?)),
            };
        }
        let mut n = [0u32; 3];
        for x in &mut n {
            *x = u32::from_le_bytes(take(4)?.try_into().ok()?);
        }
        let cnt = u16::from_le_bytes(take(2)?.try_into().ok()?) as usize;
        if cnt > MAX_SKIP * 4 {
            return None;
        }
        let mut skipped = Vec::new();
        for _ in 0..cnt {
            let a = k32(take(32)?);
            let i = u32::from_le_bytes(take(4)?.try_into().ok()?);
            skipped.push((a, i, k32(take(32)?)));
        }
        (at == b.len()).then_some(Session { dhs, dhr: opt[0], rk, cks: opt[1], ckr: opt[2], ns: n[0], nr: n[1], pn: n[2], skipped })
    }

    /// Cifra un messaggio; `ad` = dati autenticati (le due identità).
    pub fn encrypt(&mut self, ad: &[u8], pt: &[u8]) -> Result<Vec<u8>, Error> {
        let ck = self.cks.ok_or(Error::NoSendChain)?;
        let (next, mk) = kdf_ck(&ck);
        self.cks = Some(next);
        let mut h = Vec::with_capacity(HEADER);
        h.extend(public_key(&self.dhs));
        h.extend(self.pn.to_le_bytes());
        h.extend(self.ns.to_le_bytes());
        self.ns += 1;
        Ok(seal(&mk, &h, ad, pt))
    }

    /// Apre un messaggio; `fresh` = segreto DH nuovo, usato solo se l'altro ha girato la chiave.
    /// Se fallisce lo stato non cambia.
    pub fn decrypt(&mut self, fresh: [u8; 32], ad: &[u8], msg: &[u8]) -> Result<Vec<u8>, Error> {
        if msg.len() < HEADER + 16 {
            return Err(Error::Message);
        }
        let (h, ct) = msg.split_at(HEADER);
        let dh_pub: [u8; 32] = h[..32].try_into().unwrap();
        let (pn, n) = (u32::from_le_bytes(h[32..36].try_into().unwrap()), u32::from_le_bytes(h[36..40].try_into().unwrap()));
        if let Some(i) = self.skipped.iter().position(|s| s.0 == dh_pub && s.1 == n) {
            let pt = open(&self.skipped[i].2, h, ad, ct)?;
            self.skipped.remove(i);
            return Ok(pt);
        }
        let mut t = self.clone();
        if t.dhr != Some(dh_pub) {
            t.skip(pn)?;
            t.pn = t.ns;
            (t.ns, t.nr, t.dhr) = (0, 0, Some(dh_pub));
            let (rk, ckr) = kdf_rk(&t.rk, &dh(&t.dhs, &dh_pub)?);
            t.dhs = fresh;
            let (rk, cks) = kdf_rk(&rk, &dh(&t.dhs, &dh_pub)?);
            (t.rk, t.ckr, t.cks) = (rk, Some(ckr), Some(cks));
        }
        t.skip(n)?;
        let (next, mk) = kdf_ck(&t.ckr.ok_or(Error::Message)?);
        let pt = open(&mk, h, ad, ct)?;
        (t.ckr, t.nr) = (Some(next), t.nr + 1);
        *self = t;
        Ok(pt)
    }

    /// Tiene da parte le chiavi dei messaggi non ancora arrivati fino al numero `until`.
    fn skip(&mut self, until: u32) -> Result<(), Error> {
        let Some(mut ck) = self.ckr else { return Ok(()) };
        if until.saturating_sub(self.nr) as usize > MAX_SKIP {
            return Err(Error::Message);
        }
        while self.nr < until {
            let (next, mk) = kdf_ck(&ck);
            ck = next;
            if self.skipped.len() == MAX_SKIP {
                self.skipped.remove(0);
            }
            self.skipped.push((self.dhr.unwrap_or_default(), self.nr, mk));
            self.nr += 1;
        }
        self.ckr = Some(ck);
        Ok(())
    }
}
