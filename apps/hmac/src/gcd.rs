//! Grand Central Dispatch: lavori messi in fila, uno alla volta o insieme, su thread che aspettano (al massimo `TOP`). La fila principale la
//! svuota il thread principale nel suo giro (`runloop.rs`). Un thread in più guarda l'ora e i descrittori per i lavori rimandati.
use crate::objc::*;
use crate::thread::{me, Lock};
use crate::*;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ptr::null;
use core::sync::atomic::{AtomicU32, Ordering::*};

/// Una funzione col suo dato; un blocco è la sua funzione con sé stesso, e poi si lascia.
struct Job { run: usize, with: usize, block: bool, alone: bool, group: Ref, done: *mut AtomicU32 }
#[derive(Default)]
struct Queue { name: Vec<u8>, many: bool, jobs: VecDeque<Job>, busy: u32, alone: bool, paused: i32, marks: Vec<(usize, usize)>, class: i32 }
#[derive(Default)]
struct Group { left: isize, waits: AtomicU32, then: Vec<(Ref, usize, usize, bool)> }
#[derive(Default)]
struct Source { kind: usize, handle: usize, queue: Ref, on: usize, off: usize, with: usize, plain: bool, value: usize, seen: usize, paused: i32, dead: bool, next: u64, every: u64, sent: bool }

static LOCK: Lock = Lock::new();
/// Le file con qualcosa da fare; i thread, quanti aspettano; il numero che cambia quando c'è lavoro.
static mut READY: Vec<Ref> = Vec::new();
static mut THREADS: u32 = 0;
static mut IDLE: u32 = 0;
static NEWS: AtomicU32 = AtomicU32::new(0);
const TOP: u32 = 64;
/// Lavori rimandati (quando, dove, che cosa) e sorgenti vive; il campanello di chi le guarda.
static mut LATER: Vec<(u64, Ref, Job)> = Vec::new();
static mut ALIVE: Vec<Ref> = Vec::new();
static mut BELL: i32 = -1;

class! { OS_dispatch_object: NSObject; }
class! { OS_dispatch_queue: OS_dispatch_object, 1; }
class! { OS_dispatch_group: OS_dispatch_object, 1; }
class! { OS_dispatch_semaphore: OS_dispatch_object, 1; }
class! { OS_dispatch_source: OS_dispatch_object, 1; }
/// Le file fisse: la principale e le quattro di sistema.
#[repr(C)]
pub struct Set { front: Front, class: *const Class, state: usize }
unsafe impl Sync for Set {}
const fn set() -> Set { Set { front: Front { refs: core::sync::atomic::AtomicUsize::new(EVER), info: core::sync::atomic::AtomicUsize::new(0) }, class: &raw const OS_dispatch_queue.class, state: 0 } }
static mut MAIN: Set = set();
static mut GLOBAL: Set = set();
export!("_dispatch_main_q" => unsafe { &raw const MAIN.class });
export!("_dispatch_source_type_timer" => &raw const TYPES[0]); export!("_dispatch_source_type_data_add" => &raw const TYPES[1]); export!("_dispatch_source_type_data_or" => &raw const TYPES[2]); export!("_dispatch_source_type_read" => &raw const TYPES[3]); export!("_dispatch_source_type_write" => &raw const TYPES[4]);
export!("_dispatch_source_type_signal" => &raw const TYPES[5]); export!("_dispatch_source_type_proc" => &raw const TYPES[6]); export!("_dispatch_source_type_vnode" => &raw const TYPES[7]); export!("_dispatch_source_type_data_replace" => &raw const TYPES[8]);
static TYPES: [u64; 9] = [0; 9];
pub fn main_queue() -> Ref { &raw const MAIN as Ref + 16 }
fn global() -> Ref { let g = &raw const GLOBAL as Ref + 16; unsafe { queue(g).many = true; } g }
unsafe fn queue<'a>(q: Ref) -> &'a mut Queue { state(if q == 0 { &raw const GLOBAL as Ref + 16 } else { q }, 1) }

