//! File, cartelle e terminale: opzioni e strutture del Mac da una parte, di Linux dall'altra.
use crate::sys::{done, fail};
use crate::*;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

/// Coppie (bit del Mac, bit di Linux).
const OPEN: [(i32, i32); 13] = [(4, 0x800), (8, 0x400), (0x40, 0x2000), (0x80, 0x10_1000), (0x100, 0x2_0000), (0x200, 0x40), (0x400, 0x200), (0x800, 0x80), (0x2_0000, 0x100), (0x10_0000, 0x1_0000), (0x20_0000, 0x22_0000), (0x40_0000, 0x1000), (0x100_0000, 0x8_0000)];
fn to(t: &[(i32, i32)], v: i32) -> i32 {
    t.iter().filter(|p| v & p.0 != 0).fold(0, |a, p| a | p.1)
}
fn from(t: &[(i32, i32)], v: i32) -> i32 {
    t.iter().filter(|p| v & p.1 == p.1).fold(0, |a, p| a | p.0)
}
fn at(fd: i32) -> i32 {
    if fd == -2 { -100 } else { fd }
}

/// `stat` del Mac (coi numeri a 64 bit).
#[repr(C)]
pub struct Stat { pub dev: i32, pub mode: u16, pub nlink: u16, pub ino: u64, uid: u32, gid: u32, rdev: i32, times: [[i64; 2]; 4], size: i64, blocks: i64, bsize: i32, flags: u32, gen: u32, more: [i32; 5] }
unsafe fn stat_at(fd: i32, p: *const u8, o: *mut Stat, f: i32) -> i32 {
    let mut s = [0u64; 18];
    if call!(262, at(fd), p, s.as_mut_ptr(), f) < 0 { return -1; }
    let t = |i: usize| [s[i] as i64, s[i + 1] as i64];
    let dev = |d: u64| (((d >> 8 & 0xFFF) << 24) | (d & 0xFF)) as i32;
    *o = Stat { dev: dev(s[0]), mode: s[3] as u16, nlink: s[2] as u16, ino: s[1], uid: (s[3] >> 32) as u32, gid: s[4] as u32, rdev: dev(s[5]), times: [t(9), t(11), t(13), t(13)], size: s[6] as i64, blocks: s[8] as i64, bsize: s[7] as i32, flags: 0, gen: 0, more: [0; 5] };
    0
}

/// Cartella aperta: voci lette e non ancora date, e quella che il programma sta guardando.
pub struct Dir { fd: i32, buf: Vec<u8>, at: usize, len: usize, now: Box<Entry>, brief: Brief }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Entry { ino: u64, off: u64, len: u16, name_len: u16, kind: u8, name: [u8; 1024] }
impl Entry { /// Nome e tipo.
    pub fn seen(&self) -> (&[u8], u8) { (&self.name[..self.name_len as usize], self.kind) } }

/// Percorso vero, senza collegamenti, `.` e `..`.
pub unsafe fn canon(p: &str) -> Option<String> {
    let mut b = [0u8; 4096];
    let fd = raw!(2, [p, "\0"].concat().as_ptr(), 0x20_0000 | 0x8_0000, 0);
    if fd < 0 { done(fd); return None; }
    let n = raw!(89, alloc::format!("/proc/self/fd/{fd}\0").as_ptr(), b.as_mut_ptr(), 4096);
    raw!(3, fd);
    if n > 0 && b[0] == b'/' { return Some(String::from_utf8_lossy(&b[..n as usize]).into_owned()); }
    // Senza `/proc`: pezzo per pezzo.
    let mut left: Vec<String> = p.split('/').rev().map(|s| s.to_string()).collect();
    let mut out = String::new();
    if !p.starts_with('/') { let n = raw!(79, b.as_mut_ptr(), 4096); out = String::from_utf8_lossy(&b[..(n - 1).max(0) as usize]).into_owned(); }
    let mut links = 0;
    while let Some(s) = left.pop() {
        match s.as_str() {
            "" | "." => {}
            ".." => out.truncate(out.rfind('/').unwrap_or(0)),
            s => {
                let next = [out.as_str(), "/", s].concat();
                let n = raw!(89, [&next, "\0"].concat().as_ptr(), b.as_mut_ptr(), 4096);
                if n < 0 { out = next; continue; }
                links += 1;
                if links > 32 { fail(62); return None; }
                let to = String::from_utf8_lossy(&b[..n as usize]).into_owned();
                if to.starts_with('/') { out.clear(); }
                left.extend(to.split('/').rev().map(|s| s.to_string()));
            }
        }
    }
    Some(if out.is_empty() { "/".into() } else { out })
}

// `termios`: i bit che hanno un corrispondente, e il posto dei tasti speciali.
const IN: [(i32, i32); 14] = [(1, 1), (2, 2), (4, 4), (8, 8), (0x10, 0x10), (0x20, 0x20), (0x40, 0x40), (0x80, 0x80), (0x100, 0x100), (0x200, 0x400), (0x400, 0x1000), (0x800, 0x800), (0x2000, 0x2000), (0x4000, 0x4000)];
const OUT: [(i32, i32); 5] = [(1, 1), (2, 4), (0x10, 8), (0x20, 0x10), (0x40, 0x20)];
const CTL: [(i32, i32); 9] = [(0x100, 0x10), (0x200, 0x20), (0x400, 0x40), (0x800, 0x80), (0x1000, 0x100), (0x2000, 0x200), (0x4000, 0x400), (0x8000, 0x800), (0x3_0000, i32::MIN)];
const LOC: [(i32, i32); 13] = [(1, 0x800), (2, 0x10), (4, 0x20), (8, 8), (0x10, 0x40), (0x20, 0x400), (0x40, 0x200), (0x80, 1), (0x100, 2), (0x400, 0x8000), (0x40_0000, 0x100), (0x2000_0000, 0x4000), (i32::MIN, 0x80)];
const KEYS: [(u8, u8); 16] = [(0, 4), (1, 11), (2, 16), (3, 2), (4, 14), (5, 3), (6, 12), (8, 0), (9, 1), (10, 10), (12, 8), (13, 9), (14, 15), (15, 13), (16, 6), (17, 5)];
#[repr(C)]
pub struct Term { f: [u64; 4], cc: [u8; 20], speed: [u64; 2] }
#[repr(C)]
struct LinuxTerm { f: [i32; 4], line: u8, cc: [u8; 19] }

