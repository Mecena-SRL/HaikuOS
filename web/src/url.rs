//! Parser URL secondo lo standard WHATWG (<https://url.spec.whatwg.org/>), "basic URL parser".
//!
//! Implementato: tutte le macchine a stati (schemi speciali, `file:`, percorsi opachi, URL relativi
//! con base), insiemi di percent-encoding, host dominio/IPv4/IPv6/opaco, porte di default,
//! normalizzazione di `.` e `..` (anche `%2e`), lettere di unità Windows, serializzazione.
//! Domini non ASCII: minuscole + Punycode (RFC 3492). Manca la tabella di mappatura UTS #46
//! completa (normalizzazione NFC, caratteri vietati IDNA): vedi `docs/browser-roadmap.md`.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    /// Nessuno schema e nessuna base utilizzabile.
    MissingScheme,
    InvalidHost,
    InvalidPort,
    InvalidIpv4,
    InvalidIpv6,
    /// Credenziali presenti ma host vuoto (`http://user@/`).
    HostMissing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    Domain(String),
    Ipv4(u32),
    Ipv6([u16; 8]),
    /// Host di schemi non speciali, percent-encoded ma non interpretato.
    Opaque(String),
    /// Host vuoto (`file:///`).
    Empty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    /// Percorso a segmenti, ognuno con la sua `/` davanti (`/a/b`); vuoto = nessun segmento.
    List(String),
    /// Percorso opaco (`mailto:x@y`, `data:...`).
    Opaque(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    scheme: String,
    username: String,
    password: String,
    host: Option<Host>,
    port: Option<u16>,
    path: Path,
    query: Option<String>,
    fragment: Option<String>,
}

/// Porta di default degli schemi speciali (`file` è speciale ma senza porta).
pub fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

/// Più lungo di così, un indirizzo non fa da base a quelli relativi: ogni collegamento della pagina ne farebbe una copia.
pub const LONG: usize = 8192;

pub fn is_special(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss" | "ftp" | "file")
}

// ---------------------------------------------------------------------------------------------
// Insiemi di percent-encoding (§1.3 dello standard).

#[derive(Clone, Copy)]
enum Set {
    C0,
    Fragment,
    Query,
    SpecialQuery,
    Path,
    Userinfo,
}

fn in_set(c: char, set: Set) -> bool {
    let c0 = (c as u32) < 0x20 || (c as u32) > 0x7e;
    match set {
        Set::C0 => c0,
        Set::Fragment => c0 || matches!(c, ' ' | '"' | '<' | '>' | '`'),
        Set::Query => c0 || matches!(c, ' ' | '"' | '#' | '<' | '>'),
        Set::SpecialQuery => in_set(c, Set::Query) || c == '\'',
        Set::Path => in_set(c, Set::Query) || matches!(c, '?' | '^' | '`' | '{' | '}'),
        Set::Userinfo => {
            in_set(c, Set::Path) || matches!(c, '/' | ':' | ';' | '=' | '@' | '[' | '\\' | ']' | '|')
        }
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

fn encode_into(out: &mut String, c: char, set: Set) {
    if in_set(c, set) {
        let mut b = [0u8; 4];
        for &byte in c.encode_utf8(&mut b).as_bytes() {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 15) as usize] as char);
        }
    } else {
        out.push(c);
    }
}

