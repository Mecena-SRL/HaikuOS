//! Testo e memoria: `string.h`, `wchar.h`, `ctype.h`.
use crate::*;
#[cfg(target_arch = "x86")]
pub use crate::x86::{memcpy, memmove};
#[cfg(target_arch = "x86_64")]
use core::arch::naked_asm;

#[cfg(target_arch = "x86_64")]
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    naked_asm!("mov rax, rcx", "mov r9, rdi", "mov r10, rsi", "mov rdi, rcx", "mov rsi, rdx", "mov rcx, r8", "rep movsb", "mov rdi, r9", "mov rsi, r10", "ret")
}
#[cfg(target_arch = "x86_64")]
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memset(d: *mut u8, v: i32, n: usize) -> *mut u8 {
    naked_asm!("mov r9, rdi", "mov r10, rcx", "mov rdi, rcx", "mov eax, edx", "mov rcx, r8", "rep stosb", "mov rdi, r9", "mov rax, r10", "ret")
}
#[cfg(target_arch = "x86_64")]
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    // Se la destinazione comincia dentro la sorgente si copia dal fondo.
    naked_asm!(
        "mov rax, rcx", "sub rax, rdx", "cmp rax, r8", "jae {}",
        "mov rax, rcx", "mov r9, rdi", "mov r10, rsi",
        "lea rdi, [rcx+r8-1]", "lea rsi, [rdx+r8-1]", "mov rcx, r8",
        "std", "rep movsb", "cld", "mov rdi, r9", "mov rsi, r10", "ret", sym memcpy)
}

unsafe fn low(c: u8) -> i32 {
    c.to_ascii_lowercase() as i32
}
unsafe fn low16(c: u16) -> i32 {
    towlower(c) as i32
}

