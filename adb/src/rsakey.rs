//! La chiave del computer: RSA a 2048 bit, generata una volta e tenuta da chi chiama. Tutta la
//! crittografia è del crate `rsa`; qui ci sono solo i formati di adb.
use alloc::vec::Vec;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use rsa::rand_core::CryptoRngCore;
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, Pkcs1v15Sign, RsaPrivateKey};

/// Per chi dà la casualità.
pub use rsa::rand_core;

use crate::key::{encode_public_key, encode_struct, KEY_STRUCT_LEN, MODULUS_LEN};
use crate::{Signer, SIGNATURE_LEN, TOKEN_LEN};

/// DigestInfo di SHA-1 (RFC 8017, §9.2): il token fa da impronta già calcolata.
const SHA1_INFO: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];

pub struct Key<R: CryptoRngCore + Clone> {
    key: RsaPrivateKey,
    /// Casualità per l'accecamento della firma.
    rng: R,
    /// Come il telefono chiama questo computer.
    name: &'static str,
}

impl<R: CryptoRngCore + Clone> Key<R> {
    /// Una chiave nuova: può volerci qualche secondo.
    pub fn generate(mut rng: R, name: &'static str) -> Option<Self> {
        Some(Key { key: RsaPrivateKey::new(&mut rng, MODULUS_LEN * 8).ok()?, rng, name })
    }

    /// Da `to_bytes` (PKCS#8 DER). `None` se non è una chiave da 2048 bit.
    pub fn from_bytes(b: &[u8], rng: R, name: &'static str) -> Option<Self> {
        let key = RsaPrivateKey::from_pkcs8_der(b).ok().filter(|k| k.size() == MODULUS_LEN)?;
        Some(Key { key, rng, name })
    }

    /// La chiave privata, da tenere al sicuro.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        Some(self.key.to_pkcs8_der().ok()?.as_bytes().to_vec())
    }

    fn structure(&self) -> Option<[u8; KEY_STRUCT_LEN]> {
        let n = self.key.n();
        let le = |x: &BigUint| {
            let mut b = [0u8; MODULUS_LEN];
            let v = x.to_bytes_le();
            b[..v.len()].copy_from_slice(&v);
            b
        };
        let m = le(n);
        // Inverso di n modulo 2^32 (Newton: ogni giro raddoppia i bit giusti), col segno cambiato.
        let n0 = u32::from_le_bytes(m[..4].try_into().ok()?);
        let inv = (0..5).fold(1u32, |x, _| x.wrapping_mul(2u32.wrapping_sub(n0.wrapping_mul(x))));
        let rr = (BigUint::from(1u32) << (2 * MODULUS_LEN * 8)) % n;
        Some(encode_struct(inv.wrapping_neg(), &m, &le(&rr), u32::from_be_bytes([&[0u8; 4][..], &self.key.e().to_bytes_be()].concat().last_chunk::<4>().copied()?)))
    }
}

/// Una chiave nuova come la dà `to_bytes`, da un seme casuale e segreto: per farla nascere su un altro core,
/// dove la casualità del sistema non si può usare.
pub fn from_seed(seed: [u8; 32]) -> Option<Vec<u8>> {
    let rng = <rand_chacha::ChaCha20Rng as rand_core::SeedableRng>::from_seed(seed);
    Key::generate(rng, "")?.to_bytes()
}

impl<R: CryptoRngCore + Clone> Signer for Key<R> {
    fn sign_token(&self, token: &[u8; TOKEN_LEN], out: &mut [u8; SIGNATURE_LEN]) -> bool {
        let how = Pkcs1v15Sign { hash_len: Some(TOKEN_LEN), prefix: SHA1_INFO.into() };
        match self.key.sign_with_rng(&mut self.rng.clone(), how, token) {
            Ok(s) if s.len() == SIGNATURE_LEN => {
                out.copy_from_slice(&s);
                true
            }
            _ => false,
        }
    }
    fn public_key(&self, out: &mut [u8]) -> usize {
        self.structure().and_then(|k| encode_public_key(&k, self.name, out).ok()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::pkcs8::LineEnding;

    /// Contro il vero `adb`, se c'è: `adb pubkey` legge la nostra chiave privata e deve scrivere la stessa
    /// chiave pubblica che mandiamo noi.
    #[test]
    fn chiave_uguale_a_quella_di_adb() {
        let k = Key::generate(rand_core::OsRng, "haiku@haiku").unwrap();
        let mut b = [0u8; crate::key::PUBLIC_KEY_TEXT_MAX];
        let n = k.public_key(&mut b);
        let ours = core::str::from_utf8(&b[..n - 1]).unwrap().split(' ').next().unwrap();
        // Salvata e riletta è la stessa.
        let again = Key::from_bytes(&k.to_bytes().unwrap(), rand_core::OsRng, "x").unwrap();
        assert_eq!(again.structure(), k.structure());
        assert!(Key::from_bytes(b"non e' una chiave", rand_core::OsRng, "x").is_none());
        let f = std::env::temp_dir().join(format!("haiku-adb-{}", std::process::id()));
        std::fs::write(&f, k.key.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes()).unwrap();
        let adb = std::process::Command::new("adb").arg("pubkey").arg(&f).output();
        std::fs::remove_file(&f).unwrap();
        match adb {
            Ok(o) => {
                assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
                assert_eq!(String::from_utf8_lossy(&o.stdout).split(' ').next(), Some(ours));
            }
            Err(_) => eprintln!("adb non installato: confronto saltato"),
        }
    }

    /// Nel kernel la chiave nasce su un core con 32 KB di pila: qui ne bastano 24, `std` compresa.
    #[test]
    fn da_un_seme_con_poca_pila() {
        let new = |seed| std::thread::Builder::new().stack_size(24 << 10).spawn(move || from_seed(seed)).unwrap().join().unwrap().unwrap();
        let (a, b) = (new([1; 32]), new([2; 32]));
        assert!(a != b && Key::from_bytes(&a, rand_core::OsRng, "x").is_some());
    }

    #[test]
    fn firma_del_token() {
        let k = Key::generate(rand_core::OsRng, "x").unwrap();
        let (t, mut s) = ([7u8; TOKEN_LEN], [0u8; SIGNATURE_LEN]);
        assert!(k.sign_token(&t, &mut s));
        let how = || Pkcs1v15Sign { hash_len: Some(TOKEN_LEN), prefix: SHA1_INFO.into() };
        assert!(k.key.to_public_key().verify(how(), &t, &s).is_ok());
        assert!(k.key.to_public_key().verify(how(), &[8u8; TOKEN_LEN], &s).is_err());
    }
}
