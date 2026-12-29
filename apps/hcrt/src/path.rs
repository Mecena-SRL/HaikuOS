//! `shlwapi`: i percorsi e i testi come li trattano tanti programmi, nella forma larga (`…W`) e in quella stretta (`…A`).
use crate::*;
use alloc::format;
use core::ptr::null_mut;

/// Una lettera: 8 o 16 bit.
trait Unit: Copy + 'static {
    fn n(self) -> u32;
    fn of(c: u8) -> Self;
    fn read(s: &[Self]) -> String;
    /// Con lo zero in fondo.
    fn put(s: &str) -> Vec<Self>;
}
impl Unit for u16 {
    fn n(self) -> u32 { self as u32 }
    fn of(c: u8) -> u16 { c as u16 }
    fn read(s: &[u16]) -> String { String::from_utf16_lossy(s) }
    fn put(s: &str) -> Vec<u16> { wide(s.as_bytes()) }
}
impl Unit for u8 {
    fn n(self) -> u32 { self as u32 }
    fn of(c: u8) -> u8 { c }
    fn read(s: &[u8]) -> String { testo(s) }
    fn put(s: &str) -> Vec<u8> { s.bytes().chain([0]).collect() }
}
/// Il testo di `p`, senza lo zero.
unsafe fn t<'a, T: Unit>(p: *const T) -> &'a [T] {
    let n = if p.is_null() { 0 } else { (0..).take_while(|&i| (*p.add(i)).n() != 0).count() };
    if n == 0 { &[] } else { core::slice::from_raw_parts(p, n) }
}
/// Scrive `s` in `o`, al più `n` lettere con lo zero. Vero se ci stava.
unsafe fn give_in<T: Unit>(s: &str, o: *mut T, n: usize) -> bool {
    let v = T::put(s);
    if o.is_null() || n == 0 { return false; }
    let k = v.len().min(n);
    core::ptr::copy_nonoverlapping(v.as_ptr(), o, k);
    *o.add(k - 1) = T::of(0);
    k == v.len()
}
fn is<T: Unit>(c: T, a: u8) -> bool { c.n() == a as u32 }
fn slash<T: Unit>(c: T) -> bool { is(c, b'\\') || is(c, b'/') }
fn low<T: Unit>(c: T) -> u32 { char::from_u32(c.n()).map_or(c.n(), |c| c.to_lowercase().next().unwrap_or(c) as u32) }
fn letter<T: Unit>(c: T) -> bool { (b'a' as u32..=b'z' as u32).contains(&(c.n() | 32)) }

