//! Le chiamate al sistema: numeri di Linux sotto, errori, segnali e opzioni del Mac sopra.
use crate::thread::me;
use crate::*;
use core::ptr::{null, null_mut};

pub unsafe fn sys(n: usize, a: [usize; 6]) -> isize {
    let r;
    asm!("syscall", inlateout("rax") n => r, in("rdi") a[0], in("rsi") a[1], in("rdx") a[2], in("r10") a[3], in("r8") a[4], in("r9") a[5], out("rcx") _, out("r11") _, options(nostack));
    r
}
/// Chiamata di sistema con quanti argomenti servono; l'esito com'è, `-errno` di Linux se va male.
/// Il `match` tiene vivi fino in fondo i testi fatti al volo tra gli argomenti.
#[macro_export]
macro_rules! raw {
    ($n:expr $(, $a:expr)*) => { match [$($a as usize),*] { v => { let mut a = [0usize; 6]; let mut i = 0; while i < v.len() { a[i] = v[i]; i += 1; } $crate::sys::sys($n, a) } } };
}
/// Come `raw!`, ma se va male mette `errno` e dà -1.
#[macro_export]
macro_rules! call { ($($t:tt)*) => { $crate::sys::done(raw!($($t)*)) } }

/// `errno` di Linux → del Mac; dopo il 34 i numeri sono tutti diversi.
pub fn mac_errno(e: i32) -> i32 {
    // Da 35 a 40, poi da 84 a 125.
    const A: [u8; 6] = [11, 63, 77, 78, 66, 62];
    match e {
        11 => 35,
        1..=34 => e,
        35..=40 => A[e as usize - 35] as i32,
        61 => 96, 62 => 101, 71 => 100, 74 => 94, 75 => 84, 84 => 92,
        88..=95 => e - 50,
        96..=101 => e - 50,
        102 => 52, 103 => 53, 104 => 54, 105 => 55, 106 => 56, 107 => 57, 108 => 58, 110 => 60, 111 => 61, 112 => 64, 113 => 65, 114 => 37, 115 => 36, 116 => 70, 122 => 69, 125 => 89,
        _ => 22,
    }
}
pub unsafe fn done(r: isize) -> isize {
    if r < 0 && r > -4096 { fail(mac_errno(-r as i32)) as isize } else { r }
}
/// Mette `errno` e dà -1.
pub unsafe fn fail(e: i32) -> i32 {
    me().errno = e;
    -1
}
pub unsafe fn shout(b: &[u8]) {
    raw!(1, 2, b.as_ptr(), b.len());
}
pub unsafe fn quit(code: i32) -> ! {
    #[cfg(feature = "conta")]
    for (k, n) in a64::jit::SLOW.iter().enumerate() { let n = n.load(core::sync::atomic::Ordering::Relaxed); if n > 999 { say!("conta {n} {:08x}\n", k << 10); } }
    raw!(231, code);
    loop { asm!("ud2") }
}

