//! Quello che di `msvcrt.dll` usano i programmi dell'epoca di Windows XP: i testi `_mbs…` (qui un carattere è un byte), le tabelle lette senza chiamate, i nomi doppi.
use crate::{conio::*, fmt::*, io::*, low::*, math::_controlfp, spawn::*, start::_XcptFilter, stdlib::*, string::*, time::*, *};
use core::ptr::null_mut;

/// Lo stesso con un altro nome; quello dopo `;` è un argomento in più che qui non conta (la lingua).
macro_rules! same {
    ($($n:ident $to:ident($($a:ident: $t:ty),* $(; $l:ident)?) $(-> $r:ty)?;)*) => { c! { $( fn $n($($a: $t,)* $($l: usize)?) $(-> $r)? { $(let _ = $l;)? $to($($a),*) } )* } };
}
type S = *const u8;
type W = *const u16;
type O = *mut u8;
type Q = *mut u16;
same! {
    _mbscmp strcmp(a: S, b: S) -> i32; _mbscoll strcmp(a: S, b: S) -> i32; _mbsicmp _stricmp(a: S, b: S) -> i32; _mbsicoll _stricmp(a: S, b: S) -> i32;
    _mbsncmp strncmp(a: S, b: S, n: usize) -> i32; _mbsnbcmp strncmp(a: S, b: S, n: usize) -> i32; _mbsncoll strncmp(a: S, b: S, n: usize) -> i32; _mbsnbcoll strncmp(a: S, b: S, n: usize) -> i32;
    _mbsnicmp _strnicmp(a: S, b: S, n: usize) -> i32; _mbsnbicmp _strnicmp(a: S, b: S, n: usize) -> i32; _mbsnicoll _strnicmp(a: S, b: S, n: usize) -> i32; _mbsnbicoll _strnicmp(a: S, b: S, n: usize) -> i32;
    _mbschr strchr(s: S, c: i32) -> S; _mbsrchr strrchr(s: S, c: i32) -> S; _mbsstr strstr(s: S, w: S) -> S; _mbsspn strspn(s: S, w: S) -> usize; _mbscspn strcspn(s: S, w: S) -> usize; _mbspbrk strpbrk(s: S, w: S) -> S;
    _mbscpy strcpy(d: O, s: S) -> O; _mbscat strcat(d: O, s: S) -> O; _mbsdup _strdup(s: S) -> O; _mbslwr _strlwr(s: O) -> O; _mbsupr _strupr(s: O) -> O; _mbsrev _strrev(s: O) -> O; _mbsset _strset(s: O, c: i32) -> O;
    _mbsncpy strncpy(d: O, s: S, n: usize) -> O; _mbsnbcpy strncpy(d: O, s: S, n: usize) -> O; _mbsncat strncat(d: O, s: S, n: usize) -> O; _mbsnbcat strncat(d: O, s: S, n: usize) -> O;
    _mbsnset _strnset(s: O, c: i32, n: usize) -> O; _mbsnbset _strnset(s: O, c: i32, n: usize) -> O; _mbstok strtok(s: O, w: S) -> O; _mbstok_s strtok_s(s: O, w: S, at: *mut O) -> O;
    _mbslen strlen(s: S) -> usize; _mbstrlen strlen(s: S) -> usize; _mbsnlen strnlen(s: S, n: usize) -> usize; _mbstrnlen strnlen(s: S, n: usize) -> usize; _mbsnbcnt strnlen(s: S, n: usize) -> usize; _mbsnccnt strnlen(s: S, n: usize) -> usize;
    _mbscpy_s strcpy_s(d: O, k: usize, s: S) -> i32; _mbscat_s strcat_s(d: O, k: usize, s: S) -> i32; _mbsncpy_s strncpy_s(d: O, k: usize, s: S, n: usize) -> i32; _mbsnbcpy_s strncpy_s(d: O, k: usize, s: S, n: usize) -> i32;
    _mbslwr_s _strlwr_s(s: O, n: usize) -> i32; _mbsupr_s _strupr_s(s: O, n: usize) -> i32; _mbctolower tolower(c: i32) -> i32; _mbctoupper toupper(c: i32) -> i32;
    _ismbcalpha isalpha(c: i32) -> i32; _ismbcalnum isalnum(c: i32) -> i32; _ismbcdigit isdigit(c: i32) -> i32; _ismbcspace isspace(c: i32) -> i32; _ismbcupper isupper(c: i32) -> i32; _ismbclower islower(c: i32) -> i32;
    _ismbcpunct ispunct(c: i32) -> i32; _ismbcprint isprint(c: i32) -> i32; _ismbcgraph isgraph(c: i32) -> i32; _ismbbalpha isalpha(c: i32) -> i32; _ismbbalnum isalnum(c: i32) -> i32; _ismbbpunct ispunct(c: i32) -> i32;
    _ismbbprint isprint(c: i32) -> i32; _ismbbgraph isgraph(c: i32) -> i32; __isascii isascii(c: i32) -> i32;
    _stricoll _stricmp(a: S, b: S) -> i32; _strncoll strncmp(a: S, b: S, n: usize) -> i32; _strnicoll _strnicmp(a: S, b: S, n: usize) -> i32;
    _wcsicoll _wcsicmp(a: W, b: W) -> i32; _wcsncoll wcsncmp(a: W, b: W, n: usize) -> i32; _wcsnicoll _wcsnicmp(a: W, b: W, n: usize) -> i32;
    _stricmp_l _stricmp(a: S, b: S; l) -> i32; _strnicmp_l _strnicmp(a: S, b: S, n: usize; l) -> i32; _wcsicmp_l _wcsicmp(a: W, b: W; l) -> i32; _wcsnicmp_l _wcsnicmp(a: W, b: W, n: usize; l) -> i32;
    _strcoll_l strcoll(a: S, b: S; l) -> i32; _wcscoll_l wcscoll(a: W, b: W; l) -> i32; _strxfrm_l strxfrm(d: O, s: S, n: usize; l) -> usize; _wcsxfrm_l wcsxfrm(d: Q, s: W, n: usize; l) -> usize;
    _strtol_l strtol(s: S, e: *mut S, b: i32; l) -> i32; _strtoul_l strtoul(s: S, e: *mut S, b: i32; l) -> u32; _strtoi64_l _strtoi64(s: S, e: *mut S, b: i32; l) -> i64; _strtoui64_l _strtoui64(s: S, e: *mut S, b: i32; l) -> u64;
    _atof_l atof(s: S; l) -> f64; _atoi_l atoi(s: S; l) -> i32; _wtof_l _wtof(s: W; l) -> f64; _wtoi_l _wtoi(s: W; l) -> i32; _tolower_l tolower(c: i32; l) -> i32; _toupper_l toupper(c: i32; l) -> i32;
    _towlower_l towlower(c: u16; l) -> u16; _towupper_l towupper(c: u16; l) -> u16; _iswctype_l iswctype(c: u16, m: u16; l) -> i32; _isctype_l _isctype(c: i32, m: i32; l) -> i32;
    _isalpha_l isalpha(c: i32; l) -> i32; _isdigit_l isdigit(c: i32; l) -> i32; _isspace_l isspace(c: i32; l) -> i32; _isalnum_l isalnum(c: i32; l) -> i32; _isupper_l isupper(c: i32; l) -> i32; _islower_l islower(c: i32; l) -> i32;
    _isxdigit_l isxdigit(c: i32; l) -> i32; _isprint_l isprint(c: i32; l) -> i32; _iswalpha_l iswalpha(c: u16; l) -> i32; _iswdigit_l iswdigit(c: u16; l) -> i32; _iswspace_l iswspace(c: u16; l) -> i32; _iswalnum_l iswalnum(c: u16; l) -> i32;
    _mbstowcs_l mbstowcs(d: Q, s: S, n: usize; l) -> usize; _wcstombs_l wcstombs(d: O, s: W, n: usize; l) -> usize; _mbtowc_l mbtowc(d: Q, s: S, n: usize; l) -> i32; _wctomb_l wctomb(d: O, c: u16; l) -> i32;
    _fgetwchar getwchar() -> u16; _fputwchar putwchar(c: u16) -> u16; _fgetchar getchar() -> i32; _fputchar putchar(c: i32) -> i32; _lrotl _rotl(v: u32, n: i32) -> u32; _lrotr _rotr(v: u32, n: i32) -> u32; _mkgmtime _mkgmtime64(t: *mut Tm) -> i64;
    _execvp _execv(p: S, v: *const S) -> isize; _wexecvp _wexecv(p: W, v: *const W) -> isize; _execve _execv(p: S, v: *const S; e) -> isize; _execvpe _execv(p: S, v: *const S; e) -> isize; _wexecve _wexecv(p: W, v: *const W; e) -> isize;
    _spawnve _spawnv(h: i32, p: S, v: *const S; e) -> isize; _spawnvpe _spawnv(h: i32, p: S, v: *const S; e) -> isize; _wspawnve _wspawnv(h: i32, p: W, v: *const W; e) -> isize; _wspawnvpe _wspawnv(h: i32, p: W, v: *const W; e) -> isize;
    vfprintf_s vfprintf(f: *mut File, t: S, va: *const usize) -> i32; vfwprintf_s vfwprintf(f: *mut File, t: W, va: *const usize) -> i32; vprintf_s vprintf(t: S, va: *const usize) -> i32; vwprintf_s vwprintf(t: W, va: *const usize) -> i32;
    _vswprintf vswprintf(b: Q, n: usize, t: W, va: *const usize) -> i32; is_wctype iswctype(c: u16, m: u16) -> i32; __CppXcptFilter _XcptFilter(c: u32, p: usize) -> i32; _set_controlfp _controlfp(n: u32, m: u32) -> u32;
    _utime32 utime32(p: S, t: *const [i32; 2]) -> i32; _wutime32 wutime32(p: W, t: *const [i32; 2]) -> i32;
}
variadic! {
    _execl 1 _execv; _execlp 1 _execv; _wexecl 1 _wexecv; _wexeclp 1 _wexecv; _cprintf 1 _vcprintf; _cwprintf 1 _vcwprintf; _scwprintf 1 _vscwprintf;
}

