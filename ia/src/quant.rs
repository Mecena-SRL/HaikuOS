//! Prodotto fra una riga di pesi compressi (Q4_K, Q5_K, Q6_K, Q8_0) e un vettore. Il vettore si porta a 8 bit
//! ([`Q8`]) e il conto è intero: 32 pesi per volta, gli stessi numeri con o senza AVX2.
use alloc::{vec, vec::Vec};

pub const F32: u32 = 0;
pub const Q8_0: u32 = 8;
pub const Q4_K: u32 = 12;
pub const Q5_K: u32 = 13;
pub const Q6_K: u32 = 14;

/// Pesi per blocco e byte per blocco.
fn shape(kind: u32) -> Option<(usize, usize)> {
    Some(match kind {
        F32 => (1, 4),
        Q8_0 => (32, 34),
        Q4_K => (256, 144),
        Q5_K => (256, 176),
        Q6_K => (256, 210),
        _ => return None,
    })
}
pub fn row_bytes(kind: u32, cols: usize) -> Option<usize> {
    let (n, b) = shape(kind)?;
    (cols % n == 0).then(|| cols / n * b)
}

/// Vettore a 8 bit: una scala ogni 256 numeri, la somma ogni 16 (serve a togliere il minimo dei pesi).
pub struct Q8 {
    q: Vec<i8>,
    scale: Vec<f32>,
    sum: Vec<i32>,
}

impl Q8 {
    pub fn new(x: &[f32]) -> Self {
        let mut r = Q8 { q: vec![0; x.len()], scale: vec![0.0; x.len().div_ceil(256)], sum: vec![0; x.len().div_ceil(16)] };
        for (i, c) in x.chunks(256).enumerate() {
            let max = c.iter().fold(0f32, |m, v| m.max(v.abs()));
            let (s, inv) = if max > 0.0 { (max / 127.0, 127.0 / max) } else { (0.0, 0.0) };
            r.scale[i] = s;
            for (j, v) in c.iter().enumerate() {
                let q = libm::roundf(v * inv) as i8;
                r.q[i * 256 + j] = q;
                r.sum[i * 16 + j / 16] += q as i32;
            }
        }
        r
    }
}

pub fn f16(h: u16) -> f32 {
    let (s, e, m) = ((h as u32 & 0x8000) << 16, (h >> 10) as u32 & 31, h as u32 & 0x3ff);
    f32::from_bits(match e {
        0 => return f32::from_bits(s) + if s != 0 { -1.0 } else { 1.0 } * m as f32 / 16_777_216.0,
        31 => s | 0x7f80_0000 | m << 13,
        _ => s | (e + 112) << 23 | m << 13,
    })
}
fn half(b: &[u8], at: usize) -> f32 {
    f16(u16::from_le_bytes([b[at], b[at + 1]]))
}

/// 32 byte di pesi: con AVX2 un registro, senza un array. Le stesse operazioni, gli stessi numeri.
trait V: Copy {
    fn load(b: &[u8]) -> Self;
    /// `(v >> shift) & mask`, byte per byte.
    fn field(self, shift: u32, mask: u8) -> Self;
    /// Aggiunge `high` dove il byte ha il bit `bit`.
    fn flag(self, of: Self, bit: u8, high: u8) -> Self;
    /// `self | (high << 4)`, con `high` sotto 4.
    fn over(self, high: Self) -> Self;
    /// Somma tenuta larga: si chiude una volta per blocco.
    type Sum: Copy + Default;
    /// Aggiunge scala·(u·x) sulle due metà da 16.
    fn dot(self, x: &[i8], s: [i32; 2], sum: &mut Self::Sum);
    fn total(sum: Self::Sum) -> i32;
    /// Come [`V::dot`] ma i pesi hanno il segno (Q8_0).
    fn signed(self, x: &[i8]) -> i32;
    fn store(self) -> [u8; 32];
}

impl V for [u8; 32] {
    fn load(b: &[u8]) -> Self {
        core::array::from_fn(|i| b[i])
    }
    fn field(self, shift: u32, mask: u8) -> Self {
        self.map(|v| (v >> shift) & mask)
    }
    fn flag(self, of: Self, bit: u8, high: u8) -> Self {
        core::array::from_fn(|i| self[i] | if of[i] & bit != 0 { high } else { 0 })
    }
    fn over(self, high: Self) -> Self {
        core::array::from_fn(|i| self[i] | high[i] << 4)
    }
    type Sum = i32;
    fn dot(self, x: &[i8], s: [i32; 2], sum: &mut i32) {
        let half = |k: usize| (k * 16..k * 16 + 16).map(|i| self[i] as i32 * x[i] as i32).sum::<i32>();
        *sum += s[0] * half(0) + s[1] * half(1);
    }
    fn total(sum: i32) -> i32 {
        sum
    }
    fn signed(self, x: &[i8]) -> i32 {
        self.iter().zip(x).map(|(&w, &x)| w as i8 as i32 * x as i32).sum()
    }
    fn store(self) -> [u8; 32] {
        self
    }
}

