//! Copiare, riempire e confrontare byte con SSE2. Il kernel x86-64 le dà al compilatore (`memcpy`, `memset`…) al
//! posto delle sue, che avviano `rep movs` anche per pochi byte: decine di cicli ogni volta. I cicli sono in
//! assembly, se no il compilatore li riscrive come chiamate a sé stessi.
use core::arch::{asm, x86_64::*};

/// Copia i pezzi agli indici dati: prima li legge tutti (nei registri), poi li scrive, quindi possono sovrapporsi.
macro_rules! parts {
    ($t:ty, $d:ident, $s:ident, $($v:ident $i:expr),+) => {{
        $(let $v = $s.add($i).cast::<$t>().read_unaligned();)+
        $($d.add($i).cast::<$t>().write_unaligned($v);)+
    }};
}
/// Scrive `$v` agli indici dati.
macro_rules! fill {
    ($d:ident, $v:expr, $($i:expr),+) => {{ $(core::ptr::write_unaligned($d.add($i).cast(), $v);)+ }};
}

/// `n` byte da `s` a `d`, anche se le due aree si sovrappongono.
///
/// # Safety
/// `s` si legge e `d` si scrive per `n` byte.
#[inline(always)]
pub unsafe fn copy(d: *mut u8, s: *const u8, n: usize) {
    if n > 128 {
        copy_long(d, s, n)
    } else if n > 64 {
        parts!(__m128i, d, s, a 0, b 16, c 32, e 48, f n - 64, g n - 48, h n - 32, k n - 16)
    } else if n > 32 {
        parts!(__m128i, d, s, a 0, b 16, c n - 32, e n - 16)
    } else if n >= 16 {
        parts!(__m128i, d, s, a 0, b n - 16)
    } else if n >= 8 {
        parts!(u64, d, s, a 0, b n - 8)
    } else if n >= 4 {
        parts!(u32, d, s, a 0, b n - 4)
    } else if n >= 2 {
        parts!(u16, d, s, a 0, b n - 2)
    } else if n == 1 {
        *d = *s
    }
}

/// Più di 128 byte: i due estremi si leggono prima, in mezzo blocchi da 64 con la destinazione allineata.
#[inline(never)]
unsafe fn copy_long(d: *mut u8, s: *const u8, n: usize) {
    let l = |i: usize| _mm_loadu_si128(s.add(i).cast());
    let w = |i: usize, v| _mm_storeu_si128(d.add(i).cast(), v);
    if (d as usize).wrapping_sub(s as usize) >= n {
        // Dal primo byte: `d` sta prima di `s`, o le aree sono staccate. `rep movsq` no: se `s` e `d` non sono
        // allineate fra loro va quattro volte più piano, se lo sono guadagna solo in cache L1.
        let (head, t0, t1, t2, t3) = (l(0), l(n - 64), l(n - 48), l(n - 32), l(n - 16));
        asm!(
            "2: movups {a}, [{s} + {i}]", "movups {b}, [{s} + {i} + 16]", "movups {c}, [{s} + {i} + 32]", "movups {e}, [{s} + {i} + 48]",
            "movaps [{d} + {i}], {a}", "movaps [{d} + {i} + 16], {b}", "movaps [{d} + {i} + 32], {c}", "movaps [{d} + {i} + 48], {e}",
            "add {i}, 64", "cmp {i}, {end}", "jb 2b", // al più 64 restano alla coda
            s = in(reg) s, d = in(reg) d, i = inout(reg) 16 - (d as usize & 15) => _, end = in(reg) n - 64,
            a = out(xmm_reg) _, b = out(xmm_reg) _, c = out(xmm_reg) _, e = out(xmm_reg) _, options(nostack),
        );
        w(0, head);
        (w(n - 64, t0), w(n - 48, t1), w(n - 32, t2), w(n - 16, t3));
    } else {
        let (h0, h1, h2, h3, tail) = (l(0), l(16), l(32), l(48), l(n - 16));
        asm!(
            "2: movups {a}, [{s} + {i} - 16]", "movups {b}, [{s} + {i} - 32]", "movups {c}, [{s} + {i} - 48]", "movups {e}, [{s} + {i} - 64]",
            "movaps [{d} + {i} - 16], {a}", "movaps [{d} + {i} - 32], {b}", "movaps [{d} + {i} - 48], {c}", "movaps [{d} + {i} - 64], {e}",
            "sub {i}, 64", "cmp {i}, 64", "ja 2b", // al più 64 restano alla testa
            s = in(reg) s, d = in(reg) d, i = inout(reg) n - (d as usize + n & 15) => _,
            a = out(xmm_reg) _, b = out(xmm_reg) _, c = out(xmm_reg) _, e = out(xmm_reg) _, options(nostack),
        );
        w(n - 16, tail);
        (w(0, h0), w(16, h1), w(32, h2), w(48, h3));
    }
}

