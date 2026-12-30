//! Le istruzioni per cifrare e per le impronte: AES, SHA-1, SHA-256, SHA-512, SHA-3.
use crate::simd::{get, make};
use crate::{bits, Cpu, Step, Stop};

const NO: Step = Err(Stop::Undefined);

const fn times(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0;
    while b != 0 { if b & 1 != 0 { r ^= a; } a = a << 1 ^ if a & 128 != 0 { 27 } else { 0 }; b >>= 1; }
    r
}
/// La tabella di AES e la sua inversa, fatte dalla definizione.
const fn boxes() -> [[u8; 256]; 2] {
    let mut t = [[0; 256]; 2];
    let mut k = 0;
    while k < 256 {
        // L'inverso di k è k^254.
        let (mut r, mut j) = (1u8, 0);
        while j < 254 { r = times(r, k as u8); j += 1; }
        let s = r ^ r.rotate_left(1) ^ r.rotate_left(2) ^ r.rotate_left(3) ^ r.rotate_left(4) ^ 0x63;
        t[0][k] = s;
        t[1][s as usize] = k as u8;
        k += 1;
    }
    t
}
static BOX: [[u8; 256]; 2] = boxes();
fn mix(v: u128, k: [u8; 4]) -> u128 {
    make(16, 0, |b| { let (col, row) = (b & !3, b & 3); (0..4).fold(0, |r, j| r ^ times(get(v, 0, col + j) as u8, k[(j.wrapping_sub(row) & 3) as usize])) as u64 })
}

pub fn two(c: &mut Cpu, i: u32) -> Step {
    let (d, n) = (bits(i, 0, 5) as usize, c.v[bits(i, 5, 5) as usize]);
    let v = c.v[d];
    c.v[d] = match i >> 10 {
        0x138A12 | 0x138A16 => {
            let back = i >> 12 & 1;
            let s = v ^ n;
            make(16, 0, |b| BOX[back as usize][get(s, 0, if back == 0 { b * 5 } else { b.wrapping_mul(13) } % 16) as usize] as u64)
        }
        0x138A1A => mix(n, [2, 3, 1, 1]),
        0x138A1E => mix(n, [14, 11, 13, 9]),
        // `sha1h`, `sha1su1`, `sha256su0`.
        0x178A02 => (n as u32).rotate_left(30) as u128,
        0x178A06 => {
            let t = v ^ n >> 32;
            make(4, 2, |k| { let r = (get(t, 2, k) as u32).rotate_left(1); (if k == 3 { r ^ (t as u32).rotate_left(2) } else { r }) as u64 })
        }
        0x178A0A => make(4, 2, |k| { let x = if k == 3 { n as u32 } else { get(v, 2, k + 1) as u32 }; (get(v, 2, k) as u32).wrapping_add(x.rotate_right(7) ^ x.rotate_right(18) ^ x >> 3) as u64 }),
        _ => return NO,
    };
    Ok(())
}

