//! Otto interi a 16 bit per volta: SSE2 su x86-64 (e in WebAssembly, vedi `sse`), NEON su AArch64, ciclo semplice altrove. È
//! tutto quello che serve a trasformate, filtri e predizioni, che così si scrivono una volta sola e danno gli stessi bit
//! ovunque. Lo usa anche `hdraw`: otto numeri sono due pixel.

pub use imp::V;

/// Il processore ha i vettori. Se no [`V`] sono otto numeri qualunque, e conviene un numero per volta.
pub const VETTORI: bool = cfg!(any(target_arch = "x86_64", target_feature = "neon", target_feature = "simd128"));

#[cfg(any(target_arch = "x86_64", target_feature = "simd128"))]
#[allow(unused_unsafe)]
mod imp {
    #[cfg(not(target_arch = "x86_64"))]
    use crate::sse::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub struct V(pub __m128i);

    // SAFETY (tutto il modulo): SSE2 c'è su ogni x86-64; le letture e scritture da puntatore le garantisce chi chiama.
    impl V {
        #[inline(always)]
        pub fn all(x: i16) -> V {
            unsafe { V(_mm_set1_epi16(x)) }
        }
        #[inline(always)]
        pub fn load(s: &[i16; 8]) -> V {
            unsafe { V(_mm_loadu_si128(s.as_ptr().cast())) }
        }
        #[inline(always)]
        pub fn save(self, s: &mut [i16; 8]) {
            unsafe { _mm_storeu_si128(s.as_mut_ptr().cast(), self.0) }
        }
        #[inline(always)]
        pub unsafe fn load8(p: *const u8) -> V {
            V(_mm_unpacklo_epi8(_mm_loadl_epi64(p.cast()), _mm_setzero_si128()))
        }
        #[inline(always)]
        pub unsafe fn load4(p: *const u8) -> V {
            V(_mm_unpacklo_epi8(_mm_cvtsi32_si128(p.cast::<i32>().read_unaligned()), _mm_setzero_si128()))
        }
        #[inline(always)]
        pub unsafe fn store8(self, p: *mut u8) {
            _mm_storel_epi64(p.cast(), _mm_packus_epi16(self.0, self.0))
        }
        /// Sedici byte, otto per parte.
        #[inline(always)]
        pub unsafe fn load16(p: *const u8) -> [V; 2] {
            let (v, z) = (_mm_loadu_si128(p.cast()), _mm_setzero_si128());
            [V(_mm_unpacklo_epi8(v, z)), V(_mm_unpackhi_epi8(v, z))]
        }
        #[inline(always)]
        pub unsafe fn store16([a, b]: [V; 2], p: *mut u8) {
            _mm_storeu_si128(p.cast(), _mm_packus_epi16(a.0, b.0))
        }
        #[inline(always)]
        pub unsafe fn store4(self, p: *mut u8) {
            p.cast::<i32>().write_unaligned(_mm_cvtsi128_si32(_mm_packus_epi16(self.0, self.0)))
        }
        #[inline(always)]
        pub fn add(self, b: V) -> V {
            unsafe { V(_mm_add_epi16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn sub(self, b: V) -> V {
            unsafe { V(_mm_sub_epi16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn adds(self, b: V) -> V {
            unsafe { V(_mm_adds_epi16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn mul(self, b: V) -> V {
            unsafe { V(_mm_mullo_epi16(self.0, b.0)) }
        }
        /// `self·k / 65536`, verso il basso.
        #[inline(always)]
        pub fn mulh(self, k: i16) -> V {
            unsafe { V(_mm_mulhi_epi16(self.0, _mm_set1_epi16(k))) }
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> V {
            unsafe { V(_mm_srai_epi16::<N>(self.0)) }
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> V {
            unsafe { V(_mm_slli_epi16::<N>(self.0)) }
        }
        // Le stesse cose coi numeri letti senza segno: `shr`, `mulh`, somma e differenza che si fermano a 65535 e a 0.
        #[inline(always)]
        pub fn shru<const N: i32>(self) -> V {
            unsafe { V(_mm_srli_epi16::<N>(self.0)) }
        }
        #[inline(always)]
        pub fn mulhu(self, k: u16) -> V {
            unsafe { V(_mm_mulhi_epu16(self.0, _mm_set1_epi16(k as i16))) }
        }
        #[inline(always)]
        pub fn addsu(self, b: V) -> V {
            unsafe { V(_mm_adds_epu16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn subsu(self, b: V) -> V {
            unsafe { V(_mm_subs_epu16(self.0, b.0)) }
        }
        /// I numeri di `self` e `b` alternati.
        #[inline(always)]
        pub fn zip(self, b: V) -> (V, V) {
            unsafe { (V(_mm_unpacklo_epi16(self.0, b.0)), V(_mm_unpackhi_epi16(self.0, b.0))) }
        }
        /// Le prime metà di `self` e `b`, e le seconde.
        #[inline(always)]
        pub fn halves(self, b: V) -> (V, V) {
            unsafe { (V(_mm_unpacklo_epi64(self.0, b.0)), V(_mm_unpackhi_epi64(self.0, b.0))) }
        }
        /// L'ultimo numero di ogni metà, quattro volte: l'alfa di due pixel.
        #[inline(always)]
        pub fn alphas(self) -> V {
            unsafe { V(_mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(self.0))) }
        }
        /// Otto pixel opachi.
        #[inline(always)]
        pub fn argb(r: V, g: V, b: V, o: &mut [u32; 8]) {
            unsafe {
                let bg = _mm_packus_epi16(b.0, g.0);
                let ra = _mm_packus_epi16(r.0, _mm_set1_epi16(255));
                let (bg, ra) = (_mm_unpacklo_epi8(bg, _mm_srli_si128::<8>(bg)), _mm_unpacklo_epi8(ra, _mm_srli_si128::<8>(ra)));
                _mm_storeu_si128(o.as_mut_ptr().cast(), _mm_unpacklo_epi16(bg, ra));
                _mm_storeu_si128(o.as_mut_ptr().add(4).cast(), _mm_unpackhi_epi16(bg, ra));
            }
        }
        /// Otto somme pesate di `n` gruppi da 4 numeri di `s`: la numero `i` parte da `at[i]`, i pesi del gruppo `g` sono
        /// a `k[(g·step + i)·4]` e sommano a 2^14.
        ///
        /// # Safety
        /// `s` deve avere `4·n` numeri da ogni `at[i]`, `k` tutti i pesi.
        #[inline(always)]
        pub unsafe fn gather(s: *const i16, at: &[u32; 8], k: *const i16, n: usize, step: usize) -> V {
            let r = _mm_set1_epi32(1 << 13);
            let mut t = [r; 2];
            for g in 0..n {
                let k = k.add(g * step * 4);
                let two = |i: usize| {
                    let p = |i: usize| s.add(at[i] as usize + 4 * g);
                    let v = _mm_loadh_pd(_mm_castsi128_pd(_mm_loadl_epi64(p(i).cast())), p(i + 1).cast());
                    _mm_castsi128_ps(_mm_madd_epi16(_mm_castpd_si128(v), _mm_loadu_si128(k.add(4 * i).cast())))
                };
                for (j, t) in t.iter_mut().enumerate() {
                    let (a, b) = (two(4 * j), two(4 * j + 2));
                    let (a, b) = (_mm_shuffle_ps::<0x88>(a, b), _mm_shuffle_ps::<0xDD>(a, b));
                    *t = _mm_add_epi32(*t, _mm_add_epi32(_mm_castps_si128(a), _mm_castps_si128(b)));
                }
            }
            V(_mm_packs_epi32(_mm_srai_epi32::<14>(t[0]), _mm_srai_epi32::<14>(t[1])))
        }
        #[inline(always)]
        pub fn min(self, b: V) -> V {
            unsafe { V(_mm_min_epi16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn max(self, b: V) -> V {
            unsafe { V(_mm_max_epi16(self.0, b.0)) }
        }
        /// Tutti uno dove `self > b`.
        #[inline(always)]
        pub fn gt(self, b: V) -> V {
            unsafe { V(_mm_cmpgt_epi16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn and(self, b: V) -> V {
            unsafe { V(_mm_and_si128(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn or(self, b: V) -> V {
            unsafe { V(_mm_or_si128(self.0, b.0)) }
        }
        /// `b` dove `self` è zero.
        #[inline(always)]
        pub fn andnot(self, b: V) -> V {
            unsafe { V(_mm_andnot_si128(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn any(self) -> bool {
            unsafe { _mm_movemask_epi8(self.0) != 0 }
        }
        /// Somme di due prodotti, arrotondate a 14 bit: `(a·k0 + b·k1, a·k2 + b·k3)`.
        #[inline(always)]
        pub fn dot2(self, b: V, k: [i16; 4]) -> (V, V) {
            unsafe {
                let (l, h) = (_mm_unpacklo_epi16(self.0, b.0), _mm_unpackhi_epi16(self.0, b.0));
                let r = _mm_set1_epi32(8192);
                let f = |k0: i16, k1: i16| {
                    let c = _mm_set1_epi32((k0 as u16 as u32 | (k1 as u16 as u32) << 16) as i32);
                    let g = |x| _mm_srai_epi32::<14>(_mm_add_epi32(_mm_madd_epi16(x, c), r));
                    V(_mm_packs_epi32(g(l), g(h)))
                };
                (f(k[0], k[1]), f(k[2], k[3]))
            }
        }
        /// Con `s = a·k0 + b·k1` e `t = c·k2 + d·k3`: `(s + t, s − t)`, arrotondate a 14 bit.
        #[inline(always)]
        pub fn dot4(a: V, b: V, c: V, d: V, k: [i16; 4]) -> (V, V) {
            unsafe {
                let r = _mm_set1_epi32(8192);
                let f = |x: V, y: V, k0: i16, k1: i16| {
                    let c = _mm_set1_epi32((k0 as u16 as u32 | (k1 as u16 as u32) << 16) as i32);
                    (_mm_madd_epi16(_mm_unpacklo_epi16(x.0, y.0), c), _mm_madd_epi16(_mm_unpackhi_epi16(x.0, y.0), c))
                };
                let ((sl, sh), (tl, th)) = (f(a, b, k[0], k[1]), f(c, d, k[2], k[3]));
                let g = |x| _mm_srai_epi32::<14>(_mm_add_epi32(x, r));
                (
                    V(_mm_packs_epi32(g(_mm_add_epi32(sl, tl)), g(_mm_add_epi32(sh, th)))),
                    V(_mm_packs_epi32(g(_mm_sub_epi32(sl, tl)), g(_mm_sub_epi32(sh, th)))),
                )
            }
        }
        /// Righe e colonne scambiate.
        #[inline(always)]
        pub fn turn(v: [V; 8]) -> [V; 8] {
            unsafe {
                let [a, b, c, d, e, f, g, h] = v.map(|v| v.0);
                let (a0, a1) = (_mm_unpacklo_epi16(a, b), _mm_unpackhi_epi16(a, b));
                let (a2, a3) = (_mm_unpacklo_epi16(c, d), _mm_unpackhi_epi16(c, d));
                let (a4, a5) = (_mm_unpacklo_epi16(e, f), _mm_unpackhi_epi16(e, f));
                let (a6, a7) = (_mm_unpacklo_epi16(g, h), _mm_unpackhi_epi16(g, h));
                let (b0, b1) = (_mm_unpacklo_epi32(a0, a2), _mm_unpackhi_epi32(a0, a2));
                let (b2, b3) = (_mm_unpacklo_epi32(a4, a6), _mm_unpackhi_epi32(a4, a6));
                let (b4, b5) = (_mm_unpacklo_epi32(a1, a3), _mm_unpackhi_epi32(a1, a3));
                let (b6, b7) = (_mm_unpacklo_epi32(a5, a7), _mm_unpackhi_epi32(a5, a7));
                [
                    V(_mm_unpacklo_epi64(b0, b2)),
                    V(_mm_unpackhi_epi64(b0, b2)),
                    V(_mm_unpacklo_epi64(b1, b3)),
                    V(_mm_unpackhi_epi64(b1, b3)),
                    V(_mm_unpacklo_epi64(b4, b6)),
                    V(_mm_unpackhi_epi64(b4, b6)),
                    V(_mm_unpacklo_epi64(b5, b7)),
                    V(_mm_unpackhi_epi64(b5, b7)),
                ]
            }
        }
        /// Otto righe da 8 byte lette per colonne.
        #[inline(always)]
        pub unsafe fn cols8(p: *const u8, s: usize) -> [V; 8] {
            let r = |i: usize| _mm_loadl_epi64(p.add(i * s).cast());
            let (a, b) = (_mm_unpacklo_epi8(r(0), r(1)), _mm_unpacklo_epi8(r(2), r(3)));
            let (c, d) = (_mm_unpacklo_epi8(r(4), r(5)), _mm_unpacklo_epi8(r(6), r(7)));
            let (e, f) = (_mm_unpacklo_epi16(a, b), _mm_unpackhi_epi16(a, b));
            let (g, h) = (_mm_unpacklo_epi16(c, d), _mm_unpackhi_epi16(c, d));
            let z = _mm_setzero_si128();
            let w = |x| [V(_mm_unpacklo_epi8(x, z)), V(_mm_unpackhi_epi8(x, z))];
            let [a, b] = w(_mm_unpacklo_epi32(e, g));
            let [c, d] = w(_mm_unpackhi_epi32(e, g));
            let [e, i] = w(_mm_unpacklo_epi32(f, h));
            let [g, h] = w(_mm_unpackhi_epi32(f, h));
            [a, b, c, d, e, i, g, h]
        }
        /// Il contrario di [`V::cols8`].
        #[inline(always)]
        pub unsafe fn put_cols8(v: [V; 8], p: *mut u8, s: usize) {
            let k = |i: usize| _mm_packus_epi16(v[i].0, v[i].0);
            let (a, b) = (_mm_unpacklo_epi8(k(0), k(1)), _mm_unpacklo_epi8(k(2), k(3)));
            let (c, d) = (_mm_unpacklo_epi8(k(4), k(5)), _mm_unpacklo_epi8(k(6), k(7)));
            let (e, f) = (_mm_unpacklo_epi16(a, b), _mm_unpackhi_epi16(a, b));
            let (g, h) = (_mm_unpacklo_epi16(c, d), _mm_unpackhi_epi16(c, d));
            for (i, x) in [_mm_unpacklo_epi32(e, g), _mm_unpackhi_epi32(e, g), _mm_unpacklo_epi32(f, h), _mm_unpackhi_epi32(f, h)].into_iter().enumerate() {
                _mm_storel_epi64(p.add(2 * i * s).cast(), x);
                _mm_storeh_pd(p.add((2 * i + 1) * s).cast(), _mm_castsi128_pd(x));
            }
        }
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[allow(unused_unsafe)]
mod imp {
    use core::arch::aarch64::*;

    #[derive(Clone, Copy)]
    pub struct V(pub int16x8_t);

    // SAFETY (tutto il modulo): NEON è acceso per il bersaglio; i puntatori li garantisce chi chiama.
    impl V {
        #[inline(always)]
        pub fn all(x: i16) -> V {
            unsafe { V(vdupq_n_s16(x)) }
        }
        #[inline(always)]
        pub fn load(s: &[i16; 8]) -> V {
            unsafe { V(vld1q_s16(s.as_ptr())) }
        }
        #[inline(always)]
        pub fn save(self, s: &mut [i16; 8]) {
            unsafe { vst1q_s16(s.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        pub unsafe fn load8(p: *const u8) -> V {
            V(vreinterpretq_s16_u16(vmovl_u8(vld1_u8(p))))
        }
        #[inline(always)]
        pub unsafe fn load4(p: *const u8) -> V {
            V(vreinterpretq_s16_u16(vmovl_u8(vcreate_u8(p.cast::<u32>().read_unaligned() as u64))))
        }
        #[inline(always)]
        pub unsafe fn store8(self, p: *mut u8) {
            vst1_u8(p, vqmovun_s16(self.0))
        }
        #[inline(always)]
        pub unsafe fn load16(p: *const u8) -> [V; 2] {
            let v = vld1q_u8(p);
            [V::of(vmovl_u8(vget_low_u8(v))), V::of(vmovl_high_u8(v))]
        }
        #[inline(always)]
        pub unsafe fn store16([a, b]: [V; 2], p: *mut u8) {
            vst1q_u8(p, vcombine_u8(vqmovun_s16(a.0), vqmovun_s16(b.0)))
        }
        #[inline(always)]
        pub unsafe fn store4(self, p: *mut u8) {
            p.cast::<u32>().write_unaligned(vget_lane_u32::<0>(vreinterpret_u32_u8(vqmovun_s16(self.0))))
        }
        #[inline(always)]
        pub fn add(self, b: V) -> V {
            unsafe { V(vaddq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn sub(self, b: V) -> V {
            unsafe { V(vsubq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn adds(self, b: V) -> V {
            unsafe { V(vqaddq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn mul(self, b: V) -> V {
            unsafe { V(vmulq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn mulh(self, k: i16) -> V {
            unsafe {
                let (l, h) = (vmull_n_s16(vget_low_s16(self.0), k), vmull_high_n_s16(self.0, k));
                V(vuzp2q_s16(vreinterpretq_s16_s32(l), vreinterpretq_s16_s32(h)))
            }
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> V {
            unsafe { V(vshrq_n_s16::<N>(self.0)) }
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> V {
            unsafe { V(vshlq_n_s16::<N>(self.0)) }
        }
        #[inline(always)]
        fn u(self) -> uint16x8_t {
            unsafe { vreinterpretq_u16_s16(self.0) }
        }
        #[inline(always)]
        fn of(v: uint16x8_t) -> V {
            unsafe { V(vreinterpretq_s16_u16(v)) }
        }
        #[inline(always)]
        pub fn shru<const N: i32>(self) -> V {
            unsafe { V::of(vshrq_n_u16::<N>(self.u())) }
        }
        #[inline(always)]
        pub fn mulhu(self, k: u16) -> V {
            unsafe {
                let (l, h) = (vmull_n_u16(vget_low_u16(self.u()), k), vmull_high_n_u16(self.u(), k));
                V::of(vuzp2q_u16(vreinterpretq_u16_u32(l), vreinterpretq_u16_u32(h)))
            }
        }
        #[inline(always)]
        pub fn addsu(self, b: V) -> V {
            unsafe { V::of(vqaddq_u16(self.u(), b.u())) }
        }
        #[inline(always)]
        pub fn subsu(self, b: V) -> V {
            unsafe { V::of(vqsubq_u16(self.u(), b.u())) }
        }
        #[inline(always)]
        pub fn zip(self, b: V) -> (V, V) {
            unsafe { (V(vzip1q_s16(self.0, b.0)), V(vzip2q_s16(self.0, b.0))) }
        }
        #[inline(always)]
        pub fn halves(self, b: V) -> (V, V) {
            unsafe { (V(vcombine_s16(vget_low_s16(self.0), vget_low_s16(b.0))), V(vcombine_s16(vget_high_s16(self.0), vget_high_s16(b.0)))) }
        }
        #[inline(always)]
        pub fn alphas(self) -> V {
            unsafe { V(vcombine_s16(vdup_laneq_s16::<3>(self.0), vdup_laneq_s16::<7>(self.0))) }
        }
        #[inline(always)]
        pub fn argb(r: V, g: V, b: V, o: &mut [u32; 8]) {
            unsafe { vst4_u8(o.as_mut_ptr().cast(), uint8x8x4_t(vqmovun_s16(b.0), vqmovun_s16(g.0), vqmovun_s16(r.0), vdup_n_u8(255))) }
        }
        #[inline(always)]
        pub unsafe fn gather(s: *const i16, at: &[u32; 8], k: *const i16, n: usize, step: usize) -> V {
            let mut t = [vdupq_n_s32(0); 2];
            for g in 0..n {
                let k = k.add(g * step * 4);
                let one = |i: usize| vmull_s16(vld1_s16(s.add(at[i] as usize + 4 * g)), vld1_s16(k.add(4 * i)));
                for (j, t) in t.iter_mut().enumerate() {
                    let j = 4 * j;
                    *t = vaddq_s32(*t, vpaddq_s32(vpaddq_s32(one(j), one(j + 1)), vpaddq_s32(one(j + 2), one(j + 3))));
                }
            }
            V(vcombine_s16(vrshrn_n_s32::<14>(t[0]), vrshrn_n_s32::<14>(t[1])))
        }
        #[inline(always)]
        pub fn min(self, b: V) -> V {
            unsafe { V(vminq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn max(self, b: V) -> V {
            unsafe { V(vmaxq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn gt(self, b: V) -> V {
            unsafe { V(vreinterpretq_s16_u16(vcgtq_s16(self.0, b.0))) }
        }
        #[inline(always)]
        pub fn and(self, b: V) -> V {
            unsafe { V(vandq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn or(self, b: V) -> V {
            unsafe { V(vorrq_s16(self.0, b.0)) }
        }
        #[inline(always)]
        pub fn andnot(self, b: V) -> V {
            unsafe { V(vbicq_s16(b.0, self.0)) }
        }
        #[inline(always)]
        pub fn any(self) -> bool {
            unsafe { vmaxvq_u16(vreinterpretq_u16_s16(self.0)) != 0 }
        }
        #[inline(always)]
        pub fn dot2(self, b: V, k: [i16; 4]) -> (V, V) {
            unsafe {
                let f = |k0: i16, k1: i16| {
                    let l = vmlal_n_s16(vmull_n_s16(vget_low_s16(self.0), k0), vget_low_s16(b.0), k1);
                    let h = vmlal_n_s16(vmull_n_s16(vget_high_s16(self.0), k0), vget_high_s16(b.0), k1);
                    V(vcombine_s16(vqrshrn_n_s32::<14>(l), vqrshrn_n_s32::<14>(h)))
                };
                (f(k[0], k[1]), f(k[2], k[3]))
            }
        }
        #[inline(always)]
        pub fn dot4(a: V, b: V, c: V, d: V, k: [i16; 4]) -> (V, V) {
            unsafe {
                let f = |x: V, y: V, k0: i16, k1: i16| {
                    (
                        vmlal_n_s16(vmull_n_s16(vget_low_s16(x.0), k0), vget_low_s16(y.0), k1),
                        vmlal_n_s16(vmull_n_s16(vget_high_s16(x.0), k0), vget_high_s16(y.0), k1),
                    )
                };
                let ((sl, sh), (tl, th)) = (f(a, b, k[0], k[1]), f(c, d, k[2], k[3]));
                (
                    V(vcombine_s16(vqrshrn_n_s32::<14>(vaddq_s32(sl, tl)), vqrshrn_n_s32::<14>(vaddq_s32(sh, th)))),
                    V(vcombine_s16(vqrshrn_n_s32::<14>(vsubq_s32(sl, tl)), vqrshrn_n_s32::<14>(vsubq_s32(sh, th)))),
                )
            }
        }
        #[inline(always)]
        pub fn turn(v: [V; 8]) -> [V; 8] {
            unsafe {
                let [a, b, c, d, e, f, g, h] = v.map(|v| v.0);
                let t16 = |x, y| {
                    let r = vtrnq_s16(x, y);
                    (vreinterpretq_s32_s16(r.0), vreinterpretq_s32_s16(r.1))
                };
                let ((a0, a1), (a2, a3), (a4, a5), (a6, a7)) = (t16(a, b), t16(c, d), t16(e, f), t16(g, h));
                let t32 = |x, y| {
                    let r = vtrnq_s32(x, y);
                    (vreinterpretq_s64_s32(r.0), vreinterpretq_s64_s32(r.1))
                };
                let ((b0, b2), (b1, b3), (b4, b6), (b5, b7)) = (t32(a0, a2), t32(a1, a3), t32(a4, a6), t32(a5, a7));
                let lo = |x, y| V(vreinterpretq_s16_s64(vzip1q_s64(x, y)));
                let hi = |x, y| V(vreinterpretq_s16_s64(vzip2q_s64(x, y)));
                [lo(b0, b4), lo(b1, b5), lo(b2, b6), lo(b3, b7), hi(b0, b4), hi(b1, b5), hi(b2, b6), hi(b3, b7)]
            }
        }
        #[inline(always)]
        pub unsafe fn cols8(p: *const u8, s: usize) -> [V; 8] {
            V::turn(core::array::from_fn(|i| V::load8(p.add(i * s))))
        }
        #[inline(always)]
        pub unsafe fn put_cols8(v: [V; 8], p: *mut u8, s: usize) {
            for (i, r) in V::turn(v).into_iter().enumerate() {
                r.store8(p.add(i * s));
            }
        }
    }
}

#[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", target_feature = "neon"), target_feature = "simd128")))]
mod imp {
    #[derive(Clone, Copy)]
    pub struct V([i16; 8]);

    impl V {
        #[inline(always)]
        fn with(self, b: V, f: impl Fn(i16, i16) -> i16) -> V {
            V(core::array::from_fn(|i| f(self.0[i], b.0[i])))
        }
        #[inline(always)]
        pub fn all(x: i16) -> V {
            V([x; 8])
        }
        #[inline(always)]
        pub fn load(s: &[i16; 8]) -> V {
            V(*s)
        }
        #[inline(always)]
        pub fn save(self, s: &mut [i16; 8]) {
            *s = self.0;
        }
        #[inline(always)]
        pub unsafe fn load8(p: *const u8) -> V {
            V(p.cast::<[u8; 8]>().read().map(|v| v as i16))
        }
        #[inline(always)]
        pub unsafe fn load4(p: *const u8) -> V {
            let [a, b, c, d] = p.cast::<[u8; 4]>().read().map(|v| v as i16);
            V([a, b, c, d, 0, 0, 0, 0])
        }
        #[inline(always)]
        pub unsafe fn store8(self, p: *mut u8) {
            p.cast::<[u8; 8]>().write(self.0.map(|v| v.clamp(0, 255) as u8))
        }
        #[inline(always)]
        pub unsafe fn load16(p: *const u8) -> [V; 2] {
            [V::load8(p), V::load8(p.add(8))]
        }
        #[inline(always)]
        pub unsafe fn store16([a, b]: [V; 2], p: *mut u8) {
            a.store8(p);
            b.store8(p.add(8));
        }
        #[inline(always)]
        pub unsafe fn store4(self, p: *mut u8) {
            let [a, b, c, d, ..] = self.0.map(|v| v.clamp(0, 255) as u8);
            p.cast::<[u8; 4]>().write([a, b, c, d])
        }
        #[inline(always)]
        pub fn add(self, b: V) -> V {
            self.with(b, i16::wrapping_add)
        }
        #[inline(always)]
        pub fn sub(self, b: V) -> V {
            self.with(b, i16::wrapping_sub)
        }
        #[inline(always)]
        pub fn adds(self, b: V) -> V {
            self.with(b, i16::saturating_add)
        }
        #[inline(always)]
        pub fn mul(self, b: V) -> V {
            self.with(b, i16::wrapping_mul)
        }
        #[inline(always)]
        pub fn mulh(self, k: i16) -> V {
            V(self.0.map(|v| ((v as i32 * k as i32) >> 16) as i16))
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> V {
            V(self.0.map(|v| v >> N))
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> V {
            V(self.0.map(|v| v << N))
        }
        #[inline(always)]
        pub fn shru<const N: i32>(self) -> V {
            V(self.0.map(|v| (v as u16 >> N) as i16))
        }
        #[inline(always)]
        pub fn mulhu(self, k: u16) -> V {
            V(self.0.map(|v| ((v as u16 as u32 * k as u32) >> 16) as i16))
        }
        #[inline(always)]
        pub fn addsu(self, b: V) -> V {
            self.with(b, |a, b| (a as u16).saturating_add(b as u16) as i16)
        }
        #[inline(always)]
        pub fn subsu(self, b: V) -> V {
            self.with(b, |a, b| (a as u16).saturating_sub(b as u16) as i16)
        }
        #[inline(always)]
        pub fn zip(self, b: V) -> (V, V) {
            let f = |o: usize| V(core::array::from_fn(|i| if i % 2 == 0 { self.0[o + i / 2] } else { b.0[o + i / 2] }));
            (f(0), f(4))
        }
        #[inline(always)]
        pub fn halves(self, b: V) -> (V, V) {
            let f = |o: usize| V(core::array::from_fn(|i| if i < 4 { self.0[o + i] } else { b.0[o + i - 4] }));
            (f(0), f(4))
        }
        #[inline(always)]
        pub fn alphas(self) -> V {
            V(core::array::from_fn(|i| self.0[i | 3]))
        }
        #[inline(always)]
        pub fn argb(r: V, g: V, b: V, o: &mut [u32; 8]) {
            let c = |v: i16| v.clamp(0, 255) as u32;
            *o = core::array::from_fn(|i| 0xFF00_0000 | c(r.0[i]) << 16 | c(g.0[i]) << 8 | c(b.0[i]));
        }
        #[inline(always)]
        pub unsafe fn gather(s: *const i16, at: &[u32; 8], k: *const i16, n: usize, step: usize) -> V {
            V(core::array::from_fn(|i| {
                let t = |j: usize| *s.add(at[i] as usize + j) as i32 * *k.add((j / 4 * step + i) * 4 + j % 4) as i32;
                r14((0..4 * n).map(t).sum())
            }))
        }
        #[inline(always)]
        pub fn min(self, b: V) -> V {
            self.with(b, i16::min)
        }
        #[inline(always)]
        pub fn max(self, b: V) -> V {
            self.with(b, i16::max)
        }
        #[inline(always)]
        pub fn gt(self, b: V) -> V {
            self.with(b, |a, b| -((a > b) as i16))
        }
        #[inline(always)]
        pub fn and(self, b: V) -> V {
            self.with(b, |a, b| a & b)
        }
        #[inline(always)]
        pub fn or(self, b: V) -> V {
            self.with(b, |a, b| a | b)
        }
        #[inline(always)]
        pub fn andnot(self, b: V) -> V {
            self.with(b, |a, b| !a & b)
        }
        #[inline(always)]
        pub fn any(self) -> bool {
            self.0.iter().fold(0, |a, b| a | b) != 0
        }
        #[inline(always)]
        pub fn dot2(self, b: V, k: [i16; 4]) -> (V, V) {
            let f = |k0: i16, k1: i16| self.with(b, |x, y| r14(x as i32 * k0 as i32 + y as i32 * k1 as i32));
            (f(k[0], k[1]), f(k[2], k[3]))
        }
        #[inline(always)]
        pub fn dot4(a: V, b: V, c: V, d: V, k: [i16; 4]) -> (V, V) {
            let f = |s: i32| {
                V(core::array::from_fn(|i| {
                    let m = |v: V, k: i16| v.0[i] as i32 * k as i32;
                    r14((m(a, k[0]) + m(b, k[1])).wrapping_add(s * (m(c, k[2]) + m(d, k[3]))))
                }))
            };
            (f(1), f(-1))
        }
        #[inline(always)]
        pub fn turn(v: [V; 8]) -> [V; 8] {
            core::array::from_fn(|i| V(core::array::from_fn(|j| v[j].0[i])))
        }
        #[inline(always)]
        pub unsafe fn cols8(p: *const u8, s: usize) -> [V; 8] {
            V::turn(core::array::from_fn(|i| V::load8(p.add(i * s))))
        }
        #[inline(always)]
        pub unsafe fn put_cols8(v: [V; 8], p: *mut u8, s: usize) {
            for (i, r) in V::turn(v).into_iter().enumerate() {
                r.store8(p.add(i * s));
            }
        }
    }

    fn r14(v: i32) -> i16 {
        (v.wrapping_add(8192) >> 14).clamp(-32768, 32767) as i16
    }
}

impl V {
    /// Il numero (a 0) o la sua distanza da `b`.
    #[inline(always)]
    pub fn dist(self, b: V) -> V {
        self.sub(b).max(b.sub(self))
    }
    /// `self` dove `m`, se no `b`.
    #[inline(always)]
    pub fn pick(self, m: V, b: V) -> V {
        m.and(self).or(m.andnot(b))
    }
    /// Come se fosse un byte con segno.
    #[inline(always)]
    pub fn byte(self) -> V {
        self.max(V::all(-128)).min(V::all(127))
    }
}
