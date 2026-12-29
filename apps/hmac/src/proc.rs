//! Processi e persone: `fork`, `exec`, `posix_spawn`, attese, limiti, `getpwuid`.
use crate::sys::{done, fail, mac_errno};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

pub static mut FORKS: Vec<[usize; 3]> = Vec::new();

/// Stato di un figlio: gli stessi bit, ma i segnali hanno i numeri del Mac.
fn status(s: i32) -> i32 {
    if s & 0xFF == 0x7F { s & 0xFF | sys::to_mac(s >> 8 & 0xFF) << 8 } else if s & 0x7F != 0 { s & !0x7F | sys::to_mac(s & 0x7F) } else { s }
}

/// La persona: nome, casa. Quello che dice l'ambiente.
#[repr(C)]
pub struct Person { name: *const u8, pass: *const u8, uid: u32, gid: u32, change: i64, class: *const u8, gecos: *const u8, home: *const u8, shell: *const u8, expire: i64 }
#[repr(C)]
pub struct Group { name: *const u8, pass: *const u8, gid: u32, who: *const *const u8 }
static NOBODY: [usize; 1] = [0];
unsafe fn person(p: *mut Person) {
    let get = |k: &core::ffi::CStr, or: &core::ffi::CStr| { let v = stdlib::getenv(k.as_ptr().cast()); if v.is_null() { or.as_ptr().cast() } else { v } };
    let e = c"".as_ptr().cast();
    let name = get(c"USER", c"user");
    *p = Person { name, pass: c"*".as_ptr().cast(), uid: getuid(), gid: raw!(104) as u32, change: 0, class: e, gecos: name, home: get(c"HOME", c"/"), shell: get(c"SHELL", c"/bin/sh"), expire: 0 };
}
static mut ME: core::mem::MaybeUninit<Person> = core::mem::MaybeUninit::zeroed();
static mut ASKED: bool = false;
static mut STAFF: Group = Group { name: c"staff".as_ptr().cast(), pass: c"*".as_ptr().cast(), gid: 0, who: (&raw const NOBODY).cast() };

/// Cosa fare nel figlio prima di `exec`.
#[derive(Clone)]
pub enum Do { Close(i32), Dup(i32, i32), Open(i32, Vec<u8>, i32, u32), Dir(Vec<u8>) }
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Spawn { flags: i16, group: i32, reset: u32, mask: u32 }

unsafe fn spawn(pid: *mut i32, p: *const u8, acts: *const *mut Vec<Do>, attr: *const *mut Spawn, argv: *const *const u8, env: *const *const u8, search: bool) -> i32 {
    let mut fds = [0i32; 2];
    raw!(293, fds.as_mut_ptr(), 0x80000);
    let id = fork();
    if id == 0 {
        let a = if attr.is_null() { Spawn { flags: 0, group: 0, reset: 0, mask: 0 } } else { (*attr).read() };
        if a.flags & 2 != 0 { raw!(109, 0, a.group); }
        if a.flags & 0x400 != 0 { raw!(112); }
        if a.flags & 4 != 0 { for s in 1..32 { if a.reset >> (s - 1) & 1 != 0 { sys::signal(s, 0); } } }
        if a.flags & 8 != 0 { sys::sigprocmask(3, &a.mask, null_mut()); }
        let mut bad = 0;
        let list = if acts.is_null() { Vec::new() } else { (**acts).clone() };
        if a.flags & 0x4000 != 0 {
            // Tutto chiuso, tranne quello che si nomina.
            for fd in 0..256 { if fd != fds[1] && raw!(72, fd, 1) >= 0 { raw!(72, fd, 2, 1); } }
        }
        for d in &list {
            let r = match d {
                Do::Close(f) => { raw!(3, *f); 0 }
                Do::Dup(a, b) if a == b => raw!(72, *a, 2, 0),
                Do::Dup(a, b) => raw!(33, *a, *b),
                Do::Open(to, p, f, m) => { let f = file::open(p.as_ptr(), *f, *m); if f < 0 { -1 } else if f != *to { let r = raw!(33, f, *to); raw!(3, f); r } else { 0 } }
                Do::Dir(p) => done(raw!(80, p.as_ptr())),
            };
            if r < 0 { bad = if r == -1 { thread::me().errno } else { mac_errno(-r as i32) }; break; }
        }
        if bad == 0 {
            if search { execvpe(p, argv, env); } else { execve(p, argv, env); }
            bad = thread::me().errno;
        }
        raw!(1, fds[1], &bad as *const i32, 4);
        sys::quit(127);
    }
    raw!(3, fds[1]);
    if id < 0 { raw!(3, fds[0]); return thread::me().errno; }
    let mut bad = 0i32;
    while raw!(0, fds[0], &mut bad as *mut i32, 4) == -4 {}
    raw!(3, fds[0]);
    if bad != 0 { raw!(61, id, 0, 0, 0); return bad; }
    if !pid.is_null() { *pid = id; }
    0
}

