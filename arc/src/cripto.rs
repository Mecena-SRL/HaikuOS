//! I metodi che i formati altrui impongono: AES-CBC (7z, RAR), AES-CTR con HMAC-SHA1 (ZIP AE-2), PBKDF2.
use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use alloc::vec::Vec;
use hmac::{Hmac, Mac};
use sha1::Sha1;

// Vive sullo stack per la durata di una chiamata.
#[allow(clippy::large_enum_variant)]
enum Aes {
    A128(aes::Aes128),
    A256(aes::Aes256),
}

impl Aes {
    fn new(k: &[u8]) -> Aes {
        match k.len() {
            16 => Aes::A128(aes::Aes128::new(GenericArray::from_slice(k))),
            _ => Aes::A256(aes::Aes256::new(GenericArray::from_slice(k))),
        }
    }
    fn blocco(&self, b: &mut [u8], cifra: bool) {
        let b = GenericArray::from_mut_slice(b);
        match (self, cifra) {
            (Aes::A128(a), true) => a.encrypt_block(b),
            (Aes::A128(a), false) => a.decrypt_block(b),
            (Aes::A256(a), true) => a.encrypt_block(b),
            (Aes::A256(a), false) => a.decrypt_block(b),
        }
    }
}

/// Decifra in CBC (la coda che non fa un blocco si butta).
pub fn cbc_apri(k: &[u8], iv: &[u8], dati: &[u8]) -> Vec<u8> {
    let a = Aes::new(k);
    let mut prima = [0u8; 16];
    prima[..iv.len().min(16)].copy_from_slice(&iv[..iv.len().min(16)]);
    let mut out = dati[..dati.len() & !15].to_vec();
    for (o, c) in out.chunks_exact_mut(16).zip(dati.chunks_exact(16)) {
        a.blocco(o, false);
        o.iter_mut().zip(prima).for_each(|(x, p)| *x ^= p);
        prima.copy_from_slice(c);
    }
    out
}

/// Cifra in CBC riempiendo di zeri l'ultimo blocco (così vuole 7z).
pub fn cbc_chiudi(k: &[u8], iv: &[u8; 16], dati: &[u8]) -> Vec<u8> {
    let a = Aes::new(k);
    let mut out = dati.to_vec();
    out.resize(dati.len().next_multiple_of(16), 0);
    let mut prima = *iv;
    for b in out.chunks_exact_mut(16) {
        b.iter_mut().zip(prima).for_each(|(x, p)| *x ^= p);
        a.blocco(b, true);
        prima.copy_from_slice(b);
    }
    out
}

/// Il CTR di WinZip: contatore little-endian che parte da 1.
pub fn ctr_zip(k: &[u8], dati: &mut [u8]) {
    let a = Aes::new(k);
    for (i, b) in dati.chunks_mut(16).enumerate() {
        let mut s = (i as u128 + 1).to_le_bytes();
        a.blocco(&mut s, true);
        b.iter_mut().zip(s).for_each(|(x, s)| *x ^= s);
    }
}

pub fn hmac_sha1(k: &[u8], dati: &[u8]) -> [u8; 20] {
    let mut m = <Hmac<Sha1> as Mac>::new_from_slice(k).unwrap();
    m.update(dati);
    m.finalize().into_bytes().into()
}

/// PBKDF2 (RFC 8018) sopra l'HMAC dato.
pub fn pbkdf2<M: Mac + Clone + hmac::digest::KeyInit>(pass: &[u8], sale: &[u8], giri: u32, out: &mut [u8]) {
    let base = <M as hmac::digest::KeyInit>::new_from_slice(pass).unwrap_or_else(|_| unreachable!());
    for (i, pezzo) in out.chunks_mut(base.clone().finalize().into_bytes().len()).enumerate() {
        let mut m = base.clone();
        m.update(sale);
        m.update(&(i as u32 + 1).to_be_bytes());
        let mut u = m.finalize().into_bytes();
        let mut t = u.clone();
        for _ in 1..giri {
            let mut m = base.clone();
            m.update(&u);
            u = m.finalize().into_bytes();
            t.iter_mut().zip(&u).for_each(|(a, b)| *a ^= b);
        }
        pezzo.copy_from_slice(&t[..pezzo.len()]);
    }
}
