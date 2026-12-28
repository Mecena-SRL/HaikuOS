//! Impronte: `bcrypt` e quelle vecchie di `advapi32`. Solo MD5 e SHA, senza chiave. E i byte scritti come testo (`crypt32`).
use crate::*;
use alloc::boxed::Box;
use sha2::Digest;

const NOT_FOUND: i32 = 0xC000_0225u32 as i32;
const TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const WRONG: i32 = 0xC000_000Du32 as i32;
/// Nome in `bcrypt`, numero in `advapi32` (`CALG_…`), byte del risultato.
const KINDS: [(&[u8], u32, usize); 5] = [(b"MD5", 0x8003, 16), (b"SHA1", 0x8004, 20), (b"SHA256", 0x800C, 32), (b"SHA384", 0x800D, 48), (b"SHA512", 0x800E, 64)];

enum Hash { Md5(md5::Md5), Sha1(sha1::Sha1), Sha256(sha2::Sha256), Sha384(sha2::Sha384), Sha512(sha2::Sha512) }
macro_rules! each { ($h:expr, $x:ident => $b:expr) => { match $h { Hash::Md5($x) => $b, Hash::Sha1($x) => $b, Hash::Sha256($x) => $b, Hash::Sha384($x) => $b, Hash::Sha512($x) => $b } } }

fn same(a: &[u16], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(a, b)| *a == *b as u16) }
/// `kind`: il posto in `KINDS`, più uno.
fn new(kind: usize) -> Option<Hash> {
    Some(match kind { 1 => Hash::Md5(Digest::new()), 2 => Hash::Sha1(Digest::new()), 3 => Hash::Sha256(Digest::new()), 4 => Hash::Sha384(Digest::new()), 5 => Hash::Sha512(Digest::new()), _ => return None })
}
fn size(h: &Hash) -> usize { each!(h, x => { fn n<D: Digest>(_: &D) -> usize { <D as Digest>::output_size() } n(x) }) }
/// Il risultato; si può ricominciare.
unsafe fn end(h: &mut Hash, o: *mut u8) { each!(h, x => { let v = x.finalize_reset(); core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len()) }) }
unsafe fn add(h: *mut Hash, p: *const u8, n: u32) { if n > 0 { let b = core::slice::from_raw_parts(p, n as usize); each!(&mut *h, x => Digest::update(x, b)) } }

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Base64 (0, 1, 6) o cifre esadecimali (4, 5, 8, 12), con o senza la riga «-----BEGIN».
fn read_text(t: &[u8], how: u32) -> Option<Vec<u8>> {
    let hex = matches!(how & 0xFF, 4 | 5 | 8 | 12);
    let (mut v, mut acc, mut n) = (Vec::new(), 0u32, 0);
    for l in t.split(|&c| c == b'\n').filter(|l| !l.starts_with(b"-----")) {
        for &c in l.iter().filter(|c| !c.is_ascii_whitespace() && **c != b'=') {
            let (d, bits) = if hex { ((c as char).to_digit(16)?, 4) } else { (B64.iter().position(|&x| x == c)? as u32, 6) };
            (acc, n) = ((acc << bits | d) & 0xFFFF, n + bits);
            if n >= 8 { n -= 8; v.push((acc >> n) as u8); }
        }
    }
    Some(v)
}
fn write_text(b: &[u8], how: u32) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    match how & 0xFF {
        1 => for (i, c) in b.chunks(3).enumerate() {
            if i > 0 && i % 16 == 0 && how & 0x4000_0000 == 0 { v.extend(b"\r\n"); }
            let n = (0..3).fold(0u32, |a, k| a << 8 | c.get(k).copied().unwrap_or(0) as u32);
            v.extend((0..4).map(|k| if k > c.len() { b'=' } else { B64[(n >> (18 - 6 * k) & 63) as usize] }));
        },
        12 => b.iter().for_each(|c| v.extend([c >> 4, c & 15].map(|d| b"0123456789abcdef"[d as usize]))),
        _ => return None,
    }
    if how & 0x4000_0000 == 0 { v.extend(b"\r\n"); }
    Some(v)
}
unsafe fn give(v: Option<Vec<u8>>, o: *mut u8, n: *mut u32, w: bool) -> i32 {
    let Some(v) = v else { SetLastError(13); return 0 };
    let room = core::mem::replace(&mut *n, v.len() as u32) as usize;
    if o.is_null() { return 1; }
    if room < v.len() { SetLastError(234); return 0; }
    for (i, c) in v.iter().enumerate() { if w { (o as *mut u16).add(i).write_unaligned(*c as u16) } else { *o.add(i) = *c } }
    1
}