/// `exec` cercando in `PATH`.
unsafe fn execvpe(p: *const u8, argv: *const *const u8, env: *const *const u8) -> i32 {
    let n = bytes(p);
    if n.contains(&b'/') { return execve(p, argv, env); }
    let path = stdlib::getenv(c"PATH".as_ptr().cast());
    let path = if path.is_null() { b"/usr/bin:/bin" } else { bytes(path) };
    let mut e = 2;
    for d in path.split(|&c| c == b':') {
        let f = [if d.is_empty() { b"." } else { d }, b"/", n, b"\0"].concat();
        execve(f.as_ptr(), argv, env);
        if thread::me().errno != 2 && thread::me().errno != 20 { e = thread::me().errno; if e != 13 { break; } }
    }
    fail(e)
}

c! {
    fn fork() -> i32 {
        for f in (*&raw const FORKS).iter().rev() { if f[0] != 0 { core::mem::transmute::<usize, extern "C" fn()>(arm::to(f[0]))(); } }
        malloc::hold(true);
        let r = raw!(57);
        malloc::hold(false);
        if r == 0 { thread::me().tid = raw!(186) as i32; net::KIDS.store(-1, core::sync::atomic::Ordering::Relaxed); }
        for f in &*&raw const FORKS { let g = f[if r == 0 { 2 } else { 1 }]; if g != 0 { core::mem::transmute::<usize, extern "C" fn()>(arm::to(g))(); } }
        done(r) as i32
    }
    fn execve(p: *const u8, argv: *const *const u8, env: *const *const u8) -> i32 { call!(59, p, argv, env) as i32 }
    fn execv(p: *const u8, argv: *const *const u8) -> i32 { execve(p, argv, stdlib::environ as *const *const u8) }
    fn execvp(p: *const u8, argv: *const *const u8) -> i32 { execvpe(p, argv, stdlib::environ as *const *const u8) }
    fn exit(c: i32) -> ! {
        thread::finish();
        stdlib::ends();
        stdio::flush_all();
        sys::quit(c & 255)
    }
    fn _exit(c: i32) -> ! { sys::quit(c & 255) }
    fn getpid() -> i32 { raw!(39) as i32 }
    fn getppid() -> i32 { raw!(110) as i32 }
    fn getuid() -> u32 { raw!(102) as u32 }
    fn getgid() -> u32 { raw!(104) as u32 }
    fn getpgrp() -> i32 { raw!(111) as i32 }
    fn getpgid(p: i32) -> i32 { call!(121, p) as i32 }
    fn setpgid(p: i32, g: i32) -> i32 { call!(109, p, g) as i32 }
    fn getsid(p: i32) -> i32 { call!(124, p) as i32 }
    fn setsid() -> i32 { call!(112) as i32 }
    fn setuid(u: u32) -> i32 { if u == getuid() { 0 } else { fail(1) } }
    fn setgid(g: u32) -> i32 { if g == getgid() { 0 } else { fail(1) } }
    fn setreuid(_a: u32, _b: u32) -> i32 { 0 }
    fn setregid(_a: u32, _b: u32) -> i32 { 0 }
    fn setpgrp() -> i32 { setpgid(0, 0) }
    fn setgroups(_n: i32, _g: usize) -> i32 { fail(1) }
    fn getgroups(n: i32, g: *mut u32) -> i32 { if n > 0 { *g = getgid(); } 1 }
    fn initgroups(_n: usize, _g: i32) -> i32 { 0 }
    fn getgrouplist(_n: usize, b: i32, g: *mut i32, n: *mut i32) -> i32 { if *n < 1 { *n = 1; return -1; } (*g, *n) = (b, 1); 0 }
    fn issetugid() -> i32 { 0 }
    fn wait4(p: i32, s: *mut i32, o: i32, r: *mut u8) -> i32 {
        // Le opzioni 1 e 2 sono le stesse; 16 (`WCONTINUED`) è 8.
        let mut st = 0i32;
        let k = call!(61, p, &mut st as *mut i32, o & 3 | (o & 16) >> 1, r) as i32;
        if k > 0 && !s.is_null() { *s = status(st); }
        k
    }
    fn waitpid(p: i32, s: *mut i32, o: i32) -> i32 { wait4(p, s, o, null_mut()) }
    fn wait3(s: *mut i32, o: i32, r: *mut u8) -> i32 { wait4(-1, s, o, r) }
    /// Chi: 0 chiunque, 1 un processo, 2 un gruppo. La risposta è una `siginfo_t` del Mac.
    fn waitid(who: i32, id: i32, o: *mut [i32; 26], how: i32) -> i32 {
        // Finiti 4, fermati 8, ripartiti 16, non aspettare 1, non portarlo via 32.
        let (mut s, l) = ([0i32; 32], how & 1 | how & 4 | (how & 8) >> 2 | (how & 16) >> 1 | (how & 32) << 19);
        if call!(247, who, id, s.as_mut_ptr(), l, 0) < 0 { return -1; }
        // Segnale, errore, motivo, processo, utente, esito.
        if !o.is_null() { *o = [0; 26]; if s[4] != 0 { (&mut *o)[..6].copy_from_slice(&[20, 0, s[2], s[4], s[5], s[6]]); } }
        0
    }
    fn daemon(stay: i32, open: i32) -> i32 {
        match fork() { -1 => return -1, 0 => {} _ => sys::quit(0) }
        setsid();
        if stay == 0 { raw!(80, c"/".as_ptr()); }
        if open == 0 { let f = raw!(2, c"/dev/null".as_ptr(), 2, 0); for i in 0..3 { if f >= 0 { raw!(33, f, i); } } if f > 2 { raw!(3, f); } }
        0
    }
    fn sched_get_priority_max(_k: i32) -> i32 { 47 }
    fn sched_get_priority_min(_k: i32) -> i32 { 15 }
    fn wait(s: *mut i32) -> i32 { wait4(-1, s, 0, null_mut()) }
    fn system(c: *const u8) -> i32 {
        if c.is_null() { return 1; }
        let pid = fork();
        if pid == 0 {
            let a = [c"sh".as_ptr().cast(), c"-c".as_ptr().cast(), c, null()];
            execv(c"/bin/sh".as_ptr().cast(), a.as_ptr());
            sys::quit(127);
        }
        let mut s = 0;
        while wait4(pid, &mut s, 0, null_mut()) < 0 { if thread::me().errno != 4 { return -1; } }
        s
    }

    fn posix_spawn(pid: *mut i32, p: *const u8, a: *const *mut Vec<Do>, t: *const *mut Spawn, argv: *const *const u8, env: *const *const u8) -> i32 { spawn(pid, p, a, t, argv, if env.is_null() { stdlib::environ as _ } else { env }, false) }
    fn posix_spawnp(pid: *mut i32, p: *const u8, a: *const *mut Vec<Do>, t: *const *mut Spawn, argv: *const *const u8, env: *const *const u8) -> i32 { spawn(pid, p, a, t, argv, if env.is_null() { stdlib::environ as _ } else { env }, true) }
    fn posix_spawn_file_actions_init(a: *mut *mut Vec<Do>) -> i32 { *a = alloc::boxed::Box::into_raw(alloc::boxed::Box::default()); 0 }
    fn posix_spawn_file_actions_destroy(a: *mut *mut Vec<Do>) -> i32 { drop(alloc::boxed::Box::from_raw(*a)); 0 }
    fn posix_spawn_file_actions_addclose(a: *mut *mut Vec<Do>, f: i32) -> i32 { (**a).push(Do::Close(f)); 0 }
    fn posix_spawn_file_actions_adddup2(a: *mut *mut Vec<Do>, f: i32, t: i32) -> i32 { (**a).push(Do::Dup(f, t)); 0 }
    fn posix_spawn_file_actions_addinherit_np(a: *mut *mut Vec<Do>, f: i32) -> i32 { (**a).push(Do::Dup(f, f)); 0 }
    fn posix_spawn_file_actions_addopen(a: *mut *mut Vec<Do>, t: i32, p: *const u8, f: i32, m: u32) -> i32 { (**a).push(Do::Open(t, [bytes(p), b"\0"].concat(), f, m)); 0 }
    fn posix_spawn_file_actions_addchdir_np(a: *mut *mut Vec<Do>, p: *const u8) -> i32 { (**a).push(Do::Dir([bytes(p), b"\0"].concat())); 0 }
    fn posix_spawnattr_init(a: *mut *mut Spawn) -> i32 { *a = give(&[Spawn { flags: 0, group: 0, reset: 0, mask: 0 }]); 0 }
    fn posix_spawnattr_destroy(a: *mut *mut Spawn) -> i32 { malloc::free((*a).cast()); 0 }
    fn posix_spawnattr_setflags(a: *mut *mut Spawn, f: i16) -> i32 { (**a).flags = f; 0 }
    fn posix_spawnattr_getflags(a: *const *mut Spawn, f: *mut i16) -> i32 { *f = (**a).flags; 0 }
    fn posix_spawnattr_setpgroup(a: *mut *mut Spawn, g: i32) -> i32 { (**a).group = g; 0 }
    fn posix_spawnattr_setsigdefault(a: *mut *mut Spawn, m: *const u32) -> i32 { (**a).reset = *m; 0 }
    fn posix_spawnattr_setsigmask(a: *mut *mut Spawn, m: *const u32) -> i32 { (**a).mask = *m; 0 }

    fn getpwuid(u: u32) -> *mut Person { if u != getuid() { return null_mut(); } let p = (&raw mut ME).cast(); person(p); p }
    fn getpwnam(n: *const u8) -> *mut Person { let p = getpwuid(getuid()); if string::strcmp((*p).name, n) == 0 { p } else { null_mut() } }
    fn getpwent() -> *mut Person { if core::mem::replace(&mut ASKED, true) { null_mut() } else { getpwuid(getuid()) } }
    fn setpwent() { ASKED = false; }
    fn endpwent() { ASKED = false; }
    fn getpwuid_r(u: u32, p: *mut Person, _b: *mut u8, _n: usize, o: *mut *mut Person) -> i32 { *o = if u == getuid() { person(p); p } else { null_mut() }; 0 }
    fn getpwnam_r(n: *const u8, p: *mut Person, _b: *mut u8, _n: usize, o: *mut *mut Person) -> i32 { person(p); *o = if string::strcmp((*p).name, n) == 0 { p } else { null_mut() }; 0 }
    fn getgrgid(g: u32) -> *mut Group { if g != getgid() { return null_mut(); } STAFF.gid = g; &raw mut STAFF }
    fn getgrnam(n: *const u8) -> *mut Group { if bytes(n) == b"staff" { getgrgid(getgid()) } else { null_mut() } }
    fn getgrgid_r(g: u32, p: *mut Group, _b: usize, _n: usize, o: *mut *mut Group) -> i32 { let s = getgrgid(g); *o = if s.is_null() { s } else { core::ptr::copy(s, p, 1); p }; 0 }
    fn getgrnam_r(n: *const u8, p: *mut Group, b: usize, k: usize, o: *mut *mut Group) -> i32 { if bytes(n) == b"staff" { getgrgid_r(getgid(), p, b, k, o) } else { *o = null_mut(); 0 } }
    fn getgrent() -> *mut Group { if core::mem::replace(&mut ASKED, true) { null_mut() } else { getgrgid(getgid()) } }
    fn setgrent() { ASKED = false; }
    fn endgrent() { ASKED = false; }
    fn getlogin() -> *const u8 { (*getpwuid(getuid())).name }
    fn getlogin_r(b: *mut u8, n: usize) -> i32 { put(b, n, bytes(getlogin())); 0 }

    // I limiti hanno gli stessi campi e altri numeri: 5 memoria, 7 processi, 8 file aperti.
    fn getrlimit(k: i32, o: *mut [u64; 2]) -> i32 {
        if call!(97, limit(k), o) < 0 { return -1; }
        for v in &mut *o { if *v > i64::MAX as u64 { *v = i64::MAX as u64; } }
        0
    }
    fn setrlimit(k: i32, o: *const [u64; 2]) -> i32 { let l = (*o).map(|v| if v == i64::MAX as u64 { u64::MAX } else { v }); call!(160, limit(k), l.as_ptr()) as i32 }
    fn getrusage(w: i32, o: *mut [i64; 18]) -> i32 { let r = call!(98, w, o) as i32; if r == 0 { (*o)[4] *= 1024; } r }
    fn getpriority(w: i32, p: u32) -> i32 { let r = raw!(140, w, p); if r < 0 { done(r) as i32 } else { 20 - r as i32 } }
    fn setpriority(w: i32, p: u32, v: i32) -> i32 { call!(141, w, p, v) as i32 }
    fn nice(_n: i32) -> i32 { 0 }
    fn getdtablesize() -> i32 { let mut l = [0; 2]; getrlimit(8, &mut l); l[0].min(10240) as i32 }
    fn ptrace(_r: i32, _p: i32, _a: usize, _d: i32) -> i32 { fail(1) }
}
also! { "vfork" fork; "geteuid" getuid; "getegid" getgid; "seteuid" setuid; "setegid" setgid; "_Exit" _exit; }
fn limit(k: i32) -> i32 {
    match k & 15 { 5 => 9, 6 => 8, 7 => 6, 8 => 7, k => k }
}

