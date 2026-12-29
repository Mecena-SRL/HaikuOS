//! Codici a uso singolo, compatibili con tutto quello che si trova in giro:
//! - TOTP (RFC 6238) e HOTP a contatore (RFC 4226), SHA-1/256/512, da 4 a 10 cifre, periodo qualsiasi;
//! - Steam Guard (5 caratteri, `otpauth://steam/` o `encoder=steam`);
//! - `otpauth://` con etichetta ed emittente in percentuale, segreto base32 con o senza `=` e spazi;
//! - esportazione di Google Authenticator (`otpauth-migration://offline?data=`, QR con più conti);
//! - qualunque testo che contiene questi indirizzi (export di Aegis, 2FAS, Ente Auth, andOTP in chiaro).
use alloc::string::String;
use alloc::vec::Vec;
use hmac::{Hmac, Mac};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Algo {
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Totp { period: u64 },
    Hotp { counter: u64 },
    Steam,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Totp {
    pub secret: Vec<u8>,
    pub digits: u32,
    pub algo: Algo,
    pub kind: Kind,
    pub issuer: String,
    pub label: String,
}

const STEAM: &[u8] = b"23456789BCDFGHJKMNPQRTVWXY";

/// Base32 (RFC 4648), spazi, trattini e `=` ignorati, maiuscole o minuscole.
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

fn base32_enc(b: &[u8]) -> String {
    let (mut o, mut acc, mut bits) = (String::new(), 0u32, 0);
    for &x in b {
        acc = acc << 8 | x as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            o.push(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[(acc >> bits & 31) as usize] as char);
        }
    }
    if bits > 0 {
        o.push(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[(acc << (5 - bits) & 31) as usize] as char);
    }
    o
}

pub(crate) fn base64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.bytes().filter(|c| !matches!(c, b'=' | b'\n' | b'\r' | b' ')) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// `%40` → `@`, `+` resta `+` (negli otpauth lo spazio è `%20`).
fn unpct(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let h = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).and_then(|c| h(*c)), b.get(i + 2).and_then(|c| h(*c))) {
            (b'%', Some(x), Some(y)) => {
                o.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                o.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&o).into()
}

fn pct(s: &str, o: &mut String) {
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            o.push('%');
            o.push(b"0123456789ABCDEF"[(b >> 4) as usize] as char);
            o.push(b"0123456789ABCDEF"[(b & 15) as usize] as char);
        }
    }
}

impl Totp {
    pub fn new(secret: Vec<u8>) -> Self {
        Totp { secret, digits: 6, algo: Algo::Sha1, kind: Kind::Totp { period: 30 }, issuer: String::new(), label: String::new() }
    }

    /// Legge `otpauth://totp|hotp|steam/Emittente:conto?secret=...&digits=&period=&counter=&algorithm=&issuer=`.
    pub fn parse(uri: &str) -> Option<Self> {
        let rest = uri.trim().strip_prefix("otpauth://")?;
        let (ty, rest) = rest.split_once('/')?;
        let (label, q) = rest.split_once('?').unwrap_or((rest, ""));
        let mut t = Totp::new(Vec::new());
        t.label = unpct(label);
        if let Some((i, l)) = t.label.split_once(':') {
            (t.issuer, t.label) = (i.trim().into(), l.trim().into());
        }
        t.kind = match ty.to_ascii_lowercase().as_str() {
            "totp" => Kind::Totp { period: 30 },
            "hotp" => Kind::Hotp { counter: 0 },
            "steam" => Kind::Steam,
            _ => return None,
        };
        for kv in q.split('&').filter(|kv| !kv.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            let v = unpct(v);
            match k.to_ascii_lowercase().as_str() {
                "secret" => t.secret = base32(&v)?,
                "digits" => t.digits = v.parse().ok().filter(|d| (4..=10).contains(d))?,
                "period" => {
                    if let Kind::Totp { period } = &mut t.kind {
                        *period = v.parse().ok().filter(|p| *p > 0)?
                    }
                }
                "counter" => {
                    if let Kind::Hotp { counter } = &mut t.kind {
                        *counter = v.parse().ok()?
                    }
                }
                "algorithm" => {
                    t.algo = match v.to_ascii_uppercase().replace('-', "").as_str() {
                        "SHA1" => Algo::Sha1,
                        "SHA256" => Algo::Sha256,
                        "SHA512" => Algo::Sha512,
                        _ => return None,
                    }
                }
                "issuer" if !v.is_empty() => t.issuer = v,
                "encoder" if v.eq_ignore_ascii_case("steam") => t.kind = Kind::Steam,
                _ => {}
            }
        }
        if t.kind == Kind::Steam {
            t.digits = 5;
        }
        (!t.secret.is_empty()).then_some(t)
    }