unsafe fn term_get(fd: i32, t: *mut Term) -> i32 {
    let mut l: LinuxTerm = core::mem::zeroed();
    if call!(16, fd, 0x5401, &mut l as *mut LinuxTerm) < 0 { return -1; }
    let g = |t: &[(i32, i32)], v| from(t, v) as u32 as u64;
    let mut m = Term { f: [g(&IN, l.f[0]), g(&OUT, l.f[1]), g(&CTL, l.f[2]), g(&LOC, l.f[3])], cc: [0xFF; 20], speed: [38400; 2] };
    // Zero vuol dire «nessun tasto» su Linux, 255 sul Mac; gli ultimi due sono numeri.
    for (a, b) in KEYS { let v = l.cc[b as usize]; m.cc[a as usize] = if v == 0 && a < 16 { 0xFF } else { v }; }
    *t = m;
    0
}
unsafe fn term_set(fd: i32, how: i32, t: *const Term) -> i32 {
    let mut l: LinuxTerm = core::mem::zeroed();
    let m = &*t;
    for (i, k) in [&IN[..], &OUT, &CTL, &LOC].iter().enumerate() { l.f[i] = to(k, m.f[i] as i32); }
    l.f[2] |= 0xF;
    for (a, b) in KEYS { let v = m.cc[a as usize]; l.cc[b as usize] = if v == 0xFF && a < 16 { 0 } else { v }; }
    call!(16, fd, 0x5402 + (how & 3), &l as *const LinuxTerm) as i32
}

unsafe fn fs(r: isize, s: &[u64; 15], o: *mut u8) -> i32 {
    if r < 0 { return -1; }
    core::ptr::write_bytes(o, 0, 2168);
    (o as *mut [u32; 2]).write([s[1] as u32, 1 << 20]);
    (o.add(8) as *mut [u64; 5]).write([s[2], s[3], s[4], s[5], s[6]]);
    put(o.add(72), 16, b"apfs");
    put(o.add(88), 1024, b"/");
    put(o.add(1112), 1024, b"/dev/disk1s1");
    0
}
/// `iovec` in fila: una sola chiamata per tutte.
unsafe fn vec(n: usize, fd: i32, v: usize, k: i32) -> isize {
    call!(n, fd, v, k)
}