/// Una lettera ripetuta su tutto il testo, o su un pezzo; e il testo in minuscolo o maiuscolo se sta nel posto che dicono.
macro_rules! text {
    ($t:ty, $len:ident $set:ident $nset:ident $lwr:ident $lwr_s:ident $upr:ident $upr_s:ident) => { c! {
        fn $set(s: *mut $t, c: i32) -> *mut $t { $nset(s, c, usize::MAX) }
        fn $nset(s: *mut $t, c: i32, n: usize) -> *mut $t { for i in 0..$len(s).min(n) { *s.add(i) = c as $t; } s }
        fn $lwr_s(s: *mut $t, n: usize) -> i32 { if s.is_null() || $len(s) >= n { 22 } else { $lwr(s); 0 } }
        fn $upr_s(s: *mut $t, n: usize) -> i32 { if s.is_null() || $len(s) >= n { 22 } else { $upr(s); 0 } }
    } };
}
text!(u8, strlen _strset _strnset _strlwr _strlwr_s _strupr _strupr_s);
text!(u16, wcslen _wcsset _wcsnset _wcslwr _wcslwr_s _wcsupr _wcsupr_s);

/// Un percorso dai suoi pezzi, e i suoi pezzi da un percorso.
macro_rules! path {
    ($t:ty, $all:ident $make:ident $make_s:ident $split:ident $split_s:ident) => { c! {
        fn $make(o: *mut $t, drive: *const $t, dir: *const $t, name: *const $t, ext: *const $t) { $make_s(o, 260, drive, dir, name, ext); }
        fn $make_s(o: *mut $t, n: usize, drive: *const $t, dir: *const $t, name: *const $t, ext: *const $t) -> i32 {
            let part = |p: *const $t| if p.is_null() { &[][..] } else { $all(p) };
            let mut v: Vec<$t> = part(drive).iter().take(1).copied().collect();
            if !v.is_empty() { v.push(b':' as $t); }
            v.extend(part(dir));
            if part(dir).last().is_some_and(|&c| c != b'\\' as $t && c != b'/' as $t) { v.push(b'\\' as $t); }
            v.extend(part(name));
            if part(ext).first().is_some_and(|&c| c != b'.' as $t) { v.push(b'.' as $t); }
            v.extend(part(ext));
            v.push(0);
            if v.len() > n { return 34; }
            core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len());
            0
        }
        fn $split_s(p: *const $t, drive: *mut $t, a: usize, dir: *mut $t, b: usize, name: *mut $t, c: usize, ext: *mut $t, d: usize) -> i32 {
            let p = $all(p);
            let k = if p.get(1) == Some(&(b':' as $t)) { 2 } else { 0 };
            let f = p.iter().rposition(|&c| c == b'\\' as $t || c == b'/' as $t).map_or(k, |i| i + 1);
            let e = p[f..].iter().rposition(|&c| c == b'.' as $t).map_or(p.len(), |i| f + i);
            for (o, n, s) in [(drive, a, &p[..k]), (dir, b, &p[k..f]), (name, c, &p[f..e]), (ext, d, &p[e..])] {
                if o.is_null() { continue; }
                if s.len() >= n { return 34; }
                core::ptr::copy_nonoverlapping(s.as_ptr(), o, s.len());
                *o.add(s.len()) = 0;
            }
            0
        }
        fn $split(p: *const $t, drive: *mut $t, dir: *mut $t, name: *mut $t, ext: *mut $t) { $split_s(p, drive, 3, dir, 256, name, 256, ext, 256); }
    } };
}
path!(u8, bytes _makepath _makepath_s _splitpath _splitpath_s);
path!(u16, units _wmakepath _wmakepath_s _wsplitpath _wsplitpath_s);