/// Le stesse funzioni per testo stretto e largo.
macro_rules! text {
    ($t:ty, $len:ident $nlen:ident $cpy:ident $ncpy:ident $cat:ident $ncat:ident $cmp:ident $ncmp:ident $icmp:ident $nicmp:ident $chr:ident $rchr:ident $str:ident $spn:ident $cspn:ident $pbrk:ident $dup:ident $cpy_s:ident $cat_s:ident $ncpy_s:ident $tok_s:ident, $low:path) => { c! {
        fn $len(s: *const $t) -> usize { let mut n = 0; while *s.add(n) != 0 { n += 1; } n }
        fn $nlen(s: *const $t, max: usize) -> usize { let mut n = 0; while n < max && *s.add(n) != 0 { n += 1; } n }
        fn $cpy(d: *mut $t, s: *const $t) -> *mut $t { core::ptr::copy(s, d, $len(s) + 1); d }
        fn $ncpy(d: *mut $t, s: *const $t, n: usize) -> *mut $t {
            let k = $nlen(s, n);
            core::ptr::copy(s, d, k);
            core::ptr::write_bytes(d.add(k), 0, n - k);
            d
        }
        fn $cat(d: *mut $t, s: *const $t) -> *mut $t { $cpy(d.add($len(d)), s); d }
        fn $ncat(d: *mut $t, s: *const $t, n: usize) -> *mut $t {
            let (e, k) = (d.add($len(d)), $nlen(s, n));
            core::ptr::copy(s, e, k);
            *e.add(k) = 0;
            d
        }
        fn $ncmp(a: *const $t, b: *const $t, n: usize) -> i32 {
            for i in 0..n {
                let (x, y) = (*a.add(i), *b.add(i));
                if x != y { return if x < y { -1 } else { 1 }; }
                if x == 0 { break; }
            }
            0
        }
        fn $cmp(a: *const $t, b: *const $t) -> i32 { $ncmp(a, b, usize::MAX) }
        fn $nicmp(a: *const $t, b: *const $t, n: usize) -> i32 {
            for i in 0..n {
                let (x, y) = ($low(*a.add(i)), $low(*b.add(i)));
                if x != y || x == 0 { return x - y; }
            }
            0
        }
        fn $icmp(a: *const $t, b: *const $t) -> i32 { $nicmp(a, b, usize::MAX) }
        fn $chr(s: *const $t, c: i32) -> *const $t {
            let mut s = s;
            loop {
                if *s == c as $t { return s; }
                if *s == 0 { return core::ptr::null(); }
                s = s.add(1);
            }
        }
        fn $rchr(s: *const $t, c: i32) -> *const $t {
            (0..=$len(s)).rev().map(|i| s.add(i)).find(|&p| *p == c as $t).unwrap_or(core::ptr::null())
        }
        fn $str(s: *const $t, w: *const $t) -> *const $t {
            let n = $len(w);
            let mut s = s;
            loop {
                if $ncmp(s, w, n) == 0 { return s; }
                if *s == 0 { return core::ptr::null(); }
                s = s.add(1);
            }
        }
        fn $spn(s: *const $t, set: *const $t) -> usize { let mut n = 0; while *s.add(n) != 0 && !$chr(set, *s.add(n) as i32).is_null() { n += 1; } n }
        fn $cspn(s: *const $t, set: *const $t) -> usize { let mut n = 0; while *s.add(n) != 0 && $chr(set, *s.add(n) as i32).is_null() { n += 1; } n }
        fn $pbrk(s: *const $t, set: *const $t) -> *const $t { let p = s.add($cspn(s, set)); if *p == 0 { core::ptr::null() } else { p } }
        fn $dup(s: *const $t) -> *mut $t { if s.is_null() { core::ptr::null_mut() } else { give(core::slice::from_raw_parts(s, $len(s) + 1)) } }
        fn $cpy_s(d: *mut $t, n: usize, s: *const $t) -> i32 { $ncpy_s(d, n, s, usize::MAX) }
        fn $ncpy_s(d: *mut $t, n: usize, s: *const $t, count: usize) -> i32 {
            if d.is_null() || n == 0 || s.is_null() { return 22; }
            let k = $nlen(s, count.min(n));
            // `_TRUNCATE` accetta di tagliare; gli altri no.
            if k >= n && count != usize::MAX { *d = 0; return 34; }
            let k = k.min(n - 1);
            core::ptr::copy(s, d, k);
            *d.add(k) = 0;
            if *s.add(k) != 0 && count == usize::MAX { 80 } else { 0 }
        }
        fn $cat_s(d: *mut $t, n: usize, s: *const $t) -> i32 { let k = $nlen(d, n); if k + $len(s) >= n { 34 } else { $cpy(d.add(k), s); 0 } }
        fn $tok_s(s: *mut $t, set: *const $t, at: *mut *mut $t) -> *mut $t {
            let s = if s.is_null() { *at } else { s };
            if s.is_null() { return s; }
            let s = s.add($spn(s, set));
            if *s == 0 { *at = core::ptr::null_mut(); return core::ptr::null_mut(); }
            let e = s.add($cspn(s, set));
            *at = if *e == 0 { core::ptr::null_mut() } else { *e = 0; e.add(1) };
            s
        }
    } };
}
text!(u8, strlen strnlen strcpy strncpy strcat strncat strcmp strncmp _stricmp _strnicmp strchr strrchr strstr strspn strcspn strpbrk _strdup strcpy_s strcat_s strncpy_s strtok_s, low);
text!(u16, wcslen wcsnlen wcscpy wcsncpy wcscat wcsncat wcscmp wcsncmp _wcsicmp _wcsnicmp wcschr wcsrchr wcsstr wcsspn wcscspn wcspbrk _wcsdup wcscpy_s wcscat_s wcsncpy_s wcstok_s, low16);