    /// Torna all'indirizzo `otpauth://` (per salvarlo e per l'export).
    pub fn to_uri(&self) -> String {
        let mut o = String::from("otpauth://");
        o += match self.kind {
            Kind::Totp { .. } => "totp/",
            Kind::Hotp { .. } => "hotp/",
            Kind::Steam => "steam/",
        };
        if !self.issuer.is_empty() {
            pct(&self.issuer, &mut o);
            o.push(':');
        }
        pct(&self.label, &mut o);
        o += "?secret=";
        o += &base32_enc(&self.secret);
        if !self.issuer.is_empty() {
            o += "&issuer=";
            pct(&self.issuer, &mut o);
        }
        o += match self.algo {
            Algo::Sha1 => "",
            Algo::Sha256 => "&algorithm=SHA256",
            Algo::Sha512 => "&algorithm=SHA512",
        };
        if self.digits != 6 && self.kind != Kind::Steam {
            o += &alloc::format!("&digits={}", self.digits);
        }
        match self.kind {
            Kind::Totp { period } if period != 30 => o += &alloc::format!("&period={period}"),
            Kind::Hotp { counter } => o += &alloc::format!("&counter={counter}"),
            _ => {}
        }
        o
    }

    fn raw(&self, n: u64) -> u32 {
        let c = n.to_be_bytes();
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
        u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]])
    }

    fn render(&self, mut v: u32) -> String {
        if self.kind == Kind::Steam {
            return (0..5).map(|_| { let c = STEAM[(v % 26) as usize] as char; v /= 26; c }).collect();
        }
        let n = v as u64 % 10u64.pow(self.digits);
        let s = alloc::format!("{n}");
        "0".repeat(self.digits as usize - s.len()) + &s
    }

    /// Codice per l'istante `unix` (secondi) e secondi prima che cambi (0 per HOTP: cambia col tasto).
    pub fn code(&self, unix: u64) -> (String, u64) {
        let p = match self.kind {
            Kind::Totp { period } => period,
            Kind::Steam => 30,
            Kind::Hotp { counter } => return (self.render(self.raw(counter)), 0),
        };
        (self.render(self.raw(unix / p)), p - unix % p)
    }

    /// HOTP: il prossimo codice (il contatore avanza e va salvato con `to_uri`).
    pub fn advance(&mut self) -> String {
        if let Kind::Hotp { counter } = &mut self.kind {
            *counter += 1;
        }
        self.code(0).0
    }
}

/// Lettore minimo di protobuf: (campo, valore intero o byte).
fn pb(mut b: &[u8]) -> Option<Vec<(u64, u64, &[u8])>> {
    fn var(b: &mut &[u8]) -> Option<u64> {
        let mut v = 0u64;
        for s in (0..64).step_by(7) {
            let (&x, t) = b.split_first()?;
            *b = t;
            v |= ((x & 0x7f) as u64) << s;
            if x < 0x80 {
                return Some(v);
            }
        }
        None
    }
    let mut out = Vec::new();
    while !b.is_empty() {
        let k = var(&mut b)?;
        match k & 7 {
            0 => out.push((k >> 3, var(&mut b)?, &[][..])),
            2 => {
                let n = var(&mut b)? as usize;
                let (d, t) = b.split_at_checked(n)?;
                b = t;
                out.push((k >> 3, 0, d));
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Esportazione di Google Authenticator: `otpauth-migration://offline?data=<base64 protobuf>`.
pub fn migration(uri: &str) -> Option<Vec<Totp>> {
    let data = uri.trim().strip_prefix("otpauth-migration://offline?")?.split('&').find_map(|kv| kv.strip_prefix("data="))?;
    let mut out = Vec::new();
    for (f, _, p) in pb(&base64(&unpct(data))?)? {
        if f != 1 {
            continue;
        }
        let mut t = Totp::new(Vec::new());
        for (g, v, d) in pb(p)? {
            let s = || String::from_utf8_lossy(d).into_owned();
            match g {
                1 => t.secret = d.into(),
                2 => t.label = s(),
                3 => t.issuer = s(),
                4 => t.algo = [Algo::Sha1, Algo::Sha1, Algo::Sha256, Algo::Sha512].get(v as usize).copied()?,
                5 => t.digits = if v == 2 { 8 } else { 6 },
                6 => t.kind = if v == 1 { Kind::Hotp { counter: 0 } } else { Kind::Totp { period: 30 } },
                7 => {
                    if let Kind::Hotp { counter } = &mut t.kind {
                        *counter = v
                    }
                }
                _ => {}
            }
        }
        if let Some((i, l)) = t.label.split_once(':').filter(|_| t.issuer.is_empty()) {
            (t.issuer, t.label) = (i.trim().into(), l.trim().into());
        }
        if !t.secret.is_empty() {
            out.push(t);
        }
    }
    Some(out)
}

/// Tutti i codici trovati in un testo qualsiasi (QR letto, file esportato da un'altra app).
pub fn scan(text: &str) -> Vec<Totp> {
    let mut out = Vec::new();
    for w in text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '<' | '>')) {
        if w.starts_with("otpauth-migration://") {
            out.extend(migration(w).unwrap_or_default());
        } else if let Some(t) = w.starts_with("otpauth://").then(|| Totp::parse(w)).flatten() {
            out.push(t);
        }
    }
    out
}
