//! Chiavi del mittente per i gruppi grandi (come Signal e WhatsApp): ognuno ha una catena sua
//! che dà a tutti i membri una volta sola (cifrata, a ciascuno); ogni messaggio si cifra una volta
//! sola con la chiave che esce dalla catena e si firma, e la catena avanza (le chiavi vecchie non
//! si rifanno). Più semplice di MLS: dopo una compromissione la catena guarisce solo quando il
//! mittente la rifà (si rifà quando cambiano i membri).
use crate::{mac, open, seal, verify_sig, Error, Identity, Public};
use alloc::vec::Vec;

/// Quanti messaggi si possono saltare (arrivi fuori ordine).
const MAX_SKIP: u32 = 64;

fn step(ck: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    (mac(ck, &[&[2]]), mac(ck, &[&[1]]))
}

/// La mia catena per scrivere in un gruppo.
#[derive(Clone)]
pub struct SendChain {
    ck: [u8; 32],
    n: u32,
}

impl SendChain {
    pub fn new(seed: [u8; 32]) -> SendChain {
        SendChain { ck: seed, n: 0 }
    }
    /// Lo stato da dare ai membri (catena e numero): 36 byte.
    pub fn export(&self) -> [u8; 36] {
        let mut o = [0u8; 36];
        o[..32].copy_from_slice(&self.ck);
        o[32..].copy_from_slice(&self.n.to_le_bytes());
        o
    }
    pub fn from_export(b: &[u8]) -> Option<SendChain> {
        Some(SendChain { ck: b.get(..32)?.try_into().ok()?, n: u32::from_le_bytes(b.get(32..36)?.try_into().ok()?) })
    }
    /// Cifra e firma: numero (4) + testo cifrato + firma (64) su numero e testo cifrato.
    pub fn encrypt(&mut self, me: &Identity, ad: &[u8], pt: &[u8]) -> Vec<u8> {
        let (next, mk) = step(&self.ck);
        let mut m = seal(&mk, &self.n.to_le_bytes(), ad, pt);
        self.ck = next;
        self.n += 1;
        let sig = me.sign_msg(&[ad, &m].concat());
        m.extend(sig);
        m
    }
}

/// La catena di un altro membro, per leggere quello che scrive.
#[derive(Clone)]
pub struct RecvChain {
    ck: [u8; 32],
    n: u32,
    skipped: Vec<(u32, [u8; 32])>,
}

impl RecvChain {
    pub fn from_export(b: &[u8]) -> Option<RecvChain> {
        let s = SendChain::from_export(b)?;
        Some(RecvChain { ck: s.ck, n: s.n, skipped: Vec::new() })
    }
    pub fn export(&self) -> [u8; 36] {
        SendChain { ck: self.ck, n: self.n }.export()
    }
    /// Apre un messaggio di quel membro (`sign`: la sua chiave di firma). Un messaggio già letto o
    /// alterato non si apre.
    pub fn decrypt(&mut self, sign: &[u8; 32], ad: &[u8], msg: &[u8]) -> Result<Vec<u8>, Error> {
        let (body, sig) = msg.split_at(msg.len().checked_sub(64).ok_or(Error::Message)?);
        if !verify_sig(sign, &[ad, body].concat(), sig.try_into().map_err(|_| Error::Message)?) {
            return Err(Error::Message);
        }
        let n = u32::from_le_bytes(body.get(..4).ok_or(Error::Message)?.try_into().map_err(|_| Error::Message)?);
        if let Some(i) = self.skipped.iter().position(|s| s.0 == n) {
            let (_, mk) = self.skipped.remove(i);
            return open(&mk, &body[..4], ad, &body[4..]);
        }
        if n < self.n || n - self.n > MAX_SKIP {
            return Err(Error::Message);
        }
        let (mut ck, mut skipped) = (self.ck, Vec::new());
        for k in self.n..n {
            let (next, mk) = step(&ck);
            skipped.push((k, mk));
            ck = next;
        }
        let (next, mk) = step(&ck);
        let pt = open(&mk, &body[..4], ad, &body[4..])?;
        (self.ck, self.n) = (next, n + 1);
        self.skipped.extend(skipped);
        let over = self.skipped.len().saturating_sub(MAX_SKIP as usize);
        self.skipped.drain(..over);
        Ok(pt)
    }
}

/// Annuncio della mia catena nella cassetta di gruppo: cifrato col segreto del gruppo (lo sanno solo
/// i membri) e firmato da me, con le mie chiavi dentro, così chi lo legge sa chi è senza conoscermi.
/// `[17][mie chiavi 64][cifrato][firma 64]`.
pub fn announce(me: &Identity, secret: &[u8; 32], gmb: &[u8; 32], chain: &[u8; 36]) -> Vec<u8> {
    let p = me.public();
    let k = mac(secret, &[b"trama-announce"]);
    let head = [&[17u8][..], &p.sign, &p.agree].concat();
    let mut m = seal(&k, &head, gmb, chain);
    let sig = me.sign_msg(&[gmb.as_slice(), &m].concat());
    m.extend(sig);
    m
}

/// Legge un annuncio: le chiavi di chi l'ha scritto e la sua catena. Falso se non è del gruppo o non è firmato.
pub fn read_announce(secret: &[u8; 32], gmb: &[u8; 32], blob: &[u8]) -> Option<(Public, [u8; 36])> {
    let (body, sig) = blob.split_at(blob.len().checked_sub(64)?);
    if body.first() != Some(&17) {
        return None;
    }
    let who = Public { sign: body.get(1..33)?.try_into().ok()?, agree: body.get(33..65)?.try_into().ok()? };
    verify_sig(&who.sign, &[gmb.as_slice(), body].concat(), sig.try_into().ok()?).then_some(())?;
    let k = mac(secret, &[b"trama-announce"]);
    let pt = open(&k, &body[..65], gmb, &body[65..]).ok()?;
    Some((who, pt.try_into().ok()?))
}