fn hexval(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Contenuto di un URL `data:`: tipo dichiarato e byte.
pub fn data(url: &str) -> Option<(&str, Vec<u8>)> {
    let (head, body) = url.trim().strip_prefix("data:")?.split_once(',')?;
    let body = percent_decode(body);
    Some(match head.rsplit_once(';') {
        Some((kind, b)) if b.trim().eq_ignore_ascii_case("base64") => (kind, base64(&body)),
        _ => (head, body),
    })
}

/// Base64, normale o per gli URL; i caratteri che non ne fanno parte si saltano.
pub fn base64(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in text {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        (acc, bits) = (acc << 6 | v as u32, bits + 6);
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// Percent-decoding di byte (§1.3): `%XX` valido diventa un byte, il resto resta com'è.
pub fn percent_decode(input: &str) -> Vec<u8> {
    let b = input.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hexval(b[i + 1]), hexval(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// `application/x-www-form-urlencoded`: codifica di una coppia nome/valore per form e query.
pub fn form_urlencode(out: &mut String, s: &str) {
    for &b in s.as_bytes() {
        match b {
            b' ' => out.push('+'),
            b'*' | b'-' | b'.' | b'_' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => out.push(b as char),
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 15) as usize] as char);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Host.

fn forbidden_host(c: char) -> bool {
    matches!(
        c,
        '\0' | '\t' | '\n' | '\r' | ' ' | '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'
    )
}

fn forbidden_domain(c: char) -> bool {
    forbidden_host(c) || (c as u32) <= 0x1f || c == '%' || c == '\u{7f}'
}

fn parse_host(input: &str, not_special: bool) -> Result<Host, UrlError> {
    // il DNS si ferma a 253
    if !not_special && input.len() > LONG / 2 {
        return Err(UrlError::InvalidHost);
    }
    if let Some(rest) = input.strip_prefix('[') {
        let inner = rest.strip_suffix(']').ok_or(UrlError::InvalidIpv6)?;
        return parse_ipv6(inner).map(Host::Ipv6);
    }
    if not_special {
        if input.chars().any(forbidden_host) {
            return Err(UrlError::InvalidHost);
        }
        let mut s = String::new();
        for c in input.chars() {
            encode_into(&mut s, c, Set::C0);
        }
        return Ok(Host::Opaque(s));
    }
    let decoded = String::from_utf8_lossy(&percent_decode(input)).into_owned();
    let ascii = domain_to_ascii(&decoded)?;
    if ascii.chars().any(forbidden_domain) {
        return Err(UrlError::InvalidHost);
    }
    if ends_in_number(&ascii) {
        return parse_ipv4(&ascii).map(Host::Ipv4);
    }
    Ok(Host::Domain(ascii))
}

/// Versione ridotta di "domain to ASCII": minuscole e Punycode per le etichette non ASCII.
fn domain_to_ascii(domain: &str) -> Result<String, UrlError> {
    let mut out = String::new();
    // Punti "ideografici" equivalenti (UTS #46).
    let norm: String = domain
        .chars()
        .map(|c| if matches!(c, '\u{3002}' | '\u{ff0e}' | '\u{ff61}') { '.' } else { c })
        .collect();
    for (i, label) in norm.split('.').enumerate() {
        if i > 0 {
            out.push('.');
        }
        if label.is_ascii() {
            out.push_str(&label.to_ascii_lowercase());
        } else {
            let lower: String = label.chars().flat_map(char::to_lowercase).collect();
            out.push_str("xn--");
            punycode_encode(&lower, &mut out).ok_or(UrlError::InvalidHost)?;
        }
    }
    if out.is_empty() {
        return Err(UrlError::InvalidHost);
    }
    Ok(out)
}

/// Codifica Punycode (RFC 3492 §6.3). `None` su overflow o se è lunghissimo: il lavoro cresce col quadrato.
pub fn punycode_encode(input: &str, out: &mut String) -> Option<()> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    fn digit(d: u32) -> char {
        (if d < 26 { b'a' + d as u8 } else { b'0' + (d - 26) as u8 }) as char
    }
    fn adapt(mut delta: u32, num: u32, first: bool) -> u32 {
        delta /= if first { 700 } else { 2 };
        delta += delta / num;
        let mut k = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k += BASE;
        }
        k + (BASE - TMIN + 1) * delta / (delta + 38)
    }
    let cps: Vec<u32> = input.chars().take(1001).map(|c| c as u32).collect();
    if cps.len() > 1000 {
        return None;
    }
    let basic = cps.iter().filter(|&&c| c < 0x80).count() as u32;
    for &c in cps.iter().filter(|&&c| c < 0x80) {
        out.push(c as u8 as char);
    }
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut h) = (128u32, 0u32, 72u32, basic);
    while (h as usize) < cps.len() {
        let m = *cps.iter().filter(|&&c| c >= n).min()?;
        delta = delta.checked_add((m - n).checked_mul(h + 1)?)?;
        n = m;
        for &c in &cps {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias { TMIN } else if k >= bias + TMAX { TMAX } else { k - bias };
                    if q < t {
                        break;
                    }
                    out.push(digit(t + (q - t) % (BASE - t)));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(digit(q));
                bias = adapt(delta, h + 1, h == basic);
                delta = 0;
                h += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    Some(())
}

fn ends_in_number(s: &str) -> bool {
    let last = s.strip_suffix('.').unwrap_or(s).rsplit('.').next().unwrap_or("");
    if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    parse_ipv4_number(last).is_some()
}

/// Numero IPv4: decimale, `0x` esadecimale, `0` ottale. Satura a `u64::MAX` (sempre fuori intervallo).
fn parse_ipv4_number(mut s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let mut radix = 10;
    if s.len() >= 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        s = &s[2..];
        radix = 16;
    } else if s.len() >= 2 && s.starts_with('0') {
        s = &s[1..];
        radix = 8;
    }
    if s.is_empty() {
        return Some(0);
    }
    let mut v: u64 = 0;
    for c in s.chars() {
        let d = c.to_digit(radix)? as u64;
        v = v.saturating_mul(radix as u64).saturating_add(d);
    }
    Some(v)
}

fn parse_ipv4(s: &str) -> Result<u32, UrlError> {
    let parts: Vec<&str> = s.strip_suffix('.').unwrap_or(s).split('.').take(5).collect();
    if parts.len() > 4 {
        return Err(UrlError::InvalidIpv4);
    }
    let mut nums = Vec::with_capacity(4);
    for p in &parts {
        nums.push(parse_ipv4_number(p).ok_or(UrlError::InvalidIpv4)?);
    }
    let (last, init) = nums.split_last().ok_or(UrlError::InvalidIpv4)?;
    if init.iter().any(|&n| n > 255) {
        return Err(UrlError::InvalidIpv4);
    }
    if *last >= 256u64.pow(5 - nums.len() as u32) {
        return Err(UrlError::InvalidIpv4);
    }
    let mut v = *last;
    for (i, &n) in init.iter().enumerate() {
        v += n << (8 * (3 - i));
    }
    Ok(v as u32)
}

fn parse_ipv6(input: &str) -> Result<[u16; 8], UrlError> {
    let e = UrlError::InvalidIpv6;
    let c: Vec<char> = input.chars().collect();
    let at = |i: usize| c.get(i).copied();
    let mut addr = [0u16; 8];
    let mut piece = 0usize;
    let mut compress: Option<usize> = None;
    let mut p = 0usize;
    if at(0) == Some(':') {
        if at(1) != Some(':') {
            return Err(e);
        }
        p += 2;
        piece += 1;
        compress = Some(piece);
    }
    while p < c.len() {
        if piece == 8 {
            return Err(e);
        }
        if c[p] == ':' {
            if compress.is_some() {
                return Err(e);
            }
            p += 1;
            piece += 1;
            compress = Some(piece);
            continue;
        }
        let (mut value, mut length) = (0u32, 0);
        while length < 4 && at(p).map_or(false, |x| x.is_ascii_hexdigit()) {
            value = value * 16 + c[p].to_digit(16).unwrap();
            p += 1;
            length += 1;
        }
        if at(p) == Some('.') {
            if length == 0 {
                return Err(e);
            }
            p -= length;
            if piece > 6 {
                return Err(e);
            }
            let mut seen = 0;
            while p < c.len() {
                let mut v4: Option<u32> = None;
                if seen > 0 {
                    if c[p] == '.' && seen < 4 {
                        p += 1;
                    } else {
                        return Err(e);
                    }
                }
                if !at(p).map_or(false, |x| x.is_ascii_digit()) {
                    return Err(e);
                }
                while let Some(d) = at(p).and_then(|x| x.to_digit(10)) {
                    v4 = match v4 {
                        None => Some(d),
                        Some(0) => return Err(e),
                        Some(v) => Some(v * 10 + d),
                    };
                    if v4.unwrap() > 255 {
                        return Err(e);
                    }
                    p += 1;
                }
                addr[piece] = (addr[piece] << 8) | v4.unwrap() as u16;
                seen += 1;
                if seen == 2 || seen == 4 {
                    piece += 1;
                }
            }
            if seen != 4 {
                return Err(e);
            }
            break;
        } else if at(p) == Some(':') {
            p += 1;
            if p >= c.len() {
                return Err(e);
            }
        } else if p < c.len() {
            return Err(e);
        }
        addr[piece] = value as u16;
        piece += 1;
    }
    if let Some(cp) = compress {
        let mut swaps = piece - cp;
        piece = 7;
        while piece != 0 && swaps > 0 {
            addr.swap(piece, cp + swaps - 1);
            piece -= 1;
            swaps -= 1;
        }
    } else if piece != 8 {
        return Err(e);
    }
    Ok(addr)
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Host::Domain(s) | Host::Opaque(s) => f.write_str(s),
            Host::Empty => Ok(()),
            Host::Ipv4(v) => write!(f, "{}.{}.{}.{}", v >> 24, (v >> 16) & 255, (v >> 8) & 255, v & 255),
            Host::Ipv6(a) => {
                // Comprime la sequenza di zeri più lunga (almeno due pezzi).
                let (mut best, mut best_len, mut i) = (None, 1, 0);
                while i < 8 {
                    if a[i] == 0 {
                        let start = i;
                        while i < 8 && a[i] == 0 {
                            i += 1;
                        }
                        if i - start > best_len {
                            best = Some(start);
                            best_len = i - start;
                        }
                    } else {
                        i += 1;
                    }
                }
                f.write_str("[")?;
                let mut ignore0 = false;
                for (i, piece) in a.iter().enumerate() {
                    if ignore0 && *piece == 0 {
                        continue;
                    }
                    ignore0 = false;
                    if best == Some(i) {
                        f.write_str(if i == 0 { "::" } else { ":" })?;
                        ignore0 = true;
                        continue;
                    }
                    write!(f, "{:x}", piece)?;
                    if i != 7 {
                        f.write_str(":")?;
                    }
                }
                f.write_str("]")
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Macchina a stati.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    SchemeStart,
    Scheme,
    NoScheme,
    SpecialRelativeOrAuthority,
    PathOrAuthority,
    Relative,
    RelativeSlash,
    SpecialAuthoritySlashes,
    SpecialAuthorityIgnoreSlashes,
    Authority,
    Host,
    Port,
    File,
    FileSlash,
    FileHost,
    PathStart,
    Path,
    OpaquePath,
    Query,
    Fragment,
}

fn is_drive(a: Option<char>, b: Option<char>) -> bool {
    matches!(a, Some(x) if x.is_ascii_alphabetic()) && matches!(b, Some(':' | '|'))
}

fn starts_with_drive(c: &[char]) -> bool {
    c.len() >= 2 && is_drive(Some(c[0]), Some(c[1])) && (c.len() == 2 || matches!(c[2], '/' | '\\' | '?' | '#'))
}

fn is_drive_text(s: &str) -> bool {
    matches!(s.as_bytes(), [a, b':' | b'|'] if a.is_ascii_alphabetic())
}

fn is_normalized_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn is_single_dot(s: &str) -> bool {
    s == "." || s.eq_ignore_ascii_case("%2e")
}

fn is_double_dot(s: &str) -> bool {
    matches!(s.to_ascii_lowercase().as_str(), ".." | ".%2e" | "%2e." | "%2e%2e")
}

impl Url {
    /// Analizza un URL assoluto.
    pub fn parse(input: &str) -> Result<Url, UrlError> {
        Self::parse_with_base(input, None)
    }

    /// Risolve `input` rispetto a questo URL (come `new URL(input, base)`).
    pub fn join(&self, input: &str) -> Result<Url, UrlError> {
        Self::parse_with_base(input, Some(self))
    }

    pub fn parse_with_base(input: &str, base: Option<&Url>) -> Result<Url, UrlError> {
        let trimmed = input.trim_matches(|c: char| (c as u32) <= 0x20);
        let mut c: Vec<char> = Vec::with_capacity(trimmed.len());
        c.extend(trimmed.chars().filter(|&x| !matches!(x, '\t' | '\n' | '\r')));
        let len = c.len() as isize;
        let at = |i: isize| if i >= 0 && i < len { Some(c[i as usize]) } else { None };
        let remaining = |i: isize| if i + 1 < len { &c[(i + 1) as usize..] } else { &c[0..0] };

        let mut url = Url {
            scheme: String::new(),
            username: String::new(),
            password: String::new(),
            host: None,
            port: None,
            path: Path::List(String::new()),
            query: None,
            fragment: None,
        };
        let mut state = St::SchemeStart;
        let mut buf = String::new();
        let mut at_seen = false;
        let mut in_brackets = false;
        let mut pw_seen = false;
        let mut p: isize = 0;

        loop {
            let ch = at(p);
            let special = is_special(&url.scheme);
            match state {
                St::SchemeStart => match ch {
                    Some(x) if x.is_ascii_alphabetic() => {
                        buf.push(x.to_ascii_lowercase());
                        state = St::Scheme;
                    }
                    _ => {
                        state = St::NoScheme;
                        p -= 1;
                    }
                },
                St::Scheme => match ch {
                    Some(x) if x.is_ascii_alphanumeric() || matches!(x, '+' | '-' | '.') => {
                        buf.push(x.to_ascii_lowercase());
                    }
                    Some(':') => {
                        url.scheme = core::mem::take(&mut buf);
                        if url.scheme == "file" {
                            state = St::File;
                        } else if is_special(&url.scheme) {
                            if base.map_or(false, |b| b.scheme == url.scheme) {
                                state = St::SpecialRelativeOrAuthority;
                            } else {
                                state = St::SpecialAuthoritySlashes;
                            }
                        } else if remaining(p).first() == Some(&'/') {
                            state = St::PathOrAuthority;
                            p += 1;
                        } else {
                            url.path = Path::Opaque(String::new());
                            state = St::OpaquePath;
                        }
                    }
                    _ => {
                        buf.clear();
                        state = St::NoScheme;
                        p = -1;
                    }
                },
                St::NoScheme => {
                    let b = base.ok_or(UrlError::MissingScheme)?;
                    let opaque = matches!(b.path, Path::Opaque(_));
                    if opaque && ch != Some('#') {
                        return Err(UrlError::MissingScheme);
                    } else if opaque {
                        url.scheme = b.scheme.clone();
                        url.path = b.path.clone();
                        url.query = b.query.clone();
                        url.fragment = Some(String::new());
                        state = St::Fragment;
                    } else if b.scheme != "file" {
                        state = St::Relative;
                        p -= 1;
                    } else {
                        state = St::File;
                        p -= 1;
                    }
                }
                St::SpecialRelativeOrAuthority => {
                    if ch == Some('/') && remaining(p).first() == Some(&'/') {
                        state = St::SpecialAuthorityIgnoreSlashes;
                        p += 1;
                    } else {
                        state = St::Relative;
                        p -= 1;
                    }
                }
                St::PathOrAuthority => {
                    if ch == Some('/') {
                        state = St::Authority;
                    } else {
                        state = St::Path;
                        p -= 1;
                    }
                }
                St::Relative => {
                    let b = base.ok_or(UrlError::MissingScheme)?;
                    url.scheme = b.scheme.clone();
                    let special = is_special(&url.scheme);
                    if ch == Some('/') || (special && ch == Some('\\')) {
                        state = St::RelativeSlash;
                    } else {
                        url.username = b.username.clone();
                        url.password = b.password.clone();
                        url.host = b.host.clone();
                        url.port = b.port;
                        url.path = b.path.clone();
                        url.query = b.query.clone();
                        match ch {
                            Some('?') => {
                                url.query = Some(String::new());
                                state = St::Query;
                            }
                            Some('#') => {
                                url.fragment = Some(String::new());
                                state = St::Fragment;
                            }
                            Some(_) => {
                                url.query = None;
                                url.shorten_path();
                                state = St::Path;
                                p -= 1;
                            }
                            None => {}
                        }
                    }
                }
                St::RelativeSlash => {
                    if special && matches!(ch, Some('/' | '\\')) {
                        state = St::SpecialAuthorityIgnoreSlashes;
                    } else if ch == Some('/') {
                        state = St::Authority;
                    } else {
                        let b = base.ok_or(UrlError::MissingScheme)?;
                        url.username = b.username.clone();
                        url.password = b.password.clone();
                        url.host = b.host.clone();
                        url.port = b.port;
                        state = St::Path;
                        p -= 1;
                    }
                }
                St::SpecialAuthoritySlashes => {
                    state = St::SpecialAuthorityIgnoreSlashes;
                    if ch == Some('/') && remaining(p).first() == Some(&'/') {
                        p += 1;
                    } else {
                        p -= 1;
                    }
                }
                St::SpecialAuthorityIgnoreSlashes => {
                    if !matches!(ch, Some('/' | '\\')) {
                        state = St::Authority;
                        p -= 1;
                    }
                }
                St::Authority => {
                    if ch == Some('@') {
                        if at_seen {
                            buf.insert_str(0, "%40");
                        }
                        at_seen = true;
                        for x in buf.chars() {
                            if x == ':' && !pw_seen {
                                pw_seen = true;
                                continue;
                            }
                            let target = if pw_seen { &mut url.password } else { &mut url.username };
                            encode_into(target, x, Set::Userinfo);
                        }
                        buf.clear();
                    } else if matches!(ch, None | Some('/' | '?' | '#')) || (special && ch == Some('\\')) {
                        if at_seen && buf.is_empty() {
                            return Err(UrlError::HostMissing);
                        }
                        p -= buf.chars().count() as isize + 1;
                        buf.clear();
                        state = St::Host;
                    } else {
                        buf.push(ch.unwrap());
                    }
                }
                St::Host => {
                    if ch == Some(':') && !in_brackets {
                        if buf.is_empty() {
                            return Err(UrlError::InvalidHost);
                        }
                        url.host = Some(parse_host(&buf, !special)?);
                        buf.clear();
                        state = St::Port;
                    } else if matches!(ch, None | Some('/' | '?' | '#')) || (special && ch == Some('\\')) {
                        p -= 1;
                        if special && buf.is_empty() {
                            return Err(UrlError::InvalidHost);
                        }
                        url.host = Some(if buf.is_empty() { Host::Empty } else { parse_host(&buf, !special)? });
                        buf.clear();
                        state = St::PathStart;
                    } else {
                        let x = ch.unwrap();
                        if x == '[' {
                            in_brackets = true;
                        }
                        if x == ']' {
                            in_brackets = false;
                        }
                        buf.push(x);
                    }
                }
                St::Port => match ch {
                    Some(x) if x.is_ascii_digit() => buf.push(x),
                    x if matches!(x, None | Some('/' | '?' | '#')) || (special && x == Some('\\')) => {
                        if !buf.is_empty() {
                            let port: u32 = buf
                                .bytes()
                                .try_fold(0u32, |a, d| a.checked_mul(10)?.checked_add((d - b'0') as u32))
                                .ok_or(UrlError::InvalidPort)?;
                            if port > 65535 {
                                return Err(UrlError::InvalidPort);
                            }
                            let port = port as u16;
                            url.port = if default_port(&url.scheme) == Some(port) { None } else { Some(port) };
                            buf.clear();
                        }
                        state = St::PathStart;
                        p -= 1;
                    }
                    _ => return Err(UrlError::InvalidPort),
                },
                St::File => {
                    url.scheme = String::from("file");
                    url.host = Some(Host::Empty);
                    if matches!(ch, Some('/' | '\\')) {
                        state = St::FileSlash;
                    } else if let Some(b) = base.filter(|b| b.scheme == "file") {
                        url.host = b.host.clone();
                        url.path = b.path.clone();
                        url.query = b.query.clone();
                        match ch {
                            Some('?') => {
                                url.query = Some(String::new());
                                state = St::Query;
                            }
                            Some('#') => {
                                url.fragment = Some(String::new());
                                state = St::Fragment;
                            }
                            Some(_) => {
                                url.query = None;
                                if !starts_with_drive(&c[p as usize..]) {
                                    url.shorten_path();
                                } else {
                                    url.path = Path::List(String::new());
                                }
                                state = St::Path;
                                p -= 1;
                            }
                            None => {}
                        }
                    } else {
                        state = St::Path;
                        p -= 1;
                    }
                }
                St::FileSlash => {
                    if matches!(ch, Some('/' | '\\')) {
                        state = St::FileHost;
                    } else {
                        if let Some(b) = base.filter(|b| b.scheme == "file") {
                            url.host = b.host.clone();
                            let rest = if p >= 0 && p <= len { &c[p as usize..] } else { &c[0..0] };
                            if !starts_with_drive(rest) {
                                if let Path::List(bp) = &b.path {
                                    if let Some(first) = bp.split('/').nth(1).filter(|s| is_normalized_drive(s)) {
                                        url.push_segment(first);
                                    }
                                }
                            }
                        }
                        state = St::Path;
                        p -= 1;
                    }
                }
                St::FileHost => {
                    if matches!(ch, None | Some('/' | '\\' | '?' | '#')) {
                        p -= 1;
                        if is_drive_text(&buf) {
                            state = St::Path;
                        } else if buf.is_empty() {
                            url.host = Some(Host::Empty);
                            state = St::PathStart;
                        } else {
                            let mut h = parse_host(&buf, !special)?;
                            if h == Host::Domain(String::from("localhost")) {
                                h = Host::Empty;
                            }
                            url.host = Some(h);
                            buf.clear();
                            state = St::PathStart;
                        }
                    } else {
                        buf.push(ch.unwrap());
                    }
                }
                St::PathStart => {
                    if special {
                        state = St::Path;
                        if !matches!(ch, Some('/' | '\\')) {
                            p -= 1;
                        }
                    } else if ch == Some('?') {
                        url.query = Some(String::new());
                        state = St::Query;
                    } else if ch == Some('#') {
                        url.fragment = Some(String::new());
                        state = St::Fragment;
                    } else if ch.is_some() {
                        state = St::Path;
                        if ch != Some('/') {
                            p -= 1;
                        }
                    }
                }
                St::Path => {
                    let slashish = ch == Some('/') || (special && ch == Some('\\'));
                    if ch.is_none() || slashish || matches!(ch, Some('?' | '#')) {
                        if is_double_dot(&buf) {
                            url.shorten_path();
                            if !slashish {
                                url.push_segment("");
                            }
                        } else if is_single_dot(&buf) && !slashish {
                            url.push_segment("");
                        } else if !is_single_dot(&buf) {
                            if url.scheme == "file" && url.path_list().is_empty() && is_drive_text(&buf) {
                                buf.replace_range(1.., ":");
                            }
                            url.push_segment(&buf);
                        }
                        buf.clear();
                        if ch == Some('?') {
                            url.query = Some(String::new());
                            state = St::Query;
                        } else if ch == Some('#') {
                            url.fragment = Some(String::new());
                            state = St::Fragment;
                        }
                    } else {
                        encode_into(&mut buf, ch.unwrap(), Set::Path);
                    }
                }
                St::OpaquePath => match ch {
                    Some('?') => {
                        url.query = Some(String::new());
                        state = St::Query;
                    }
                    Some('#') => {
                        url.fragment = Some(String::new());
                        state = St::Fragment;
                    }
                    Some(x) => {
                        if let Path::Opaque(s) = &mut url.path {
                            encode_into(s, x, Set::C0);
                        }
                    }
                    None => {}
                },
                St::Query => {
                    if ch == Some('#') || ch.is_none() {
                        let set = if special { Set::SpecialQuery } else { Set::Query };
                        let q = url.query.get_or_insert_with(String::new);
                        for x in buf.chars() {
                            encode_into(q, x, set);
                        }
                        buf.clear();
                        if ch == Some('#') {
                            url.fragment = Some(String::new());
                            state = St::Fragment;
                        }
                    } else {
                        buf.push(ch.unwrap());
                    }
                }
                St::Fragment => {
                    if let Some(x) = ch {
                        encode_into(url.fragment.get_or_insert_with(String::new), x, Set::Fragment);
                    }
                }
            }
            if p >= len {
                break;
            }
            p += 1;
        }
        Ok(url)
    }

    fn path_list(&mut self) -> &mut String {
        if let Path::Opaque(_) = self.path {
            self.path = Path::List(String::new());
        }
        match &mut self.path {
            Path::List(v) => v,
            Path::Opaque(_) => unreachable!(),
        }
    }

    fn push_segment(&mut self, s: &str) {
        let v = self.path_list();
        v.push('/');
        v.push_str(s);
    }

    fn shorten_path(&mut self) {
        let file = self.scheme == "file";
        let v = self.path_list();
        if !(file && v.len() == 3 && is_normalized_drive(&v[1..])) {
            v.truncate(v.rfind('/').unwrap_or(0));
        }
    }

    pub fn scheme(&self) -> &str {
        &self.scheme
    }
    pub fn username(&self) -> &str {
        &self.username
    }
    pub fn password(&self) -> &str {
        &self.password
    }
    pub fn host(&self) -> Option<&Host> {
        self.host.as_ref()
    }
    /// Host serializzato (senza porta). Stringa vuota se assente.
    pub fn host_str(&self) -> String {
        self.host.as_ref().map(|h| h.to_string()).unwrap_or_default()
    }
    /// Porta esplicita (mai uguale alla porta di default dello schema).
    pub fn port(&self) -> Option<u16> {
        self.port
    }
    pub fn port_or_default(&self) -> Option<u16> {
        self.port.or_else(|| default_port(&self.scheme))
    }
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }
    pub fn fragment(&self) -> Option<&str> {
        self.fragment.as_deref()
    }
    pub fn is_special(&self) -> bool {
        is_special(&self.scheme)
    }
    pub fn has_opaque_path(&self) -> bool {
        matches!(self.path, Path::Opaque(_))
    }

    /// Percorso serializzato (`/a/b` oppure il percorso opaco).
    pub fn path(&self) -> String {
        let (Path::Opaque(s) | Path::List(s)) = &self.path;
        s.clone()
    }

    /// Byte di testo che tiene, più o meno.
    pub fn size(&self) -> usize {
        let (Path::Opaque(p) | Path::List(p)) = &self.path;
        let host = match &self.host { Some(Host::Domain(h) | Host::Opaque(h)) => h.len(), _ => 40 };
        let part = |s: &Option<String>| s.as_ref().map_or(0, String::len);
        p.len() + host + part(&self.query) + part(&self.fragment) + self.username.len() + self.password.len()
    }

    /// Questo indirizzo come base di quelli relativi; di uno lunghissimo resta solo il sito.
    pub fn into_base(mut self) -> Option<Url> {
        if self.size() > LONG {
            self.fragment = None;
        }
        if self.size() > LONG {
            (self.username, self.password, self.query) = Default::default();
            self.path = if self.has_opaque_path() { Path::Opaque(String::new()) } else { Path::List("/".into()) };
        }
        (self.size() <= LONG).then_some(self)
    }

    /// Destinazione della richiesta HTTP: percorso e query, senza frammento.
    pub fn request_target(&self) -> String {
        let mut s = self.path();
        if s.is_empty() {
            s.push('/');
        }
        if let Some(q) = &self.query {
            s.push('?');
            s.push_str(q);
        }
        s
    }

    /// Valore dell'intestazione `Host` (host e porta non di default).
    pub fn authority(&self) -> String {
        let mut s = self.host_str();
        if let Some(p) = self.port {
            s.push(':');
            s.push_str(&p.to_string());
        }
        s
    }

    /// Origine serializzata (`https://a.b:8443`), `"null"` per origini opache.
    pub fn origin(&self) -> String {
        match self.scheme.as_str() {
            "http" | "https" | "ws" | "wss" | "ftp" => alloc::format!("{}://{}", self.scheme, self.authority()),
            _ => String::from("null"),
        }
    }

    /// Query già codificata (invio dei moduli GET); il frammento cade.
    pub fn set_query(&mut self, q: Option<&str>) {
        self.query = q.map(String::from);
        self.fragment = None;
    }

    pub fn set_fragment(&mut self, f: Option<&str>) {
        self.fragment = f.map(|s| {
            let mut o = String::new();
            for c in s.chars() {
                encode_into(&mut o, c, Set::Fragment);
            }
            o
        });
    }

    /// Serializzazione completa (`href`).
    pub fn as_string(&self) -> String {
        self.to_string()
    }

    /// Un pezzo, con il nome che ha in JavaScript (`location.host`, `URL.search`…).
    pub fn part(&self, name: &str) -> String {
        let after = |c: char, s: &Option<String>| s.as_deref().filter(|s| !s.is_empty()).map_or_else(String::new, |s| alloc::format!("{c}{s}"));
        match name {
            "origin" => self.origin(),
            "protocol" => alloc::format!("{}:", self.scheme),
            "username" => self.username.clone(),
            "password" => self.password.clone(),
            "host" => self.authority(),
            "hostname" => self.host_str(),
            "port" => self.port.map_or_else(String::new, |p| p.to_string()),
            "pathname" => self.path(),
            "search" => after('?', &self.query),
            "hash" => after('#', &self.fragment),
            _ => self.as_string(),
        }
    }

    /// Cambia un pezzo (§6.1). Un valore sbagliato non cambia niente.
    pub fn set_part(&mut self, name: &str, v: &str) {
        let v: String = v.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
        let v = v.as_str();
        let (special, file, empty) = (self.is_special(), self.scheme == "file", matches!(self.host, None | Some(Host::Empty)));
        let named = !self.username.is_empty() || !self.password.is_empty() || self.port.is_some();
        let code = |v: &str, set: Set| {
            let mut o = String::new();
            v.chars().for_each(|c| encode_into(&mut o, c, set));
            o
        };
        match name {
            "protocol" => {
                let s = v.split(':').next().unwrap_or("").to_ascii_lowercase();
                let ok = s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
                if ok && is_special(&s) == special && !(s == "file" && named) && !(file && empty) {
                    self.scheme = s;
                    self.port = self.port.filter(|p| default_port(&self.scheme) != Some(*p));
                }
            }
            "username" if !empty && !file => self.username = code(v, Set::Userinfo),
            "password" if !empty && !file => self.password = code(v, Set::Userinfo),
            "host" | "hostname" if !self.has_opaque_path() => {
                let v = v.split(|c| matches!(c, '/' | '?' | '#') || (special && c == '\\')).next().unwrap_or("");
                let from = v.find(']').unwrap_or(0);
                let cut = v[from..].find(':').map(|i| i + from);
                let h = &v[..cut.unwrap_or(v.len())];
                if (cut.is_some() && (name == "hostname" || h.is_empty())) || (h.is_empty() && ((special && !file) || named)) {
                    return;
                }
                let Ok(h) = (if h.is_empty() { Ok(Host::Empty) } else { parse_host(h, !special) }) else { return };
                self.host = Some(if file && h == Host::Domain("localhost".into()) { Host::Empty } else { h });
                if let Some(p) = cut.map(|i| &v[i + 1..]).filter(|p| !p.is_empty()) {
                    self.set_part("port", p);
                }
            }
            "port" if !empty && !file => {
                let digits = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
                if v.is_empty() {
                    self.port = None;
                } else if let Ok(p) = v[..digits].parse() {
                    self.port = Some(p).filter(|p| default_port(&self.scheme) != Some(*p));
                }
            }
            "pathname" if !self.has_opaque_path() => {
                if v.is_empty() && !special && self.host.is_some() {
                    self.path = Path::List(String::new());
                    return;
                }
                // lo rilegge la macchina a stati, dopo un host qualunque
                let sep = if v.starts_with('/') || (special && v.starts_with('\\')) { "" } else { "/" };
                let v = v.replace('?', "%3F").replace('#', "%23");
                if let Ok(u) = Url::parse(&alloc::format!("{}://{}{sep}{v}", self.scheme, if file { "" } else { "h" })) {
                    self.path = u.path;
                }
            }
            "search" => self.query = (!v.is_empty()).then(|| code(v.strip_prefix('?').unwrap_or(v), if special { Set::SpecialQuery } else { Set::Query })),
            "hash" => self.fragment = (!v.is_empty()).then(|| code(v.strip_prefix('#').unwrap_or(v), Set::Fragment)),
            _ => {}
        }
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.scheme)?;
        if let Some(h) = &self.host {
            f.write_str("//")?;
            if !self.username.is_empty() || !self.password.is_empty() {
                f.write_str(&self.username)?;
                if !self.password.is_empty() {
                    write!(f, ":{}", self.password)?;
                }
                f.write_str("@")?;
            }
            write!(f, "{}", h)?;
            if let Some(p) = self.port {
                write!(f, ":{}", p)?;
            }
        }
        let (Path::Opaque(p) | Path::List(p)) = &self.path;
        if self.host.is_none() && !self.has_opaque_path() && p.starts_with("//") {
            f.write_str("/.")?;
        }
        f.write_str(p)?;
        if let Some(q) = &self.query {
            write!(f, "?{}", q)?;
        }
        if let Some(fr) = &self.fragment {
            write!(f, "#{}", fr)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn href(input: &str, base: Option<&str>) -> Result<String, UrlError> {
        let b = base.map(|b| Url::parse(b).expect("base valida"));
        Url::parse_with_base(input, b.as_ref()).map(|u| u.to_string())
    }

    fn ok(input: &str, base: Option<&str>, want: &str) {
        assert_eq!(href(input, base).as_deref(), Ok(want), "input {input:?} base {base:?}");
    }

    fn fail(input: &str, base: Option<&str>) {
        assert!(href(input, base).is_err(), "doveva fallire: {input:?} -> {:?}", href(input, base));
    }

    // Casi ispirati a WPT url/resources/urltestdata.json (scritti a mano).
    #[test]
    fn absolute_basics() {
        ok("http://example.com", None, "http://example.com/");
        ok("HTTP://EXAMPLE.COM/A?B#C", None, "http://example.com/A?B#C");
        ok("  http://example.com/ \n", None, "http://example.com/");
        ok("ht\ttp://exa\nmple.com/", None, "http://example.com/");
        ok("https://example.com:443/", None, "https://example.com/");
        ok("http://example.com:8080/x", None, "http://example.com:8080/x");
        ok("http://example.com:/", None, "http://example.com/");
        ok("http://user:pass@host/", None, "http://user:pass@host/");
        ok("http://user:@host/", None, "http://user@host/");
        ok("http://:pass@host/", None, "http://:pass@host/");
        ok("http://a@b@c/", None, "http://a%40b@c/");
        ok("http:\\\\example.com\\a\\b", None, "http://example.com/a/b");
        ok("http:example.com/", None, "http://example.com/");
    }

    #[test]
    fn relative_resolution_rfc3986_examples() {
        let base = Some("http://a/b/c/d;p?q");
        for (rel, want) in [
            ("g", "http://a/b/c/g"),
            ("./g", "http://a/b/c/g"),
            ("g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g/"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("#s", "http://a/b/c/d;p?q#s"),
            ("g#s", "http://a/b/c/g#s"),
            (";x", "http://a/b/c/;x"),
            ("", "http://a/b/c/d;p?q"),
            (".", "http://a/b/c/"),
            ("./", "http://a/b/c/"),
            ("..", "http://a/b/"),
            ("../", "http://a/b/"),
            ("../g", "http://a/b/g"),
            ("../..", "http://a/"),
            ("../../g", "http://a/g"),
            ("../../../g", "http://a/g"),
            ("/./g", "http://a/g"),
            ("/../g", "http://a/g"),
            ("g.", "http://a/b/c/g."),
            ("..g", "http://a/b/c/..g"),
            ("./g/.", "http://a/b/c/g/"),
            ("g/./h", "http://a/b/c/g/h"),
            ("g/../h", "http://a/b/c/h"),
            ("http:g", "http://a/b/c/g"),
        ] {
            ok(rel, base, want);
        }
    }

    #[test]
    fn percent_encoded_dots_and_encoding_sets() {
        ok("http://h/a/%2e/b/%2E%2e/c", None, "http://h/a/c");
        ok("http://h/a b/c\"d<e>", None, "http://h/a%20b/c%22d%3Ce%3E");
        ok("http://h/p?q r'\"#f g`", None, "http://h/p?q%20r%27%22#f%20g%60");
        ok("sc://h/p?q'", None, "sc://h/p?q'");
        ok("http://h/€", None, "http://h/%E2%82%AC");
        ok("http://h/{x}^", None, "http://h/%7Bx%7D%5E");
    }

    #[test]
    fn hosts() {
        ok("http://EXAMPLE.com.", None, "http://example.com./");
        ok("http://192.168.0.1/", None, "http://192.168.0.1/");
        ok("http://0x7f.1/", None, "http://127.0.0.1/");
        ok("http://0300.0250.0.1/", None, "http://192.168.0.1/");
        ok("http://4294967295/", None, "http://255.255.255.255/");
        fail("http://4294967296/", None);
        fail("http://1.2.3.4.5/", None);
        fail("http://256.0.0.1/", None);
        ok("http://1.2.3.4.5.com/", None, "http://1.2.3.4.5.com/");
        ok("http://[::1]/", None, "http://[::1]/");
        ok("http://[0:0:0:0:0:0:0:1]:80/", None, "http://[::1]/");
        ok("http://[2001:db8:0:0:1:0:0:1]/", None, "http://[2001:db8::1:0:0:1]/");
        ok("http://[::ffff:192.168.0.1]/", None, "http://[::ffff:c0a8:1]/");
        ok("http://[1:0::]/", None, "http://[1::]/");
        fail("http://[::1/", None);
        fail("http://[1:2:3:4:5:6:7:8:9]/", None);
        fail("http://[:1]/", None);
        fail("http://a b/", None);
        fail("http://a<b/", None);
        fail("http://%41%zz/", None);
        ok("http://%41.com/", None, "http://a.com/");
        fail("http:///", None);
        fail("http://user@/", None);
        fail("http://h:99999/", None);
        fail("http://h:8a/", None);
        ok("sc://Ñ/", None, "sc://%C3%91/");
        ok("sc://h:1/", None, "sc://h:1/");
    }

    #[test]
    fn idna_punycode() {
        // RFC 3492 / esempi noti.
        ok("http://münchen.de/", None, "http://xn--mnchen-3ya.de/");
        ok("http://BÜCHER.example/", None, "http://xn--bcher-kva.example/");
        ok("http://例え.テスト/", None, "http://xn--r8jz45g.xn--zckzah/");
        let mut s = String::new();
        punycode_encode("bücher", &mut s).unwrap();
        assert_eq!(s, "bcher-kva");
    }

    #[test]
    fn opaque_and_non_special() {
        ok("mailto:Joe@Example.COM", None, "mailto:Joe@Example.COM");
        ok("data:text/html,<p>ciao", None, "data:text/html,<p>ciao");
        ok("javascript:alert(1)", None, "javascript:alert(1)");
        ok("sc:a b", None, "sc:a b");
        ok("sc:/a/../b", None, "sc:/b");
        ok("sc:/.//p", None, "sc:/.//p");
        ok("#x", Some("mailto:a@b"), "mailto:a@b#x");
        fail("x", Some("mailto:a@b"));
        fail("noscheme", None);
        ok("web+demo:/.//not-a-host/", None, "web+demo:/.//not-a-host/");
    }

    #[test]
    fn file_urls() {
        ok("file:///C:/a/b", None, "file:///C:/a/b");
        ok("file:c:\\foo\\bar", None, "file:///c:/foo/bar");
        ok("file://localhost/x", None, "file:///x");
        ok("file:///C|/x", None, "file:///C:/x");
        ok("/x", Some("file:///C:/a/b"), "file:///C:/x");
        ok("..", Some("file:///C:/"), "file:///C:/");
        ok("file://host/share", None, "file://host/share");
        ok("x", Some("file:///a/b"), "file:///a/x");
    }

    #[test]
    fn accessors() {
        let u = Url::parse("https://user:pw@Example.com:8443/a/b?x=1#frag").unwrap();
        assert_eq!(u.scheme(), "https");
        assert_eq!(u.host_str(), "example.com");
        assert_eq!(u.port(), Some(8443));
        assert_eq!(u.request_target(), "/a/b?x=1");
        assert_eq!(u.authority(), "example.com:8443");
        assert_eq!(u.origin(), "https://example.com:8443");
        let v = Url::parse("http://h").unwrap();
        assert_eq!(v.port_or_default(), Some(80));
        assert_eq!(v.request_target(), "/");
        assert_eq!(Url::parse("data:x").unwrap().origin(), "null");
    }

    #[test]
    fn form_encoding() {
        let mut s = String::new();
        form_urlencode(&mut s, "a b&c=d/é*");
        assert_eq!(s, "a+b%26c%3Dd%2F%C3%A9*");
        assert_eq!(percent_decode("a%20b%zz%4"), b"a b%zz%4".to_vec());
        assert_eq!(data("data:image/svg+xml;charset=utf8,%3Csvg/>"), Some(("image/svg+xml;charset=utf8", b"<svg/>".to_vec())));
        assert_eq!(data("data:image/png;base64,iVBO Rw0="), Some(("image/png", b"\x89PNG\r".to_vec())));
    }
}