pub fn three(c: &mut Cpu, i: u32) -> Step {
    let (d, n, m) = (bits(i, 0, 5) as usize, c.v[bits(i, 5, 5) as usize], c.v[bits(i, 16, 5) as usize]);
    if bits(i, 10, 2) != 0 || bits(i, 22, 2) != 0 { return NO; }
    let v = c.v[d];
    let op = bits(i, 12, 3);
    c.v[d] = match op {
        0..=2 => {
            let mut s = [0u32; 5];
            for k in 0..4 { s[k] = get(v, 2, k as u32) as u32; }
            s[4] = n as u32;
            for k in 0..4 {
                let [a, b, x, y, e] = s;
                let f = match op { 0 => (x ^ y) & b ^ y, 1 => b ^ x ^ y, _ => b & x | (b | x) & y };
                let t = e.wrapping_add(f).wrapping_add(a.rotate_left(5)).wrapping_add(get(m, 2, k) as u32);
                s = [t, a, b.rotate_left(30), x, y];
            }
            make(4, 2, |k| s[k as usize] as u64)
        }
        3 => (v >> 64 | n << 64) ^ v ^ m,
        4 | 5 => {
            // Quattro giri: prima metà dello stato in `x`, seconda in `y`.
            let (x, y) = if op == 4 { (v, n) } else { (n, v) };
            let mut s = [0u32; 8];
            for k in 0..4 { s[k] = get(x, 2, k as u32) as u32; s[k + 4] = get(y, 2, k as u32) as u32; }
            for k in 0..4 {
                let [a, b, x, y, e, f, g, h] = s;
                let t = h.wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25)).wrapping_add((f ^ g) & e ^ g).wrapping_add(get(m, 2, k) as u32);
                let u = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22)).wrapping_add(a & b | (a | b) & x);
                s = [t.wrapping_add(u), a, b, x, y.wrapping_add(t), e, f, g];
            }
            make(4, 2, |k| s[k as usize + if op == 5 { 4 } else { 0 }] as u64)
        }
        6 => {
            let t = |k: u32| get(n, 2, k + 1) as u32;
            let mut r = [0u32; 4];
            for k in 0..4 {
                let x = if k < 2 { get(m, 2, k + 2) as u32 } else { r[k as usize - 2] };
                let add = if k == 3 { m as u32 } else { t(k) };
                r[k as usize] = (x.rotate_right(17) ^ x.rotate_right(19) ^ x >> 10).wrapping_add(get(v, 2, k) as u32).wrapping_add(add);
            }
            make(4, 2, |k| r[k as usize] as u64)
        }
        _ => return NO,
    };
    Ok(())
}

pub fn four(c: &mut Cpu, i: u32) -> Step {
    let (d, n, m, a) = (bits(i, 0, 5) as usize, c.v[bits(i, 5, 5) as usize], c.v[bits(i, 16, 5) as usize], c.v[bits(i, 10, 5) as usize]);
    let v = c.v[d];
    let h = |v: u128, k: u32| get(v, 3, k);
    let pair = |a: u64, b: u64| a as u128 | (b as u128) << 64;
    c.v[d] = match i >> 21 {
        0x670 if i >> 15 & 1 == 0 => n ^ m ^ a,
        0x671 if i >> 15 & 1 == 0 => n ^ m & !a,
        0x674 => make(2, 3, |k| (h(n, k) ^ h(m, k)).rotate_right(bits(i, 10, 6))),
        0x676 if i >> 10 & 0x7FF == 0x20 => {
            let f = |x: u64| x.rotate_right(1) ^ x.rotate_right(8) ^ x >> 7;
            pair(h(v, 0).wrapping_add(f(h(v, 1))), h(v, 1).wrapping_add(f(h(n, 0))))
        }
        0x673 => match i >> 10 & 63 {
            0x20 => {
                let s = |x: u64| x.rotate_right(14) ^ x.rotate_right(18) ^ x.rotate_right(41);
                let ch = |x: u64, y: u64, z: u64| x & y ^ !x & z;
                let hi = h(v, 1).wrapping_add(ch(h(m, 1), h(n, 0), h(n, 1))).wrapping_add(s(h(m, 1)));
                let t = hi.wrapping_add(h(m, 0));
                pair(h(v, 0).wrapping_add(ch(t, h(m, 1), h(n, 0))).wrapping_add(s(t)), hi)
            }
            0x21 => {
                let s = |x: u64| x.rotate_right(28) ^ x.rotate_right(34) ^ x.rotate_right(39);
                let maj = |x: u64, y: u64, z: u64| x & y ^ x & z ^ y & z;
                let hi = h(v, 1).wrapping_add(maj(h(n, 0), h(m, 1), h(m, 0))).wrapping_add(s(h(m, 0)));
                pair(h(v, 0).wrapping_add(maj(hi, h(m, 0), h(m, 1))).wrapping_add(s(hi)), hi)
            }
            0x22 => make(2, 3, |k| { let x = h(n, k); (x.rotate_right(19) ^ x.rotate_right(61) ^ x >> 6).wrapping_add(h(v, k)).wrapping_add(h(m, k)) }),
            0x23 => make(2, 3, |k| h(n, k) ^ h(m, k).rotate_left(1)),
            _ => return NO,
        },
        _ => return NO,
    };
    Ok(())
}
