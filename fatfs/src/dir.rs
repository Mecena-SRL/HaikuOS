//! Voci di cartella: FAT (nomi 8.3 e lunghi) ed exFAT (gruppi con somma di controllo).

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use crate::{le16, le32, le64, Date, Entry};

const HIDDEN: u8 = 0x02 | 0x04; // nascosto, di sistema
const LABEL: u8 = 0x08;
const DIR: u8 = 0x10;
const LONG: u8 = 0x0F;

/// (giorno, ora) nel formato DOS; prima del 1980 non si può.
pub(crate) fn dos(d: Date) -> (u16, u16) {
    let y = d.year.clamp(1980, 2107) - 1980;
    (y << 9 | (d.month as u16) << 5 | d.day as u16, (d.hour as u16) << 11 | (d.min as u16) << 5)
}

fn date(day: u16, time: u16) -> Option<Date> {
    let d = Date { year: 1980 + (day >> 9), month: (day >> 5 & 0xF) as u8, day: (day & 0x1F) as u8, hour: (time >> 11) as u8, min: (time >> 5 & 0x3F) as u8 };
    ((1..=12).contains(&d.month) && d.day >= 1 && d.hour < 24 && d.min < 60).then_some(d)
}

/// Nome 8.3. I byte oltre l'ASCII dipendono dalla lingua di chi ha scritto: diventano '_'.
/// `case` = bit 3 e 4 della voce: base ed estensione in minuscolo (Windows).
fn short(b: &[u8], case: u8) -> String {
    let part = |b: &[u8], lower: bool| -> String {
        let n = b.iter().rposition(|&c| c != b' ').map_or(0, |p| p + 1);
        b[..n].iter().map(|&c| if !(0x20..0x7F).contains(&c) { '_' } else if lower { c.to_ascii_lowercase() as char } else { c as char }).collect()
    };
    let (mut s, ext) = (part(&b[..8], case & 8 != 0), part(&b[8..11], case & 16 != 0));
    if !ext.is_empty() {
        s.push('.');
        s.push_str(&ext);
    }
    s
}

/// Somma del nome 8.3 che lega le voci del nome lungo al loro file.
pub(crate) fn short_sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |s, &c| s.rotate_right(1).wrapping_add(c))
}

/// Nome lungo dalle voci raccolte (numero, 13 unità UTF-16): devono esserci tutte.
fn long(parts: &mut [(u8, [u16; 13])]) -> Option<String> {
    parts.sort_by_key(|p| p.0);
    if parts.is_empty() || parts.iter().enumerate().any(|(k, p)| p.0 as usize != k + 1) {
        return None;
    }
    let u: Vec<u16> = parts.iter().flat_map(|p| p.1).take_while(|&c| c != 0 && c != 0xFFFF).collect();
    (!u.is_empty()).then(|| String::from_utf16_lossy(&u))
}

pub(crate) fn fat_label(raw: &[u8]) -> Option<String> {
    let e = raw.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[0] != 0xE5 && e[11] != LONG && e[11] & (LABEL | DIR) == LABEL)?;
    // L'etichetta è una riga di 11 caratteri, senza punto.
    let s: String = e[..11].iter().map(|&c| if (0x20..0x7F).contains(&c) { c as char } else { '_' }).collect();
    Some(s.trim_end().into()).filter(|s: &String| !s.is_empty())
}

pub(crate) fn fat_entries(raw: &[u8]) -> Vec<Entry> {
    fat_slots(raw).into_iter().map(|x| x.1).collect()
}

/// Le voci con i posti che occupano (in unità da 32 byte), nome lungo compreso.
pub(crate) fn fat_slots(raw: &[u8]) -> Vec<(Range<usize>, Entry)> {
    let mut out = Vec::new();
    let mut parts: Vec<(u8, [u16; 13])> = Vec::new();
    let mut sum = 0;
    for (k, e) in raw.chunks_exact(32).enumerate() {
        if e[0] == 0 {
            break;
        }
        if e[0] == 0xE5 {
            parts.clear();
            continue;
        }
        if e[11] == LONG {
            if e[0] & 0x40 != 0 {
                parts.clear();
                sum = e[13];
            }
            // Un'altra somma o troppi pezzi: non sono dello stesso nome.
            if e[13] != sum || parts.len() == 20 {
                parts.clear();
                continue;
            }
            let at = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
            parts.push((e[0] & 0x1F, at.map(|o| le16(e, o))));
            continue;
        }
        let name = if sum == short_sum(&e[..11]) { long(&mut parts) } else { None };
        let slots = k - if name.is_some() { parts.len() } else { 0 }..k + 1;
        parts.clear();
        if e[11] & LABEL != 0 || e[0] == b'.' {
            continue; // etichetta, "." e ".."
        }
        let name = name.unwrap_or_else(|| short(&e[..11], e[12]));
        let size = le32(e, 28) as u64;
        out.push((slots, Entry {
            name,
            is_dir: e[11] & DIR != 0,
            hidden: e[11] & HIDDEN != 0,
            size,
            modified: date(le16(e, 24), le16(e, 22)),
            first: (le16(e, 20) as u32) << 16 | le16(e, 26) as u32,
            contiguous: false,
            valid: size,
        }));
    }
    out
}

pub(crate) fn ex_label(raw: &[u8]) -> Option<String> {
    let e = raw.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[0] == 0x83)?;
    let u: Vec<u16> = (0..e[1].min(11) as usize).map(|k| le16(e, 2 + 2 * k)).collect();
    (!u.is_empty()).then(|| String::from_utf16_lossy(&u))
}

/// Somma di controllo di un gruppo di voci (salta il proprio posto, byte 2 e 3).
pub(crate) fn set_sum(set: &[u8]) -> u16 {
    set.iter().enumerate().filter(|(i, _)| !matches!(i, 2 | 3)).fold(0u16, |s, (_, &b)| s.rotate_right(1).wrapping_add(b as u16))
}

/// Un gruppo con la somma sbagliata, o incompleto, si salta.
pub(crate) fn ex_entries(raw: &[u8]) -> Vec<Entry> {
    ex_slots(raw).into_iter().map(|x| x.1).collect()
}

/// I gruppi con i posti che occupano (in unità da 32 byte).
pub(crate) fn ex_slots(raw: &[u8]) -> Vec<(Range<usize>, Entry)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 32 <= raw.len() && raw[i] != 0 {
        let e = &raw[i..];
        let n = 32 * (1 + e[1] as usize);
        if e[0] != 0x85 {
            i += 32; // cancellate, etichetta, mappa dei cluster, tabella delle maiuscole
            continue;
        }
        if e[1] < 2 || n > e.len() || e[32] != 0xC0 || set_sum(&e[..n]) != le16(e, 2) {
            i += 32;
            continue;
        }
        let slots = i / 32..(i + n) / 32;
        i += n;
        let s = &e[32..64];
        let mut u: Vec<u16> = e[64..n].chunks_exact(32).take_while(|x| x[0] == 0xC1).flat_map(|x| (0..15).map(move |k| le16(x, 2 + 2 * k))).collect();
        if u.len() < s[3] as usize || s[3] == 0 {
            continue;
        }
        u.truncate(s[3] as usize);
        let attr = e[4];
        out.push((slots, Entry {
            name: String::from_utf16_lossy(&u),
            is_dir: attr & DIR != 0,
            hidden: attr & HIDDEN != 0,
            size: le64(s, 24),
            modified: date(le16(e, 14), le16(e, 12)),
            first: le32(s, 20),
            contiguous: s[1] & 2 != 0,
            valid: le64(s, 8),
        }));
    }
    out
}