/// Bit di `ctype.h` di Windows: maiuscola 1, minuscola 2, cifra 4, spazio 8, segno 16, controllo 32, bianco 64, esadecimale 128, lettera 256.
const fn class(c: u32) -> u16 {
    let c = if c < 128 { c as u8 } else { return 0 };
    (c.is_ascii_uppercase() as u16) * 0x101 | (c.is_ascii_lowercase() as u16) * 0x102 | (c.is_ascii_digit() as u16) << 2 | (matches!(c, 9..=13 | 32) as u16) << 3
        | (c.is_ascii_punctuation() as u16) << 4 | (c.is_ascii_control() as u16) << 5 | ((c == 32 || c == 9) as u16) << 6 | (c.is_ascii_hexdigit() as u16) << 7
}
/// Da -1 a 255.
static mut CTYPE: [u16; 257] = {
    let mut t = [0; 257];
    let mut i = 0;
    while i < 256 {
        t[i + 1] = class(i as u32);
        i += 1;
    }
    t
};
fn wclass(c: u16) -> u16 {
    let x = char::from_u32(c as u32).unwrap_or('\0');
    if c < 128 { class(c as u32) } else { (x.is_uppercase() as u16) | (x.is_lowercase() as u16) << 1 | (x.is_whitespace() as u16) << 3 | (x.is_alphabetic() as u16) << 8 }
}
macro_rules! is { ($($n:ident $w:ident $m:literal;)*) => { c! { $(
    fn $n(c: i32) -> i32 { (class(c as u32) & $m) as i32 }
    fn $w(c: u16) -> i32 { (wclass(c) & $m) as i32 }
)* } } }
is! { isalpha iswalpha 0x100; isupper iswupper 1; islower iswlower 2; isdigit iswdigit 4; isspace iswspace 8; ispunct iswpunct 16; iscntrl iswcntrl 32; isblank iswblank 64; isxdigit iswxdigit 128; isalnum iswalnum 0x104; isgraph iswgraph 0x114; isprint iswprint 0x154; }

/// L'unico carattere di `i`, se è uno solo e sta in 16 bit.
fn one(mut i: impl Iterator<Item = char>, c: u16) -> u16 {
    match (i.next(), i.next()) { (Some(x), None) if (x as u32) < 0x1_0000 => x as u16, _ => c }
}

