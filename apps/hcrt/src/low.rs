//! `io.h`, `sys/stat.h`, `direct.h`: file con un numero, cartelle.
use crate::*;

pub const APPEND: i32 = 8;
pub const CREAT: i32 = 0x100;
pub const TRUNC: i32 = 0x200;
pub const EXCL: i32 = 0x400;
pub const TEXT: i32 = 0x4000;
pub const BINARY: i32 = 0x8000;

/// Un file aperto: maniglia e modo (0: posto libero).
#[derive(Clone, Copy)]
struct Fd(Handle, u8);
const USED: u8 = 1;
const T: u8 = 2;
const APP: u8 = 4;
const TTY: u8 = 8;
static mut FDS: [Fd; 1024] = [Fd(0, 0); 1024];
static mut TABLE: Lock = Lock::new();
#[no_mangle]
pub static mut _fmode: i32 = 0;
#[no_mangle]
pub static mut _commode: i32 = 0;

pub unsafe fn init() {
    for i in 0..3 {
        let h = GetStdHandle(-10 - i as i32);
        if h != 0 && h != BAD { FDS[i] = Fd(h, USED | T | console(h)); }
    }
}
unsafe fn console(h: Handle) -> u8 {
    if GetFileType(h) == 2 { TTY } else { 0 }
}
unsafe fn fd(i: i32) -> Option<&'static mut Fd> {
    let f = (*&raw mut FDS).get_mut(i as usize).filter(|f| f.1 != 0);
    if f.is_none() { fail(9); }
    f
}
pub unsafe fn tty(i: i32) -> bool {
    fd(i).is_some_and(|f| f.1 & TTY != 0)
}
/// Primo posto libero.
unsafe fn add(h: Handle, flags: u8) -> i32 {
    TABLE.take();
    let i = (*&raw const FDS).iter().position(|f| f.1 == 0);
    if let Some(i) = i { FDS[i] = Fd(h, USED | flags); }
    TABLE.leave();
    i.map_or_else(|| { CloseHandle(h); fail(24) }, |i| i as i32)
}
/// Lettura e scrittura senza toccare i byte.
pub unsafe fn read(i: i32, b: *mut u8, n: usize) -> i32 {
    let (Some(f), mut got) = (fd(i), 0) else { return -1 };
    // 109: chi scriveva ha chiuso.
    if f.0 == 4 { conio::lines(); }
    if ReadFile(f.0, b, n as u32, &mut got, 0) == 0 && GetLastError() != 109 { fail_os() } else { got as i32 }
}
pub unsafe fn write(i: i32, b: *const u8, n: usize) -> i32 {
    let (Some(f), mut done) = (fd(i), 0) else { return -1 };
    if f.1 & APP != 0 { SetFilePointerEx(f.0, 0, core::ptr::null_mut(), 2); }
    while done < n {
        let mut k = 0;
        if WriteFile(f.0, b.add(done), (n - done).min(1 << 20) as u32, &mut k, 0) == 0 || k == 0 { return fail_os(); }
        done += k as usize;
    }
    n as i32
}
unsafe fn ok(r: i32) -> i32 {
    if r != 0 { 0 } else { fail_os() }
}

