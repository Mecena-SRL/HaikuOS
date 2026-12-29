//! Controlli: forza, riuso, fuga (k-anonimità: esce solo l'inizio dell'impronta), sito giusto e sito falso.
use crate::vault::{Field, Item, Kind};
use alloc::string::String;
use alloc::vec::Vec;
use sha1::{Digest, Sha1};

/// Forza 0 (pessima) .. 4 (ottima), stimata in bit con un taglio per ripetizioni e parole note.
pub fn strength(pw: &str) -> u8 {
    let low = pw.to_ascii_lowercase();
    if pw.len() < 8 || common(&low) {
        return 0;
    }
    let mut pool = 0;
    for (t, n) in [(u8::is_ascii_lowercase as fn(&u8) -> bool, 26), (u8::is_ascii_uppercase, 26), (u8::is_ascii_digit, 10)] {
        if pw.bytes().any(|b| t(&b)) {
            pool += n;
        }
    }
    if pw.bytes().any(|b| !b.is_ascii_alphanumeric()) {
        pool += 32;
    }
    let mut uniq: Vec<u8> = pw.bytes().collect();
    uniq.sort_unstable();
    uniq.dedup();
    let len = pw.len().min(uniq.len() * 2) as u32; // «aaaaaaaa» non vale 8 caratteri
    let bits = len * (32 - (pool as u32).leading_zeros());
    match bits {
        0..=39 => 1,
        40..=59 => 2,
        60..=79 => 3,
        _ => 4,
    }
}

/// Gruppi di voci (indici) che usano la stessa password.
pub fn reused(items: &[Item]) -> Vec<Vec<usize>> {
    let mut v: Vec<(&[u8], usize)> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind == Kind::Login)
        .filter_map(|(n, i)| i.get(Field::Secret).filter(|s| !s.is_empty()).map(|s| (s, n)))
        .collect();
    v.sort();
    let mut out: Vec<Vec<usize>> = Vec::new();
    for w in v.chunk_by(|a, b| a.0 == b.0) {
        if w.len() > 1 {
            out.push(w.iter().map(|x| x.1).collect());
        }
    }
    out
}

/// Le password più usate e più trapelate (classifiche HIBP e NordPass, più qualche classica italiana):
/// l'elenco che vive sul dispositivo, il controllo predefinito. Il controllo in rete (k-anonimità,
/// `leak_query`) è a parte e spento finché l'utente non lo accende.
const COMMON: &[&str] = &[
    "123456", "password", "123456789", "12345678", "12345", "qwerty", "1234567", "111111", "1234567890", "123123",
    "abc123", "1234", "password1", "iloveyou", "1q2w3e4r", "000000", "qwerty123", "zaq12wsx", "dragon", "sunshine",
    "princess", "letmein", "654321", "monkey", "1qaz2wsx", "123321", "qwertyuiop", "superman", "asdfghjkl", "admin",
    "welcome", "football", "baseball", "master", "shadow", "michael", "666666", "121212", "987654321", "112233",
    "7777777", "passw0rd", "trustno1", "hello", "freedom", "whatever", "qazwsx", "starwars", "123qwe", "1q2w3e",
    "aa123456", "password123", "123456a", "a123456", "asdasd", "google", "ciao", "ciao123", "amore", "tesoro",
    "juventus", "napoli", "milan", "inter", "roma", "lazio", "forzanapoli", "forzajuve", "forzainter", "forzamilan",
];

pub fn common(pw: &str) -> bool {
    COMMON.iter().any(|c| c.eq_ignore_ascii_case(pw))
}

/// Impronta SHA-1 in esadecimale divisa in (5 caratteri da chiedere, 35 da cercare nella risposta).
pub fn leak_query(pw: &str) -> (String, String) {
    let mut h = String::with_capacity(40);
    for b in Sha1::digest(pw.as_bytes()) {
        for n in [b >> 4, b & 15] {
            h.push(b"0123456789ABCDEF"[n as usize] as char);
        }
    }
    let t = h.split_off(5);
    (h, t)
}

/// Quante volte è trapelata, dalla risposta `SUFFISSO:conteggio` per riga (formato «range» di HIBP).
pub fn leak_count(suffix: &str, reply: &str) -> u64 {
    reply
        .lines()
        .filter_map(|l| l.trim().split_once(':'))
        .find(|(s, _)| s.eq_ignore_ascii_case(suffix))
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(0)
}

/// Il riempimento automatico vale solo per lo stesso sito o un suo sottodominio.
pub fn same_site(saved: &str, page: &str) -> bool {
    let (s, p) = (saved.trim_end_matches('.'), page.trim_end_matches('.'));
    // «www.poste.it» salvato vale anche per «poste.it» e i suoi sottodomini.
    let s = s.strip_prefix("www.").filter(|r| r.contains('.')).unwrap_or(s);
    s.eq_ignore_ascii_case(p)
        || (p.len() > s.len() && p.as_bytes()[p.len() - s.len() - 1] == b'.' && p[p.len() - s.len()..].eq_ignore_ascii_case(s))
}

/// Sito che *somiglia* a uno salvato senza esserlo (paypa1.com, poste-italiane.co, xn--…): avviso.
pub fn lookalike(saved: &str, page: &str) -> bool {
    if same_site(saved, page) {
        return false;
    }
    let base = |h: &str| -> String {
        let mut it = h.rsplit('.');
        let tld = it.next().unwrap_or(h);
        let mut n = it.next().unwrap_or(h);
        // «bbc.co.uk»: il nome è «bbc», non «co».
        if tld.len() == 2 && ["co", "com", "org", "net", "gov", "ac"].contains(&n) {
            n = it.next().unwrap_or(n);
        }
        n.to_ascii_lowercase()
    };
    let (a, b) = (base(saved), base(page));
    let fold = |s: &str| -> String {
        s.chars().filter(|c| *c != '-').map(|c| match c { '0' => 'o', '1' | 'l' => 'i', '5' => 's', '3' => 'e', _ => c }).collect()
    };
    page.split('.').any(|l| l.starts_with("xn--")) && !saved.contains("xn--")
        || a == b
        || fold(&a) == fold(&b)
        || edit1(&a, &b)
}

/// Distanza di modifica al più 1 (una lettera tolta, aggiunta o cambiata).
fn edit1(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (s, l) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if l.len() - s.len() > 1 || s.len() < 4 {
        return false;
    }
    let p = s.iter().zip(l).take_while(|(x, y)| x == y).count();
    if s.len() == l.len() { s[p + 1..] == l[p + 1..] } else { s[p..] == l[p + 1..] }
}
