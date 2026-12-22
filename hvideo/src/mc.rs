//! Compensazione del moto: copie, medie e filtri a 8 punti in due passaggi (orizzontale, poi verticale), con
//! arrotondamento a 8 bit dopo ognuno, come vogliono VP8 e VP9.

use crate::simd::V;
use crate::Plane;
use alloc::{vec, vec::Vec};

/// Otto pesi con somma 128; i due centrali (3 e 4) non sono mai negativi.
pub type Taps = [i16; 8];

/// Destinazione: puntatore al primo pixel e byte per riga.
#[derive(Clone, Copy)]
pub struct Dst {
    pub p: *mut u8,
    pub s: usize,
}

const EDGE: usize = 64 + 16;

/// Memoria di lavoro di una predizione.
pub struct Work {
    /// Pezzo di riferimento con i bordi ripetuti.
    edge: Vec<u8>,
    /// Righe dopo il primo passaggio.
    mid: Vec<u8>,
    /// Lo stesso per i riferimenti di un'altra misura, solo se servono.
    big: Vec<u8>,
}

impl Default for Work {
    fn default() -> Self {
        Work { edge: vec![0; EDGE * 72 + 64], mid: vec![0; 64 * 72 + 64], big: Vec::new() }
    }
}

/// Predizione `w`×`h` da `src` a partire dal pixel (`x`, `y`), che può stare fuori: oltre (`lx`, `ly`) si ripete il bordo.
/// `fx`, `fy`: pesi del filtro, `None` a pixel intero. `avg`: media con quello che c'è già (due riferimenti).
///
/// # Safety
/// `dst` deve avere `h` righe da `w` pixel scrivibili; `w` è 4, 8, 16, 32 o 64 e `h` ≤ 64.
#[allow(clippy::too_many_arguments)]
pub unsafe fn block(wk: &mut Work, src: &Plane, lx: usize, ly: usize, x: isize, y: isize, w: usize, h: usize, fx: Option<&Taps>, fy: Option<&Taps>, dst: Dst, avg: bool) {
    let (bx, by) = (if fx.is_some() { 3 } else { 0 }, if fy.is_some() { 3 } else { 0 });
    let (x0, y0) = (x - bx, y - by);
    let (gw, gh) = (w + (bx as usize * 7) / 3, h + (by as usize * 7) / 3);
    let inside = x0 >= 0 && y0 >= 0 && x0 as usize + gw <= lx + 1 && y0 as usize + gh <= ly + 1;
    let (p, s) = if inside {
        let o = y0 as usize * src.s + x0 as usize;
        // Le letture a gruppi di 8 o più arrivano al massimo 64 byte oltre l'ultimo pixel utile.
        assert!(o + (gh - 1) * src.s + gw + 64 <= src.d.len());
        (src.d.as_ptr().add(o), src.s)
    } else {
        let cx = |v: isize| v.clamp(0, lx as isize) as usize;
        let l = (-x0).clamp(0, gw as isize) as usize;
        let r = (x0 + gw as isize - 1 - lx as isize).clamp(0, (gw - l) as isize) as usize;
        for (i, row) in wk.edge.chunks_exact_mut(EDGE).take(gh).enumerate() {
            let o = (y0 + i as isize).clamp(0, ly as isize) as usize * src.s;
            let line = &src.d[o..o + lx + 1];
            row[..l].fill(line[0]);
            row[gw - r..gw].fill(line[lx]);
            if l + r < gw {
                let a = cx(x0 + l as isize);
                row[l..gw - r].copy_from_slice(&line[a..a + gw - l - r]);
            }
        }
        (wk.edge.as_ptr(), EDGE)
    };
    match (fx, fy) {
        (None, None) => copy(p, s, dst, w, h, avg),
        (Some(f), None) => tap(p, s, dst, w, h, 1, f, avg),
        (None, Some(f)) => tap(p, s, dst, w, h, s, f, avg),
        (Some(a), Some(b)) => {
            let m = wk.mid.as_mut_ptr();
            tap(p, s, Dst { p: m, s: 64 }, w, h + 7, 1, a, false);
            tap(m, 64, dst, w, h, 64, b, avg);
        }
    }
}