#[link(name = "kernel32")]
extern "system" { fn SetFileTime(h: Handle, made: *const u64, read: *const u64, wrote: *const u64) -> i32; }
unsafe fn utime(p: W, t: Option<(i64, i64)>) -> i32 {
    let h = CreateFileW(p, 0x100, 7, 0, 3, 0x0200_0000, 0);
    if h == BAD { return fail_os(); }
    let mut now = 0;
    GetSystemTimeAsFileTime(&mut now);
    let (a, w) = t.map_or((now, now), |(a, w)| ((a + 11_644_473_600) as u64 * 10_000_000, (w + 11_644_473_600) as u64 * 10_000_000));
    let r = SetFileTime(h, null_mut(), &a, &w);
    CloseHandle(h);
    if r == 0 { fail_os() } else { 0 }
}
unsafe fn utime32(p: S, t: *const [i32; 2]) -> i32 { utime(wide(bytes(p)).as_ptr(), t.as_ref().map(|t| (t[0] as i64, t[1] as i64))) }
unsafe fn wutime32(p: W, t: *const [i32; 2]) -> i32 { utime(p, t.as_ref().map(|t| (t[0] as i64, t[1] as i64))) }
/// In largo, nel posto del thread: quello stretto sta già lì, e non è mai lungo più di metà.
unsafe fn large(s: S) -> W {
    let v = wide(bytes(s));
    let t = &mut thread().text;
    let n = v.len().min(t.len() / 2);
    core::ptr::copy_nonoverlapping(v.as_ptr(), t.as_mut_ptr().cast(), n);
    *t.as_mut_ptr().cast::<u16>().add(n - 1) = 0;
    t.as_ptr().cast()
}
/// Le cifre di `v`, `n` dopo la virgola o in tutto, e dove sta la virgola.
unsafe fn digits(v: f64, n: i32, all: bool, at: *mut i32, sign: *mut i32) -> O {
    let n = n.clamp(0, 100) as usize;
    *sign = v.is_sign_negative() as i32;
    let v = v.abs();
    let s = if all { alloc::format!("{:.*e}", n.max(1) - 1, v) } else { alloc::format!("{v:.n$}") };
    let (m, e) = s.split_once('e').unwrap_or((&s, ""));
    let mut d: Vec<u8> = m.bytes().filter(|c| *c != b'.').collect();
    if all { *at = if v == 0.0 { 0 } else { e.parse::<i32>().unwrap_or(0) + 1 }; } else {
        let zeros = d.iter().take_while(|c| **c == b'0').count();
        *at = m.split('.').next().map_or(0, str::len) as i32 - zeros as i32;
        d.drain(..zeros);
        if v == 0.0 { *at = 0; d = alloc::vec![b'0'; n]; }
    }
    let b = &mut thread().text;
    let k = d.len().min(127);
    b[..k].copy_from_slice(&d[..k]);
    b[k] = 0;
    b.as_mut_ptr()
}

