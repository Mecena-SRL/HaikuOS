//! `stdlib.h`: numeri scritti come testo, ordine, caso, ambiente, opzioni della riga di comando.
use crate::sys::fail;
use crate::*;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

/// Un numero intero scritto in base `base` (0: la si capisce dal testo): valore e byte usati (come in `apps/hcrt`).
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
    over |= !unsigned && v > i64::MAX as u64 + neg as u64;
    if over { unsafe { fail(34) }; }
    let v = match (over, unsigned, neg) { (true, true, _) => u64::MAX, (true, _, true) => 1 << 63, (true, ..) => i64::MAX as u64, (_, _, true) => v.wrapping_neg(), _ => v };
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
    let digits = |mut i: usize| { while s.get(i).is_some_and(u8::is_ascii_digit) { i += 1; } i };
    let exponent = |i: usize, mark: u8| -> (i32, usize) {
        if s.get(i).is_none_or(|c| c | 32 != mark) { return (0, i); }
        let j = i + 1 + matches!(s.get(i + 1), Some(b'+' | b'-')) as usize;
        let e = digits(j);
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
    i = digits(i);
    let mut n = i - start;
    if s.get(i) == Some(&b'.') { let e = digits(i + 1); n += e - i - 1; if n > 0 { i = e; } }
    if n == 0 { return (0.0, 0); }
    let (_, i) = exponent(i, b'e');
    let v = core::str::from_utf8(&s[start..i]).ok().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.0);
    if v.is_infinite() { unsafe { fail(34) }; }
    (sign(v), i)
}

/// L'inizio di un testo largo come byte: basta per i numeri.
unsafe fn plain(s: *const u32) -> Vec<u8> {
    (0..).map(|i| *s.add(i)).take_while(|&c| c != 0 && c < 128).map(|c| c as u8).collect()
}
macro_rules! parse { ($($n:ident $w:ident $r:ty, $u:literal;)*) => { #[repr(C)]
pub struct Two(i64, i64);
/// Prima, in mezzo, dopo i due rami; oppure foglia.
unsafe fn walk(n: *const [usize; 3], f: unsafe extern "C" fn(*const [usize; 3], i32, i32), deep: i32) {
    if (*n)[1] | (*n)[2] == 0 { return f(n, 3, deep); }
    f(n, 0, deep);
    if (*n)[1] != 0 { walk((*n)[1] as _, f, deep + 1); }
    f(n, 1, deep);
    if (*n)[2] != 0 { walk((*n)[2] as _, f, deep + 1); }
    f(n, 2, deep);
}
instead!(strtold, 0, strtod);
instead!(wcstold, 0, wcstod);
c! { $(
    fn $n(s: *const u8, e: *mut *const u8, base: i32) -> $r { let (v, k) = int(bytes(s), base, $u); if !e.is_null() { *e = s.add(k); } v as $r }
    fn $w(s: *const u32, e: *mut *const u32, base: i32) -> $r { let (v, k) = int(&plain(s), base, $u); if !e.is_null() { *e = s.add(k); } v as $r }
)* } } }
parse! { strtol wcstol i64, false; strtoul wcstoul u64, true; }

type Cmp = unsafe extern "C" fn(*const u8, *const u8) -> i32;
/// Ordina per fusione, con una copia: le cose uguali restano in fila.
unsafe fn sort(b: *mut u8, n: usize, w: usize, cmp: &mut dyn FnMut(*const u8, *const u8) -> i32) {
    if n < 2 || w == 0 { return; }
    let t = malloc::malloc(n * w);
    let (mut a, mut z, mut run) = (b, t, 1);
    while run < n {
        for s in (0..n).step_by(2 * run) {
            let (mut i, m, e) = (s, (s + run).min(n), (s + 2 * run).min(n));
            let (mut j, mut k) = (m, s);
            while i < m && j < e {
                let left = cmp(a.add(i * w), a.add(j * w)) <= 0;
                let from = if left { &mut i } else { &mut j };
                core::ptr::copy_nonoverlapping(a.add(*from * w), z.add(k * w), w);
                *from += 1;
                k += 1;
            }
            core::ptr::copy_nonoverlapping(a.add(i * w), z.add(k * w), (m - i) * w);
            core::ptr::copy_nonoverlapping(a.add(j * w), z.add((k + m - i) * w), (e - j) * w);
        }
        (a, z) = (z, a);
        run *= 2;
    }
    if a != b { core::ptr::copy_nonoverlapping(a, b, n * w); }
    malloc::free(t);
}

