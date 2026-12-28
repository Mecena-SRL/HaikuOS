//! Nomi HFS+: UTF-16 scomposto, `:` scritto `/`, e l'ordine senza maiuscole di TN1150.
//! Dell'ordine si conosce con certezza solo una parte dei caratteri: fuori di lì [`cmp`] risponde
//! `None` e chi scrive si ferma, invece di mettere una voce nel posto sbagliato.

use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

const ACCENTS: [(char, &str, &str); 8] = [
    ('\u{300}', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
    ('\u{301}', "aeiouycnszAEIOUYCNSZ", "áéíóúýćńśźÁÉÍÓÚÝĆŃŚŹ"),
    ('\u{302}', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
    ('\u{303}', "anoANO", "ãñõÃÑÕ"),
    ('\u{308}', "aeiouyAEIOU", "äëïöüÿÄËÏÖÜ"),
    ('\u{30A}', "aA", "åÅ"),
    ('\u{30C}', "cszerCSZER", "čšžěřČŠŽĚŘ"),
    ('\u{327}', "cC", "çÇ"),
];

/// Il nome come va sul disco, senza giudicarlo (serve a cercare).
pub fn units(s: &str) -> Vec<u16> {
    let mut o = Vec::new();
    for c in s.chars() {
        let c = if c == ':' { '/' } else { c };
        match ACCENTS.iter().find_map(|a| Some((a.0, a.1.chars().nth(a.2.chars().position(|x| x == c)?)?))) {
            Some((mark, base)) => o.extend([base as u16, mark as u16]),
            None => o.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
    }
    o
}

/// Il nome per chi legge: accenti riuniti, `/` mostrato `:`.
pub fn text(u: &[u16]) -> String {
    let mut o = String::with_capacity(u.len());
    for c in char::decode_utf16(u.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}')) {
        let c = if c == '/' { ':' } else { c };
        let whole = ACCENTS.iter().find(|a| a.0 == c).and_then(|a| {
            let last = o.chars().last()?;
            a.2.chars().nth(a.1.chars().position(|x| x == last)?)
        });
        if whole.is_some() {
            o.pop();
        }
        o.push(whole.unwrap_or(c));
    }
    o
}

/// Il carattere senza maiuscole, se lo si sa di sicuro.
fn fold(c: u16) -> Option<u16> {
    Some(match c {
        0 => 0xFFFF,
        0x41..=0x5A => c + 32,
        0xC6 | 0xD0 | 0xD8 | 0xDE => c + 32,
        1..=0xFF | 0x300..=0x36F | 0x2010..=0x2027 | 0x20AC | 0x4E00..=0x9FFF => c,
        _ => return None,
    })
}

/// Un nome che si può scrivere: lunghezza giusta e solo caratteri di cui si conosce l'ordine.
pub fn writable(s: &str) -> Option<Vec<u16>> {
    let u = units(s);
    (!u.is_empty() && u.len() <= 255 && u.iter().all(|&c| c != 0 && fold(c).is_some())).then_some(u)
}

/// Uguali per il volume?
pub fn same(a: &[u16], b: &[u16], sensitive: bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| x == y || !sensitive && fold(x).is_some() && fold(x) == fold(y))
}

pub fn cmp(a: &[u16], b: &[u16], sensitive: bool) -> Option<Ordering> {
    if sensitive {
        return Some(a.cmp(b));
    }
    // Caratteri che l'ordine di Apple salta del tutto.
    let skipped = |c: u16| matches!(c, 0x200C..=0x200F | 0x202A..=0x202E | 0x206A..=0x206F | 0xFEFF);
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (None, Some(&y)) => return (!skipped(y)).then_some(Ordering::Less),
            (Some(&x), None) => return (!skipped(x)).then_some(Ordering::Greater),
            (Some(&x), Some(&y)) if x != y => {
                if skipped(x) || skipped(y) {
                    return None;
                }
                let o = match (fold(x), fold(y)) {
                    (Some(p), Some(q)) => p.cmp(&q),
                    // Uno ignoto sta sopra 0xFF, e ci resta anche senza maiuscole.
                    (Some(p), None) if p < 0x100 => Ordering::Less,
                    (None, Some(q)) if q < 0x100 => Ordering::Greater,
                    _ => return None,
                };
                if o != Ordering::Equal {
                    return Some(o);
                }
            }
            _ => {}
        }
    }
    Some(Ordering::Equal)
}
