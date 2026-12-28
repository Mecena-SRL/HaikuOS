//! Impronte SHA, per `crypto.subtle.digest`.
use alloc::vec::Vec;

/// Parti frazionarie delle radici cubiche dei primi 80 numeri primi: a SHA-256 serve la metà alta delle prime 64.
#[rustfmt::skip]
const K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc, 0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2, 0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65, 0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4, 0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df, 0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30, 0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8, 0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec, 0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178, 0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c, 0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];
/// Le stesse parti delle radici quadrate: primi 8 numeri primi (SHA-512 e SHA-256), e gli 8 dopo (SHA-384).
#[rustfmt::skip]
const H: [[u64; 8]; 2] = [[
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
], [
    0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17, 0x152fecd8f70e5939,
    0x67332667ffc00b31, 0x8eb44a8768581511, 0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4,
]];

/// L'ultimo pezzo del messaggio con la sua coda, multiplo di `n` byte: un bit acceso, zeri, e quanti bit erano.
fn tail(b: &[u8], n: usize) -> Vec<u8> {
    let mut v = b[b.len() / n * n..].to_vec();
    v.push(0x80);
    v.resize((v.len() + n / 8).next_multiple_of(n), 0);
    let at = v.len() - 8;
    v[at..].copy_from_slice(&(b.len() as u64 * 8).to_be_bytes());
    v
}
macro_rules! sha2 {
    ($name:ident $w:ty, $size:literal, $rounds:literal, $k:expr, $s0:expr, $s1:expr, $e0:expr, $e1:expr) => {
        fn $name(b: &[u8], mut h: [$w; 8]) -> Vec<u8> {
            let turn = |x: $w, r: [u32; 3]| x.rotate_right(r[0]) ^ x.rotate_right(r[1]) ^ x.rotate_right(r[2]);
            let mix = |x: $w, r: [u32; 3]| x.rotate_right(r[0]) ^ x.rotate_right(r[1]) ^ x >> r[2];
            for c in b.chunks_exact($size).chain(tail(b, $size).chunks_exact($size)) {
                let mut w = [0; $rounds];
                w.iter_mut().zip(c.chunks_exact($size / 16)).for_each(|(w, c)| *w = c.iter().fold(0, |v, b| v << 8 | *b as $w));
                for i in 16..$rounds {
                    w[i] = mix(w[i - 2], $s1).wrapping_add(w[i - 7]).wrapping_add(mix(w[i - 15], $s0)).wrapping_add(w[i - 16]);
                }
                let mut v = h;
                for i in 0..$rounds {
                    let [a, b, c, d, e, f, g, x] = v;
                    let t = x.wrapping_add(turn(e, $e1)).wrapping_add(e & f ^ !e & g).wrapping_add($k(i)).wrapping_add(w[i]);
                    v = [t.wrapping_add(turn(a, $e0)).wrapping_add(a & b ^ a & c ^ b & c), a, b, c, d.wrapping_add(t), e, f, g];
                }
                h.iter_mut().zip(v).for_each(|(h, v)| *h = h.wrapping_add(v));
            }
            h.iter().flat_map(|h| h.to_be_bytes()).collect()
        }
    };
}
sha2!(small u32, 64, 64, |i: usize| (K[i] >> 32) as u32, [7, 18, 3], [17, 19, 10], [2, 13, 22], [6, 11, 25]);
sha2!(big u64, 128, 80, |i: usize| K[i], [1, 8, 7], [19, 61, 6], [28, 34, 39], [14, 18, 41]);

fn sha1(b: &[u8]) -> Vec<u8> {
    let mut h = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    for c in b.chunks_exact(64).chain(tail(b, 64).chunks_exact(64)) {
        let mut w = [0u32; 80];
        w.iter_mut().zip(c.chunks_exact(4)).for_each(|(w, c)| *w = c.iter().fold(0, |v, b| v << 8 | *b as u32));
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let mut v = h;
        for i in 0..80 {
            let [a, b, c, d, e] = v;
            let (f, k) = match i / 20 {
                0 => (b & c | !b & d, 0x5a827999),
                1 => (b ^ c ^ d, 0x6ed9eba1),
                2 => (b & c | b & d | c & d, 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            v = [a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(w[i]), a, b.rotate_left(30), c, d];
        }
        h.iter_mut().zip(v).for_each(|(h, v)| *h = h.wrapping_add(v));
    }
    h.iter().flat_map(|h| h.to_be_bytes()).collect()
}

/// L'impronta di `b`; `None` per un nome che non conosciamo.
pub fn digest(name: &str, b: &[u8]) -> Option<Vec<u8>> {
    Some(match name {
        "SHA-1" => sha1(b),
        "SHA-256" => small(b, H[0].map(|h| (h >> 32) as u32)),
        "SHA-384" => big(b, H[1])[..48].to_vec(),
        "SHA-512" => big(b, H[0]),
        _ => return None,
    })
}

#[cfg(test)]
#[test]
fn impronte() {
    let hex = |n: &str, b: &[u8]| digest(n, b).unwrap().iter().map(|b| alloc::format!("{b:02x}")).collect::<alloc::string::String>();
    assert_eq!(hex("SHA-1", b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(hex("SHA-256", b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(hex("SHA-256", &[b'a'; 119]), "31eba51c313a5c08226adf18d4a359cfdfd8d2e816b13f4af952f7ea6584dcfb");
    assert!(hex("SHA-384", b"abc").starts_with("cb00753f45a35e8bb5a03d699ac65007"));
    assert_eq!(hex("SHA-512", &[b'a'; 200]), "4b11459c33f52a22ee8236782714c150a3b2c60994e9acee17fe68947a3e6789f31e7668394592da7bef827cddca88c4e6f86e4df7ed1ae6cba71f3e98faee9f");
}
