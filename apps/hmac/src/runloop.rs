//! Il giro di un thread che aspetta (`CFRunLoop`): sorgenti, orologi, chi vuole sapere quando si dorme, socket, e il lavoro mandato al thread
//! principale (`gcd.rs`). Dorme in una `poll` sola; chi vuole svegliarlo scrive nel suo campanello.
use crate::cf::{self, held, made, string, Body, CFAbsoluteTimeGetCurrent, CFRelease};
use crate::objc::{objc_autoreleasePoolPop, objc_autoreleasePoolPush};
use crate::thread::{me, Lock};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

type Ref = usize;
/// Chi chiamare: una funzione col suo dato, un blocco, o un messaggio a un oggetto (`NSTimer`).
pub enum Call { Fn(usize, usize), Block(usize), Send(Ref, usize, Ref), Perform(Ref, usize, Ref) }
pub enum Item { Loop(Loop), Source(Source), Timer(Timer), Watch(Watch), Socket(Socket) }
#[derive(Default)]
pub struct Loop { all: Vec<(String, Ref)>, common: Vec<String>, jobs: Vec<(String, usize)>, bell: i32, stop: bool, asleep: bool, mode: Vec<String> }
/// Il contesto è quello che il programma ha dato: `info`, `release`, e le tre funzioni `schedule`, `cancel`, `perform`.
pub struct Source { order: isize, info: usize, free: usize, go: [usize; 3], rung: bool, live: bool }
pub struct Timer { pub next: f64, pub every: f64, pub call: Call, free: usize, pub live: bool, pub slack: f64 }
pub struct Watch { when: usize, again: bool, call: Call, free: usize, live: bool }
pub struct Socket { fd: i32, kinds: usize, on: usize, flags: usize, call: usize, info: usize, live: bool }

static LOCK: Lock = Lock::new();
static mut MAIN: Ref = 0;
/// Descrittori del sistema guardati dal thread principale: la finestra, per esempio.
pub static mut EXTRA: Vec<(i32, extern "C" fn())> = Vec::new();
/// Quello che il programma con le finestre fa prima che il thread principale dorma (`app.rs`); e se è arrivato un fatto per chi ne aspetta uno.
pub static mut IDLE: Option<unsafe fn()> = None;
static HURRY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub unsafe fn hurry() { HURRY.store(true, core::sync::atomic::Ordering::SeqCst); ring_main(); }
const COMMON: &str = "kCFRunLoopCommonModes";
cf::names! { kCFRunLoopDefaultMode "kCFRunLoopDefaultMode"; NSDefaultRunLoopMode "kCFRunLoopDefaultMode"; kCFRunLoopCommonModes "kCFRunLoopCommonModes"; NSRunLoopCommonModes "kCFRunLoopCommonModes"; NSModalPanelRunLoopMode "NSModalPanelRunLoopMode"; NSEventTrackingRunLoopMode "NSEventTrackingRunLoopMode"; }

