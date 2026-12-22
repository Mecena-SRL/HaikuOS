//! Predizioni intra di VP9. Ogni direzione è una fila di medie dei bordi: le righe del blocco sono la stessa fila,
//! spostata.

use crate::simd::V;

// modi: intra 0..9, poi quelli inter (block.rs)
pub const DC: u8 = 0;
pub const V_: u8 = 1;
pub const H: u8 = 2;
pub const D45: u8 = 3;
pub const D135: u8 = 4;
pub const D117: u8 = 5;
pub const D153: u8 = 6;
pub const D207: u8 = 7;
pub const D63: u8 = 8;

/// Bordi di un blocco: `a[15]` è l'angolo, da `a[16]` la riga sopra (anche quella in alto a destra), `l` la colonna a sinistra.
pub struct Edges {
    pub a: [u8; 80],
    pub l: [u8; 32],
}

#[inline(always)]
fn avg2(a: u8, b: u8) -> u8 {
    ((a as u16 + b as u16 + 1) >> 1) as u8
}

#[inline(always)]
fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((a as u16 + 2 * b as u16 + c as u16 + 2) >> 2) as u8
}

/// Riempie `n`×`n` pixel, `n` = 4, 8, 16, 32. `ha`, `hl`: ci sono la riga sopra e la colonna a sinistra (per la media).
///
/// # Safety
/// `d` deve avere `n` righe da `n` pixel scrivibili ogni `s` byte.
pub unsafe fn predict(mode: u8, n: usize, d: *mut u8, s: usize, e: &Edges, ha: bool, hl: bool) {
    match n {
        4 => go::<4>(mode, d, s, e, ha, hl),
        8 => go::<8>(mode, d, s, e, ha, hl),
        16 => go::<16>(mode, d, s, e, ha, hl),
        _ => go::<32>(mode, d, s, e, ha, hl),
    }
}

unsafe fn go<const N: usize>(mode: u8, d: *mut u8, s: usize, e: &Edges, ha: bool, hl: bool) {
    let t: &[u8; 64] = e.a[16..].first_chunk().unwrap();
    // Riga sopra che parte dall'angolo.
    let c: &[u8; 64] = e.a[15..].first_chunk().unwrap();
    let l: &[u8; N] = e.l.first_chunk().unwrap();
    let put = |i: usize, r: &[u8]| d.add(i * s).cast::<[u8; N]>().write(*r.first_chunk().unwrap());
    // Medie in fila, e un margine perché ogni riga ne prenda sempre N.
    let mut m = [0u8; 96];
    match mode {
        V_ => (0..N).for_each(|i| put(i, t)),
        H => (0..N).for_each(|i| put(i, &[l[i]; N])),
        D45 => {
            for q in 0..2 * N - 2 {
                m[q] = avg3(t[q], t[q + 1], t[q + 2]);
            }
            m[2 * N - 2] = t[2 * N - 1];
            (0..N).for_each(|i| put(i, &m[i..]));
        }
        D63 => {
            let mut o = [0u8; 48];
            for q in 0..N + N / 2 {
                m[q] = avg2(t[q], t[q + 1]);
                o[q] = avg3(t[q], t[q + 1], t[q + 2]);
            }
            (0..N).for_each(|i| put(i, if i & 1 == 1 { &o[i / 2..] } else { &m[i / 2..] }));
        }
        D117 => {
            // Righe pari e dispari; prima della riga 0 e della 1 entrano i valori presi dalla colonna a sinistra.
            let (h, mut o) = (N / 2, [0u8; 48]);
            for j in 0..N {
                m[h + j] = avg2(c[j], c[j + 1]);
                o[h + j] = if j == 0 { avg3(l[0], c[0], c[1]) } else { avg3(c[j - 1], c[j], c[j + 1]) };
            }
            let g = |i: usize| if i == 2 { avg3(c[0], l[0], l[1]) } else { avg3(l[i - 3], l[i - 2], l[i - 1]) };
            for k in 1..h {
                m[h - k] = g(2 * k);
                o[h - k] = g(2 * k + 1);
            }
            (0..N).for_each(|i| put(i, if i & 1 == 1 { &o[h - i / 2..] } else { &m[h - i / 2..] }));
        }
        D135 => {
            // Bordo unico: dal fondo della colonna a sinistra, su per l'angolo, fino in fondo alla riga sopra.
            let mut b = [0u8; 80];
            for k in 0..N {
                b[k] = l[N - 1 - k];
            }
            b[N..2 * N + 1].copy_from_slice(&c[..N + 1]);
            for k in 0..2 * N - 1 {
                m[k] = avg3(b[k], b[k + 1], b[k + 2]);
            }
            (0..N).for_each(|i| put(i, &m[N - 1 - i..]));
        }
        D153 => {
            let z = 2 * (N - 1);
            m[z] = avg2(l[0], c[0]);
            m[z + 1] = avg3(l[0], c[0], c[1]);
            for i in 1..N {
                m[z - 2 * i] = avg2(l[i - 1], l[i]);
                m[z - 2 * i + 1] = avg3(if i == 1 { c[0] } else { l[i - 2] }, l[i - 1], l[i]);
            }
            for j in 2..N {
                m[z + j] = avg3(c[j - 2], c[j - 1], c[j]);
            }
            (0..N).for_each(|i| put(i, &m[z - 2 * i..]));
        }
        D207 => {
            m[..3 * N].fill(l[N - 1]);
            for i in 0..N - 1 {
                m[2 * i] = avg2(l[i], l[i + 1]);
                m[2 * i + 1] = avg3(l[i], l[i + 1], l[(i + 2).min(N - 1)]);
            }
            (0..N).for_each(|i| put(i, &m[2 * i..]));
        }
        DC => {
            let sum = |v: &[u8]| v.iter().map(|&v| v as u32).sum::<u32>();
            let (n, w) = (N as u32, N.ilog2());
            let v = match (ha, hl) {
                (true, true) => (sum(&t[..N]) + sum(l) + n) >> (w + 1),
                (true, false) => (sum(&t[..N]) + n / 2) >> w,
                (false, true) => (sum(l) + n / 2) >> w,
                _ => 128,
            };
            (0..N).for_each(|i| put(i, &[v as u8; N]));
        }
        _ => {
            let k = V::all(c[0] as i16);
            let r: [V; 4] = core::array::from_fn(|j| V::load8(t.as_ptr().add(8 * j)).sub(k));
            for (i, &l) in l.iter().enumerate() {
                let (d, l) = (d.add(i * s), V::all(l as i16));
                if N == 4 {
                    r[0].add(l).store4(d);
                } else {
                    (0..N / 8).for_each(|j| r[j].add(l).store8(d.add(8 * j)));
                }
            }
        }
    }
}