/// Solo dentro `row_avx2`: ogni funzione è `inline(always)` e il processore ha AVX2.
#[cfg(target_arch = "x86_64")]
mod wide {
    use core::arch::x86_64::*;
    #[derive(Clone, Copy)]
    pub struct W(__m256i);
    #[derive(Clone, Copy)]
    pub struct Acc(__m256i);
    impl Default for Acc {
        #[inline(always)]
        fn default() -> Acc {
            // SAFETY: tutti zeri è un registro valido.
            Acc(unsafe { core::mem::zeroed() })
        }
    }

    /// # Safety
    /// Serve AVX2.
    #[inline(always)]
    unsafe fn sum(p: __m256i) -> i32 {
        unsafe {
            let q = _mm_add_epi32(_mm256_castsi256_si128(p), _mm256_extracti128_si256(p, 1));
            let q = _mm_add_epi32(q, _mm_shuffle_epi32(q, 0x4e));
            _mm_cvtsi128_si32(_mm_add_epi32(q, _mm_shuffle_epi32(q, 0xb1)))
        }
    }

    // SAFETY (tutto il blocco): `W` si usa solo sotto `target_feature(avx2)`.
    impl super::V for W {
        #[inline(always)]
        fn load(b: &[u8]) -> Self {
            W(unsafe { _mm256_loadu_si256(b[..32].as_ptr().cast()) })
        }
        #[inline(always)]
        fn field(self, shift: u32, mask: u8) -> Self {
            unsafe { W(_mm256_and_si256(_mm256_srl_epi16(self.0, _mm_cvtsi32_si128(shift as i32)), _mm256_set1_epi8(mask as i8))) }
        }
        #[inline(always)]
        fn flag(self, of: Self, bit: u8, high: u8) -> Self {
            unsafe {
                let b = _mm256_set1_epi8(bit as i8);
                let on = _mm256_cmpeq_epi8(_mm256_and_si256(of.0, b), b);
                W(_mm256_or_si256(self.0, _mm256_and_si256(on, _mm256_set1_epi8(high as i8))))
            }
        }
        #[inline(always)]
        fn over(self, high: Self) -> Self {
            unsafe { W(_mm256_or_si256(self.0, _mm256_slli_epi16(high.0, 4))) }
        }
        type Sum = Acc;
        #[inline(always)]
        fn dot(self, x: &[i8], s: [i32; 2], acc: &mut Acc) {
            unsafe {
                let p = _mm256_madd_epi16(_mm256_maddubs_epi16(self.0, Self::load_i(x)), _mm256_set1_epi16(1));
                let w = _mm256_setr_epi32(s[0], s[0], s[0], s[0], s[1], s[1], s[1], s[1]);
                let p = _mm256_mullo_epi32(p, w);
                acc.0 = _mm256_add_epi32(acc.0, p);
            }
        }
        #[inline(always)]
        fn total(acc: Acc) -> i32 {
            unsafe { sum(acc.0) }
        }
        #[inline(always)]
        fn signed(self, x: &[i8]) -> i32 {
            unsafe {
                // Il prodotto vuole un fattore senza segno: il segno dei pesi passa su `x`.
                let y = _mm256_sign_epi8(Self::load_i(x), self.0);
                sum(_mm256_madd_epi16(_mm256_maddubs_epi16(_mm256_abs_epi8(self.0), y), _mm256_set1_epi16(1)))
            }
        }
        #[inline(always)]
        fn store(self) -> [u8; 32] {
            let mut a = [0; 32];
            unsafe { _mm256_storeu_si256(a.as_mut_ptr().cast(), self.0) };
            a
        }
    }
    impl W {
        #[inline(always)]
        fn load_i(x: &[i8]) -> __m256i {
            unsafe { _mm256_loadu_si256(x[..32].as_ptr().cast()) }
        }
    }
}

/// Un blocco aperto: otto pezzi da 32 pesi senza segno, con scala e minimo per le due metà di ognuno.
struct Block<T> {
    u: [T; 8],
    scale: [[i32; 2]; 8],
    min: [[i32; 2]; 8],
    /// Moltiplicatori della scala e del minimo.
    d: f32,
    dmin: f32,
}