pub unsafe fn item<'a>(r: Ref) -> Option<&'a mut Item> { match cf::body(r) { Body::Run(i) => Some(&mut **i), _ => None } }
macro_rules! get { ($r:expr, $k:ident) => { match item($r) { Some(Item::$k(x)) => Some(x), _ => None } } }
pub unsafe fn timer<'a>(r: Ref) -> Option<&'a mut Timer> { get!(r, Timer) }
fn new(i: Item) -> Ref { made(Body::Run(alloc::boxed::Box::new(i))) }
unsafe fn loop_of<'a>(r: Ref) -> &'a mut Loop { match get!(r, Loop) { Some(l) => l, None => match get!(CFRunLoopGetCurrent(), Loop) { Some(l) => l, None => unreachable!() } } }
unsafe fn call(c: &Call, who: Ref, a: usize) {
    match *c {
        Call::Fn(f, i) if a == 0 => core::mem::transmute::<usize, extern "C" fn(Ref, usize)>(arm::to(f))(who, i),
        Call::Fn(f, i) => core::mem::transmute::<usize, extern "C" fn(Ref, usize, usize)>(arm::to(f))(who, a, i),
        Call::Block(b) => core::mem::transmute::<usize, extern "C" fn(usize, Ref, usize)>(arm::to((*(b as *const block::Block)).run))(b, who, a),
        Call::Send(o, s, _) => core::mem::transmute::<*const (), extern "C" fn(Ref, usize, Ref)>(objc::objc_msgSend as *const ())(o, s, who),
        Call::Perform(o, s, a) => core::mem::transmute::<*const (), extern "C" fn(Ref, usize, Ref)>(objc::objc_msgSend as *const ())(o, s, a),
    }
}
unsafe fn lose(c: &Call, free: usize) { match *c { Call::Fn(_, i) => if free != 0 { one(free, i) }, Call::Block(b) => block::_Block_release(b as *mut _), Call::Send(o, _, i) | Call::Perform(o, _, i) => { CFRelease(o); CFRelease(i); } } }
unsafe fn one(f: usize, a: usize) { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to(f))(a) }
/// `version, info, retain, release, …`: il dato, tenuto, e come lasciarlo.
unsafe fn context(c: *const usize) -> (usize, usize) { if c.is_null() { return (0, 0); } let i = *c.add(1); if *c.add(2) != 0 { core::mem::transmute::<usize, extern "C" fn(usize) -> usize>(arm::to(*c.add(2)))(i); } (i, *c.add(3)) }
pub fn on_timer(next: f64, every: f64, call: Call, free: usize) -> Ref { new(Item::Timer(Timer { next, every, call, free, live: true, slack: 0.0 })) }
pub unsafe fn fire(r: Ref) { held(r); if let Some(t) = timer(r).filter(|t| t.live) { call(&t.call, r, 0); if t.every == 0.0 { CFRunLoopTimerInvalidate(r); } } CFRelease(r) }
/// Toglie i messaggi rimandati a `o`: tutti, o solo quelli con quel nome e quell'argomento.
pub unsafe fn cancel(l: Ref, o: Ref, s: usize, a: Option<Ref>) {
    let hits: Vec<Ref> = loop_of(l).all.iter().map(|e| e.1).filter(|&r| timer(r).is_some_and(|t| matches!(t.call, Call::Perform(p, q, b) if p == o && (s == 0 || q == s) && a.is_none_or(|a| a == b || a != 0 && b != 0 && cf::CFEqual(a, b) != 0)))).collect();
    for r in hits { if let Some(t) = timer(r) { t.live = false; } cut(l, r, None); }
}
/// Un oggetto di qui muore.
pub unsafe fn empty(i: &mut Item) {
    match i {
        Item::Loop(l) => { for (_, r) in core::mem::take(&mut l.all) { CFRelease(r); } raw!(3, l.bell); }
        Item::Source(s) => if s.free != 0 { one(s.free, s.info) },
        Item::Timer(t) => lose(&t.call, t.free), Item::Watch(w) => lose(&w.call, w.free), Item::Socket(_) => {}
    }
}
pub fn kind(i: &Item) -> usize { match i { Item::Loop(_) => 110, Item::Source(_) => 111, Item::Timer(_) => 112, Item::Watch(_) => 113, Item::Socket(_) => 114 } }
/// La sua classe, vista da Objective-C.
pub fn class(i: &Item) -> &'static objc::Pair { match i { Item::Loop(_) => &notes::NSRunLoop, Item::Timer(_) => &notes::NSTimer, _ => &objc::NSObject } }

