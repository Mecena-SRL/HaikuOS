//! Thread, serrature e dati per thread. Il blocco del thread sta all'indirizzo `gs`, dove lo cercano i programmi del Mac.
use crate::sys::{fail, mac_errno};
use crate::*;
use alloc::vec::Vec;
use core::ptr::{null};
use core::sync::atomic::{AtomicU32, Ordering::*};

/// Posti per i dati dei thread: i primi 256 sono del sistema, 512 le chiavi del programma, poi le variabili `thread_local` dei moduli.
const KEYS: usize = 256;
pub const VARS: usize = 768;
const SLOTS: usize = 1024;

#[repr(C)]
pub struct Thread {
    /// Il posto 0 è l'indirizzo del blocco stesso; l'1 le pulizie di `pthread_cleanup_push`; il 6 è di Go.
    pub slots: [usize; SLOTS],
    pub errno: i32,
    /// Un segnale è arrivato a una funzione del programma: chi aspettava si deve fermare.
    pub called: bool,
    /// La pila per i segnali di un programma tradotto (`sigaltstack`): sta nella sua memoria, e noi restiamo sulla nostra.
    pub alt: [usize; 3],
    pub tid: i32,
    /// `pthread_cancel`: 1 chiesto, 2 rimandato, 4 il thread è in un'attesa che si può interrompere.
    halt: AtomicU32,
    detached: bool,
    main: bool,
    start: usize,
    arg: usize,
    ret: usize,
    /// Tutta la memoria del thread: stack, e questo blocco in cima.
    map: usize,
    len: usize,
    stack: usize,
    mask: u64,
    /// Da chiamare alla fine (`thread_local` con un distruttore).
    ends: Vec<(usize, usize)>,
    /// Gli oggetti da lasciare più tardi; uno zero dove comincia ogni gruppo.
    pub pool: Vec<usize>,
    name: [u8; 64],
    pub text: [u8; 256],
    pub token: *mut u8,
    pub tm: [u64; 7],
    /// Le eccezioni del C++ prese e non ancora finite, e quante sono in volo (`__cxa_get_globals`).
    pub caught: *mut cxx::Head,
    pub flying: u32,
    /// Il suo giro (`runloop.rs`) e la fila per cui lavora adesso (`gcd.rs`).
    pub run: usize,
    pub queue: usize,
    /// Il suo `NSThread`.
    pub object: usize,
    /// Per i programmi di Apple Silicon (`arm.rs`): il processore tradotto, da dove l'abbiamo richiamato, e la sua memoria.
    pub cpu: *mut a64::Cpu,
    pub level: *mut arm::Level,
    pub arm: (usize, usize),
}
impl Thread { pub fn room(&self) -> usize { if self.main { self.len } else { self.stack - self.map - 4096 } } }

pub fn me() -> &'static mut Thread {
    // SAFETY: `gs` è il blocco del thread da prima che giri altro.
    unsafe {
        let p: *mut Thread;
        asm!("mov {}, gs:[0]", out(reg) p, options(nostack, readonly, preserves_flags));
        &mut *p
    }
}

/// Serratura nostra: 0 libera, 1 presa, 2 presa e qualcuno aspetta.
pub struct Lock(AtomicU32);
impl Lock {
    pub const fn new() -> Lock {
        Lock(AtomicU32::new(0))
    }
    pub fn take(&self) {
        if self.0.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
            while self.0.swap(2, Acquire) != 0 { unsafe { wait(&self.0, 2, null()); } }
        }
    }
    pub fn try_take(&self) -> bool {
        self.0.compare_exchange(0, 1, Acquire, Relaxed).is_ok()
    }
    pub fn leave(&self) {
        if self.0.swap(0, Release) == 2 { unsafe { wake(&self.0, 1); } }
    }
}
/// Dorme finché `*a` vale `v`; dà l'errore di Linux, o 0.
pub unsafe fn wait(a: *const AtomicU32, v: u32, t: *const [i64; 2]) -> i32 {
    -raw!(202, a, 128, v, t) as i32
}
pub unsafe fn wake(a: *const AtomicU32, n: i32) -> isize {
    raw!(202, a, 129, n)
}

