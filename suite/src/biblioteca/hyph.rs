//! Sillabazione italiana per andare a capo con il trattino. Poche regole della grammatica,
//! senza dizionario:
//!  - una consonante fra due vocali va con la seconda (ca-sa);
//!  - le doppie e «cq» si dividono (gat-to, ac-qua);
//!  - l, m, n, r davanti a un'altra consonante restano alla sillaba prima (al-to, cam-po);
//!  - s + consonante e i gruppi che possono iniziare una parola (br, ch, gl, gn, pr, tr…)
//!    vanno con la vocale dopo (pa-sta, ca-pra, ba-gno);
//!  - due vocali forti (a, e, o) si dividono (po-e-ta); i dittonghi con i e u no.
//!
//! Per l'occhio: almeno due lettere prima e dopo il trattino; niente tagli nelle parole con
//! apostrofo, cifre o maiuscole interne (sigle, codice). La punteggiatura attaccata («, .)
//! non conta.

use alloc::vec::Vec;

fn vowel(c: char) -> bool {
    matches!(c.to_lowercase().next().unwrap_or(c), 'a' | 'e' | 'i' | 'o' | 'u' | 'à' | 'è' | 'é' | 'ì' | 'ò' | 'ó' | 'ù')
}
fn strong(c: char) -> bool {
    matches!(c.to_lowercase().next().unwrap_or(c), 'a' | 'e' | 'o' | 'à' | 'è' | 'é' | 'ò' | 'ó')
}

/// Gruppi di due consonanti che possono iniziare una sillaba.
const ONSETS: [&str; 22] = ["bl", "br", "ch", "cl", "cr", "dr", "fl", "fr", "gh", "gl", "gn", "gr", "pl", "pr", "ps", "sc", "tr", "vr", "pn", "th", "ph", "sh"];

/// Posizioni (in caratteri di `word`) dove la parola si può spezzare con un trattino.
pub fn points(word: &str) -> Vec<usize> {
    let all: Vec<char> = word.chars().collect();
    let (Some(a), Some(z)) = (all.iter().position(|c| c.is_alphabetic()), all.iter().rposition(|c| c.is_alphabetic())) else { return Vec::new() };
    let core = &all[a..=z];
    let n = core.len();
    if n < 5 || core.iter().any(|c| !c.is_alphabetic()) || core[1..].iter().any(|c| c.is_uppercase()) {
        return Vec::new();
    }
    let c: Vec<char> = core.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let onset = |a: char, b: char| ONSETS.iter().any(|o| o.starts_with(a) && o.ends_with(b));
    let mut out = Vec::new();
    let mut i = c.iter().position(|&x| vowel(x)).unwrap_or(n);
    while let Some(j) = (i + 1..n).find(|&k| vowel(c[k])) {
        let at = match j - i - 1 {
            0 if strong(c[i]) && strong(c[j]) => Some(j),
            0 => None,
            1 => Some(j - 1),
            _ => {
                let (x, y) = (c[i + 1], c[i + 2]);
                Some(if x == y || (x == 'c' && y == 'q') || matches!(x, 'l' | 'm' | 'n' | 'r') || !(x == 's' || onset(x, y)) { i + 2 } else { i + 1 })
            }
        };
        out.extend(at.filter(|&p| p >= 2 && n - p >= 2).map(|p| p + a));
        i = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    fn split(w: &str) -> String {
        let p = points(w);
        let mut s = String::new();
        for (i, ch) in w.chars().enumerate() {
            if p.contains(&i) {
                s.push('-');
            }
            s.push(ch);
        }
        s
    }

    #[test]
    fn italiano() {
        for (w, want) in [
            ("montagna", "mon-ta-gna"),
            ("gattino", "gat-ti-no"),
            ("acquario", "ac-qua-rio"),
            ("biblioteca", "bi-blio-te-ca"),
            ("pinocchio", "pi-noc-chio"),
            ("canzoni", "can-zo-ni"),
            ("«costare»,", "«co-sta-re»,"),
            ("finestra", "fi-ne-stra"),
            ("capretta", "ca-pret-ta"),
            ("poesia", "po-e-sia"),
            ("legnaiuolo", "le-gnaiuo-lo"),
            ("Geppetto", "Gep-pet-to"),
            ("burattino", "bu-rat-ti-no"),
            ("altrimenti", "al-tri-men-ti"),
        ] {
            assert_eq!(split(w), want);
        }
        // troppo corte, sigle, apostrofi, cifre: intatte
        for w in ["casa", "HaikuOS", "dell'albero", "mp3player", "EPUB"] {
            assert!(points(w).is_empty(), "{w}");
        }
    }
}