unsafe fn put(l: Ref, r: Ref, mode: Ref) { let (l, m) = (loop_of(l), string(mode)); LOCK.take(); if !l.all.iter().any(|e| e.1 == r && e.0 == m) { l.all.push((m, held(r))); } LOCK.leave(); ring(l); }
unsafe fn cut(l: Ref, r: Ref, mode: Option<String>) {
    let l = loop_of(l);
    LOCK.take();
    let (gone, stay): (Vec<_>, Vec<_>) = core::mem::take(&mut l.all).into_iter().partition(|e| e.1 == r && mode.as_ref().is_none_or(|m| *m == e.0));
    l.all = stay;
    LOCK.leave();
    for e in gone { CFRelease(e.1); }
}
unsafe fn has(l: Ref, r: Ref, mode: Ref) -> bool { let m = string(mode); loop_of(l).all.iter().any(|e| e.1 == r && (e.0 == m || e.0 == COMMON)) }
unsafe fn ring(l: &Loop) { raw!(1, l.bell, &1u64 as *const u64, 8); }
/// C'è lavoro per il thread principale.
pub unsafe fn ring_main() { if MAIN != 0 { ring(loop_of(MAIN)); } }

/// Quelli di un modo, tenuti finché si guardano.
unsafe fn members(l: &Loop, mode: &str) -> Vec<Ref> {
    LOCK.take();
    let common = l.common.iter().any(|m| m == mode);
    let v: Vec<Ref> = l.all.iter().filter(|e| e.0 == mode || common && e.0 == COMMON).map(|e| held(e.1)).collect();
    LOCK.leave();
    v
}
unsafe fn tell(l: &Loop, mode: &str, what: usize) {
    for r in members(l, mode) {
        if let Some(w) = get!(r, Watch).filter(|w| w.live && w.when & what != 0) { if !w.again { w.live = false; } call(&w.call, r, what); }
        CFRelease(r);
    }
}
unsafe fn jobs(l: &mut Loop, mode: &str) -> bool {
    LOCK.take();
    let common = l.common.iter().any(|m| m == mode);
    let (now, later): (Vec<_>, Vec<_>) = core::mem::take(&mut l.jobs).into_iter().partition(|j| j.0 == mode || common && j.0 == COMMON);
    l.jobs = later;
    LOCK.leave();
    let any = !now.is_empty();
    for (_, b) in now { one((*(b as *const block::Block)).run, b); block::_Block_release(b as *mut _); }
    any
}
/// Un giro in un modo, fino a `until`. Risponde 1 se non c'era niente, 2 fermato, 3 tempo finito, 4 una sorgente ha lavorato.
pub unsafe fn run(me_loop: Ref, mode: &str, until: f64, once: bool) -> i32 {
    let l = loop_of(me_loop);
    let main = me_loop == MAIN;
    let alive = |l: &Loop| {
        let v = members(l, mode);
        let n = v.iter().filter(|&&r| get!(r, Watch).is_none()).count();
        v.into_iter().for_each(|r| CFRelease(r));
        // Il principale aspetta sempre: chiunque può mandargli un lavoro.
        main || n > 0 || !l.jobs.is_empty()
    };
    if !alive(l) { return 1; }
    l.stop = false;
    l.mode.push(mode.into());
    tell(l, mode, 1);
    let r = loop {
        let pool = objc_autoreleasePoolPush();
        tell(l, mode, 2);
        tell(l, mode, 4);
        let mut did = jobs(l, mode);
        for r in members(l, mode) {
            if let Some(s) = get!(r, Source).filter(|s| s.live && s.rung) { s.rung = false; one(s.go[2], s.info); did = true; }
            CFRelease(r);
        }
        if did { jobs(l, mode); }
        // Che cosa può svegliarlo: il campanello, i socket, la finestra, il primo orologio.
        let v = members(l, mode);
        let mut fds: Vec<[i32; 2]> = alloc::vec![[l.bell, 1]];
        let mut who: Vec<Ref> = Vec::new();
        let mut first = until;
        for &r in &v {
            match item(r) { Some(Item::Socket(s)) if s.live && s.on != 0 => { fds.push([s.fd, (s.on & 7 != 0) as i32 | ((s.on & 12 != 0) as i32) << 2]); who.push(r); } Some(Item::Timer(t)) if t.live => first = first.min(t.next), _ => {} }
        }
        let extra = fds.len();
        if main { for e in &*&raw const EXTRA { fds.push([e.0, 1]); } }
        let rush = |clear: bool| main && once && if clear { HURRY.swap(false, core::sync::atomic::Ordering::SeqCst) } else { HURRY.load(core::sync::atomic::Ordering::SeqCst) };
        let quick = did || l.stop || main && gcd::waiting() || rush(false);
        if let (false, true, Some(f)) = (quick, main, IDLE) { f(); }
        if !quick { tell(l, mode, 0x20); l.asleep = true; }
        let ms = if quick { 0.0 } else { ((first - CFAbsoluteTimeGetCurrent()) * 1000.0).clamp(0.0, 1e9) };
        // I socket portano la risposta nella metà alta del secondo numero.
        let ms = if ms > 0.0 && ms < 1.0 { 1 } else { ms as i32 };
        raw!(7, fds.as_mut_ptr(), fds.len(), ms);
        if !quick { l.asleep = false; tell(l, mode, 0x40); }
        let came = |f: &[i32; 2]| (f[1] >> 16) as u32 as usize & 0xFFFF;
        if came(&fds[0]) != 0 { raw!(0, l.bell, &mut 0u64 as *mut u64, 8); }
        if main { for i in extra..fds.len() { if came(&fds[i]) != 0 { let v = &*&raw const EXTRA; if let Some(e) = v.get(i - extra) { (e.1)(); did = true; } } } }
        for (i, &r) in who.iter().enumerate() {
            let (c, Some(s)) = (came(&fds[i + 1]), get!(r, Socket)) else { continue };
            let tell = |s: &mut Socket, k: usize| if s.live && s.on & k != 0 { if s.flags & k == 0 { s.on &= !k; } core::mem::transmute::<usize, extern "C" fn(Ref, usize, usize, usize, usize)>(arm::to(s.call))(r, k, 0, 0, s.info); };
            if c & 0x19 != 0 { tell(s, 1); did = true; }
            if c & 0x0C != 0 { tell(s, if s.on & 4 != 0 { 4 } else { 8 }); did = true; }
        }
        let now = CFAbsoluteTimeGetCurrent();
        let mut due: Vec<Ref> = v.iter().copied().filter(|&r| timer(r).is_some_and(|t| t.live && t.next <= now)).collect();
        due.sort_by(|&a, &b| timer(a).map(|t| t.next).partial_cmp(&timer(b).map(|t| t.next)).unwrap_or(core::cmp::Ordering::Equal));
        for r in due {
            let Some(t) = timer(r) else { continue };
            if !t.live { continue; }
            if t.every > 0.0 { t.next += t.every * (1.0 + math::floor(((now - t.next) / t.every).max(0.0))); } else { t.live = false; }
            call(&t.call, r, 0);
            if !t.live { cut(me_loop, r, None); }
        }
        if main { did |= gcd::drain_main(); }
        v.into_iter().for_each(|r| CFRelease(r));
        objc_autoreleasePoolPop(pool);
        if once && (did | rush(true)) { break 4; }
        if l.stop { l.stop = false; break 2; }
        if CFAbsoluteTimeGetCurrent() >= until { break 3; }
        if !alive(l) { break 1; }
    };
    tell(l, mode, 0x80);
    l.mode.pop();
    r
}