/// `n` byte uguali a `c`.
///
/// # Safety
/// `d` si scrive per `n` byte.
#[inline(always)]
pub unsafe fn set(d: *mut u8, c: u8, n: usize) {
    let q = c as u64 * 0x0101_0101_0101_0101;
    let v = _mm_set1_epi64x(q as i64);
    if n > 128 {
        set_long(d, v, n)
    } else if n > 64 {
        fill!(d, v, 0, 16, 32, 48, n - 64, n - 48, n - 32, n - 16)
    } else if n > 32 {
        fill!(d, v, 0, 16, n - 32, n - 16)
    } else if n >= 16 {
        fill!(d, v, 0, n - 16)
    } else if n >= 8 {
        fill!(d, q, 0, n - 8)
    } else if n >= 4 {
        fill!(d, q as u32, 0, n - 4)
    } else if n >= 2 {
        fill!(d, q as u16, 0, n - 2)
    } else if n == 1 {
        *d = c
    }
}

#[inline(never)]
unsafe fn set_long(d: *mut u8, v: __m128i, n: usize) {
    let k = 16 - (d as usize & 15);
    fill!(d, v, 0, n - 64, n - 48, n - 32, n - 16);
    if n >= 2048 {
        // Qui il processore da solo vince: scrive linee di cache intere.
        asm!("rep stosq", inout("rcx") (n - k) / 8 => _, inout("rdi") d.add(k) => _, in("rax") _mm_cvtsi128_si64(v), options(nostack, preserves_flags));
    } else {
        asm!(
            "2: movaps [{d} + {i}], {v}", "movaps [{d} + {i} + 16], {v}", "movaps [{d} + {i} + 32], {v}", "movaps [{d} + {i} + 48], {v}",
            "add {i}, 64", "cmp {i}, {end}", "jb 2b",
            d = in(reg) d, i = inout(reg) k => _, end = in(reg) n - 64, v = in(xmm_reg) v, options(nostack),
        );
    }
}

/// Il primo byte diverso decide: negativo, zero o positivo.
///
/// # Safety
/// `a` e `b` si leggono per `n` byte.
#[inline(always)]
pub unsafe fn cmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    /// Primo e ultimo pezzo come numeri, il byte più importante per primo: si confrontano in un colpo.
    macro_rules! two {
        ($t:ty) => {{
            let at = |p: *const u8, i: usize| <$t>::from_be(p.add(i).cast::<$t>().read_unaligned());
            let e = n - size_of::<$t>();
            (at(a, 0), at(a, e)).cmp(&(at(b, 0), at(b, e))) as i32
        }};
    }
    if n > 16 {
        cmp_long(a, b, n)
    } else if n >= 8 {
        two!(u64)
    } else if n >= 4 {
        two!(u32)
    } else if n >= 2 {
        two!(u16)
    } else if n == 1 {
        *a as i32 - *b as i32
    } else {
        0
    }
}

#[inline(never)]
unsafe fn cmp_long(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    loop {
        let eq = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(a.add(i).cast()), _mm_loadu_si128(b.add(i).cast())));
        if eq != 0xFFFF {
            i += (!eq).trailing_zeros() as usize;
            return *a.add(i) as i32 - *b.add(i) as i32;
        }
        if i == n - 16 {
            return 0;
        }
        i = (i + 16).min(n - 16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize) -> Vec<u8> {
        (0..n as u32).map(|i| (i.wrapping_mul(2654435761) >> 21) as u8).collect()
    }

    #[test]
    fn come_quelle_di_serie() {
        let src = noise(9000);
        for n in (0..=300).chain([511, 1024, 2047, 2048, 2049, 4095, 4111, 8000]) {
            for (so, d_o) in [(0, 0), (1, 0), (0, 1), (3, 13), (17, 5), (15, 15), (64, 31)] {
                let mut want = vec![0xEE; n + 96];
                let mut got = want.clone();
                want[d_o..d_o + n].copy_from_slice(&src[so..so + n]);
                unsafe { copy(got.as_mut_ptr().add(d_o), src.as_ptr().add(so), n) };
                assert!(got == want, "copia {n} {so} {d_o}");
                want[d_o..d_o + n].fill(0x5A);
                unsafe { set(got.as_mut_ptr().add(d_o), 0x5A, n) };
                assert!(got == want, "riempi {n} {d_o}");
            }
        }
    }

    #[test]
    fn aree_sovrapposte() {
        for n in (1..=200).chain([255, 700, 2048, 2100, 5000]) {
            for by in [1, 2, 7, 8, 15, 16, 17, 33, 63, 64, 65, 130, 1000] {
                for (s, d) in [(0, by), (by, 0), (5, by + 5), (by + 5, 5)] {
                    let mut want = noise(n + by + 8);
                    let mut got = want.clone();
                    want.copy_within(s..s + n, d);
                    unsafe { copy(got.as_mut_ptr().add(d), got.as_ptr().add(s), n) };
                    assert!(got == want, "{n} byte da {s} a {d}");
                }
            }
        }
    }

    #[test]
    fn confronto() {
        for n in 0..140 {
            let a = noise(n + 3);
            assert_eq!(unsafe { cmp(a.as_ptr().add(3), a[3..].to_vec().as_ptr(), n) }, 0);
            for i in 0..n {
                for v in [0, 1, 127, 128, 255] {
                    let (mut b, x) = (a[3..].to_vec(), &a[3..]);
                    b[i] = v;
                    if n > i + 1 {
                        b[n - 1] ^= 0x80; // una differenza dopo la prima non conta
                    }
                    assert_eq!(unsafe { cmp(x.as_ptr(), b.as_ptr(), n) }.signum(), x.cmp(&b[..]) as i32, "{n} {i} {v}");
                }
            }
        }
    }
}
