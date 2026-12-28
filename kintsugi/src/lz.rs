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

fn word(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(*b[i..].first_chunk::<8>().unwrap())
}

/// Quanti byte uguali da `a` e da `b` in poi (`a < b`), otto alla volta.
fn same(s: &[u8], a: usize, b: usize) -> usize {
    let mut n = 0;
    while b + n + 8 <= s.len() {
        let x = word(s, a + n) ^ word(s, b + n);
        if x != 0 {
            return n + x.trailing_zeros() as usize / 8;
        }
        n += 8;
    }
    while b + n < s.len() && s[a + n] == s[b + n] {
        n += 1;
    }
    n
}

/// Dopo quante ricerche a vuoto di fila (2^n) il passo cresce di uno: i dati che non si comprimono si
/// attraversano in fretta.
const SKIP: u32 = 6;

pub fn compress(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() / 2 + 16);
    let mut table = alloc::vec![u32::MAX; 1 << HBITS];
    let mut lit = 0usize;
    let mut i = 0usize;
    let mut misses = 0usize;
    while i + MIN <= src.len() {
        let h = h4(src, i);
        let cand = table[h];
        table[h] = i as u32;
        let mut next = 0;
        if cand != u32::MAX {
            let c = cand as usize;
            let off = i - c;
            if off > 0 && off <= 0xFFFF && src[c..c + MIN] == src[i..i + MIN] {
                let end = i + MIN + same(src, c + MIN, i + MIN);
                // La copia può cominciare prima, se il passo ne ha saltato l'inizio.
                let (mut i, mut c) = (i, c);
                while i > lit && c > 0 && src[i - 1] == src[c - 1] {
                    (i, c) = (i - 1, c - 1);
                }
                let len = end - i;
                varint(&mut out, i - lit);
                out.extend_from_slice(&src[lit..i]);
                varint(&mut out, len - MIN);
                out.extend_from_slice(&(off as u16).to_le_bytes());
                // Indicizza qualche posizione dentro la copia per i match futuri.
                let mut j = i + 1;
                while j + MIN <= src.len() && j < end {
                    table[h4(src, j)] = j as u32;
                    j += 3;
                }
                (next, lit) = (end, end);
            }
        }
        if next == 0 {
            misses += 1;
            next = i + 1 + (misses >> SKIP);
        } else {
            misses = 0;
        }
        i = next;
    }
    varint(&mut out, src.len() - lit);
    out.extend_from_slice(&src[lit..]);
    out
}

/// Decomprime esattamente `n` byte; `None` se il flusso è malformato.
pub fn decompress(src: &[u8], n: usize) -> Option<Vec<u8>> {
    decompress_after(&[], src, n)
}

/// Sposta `N` byte da `a` a `b` in un colpo: con la misura fissa è un'istruzione o due, non una chiamata.
#[inline(always)]
fn hop<const N: usize>(out: &mut [u8], a: usize, b: usize) -> Option<()> {
    let v: [u8; N] = *out.get(a..)?.first_chunk()?;
    *out.get_mut(b..)?.first_chunk_mut()? = v;
    Some(())
}

/// Come `decompress`, in coda a una copia di `head` (che le copie non possono citare).
pub fn decompress_after(head: &[u8], src: &[u8], n: usize) -> Option<Vec<u8>> {
    let base = head.len();
    let n = base.checked_add(n)?;
    let mut out = alloc::vec![0u8; n];
    out[..base].copy_from_slice(head);
    let (mut p, mut o) = (0usize, base);
    loop {
        let l = read_varint(src, &mut p)?;
        if l > src.len() - p || l > n - o {
            return None;
        }
        // Quasi tutti i tratti sono di pochi byte: se ne copiano 16 comunque, e quelli in più li copre il tratto dopo.
        match (src[p..].first_chunk::<16>(), out[o..].first_chunk_mut::<16>()) {
            (Some(s), Some(d)) if l <= 16 => *d = *s,
            _ => out[o..o + l].copy_from_slice(&src[p..p + l]),
        }
        (p, o) = (p + l, o + l);
        if o == n {
            return if p == src.len() { Some(out) } else { None };
        }
        let len = read_varint(src, &mut p)?.checked_add(MIN)?;
        let off = u16::from_le_bytes(*src.get(p..)?.first_chunk()?) as usize;
        p += 2;
        if off == 0 || off > o - base || len > n - o {
            return None;
        }
        let end = o + len;
        if len <= 64 && end + 16 <= n && off >= 8 {
            let mut k = o;
            while k < end {
                if off >= 16 {
                    hop::<16>(&mut out, k - off, k)?;
                    k += 16;
                } else {
                    hop::<8>(&mut out, k - off, k)?;
                    k += 8;
                }
            }
        } else {
            // Se la copia si sovrappone a sé stessa, ogni giro raddoppia il tratto già ripetuto.
            let start = o - off;
            let mut k = o;
            while k < end {
                let m = (end - k).min(k - start);
                out.copy_within(start..start + m, k);
                k += m;
            }
        }
        o = end;
    }
}
