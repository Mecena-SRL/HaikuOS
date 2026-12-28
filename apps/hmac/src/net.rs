//! Rete e attese: socket, nomi (DNS), `select`, `poll`, `kqueue`.
use crate::sys::{done, fail};
use crate::thread::Lock;
use crate::*;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};
use unwind::rd;

// Un indirizzo del Mac comincia con la sua lunghezza e la famiglia, un byte l'una; IPv6 è la 30, su Linux la 10.
unsafe fn addr_in(a: *const u8, n: u32) -> [u8; 128] {
    let mut b = [0u8; 128];
    core::ptr::copy_nonoverlapping(a, b.as_mut_ptr(), (n as usize).min(126));
    (b[0], b[1]) = (if b[1] == 30 { 10 } else { b[1] }, 0);
    b
}
/// Lo rimette com'era, nel posto che il programma ha dato.
unsafe fn addr_out(b: &[u8; 128], n: u32, a: *mut u8, room: *mut u32) {
    if a.is_null() || room.is_null() { return; }
    let k = n.min(*room);
    core::ptr::copy_nonoverlapping(b.as_ptr(), a, k as usize);
    if k >= 2 { (*a, *a.add(1)) = (n as u8, if b[0] == 10 { 30 } else { b[0] }); }
    *room = n;
}
fn family(f: i32) -> i32 {
    if f == 30 { 10 } else { f }
}
/// Opzioni: (livello, nome) del Mac → di Linux. Livello -1: si accetta e non si fa niente.
fn option(l: i32, o: i32) -> Option<(i32, i32)> {
    Some(match (l, o) {
        (0xFFFF, 4) => (1, 2), (0xFFFF, 8) => (1, 9), (0xFFFF, 0x20) => (1, 6), (0xFFFF, 0x100) => (1, 10), (0xFFFF, 0x1004) => (1, 18), (0xFFFF, 0x80 | 0x1080) => (1, 13), (0xFFFF, 0x200) => (1, 15), (0xFFFF, 0x1001) => (1, 7), (0xFFFF, 0x1002) => (1, 8), (0xFFFF, 0x1005) => (1, 21), (0xFFFF, 0x1006) => (1, 20),
        (0xFFFF, 0x1007) => (1, 4), (0xFFFF, 0x1008) => (1, 3), (0xFFFF, 0x1022 | 0x400) => (-1, 0),
        (6, 1 | 2) => (6, o), (6, 0x10) => (6, 4), (6, 0x101) => (6, 5), (6, 0x102) => (6, 6), (6, _) => (-1, 0),
        (41, 27) => (41, 26), (41, 4) => (41, 16), (41, 36) => (41, 67), (0, 3) => (0, 1), (0, 4) => (0, 2), (0, _) => (-1, 0),
        _ => return None,
    })
}
fn flags(f: i32) -> i32 {
    f & 7 | (f & 0x40) << 2 | (f & 0x80) >> 1 | (f & 0x8_0000) >> 5
}
/// `msghdr`: gli stessi campi, alcuni più stretti. `c`: i dati di contorno, già come li vuole Linux.
unsafe fn message(m: *const u64, a: *mut u8, c: *mut u64, room: usize) -> [u64; 7] {
    [if *m == 0 { 0 } else { a as u64 }, *m.add(1) & 0xFFFF_FFFF, *m.add(2), *m.add(3) & 0xFFFF_FFFF, if room == 0 { 0 } else { c as u64 }, room as u64, 0]
}
/// Descrittori passati a un altro programma (`SCM_RIGHTS`), i soli dati di contorno che portiamo: la testata è di 12 byte sul
/// Mac, di 16 su Linux. Quanti byte ne escono.
unsafe fn rights(m: *const u64, out: &mut [u64; 34]) -> usize {
    let (mut c, mut n) = (*m.add(4) as usize, 0);
    let end = c + if c == 0 { 0 } else { *m.add(5) as u32 as usize };
    while c + 12 <= end {
        let len = rd::<u32>(c) as usize;
        if len < 12 || c + len > end { break; }
        if rd::<[i32; 2]>(c + 4) == [0xFFFF, 1] { for k in (12..len).step_by(4).take(64 - n.min(64)) { *(out.as_mut_ptr() as *mut i32).add(4 + n) = rd(c + k); n += 1; } }
        c += len + 3 & !3;
    }
    (out[0], out[1]) = (16 + 4 * n as u64, 1 | 1 << 32);
    if n == 0 { 0 } else { 16 + 4 * n }
}
unsafe fn take(m: *mut u64, from: &[u64; 34], len: usize) {
    let (c, room) = (*m.add(4) as *mut u32, *m.add(5) as u32 as usize);
    let n = if len < 20 || from[1] != 1 | 1 << 32 || room < 16 { 0 } else { ((from[0] as usize - 16) / 4).min((room - 12) / 4) };
    if n > 0 { (*c, *c.add(1), *c.add(2)) = (12 + 4 * n as u32, 0xFFFF, 1); core::ptr::copy_nonoverlapping(from.as_ptr().add(2) as *const u32, c.add(3), n); }
    *(m.add(5) as *mut u32) = if n == 0 { 0 } else { 12 + 4 * n as u32 };
}