/// Segnali del Mac (indice) → di Linux. 7 e 29 su Linux non ci sono.
const SIG: [u8; 32] = [0, 1, 2, 3, 4, 5, 6, 0, 8, 9, 7, 11, 31, 13, 14, 15, 23, 19, 20, 18, 17, 21, 22, 29, 24, 25, 26, 27, 28, 0, 10, 12];
pub fn to_linux(s: i32) -> i32 {
    SIG.get(s as usize).map_or(0, |&x| x as i32)
}
pub fn to_mac(s: i32) -> i32 {
    (1..32).find(|&i| SIG[i as usize] as i32 == s).unwrap_or(0)
}
pub fn mask_linux(m: u32) -> u64 {
    (1..32).filter(|s| !(cfg!(feature = "spia") && *s == 11) && m >> (s - 1) & 1 != 0 && SIG[*s as usize] != 0).fold(0, |a, s| a | 1 << (SIG[s as usize] - 1))
}
pub fn mask_mac(m: u64) -> u32 {
    (1..32).filter(|&s| SIG[s as usize] != 0 && m >> (SIG[s as usize] - 1) & 1 != 0).fold(0, |a, s| a | 1 << (s - 1))
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Action { f: usize, mask: u32, flags: i32 }
static mut ACTIONS: [Action; 32] = [Action { f: 0, mask: 0, flags: 0 }; 32];

#[unsafe(naked)]
pub unsafe extern "C" fn restorer() {
    naked_asm!("mov eax, 15", "syscall")
}

/// Registri nel contesto di Linux (da `uc + 40`), nell'ordine in cui li vuole il Mac: rax rbx rcx rdx rdi rsi rbp rsp r8-r15 rip rflags.
const ORDER: [u8; 18] = [13, 11, 14, 12, 8, 9, 10, 15, 0, 1, 2, 3, 4, 5, 6, 7, 16, 17];

/// Riceve ogni segnale e lo racconta al programma come fa il Mac; i registri che lui cambia valgono (così fa Go).
unsafe extern "C" fn on_signal(s: i32, info: *const i32, uc: *mut u64) {
    if s == 11 {
        if arm::fell(uc.add(5)) { return; }
        if cfg!(feature = "spia") && *info.add(2) <= 0 { arm::tell(uc.add(5), 0); return; }
        // Il programma non se ne occupa: la prossima volta, che è subito, si muore come sempre.
        if ACTIONS[11].f < 2 { arm::tell(uc.add(5), *(info.add(4) as *const u64)); raw!(13, 11, &[0usize, 0x0400_0000, restorer as *const () as usize, 0] as *const usize, 0, 8); return; }
    }
    let sig = to_mac(s);
    if s == 17 { net::kid_died(); }
    let a = ACTIONS[sig as usize & 31];
    if a.f < 2 { return; }
    me().called = true;
    let errno = me().errno;
    let regs = uc.add(5);
    let fault = matches!(s, 4 | 5 | 7 | 8 | 11);
    let arm = (!me().cpu.is_null()).then(|| arm::context(regs, if fault { *(info.add(4) as *const u64) } else { 0 }));
    let mut new = arm;
    let pause = arm::Pause::new(regs, a.flags & 1 != 0);
    if a.flags & 0x40 == 0 {
        let f: extern "C" fn(i32) = core::mem::transmute(arm::to(a.f));
        f(sig);
    } else {
        let (addr, pid) = ((info.add(4) as *const u64).read(), info.add(4).read());
        let mut i = [0i32; 26];
        (i[0], i[2]) = (sig, *info.add(2));
        if fault { *(i.as_mut_ptr().add(6) as *mut u64) = addr; } else { (i[3], i[4], i[5]) = (pid, *info.add(5), *info.add(6)); }
        // `mcontext`: 16 byte sull'errore, poi i registri; in fondo quelli in virgola mobile, che non raccontiamo.
        let mut m = [0u64; 90];
        m[0] = if s == 11 { 14 } else { 0 };
        m[1] = if fault { addr } else { 0 };
        for (k, &o) in ORDER.iter().enumerate() { m[2 + k] = *regs.add(o as usize); }
        let mut u = [0u64; 8];
        u[0] = (mask_mac(*uc.add(37)) as u64) << 32;
        (u[5], u[6]) = match &mut new { Some(m) => (816, m.as_mut_ptr() as u64), _ => (712, m.as_mut_ptr() as u64) };
        let f: extern "C" fn(i32, *mut i32, *mut u64) = core::mem::transmute(arm::to(a.f));
        f(sig, i.as_mut_ptr(), u.as_mut_ptr());
        if arm.is_none() { for (k, &o) in ORDER.iter().enumerate() { regs.add(o as usize).write_volatile(m[2 + k]); } }
        *uc.add(37) = mask_linux((u[0] >> 32) as u32);
    }
    me().errno = errno;
    drop(pause);
    // Solo dopo un errore: altrove il segnale può essere arrivato a metà di un'istruzione.
    if let Some(m) = new.filter(|m| fault && Some(*m) != arm) { arm::resume(regs, &m); }
}

/// Un salto a una funzione Arm è un errore di memoria che ci serve sempre (`arm::fell`).
pub unsafe fn catch() { raw!(13, 11, &[on_signal as *const () as usize, 0x4C00_0004, restorer as *const () as usize, 0] as *const usize, 0, 8); }
pub unsafe fn first() {
    // Chi ci ha avviati può averci lasciato segnali da ignorare (`nohup`).
    for s in 1..32 {
        let l = to_linux(s);
        let mut old = [0usize; 4];
        if l != 0 { raw!(13, l, 0, old.as_mut_ptr(), 8); }
        ACTIONS[s as usize].f = old[0];
    }
}

/// Rimette lo stesso gestore di prima.
pub unsafe fn again(s: i32) { let a = ACTIONS[s as usize]; sigaction(s, &a, null_mut()); }

c! {
    fn __error() -> *mut i32 { &mut me().errno }
    fn sigaction(s: i32, new: *const Action, old: *mut Action) -> i32 {
        if !(1..32).contains(&s) || (matches!(s, 9 | 17) && !new.is_null()) { return fail(22); }
        if !old.is_null() { *old = ACTIONS[s as usize]; }
        if !new.is_null() {
            let n = *new;
            ACTIONS[s as usize] = n;
            let l = to_linux(s);
            if l == 0 { return 0; }
            let f = n.flags;
            let flags = 0x0400_0004 | (f & 1) << 27 | (f & 2) << 27 | (f & 4) << 29 | (f & 8) >> 3 | (f & 0x10) << 26 | (f & 0x20) >> 4;
            // Qualcuno aspetta un figlio con `kqueue`: il segnale ci serve comunque.
            let ours = n.f < 2 && s == 11 && arm::on() || n.f < 2 && s == 20 && net::KIDS.load(core::sync::atomic::Ordering::Relaxed) >= 0;
            let k: [usize; 4] = [if n.f < 2 && !ours { n.f } else { on_signal as *const () as usize }, flags as u32 as usize | (ours as usize) << 28, restorer as *const () as usize, mask_linux(n.mask) as usize];
            return call!(13, l, k.as_ptr(), 0, 8) as i32;
        }
        0
    }
    fn signal(s: i32, f: usize) -> usize {
        let mut old = Action { f: 0, mask: 0, flags: 0 };
        if sigaction(s, &Action { f, mask: 0, flags: 2 }, &mut old) < 0 { usize::MAX } else { old.f }
    }
    fn siginterrupt(s: i32, on: i32) -> i32 { let mut a = ACTIONS[s as usize & 31]; a.flags = a.flags & !2 | if on == 0 { 2 } else { 0 }; sigaction(s, &a, null_mut()) }
    fn sigprocmask(how: i32, new: *const u32, old: *mut u32) -> i32 {
        let (n, mut o) = (if new.is_null() { 0 } else { mask_linux(*new) }, 0u64);
        let r = call!(14, how - 1, if new.is_null() { null() } else { &n as *const u64 }, &mut o as *mut u64, 8) as i32;
        if !old.is_null() { *old = mask_mac(o); }
        r
    }
    fn pthread_sigmask(how: i32, new: *const u32, old: *mut u32) -> i32 { if sigprocmask(how, new, old) < 0 { me().errno } else { 0 } }
    fn sigpending(o: *mut u32) -> i32 { let mut m = 0u64; raw!(127, &mut m as *mut u64, 8); *o = mask_mac(m); 0 }
    fn sigsuspend(m: *const u32) -> i32 { let m = mask_linux(*m); call!(130, &m as *const u64, 8) as i32 }
    fn sigwait(m: *const u32, out: *mut i32) -> i32 {
        let m = mask_linux(*m);
        loop { let r = raw!(128, &m as *const u64, 0, 0, 8); if r > 0 { *out = to_mac(r as i32); return 0; } }
    }
    fn pause() -> i32 { call!(34) as i32 }
    fn sigemptyset(m: *mut u32) -> i32 { *m = 0; 0 }
    fn sigfillset(m: *mut u32) -> i32 { *m = !0; 0 }
    fn sigaddset(m: *mut u32, s: i32) -> i32 { *m |= 1 << (s - 1); 0 }
    fn sigdelset(m: *mut u32, s: i32) -> i32 { *m &= !(1 << (s - 1)); 0 }
    fn sigismember(m: *const u32, s: i32) -> i32 { (*m >> (s - 1) & 1) as i32 }
    // La struttura ha gli stessi campi in un altro ordine, e «spento» è un altro numero.
    fn sigaltstack(new: *const [usize; 3], old: *mut [usize; 3]) -> i32 {
        if arm::on() {
            let was = me().alt;
            if !old.is_null() { *old = if was[1] == 0 { [0, 0, 4] } else { [was[0], was[1], arm::aside() as usize] }; }
            if !new.is_null() { me().alt = if (*new)[2] & 4 != 0 { [0; 3] } else { *new }; }
            return 0;
        }
        let mut o = [0usize; 3];
        let n = if new.is_null() { [0; 3] } else { let n = *new; [n[0], if n[2] & 4 != 0 { 2 } else { 0 }, n[1].max(2048)] };
        let r = call!(131, if new.is_null() { null() } else { n.as_ptr() }, o.as_mut_ptr()) as i32;
        if !old.is_null() { *old = [o[0], o[2], if o[1] as u32 & 2 != 0 { 4 } else { o[1] & 1 }]; }
        r
    }
    fn kill(pid: i32, s: i32) -> i32 { call!(62, pid, to_linux(s)) as i32 }
    fn killpg(pid: i32, s: i32) -> i32 { kill(-pid, s) }
    fn raise(s: i32) -> i32 { call!(234, raw!(39), raw!(186), to_linux(s)) as i32 }
    fn pthread_kill(t: *mut thread::Thread, s: i32) -> i32 { let r = raw!(234, raw!(39), (*t).tid, to_linux(s)); if r < 0 { mac_errno(-r as i32) } else { 0 } }
    fn abort() -> ! {
        ACTIONS[6].f = if ACTIONS[6].f < 2 { 0 } else { ACTIONS[6].f };
        let un = 1u64 << 5;
        raw!(14, 1, &un as *const u64, 0, 8);
        raise(6);
        signal(6, 0);
        raise(6);
        quit(134)
    }
    fn alarm(s: u32) -> u32 { raw!(37, s) as u32 }
    fn setitimer(w: i32, new: *const u8, old: *mut u8) -> i32 { call!(38, w, new, old) as i32 }
    fn getitimer(w: i32, old: *mut u8) -> i32 { call!(36, w, old) as i32 }

    // Salti: rbx rbp r12-r15 rsp rip, e i segnali bloccati.
    #[unsafe(naked)]
    fn _setjmp(b: *mut u64) -> i32 {
        naked_asm!("mov [rdi], rbx", "mov [rdi+8], rbp", "mov [rdi+16], r12", "mov [rdi+24], r13", "mov [rdi+32], r14", "mov [rdi+40], r15",
            "lea rax, [rsp+8]", "mov [rdi+48], rax", "mov rax, [rsp]", "mov [rdi+56], rax", "xor eax, eax", "ret")
    }
    #[unsafe(naked)]
    fn _longjmp(b: *const u64, v: i32) {
        naked_asm!("mov rbx, [rdi]", "mov rbp, [rdi+8]", "mov r12, [rdi+16]", "mov r13, [rdi+24]", "mov r14, [rdi+32]", "mov r15, [rdi+40]",
            "mov eax, esi", "cmp eax, 1", "adc eax, 0", "mov rsp, [rdi+48]", "jmp [rdi+56]")
    }
    #[unsafe(naked)]
    fn sigsetjmp(b: *mut u64, save: i32) -> i32 { naked_asm!("push rdi", "call {}", "pop rdi", "jmp {}", sym keep, sym _setjmp) }
    #[unsafe(naked)]
    fn setjmp(b: *mut u64) -> i32 { naked_asm!("mov esi, 1", "jmp {}", sym sigsetjmp) }
    #[unsafe(naked)]
    fn siglongjmp(b: *const u64, v: i32) { naked_asm!("push rdi", "push rsi", "sub rsp, 8", "call {}", "add rsp, 8", "pop rsi", "pop rdi", "jmp {}", sym back, sym _longjmp) }
}
also! { "longjmp" siglongjmp; }
unsafe extern "C" fn keep(b: *mut u64, save: i32) {
    *b.add(8) = 0;
    if save != 0 { let mut m = 0u32; sigprocmask(1, null(), &mut m); *b.add(8) = 1 << 32 | m as u64; }
}
unsafe extern "C" fn back(b: *const u64) {
    if *b.add(8) != 0 { let m = *b.add(8) as u32; sigprocmask(3, &m, null_mut()); }
}
