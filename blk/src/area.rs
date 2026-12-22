//! Area di prova riservata: l'unico posto dove le prove scrivono.
//!
//! Un disco ha un'area di prova solo se il suo **ultimo settore** contiene il marcatore:
//!
//! ```text
//! 0..16   "HAIKU-PROVA-BLK1"
//! 16..24  primo settore dell'area (u64 LE, almeno 1)
//! 24..32  numero di settori (u64 LE)
//! 32..36  FNV-1a dei byte 0..32 (u32 LE)
//! ```
//!
//! L'area non può comprendere il settore 0 né il marcatore. Senza marcatore valido le prove
//! leggono e basta: nessuna scrittura sui dati dell'utente.

use crate::{fnv1a, FNV_SEED};

pub const MAGIC: &[u8; 16] = b"HAIKU-PROVA-BLK1";
/// Area di scambio della memoria unificata (`unimem/`): stesso marcatore, altro nome. Il kernel ci
/// mette le pagine che non stanno in RAM, cifrate; al riavvio il contenuto non serve più.
pub const SWAP_MAGIC: &[u8; 16] = b"HAIKU-SCAMBIO-01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub start: u64,
    pub count: u64,
}

/// Legge il marcatore dall'ultimo settore di un disco da `sectors` settori.
pub fn parse(last: &[u8], sectors: u64) -> Option<Area> {
    parse_as(MAGIC, last, sectors)
}

/// Come [`parse`], per il marcatore `magic`.
pub fn parse_as(magic: &[u8; 16], last: &[u8], sectors: u64) -> Option<Area> {
    if last.len() < 36 || &last[..16] != magic {
        return None;
    }
    let u64_at = |o: usize| u64::from_le_bytes(last[o..o + 8].try_into().unwrap_or([0; 8]));
    let sum = u32::from_le_bytes(last[32..36].try_into().ok()?);
    if fnv1a(FNV_SEED, &last[..32]) != sum {
        return None;
    }
    let a = Area { start: u64_at(16), count: u64_at(24) };
    let end = a.start.checked_add(a.count)?;
    (a.start >= 1 && a.count > 0 && end < sectors).then_some(a)
}

/// Scrive il marcatore (serve agli strumenti e ai test).
pub fn format(a: Area, out: &mut [u8]) {
    format_as(MAGIC, a, out);
}

/// Come [`format`], per il marcatore `magic`.
pub fn format_as(magic: &[u8; 16], a: Area, out: &mut [u8]) {
    out.fill(0);
    out[..16].copy_from_slice(magic);
    out[16..24].copy_from_slice(&a.start.to_le_bytes());
    out[24..32].copy_from_slice(&a.count.to_le_bytes());
    let s = fnv1a(FNV_SEED, &out[..32]);
    out[32..36].copy_from_slice(&s.to_le_bytes());
}

/// Parola dello schema per la posizione `i` (in parole da 4 byte) del settore `lba`.
fn word(seed: u32, lba: u64, i: u32) -> u32 {
    let x = (lba as u32).wrapping_mul(0x9E37_79B1) ^ ((lba >> 32) as u32).wrapping_mul(0x85EB_CA77) ^ i.wrapping_mul(0xC2B2_AE3D) ^ seed;
    x ^ x >> 15
}

/// Riempie `buf` (settori consecutivi da `lba`) con lo schema: diverso per settore e per seme.
pub fn fill(seed: u32, lba: u64, sector_size: u32, buf: &mut [u8]) {
    for (s, sec) in buf.chunks_mut(sector_size as usize).enumerate() {
        for (i, w) in sec.chunks_mut(4).enumerate() {
            let v = word(seed, lba + s as u64, i as u32).to_le_bytes();
            w.copy_from_slice(&v[..w.len()]);
        }
    }
}

/// Primo byte diverso dallo schema, se c'è.
pub fn check(seed: u32, lba: u64, sector_size: u32, buf: &[u8]) -> Option<usize> {
    for (s, sec) in buf.chunks(sector_size as usize).enumerate() {
        for (i, w) in sec.chunks(4).enumerate() {
            let v = word(seed, lba + s as u64, i as u32).to_le_bytes();
            if w != &v[..w.len()] {
                let base = s * sector_size as usize + i * 4;
                return Some(base + w.iter().zip(v.iter()).position(|(a, b)| a != b).unwrap_or(0));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marcatore_valido() {
        let mut s = [0u8; 512];
        format(Area { start: 8192, count: 16384 }, &mut s);
        assert_eq!(parse(&s, 32768), Some(Area { start: 8192, count: 16384 }));
    }

    #[test]
    fn marcatore_non_valido() {
        let mut s = [0u8; 512];
        assert_eq!(parse(&s, 1000), None); // disco qualsiasi
        format(Area { start: 0, count: 10 }, &mut s);
        assert_eq!(parse(&s, 1000), None); // settore 0 vietato
        format(Area { start: 10, count: 990 }, &mut s);
        assert_eq!(parse(&s, 1000), None); // comprende il marcatore
        format(Area { start: 10, count: 989 }, &mut s);
        assert!(parse(&s, 1000).is_some());
        s[20] ^= 1;
        assert_eq!(parse(&s, 1000), None); // somma sbagliata
        format(Area { start: u64::MAX, count: 2 }, &mut s);
        assert_eq!(parse(&s, u64::MAX), None); // trabocco
        assert_eq!(parse(&s[..20], 1000), None);
        // Area di prova e area di scambio non si confondono.
        format_as(SWAP_MAGIC, Area { start: 8, count: 80 }, &mut s);
        assert_eq!((parse(&s, 1000), parse_as(SWAP_MAGIC, &s, 1000).is_some()), (None, true));
    }

    #[test]
    fn schema_riconosce_errori() {
        let mut b = [0u8; 2048];
        fill(7, 100, 512, &mut b);
        assert_eq!(check(7, 100, 512, &b), None);
        assert!(check(8, 100, 512, &b).is_some()); // altro seme (dato vecchio)
        assert_eq!(check(7, 101, 512, &b), Some(0)); // settore spostato
        b[1000] ^= 0x10;
        assert_eq!(check(7, 100, 512, &b), Some(1000));
        // Due settori diversi non hanno lo stesso contenuto.
        assert_ne!(b[..512], b[512..1024]);
    }
}