static mut MAIN: core::mem::MaybeUninit<Thread> = core::mem::MaybeUninit::zeroed();
/// Thread staccati, da liberare quando hanno finito, e quelli da ritrovare per numero.
static mut DEAD: Vec<*mut Thread> = Vec::new();
static LOCK: Lock = Lock::new();
static mut DTORS: [usize; VARS - KEYS] = [0; VARS - KEYS];

pub unsafe fn first(stack: usize) {
    let t = &mut *(&raw mut MAIN).cast::<Thread>();
    t.slots[0] = t as *mut _ as usize;
    (t.main, t.stack, t.len) = (true, stack + 0x1000 & !0xFFF, 8 << 20);
    raw!(158, 0x1001, t as *mut Thread);
    t.tid = raw!(186) as i32;
    core::ptr::write(&mut t.ends, Vec::new());
    core::ptr::write(&mut t.pool, Vec::new());
}

#[repr(C)]
pub struct Attr { sig: u64, size: usize, detached: u64, guard: usize }

unsafe extern "C" fn enter(t: *mut Thread) -> ! {
    raw!(158, 0x1001, t);
    raw!(14, 2, &(*t).mask as *const u64, 0, 8);
    let f: extern "C" fn(usize) -> usize = core::mem::transmute(arm::to((*t).start));
    pthread_exit(f((*t).arg))
}

/// `clone`: il figlio va a `enter` col suo stack.
#[unsafe(naked)]
unsafe extern "C" fn clone(flags: usize, stack: usize, tid: *mut i32, clear: *mut i32, t: *mut Thread) -> isize {
    naked_asm!("mov r10, rcx", "mov r9, r8", "xor r8d, r8d", "mov eax, 56", "syscall", "test eax, eax", "jz 2f", "ret", "2:", "xor ebp, ebp", "mov rdi, r9", "and rsp, -16", "call {}", "ud2", sym enter)
}

/// Libera i thread staccati che sono finiti.
unsafe fn sweep() {
    LOCK.take();
    let mut v = core::mem::take(&mut *&raw mut DEAD);
    LOCK.leave();
    v.retain(|&t| { let end = core::ptr::read_volatile(&(*t).tid) == 0; if end { raw!(11, (*t).map, (*t).len); } !end });
    LOCK.take();
    (*&raw mut DEAD).append(&mut v);
    LOCK.leave();
}

/// Fine del thread: distruttori dei `thread_local`, poi delle chiavi, che possono riempirsi di nuovo.
pub unsafe fn finish() {
    let t = me();
    objc::objc_autoreleasePoolPop(1);
    while let Some((f, a)) = t.ends.pop() { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(f))(a); }
    for _ in 0..4 {
        let mut any = false;
        for k in KEYS..VARS {
            let (v, d) = (core::mem::take(&mut t.slots[k]), DTORS[k - KEYS]);
            if v != 0 && d > 1 { any = true; core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(d))(v); }
        }
        if !any { break; }
    }
}

// Serrature del Mac: 8 byte che dicono di che tipo sono, poi spazio nostro.
#[repr(C)]
pub struct Mutex { sig: u64, lock: Lock, count: u32, owner: usize }
const NORMAL: u64 = 0x32AA_ABA7;
const CHECK: u64 = 0x32AA_ABA1;
const AGAIN: u64 = 0x32AA_ABA2;
#[repr(C)]
pub struct Cond { sig: u64, seq: AtomicU32 }
#[repr(C)]
pub struct Rw { sig: u64, n: AtomicU32 }
#[repr(C)]
pub struct Once { sig: u64, n: AtomicU32 }