/// Come [`block`], da un riferimento di un'altra misura: `x`, `y` e il passo `st` fra un pixel e il prossimo sono in
/// sedicesimi (`st` ≤ 32), i pesi si scelgono pixel per pixel. Raro (la misura è appena cambiata): niente vettori.
///
/// # Safety
/// Come [`block`].
#[allow(clippy::too_many_arguments)]
pub unsafe fn scaled(wk: &mut Work, src: &Plane, lx: usize, ly: usize, x: isize, y: isize, st: [usize; 2], w: usize, h: usize, f: &[Taps; 16], dst: Dst, avg: bool) {
    let sum = |k: &Taps, at: &dyn Fn(usize) -> u8| ((k.iter().enumerate().map(|(t, &k)| k as i32 * at(t) as i32).sum::<i32>() + 64) >> 7).clamp(0, 255) as u8;
    let (fx, fy) = ((x & 15) as usize, (y & 15) as usize);
    let rows = (((h - 1) * st[1] + fy) >> 4) + 8;
    wk.big.resize(64 * rows, 0);
    for (r, mid) in wk.big.chunks_exact_mut(64).enumerate() {
        let row = &src.d[((y >> 4) - 3 + r as isize).clamp(0, ly as isize) as usize * src.s..][..=lx];
        for (c, m) in mid[..w].iter_mut().enumerate() {
            let p = fx + st[0] * c;
            let o = (x >> 4) - 3 + (p >> 4) as isize;
            *m = sum(&f[p & 15], &|t| row[(o + t as isize).clamp(0, lx as isize) as usize]);
        }
    }
    for r in 0..h {
        let p = fy + st[1] * r;
        for c in 0..w {
            let v = sum(&f[p & 15], &|t| wk.big[((p >> 4) + t) * 64 + c]);
            let d = dst.p.add(r * dst.s + c);
            *d = if avg { ((v as u16 + *d as u16 + 1) >> 1) as u8 } else { v };
        }
    }
}

/// Copia o media a pixel intero.
unsafe fn copy(p: *const u8, s: usize, d: Dst, w: usize, h: usize, avg: bool) {
    #[inline(always)]
    unsafe fn go<T: Copy>(p: *const u8, s: usize, d: Dst, w: usize, h: usize, avg: Option<fn(T, T) -> T>) {
        for y in 0..h {
            let (a, b) = (p.add(y * s).cast::<T>(), d.p.add(y * d.s).cast::<T>());
            for x in 0..w / size_of::<T>() {
                let v = a.add(x).read_unaligned();
                b.add(x).write_unaligned(avg.map_or(v, |f| f(v, b.add(x).read_unaligned())));
            }
        }
    }
    // (a + b + 1) / 2 byte per byte, dentro interi larghi.
    let m4 = |a: u32, b: u32| (a | b) - (((a ^ b) >> 1) & 0x7f7f_7f7f);
    let m8 = |a: u64, b: u64| (a | b) - (((a ^ b) >> 1) & 0x7f7f_7f7f_7f7f_7f7f);
    let m16 = |a: [u8; 16], b: [u8; 16]| core::array::from_fn(|i| ((a[i] as u16 + b[i] as u16 + 1) >> 1) as u8);
    match w {
        4 => go::<u32>(p, s, d, w, h, avg.then_some(m4)),
        8 => go::<u64>(p, s, d, w, h, avg.then_some(m8)),
        _ => go::<[u8; 16]>(p, s, d, w, h, avg.then_some(m16)),
    }
}

