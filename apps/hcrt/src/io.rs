//! `stdio.h`: file con la memoria di passaggio. `File` ha la forma che `msvcrt` mostrava ai programmi.
use crate::low::*;
use crate::*;

#[repr(C)]
pub struct File {
    ptr: *mut u8,
    /// Leggendo: byte pronti. Scrivendo: posti liberi.
    cnt: i32,
    base: *mut u8,
    flag: i32,
    fd: i32,
    _char: i32,
    #[cfg(target_arch = "x86_64")]
    _size: i32,
    lock: Lock,
}
const _: () = assert!(core::mem::size_of::<File>() == if size_of::<usize>() == 8 { 48 } else { 32 });

const READ: i32 = 1;
const WRITE: i32 = 2;
/// Niente memoria di passaggio: si scrive a ogni chiamata.
const NOW: i32 = 4;
const EOF: i32 = 0x10;
const ERR: i32 = 0x20;
const BOTH: i32 = 0x80;
/// Leggendo, «\r\n» diventa «\n».
const TEXT: i32 = 0x1000;
const BUF: usize = 8192;
/// Posti prima dei dati, per `ungetc`.
const BACK: usize = 8;

const fn std_file(fd: i32, flag: i32) -> File {
    File { ptr: core::ptr::null_mut(), cnt: 0, base: core::ptr::null_mut(), flag, fd, _char: 0, #[cfg(target_arch = "x86_64")] _size: 0, lock: Lock::new() }
}
#[no_mangle]
pub static mut _iob: [File; 3] = [std_file(0, READ | TEXT), std_file(1, WRITE), std_file(2, WRITE | NOW)];
static mut OPEN: Vec<*mut File> = Vec::new();
static mut TABLE: Lock = Lock::new();

pub unsafe fn iob(i: usize) -> *mut File {
    (&raw mut _iob).cast::<File>().add(i)
}
pub unsafe fn out() -> *mut File {
    iob(1)
}

/// Se stdin è in modo testo.
pub unsafe fn text(on: bool) {
    let f = &mut *iob(0);
    f.flag = f.flag & !TEXT | if on { TEXT } else { 0 };
}

impl File {
    unsafe fn buffer(&mut self) {
        if self.base.is_null() {
            self.base = stdlib::malloc(BUF + BACK);
        }
    }
    /// Scrive quello che aspetta, o torna indietro di quello letto in anticipo.
    unsafe fn sync(&mut self) -> bool {
        let mut ok = true;
        if self.base.is_null() {
            return ok;
        }
        if self.flag & WRITE != 0 {
            let n = self.ptr.offset_from(self.base) as usize;
            ok = n == 0 || write(self.fd, self.base, n) == n as i32;
            if !ok { self.flag |= ERR; }
        } else if self.cnt > 0 {
            _lseeki64(self.fd, -self.cnt as i64, 1);
        }
        (self.ptr, self.cnt) = (self.base, 0);
        ok
    }
    unsafe fn turn(&mut self, to: i32) -> bool {
        if self.flag & to == 0 {
            if self.flag & BOTH == 0 {
                fail(9);
                self.flag |= ERR;
                return false;
            }
            self.sync();
            self.flag = self.flag & !(READ | WRITE) | to;
        }
        true
    }
    /// Riempie la memoria di passaggio; falso alla fine del file.
    unsafe fn fill(&mut self) -> bool {
        if !self.turn(READ) {
            return false;
        }
        self.buffer();
        // Chi aspetta una risposta deve prima vedere la domanda.
        if self.fd == 0 { (*out()).sync(); }
        self.ptr = self.base.add(BACK);
        self.cnt = read(self.fd, self.ptr, BUF);
        if self.cnt <= 0 {
            self.flag |= if self.cnt == 0 { EOF } else { ERR };
            self.cnt = 0;
        }
        self.cnt > 0
    }
    unsafe fn get(&mut self) -> i32 {
        loop {
            if self.cnt <= 0 && !self.fill() {
                return -1;
            }
            let c = *self.ptr;
            self.ptr = self.ptr.add(1);
            self.cnt -= 1;
            if c == b'\r' && self.flag & TEXT != 0 && (self.cnt > 0 || self.fill()) && *self.ptr == b'\n' {
                continue;
            }
            return c as i32;
        }
    }
    unsafe fn put(&mut self, mut p: *const u8, mut n: usize) -> bool {
        if !self.turn(WRITE) {
            return false;
        }
        self.buffer();
        if self.ptr.is_null() { self.ptr = self.base; }
        let used = self.ptr.offset_from(self.base) as usize;
        if used + n > BUF && !self.sync() {
            return false;
        }
        while n > BUF {
            let k = n.min(1 << 20);
            if write(self.fd, p, k) != k as i32 { self.flag |= ERR; return false; }
            (p, n) = (p.add(k), n - k);
        }
        core::ptr::copy_nonoverlapping(p, self.ptr, n);
        self.ptr = self.ptr.add(n);
        self.cnt = 0;
        (self.flag & NOW == 0 && !tty(self.fd)) || self.sync()
    }
}

/// Fa `$b` con il file `$f` chiuso agli altri thread.
macro_rules! with {
    ($f:ident, $b:expr) => {{
        let $f = &mut *$f;
        $f.lock.take();
        let r = $b;
        $f.lock.leave();
        r
    }};
}

unsafe fn open_mode(mode: &[u8]) -> Option<(i32, i32)> {
    let has = |c| mode.contains(&c);
    let both = has(b'+');
    let base = match mode.iter().find(|&&c| c != b' ')? {
        b'r' => 0,
        b'w' => CREAT | TRUNC,
        b'a' => CREAT | APPEND,
        _ => return None,
    };
    let write = base != 0;
    let text = if has(b'b') || (_fmode & BINARY != 0 && !has(b't')) { 0 } else { TEXT };
    let how = base | if both { 2 } else { write as i32 } | if has(b'x') { EXCL } else { 0 } | BINARY;
    Some((how, if write { WRITE } else { READ } | text | if both { BOTH } else { 0 }))
}
unsafe fn add(fd: i32, flag: i32) -> *mut File {
    // Dopo il file `msvcrt` ha una `CRITICAL_SECTION`: MinGW la prende da sé, in `fprintf`.
    let f = stdlib::calloc(1, 48 + 40) as *mut File;
    f.write(std_file(fd, flag));
    TABLE.take();
    (*&raw mut OPEN).push(f);
    TABLE.leave();
    f
}
unsafe fn open(path: *const u16, mode: &[u8]) -> *mut File {
    let Some((how, flag)) = open_mode(mode) else { fail(22); return core::ptr::null_mut() };
    match _wopen(path, how, 0o600) { -1 => core::ptr::null_mut(), fd => add(fd, flag) }
}
/// Scrive tutto quello che aspetta, in ogni file.
pub unsafe fn flush_all() {
    TABLE.take();
    for i in 0..3 { if (*iob(i)).flag & WRITE != 0 { (*iob(i)).sync(); } }
    for &f in (*&raw const OPEN).iter() { if (*f).flag & WRITE != 0 { (*f).sync(); } }
    TABLE.leave();
}

c! {
    fn __iob_func() -> *mut File { iob(0) }
    fn __acrt_iob_func(i: u32) -> *mut File { iob(i as usize) }
    fn _wfopen(p: *const u16, m: *const u16) -> *mut File { open(p, &narrow(units(m))) }
    fn fopen(p: *const u8, m: *const u8) -> *mut File { open(wide(bytes(p)).as_ptr(), bytes(m)) }
    fn _fsopen(p: *const u8, m: *const u8, _sh: i32) -> *mut File { fopen(p, m) }
    fn _get_stream_buffer_pointers(f: *mut File, b: *mut *mut *mut u8, p: *mut *mut *mut u8, n: *mut *mut i32) -> i32 {
        if !b.is_null() { *b = &raw mut (*f).base; }
        if !p.is_null() { *p = &raw mut (*f).ptr; }
        if !n.is_null() { *n = &raw mut (*f).cnt; }
        0
    }
    fn _wfsopen(p: *const u16, m: *const u16, _sh: i32) -> *mut File { _wfopen(p, m) }
    fn fopen_s(f: *mut *mut File, p: *const u8, m: *const u8) -> i32 { *f = fopen(p, m); if (*f).is_null() { thread().errno } else { 0 } }
    fn _wfopen_s(f: *mut *mut File, p: *const u16, m: *const u16) -> i32 { *f = _wfopen(p, m); if (*f).is_null() { thread().errno } else { 0 } }
    fn _fdopen(fd: i32, m: *const u8) -> *mut File { match open_mode(bytes(m)) { Some((_, flag)) => add(fd, flag), None => core::ptr::null_mut() } }
    fn _wfdopen(fd: i32, m: *const u16) -> *mut File { match open_mode(&narrow(units(m))) { Some((_, flag)) => add(fd, flag), None => core::ptr::null_mut() } }
    fn _wfreopen(p: *const u16, m: *const u16, f: *mut File) -> *mut File {
        let Some((how, flag)) = open_mode(&narrow(units(m))) else { return core::ptr::null_mut() };
        let fd = _wopen(p, how, 0o600);
        if fd < 0 { return core::ptr::null_mut(); }
        with!(f, { f.sync(); f.flag = flag; _dup2(fd, f.fd); _close(fd); });
        f
    }
    fn freopen(p: *const u8, m: *const u8, f: *mut File) -> *mut File { _wfreopen(wide(bytes(p)).as_ptr(), wide(bytes(m)).as_ptr(), f) }
    fn freopen_s(o: *mut *mut File, p: *const u8, m: *const u8, f: *mut File) -> i32 { *o = freopen(p, m, f); if (*o).is_null() { thread().errno } else { 0 } }
    fn fclose(f: *mut File) -> i32 {
        TABLE.take();
        let at = (*&raw const OPEN).iter().position(|&x| x == f);
        if let Some(i) = at { (*&raw mut OPEN).swap_remove(i); }
        TABLE.leave();
        let ok = with!(f, f.sync() & (_close(f.fd) == 0));
        stdlib::free((*f).base);
        (*f).base = core::ptr::null_mut();
        if at.is_some() { stdlib::free(f.cast()); }
        ok as i32 - 1
    }
    fn _fcloseall() -> i32 { flush_all(); 0 }
    fn fflush(f: *mut File) -> i32 { if f.is_null() { flush_all(); return 0; } with!(f, f.flag & WRITE == 0 || f.sync()) as i32 - 1 }
    fn _flushall() -> i32 { flush_all(); 0 }
    fn fwrite(p: *const u8, size: usize, n: usize, f: *mut File) -> usize {
        let Some(len) = size.checked_mul(n).filter(|&l| l != 0) else { return 0 };
        if with!(f, f.put(p, len)) { n } else { 0 }
    }
    fn fread(p: *mut u8, size: usize, n: usize, f: *mut File) -> usize {
        let Some(len) = size.checked_mul(n).filter(|&l| l != 0) else { return 0 };
        let mut got = 0;
        with!(f, while got < len {
            if f.flag & TEXT != 0 {
                match f.get() { -1 => break, c => *p.add(got) = c as u8 }
                got += 1;
            } else if f.cnt > 0 || f.fill() {
                let k = (f.cnt as usize).min(len - got);
                core::ptr::copy_nonoverlapping(f.ptr, p.add(got), k);
                (f.ptr, f.cnt, got) = (f.ptr.add(k), f.cnt - k as i32, got + k);
            } else { break }
        });
        got / size
    }
    fn getc(f: *mut File) -> i32 { with!(f, f.get()) }
    fn fgetc(f: *mut File) -> i32 { getc(f) }
    fn _fgetc_nolock(f: *mut File) -> i32 { getc(f) }
    fn _getc_nolock(f: *mut File) -> i32 { getc(f) }
    fn _filbuf(f: *mut File) -> i32 { (*f).cnt = 0; getc(f) }
    fn getchar() -> i32 { getc(iob(0)) }
    fn ungetc(c: i32, f: *mut File) -> i32 {
        if c < 0 { return -1; }
        with!(f, {
            f.buffer();
            if f.ptr <= f.base { f.ptr = f.base.add(BACK); }
            f.ptr = f.ptr.sub(1);
            *f.ptr = c as u8;
            f.cnt += 1;
            f.flag &= !EOF;
        });
        c & 255
    }
    fn ungetwc(c: u16, f: *mut File) -> u16 {
        if c == 0xFFFF { return c; }
        narrow(&[c]).iter().rev().for_each(|&b| { ungetc(b as i32, f); });
        c
    }
    fn _getmaxstdio() -> i32 { 512 }
    fn _setmaxstdio(n: i32) -> i32 { n }
    fn putc(c: i32, f: *mut File) -> i32 { if with!(f, f.put(&(c as u8), 1)) { c & 255 } else { -1 } }
    fn fputc(c: i32, f: *mut File) -> i32 { putc(c, f) }
    fn _fputc_nolock(c: i32, f: *mut File) -> i32 { putc(c, f) }
    fn _putc_nolock(c: i32, f: *mut File) -> i32 { putc(c, f) }
    fn _flsbuf(c: i32, f: *mut File) -> i32 { putc(c, f) }
    fn putchar(c: i32) -> i32 { putc(c, out()) }
    fn fputs(s: *const u8, f: *mut File) -> i32 { let n = string::strlen(s); if n == 0 || fwrite(s, 1, n, f) == n { 0 } else { -1 } }
    fn puts(s: *const u8) -> i32 { let mut v = Vec::from(bytes(s)); v.push(b'\n'); if fwrite(v.as_ptr(), 1, v.len(), out()) == v.len() { 0 } else { -1 } }
    fn fgets(s: *mut u8, n: i32, f: *mut File) -> *mut u8 {
        let mut k = 0;
        with!(f, while k < n as usize - 1 {
            match f.get() { -1 => break, c => { *s.add(k) = c as u8; k += 1; if c == 10 { break; } } }
        });
        if k == 0 { return core::ptr::null_mut(); }
        *s.add(k) = 0;
        s
    }
    fn gets_s(s: *mut u8, n: usize) -> *mut u8 {
        let r = fgets(s, n as i32, iob(0));
        if !r.is_null() { let k = string::strcspn(s, c"\n".as_ptr().cast()); *s.add(k) = 0; }
        r
    }
    // Forme larghe: il file resta UTF-8.
    fn fputws(s: *const u16, f: *mut File) -> i32 { let v = narrow(units(s)); if v.is_empty() || fwrite(v.as_ptr(), 1, v.len(), f) == v.len() { 0 } else { -1 } }
    fn _putws(s: *const u16) -> i32 { fputws(s, out()); putchar(10).min(0) }
    fn fputwc(c: u16, f: *mut File) -> u16 { let v = narrow(&[c]); if fwrite(v.as_ptr(), 1, v.len(), f) == v.len() { c } else { 0xFFFF } }
    fn putwc(c: u16, f: *mut File) -> u16 { fputwc(c, f) }
    fn putwchar(c: u16) -> u16 { fputwc(c, out()) }
    fn fgetwc(f: *mut File) -> u16 {
        let (mut b, mut w) = ([0u8; 4], 0);
        for k in 0..4 {
            match getc(f) { -1 => return 0xFFFF, c => b[k] = c as u8 }
            if string::mbrtowc(&mut w, b.as_ptr(), k + 1, core::ptr::null_mut()) <= 4 { return w; }
        }
        0xFFFD
    }
    fn getwc(f: *mut File) -> u16 { fgetwc(f) }
    fn fgetws(s: *mut u16, n: i32, f: *mut File) -> *mut u16 {
        let mut k = 0;
        while k < n as usize - 1 {
            match fgetwc(f) { 0xFFFF => break, c => { *s.add(k) = c; k += 1; if c == 10 { break; } } }
        }
        if k == 0 { return core::ptr::null_mut(); }
        *s.add(k) = 0;
        s
    }
    fn feof(f: *mut File) -> i32 { (*f).flag & EOF }
    fn ferror(f: *mut File) -> i32 { (*f).flag & ERR }
    fn clearerr(f: *mut File) { (*f).flag &= !(EOF | ERR); }
    fn clearerr_s(f: *mut File) -> i32 { clearerr(f); 0 }
    fn _fileno(f: *mut File) -> i32 { (*f).fd }
    fn _fseeki64(f: *mut File, d: i64, how: i32) -> i32 {
        with!(f, { f.sync(); f.flag &= !EOF; if _lseeki64(f.fd, d, how) < 0 { -1 } else { 0 } })
    }
    fn fseek(f: *mut File, d: i32, how: i32) -> i32 { _fseeki64(f, d as i64, how) }
    fn rewind(f: *mut File) { _fseeki64(f, 0, 0); clearerr(f); }
    fn _ftelli64(f: *mut File) -> i64 {
        with!(f, {
            let at = _lseeki64(f.fd, 0, 1);
            if at < 0 || f.base.is_null() { at } else if f.flag & WRITE != 0 { at + f.ptr.offset_from(f.base) as i64 } else { at - f.cnt as i64 }
        })
    }
    fn ftell(f: *mut File) -> i32 { _ftelli64(f) as i32 }
    fn fgetpos(f: *mut File, p: *mut i64) -> i32 { *p = _ftelli64(f); if *p < 0 { -1 } else { 0 } }
    fn fsetpos(f: *mut File, p: *const i64) -> i32 { _fseeki64(f, *p, 0) }
    fn setvbuf(f: *mut File, _b: *mut u8, mode: i32, _n: usize) -> i32 { with!(f, { f.sync(); f.flag = f.flag & !NOW | mode & NOW; }); 0 }
    fn setbuf(f: *mut File, b: *mut u8) { setvbuf(f, b, if b.is_null() { NOW } else { 0 }, 0); }
    fn _lock_file(f: *mut File) { (*f).lock.take(); }
    fn _unlock_file(f: *mut File) { (*f).lock.leave(); }
    fn perror(s: *const u8) {
        let e = bytes(string::strerror(thread().errno));
        fmt::complain(format_args!("{}{}{}\n", if s.is_null() { "".into() } else { testo(bytes(s)) }, if s.is_null() { "" } else { ": " }, String::from_utf8_lossy(e)));
    }
    fn tmpnam(b: *mut u8) -> *mut u8 {
        static mut NAME: [u8; 32] = [0; 32];
        static N: AtomicU32 = AtomicU32::new(0);
        let s = alloc::format!("C:\\tmp\\t{:x}.{:x}\0", GetTickCount64(), N.fetch_add(1, Ordering::Relaxed));
        string::strcpy(if b.is_null() { (&raw mut NAME).cast() } else { b }, s.as_ptr())
    }
    /// Un nome nuovo nella cartella dei file provvisori, che lo dica o no chi chiama.
    fn _tempnam(_dir: *const u8, _pre: *const u8) -> *mut u8 { give(bytes(tmpnam(core::ptr::null_mut())).iter().chain(&[0]).copied().collect::<Vec<u8>>().as_slice()) }
    fn _wtempnam(_dir: *const u16, _pre: *const u16) -> *mut u16 { give(&wide(bytes(tmpnam(core::ptr::null_mut())))) }
    fn tmpfile() -> *mut File { fopen(tmpnam(core::ptr::null_mut()), c"w+b".as_ptr().cast()) }
    fn tmpfile_s(f: *mut *mut File) -> i32 { *f = tmpfile(); (*f).is_null() as i32 }
}
