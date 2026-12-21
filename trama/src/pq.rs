//! Parte post-quantum: busta sigillata ibrida (X25519 + ML-KEM-768, FIPS 203). Chi registra il
//! traffico oggi non lo apre nemmeno con un computer quantistico: serve rompere entrambe.
//! La chiave ML-KEM nasce dal seme dell'identità; la casualità la dà il chiamante.
use crate::{dh, mac, open, public_key, seal, Error, Identity};
use alloc::vec::Vec;
use kem::Decapsulate;
use ml_kem::{EncapsulateDeterministic, EncodedSizeUser, KemCore, MlKem768};

type Dk = <MlKem768 as KemCore>::DecapsulationKey;
type Ek = <MlKem768 as KemCore>::EncapsulationKey;

/// Lunghezza della chiave pubblica ML-KEM-768 e del testo cifrato.
pub const EK_LEN: usize = 1184;
pub const CT_LEN: usize = 1088;

pub(crate) fn keypair(seed: &[u8; 32]) -> (Dk, Ek) {
    let (d, z) = (mac(seed, &[b"pq-d"]), mac(seed, &[b"pq-z"]));
    MlKem768::generate_deterministic(&d.into(), &z.into())
}

fn key(dh: &[u8; 32], eph: &[u8; 32], ss: &[u8]) -> [u8; 32] {
    mac(dh, &[b"trama-sealed-pq", eph, ss])
}

/// Busta ibrida per `to_agree` e `to_ek` (la sua chiave ML-KEM). `m`: 32 byte casuali freschi.
pub fn seal_pq(to_agree: &[u8; 32], to_ek: &[u8], eph: &[u8; 32], m: &[u8; 32], pt: &[u8]) -> Result<Vec<u8>, Error> {
    let enc = ml_kem::Encoded::<Ek>::try_from(to_ek).map_err(|_| Error::Bundle)?;
    let ek = Ek::from_bytes(&enc);
    let (ct, ss) = ek.encapsulate_deterministic(&(*m).into()).map_err(|_| Error::Bundle)?;
    let k = key(&dh(eph, to_agree)?, &public_key(eph), &ss);
    let mut head = Vec::with_capacity(1 + 32 + CT_LEN);
    head.push(2);
    head.extend(public_key(eph));
    head.extend(ct.as_slice());
    let body = seal(&k, &head, &[], pt);
    Ok(body)
}

impl Identity {
    /// La mia chiave pubblica ML-KEM, da dare a chi vuole scrivermi con busta ibrida.
    pub fn pq_public(&self) -> Vec<u8> {
        self.pq.1.as_bytes().to_vec()
    }
}

pub(crate) fn open_pq(me: &Identity, blob: &[u8]) -> Result<Vec<u8>, Error> {
    let head = blob.get(..1 + 32 + CT_LEN).ok_or(Error::Message)?;
    let eph: [u8; 32] = head[1..33].try_into().map_err(|_| Error::Message)?;
    let ct = ml_kem::Ciphertext::<MlKem768>::try_from(&head[33..]).map_err(|_| Error::Message)?;
    let ss = me.pq.0.decapsulate(&ct).map_err(|_| Error::Message)?;
    let k = key(&dh(&me.agree, &eph)?, &eph, &ss);
    open(&k, head, &[], &blob[head.len()..])
}
