//! `stdio.h`. I programmi vedono l'inizio di `FILE`: `putc` (che da loro è una macro) e la libreria `fmt` scrivono direttamente in una
//! finestra nostra, `p`..`bf`, che a ogni chiamata si svuota in `out`. Per leggere lì ci sono zeri, e passano sempre da noi.
use crate::sys::fail;
use crate::thread::Lock;
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

const SIZE: usize = 32 << 10;
const WINDOW: usize = 4 << 10;

#[repr(C)]
pub struct File {
    p: *mut u8, r: i32, w: i32, flags: i16, file: i16, bf: [usize; 2], line: i32,
    fd: i32,
    lock: Lock, owner: usize, deep: u32,
    /// 0 a blocchi, 1 a righe, 2 subito; -1 da decidere alla prima scrittura.
    mode: i8,
    eof: bool, err: bool, append: bool,
    out: Vec<u8>,
    inp: Vec<u8>, at: usize,
    pid: i32,
    /// `open_memstream`: dove dire al programma testo e lunghezza. `funopen`: le sue funzioni, e il suo dato.
    mem: Option<(*mut *mut u8, *mut usize)>,
    own: Option<[usize; 5]>,
}
const fn file(fd: i32, mode: i8) -> File {
    File { p: null_mut(), r: 0, w: 0, flags: if mode > 0 { mode as i16 } else { 0 }, file: fd as i16, bf: [0; 2], line: 0, fd, lock: Lock::new(), owner: 0, deep: 0, mode, eof: false, err: false, append: false, out: Vec::new(), inp: Vec::new(), at: 0, pid: 0, mem: None, own: None }
}
static mut STD: [File; 3] = [file(0, -1), file(1, -1), file(2, 2)];
static mut ALL: Vec<*mut File> = Vec::new();
static ALLS: Lock = Lock::new();
data! {
    __stdinp: *mut File = &raw mut STD as *mut File;
    __stdoutp: *mut File = (&raw mut STD as *mut File).wrapping_add(1);
    __stderrp: *mut File = (&raw mut STD as *mut File).wrapping_add(2);
}

unsafe fn enter(f: *mut File) -> &'static mut File {
    let who = thread::me() as *mut _ as usize;
    let f = &mut *f;
    if f.owner != who { f.lock.take(); f.owner = who; }
    f.deep += 1;
    f.absorb();
    f
}
unsafe fn leave(f: &mut File) {
    f.r = 0;
    if f.p.is_null() { f.w = 0; }
    f.deep -= 1;
    if f.deep == 0 { f.owner = 0; f.lock.leave(); }
}

