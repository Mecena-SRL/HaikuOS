//! Formato della chiave pubblica di adb (`RSAPublicKey` di `libcrypto_utils/android_pubkey`).
//!
//! La struttura binaria, tutta little-endian, per RSA a 2048 bit:
//! `u32 len_in_words (64) | u32 n0inv | [u8;256] modulus | [u8;256] rr | u32 exponent`
//! dove `n0inv = -1 / n[0] mod 2^32` e `rr = (2^2048)^2 mod n`. Sul filo si manda in base64,
//! seguita da uno spazio, dal nome ("utente@host") e da un NUL.
//! **Da verificare** con un telefono: il calcolo di `n0inv` e `rr` richiede aritmetica a precisione
//! multipla, che sta nel crate che fornisce il [`crate::Signer`], non qui.

use crate::{base64, Error};

pub const MODULUS_LEN: usize = 256;
pub const KEY_STRUCT_LEN: usize = 4 + 4 + MODULUS_LEN + MODULUS_LEN + 4;
/// Spazio massimo per il testo: base64 della struttura, spazio, nome fino a 64 byte, NUL.
pub const PUBLIC_KEY_TEXT_MAX: usize = base64::encoded_len(KEY_STRUCT_LEN) + 1 + 64 + 1;

/// Scrive la struttura binaria.
pub fn encode_struct(n0inv: u32, modulus: &[u8; MODULUS_LEN], rr: &[u8; MODULUS_LEN], exponent: u32) -> [u8; KEY_STRUCT_LEN] {
    let mut b = [0u8; KEY_STRUCT_LEN];
    b[0..4].copy_from_slice(&((MODULUS_LEN / 4) as u32).to_le_bytes());
    b[4..8].copy_from_slice(&n0inv.to_le_bytes());
    b[8..8 + MODULUS_LEN].copy_from_slice(modulus);
    b[8 + MODULUS_LEN..8 + 2 * MODULUS_LEN].copy_from_slice(rr);
    b[8 + 2 * MODULUS_LEN..].copy_from_slice(&exponent.to_le_bytes());
    b
}

/// Scrive il testo da mandare con AUTH/RSAPUBLICKEY. Ritorna i byte scritti (NUL incluso).
pub fn encode_public_key(key: &[u8; KEY_STRUCT_LEN], name: &str, out: &mut [u8]) -> Result<usize, Error> {
    if name.len() > 64 || name.bytes().any(|b| b == 0) {
        return Err(Error::Malformed);
    }
    let n = base64::encode(key, out).ok_or(Error::Full)?;
    let total = n + 1 + name.len() + 1;
    if out.len() < total {
        return Err(Error::Full);
    }
    out[n] = b' ';
    out[n + 1..n + 1 + name.len()].copy_from_slice(name.as_bytes());
    out[total - 1] = 0;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struttura_e_testo() {
        let mut m = [0u8; MODULUS_LEN];
        m[0] = 0xAB;
        m[255] = 0xCD;
        let rr = [0x11u8; MODULUS_LEN];
        let k = encode_struct(0xDEAD_BEEF, &m, &rr, 65537);
        assert_eq!(k.len(), 524);
        assert_eq!(&k[..8], &[64, 0, 0, 0, 0xEF, 0xBE, 0xAD, 0xDE]);
        assert_eq!((k[8], k[263], k[264]), (0xAB, 0xCD, 0x11));
        assert_eq!(&k[520..], &[1, 0, 1, 0]);
        let mut out = [0u8; PUBLIC_KEY_TEXT_MAX];
        let n = encode_public_key(&k, "haiku@haiku", &mut out).unwrap();
        // 524 byte → 700 caratteri base64 (525 / 3 * 4 arrotondato), spazio, 11 di nome, NUL.
        assert_eq!(n, 700 + 1 + 11 + 1);
        assert_eq!(out[n - 1], 0);
        assert_eq!(&out[701..712], b"haiku@haiku");
        assert_eq!(&out[..4], b"QAAA"); // 0x40 0x00 0x00 ...
        assert_eq!(encode_public_key(&k, "a\0b", &mut out), Err(Error::Malformed));
        assert_eq!(encode_public_key(&k, "x", &mut out[..100]), Err(Error::Full));
    }
}
