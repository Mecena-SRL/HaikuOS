//! `stdlib.h`: memoria, numeri scritti come testo, ordinamento, ambiente, locale.
use crate::*;
use alloc::format;
use core::ptr::null_mut;

/// Pezzi piccoli presi e resi senza passare dal sistema: una lista di liberi per ogni multiplo di 16 byte.
/// Davanti a ogni pezzo 16 byte: la classe (0: chiesto al sistema) e la lunghezza.
const SMALL: usize = 1024;
const ARENA: usize = 1 << 18;
struct Pool {
    free: [*mut u8; SMALL / 16 + 1],
    at: *mut u8,
    left: usize,
    lock: Lock,
}
static mut POOL: Pool = Pool { free: [null_mut(); SMALL / 16 + 1], at: null_mut(), left: 0, lock: Lock::new() };

unsafe fn head(p: *mut u8) -> *mut [usize; 2] {
    p.sub(16).cast()
}

/// Un numero intero scritto in base `base` (0: la si capisce dal testo): valore e byte usati.
pub fn int(s: &[u8], base: i32, unsigned: bool) -> (u64, usize) {
    let mut i = s.iter().take_while(|c| matches!(c, 9..=13 | 32)).count();
    let neg = s.get(i) == Some(&b'-');
    i += (neg || s.get(i) == Some(&b'+')) as usize;
    let hex = s.get(i) == Some(&b'0') && s.get(i + 1).is_some_and(|c| c | 32 == b'x') && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit);
    let base = match base { 0 if hex => 16, 0 if s.get(i) == Some(&b'0') => 8, 0 => 10, b => b as u64 };
    if base == 16 && hex { i += 2; }
    let (start, mut v, mut over) = (i, 0u64, false);
    while let Some(d) = s.get(i).and_then(|&c| (c as char).to_digit(36)).filter(|&d| (d as u64) < base) {
        match v.checked_mul(base).and_then(|x| x.checked_add(d as u64)) { Some(x) => v = x, None => over = true }
        i += 1;
    }
    if i == start { return (0, 0); }
    let v = if unsigned {
        if over { u64::MAX } else if neg { v.wrapping_neg() } else { v }
    } else if neg {
        if over || v > 1 << 63 { 1 << 63 } else { v.wrapping_neg() }
    } else if over { i64::MAX as u64 } else { v.min(if unsigned { u64::MAX } else { i64::MAX as u64 }) };
    if over { unsafe { fail(34) }; }
    (v, i)
}

/// Un numero con la virgola: valore e byte usati.
pub fn float(s: &[u8]) -> (f64, usize) {
    let a = s.iter().take_while(|c| matches!(c, 9..=13 | 32)).count();
    let neg = s.get(a) == Some(&b'-');
    let mut i = a + (neg || s.get(a) == Some(&b'+')) as usize;
    let sign = |v: f64| if neg { -v } else { v };
    let word = |w: &[u8]| s.get(i..i + w.len()).is_some_and(|x| x.eq_ignore_ascii_case(w));
    if word(b"infinity") { return (sign(f64::INFINITY), i + 8); }
    if word(b"inf") { return (sign(f64::INFINITY), i + 3); }
    if word(b"nan") { return (sign(f64::NAN), i + 3); }
    let digits = |mut i: usize, hex: bool| { while s.get(i).is_some_and(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }) { i += 1; } i };
    let exponent = |i: usize, mark: u8| -> (i32, usize) {
        if s.get(i).is_none_or(|c| c | 32 != mark) { return (0, i); }
        let j = i + 1 + matches!(s.get(i + 1), Some(b'+' | b'-')) as usize;
        let e = digits(j, false);
        if e == j { return (0, i); }
        let v = s[j..e].iter().fold(0i32, |v, c| (v * 10 + (c - b'0') as i32).min(99_999));
        (if s[i + 1] == b'-' { -v } else { v }, e)
    };
    if word(b"0x") {
        let (start, mut v, mut e, mut j, mut dot) = (i + 2, 0u64, 0i32, i + 2, false);
        while let Some(&c) = s.get(j) {
            match (c as char).to_digit(16) {
                Some(d) if v >> 59 == 0 => { v = v << 4 | d as u64; e -= 4 * dot as i32; }
                Some(d) => { v |= (d != 0) as u64; e += 4 * !dot as i32; }
                None if c == b'.' && !dot => dot = true,
                None => break,
            }
            j += 1;
        }
        if j > start + dot as usize {
            let (x, j) = exponent(j, b'p');
            return (sign(libm::ldexp(v as f64, e + x)), j);
        }
    }
    let start = i;
    i = digits(i, false);
    let mut n = i - start;
    if s.get(i) == Some(&b'.') { let e = digits(i + 1, false); n += e - i - 1; if n > 0 { i = e; } }
    if n == 0 { return (0.0, 0); }
    let (_, i) = exponent(i, b'e');
    let v = core::str::from_utf8(&s[start..i]).ok().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
    if v.is_infinite() { unsafe { fail(34) }; }
    (sign(v), i)
}

