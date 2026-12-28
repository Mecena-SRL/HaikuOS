//! XChaCha20 (RFC 8439 + bozza IETF XChaCha): cifrario a flusso con nonce da 192 bit.

const C: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

#[inline(always)]
fn qr(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn rounds(s: &mut [u32; 16]) {
    for _ in 0..10 {
        qr(s, 0, 4, 8, 12);
        qr(s, 1, 5, 9, 13);
        qr(s, 2, 6, 10, 14);
        qr(s, 3, 7, 11, 15);
        qr(s, 0, 5, 10, 15);
        qr(s, 1, 6, 11, 12);
        qr(s, 2, 7, 8, 13);
        qr(s, 3, 4, 9, 14);
    }
}

fn le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn init(key: &[u8; 32], w12: u32, n: [u32; 3]) -> [u32; 16] {
    let mut s = [0u32; 16];
    s[..4].copy_from_slice(&C);
    for i in 0..8 {
        s[4 + i] = le(&key[4 * i..]);
    }
    s[12] = w12;
    s[13] = n[0];
    s[14] = n[1];
    s[15] = n[2];
    s
}

/// HChaCha20: deriva una sottochiave da chiave e 16 byte di nonce.
pub fn hchacha20(key: &[u8; 32], nonce: &[u8; 16]) -> [u8; 32] {
    let mut s = init(key, le(nonce), [le(&nonce[4..]), le(&nonce[8..]), le(&nonce[12..])]);
    rounds(&mut s);
    let mut out = [0u8; 32];
    for (i, w) in [s[0], s[1], s[2], s[3], s[12], s[13], s[14], s[15]].iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// Otto blocchi (512 byte) alla volta con AVX2; dà i byte fatti.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
#[target_feature(enable = "avx2")]
fn xor8(st: &[u32; 16], data: &mut [u8]) -> usize {
    use crate::blake3::avx2::transpose;
    use core::arch::x86_64::*;
    #[inline]
    #[target_feature(enable = "avx2")]
    fn qr(s: &mut [__m256i; 16], a: usize, b: usize, c: usize, d: usize) {
        let r16 = _mm256_setr_epi8(2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13, 2, 3, 0, 1, 6, 7, 4, 5, 10, 11, 8, 9, 14, 15, 12, 13);
        let r8 = _mm256_setr_epi8(3, 0, 1, 2, 7, 4, 5, 6, 11, 8, 9, 10, 15, 12, 13, 14, 3, 0, 1, 2, 7, 4, 5, 6, 11, 8, 9, 10, 15, 12, 13, 14);
        s[a] = _mm256_add_epi32(s[a], s[b]);
        s[d] = _mm256_shuffle_epi8(_mm256_xor_si256(s[d], s[a]), r16);
        s[c] = _mm256_add_epi32(s[c], s[d]);
        let t = _mm256_xor_si256(s[b], s[c]);
        s[b] = _mm256_or_si256(_mm256_slli_epi32(t, 12), _mm256_srli_epi32(t, 20));
        s[a] = _mm256_add_epi32(s[a], s[b]);
        s[d] = _mm256_shuffle_epi8(_mm256_xor_si256(s[d], s[a]), r8);
        s[c] = _mm256_add_epi32(s[c], s[d]);
        let t = _mm256_xor_si256(s[b], s[c]);
        s[b] = _mm256_or_si256(_mm256_slli_epi32(t, 7), _mm256_srli_epi32(t, 25));
    }
    let mut base = [_mm256_setzero_si256(); 16];
    for i in 0..16 {
        base[i] = _mm256_set1_epi32(st[i] as i32);
    }
    base[12] = _mm256_add_epi32(base[12], _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7));
    let (blocks, _) = data.as_chunks_mut::<512>();
    let n = blocks.len();
    for out in blocks {
        let mut s = base;
        for _ in 0..10 {
            qr(&mut s, 0, 4, 8, 12);
            qr(&mut s, 1, 5, 9, 13);
            qr(&mut s, 2, 6, 10, 14);
            qr(&mut s, 3, 7, 11, 15);
            qr(&mut s, 0, 5, 10, 15);
            qr(&mut s, 1, 6, 11, 12);
            qr(&mut s, 2, 7, 8, 13);
            qr(&mut s, 3, 4, 9, 14);
        }
        for i in 0..16 {
            s[i] = _mm256_add_epi32(s[i], base[i]);
        }
        let mut half = [_mm256_setzero_si256(); 8];
        for h in 0..2 {
            half.copy_from_slice(&s[8 * h..8 * h + 8]);
            for (b, x) in transpose(half).into_iter().enumerate() {
                let p = out[64 * b + 32 * h..][..32].as_mut_ptr().cast::<__m256i>();
                // SAFETY: 32 byte dentro `out` (la fetta qui sopra lo controlla), accesso non allineato.
                unsafe { _mm256_storeu_si256(p, _mm256_xor_si256(_mm256_loadu_si256(p), x)) };
            }
        }
        base[12] = _mm256_add_epi32(base[12], _mm256_set1_epi32(8));
    }
    n * 512
}

/// ChaCha20 IETF: XOR del flusso su `data`, contatore iniziale `counter`.
pub fn chacha20_xor(key: &[u8; 32], nonce: &[u8; 12], mut counter: u32, mut data: &mut [u8]) {
    let n = [le(nonce), le(&nonce[4..]), le(&nonce[8..])];
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    if data.len() >= 512 && crate::simd::avx2() {
        // SAFETY: `simd::avx2` ha controllato la CPU e il sistema.
        let done = unsafe { xor8(&init(key, counter, n), data) };
        counter = counter.wrapping_add((done / 64) as u32);
        data = &mut data[done..];
    }
    for (bi, chunk) in data.chunks_mut(64).enumerate() {
        let st = init(key, counter.wrapping_add(bi as u32), n);
        let mut w = st;
        rounds(&mut w);
        for i in 0..16 {
            w[i] = w[i].wrapping_add(st[i]);
        }
        for (j, b) in chunk.iter_mut().enumerate() {
            *b ^= (w[j / 4] >> (8 * (j % 4))) as u8;
        }
    }
}

/// XChaCha20: XOR del flusso con nonce da 24 byte (contatore da 0).
pub fn xchacha20_xor(key: &[u8; 32], nonce: &[u8; 24], data: &mut [u8]) {
    let mut n16 = [0u8; 16];
    n16.copy_from_slice(&nonce[..16]);
    let sub = hchacha20(key, &n16);
    let mut n12 = [0u8; 12];
    n12[4..].copy_from_slice(&nonce[16..]);
    chacha20_xor(&sub, &n12, 0, data);
}
