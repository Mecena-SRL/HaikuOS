//! Ebraico e arabo: da destra a sinistra, e le lettere arabe nella forma che hanno fra le vicine.
//! Si fa solo per disegnare e misurare (il testo resta nell'ordine in cui si scrive). Versione ridotta
//! dell'algoritmo di Unicode: direzione dalla prima lettera forte, numeri e latino restano da sinistra.
use alloc::{string::String, vec::Vec};

fn destra(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfefc)
}

/// Quante forme ha ogni lettera da U+0621 a U+064A, in fila da U+FE80 (0 = nessuna).
const FORME: [u8; 42] = [1, 2, 2, 2, 2, 4, 2, 4, 2, 4, 4, 4, 4, 4, 2, 2, 2, 2, 4, 4, 4, 4, 4, 4, 4, 4, 0, 0, 0, 0, 0, 0, 4, 4, 4, 4, 4, 4, 4, 2, 2, 4];

/// Quante forme: 0 se non si lega (cifre, altro).
fn forme(c: char) -> u8 {
    match c {
        '\u{621}'..='\u{64a}' => FORME[c as usize - 0x621],
        _ => 0,
    }
}

/// Prima forma (isolata) di `c` nel blocco delle forme.
fn isolata(c: char) -> u32 {
    0xfe80 + FORME[..c as usize - 0x621].iter().map(|&n| n as u32).sum::<u32>()
}

fn accento(c: char) -> bool {
    matches!(c as u32, 0x591..=0x5c7 | 0x610..=0x61a | 0x64b..=0x65f)
}

fn forma(s: &[char]) -> Vec<char> {
    let mut out = s.to_vec();
    let vicina = |i: usize, avanti: bool| {
        let mut j = i;
        loop {
            j = if avanti { j + 1 } else { j.checked_sub(1)? };
            let c = *s.get(j)?;
            if !accento(c) {
                return Some(c);
            }
        }
    };
    let mut lega_prima = false;
    let mut i = 0;
    while i < s.len() {
        let (c, n) = (s[i], forme(s[i]));
        if n < 2 {
            if !accento(c) {
                lega_prima = false;
            }
            i += 1;
            continue;
        }
        let dopo = n == 4 && vicina(i, true).is_some_and(|d| forme(d) >= 2);
        // Lam seguita da alef: un segno solo (il secondo posto resta vuoto).
        let alef = match s.get(i + 1) {
            Some('\u{622}') => Some(0xfef5),
            Some('\u{623}') => Some(0xfef7),
            Some('\u{625}') => Some(0xfef9),
            Some('\u{627}') => Some(0xfefb),
            _ => None,
        };
        if let Some(a) = alef.filter(|_| c == '\u{644}') {
            out[i] = char::from_u32(a + lega_prima as u32).unwrap_or(c);
            out[i + 1] = '\u{200b}';
            lega_prima = false;
            i += 2;
            continue;
        }
        // Ordine delle forme: isolata, finale, iniziale, mediana.
        let k = match (lega_prima, dopo) {
            (false, false) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (true, true) => 3,
        };
        out[i] = char::from_u32(isolata(c) + k).unwrap_or(c);
        lega_prima = dopo;
        i += 1;
    }
    out
}

fn specchio(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        c => c,
    }
}

/// L'ordine in cui le lettere di `s` si vedono; `None` se è già quello in cui sono scritte.
pub fn visivo(s: &str) -> Option<String> {
    if s.is_ascii() || !s.chars().any(destra) {
        return None;
    }
    let c: Vec<char> = s.chars().collect();
    let forte = |c: char| if destra(c) && !matches!(c as u32, 0x660..=0x669 | 0x6f0..=0x6f9) { Some(true) } else { (c.is_alphanumeric()).then_some(false) };
    let base = c.iter().find(|c| c.is_alphabetic()).is_some_and(|&c| destra(c));
    // Verso di ogni lettera; le neutre seguono le vicine se d'accordo, altrimenti la riga.
    // Le parentesi seguono la riga: così restano attorno al loro contenuto.
    let mut d: Vec<Option<bool>> = c.iter().map(|&c| if "()[]{}".contains(c) { Some(base) } else { forte(c) }).collect();
    let mut i = 0;
    while i < d.len() {
        if d[i].is_some() {
            i += 1;
            continue;
        }
        let j = (i..d.len()).find(|&j| d[j].is_some()).unwrap_or(d.len());
        let prima = if i == 0 { Some(base) } else { d[i - 1] };
        let dopo = d.get(j).copied().flatten().or(Some(base));
        let v = if prima == dopo { prima } else { Some(base) };
        d[i..j].fill(v);
        i = j;
    }
    let f = forma(&c);
    let mut tratti: Vec<(bool, Vec<char>)> = Vec::new();
    for (i, &ch) in f.iter().enumerate() {
        let r = d[i] == Some(true);
        match tratti.last_mut() {
            Some(t) if t.0 == r => t.1.push(ch),
            _ => tratti.push((r, alloc::vec![ch])),
        }
    }
    if base {
        tratti.reverse();
    }
    let mut out = String::new();
    for (r, t) in tratti {
        if r {
            // Gli accenti restano dopo la loro lettera.
            let mut fine = t.len();
            for k in (0..t.len()).rev() {
                if !accento(t[k]) {
                    out.extend(t[k..fine].iter().map(|&c| specchio(c)));
                    fine = k;
                }
            }
            out.extend(&t[..fine]);
        } else {
            out.extend(t);
        }
    }
    Some(out)
}

#[cfg(test)]
mod prove {
    use super::visivo;

    #[test]
    fn verso_e_forme() {
        assert_eq!(visivo("ciao è 12"), None);
        assert_eq!(visivo("שלום").as_deref(), Some("םולש"));
        assert_eq!(visivo("Dice (שלום) 12").as_deref(), Some("Dice (םולש) 12"));
        assert_eq!(visivo("שלום 42 (x)").as_deref(), Some("(x) 42 םולש"));
        // بيت: iniziale, mediana, finale, da destra.
        assert_eq!(visivo("بيت").as_deref(), Some("\u{fe96}\u{fef4}\u{fe91}"));
        // لا: un segno solo, e il conto delle lettere non cambia.
        assert_eq!(visivo("لا").map(|v| v.chars().count()), Some(2));
    }
}
