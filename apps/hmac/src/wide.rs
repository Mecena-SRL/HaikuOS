//! Lettere: `ctype.h`, testo largo (32 bit per lettera), lingua. Tutto in UTF-8; ordine e numeri come in inglese.
use crate::sys::fail;
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

const A: u32 = 0x100;
const C: u32 = 0x200;
const D: u32 = 0x400;
const G: u32 = 0x800;
const L: u32 = 0x1000;
const P: u32 = 0x2000;
const S: u32 = 0x4000;
const U: u32 = 0x8000;
const X: u32 = 0x1_0000;
const B: u32 = 0x2_0000;
const R: u32 = 0x4_0000;
/// Che cos'è una lettera, coi bit che i programmi del Mac hanno dentro (`_CTYPE_A` e gli altri).
const fn ascii(c: u32) -> u32 {
    let b = c as u8;
    (if b.is_ascii_uppercase() { A | U } else if b.is_ascii_lowercase() { A | L } else { 0 })
        | (if b.is_ascii_control() { C } else { R }) | (if b.is_ascii_digit() { D | (b - b'0') as u32 } else { 0 })
        | (if b.is_ascii_graphic() { G } else { 0 }) | (if b.is_ascii_punctuation() { P } else { 0 }) | (if matches!(b, 9..=13 | 32) { S } else { 0 })
        | (if b.is_ascii_hexdigit() { X } else { 0 }) | (if b == 9 || b == 32 { B } else { 0 })
}
fn class(c: i32) -> u32 {
    if (c as u32) < 128 { return ascii(c as u32); }
    let Some(x) = char::from_u32(c as u32) else { return 0 };
    if x.is_control() { return C; }
    (if x.is_uppercase() { A | U } else if x.is_lowercase() { A | L } else if x.is_alphabetic() { A } else { 0 }) | (if x.is_whitespace() { S } else { G | if x.is_alphanumeric() { 0 } else { P } }) | R
}

/// La tabella che le macro di `ctype.h` leggono da sole (`_RuneLocale`): contano solo i tre elenchi.
#[repr(C)]
pub struct Runes { magic: [u8; 8], name: [u8; 32], f: [usize; 2], bad: i32, kind: [u32; 256], low: [i32; 256], up: [i32; 256], more: [usize; 12] }
data! {
    _DefaultRuneLocale: Runes = {
        let mut r = Runes { magic: *b"RuneMagA", name: *b"UTF-8\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0", f: [0; 2], bad: 0xFFFD, kind: [0; 256], low: [0; 256], up: [0; 256], more: [0; 12] };
        let mut i = 0;
        while i < 256 {
            if i < 128 { r.kind[i] = ascii(i as u32); }
            (r.low[i], r.up[i]) = if i < 128 { ((i as u8).to_ascii_lowercase() as i32, (i as u8).to_ascii_uppercase() as i32) } else { (i as i32, i as i32) };
            i += 1;
        }
        r
    };
    _CurrentRuneLocale: *const Runes = &raw const _DefaultRuneLocale;
    __mb_cur_max: i32 = 4;
}

macro_rules! is { ($($n:ident $w:ident $m:expr;)*) => { c! { $( fn $n(c: i32) -> i32 { (c as u32 <= 255 && c < 128 && ascii(c as u32) & $m != 0) as i32 } fn $w(c: i32) -> i32 { (class(c) & $m != 0) as i32 } )* } } }
is! { isalpha iswalpha A; isupper iswupper U; islower iswlower L; isdigit iswdigit D; isspace iswspace S; ispunct iswpunct P; iscntrl iswcntrl C; isblank iswblank B; isxdigit iswxdigit X; isalnum iswalnum A | D; isgraph iswgraph G; isprint iswprint R; }