unsafe fn block(b: usize) -> Job { Job { run: (*(b as *const block::Block)).run, with: block::_Block_copy(b as *mut _) as usize, block: true, alone: false, group: 0, done: null::<AtomicU32>() as *mut _ } }
fn plain(f: usize, a: usize) -> Job { Job { run: f, with: a, block: false, alone: false, group: 0, done: null::<AtomicU32>() as *mut _ } }
unsafe fn execute(q: Ref, j: Job) {
    let (old, pool) = (core::mem::replace(&mut me().queue, q), objc_autoreleasePoolPush());
    core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(j.run))(j.with);
    objc_autoreleasePoolPop(pool);
    me().queue = old;
    if j.block { block::_Block_release(j.with as *mut _); }
    if j.group != 0 { dispatch_group_leave(j.group); objc_release(j.group); }
    if !j.done.is_null() { (*j.done).store(1, Release); thread::wake(j.done, 1); }
}
/// Mette in fila; se serve un thread, lo sveglia o lo crea.
unsafe fn push(q: Ref, j: Job) {
    let q = if q == 0 { global() } else { q };
    objc_retain(q);
    LOCK.take();
    queue(q).jobs.push_back(j);
    if q == main_queue() { LOCK.leave(); return runloop::ring_main(); }
    (*&raw mut READY).push(q);
    call_hands();
    LOCK.leave();
}
unsafe fn call_hands() {
    NEWS.fetch_add(1, Release);
    if IDLE > 0 { thread::wake(&NEWS, 1); } else if THREADS < TOP {
        THREADS += 1;
        spawn(hand);
    }
}
unsafe fn spawn(f: unsafe extern "C" fn(usize) -> usize) { let mut t = core::ptr::null_mut(); if thread::pthread_create(&mut t, null(), f as *const () as usize, 0) == 0 { thread::pthread_detach(t); } }
/// Il primo lavoro che si può cominciare (col lucchetto preso).
unsafe fn next() -> Option<(Ref, Job)> {
    let r = &mut *&raw mut READY;
    for i in 0..r.len() {
        let w = queue(r[i]);
        let free = w.paused <= 0 && !w.alone && (w.busy == 0 || w.many && !w.jobs.front().is_some_and(|j| j.alone));
        if !free { continue; }
        let q = r.remove(i);
        let Some(j) = w.jobs.pop_front() else { objc_release(q); return next(); };
        w.busy += 1;
        w.alone = j.alone;
        return Some((q, j));
    }
    None
}
unsafe extern "C" fn hand(_a: usize) -> usize {
    loop {
        LOCK.take();
        if let Some((q, j)) = next() {
            LOCK.leave();
            execute(q, j);
            LOCK.take();
            let w = queue(q);
            w.busy -= 1;
            w.alone = false;
            let more = !w.jobs.is_empty();
            if more { call_hands(); }
            LOCK.leave();
            objc_release(q);
            continue;
        }
        let n = NEWS.load(Acquire);
        IDLE += 1;
        LOCK.leave();
        thread::wait(&NEWS, n, null());
        LOCK.take();
        IDLE -= 1;
        LOCK.leave();
    }
}
/// Quanti lavori del gruppo mancano; e se la fila ne fa più di uno insieme.
pub unsafe fn left(g: Ref) -> usize { state::<Group>(g, 1).left.max(0) as usize }
pub unsafe fn wide(q: Ref, many: bool) { queue(q).many = many; }
pub unsafe fn waiting() -> bool { !queue(main_queue()).jobs.is_empty() }
/// Il thread principale fa i lavori della sua fila arrivati finora.
pub unsafe fn drain_main() -> bool {
    LOCK.take();
    let v = core::mem::take(&mut queue(main_queue()).jobs);
    LOCK.leave();
    let any = !v.is_empty();
    for j in v { execute(main_queue(), j); objc_release(main_queue()); }
    any
}
unsafe fn sync(q: Ref, mut j: Job) {
    let q = if q == 0 { global() } else { q };
    let w = queue(q);
    if q != main_queue() {
        LOCK.take();
        let free = w.paused <= 0 && w.jobs.is_empty() && !w.alone && (w.busy == 0 || w.many && !j.alone);
        if free { w.busy += 1; w.alone = j.alone; }
        LOCK.leave();
        if free {
            execute(q, j);
            LOCK.take();
            w.busy -= 1;
            w.alone = false;
            if !w.jobs.is_empty() { call_hands(); }
            LOCK.leave();
            return;
        }
    } else if thread::pthread_main_np() != 0 { return execute(q, j); }
    let done = AtomicU32::new(0);
    j.done = &raw const done as *mut _;
    push(q, j);
    while done.load(Acquire) == 0 { thread::wait(&done, 0, null()); }
}
unsafe fn later(at: u64, q: Ref, j: Job) { LOCK.take(); (*&raw mut LATER).push((at, objc_retain(q), j)); watcher(); LOCK.leave(); }
/// Sveglia chi guarda l'ora (col lucchetto preso).
unsafe fn watcher() { if BELL < 0 { BELL = raw!(290, 0, 0x80800) as i32; spawn(watch); } raw!(1, BELL, &1u64 as *const u64, 8); }
unsafe extern "C" fn watch(_a: usize) -> usize {
    loop {
        LOCK.take();
        let now = time::nanos(1);
        let (due, wait): (Vec<_>, Vec<_>) = core::mem::take(&mut *&raw mut LATER).into_iter().partition(|l| l.0 <= now);
        LATER = wait;
        let mut first = (*&raw const LATER).iter().map(|l| l.0).min().unwrap_or(u64::MAX);
        let (mut fds, mut who, mut fire): (Vec<[i32; 2]>, Vec<Ref>, Vec<Ref>) = (alloc::vec![[BELL, 1]], Vec::new(), Vec::new());
        for &r in &*&raw const ALIVE {
            let s = state::<Source>(r, 1);
            if s.paused > 0 || s.dead { continue; }
            match s.kind {
                0 if s.next <= now => { s.value += 1; if s.every == 0 || s.every == u64::MAX { s.next = u64::MAX; } else { s.next += s.every * (1 + (now - s.next) / s.every); } fire.push(objc_retain(r)); first = first.min(s.next); }
                0 => first = first.min(s.next),
                3 | 4 if !s.sent => { fds.push([s.handle as i32, if s.kind == 3 { 1 } else { 4 }]); who.push(objc_retain(r)); }
                _ => {}
            }
        }
        LOCK.leave();
        for (_, q, j) in due { push(q, j); objc_release(q); }
        for r in fire { notify(r); objc_release(r); }
        let ms = if first == u64::MAX { -1 } else { (first.saturating_sub(time::nanos(1)) / 1_000_000 + 1).min(1 << 30) as i32 };
        raw!(7, fds.as_mut_ptr(), fds.len(), ms);
        if fds[0][1] >> 16 != 0 { raw!(0, BELL, &mut 0u64 as *mut u64, 8); }
        for (i, r) in who.into_iter().enumerate() {
            if fds[i + 1][1] >> 16 != 0 { let s = state::<Source>(r, 1); let mut n = 0i32; raw!(16, s.handle, 0x541B, &mut n as *mut i32); s.value = if s.kind == 3 { n as usize } else { 1 }; s.sent = true; notify(r); }
            objc_release(r);
        }
    }
}
/// Dice alla sorgente che è successo qualcosa, sulla sua fila.
unsafe fn notify(r: Ref) {
    unsafe extern "C" fn go(r: Ref) {
        let s = state::<Source>(r, 1);
        LOCK.take();
        s.seen = core::mem::take(&mut s.value);
        LOCK.leave();
        if s.on != 0 && !s.dead && (s.seen != 0 || s.kind > 2) { one(s, s.on); }
        LOCK.take();
        s.sent = false;
        if s.kind == 3 || s.kind == 4 { watcher(); }
        LOCK.leave();
        objc_release(r);
    }
    if state::<Source>(r, 1).on != 0 { objc_retain(r); push(state::<Source>(r, 1).queue, plain(go as *const () as usize, r)); }
}
unsafe fn one(s: &Source, f: usize) { if s.plain { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(f))(s.with) } else { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to((*(f as *const block::Block)).run))(f) } }

