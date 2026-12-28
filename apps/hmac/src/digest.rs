//! Impronte (`CommonDigest.h`): MD5, SHA-1, SHA-2 e HMAC, dalle norme pubbliche (RFC 1321, FIPS 180-4, RFC 2104).
use crate::*;

/// Le radici cubiche dei primi 80 numeri primi, e le quadrate dei primi 16: SHA-512. SHA-256 usa le stesse, più corte.
const K: [u64; 80] = [
    0x428A2F98D728AE22, 0x7137449123EF65CD, 0xB5C0FBCFEC4D3B2F, 0xE9B5DBA58189DBBC, 0x3956C25BF348B538, 0x59F111F1B605D019, 0x923F82A4AF194F9B, 0xAB1C5ED5DA6D8118,
    0xD807AA98A3030242, 0x12835B0145706FBE, 0x243185BE4EE4B28C, 0x550C7DC3D5FFB4E2, 0x72BE5D74F27B896F, 0x80DEB1FE3B1696B1, 0x9BDC06A725C71235, 0xC19BF174CF692694,
    0xE49B69C19EF14AD2, 0xEFBE4786384F25E3, 0x0FC19DC68B8CD5B5, 0x240CA1CC77AC9C65, 0x2DE92C6F592B0275, 0x4A7484AA6EA6E483, 0x5CB0A9DCBD41FBD4, 0x76F988DA831153B5,
    0x983E5152EE66DFAB, 0xA831C66D2DB43210, 0xB00327C898FB213F, 0xBF597FC7BEEF0EE4, 0xC6E00BF33DA88FC2, 0xD5A79147930AA725, 0x06CA6351E003826F, 0x142929670A0E6E70,
    0x27B70A8546D22FFC, 0x2E1B21385C26C926, 0x4D2C6DFC5AC42AED, 0x53380D139D95B3DF, 0x650A73548BAF63DE, 0x766A0ABB3C77B2A8, 0x81C2C92E47EDAEE6, 0x92722C851482353B,
    0xA2BFE8A14CF10364, 0xA81A664BBC423001, 0xC24B8B70D0F89791, 0xC76C51A30654BE30, 0xD192E819D6EF5218, 0xD69906245565A910, 0xF40E35855771202A, 0x106AA07032BBD1B8,
    0x19A4C116B8D2D0C8, 0x1E376C085141AB53, 0x2748774CDF8EEB99, 0x34B0BCB5E19B48A8, 0x391C0CB3C5C95A63, 0x4ED8AA4AE3418ACB, 0x5B9CCA4F7763E373, 0x682E6FF3D6B2B8A3,
    0x748F82EE5DEFB2FC, 0x78A5636F43172F60, 0x84C87814A1F0AB72, 0x8CC702081A6439EC, 0x90BEFFFA23631E28, 0xA4506CEBDE82BDE9, 0xBEF9A3F7B2C67915, 0xC67178F2E372532B,
    0xCA273ECEEA26619C, 0xD186B8C721C0C207, 0xEADA7DD6CDE0EB1E, 0xF57D4F7FEE6ED178, 0x06F067AA72176FBA, 0x0A637DC5A2C898A6, 0x113F9804BEF90DAE, 0x1B710B35131C471B,
    0x28DB77F523047D84, 0x32CAAB7B40C72493, 0x3C9EBE0A15C9BEBC, 0x431D67C49C100D4C, 0x4CC5D4BECB3E42B6, 0x597F299CFC657E2A, 0x5FCB6FAB3AD6FAEC, 0x6C44198C4A475817,
];
const H: [[u64; 8]; 2] = [
    [0x6A09E667F3BCC908, 0xBB67AE8584CAA73B, 0x3C6EF372FE94F82B, 0xA54FF53A5F1D36F1, 0x510E527FADE682D1, 0x9B05688C2B3E6C1F, 0x1F83D9ABFB41BD6B, 0x5BE0CD19137E2179],
    [0xCBBB9D5DC1059ED8, 0x629A292A367CD507, 0x9159015A3070DD17, 0x152FECD8F70E5939, 0x67332667FFC00B31, 0x8EB44A8768581511, 0xDB0C2E0D64F98FA7, 0x47B5481DBEFA4FA4],
];