/// Le informazioni di un file, nelle quattro forme di `struct stat`: byte della grandezza e delle date.
unsafe fn stat(h: Handle, exe: bool, o: *mut u8, size: usize, time: usize) -> i32 {
    let mut i = [0u8; 52];
    let kind = GetFileType(h);
    let g = |i: &[u8; 52], at: usize| u32::from_le_bytes([i[at], i[at + 1], i[at + 2], i[at + 3]]);
    if kind == 1 && GetFileInformationByHandle(h, i.as_mut_ptr()) == 0 { return fail_os(); }
    let attr = g(&i, 0);
    let mode = match kind { 1 if attr & 16 != 0 => 0o40555, 1 => 0o100444, 2 => 0o20444, _ => 0o10444 } | if attr & 1 == 0 { 0o222 } else { 0 } | if exe { 0o111 } else { 0 };
    core::ptr::write_bytes(o, 0, if size == 8 { 24 } else { 20 });
    let put = |at: usize, v: u64, n: usize| core::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), o.add(at), n);
    put(6, mode, 2);
    put(8, g(&i, 40).max(1) as u64, 2);
    let at = if size == 8 { 24 } else { 20 };
    put(at, (g(&i, 32) as u64) << 32 | g(&i, 36) as u64, size);
    for (k, from) in [12, 20, 4].into_iter().enumerate() {
        let t = time::unix((g(&i, from + 4) as u64) << 32 | g(&i, from) as u64).max(0);
        put(at + size + k * time, t as u64, time);
    }
    0
}
unsafe fn stat_path(p: *const u16, o: *mut u8, size: usize, time: usize) -> i32 {
    let h = CreateFileW(p, 0, 7, 0, 3, 0x0200_0000, 0);
    if h == BAD { return fail_os(); }
    let name = narrow(units(p)).to_ascii_lowercase();
    let r = stat(h, [".exe", ".com", ".bat", ".cmd"].iter().any(|e| name.ends_with(e.as_bytes())), o, size, time);
    CloseHandle(h);
    r
}
macro_rules! stats { ($($f:ident $n:ident $w:ident $size:literal $time:literal;)*) => { c! { $(
    fn $f(i: i32, o: *mut u8) -> i32 { match fd(i) { Some(f) => stat(f.0, false, o, $size, $time), None => -1 } }
    fn $n(p: *const u8, o: *mut u8) -> i32 { stat_path(wide(bytes(p)).as_ptr(), o, $size, $time) }
    fn $w(p: *const u16, o: *mut u8) -> i32 { stat_path(p, o, $size, $time) }
)* } } }
stats! { _fstat64 _stat64 _wstat64 8 8; _fstat64i32 _stat64i32 _wstat64i32 4 8; _fstat _stat _wstat 4 8; _fstat32 _stat32 _wstat32 4 4; _fstat32i64 _stat32i64 _wstat32i64 8 4; }

/// Una voce di cartella nella forma di `_finddata_t`: attributi, date, grandezza, nome.
unsafe fn found(d: &[u8; 592], o: *mut u8, big: bool, large: bool) {
    let g = |at: usize| u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as u64;
    *(o as *mut u32) = (g(0) & !0x80) as u32;
    for (k, at) in [4, 12, 20].into_iter().enumerate() {
        *(o.add(8 + 8 * k) as *mut i64) = time::unix(g(at + 4) << 32 | g(at)).max(0);
    }
    let size = g(28) << 32 | g(32);
    let name = if big { *(o.add(32) as *mut u64) = size; o.add(40) } else { *(o.add(32) as *mut u32) = size as u32; o.add(36) };
    let from = d.as_ptr().add(44) as *const u16;
    if large { string::wcscpy(name.cast(), from); } else {
        let mut n = narrow(units(from));
        n.truncate(259);
        n.push(0);
        core::ptr::copy_nonoverlapping(n.as_ptr(), name, n.len());
    }
}
unsafe fn first(p: *const u16, o: *mut u8, big: bool, large: bool) -> Handle {
    let mut d = [0u8; 592];
    let h = FindFirstFileW(p, d.as_mut_ptr());
    if h == BAD { fail_os(); } else { found(&d, o, big, large); }
    h
}
unsafe fn next(h: Handle, o: *mut u8, big: bool, large: bool) -> i32 {
    let mut d = [0u8; 592];
    if FindNextFileW(h, d.as_mut_ptr()) == 0 { return fail(2); }
    found(&d, o, big, large);
    0
}