unsafe fn end<T>(s: *const T, e: *mut *const T, n: usize) {
    if !e.is_null() { *e = s.add(n); }
}
/// ASCII del testo largo, un byte per unità: basta per i numeri.
unsafe fn ascii(s: *const u16) -> Vec<u8> {
    units(s).iter().map(|&c| if c < 128 { c as u8 } else { 0xFF }).collect()
}
unsafe fn long(v: u64) -> i32 {
    i32::try_from(v as i64).unwrap_or_else(|_| { fail(34); if (v as i64) < 0 { i32::MIN } else { i32::MAX } })
}
unsafe fn ulong(v: u64) -> u32 {
    if v > u32::MAX as u64 && (v as i64) < -(u32::MAX as i64) || v as i64 > u32::MAX as i64 { fail(34); u32::MAX } else { v as u32 }
}
macro_rules! parse { ($($n:ident $w:ident $r:ty, $uns:literal, $f:expr;)*) => { c! { $(
    fn $n(s: *const u8, e: *mut *const u8, base: i32) -> $r { let (v, k) = int(bytes(s), base, $uns); end(s, e, k); $f(v) }
    fn $w(s: *const u16, e: *mut *const u16, base: i32) -> $r { let (v, k) = int(&ascii(s), base, $uns); end(s, e, k); $f(v) }
)* } } }
parse! {
    strtol wcstol i32, false, |v| long(v);
    strtoul wcstoul u32, true, |v| ulong(v);
    strtoll wcstoll i64, false, |v| v as i64;
    strtoull wcstoull u64, true, |v| v;
    _strtoi64 _wcstoi64 i64, false, |v| v as i64;
    _strtoui64 _wcstoui64 u64, true, |v| v;
    strtoimax wcstoimax i64, false, |v| v as i64;
    strtoumax wcstoumax u64, true, |v| v;
}

