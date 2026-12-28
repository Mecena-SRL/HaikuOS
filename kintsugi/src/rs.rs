//! Reed-Solomon sistematico su GF(2^8) con matrice di Cauchy (MDS: qualunque `k` colonne
//! su `k + m` ricostruiscono i dati). Polinomio 0x11d, come RAID6 e la maggior parte dei codici
//! di archiviazione.

use alloc::vec;
use alloc::vec::Vec;

struct Tables {
    exp: [u8; 512],
    log: [u8; 256],
}

const fn tables() -> Tables {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < 255 {
        exp[i] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11d;
        }
        i += 1;
    }
    let mut j = 255;
    while j < 512 {
        exp[j] = exp[j - 255];
        j += 1;
    }
    Tables { exp, log }
}

static T: Tables = tables();

pub fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        T.exp[T.log[a as usize] as usize + T.log[b as usize] as usize]
    }
}

pub fn inv(a: u8) -> u8 {
    assert!(a != 0);
    T.exp[255 - T.log[a as usize] as usize]
}

/// Coefficiente della riga di parità `i` per la colonna di dati `j` (Cauchy: 1/(x_i + y_j)).
fn coef(k: usize, i: usize, j: usize) -> u8 {
    inv(((k + i) as u8) ^ (j as u8))
}

/// `dst ^= c * src` a blocchi di 32 byte; dà i byte fatti. Il prodotto è lineare: quello di un byte è la
/// somma di quelli delle sue due metà, che stanno in due tabelle da 16.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
#[target_feature(enable = "avx2")]
fn mul_acc_avx2(dst: &mut [u8], src: &[u8], c: u8) -> usize {
    use core::arch::x86_64::*;
    let mut t = [[0u8; 32]; 2];
    for i in 0..32 {
        (t[0][i], t[1][i]) = (mul(i as u8 & 15, c), mul((i as u8 & 15) << 4, c));
    }
    // SAFETY: stessa taglia, ogni valore di bit è valido.
    let [lo, hi]: [__m256i; 2] = unsafe { core::mem::transmute(t) };
    let low = _mm256_set1_epi8(15);
    let ((d, _), (s, _)) = (dst.as_chunks_mut::<32>(), src.as_chunks::<32>());
    let n = d.len().min(s.len());
    for (d, s) in d.iter_mut().zip(s) {
        // SAFETY: 32 byte leggibili e scrivibili, accesso non allineato.
        unsafe {
            let x = _mm256_loadu_si256(s.as_ptr().cast());
            let a = _mm256_shuffle_epi8(lo, _mm256_and_si256(x, low));
            let b = _mm256_shuffle_epi8(hi, _mm256_and_si256(_mm256_srli_epi64(x, 4), low));
            let old = _mm256_loadu_si256(d.as_ptr().cast());
            _mm256_storeu_si256(d.as_mut_ptr().cast(), _mm256_xor_si256(old, _mm256_xor_si256(a, b)));
        }
    }
    n * 32
}

/// `dst ^= c * src` byte per byte (tabella di moltiplicazione per il coefficiente).
fn mul_acc(dst: &mut [u8], src: &[u8], c: u8) {
    if c == 0 {
        return;
    }
    if c == 1 {
        for (d, s) in dst.iter_mut().zip(src) {
            *d ^= *s;
        }
        return;
    }
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let (dst, src) = if crate::simd::avx2() {
        // SAFETY: `simd::avx2` ha controllato la CPU e il sistema.
        let n = unsafe { mul_acc_avx2(dst, src, c) };
        (&mut dst[n..], &src[n..])
    } else {
        (dst, src)
    };
    if dst.is_empty() {
        return;
    }
    let mut t = [0u8; 256];
    for (x, v) in t.iter_mut().enumerate() {
        *v = mul(x as u8, c);
    }
    for (d, s) in dst.iter_mut().zip(src) {
        *d ^= t[*s as usize];
    }
}

/// Colonne di parità per `data` (tutte della stessa lunghezza).
pub fn encode(data: &[&[u8]], m: usize) -> Vec<Vec<u8>> {
    let k = data.len();
    let n = data[0].len();
    (0..m)
        .map(|i| {
            let mut p = vec![0u8; n];
            for (j, d) in data.iter().enumerate() {
                mul_acc(&mut p, d, coef(k, i, j));
            }
            p
        })
        .collect()
}

/// Inverte una matrice quadrata su GF(256) (Gauss-Jordan). `None` se singolare.
fn invert(mut a: Vec<Vec<u8>>) -> Option<Vec<Vec<u8>>> {
    let n = a.len();
    let mut b: Vec<Vec<u8>> = (0..n).map(|i| (0..n).map(|j| (i == j) as u8).collect()).collect();
    for c in 0..n {
        let p = (c..n).find(|&r| a[r][c] != 0)?;
        a.swap(c, p);
        b.swap(c, p);
        let f = inv(a[c][c]);
        for j in 0..n {
            a[c][j] = mul(a[c][j], f);
            b[c][j] = mul(b[c][j], f);
        }
        for r in 0..n {
            if r != c && a[r][c] != 0 {
                let g = a[r][c];
                for j in 0..n {
                    let (x, y) = (mul(a[c][j], g), mul(b[c][j], g));
                    a[r][j] ^= x;
                    b[r][j] ^= y;
                }
            }
        }
    }
    Some(b)
}

/// Ricostruisce le colonne mancanti (`None`) di una stripe con `k` dati e `m` parità.
/// Falso se mancano più di `m` colonne.
pub fn reconstruct(cols: &mut [Option<Vec<u8>>], k: usize, m: usize) -> bool {
    debug_assert_eq!(cols.len(), k + m);
    let have: Vec<usize> = (0..k + m).filter(|&i| cols[i].is_some()).collect();
    if have.len() < k {
        return false;
    }
    if (0..k).any(|i| cols[i].is_none()) {
        let rows: Vec<usize> = have[..k].to_vec();
        let mat: Vec<Vec<u8>> = rows.iter().map(|&r| (0..k).map(|j| if r < k { (r == j) as u8 } else { coef(k, r - k, j) }).collect()).collect();
        let Some(inv) = invert(mat) else { return false };
        let n = cols[rows[0]].as_ref().unwrap().len();
        for j in 0..k {
            if cols[j].is_some() {
                continue;
            }
            let mut out = vec![0u8; n];
            for (t, &r) in rows.iter().enumerate() {
                mul_acc(&mut out, cols[r].as_ref().unwrap(), inv[j][t]);
            }
            cols[j] = Some(out);
        }
    }
    let data: Vec<&[u8]> = (0..k).map(|j| cols[j].as_deref().unwrap()).collect();
    let par = encode(&data, m);
    for (i, p) in par.into_iter().enumerate() {
        if cols[k + i].is_none() {
            cols[k + i] = Some(p);
        }
    }
    true
}
