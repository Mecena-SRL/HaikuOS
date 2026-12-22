//! Nomi che si equivalgono senza badare a maiuscole e minuscole, né a come sono scritti gli accenti («è» in un
//! carattere o in due, come la manda un Mac): confronto canonico senza maiuscole di Unicode (D145).
//!
//! La forma ripiegata decide in quale chiave sta il nome, quindi le tabelle fanno parte del formato su
//! disco e restano per sempre quelle di Unicode 15.1. I caratteri nati dopo valgono solo sé stessi.
use crate::fold_gen::*;
use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

fn find(t: &[(u32, u16)], text: &'static str, c: char) -> Option<&'static str> {
    let i = t.binary_search_by_key(&(c as u32), |e| e.0 & 0xFF_FFFF).ok()?;
    let (k, at) = t[i];
    Some(&text[at as usize..at as usize + (k >> 24) as usize])
}

fn class(c: char) -> u8 {
    let c = c as u32;
    let i = CCC.partition_point(|e| e.1 < c);
    CCC.get(i).filter(|e| e.0 <= c).map_or(0, |e| e.2)
}

/// Scompone (forma NFD): caratteri interi, poi gli accenti di seguito in ordine di classe.
fn nfd(s: impl Iterator<Item = char>) -> Vec<char> {
    let mut v = Vec::new();
    for c in s {
        let h = (c as u32).wrapping_sub(0xAC00);
        if h < 11172 {
            // Sillabe coreane: si scompongono col conto, non con la tabella.
            let j = [0x1100 + h / 588, 0x1161 + h % 588 / 28, 0x11A7 + h % 28];
            v.extend(j[..2 + (h % 28 != 0) as usize].iter().filter_map(|x| char::from_u32(*x)));
        } else if let Some(d) = find(&NFD, NFD_TEXT, c) {
            v.extend(d.chars());
        } else {
            v.push(c);
        }
    }
    let mut from = 0;
    for i in 0..=v.len() {
        if i == v.len() || class(v[i]) == 0 {
            v[from..i].sort_by_key(|c| class(*c));
            from = i + 1;
        }
    }
    v
}

/// Forma ripiegata: due nomi sono lo stesso se è uguale.
pub fn fold(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    let mut out = String::new();
    for c in nfd(name.chars()) {
        match find(&FOLD, FOLD_TEXT, c) {
            Some(f) => out.push_str(f),
            None => out.push(c.to_ascii_lowercase()),
        }
    }
    nfd(out.chars()).into_iter().collect()
}

/// Nomi da mettere nella stessa cartella di un volume che non distingue le maiuscole: chi ne ripete uno
/// prende un numero («nota.txt», «Nota 2.txt»), così nessuno copre un altro.
pub fn distinct<'a>(names: impl Iterator<Item = &'a mut String>) {
    let mut names: Vec<&mut String> = names.collect();
    // I nomi veri hanno la precedenza su quelli numerati.
    let mut taken: BTreeSet<String> = names.iter().map(|n| fold(n)).collect();
    let mut seen = BTreeSet::new();
    for n in names.iter_mut().filter_map(|n| (!seen.insert(fold(n))).then_some(n)) {
        let (stem, ext) = n.rsplit_once('.').filter(|x| !x.0.is_empty()).map_or((n.as_str(), String::new()), |x| (x.0, alloc::format!(".{}", x.1)));
        let new = (2..).map(|i| alloc::format!("{stem} {i}{ext}")).find(|x| !taken.contains(&fold(x))).unwrap_or_default();
        taken.insert(fold(&new));
        **n = new;
    }
}