c! {
    fn _wopen(p: *const u16, how: i32, _mode: i32) -> i32 {
        let access = match how & 3 { 0 => 0x8000_0000, 1 => 0x4000_0000, _ => 0xC000_0000 };
        let make = match (how & CREAT != 0, how & EXCL != 0, how & TRUNC != 0) { (true, true, _) => 1, (true, _, true) => 2, (true, ..) => 4, (_, _, true) => 5, _ => 3 };
        let h = CreateFileW(p, access, 7, 0, make, 0x80 | if how & 0x40 != 0 { 0x0400_0000 } else { 0 }, 0);
        if h == BAD { return fail_os(); }
        let text = if how & BINARY != 0 || (how & TEXT == 0 && _fmode & BINARY != 0) { 0 } else { T };
        add(h, text | if how & APPEND != 0 { APP } else { 0 } | console(h))
    }
    // Il terzo argomento è facoltativo: chi non lo passa lascia un valore qualsiasi, e non lo guardiamo.
    fn _open(p: *const u8, how: i32, mode: i32) -> i32 { _wopen(wide(bytes(p)).as_ptr(), how, mode) }
    fn _sopen(p: *const u8, how: i32, _sh: i32, mode: i32) -> i32 { _open(p, how, mode) }
    fn _wsopen(p: *const u16, how: i32, _sh: i32, mode: i32) -> i32 { _wopen(p, how, mode) }
    fn _sopen_s(o: *mut i32, p: *const u8, how: i32, _sh: i32, mode: i32) -> i32 { *o = _open(p, how, mode); if *o < 0 { thread().errno } else { 0 } }
    fn _sopen_dispatch(p: *const u8, how: i32, sh: i32, mode: i32, o: *mut i32, _s: i32) -> i32 { _sopen_s(o, p, how, sh, mode) }
    fn _wsopen_s(o: *mut i32, p: *const u16, how: i32, _sh: i32, mode: i32) -> i32 { *o = _wopen(p, how, mode); if *o < 0 { thread().errno } else { 0 } }
    fn _creat(p: *const u8, mode: i32) -> i32 { _open(p, CREAT | TRUNC | 1, mode) }
    fn _close(i: i32) -> i32 { let Some(f) = fd(i) else { return -1 }; let h = f.0; f.1 = 0; ok(CloseHandle(h)) }
    fn _read(i: i32, b: *mut u8, n: u32) -> i32 {
        let k = read(i, b, n as usize);
        if k <= 0 || !fd(i).is_some_and(|f| f.1 & T != 0) { return k; }
        let mut w = 0;
        for r in 0..k as usize {
            let c = *b.add(r);
            // Un «\r» in fondo aspetta il «\n» che forse segue.
            if c == b'\r' {
                let mut x = 0u8;
                if r + 1 < k as usize { if *b.add(r + 1) == b'\n' { continue; } }
                else if read(i, &mut x, 1) == 1 { if x == b'\n' { *b.add(w) = x; w += 1; continue; } _lseeki64(i, -1, 1); }
            }
            *b.add(w) = c;
            w += 1;
        }
        w as i32
    }
    fn _write(i: i32, b: *const u8, n: u32) -> i32 { write(i, b, n as usize) }
    fn _lseeki64(i: i32, d: i64, how: i32) -> i64 {
        let (Some(f), mut at) = (fd(i), 0) else { return -1 };
        if GetFileType(f.0) != 1 { return fail(29) as i64; }
        if SetFilePointerEx(f.0, d, &mut at, how as u32) == 0 { fail_os() as i64 } else { at }
    }
    fn _lseek(i: i32, d: i32, how: i32) -> i32 { _lseeki64(i, d as i64, how) as i32 }
    fn _telli64(i: i32) -> i64 { _lseeki64(i, 0, 1) }
    fn _tell(i: i32) -> i32 { _telli64(i) as i32 }
    fn _isatty(i: i32) -> i32 { if tty(i) { 64 } else { fail(25); 0 } }
    fn _setmode(i: i32, m: i32) -> i32 {
        let Some(f) = fd(i) else { return -1 };
        let old = if f.1 & T != 0 { TEXT } else { BINARY };
        f.1 = f.1 & !T | if m & BINARY != 0 { 0 } else { T };
        // I tre file di partenza hanno il modo anche nel loro `FILE`.
        if i == 0 { io::text(m & BINARY == 0); }
        old
    }
    fn _set_fmode(m: i32) -> i32 { _fmode = m; 0 }
    fn _get_fmode(m: *mut i32) -> i32 { *m = _fmode; 0 }
    fn __p__fmode() -> *mut i32 { &raw mut _fmode }
    fn __p__commode() -> *mut i32 { &raw mut _commode }
    fn _get_osfhandle(i: i32) -> Handle { fd(i).map_or(BAD, |f| f.0) }
    fn _open_osfhandle(h: Handle, how: i32) -> i32 { add(h, if how & TEXT != 0 { T } else { 0 } | if how & APPEND != 0 { APP } else { 0 } | console(h)) }
    fn _dup(i: i32) -> i32 {
        let (Some(&mut Fd(h, k)), mut n) = (fd(i), 0) else { return -1 };
        if DuplicateHandle(BAD, h, BAD, &mut n, 0, 1, 2) == 0 { fail_os() } else { add(n, k) }
    }
    fn _dup2(a: i32, b: i32) -> i32 {
        let (Some(&mut Fd(h, k)), mut n) = (fd(a), 0) else { return -1 };
        if a == b { return 0; }
        if b as usize >= 1024 { return fail(9); }
        if DuplicateHandle(BAD, h, BAD, &mut n, 0, 1, 2) == 0 { return fail_os(); }
        if FDS[b as usize].1 != 0 { CloseHandle(FDS[b as usize].0); }
        FDS[b as usize] = Fd(n, k);
        0
    }
    fn _commit(i: i32) -> i32 { fd(i).is_some() as i32 - 1 }
    fn _chsize_s(i: i32, n: i64) -> i32 { let Some(f) = fd(i) else { return 9 }; if SetFileInformationByHandle(f.0, 6, n.to_le_bytes().as_ptr(), 8) == 0 { fail_os(); thread().errno } else { 0 } }
    fn _chsize(i: i32, n: i32) -> i32 { if _chsize_s(i, n as i64) == 0 { 0 } else { -1 } }
    fn _filelengthi64(i: i32) -> i64 { let mut s = [0u64; 7]; if _fstat64(i, s.as_mut_ptr().cast()) < 0 { -1 } else { s[3] as i64 } }
    fn _filelength(i: i32) -> i32 { _filelengthi64(i) as i32 }
    fn _eof(i: i32) -> i32 { (_telli64(i) >= _filelengthi64(i)) as i32 }
    fn _locking(_i: i32, _m: i32, _n: i32) -> i32 { 0 }
    fn _umask(_m: i32) -> i32 { 0 }
    fn _waccess(p: *const u16, m: i32) -> i32 { let a = GetFileAttributesW(p); if a == u32::MAX { fail_os() } else if m & 2 != 0 && a & 17 == 1 { fail(13) } else { 0 } }
    fn _access(p: *const u8, m: i32) -> i32 { _waccess(wide(bytes(p)).as_ptr(), m) }
    fn _access_s(p: *const u8, m: i32) -> i32 { if _access(p, m) == 0 { 0 } else { thread().errno } }
    fn _wchmod(p: *const u16, _m: i32) -> i32 { _waccess(p, 0) }
    fn _chmod(p: *const u8, _m: i32) -> i32 { _access(p, 0) }
    fn _wunlink(p: *const u16) -> i32 { ok(DeleteFileW(p)) }
    fn _wremove(p: *const u16) -> i32 { _wunlink(p) }
    fn _unlink(p: *const u8) -> i32 { _wunlink(wide(bytes(p)).as_ptr()) }
    fn remove(p: *const u8) -> i32 { _unlink(p) }
    fn _wrename(a: *const u16, b: *const u16) -> i32 { ok(MoveFileExW(a, b, 2)) }
    fn rename(a: *const u8, b: *const u8) -> i32 { _wrename(wide(bytes(a)).as_ptr(), wide(bytes(b)).as_ptr()) }
    fn _wmkdir(p: *const u16) -> i32 { ok(CreateDirectoryW(p, 0)) }
    fn _mkdir(p: *const u8) -> i32 { _wmkdir(wide(bytes(p)).as_ptr()) }
    fn _wrmdir(p: *const u16) -> i32 { ok(RemoveDirectoryW(p)) }
    fn _rmdir(p: *const u8) -> i32 { _wrmdir(wide(bytes(p)).as_ptr()) }
    fn _wchdir(p: *const u16) -> i32 { ok(SetCurrentDirectoryW(p)) }
    fn _chdir(p: *const u8) -> i32 { _wchdir(wide(bytes(p)).as_ptr()) }
    fn _getdrive() -> i32 { 3 }
    fn _chdrive(d: i32) -> i32 { if d == 3 { 0 } else { fail(13) } }
    fn _wgetcwd(b: *mut u16, n: i32) -> *mut u16 {
        let mut v = [0u16; 1024];
        let k = GetCurrentDirectoryW(1024, v.as_mut_ptr()) as usize + 1;
        if b.is_null() { return give(&v[..k]); }
        if k > n as usize { fail(34); return core::ptr::null_mut(); }
        string::wcscpy(b, v.as_ptr())
    }
    fn _wgetdcwd(_d: i32, b: *mut u16, n: i32) -> *mut u16 { _wgetcwd(b, n) }
    fn _getcwd(b: *mut u8, n: i32) -> *mut u8 {
        let mut v = [0u16; 1024];
        GetCurrentDirectoryW(1024, v.as_mut_ptr());
        back(b, n as usize, narrow(units(v.as_ptr())))
    }
    fn _wfullpath(b: *mut u16, p: *const u16, n: usize) -> *mut u16 {
        let mut v = [0u16; 4096];
        let k = GetFullPathNameW(p, 4096, v.as_mut_ptr(), core::ptr::null_mut()) as usize + 1;
        if b.is_null() { return give(&v[..k.min(4096)]); }
        if k > n { fail(34); return core::ptr::null_mut(); }
        string::wcscpy(b, v.as_ptr())
    }
    fn _fullpath(b: *mut u8, p: *const u8, n: usize) -> *mut u8 {
        let mut v = [0u16; 4096];
        GetFullPathNameW(wide(bytes(p)).as_ptr(), 4096, v.as_mut_ptr(), core::ptr::null_mut());
        back(b, n, narrow(units(v.as_ptr())))
    }
    fn _findfirst64(p: *const u8, o: *mut u8) -> Handle { first(wide(bytes(p)).as_ptr(), o, true, false) }
    fn _findnext64(h: Handle, o: *mut u8) -> i32 { next(h, o, true, false) }
    fn _findfirst64i32(p: *const u8, o: *mut u8) -> Handle { first(wide(bytes(p)).as_ptr(), o, false, false) }
    fn _findnext64i32(h: Handle, o: *mut u8) -> i32 { next(h, o, false, false) }
    fn _wfindfirst64(p: *const u16, o: *mut u8) -> Handle { first(p, o, true, true) }
    fn _wfindnext64(h: Handle, o: *mut u8) -> i32 { next(h, o, true, true) }
    fn _wfindfirst64i32(p: *const u16, o: *mut u8) -> Handle { first(p, o, false, true) }
    fn _wfindnext64i32(h: Handle, o: *mut u8) -> i32 { next(h, o, false, true) }
    fn _findfirst(p: *const u8, o: *mut u8) -> Handle { _findfirst64i32(p, o) }
    fn _findnext(h: Handle, o: *mut u8) -> i32 { _findnext64i32(h, o) }
    fn _wfindfirst(p: *const u16, o: *mut u8) -> Handle { _wfindfirst64i32(p, o) }
    fn _wfindnext(h: Handle, o: *mut u8) -> i32 { _wfindnext64i32(h, o) }
    fn _findclose(h: Handle) -> i32 { ok(CloseHandle(h)) }
    fn _splitpath(p: *const u8, drive: *mut u8, dir: *mut u8, name: *mut u8, ext: *mut u8) {
        let p = bytes(p);
        let d = if p.get(1) == Some(&b':') { 2 } else { 0 };
        let f = p.iter().rposition(|c| matches!(c, b'\\' | b'/')).map_or(d, |i| i + 1);
        let e = p[f..].iter().rposition(|&c| c == b'.').map_or(p.len(), |i| f + i);
        for (o, s) in [(drive, &p[..d]), (dir, &p[d..f]), (name, &p[f..e]), (ext, &p[e..])] {
            if !o.is_null() { core::ptr::copy_nonoverlapping(s.as_ptr(), o, s.len()); *o.add(s.len()) = 0; }
        }
    }
}

/// Copia un testo dove vuole il programma, o in memoria nuova se non lo dice.
pub unsafe fn back(b: *mut u8, n: usize, mut v: Vec<u8>) -> *mut u8 {
    v.push(0);
    if b.is_null() { return give(&v); }
    if v.len() > n { fail(34); return core::ptr::null_mut(); }
    core::ptr::copy_nonoverlapping(v.as_ptr(), b, v.len());
    b
}