/// Il conto a metà, nello spazio che il Mac dà a ognuna (`CC_MD5_CTX`, 92 byte, la più stretta): quanti byte, lo stato, il blocco non finito.
#[repr(C)]
pub struct Sum<W, const N: usize, const B: usize> { n: u32, more: u32, state: [W; N], block: [u8; B] }

fn md5(s: &mut [u32; 4], b: &[u8; 64]) {
    const R: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let [mut a, mut x, mut c, mut d] = *s;
    for i in 0..64 {
        let (f, g) = match i / 16 { 0 => (x & c | !x & d, i), 1 => (d & x | !d & c, 5 * i + 1), 2 => (x ^ c ^ d, 3 * i + 5), _ => (c ^ (x | !d), 7 * i) };
        let g = g % 16 * 4;
        let k = (libm::fabs(libm::sin(i as f64 + 1.0)) * 4_294_967_296.0) as u32;
        let t = a.wrapping_add(f).wrapping_add(k).wrapping_add(u32::from_le_bytes([b[g], b[g + 1], b[g + 2], b[g + 3]]));
        (a, d, c, x) = (d, c, x, x.wrapping_add(t.rotate_left(R[i / 16][i % 4])));
    }
    for (s, v) in s.iter_mut().zip([a, x, c, d]) { *s = s.wrapping_add(v); }
}
fn sha1(s: &mut [u32; 5], b: &[u8; 64]) {
    let mut w = [0u32; 80];
    for i in 0..80 { w[i] = if i < 16 { u32::from_be_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]) } else { (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1) }; }
    let [mut a, mut x, mut c, mut d, mut e] = *s;
    for (i, w) in w.iter().enumerate() {
        let (f, k) = match i / 20 { 0 => (x & c | !x & d, 0x5A82_7999), 1 => (x ^ c ^ d, 0x6ED9_EBA1), 2 => (x & c | x & d | c & d, 0x8F1B_BCDC), _ => (x ^ c ^ d, 0xCA62_C1D6u32) };
        let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*w);
        (e, d, c, x, a) = (d, c, x.rotate_left(30), a, t);
    }
    for (s, v) in s.iter_mut().zip([a, x, c, d, e]) { *s = s.wrapping_add(v); }
}
/// SHA-256 e SHA-512 sono la stessa cosa con parole di misura diversa e altri giri.
macro_rules! sha2 { ($($n:ident $w:ty, $size:literal $block:literal $rounds:literal, $k:expr, $s:expr;)*) => { $(
    fn $n(s: &mut [$w; 8], b: &[u8; $block]) {
        let (r, mut w) = ($s, [0 as $w; $rounds]);
        for i in 0..$rounds {
            w[i] = if i < 16 { b[i * $size..][..$size].iter().fold(0, |v, &c| v << 8 | c as $w) } else {
                let (x, y) = (w[i - 15], w[i - 2]);
                w[i - 16].wrapping_add(x.rotate_right(r[0]) ^ x.rotate_right(r[1]) ^ x >> r[2]).wrapping_add(w[i - 7]).wrapping_add(y.rotate_right(r[3]) ^ y.rotate_right(r[4]) ^ y >> r[5])
            };
        }
        let mut v = *s;
        for i in 0..$rounds {
            let (a, e) = (v[0], v[4]);
            let t = v[7].wrapping_add(e.rotate_right(r[6]) ^ e.rotate_right(r[7]) ^ e.rotate_right(r[8])).wrapping_add(e & v[5] ^ !e & v[6]).wrapping_add($k(i)).wrapping_add(w[i]);
            let u = (a.rotate_right(r[9]) ^ a.rotate_right(r[10]) ^ a.rotate_right(r[11])).wrapping_add(a & v[1] ^ a & v[2] ^ v[1] & v[2]);
            v = [t.wrapping_add(u), a, v[1], v[2], v[3].wrapping_add(t), e, v[5], v[6]];
        }
        for (s, v) in s.iter_mut().zip(v) { *s = s.wrapping_add(v); }
    }
)* } }
sha2! {
    sha256 u32, 4 64 64, |i: usize| (K[i] >> 32) as u32, [7, 18, 3, 17, 19, 10, 6, 11, 25, 2, 13, 22];
    sha512 u64, 8 128 80, |i: usize| K[i], [1, 8, 7, 19, 61, 6, 14, 18, 41, 28, 34, 39];
}
const fn short(h: [u64; 8], low: u32) -> [u32; 8] { let (mut o, mut i) = ([0; 8], 0); while i < 8 { o[i] = (h[i] >> low) as u32; i += 1; } o }
const OLD: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];