c! {
    fn CFRunLoopGetMain() -> Ref { LOCK.take(); if MAIN == 0 { MAIN = fresh(); } LOCK.leave(); MAIN }
    fn CFRunLoopGetCurrent() -> Ref { if thread::pthread_main_np() != 0 { return CFRunLoopGetMain(); } if me().run == 0 { me().run = fresh(); } me().run }
    fn CFRunLoopRun() { while !matches!(run(CFRunLoopGetCurrent(), "kCFRunLoopDefaultMode", f64::MAX, false), 1 | 2) {} }
    fn CFRunLoopRunInMode(m: Ref, s: f64, once: bool) -> i32 { run(CFRunLoopGetCurrent(), &string(m), CFAbsoluteTimeGetCurrent() + s, once) }
    fn CFRunLoopStop(l: Ref) { let l = loop_of(l); l.stop = true; ring(l) }
    fn CFRunLoopWakeUp(l: Ref) { ring(loop_of(l)) }
    fn CFRunLoopIsWaiting(l: Ref) -> bool { loop_of(l).asleep }
    fn CFRunLoopCopyCurrentMode(l: Ref) -> Ref { loop_of(l).mode.last().map_or(0, |m| cf::new(m)) }
    fn CFRunLoopAddCommonMode(l: Ref, m: Ref) { let (l, m) = (loop_of(l), string(m)); if !l.common.contains(&m) { l.common.push(m); } }
    fn CFRunLoopPerformBlock(l: Ref, mode: Ref, b: *mut block::Block) { let l = loop_of(l); let b = block::_Block_copy(b) as usize; LOCK.take(); l.jobs.push((string(mode), b)); LOCK.leave(); }
    fn CFRunLoopAddSource(l: Ref, r: Ref, m: Ref) { put(l, r, m); if let Some(s) = get!(r, Source).filter(|s| s.go[0] != 0) { core::mem::transmute::<usize, extern "C" fn(usize, Ref, Ref)>(arm::to(s.go[0]))(s.info, l, m); } }
    fn CFRunLoopRemoveSource(l: Ref, r: Ref, m: Ref) { cut(l, r, Some(string(m))) }
    fn CFRunLoopContainsSource(l: Ref, r: Ref, m: Ref) -> bool { has(l, r, m) }
    fn CFRunLoopAddTimer(l: Ref, r: Ref, m: Ref) { put(l, r, m) }
    fn CFRunLoopRemoveTimer(l: Ref, r: Ref, m: Ref) { cut(l, r, Some(string(m))) }
    fn CFRunLoopContainsTimer(l: Ref, r: Ref, m: Ref) -> bool { has(l, r, m) }
    fn CFRunLoopAddObserver(l: Ref, r: Ref, m: Ref) { put(l, r, m) }
    fn CFRunLoopRemoveObserver(l: Ref, r: Ref, m: Ref) { cut(l, r, Some(string(m))) }
    fn CFRunLoopContainsObserver(l: Ref, r: Ref, m: Ref) -> bool { has(l, r, m) }

    fn CFRunLoopSourceCreate(_a: usize, order: isize, c: *const usize) -> Ref { let (info, free) = context(c); new(Item::Source(Source { order, info, free, go: if *c == 0 { [*c.add(7), *c.add(8), *c.add(9)] } else { [0; 3] }, rung: false, live: true })) }
    fn CFRunLoopSourceGetOrder(r: Ref) -> isize { get!(r, Source).map_or(0, |s| s.order) }
    fn CFRunLoopSourceSignal(r: Ref) { if let Some(s) = get!(r, Source) { s.rung = true; } }
    fn CFRunLoopSourceIsValid(r: Ref) -> bool { get!(r, Source).is_some_and(|s| s.live) }
    fn CFRunLoopSourceInvalidate(r: Ref) { if let Some(s) = get!(r, Source) { s.live = false; } cut(0, r, None) }

    fn CFRunLoopTimerCreate(_a: usize, at: f64, every: f64, _f: usize, _o: isize, f: usize, c: *const usize) -> Ref { let (i, free) = context(c); on_timer(at, every, Call::Fn(f, i), free) }
    fn CFRunLoopTimerCreateWithHandler(_a: usize, at: f64, every: f64, _f: usize, _o: isize, b: *mut block::Block) -> Ref { on_timer(at, every, Call::Block(block::_Block_copy(b) as usize), 0) }
    fn CFRunLoopTimerGetInterval(r: Ref) -> f64 { timer(r).map_or(0.0, |t| t.every) }
    fn CFRunLoopTimerDoesRepeat(r: Ref) -> bool { timer(r).is_some_and(|t| t.every > 0.0) }
    fn CFRunLoopTimerGetNextFireDate(r: Ref) -> f64 { timer(r).map_or(0.0, |t| t.next) }
    fn CFRunLoopTimerSetNextFireDate(r: Ref, at: f64) { if let Some(t) = timer(r) { t.next = at; } ring(loop_of(0)); ring_main() }
    fn CFRunLoopTimerSetTolerance(r: Ref, s: f64) { if let Some(t) = timer(r) { t.slack = s; } }
    fn CFRunLoopTimerIsValid(r: Ref) -> bool { timer(r).is_some_and(|t| t.live) }
    fn CFRunLoopTimerInvalidate(r: Ref) { if let Some(t) = timer(r) { t.live = false; } held(r); cut(0, r, None); CFRelease(r) }

    fn CFRunLoopObserverCreate(_a: usize, when: usize, again: bool, _o: isize, f: usize, c: *const usize) -> Ref { let (i, free) = context(c); new(Item::Watch(Watch { when, again, call: Call::Fn(f, i), free, live: true })) }
    fn CFRunLoopObserverCreateWithHandler(_a: usize, when: usize, again: bool, _o: isize, b: *mut block::Block) -> Ref { new(Item::Watch(Watch { when, again, call: Call::Block(block::_Block_copy(b) as usize), free: 0, live: true })) }
    fn CFRunLoopObserverInvalidate(r: Ref) { if let Some(w) = get!(r, Watch) { w.live = false; } held(r); cut(0, r, None); CFRelease(r) }
    fn CFRunLoopObserverIsValid(r: Ref) -> bool { get!(r, Watch).is_some_and(|w| w.live) }

    fn CFSocketCreateWithNative(_a: usize, fd: i32, kinds: usize, call: usize, c: *const usize) -> Ref { new(Item::Socket(Socket { fd, kinds, on: kinds, flags: 1 | 2 | 3 | 128, call, info: context(c).0, live: true })) }
    fn CFSocketCreateRunLoopSource(_a: usize, s: Ref, _o: isize) -> Ref { held(s) }
    fn CFSocketGetNative(s: Ref) -> i32 { get!(s, Socket).map_or(-1, |s| if s.live { s.fd } else { -1 }) }
    fn CFSocketGetSocketFlags(s: Ref) -> usize { get!(s, Socket).map_or(0, |s| s.flags) }
    fn CFSocketSetSocketFlags(s: Ref, f: usize) { if let Some(s) = get!(s, Socket) { s.flags = f; } }
    fn CFSocketEnableCallBacks(r: Ref, k: usize) { if let Some(s) = get!(r, Socket) { s.on |= k & s.kinds; } ring(loop_of(0)) }
    fn CFSocketDisableCallBacks(r: Ref, k: usize) { if let Some(s) = get!(r, Socket) { s.on &= !k; } }
    fn CFSocketIsValid(s: Ref) -> bool { get!(s, Socket).is_some_and(|s| s.live) }
    fn CFSocketInvalidate(r: Ref) { if let Some(s) = get!(r, Socket) { if core::mem::replace(&mut s.live, false) && s.flags & 128 != 0 { file::close(s.fd); } } held(r); cut(0, r, None); CFRelease(r) }
    fn CFRunLoopGetTypeID() -> usize { 110 } fn CFRunLoopSourceGetTypeID() -> usize { 111 } fn CFRunLoopTimerGetTypeID() -> usize { 112 } fn CFRunLoopObserverGetTypeID() -> usize { 113 } fn CFSocketGetTypeID() -> usize { 114 }
    // Le porte di Mach qui non portano messaggi: si creano, e non suonano mai.
    fn CFMachPortCreateRunLoopSource(_a: usize, _p: Ref, order: isize) -> Ref { new(Item::Source(Source { order, info: 0, free: 0, go: [0; 3], rung: false, live: true })) }
}
unsafe fn fresh() -> Ref { new(Item::Loop(Loop { bell: raw!(290, 0, 0x80800) as i32, common: ["kCFRunLoopDefaultMode", "NSModalPanelRunLoopMode", "NSEventTrackingRunLoopMode"].map(String::from).into(), ..Loop::default() })) }
