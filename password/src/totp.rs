//! Codici a due fattori: TOTP (RFC 6238) da un `otpauth://totp/...` o da un segreto base32.
use alloc::vec::Vec;
use hmac::{Hmac, Mac};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Algo {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Totp {
    pub secret: Vec<u8>,
    pub digits: u32,
    pub period: u64,
    pub algo: Algo,
}

/// Base32 (RFC 4648), spazi e `=` ignorati, maiuscole o minuscole.
pub fn base32(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.bytes().filter(|c| !matches!(c, b' ' | b'=' | b'-')) {
        let v = match c.to_ascii_uppercase() {
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        acc = acc << 5 | v as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

impl Totp {
    pub fn new(secret: Vec<u8>) -> Self {
        Totp { secret, digits: 6, period: 30, algo: Algo::Sha1 }
    }

    /// Legge `otpauth://totp/Etichetta?secret=...&digits=6&period=30&algorithm=SHA1`.
    pub fn parse(uri: &str) -> Option<Self> {
        let q = uri.strip_prefix("otpauth://totp/")?.split_once('?')?.1;
        let mut t = Totp::new(Vec::new());
        for kv in q.split('&') {
            let (k, v) = kv.split_once('=')?;
            match k {
                "secret" => t.secret = base32(v)?,
                "digits" => t.digits = v.parse().ok().filter(|d| (6..=8).contains(d))?,
                "period" => t.period = v.parse().ok().filter(|p| *p > 0)?,
                "algorithm" => {
                    t.algo = match v {
                        "SHA1" => Algo::Sha1,
                        "SHA256" => Algo::Sha256,
                        "SHA512" => Algo::Sha512,
                        _ => return None,
                    }
                }
                _ => {}
            }
        }
        (!t.secret.is_empty()).then_some(t)
    }

    /// Codice per l'istante `unix` (secondi), e secondi rimasti prima che cambi.
    pub fn code(&self, unix: u64) -> (u32, u64) {
        let c = (unix / self.period).to_be_bytes();
        macro_rules! h {
            ($d:ty) => {{
                let mut m = <Hmac<$d>>::new_from_slice(&self.secret).unwrap();
                m.update(&c);
                m.finalize().into_bytes().to_vec()
            }};
        }
        let h = match self.algo {
            Algo::Sha1 => h!(sha1::Sha1),
            Algo::Sha256 => h!(sha2::Sha256),
            Algo::Sha512 => h!(sha2::Sha512),
        };
        let o = (h[h.len() - 1] & 15) as usize;
        let bin = u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]);
        (bin % 10u32.pow(self.digits), self.period - unix % self.period)
    }
}