/// Una cosa che un `kqueue` tiene d'occhio. `aux`: il descrittore nostro che la rappresenta (evento, sveglia).
#[derive(Clone, Copy)]
struct Watch { q: i32, id: usize, kind: i16, flags: u16, data: usize, aux: i32 }
static mut WATCH: Vec<Watch> = Vec::new();
static LOCK: Lock = Lock::new();
/// `EVFILT_PROC`: avvisa quando finisce un figlio. Il segnale SIGCHLD scrive qui (un evento solo per tutto il programma), e chi
/// aspetta guarda da sé quale è finito. -1: nessuno l'ha mai chiesto.
pub static KIDS: AtomicI32 = AtomicI32::new(-1);
/// Al posto di un descrittore nostro, per chi aspetta un figlio.
const KID: i32 = i32::MAX;
pub unsafe fn kid_died() {
    let one = 1u64;
    if KIDS.load(Relaxed) >= 0 { raw!(1, KIDS.load(Relaxed), &one as *const u64, 8); }
}
/// Il figlio è finito? L'esito come lo dà `wait`, senza portarlo via; errore se non è nostro.
unsafe fn over(pid: usize) -> Result<Option<i32>, isize> {
    let mut s = [0i32; 32];
    let r = raw!(247, 1, pid, s.as_mut_ptr(), 0x100_0005, 0);
    if r < 0 { return Err(r); }
    Ok((s[4] != 0).then(|| if s[2] == 1 { s[6] << 8 } else { s[6] }))
}
unsafe fn watch_kids(q: i32, pid: usize) -> isize {
    if over(pid).is_err() { return -3; }
    if KIDS.load(Relaxed) < 0 { KIDS.store(raw!(290, 0, 0x80800) as i32, Relaxed); sys::again(20); }
    let ev = [1 | 1 << 31, KID as u32, 0];
    match raw!(233, q, 1, KIDS.load(Relaxed), ev.as_ptr()) { -17 | 0 => KID as isize, e => e }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Event { id: usize, kind: i16, flags: u16, more: u32, n: i64, data: usize }

/// Dice a `epoll` cosa vogliamo adesso da `fd`.
unsafe fn renew(q: i32, fd: i32, was: bool) -> isize {
    if fd == KID { return 0; }
    let of = (*&raw const WATCH).iter().filter(|w| w.q == q && (w.aux == fd || w.aux < 0 && w.id == fd as usize) && w.flags & 8 == 0);
    let mut e = 0u32;
    for w in of { e |= if w.kind == -2 { 4 } else { 0x2001 } | if w.flags & 0x20 != 0 { 1 << 31 } else { 0 }; }
    let ev = [e, fd as u32, 0];
    let op = if e == 0 { 2 } else if was { 3 } else { 1 };
    let r = raw!(233, q, op, fd, ev.as_ptr());
    if r == -2 && op == 3 { raw!(233, q, 1, fd, ev.as_ptr()) } else if op == 2 { 0 } else { r }
}
unsafe fn change(q: i32, e: &Event) -> isize {
    let l = &mut *&raw mut WATCH;
    let at = l.iter().position(|w| w.q == q && w.id == e.id && w.kind == e.kind);
    if e.flags & 2 != 0 {
        let Some(i) = at else { return -2 };
        let w = l.swap_remove(i);
        if w.aux >= 0 { raw!(3, w.aux); return 0; }
        return renew(q, e.id as i32, true);
    }
    let i = match at {
        Some(i) => i,
        None if e.flags & 1 == 0 => return -2,
        None => {
            let aux = match e.kind { -1 | -2 => -1, -10 => raw!(290, 0, 0x80800) as i32, -7 => raw!(283, 1, 0x80800) as i32, -5 => match watch_kids(q, e.id) { r if r < 0 => return r, r => r as i32 }, _ => return -95 };
            let fd = if aux < 0 { e.id as i32 } else { aux };
            let was = aux < 0 && l.iter().any(|w| w.q == q && w.aux < 0 && w.id == e.id);
            l.push(Watch { q, id: e.id, kind: e.kind, flags: e.flags | if e.kind == -10 { 0x20 } else { 0 }, data: e.data, aux });
            let r = renew(q, fd, was);
            if r < 0 { l.pop(); return r; }
            l.len() - 1
        }
    };
    let w = &mut l[i];
    if e.flags & 1 != 0 { (w.data, w.flags) = (e.data, e.flags & !8 | if w.kind == -10 { 0x20 } else { 0 }); }
    if e.flags & 4 != 0 { w.flags &= !8; }
    if e.flags & 8 != 0 { w.flags |= 8; }
    let w = *w;
    if w.kind == -10 && e.more & 0x100_0000 != 0 { let one = 1u64; raw!(1, w.aux, &one as *const u64, 8); }
    if w.kind == -7 {
        // Millisecondi, se non si dice secondi (1), microsecondi (2) o nanosecondi (4).
        let ns = e.n.max(1) * match e.more & 7 { 1 => 1_000_000_000, 2 => 1000, 4 => 1, _ => 1_000_000 };
        let t = [ns / 1_000_000_000, ns % 1_000_000_000];
        let k = if w.flags & 0x10 != 0 { [[0, 0], t] } else { [t, t] };
        raw!(286, w.aux, 0, k.as_ptr(), 0);
    }
    renew(q, if w.aux < 0 { w.id as i32 } else { w.aux }, true)
}
/// Un descrittore si chiude: con lui le sue attese, e se è un `kqueue` le cose che teneva.
pub unsafe fn forget(fd: i32) {
    if fd >= 0 && fd == KIDS.load(Relaxed) { KIDS.store(-1, Relaxed); }
    if (*&raw const WATCH).is_empty() { return; }
    LOCK.take();
    (*&raw mut WATCH).retain(|w| { let gone = w.q == fd || w.aux < 0 && w.id == fd as usize; if gone && w.aux >= 0 { raw!(3, w.aux); } !gone });
    LOCK.leave();
}

unsafe fn now() -> i64 { let mut t = [0i64; 2]; raw!(228, 1, t.as_mut_ptr()); t[0] * 1000 + t[1] / 1_000_000 }

/// `addrinfo`, nell'ordine del Mac.
#[repr(C)]
pub struct Info { flags: i32, family: i32, kind: i32, proto: i32, len: u32, name: *mut u8, addr: *mut u8, next: *mut Info }
#[repr(C)]
pub struct Host { name: *const u8, alias: *const usize, kind: i32, len: i32, list: *const *const u8 }

/// Un nome chiesto al DNS (`/etc/resolv.conf`), o trovato in `/etc/hosts`. `v6`: indirizzi a 16 byte.
unsafe fn lookup(name: &str, v6: bool) -> Vec<Vec<u8>> {
    let read = |p: &str| { let fd = raw!(2, p.as_ptr(), 0x80000, 0); let mut b = alloc::vec![0u8; 16384]; let n = if fd < 0 { 0 } else { raw!(0, fd, b.as_mut_ptr(), b.len()) }; if fd >= 0 { raw!(3, fd); } b.truncate(n.max(0) as usize); alloc::string::String::from_utf8_lossy(&b).into_owned() };
    for l in read("/etc/hosts\0").lines() {
        let mut w = l.split('#').next().unwrap_or("").split_whitespace();
        if let Some(a) = w.next().and_then(|a| ip(a)).filter(|a| (a.len() == 16) == v6) { if w.any(|n| n.eq_ignore_ascii_case(name)) { return alloc::vec![a]; } }
    }
    if name.eq_ignore_ascii_case("localhost") { return alloc::vec![if v6 { let mut a = alloc::vec![0; 16]; a[15] = 1; a } else { alloc::vec![127, 0, 0, 1] }]; }
    let conf = read("/etc/resolv.conf\0");
    let mut q = alloc::vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    stdlib::random(q.as_mut_ptr(), 2);
    for l in name.trim_end_matches('.').split('.') {
        if l.is_empty() || l.len() > 63 { return Vec::new(); }
        q.push(l.len() as u8);
        q.extend_from_slice(l.as_bytes());
    }
    q.extend([0, 0, if v6 { 28 } else { 1 }, 0, 1]);
    for s in conf.lines().filter_map(|l| ip(l.strip_prefix("nameserver")?.trim())).filter(|a| a.len() == 4).take(3) {
        for _ in 0..2 {
            let fd = raw!(41, 2, 0x80002, 0);
            if fd < 0 { return Vec::new(); }
            let to = [2, 0, 0, 53, s[0], s[1], s[2], s[3], 0, 0, 0, 0, 0, 0, 0, 0u8];
            raw!(42, fd, to.as_ptr(), 16);
            raw!(1, fd, q.as_ptr(), q.len());
            let (p, mut b) = ([fd as i32, 1], [0u8; 4096]);
            let n = if raw!(7, p.as_ptr(), 1, 3000) > 0 { raw!(0, fd, b.as_mut_ptr(), 4096) } else { 0 };
            raw!(3, fd);
            if n < 12 || b[..2] != q[..2] { continue; }
            return replies(&b[..n as usize], if v6 { 28 } else { 1 }).unwrap_or_default();
        }
    }
    Vec::new()
}
fn replies(b: &[u8], kind: u8) -> Option<Vec<Vec<u8>>> {
    let skip = |mut i: usize| loop { match *b.get(i)? { 0 => return Some(i + 1), n if n >= 0xC0 => return Some(i + 2), n => i += n as usize + 1 } };
    let mut i = skip(12)? + 4;
    let mut v = Vec::new();
    for _ in 0..(*b.get(6)? as usize) << 8 | *b.get(7)? as usize {
        i = skip(i)?;
        let n = (*b.get(i + 8)? as usize) << 8 | *b.get(i + 9)? as usize;
        if b[i..i + 2] == [0, kind] { v.push(b.get(i + 10..i + 10 + n)?.to_vec()); }
        i += 10 + n;
    }
    Some(v)
}
/// Un indirizzo scritto in numeri.
fn ip(t: &str) -> Option<Vec<u8>> {
    match t.split('%').next()?.parse::<core::net::IpAddr>().ok()? { core::net::IpAddr::V4(a) => Some(a.octets().to_vec()), core::net::IpAddr::V6(a) => Some(a.octets().to_vec()) }
}
fn show(a: &[u8]) -> alloc::string::String {
    match a.len() { 4 => alloc::format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]), _ => { let mut b = [0u8; 16]; b.copy_from_slice(&a[..16]); alloc::format!("{}", core::net::Ipv6Addr::from(b)) } }
}
const SERVICES: [(&str, u16); 8] = [("http", 80), ("https", 443), ("ssh", 22), ("ftp", 21), ("smtp", 25), ("domain", 53), ("pop3", 110), ("imap", 143)];