/// Un numero in base `r` come testo.
fn digits(mut v: u64, r: i32, neg: bool) -> Vec<u8> {
    let mut o = Vec::new();
    loop {
        o.push(char::from_digit((v % r as u64) as u32, r as u32).unwrap_or('0') as u8);
        v /= r as u64;
        if v == 0 { break; }
    }
    if neg { o.push(b'-'); }
    o.reverse();
    o.push(0);
    o
}
macro_rules! show { ($($n:ident $s:ident $w:ident $ws:ident $t:ty;)*) => { c! { $(
    fn $n(v: $t, b: *mut u8, r: i32) -> *mut u8 { $s(v, b, 128, r); b }
    fn $s(v: $t, b: *mut u8, n: usize, r: i32) -> i32 {
        #[allow(unused_comparisons)]
        let neg = r == 10 && v < 0;
        let t = digits(if neg { (v as i64).unsigned_abs() } else { v as u64 & (u64::MAX >> (64 - <$t>::BITS)) }, r.clamp(2, 36), neg);
        if t.len() > n { return 34; }
        core::ptr::copy_nonoverlapping(t.as_ptr(), b, t.len());
        0
    }
    fn $w(v: $t, b: *mut u16, r: i32) -> *mut u16 { $ws(v, b, 128, r); b }
    fn $ws(v: $t, b: *mut u16, n: usize, r: i32) -> i32 {
        let mut t = [0u8; 72];
        $s(v, t.as_mut_ptr(), 72, r);
        let k = string::strlen(t.as_ptr()) + 1;
        if k > n { return 34; }
        for i in 0..k { *b.add(i) = t[i] as u16; }
        0
    }
)* } } }
show! { _itoa _itoa_s _itow _itow_s i32; _ltoa _ltoa_s _ltow _ltow_s i32; _ultoa _ultoa_s _ultow _ultow_s u32; _i64toa _i64toa_s _i64tow _i64tow_s i64; _ui64toa _ui64toa_s _ui64tow _ui64tow_s u64; }

type Cmp = unsafe extern "C" fn(*const u8, *const u8) -> i32;
/// Ordina con un mucchio: sempre `n log n`, senza memoria in più.
unsafe fn sort(b: *mut u8, n: usize, w: usize, cmp: &mut dyn FnMut(*const u8, *const u8) -> i32) {
    let at = |i: usize| b.add(i * w);
    let sink = |mut i: usize, n: usize, cmp: &mut dyn FnMut(*const u8, *const u8) -> i32| loop {
        let mut c = 2 * i + 1;
        if c >= n { break; }
        if c + 1 < n && cmp(at(c), at(c + 1)) < 0 { c += 1; }
        if cmp(at(i), at(c)) >= 0 { break; }
        core::ptr::swap_nonoverlapping(at(i), at(c), w);
        i = c;
    };
    for i in (0..n / 2).rev() { sink(i, n, cmp); }
    for e in (1..n).rev() { core::ptr::swap_nonoverlapping(at(0), at(e), w); sink(0, e, cmp); }
}

/// Ambiente: `NOME=valore`, con lo zero in fondo.
static mut ENV: Vec<(*mut u8, *mut u16)> = Vec::new();
#[no_mangle]
pub static mut _environ: *mut *mut u8 = null_mut();
#[no_mangle]
pub static mut _wenviron: *mut *mut u16 = null_mut();
#[no_mangle]
pub static mut __initenv: *mut *mut u8 = null_mut();
#[no_mangle]
pub static mut __winitenv: *mut *mut u16 = null_mut();

/// Rifà le due tabelle che i programmi leggono da soli.
unsafe fn publish() {
    let env = &*&raw const ENV;
    let a: Vec<_> = env.iter().map(|e| e.0).chain([null_mut()]).collect();
    let w: Vec<_> = env.iter().map(|e| e.1).chain([null_mut()]).collect();
    (_environ, _wenviron) = (give(&a), give(&w));
}
pub unsafe fn init() {
    let mut p = GetEnvironmentStringsW();
    while *p != 0 {
        let e = units(p);
        if e[0] != b'=' as u16 { (*&raw mut ENV).push((string::_strdup([narrow(e), [0].into()].concat().as_ptr()), string::_wcsdup(p))); }
        p = p.add(e.len() + 1);
    }
    publish();
    (__initenv, __winitenv) = (_environ, _wenviron);
}
unsafe fn find(k: &[u8]) -> Option<usize> {
    (*&raw const ENV).iter().position(|e| { let e = bytes(e.0); e.len() > k.len() && e[k.len()] == b'=' && e[..k.len()].eq_ignore_ascii_case(k) })
}
unsafe fn set(k: &[u8], v: &[u8]) -> i32 {
    if k.is_empty() || k.contains(&b'=') { return fail(22); }
    let e = [k, b"=", v, b"\0"].concat();
    let env = &mut *&raw mut ENV;
    match (find(k), v.is_empty()) {
        (Some(i), true) => _ = env.remove(i),
        (None, true) => {}
        (at, _) => { let x = (give(&e), give(&wide(&e[..e.len() - 1]))); match at { Some(i) => env[i] = x, None => env.push(x) } }
    }
    publish();
    let w = wide(v);
    SetEnvironmentVariableW(wide(k).as_ptr(), if v.is_empty() { core::ptr::null() } else { w.as_ptr() });
    0
}