c! {
    fn dispatch_queue_create(n: *const u8, how: usize) -> Ref { let q = make(&raw const OS_dispatch_queue.class as *mut _, 0); let w = queue(q); w.name = if n.is_null() { Vec::new() } else { [bytes(n), b"\0"].concat() }; w.many = how != 0; q }
    fn dispatch_queue_create_with_target(n: *const u8, how: usize, _t: Ref) -> Ref { dispatch_queue_create(n, how) }
    fn dispatch_get_global_queue(_p: isize, _f: usize) -> Ref { global() }
    fn dispatch_get_current_queue() -> Ref { if me().queue != 0 { me().queue } else if thread::pthread_main_np() != 0 { main_queue() } else { global() } }
    fn dispatch_queue_get_label(q: Ref) -> *const u8 { let q = if q == 0 { dispatch_get_current_queue() } else { q }; if q == main_queue() { return c"com.apple.main-thread".as_ptr().cast(); } let n = &queue(q).name; if n.is_empty() { c"".as_ptr().cast() } else { n.as_ptr() } }
    fn dispatch_queue_get_qos_class(q: Ref, _r: *mut i32) -> i32 { queue(q).class }
    fn dispatch_queue_attr_make_with_qos_class(a: usize, _c: i32, _r: i32) -> usize { a }
    fn dispatch_queue_attr_make_with_autorelease_frequency(a: usize, _f: usize) -> usize { a }
    fn dispatch_queue_attr_make_initially_inactive(a: usize) -> usize { a }
    fn dispatch_set_target_queue(_o: Ref, _q: Ref) {}
    fn dispatch_activate(o: Ref) { dispatch_resume(o) }
    fn dispatch_queue_set_specific(q: Ref, k: usize, v: usize, _d: usize) { let m = &mut queue(q).marks; m.retain(|e| e.0 != k); m.push((k, v)); }
    fn dispatch_queue_get_specific(q: Ref, k: usize) -> usize { queue(q).marks.iter().find(|e| e.0 == k).map_or(0, |e| e.1) }
    fn dispatch_get_specific(k: usize) -> usize { dispatch_queue_get_specific(dispatch_get_current_queue(), k) }
    fn dispatch_assert_queue(_q: Ref) {}
    fn dispatch_assert_queue_not(_q: Ref) {}

    fn dispatch_async(q: Ref, b: usize) { push(q, block(b)) }
    fn dispatch_async_f(q: Ref, a: usize, f: usize) { push(q, plain(f, a)) }
    fn dispatch_sync(q: Ref, b: usize) { sync(q, block(b)) }
    fn dispatch_sync_f(q: Ref, a: usize, f: usize) { sync(q, plain(f, a)) }
    fn dispatch_barrier_async(q: Ref, b: usize) { push(q, Job { alone: true, ..block(b) }) }
    fn dispatch_barrier_sync(q: Ref, b: usize) { sync(q, Job { alone: true, ..block(b) }) }
    fn dispatch_after(at: u64, q: Ref, b: usize) { later(at, q, block(b)) }
    fn dispatch_after_f(at: u64, q: Ref, a: usize, f: usize) { later(at, q, plain(f, a)) }
    fn dispatch_apply(n: usize, _q: Ref, b: usize) { let f = (*(b as *const block::Block)).run; for i in 0..n { core::mem::transmute::<usize, extern "C" fn(usize, usize)>(arm::to(f))(b, i); } }
    fn dispatch_apply_f(n: usize, _q: Ref, a: usize, f: usize) { for i in 0..n { core::mem::transmute::<usize, extern "C" fn(usize, usize)>(arm::to(f))(a, i); } }
    fn dispatch_main() -> ! { loop { runloop::run(runloop::CFRunLoopGetCurrent(), "kCFRunLoopDefaultMode", f64::MAX, false); } }

    fn dispatch_group_create() -> Ref { make(&raw const OS_dispatch_group.class as *mut _, 0) }
    fn dispatch_group_enter(g: Ref) { LOCK.take(); state::<Group>(g, 1).left += 1; LOCK.leave(); }
    fn dispatch_group_leave(g: Ref) {
        LOCK.take();
        let s = state::<Group>(g, 1);
        s.left -= 1;
        let v = if s.left == 0 { s.waits.fetch_add(1, Release); core::mem::take(&mut s.then) } else { Vec::new() };
        LOCK.leave();
        if s.left == 0 { thread::wake(&s.waits, i32::MAX); }
        for (q, f, a, b) in v { push(q, Job { block: b, ..plain(f, a) }); }
    }
    fn dispatch_group_wait(g: Ref, end: u64) -> isize {
        let s = state::<Group>(g, 1);
        loop {
            let n = s.waits.load(Acquire);
            if s.left == 0 { return 0; }
            if end == u64::MAX { thread::wait(&s.waits, n, null()); continue; }
            let left = end.saturating_sub(time::nanos(1));
            if left == 0 { return 49; }
            thread::wait(&s.waits, n, &[(left / 1_000_000_000) as i64, (left % 1_000_000_000) as i64]);
        }
    }
    fn dispatch_group_async(g: Ref, q: Ref, b: usize) { dispatch_group_enter(g); push(q, Job { group: objc_retain(g), ..block(b) }) }
    fn dispatch_group_async_f(g: Ref, q: Ref, a: usize, f: usize) { dispatch_group_enter(g); push(q, Job { group: objc_retain(g), ..plain(f, a) }) }
    fn dispatch_group_notify(g: Ref, q: Ref, b: usize) { let j = block(b); if state::<Group>(g, 1).left == 0 { return push(q, j); } LOCK.take(); state::<Group>(g, 1).then.push((q, j.run, j.with, true)); LOCK.leave(); }

    fn dispatch_semaphore_create(n: i64) -> Ref { let s = make(&raw const OS_dispatch_semaphore.class as *mut _, 0); *((s + 8) as *mut u32) = n as u32; s }
    fn dispatch_semaphore_signal(s: Ref) -> i64 { thread::up((s + 8) as *mut _) }
    fn dispatch_semaphore_wait(s: Ref, end: u64) -> i64 { thread::down((s + 8) as *mut _, end) }
    fn dispatch_retain(o: Ref) -> Ref { objc_retain(o) }
    fn dispatch_release(o: Ref) { objc_release(o) }
    // I dati in fila sono gli stessi di CoreFoundation, in un pezzo solo.
    fn dispatch_data_create(p: *const u8, n: usize, _q: Ref, free: usize) -> Ref { let r = cf::made(cf::Body::Data(if n == 0 { Vec::new() } else { core::slice::from_raw_parts(p, n).to_vec() })); if free != 0 { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to((*(free as *const block::Block)).run))(free); } r }
    fn dispatch_data_get_size(d: Ref) -> usize { cf::CFDataGetLength(d) as usize }
    fn dispatch_data_create_map(d: Ref, p: *mut *const u8, n: *mut usize) -> Ref { if !p.is_null() { *p = cf::CFDataGetBytePtr(d); } if !n.is_null() { *n = cf::CFDataGetLength(d) as usize; } objc_retain(d) }

    fn dispatch_source_create(kind: usize, handle: usize, _mask: usize, q: Ref) -> Ref { let r = make(&raw const OS_dispatch_source.class as *mut _, 0); *state::<Source>(r, 1) = Source { kind: (kind - &raw const TYPES as usize) / 8, handle, queue: if q == 0 { global() } else { objc_retain(q) }, paused: 1, next: u64::MAX, ..Source::default() }; r }
    fn dispatch_source_set_event_handler(r: Ref, b: usize) { let s = state::<Source>(r, 1); (s.on, s.plain) = (block::_Block_copy(b as *mut _) as usize, false); }
    fn dispatch_source_set_event_handler_f(r: Ref, f: usize) { let s = state::<Source>(r, 1); (s.on, s.plain) = (f, true); }
    fn dispatch_source_set_cancel_handler(r: Ref, b: usize) { state::<Source>(r, 1).off = block::_Block_copy(b as *mut _) as usize; }
    fn dispatch_source_set_cancel_handler_f(r: Ref, f: usize) { let s = state::<Source>(r, 1); (s.off, s.plain) = (f, true); }
    fn dispatch_set_context(r: Ref, a: usize) { if is_kind(r, &OS_dispatch_source.class) { state::<Source>(r, 1).with = a; } }
    fn dispatch_get_context(r: Ref) -> usize { if is_kind(r, &OS_dispatch_source.class) { state::<Source>(r, 1).with } else { 0 } }
    fn dispatch_set_finalizer_f(_r: Ref, _f: usize) {}
    fn dispatch_source_set_timer(r: Ref, at: u64, every: u64, _slack: u64) { LOCK.take(); let s = state::<Source>(r, 1); (s.next, s.every) = (if at == 0 { time::nanos(1) } else { at }, every); watcher(); LOCK.leave(); }
    fn dispatch_source_get_data(r: Ref) -> usize { state::<Source>(r, 1).seen }
    fn dispatch_source_get_handle(r: Ref) -> usize { state::<Source>(r, 1).handle }
    fn dispatch_source_merge_data(r: Ref, v: usize) { LOCK.take(); let s = state::<Source>(r, 1); match s.kind { 2 => s.value |= v, 8 => s.value = v, _ => s.value += v } let go = s.paused <= 0; LOCK.leave(); if go { notify(r); } }
    fn dispatch_source_cancel(r: Ref) { let s = state::<Source>(r, 1); if core::mem::replace(&mut s.dead, true) { return; } LOCK.take(); let v = &mut *&raw mut ALIVE; let had = v.contains(&r); v.retain(|&x| x != r); LOCK.leave(); if s.off != 0 { push(s.queue, if s.plain { plain(s.off, s.with) } else { block(s.off) }); } if had { objc_release(r); } }
    fn dispatch_source_testcancel(r: Ref) -> isize { state::<Source>(r, 1).dead as isize }
    fn dispatch_suspend(o: Ref) { LOCK.take(); if is_kind(o, &OS_dispatch_source.class) { state::<Source>(o, 1).paused += 1; } else { queue(o).paused += 1; } LOCK.leave(); }
    fn dispatch_resume(o: Ref) {
        LOCK.take();
        if is_kind(o, &OS_dispatch_source.class) {
            let s = state::<Source>(o, 1);
            s.paused -= 1;
            let v = &mut *&raw mut ALIVE;
            if !s.dead && !v.contains(&o) { v.push(objc_retain(o)); }
            if s.kind < 1 || s.kind > 2 { watcher(); }
            let late = s.value != 0;
            LOCK.leave();
            if late { notify(o); }
            return;
        }
        if queue(o).paused > 0 { queue(o).paused -= 1; }
        call_hands();
        LOCK.leave();
    }
    fn dispatch_block_create(_f: usize, b: usize) -> usize { block::_Block_copy(b as *mut _) as usize }
    fn dispatch_walltime(_t: usize, d: i64) -> u64 { time::nanos(1).saturating_add_signed(d) }
}
also! { "_dispatch_queue_attr_concurrent" &raw const CONCURRENT; }
static CONCURRENT: u64 = 0;