c! {
    // UTF-8: nessun byte è la metà di un carattere doppio.
    fn _ismbblead(_c: u32) -> i32 { 0 }
    fn _ismbbtrail(_c: u32) -> i32 { 0 }
    fn __pctype_func() -> *const u16 { CTYPE.as_ptr().add(1) }
    fn _isctype(c: i32, m: i32) -> i32 { class(c as u32) as i32 & m }
    fn iswctype(c: u16, m: u16) -> i32 { (wclass(c) & m) as i32 }
    fn isascii(c: i32) -> i32 { ((c as u32) < 128) as i32 }
    fn tolower(c: i32) -> i32 { if isupper(c) != 0 { c + 32 } else { c } }
    fn toupper(c: i32) -> i32 { if islower(c) != 0 { c - 32 } else { c } }
    fn _tolower(c: i32) -> i32 { tolower(c) }
    fn _toupper(c: i32) -> i32 { toupper(c) }
    fn towlower(c: u16) -> u16 { char::from_u32(c as u32).map_or(c, |x| one(x.to_lowercase(), c)) }
    fn towupper(c: u16) -> u16 { char::from_u32(c as u32).map_or(c, |x| one(x.to_uppercase(), c)) }
    fn _strlwr(s: *mut u8) -> *mut u8 { for i in 0..strlen(s) { *s.add(i) = (*s.add(i)).to_ascii_lowercase(); } s }
    fn _strupr(s: *mut u8) -> *mut u8 { for i in 0..strlen(s) { *s.add(i) = (*s.add(i)).to_ascii_uppercase(); } s }
    fn _strrev(s: *mut u8) -> *mut u8 { core::slice::from_raw_parts_mut(s, strlen(s)).reverse(); s }
    fn _wcslwr(s: *mut u16) -> *mut u16 { for i in 0..wcslen(s) { *s.add(i) = towlower(*s.add(i)); } s }
    fn _wcsupr(s: *mut u16) -> *mut u16 { for i in 0..wcslen(s) { *s.add(i) = towupper(*s.add(i)); } s }
    fn _strcmpi(a: *const u8, b: *const u8) -> i32 { _stricmp(a, b) }
    fn strcoll(a: *const u8, b: *const u8) -> i32 { strcmp(a, b) }
    fn wcscoll(a: *const u16, b: *const u16) -> i32 { wcscmp(a, b) }
    fn strxfrm(d: *mut u8, s: *const u8, n: usize) -> usize { let k = strlen(s); if k < n { strcpy(d, s); } k }
    fn wcsxfrm(d: *mut u16, s: *const u16, n: usize) -> usize { let k = wcslen(s); if k < n { wcscpy(d, s); } k }
    fn strtok(s: *mut u8, set: *const u8) -> *mut u8 { strtok_s(s, set, &mut thread().token) }
    fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        for i in 0..n { let (x, y) = (*a.add(i) as i32, *b.add(i) as i32); if x != y { return x - y; } }
        0
    }
    fn _memicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        for i in 0..n { let (x, y) = (low(*a.add(i)), low(*b.add(i))); if x != y { return x - y; } }
        0
    }
    fn memchr(s: *const u8, c: i32, n: usize) -> *const u8 { (0..n).map(|i| s.add(i)).find(|&p| *p == c as u8).unwrap_or(core::ptr::null()) }
    fn memcpy_s(d: *mut u8, dn: usize, s: *const u8, n: usize) -> i32 { if n > dn { 34 } else { memmove(d, s, n); 0 } }
    fn memmove_s(d: *mut u8, dn: usize, s: *const u8, n: usize) -> i32 { if n > dn { 34 } else { memmove(d, s, n); 0 } }
    fn wmemcpy(d: *mut u16, s: *const u16, n: usize) -> *mut u16 { memcpy(d.cast(), s.cast(), n * 2).cast() }

    // Testo largo e stretto: UTF-8.
    fn mbrtowc(d: *mut u16, s: *const u8, n: usize, _st: *mut u32) -> usize {
        if s.is_null() { return 0; }
        let n = n.min(4);
        for k in 1..=n {
            if let Ok(t) = core::str::from_utf8(core::slice::from_raw_parts(s, k)) {
                let c = t.chars().next().unwrap_or('\0') as u32;
                if !d.is_null() { *d = if c < 0x1_0000 { c as u16 } else { 0xFFFD }; }
                return if c == 0 { 0 } else { k };
            }
            if k == n { let e = core::str::from_utf8(core::slice::from_raw_parts(s, k)); if e.is_err_and(|e| e.error_len().is_none()) { return usize::MAX - 1; } }
        }
        if n > 0 { fail(42); }
        if n == 0 { usize::MAX - 1 } else { usize::MAX }
    }
    fn wcrtomb(d: *mut u8, c: u16, _st: *mut u32) -> usize {
        if d.is_null() { return 1; }
        let Some(x) = char::from_u32(c as u32) else { fail(42); return usize::MAX };
        let mut b = [0; 4];
        let b = x.encode_utf8(&mut b).as_bytes();
        core::ptr::copy_nonoverlapping(b.as_ptr(), d, b.len());
        b.len()
    }
    fn mbtowc(d: *mut u16, s: *const u8, n: usize) -> i32 { let r = mbrtowc(d, s, n, core::ptr::null_mut()); if r > n { -1 } else { r as i32 } }
    fn wctomb(d: *mut u8, c: u16) -> i32 { if d.is_null() { 0 } else { wcrtomb(d, c, core::ptr::null_mut()) as i32 } }
    fn mbrlen(s: *const u8, n: usize, st: *mut u32) -> usize { mbrtowc(core::ptr::null_mut(), s, n, st) }
    fn mblen(s: *const u8, n: usize) -> i32 { mbtowc(core::ptr::null_mut(), s, n) }
    fn btowc(c: i32) -> u16 { if (c as u32) < 128 { c as u16 } else { 0xFFFF } }
    fn wctob(c: u16) -> i32 { if c < 128 { c as i32 } else { -1 } }
    fn mbstowcs(d: *mut u16, s: *const u8, n: usize) -> usize {
        let w = wide(bytes(s));
        if !d.is_null() { core::ptr::copy_nonoverlapping(w.as_ptr(), d, w.len().min(n)); return (w.len() - 1).min(n); }
        w.len() - 1
    }
    fn mbstowcs_s(o: *mut usize, d: *mut u16, len: usize, s: *const u8, n: usize) -> i32 {
        let w = wide(bytes(s));
        let k = (w.len() - 1).min(n);
        if !o.is_null() { *o = k + 1; }
        if d.is_null() { return 0; }
        if k >= len { if len > 0 { *d = 0; } return 34; }
        core::ptr::copy_nonoverlapping(w.as_ptr(), d, k);
        *d.add(k) = 0;
        0
    }
    fn __strncnt(s: *const u8, n: usize) -> usize { (0..n).find(|&i| *s.add(i) == 0).unwrap_or(n) }
    fn wcstombs(d: *mut u8, s: *const u16, n: usize) -> usize {
        let mut b = narrow(units(s));
        b.push(0);
        if !d.is_null() { core::ptr::copy_nonoverlapping(b.as_ptr(), d, b.len().min(n)); return (b.len() - 1).min(n); }
        b.len() - 1
    }

    fn wcstombs_s(got: *mut usize, d: *mut u8, size: usize, s: *const u16, n: usize) -> i32 {
        let k = wcstombs(core::ptr::null_mut(), s, 0);
        let k = if n == usize::MAX { k.min(size.saturating_sub(1)) } else { k.min(n) };
        if !got.is_null() { *got = k + 1; }
        if d.is_null() { return 0; }
        if k >= size { if size > 0 { *d = 0; } fail(34); return 34; }
        wcstombs(d, s, k);
        *d.add(k) = 0;
        0
    }
    fn __sys_nerr() -> *const i32 { &_sys_nerr }
    fn __sys_errlist() -> *const u8 { (&raw const _sys_errlist).cast() }
    fn strerror(e: i32) -> *const u8 { strcpy(thread().text.as_mut_ptr(), message(e).as_ptr()) }
    fn strerror_s(d: *mut u8, n: usize, e: i32) -> i32 { strncpy_s(d, n, message(e).as_ptr(), usize::MAX) }
    fn _errno() -> *mut i32 { &mut thread().errno }
    fn __doserrno() -> *mut u32 { &mut thread().doserrno }
    fn _set_errno(e: i32) -> i32 { fail(e); 0 }
    fn _get_errno(e: *mut i32) -> i32 { *e = thread().errno; 0 }
}