macro_rules! digests { ($($init:ident $update:ident $last:ident $whole:ident $f:ident $w:ty, $n:literal $block:literal $tail:literal $out:literal $bytes:ident $start:expr;)*) => { $(
    c! {
        fn $init(s: *mut Sum<$w, $n, $block>) -> i32 { (*s).n = 0; (*s).more = 0; (*s).state = $start; 1 }
        fn $update(s: *mut Sum<$w, $n, $block>, p: *const u8, n: u32) -> i32 {
            let s = &mut *s;
            let mut at = s.n as usize % $block;
            let all = (s.n as u64 | (s.more as u64) << 32) + n as u64;
            (s.n, s.more) = (all as u32, (all >> 32) as u32);
            let mut b = if n == 0 { &[][..] } else { core::slice::from_raw_parts(p, n as usize) };
            while !b.is_empty() {
                let k = b.len().min($block - at);
                s.block[at..at + k].copy_from_slice(&b[..k]);
                (at, b) = (at + k, &b[k..]);
                if at == $block { $f(&mut s.state, &s.block); at = 0; }
            }
            1
        }
        fn $last(o: *mut u8, s: *mut Sum<$w, $n, $block>) -> i32 {
            let bits = ((*s).n as u64 | ((*s).more as u64) << 32) * 8;
            let mut pad = [0u8; $block + $tail];
            pad[0] = 0x80;
            // Fino al posto della lunghezza, che chiude il blocco.
            let k = ($block * 2 - $tail - 1 - (*s).n as usize % $block) % $block + 1;
            $update(s, pad.as_ptr(), k as u32);
            pad = [0; $block + $tail];
            pad[$tail - 8..$tail].copy_from_slice(&if stringify!($bytes) == "to_le_bytes" { bits.to_le_bytes() } else { bits.to_be_bytes() });
            $update(s, pad.as_ptr(), $tail);
            for (i, c) in (*s).state.iter().flat_map(|w| w.$bytes()).take($out).enumerate() { *o.add(i) = c; }
            1
        }
        fn $whole(p: *const u8, n: u32, o: *mut u8) -> *mut u8 { let mut s = core::mem::MaybeUninit::uninit(); $init(s.as_mut_ptr()); $update(s.as_mut_ptr(), p, n); $last(o, s.as_mut_ptr()); o }
    }
)* } }
digests! {
    CC_MD5_Init CC_MD5_Update CC_MD5_Final CC_MD5 md5 u32, 4 64 8 16 to_le_bytes [OLD[0], OLD[1], OLD[2], OLD[3]];
    CC_SHA1_Init CC_SHA1_Update CC_SHA1_Final CC_SHA1 sha1 u32, 5 64 8 20 to_be_bytes OLD;
    CC_SHA224_Init CC_SHA224_Update CC_SHA224_Final CC_SHA224 sha256 u32, 8 64 8 28 to_be_bytes short(H[1], 0);
    CC_SHA256_Init CC_SHA256_Update CC_SHA256_Final CC_SHA256 sha256 u32, 8 64 8 32 to_be_bytes short(H[0], 32);
    CC_SHA384_Init CC_SHA384_Update CC_SHA384_Final CC_SHA384 sha512 u64, 8 128 16 48 to_be_bytes H[1];
    CC_SHA512_Init CC_SHA512_Update CC_SHA512_Final CC_SHA512 sha512 u64, 8 128 16 64 to_be_bytes H[0];
}
/// Un'impronta con la chiave (HMAC) a metà, nei 384 byte che il Mac le dà: il conto, la chiave per la fine, il tipo.
#[repr(C)]
struct Keyed { sum: [u64; 25], key: [u8; 128], kind: u32 }
type Steps = (unsafe extern "C" fn(*mut u64) -> i32, unsafe extern "C" fn(*mut u64, *const u8, u32) -> i32, unsafe extern "C" fn(*mut u8, *mut u64) -> i32, usize, usize);
unsafe fn steps(kind: u32) -> Steps {
    macro_rules! of { ($i:ident $u:ident $f:ident $b:literal $o:literal) => { (core::mem::transmute($i as *const ()), core::mem::transmute($u as *const ()), core::mem::transmute($f as *const ()), $b, $o) } }
    match kind { 0 => of!(CC_SHA1_Init CC_SHA1_Update CC_SHA1_Final 64 20), 1 => of!(CC_MD5_Init CC_MD5_Update CC_MD5_Final 64 16), 2 => of!(CC_SHA256_Init CC_SHA256_Update CC_SHA256_Final 64 32), 3 => of!(CC_SHA384_Init CC_SHA384_Update CC_SHA384_Final 128 48), 4 => of!(CC_SHA512_Init CC_SHA512_Update CC_SHA512_Final 128 64), _ => of!(CC_SHA224_Init CC_SHA224_Update CC_SHA224_Final 64 28) }
}
c! {
    fn CCHmacInit(h: *mut Keyed, kind: u32, key: *const u8, n: usize) {
        let (h, (init, more, last, block, _)) = (&mut *h, steps(kind));
        let mut k = [0u8; 128];
        init(h.sum.as_mut_ptr());
        if n > block { more(h.sum.as_mut_ptr(), key, n as u32); last(k.as_mut_ptr(), h.sum.as_mut_ptr()); init(h.sum.as_mut_ptr()); } else if n > 0 { core::ptr::copy_nonoverlapping(key, k.as_mut_ptr(), n); }
        more(h.sum.as_mut_ptr(), k.map(|c| c ^ 0x36).as_ptr(), block as u32);
        (h.key, h.kind) = (k.map(|c| c ^ 0x5C), kind);
    }
    fn CCHmacUpdate(h: *mut Keyed, p: *const u8, n: usize) { steps((*h).kind).1((&raw mut (*h).sum).cast(), p, n as u32); }
    fn CCHmacFinal(h: *mut Keyed, o: *mut u8) {
        let (h, (init, more, last, block, out)) = (&mut *h, steps((*h).kind));
        let (mut half, s) = ([0u8; 64], h.sum.as_mut_ptr());
        last(half.as_mut_ptr(), s); init(s); more(s, h.key.as_ptr(), block as u32); more(s, half.as_ptr(), out as u32); last(o, s);
    }
    fn CCHmac(kind: u32, key: *const u8, n: usize, p: *const u8, len: usize, o: *mut u8) {
        let mut h = Keyed { sum: [0; 25], key: [0; 128], kind };
        CCHmacInit(&mut h, kind, key, n); CCHmacUpdate(&mut h, p, len); CCHmacFinal(&mut h, o);
    }
    // PBKDF2: una chiave da una password, ripetendo l'impronta `rounds` volte.
    fn CCKeyDerivationPBKDF(_how: u32, pass: *const u8, np: usize, salt: *const u8, ns: usize, prf: u32, rounds: u32, o: *mut u8, n: usize) -> i32 {
        if !(1..6).contains(&prf) || rounds == 0 { return -4300; }
        let kind = [0, 0, 5, 2, 3, 4][prf as usize];
        let mut start = Keyed { sum: [0; 25], key: [0; 128], kind };
        CCHmacInit(&mut start, kind, pass, np);
        for (i, part) in core::slice::from_raw_parts_mut(o, n).chunks_mut(steps(kind).4).enumerate() {
            let (mut u, mut all) = ([0u8; 64], [0u8; 64]);
            for r in 0..rounds {
                let mut h = Keyed { sum: start.sum, key: start.key, kind };
                if r == 0 { CCHmacUpdate(&mut h, salt, ns); CCHmacUpdate(&mut h, (i as u32 + 1).to_be_bytes().as_ptr(), 4); } else { CCHmacUpdate(&mut h, u.as_ptr(), steps(kind).4); }
                CCHmacFinal(&mut h, u.as_mut_ptr());
                for (a, b) in all.iter_mut().zip(u) { *a ^= b; }
            }
            part.copy_from_slice(&all[..part.len()]);
        }
        0
    }
}