pub fn encode(c: u32) -> Option<([u8; 4], usize)> {
    let mut b = [0; 4];
    let n = char::from_u32(c)?.encode_utf8(&mut b).len();
    Some((b, n))
}
pub unsafe fn wlen(s: *const u32) -> usize {
    // `read_volatile`: se no il compilatore riconosce il ciclo e chiama `wcslen`, cioè noi stessi.
    let mut n = 0;
    while s.add(n).read_volatile() != 0 { n += 1; }
    n
}
pub unsafe fn narrow(s: *const u32, n: usize) -> Vec<u8> {
    core::slice::from_raw_parts(s, n).iter().map(|&c| char::from_u32(c).unwrap_or('\u{FFFD}')).collect::<String>().into_bytes()
}
pub fn wide(b: &[u8]) -> Vec<u32> {
    String::from_utf8_lossy(b).chars().map(|c| c as u32).chain([0]).collect()
}

c! {
    fn __maskrune(c: i32, m: u64) -> i32 { (class(c) as u64 & m) as i32 }
    fn __maskrune_l(c: i32, m: u64, _l: usize) -> i32 { __maskrune(c, m) }
    fn __istype(c: i32, m: u64) -> i32 { (class(c) as u64 & m != 0) as i32 }
    fn __isctype(c: i32, m: u64) -> i32 { ((c as u32) < 128 && ascii(c as u32) as u64 & m != 0) as i32 }
    fn isascii(c: i32) -> i32 { ((c as u32) < 128) as i32 }
    fn tolower(c: i32) -> i32 { if (c as u32) < 128 { (c as u8).to_ascii_lowercase() as i32 } else { towlower(c) } }
    fn toupper(c: i32) -> i32 { if (c as u32) < 128 { (c as u8).to_ascii_uppercase() as i32 } else { towupper(c) } }
    fn towlower(c: i32) -> i32 { char::from_u32(c as u32).map_or(c, |x| { let mut i = x.to_lowercase(); match (i.next(), i.next()) { (Some(y), None) => y as i32, _ => c } }) }
    fn towupper(c: i32) -> i32 { char::from_u32(c as u32).map_or(c, |x| { let mut i = x.to_uppercase(); match (i.next(), i.next()) { (Some(y), None) => y as i32, _ => c } }) }
    fn wctype(n: *const u8) -> u32 { match bytes(n) { b"alpha" => A, b"upper" => U, b"lower" => L, b"digit" => D, b"space" => S, b"punct" => P, b"cntrl" => C, b"blank" => B, b"xdigit" => X, b"alnum" => A | D, b"graph" => G, b"print" => R, _ => 0 } }
    fn iswctype(c: i32, m: u32) -> i32 { (class(c) & m != 0) as i32 }
    // Quante colonne occupa: 0 i segni che si posano su un'altra lettera, 2 ideogrammi e faccine.
    fn wcwidth(c: i32) -> i32 {
        match c as u32 {
            0 => 0,
            1..=31 | 127..=159 => -1,
            0x300..=0x36F | 0x483..=0x489 | 0x591..=0x5BD | 0x610..=0x61A | 0x64B..=0x65F | 0x900..=0x902 | 0x93C | 0x941..=0x948 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0xE0100..=0xE01EF => 0,
            0x1100..=0x115F | 0x231A..=0x231B | 0x23E9..=0x23EC | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2705 | 0x274C | 0x2753..=0x2755 | 0x2795..=0x2797 | 0x2B1B..=0x2B1C | 0x2B50 | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xA960..=0xA97F
                | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F18E | 0x1F191..=0x1F19A | 0x1F200..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F900..=0x1F9FF | 0x1FA70..=0x1FAFF | 0x2_0000..=0x3_FFFD => 2,
            c if char::from_u32(c).is_none() => -1,
            _ => 1,
        }
    }
    fn wcswidth(s: *const u32, n: usize) -> i32 { let mut t = 0; for i in 0..n { let c = *s.add(i); if c == 0 { break; } let w = wcwidth(c as i32); if w < 0 { return -1; } t += w; } t }

    // Lo stato (`mbstate_t`) tiene i primi byte di una lettera arrivata a metà: quanti, poi i byte.
    fn mbrtowc(d: *mut u32, s: *const u8, n: usize, st: *mut u8) -> usize {
        let st = if st.is_null() { &raw mut STATE as *mut u8 } else { st };
        if s.is_null() { *st = 0; return 0; }
        if n == 0 { return usize::MAX - 1; }
        let have = (*st & 3) as usize;
        let mut b = [0u8; 4];
        for i in 0..have { b[i] = *st.add(1 + i); }
        for k in 0..n.min(4 - have) {
            b[have + k] = *s.add(k);
            match core::str::from_utf8(&b[..have + k + 1]) {
                Ok(t) => {
                    let c = t.chars().next().unwrap_or('\0') as u32;
                    if !d.is_null() { *d = c; }
                    *st = 0;
                    return if c == 0 { 0 } else { k + 1 };
                }
                Err(e) if e.error_len().is_some() => { *st = 0; fail(92); return usize::MAX; }
                _ => {}
            }
        }
        let now = have + n.min(4 - have);
        *st = now as u8;
        for i in 0..now.min(3) { *st.add(1 + i) = b[i]; }
        usize::MAX - 1
    }
    fn mbrtowc_l(d: *mut u32, s: *const u8, n: usize, st: *mut u8, _l: usize) -> usize { mbrtowc(d, s, n, st) }
    fn wcrtomb(d: *mut u8, c: u32, _st: *mut u8) -> usize {
        if d.is_null() { return 1; }
        let Some((b, n)) = encode(c) else { fail(92); return usize::MAX };
        core::ptr::copy_nonoverlapping(b.as_ptr(), d, n);
        n
    }
    fn mbtowc(d: *mut u32, s: *const u8, n: usize) -> i32 { let mut st = [0u8; 8]; let r = mbrtowc(d, s, n, st.as_mut_ptr()); if r > n { -1 } else { r as i32 } }
    fn wctomb(d: *mut u8, c: u32) -> i32 { if d.is_null() { 0 } else { wcrtomb(d, c, null_mut()) as i32 } }
    fn mbrlen(s: *const u8, n: usize, st: *mut u8) -> usize { mbrtowc(null_mut(), s, n, st) }
    fn mblen(s: *const u8, n: usize) -> i32 { mbtowc(null_mut(), s, n) }
    fn mbsinit(st: *const u8) -> i32 { (st.is_null() || *st == 0) as i32 }
    fn btowc(c: i32) -> i32 { if (c as u32) < 128 { c } else { -1 } }
    fn wctob(c: i32) -> i32 { if (c as u32) < 128 { c } else { -1 } }
    fn mbsnrtowcs(d: *mut u32, s: *mut *const u8, n: usize, max: usize, _st: *mut u8) -> usize {
        let (mut p, end, mut k) = (*s, (*s).wrapping_add(n), 0);
        while (d.is_null() || k < max) && p != end {
            let (mut c, mut st) = (0, [0u8; 8]);
            let r = mbrtowc(&mut c, p, (end as usize).wrapping_sub(p as usize).min(4), st.as_mut_ptr());
            if r == usize::MAX { if !d.is_null() { *s = p; } return r; }
            if r > 4 { p = end; break; }
            if !d.is_null() { *d.add(k) = c; }
            if c == 0 { p = null(); break; }
            (p, k) = (p.add(r), k + 1);
        }
        if !d.is_null() { *s = p; }
        k
    }
    fn wcsnrtombs(d: *mut u8, s: *mut *const u32, n: usize, max: usize, _st: *mut u8) -> usize {
        let (mut p, mut k, mut left) = (*s, 0, n);
        while left > 0 {
            let Some((b, m)) = encode(*p) else { if !d.is_null() { *s = p; } fail(92); return usize::MAX };
            if !d.is_null() && k + m > max { break; }
            if !d.is_null() { core::ptr::copy_nonoverlapping(b.as_ptr(), d.add(k), m); }
            if *p == 0 { p = null(); break; }
            (p, k, left) = (p.add(1), k + m, left - 1);
        }
        if !d.is_null() { *s = p; }
        k
    }
    fn mbsrtowcs(d: *mut u32, s: *mut *const u8, n: usize, st: *mut u8) -> usize { mbsnrtowcs(d, s, string::strlen(*s) + 1, n, st) }
    fn wcsrtombs(d: *mut u8, s: *mut *const u32, n: usize, st: *mut u8) -> usize { wcsnrtombs(d, s, usize::MAX, n, st) }
    fn mbstowcs(d: *mut u32, s: *const u8, n: usize) -> usize { let mut s = s; mbsrtowcs(d, &mut s, n, null_mut()) }
    fn wcstombs(d: *mut u8, s: *const u32, n: usize) -> usize { let mut s = s; wcsrtombs(d, &mut s, n, null_mut()) }

    fn wcslen(s: *const u32) -> usize { wlen(s) }
    fn wcsnlen(s: *const u32, n: usize) -> usize { (0..n).take_while(|&i| *s.add(i) != 0).count() }
    fn wcscpy(d: *mut u32, s: *const u32) -> *mut u32 { core::ptr::copy(s, d, wlen(s) + 1); d }
    fn wcsncpy(d: *mut u32, s: *const u32, n: usize) -> *mut u32 { let k = wcsnlen(s, n); core::ptr::copy(s, d, k); core::ptr::write_bytes(d.add(k), 0, n - k); d }
    fn wcscat(d: *mut u32, s: *const u32) -> *mut u32 { wcscpy(d.add(wlen(d)), s); d }
    fn wcsncmp(a: *const u32, b: *const u32, n: usize) -> i32 { for i in 0..n { let (x, y) = (*a.add(i) as i32, *b.add(i) as i32); if x != y { return if x < y { -1 } else { 1 }; } if x == 0 { break; } } 0 }
    fn wcscmp(a: *const u32, b: *const u32) -> i32 { wcsncmp(a, b, usize::MAX) }
    fn wcstok(s: *mut u32, stop: *const u32, at: *mut *mut u32) -> *mut u32 {
        let (mut p, is) = (if s.is_null() { *at } else { s }, |c: u32| c != 0 && !wcschr(stop, c).is_null());
        if p.is_null() { return p; }
        while is(*p) { p = p.add(1); }
        if *p == 0 { *at = null_mut(); return null_mut(); }
        let mut z = p;
        while *z != 0 && !is(*z) { z = z.add(1); }
        if *z == 0 { *at = null_mut(); } else { *z = 0; *at = z.add(1); }
        p
    }
    fn wcschr(s: *const u32, c: u32) -> *const u32 { (0..=wlen(s)).map(|i| s.add(i)).find(|&p| *p == c).unwrap_or(null()) }
    fn wcsrchr(s: *const u32, c: u32) -> *const u32 { (0..=wlen(s)).rev().map(|i| s.add(i)).find(|&p| *p == c).unwrap_or(null()) }
    fn wcsstr(s: *const u32, w: *const u32) -> *const u32 { let n = wlen(w); (0..=wlen(s)).map(|i| s.add(i)).find(|&p| wcsncmp(p, w, n) == 0).unwrap_or(null()) }
    fn wcsdup(s: *const u32) -> *mut u32 { give(core::slice::from_raw_parts(s, wlen(s) + 1)) }
    fn wcsxfrm(d: *mut u32, s: *const u32, n: usize) -> usize { let k = wlen(s); if k < n { wcscpy(d, s); } k }
    fn wmemcpy(d: *mut u32, s: *const u32, n: usize) -> *mut u32 { core::ptr::copy(s, d, n); d }
    fn wmemset(d: *mut u32, c: u32, n: usize) -> *mut u32 { for i in 0..n { *d.add(i) = c; } d }
    fn wmemchr(s: *const u32, c: u32, n: usize) -> *const u32 { (0..n).map(|i| s.add(i)).find(|&p| *p == c).unwrap_or(null()) }
    fn wmemcmp(a: *const u32, b: *const u32, n: usize) -> i32 { for i in 0..n { let (x, y) = (*a.add(i) as i32, *b.add(i) as i32); if x != y { return if x < y { -1 } else { 1 }; } } 0 }

    fn setlocale(_c: i32, n: *const u8) -> *const u8 {
        if n.is_null() { return if UTF8 { c"en_US.UTF-8" } else { c"C" }.as_ptr().cast(); }
        let n = bytes(n);
        if n.is_empty() || n.ends_with(b"UTF-8") || n == b"C" || n == b"POSIX" { UTF8 = n.len() > 1 && n != b"POSIX" || n.is_empty(); setlocale(0, null()) } else { null() }
    }
    fn newlocale(_m: i32, _n: *const u8, _b: usize) -> usize { &raw const LCONV as usize }
    fn duplocale(l: usize) -> usize { l }
    fn freelocale(_l: usize) -> i32 { 0 }
    fn uselocale(_l: usize) -> usize { usize::MAX }
    fn querylocale(_m: i32, _l: usize) -> *const u8 { setlocale(0, null()) }
    fn ___mb_cur_max() -> i32 { 4 }
    fn ___mb_cur_max_l(_l: usize) -> i32 { 4 }
    fn localeconv() -> *const Lconv { &raw const LCONV }
    fn nl_langinfo(i: i32) -> *const u8 {
        const DAYS: &str = "Sunday\0Monday\0Tuesday\0Wednesday\0Thursday\0Friday\0Saturday\0Sun\0Mon\0Tue\0Wed\0Thu\0Fri\0Sat\0January\0February\0March\0April\0May\0June\0July\0August\0September\0October\0November\0December\0Jan\0Feb\0Mar\0Apr\0May\0Jun\0Jul\0Aug\0Sep\0Oct\0Nov\0Dec\0";
        let pick = |k: i32| { let mut p = DAYS.as_ptr(); for _ in 0..k { p = p.add(string::strlen(p) + 1); } p };
        match i { 0 => c"UTF-8".as_ptr().cast(), 1 => c"%a %b %e %H:%M:%S %Y".as_ptr().cast(), 2 => c"%m/%d/%y".as_ptr().cast(), 3 => c"%H:%M:%S".as_ptr().cast(), 4 => c"%I:%M:%S %p".as_ptr().cast(), 5 => c"AM".as_ptr().cast(), 6 => c"PM".as_ptr().cast(),
            7..=44 => pick(i - 7), 50 => c".".as_ptr().cast(), 52 => c"^[yY]".as_ptr().cast(), 53 => c"^[nN]".as_ptr().cast(), _ => c"".as_ptr().cast() }
    }
    fn nl_langinfo_l(i: i32, _l: usize) -> *const u8 { nl_langinfo(i) }
    fn catopen(_n: *const u8, _f: i32) -> isize { fail(2) as isize }
    fn catgets(_c: isize, _s: i32, _n: i32, d: *const u8) -> *const u8 { d }
    fn catclose(_c: isize) -> i32 { 0 }
}
// Con la lingua per argomento in più: è sempre la stessa.
also! {
    "___tolower" towlower; "___toupper" towupper; "__tolower" tolower; "__toupper" toupper; "___tolower_l" towlower; "___toupper_l" towupper; "tolower_l" tolower; "toupper_l" toupper; "towlower_l" towlower; "towupper_l" towupper;
    "wctype_l" wctype; "iswctype_l" iswctype; "btowc_l" btowc; "wctob_l" wctob; "mbtowc_l" mbtowc; "mbrlen_l" mbrlen; "mbsrtowcs_l" mbsrtowcs; "mbsnrtowcs_l" mbsnrtowcs; "wcrtomb_l" wcrtomb; "wcsnrtombs_l" wcsnrtombs; "wcsrtombs_l" wcsrtombs;
    "localeconv_l" localeconv; "wcscoll" wcscmp; "wcscoll_l" wcscmp; "wcsxfrm_l" wcsxfrm; "wmemmove" wmemcpy;
    "isalpha_l" isalpha; "isupper_l" isupper; "islower_l" islower; "isdigit_l" isdigit; "isspace_l" isspace; "isxdigit_l" isxdigit; "isalnum_l" isalnum; "isprint_l" isprint;
}
static mut STATE: [u8; 8] = [0; 8];
static mut UTF8: bool = false;

