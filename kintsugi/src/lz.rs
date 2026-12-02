//! Compressore LZ77 veloce (famiglia LZ4): sequenze di letterali e copie con offset a 16 bit.
//! Formato: ripetuto { lunghezza letterali (varint), letterali, [lunghezza copia - 4 (varint), offset u16] }.
//! La lunghezza decompressa è nota al chiamante (sta nel puntatore di blocco).

use alloc::vec::Vec;

const MIN: usize = 4;
const HBITS: u32 = 13;

fn varint(out: &mut Vec<u8>, mut v: usize) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn read_varint(b: &[u8], p: &mut usize) -> Option<usize> {
    let mut v = 0usize;
    let mut shift = 0;
    loop {
        let x = *b.get(*p)?;
        *p += 1;
        if shift > 56 {
            return None;
        }
        v |= ((x & 0x7f) as usize) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
}

fn h4(b: &[u8], i: usize) -> usize {
    let v = u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    (v.wrapping_mul(2654435761) >> (32 - HBITS)) as usize
}

pub fn compress(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() / 2 + 16);
    let mut table = alloc::vec![u32::MAX; 1 << HBITS];
    let mut lit = 0usize;
    let mut i = 0usize;
    while i + MIN <= src.len() {
        let h = h4(src, i);
        let cand = table[h];
        table[h] = i as u32;
        if cand != u32::MAX {
            let c = cand as usize;
            let off = i - c;
            if off > 0 && off <= 0xFFFF && src[c..c + MIN] == src[i..i + MIN] {
                let mut len = MIN;
                while i + len < src.len() && src[c + len] == src[i + len] {
                    len += 1;
                }
                varint(&mut out, i - lit);
                out.extend_from_slice(&src[lit..i]);
                varint(&mut out, len - MIN);
                out.extend_from_slice(&(off as u16).to_le_bytes());
                let end = i + len;
                // Indicizza qualche posizione dentro la copia per i match futuri.
                let mut j = i + 1;
                while j + MIN <= src.len() && j < end {
                    table[h4(src, j)] = j as u32;
                    j += 3;
                }
                i = end;
                lit = i;
                continue;
            }
        }
        i += 1;
    }
    varint(&mut out, src.len() - lit);
    out.extend_from_slice(&src[lit..]);
    out
}

/// Decomprime esattamente `n` byte; `None` se il flusso è malformato.
pub fn decompress(src: &[u8], n: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(n);
    let mut p = 0usize;
    loop {
        let l = read_varint(src, &mut p)?;
        if p + l > src.len() || out.len() + l > n {
            return None;
        }
        out.extend_from_slice(&src[p..p + l]);
        p += l;
        if out.len() == n {
            return if p == src.len() { Some(out) } else { None };
        }
        let len = read_varint(src, &mut p)?.checked_add(MIN)?;
        if p + 2 > src.len() {
            return None;
        }
        let off = u16::from_le_bytes([src[p], src[p + 1]]) as usize;
        p += 2;
        if off == 0 || off > out.len() || out.len() + len > n {
            return None;
        }
        let start = out.len() - off;
        for k in 0..len {
            let b = out[start + k];
            out.push(b);
        }
    }
}