instead!(open, 8 + 2, open);
instead!(openat, 8 + 3, openat);
instead!(fcntl, 8 + 2, fcntl);
instead!(ioctl, 8 + 2, ioctl);
c! {
    fn open(p: *const u8, f: i32, m: u32) -> i32 { openat(-2, p, f, m) }
    fn openat(d: i32, p: *const u8, f: i32, m: u32) -> i32 {
        let mut fd = call!(257, at(d), p, f & 3 | to(&OPEN, f), m & 0xFFFF) as i32;
        if fd < 0 && f & 3 == 0 { if let Some(p) = crate::text::stand_in(&crate::text(p)) { fd = call!(257, 0, p.as_ptr(), 0, 0) as i32; } }
        // `O_SHLOCK` e `O_EXLOCK`: aperto e già chiuso agli altri.
        if fd >= 0 && f & 0x30 != 0 { let r = call!(73, fd, (if f & 0x20 != 0 { 2 } else { 1 }) | f & 4); if r < 0 { raw!(3, fd); return -1; } }
        fd
    }
    fn creat(p: *const u8, m: u32) -> i32 { open(p, 0x601, m) }
    fn close(fd: i32) -> i32 { net::forget(fd); call!(3, fd) as i32 }
    fn read(fd: i32, b: *mut u8, n: usize) -> isize { let r = thread::point(|| call!(0, fd, b, n)); if r <= 0 { thread::pthread_testcancel(); } r }
    fn write(fd: i32, b: *const u8, n: usize) -> isize { call!(1, fd, b, n) }
    fn pread(fd: i32, b: *mut u8, n: usize, o: i64) -> isize { call!(17, fd, b, n, o) }
    fn pwrite(fd: i32, b: *const u8, n: usize, o: i64) -> isize { call!(18, fd, b, n, o) }
    fn readv(fd: i32, v: usize, n: i32) -> isize { vec(19, fd, v, n) }
    fn writev(fd: i32, v: usize, n: i32) -> isize { vec(20, fd, v, n) }
    fn preadv(fd: i32, v: usize, n: i32, o: i64) -> isize { call!(295, fd, v, n, o, 0) }
    fn pwritev(fd: i32, v: usize, n: i32, o: i64) -> isize { call!(296, fd, v, n, o, 0) }
    fn lseek(fd: i32, o: i64, how: i32) -> i64 { call!(8, fd, o, match how { 3 => 4, 4 => 3, h => h }) as i64 }
    fn dup(fd: i32) -> i32 { call!(32, fd) as i32 }
    fn dup2(a: i32, b: i32) -> i32 { call!(33, a, b) as i32 }
    fn pipe(p: *mut i32) -> i32 { call!(22, p) as i32 }
    fn fsync(fd: i32) -> i32 { call!(74, fd) as i32 }
    fn sync() { raw!(162); }
    fn ftruncate(fd: i32, n: i64) -> i32 { call!(77, fd, n) as i32 }
    fn truncate(p: *const u8, n: i64) -> i32 { call!(76, p, n) as i32 }
    fn flock(fd: i32, how: i32) -> i32 { call!(73, fd, how) as i32 }

    fn fcntl(fd: i32, c: i32, a: usize) -> i32 {
        match c {
            0..=2 => call!(72, fd, c, a) as i32,
            3 => { let r = call!(72, fd, 3) as i32; if r < 0 { r } else { r & 3 | from(&OPEN[..4], r) } }
            4 => call!(72, fd, 4, to(&OPEN[..4], a as i32)) as i32,
            67 => call!(72, fd, 1030, a) as i32,
            7..=9 => {
                // `flock`: inizio, lunghezza, processo, tipo, da dove.
                let m = a as *mut i64;
                let k = *m.add(2);
                let kind = match (k >> 32) as i16 { 1 => 0, 3 => 1, _ => 2 };
                let mut l = [(kind | (k >> 48) << 16) & 0xFFFF_FFFF, *m, *m.add(1), 0];
                let r = call!(72, fd, c - 2, l.as_mut_ptr()) as i32;
                if c == 7 && r == 0 { let t = [1, 3, 2][l[0] as usize & 3]; (*m, *m.add(1), *m.add(2)) = (l[1], l[2], l[3] & 0xFFFF_FFFF | t << 32 | (l[0] >> 16 & 0xFFFF) << 48); }
                r
            }
            50 => {
                let n = raw!(89, alloc::format!("/proc/self/fd/{fd}\0").as_ptr(), a, 1023);
                if n < 0 { return fail(9); }
                *((a + n as usize) as *mut u8) = 0;
                0
            }
            51 | 85 => fsync(fd),
            // Consigli sul disco: qui non servono.
            42 | 44 | 45 | 48 | 62 | 73 | 76 => 0,
            _ => fail(22),
        }
    }
    fn ioctl(fd: i32, c: u64, a: usize) -> i32 {
        match c as u32 {
            0x4004_667F => call!(16, fd, 0x541B, a) as i32,
            0x8004_667E => call!(16, fd, 0x5421, a) as i32,
            0x4008_7468 => call!(16, fd, 0x5413, a) as i32,
            0x8008_7467 => call!(16, fd, 0x5414, a) as i32,
            0x4048_7413 => term_get(fd, a as *mut Term),
            0x8048_7414..=0x8048_7416 => term_set(fd, c as i32 - 0x8048_7414u32 as i32, a as *const Term),
            0x4004_7477 => call!(16, fd, 0x540F, a) as i32,
            0x8004_7476 => call!(16, fd, 0x5410, a) as i32,
            0x2000_7461 => call!(16, fd, 0x540E, 0) as i32,
            0x2000_7471 => call!(16, fd, 0x5422, 0) as i32,
            0x2000_6601 => call!(72, fd, 2, 1) as i32,
            0x2000_6602 => call!(72, fd, 2, 0) as i32,
            _ => fail(25),
        }
    }

    fn stat(p: *const u8, o: *mut Stat) -> i32 { stat_at(-2, p, o, 0) }
    fn lstat(p: *const u8, o: *mut Stat) -> i32 { stat_at(-2, p, o, 0x100) }
    fn fstat(fd: i32, o: *mut Stat) -> i32 { stat_at(fd, c"".as_ptr().cast(), o, 0x1000) }
    fn fstatat(d: i32, p: *const u8, o: *mut Stat, f: i32) -> i32 { stat_at(d, p, o, if f & 0x20 != 0 { 0x100 } else { 0 }) }
    fn statfs(p: *const u8, o: *mut u8) -> i32 { let mut s = [0; 15]; fs(call!(137, p, s.as_mut_ptr()), &s, o) }
    fn fstatfs(fd: i32, o: *mut u8) -> i32 { let mut s = [0; 15]; fs(call!(138, fd, s.as_mut_ptr()), &s, o) }
    fn statvfs(p: *const u8, o: *mut u64) -> i32 {
        let mut s = [0u64; 15];
        if call!(137, p, s.as_mut_ptr()) < 0 { return -1; }
        let two = |a: u64, b: u64| a & 0xFFFF_FFFF | b << 32;
        (o as *mut [u64; 8]).write([s[1], s[1], two(s[2], s[3]), two(s[4], s[5]), two(s[6], s[6]), 0, 0, 255]);
        0
    }
    fn getfsstat(o: *mut u8, n: i32, _f: i32) -> i32 { if !o.is_null() && n >= 2168 { statfs(c"/".as_ptr().cast(), o); } 1 }
    fn getmntinfo(o: *mut *mut u8, _f: i32) -> i32 { *o = malloc::malloc(2168); getfsstat(*o, 2168, 0) }
    fn access(p: *const u8, m: i32) -> i32 { call!(21, p, m) as i32 }
    fn faccessat(d: i32, p: *const u8, m: i32, _f: i32) -> i32 { call!(269, at(d), p, m) as i32 }
    fn mkdir(p: *const u8, m: u32) -> i32 { call!(83, p, m & 0xFFFF) as i32 }
    fn mkdirat(d: i32, p: *const u8, m: u32) -> i32 { call!(258, at(d), p, m & 0xFFFF) as i32 }
    fn rmdir(p: *const u8) -> i32 { call!(84, p) as i32 }
    fn unlink(p: *const u8) -> i32 { call!(87, p) as i32 }
    fn unlinkat(d: i32, p: *const u8, f: i32) -> i32 { call!(263, at(d), p, if f & 0x80 != 0 { 0x200 } else { 0 }) as i32 }
    fn rename(a: *const u8, b: *const u8) -> i32 { call!(82, a, b) as i32 }
    fn renameat(d: i32, a: *const u8, e: i32, b: *const u8) -> i32 { call!(264, at(d), a, at(e), b) as i32 }
    // 4: solo se non c'è già; 2: scambiali.
    fn renamex_np(a: *const u8, b: *const u8, f: u32) -> i32 { renameatx_np(-2, a, -2, b, f) }
    fn renameatx_np(d: i32, a: *const u8, e: i32, b: *const u8, f: u32) -> i32 { call!(316, at(d), a, at(e), b, f >> 2 & 1 | f & 2) as i32 }
    fn link(a: *const u8, b: *const u8) -> i32 { call!(86, a, b) as i32 }
    fn linkat(d: i32, a: *const u8, e: i32, b: *const u8, f: i32) -> i32 { call!(265, at(d), a, at(e), b, (f & 0x40) << 4) as i32 }
    fn symlink(a: *const u8, b: *const u8) -> i32 { call!(88, a, b) as i32 }
    fn symlinkat(a: *const u8, d: i32, b: *const u8) -> i32 { call!(266, a, at(d), b) as i32 }
    fn readlink(p: *const u8, b: *mut u8, n: usize) -> isize { call!(89, p, b, n) }
    fn readlinkat(d: i32, p: *const u8, b: *mut u8, n: usize) -> isize { call!(267, at(d), p, b, n) }
    fn chmod(p: *const u8, m: u32) -> i32 { call!(90, p, m & 0xFFFF) as i32 }
    fn fchmod(fd: i32, m: u32) -> i32 { call!(91, fd, m & 0xFFFF) as i32 }
    fn fchmodat(d: i32, p: *const u8, m: u32, _f: i32) -> i32 { call!(268, at(d), p, m & 0xFFFF) as i32 }
    fn chown(p: *const u8, u: u32, g: u32) -> i32 { call!(92, p, u, g) as i32 }
    fn fchown(fd: i32, u: u32, g: u32) -> i32 { call!(93, fd, u, g) as i32 }
    fn lchown(p: *const u8, u: u32, g: u32) -> i32 { call!(94, p, u, g) as i32 }
    fn fchownat(d: i32, p: *const u8, u: u32, g: u32, f: i32) -> i32 { call!(260, at(d), p, u, g, (f & 0x20) << 3) as i32 }
    fn lchmod(p: *const u8, m: u32) -> i32 { chmod(p, m) }
    fn lchflags(_p: usize, _f: u32) -> i32 { 0 }
    fn mknod(p: *const u8, m: u32, d: i32) -> i32 { mknodat(-2, p, m, d) }
    fn mknodat(d: i32, p: *const u8, m: u32, n: i32) -> i32 { call!(259, at(d), p, m & 0xFFFF, n) as i32 }
    fn mkfifo(p: *const u8, m: u32) -> i32 { mknod(p, m & 0xFFF | 0x1000, 0) }
    fn mkfifoat(d: i32, p: *const u8, m: u32) -> i32 { mknodat(d, p, m & 0xFFF | 0x1000, 0) }
    // 0 togli, 1 metti e aspetta, 2 metti se si può, 3 guarda. La parte di file comincia da dove si è.
    fn lockf(fd: i32, how: i32, n: i64) -> i32 {
        let mut l = [(if how == 0 { 2u64 } else { 1 }) | 1 << 32, 0, n as u64, 0];
        if how == 3 { return if call!(72, fd, 5, l.as_mut_ptr()) < 0 { -1 } else if l[0] as u16 == 2 { 0 } else { fail(35) }; }
        call!(72, fd, if how == 1 { 7 } else { 6 }, l.as_ptr()) as i32
    }
    fn getttynam(_n: usize) -> usize { 0 }
    fn ctermid_r(b: *mut u8) -> *mut u8 { put(b, 9, b"/dev/tty"); b }
    // Un terminale finto: chi lo tiene, e chi ci sta dentro.
    fn posix_openpt(f: i32) -> i32 { call!(2, c"/dev/ptmx".as_ptr(), 2 | if f & 0x20000 != 0 { 0x100 } else { 0 } | if f & 0x100_0000 != 0 { 0x80000 } else { 0 }, 0) as i32 }
    fn grantpt(_fd: i32) -> i32 { 0 }
    fn unlockpt(fd: i32) -> i32 { let no = 0i32; call!(16, fd, 0x4004_5431u32, &raw const no) as i32 }
    fn ptsname_r(fd: i32, b: *mut u8, n: usize) -> i32 { let mut k = 0i32; if raw!(16, fd, 0x8004_5430u32, &raw mut k) < 0 { return 25; } put(b, n, alloc::format!("/dev/pts/{k}").as_bytes()); 0 }
    fn ptsname(fd: i32) -> *const u8 { let t = &mut thread::me().text; if ptsname_r(fd, t.as_mut_ptr(), 256) == 0 { t.as_ptr() } else { null() } }
    fn openpty(a: *mut i32, b: *mut i32, name: *mut u8, t: *const Term, size: usize) -> i32 {
        let m = posix_openpt(0);
        if m < 0 { return -1; }
        let mut p = [0u8; 64];
        let s = if unlockpt(m) < 0 || ptsname_r(m, p.as_mut_ptr(), 64) != 0 { -1 } else { call!(2, p.as_ptr(), 0x102, 0) as i32 };
        if s < 0 { raw!(3, m); return -1; }
        if !name.is_null() { put(name, 64, bytes(p.as_ptr())); }
        if !t.is_null() { term_set(s, 0, t); }
        if size != 0 { raw!(16, s, 0x5414, size); }
        (*a, *b) = (m, s);
        0
    }
    fn login_tty(fd: i32) -> i32 { proc::setsid(); if call!(16, fd, 0x540E, 0) < 0 { return -1; } for i in 0..3 { raw!(33, fd, i); } if fd > 2 { raw!(3, fd); } 0 }
    fn forkpty(a: *mut i32, name: *mut u8, t: *const Term, size: usize) -> i32 {
        let mut b = 0;
        if openpty(a, &mut b, name, t, size) < 0 { return -1; }
        let p = proc::fork();
        if p == 0 { raw!(3, *a); login_tty(b); } else { raw!(3, b); }
        p
    }
    fn chflags(_p: usize, _f: u32) -> i32 { 0 }
    fn umask(m: u32) -> u32 { raw!(95, m & 0xFFFF) as u32 }
    fn chdir(p: *const u8) -> i32 { call!(80, p) as i32 }
    fn fchdir(fd: i32) -> i32 { call!(81, fd) as i32 }
    fn chroot(_p: usize) -> i32 { fail(1) }
    fn getcwd(b: *mut u8, n: usize) -> *mut u8 {
        let mut t = [0u8; 4096];
        let r = call!(79, t.as_mut_ptr(), 4096);
        if r < 0 { return null_mut(); }
        if !b.is_null() && r as usize > n { fail(34); return null_mut(); }
        let b = if b.is_null() { malloc::malloc(n.max(r as usize)) } else { b };
        core::ptr::copy_nonoverlapping(t.as_ptr(), b, r as usize);
        b
    }
    fn realpath(p: *const u8, o: *mut u8) -> *mut u8 {
        let Some(c) = canon(&text(p)) else { return null_mut() };
        let c = [c.as_bytes(), b"\0"].concat();
        if o.is_null() { return give(&c); }
        core::ptr::copy_nonoverlapping(c.as_ptr(), o, c.len());
        o
    }
    // Un'ora con i nanosecondi a -1 è «adesso», a -2 «com'era».
    fn utimensat(d: i32, p: *const u8, t: *const [i64; 2], f: i32) -> i32 {
        let k: [[i64; 2]; 2] = if t.is_null() { [[0, 0x3FFF_FFFF]; 2] } else { core::array::from_fn(|i| { let t = *t.add(i); [t[0], match t[1] { -1 => 0x3FFF_FFFF, -2 => 0x3FFF_FFFE, n => n }] }) };
        call!(280, at(d), p, k.as_ptr(), (f & 0x20) << 3) as i32
    }
    fn futimens(fd: i32, t: *const [i64; 2]) -> i32 { utimensat(fd, null(), t, 0) }
    fn utimes(p: *const u8, t: *const [i64; 2]) -> i32 { if t.is_null() { return utimensat(-2, p, null(), 0); } let k = [0, 1].map(|i| [(*t.add(i))[0], ((*t.add(i))[1] as i32) as i64 * 1000]); utimensat(-2, p, k.as_ptr(), 0) }
    fn lutimes(p: *const u8, t: *const [i64; 2]) -> i32 { let k = [0, 1].map(|i| [(*t.add(i))[0], ((*t.add(i))[1] as i32) as i64 * 1000]); utimensat(-2, p, k.as_ptr(), 0x20) }
    fn futimes(fd: i32, t: *const [i64; 2]) -> i32 { if t.is_null() { return futimens(fd, null()); } let k = [0, 1].map(|i| [(*t.add(i))[0], ((*t.add(i))[1] as i32) as i64 * 1000]); futimens(fd, k.as_ptr()) }
    fn utime(p: *const u8, t: *const i64) -> i32 { if t.is_null() { return utimensat(-2, p, null(), 0); } let k = [[*t, 0], [*t.add(1), 0]]; utimensat(-2, p, k.as_ptr(), 0) }
    fn mkstemps(t: *mut u8, tail: i32) -> i32 {
        for _ in 0..64 { unique(t, tail as usize); let fd = open(t, 0xA02, 0o600); if fd >= 0 || thread::me().errno != 17 { return fd; } }
        -1
    }
    fn mkstemp(t: *mut u8) -> i32 { mkstemps(t, 0) }
    fn mkostemp(t: *mut u8, f: i32) -> i32 { let fd = mkstemps(t, 0); if fd >= 0 && f & 0x100_0000 != 0 { raw!(72, fd, 2, 1); } fd }
    fn mkdtemp(t: *mut u8) -> *mut u8 { for _ in 0..64 { unique(t, 0); if mkdir(t, 0o700) == 0 { return t; } if thread::me().errno != 17 { break; } } null_mut() }
    fn mktemp(t: *mut u8) -> *mut u8 { unique(t, 0); t }

    fn opendir(p: *const u8) -> *mut Dir { let fd = open(p, 0x110_0000, 0); if fd < 0 { null_mut() } else { fdopendir(fd) } }
    fn fdopendir(fd: i32) -> *mut Dir {
        let mut s = core::mem::zeroed::<Stat>();
        if fstat(fd, &mut s) < 0 { return null_mut(); }
        if s.mode & 0o170000 != 0o40000 { fail(20); return null_mut(); }
        Box::into_raw(Box::new(Dir { fd, buf: alloc::vec![0; 32 << 10], at: 0, len: 0, now: Box::new(core::mem::zeroed()), brief: core::mem::zeroed() }))
    }
    fn readdir(d: *mut Dir) -> *mut Entry {
        let d = &mut *d;
        if d.at >= d.len {
            let n = call!(217, d.fd, d.buf.as_mut_ptr(), d.buf.len());
            if n <= 0 { return null_mut(); }
            (d.at, d.len) = (0, n as usize);
        }
        // Voce di Linux: numero, punto dopo, lunghezza, tipo, nome.
        let p = d.buf.as_ptr().add(d.at);
        let n = bytes(p.add(19));
        let e = &mut *d.now;
        (e.ino, e.off, e.kind, e.name_len) = ((p as *const u64).read_unaligned(), (p.add(8) as *const u64).read_unaligned(), *p.add(18), n.len() as u16);
        e.len = (21 + n.len() as u16 + 1 + 7) & !7;
        put(e.name.as_mut_ptr(), 1024, n);
        d.at += (p.add(16) as *const u16).read_unaligned() as usize;
        e
    }
    fn readdir_r(d: *mut Dir, e: *mut Entry, o: *mut *mut Entry) -> i32 {
        let was = core::mem::replace(&mut thread::me().errno, 0);
        let r = readdir(d);
        let bad = core::mem::replace(&mut thread::me().errno, was);
        *o = if r.is_null() { r } else { core::ptr::copy_nonoverlapping(r as *const u8, e.cast(), 22 + (*r).name_len as usize); e };
        bad
    }
    fn closedir(d: *mut Dir) -> i32 { let d = Box::from_raw(d); call!(3, d.fd) as i32 }
    fn rewinddir(d: *mut Dir) { raw!(8, (*d).fd, 0, 0); ((*d).at, (*d).len) = (0, 0); }
    fn telldir(d: *mut Dir) -> i64 { (*d).now.off as i64 }
    fn seekdir(d: *mut Dir, o: i64) { raw!(8, (*d).fd, o, 0); ((*d).at, (*d).len) = (0, 0); }
    fn dirfd(d: *mut Dir) -> i32 { (*d).fd }
    fn scandir(p: *const u8, o: *mut *mut *mut Entry, keep: Option<extern "C" fn(*const Entry) -> i32>, by: Option<unsafe extern "C" fn(*const u8, *const u8) -> i32>) -> i32 {
        let d = opendir(p);
        if d.is_null() { return -1; }
        let (mut v, keep) = (Vec::new(), arm::fun(keep));
        loop { let e = readdir(d); if e.is_null() { break; } if keep.is_none_or(|k| k(e) != 0) { v.push(give(&[e.read()])); } }
        closedir(d);
        if let Some(f) = by { stdlib::qsort(v.as_mut_ptr().cast(), v.len(), 8, f); }
        *o = give(&v);
        v.len() as i32
    }
    fn alphasort(a: *const *const Entry, b: *const *const Entry) -> i32 { string::strcmp((**a).name.as_ptr(), (**b).name.as_ptr()) }

    fn isatty(fd: i32) -> i32 { let mut t = [0u8; 64]; if call!(16, fd, 0x5401, t.as_mut_ptr()) < 0 { 0 } else { 1 } }
    fn ttyname(fd: i32) -> *const u8 { if isatty(fd) != 0 { c"/dev/tty".as_ptr().cast() } else { null() } }
    fn ttyname_r(fd: i32, b: *mut u8, n: usize) -> i32 { if isatty(fd) == 0 { return 25; } put(b, n, b"/dev/tty"); 0 }
    fn ctermid(b: *mut u8) -> *const u8 { if b.is_null() { return c"/dev/tty".as_ptr().cast(); } put(b, 1024, b"/dev/tty"); b }
    fn tcgetattr(fd: i32, t: *mut Term) -> i32 { term_get(fd, t) }
    fn tcsetattr(fd: i32, how: i32, t: *const Term) -> i32 { term_set(fd, how, t) }
    fn tcgetpgrp(fd: i32) -> i32 { let mut g = 0i32; if call!(16, fd, 0x540F, &mut g as *mut i32) < 0 { -1 } else { g } }
    fn tcsetpgrp(fd: i32, g: i32) -> i32 { call!(16, fd, 0x5410, &g as *const i32) as i32 }
    fn tcflush(fd: i32, q: i32) -> i32 { call!(16, fd, 0x540B, q - 1) as i32 }
    fn tcdrain(_fd: i32) -> i32 { 0 }
    fn tcflow(_fd: i32, _a: i32) -> i32 { 0 }
    fn tcsendbreak(_fd: i32, _d: i32) -> i32 { 0 }
    fn cfmakeraw(t: *mut Term) { let t = &mut *t; t.f = [1, 0, 0xB00, 0]; (t.cc[16], t.cc[17]) = (1, 0); }
    fn cfgetospeed(t: *const Term) -> u64 { (*t).speed[1] }
    fn cfgetispeed(t: *const Term) -> u64 { (*t).speed[0] }
    fn cfsetospeed(t: *mut Term, s: u64) -> i32 { (*t).speed[1] = s; 0 }
    fn cfsetispeed(t: *mut Term, s: u64) -> i32 { (*t).speed[0] = s; 0 }
    fn cfsetspeed(t: *mut Term, s: u64) -> i32 { (*t).speed = [s, s]; 0 }

    // Attributi in più sui file: non ne diamo e non ne teniamo.
    fn getxattr(_p: usize, _n: usize, _v: usize, _s: usize, _o: u32, _f: i32) -> isize { fail(93) as isize }
    fn listxattr(_p: usize, _b: usize, _n: usize, _f: i32) -> isize { 0 }
    fn setxattr(_p: usize, _n: usize, _v: usize, _s: usize, _o: u32, _f: i32) -> i32 { fail(45) }
    fn removexattr(_p: usize, _n: usize, _f: i32) -> i32 { fail(93) }
    fn acl_get_link_np(_p: usize, _t: i32) -> usize { fail(2); 0 }
    fn acl_get_fd(_f: i32) -> usize { fail(2); 0 }
    fn acl_free(_a: usize) -> i32 { 0 }

    fn copyfile_state_alloc() -> *mut u8 { malloc::calloc(1, 64) }
    fn copyfile_state_free(s: *mut u8) -> i32 { malloc::free(s); 0 }
    fn copyfile_state_get(s: *const i64, k: u32, o: *mut i64) -> i32 { if k != 8 { return fail(22); } *o = *s; 0 }
    fn copyfile_state_set(_s: usize, _k: u32, _v: usize) -> i32 { 0 }
    fn fcopyfile(a: i32, b: i32, s: *mut i64, f: u32) -> i32 {
        // 8: i dati; 2: permessi e ore.
        if f & 8 != 0 {
            let mut t = alloc::vec![0u8; 64 << 10];
            loop {
                let n = read(a, t.as_mut_ptr(), t.len());
                if n < 0 { return -1; }
                if !s.is_null() { *s += n as i64; }
                if n == 0 { break; }
                let mut k = 0;
                while k < n { let w = write(b, t.as_ptr().add(k as usize), (n - k) as usize); if w < 0 { return -1; } k += w; }
            }
        }
        if f & 2 != 0 { let mut s = core::mem::zeroed::<Stat>(); if fstat(a, &mut s) == 0 { fchmod(b, s.mode as u32 & 0o7777); futimens(b, s.times.as_ptr()); } }
        0
    }
    fn copyfile(a: *const u8, b: *const u8, s: *mut i64, f: u32) -> i32 {
        let x = open(a, 0x100_0000, 0);
        if x < 0 { return -1; }
        let y = open(b, 0x100_0601 | if f & 1 << 17 != 0 { 0x800 } else { 0 }, 0o644);
        let r = if y < 0 { -1 } else { fcopyfile(x, y, s, f) };
        let e = thread::me().errno;
        raw!(3, x);
        if y >= 0 { raw!(3, y); }
        thread::me().errno = e;
        r
    }
    // Copia istantanea: qui non c'è, e chi la prova sa cosa fare dopo.
    fn clonefile(_a: usize, _b: usize, _f: u32) -> i32 { fail(45) }
    fn fclonefileat(_a: i32, _d: i32, _b: usize, _f: u32) -> i32 { fail(45) }
    fn clonefileat(_d: i32, _a: usize, _e: i32, _b: usize, _f: u32) -> i32 { fail(45) }
    fn getattrlist(_p: usize, _a: usize, _b: usize, _n: usize, _o: u32) -> i32 { fail(45) }
    fn fgetattrlist(_f: i32, _a: usize, _b: usize, _n: usize, _o: u32) -> i32 { fail(45) }
    fn getattrlistbulk(_f: i32, _a: usize, _b: usize, _n: usize, _o: u64) -> i32 { fail(45) }
    fn fsctl(_p: usize, _c: u64, _a: usize, _o: u32) -> i32 { fail(25) }
    fn devname_r(_d: i32, _m: u32, b: *mut u8, n: i32) -> *mut u8 { put(b, n as usize, b"??"); b }
    fn fnmatch(p: *const u8, s: *const u8, f: i32) -> i32 { !glob(bytes(p), bytes(s), f, true) as i32 }

    fn mmap(a: usize, n: usize, p: i32, f: i32, fd: i32, o: i64) -> usize {
        let l = f & 0x13 | if f & 0x1000 != 0 { 0x20 } else { 0 } | if f & 0x40 != 0 { 0x4000 } else { 0 };
        let fd = if f & 0x1000 != 0 { -1 } else { fd };
        if !arm::on() { return call!(9, a, n, p & 7, l, fd, o) as usize; }
        if f & 0x10 != 0 {
            let r = call!(9, a, n, arm::text(p), l, fd, o) as usize;
            if r != usize::MAX { arm::fresh(a, n, p); }
            return r;
        }
        // Pagine da 16 KB: si prende un posto più largo e si lascia quello che avanza.
        let (page, n) = (mach::page(), n.next_multiple_of(mach::page()));
        let r = call!(9, a, n + page - 4096, 0, 0x4022, -1isize, 0) as usize;
        if r == usize::MAX { return r; }
        let at = r.next_multiple_of(page);
        if at > r { raw!(11, r, at - r); }
        if at - r < page - 4096 { raw!(11, at + n, page - 4096 - (at - r)); }
        let r = call!(9, at, n, arm::text(p), l | 0x10, fd, o) as usize;
        if r == usize::MAX { raw!(11, at, n); } else { arm::fresh(at, n, p); }
        r
    }
    fn munmap(a: usize, n: usize) -> i32 { let n = n.next_multiple_of(mach::page()); arm::lost(a, n); call!(11, a, n) as i32 }
    fn mprotect(a: usize, n: usize, p: i32) -> i32 { let r = call!(10, a, n, arm::text(p)) as i32; if r == 0 && arm::on() && p & 4 != 0 { a64::jit::cover(a as u64, n.next_multiple_of(4) as u64); } r }
    fn msync(a: usize, n: usize, f: i32) -> i32 { call!(26, a, n, if f & 1 != 0 { 1 } else { 4 } | f & 2) as i32 }
    // Dal 5 in poi sono consigli del Mac: si può sempre non seguirli.
    fn madvise(a: usize, n: usize, h: i32) -> i32 { match h { 0..=3 => call!(28, a, n, h) as i32, 5 | 7 => { raw!(28, a, n, 8); 0 } _ => 0 } }
    fn posix_madvise(_a: usize, _n: usize, _h: i32) -> i32 { 0 }
    fn mlock(_a: usize, _n: usize) -> i32 { 0 }
    fn munlock(_a: usize, _n: usize) -> i32 { 0 }
    fn minherit(_a: usize, _n: usize, _h: i32) -> i32 { 0 }
    fn shm_open(_n: usize, _f: i32) -> i32 { fail(78) }
}
also! { "stat64" stat; "lstat64" lstat; "fstat64" fstat; "fstatat64" fstatat; "statfs64" statfs; "fstatfs64" fstatfs; "fdatasync" fsync; "getmntinfo64" getmntinfo; }