/// Gli stessi messaggi in fila, per chi (VLC) li legge da sé.
#[repr(transparent)]
pub struct Text(*const u8);
unsafe impl Sync for Text {}
#[no_mangle]
pub static _sys_errlist: [Text; 43] = {
    let mut v = [const { Text(core::ptr::null()) }; 43];
    let mut i = 0;
    while i < 43 { v[i] = Text(message(i as i32).as_ptr()); i += 1; }
    v
};
#[no_mangle]
pub static _sys_nerr: i32 = 43;

const fn message(e: i32) -> &'static str {
    match e {
        0 => "No error\0",
        1 => "Operation not permitted\0",
        2 => "No such file or directory\0",
        4 => "Interrupted function call\0",
        5 => "Input/output error\0",
        9 => "Bad file descriptor\0",
        12 => "Not enough space\0",
        13 => "Permission denied\0",
        17 => "File exists\0",
        20 => "Not a directory\0",
        21 => "Is a directory\0",
        22 => "Invalid argument\0",
        24 => "Too many open files\0",
        28 => "No space left on device\0",
        29 => "Invalid seek\0",
        32 => "Broken pipe\0",
        33 => "Domain error\0",
        34 => "Result too large\0",
        41 => "Directory not empty\0",
        42 => "Illegal byte sequence\0",
        _ => "Unknown error\0",
    }
}