/// `struct lconv`: punto per i decimali, tutto il resto vuoto.
#[repr(C)]
pub struct Lconv {
    text: [*const u8; 10],
    num: [u8; 8],
    wide: [*const u16; 8],
}
static mut LCONV: Lconv = {
    let mut text = [c"".as_ptr().cast(); 10];
    text[0] = c".".as_ptr().cast();
    let mut wide = [&0u16 as *const u16; 8];
    wide[0] = [b'.' as u16, 0].as_ptr();
    Lconv { text, num: [127; 8], wide }
};

static mut SEED: u32 = 1;

c! {
    fn malloc(n: usize) -> *mut u8 {
        if n > SMALL {
            let p = if n > isize::MAX as usize { null_mut() } else { HeapAlloc(GetProcessHeap(), 0, n + 16) };
            if p.is_null() { thread().errno = 12; return p; }
            *(p as *mut [usize; 2]) = [0, n];
            return p.add(16);
        }
        let c = n.div_ceil(16).max(1);
        let s = &mut *&raw mut POOL;
        s.lock.take();
        let mut p = s.free[c];
        if !p.is_null() {
            s.free[c] = *(p as *mut *mut u8);
        } else {
            let need = 16 + 16 * c;
            if s.left < need { (s.at, s.left) = (HeapAlloc(GetProcessHeap(), 0, ARENA), ARENA); }
            if s.at.is_null() { s.left = 0; } else { p = s.at.add(16); (s.at, s.left) = (s.at.add(need), s.left - need); }
        }
        s.lock.leave();
        if !p.is_null() { *head(p) = [c, n]; }
        p
    }
    fn free(p: *mut u8) {
        if p.is_null() { return; }
        let c = (*head(p))[0];
        if c == 0 || c > SMALL / 16 { HeapFree(GetProcessHeap(), 0, p.sub(16)); return; }
        let s = &mut *&raw mut POOL;
        s.lock.take();
        *(p as *mut *mut u8) = s.free[c];
        s.free[c] = p;
        s.lock.leave();
    }
    fn calloc(a: usize, b: usize) -> *mut u8 {
        let Some(n) = a.checked_mul(b) else { return null_mut() };
        let p = malloc(n);
        if !p.is_null() { core::ptr::write_bytes(p, 0, n); }
        p
    }
    fn realloc(p: *mut u8, n: usize) -> *mut u8 {
        if p.is_null() { return malloc(n); }
        if n == 0 { free(p); return null_mut(); }
        let [c, old] = *head(p);
        if c != 0 && n <= 16 * c { (*head(p))[1] = n; return p; }
        if c == 0 && n > SMALL && n < isize::MAX as usize {
            let q = HeapReAlloc(GetProcessHeap(), 0, p.sub(16), n + 16);
            if q.is_null() { return q; }
            (*(q as *mut [usize; 2]))[1] = n;
            return q.add(16);
        }
        let q = malloc(n);
        if !q.is_null() { core::ptr::copy_nonoverlapping(p, q, n.min(old)); free(p); }
        q
    }
    fn _msize(p: *mut u8) -> usize { (*head(p))[1] }
    fn _expand(p: *mut u8, n: usize) -> *mut u8 { let c = (*head(p))[0]; if c != 0 && n <= 16 * c { realloc(p, n) } else { null_mut() } }
    fn _recalloc(p: *mut u8, a: usize, b: usize) -> *mut u8 {
        let Some(n) = a.checked_mul(b) else { return null_mut() };
        let old = if p.is_null() { 0 } else { _msize(p) };
        let q = realloc(p, n);
        if !q.is_null() && n > old { core::ptr::write_bytes(q.add(old), 0, n - old); }
        q
    }
    // Il pezzo vero sta scritto subito prima di quello allineato.
    fn _aligned_malloc(n: usize, a: usize) -> *mut u8 {
        let p = malloc(n + a + 8);
        if p.is_null() { return p; }
        let q = p.add(8).add((p as usize + 8).wrapping_neg() & (a - 1));
        *(q.sub(8) as *mut *mut u8) = p;
        q
    }
    fn _aligned_free(q: *mut u8) { if !q.is_null() { free(*(q.sub(8) as *mut *mut u8)); } }
    fn _aligned_realloc(q: *mut u8, n: usize, a: usize) -> *mut u8 {
        let r = _aligned_malloc(n, a);
        if !q.is_null() && !r.is_null() {
            let p = *(q.sub(8) as *mut *mut u8);
            core::ptr::copy_nonoverlapping(q, r, n.min(_msize(p) - (q as usize - p as usize)));
            free(p);
        }
        r
    }
    fn _heapchk() -> i32 { -2 }
    fn _heapmin() -> i32 { 0 }
    fn _set_new_mode(_m: i32) -> i32 { 0 }
    fn _query_new_mode() -> i32 { 0 }
    fn _callnewh(_n: usize) -> i32 { 0 }
    fn _get_heap_handle() -> usize { GetProcessHeap() }

    fn atoi(s: *const u8) -> i32 { int(bytes(s), 10, false).0 as i32 }
    fn atol(s: *const u8) -> i32 { atoi(s) }
    fn atoll(s: *const u8) -> i64 { int(bytes(s), 10, false).0 as i64 }
    fn _atoi64(s: *const u8) -> i64 { atoll(s) }
    fn _wtoi(s: *const u16) -> i32 { int(&ascii(s), 10, false).0 as i32 }
    fn _wtol(s: *const u16) -> i32 { _wtoi(s) }
    fn _wtoi64(s: *const u16) -> i64 { int(&ascii(s), 10, false).0 as i64 }
    fn atof(s: *const u8) -> f64 { float(bytes(s)).0 }
    fn _wtof(s: *const u16) -> f64 { float(&ascii(s)).0 }
    fn strtod(s: *const u8, e: *mut *const u8) -> f64 { let (v, k) = float(bytes(s)); end(s, e, k); v }
    fn strtold(s: *const u8, e: *mut *const u8) -> f64 { strtod(s, e) }
    fn strtof(s: *const u8, e: *mut *const u8) -> f32 { strtod(s, e) as f32 }
    fn wcstod(s: *const u16, e: *mut *const u16) -> f64 { let (v, k) = float(&ascii(s)); end(s, e, k); v }
    fn wcstof(s: *const u16, e: *mut *const u16) -> f32 { wcstod(s, e) as f32 }
    fn _strtod_l(s: *const u8, e: *mut *const u8, _l: usize) -> f64 { strtod(s, e) }
    fn _gcvt(v: f64, n: i32, b: *mut u8) -> *mut u8 {
        let mut o = Vec::new();
        fmt::format(&mut o, b"%.*g\0", [n as u64, v.to_bits()].as_ptr(), false);
        core::ptr::copy_nonoverlapping(o.as_ptr(), b, o.len());
        b
    }

    fn qsort(b: *mut u8, n: usize, w: usize, f: Cmp) { sort(b, n, w, &mut |a, b| f(a, b)) }
    fn qsort_s(b: *mut u8, n: usize, w: usize, f: unsafe extern "C" fn(usize, *const u8, *const u8) -> i32, x: usize) { sort(b, n, w, &mut |a, b| f(x, a, b)) }
    fn _lfind(k: *const u8, b: *const u8, n: *const u32, w: u32, f: Cmp) -> *const u8 {
        (0..*n as usize).map(|i| b.add(i * w as usize)).find(|&p| f(k, p) == 0).unwrap_or(core::ptr::null())
    }
    fn _swab(a: *const u8, b: *mut u8, n: i32) {
        for i in (0..n.max(0) as usize & !1).step_by(2) { let (x, y) = (*a.add(i), *a.add(i + 1)); (*b.add(i), *b.add(i + 1)) = (y, x); }
    }
    fn bsearch(k: *const u8, b: *const u8, n: usize, w: usize, f: Cmp) -> *const u8 {
        let (mut lo, mut hi) = (0, n);
        while lo < hi {
            let m = (lo + hi) / 2;
            match f(k, b.add(m * w)) { 0 => return b.add(m * w), c if c < 0 => hi = m, _ => lo = m + 1 }
        }
        core::ptr::null()
    }
    fn srand(s: u32) { SEED = s; }
    fn rand() -> i32 { SEED = SEED.wrapping_mul(214_013).wrapping_add(2_531_011); (SEED >> 16 & 0x7FFF) as i32 }
    fn rand_s(o: *mut u32) -> i32 { ProcessPrng(o.cast(), 4); 0 }
    fn abs(v: i32) -> i32 { v.wrapping_abs() }
    fn labs(v: i32) -> i32 { v.wrapping_abs() }
    fn llabs(v: i64) -> i64 { v.wrapping_abs() }
    fn _abs64(v: i64) -> i64 { v.wrapping_abs() }
    fn _rotl(v: u32, n: i32) -> u32 { v.rotate_left(n as u32 & 31) }
    fn _rotr(v: u32, n: i32) -> u32 { v.rotate_right(n as u32 & 31) }
    fn _rotl64(v: u64, n: i32) -> u64 { v.rotate_left(n as u32 & 63) }
    fn _rotr64(v: u64, n: i32) -> u64 { v.rotate_right(n as u32 & 63) }
    fn _byteswap_ushort(v: u16) -> u16 { v.swap_bytes() }
    fn _byteswap_ulong(v: u32) -> u32 { v.swap_bytes() }
    fn _byteswap_uint64(v: u64) -> u64 { v.swap_bytes() }

    fn __p__environ() -> *mut *mut *mut u8 { &raw mut _environ }
    fn __p__wenviron() -> *mut *mut *mut u16 { &raw mut _wenviron }
    fn getenv(k: *const u8) -> *const u8 { let k = bytes(k); find(k).map_or(core::ptr::null(), |i| (&(*&raw const ENV))[i].0.add(k.len() + 1)) }
    fn _wgetenv(k: *const u16) -> *const u16 { let k = units(k); find(&narrow(k)).map_or(core::ptr::null(), |i| (&(*&raw const ENV))[i].1.add(k.len() + 1)) }
    fn getenv_s(got: *mut usize, b: *mut u8, n: usize, k: *const u8) -> i32 {
        let v = getenv(k);
        *got = if v.is_null() { 0 } else { string::strlen(v) + 1 };
        if *got == 0 { if n > 0 { *b = 0; } 0 } else if n < *got { 34 } else { string::strcpy(b, v); 0 }
    }
    fn _wgetenv_s(got: *mut usize, b: *mut u16, n: usize, k: *const u16) -> i32 {
        let v = _wgetenv(k);
        *got = if v.is_null() { 0 } else { string::wcslen(v) + 1 };
        if *got == 0 { if n > 0 { *b = 0; } 0 } else if n < *got { 34 } else { string::wcscpy(b, v); 0 }
    }
    fn _dupenv_s(o: *mut *mut u8, n: *mut usize, k: *const u8) -> i32 {
        *o = string::_strdup(getenv(k));
        if !n.is_null() { *n = if (*o).is_null() { 0 } else { string::strlen(*o) + 1 }; }
        0
    }
    fn _wdupenv_s(o: *mut *mut u16, n: *mut usize, k: *const u16) -> i32 {
        *o = string::_wcsdup(_wgetenv(k));
        if !n.is_null() { *n = if (*o).is_null() { 0 } else { string::wcslen(*o) + 1 }; }
        0
    }
    fn _putenv(s: *const u8) -> i32 { let s = bytes(s); match s.iter().position(|&c| c == b'=') { Some(i) => set(&s[..i], &s[i + 1..]), None => fail(22) } }
    fn _putenv_s(k: *const u8, v: *const u8) -> i32 { -set(bytes(k), bytes(v)) }
    fn _wputenv_s(k: *const u16, v: *const u16) -> i32 { -set(&narrow(units(k)), &narrow(units(v))) }
    fn _wputenv(s: *const u16) -> i32 { let mut s = narrow(units(s)); s.push(0); _putenv(s.as_ptr()) }

    fn setlocale(_c: i32, _n: *const u8) -> *const u8 { c"C".as_ptr().cast() }
    fn _wsetlocale(_c: i32, _n: *const u16) -> *const u16 { static C: [u16; 2] = [b'C' as u16, 0]; C.as_ptr() }
    fn localeconv() -> *const Lconv { &raw const LCONV }
    fn _configthreadlocale(_m: i32) -> i32 { 2 }
    fn _create_locale(_c: i32, _n: *const u8) -> usize { 1 }
    fn _get_current_locale() -> usize { 1 }
    fn _free_locale(_l: usize) {}
    // Una lingua sola, che non cambia: niente da fermare.
    fn _lock_locales() {}
    fn _unlock_locales() {}
    fn ___lc_collate_cp_func() -> u32 { 0 }
    fn ___lc_locale_name_func() -> *const usize { static NO: [usize; 6] = [0; 6]; NO.as_ptr() }
    fn _set_new_handler(_f: usize) -> usize { 0 }
    fn ___lc_codepage_func() -> u32 { 65001 }
    fn ___mb_cur_max_func() -> i32 { 4 }
    fn __p___mb_cur_max() -> *const i32 { static N: i32 = 4; &N }
    fn _getmbcp() -> i32 { 65001 }
    fn _setmbcp(_c: i32) -> i32 { 0 }
    fn _getpid() -> i32 { GetCurrentProcessId() as i32 }
    fn _sleep(ms: u32) { Sleep(ms); }
}

/// `new` e `delete` del C++ di Microsoft.
#[export_name = "??2@YAPEAX_K@Z"]
unsafe extern "C" fn new(n: usize) -> *mut u8 { malloc(n) }
#[export_name = "??_U@YAPEAX_K@Z"]
unsafe extern "C" fn new_many(n: usize) -> *mut u8 { malloc(n) }
#[export_name = "??3@YAXPEAX@Z"]
unsafe extern "C" fn delete(p: *mut u8) { free(p) }
#[export_name = "??_V@YAXPEAX@Z"]
unsafe extern "C" fn delete_many(p: *mut u8) { free(p) }

#[repr(C)]
pub struct Div<T>(T, T);
c! {
    fn div(a: i32, b: i32) -> Div<i32> { Div(a.wrapping_div(b), a.wrapping_rem(b)) }
    fn ldiv(a: i32, b: i32) -> Div<i32> { div(a, b) }
    fn lldiv(a: i64, b: i64) -> Div<i64> { Div(a.wrapping_div(b), a.wrapping_rem(b)) }
}

/// Testo per i messaggi della libreria.
pub unsafe fn lossy(p: *const u16) -> String {
    if p.is_null() { "?".into() } else { format!("{}", String::from_utf16_lossy(units(p))) }
}