unsafe fn sleep(c: *const Cond, m: *mut Mutex, t: *const [i64; 2]) -> i32 {
    let (s, n) = ((*c).seq.load(Relaxed), (*m).count);
    let me = (*m).owner;
    ((*m).count, (*m).owner) = (0, 0);
    (*m).lock.leave();
    let r = point(|| wait(&(*c).seq, s, t));
    (*m).lock.take();
    ((*m).count, (*m).owner) = (n, me);
    pthread_testcancel();
    if r == 110 { 60 } else { 0 }
}
/// Un'attesa che `pthread_cancel` interrompe; dopo, chi chiama guarda con `pthread_testcancel` se deve finire.
pub unsafe fn point<T: Default>(f: impl FnOnce() -> T) -> T {
    let old = me().halt.fetch_or(4, SeqCst);
    let r = if old & 3 == 1 { T::default() } else { f() };
    if old & 4 == 0 { me().halt.fetch_and(!4, SeqCst); }
    r
}
extern "C" fn nothing(_s: i32) {}
/// Quanto manca all'ora `t`.
unsafe fn left(t: *const [i64; 2]) -> [i64; 2] {
    let mut now = [0i64; 2];
    raw!(228, 0, now.as_mut_ptr());
    let d = ((*t)[0].saturating_sub(now[0])).saturating_mul(1_000_000_000).saturating_add((*t)[1] - now[1]).max(0);
    [d / 1_000_000_000, d % 1_000_000_000]
}

// Un semaforo è un numero su cui si aspetta quando è zero.
pub unsafe fn tally(n: u32) -> *mut AtomicU32 { let p = malloc::malloc(16) as *mut AtomicU32; p.write(AtomicU32::new(n)); p }
pub unsafe fn up(s: *mut AtomicU32) -> i64 { (*s).fetch_add(1, Release); (wake(s, 1) > 0) as i64 }
/// 49 se arriva prima l'ora `end`.
pub unsafe fn down(s: *mut AtomicU32, end: u64) -> i64 {
    loop {
        if (*s).try_update(Acquire, Relaxed, |n| n.checked_sub(1)).is_ok() { return 0; }
        let d = end.saturating_sub(time::nanos(1));
        if end != u64::MAX && d == 0 { return 49; }
        let t = [(d / 1_000_000_000) as i64, (d % 1_000_000_000) as i64];
        wait(s, 0, if end == u64::MAX { null() } else { &t });
    }
}

