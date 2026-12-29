//! Il correttore: le parole buone sono un filtro di Bloom nel file del Dizionario (`dizionario/fai.py`).
//! Chi ospita il cuore lo legge e lo consegna con [`usa`]; finché non c'è, restano le regole di `rivedi`.
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Byte del filtro.
pub const BYTE: usize = 1 << 20;
static FILTRO: AtomicPtr<[u8; BYTE]> = AtomicPtr::new(core::ptr::null_mut());

pub fn usa(f: &'static [u8; BYTE]) {
    FILTRO.store(f as *const _ as *mut _, Ordering::Release);
}

fn filtro() -> Option<&'static [u8; BYTE]> {
    // SAFETY: `FILTRO` è nullo o viene da un `&'static`.
    unsafe { FILTRO.load(Ordering::Acquire).as_ref() }
}

fn fnv(b: &[u8], h: u32) -> u32 {
    b.iter().fold(h, |h, &c| (h ^ c as u32).wrapping_mul(16_777_619))
}

fn c_e(f: &[u8; BYTE], w: &str) -> bool {
    let (a, d) = (fnv(w.as_bytes(), 2_166_136_261), fnv(w.as_bytes(), 0x9747_B28C) | 1);
    (0..11).all(|i| {
        let k = a.wrapping_add(d.wrapping_mul(i)) as usize % (BYTE * 8);
        f[k >> 3] >> (k & 7) & 1 != 0
    })
}

/// Plurali, coniugazioni regolari e «ri-»: il Wikizionario non ha una voce per ogni forma.
fn derivata(f: &[u8; BYTE], w: &str) -> bool {
    const PLURALI: [(&str, &[&str]); 7] = [("che", &["ca"]), ("ghe", &["ga"]), ("chi", &["co"]), ("ghi", &["go"]), ("i", &["o", "e", "a", "io"]), ("e", &["a"]), ("", &[])];
    const DESINENZE: &str = "o i a e iamo ate ete ite ano ono ato ata ati uto uta uti ute ito ita iti avo ava avi avamo avano evo eva evano ivo iva ivano ando endo \
        erà erò eranno erebbe irà irò iranno irebbe asse esse isse ò ì";
    let c_e_con = |radice: &str, fine: &str| {
        let mut s = String::from(radice);
        s.push_str(fine);
        c_e(f, &s)
    };
    let plurale = PLURALI.iter().any(|(fine, basi)| w.strip_suffix(fine).filter(|r| r.len() > 2).is_some_and(|r| basi.iter().any(|b| c_e_con(r, b))));
    plurale
        || DESINENZE.split_whitespace().any(|d| w.strip_suffix(d).filter(|r| r.len() > 2).is_some_and(|r| ["are", "ere", "ire"].iter().any(|i| c_e_con(r, i))))
        || w.strip_prefix("ri").is_some_and(|r| r.len() > 3 && c_e(f, r))
}

/// La parola buona a un errore da `w`: doppia mancata, una lettera in più, lettere scambiate, una lettera
/// sbagliata o in meno (in quest'ordine).
fn vicina(f: &[u8; BYTE], w: &str) -> Option<String> {
    const LETTERE: &str = "aeiourlnstcdpmgbfvhzqàèéìòù";
    let l: Vec<char> = w.chars().collect();
    let mut s = String::new();
    for mossa in 0..5 {
        for i in 0..=l.len() {
            let n = if matches!(mossa, 3 | 4) { LETTERE.chars().count() } else { 1 };
            for x in LETTERE.chars().take(n) {
                let mut v = l.clone();
                match mossa {
                    0 if i < l.len() => v.insert(i, l[i]),
                    1 if i < l.len() => drop(v.remove(i)),
                    2 if i + 1 < l.len() => v.swap(i, i + 1),
                    3 if i < l.len() => v[i] = x,
                    4 => v.insert(i, x),
                    _ => continue,
                }
                s.clear();
                s.extend(v);
                if s != w && c_e(f, &s) {
                    return Some(s);
                }
            }
        }
    }
    None
}

/// Se `w` non è una parola: come si scrive, o `Some(None)` se non si sa. Lascia stare i nomi (maiuscola),
/// le parole cortissime e ciò che sta prima di un apostrofo.
pub(crate) fn sconosciuta(w: &str) -> Option<(usize, Option<String>)> {
    let f = filtro()?;
    let w = w.trim_end_matches(['\'', '’']);
    let ultima = w.rsplit(['\'', '’']).next()?;
    if ultima.chars().count() < 3 || ultima.chars().any(char::is_uppercase) || c_e(f, ultima) || derivata(f, ultima) {
        return None;
    }
    let prima = w.chars().count() - ultima.chars().count();
    Some((prima, vicina(f, ultima)))
}
