//! Generatore. Predefinita «forte»: tre gruppi da sei, `abcdef-ghijk2-lmnopQ` (come Apple, ~71 bit,
//! facile da dettare); poi caratteri liberi e PIN. Estrazione uniforme (rifiuto), niente modulo distorto.
use crate::Rand;
use alloc::string::String;

const LOW: &[u8] = b"abcdefghijkmnopqrstuvwxyz"; // senza l: si confonde con 1
const UP: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ"; // senza I e O
const DIG: &[u8] = b"23456789";
const SYM: &[u8] = b"-_.!?@#$%&*+=";

/// Numero uniforme in 0..n (n <= 256).
fn pick(r: Rand, n: usize) -> usize {
    let lim = 256 - 256 % n;
    loop {
        let mut b = [0u8];
        r(&mut b);
        if (b[0] as usize) < lim {
            return b[0] as usize % n;
        }
    }
}

/// Tre gruppi da sei minuscole; una cifra e una maiuscola in posti a caso.
pub fn strong(r: Rand) -> String {
    let mut s = [0u8; 18];
    for c in s.iter_mut() {
        *c = LOW[pick(r, LOW.len())];
    }
    let d = pick(r, 18);
    let mut u = pick(r, 17);
    if u >= d {
        u += 1;
    }
    s[d] = DIG[pick(r, DIG.len())];
    s[u] = UP[pick(r, UP.len())];
    let mut out = String::with_capacity(20);
    for (i, c) in s.iter().enumerate() {
        if i > 0 && i % 6 == 0 {
            out.push('-');
        }
        out.push(*c as char);
    }
    out
}

/// `len` caratteri presi dagli insiemi scelti (per siti con regole strane).
pub fn chars(r: Rand, len: usize, upper: bool, digits: bool, symbols: bool) -> String {
    let mut set = alloc::vec::Vec::from(LOW);
    for (on, s) in [(upper, UP), (digits, DIG), (symbols, SYM)] {
        if on {
            set.extend_from_slice(s);
        }
    }
    (0..len).map(|_| set[pick(r, set.len())] as char).collect()
}

/// PIN di `n` cifre (Wi-Fi WPS, lucchetti, telefoni).
pub fn pin(r: Rand, n: usize) -> String {
    (0..n).map(|_| (b'0' + pick(r, 10) as u8) as char).collect()
}