c! {
    fn pthread_self() -> *mut Thread { me() }
    fn pthread_equal(a: usize, b: usize) -> i32 { (a == b) as i32 }
    fn pthread_main_np() -> i32 { me().main as i32 }
    fn pthread_is_threaded_np() -> i32 { 1 }
    fn pthread_create(out: *mut *mut Thread, attr: *const Attr, f: usize, arg: usize) -> i32 {
        sweep();
        let stack = if attr.is_null() || (*attr).size == 0 { 512 << 10 } else { (*attr).size.max(16 << 10) };
        let len = (stack + 2 * 4096 + core::mem::size_of::<Thread>() + 4095) & !4095;
        let map = malloc::map(len) as usize;
        if map == 0 { return 35; }
        raw!(10, map, 4096, 0);
        // Lo stack finisce dove comincia questo blocco, a inizio pagina: V8 controlla che i suoi dati stiano tutti sotto quel punto.
        let t = (map + len - core::mem::size_of::<Thread>()) & !4095;
        let p = &mut *(t as *mut Thread);
        p.slots[0] = t;
        (p.start, p.arg, p.map, p.len, p.stack) = (f, arg, map, len, t);
        p.detached = !attr.is_null() && (*attr).detached == 2;
        p.tid = -1;
        core::ptr::write(&mut p.ends, Vec::new());
        core::ptr::write(&mut p.pool, Vec::new());
        // Nessun segnale finché il figlio non ha il suo `gs`.
        let all = !0u64;
        raw!(14, 0, &all as *const u64, &mut p.mask as *mut u64, 8);
        *out = p;
        if p.detached { LOCK.take(); (*&raw mut DEAD).push(p); LOCK.leave(); }
        let r = clone(0x35_0F00, t, &mut p.tid, &mut p.tid, p);
        raw!(14, 2, &p.mask as *const u64, 0, 8);
        if r < 0 { p.tid = 0; if !p.detached { raw!(11, map, len); } return 35; }
        0
    }
    fn pthread_exit(v: usize) -> ! {
        let t = me();
        t.halt.store(2, SeqCst);
        // Funzione, argomento, la prossima.
        while t.slots[1] != 0 { let h = *(t.slots[1] as *const [usize; 3]); t.slots[1] = h[2]; core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(h[0]))(h[1]); }
        finish();
        me().ret = v;
        arm::gone();
        raw!(60, 0);
        sys::quit(0)
    }
    fn pthread_join(t: *mut Thread, out: *mut usize) -> i32 {
        loop {
            let id = core::ptr::read_volatile(&(*t).tid);
            if id == 0 { break; }
            raw!(202, &raw const (*t).tid, 0, id, 0);
        }
        if !out.is_null() { *out = (*t).ret; }
        raw!(11, (*t).map, (*t).len);
        0
    }
    fn pthread_detach(t: *mut Thread) -> i32 { (*t).detached = true; LOCK.take(); (*&raw mut DEAD).push(t); LOCK.leave(); 0 }
    fn pthread_cancel(t: *mut Thread) -> i32 {
        // Un segnale che il Mac non ha, solo per svegliare: le attese finiscono a metà.
        let k = [nothing as *const () as usize, 0x0400_0000, sys::restorer as *const () as usize, 0];
        raw!(13, 40, k.as_ptr(), 0, 8);
        (*t).halt.fetch_or(1, SeqCst);
        // Se arriva appena prima dell'attesa va perso: si insiste finché il thread non ne è fuori.
        while (*t).halt.load(SeqCst) == 5 {
            raw!(234, raw!(39), core::ptr::read_volatile(&(*t).tid), 40);
            raw!(35, &[0u64, 50_000] as *const u64, 0);
        }
        0
    }
    fn pthread_setcancelstate(s: i32, o: *mut i32) -> i32 {
        let h = &me().halt;
        let old = if s == 0 { h.fetch_or(2, SeqCst) } else { h.fetch_and(!2, SeqCst) };
        if !o.is_null() { *o = (old & 2 == 0) as i32; }
        0
    }
    fn pthread_setcanceltype(_s: i32, o: *mut i32) -> i32 { if !o.is_null() { *o = 2; } 0 }
    fn pthread_testcancel() { if me().halt.load(Relaxed) & 3 == 1 { pthread_exit(1) } }
    fn pthread_threadid_np(t: *const Thread, o: *mut u64) -> i32 { *o = if t.is_null() { me().tid } else { (*t).tid } as u64; 0 }
    fn pthread_mach_thread_np(t: *const Thread) -> u32 { (*t).tid as u32 }
    fn pthread_setname_np(n: *const u8) -> i32 { put(me().name.as_mut_ptr(), 64, bytes(n)); raw!(157, 15, me().name.as_ptr()); 0 }
    fn pthread_getname_np(t: *const Thread, b: *mut u8, n: usize) -> i32 { put(b, n, bytes((*t).name.as_ptr())); 0 }
    fn pthread_get_stackaddr_np(t: *const Thread) -> usize { if arm::on() && core::ptr::eq(t, me()) { arm::cpu(); } if (*t).cpu.is_null() { (*t).stack } else { (*t).cpu as usize } }
    fn pthread_get_stacksize_np(t: *const Thread) -> usize { (*t).room() }
    fn pthread_setschedparam(_t: usize, _p: i32, _s: usize) -> i32 { 0 }
    fn pthread_getschedparam(_t: usize, p: *mut i32, s: *mut i32) -> i32 { (*p, *s) = (1, 31); 0 }
    fn pthread_set_qos_class_self_np(_q: u32, _p: i32) -> i32 { 0 }
    fn qos_class_self() -> u32 { 0x15 }
    fn pthread_atfork(a: usize, b: usize, c: usize) -> i32 { (*&raw mut proc::FORKS).push([a, b, c]); 0 }
    fn sched_yield() -> i32 { raw!(24) as i32 }
    fn pthread_yield_np() { raw!(24); }

    fn pthread_attr_init(a: *mut Attr) -> i32 { *a = Attr { sig: 0x5448_5241, size: 512 << 10, detached: 1, guard: 4096 }; 0 }
    fn pthread_attr_destroy(_a: *mut Attr) -> i32 { 0 }
    fn pthread_attr_setstacksize(a: *mut Attr, n: usize) -> i32 { if n < 16384 { return 22; } (*a).size = n; 0 }
    fn pthread_attr_getstacksize(a: *const Attr, n: *mut usize) -> i32 { *n = (*a).size; 0 }
    fn pthread_attr_setdetachstate(a: *mut Attr, d: i32) -> i32 { (*a).detached = d as u64; 0 }
    fn pthread_attr_getdetachstate(a: *const Attr, d: *mut i32) -> i32 { *d = (*a).detached as i32; 0 }
    fn pthread_attr_setguardsize(a: *mut Attr, n: usize) -> i32 { (*a).guard = n; 0 }
    fn pthread_attr_setscope(_a: usize, _s: i32) -> i32 { 0 }
    fn pthread_attr_setinheritsched(_a: usize, _s: i32) -> i32 { 0 }
    fn pthread_attr_setschedpolicy(_a: usize, _s: i32) -> i32 { 0 }
    fn pthread_attr_getschedpolicy(_a: usize, s: *mut i32) -> i32 { *s = 1; 0 }
    fn pthread_attr_setschedparam(_a: usize, _s: usize) -> i32 { 0 }
    fn pthread_attr_set_qos_class_np(_a: usize, _q: u32, _p: i32) -> i32 { 0 }

    fn pthread_key_create(k: *mut usize, d: usize) -> i32 {
        LOCK.take();
        // 1: presa, ma senza distruttore.
        let i = (*&raw const DTORS).iter().position(|&x| x == 0);
        if let Some(i) = i { DTORS[i] = d.max(1); *k = KEYS + i; }
        LOCK.leave();
        if i.is_some() { 0 } else { 35 }
    }
    fn pthread_key_delete(k: usize) -> i32 { if !(KEYS..VARS).contains(&k) { return 22; } DTORS[k - KEYS] = 0; me().slots[k] = 0; 0 }
    fn pthread_getspecific(k: usize) -> usize { me().slots.get(k).copied().unwrap_or(0) }
    fn pthread_setspecific(k: usize, v: usize) -> i32 { if !(KEYS..VARS).contains(&k) { return 22; } me().slots[k] = v; 0 }
    fn _tlv_atexit(f: usize, a: usize) { me().ends.push((f, a)); }

    fn pthread_mutexattr_init(a: *mut u64) -> i32 { (*a, *a.add(1)) = (0x4D54_5841, NORMAL); 0 }
    fn pthread_mutexattr_destroy(_a: *mut u64) -> i32 { 0 }
    fn pthread_mutexattr_settype(a: *mut u64, t: i32) -> i32 { *a.add(1) = match t { 0 | 3 => NORMAL, 1 => CHECK, 2 => AGAIN, _ => return 22 }; 0 }
    fn pthread_mutexattr_gettype(a: *const u64, t: *mut i32) -> i32 { *t = match *a.add(1) { CHECK => 1, AGAIN => 2, _ => 0 }; 0 }
    fn pthread_mutexattr_setpshared(_a: usize, s: i32) -> i32 { if s == 1 { 45 } else { 0 } }
    fn pthread_mutexattr_setprotocol(_a: usize, _p: i32) -> i32 { 0 }
    fn pthread_mutexattr_setpolicy_np(_a: usize, _p: i32) -> i32 { 0 }
    fn pthread_mutex_init(m: *mut Mutex, a: *const u64) -> i32 { *m = Mutex { sig: if a.is_null() { NORMAL } else { *a.add(1) }, lock: Lock::new(), count: 0, owner: 0 }; 0 }
    fn pthread_mutex_destroy(m: *mut Mutex) -> i32 { (*m).sig = 0; 0 }
    fn pthread_mutex_lock(m: *mut Mutex) -> i32 {
        let who = me() as *mut _ as usize;
        if (*m).owner == who {
            if (*m).sig == AGAIN { (*m).count += 1; return 0; }
            if (*m).sig == CHECK { return 11; }
        }
        (*m).lock.take();
        (*m).owner = who;
        0
    }
    fn pthread_mutex_trylock(m: *mut Mutex) -> i32 {
        let who = me() as *mut _ as usize;
        if (*m).owner == who && (*m).sig == AGAIN { (*m).count += 1; return 0; }
        if !(*m).lock.try_take() { return 16; }
        (*m).owner = who;
        0
    }
    fn pthread_mutex_unlock(m: *mut Mutex) -> i32 {
        if (*m).owner != me() as *mut _ as usize && (*m).sig != NORMAL { return 1; }
        if (*m).count > 0 { (*m).count -= 1; return 0; }
        (*m).owner = 0;
        (*m).lock.leave();
        0
    }

    fn pthread_condattr_init(_a: usize) -> i32 { 0 }
    fn pthread_condattr_destroy(_a: usize) -> i32 { 0 }
    fn pthread_condattr_setpshared(_a: usize, s: i32) -> i32 { if s == 1 { 45 } else { 0 } }
    fn pthread_cond_init(c: *mut Cond, _a: usize) -> i32 { *c = Cond { sig: 0x3CB0_B1BB, seq: AtomicU32::new(0) }; 0 }
    fn pthread_cond_destroy(_c: *mut Cond) -> i32 { 0 }
    fn pthread_cond_signal(c: *mut Cond) -> i32 { (*c).seq.fetch_add(1, Release); wake(&(*c).seq, 1); 0 }
    fn pthread_cond_broadcast(c: *mut Cond) -> i32 { (*c).seq.fetch_add(1, Release); wake(&(*c).seq, i32::MAX); 0 }
    fn pthread_cond_wait(c: *mut Cond, m: *mut Mutex) -> i32 { sleep(c, m, null()) }
    fn pthread_cond_timedwait_relative_np(c: *mut Cond, m: *mut Mutex, t: *const [i64; 2]) -> i32 { sleep(c, m, t) }
    fn pthread_cond_timedwait(c: *mut Cond, m: *mut Mutex, t: *const [i64; 2]) -> i32 { let l = left(t); if l == [0, 0] { return 60; } sleep(c, m, &l) }

    fn pthread_rwlockattr_init(_a: usize) -> i32 { 0 }
    fn pthread_rwlockattr_destroy(_a: usize) -> i32 { 0 }
    fn pthread_rwlock_init(l: *mut Rw, _a: usize) -> i32 { *l = Rw { sig: 0x2DA8_B3B4, n: AtomicU32::new(0) }; 0 }
    fn pthread_rwlock_destroy(_l: *mut Rw) -> i32 { 0 }
    // `MAX`: uno scrive; se no, quanti leggono.
    fn pthread_rwlock_tryrdlock(l: *mut Rw) -> i32 { if (*l).n.try_update(Acquire, Relaxed, |n| (n < u32::MAX - 1).then(|| n + 1)).is_ok() { 0 } else { 16 } }
    fn pthread_rwlock_trywrlock(l: *mut Rw) -> i32 { if (*l).n.compare_exchange(0, u32::MAX, Acquire, Relaxed).is_ok() { 0 } else { 16 } }
    fn pthread_rwlock_rdlock(l: *mut Rw) -> i32 { while pthread_rwlock_tryrdlock(l) != 0 { wait(&(*l).n, u32::MAX, null()); } 0 }
    fn pthread_rwlock_wrlock(l: *mut Rw) -> i32 { while pthread_rwlock_trywrlock(l) != 0 { let n = (*l).n.load(Relaxed); if n != 0 { wait(&(*l).n, n, null()); } } 0 }
    fn pthread_rwlock_unlock(l: *mut Rw) -> i32 {
        let free = if (*l).n.load(Relaxed) == u32::MAX { (*l).n.store(0, Release); true } else { (*l).n.fetch_sub(1, Release) == 1 };
        if free { wake(&(*l).n, i32::MAX); }
        0
    }
    fn pthread_once(o: *mut Once, f: extern "C" fn()) -> i32 {
        if (*o).n.load(Acquire) == 2 { return 0; }
        if (*o).n.compare_exchange(0, 1, Acquire, Acquire).is_ok() {
            arm::fun(f)();
            (*o).n.store(2, Release);
            wake(&(*o).n, i32::MAX);
        } else {
            while (*o).n.load(Acquire) == 1 { wait(&(*o).n, 1, null()); }
        }
        0
    }

    fn os_unfair_lock_lock(l: *const Lock) { (*l).take() }
    fn os_unfair_lock_trylock(l: *const Lock) -> bool { (*l).try_take() }
    fn os_unfair_lock_unlock(l: *const Lock) { (*l).leave() }
    fn os_unfair_lock_assert_owner(_l: usize) {}
    // Operazioni a 32 bit; il tempo è in microsecondi, 0 per sempre.
    fn __ulock_wait(op: u32, a: *const AtomicU32, v: u64, us: u32) -> i32 {
        let t = [us as i64 / 1_000_000, us as i64 % 1_000_000 * 1000];
        let r = wait(a, v as u32, if us == 0 { null() } else { &t });
        if r == 0 || r == 11 { return 0; }
        let e = mac_errno(r);
        if op & 0x0100_0000 != 0 { -e } else { fail(e) }
    }
    fn __ulock_wake(op: u32, a: *const AtomicU32, _v: u64) -> i32 {
        if wake(a, if op & 0x100 != 0 { i32::MAX } else { 1 }) > 0 { return 0; }
        if op & 0x0100_0000 != 0 { -2 } else { fail(2) }
    }
    fn os_sync_wait_on_address(a: *const AtomicU32, v: u64, _n: usize, _f: u32) -> i32 { wait(a, v as u32, null()); 0 }
    fn os_sync_wait_on_address_with_timeout(a: *const AtomicU32, v: u64, _n: usize, _f: u32, _c: u32, ns: u64) -> i32 {
        let t = [(ns / 1_000_000_000) as i64, (ns % 1_000_000_000) as i64];
        if wait(a, v as u32, &t) == 110 { fail(60) } else { 0 }
    }
    fn os_sync_wake_by_address_any(a: *const AtomicU32, _n: usize, _f: u32) -> i32 { if wake(a, 1) > 0 { 0 } else { fail(2) } }
    fn os_sync_wake_by_address_all(a: *const AtomicU32, _n: usize, _f: u32) -> i32 { if wake(a, i32::MAX) > 0 { 0 } else { fail(2) } }

    // Semafori di Grand Central Dispatch: un contatore. Il tempo è in nanosecondi dall'accensione.
    fn dispatch_time(from: u64, d: i64) -> u64 { if from == u64::MAX { from } else { (if from == 0 { time::nanos(1) } else { from }).saturating_add_signed(d) } }
    fn dispatch_once_f(o: *mut Once, a: usize, f: extern "C" fn(usize)) {
        // Il programma guarda da sé se il primo numero è tutto uno.
        let n = &*(o as *const AtomicU32);
        if n.compare_exchange(0, 1, Acquire, Acquire).is_ok() {
            arm::fun(f)(a);
            *(o as *mut i64) = -1;
            wake(n, i32::MAX);
        } else {
            while n.load(Acquire) == 1 { wait(n, 1, null()); }
        }
    }
    fn dispatch_once(o: *mut Once, b: *const usize) { dispatch_once_f(o, b as usize, core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(*b.add(2)))) }