/// Quanto è lungo l'inizio che non si toglie: `C:\`, `C:`, `\`, `\\computer\cartella`.
fn root<T: Unit>(v: &[T]) -> usize {
    match v {
        [a, b, ..] if slash(*a) && slash(*b) => v.iter().enumerate().skip(2).filter(|x| slash(*x.1)).nth(1).map_or(v.len(), |x| x.0),
        [a, ..] if slash(*a) => 1,
        [a, b, c, ..] if letter(*a) && is(*b, b':') && slash(*c) => 3,
        [a, b, ..] if letter(*a) && is(*b, b':') => 2,
        _ => 0,
    }
}
fn name<T: Unit>(v: &[T]) -> usize { (0..v.len().saturating_sub(1)).rev().find(|&i| slash(v[i]) || is(v[i], b':')).map_or(0, |i| i + 1) }
fn ext<T: Unit>(v: &[T]) -> usize {
    let i = v.iter().rposition(|&c| is(c, b'.') || is(c, b' ') || slash(c));
    i.filter(|&i| is(v[i], b'.')).unwrap_or(v.len())
}
fn has_scheme(s: &str) -> bool { s.split_once(':').is_some_and(|(a, _)| a.len() > 1 && a.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))) }
/// Senza `.` e `..`.
fn clean(p: &str) -> String {
    let v: Vec<u16> = p.replace('/', "\\").encode_utf16().collect();
    let r = root(&v);
    let mut out: Vec<String> = Vec::new();
    for s in text16(&v[r..]).split('\\') {
        match s {
            "." => {}
            ".." => { out.pop(); }
            s => out.push(s.into()),
        }
    }
    let (a, b) = (text16(&v[..r]), out.join("\\"));
    if a.is_empty() && b.is_empty() { "\\".into() } else { a + &b }
}
fn text16(v: &[u16]) -> String { String::from_utf16_lossy(v) }
fn combine(dir: &str, file: &str) -> String {
    let v: Vec<u16> = file.encode_utf16().collect();
    clean(&match root(&v) {
        0 if dir.is_empty() => file.into(),
        0 => format!("{}\\{file}", dir.strip_suffix(['\\', '/']).unwrap_or(dir)),
        1 => { let d: Vec<u16> = dir.encode_utf16().collect(); format!("{}{file}", text16(&d[..root(&d)]).trim_end_matches('\\')) }
        _ => file.into(),
    })
}
/// `*` e `?`, senza guardare le maiuscole.
fn fits<T: Unit>(s: &[T], p: &[T]) -> bool {
    let (mut i, mut j, mut back) = (0, 0, None);
    while i < s.len() {
        if j < p.len() && is(p[j], b'*') { back = Some((i, j)); j += 1; }
        else if j < p.len() && (is(p[j], b'?') || low(p[j]) == low(s[i])) { (i, j) = (i + 1, j + 1); }
        else if let Some((a, b)) = back { back = Some((a + 1, b)); (i, j) = (a + 1, b + 1); }
        else { return false; }
    }
    p[j..].iter().all(|&c| is(c, b'*'))
}
fn order(a: impl Iterator<Item = u32>, mut b: impl Iterator<Item = u32>) -> i32 {
    for x in a {
        let y = b.next().unwrap_or(0);
        if x != y { return if x < y { -1 } else { 1 }; }
    }
    if b.next().is_some() { -1 } else { 0 }
}
/// I numeri dentro ai nomi contano per quanto valgono: `foto 9` prima di `foto 10`.
fn natural(a: &str, b: &str) -> i32 {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    let take = |i: &mut core::iter::Peekable<core::str::Chars>| { let mut n = 0u64; while let Some(d) = i.peek().and_then(|c| c.to_digit(10)) { n = n.saturating_mul(10).saturating_add(d as u64); i.next(); } n };
    loop {
        let (x, y) = match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return 0,
            (None, _) => return -1,
            (_, None) => return 1,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => (take(&mut a), take(&mut b)),
            (Some(x), Some(y)) => { a.next(); b.next(); (low(x as u32 as u16) as u64, low(y as u32 as u16) as u64) }
        };
        if x != y { return if x < y { -1 } else { 1 }; }
    }
}
/// `1,46 KB`: tre cifre che contano.
unsafe fn size(n: i64) -> String {
    let (dot, byte) = if k32::italian(0) { (',', "byte") } else { ('.', "bytes") };
    if n < 1024 { return format!("{n} {byte}"); }
    let (mut v, mut u) = (n as f64, 0);
    while v >= 1000.0 && u < 6 { (v, u) = (v / 1024.0, u + 1); }
    let k = if v < 10.0 { 100 } else if v < 100.0 { 10 } else { 1 };
    let c = (v * k as f64) as u64;
    let s = match k { 100 => format!("{}{dot}{:02}", c / 100, c % 100), 10 => format!("{}{dot}{}", c / 10, c % 10), _ => format!("{c}") };
    format!("{s} {}", ["", "KB", "MB", "GB", "TB", "PB", "EB"][u])
}
fn number(s: &str, hex: bool) -> Option<i64> {
    let s = s.trim_start();
    let (neg, s) = s.strip_prefix('-').map_or((false, s.strip_prefix('+').unwrap_or(s)), |s| (true, s));
    if let Some(h) = s.strip_prefix("0x").or(s.strip_prefix("0X")).filter(|_| hex) {
        let h = &h[..h.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(h.len())];
        return i64::from_str_radix(h, 16).ok();
    }
    let n = s[..s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len())].parse::<i64>().ok()?;
    Some(if neg { -n } else { n })
}
unsafe fn attributes<T: Unit>(p: *const T) -> u32 { if p.is_null() { u32::MAX } else { GetFileAttributesW(wide(T::read(t(p)).as_bytes()).as_ptr()) } }
/// Dove sta `b` dentro `a`.
unsafe fn find<T: Unit>(a: *const T, b: *const T, same: impl Fn(T, T) -> bool) -> *const T {
    let (s, w) = (t(a), t(b));
    if w.is_empty() { return null_mut(); }
    s.windows(w.len()).position(|x| x.iter().zip(w).all(|(&x, &y)| same(x, y))).map_or(null_mut(), |i| a.add(i))
}

