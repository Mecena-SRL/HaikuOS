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

/// ChaCha20 IETF: XOR del flusso su `data`, contatore iniziale `counter`.
pub fn chacha20_xor(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    let n = [le(nonce), le(&nonce[4..]), le(&nonce[8..])];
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
