//! HTTP/1.1 per DAV: la richiesta in byte e la risposta letta a pezzi (Content-Length, chunked o fino
//! alla chiusura).
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Oltre, la risposta non si legge: l'app ha poca memoria.
pub const MASSIMO: usize = 4 << 20;

#[derive(Debug, Default)]
pub struct Risposta {
    pub stato: u16,
    pub etag: String,
    pub dove: String,
    pub corpo: Vec<u8>,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64(d: &[u8]) -> String {
    let mut o = String::new();
    for c in d.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            o.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    o
}

pub fn unb64(s: &str) -> Vec<u8> {
    let (mut o, mut n, mut bit) = (Vec::new(), 0u32, 0);
    for v in s.bytes().filter_map(|c| B64.iter().position(|&x| x == c)) {
        (n, bit) = (n << 6 | v as u32, bit + 6);
        if bit >= 8 {
            bit -= 8;
            o.push((n >> bit) as u8);
        }
    }
    o
}

fn trova(b: &[u8], x: &[u8]) -> Option<usize> {
    b.windows(x.len()).position(|w| w == x)
}

/// Il corpo a pezzi (chunked), se è arrivato tutto.
fn pezzi(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut o = Vec::new();
    loop {
        let f = trova(b, b"\r\n")?;
        let n = core::str::from_utf8(&b[..f]).ok()?.split(';').next()?.trim();
        let n = usize::from_str_radix(n, 16).ok().filter(|&n| n <= MASSIMO)?;
        if n == 0 {
            return Some(o);
        }
        o.extend_from_slice(b.get(f + 2..f + 2 + n)?);
        b = b.get(f + 4 + n..)?;
    }
}

/// La risposta se è completa; `chiusa`: il server non manderà altro.
pub fn leggi(b: &[u8], chiusa: bool) -> Option<Risposta> {
    let f = trova(b, b"\r\n\r\n")?;
    let testa = String::from_utf8_lossy(&b[..f]);
    let mut righe = testa.split("\r\n");
    let stato: u16 = righe.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let corpo = &b[f + 4..];
    let (mut lungo, mut a_pezzi) = (None, false);
    let mut r = Risposta { stato, ..Risposta::default() };
    for (k, v) in righe.filter_map(|l| l.split_once(':')) {
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "content-length" => lungo = v.parse::<usize>().ok(),
            "transfer-encoding" => a_pezzi = v.to_ascii_lowercase().contains("chunked"),
            "etag" => r.etag = v.into(),
            "location" => r.dove = v.into(),
            _ => {}
        }
    }
    // 100 Continue: la risposta vera viene dopo.
    if stato < 200 {
        return leggi(corpo, chiusa);
    }
    r.corpo = match (stato, a_pezzi, lungo) {
        (204 | 304, ..) => Vec::new(),
        (_, true, _) => pezzi(corpo)?,
        (_, _, Some(n)) => corpo.get(..n)?.into(),
        _ if chiusa => corpo.into(),
        _ => return None,
    };
    Some(r)
}

pub fn richiesta(metodo: &str, host: &str, percorso: &str, utente: &str, segreto: &str, altre: &[(&str, &str)], corpo: &str) -> Vec<u8> {
    let chi = b64(format!("{utente}:{segreto}").as_bytes());
    // Un a capo in un'intestazione ne farebbe un'altra.
    let pulito = |s: &str| s.replace(['\r', '\n'], "");
    let mut o = format!("{metodo} {} HTTP/1.1\r\nHost: {}\r\nAuthorization: Basic {chi}\r\nUser-Agent: HaikuOS\r\nConnection: close\r\nContent-Length: {}\r\n", pulito(percorso).replace(' ', "%20"), pulito(host), corpo.len());
    for (k, v) in altre.iter().filter(|a| !a.1.is_empty()) {
        o.push_str(&format!("{k}: {}\r\n", pulito(v)));
    }
    o.push_str("\r\n");
    o.push_str(corpo);
    o.into_bytes()
}
