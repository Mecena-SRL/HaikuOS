//! Hash delle password: Argon2id (RFC 9106, raccomandazione OWASP) con sale casuale per
//! utente. Gli hash PBKDF2-SHA256 di prima si leggono ancora: `outdated` dice di rifarli
//! al primo accesso riuscito.

use crate::text::Text;
use kintsugi::argon2::{argon2id, Params};
use sha2::Sha256;

/// Memoria di Argon2id in KiB (OWASP: 19 MiB, 2 passate, 1 corsia).
pub const COST: u32 = 19 * 1024;
pub const SALT_LEN: usize = 16;
pub const DIGEST_LEN: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alg {
    /// Memoria in KiB.
    Argon2id(u32),
    /// Iterazioni (solo lettura degli hash vecchi).
    Pbkdf2(u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hash {
    pub alg: Alg,
    pub salt: [u8; SALT_LEN],
    pub digest: [u8; DIGEST_LEN],
}

fn digest(alg: Alg, pw: &[u8], salt: &[u8; SALT_LEN]) -> [u8; DIGEST_LEN] {
    let mut d = [0u8; DIGEST_LEN];
    match alg {
        Alg::Argon2id(m) => argon2id(
            &mut d,
            pw,
            salt,
            b"",
            b"",
            Params {
                t: 2,
                m: m.max(8),
                p: 1,
            },
        ),
        Alg::Pbkdf2(n) => pbkdf2::pbkdf2_hmac::<Sha256>(pw, salt, n, &mut d),
    }
    d
}

impl Hash {
    /// Nuovo hash Argon2id con `cost` KiB di memoria (di solito `COST`).
    pub fn new(password: &[u8], salt: &[u8; SALT_LEN], cost: u32) -> Self {
        Self::with(Alg::Argon2id(cost), password, salt)
    }

    pub fn with(alg: Alg, password: &[u8], salt: &[u8; SALT_LEN]) -> Self {
        Self {
            alg,
            salt: *salt,
            digest: digest(alg, password, salt),
        }
    }

    /// Confronto a tempo costante con la password fornita.
    pub fn verify(&self, password: &[u8]) -> bool {
        let other = digest(self.alg, password, &self.salt);
        self.digest
            .iter()
            .zip(other.iter())
            .fold(0u8, |d, (a, b)| d | a ^ b)
            == 0
    }

    /// Vero se l'hash è più debole di un Argon2id con `cost`: va rifatto all'accesso.
    pub fn outdated(&self, cost: u32) -> bool {
        !matches!(self.alg, Alg::Argon2id(m) if m >= cost)
    }

    /// Legge il formato di `encode`. `None` se il testo non è valido.
    pub fn decode(s: &str) -> Option<Self> {
        let mut it = s.trim().split('$');
        let tag = it.next()?;
        let n: u32 = it.next()?.parse().ok().filter(|&n| n > 0)?;
        let alg = match tag {
            "argon2id" => Alg::Argon2id(n),
            "pbkdf2-sha256" => Alg::Pbkdf2(n),
            _ => return None,
        };
        let (mut salt, mut digest) = ([0u8; SALT_LEN], [0u8; DIGEST_LEN]);
        if !unhex(it.next()?, &mut salt) || !unhex(it.next()?, &mut digest) || it.next().is_some() {
            return None;
        }
        Some(Self { alg, salt, digest })
    }

    /// Formato: `argon2id$<KiB>$<sale hex>$<digest hex>` (o `pbkdf2-sha256$<iterazioni>$...`).
    pub fn encode(&self) -> Text<128> {
        let mut out = [0u8; 128];
        let mut n = 0;
        let mut put = |bytes: &[u8]| {
            out[n..n + bytes.len()].copy_from_slice(bytes);
            n += bytes.len();
        };
        let (tag, mut v): (&[u8], u32) = match self.alg {
            Alg::Argon2id(m) => (b"argon2id$", m),
            Alg::Pbkdf2(i) => (b"pbkdf2-sha256$", i),
        };
        put(tag);
        let mut num = [0u8; 10];
        let mut i = num.len();
        loop {
            i -= 1;
            num[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        put(&num[i..]);
        let mut hex = [0u8; 2];
        for (k, b) in self.salt.iter().chain(self.digest.iter()).enumerate() {
            if k == 0 || k == SALT_LEN {
                put(b"$");
            }
            hex_byte(*b, &mut hex);
            put(&hex);
        }
        Text::from_bytes(&out[..n]).unwrap_or_else(Text::empty)
    }
}

fn unhex(s: &str, out: &mut [u8]) -> bool {
    let b = s.as_bytes();
    if b.len() != out.len() * 2 {
        return false;
    }
    let nib = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    for (i, o) in out.iter_mut().enumerate() {
        match (nib(b[2 * i]), nib(b[2 * i + 1])) {
            (Some(h), Some(l)) => *o = h << 4 | l,
            _ => return false,
        }
    }
    true
}

fn hex_byte(b: u8, out: &mut [u8; 2]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out[0] = HEX[(b >> 4) as usize];
    out[1] = HEX[(b & 0xf) as usize];
}