// Semafori con un nome: valgono fra i thread di questo programma, non fra programmi diversi.
    fn sem_unlink(n: *const u8) -> i32 { NAMED_LOCK.take(); let gone = (*&raw mut NAMED).remove(&text(n)).is_some(); NAMED_LOCK.leave(); if gone { 0 } else { fail(2) } }
    fn sem_close(_s: usize) -> i32 { 0 }
    fn sem_init(_s: usize, _p: i32, _n: u32) -> i32 { fail(78) }
    fn sem_destroy(_s: usize) -> i32 { fail(78) }
    fn sem_getvalue(_s: usize, _o: usize) -> i32 { fail(78) }
    fn sem_post(s: *mut AtomicU32) -> i32 { up(s); 0 }
    fn sem_wait(s: *mut AtomicU32) -> i32 { while (*s).try_update(Acquire, Relaxed, |n| n.checked_sub(1)).is_err() { point(|| wait(s, 0, null())); pthread_testcancel(); } 0 }
    fn sem_trywait(s: *mut AtomicU32) -> i32 { if (*s).try_update(Acquire, Relaxed, |n| n.checked_sub(1)).is_ok() { 0 } else { fail(35) } }
}
static NAMED_LOCK: Lock = Lock::new();
static mut NAMED: alloc::collections::BTreeMap<alloc::string::String, usize> = alloc::collections::BTreeMap::new();
variadic! { sem_open 2 sem_open_with; }
unsafe extern "C" fn sem_open_with(n: *const u8, f: i32, va: fmt::Va) -> usize {
    let (name, n) = (text(n), if f & 0x200 != 0 { fmt::next(va); fmt::next(va) } else { 0 });
    NAMED_LOCK.take();
    let old = (*&raw const NAMED).get(&name).copied();
    let r = match old { Some(_) if f & 0xA00 == 0xA00 => Err(17), Some(s) => Ok(s), None if f & 0x200 == 0 => Err(2), None => { let s = tally(n as u32) as usize; (*&raw mut NAMED).insert(name, s); Ok(s) } };
    NAMED_LOCK.leave();
    r.unwrap_or_else(|e| fail(e) as usize)
}
also! { "os_unfair_lock_lock_with_options" os_unfair_lock_lock; }