/// Le app Intel fatte per Mac OS X 10.5 o prima chiedono `stat` e `readdir` senza `$INODE64`: strutture più corte, col
/// numero del file a 32 bit.
#[repr(C)]
pub struct Short { dev: i32, ino: u32, mode: u16, nlink: u16, uid: u32, gid: u32, rdev: i32, times: [[i64; 2]; 3], size: i64, blocks: i64, bsize: i32, flags: u32, gen: u32, more: [i32; 5] }
#[repr(C)]
pub struct Brief { ino: u32, len: u16, kind: u8, name_len: u8, name: [u8; 256] }
unsafe fn short(o: *mut Short, ask: impl FnOnce(*mut Stat) -> i32) -> i32 {
    let mut s = core::mem::zeroed::<Stat>();
    let r = ask(&mut s);
    if r == 0 { *o = Short { dev: s.dev, ino: s.ino as u32, mode: s.mode, nlink: s.nlink, uid: s.uid, gid: s.gid, rdev: s.rdev, times: [s.times[0], s.times[1], s.times[2]], size: s.size, blocks: s.blocks, bsize: s.bsize, flags: s.flags, gen: s.gen, more: [0; 5] }; }
    r
}
unsafe extern "C" fn stat_short(p: *const u8, o: *mut Short) -> i32 { short(o, |s| stat(p, s)) }
unsafe extern "C" fn lstat_short(p: *const u8, o: *mut Short) -> i32 { short(o, |s| lstat(p, s)) }
unsafe extern "C" fn fstat_short(fd: i32, o: *mut Short) -> i32 { short(o, |s| fstat(fd, s)) }
unsafe extern "C" fn readdir_short(d: *mut Dir) -> *mut Brief {
    let e = readdir(d);
    if e.is_null() { return null_mut(); }
    let (e, o) = (&*e, &mut (*d).brief);
    let n = e.name_len.min(255);
    (o.ino, o.len, o.kind, o.name_len) = (e.ino as u32, (8 + n + 4) & !3, e.kind, n as u8);
    put(o.name.as_mut_ptr(), 256, &e.name[..n as usize]);
    o
}
also! { "stat$32" stat_short; "lstat$32" lstat_short; "fstat$32" fstat_short; "readdir$32" readdir_short; }