impl File {
    /// Il modo di scrivere, detto anche dove lo guardano i programmi.
    fn set(&mut self, m: i8) {
        self.mode = m;
        self.flags = m.max(0) as i16;
        (self.w, self.line) = if self.p.is_null() || m == 2 { (0, 0) } else if m == 1 { (0, -(WINDOW as i32)) } else { (WINDOW as i32, 0) };
    }
    /// Porta in `out` quello che il programma ha scritto da sé.
    unsafe fn absorb(&mut self) {
        let n = self.p as usize - self.bf[0];
        if n == 0 { return; }
        self.p = self.bf[0] as *mut u8;
        self.set(self.mode);
        self.put(core::slice::from_raw_parts(self.p, n));
    }
    unsafe fn put(&mut self, b: &[u8]) -> bool {
        if self.mode < 0 { self.set((file::isatty(self.fd) != 0) as i8); }
        // Quello letto e non ancora usato torna indietro, così si scrive al punto giusto.
        if self.at < self.inp.len() && self.own.is_none() { raw!(8, self.fd, self.at as isize - self.inp.len() as isize, 1); }
        self.inp.clear();
        self.at = 0;
        self.out.extend_from_slice(b);
        let full = match self.mode { 0 => self.out.len() >= SIZE, 1 => b.contains(&b'\n') || self.out.len() >= SIZE, _ => true };
        if let Some((p, n)) = self.mem { *n = self.out.len(); if self.deep == 1 { self.share(p); } return true; }
        !full || self.flush()
    }
    unsafe fn share(&mut self, p: *mut *mut u8) {
        *p = malloc::realloc(*p, self.out.len() + 1);
        core::ptr::copy_nonoverlapping(self.out.as_ptr(), *p, self.out.len());
        *(*p).add(self.out.len()) = 0;
    }
    unsafe fn flush(&mut self) -> bool {
        if self.mem.is_some() { return true; }
        let mut k = 0;
        while k < self.out.len() {
            let (p, n) = (self.out.as_ptr().add(k), self.out.len() - k);
            let r = match self.own { Some(o) if o[2] != 0 => core::mem::transmute::<usize, extern "C" fn(usize, *const u8, i32) -> i32>(arm::to(o[2]))(o[0], p, n as i32) as isize, Some(_) => -1, None => file::write(self.fd, p, n) };
            if r < 0 { if thread::me().errno == 4 { continue; } self.err = true; break; }
            k += r as usize;
        }
        self.out.clear();
        !self.err
    }
    /// Altri byte da leggere. Falso alla fine.
    unsafe fn fill(&mut self) -> bool {
        if !self.out.is_empty() { self.flush(); }
        // Chi aspetta una risposta ha di solito scritto la domanda senza andare a capo.
        if self.fd == 0 && STD[1].mode == 1 { fflush(__stdoutp); }
        self.at = 0;
        self.inp.clear();
        self.inp.reserve(SIZE);
        let r = match self.own { Some(o) if o[1] != 0 => core::mem::transmute::<usize, extern "C" fn(usize, *mut u8, i32) -> i32>(arm::to(o[1]))(o[0], self.inp.as_mut_ptr(), SIZE as i32) as isize, Some(_) => -1, None => file::read(self.fd, self.inp.as_mut_ptr(), SIZE) };
        if r > 0 { self.inp.set_len(r as usize); }
        (self.eof, self.err) = (self.eof || r == 0, self.err || r < 0);
        r > 0
    }
    unsafe fn get(&mut self) -> i32 {
        if self.at >= self.inp.len() && !self.fill() { return -1; }
        self.at += 1;
        self.inp[self.at - 1] as i32
    }
    /// Quello che è già pronto, chiedendone altro se non c'è niente.
    unsafe fn ready(&mut self) -> &[u8] {
        if self.at >= self.inp.len() { self.fill(); }
        &self.inp[self.at..]
    }
}

unsafe fn new(fd: i32) -> *mut File {
    let f = Box::into_raw(Box::new(file(fd, -1)));
    ALLS.take();
    (*&raw mut ALL).push(f);
    ALLS.leave();
    f
}
/// Dal modo (`r`, `w+`, `ax`…) alle opzioni di `open`, del Mac.
unsafe fn flags(m: *const u8) -> i32 {
    let m = bytes(m);
    let rw = if m.contains(&b'+') { 2 } else if m[0] == b'r' { 0 } else { 1 };
    rw | match m[0] { b'w' => 0x600, b'a' => 0x208, _ => 0 } | if m.contains(&b'x') { 0x800 } else { 0 } | if m.contains(&b'e') { 0x100_0000 } else { 0 }
}
/// Scrive tutto; dà quanti byte, o -1.
pub unsafe fn emit(f: *mut File, b: &[u8]) -> i32 {
    let f = enter(f);
    let ok = f.put(b);
    leave(f);
    if ok { b.len() as i32 } else { -1 }
}
/// Righe e testi fino a `end`, compreso, al massimo `max` byte.
unsafe fn until(f: *mut File, end: u8, max: usize) -> Vec<u8> {
    let f = enter(f);
    let mut v = Vec::new();
    while v.len() < max {
        let b = f.ready();
        if b.is_empty() { break; }
        let b = &b[..b.len().min(max - v.len())];
        let k = b.iter().position(|&c| c == end).map(|i| i + 1);
        let n = k.unwrap_or(b.len());
        v.extend_from_slice(&b[..n]);
        f.at += n;
        if k.is_some() { break; }
    }
    leave(f);
    v
}