k! {
    fn CryptStringToBinaryA(p: *const u8, n: u32, how: u32, o: *mut u8, k: *mut u32, _s: *mut u32, _f: *mut u32) -> i32 { give(read_text(if n == 0 { bytes(p) } else { core::slice::from_raw_parts(p, n as usize) }, how), o, k, false) }
    fn CryptStringToBinaryW(p: *const u16, n: u32, how: u32, o: *mut u8, k: *mut u32, _s: *mut u32, _f: *mut u32) -> i32 {
        let t: Vec<u8> = (if n == 0 { units(p) } else { core::slice::from_raw_parts(p, n as usize) }).iter().map(|&c| if c < 128 { c as u8 } else { b'?' }).collect();
        give(read_text(&t, how), o, k, false)
    }
    /// Con lo zero in fondo, contato solo quando si chiede la misura.
    fn CryptBinaryToStringA(p: *const u8, n: u32, how: u32, o: *mut u8, k: *mut u32) -> i32 { let r = give(write_text(core::slice::from_raw_parts(p, n as usize), how).map(|mut v| { v.push(0); v }), o, k, false); if r != 0 && !o.is_null() { *k -= 1; } r }
    fn CryptBinaryToStringW(p: *const u8, n: u32, how: u32, o: *mut u8, k: *mut u32) -> i32 { let r = give(write_text(core::slice::from_raw_parts(p, n as usize), how).map(|mut v| { v.push(0); v }), o, k, true); if r != 0 && !o.is_null() { *k -= 1; } r }
    fn BCryptOpenAlgorithmProvider(o: *mut usize, name: *const u16, _imp: *const u16, _f: u32) -> i32 {
        let n = units(name);
        *o = KINDS.iter().position(|k| same(n, k.0)).map_or(0, |i| i + 1);
        if *o == 0 { NOT_FOUND } else { 0 }
    }
    fn BCryptCloseAlgorithmProvider(_a: usize, _f: u32) -> i32 { 0 }
    /// Vale per il genere e per un'impronta aperta: servono solo le misure.
    fn BCryptGetProperty(a: usize, name: *const u16, o: *mut u32, n: u32, done: *mut u32, _f: u32) -> i32 {
        let size = if a <= KINDS.len() { a.checked_sub(1).map_or(0, |i| KINDS[i].2) } else { size(&*(a as *const Hash)) };
        let v = match units(name) { x if same(x, b"ObjectLength") => 64, x if same(x, b"HashDigestLength") => size, x if same(x, b"HashBlockLength") => if size > 32 { 128 } else { 64 }, _ => return NOT_FOUND };
        *done = 4;
        if o.is_null() { return 0; }
        if n < 4 { return TOO_SMALL; }
        *o = v as u32;
        0
    }
    fn BCryptCreateHash(a: usize, o: *mut *mut Hash, _b: *mut u8, _n: u32, key: *const u8, _k: u32, _f: u32) -> i32 {
        let Some(h) = new(a).filter(|_| key.is_null()) else { return WRONG };
        *o = Box::into_raw(Box::new(h));
        0
    }
    fn BCryptHashData(h: *mut Hash, p: *const u8, n: u32, _f: u32) -> i32 { add(h, p, n); 0 }
    fn BCryptFinishHash(h: *mut Hash, o: *mut u8, n: u32, _f: u32) -> i32 { if n as usize != size(&*h) { return WRONG; } end(&mut *h, o); 0 }
    fn BCryptDestroyHash(h: *mut Hash) -> i32 { drop(Box::from_raw(h)); 0 }
    fn BCryptHash(a: usize, key: *const u8, k: u32, p: *const u8, n: u32, o: *mut u8, m: u32) -> i32 {
        let mut h = core::ptr::null_mut();
        let r = BCryptCreateHash(a, &mut h, core::ptr::null_mut(), 0, key, k, 0);
        if r != 0 { return r; }
        add(h, p, n);
        let r = BCryptFinishHash(h, o, m, 0);
        BCryptDestroyHash(h);
        r
    }
    fn CryptCreateHash(_p: usize, id: u32, key: usize, _f: u32, o: *mut *mut Hash) -> i32 {
        let Some(h) = KINDS.iter().position(|k| k.1 == id && key == 0).and_then(|i| new(i + 1)) else { SetLastError(0x8009_0008); return 0 };
        *o = Box::into_raw(Box::new(h));
        1
    }
    fn CryptHashData(h: *mut Hash, p: *const u8, n: u32, _f: u32) -> i32 { add(h, p, n); 1 }
    fn CryptGetHashParam(h: *mut Hash, what: u32, o: *mut u8, n: *mut u32, _f: u32) -> i32 {
        let size = size(&*h) as u32;
        let need = match what { 2 => size, 4 => 4, _ => { SetLastError(0x8009_000A); return 0 } };
        let room = core::mem::replace(&mut *n, need);
        if o.is_null() { return 1; }
        if room < need { SetLastError(234); return 0; }
        if what == 4 { (o as *mut u32).write_unaligned(size) } else { end(&mut *h, o) }
        1
    }
    fn CryptDestroyHash(h: *mut Hash) -> i32 { drop(Box::from_raw(h)); 1 }
}