/// `execl` e le altre con gli argomenti in fila: si mettono in un elenco.
unsafe fn listed(first: *const u8, va: *mut fmt::List) -> Vec<*const u8> {
    let mut v = alloc::vec![first];
    while !v[v.len() - 1].is_null() { v.push(fmt::next(va) as *const u8); }
    v
}
unsafe extern "C" fn vexecl(p: *const u8, a: *const u8, va: *mut fmt::List) -> i32 { execv(p, listed(a, va).as_ptr()) }
unsafe extern "C" fn vexeclp(p: *const u8, a: *const u8, va: *mut fmt::List) -> i32 { execvp(p, listed(a, va).as_ptr()) }
unsafe extern "C" fn vexecle(p: *const u8, a: *const u8, va: *mut fmt::List) -> i32 { let v = listed(a, va); execve(p, v.as_ptr(), fmt::next(va) as _) }
unsafe extern "C" fn vwarnx(f: *const u8, va: *mut fmt::List) { let mut o: Vec<u8> = [bytes(dyld::getprogname()), b": "].concat(); fmt::format(&mut o, bytes(f), va); o.push(b'\n'); stdio::emit(stdio::__stderrp, &o); }
unsafe extern "C" fn vwarn(f: *const u8, va: *mut fmt::List) { let e = string::message(thread::me().errno); let mut o: Vec<u8> = [bytes(dyld::getprogname()), b": "].concat(); fmt::format(&mut o, bytes(f), va); o.extend([b": ", e.as_bytes(), b"\n"].concat()); stdio::emit(stdio::__stderrp, &o); }
unsafe extern "C" fn verrx(c: i32, f: *const u8, va: *mut fmt::List) -> ! { vwarnx(f, va); exit(c) }
unsafe extern "C" fn verr(c: i32, f: *const u8, va: *mut fmt::List) -> ! { vwarn(f, va); exit(c) }
variadic! { execl 2 vexecl; execlp 2 vexeclp; execle 2 vexecle; warnx 1 vwarnx; warn 1 vwarn; errx 2 verrx; err 2 verr; }

/// Testo di una variabile dell'ambiente, se c'è.
pub unsafe fn var(k: &core::ffi::CStr) -> Option<String> {
    let v = stdlib::getenv(k.as_ptr().cast());
    (!v.is_null()).then(|| text(v))
}