c! {
    fn fopen(p: *const u8, m: *const u8) -> *mut File {
        let fd = file::open(p, flags(m), 0o666);
        if fd < 0 { return null_mut(); }
        let f = new(fd);
        (*f).append = *m == b'a';
        f
    }
    fn fdopen(fd: i32, _m: *const u8) -> *mut File { if raw!(72, fd, 1) < 0 { fail(9); return null_mut(); } new(fd) }
    fn freopen(p: *const u8, m: *const u8, f: *mut File) -> *mut File {
        let f = enter(f);
        f.flush();
        if !p.is_null() {
            let fd = file::open(p, flags(m), 0o666);
            if fd < 0 { leave(f); return null_mut(); }
            raw!(33, fd, f.fd);
            raw!(3, fd);
        }
        (f.eof, f.err, f.at) = (false, false, 0);
        f.set(if f.fd == 2 { 2 } else { -1 });
        f.inp.clear();
        leave(f);
        f
    }
    fn fclose(f: *mut File) -> i32 {
        let g = enter(f);
        let ok = g.flush();
        if let Some((p, _)) = g.mem { g.share(p); }
        if let Some(o) = g.own { if o[4] != 0 { core::mem::transmute::<usize, extern "C" fn(usize) -> i32>(arm::to(o[4]))(o[0]); } } else if g.mem.is_none() { raw!(3, g.fd); }
        leave(g);
        ALLS.take();
        let l = &mut *&raw mut ALL;
        let had = l.iter().position(|&x| x == f).map(|i| l.swap_remove(i));
        ALLS.leave();
        if had.is_some() { malloc::free((*f).bf[0] as *mut u8); drop(Box::from_raw(f)); }
        if ok { 0 } else { -1 }
    }
    fn fflush(f: *mut File) -> i32 {
        if f.is_null() { flush_all(); return 0; }
        let f = enter(f);
        let ok = f.flush();
        if let Some((p, _)) = f.mem { f.share(p); }
        leave(f);
        if ok { 0 } else { -1 }
    }
    fn fpurge(f: *mut File) -> i32 { let f = enter(f); f.out.clear(); f.inp.clear(); f.at = 0; leave(f); 0 }
    fn fwrite(b: *const u8, w: usize, n: usize, f: *mut File) -> usize { if w == 0 || n == 0 || emit(f, core::slice::from_raw_parts(b, w * n)) >= 0 { n } else { 0 } }
    fn fread(b: *mut u8, w: usize, n: usize, f: *mut File) -> usize {
        let (f, want, mut k) = (enter(f), w * n, 0);
        while k < want {
            // I pezzi grandi vanno dritti dove servono.
            if f.at >= f.inp.len() && want - k >= SIZE && f.own.is_none() {
                if !f.out.is_empty() { f.flush(); }
                let r = file::read(f.fd, b.add(k), want - k);
                if r <= 0 { (f.eof, f.err) = (f.eof || r == 0, f.err || r < 0); break; }
                k += r as usize;
                continue;
            }
            let r = f.ready();
            if r.is_empty() { break; }
            let m = r.len().min(want - k);
            core::ptr::copy_nonoverlapping(r.as_ptr(), b.add(k), m);
            (f.at, k) = (f.at + m, k + m);
        }
        leave(f);
        if w == 0 { 0 } else { k / w }
    }
    fn getc(f: *mut File) -> i32 { let f = enter(f); let c = f.get(); leave(f); c }
    fn getchar() -> i32 { getc(__stdinp) }
    fn ungetc(c: i32, f: *mut File) -> i32 {
        if c < 0 { return c; }
        let f = enter(f);
        if f.at > 0 { f.at -= 1; f.inp[f.at] = c as u8; } else { f.inp.insert(0, c as u8); }
        f.eof = false;
        leave(f);
        c
    }
    fn putc(c: i32, f: *mut File) -> i32 { if emit(f, &[c as u8]) < 0 { -1 } else { c & 255 } }
    fn __swbuf(c: i32, f: *mut File) -> i32 {
        let g = enter(f);
        g.put(&[]);
        let direct = g.mode == 0 || g.mode == 1 && c != 10;
        if direct && g.mem.is_none() {
            if g.p.is_null() { g.p = malloc::malloc(WINDOW); g.bf = [g.p as usize, WINDOW]; }
            g.set(g.mode);
            *g.p = c as u8;
            g.p = g.p.add(1);
            g.w -= 1;
        }
        leave(g);
        if direct && g.mem.is_none() { c & 255 } else { putc(c, f) }
    }
    fn putchar(c: i32) -> i32 { putc(c, __stdoutp) }
    fn fputs(s: *const u8, f: *mut File) -> i32 { emit(f, bytes(s)).min(1) }
    fn puts(s: *const u8) -> i32 { let f = enter(__stdoutp); let ok = f.put(bytes(s)) & f.put(b"\n"); leave(f); if ok { 10 } else { -1 } }
    fn fgets(b: *mut u8, n: i32, f: *mut File) -> *mut u8 { let v = until(f, b'\n', n.max(1) as usize - 1); if v.is_empty() { return null_mut(); } put(b, n as usize, &v); b }
    fn getdelim(b: *mut *mut u8, n: *mut usize, end: i32, f: *mut File) -> isize {
        let v = until(f, end as u8, usize::MAX);
        if v.is_empty() { return -1; }
        if (*b).is_null() || *n <= v.len() { *n = (v.len() + 1).next_power_of_two().max(128); *b = malloc::realloc(*b, *n); }
        put(*b, *n, &v);
        v.len() as isize
    }
    fn getline(b: *mut *mut u8, n: *mut usize, f: *mut File) -> isize { getdelim(b, n, 10, f) }
    fn fgetln(f: *mut File, n: *mut usize) -> *const u8 { let v = until(f, b'\n', usize::MAX); *n = v.len(); if v.is_empty() { null() } else { LINE = v; (*&raw const LINE).as_ptr() } }
    fn fputwc(c: u32, f: *mut File) -> i32 { match wide::encode(c) { Some((b, n)) if emit(f, &b[..n]) >= 0 => c as i32, _ => -1 } }
    fn fputws(s: *const u32, f: *mut File) -> i32 { emit(f, &wide::narrow(s, wide::wlen(s))).min(1) }
    fn getwc(f: *mut File) -> i32 {
        let (mut st, mut c) = ([0u8; 8], 0);
        loop { let b = getc(f); if b < 0 { return -1; } let b = b as u8; match wide::mbrtowc(&mut c, &b, 1, st.as_mut_ptr()) { usize::MAX => return -1, r if r <= 1 => return c as i32, _ => {} } }
    }
    fn ungetwc(c: i32, f: *mut File) -> i32 { if let Some((b, n)) = wide::encode(c as u32) { for i in (0..n).rev() { ungetc(b[i] as i32, f); } } c }
    fn fwide(_f: *mut File, _m: i32) -> i32 { 0 }

    fn fseeko(f: *mut File, d: i64, how: i32) -> i32 {
        let f = enter(f);
        f.flush();
        let d = if how == 1 { d - (f.inp.len() - f.at) as i64 } else { d };
        let r = match f.own { Some(o) if o[3] != 0 => core::mem::transmute::<usize, extern "C" fn(usize, i64, i32) -> i64>(arm::to(o[3]))(o[0], d, how) as isize, Some(_) => fail(29) as isize, None => call!(8, f.fd, d, how) };
        if r >= 0 { f.inp.clear(); (f.at, f.eof) = (0, false); }
        leave(f);
        if r < 0 { -1 } else { 0 }
    }
    fn ftello(f: *mut File) -> i64 {
        let f = enter(f);
        if f.append && !f.out.is_empty() { f.flush(); }
        let r = if f.mem.is_some() { 0 } else { call!(8, f.fd, 0, 1) as i64 };
        let r = if r < 0 { r } else { r + f.out.len() as i64 - (f.inp.len() - f.at) as i64 };
        leave(f);
        r
    }
    fn rewind(f: *mut File) { fseeko(f, 0, 0); (*f).err = false; }
    fn fgetpos(f: *mut File, p: *mut i64) -> i32 { *p = ftello(f); if *p < 0 { -1 } else { 0 } }
    fn fsetpos(f: *mut File, p: *const i64) -> i32 { fseeko(f, *p, 0) }
    fn feof(f: *const File) -> i32 { (*f).eof as i32 }
    fn ferror(f: *const File) -> i32 { (*f).err as i32 }
    fn clearerr(f: *mut File) { ((*f).eof, (*f).err) = (false, false); }
    fn fileno(f: *const File) -> i32 { if (*f).fd < 0 { fail(9) } else { (*f).fd } }
    fn setvbuf(f: *mut File, _b: *mut u8, m: i32, _n: usize) -> i32 { (*f).set(m as i8); 0 }
    fn setbuf(f: *mut File, b: *mut u8) { (*f).set(if b.is_null() { 2 } else { 0 }) }
    fn setlinebuf(f: *mut File) -> i32 { (*f).set(1); 0 }
    fn flockfile(f: *mut File) { enter(f); }
    fn ftrylockfile(f: *mut File) -> i32 { enter(f); 0 }
    fn funlockfile(f: *mut File) { leave(&mut *f) }
    fn perror(s: *const u8) {
        let e = string::message(thread::me().errno);
        emit(__stderrp, &if s.is_null() || *s == 0 { [e.as_bytes(), b"\n"].concat() } else { [bytes(s), b": ", e.as_bytes(), b"\n"].concat() });
    }
    fn open_memstream(p: *mut *mut u8, n: *mut usize) -> *mut File { let f = new(-1); (*p, *n) = (null_mut(), 0); ((*f).mem, (*f).mode) = (Some((p, n)), 0); (*f).share(p); f }
    fn fmemopen(b: *mut u8, n: usize, m: *const u8) -> *mut File { if *m != b'r' { fail(45); return null_mut(); } let f = new(-1); ((*f).inp, (*f).own) = (core::slice::from_raw_parts(b, n).to_vec(), Some([0; 5])); f }
    fn funopen(a: usize, r: usize, w: usize, s: usize, c: usize) -> *mut File { let f = new(-1); ((*f).own, (*f).mode) = (Some([a, r, w, s, c]), 0); f }
    fn popen(c: *const u8, m: *const u8) -> *mut File {
        let mut p = [0i32; 2];
        if call!(293, p.as_mut_ptr(), 0x80000) < 0 { return null_mut(); }
        let read = *m == b'r';
        let pid = proc::fork();
        if pid == 0 {
            raw!(33, p[read as usize], read as i32);
            let a = [c"sh".as_ptr().cast(), c"-c".as_ptr().cast(), c, null()];
            proc::execve(c"/bin/sh".as_ptr().cast(), a.as_ptr(), stdlib::environ as *const *const u8);
            sys::quit(127);
        }
        raw!(3, p[read as usize]);
        let f = new(p[!read as usize]);
        (*f).pid = pid;
        f
    }
    fn pclose(f: *mut File) -> i32 { let pid = (*f).pid; fclose(f); let mut s = 0; if proc::wait4(pid, &mut s, 0, null_mut()) < 0 { -1 } else { s } }
    fn tmpfile() -> *mut File { let mut n = *b"/tmp/tmp.XXXXXXXX\0"; let fd = file::mkstemp(n.as_mut_ptr()); if fd < 0 { return null_mut(); } raw!(87, n.as_ptr()); new(fd) }
    fn remove(p: *const u8) -> i32 { if raw!(87, p) == 0 { 0 } else { call!(84, p) as i32 } }
}
also! {
    "fgetc" getc; "getc_unlocked" getc; "getchar_unlocked" getchar; "__srget" getc; "fputc" putc; "putc_unlocked" putc; "putchar_unlocked" putchar; "fseek" fseeko; "ftell" ftello; "putwc" fputwc; "fgetwc" getwc;
    "feof_unlocked" feof; "ferror_unlocked" ferror; "fileno_unlocked" fileno; "clearerr_unlocked" clearerr; "fwrite_unlocked" fwrite;
}
static mut LINE: Vec<u8> = Vec::new();

/// Tutto quello che è rimasto da scrivere.
pub unsafe fn flush_all() {
    for f in &mut *&raw mut STD { f.absorb(); if !f.out.is_empty() { f.flush(); } }
    for &f in &*&raw const ALL { (*f).absorb(); if !(*f).out.is_empty() { (*f).flush(); } }
}
