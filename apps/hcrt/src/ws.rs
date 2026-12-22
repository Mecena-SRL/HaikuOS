//! Winsock (`ws2_32`). I collegamenti sono quelli del cuscinetto (`cushion/src/net.rs`), chiesti coi numeri di Linux
//! (`HaikuSock`): qui stanno nomi, strutture ed errori di Windows, e gli avvisi a eventi e a finestre. Chi li chiede ha un
//! thread che guarda i suoi socket (`watch`). Niente porte in ascolto, UDP oltre ai nomi, operazioni sovrapposte.
use crate::*;
use alloc::boxed::Box;
use alloc::format;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use core::ptr::{null, null_mut};

#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    /// Una chiamata di rete di Linux: il risultato, o l'errore col segno meno. La 72 mette o toglie l'attesa.
    fn HaikuSock(nr: usize, a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> isize;
    /// Aspetta che una maniglia (socket o evento) sia pronta come chiede: quante lo sono.
    fn HaikuPoll(v: *mut Poll, n: usize, ms: u32) -> u32;
    /// Indirizzi di un nome in `out`: 8 al più, o -1 se nessuno risponde.
    fn HaikuName(name: *const u8, n: usize, v6: u32, out: *mut u8) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(p: *const u16) -> usize;
    fn GetProcAddress(m: usize, n: *const u8) -> usize;
    fn CreateEventW(s: usize, manual: i32, on: i32, name: usize) -> Handle;
    fn SetEvent(h: Handle) -> i32;
    fn ResetEvent(h: Handle) -> i32;
    fn WaitForMultipleObjectsEx(n: u32, v: *const Handle, all: i32, ms: u32, alert: i32) -> u32;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Poll { h: Handle, want: u32, got: u32 }
/// C'è da leggere, si può scrivere, caduta, l'altro ha finito (i bit di `poll`).
const IN: u32 = 1;
const OUT: u32 = 4;
const DOWN: u32 = 8;
const FIN: u32 = 0x2000;
/// `FD_READ`, `FD_WRITE`, `FD_CONNECT`, `FD_CLOSE`.
const READ: u32 = 1;
const WRITE: u32 = 2;
const CONNECT: u32 = 16;
const CLOSE: u32 = 32;
const LATER: i32 = 10035;

fn pick(a: u32, b: u32) -> u32 { if a != 0 { b } else { 0 } }

#[derive(PartialEq, Clone, Copy)]
enum At { New, Going, Up, Gone }
struct Sock {
    h: Handle,
    /// Aspetta (com'è nato) o risponde subito.
    slow: bool,
    at: At,
    /// Avvisi chiesti, quelli da dare appena capitano, quelli già dati e non letti con il loro errore.
    mask: u32,
    armed: u32,
    got: u32,
    errs: [i32; 10],
    /// Perché il collegamento non è riuscito (`SO_ERROR`).
    err: i32,
    event: Handle,
    wnd: usize,
    msg: u32,
}
static mut SOCKS: Vec<Sock> = Vec::new();
static mut LOCK: Lock = Lock::new();
/// Sveglia il thread che guarda i socket.
static mut WAKE: Handle = 0;

/// Fa `f` con il socket `h` in mano.
unsafe fn with<T>(h: Handle, f: impl FnOnce(&mut Sock) -> T) -> Option<T> {
    let lock = &mut *&raw mut LOCK;
    lock.take();
    let r = (*&raw mut SOCKS).iter_mut().find(|s| s.h == h).map(f);
    lock.leave();
    r
}
/// Un avviso torna da dare (dopo una lettura, o dopo una scrittura che non è passata).
unsafe fn arm(h: Handle, what: u32) {
    if with(h, |s| { s.armed |= what; s.mask != 0 }) == Some(true) { SetEvent(WAKE); }
}

fn code(e: isize) -> i32 {
    match -e {
        11 | 115 => LATER,
        114 => 10037,
        88 | 9 => 10038,
        95 => 10045,
        e @ (92 | 97 | 101 | 104 | 107 | 111) => [(92, 10042), (97, 10047), (101, 10051), (104, 10054), (107, 10057), (111, 10061)].iter().find(|x| x.0 == e).map_or(0, |x| x.1),
        106 => 10056,
        32 => 10053,
        e => 10000 + e as i32,
    }
}
unsafe fn bad(e: i32) -> i32 { SetLastError(e as u32); -1 }
unsafe fn call(nr: usize, h: Handle, b: usize, c: usize, d: usize, e: usize, f: usize) -> Result<usize, i32> {
    let r = HaikuSock(nr, h, b, c, d, e, f);
    if r >= 0 { Ok(r as usize) } else { Err(code(r)) }
}
unsafe fn out(r: Result<usize, i32>) -> i32 { r.map_or_else(|e| bad(e), |n| n as i32) }

/// Un indirizzo di Windows come lo vuole il cuscinetto: IPv6 è 23 qui e 10 là.
unsafe fn addr(p: *const u8, n: i32) -> ([u8; 28], usize) {
    let (mut b, n) = ([0; 28], if p.is_null() { 0 } else { n.clamp(0, 28) as usize });
    core::ptr::copy_nonoverlapping(p, b.as_mut_ptr(), n);
    if b[0] == 23 { b[0] = 10; }
    (b, n)
}
/// Chiede un indirizzo (`nr`) e lo dà come su Windows.
unsafe fn give(nr: usize, h: Handle, p: *mut u8, n: *mut i32) -> i32 {
    if p.is_null() || n.is_null() || *n < 16 { return bad(10014); }
    let r = call(nr, h, p as usize, n as usize, 0, 0, 0);
    if r.is_ok() && *p == 10 { *p = 23; }
    out(r)
}
fn sockaddr(ip: IpAddr, port: u16) -> ([u8; 28], usize) {
    let mut b = [0; 28];
    b[2..4].copy_from_slice(&port.to_be_bytes());
    match ip {
        IpAddr::V4(a) => { b[0] = 2; b[4..8].copy_from_slice(&a.octets()); (b, 16) }
        IpAddr::V6(a) => { b[0] = 23; b[8..24].copy_from_slice(&a.octets()); (b, 28) }
    }
}
unsafe fn read_addr(p: *const u8, n: i32) -> Option<(IpAddr, u16)> {
    let (b, n) = addr(p, n);
    let port = u16::from_be_bytes([b[2], b[3]]);
    match b[0] {
        2 if n >= 8 => Some((IpAddr::from([b[4], b[5], b[6], b[7]]), port)),
        10 if n >= 24 => Some((IpAddr::from(<[u8; 16]>::try_from(&b[8..24]).ok()?), port)),
        _ => None,
    }
}
/// Gli indirizzi di un nome, o l'errore.
unsafe fn resolve(name: &[u8], v6: bool) -> Result<Vec<IpAddr>, i32> {
    let mut b = [0u8; 128];
    let n = HaikuName(name.as_ptr(), name.len(), v6 as u32, b.as_mut_ptr());
    if n < 0 { return Err(11002); }
    Ok((0..n as usize).map(|i| if v6 { IpAddr::from(<[u8; 16]>::try_from(&b[16 * i..16 * i + 16]).unwrap_or([0; 16])) } else { IpAddr::from([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]) }).collect())
}
const SERVICES: [(&str, u16); 13] = [("ftp", 21), ("ssh", 22), ("telnet", 23), ("smtp", 25), ("domain", 53), ("http", 80), ("pop3", 110), ("ntp", 123), ("imap", 143), ("https", 443), ("submission", 587), ("imaps", 993), ("pop3s", 995)];
fn service(b: &[u8]) -> Option<u16> {
    let s = core::str::from_utf8(b).ok()?;
    s.parse().ok().or_else(|| SERVICES.iter().find(|x| x.0.eq_ignore_ascii_case(s)).map(|x| x.1))
}

unsafe fn open(af: i32, kind: i32) -> Handle {
    let af = if af == 23 { 10 } else if af == 0 { 2 } else { af };
    match call(41, af as usize, if kind == 0 { 1 } else { kind as usize }, 0, 0, 0, 0) {
        Ok(h) => {
            let lock = &mut *&raw mut LOCK;
            lock.take();
            (*&raw mut SOCKS).retain(|s| s.h != h);
            (*&raw mut SOCKS).push(Sock { h, slow: true, at: At::New, mask: 0, armed: 0, got: 0, errs: [0; 10], err: 0, event: 0, wnd: 0, msg: 0 });
            lock.leave();
            h
        }
        Err(e) => { bad(e); BAD }
    }
}

/// Chi legge o scrive: un socket con la pazienza finita dice «tempo scaduto», non «riprova».
unsafe fn slow(h: Handle, r: Result<usize, i32>) -> Result<usize, i32> {
    r.map_err(|e| if e == LATER && with(h, |s| s.slow) == Some(true) { 10060 } else { e })
}
unsafe fn take(h: Handle, b: *mut u8, n: usize, f: i32, from: *mut u8, fl: *mut i32) -> Result<usize, i32> {
    let mut had = 0;
    loop {
        let r = call(45, h, b as usize + had, n - had, (f & 2) as usize, from as usize, fl as usize);
        if !from.is_null() && r.is_ok() && *from == 10 { *from = 23; }
        // `MSG_WAITALL`: finché non è pieno.
        if let (Ok(k @ 1..), true) = (r, f & 8 != 0 && f & 2 == 0) {
            had += k;
            if had < n { continue; }
            return Ok(had);
        }
        if f & 2 == 0 { arm(h, READ); }
        return if had > 0 { Ok(had) } else { slow(h, r) };
    }
}
unsafe fn push(h: Handle, b: *const u8, n: usize, to: *const u8, tl: i32) -> Result<usize, i32> {
    let (to, tl) = addr(to, tl);
    let mut done = 0;
    loop {
        // 0x4000: una caduta è un errore, non un segnale.
        match call(44, h, b as usize + done, n - done, 0x4000, if tl > 0 { to.as_ptr() as usize } else { 0 }, tl) {
            // Un socket che aspetta manda tutto.
            Ok(k) if k > 0 && done + k < n && with(h, |s| s.slow) == Some(true) => done += k,
            Ok(k) => { if done + k < n { arm(h, WRITE); } return Ok(done + k) }
            Err(LATER) => { arm(h, WRITE); return if done > 0 { Ok(done) } else { slow(h, Err(LATER)) } }
            Err(e) => return Err(e),
        }
    }
}

// ---- Avvisi ----

/// Dice al programma che è successo `what`.
unsafe fn tell(s: &mut Sock, what: u32, e: i32) {
    if s.mask & what == 0 { return; }
    if s.wnd != 0 {
        static mut POST: usize = 0;
        if POST == 0 { POST = GetProcAddress(GetModuleHandleW(wide(b"user32").as_ptr()), c"PostMessageW".as_ptr() as *const u8); }
        if POST != 0 { core::mem::transmute::<usize, unsafe extern "system" fn(usize, u32, usize, isize) -> i32>(POST)(s.wnd, s.msg, s.h, (what | (e as u32) << 16) as isize); }
    } else {
        s.got |= what;
        s.errs[what.trailing_zeros() as usize] = e;
        SetEvent(s.event);
    }
}
unsafe extern "system" fn watch(_: usize) -> u32 {
    loop {
        ResetEvent(WAKE);
        let lock = &mut *&raw mut LOCK;
        lock.take();
        let mut v: Vec<Poll> = (*&raw const SOCKS).iter().filter(|s| s.mask != 0).filter_map(|s| {
            let want = match s.at {
                At::Going => OUT | DOWN,
                At::Up => pick(s.armed & READ, IN | FIN) | pick(s.armed & WRITE, OUT),
                _ => 0,
            };
            (want != 0).then_some(Poll { h: s.h, want, got: 0 })
        }).collect();
        lock.leave();
        v.push(Poll { h: WAKE, want: 1, got: 0 });
        HaikuPoll(v.as_mut_ptr(), v.len(), u32::MAX);
        for p in v.iter().filter(|p| p.got != 0 && p.h != WAKE) {
            with(p.h, |s| {
                if s.at == At::Going && p.got & (OUT | DOWN) != 0 {
                    let up = p.got & DOWN == 0;
                    (s.at, s.armed) = if up { (At::Up, READ | WRITE) } else { (At::Gone, 0) };
                    tell(s, CONNECT, if up { 0 } else { 10061 });
                    if up && p.got & OUT != 0 { s.armed &= !WRITE; tell(s, WRITE, 0); }
                } else if s.at == At::Up {
                    if p.got & s.armed << 1 & OUT != 0 { s.armed &= !WRITE; tell(s, WRITE, 0); }
                    if p.got & (IN | FIN | DOWN) != 0 && s.armed & READ != 0 {
                        s.armed &= !READ;
                        let mut b = 0u8;
                        match call(45, s.h, &mut b as *mut u8 as usize, 1, 0x42, 0, 0) {
                            Ok(0) => { s.at = At::Gone; tell(s, CLOSE, 0) }
                            Ok(_) => tell(s, READ, 0),
                            Err(LATER) => s.armed |= READ,
                            Err(e) => { s.at = At::Gone; tell(s, CLOSE, e) }
                        }
                    }
                }
            });
        }
    }
}
/// Da adesso gli avvisi di `h` vanno a un evento o a una finestra.
unsafe fn select_on(h: Handle, mask: u32, event: Handle, wnd: usize, msg: u32) -> i32 {
    if WAKE == 0 {
        WAKE = CreateEventW(0, 1, 0, 0);
        CreateThread(0, 1 << 16, watch as *const () as usize, 0, 0, null_mut());
    }
    let r = with(h, |s| {
        s.slow &= mask == 0;
        (s.mask, s.event, s.wnd, s.msg, s.got) = (mask, event, wnd, msg, 0);
        if s.at == At::Up { s.armed = READ | WRITE; }
    });
    if r.is_none() { return bad(10038); }
    if mask != 0 { let _ = call(72, h, 0, 0, 0, 0, 0); }
    SetEvent(WAKE);
    0
}

// ---- Nomi ----

/// `ADDRINFO`, col suo indirizzo e il suo nome attaccati.
#[repr(C)]
pub struct Info { flags: i32, family: i32, kind: i32, proto: i32, len: usize, canon: *const u8, addr: *const u8, next: *mut Info, room: [u8; 28], name: Vec<u8> }
unsafe fn info(node: Option<Vec<u8>>, serv: Option<Vec<u8>>, hints: *const i32, to: *mut *mut Info, wide_: bool) -> i32 {
    let (flags, family, kind, proto) = if hints.is_null() { (0, 0, 0, 0) } else { (*hints, *hints.add(1), *hints.add(2), *hints.add(3)) };
    *to = null_mut();
    let fail = |e: i32| { SetLastError(e as u32); e };
    if !matches!(family, 0 | 2 | 23) { return fail(10047); }
    let Some(port) = serv.as_ref().map_or(Some(0), |s| service(s)) else { return fail(10109) };
    let fits = |ip: &IpAddr| family == 0 || ip.is_ipv6() == (family == 23);
    let ips = match &node {
        None => [IpAddr::V4(if flags & 1 != 0 { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST }), IpAddr::V6(if flags & 1 != 0 { Ipv6Addr::UNSPECIFIED } else { Ipv6Addr::LOCALHOST })].into_iter().filter(fits).collect(),
        Some(n) => match core::str::from_utf8(n).ok().and_then(|s| s.trim_matches(['[', ']']).parse::<IpAddr>().ok()) {
            Some(ip) => [ip].into_iter().filter(fits).collect(),
            None if flags & 4 != 0 => Vec::new(),
            // Prima IPv4: IPv6 solo a chi lo chiede, o se il nome non ha altro.
            None => {
                let mut v = if family != 23 { match resolve(n, false) { Ok(v) => v, Err(e) => return fail(e) } } else { Vec::new() };
                if v.is_empty() && family != 2 { v = resolve(n, true).unwrap_or_default(); }
                v
            }
        },
    };
    if ips.is_empty() { return fail(11001); }
    let mut at = to;
    for (i, ip) in ips.into_iter().enumerate() {
        let (room, len) = sockaddr(ip, port);
        let name = match &node {
            Some(n) if i == 0 && flags & 2 != 0 => if wide_ { wide(n).into_iter().flat_map(u16::to_le_bytes).collect() } else { [&n[..], &[0]].concat() },
            _ => Vec::new(),
        };
        let x = Box::into_raw(Box::new(Info { flags: 0, family: if len == 16 { 2 } else { 23 }, kind: if kind == 0 { 1 } else { kind }, proto: if proto == 0 && kind != 2 { 6 } else { proto }, len, canon: null(), addr: null(), next: null_mut(), room, name }));
        (*x).addr = (*x).room.as_ptr();
        if !(*x).name.is_empty() { (*x).canon = (*x).name.as_ptr(); }
        *at = x;
        at = &raw mut (*x).next;
    }
    0
}
unsafe fn name_info(p: *const u8, n: i32, host: bool, serv: bool, flags: i32) -> Result<(Vec<u8>, Vec<u8>), i32> {
    let (ip, port) = read_addr(p, n).ok_or(10047)?;
    // `NI_NAMEREQD`: il nome di un indirizzo non si sa.
    if host && flags & 4 != 0 { return Err(11001); }
    let named = SERVICES.iter().find(|s| s.1 == port && flags & 8 == 0).map(|s| s.0.as_bytes().to_vec());
    Ok((format!("{ip}").into_bytes(), if serv { named.unwrap_or_else(|| format!("{port}").into_bytes()) } else { Vec::new() }))
}
/// Testo con lo zero in un posto grande `n`; falso se non ci sta.
unsafe fn fits<T: Copy + Default>(s: &[T], o: *mut T, n: usize) -> bool {
    if s.len() >= n { return false; }
    core::ptr::copy_nonoverlapping(s.as_ptr(), o, s.len());
    *o.add(s.len()) = T::default();
    true
}
fn w16(b: &[u8]) -> Vec<u16> { let mut v = wide(b); v.pop(); v }
unsafe fn from_binary(af: i32, p: *const u8) -> Option<Vec<u8>> {
    Some(match af { 2 => format!("{}", Ipv4Addr::from(*(p as *const [u8; 4]))), 23 => format!("{}", Ipv6Addr::from(*(p as *const [u8; 16]))), _ => return None }.into_bytes())
}
unsafe fn to_binary(af: i32, s: &[u8], o: *mut u8) -> i32 {
    let s = core::str::from_utf8(s).unwrap_or("");
    match af {
        2 => s.parse::<Ipv4Addr>().map_or(0, |a| { *(o as *mut [u8; 4]) = a.octets(); 1 }),
        23 => s.parse::<Ipv6Addr>().map_or(0, |a| { *(o as *mut [u8; 16]) = a.octets(); 1 }),
        _ => bad(10047),
    }
}
/// `ip:porta`, o solo l'indirizzo se la porta è zero.
unsafe fn text(p: *const u8, n: i32) -> Option<Vec<u8>> {
    read_addr(p, n).map(|(ip, port)| if port == 0 { format!("{ip}") } else { format!("{}", core::net::SocketAddr::new(ip, port)) }.into_bytes())
}

/// Le strutture vecchie, che chi chiama non libera (`HOSTENT`, `SERVENT`).
#[repr(C)]
pub struct Host { name: *const u8, alias: *const usize, kind: i16, len: i16, list: *const *const u8 }
#[repr(C)]
pub struct Serv { name: *const u8, alias: *const usize, proto: *const u8, port: u16 }
static NONE: usize = 0;
unsafe fn host(name: &[u8], ips: &[IpAddr]) -> *const Host {
    static mut H: (Host, Vec<u8>, Vec<[u8; 4]>, Vec<*const u8>) = (Host { name: null(), alias: null(), kind: 2, len: 4, list: null() }, Vec::new(), Vec::new(), Vec::new());
    let h = &mut *&raw mut H;
    h.1 = [name, &[0]].concat();
    h.2 = ips.iter().filter_map(|i| match i { IpAddr::V4(a) => Some(a.octets()), _ => None }).collect();
    h.3 = h.2.iter().map(|a| a.as_ptr()).chain([null()]).collect();
    (h.0.name, h.0.alias, h.0.list) = (h.1.as_ptr(), &NONE, h.3.as_ptr());
    &h.0
}

unsafe fn set<'a>(p: *const usize) -> &'a [usize] {
    if p.is_null() { &[] } else { core::slice::from_raw_parts(p.add(1), (*(p as *const u32)).min(1024) as usize) }
}
unsafe fn keep(p: *mut usize, v: &[Poll], bit: impl Fn(u32) -> bool) -> i32 {
    if p.is_null() { return 0; }
    let had: Vec<usize> = set(p).iter().copied().filter(|&h| v.iter().any(|x| x.h == h && bit(x.got))).collect();
    *(p as *mut u32) = had.len() as u32;
    core::ptr::copy_nonoverlapping(had.as_ptr(), p.add(1), had.len());
    had.len() as i32
}

k! {
    fn WSAStartup(v: u16, d: *mut u8) -> i32 {
        core::ptr::write_bytes(d, 0, 408);
        *(d as *mut [u16; 2]) = [if v & 0xFF < 2 { v } else { 0x202 }, 0x202];
        fits(b"WinSock 2.0", d.add(16), 257);
        fits(b"Running", d.add(273), 129);
        *(d.add(4) as *mut [u16; 2]) = [1024, 65507];
        0
    }
    fn WSACleanup() -> i32 { 0 }
    fn WSAGetLastError() -> i32 { GetLastError() as i32 }
    fn WSASetLastError(e: i32) { SetLastError(e as u32) }
    fn socket(af: i32, kind: i32, _p: i32) -> Handle { open(af, kind) }
    fn WSASocketW(af: i32, kind: i32, _p: i32, _i: usize, _g: u32, _f: u32) -> Handle { open(af, kind) }
    fn WSASocketA(af: i32, kind: i32, _p: i32, _i: usize, _g: u32, _f: u32) -> Handle { open(af, kind) }
    fn closesocket(h: Handle) -> i32 {
        let lock = &mut *&raw mut LOCK;
        lock.take();
        let had = (*&raw const SOCKS).len();
        (*&raw mut SOCKS).retain(|s| s.h != h);
        let mine = (*&raw const SOCKS).len() < had;
        lock.leave();
        if !mine { return bad(10038); }
        CloseHandle(h);
        0
    }
    fn connect(h: Handle, p: *const u8, n: i32) -> i32 {
        let (b, n) = addr(p, n);
        let mut r = call(42, h, b.as_ptr() as usize, n, 0, 0, 0);
        let on = with(h, |s| {
            s.err = r.err().filter(|&e| e != LATER).unwrap_or(0);
            // Chi non aspetta lo sa sempre dopo, anche se è già andata (o già no).
            if s.at == At::New && !s.slow && matches!(r, Ok(_) | Err(10061)) { r = Err(LATER); }
            s.at = match r { Ok(_) => At::Up, Err(LATER) => At::Going, Err(10037 | 10056) => s.at, Err(_) => At::Gone };
            if r.is_ok() { s.armed = READ | WRITE; }
            s.mask != 0
        });
        if on == Some(true) { SetEvent(WAKE); }
        out(r)
    }
    fn WSAConnect(h: Handle, p: *const u8, n: i32, _a: usize, _b: usize, _c: usize, _d: usize) -> i32 { connect(h, p, n) }
    fn bind(h: Handle, _p: *const u8, _n: i32) -> i32 { out(call(49, h, 0, 0, 0, 0, 0)) }
    fn listen(h: Handle, _n: i32) -> i32 { out(call(50, h, 0, 0, 0, 0, 0)) }
    fn accept(h: Handle, _p: *mut u8, _n: *mut i32) -> Handle { out(call(50, h, 0, 0, 0, 0, 0)); BAD }
    fn shutdown(h: Handle, how: i32) -> i32 { out(call(48, h, how as usize, 0, 0, 0, 0)) }
    fn getsockname(h: Handle, p: *mut u8, n: *mut i32) -> i32 { give(51, h, p, n) }
    fn getpeername(h: Handle, p: *mut u8, n: *mut i32) -> i32 { give(52, h, p, n) }
    fn send(h: Handle, b: *const u8, n: i32, _f: i32) -> i32 { out(push(h, b, n.max(0) as usize, null(), 0)) }
    fn sendto(h: Handle, b: *const u8, n: i32, _f: i32, to: *const u8, tl: i32) -> i32 { out(push(h, b, n.max(0) as usize, to, tl)) }
    fn recv(h: Handle, b: *mut u8, n: i32, f: i32) -> i32 { out(take(h, b, n.max(0) as usize, f, null_mut(), null_mut())) }
    fn recvfrom(h: Handle, b: *mut u8, n: i32, f: i32, from: *mut u8, fl: *mut i32) -> i32 { out(take(h, b, n.max(0) as usize, f, from, fl)) }
    /// `WSABUF`: lunghezza e indirizzo. Sovrapposte no.
    fn WSASend(h: Handle, v: *const (u32, *const u8), n: u32, done: *mut u32, _f: u32, over: usize, _cb: usize) -> i32 {
        if over != 0 { return bad(10045); }
        let mut k = 0;
        for i in 0..n as usize {
            let (len, p) = *v.add(i);
            match push(h, p, len as usize, null(), 0) {
                Ok(x) => { k += x; if x < len as usize { break; } }
                Err(e) if k == 0 => return bad(e),
                Err(_) => break,
            }
        }
        if !done.is_null() { *done = k as u32; }
        0
    }
    fn WSARecv(h: Handle, v: *const (u32, *mut u8), n: u32, done: *mut u32, f: *mut u32, over: usize, _cb: usize) -> i32 {
        if over != 0 { return bad(10045); }
        let Some(i) = (0..n as usize).find(|&i| (*v.add(i)).0 > 0) else { if !done.is_null() { *done = 0; } return 0 };
        match take(h, (*v.add(i)).1, (*v.add(i)).0 as usize, if f.is_null() { 0 } else { *f as i32 }, null_mut(), null_mut()) {
            Ok(k) => { if !done.is_null() { *done = k as u32; } if !f.is_null() { *f = 0; } 0 }
            Err(e) => bad(e),
        }
    }
    fn ioctlsocket(h: Handle, c: u32, p: *mut u32) -> i32 {
        match c {
            0x8004_667E => {
                let slow = *p == 0;
                if with(h, |s| s.slow = slow).is_none() { return bad(10038); }
                out(call(72, h, slow as usize, 0, 0, 0, 0))
            }
            // Quanti byte aspettano.
            0x4004_667F => {
                let mut b: Vec<u8> = Vec::with_capacity(65536);
                match call(45, h, b.as_mut_ptr() as usize, 65536, 0x42, 0, 0) { Ok(n) => { *p = n as u32; 0 } Err(LATER) => { *p = 0; 0 } Err(e) => bad(e) }
            }
            _ => bad(10022),
        }
    }
    fn WSAIoctl(h: Handle, c: u32, a: *mut u32, _an: u32, o: *mut u32, _on: u32, done: *mut u32, _ov: usize, _cb: usize) -> i32 {
        match c {
            0x8004_667E => ioctlsocket(h, c, a),
            0x4004_667F => { if !done.is_null() { *done = 4; } ioctlsocket(h, c, o) }
            // Tenere vivo un collegamento lo fa già il sistema.
            0x9800_0004 => { if !done.is_null() { *done = 0; } 0 }
            _ => bad(10045),
        }
    }
    fn setsockopt(h: Handle, l: i32, o: i32, v: *const u32, n: i32) -> i32 {
        if let (0xFFFF, 0x1005 | 0x1006, 4..) = (l, o, n) {
            let t = [(*v / 1000) as u64, (*v % 1000 * 1000) as u64];
            return out(call(54, h, 1, if o == 0x1006 { 20 } else { 21 }, t.as_ptr() as usize, 16, 0));
        }
        out(call(54, h, 0, 0, 0, 0, 0))
    }
    fn getsockopt(h: Handle, l: i32, o: i32, v: *mut u8, n: *mut i32) -> i32 {
        let (mut x, mut k) = (0i32, 4i32);
        let o = if l == 0xFFFF { match o { 0x1007 => 4, 0x1008 => 3, 0x1001 => 7, 0x1002 => 8, _ => 0 } } else { 0 };
        if let Err(e) = call(55, h, 1, o, &mut x as *mut i32 as usize, &mut k as *mut i32 as usize, 0) { return bad(e); }
        if o == 4 { x = if x != 0 { code(-x as isize) } else { with(h, |s| core::mem::take(&mut s.err)).unwrap_or(0) }; }
        let k = (*n).clamp(0, 4);
        core::ptr::copy_nonoverlapping(&x as *const i32 as *const u8, v, k as usize);
        *n = k;
        0
    }
    fn select(_n: i32, r: *mut usize, w: *mut usize, e: *mut usize, t: *const i32) -> i32 {
        let mut v: Vec<Poll> = Vec::new();
        for (p, want) in [(r, IN | FIN), (w, OUT), (e, DOWN)] {
            for &h in set(p) { match v.iter_mut().find(|x| x.h == h) { Some(x) => x.want |= want, None => v.push(Poll { h, want, got: 0 }) } }
        }
        let ms = if t.is_null() { u32::MAX } else { (*t as u32).saturating_mul(1000).saturating_add((*t.add(1) as u32).div_ceil(1000)).min(u32::MAX - 1) };
        HaikuPoll(v.as_mut_ptr(), v.len(), ms);
        if v.iter().any(|x| x.got & 32 != 0) { return bad(10038); }
        keep(r, &v, |g| g & (IN | FIN) != 0) + keep(w, &v, |g| g & (OUT | DOWN) == OUT) + keep(e, &v, |g| g & DOWN != 0)
    }
    fn __WSAFDIsSet(h: Handle, p: *const usize) -> i32 { set(p).contains(&h) as i32 }
    fn WSAPoll(p: *mut (Handle, u16, u16), n: u32, ms: i32) -> i32 {
        let f = core::slice::from_raw_parts_mut(p, n as usize);
        let mut v: Vec<Poll> = f.iter().map(|f| Poll { h: f.0, want: pick(f.1 as u32 & 0x300, IN | FIN) | pick(f.1 as u32 & 0x10, OUT), got: 0 }).collect();
        HaikuPoll(v.as_mut_ptr(), v.len(), ms as u32);
        for (f, v) in f.iter_mut().zip(&v) {
            let g = v.got;
            f.2 = f.1 & (pick(g & IN, 0x300) | pick((g & (OUT | DOWN) == OUT) as u32, 0x10)) as u16 | (pick(g & DOWN, 3) | pick(g & FIN, 2) | pick(g & 32, 4)) as u16;
        }
        f.iter().filter(|f| f.2 != 0).count() as i32
    }
    fn WSACreateEvent() -> Handle { CreateEventW(0, 1, 0, 0) }
    fn WSACloseEvent(h: Handle) -> i32 { CloseHandle(h) }
    fn WSASetEvent(h: Handle) -> i32 { SetEvent(h) }
    fn WSAResetEvent(h: Handle) -> i32 { ResetEvent(h) }
    fn WSAWaitForMultipleEvents(n: u32, v: *const Handle, all: i32, ms: u32, alert: i32) -> u32 { WaitForMultipleObjectsEx(n, v, all, ms, alert) }
    fn WSAEventSelect(h: Handle, e: Handle, mask: u32) -> i32 { select_on(h, if e == 0 { 0 } else { mask }, e, 0, 0) }
    fn WSAAsyncSelect(h: Handle, wnd: usize, msg: u32, mask: u32) -> i32 { select_on(h, mask, 0, wnd, msg) }
    /// `WSANETWORKEVENTS`: che cosa è successo, e dieci errori.
    fn WSAEnumNetworkEvents(h: Handle, e: Handle, o: *mut [i32; 11]) -> i32 {
        if e != 0 { ResetEvent(e); }
        let r = with(h, |s| { let o = &mut *o; o[0] = s.got as i32; o[1..].copy_from_slice(&s.errs); (s.got, s.errs) = (0, [0; 10]); });
        if r.is_none() { bad(10038) } else { 0 }
    }
    fn WSAEnumProtocolsW(_p: usize, _b: usize, _n: usize) -> i32 { bad(10050) }

    fn getaddrinfo(n: *const u8, s: *const u8, h: *const i32, o: *mut *mut Info) -> i32 {
        let t = |p: *const u8| (!p.is_null() && *p != 0).then(|| bytes(p).to_vec());
        info(t(n), t(s), h, o, false)
    }
    fn GetAddrInfoW(n: *const u16, s: *const u16, h: *const i32, o: *mut *mut Info) -> i32 {
        let t = |p: *const u16| (!p.is_null() && *p != 0).then(|| narrow(units(p)));
        info(t(n), t(s), h, o, true)
    }
    fn freeaddrinfo(p: *mut Info) {
        let mut p = p;
        while !p.is_null() { p = Box::from_raw(p).next; }
    }
    fn FreeAddrInfoW(p: *mut Info) { freeaddrinfo(p) }
    fn getnameinfo(p: *const u8, n: i32, h: *mut u8, hn: u32, s: *mut u8, sn: u32, f: i32) -> i32 {
        match name_info(p, n, hn > 0, sn > 0, f) { Ok((a, b)) if (hn == 0 || fits(&a, h, hn as usize)) && (sn == 0 || fits(&b, s, sn as usize)) => 0, Ok(_) => 122, Err(e) => e }
    }
    fn GetNameInfoW(p: *const u8, n: i32, h: *mut u16, hn: u32, s: *mut u16, sn: u32, f: i32) -> i32 {
        match name_info(p, n, hn > 0, sn > 0, f) { Ok((a, b)) if (hn == 0 || fits(&w16(&a), h, hn as usize)) && (sn == 0 || fits(&w16(&b), s, sn as usize)) => 0, Ok(_) => 122, Err(e) => e }
    }
    fn gethostbyname(n: *const u8) -> *const Host {
        let name = if n.is_null() { b"localhost" } else { bytes(n) };
        let ips = match core::str::from_utf8(name).ok().and_then(|s| s.parse::<Ipv4Addr>().ok()) { Some(a) => Ok(alloc::vec![IpAddr::V4(a)]), None => resolve(name, false) };
        match ips { Ok(v) if !v.is_empty() => host(name, &v), r => { bad(r.err().unwrap_or(11001)); null() } }
    }
    fn gethostbyaddr(_a: *const u8, _n: i32, _k: i32) -> *const Host { bad(11001); null() }
    fn getservbyname(n: *const u8, proto: *const u8) -> *const Serv {
        static mut S: (Serv, [u8; 16]) = (Serv { name: null(), alias: null(), proto: null(), port: 0 }, [0; 16]);
        let s = &mut *&raw mut S;
        let Some(p) = SERVICES.iter().find(|x| x.0.as_bytes() == bytes(n)) else { bad(11004); return null() };
        fits(p.0.as_bytes(), s.1.as_mut_ptr(), 16);
        s.0 = Serv { name: s.1.as_ptr(), alias: &NONE, proto: if proto.is_null() { c"tcp".as_ptr() as *const u8 } else { proto }, port: p.1.to_be() };
        &s.0
    }
    fn gethostname(o: *mut u8, n: i32) -> i32 { if fits(b"haikuos", o, n.max(0) as usize) { 0 } else { bad(10014) } }
    fn GetHostNameW(o: *mut u16, n: i32) -> i32 { if fits(&w16(b"haikuos"), o, n.max(0) as usize) { 0 } else { bad(10014) } }
    fn htons(v: u16) -> u16 { v.to_be() }
    fn ntohs(v: u16) -> u16 { v.to_be() }
    fn htonl(v: u32) -> u32 { v.to_be() }
    fn ntohl(v: u32) -> u32 { v.to_be() }
    fn inet_addr(p: *const u8) -> u32 { core::str::from_utf8(bytes(p)).ok().and_then(|s| s.parse::<Ipv4Addr>().ok()).map_or(u32::MAX, |a| u32::from_le_bytes(a.octets())) }
    fn inet_ntoa(a: u32) -> *const u8 {
        static mut T: [u8; 16] = [0; 16];
        let o = &raw mut T as *mut u8;
        fits(format!("{}", Ipv4Addr::from(a.to_le_bytes())).as_bytes(), o, 16);
        o
    }
    fn inet_ntop(af: i32, p: *const u8, o: *mut u8, n: usize) -> *const u8 {
        match from_binary(af, p) { Some(s) if fits(&s, o, n) => o, Some(_) => { bad(87); null() } None => { bad(10047); null() } }
    }
    fn InetNtopW(af: i32, p: *const u8, o: *mut u16, n: usize) -> *const u16 {
        match from_binary(af, p) { Some(s) if fits(&w16(&s), o, n) => o, Some(_) => { bad(87); null() } None => { bad(10047); null() } }
    }
    fn inet_pton(af: i32, s: *const u8, o: *mut u8) -> i32 { to_binary(af, bytes(s), o) }
    fn InetPtonW(af: i32, s: *const u16, o: *mut u8) -> i32 { to_binary(af, &narrow(units(s)), o) }
    fn WSAAddressToStringA(p: *const u8, n: u32, _i: usize, o: *mut u8, on: *mut u32) -> i32 {
        let Some(s) = text(p, n as i32) else { return bad(10022) };
        let ok = fits(&s, o, *on as usize);
        *on = s.len() as u32 + 1;
        if ok { 0 } else { bad(10014) }
    }
    fn WSAAddressToStringW(p: *const u8, n: u32, _i: usize, o: *mut u16, on: *mut u32) -> i32 {
        let Some(s) = text(p, n as i32) else { return bad(10022) };
        let ok = fits(&w16(&s), o, *on as usize);
        *on = s.len() as u32 + 1;
        if ok { 0 } else { bad(10014) }
    }
}