data! {
    environ: *mut *mut u8 = null_mut();
    optarg: *const u8 = null();
    optind: i32 = 1;
    opterr: i32 = 1;
    optopt: i32 = 0;
    optreset: i32 = 0;
    suboptarg: *const u8 = null();
}
/// Dentro un gruppo di opzioni (`-abc`): da che lettera si continua.
static mut MID: usize = 0;
static mut SEED: u64 = 1;
/// Cose da fare alla fine, dall'ultima.
static mut ENDS: Vec<(usize, usize)> = Vec::new();

/// L'ambiente è nostro da subito, con posto per crescere.
pub unsafe fn first(e: *mut *mut u8) {
    let mut n = 0;
    while !(*e.add(n)).is_null() { n += 1; }
    environ = give(core::slice::from_raw_parts(e, n + 1));
}
unsafe fn find(k: &[u8]) -> Option<usize> {
    let mut i = 0;
    while !environ.is_null() && !(*environ.add(i)).is_null() {
        let e = bytes(*environ.add(i));
        if e.len() > k.len() && e[k.len()] == b'=' && e.starts_with(k) { return Some(i); }
        i += 1;
    }
    None
}
unsafe fn set(k: &[u8], line: *mut u8) {
    if let Some(i) = find(k) { *environ.add(i) = line; return; }
    let mut n = 0;
    while !(*environ.add(n)).is_null() { n += 1; }
    let v = [core::slice::from_raw_parts(environ, n), &[line, null_mut()]].concat();
    environ = give(&v);
}

pub unsafe fn random(b: *mut u8, n: usize) {
    let mut k = 0;
    while k < n { k += raw!(318, b.add(k), (n - k).min(256), 0).max(0) as usize; }
}
pub unsafe fn ends() {
    while let Some((f, a)) = (*&raw mut ENDS).pop() { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(f))(a); }
}