/// Riempie le `X` in fondo al modello (prima degli ultimi `tail` byte).
unsafe fn unique(t: *mut u8, tail: usize) {
    let mut i = string::strlen(t).saturating_sub(tail);
    // Al secondo giro le X non ci sono più: si rifanno le ultime sei lettere.
    let least = i.saturating_sub(6);
    while i > 0 && (*t.add(i - 1) == b'X' || i > least) {
        i -= 1;
        *t.add(i) = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"[stdlib::arc4random_uniform(62) as usize];
    }
}

/// `*`, `?`, `[a-z]`. `f`: 1 la barra rovesciata è una lettera, 2 `*` non passa `/`, 4 il punto iniziale va scritto, 16 maiuscole uguali.
pub fn glob(p: &[u8], s: &[u8], f: i32, start: bool) -> bool {
    let same = |a: u8, b: u8| a == b || f & 16 != 0 && a.eq_ignore_ascii_case(&b);
    let Some(&c) = p.first() else { return s.is_empty() || f & 8 != 0 && s[0] == b'/' };
    let hidden = f & 4 != 0 && start && s.first() == Some(&b'.');
    let slash = |c: u8| f & 2 != 0 && c == b'/';
    match c {
        b'*' => {
            if hidden { return false; }
            let rest = p.iter().position(|&c| c != b'*').map_or(&[][..], |i| &p[i..]);
            (0..=s.len()).take_while(|&k| k == 0 || !slash(s[k - 1])).any(|k| glob(rest, &s[k..], f, false))
        }
        b'?' => !hidden && !s.is_empty() && !slash(s[0]) && glob(&p[1..], &s[1..], f, false),
        b'[' if p[1..].iter().skip(2).any(|&c| c == b']') || p.get(2) == Some(&b']') => {
            if s.is_empty() || hidden || slash(s[0]) { return false; }
            let no = matches!(p[1], b'!' | b'^');
            let a = 1 + no as usize;
            let e = a + 1 + p[a + 1..].iter().position(|&c| c == b']').unwrap_or(0);
            let set = &p[a..e];
            let has = (0..set.len()).any(|k| same(set[k], s[0]) || k + 2 < set.len() && set[k + 1] == b'-' && (set[k]..=set[k + 2]).contains(&s[0]));
            has != no && glob(&p[e + 1..], &s[1..], f, false)
        }
        _ => {
            let p = if c == b'\\' && f & 1 == 0 && p.len() > 1 { &p[1..] } else { p };
            !s.is_empty() && same(p[0], s[0]) && glob(&p[1..], &s[1..], f, s[0] == b'/' && f & 2 != 0)
        }
    }
}