#[repr(C)]
pub struct Lconv { text: [*const u8; 10], num: [u8; 16] }
const NO: *const u8 = c"".as_ptr().cast();
static mut LCONV: Lconv = Lconv { text: [c".".as_ptr().cast(), NO, NO, NO, NO, NO, NO, NO, NO, NO], num: [127; 16] };

/// Le codifiche che `iconv` sa: UTF-8, 16 e 32 (`true`: prima il byte alto), Latin-1, Windows 1252 e ASCII.
#[derive(Clone, Copy, PartialEq)]
enum Code { Eight, Sixteen(bool), Full(bool), One, Win, Plain }
struct Turn { to: Code, from: Code, skip: bool, near: bool, head: bool }
const WIN: [u16; 32] = [0x20AC, 0, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0, 0x17D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0, 0x17E, 0x178];
fn code(n: &str) -> Option<Code> {
    Some(match &*n.split("//").next()?.to_uppercase().replace(['-', '_', ' '], "") {
        "UTF8" | "UTF8MAC" | "" | "CHAR" => Code::Eight, "UTF16" | "UTF16BE" | "UCS2" | "UCS2BE" | "UNICODEBIG" => Code::Sixteen(true), "UTF16LE" | "UCS2LE" | "UCS2INTERNAL" | "UNICODELITTLE" => Code::Sixteen(false),
        "UTF32" | "UTF32BE" | "UCS4" | "UCS4BE" => Code::Full(true), "UTF32LE" | "UCS4LE" | "UCS4INTERNAL" | "WCHART" => Code::Full(false),
        "ISO88591" | "LATIN1" | "L1" => Code::One, "CP1252" | "WINDOWS1252" | "MSANSI" => Code::Win, "ASCII" | "USASCII" | "ANSIX3.41968" | "646" => Code::Plain, _ => return None,
    })
}
impl Code {
    /// La prima lettera di `b` e quanti byte occupa; se no l'errore: 22 è a metà, 92 non è scritta giusta.
    fn read(self, b: &[u8]) -> Result<(char, usize), i32> {
        let n2 = |i: usize, hi: bool| b.get(i..i + 2).map(|c| if hi { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).ok_or(22);
        match self {
            Code::Eight => {
                let n = match b[0] { 0..0x80 => 1, 0xC2..0xE0 => 2, 0xE0..0xF0 => 3, 0xF0..0xF5 => 4, _ => return Err(92) };
                match core::str::from_utf8(&b[..n.min(b.len())]) { Ok(t) => t.chars().next().map(|c| (c, n)).ok_or(92), Err(e) => Err(if e.error_len().is_none() { 22 } else { 92 }) }
            }
            Code::Sixteen(h) => { let a = n2(0, h)?; if a & 0xF800 != 0xD800 { return char::from_u32(a as u32).map(|c| (c, 2)).ok_or(92); } char::decode_utf16([a, n2(2, h)?]).next().and_then(|c| c.ok()).map(|c| (c, 4)).ok_or(92) }
            Code::Full(h) => { let c: [u8; 4] = b.get(..4).ok_or(22)?.try_into().map_err(|_| 22)?; char::from_u32(if h { u32::from_be_bytes(c) } else { u32::from_le_bytes(c) }).map(|c| (c, 4)).ok_or(92) }
            Code::Win if (0x80..0xA0).contains(&b[0]) => match WIN[b[0] as usize - 0x80] { 0 => Err(92), c => Ok((char::from_u32(c as u32).unwrap_or(' '), 1)) },
            Code::Plain if b[0] > 127 => Err(92),
            _ => Ok((b[0] as char, 1)),
        }
    }
    fn write(self, c: char, o: &mut [u8; 4]) -> Option<usize> {
        let k = c as u32;
        Some(match self {
            Code::Eight => c.encode_utf8(o).len(),
            Code::Sixteen(h) => { let mut t = [0; 2]; let n = c.encode_utf16(&mut t).len(); for i in 0..n { o[i * 2..i * 2 + 2].copy_from_slice(&if h { t[i].to_be_bytes() } else { t[i].to_le_bytes() }); } n * 2 }
            Code::Full(h) => { *o = if h { k.to_be_bytes() } else { k.to_le_bytes() }; 4 }
            Code::Win if (0x80..0xA0).contains(&k) || k > 255 => { o[0] = WIN.iter().position(|&w| w != 0 && w as u32 == k)? as u8 + 0x80; 1 }
            _ => { if k > if self == Code::Plain { 127 } else { 255 } { return None; } o[0] = k as u8; 1 }
        })
    }
}
c! {
    fn iconv_open(to: *const u8, from: *const u8) -> *mut Turn {
        let (t, f) = (crate::text(to), crate::text(from));
        let (Some(a), Some(b)) = (code(&t), code(&f)) else { fail(22); return usize::MAX as *mut Turn };
        let head = matches!(t.to_uppercase().split("//").next(), Some("UTF-16" | "UTF16" | "UTF-32" | "UTF32"));
        alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Turn { to: a, from: b, skip: t.contains("IGNORE"), near: t.contains("TRANSLIT"), head }))
    }
    fn iconv_close(t: *mut Turn) -> i32 { if !t.is_null() && t as usize != usize::MAX { drop(alloc::boxed::Box::from_raw(t)); } 0 }
    fn iconv(t: *mut Turn, i: *mut *const u8, left: *mut usize, o: *mut *mut u8, room: *mut usize) -> isize {
        if t as usize == usize::MAX || t.is_null() { return fail(9) as isize; }
        let (t, mut odd) = (&mut *t, 0);
        if i.is_null() || (*i).is_null() { return 0; }
        let mut b = [0u8; 4];
        let mut put = |b: &[u8]| { if b.len() > *room { return false; } core::ptr::copy_nonoverlapping(b.as_ptr(), *o, b.len()); *o = (*o).add(b.len()); *room -= b.len(); true };
        // UTF-16 senza dire quale comincia col segno dell'ordine.
        if t.head && *left > 0 { let n = t.to.write('\u{FEFF}', &mut b).unwrap_or(0); if !put(&b[..n]) { return fail(7) as isize; } t.head = false; }
        while *left > 0 {
            let (c, n) = match t.from.read(core::slice::from_raw_parts(*i, *left)) { Ok(c) => c, Err(92) if t.skip => { odd += 1; *i = (*i).add(1); *left -= 1; continue } Err(e) => return fail(e) as isize };
            if let Some(m) = t.to.write(c, &mut b) { if !put(&b[..m]) { return fail(7) as isize; } } else if t.near { odd += 1; if !put(b"?") { return fail(7) as isize; } } else if !t.skip { return fail(92) as isize; }
            *i = (*i).add(n);
            *left -= n;
        }
        odd
    }
}