unsafe fn options(argc: i32, argv: *const *const u8, short: *const u8, long: *const [usize; 4], index: *mut i32, only: bool) -> i32 {
    if optreset != 0 || optind == 0 { (optreset, MID) = (0, 0); optind = optind.max(1); }
    optarg = null();
    let sh = bytes(short);
    let sh = sh.strip_prefix(b"+").or(sh.strip_prefix(b"-")).unwrap_or(sh);
    let quiet = sh.first() == Some(&b':') || opterr == 0;
    if MID == 0 {
        // Come sul Mac con `getopt_long`: gli argomenti che non sono opzioni vanno in fondo.
        if !long.is_null() && *short != b'+' && getenv(c"POSIXLY_CORRECT".as_ptr().cast()).is_null() {
            let argv = argv as *mut *const u8;
            let opt = |i: i32| { let a = bytes(*argv.add(i as usize)); a.len() > 1 && a[0] == b'-' };
            let mut k = optind;
            while k < argc && !opt(k) { k += 1; }
            if k < argc && k > optind {
                // Quante parole porta con sé: una in più se l'opzione vuole un valore separato.
                let a = bytes(*argv.add(k as usize));
                let takes = |c: u8| sh.iter().position(|&x| x == c).is_some_and(|p| sh.get(p + 1) == Some(&b':') && sh.get(p + 2) != Some(&b':'));
                let more = if a == b"--" { false } else if a.starts_with(b"--") {
                    !a.contains(&b'=') && (0..).map(|i| &*long.add(i)).take_while(|o| o[0] != 0).any(|o| bytes(o[0] as *const u8).starts_with(&a[2..]) && o[1] as i32 == 1)
                } else { takes(a[a.len() - 1]) && a[1..a.len() - 1].iter().all(|&c| !takes(c)) };
                let n = (1 + (more && k + 1 < argc) as i32) as usize;
                core::slice::from_raw_parts_mut(argv.add(optind as usize), k as usize - optind as usize + n).rotate_right(n);
            }
        }
        if optind >= argc { return -1; }
        let a = bytes(*argv.add(optind as usize));
        if a == b"--" { optind += 1; return -1; }
        if a.len() < 2 || a[0] != b'-' { return -1; }
        if !long.is_null() && (a[1] == b'-' || only) {
            let t = &a[1 + (a[1] == b'-') as usize..];
            let (name, value) = match t.iter().position(|&c| c == b'=') { Some(i) => (&t[..i], Some(i + 1)), None => (t, None) };
            let all: Vec<(usize, &[usize; 4])> = (0..).map(|i| (i, &*long.add(i))).take_while(|o| o.1[0] != 0).collect();
            let hit = all.iter().find(|o| bytes(o.1[0] as *const u8) == name).or_else(|| { let mut m = all.iter().filter(|o| bytes(o.1[0] as *const u8).starts_with(name)); m.next().filter(|_| m.next().is_none()) });
            let me = bytes(*argv);
            if hit.is_some() || a[1] == b'-' {
                optind += 1;
                let Some(&(i, o)) = hit else {
                    if !quiet { say!("{}: unrecognized option `--{}'\n", core::str::from_utf8(me).unwrap_or(""), core::str::from_utf8(name).unwrap_or("")); }
                    optopt = 0;
                    return b'?' as i32;
                };
                let kind = o[1] as i32;
                if let Some(v) = value { optarg = t.as_ptr().add(v); } else if kind == 1 {
                    if optind >= argc {
                        if !quiet { say!("{}: option `--{}' requires an argument\n", core::str::from_utf8(me).unwrap_or(""), core::str::from_utf8(name).unwrap_or("")); }
                        return if sh.first() == Some(&b':') { b':' } else { b'?' } as i32;
                    }
                    optarg = *argv.add(optind as usize);
                    optind += 1;
                }
                if !index.is_null() { *index = i as i32; }
                if o[2] != 0 { *(o[2] as *mut i32) = o[3] as i32; return 0; }
                return o[3] as i32;
            }
        }
        MID = 1;
    }
    let a = bytes(*argv.add(optind as usize));
    let c = a[MID];
    MID += 1;
    let last = MID >= a.len();
    let at = sh.iter().position(|&x| x == c && c != b':');
    let wants = at.map_or(0, |p| sh[p + 1..].iter().take_while(|&&x| x == b':').count());
    if at.is_none() {
        optopt = c as i32;
        if last { (optind, MID) = (optind + 1, 0); }
        if !quiet { say!("{}: invalid option -- {}\n", core::str::from_utf8(bytes(*argv)).unwrap_or(""), c as char); }
        return b'?' as i32;
    }
    if wants > 0 {
        if !last { optarg = a.as_ptr().add(MID); } else if wants == 1 {
            optind += 1;
            if optind >= argc {
                (optopt, MID) = (c as i32, 0);
                if !quiet { say!("{}: option requires an argument -- {}\n", core::str::from_utf8(bytes(*argv)).unwrap_or(""), c as char); }
                return if sh.first() == Some(&b':') { b':' } else { b'?' } as i32;
            }
            optarg = *argv.add(optind as usize);
        }
        (optind, MID) = (optind + 1, 0);
    } else if last {
        (optind, MID) = (optind + 1, 0);
    }
    c as i32
}