// Niente chiusure qui: non erediterebbero AVX2 e ogni istruzione diventerebbe una chiamata.
#[inline(always)]
fn open<T: V>(kind: u32, b: &[u8]) -> Block<T> {
    let mut o = Block { u: [T::load(b); 8], scale: [[0; 2]; 8], min: [[0; 2]; 8], d: 0.0, dmin: 0.0 };
    if kind == Q6_K {
        let (ql, qh, sc) = (&b[0..128], &b[128..192], &b[192..208]);
        for h in 0..2 {
            let (a, b, c) = (T::load(&ql[h * 64..]), T::load(&ql[h * 64 + 32..]), T::load(&qh[h * 32..]));
            for part in 0..4 {
                let low = if part & 1 == 0 { a } else { b }.field(4 * (part as u32 >> 1), 15);
                let n = h * 4 + part;
                o.u[n] = low.over(c.field(2 * part as u32, 3));
                o.scale[n] = [sc[h * 8 + 2 * part] as i8 as i32, sc[h * 8 + 2 * part + 1] as i8 as i32];
                o.min[n] = [32 * o.scale[n][0], 32 * o.scale[n][1]];
            }
        }
        (o.d, o.dmin) = (half(b, 208), half(b, 208));
        return o;
    }
    let sc = &b[4..16];
    let (qh, qs) = if kind == Q5_K { (&b[16..48], &b[48..176]) } else { (&b[16..16], &b[16..144]) };
    for n in 0..8 {
        let (scale, min) = if n < 4 {
            (sc[n] & 63, sc[n + 4] & 63)
        } else {
            ((sc[n + 4] & 15) | (sc[n - 4] >> 6) << 4, (sc[n + 4] >> 4) | (sc[n] >> 6) << 4)
        };
        let mut u = T::load(&qs[n / 2 * 32..]).field(4 * (n as u32 & 1), 15);
        if kind == Q5_K {
            u = u.flag(T::load(qh), 1 << (2 * (n / 2) + (n & 1)), 16);
        }
        (o.u[n], o.scale[n], o.min[n]) = (u, [scale as i32; 2], [min as i32; 2]);
    }
    (o.d, o.dmin) = (half(b, 0), half(b, 2));
    o
}

#[inline(always)]
fn row<T: V>(kind: u32, w: &[u8], x: &Q8) -> f32 {
    let mut total = 0.0;
    if kind == Q8_0 {
        for (i, b) in w.chunks_exact(34).enumerate() {
            total += half(b, 0) * x.scale[i / 8] * T::load(&b[2..]).signed(&x.q[i * 32..]) as f32;
        }
        return total;
    }
    let (_, len) = shape(kind).unwrap_or((256, 1));
    for (i, b) in w.chunks_exact(len).enumerate() {
        let (mut s, mut m) = (T::Sum::default(), 0i32);
        let o = open::<T>(kind, b);
        for n in 0..8 {
            let at = i * 256 + n * 32;
            o.u[n].dot(&x.q[at..], o.scale[n], &mut s);
            m += o.min[n][0] * x.sum[at / 16] + o.min[n][1] * x.sum[at / 16 + 1];
        }
        total += (o.d * T::total(s) as f32 - o.dmin * m as f32) * x.scale[i];
    }
    total
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn row_avx2(kind: u32, w: &[u8], x: &Q8) -> f32 {
    row::<wide::W>(kind, w, x)
}

/// Riga di pesi per vettore. `x` è lungo quanto la riga.
pub fn dot(kind: u32, w: &[u8], x: &Q8) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if haiku_gpu::jit::Level::here() >= haiku_gpu::jit::Level::Avx2 {
        // SAFETY: il processore ha AVX2 e FMA.
        return unsafe { row_avx2(kind, w, x) };
    }
    row::<[u8; 32]>(kind, w, x)
}

/// I pesi di una riga in virgola mobile (per le righe che si leggono intere).
pub fn expand(kind: u32, w: &[u8], out: &mut [f32]) {
    match kind {
        F32 => out.iter_mut().zip(w.chunks_exact(4)).for_each(|(o, b)| *o = f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        Q8_0 => out.chunks_mut(32).zip(w.chunks_exact(34)).for_each(|(o, b)| o.iter_mut().zip(&b[2..]).for_each(|(o, &q)| *o = half(b, 0) * q as i8 as f32)),
        _ => {
            let len = shape(kind).map_or(1, |s| s.1);
            for (o, b) in out.chunks_mut(256).zip(w.chunks_exact(len)) {
                let mut raw = [0i32; 256];
                let mut min = [0i32; 256];
                let k = open::<[u8; 32]>(kind, b);
                for (n, u) in k.u.iter().enumerate() {
                    for (l, u) in u.store().into_iter().enumerate() {
                        raw[n * 32 + l] = u as i32 * k.scale[n][l / 16];
                        min[n * 32 + l] = k.min[n][l / 16];
                    }
                }
                for l in 0..256 {
                    o[l] = k.d * raw[l] as f32 - k.dmin * min[l] as f32;
                }
            }
        }
    }
}