/// `ucontext.h`: più pile nello stesso thread. I registri stanno nel posto che la struttura del Mac lascia al processore (dal byte 56).
#[unsafe(naked)]
pub unsafe extern "C" fn getcontext() {
    naked_asm!("mov [rdi+56], rbx", "mov [rdi+64], rbp", "mov [rdi+72], r12", "mov [rdi+80], r13", "mov [rdi+88], r14", "mov [rdi+96], r15",
        "lea rax, [rsp+8]", "mov [rdi+104], rax", "mov rax, [rsp]", "mov [rdi+112], rax", "xor eax, eax", "ret")
}
#[unsafe(naked)]
pub unsafe extern "C" fn setcontext() {
    naked_asm!("mov rbx, [rdi+56]", "mov rbp, [rdi+64]", "mov r12, [rdi+72]", "mov r13, [rdi+80]", "mov r14, [rdi+88]", "mov r15, [rdi+96]", "mov rsp, [rdi+104]", "xor eax, eax", "jmp qword ptr [rdi+112]")
}
#[unsafe(naked)]
pub unsafe extern "C" fn swapcontext() { naked_asm!("call {}", "add qword ptr [rdi+104], 8", "mov rax, [rsp]", "mov [rdi+112], rax", "mov rdi, rsi", "jmp {}", sym getcontext, sym setcontext) }
/// Dove comincia una pila nuova: gli argomenti sono lì sopra, `r12` è il contesto e `r13` la funzione.
#[unsafe(naked)]
unsafe extern "C" fn begin() { naked_asm!("pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop r8", "pop r9", "call r13", "mov rdi, [r12+32]", "test rdi, rdi", "jnz {}", "xor edi, edi", "call {}", sym setcontext, sym pthread_exit) }
unsafe extern "C" fn vmakecontext(u: *mut usize, f: usize, n: i32, va: *mut fmt::List) {
    if arm::on() { return arm::make_context(u.cast(), f, n, va); }
    let top = (*u.add(1) + *u.add(2) & !15) - 48;
    for i in 0..n.clamp(0, 6) as usize { *(top as *mut u64).add(i) = fmt::next(va); }
    (*u.add(9), *u.add(10), *u.add(13), *u.add(14)) = (u as usize, f, top, begin as *const () as usize);
}
variadic! { makecontext 3 vmakecontext; }
also! { "getcontext" getcontext; "setcontext" setcontext; "swapcontext" swapcontext; }