/// Un passaggio del filtro: `st` è il passo fra i punti (1 in orizzontale, la riga in verticale), `p` il primo degli 8.
#[allow(clippy::too_many_arguments)]
unsafe fn tap(p: *const u8, s: usize, d: Dst, w: usize, h: usize, st: usize, f: &Taps, avg: bool) {
    #[cfg(target_arch = "x86_64")]
    if crate::avx2() {
        return x86::tap(p, s, d, w, h, st, f, avg);
    }
    let k = f.map(V::all);
    for y in 0..h {
        let (p, d) = (p.add(y * s), d.p.add(y * d.s));
        for x in (0..w).step_by(8) {
            let (p, d) = (p.add(x), d.add(x));
            let t = |i: usize| V::load8(p.add(i * st)).mul(k[i]);
            // I sei pesi piccoli non traboccano mai; i due grandi, positivi, si sommano per ultimi e saturano.
            let v = t(0).add(t(1)).add(t(2)).add(t(5)).add(t(6)).add(t(7));
            let mut v = v.adds(t(3)).adds(t(4)).adds(V::all(64)).shr::<7>();
            if avg {
                let o = if w == 4 { V::load4(d) } else { V::load8(d) };
                v = v.max(V::all(0)).min(V::all(255)).add(o).add(V::all(1)).shr::<1>();
            }
            if w == 4 {
                v.store4(d)
            } else {
                v.store8(d)
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unused_unsafe)]
mod x86 {
    use super::{Dst, Taps};
    use core::arch::x86_64::*;

    /// Come `tap`, 32 pixel alla volta: prodotti fra byte a coppie di punti vicini.
    #[target_feature(enable = "avx2")]
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn tap(p: *const u8, s: usize, d: Dst, w: usize, h: usize, st: usize, f: &Taps, avg: bool) {
        let c = |i: usize| (f[2 * i] as u8 as i16) | f[2 * i + 1] << 8;
        // Le coppie esterne sono piccole; fra le due interne prima la minore, così satura solo se satura il totale.
        macro_rules! sum {
            ($a:expr, $madd:ident, $add:ident, $adds:ident, $min:ident, $max:ident, $sra:ident, $k:ident, $r:ident) => {{
                let [a, b, c, d] = $a;
                let (a, b, c, d) = ($madd(a, $k[0]), $madd(b, $k[1]), $madd(c, $k[2]), $madd(d, $k[3]));
                let v = $adds($adds($add(a, d), $min(b, c)), $max(b, c));
                $sra::<7>($adds(v, $r))
            }};
        }
        if w >= 32 {
            let k = [0, 1, 2, 3].map(|i| _mm256_set1_epi16(c(i)));
            let r = _mm256_set1_epi16(64);
            for y in 0..h {
                let (p, d) = (p.add(y * s), d.p.add(y * d.s));
                for x in (0..w).step_by(32) {
                    let (p, d) = (p.add(x), d.add(x).cast::<__m256i>());
                    let l = |i: usize| _mm256_loadu_si256(p.add(i * st).cast());
                    let v: [__m256i; 8] = [l(0), l(1), l(2), l(3), l(4), l(5), l(6), l(7)];
                    let lo = [0, 2, 4, 6].map(|i| _mm256_unpacklo_epi8(v[i], v[i + 1]));
                    let hi = [0, 2, 4, 6].map(|i| _mm256_unpackhi_epi8(v[i], v[i + 1]));
                    let lo = sum!(lo, _mm256_maddubs_epi16, _mm256_add_epi16, _mm256_adds_epi16, _mm256_min_epi16, _mm256_max_epi16, _mm256_srai_epi16, k, r);
                    let hi = sum!(hi, _mm256_maddubs_epi16, _mm256_add_epi16, _mm256_adds_epi16, _mm256_min_epi16, _mm256_max_epi16, _mm256_srai_epi16, k, r);
                    let mut v = _mm256_packus_epi16(lo, hi);
                    if avg {
                        v = _mm256_avg_epu8(v, _mm256_loadu_si256(d));
                    }
                    _mm256_storeu_si256(d, v);
                }
            }
            return;
        }
        let k = [0, 1, 2, 3].map(|i| _mm_set1_epi16(c(i)));
        let r = _mm_set1_epi16(64);
        for y in 0..h {
            let (p, d) = (p.add(y * s), d.p.add(y * d.s));
            if w == 16 {
                let l = |i: usize| _mm_loadu_si128(p.add(i * st).cast());
                let v: [__m128i; 8] = [l(0), l(1), l(2), l(3), l(4), l(5), l(6), l(7)];
                let lo = [0, 2, 4, 6].map(|i| _mm_unpacklo_epi8(v[i], v[i + 1]));
                let hi = [0, 2, 4, 6].map(|i| _mm_unpackhi_epi8(v[i], v[i + 1]));
                let lo = sum!(lo, _mm_maddubs_epi16, _mm_add_epi16, _mm_adds_epi16, _mm_min_epi16, _mm_max_epi16, _mm_srai_epi16, k, r);
                let hi = sum!(hi, _mm_maddubs_epi16, _mm_add_epi16, _mm_adds_epi16, _mm_min_epi16, _mm_max_epi16, _mm_srai_epi16, k, r);
                let mut v = _mm_packus_epi16(lo, hi);
                if avg {
                    v = _mm_avg_epu8(v, _mm_loadu_si128(d.cast()));
                }
                _mm_storeu_si128(d.cast(), v);
                continue;
            }
            let l = |i: usize| _mm_loadl_epi64(p.add(i * st).cast());
            let v = [_mm_unpacklo_epi8(l(0), l(1)), _mm_unpacklo_epi8(l(2), l(3)), _mm_unpacklo_epi8(l(4), l(5)), _mm_unpacklo_epi8(l(6), l(7))];
            let v = sum!(v, _mm_maddubs_epi16, _mm_add_epi16, _mm_adds_epi16, _mm_min_epi16, _mm_max_epi16, _mm_srai_epi16, k, r);
            let mut v = _mm_packus_epi16(v, v);
            if w == 4 {
                let d = d.cast::<i32>();
                if avg {
                    v = _mm_avg_epu8(v, _mm_cvtsi32_si128(d.read_unaligned()));
                }
                d.write_unaligned(_mm_cvtsi128_si32(v));
            } else {
                if avg {
                    v = _mm_avg_epu8(v, _mm_loadl_epi64(d.cast()));
                }
                _mm_storel_epi64(d.cast(), v);
            }
        }
    }
}