/// Una riga di `getifaddrs`, coi suoi due indirizzi in coda.
#[repr(C)]
struct If { next: *mut If, name: *const u8, flags: u32, addr: *const [u8; 16], mask: *const [u8; 16], dst: usize, data: usize, at: [[u8; 16]; 2] }

c! {
    fn socket(f: i32, t: i32, p: i32) -> i32 { call!(41, family(f), t, p) as i32 }
    fn socketpair(f: i32, t: i32, p: i32, o: *mut i32) -> i32 { call!(53, family(f), t, p, o) as i32 }
    fn connect(s: i32, a: *const u8, n: u32) -> i32 { let b = addr_in(a, n); call!(42, s, b.as_ptr(), n) as i32 }
    fn bind(s: i32, a: *const u8, n: u32) -> i32 { let b = addr_in(a, n); call!(49, s, b.as_ptr(), n) as i32 }
    fn listen(s: i32, n: i32) -> i32 { call!(50, s, n) as i32 }
    fn accept(s: i32, a: *mut u8, n: *mut u32) -> i32 { let (mut b, mut k) = ([0; 128], 128u32); let r = thread::point(|| call!(43, s, b.as_mut_ptr(), &mut k as *mut u32) as i32); if r <= 0 { thread::pthread_testcancel(); } if r >= 0 { addr_out(&b, k, a, n); } r }
    fn getsockname(s: i32, a: *mut u8, n: *mut u32) -> i32 { let (mut b, mut k) = ([0; 128], 128u32); let r = call!(51, s, b.as_mut_ptr(), &mut k as *mut u32) as i32; if r >= 0 { addr_out(&b, k, a, n); } r }
    fn getpeername(s: i32, a: *mut u8, n: *mut u32) -> i32 { let (mut b, mut k) = ([0; 128], 128u32); let r = call!(52, s, b.as_mut_ptr(), &mut k as *mut u32) as i32; if r >= 0 { addr_out(&b, k, a, n); } r }
    fn shutdown(s: i32, h: i32) -> i32 { call!(48, s, h) as i32 }
    fn sendto(s: i32, b: *const u8, n: usize, f: i32, a: *const u8, k: u32) -> isize { let t = if a.is_null() { [0; 128] } else { addr_in(a, k) }; call!(44, s, b, n, flags(f), if a.is_null() { null() } else { t.as_ptr() }, k) }
    fn send(s: i32, b: *const u8, n: usize, f: i32) -> isize { sendto(s, b, n, f, null(), 0) }
    fn recvfrom(s: i32, b: *mut u8, n: usize, f: i32, a: *mut u8, k: *mut u32) -> isize { let (mut t, mut m) = ([0; 128], 128u32); let r = thread::point(|| call!(45, s, b, n, flags(f), t.as_mut_ptr(), &mut m as *mut u32)); if r <= 0 { thread::pthread_testcancel(); } if r >= 0 { addr_out(&t, m, a, k); } r }
    fn recv(s: i32, b: *mut u8, n: usize, f: i32) -> isize { recvfrom(s, b, n, f, null_mut(), null_mut()) }
    fn sendmsg(s: i32, m: *const u64, f: i32) -> isize {
        let (mut a, mut c) = (if *m == 0 { [0; 128] } else { addr_in(*m as *const u8, *m.add(1) as u32) }, [0; 34]);
        let n = rights(m, &mut c);
        let k = message(m, a.as_mut_ptr(), c.as_mut_ptr(), n);
        call!(46, s, k.as_ptr(), flags(f))
    }
    fn recvmsg(s: i32, m: *mut u64, f: i32) -> isize {
        let (mut a, mut c) = ([0; 128], [0; 34]);
        let mut k = message(m, a.as_mut_ptr(), c.as_mut_ptr(), if *m.add(4) == 0 { 0 } else { 272 });
        k[1] = k[1].min(128);
        let r = call!(47, s, k.as_mut_ptr(), flags(f));
        if r >= 0 { if *m != 0 { addr_out(&a, k[1] as u32, *m as *mut u8, m.add(1).cast()); } take(m, &c, k[5] as usize); let f = k[6] as u32; *(m as *mut u32).add(11) = f & 1 | (f & 0x20) >> 1 | (f & 8) << 2 | (f & 0x80) >> 4; }
        r
    }
    // Molti messaggi in una volta: gli stessi campi e in fondo quanti byte sono arrivati.
    fn sendmsg_x(s: i32, m: *const u64, n: u32, f: i32) -> isize { for i in 0..n as usize { if sendmsg(s, m.add(i * 7), f) < 0 { return if i == 0 { -1 } else { i as isize }; } } n as isize }
    fn recvmsg_x(s: i32, m: *mut u64, n: u32, f: i32) -> isize {
        for i in 0..n as usize { let r = recvmsg(s, m.add(i * 7), if i == 0 { f } else { f | 0x80 }); if r < 0 { return if i == 0 { -1 } else { i as isize }; } *m.add(i * 7 + 6) = r as u64; }
        n as isize
    }
    /// `ends`: scheda, da dove, verso dove (indirizzo e lunghezza).
    fn connectx(s: i32, ends: *const usize, _a: u32, _f: u32, v: usize, n: u32, len: *mut isize, _id: usize) -> i32 {
        if *ends.add(1) != 0 && bind(s, *ends.add(1) as *const u8, *ends.add(2) as u32) < 0 { return -1; }
        let r = connect(s, *ends.add(3) as *const u8, *ends.add(4) as u32);
        if r == 0 && v != 0 { let k = call!(20, s, v, n); if !len.is_null() { *len = k.max(0); } }
        r
    }
    fn setsockopt(s: i32, l: i32, o: i32, v: *const u8, n: u32) -> i32 {
        let Some((l, o)) = option(l, o) else { return fail(42) };
        if l < 0 { return 0; }
        // Un tempo ha i microsecondi a 32 bit.
        if l == 1 && matches!(o, 20 | 21) { let t = [*(v as *const i64), *(v as *const i32).add(2) as i64]; return call!(54, s, l, o, t.as_ptr(), 16) as i32; }
        call!(54, s, l, o, v, n) as i32
    }
    fn getsockopt(s: i32, l: i32, o: i32, v: *mut u8, n: *mut u32) -> i32 {
        let Some((l, o)) = option(l, o) else { return fail(42) };
        if l < 0 { if *n >= 4 { *(v as *mut i32) = 0; } return 0; }
        let r = call!(55, s, l, o, v, n) as i32;
        if r == 0 && (l, o) == (1, 4) { let e = v as *mut i32; if *e != 0 { *e = sys::mac_errno(*e); } }
        r
    }
    fn sendfile(from: i32, to: i32, off: i64, n: *mut i64, _h: usize, _f: i32) -> i32 { let mut o = off; let r = call!(40, to, from, &mut o as *mut i64, if *n == 0 { 0x7FFF_F000 } else { *n }); *n = r.max(0) as i64; if r < 0 { -1 } else { 0 } }

    fn poll(p: *mut u8, n: u32, ms: i32) -> i32 { let r = thread::point(|| call!(7, p, n, ms) as i32); thread::pthread_testcancel(); r }
    fn select(n: i32, r: usize, w: usize, e: usize, t: *const i64) -> i32 { let k = if t.is_null() { [0; 2] } else { [*t, *(t.add(1) as *const i32) as i64] }; let r = thread::point(|| call!(23, n, r, w, e, if t.is_null() { null() } else { k.as_ptr() }) as i32); thread::pthread_testcancel(); r }
    fn pselect(n: i32, r: usize, w: usize, e: usize, t: usize, m: *const u32) -> i32 { let s = if m.is_null() { 0 } else { sys::mask_linux(*m) }; let k = [if m.is_null() { 0 } else { &s as *const u64 as usize }, 8]; let mut t2 = if t == 0 { [0; 2] } else { *(t as *const [i64; 2]) }; call!(270, n, r, w, e, if t == 0 { null_mut() } else { t2.as_mut_ptr() }, k.as_ptr()) as i32 }
    fn __darwin_check_fd_set_overflow(n: i32, _s: usize, _u: i32) -> i32 { ((n as u32) < 1024) as i32 }

    fn kqueue() -> i32 { call!(291, 0x80000) as i32 }
    fn kevent(q: i32, new: *const Event, n: i32, out: *mut Event, max: i32, t: *const [i64; 2]) -> i32 {
        let mut k = 0;
        LOCK.take();
        for i in 0..n as usize {
            let e = *new.add(i);
            let r = change(q, &e);
            // Gli errori tornano come eventi, se c'è posto; `EV_RECEIPT` li vuole comunque.
            if r < 0 || e.flags & 0x40 != 0 {
                if k < max as usize { *out.add(k) = Event { flags: 0x4000, n: if r < 0 { sys::mac_errno(-r as i32) as i64 } else { 0 }, ..e }; k += 1; } else if r < 0 { LOCK.leave(); return done(r) as i32; }
            }
        }
        LOCK.leave();
        if k > 0 || max == 0 { return k as i32; }
        let ms = if t.is_null() { -1 } else { ((*t)[0].min(1 << 20) * 1000 + ((*t)[1] + 999_999) / 1_000_000) as i32 };
        let mut ev = [[0u32; 3]; 64];
        let until = now() + ms as i64;
        loop {
        LOCK.take();
        (*&raw mut WATCH).retain(|w| {
            if w.q != q || w.kind != -5 || w.flags & 8 != 0 || k >= max as usize { return true; }
            let n = match over(w.id) { Ok(None) => return true, Ok(Some(n)) => n, Err(_) => 0 };
            *out.add(k) = Event { id: w.id, kind: -5, flags: w.flags & 0x30 | 0x8000, more: 1 << 31, n: n as i64, data: w.data };
            k += 1;
            false
        });
        LOCK.leave();
        if k == max as usize { return k as i32; }
        let left = if k > 0 { 0 } else if ms < 0 { -1 } else { (until - now()).max(0) as i32 };
        thread::me().called = false;
        let got = call!(232, q, ev.as_mut_ptr(), (max - k as i32).min(64), left);
        // Il segnale era solo nostro: si continua ad aspettare.
        if got == -1 && thread::me().errno == 4 && !thread::me().called { continue; }
        if got < 0 { return if k > 0 { k as i32 } else { -1 }; }
        LOCK.take();
        for e in &ev[..got as usize] {
            let (bits, fd) = (e[0], e[1] as i32);
            let l = &mut *&raw mut WATCH;
            let mut i = 0;
            while i < l.len() && k < max as usize {
                let w = l[i];
                i += 1;
                // Un figlio finito lo dice il giro qui sopra: qui si sa solo che ce n'è uno.
                if w.kind == -5 || w.q != q || w.flags & 8 != 0 || !(w.aux == fd || w.aux < 0 && w.id == fd as usize) || bits & if w.kind == -2 { 0x1C } else { 0x2019 } == 0 { continue; }
                let mut n = 0i64;
                match w.kind { -1 => { raw!(16, fd, 0x541B, &mut n as *mut i64); } -2 => n = 65536, -7 => { raw!(0, w.aux, &mut n as *mut i64, 8); } _ => { let mut v = 0u64; raw!(0, w.aux, &mut v as *mut u64, 8); } }
                let end = if w.aux < 0 && bits & if w.kind == -1 { 0x2018 } else { 0x18 } != 0 { 0x8000 } else { 0 };
                *out.add(k) = Event { id: w.id, kind: w.kind, flags: w.flags & 0x30 | end, more: 0, n, data: w.data };
                k += 1;
                if w.flags & 0x10 != 0 { i -= 1; l.swap_remove(i); if w.aux >= 0 { raw!(3, w.aux); } else { renew(q, fd, true); } }
            }
        }
        LOCK.leave();
        if k > 0 || left == 0 { return k as i32; }
        }
    }

    fn getaddrinfo(host: *const u8, serv: *const u8, hint: *const Info, out: *mut *mut Info) -> i32 {
        let (want, kind, proto, how) = if hint.is_null() { (0, 0, 0, 0) } else { ((*hint).family, (*hint).kind, (*hint).proto, (*hint).flags) };
        let port = if serv.is_null() { 0 } else { let s = text(serv); match s.parse::<u16>().ok().or_else(|| SERVICES.iter().find(|x| x.0 == s).map(|x| x.1)) { Some(p) => p, None => return 8 } };
        let mut found: Vec<Vec<u8>> = Vec::new();
        if host.is_null() {
            let on = how & 1 != 0;
            if want != 30 { found.push(if on { alloc::vec![0; 4] } else { alloc::vec![127, 0, 0, 1] }); }
            if want != 2 { let mut a = alloc::vec![0; 16]; a[15] = !on as u8; found.push(a); }
        } else {
            let h = text(host);
            match ip(&h) {
                Some(a) => found.push(a),
                None if how & 4 != 0 => return 8,
                None => {
                    if want != 30 { found.extend(lookup(&h, false)); }
                    if want == 30 || want == 0 && found.is_empty() { found.extend(lookup(&h, true)); }
                }
            }
            found.retain(|a| want == 0 || (a.len() == 16) == (want == 30));
        }
        if found.is_empty() { return 8; }
        let mut head = null_mut();
        for a in found.iter().rev() {
            for (k, p) in [(1, 6), (2, 17)].into_iter().rev().filter(|x| (kind == 0 || x.0 == kind) && (proto == 0 || proto == x.1)) {
                let six = a.len() == 16;
                let mut s = [0u8; 28];
                (s[0], s[1], s[2], s[3]) = (if six { 28 } else { 16 }, if six { 30 } else { 2 }, (port >> 8) as u8, port as u8);
                let o = if six { 8 } else { 4 };
                s[o..o + a.len()].copy_from_slice(a);
                head = give(&[core::mem::ManuallyDrop::new(Info { flags: 0, family: s[1] as i32, kind: k, proto: p, len: s[0] as u32, name: null_mut(), addr: give(&s), next: head })].map(|x| core::mem::transmute::<_, [usize; 6]>(x))).cast();
            }
        }
        if head.is_null() { return 10; }
        if how & 2 != 0 && !host.is_null() { (*head).name = string::strdup(host); }
        *out = head;
        0
    }
    fn freeaddrinfo(i: *mut Info) { let mut i = i; while !i.is_null() { let n = (*i).next; malloc::free((*i).addr); malloc::free((*i).name); malloc::free(i.cast()); i = n; } }
    fn gai_strerror(e: i32) -> *const u8 { match e { 0 => c"no error", 2 => c"temporary failure in name resolution", 5 => c"ai_family not supported", 8 => c"nodename nor servname provided, or not known", 10 => c"ai_socktype not supported", _ => c"unknown error" }.as_ptr().cast() }
    fn getnameinfo(a: *const u8, _n: u32, h: *mut u8, hn: u32, s: *mut u8, sn: u32, f: i32) -> i32 {
        let six = *a.add(1) == 30;
        if f & 4 != 0 { return 8; }
        if !h.is_null() { put(h, hn as usize, show(core::slice::from_raw_parts(a.add(if six { 8 } else { 4 }), if six { 16 } else { 4 })).as_bytes()); }
        if !s.is_null() { put(s, sn as usize, alloc::format!("{}", (*a.add(2) as u16) << 8 | *a.add(3) as u16).as_bytes()); }
        0
    }
    fn gethostbyname(n: *const u8) -> *const Host {
        let name = text(n);
        let v = ip(&name).map(|a| alloc::vec![a]).unwrap_or_else(|| lookup(&name, false));
        if v.is_empty() { h_errno = 1; return null(); }
        let list: Vec<*const u8> = v.iter().map(|a| give(a) as *const u8).chain([null()]).collect();
        give(&[core::mem::transmute::<Host, [usize; 4]>(Host { name: string::strdup(n), alias: give(&[0usize]), kind: 2, len: 4, list: give(&list) })]).cast()
    }
    fn gethostbyaddr(_a: usize, _n: u32, _f: i32) -> usize { h_errno = 1; 0 }
    fn hstrerror(_e: i32) -> *const u8 { c"Unknown host".as_ptr().cast() }
    fn getservbyname(_n: usize, _p: usize) -> usize { 0 }
    fn getservbyport(_n: i32, _p: usize) -> usize { 0 }
    fn getprotobyname(_n: usize) -> usize { 0 }
    fn inet_pton(f: i32, t: *const u8, o: *mut u8) -> i32 { match ip(&text(t)).filter(|a| (a.len() == 16) == (f == 30)) { Some(a) => { core::ptr::copy_nonoverlapping(a.as_ptr(), o, a.len()); 1 } None => 0 } }
    fn inet_ntop(f: i32, a: *const u8, o: *mut u8, n: u32) -> *const u8 { let t = show(core::slice::from_raw_parts(a, if f == 30 { 16 } else { 4 })); if t.len() >= n as usize { fail(28); return null(); } put(o, n as usize, t.as_bytes()); o }
    fn inet_net_pton(f: i32, t: *const u8, o: *mut u8, n: usize) -> i32 { let t = text(t); let (a, bits) = t.split_once('/').map_or((&*t, None), |(a, b)| (a, b.parse::<i32>().ok())); match ip(a).filter(|a| (a.len() == 16) == (f == 30) && a.len() <= n) { Some(a) => { core::ptr::copy_nonoverlapping(a.as_ptr(), o, a.len()); bits.unwrap_or(a.len() as i32 * 8) } None => fail(2) } }
    fn inet_aton(t: *const u8, o: *mut u8) -> i32 { inet_pton(2, t, o) }
    fn inet_addr(t: *const u8) -> u32 { let mut v = u32::MAX; inet_pton(2, t, (&raw mut v).cast()); v }
    fn inet_ntoa(a: u32) -> *const u8 { let t = &mut thread::me().text; put(t.as_mut_ptr(), 256, show(&a.to_le_bytes()).as_bytes()); t.as_ptr() }
    fn htons(v: u16) -> u16 { v.to_be() }
    fn htonl(v: u32) -> u32 { v.to_be() }
    // Le schede vere non si vedono da dentro la sandbox.
    fn if_nametoindex(_n: usize) -> u32 { fail(6); 0 }
    fn if_indextoname(_i: u32, _b: usize) -> usize { fail(6); 0 }
    fn if_nameindex() -> *mut [usize; 2] { malloc::calloc(1, 16).cast() }
    fn if_freenameindex(p: *mut u8) { malloc::free(p) }
    /// Il computer stesso e la rete: l'indirizzo è quello da cui si uscirebbe (non parte niente). Finché la persona non dà il
    /// permesso la rete non c'è: chiederla qui fermerebbe la finestra ad aspettare.
    fn getifaddrs(o: *mut *mut If) -> i32 {
        let on = folder::slurp("/proc/net/route").is_ok_and(|r| r.iter().filter(|&&c| c == b'\n').count() > 1);
        let (mut me, s) = ([0u8; 16], if on { raw!(41, 2, 0x80002, 0) } else { -1 });
        if s >= 0 { if raw!(42, s, [2u8, 0, 0, 9, 192, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0].as_ptr(), 16) == 0 { raw!(51, s, me.as_mut_ptr(), &mut 16u32 as *mut u32); } raw!(3, s); }
        let v = malloc::calloc(2, size_of::<If>()) as *mut If;
        let n = if me[4..8] == [0; 4] { 1 } else { 2 };
        for (i, (name, f, a, m)) in [(c"lo0", 0x8049, [127, 0, 0, 1], [255, 0, 0, 0]), (c"en0", 0x8863, [me[4], me[5], me[6], me[7]], [255, 255, 255, 0])].into_iter().take(n).enumerate() {
            let e = v.add(i);
            let ip = |a: [u8; 4]| [16, 2, 0, 0, a[0], a[1], a[2], a[3], 0, 0, 0, 0, 0, 0, 0, 0];
            (*e).at = [ip(a), ip(m)];
            ((*e).next, (*e).name, (*e).flags, (*e).addr, (*e).mask) = (if i + 1 < n { e.add(1) } else { null_mut() }, name.as_ptr().cast(), f, &raw const (*e).at[0], &raw const (*e).at[1]);
        }
        *o = v;
        0
    }
    fn freeifaddrs(o: *mut u8) { malloc::free(o) }
    fn res_9_ninit(_s: usize) -> i32 { -1 }
    fn res_9_nclose(_s: usize) {}
}
also! { "ntohs" htons; "ntohl" htonl; }
data! { h_errno: i32 = 0; in6addr_any: [u8; 16] = [0; 16]; in6addr_loopback: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]; }
