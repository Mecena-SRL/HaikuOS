//! Le istruzioni SSE2 che servono a `simd`, coi vettori di WebAssembly: nelle pagine web gira lo stesso codice di x86-64.
//! Ognuna si chiama come in `core::arch::x86_64` e fa lo stesso conto.

use core::arch::wasm32::*;
pub use core::arch::wasm32::{
    i16x8_add as _mm_add_epi16, i16x8_add_sat as _mm_adds_epi16, i16x8_gt as _mm_cmpgt_epi16, i16x8_max as _mm_max_epi16, i16x8_min as _mm_min_epi16,
    i16x8_mul as _mm_mullo_epi16, i16x8_narrow_i32x4 as _mm_packs_epi32, i16x8_splat as _mm_set1_epi16, i16x8_sub as _mm_sub_epi16, i32x4_add as _mm_add_epi32,
    i32x4_dot_i16x8 as _mm_madd_epi16, i32x4_splat as _mm_set1_epi32, i32x4_sub as _mm_sub_epi32, i8x16_bitmask as _mm_movemask_epi8,
    u16x8_add_sat as _mm_adds_epu16, u16x8_sub_sat as _mm_subs_epu16, u8x16_narrow_i16x8 as _mm_packus_epi16, v128 as __m128i, v128_and as _mm_and_si128,
    v128_load as _mm_loadu_si128, v128_load64_zero as _mm_loadl_epi64, v128_or as _mm_or_si128, v128_store as _mm_storeu_si128,
};

macro_rules! due {
    ($($nome:ident($a:ident, $b:ident) $conto:expr;)*) => { $(#[inline(always)] pub fn $nome($a: v128, $b: v128) -> v128 { $conto })* };
}
due! {
    _mm_unpacklo_epi8(a, b) i8x16_shuffle::<0, 16, 1, 17, 2, 18, 3, 19, 4, 20, 5, 21, 6, 22, 7, 23>(a, b);
    _mm_unpackhi_epi8(a, b) i8x16_shuffle::<8, 24, 9, 25, 10, 26, 11, 27, 12, 28, 13, 29, 14, 30, 15, 31>(a, b);
    _mm_unpacklo_epi16(a, b) i16x8_shuffle::<0, 8, 1, 9, 2, 10, 3, 11>(a, b);
    _mm_unpackhi_epi16(a, b) i16x8_shuffle::<4, 12, 5, 13, 6, 14, 7, 15>(a, b);
    _mm_unpacklo_epi32(a, b) i32x4_shuffle::<0, 4, 1, 5>(a, b);
    _mm_unpackhi_epi32(a, b) i32x4_shuffle::<2, 6, 3, 7>(a, b);
    _mm_unpacklo_epi64(a, b) i64x2_shuffle::<0, 2>(a, b);
    _mm_unpackhi_epi64(a, b) i64x2_shuffle::<1, 3>(a, b);
    _mm_mulhi_epi16(a, b) i16x8_shuffle::<1, 3, 5, 7, 9, 11, 13, 15>(i32x4_extmul_low_i16x8(a, b), i32x4_extmul_high_i16x8(a, b));
    _mm_mulhi_epu16(a, b) i16x8_shuffle::<1, 3, 5, 7, 9, 11, 13, 15>(u32x4_extmul_low_u16x8(a, b), u32x4_extmul_high_u16x8(a, b));
    _mm_andnot_si128(a, b) v128_andnot(b, a);
}

macro_rules! uno {
    ($($nome:ident $(<$n:ident>)? ($a:ident) $conto:expr;)*) => { $(#[inline(always)] pub fn $nome$(<const $n: i32>)?($a: v128) -> v128 { $conto })* };
}
uno! {
    _mm_srai_epi16<N>(a) i16x8_shr(a, N as u32);
    _mm_slli_epi16<N>(a) i16x8_shl(a, N as u32);
    _mm_srli_epi16<N>(a) u16x8_shr(a, N as u32);
    _mm_srai_epi32<N>(a) i32x4_shr(a, N as u32);
    _mm_castsi128_pd(a) a;
    _mm_castpd_si128(a) a;
    _mm_castsi128_ps(a) a;
    _mm_castps_si128(a) a;
}

/// Solo per 0xFF: l'ultimo numero della prima metà, quattro volte.
#[inline(always)]
pub fn _mm_shufflelo_epi16<const M: i32>(a: v128) -> v128 {
    const { assert!(M == 0xFF) };
    i16x8_shuffle::<3, 3, 3, 3, 4, 5, 6, 7>(a, a)
}
/// Solo per 0xFF: l'ultimo numero della seconda metà, quattro volte.
#[inline(always)]
pub fn _mm_shufflehi_epi16<const M: i32>(a: v128) -> v128 {
    const { assert!(M == 0xFF) };
    i16x8_shuffle::<0, 1, 2, 3, 7, 7, 7, 7>(a, a)
}
/// Solo per 0x88 e 0xDD: i pari e i dispari.
#[inline(always)]
pub fn _mm_shuffle_ps<const M: i32>(a: v128, b: v128) -> v128 {
    const { assert!(M == 0x88 || M == 0xDD) };
    if M == 0x88 { i32x4_shuffle::<0, 2, 4, 6>(a, b) } else { i32x4_shuffle::<1, 3, 5, 7>(a, b) }
}
/// Solo per 8: la seconda metà.
#[inline(always)]
pub fn _mm_srli_si128<const N: i32>(a: v128) -> v128 {
    const { assert!(N == 8) };
    i64x2_shuffle::<1, 2>(a, i64x2_splat(0))
}
#[inline(always)]
pub fn _mm_setzero_si128() -> v128 {
    i32x4_splat(0)
}
#[inline(always)]
pub fn _mm_cvtsi32_si128(a: i32) -> v128 {
    i32x4(a, 0, 0, 0)
}
#[inline(always)]
pub fn _mm_cvtsi128_si32(a: v128) -> i32 {
    i32x4_extract_lane::<0>(a)
}
#[inline(always)]
pub unsafe fn _mm_storel_epi64(p: *mut u64, a: v128) {
    v128_store64_lane::<0>(a, p)
}
#[inline(always)]
pub unsafe fn _mm_storeh_pd(p: *mut u64, a: v128) {
    v128_store64_lane::<1>(a, p)
}
#[inline(always)]
pub unsafe fn _mm_loadh_pd(a: v128, p: *const u64) -> v128 {
    v128_load64_lane::<1>(a, p)
}