c! {
    fn atoi(s: *const u8) -> i32 { int(bytes(s), 10, false).0 as i32 }
    fn atol(s: *const u8) -> i64 { int(bytes(s), 10, false).0 as i64 }
    fn atof(s: *const u8) -> f64 { float(bytes(s)).0 }
    fn strtod(s: *const u8, e: *mut *const u8) -> f64 { let (v, k) = float(bytes(s)); if !e.is_null() { *e = s.add(k); } v }
    fn strtof(s: *const u8, e: *mut *const u8) -> f32 { strtod(s, e) as f32 }
    fn wcstod(s: *const u32, e: *mut *const u32) -> f64 { let (v, k) = float(&plain(s)); if !e.is_null() { *e = s.add(k); } v }
    fn wcstof(s: *const u32, e: *mut *const u32) -> f32 { wcstod(s, e) as f32 }
    #[unsafe(naked)]
    fn strtold(s: *const u8, e: *mut *const u8) { naked_asm!("sub rsp, 8", "call {}", "movsd [rsp], xmm0", "fld qword ptr [rsp]", "add rsp, 8", "ret", sym strtod) }
    #[unsafe(naked)]
    fn wcstold(s: *const u32, e: *mut *const u32) { naked_asm!("sub rsp, 8", "call {}", "movsd [rsp], xmm0", "fld qword ptr [rsp]", "add rsp, 8", "ret", sym wcstod) }
    fn strtonum(s: *const u8, lo: i64, hi: i64, e: *mut *const u8) -> i64 {
        let (v, k) = int(bytes(s), 10, false);
        let v = v as i64;
        let m = if k == 0 || k != bytes(s).len() { c"invalid" } else if v < lo { c"too small" } else if v > hi { c"too large" } else { if !e.is_null() { *e = null(); } return v };
        if !e.is_null() { *e = m.as_ptr().cast(); }
        fail(if m == c"invalid" { 22 } else { 34 });
        0
    }
    fn abs(v: i32) -> i32 { v.wrapping_abs() }
    fn labs(v: i64) -> i64 { v.wrapping_abs() }
    fn ldiv(a: i64, b: i64) -> Two { Two(a.wrapping_div(b), a.wrapping_rem(b)) }
    fn div(a: i32, b: i32) -> u64 { (a.wrapping_div(b) as u32 as u64) | (a.wrapping_rem(b) as u32 as u64) << 32 }

    fn qsort(b: *mut u8, n: usize, w: usize, f: Cmp) { let f = arm::fun(f); sort(b, n, w, &mut |a, b| f(a, b)) }
    fn mergesort(b: *mut u8, n: usize, w: usize, f: Cmp) -> i32 { let f = arm::fun(f); sort(b, n, w, &mut |a, b| f(a, b)); 0 }
    fn qsort_r(b: *mut u8, n: usize, w: usize, x: usize, f: unsafe extern "C" fn(usize, *const u8, *const u8) -> i32) { let f = arm::fun(f); sort(b, n, w, &mut |a, b| f(x, a, b)) }
    fn bsearch(k: *const u8, b: *const u8, n: usize, w: usize, f: Cmp) -> *const u8 {
        let (mut lo, mut hi, f) = (0, n, arm::fun(f));
        while lo < hi {
            let m = (lo + hi) / 2;
            let p = b.add(m * w);
            match f(k, p) { 0 => return p, r if r < 0 => hi = m, _ => lo = m + 1 }
        }
        null()
    }
    // Albero di ricerca di `search.h`, senza bilanciarlo: dato, sinistra, destra.
    fn tsearch(k: usize, root: *mut *mut [usize; 3], f: Cmp) -> *mut [usize; 3] {
        let (mut p, f) = (root, arm::fun(f));
        while !(*p).is_null() { let r = f(k as *const u8, (**p)[0] as *const u8); if r == 0 { return *p; } p = (&raw mut (**p)[if r < 0 { 1 } else { 2 }]).cast(); }
        *p = give(&[[k, 0, 0]]);
        *p
    }
    fn tfind(k: usize, root: *const *mut [usize; 3], f: Cmp) -> *mut [usize; 3] {
        let (mut p, f) = (if root.is_null() { null_mut() } else { *root }, arm::fun(f));
        while !p.is_null() { let r = f(k as *const u8, (*p)[0] as *const u8); if r == 0 { break; } p = (*p)[if r < 0 { 1 } else { 2 }] as *mut _; }
        p
    }
    fn twalk(n: *const [usize; 3], f: unsafe extern "C" fn(*const [usize; 3], i32, i32)) { if !n.is_null() { walk(n, arm::fun(f), 0); } }
    fn tdelete(k: usize, root: *mut *mut [usize; 3], f: Cmp) -> *mut [usize; 3] {
        let (mut p, mut up, f) = (root, *root, arm::fun(f));
        while !(*p).is_null() {
            let n = *p;
            let r = f(k as *const u8, (*n)[0] as *const u8);
            if r == 0 {
                if (*n)[1] == 0 || (*n)[2] == 0 { *p = ((*n)[1] | (*n)[2]) as *mut _; } else {
                    let mut q: *mut *mut [usize; 3] = (&raw mut (*n)[2]).cast();
                    while (**q)[1] != 0 { q = (&raw mut (**q)[1]).cast(); }
                    let m = *q;
                    *q = (*m)[2] as *mut _;
                    ((*m)[1], (*m)[2]) = ((*n)[1], (*n)[2]);
                    *p = m;
                }
                malloc::free(n.cast());
                return up;
            }
            (up, p) = (n, (&raw mut (*n)[if r < 0 { 1 } else { 2 }]).cast());
        }
        null_mut()
    }

    fn arc4random() -> u32 { let mut v = 0u32; random((&mut v as *mut u32).cast(), 4); v }
    fn arc4random_buf(b: *mut u8, n: usize) { random(b, n) }
    fn arc4random_uniform(n: u32) -> u32 { if n < 2 { 0 } else { ((arc4random() as u64 * n as u64) >> 32) as u32 } }
    fn getentropy(b: *mut u8, n: usize) -> i32 { if n > 256 { return fail(5); } random(b, n); 0 }
    fn CCRandomGenerateBytes(b: *mut u8, n: usize) -> i32 { random(b, n); 0 }
    fn SecRandomCopyBytes(_r: usize, n: usize, b: *mut u8) -> i32 { random(b, n); 0 }
    fn srandom(s: u32) { SEED = s as u64 | 1 << 32; }
    fn random_value() -> i64 { SEED = SEED.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (SEED >> 33) as i64 }
    fn rand() -> i32 { random_value() as i32 }
    fn rand_r(s: *mut u32) -> i32 { *s = (*s).wrapping_mul(1103515245).wrapping_add(12345); (*s >> 1) as i32 }
    fn drand48() -> f64 { random_value() as f64 / 2147483648.0 }
    fn jrand48(x: *mut [u16; 3]) -> i64 { let v = &mut *x; let n = (v[0] as u64 | (v[1] as u64) << 16 | (v[2] as u64) << 32).wrapping_mul(0x5_DEEC_E66D).wrapping_add(11); *v = [n as u16, (n >> 16) as u16, (n >> 32) as u16]; (n >> 16) as i32 as i64 }
    fn nrand48(x: *mut [u16; 3]) -> i64 { (jrand48(x) as u32 >> 1) as i64 }
    fn erand48(x: *mut [u16; 3]) -> f64 { jrand48(x); let v = &*x; (v[0] as u64 | (v[1] as u64) << 16 | (v[2] as u64) << 32) as f64 / 281474976710656.0 }
    fn srandomdev() { srandom(arc4random()) }

    fn getenv(k: *const u8) -> *const u8 { let k = bytes(k); find(k).map_or(null(), |i| (*environ.add(i)).add(k.len() + 1)) }
    fn setenv(k: *const u8, v: *const u8, over: i32) -> i32 {
        let k = bytes(k);
        if k.is_empty() || k.contains(&b'=') { return fail(22); }
        if over != 0 || find(k).is_none() { set(k, give(&[k, b"=", bytes(v), b"\0"].concat())); }
        0
    }
    fn unsetenv(k: *const u8) -> i32 { while let Some(mut i) = find(bytes(k)) { loop { *environ.add(i) = *environ.add(i + 1); if (*environ.add(i)).is_null() { break; } i += 1; } } 0 }
    fn putenv(l: *mut u8) -> i32 { match bytes(l).iter().position(|&c| c == b'=') { Some(i) => { set(&bytes(l)[..i], l); 0 } None => unsetenv(l) } }
    fn clearenv() -> i32 { *environ = null_mut(); 0 }

    fn atexit(f: usize) -> i32 { (*&raw mut ENDS).push((f, 0)); 0 }
    fn atexit_b(b: *mut block::Block) -> i32 { let b = block::_Block_copy(b); __cxa_atexit((*(b as *const block::Block)).run, b as usize, 0) }
    fn __cxa_atexit(f: usize, a: usize, _d: usize) -> i32 { (*&raw mut ENDS).push((f, a)); 0 }
    fn getopt(argc: i32, argv: *const *const u8, o: *const u8) -> i32 { options(argc, argv, o, null(), null_mut(), false) }
    fn getopt_long(argc: i32, argv: *const *const u8, o: *const u8, l: *const [usize; 4], i: *mut i32) -> i32 { options(argc, argv, o, l, i, false) }
    fn getopt_long_only(argc: i32, argv: *const *const u8, o: *const u8, l: *const [usize; 4], i: *mut i32) -> i32 { options(argc, argv, o, l, i, true) }

    fn __assert_rtn(f: *const u8, file: *const u8, line: i32, e: *const u8) { say!("Assertion failed: ({}), function {}, file {}, line {line}.\n", text(e), text(f), text(file)); sys::abort() }
    fn __stack_chk_fail() { say!("stack rovinato: il programma si ferma\n"); sys::abort() }
    fn backtrace(_b: usize, _n: i32) -> i32 { 0 }
    fn backtrace_symbols(_b: usize, _n: i32) -> usize { 0 }
    fn backtrace_symbols_fd(_b: usize, _n: i32, _f: i32) {}
    fn getloadavg(a: *mut f64, n: i32) -> i32 { for i in 0..n.clamp(0, 3) as usize { *a.add(i) = 0.0; } n.min(3) }
    fn basename(p: *mut u8) -> *const u8 {
        let b = if p.is_null() { b"" as &[u8] } else { bytes(p) };
        let t = b.iter().rposition(|&c| c != b'/').map_or(&b[..b.len().min(1)], |e| { let s = b[..=e].iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1); &b[s..=e] });
        give(&[if b.is_empty() { b"." } else { t }, b"\0"].concat())
    }
    fn dirname(p: *mut u8) -> *const u8 {
        let b = if p.is_null() { b"" as &[u8] } else { bytes(p) };
        let e = b.iter().rposition(|&c| c != b'/').map_or(0, |i| i + 1);
        let t: &[u8] = match b[..e].iter().rposition(|&c| c == b'/') { Some(i) => b[..i].iter().rposition(|&c| c != b'/').map_or(b"/", |k| &b[..=k]), None => if e == 0 && !b.is_empty() { b"/" } else { b"." } };
        give(&[t, b"\0"].concat())
    }
}
data! { __stack_chk_guard: usize = 0x00A7_3C91_5E0B_D26F; }
// La lingua in più per argomento non cambia niente.
also! { "lldiv" ldiv; "imaxdiv" ldiv;
    "strtoll" strtol; "strtoull" strtoul; "strtoq" strtol; "strtouq" strtoul; "strtoimax" strtol; "strtoumax" strtoul; "wcstoll" wcstol; "wcstoull" wcstoul; "atoll" atol; "llabs" labs; "imaxabs" labs;
    "strtod_l" strtod; "strtof_l" strtof; "strtold_l" strtold; "strtol_l" strtol; "strtoul_l" strtoul; "strtoll_l" strtol; "strtoull_l" strtoul; "random" random_value; "srand" srandom; "lrand48" random_value; "srand48" srandom; "heapsort" mergesort;
}