c! {
    // Dal 2015 ha un terzo argomento: qui non serve.
    fn wcstok(s: Q, w: W) -> Q { wcstok_s(s, w, (&raw mut thread().token).cast()) }
    fn strncat_s(d: O, k: usize, s: S, n: usize) -> i32 { let l = strnlen(d, k); if l >= k { 22 } else { strncpy_s(d.add(l), k - l, s, n) } }
    fn wcsncat_s(d: Q, k: usize, s: W, n: usize) -> i32 { let l = wcsnlen(d, k); if l >= k { 22 } else { wcsncpy_s(d.add(l), k - l, s, n) } }
    fn isleadbyte(_c: i32) -> i32 { 0 }
    fn _wperror(s: W) { let mut b = narrow(units(s)); b.push(0); perror(b.as_ptr()) }
    fn _wctime64(t: *const i64) -> W { large(_ctime64(t)) }
    fn _wctime32(t: *const i32) -> W { large(_ctime32(t)) }
    fn _wctime(t: *const Time) -> W { large(ctime(t)) }
    fn _wasctime(t: *const Tm) -> W { large(asctime(t)) }
    fn _wcserror(e: i32) -> W { large(strerror(e)) }
    fn _wstrdate(b: Q) -> Q { let mut d = [0; 9]; wcscpy(b, wide(bytes(_strdate(d.as_mut_ptr()))).as_ptr()) }
    fn _wstrtime(b: Q) -> Q { let mut d = [0; 9]; wcscpy(b, wide(bytes(_strtime(d.as_mut_ptr()))).as_ptr()) }
    fn _heapwalk(_i: usize) -> i32 { -5 }
    fn _getdiskfree(_d: u32, o: *mut [u32; 4]) -> i32 { *o = [1 << 20, 1 << 19, 8, 512]; 0 }
    fn _getdrives() -> u32 { 4 }
    fn _mbsinc(s: S) -> S { s.add(1) }
    fn _mbsdec(a: S, s: S) -> S { if s > a { s.sub(1) } else { null_mut() } }
    fn _mbsninc(s: S, n: usize) -> S { s.add(strnlen(s, n)) }
    fn _mbsnextc(s: S) -> u32 { *s as u32 }
    fn _mbsspnp(s: S, w: S) -> S { let p = s.add(strspn(s, w)); if *p == 0 { null_mut() } else { p } }
    fn _mbclen(_s: S) -> usize { 1 }
    fn _mbccpy(d: O, s: S) { *d = *s; }
    fn _mbbtype(_c: u8, _k: i32) -> i32 { 0 }
    fn _mbsbtype(_s: S, _n: usize) -> i32 { 0 }
    fn _ismbslead(_a: S, _s: S) -> i32 { 0 }
    fn _ismbstrail(_a: S, _s: S) -> i32 { 0 }
    fn _ismbclegal(_c: u32) -> i32 { 0 }
    fn _ismbbkana(_c: u32) -> i32 { 0 }
    fn __toascii(c: i32) -> i32 { c & 127 }
    fn __iscsymf(c: i32) -> i32 { (isalpha(c) != 0 || c == 95) as i32 }
    fn __iscsym(c: i32) -> i32 { (isalnum(c) != 0 || c == 95) as i32 }
    fn __pwctype_func() -> W { __pctype_func() }
    fn _wcsrev(s: Q) -> Q { core::slice::from_raw_parts_mut(s, wcslen(s)).reverse(); s }
    fn _memccpy(d: O, s: S, c: i32, n: usize) -> O { for i in 0..n { *d.add(i) = *s.add(i); if *s.add(i) == c as u8 { return d.add(i + 1); } } null_mut() }
    fn _lsearch(k: S, b: O, n: *mut u32, w: u32, f: Cmp) -> S {
        let p = _lfind(k, b, n, w, f);
        if !p.is_null() { return p; }
        let p = b.add(*n as usize * w as usize);
        memcpy(p, k, w as usize);
        *n += 1;
        p
    }
    fn _ecvt(v: f64, n: i32, at: *mut i32, sign: *mut i32) -> O { digits(v, n, true, at, sign) }
    fn _fcvt(v: f64, n: i32, at: *mut i32, sign: *mut i32) -> O { digits(v, n, false, at, sign) }
    fn _mktemp(s: O) -> O {
        let (b, me) = (core::slice::from_raw_parts_mut(s, strlen(s)), GetCurrentProcessId());
        let Some(at) = b.len().checked_sub(6).filter(|&i| b[i..] == *b"XXXXXX") else { fail(22); return null_mut() };
        for c in b'a'..=b'z' {
            b[at..].copy_from_slice(&alloc::format!("{}{:05}", c as char, me % 100_000).as_bytes()[..6]);
            if GetFileAttributesW(wide(b).as_ptr()) == u32::MAX { return s; }
        }
        fail(17);
        null_mut()
    }
    fn _getdcwd(_d: i32, b: O, n: i32) -> O { _getcwd(b, n) }
    fn _pipe(o: *mut [i32; 2], n: u32, how: i32) -> i32 {
        let (mut a, mut b) = (0, 0);
        if CreatePipe(&mut a, &mut b, 0, n) == 0 { return fail_os(); }
        *o = [_open_osfhandle(a, how), _open_osfhandle(b, how)];
        0
    }
    fn _strdate(b: O) -> O { strftime(b, 9, c"%m/%d/%y".as_ptr().cast(), _gmtime64(&_time64(null_mut()))); b }
    fn _strtime(b: O) -> O { strftime(b, 9, c"%H:%M:%S".as_ptr().cast(), _gmtime64(&_time64(null_mut()))); b }
    fn _utime64(p: S, t: *const [i64; 2]) -> i32 { utime(wide(bytes(p)).as_ptr(), t.as_ref().map(|t| (t[0], t[1]))) }
    fn _wutime64(p: W, t: *const [i64; 2]) -> i32 { utime(p, t.as_ref().map(|t| (t[0], t[1]))) }
    fn _utime(p: S, t: *const [Time; 2]) -> i32 { utime(wide(bytes(p)).as_ptr(), t.as_ref().map(|t| (t[0] as i64, t[1] as i64))) }
    fn _wutime(p: W, t: *const [Time; 2]) -> i32 { utime(p, t.as_ref().map(|t| (t[0] as i64, t[1] as i64))) }
    fn _getw(f: *mut File) -> i32 { let mut v = 0i32; if fread((&raw mut v).cast(), 4, 1, f) == 1 { v } else { -1 } }
    fn _putw(v: i32, f: *mut File) -> i32 { if fwrite((&raw const v).cast(), 4, 1, f) == 1 { v } else { -1 } }
    fn _execv(p: S, v: *const S) -> isize { _spawnv(2, p, v) }
    fn _wexecv(p: W, v: *const W) -> isize { _wspawnv(2, p, v) }
    fn _vcprintf(t: S, va: *const usize) -> i32 { vprintf(t, va) }
    fn _vcwprintf(t: W, va: *const usize) -> i32 { vwprintf(t, va) }
    fn _cputws(s: W) -> i32 { let mut b = narrow(units(s)); b.push(0); _cputs(b.as_ptr()) }
    fn getwchar() -> u16 { fgetwc(iob(0)) }
    fn _getwch() -> u16 { _getch() as u16 }
    fn _getwche() -> u16 { _getche() as u16 }
    fn _beep(_f: u32, _ms: u32) {}
    fn _seterrormode(_m: i32) {}
    fn _rmtmp() -> i32 { 0 }
    fn _set_sbh_threshold(_n: usize) -> i32 { 1 }
    fn _get_sbh_threshold() -> usize { 0 }
    fn __threadid() -> *mut u32 { let t = &mut thread().doserrno; let id = GetCurrentThreadId(); if *t != id { *t = id; } t }
    fn _loaddll(p: S) -> usize { start::LoadLibraryA(p) }
    fn _unloaddll(m: usize) -> i32 { FreeLibrary(m) - 1 }
}