/// Ogni funzione due volte: `NomeW` con `T` di 16 bit, `NomeA` con `T` di 8.
macro_rules! both {
    ($($n:ident($($p:ident: $t:ty),*) $(-> $r:ty)? $b:block)*) => {
        both! { @ w "W" u16 $($n($($p: $t),*) $(-> $r)? $b)* }
        both! { @ a "A" u8 $($n($($p: $t),*) $(-> $r)? $b)* }
    };
    (@ $m:ident $s:literal $u:ident $($n:ident($($p:ident: $t:ty),*) $(-> $r:ty)? $b:block)*) => {
        #[allow(non_snake_case)]
        mod $m {
            use super::*;
            type T = $u;
            $(#[export_name = concat!("k_", stringify!($n), $s)] pub unsafe extern "system" fn $n($($p: $t),*) $(-> $r)? $b)*
        }
    };
}
both! {
    PathFindFileName(p: *const T) -> *const T { p.add(name(t(p))) }
    PathFindExtension(p: *const T) -> *const T { p.add(ext(t(p))) }
    PathFindNextComponent(p: *const T) -> *const T { let v = t(p); if v.is_empty() { null_mut() } else { p.add(v.iter().position(|&c| slash(c)).map_or(v.len(), |i| i + 1)) } }
    PathGetArgs(p: *const T) -> *const T { let mut q = false; let v = t(p); p.add(v.iter().position(|&c| { q ^= is(c, b'"'); !q && is(c, b' ') }).map_or(v.len(), |i| i + 1)) }
    PathSkipRoot(p: *const T) -> *const T { let r = root(t(p)); if r == 0 { null_mut() } else { p.add(r) } }
    PathRemoveArgs(p: *mut T) { let a = PathGetArgs(p) as *mut T; if a > p && is(*a.sub(1), b' ') { *a.sub(1) = T::of(0); } }
    PathRemoveFileSpec(p: *mut T) -> i32 {
        let v = t(p);
        let n = v.iter().rposition(|&c| slash(c)).unwrap_or(0).max(root(v));
        if n >= v.len() { return 0; }
        *p.add(n) = T::of(0);
        1
    }
    PathRemoveExtension(p: *mut T) { let v = t(p); *p.add(ext(v)) = T::of(0); }
    PathAddExtension(p: *mut T, e: *const T) -> i32 { let v = t(p); if ext(v) < v.len() { return 0; } give_in(&(T::read(v) + &if e.is_null() { ".exe".into() } else { T::read(t(e)) }), p, 260) as i32 }
    PathRenameExtension(p: *mut T, e: *const T) -> i32 { let v = t(p); let s = T::read(&v[..ext(v)]) + &T::read(t(e)); (s.len() < 260 && give_in(&s, p, 260)) as i32 }
    PathStripPath(p: *mut T) { let v = t(p); core::ptr::copy(p.add(name(v)), p, v.len() - name(v) + 1); }
    PathAddBackslash(p: *mut T) -> *mut T { let v = t(p); let n = v.len(); if n >= 259 { return null_mut(); } if n == 0 || slash(v[n - 1]) { return p.add(n); } *p.add(n) = T::of(b'\\'); *p.add(n + 1) = T::of(0); p.add(n + 1) }
    PathRemoveBackslash(p: *mut T) -> *mut T { let v = t(p); let n = v.len(); if n == 0 { return p; } if slash(v[n - 1]) && n > root(v) { *p.add(n - 1) = T::of(0); } p.add(n - 1) }
    PathRemoveBlanks(p: *mut T) { let s = T::read(t(p)); give_in(s.trim_matches(' '), p, s.len() + 1); }
    PathQuoteSpaces(p: *mut T) -> i32 { let s = T::read(t(p)); (s.contains(' ') && s.len() < 258 && give_in(&format!("\"{s}\""), p, 260)) as i32 }
    PathUnquoteSpaces(p: *mut T) -> i32 { let s = T::read(t(p)); s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).map_or(0, |s| give_in(s, p, s.len() + 1) as i32) }
    PathIsRelative(p: *const T) -> i32 { (root(t(p)) == 0) as i32 }
    PathIsRoot(p: *const T) -> i32 { let v = t(p); (!v.is_empty() && root(v) == v.len() && !is(v[v.len() - 1], b':')) as i32 }
    PathIsUNC(p: *const T) -> i32 { (t(p).iter().take(2).filter(|&&c| is(c, b'\\')).count() == 2) as i32 }
    PathStripToRoot(p: *mut T) -> i32 { let r = root(t(p)); *p.add(r) = T::of(0); (r > 0) as i32 }
    PathGetDriveNumber(p: *const T) -> i32 { let v = t(p); if v.len() > 1 && letter(v[0]) && is(v[1], b':') { (v[0].n() | 32) as i32 - 97 } else { -1 } }
    PathGetCharType(c: T) -> u32 { match c.n() { 0..=31 | 34 | 60 | 62 | 124 => 0, 42 | 63 => 4, 47 | 58 | 92 => 8, 32 | 43 | 44 | 59 | 61 | 91 | 93 => 1, _ => 3 } }
    PathCanonicalize(o: *mut T, p: *const T) -> i32 { give_in(&clean(&T::read(t(p))), o, 260) as i32 }
    PathCombine(o: *mut T, d: *const T, f: *const T) -> *mut T {
        if o.is_null() { return o; }
        if d.is_null() && f.is_null() || !give_in(&combine(&T::read(t(d)), &T::read(t(f))), o, 260) { *o = T::of(0); return null_mut(); }
        o
    }
    PathAppend(p: *mut T, more: *const T) -> i32 { let f = T::read(t(more)); let unc = f.starts_with("\\\\"); give_in(&combine(&T::read(t(p)), if unc { &f } else { f.trim_start_matches('\\') }), p, 260) as i32 }
    PathFileExists(p: *const T) -> i32 { (attributes(p) != u32::MAX) as i32 }
    PathIsDirectory(p: *const T) -> i32 { let a = attributes(p); if a == u32::MAX { 0 } else { a as i32 & 16 } }
    PathIsSystemFolder(_p: *const T, _a: u32) -> i32 { 0 }
    PathMatchSpec(p: *const T, s: *const T) -> i32 { t(s).split(|&c| is(c, b';')).any(|s| fits(t(p), &s[s.iter().take_while(|&&c| is(c, b' ')).count()..])) as i32 }
    PathCompactPathEx(o: *mut T, p: *const T, n: u32, _f: u32) -> i32 {
        let (v, n) = (t(p), (n as usize).max(1) - 1);
        if v.len() <= n { return give_in(&T::read(v), o, n + 1) as i32; }
        // Il nome in fondo resta, si accorcia la cartella.
        let f = name(v).saturating_sub(1);
        let tail = &v[f.max(v.len().saturating_sub(n.saturating_sub(3)))..];
        give_in(&format!("{}...{}", T::read(&v[..n.saturating_sub(3 + tail.len()).min(f)]), T::read(tail)), o, n + 1) as i32
    }
    PathIsURL(p: *const T) -> i32 { has_scheme(&T::read(t(p))) as i32 }
    UrlIs(p: *const T, what: u32) -> i32 { let s = T::read(t(p)); (match what { 0 => has_scheme(&s), 3 => s.to_ascii_lowercase().starts_with("file:"), _ => false }) as i32 }
    PathCreateFromUrl(p: *const T, o: *mut T, n: *mut u32, _f: u32) -> i32 {
        let s = T::read(t(p));
        let Some(s) = s.strip_prefix("file:") else { return 0x8007_0057u32 as i32 };
        let s = s.strip_prefix("///").unwrap_or(s);
        let (mut b, mut i) = (Vec::new(), s.as_bytes().iter().copied());
        while let Some(c) = i.next() {
            let h = i.clone().next().zip(i.clone().nth(1)).filter(|_| c == b'%').and_then(|(a, b)| String::from_utf8([a, b].into()).ok()).and_then(|h| u8::from_str_radix(&h, 16).ok());
            if h.is_some() { i.nth(1); }
            b.push(match h.unwrap_or(c) { b'/' => b'\\', c => c });
        }
        let s = String::from_utf8_lossy(&b).into_owned();
        let ok = give_in(&s, o, *n as usize);
        *n = s.len() as u32;
        if ok { 0 } else { 0x8000_4003u32 as i32 }
    }

    StrChr(p: *const T, c: T) -> *const T { t(p).iter().position(|x| x.n() == c.n()).map_or(null_mut(), |i| p.add(i)) }
    StrChrI(p: *const T, c: T) -> *const T { t(p).iter().position(|&x| low(x) == low(c)).map_or(null_mut(), |i| p.add(i)) }
    StrRChr(p: *const T, end: *const T, c: T) -> *const T { let v = t(p); let n = if end.is_null() { v.len() } else { end.offset_from(p) as usize }; v[..n.min(v.len())].iter().rposition(|x| x.n() == c.n()).map_or(null_mut(), |i| p.add(i)) }
    StrStr(a: *const T, b: *const T) -> *const T { find(a, b, |x, y| x.n() == y.n()) }
    StrStrI(a: *const T, b: *const T) -> *const T { find(a, b, |x, y| low(x) == low(y)) }
    StrPBrk(p: *const T, set: *const T) -> *const T { t(p).iter().position(|c| t(set).iter().any(|s| s.n() == c.n())).map_or(null_mut(), |i| p.add(i)) }
    StrSpn(p: *const T, set: *const T) -> i32 { t(p).iter().take_while(|c| t(set).iter().any(|s| s.n() == c.n())).count() as i32 }
    StrCSpn(p: *const T, set: *const T) -> i32 { t(p).iter().take_while(|c| !t(set).iter().any(|s| s.n() == c.n())).count() as i32 }
    StrCmp(a: *const T, b: *const T) -> i32 { order(t(a).iter().map(|c| c.n()), t(b).iter().map(|c| c.n())) }
    StrCmpN(a: *const T, b: *const T, n: i32) -> i32 { order(t(a).iter().take(n as usize).map(|c| c.n()), t(b).iter().take(n as usize).map(|c| c.n())) }
    StrCmpI(a: *const T, b: *const T) -> i32 { order(t(a).iter().map(|&c| low(c)), t(b).iter().map(|&c| low(c))) }
    StrCmpNI(a: *const T, b: *const T, n: i32) -> i32 { order(t(a).iter().take(n as usize).map(|&c| low(c)), t(b).iter().take(n as usize).map(|&c| low(c))) }
    StrIsIntlEqual(exact: i32, a: *const T, b: *const T, n: i32) -> i32 { (if exact != 0 { StrCmpN(a, b, n) } else { StrCmpNI(a, b, n) } == 0) as i32 }
    StrCmpLogical(a: *const T, b: *const T) -> i32 { natural(&T::read(t(a)), &T::read(t(b))) }
    StrCpy(o: *mut T, p: *const T) -> *mut T { let v = t(p); core::ptr::copy(v.as_ptr(), o, v.len()); *o.add(v.len()) = T::of(0); o }
    StrCpyN(o: *mut T, p: *const T, n: i32) -> *mut T { give_in(&T::read(t(p)), o, n.max(0) as usize); o }
    StrCat(o: *mut T, p: *const T) -> *mut T { StrCpy(o.add(t(o).len()), p); o }
    StrCatBuff(o: *mut T, p: *const T, n: i32) -> *mut T { let k = t(o).len(); give_in(&T::read(t(p)), o.add(k), (n.max(0) as usize).saturating_sub(k)); o }
    StrDup(p: *const T) -> *mut T { let v = t(p); let o = HeapAlloc(GetProcessHeap(), 8, core::mem::size_of_val(v) + 2) as *mut T; if !o.is_null() { core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len()); } o }
    StrTrim(p: *mut T, set: *const T) -> i32 {
        let (v, s) = (t(p), T::read(t(set)));
        let old = T::read(v);
        let new = old.trim_matches(|c| s.contains(c));
        give_in(new, p, v.len() + 1);
        (new.len() != old.len()) as i32
    }
    StrToInt(p: *const T) -> i32 { number(&T::read(t(p)), false).unwrap_or(0) as i32 }
    StrToIntEx(p: *const T, f: u32, o: *mut i32) -> i32 { let n = number(&T::read(t(p)), f & 1 != 0); *o = n.unwrap_or(0) as i32; n.is_some() as i32 }
    StrToInt64Ex(p: *const T, f: u32, o: *mut i64) -> i32 { let n = number(&T::read(t(p)), f & 1 != 0); *o = n.unwrap_or(0); n.is_some() as i32 }
    StrFormatKBSize(n: i64, o: *mut T, k: u32) -> *mut T { give_in(&format!("{} KB", (n + 1023) / 1024), o, k as usize); o }
    SHStrDup(p: *const T, o: *mut *mut u16) -> i32 { let v = wide(T::read(t(p)).as_bytes()); *o = shell::hand(&v); if (*o).is_null() { 0x8007_000Eu32 as i32 } else { 0 } }
    // Che programma apre un tipo di file: qui lo decide la persona, fuori dal programma.
    AssocQueryString(_f: u32, _k: u32, _a: *const T, _e: *const T, _o: *mut T, _n: *mut u32) -> i32 { 0x8007_0483u32 as i32 }
}
k! {
    fn StrFormatByteSizeA(n: u32, o: *mut u8, k: u32) -> *mut u8 { StrFormatByteSize64A(n as i64, o, k) }
    fn StrFormatByteSize64A(n: i64, o: *mut u8, k: u32) -> *mut u8 { give_in(&size(n), o, k as usize); o }
    fn StrFormatByteSizeW(n: i64, o: *mut u16, k: u32) -> *mut u16 { give_in(&size(n), o, k as usize); o }
    fn StrFormatByteSizeEx(n: u64, _f: u32, o: *mut u16, k: u32) -> i32 { StrFormatByteSizeW(n as i64, o, k); 0 }
    fn SHAutoComplete(_h: usize, _f: u32) -> i32 { 0 }
    fn IsOS(_k: u32) -> i32 { 0 }
}
