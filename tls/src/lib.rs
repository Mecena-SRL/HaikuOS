//! TLS 1.3, passo 1: primitivi del key schedule (RFC 8446 §7.1).
//! Nessuna crittografia scritta a mano: HKDF viene da RustCrypto (`hkdf`, `sha2`).
//! Qui: HKDF-Extract/Expand con SHA-256, HKDF-Expand-Label e Derive-Secret.
//! Non ancora: handshake, record layer, verifica dei certificati.

#![no_std]

use hkdf::Hkdf;
use sha2::Sha256;

/// Lunghezza dell'output SHA-256 (secret e transcript hash).
pub const HASH_LEN: usize = 32;

const LABEL_PREFIX: &[u8] = b"tls13 ";
/// Massimo di `HkdfLabel`: 2 (lunghezza) + 1 + 255 (label) + 1 + 255 (context).
const LABEL_MAX: usize = 2 + 1 + 255 + 1 + 255;

/// HKDF-Extract(salt, ikm) -> PRK, con SHA-256.
pub fn extract(salt: &[u8], ikm: &[u8]) -> [u8; HASH_LEN] {
    let (prk, _) = Hkdf::<Sha256>::extract(Some(salt), ikm);
    let mut out = [0u8; HASH_LEN];
    out.copy_from_slice(&prk);
    out
}

/// HKDF-Expand(prk, info, out). `false` se `prk` è troppo corto o `out` è troppo lungo.
pub fn expand(prk: &[u8], info: &[u8], out: &mut [u8]) -> bool {
    match Hkdf::<Sha256>::from_prk(prk) {
        Ok(h) => h.expand(info, out).is_ok(),
        Err(_) => false,
    }
}

/// Codifica `HkdfLabel` (RFC 8446 §7.1): uint16 lunghezza, label "tls13 "+etichetta, context.
/// Restituisce i byte scritti in `buf`, oppure `None` se un campo supera il limite.
pub fn hkdf_label(out_len: u16, label: &[u8], context: &[u8], buf: &mut [u8; LABEL_MAX]) -> Option<usize> {
    let llen = LABEL_PREFIX.len() + label.len();
    if llen > 255 || context.len() > 255 {
        return None;
    }
    let mut i = 0;
    buf[i..i + 2].copy_from_slice(&out_len.to_be_bytes());
    i += 2;
    buf[i] = llen as u8;
    i += 1;
    buf[i..i + LABEL_PREFIX.len()].copy_from_slice(LABEL_PREFIX);
    i += LABEL_PREFIX.len();
    buf[i..i + label.len()].copy_from_slice(label);
    i += label.len();
    buf[i] = context.len() as u8;
    i += 1;
    buf[i..i + context.len()].copy_from_slice(context);
    i += context.len();
    Some(i)
}

/// HKDF-Expand-Label(secret, label, context, out.len()). `false` su errore.
pub fn expand_label(secret: &[u8], label: &[u8], context: &[u8], out: &mut [u8]) -> bool {
    let mut buf = [0u8; LABEL_MAX];
    let Ok(len16) = u16::try_from(out.len()) else { return false };
    let Some(n) = hkdf_label(len16, label, context, &mut buf) else { return false };
    expand(secret, &buf[..n], out)
}

/// Derive-Secret(secret, label, transcript_hash) = HKDF-Expand-Label(..., Hash-len).
/// `transcript_hash` è l'hash SHA-256 della trascrizione dell'handshake fino a quel punto.
pub fn derive_secret(secret: &[u8], label: &[u8], transcript_hash: &[u8]) -> Option<[u8; HASH_LEN]> {
    let mut out = [0u8; HASH_LEN];
    expand_label(secret, label, transcript_hash, &mut out).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 5869, caso di test 1 (SHA-256).
    const IKM: [u8; 22] = [0x0b; 22];
    const SALT: [u8; 13] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    const INFO: [u8; 10] = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
    const PRK: [u8; 32] = [
        0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b, 0xba, 0x63,
        0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a, 0xd7, 0xc2, 0xb3, 0xe5,
    ];
    const OKM: [u8; 42] = [
        0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36, 0x2f, 0x2a,
        0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56, 0xec, 0xc4, 0xc5, 0xbf,
        0x34, 0x00, 0x72, 0x08, 0xd5, 0xb8, 0x87, 0x18, 0x58, 0x65,
    ];

    #[test]
    fn rfc5869_extract() {
        assert_eq!(extract(&SALT, &IKM), PRK);
    }

    #[test]
    fn rfc5869_expand() {
        let mut out = [0u8; 42];
        assert!(expand(&PRK, &INFO, &mut out));
        assert_eq!(out, OKM);
    }

    #[test]
    fn label_encoding_matches_rfc8446() {
        // length 32, label "derived", context vuoto:
        // 00 20 | 0d | "tls13 derived" | 00
        let mut buf = [0u8; LABEL_MAX];
        let n = hkdf_label(32, b"derived", b"", &mut buf).unwrap();
        let want: [u8; 17] = [
            0x00, 0x20, 0x0d, 0x74, 0x6c, 0x73, 0x31, 0x33, 0x20, 0x64, 0x65, 0x72, 0x69, 0x76, 0x65, 0x64,
            0x00,
        ];
        assert_eq!(&buf[..n], &want);
    }

    #[test]
    fn label_rejects_oversize_fields() {
        let mut buf = [0u8; LABEL_MAX];
        let big = [b'a'; 250];
        assert!(hkdf_label(32, &big, b"", &mut buf).is_none());
        assert!(hkdf_label(32, b"x", &[0u8; 256], &mut buf).is_none());
    }

    #[test]
    fn derive_secret_is_expand_label_over_hash() {
        let secret = PRK;
        let th = [7u8; 32];
        let direct = derive_secret(&secret, b"c hs traffic", &th).unwrap();
        let mut via = [0u8; 32];
        assert!(expand_label(&secret, b"c hs traffic", &th, &mut via));
        assert_eq!(direct, via);
    }
}