/// I dati che questi programmi leggono da soli, senza chiamare niente, e chi ne dà l'indirizzo.
macro_rules! data {
    ($($n:ident $p:ident $t:ty = $v:expr;)*) => { $( #[no_mangle] pub static mut $n: $t = $v; c! { fn $p() -> *mut $t { &raw mut $n } } )* };
}
data! {
    _osver __p__osver u32 = 19045;
    _winver __p__winver u32 = 0xA00;
    _winmajor __p__winmajor u32 = 10;
    _winminor __p__winminor u32 = 0;
    _pgmptr __p__pgmptr O = null_mut();
    _wpgmptr __p__wpgmptr W = null_mut();
    _dstbias __p__dstbias i32 = 0;
    _amblksiz __p__amblksiz u32 = 16;
    _pctype __p__pctype usize = 0;
    _pwctype __p__pwctype usize = 0;
}
#[no_mangle] pub static mut _osplatform: u32 = 2;
#[no_mangle] pub static mut __mb_cur_max: i32 = 4;
#[no_mangle] pub static mut __lc_codepage: u32 = 65001;
#[no_mangle] pub static mut __lc_collate_cp: u32 = 65001;
#[no_mangle] pub static mut _aexit_rtn: usize = 0;
#[no_mangle] pub static mut _mbctype: [u8; 257] = [0; 257];
#[no_mangle] pub static mut _mbcasemap: [u8; 256] = [0; 256];
c! {
    fn __p__iob() -> *mut File { iob(0) }
    fn __p__timezone() -> *mut i32 { &raw mut _timezone }
    fn __p__daylight() -> *mut i32 { &raw mut _daylight }
    fn __p__tzname() -> *mut S { (&raw mut _tzname).cast() }
    fn __p___winitenv() -> *mut *mut Q { &raw mut __winitenv }
    fn __p__mbctype() -> O { (&raw mut _mbctype).cast() }
    fn __p__mbcasemap() -> O { (&raw mut _mbcasemap).cast() }
}
/// Quello che si sa solo a programma avviato.
pub unsafe fn init() {
    (_pctype, _pwctype) = (__pctype_func() as usize, __pctype_func() as usize);
}
