//! Il resto di Foundation: eccezioni, notifiche, thread e lucchetti, chiamate messe da parte (`NSInvocation`), orologi, chi guarda i
//! cambiamenti di un oggetto (KVO), e le funzioni sciolte.
use crate::cf::{self, Body::*, *};
use crate::coll::{empty_map, field, keep, listed, listing, things, write};
use crate::folder::only;
use crate::found::*;
use crate::objc::*;
use crate::runloop::{on_timer, timer, Call};
use crate::runtime::{class_getName, method_getTypeEncoding, object_getClass, object_setClass, sel_registerName};
use crate::thread::{me, Lock};
use crate::*;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

pub unsafe fn new(c: &'static Pair) -> Ref { make(&raw const c.class as *mut _, 0) }
unsafe fn t(r: Ref) -> String { if r == 0 { String::new() } else { string(r) } }
unsafe extern "C" fn die3(o: Ref) { for i in 1..=3 { objc_release(field(o, i)); } }
unsafe extern "C" fn die1(o: Ref) { objc_release(field(o, 1)) }
type Msg1 = unsafe extern "C" fn(Ref, Sel, Ref) -> Ref;
unsafe fn tell1(o: Ref, s: Sel, a: Ref) -> Ref { core::mem::transmute::<*const (), Msg1>(objc_msgSend as *const ())(o, s, a) }

// Le eccezioni.
class! { NSException: NSObject, 3 dies die3;
    + "exceptionWithName:reason:userInfo:"(c, n: Ref, r: Ref, i: Ref) -> Ref { auto(send!(send!(c, "alloc"), "initWithName:reason:userInfo:", n, r, i)) }
    + "raise:format:arguments:"(c, n: Ref, f: Ref, va: fmt::Va) { let r = CFStringCreateWithFormatAndArguments(0, 0, f, va); send!(send!(c, "exceptionWithName:reason:userInfo:", n, r, 0usize), "raise" => ()) }
    - "initWithName:reason:userInfo:"(o, n: Ref, r: Ref, i: Ref) -> Ref { keep(o, 1, n); keep(o, 2, r); keep(o, 3, i); o }
    - "raise"(o) { objc_exception_throw_it(o) }
    - "name"(o) -> Ref { field(o, 1) }
    - "reason"(o) -> Ref { field(o, 2) }
    - "userInfo"(o) -> Ref { field(o, 3) }
    - "description"(o) -> Ref { if field(o, 2) != 0 { field(o, 2) } else { field(o, 1) } }
    - "callStackSymbols"(_o) -> Ref { listing([]) }
    - "callStackReturnAddresses"(_o) -> Ref { listing([]) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
unsafe fn objc_exception_throw_it(o: Ref) -> ! { core::mem::transmute::<*const (), unsafe extern "C" fn(Ref) -> !>(objc_exception_throw as *const ())(o) }
unsafe extern "C" fn v_raise(c: Ref, _s: Sel, n: Ref, f: Ref, va: fmt::Va) { send!(c, "raise:format:arguments:", n, f, va => ()) }
variadic! { _hmac_raise 4 v_raise; NSLog 1 NSLogv; }
loose! { NSException; + "raise:format:" ";Ref;Ref" _hmac_raise; }
/// Lancia un'eccezione col nome e il motivo.
pub unsafe fn raise(name: &str, why: &str) -> ! { objc_exception_throw_it(send!(&raw const NSException as Ref, "exceptionWithName:reason:userInfo:", words(name), words(why), 0usize)) }
static mut LAST: usize = 0;
/// Nessuno ha preso l'eccezione `o`.
pub unsafe fn uncaught(o: Ref) {
    if LAST != 0 { core::mem::transmute::<usize, extern "C" fn(Ref)>(LAST)(o); }
    let (n, r) = if is_kind(o, &NSException.class) { (t(field(o, 1)), t(field(o, 2))) } else { (name_of(o), shown(o)) };
    say!("*** Terminating app due to uncaught exception '{n}', reason: '{r}'\n");
}
names! {
    NSGenericException "NSGenericException"; NSRangeException "NSRangeException"; NSInvalidArgumentException "NSInvalidArgumentException"; NSInternalInconsistencyException "NSInternalInconsistencyException"; NSMallocException "NSMallocException"; NSObjectInaccessibleException "NSObjectInaccessibleException";
    NSObjectNotAvailableException "NSObjectNotAvailableException"; NSDestinationInvalidException "NSDestinationInvalidException"; NSPortTimeoutException "NSPortTimeoutException"; NSParseErrorException "NSParseErrorException"; NSUndefinedKeyException "NSUnknownKeyException"; NSFileHandleOperationException "NSFileHandleOperationException";
    NSKeyValueChangeKindKey "kind"; NSKeyValueChangeNewKey "new"; NSKeyValueChangeOldKey "old"; NSKeyValueChangeIndexesKey "indexes"; NSKeyValueChangeNotificationIsPriorKey "notificationIsPrior"; NSThreadWillExitNotification "NSThreadWillExitNotification"; NSWillBecomeMultiThreadedNotification "NSWillBecomeMultiThreadedNotification"; NSBundleDidLoadNotification "NSBundleDidLoadNotification";
}

// Chi avvisa chi.
enum To { Sel(Ref, Sel), Block(usize, Ref), Fn(usize, usize) }
/// Chi ascolta è tenuto d'occhio, non tenuto: se muore, il posto diventa zero.
struct Ear { center: Ref, who: *mut Ref, id: Ref, to: To, name: Option<String>, about: Ref, live: bool }
static mut EARS: Vec<&'static mut Ear> = Vec::new();
static EAR: Lock = Lock::new();
static mut CENTER: Ref = 0;
static mut FAR: Ref = 0;
unsafe fn listen(center: Ref, id: Ref, to: To, name: Ref, about: Ref) {
    let who = Box::into_raw(Box::new(0));
    if matches!(to, To::Sel(..)) { objc_initWeak(who, id); }
    let e = Box::leak(Box::new(Ear { center, who, id, to, name: (name != 0).then(|| string(name)), about, live: true }));
    EAR.take();
    (*&raw mut EARS).push(e);
    EAR.leave();
}
unsafe fn deaf(center: Ref, id: Ref, name: Ref, about: Ref) {
    let n = (name != 0).then(|| string(name));
    EAR.take();
    // Chi sta avvisando adesso può averlo ancora in mano: si spegne e basta, il posto resta suo.
    (*&raw mut EARS).retain_mut(|e| { let gone = e.center == center && e.id == id && (n.is_none() || e.name == n) && (about == 0 || e.about == about); if gone { e.live = false; } !gone });
    EAR.leave();
}
unsafe fn post(center: Ref, note: Ref) {
    let (name, about) = (t(field(note, 1)), field(note, 2));
    EAR.take();
    (*&raw mut EARS).retain_mut(|e| !matches!(e.to, To::Sel(..)) || *e.who != 0);
    let v: Vec<*const Ear> = (*&raw const EARS).iter().filter(|e| e.center == center && e.name.as_ref().is_none_or(|n| *n == name) && (e.about == 0 || e.about == about)).map(|e| &**e as *const Ear).collect();
    EAR.leave();
    for e in v {
        let e = &*e;
        if !e.live { continue; }
        match e.to {
            To::Sel(_, s) => { let o = objc_loadWeakRetained(e.who); if o != 0 { tell1(o, s, note); objc_release(o); } }
            To::Block(b, q) => if q == 0 { two(b, note, core::ptr::null_mut()) } else { send!(q, "addOperationWithBlock:", held_call(b, note) => ()) },
            To::Fn(f, w) => core::mem::transmute::<usize, extern "C" fn(Ref, usize, Ref, Ref, Ref)>(f)(center, w, field(note, 1), about, field(note, 3)),
        }
    }
}
/// Un blocco nostro che chiama `b` con un argomento.
unsafe fn held_call(b: usize, a: Ref) -> Ref {
    #[repr(C)] struct Mine { head: block::Block, b: usize, a: Ref }
    unsafe extern "C" fn go(m: *const Mine) { two((*m).b, (*m).a, core::ptr::null_mut()); objc_release((*m).b); objc_release((*m).a); }
    block::own(go as *const () as usize, &[objc_retain(b), objc_retain(a)])
}
pub unsafe fn note(name: Ref, about: Ref, info: Ref) -> Ref { let o = new(&NSNotification); keep(o, 1, name); keep(o, 2, about); keep(o, 3, info); o }
/// L'avviso si butta appena dato: chi avvisa mentre sta morendo non lo deve trovare più tardi col suo nome dentro.
pub unsafe fn once(c: Ref, n: Ref) { post(c, n); objc_release(n) }
/// Un avviso nostro.
pub unsafe fn tell(name: &str, about: Ref, info: Ref) { if (*&raw const EARS).is_empty() { return; } once(center(), note(words(name), about, info)) }
pub unsafe fn center() -> Ref { only(&raw mut CENTER, &NSNotificationCenter) }
class! { NSNotification: NSObject, 3 dies die3;
    + "notificationWithName:object:"(_c, n: Ref, o: Ref) -> Ref { auto(note(n, o, 0)) }
    + "notificationWithName:object:userInfo:"(_c, n: Ref, o: Ref, i: Ref) -> Ref { auto(note(n, o, i)) }
    - "initWithName:object:userInfo:"(o, n: Ref, a: Ref, i: Ref) -> Ref { keep(o, 1, n); keep(o, 2, a); keep(o, 3, i); o }
    - "name"(o) -> Ref { field(o, 1) }
    - "object"(o) -> Ref { field(o, 2) }
    - "userInfo"(o) -> Ref { field(o, 3) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
class! { NSNotificationCenter: NSObject;
    + "defaultCenter"(_c) -> Ref { center() }
    - "addObserver:selector:name:object:"(o, w: Ref, s: Sel, n: Ref, a: Ref) { listen(o, w, To::Sel(w, s), n, a) }
    - "addObserverForName:object:queue:usingBlock:"(o, n: Ref, a: Ref, q: Ref, b: usize) -> Ref { let id = new(&NSObject); listen(o, id, To::Block(block::_Block_copy(b as *mut _) as usize, objc_retain(q)), n, a); auto(objc_retain(id)) }
    - "removeObserver:"(o, w: Ref) { deaf(o, w, 0, 0) }
    - "removeObserver:name:object:"(o, w: Ref, n: Ref, a: Ref) { deaf(o, w, n, a) }
    - "postNotification:"(o, n: Ref) { post(o, n) }
    - "postNotificationName:object:"(o, n: Ref, a: Ref) { once(o, note(n, a, 0)) }
    - "postNotificationName:object:userInfo:"(o, n: Ref, a: Ref, i: Ref) { once(o, note(n, a, i)) }
}
// Gli avvisi fra programmi: qui ognuno è solo, e restano nel suo.
class! { NSDistributedNotificationCenter: NSNotificationCenter;
    + "defaultCenter"(_c) -> Ref { only(&raw mut FAR, &NSDistributedNotificationCenter) }
    - "addObserver:selector:name:object:suspensionBehavior:"(o, w: Ref, s: Sel, n: Ref, a: Ref, _h: usize) { listen(o, w, To::Sel(w, s), n, a) }
    - "postNotificationName:object:userInfo:deliverImmediately:"(o, n: Ref, a: Ref, i: Ref, _d: bool) { once(o, note(n, a, i)) }
    - "setSuspended:"(_o, _s: bool) {}
}
class! { NSNotificationQueue: NSObject;
    + "defaultQueue"(_c) -> Ref { static mut Q: Ref = 0; only(&raw mut Q, &NSNotificationQueue) }
    - "enqueueNotification:postingStyle:"(_o, n: Ref, _h: usize) { post(center(), n) }
    - "enqueueNotification:postingStyle:coalesceMask:forModes:"(_o, n: Ref, _h: usize, _m: usize, _l: Ref) { post(center(), n) }
    - "dequeueNotificationsMatching:coalesceMask:"(_o, _n: Ref, _m: usize) {}
}
c! {
    fn CFNotificationCenterGetLocalCenter() -> Ref { center() }
    fn CFNotificationCenterGetDistributedCenter() -> Ref { only(&raw mut FAR, &NSDistributedNotificationCenter) }
    fn CFNotificationCenterGetDarwinNotifyCenter() -> Ref { CFNotificationCenterGetDistributedCenter() }
    fn CFNotificationCenterAddObserver(c: Ref, w: usize, f: usize, n: Ref, a: Ref, _h: isize) { listen(c, w, To::Fn(f, w), n, a) }
    fn CFNotificationCenterRemoveObserver(c: Ref, w: usize, n: Ref, a: Ref) { deaf(c, w, n, a) }
    fn CFNotificationCenterRemoveEveryObserver(c: Ref, w: usize) { deaf(c, w, 0, 0) }
    fn CFNotificationCenterPostNotification(c: Ref, n: Ref, a: Ref, i: Ref, _now: bool) { once(c, note(n, a, i)) }
}

// Chi guarda i cambiamenti di un oggetto.
struct Look { on: Ref, who: Ref, path: String, how: usize, with: usize, old: Ref }
static mut LOOKS: Vec<Look> = Vec::new();
unsafe fn moved(o: Ref, k: &str, after: bool) {
    for i in 0..(*&raw const LOOKS).len() {
        let all = &mut *&raw mut LOOKS;
        let Some(l) = all.get_mut(i) else { break };
        if l.on != o || l.path.split('.').next() != Some(k) { continue; }
        if !after { if l.how & 2 != 0 { let v = objc_retain(send!(o, "valueForKeyPath:", words(&l.path))); objc_release(core::mem::replace(&mut l.old, v)); } continue; }
        shout(o, l);
    }
}
unsafe fn shout(o: Ref, l: &mut Look) {
    let d = auto(empty_map());
    let put = |k: &'static Fixed, v: Ref| if let Some(m) = map(d) { m.put(k as *const _ as Ref, if v == 0 { kCFNull as Ref } else { v }, 2) };
    put(NSKeyValueChangeKindKey, number(1));
    if l.how & 1 != 0 { put(NSKeyValueChangeNewKey, send!(o, "valueForKeyPath:", words(&l.path))); }
    if l.how & 2 != 0 { put(NSKeyValueChangeOldKey, l.old); }
    let (who, path, with) = (l.who, words(&l.path), l.with);
    send!(who, "observeValueForKeyPath:ofObject:change:context:", path, o, d, with => ())
}
/// Il nome della cosa che un metodo `setNome:` cambia.
unsafe fn named_by(s: Sel) -> String { let n = text(s as *const u8); let n = n.trim_start_matches("set").trim_end_matches(':'); let mut c = n.chars(); c.next().map_or(String::new(), |f| f.to_lowercase().chain(c).collect()) }
macro_rules! setters { ($($n:ident $t:ty;)*) => { $( unsafe extern "C" fn $n(o: Ref, s: Sel, v: $t) {
    let (k, c) = (named_by(s), object_getClass(o) as *mut Class);
    let f = core::mem::transmute::<usize, unsafe extern "C" fn(Ref, Sel, $t)>(runtime::class_getMethodImplementation((*c).up, s));
    moved(o, &k, false);
    f(o, s, v);
    moved(o, &k, true);
} )* } }
setters! { set_int usize; set_float f32; set_double f64; set_point Point; set_rect Rect; }
unsafe extern "C" fn true_class(o: Ref, _s: Sel) -> Ref { (*(object_getClass(o) as *mut Class)).up as Ref }
/// La classe dell'oggetto diventa una sua figlia, in cui `setNome:` avvisa.
unsafe fn watched(o: Ref, k: &str) {
    let mut c = object_getClass(o) as *mut Class;
    let mut f = k.chars();
    let s = sel_registerName(["set", &f.next().map_or(String::new(), |c| c.to_uppercase().collect()), f.as_str(), ":\0"].concat().as_ptr());
    let m = method(c, s);
    if m.is_null() || bare(o) { return; }
    let ty = method_getTypeEncoding(m);
    let g = match runtime::parts(bytes(ty)).get(3).map(|t| &t[..]) { Some([b'f', ..]) => set_float as *const (), Some([b'd', ..]) => set_double as *const (), Some(t) if t.starts_with(b"{CGPoint") || t.starts_with(b"{CGSize") => set_point as *const (), Some(t) if t.starts_with(b"{CGRect") => set_rect as *const (), Some([b'{', ..]) | None => return, _ => set_int as *const () };
    let name = text(class_getName(c));
    if !name.starts_with("NSKVONotifying_") {
        let n = ["NSKVONotifying_", &name].concat();
        let mut k = named(n.as_bytes());
        if k.is_null() { k = pair(c, give(&[n.as_bytes(), b"\0"].concat()), 0); add(k, sel!("class"), true_class as *const () as usize, c"#@:".as_ptr().cast()); enter(k); }
        object_setClass(o, k);
        c = k;
    }
    if !rw(c).own.contains_key(&s) { add(c, s, g as usize, ty); }
}
more! { NSObject;
    - "addObserver:forKeyPath:options:context:"(o, w: Ref, p: Ref, how: usize, with: usize) {
        let path = string(p);
        if !path.contains('.') { watched(o, &path); }
        (*&raw mut LOOKS).push(Look { on: o, who: w, path, how, with, old: 0 });
        if how & 4 != 0 { if let Some(l) = (*&raw mut LOOKS).last_mut() { shout(o, l); } }
    }
    - "removeObserver:forKeyPath:"(o, w: Ref, p: Ref) { let p = string(p); let v = &mut *&raw mut LOOKS; if let Some(i) = v.iter().rposition(|l| l.on == o && l.who == w && l.path == p) { let l = v.remove(i); objc_release(l.old); } }
    - "removeObserver:forKeyPath:context:"(o, w: Ref, p: Ref, with: usize) { let p = string(p); let v = &mut *&raw mut LOOKS; if let Some(i) = v.iter().rposition(|l| l.on == o && l.who == w && l.path == p && l.with == with) { let l = v.remove(i); objc_release(l.old); } }
    - "observeValueForKeyPath:ofObject:change:context:"(_o, _p: Ref, _a: Ref, _d: Ref, _w: usize) {}
    - "willChangeValueForKey:"(o, k: Ref) { moved(o, &string(k), false) }
    - "didChangeValueForKey:"(o, k: Ref) { moved(o, &string(k), true) }
    - "willChange:valuesAtIndexes:forKey:"(o, _h: usize, _i: Ref, k: Ref) { moved(o, &string(k), false) }
    - "didChange:valuesAtIndexes:forKey:"(o, _h: usize, _i: Ref, k: Ref) { moved(o, &string(k), true) }
    + "automaticallyNotifiesObserversForKey:"(_c, _k: Ref) -> bool { true }
    + "keyPathsForValuesAffectingValueForKey:"(_c, _k: Ref) -> Ref { send!(&raw const NSSet as Ref, "set") }
}

// Chiamare un metodo di cui si sanno i tipi solo adesso.
/// `types`: risposta e argomenti come li scrive il compilatore; `args`: dove stanno, dopo oggetto e nome.
pub unsafe fn invoke(o: Ref, s: Sel, types: &[u8], args: &[*const u8], to: *mut u8) {
    let k: Vec<_> = runtime::parts(types).into_iter().map(|t| ffi::of(t)).collect();
    let all: Vec<*const u8> = [(&raw const o).cast(), (&raw const s).cast()].into_iter().chain(args.iter().copied()).collect();
    let big = matches!(types.first(), Some(b'{')) && measure(&types[..runtime::span(types)]).0 > 16;
    ffi::plain(&k, if big { objc_msgSend_stret as *const () } else { objc_msgSend as *const () } as usize, to, &all)
}
#[derive(Default)]
struct Plan { types: Vec<Vec<u8>>, args: Vec<Vec<u64>>, back: Vec<u64>, sig: Ref, tied: bool }
unsafe extern "C" fn sig_die(o: Ref) { lose::<Vec<Vec<u8>>>(o, 1) }
unsafe extern "C" fn plan_die(o: Ref) { let p = state::<Plan>(o, 1); if p.tied { for (t, a) in p.types[1..].iter().zip(&p.args) { if t[0] == b'@' { objc_release(a[0] as Ref); } } } objc_release(p.sig); lose::<Plan>(o, 1) }
unsafe fn shape(ty: *const u8) -> Ref { let o = new(&NSMethodSignature); *state(o, 1) = runtime::parts(bytes(ty)).into_iter().map(|t| [t, b"\0"].concat()).collect::<Vec<_>>(); auto(o) }
class! { NSMethodSignature: NSObject, 1 dies sig_die;
    + "signatureWithObjCTypes:"(_c, t: *const u8) -> Ref { shape(t) }
    - "numberOfArguments"(o) -> usize { state::<Vec<Vec<u8>>>(o, 1).len() - 1 }
    - "getArgumentTypeAtIndex:"(o, i: usize) -> *const u8 { state::<Vec<Vec<u8>>>(o, 1)[i + 1].as_ptr() }
    - "methodReturnType"(o) -> *const u8 { state::<Vec<Vec<u8>>>(o, 1)[0].as_ptr() }
    - "methodReturnLength"(o) -> usize { measure(&state::<Vec<Vec<u8>>>(o, 1)[0]).0 }
    - "frameLength"(_o) -> usize { 224 }
    - "isOneway"(_o) -> bool { false }
}
unsafe fn planned(sig: Ref) -> Ref {
    let o = new(&NSInvocation);
    let types = state::<Vec<Vec<u8>>>(sig, 1).clone();
    let room = |t: &Vec<u8>| alloc::vec![0u64; measure(t).0.div_ceil(8).max(1)];
    *state(o, 1) = Plan { args: types[1..].iter().map(room).collect(), back: room(&types[0]), types, sig: objc_retain(sig), tied: false };
    auto(o)
}
class! { NSInvocation: NSObject, 1 dies plan_die;
    + "invocationWithMethodSignature:"(_c, s: Ref) -> Ref { planned(s) }
    - "methodSignature"(o) -> Ref { state::<Plan>(o, 1).sig }
    - "target"(o) -> Ref { state::<Plan>(o, 1).args[0][0] as Ref }
    - "setTarget:"(o, a: Ref) { let p = state::<Plan>(o, 1); if p.tied { objc_retain(a); objc_release(p.args[0][0] as Ref); } p.args[0][0] = a as u64; }
    - "selector"(o) -> Sel { state::<Plan>(o, 1).args[1][0] as Sel }
    - "setSelector:"(o, s: Sel) { state::<Plan>(o, 1).args[1][0] = s as u64; }
    - "getArgument:atIndex:"(o, p: *mut u8, i: usize) { let s = state::<Plan>(o, 1); core::ptr::copy_nonoverlapping(s.args[i].as_ptr().cast(), p, measure(&s.types[i + 1]).0); }
    - "setArgument:atIndex:"(o, p: *const u8, i: usize) { let s = state::<Plan>(o, 1); let old = s.args[i][0] as Ref; core::ptr::copy_nonoverlapping(p, s.args[i].as_mut_ptr().cast(), measure(&s.types[i + 1]).0); if s.tied && s.types[i + 1][0] == b'@' { objc_retain(s.args[i][0] as Ref); objc_release(old); } }
    - "getReturnValue:"(o, p: *mut u8) { let s = state::<Plan>(o, 1); core::ptr::copy_nonoverlapping(s.back.as_ptr().cast(), p, measure(&s.types[0]).0); }
    - "setReturnValue:"(o, p: *const u8) { let s = state::<Plan>(o, 1); core::ptr::copy_nonoverlapping(p, s.back.as_mut_ptr().cast(), measure(&s.types[0]).0); }
    - "retainArguments"(o) { let s = state::<Plan>(o, 1); if core::mem::replace(&mut s.tied, true) { return; } for (t, a) in s.types[1..].iter().zip(&mut s.args) { if t[0] == b'@' { a[0] = if t.starts_with(b"@?") { block::_Block_copy(a[0] as *mut _) as u64 } else { objc_retain(a[0] as Ref) as u64 }; } } }
    - "argumentsRetained"(o) -> bool { state::<Plan>(o, 1).tied }
    - "invoke"(o) { let s = state::<Plan>(o, 1); if s.args[0][0] == 0 { return; } let ty: Vec<u8> = s.types.iter().flat_map(|t| t[..t.len() - 1].to_vec()).collect(); let a: Vec<*const u8> = s.args[2..].iter().map(|a| a.as_ptr().cast()).collect(); invoke(s.args[0][0] as Ref, s.args[1][0] as Sel, &ty, &a, s.back.as_mut_ptr().cast()) }
    - "invokeWithTarget:"(o, a: Ref) { send!(o, "setTarget:", a => ()); send!(o, "invoke" => ()) }
}
more! { NSObject;
    + "instanceMethodSignatureForSelector:"(c, s: Sel) -> Ref { let m = method(c as *mut Class, s); if m.is_null() { 0 } else { shape((*m).types) } }
    - "methodSignatureForSelector:"(o, s: Sel) -> Ref { let m = method(object_getClass(o) as *mut Class, s); if m.is_null() { 0 } else { shape((*m).types) } }
    - "forwardInvocation:"(o, i: Ref) { send!(o, "doesNotRecognizeSelector:", state::<Plan>(i, 1).args[1][0] => ()) }
}
/// Un messaggio che l'oggetto non ha: glielo si dà intero, perché lo passi a chi vuole. Falso: non sa che farne.
pub unsafe fn hand_over(o: Ref, s: Sel, f: *mut Regs, st: usize) -> bool {
    let sig = send!(o, "methodSignatureForSelector:", s);
    if sig == 0 { return false; }
    let (i, r) = (planned(sig), &mut *f);
    let p = state::<Plan>(i, 1);
    let k: Vec<_> = p.types.iter().map(|t| ffi::of(&t[..t.len() - 1])).collect();
    let mut all = [0u64; 14];
    for k in 0..6 { all[k] = r.r[k] as u64; }
    for k in 0..8 { all[6 + k] = r.x[k][0].to_bits(); }
    for ((a, from), t) in p.args.iter_mut().zip(ffi::gather(k[0], &k[1..], &all, r.more.cast())).zip(&p.types[1..]) { core::ptr::copy_nonoverlapping(from.as_ptr().cast::<u8>(), a.as_mut_ptr().cast(), measure(t).0); }
    p.args[0][0] = o as u64;
    send!(o, "forwardInvocation:", i => ());
    let p = state::<Plan>(i, 1);
    if st == 1 { core::ptr::copy_nonoverlapping(p.back.as_ptr().cast::<u8>(), r.r[0] as *mut u8, measure(&p.types[0]).0); r.rax = r.r[0]; return true; }
    let (int, real) = ffi::scatter(k[0], &p.back);
    (r.rax, r.r[2], r.x[0][0], r.x[1][0]) = (int[0] as usize, int[1] as usize, f64::from_bits(real[0]), f64::from_bits(real[1]));
    true
}

// Il giro e gli orologi.
class! { NSRunLoop: NSObject; }
class! { NSTimer: NSObject; }
unsafe fn default_mode() -> Ref { runloop::kCFRunLoopDefaultMode as *const _ as Ref }
unsafe fn clock(every: f64, again: bool, c: Call) -> Ref { let every = every.max(0.0001); on_timer(CFAbsoluteTimeGetCurrent() + every, if again { every } else { 0.0 }, c, 0) }
unsafe fn started(r: Ref) -> Ref { runloop::CFRunLoopAddTimer(runloop::CFRunLoopGetCurrent(), r, default_mode()); auto(r) }
unsafe fn call_block(b: usize) -> Call { Call::Block(block::_Block_copy(b as *mut _) as usize) }
more! { NSTimer;
    + "scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:"(_c, s: f64, o: Ref, m: Sel, i: Ref, again: bool) -> Ref { started(clock(s, again, Call::Send(objc_retain(o), m, objc_retain(i)))) }
    + "timerWithTimeInterval:target:selector:userInfo:repeats:"(_c, s: f64, o: Ref, m: Sel, i: Ref, again: bool) -> Ref { auto(clock(s, again, Call::Send(objc_retain(o), m, objc_retain(i)))) }
    + "scheduledTimerWithTimeInterval:repeats:block:"(_c, s: f64, again: bool, b: usize) -> Ref { started(clock(s, again, call_block(b))) }
    + "timerWithTimeInterval:repeats:block:"(_c, s: f64, again: bool, b: usize) -> Ref { auto(clock(s, again, call_block(b))) }
    + "scheduledTimerWithTimeInterval:invocation:repeats:"(_c, s: f64, i: Ref, again: bool) -> Ref { started(clock(s, again, Call::Perform(objc_retain(i), sel!("invoke"), 0))) }
    - "initWithFireDate:interval:target:selector:userInfo:repeats:"(o, d: Ref, s: f64, a: Ref, m: Sel, i: Ref, again: bool) -> Ref { instead(o, on_timer(send!(d, "timeIntervalSinceReferenceDate" => f64), if again { s.max(0.0001) } else { 0.0 }, Call::Send(objc_retain(a), m, objc_retain(i)), 0)) }
    - "initWithFireDate:interval:repeats:block:"(o, d: Ref, s: f64, again: bool, b: usize) -> Ref { instead(o, on_timer(send!(d, "timeIntervalSinceReferenceDate" => f64), if again { s.max(0.0001) } else { 0.0 }, call_block(b), 0)) }
    - "fire"(o) { runloop::fire(o) }
    - "invalidate"(o) { runloop::CFRunLoopTimerInvalidate(o) }
    - "isValid"(o) -> bool { runloop::CFRunLoopTimerIsValid(o) }
    - "userInfo"(o) -> Ref { match timer(o).map(|t| &t.call) { Some(Call::Send(_, _, i)) => *i, _ => 0 } }
    - "timeInterval"(o) -> f64 { runloop::CFRunLoopTimerGetInterval(o) }
    - "fireDate"(o) -> Ref { auto(made(Date(runloop::CFRunLoopTimerGetNextFireDate(o)))) }
    - "setFireDate:"(o, d: Ref) { runloop::CFRunLoopTimerSetNextFireDate(o, send!(d, "timeIntervalSinceReferenceDate" => f64)) }
    - "tolerance"(o) -> f64 { timer(o).map_or(0.0, |t| t.slack) }
    - "setTolerance:"(o, s: f64) { runloop::CFRunLoopTimerSetTolerance(o, s) }
}
more! { NSRunLoop;
    + "currentRunLoop"(_c) -> Ref { runloop::CFRunLoopGetCurrent() }
    + "mainRunLoop"(_c) -> Ref { runloop::CFRunLoopGetMain() }
    - "getCFRunLoop"(o) -> Ref { o }
    - "currentMode"(o) -> Ref { auto(runloop::CFRunLoopCopyCurrentMode(o)) }
    - "run"(_o) { runloop::CFRunLoopRun() }
    - "runUntilDate:"(o, d: Ref) { runloop::run(o, "kCFRunLoopDefaultMode", send!(d, "timeIntervalSinceReferenceDate" => f64), false); }
    - "runMode:beforeDate:"(o, m: Ref, d: Ref) -> bool { runloop::run(o, &string(m), send!(d, "timeIntervalSinceReferenceDate" => f64), true) != 1 }
    - "acceptInputForMode:beforeDate:"(o, m: Ref, d: Ref) { runloop::run(o, &string(m), send!(d, "timeIntervalSinceReferenceDate" => f64), true); }
    - "limitDateForMode:"(_o, _m: Ref) -> Ref { send!(&raw const NSDate as Ref, "distantFuture") }
    - "addTimer:forMode:"(o, r: Ref, m: Ref) { runloop::CFRunLoopAddTimer(o, r, m) }
    - "addPort:forMode:"(_o, _p: Ref, _m: Ref) {}
    - "removePort:forMode:"(_o, _p: Ref, _m: Ref) {}
    - "performBlock:"(o, b: usize) { runloop::CFRunLoopPerformBlock(o, runloop::kCFRunLoopCommonModes as *const _ as Ref, b as *mut _); runloop::CFRunLoopWakeUp(o) }
    - "performInModes:block:"(o, l: Ref, b: usize) { for m in things(l) { runloop::CFRunLoopPerformBlock(o, m, b as *mut _); } runloop::CFRunLoopWakeUp(o) }
    - "performSelector:target:argument:order:modes:"(o, s: Sel, a: Ref, x: Ref, _n: usize, l: Ref) { for m in things(l) { let r = on_timer(0.0, 0.0, Call::Perform(objc_retain(a), s, objc_retain(x)), 0); runloop::CFRunLoopAddTimer(o, r, m); CFRelease(r); } }
    - "cancelPerformSelectorsWithTarget:"(o, a: Ref) { runloop::cancel(o, a, 0, None) }
    - "cancelPerformSelector:target:argument:"(o, s: Sel, a: Ref, x: Ref) { runloop::cancel(o, a, s, Some(x)) }
}
/// Fa `s` di `o` nel thread di quel giro, e se serve aspetta.
unsafe fn elsewhere(l: Ref, o: Ref, s: Sel, a: Ref, wait: bool, modes: Ref) {
    if l == runloop::CFRunLoopGetCurrent() && wait { tell1(o, s, a); return; }
    let m = things(modes);
    let m = m.first().copied().unwrap_or(runloop::kCFRunLoopCommonModes as *const _ as Ref);
    let done = core::sync::atomic::AtomicU32::new(0);
    #[repr(C)] struct Mine { head: block::Block, o: Ref, s: Sel, a: Ref, done: *const core::sync::atomic::AtomicU32 }
    unsafe extern "C" fn go(m: *const Mine) { tell1((*m).o, (*m).s, (*m).a); objc_release((*m).o); objc_release((*m).a); let d = (*m).done; if !d.is_null() { (*d).store(1, core::sync::atomic::Ordering::Release); thread::wake(d, 1); } }
    let b = block::own(go as *const () as usize, &[objc_retain(o), s, objc_retain(a), if wait { &raw const done as usize } else { 0 }]);
    runloop::CFRunLoopPerformBlock(l, m, b as *mut _);
    block::_Block_release(b as *mut _);
    runloop::CFRunLoopWakeUp(l);
    while wait && done.load(core::sync::atomic::Ordering::Acquire) == 0 { thread::wait(&done, 0, core::ptr::null()); }
}
more! { NSObject;
    - "performSelector:withObject:afterDelay:"(o, s: Sel, a: Ref, d: f64) { started(on_timer(CFAbsoluteTimeGetCurrent() + d, 0.0, Call::Perform(objc_retain(o), s, objc_retain(a)), 0)); }
    - "performSelector:withObject:afterDelay:inModes:"(o, s: Sel, a: Ref, d: f64, l: Ref) { for m in things(l) { let r = on_timer(CFAbsoluteTimeGetCurrent() + d, 0.0, Call::Perform(objc_retain(o), s, objc_retain(a)), 0); runloop::CFRunLoopAddTimer(runloop::CFRunLoopGetCurrent(), r, m); CFRelease(r); } }
    - "performSelectorOnMainThread:withObject:waitUntilDone:"(o, s: Sel, a: Ref, w: bool) { elsewhere(runloop::CFRunLoopGetMain(), o, s, a, w, 0) }
    - "performSelectorOnMainThread:withObject:waitUntilDone:modes:"(o, s: Sel, a: Ref, w: bool, m: Ref) { elsewhere(runloop::CFRunLoopGetMain(), o, s, a, w, m) }
    - "performSelector:onThread:withObject:waitUntilDone:"(o, s: Sel, t: Ref, a: Ref, w: bool) { elsewhere(loop_of(t), o, s, a, w, 0) }
    - "performSelector:onThread:withObject:waitUntilDone:modes:"(o, s: Sel, t: Ref, a: Ref, w: bool, m: Ref) { elsewhere(loop_of(t), o, s, a, w, m) }
    - "performSelectorInBackground:withObject:"(o, s: Sel, a: Ref) { send!(&raw const NSThread as Ref, "detachNewThreadSelector:toTarget:withObject:", s, o, a => ()) }
    + "cancelPreviousPerformRequestsWithTarget:"(_c, o: Ref) { runloop::cancel(runloop::CFRunLoopGetCurrent(), o, 0, None) }
    + "cancelPreviousPerformRequestsWithTarget:selector:object:"(_c, o: Ref, s: Sel, a: Ref) { runloop::cancel(runloop::CFRunLoopGetCurrent(), o, s, Some(a)) }
}

// I thread.
#[derive(Default)]
struct Job { to: Ref, sel: Sel, arg: Ref, block: usize, name: Ref, bag: Ref, run: Ref, state: u8, stop: bool, main: bool }
unsafe extern "C" fn job_die(o: Ref) { let j = state::<Job>(o, 1); for r in [j.to, j.arg, j.name, j.bag] { objc_release(r); } if j.block != 0 { block::_Block_release(j.block as *mut _); } lose::<Job>(o, 1) }
unsafe fn job<'a>(o: Ref) -> &'a mut Job { state(o, 1) }
unsafe fn this() -> Ref { if me().object == 0 { let o = new(&NSThread); *job(o) = Job { main: thread::pthread_main_np() != 0, state: 1, ..Job::default() }; me().object = o; } me().object }
unsafe fn loop_of(t: Ref) -> Ref { if job(t).main { return runloop::CFRunLoopGetMain(); } while job(t).run == 0 { thread::sched_yield(); } job(t).run }
unsafe extern "C" fn body_of(o: usize) -> usize {
    me().object = o;
    job(o).run = runloop::CFRunLoopGetCurrent();
    let p = objc_autoreleasePoolPush();
    if job(o).name != 0 { thread::pthread_setname_np(send!(job(o).name, "UTF8String" => *const u8)); }
    send!(o, "main" => ());
    objc_autoreleasePoolPop(p);
    job(o).state = 2;
    tell("NSThreadWillExitNotification", o, 0);
    me().object = 0;
    objc_release(o);
    0
}
class! { NSThread: NSObject, 1 dies job_die;
    + "currentThread"(_c) -> Ref { this() }
    + "mainThread"(_c) -> Ref { static mut M: Ref = 0; if thread::pthread_main_np() != 0 { M = this(); } if M == 0 { let o = new(&NSThread); *job(o) = Job { main: true, state: 1, ..Job::default() }; M = o; } M }
    + "isMainThread"(_c) -> bool { thread::pthread_main_np() != 0 }
    + "isMultiThreaded"(_c) -> bool { true }
    + "sleepForTimeInterval:"(_c, s: f64) { if s > 0.0 { let t = [s as u64, ((s - (s as u64) as f64) * 1e9) as u64]; time::nanosleep(t.as_ptr(), core::ptr::null_mut()); } }
    + "sleepUntilDate:"(c, d: Ref) { send!(c, "sleepForTimeInterval:", send!(d, "timeIntervalSinceNow" => f64) => ()) }
    + "exit"(_c) { job(this()).state = 2; thread::pthread_exit(0); }
    + "detachNewThreadSelector:toTarget:withObject:"(c, s: Sel, o: Ref, a: Ref) { let t = send!(send!(c, "alloc"), "initWithTarget:selector:object:", o, s, a); send!(t, "start" => ()); objc_release(t) }
    + "detachNewThreadWithBlock:"(c, b: usize) { let t = send!(send!(c, "alloc"), "initWithBlock:", b); send!(t, "start" => ()); objc_release(t) }
    + "setThreadPriority:"(_c, _p: f64) -> bool { true }
    + "threadPriority"(_c) -> f64 { 0.5 }
    + "callStackSymbols"(_c) -> Ref { listing([]) }
    + "callStackReturnAddresses"(_c) -> Ref { listing([]) }
    - "initWithTarget:selector:object:"(o, to: Ref, sel: Sel, arg: Ref) -> Ref { *job(o) = Job { to: objc_retain(to), sel, arg: objc_retain(arg), ..Job::default() }; o }
    - "initWithBlock:"(o, b: usize) -> Ref { job(o).block = block::_Block_copy(b as *mut _) as usize; o }
    - "main"(o) { let j = job(o); if j.block != 0 { two(j.block, 0, core::ptr::null_mut()) } else if j.to != 0 { tell1(j.to, j.sel, j.arg); } }
    - "start"(o) { job(o).state = 1; let mut t = core::ptr::null_mut(); if thread::pthread_create(&mut t, core::ptr::null(), body_of as *const () as usize, objc_retain(o)) == 0 { thread::pthread_detach(t); } }
    - "isMainThread"(o) -> bool { job(o).main }
    - "isExecuting"(o) -> bool { job(o).state == 1 }
    - "isFinished"(o) -> bool { job(o).state == 2 }
    - "isCancelled"(o) -> bool { job(o).stop }
    - "cancel"(o) { job(o).stop = true; }
    - "name"(o) -> Ref { job(o).name }
    - "setName:"(o, n: Ref) { let n = send!(n, "copy"); objc_release(core::mem::replace(&mut job(o).name, n)); if me().object == o { thread::pthread_setname_np(send!(n, "UTF8String" => *const u8)); } }
    - "threadDictionary"(o) -> Ref { if job(o).bag == 0 { job(o).bag = empty_map(); } job(o).bag }
    - "setThreadPriority:"(_o, _p: f64) {}
    - "threadPriority"(_o) -> f64 { 0.5 }
    - "setQualityOfService:"(_o, _q: isize) {}
    - "qualityOfService"(_o) -> isize { -1 }
    - "setStackSize:"(_o, _n: usize) {}
    - "stackSize"(_o) -> usize { 512 << 10 }
}
/// Un lucchetto di `pthread`, e accanto una condizione e un numero.
struct Gate { lock: [u64; 8], cond: [u64; 6], value: isize }
unsafe fn gate<'a>(o: Ref) -> &'a mut Gate {
    let p = field(o, 1);
    if p != 0 { return &mut *(p as *mut Gate); }
    let mut g = Box::new(Gate { lock: [0; 8], cond: [0; 6], value: 0 });
    let mut a = [0u64; 2];
    thread::pthread_mutexattr_init(a.as_mut_ptr().cast());
    thread::pthread_mutexattr_settype(a.as_mut_ptr().cast(), if is_kind(o, &NSRecursiveLock.class) { 2 } else { 0 });
    thread::pthread_mutex_init(g.lock.as_mut_ptr().cast(), a.as_ptr().cast());
    thread::pthread_cond_init(g.cond.as_mut_ptr().cast(), core::ptr::null::<u8>() as _);
    let g = Box::into_raw(g) as usize;
    // Due thread che lo aprono insieme per la prima volta: vince uno.
    let c = core::sync::atomic::AtomicUsize::from_ptr((o + 8) as *mut usize);
    let g = match c.compare_exchange(0, g, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire) { Ok(_) => g, Err(old) => { drop(Box::from_raw(g as *mut Gate)); old } };
    &mut *(g as *mut Gate)
}
unsafe extern "C" fn gate_die(o: Ref) { if field(o, 1) != 0 { drop(Box::from_raw(field(o, 1) as *mut Gate)); } objc_release(field(o, 2)) }
unsafe fn shut(o: Ref) { thread::pthread_mutex_lock(gate(o).lock.as_mut_ptr().cast()); }
unsafe fn unshut(o: Ref) { thread::pthread_mutex_unlock(gate(o).lock.as_mut_ptr().cast()); }
/// Aspetta un segno; falso se arriva prima l'ora.
unsafe fn pause(o: Ref, d: Ref) -> bool {
    let g = gate(o);
    if d == 0 { thread::pthread_cond_wait(g.cond.as_mut_ptr().cast(), g.lock.as_mut_ptr().cast()); return true; }
    let s = send!(d, "timeIntervalSinceNow" => f64);
    if s <= 0.0 { return false; }
    let t = [s.min(1e9) as i64, ((s - (s as i64) as f64) * 1e9) as i64];
    thread::pthread_cond_timedwait_relative_np(g.cond.as_mut_ptr().cast(), g.lock.as_mut_ptr().cast(), &t) == 0
}
macro_rules! locks { ($($n:ident)*) => { $( class! { $n: NSObject, 2 dies gate_die;
    - "lock"(o) { shut(o) }
    - "unlock"(o) { unshut(o) }
    - "tryLock"(o) -> bool { thread::pthread_mutex_trylock(gate(o).lock.as_mut_ptr().cast()) == 0 }
    - "lockBeforeDate:"(o, d: Ref) -> bool { while thread::pthread_mutex_trylock(gate(o).lock.as_mut_ptr().cast()) != 0 { if send!(d, "timeIntervalSinceNow" => f64) <= 0.0 { return false; } time::usleep(1000); } true }
    - "name"(o) -> Ref { field(o, 2) }
    - "setName:"(o, n: Ref) { keep(o, 2, n) }
} )* } }
locks! { NSLock NSRecursiveLock NSCondition NSConditionLock }
more! { NSCondition;
    - "wait"(o) { pause(o, 0); }
    - "waitUntilDate:"(o, d: Ref) -> bool { pause(o, d) }
    - "signal"(o) { thread::pthread_cond_signal(gate(o).cond.as_mut_ptr().cast()); }
    - "broadcast"(o) { thread::pthread_cond_broadcast(gate(o).cond.as_mut_ptr().cast()); }
}
more! { NSConditionLock;
    - "initWithCondition:"(o, n: isize) -> Ref { gate(o).value = n; o }
    - "condition"(o) -> isize { gate(o).value }
    - "lockWhenCondition:"(o, n: isize) { shut(o); while gate(o).value != n { pause(o, 0); } }
    - "lockWhenCondition:beforeDate:"(o, n: isize, d: Ref) -> bool { shut(o); while gate(o).value != n { if !pause(o, d) && gate(o).value != n { unshut(o); return false; } } true }
    - "tryLockWhenCondition:"(o, n: isize) -> bool { if !send!(o, "tryLock" => bool) { return false; } if gate(o).value == n { return true; } unshut(o); false }
    - "unlockWithCondition:"(o, n: isize) { gate(o).value = n; thread::pthread_cond_broadcast(gate(o).cond.as_mut_ptr().cast()); unshut(o) }
    - "unlock"(o) { thread::pthread_cond_broadcast(gate(o).cond.as_mut_ptr().cast()); unshut(o) }
}

// I lavori in fila di Foundation, sopra quelli di `gcd.rs`.
#[derive(Default)]
struct Work { blocks: Vec<usize>, call: Ref, after: Vec<Ref>, then: usize, group: Ref, state: u8, stop: bool, name: Ref }
unsafe extern "C" fn work_die(o: Ref) { let w = state::<Work>(o, 1); for &b in w.blocks.iter().chain((w.then != 0).then_some(&w.then)) { block::_Block_release(b as *mut _); } for &a in &w.after { objc_release(a); } for r in [w.call, w.group, w.name] { objc_release(r); } lose::<Work>(o, 1) }
unsafe fn work<'a>(o: Ref) -> &'a mut Work { let w = state::<Work>(o, 1); if w.group == 0 { w.group = gcd::dispatch_group_create(); gcd::dispatch_group_enter(w.group); } w }
class! { NSOperation: NSObject, 1 dies work_die;
    - "main"(o) { for b in work(o).blocks.clone() { two(b, 0, core::ptr::null_mut()); } if work(o).call != 0 { send!(work(o).call, "invoke" => ()); } }
    - "start"(o) {
        for a in work(o).after.clone() { send!(a, "waitUntilFinished" => ()); }
        moved(o, "isExecuting", false);
        work(o).state = 1;
        moved(o, "isExecuting", true);
        if !send!(o, "isCancelled" => bool) { let p = objc_autoreleasePoolPush(); send!(o, "main" => ()); objc_autoreleasePoolPop(p); }
        moved(o, "isFinished", false);
        work(o).state = 2;
        moved(o, "isFinished", true);
        gcd::dispatch_group_leave(work(o).group);
        if work(o).then != 0 { two(work(o).then, 0, core::ptr::null_mut()); }
    }
    - "isCancelled"(o) -> bool { work(o).stop }
    - "cancel"(o) { work(o).stop = true; }
    - "isExecuting"(o) -> bool { work(o).state == 1 }
    - "isFinished"(o) -> bool { work(o).state == 2 }
    - "isReady"(o) -> bool { work(o).after.iter().all(|&a| send!(a, "isFinished" => bool)) }
    - "isConcurrent"(_o) -> bool { false }
    - "isAsynchronous"(_o) -> bool { false }
    - "addDependency:"(o, a: Ref) { work(o).after.push(objc_retain(a)); }
    - "dependencies"(o) -> Ref { listing(work(o).after.clone()) }
    - "setCompletionBlock:"(o, b: usize) { work(o).then = if b == 0 { 0 } else { block::_Block_copy(b as *mut _) as usize }; }
    - "waitUntilFinished"(o) { gcd::dispatch_group_wait(work(o).group, u64::MAX); }
    - "setQueuePriority:"(_o, _p: isize) {}
    - "queuePriority"(_o) -> isize { 0 }
    - "setQualityOfService:"(_o, _p: isize) {}
    - "setName:"(o, n: Ref) { objc_retain(n); objc_release(core::mem::replace(&mut work(o).name, n)) }
    - "name"(o) -> Ref { work(o).name }
}
class! { NSBlockOperation: NSOperation;
    + "blockOperationWithBlock:"(_c, b: usize) -> Ref { let o = new(&NSBlockOperation); work(o).blocks.push(block::_Block_copy(b as *mut _) as usize); auto(o) }
    - "addExecutionBlock:"(o, b: usize) { work(o).blocks.push(block::_Block_copy(b as *mut _) as usize) }
}
class! { NSInvocationOperation: NSOperation;
    - "initWithTarget:selector:object:"(o, a: Ref, s: Sel, x: Ref) -> Ref { let sig = send!(a, "methodSignatureForSelector:", s); let i = planned(sig); let p = state::<Plan>(i, 1); (p.args[0][0], p.args[1][0]) = (a as u64, s as u64); if let Some(v) = p.args.get_mut(2) { v[0] = x as u64; } send!(i, "retainArguments" => ()); work(o).call = objc_retain(i); o }
    - "initWithInvocation:"(o, i: Ref) -> Ref { work(o).call = objc_retain(i); o }
}
unsafe extern "C" fn crew_die(o: Ref) { for i in [1, 2, 3] { objc_release(field(o, i)); } }
unsafe extern "C" fn run_op(o: Ref) { if !send!(o, "isFinished" => bool) { send!(o, "start" => ()); } objc_release(o) }
// La fila, il gruppo di quelli in corso, il nome.
class! { NSOperationQueue: NSObject, 3 dies crew_die;
    + "mainQueue"(_c) -> Ref { static mut M: Ref = 0; if M == 0 { M = new(&NSOperationQueue); write(M, 1, gcd::main_queue()); write(M, 2, gcd::dispatch_group_create()); } M }
    + "currentQueue"(c) -> Ref { if thread::pthread_main_np() != 0 { send!(c, "mainQueue") } else { 0 } }
    - "init"(o) -> Ref { write(o, 1, gcd::dispatch_queue_create(core::ptr::null(), 1)); write(o, 2, gcd::dispatch_group_create()); o }
    - "addOperation:"(o, a: Ref) { gcd::dispatch_group_async_f(field(o, 2), field(o, 1), objc_retain(a), run_op as *const () as usize) }
    - "addOperations:waitUntilFinished:"(o, l: Ref, w: bool) { for a in things(l) { send!(o, "addOperation:", a => ()); } if w { for a in things(l) { send!(a, "waitUntilFinished" => ()); } } }
    - "addOperationWithBlock:"(o, b: usize) { gcd::dispatch_group_async(field(o, 2), field(o, 1), b) }
    - "addBarrierBlock:"(o, b: usize) { gcd::dispatch_barrier_async(field(o, 1), b) }
    - "waitUntilAllOperationsAreFinished"(o) { gcd::dispatch_group_wait(field(o, 2), u64::MAX); }
    - "cancelAllOperations"(_o) {}
    - "operationCount"(o) -> usize { gcd::left(field(o, 2)) }
    - "operations"(_o) -> Ref { listing([]) }
    - "setMaxConcurrentOperationCount:"(o, n: isize) { if field(o, 1) != gcd::main_queue() { gcd::wide(field(o, 1), n != 1); } }
    - "maxConcurrentOperationCount"(_o) -> isize { -1 }
    - "setSuspended:"(o, y: bool) { if y { gcd::dispatch_suspend(field(o, 1)) } else { gcd::dispatch_resume(field(o, 1)) } }
    - "isSuspended"(_o) -> bool { false }
    - "setQualityOfService:"(_o, _q: isize) {}
    - "setUnderlyingQueue:"(o, q: Ref) { keep(o, 1, q) }
    - "setName:"(o, n: Ref) { keep(o, 3, n) }
    - "name"(o) -> Ref { field(o, 3) }
}

class! { NSAutoreleasePool: NSObject, 1;
    + "addObject:"(_c, x: Ref) { objc_autorelease(x); }
    - "init"(o) -> Ref { write(o, 1, objc_autoreleasePoolPush()); o }
    - "addObject:"(_o, x: Ref) { objc_autorelease(x); }
    - "drain"(o) { send!(o, "release" => ()) }
    - "retain"(o) -> Ref { o }
    - "autorelease"(o) -> Ref { o }
    - "release"(o) { let p = field(o, 1); let_go(o); if p != 0 { objc_autoreleasePoolPop(p); } }
}

#[repr(C)] #[derive(Clone, Copy)] pub struct Version { major: isize, minor: isize, patch: isize }
fn version() -> Version { let mut n = mach::VERSION.split('.').map(|p| p.parse().unwrap_or(0)); let mut n = || n.next().unwrap_or(0); Version { major: n(), minor: n(), patch: n() } }
/// Un lavoro che avanza (`NSProgress`), coi lavori dentro di lui: ognuno vale i suoi `unità` di questo.
struct Climb { total: i64, done: i64, stopped: bool, held: bool, inside: Vec<(Ref, i64)> }
impl Default for Climb { fn default() -> Climb { Climb { total: 0, done: 0, stopped: false, held: false, inside: Vec::new() } } }
unsafe fn climb<'a>(o: Ref) -> &'a mut Climb { state::<Climb>(o, 1) }
unsafe fn part(o: Ref) -> f64 { let w = climb(o); if w.total <= 0 { return 0.0; } (w.done as f64 + w.inside.iter().map(|&(c, n)| n as f64 * part(c)).sum::<f64>()) / w.total as f64 }
unsafe extern "C" fn gone_work(o: Ref) { for (c, _) in core::mem::take(&mut climb(o).inside) { CFRelease(c); } lose::<Climb>(o, 1); for i in 2..6 { keep(o, i, 0); } }
class! { NSProgress: NSObject, 5 dies gone_work;
    + "progressWithTotalUnitCount:"(_c, n: i64) -> Ref { let p = new(&NSProgress); climb(p).total = n; auto(p) } + "discreteProgressWithTotalUnitCount:"(_c, n: i64) -> Ref { send!(&NSProgress.class as *const _ as Ref, "progressWithTotalUnitCount:", n) }
    + "progressWithTotalUnitCount:parent:pendingUnitCount:"(c, n: i64, up: Ref, of: i64) -> Ref { let p = send!(c, "progressWithTotalUnitCount:", n); if up != 0 { send!(up, "addChild:withPendingUnitCount:", p, of => ()); } p } + "currentProgress"(_c) -> Ref { 0 }
    - "initWithParent:userInfo:"(o, _p: Ref, d: Ref) -> Ref { if d != 0 { let m = send!(d, "mutableCopy"); keep(o, 3, m); CFRelease(m); } o } - "addChild:withPendingUnitCount:"(o, c: Ref, n: i64) { CFRetain(c); climb(o).inside.push((c, n)); }
    - "totalUnitCount"(o) -> i64 { climb(o).total } - "setTotalUnitCount:"(o, n: i64) { climb(o).total = n; } - "completedUnitCount"(o) -> i64 { climb(o).done } - "setCompletedUnitCount:"(o, n: i64) { moved(o, "fractionCompleted", false); climb(o).done = n; moved(o, "fractionCompleted", true); }
    - "fractionCompleted"(o) -> f64 { part(o) } - "isFinished"(o) -> bool { let w = climb(o); w.total > 0 && part(o) >= 1.0 } - "isIndeterminate"(o) -> bool { let w = climb(o); w.total < 0 || w.done < 0 || w.total == 0 && w.done == 0 }
    - "cancel"(o) { let w = climb(o); if !w.stopped { w.stopped = true; for &(c, _) in &w.inside { send!(c, "cancel" => ()); } let f = field(o, 5); if f != 0 { core::mem::transmute::<usize, extern "C" fn(Ref)>(*((f + 16) as *const usize))(f); } } } - "isCancelled"(o) -> bool { climb(o).stopped }
    - "pause"(o) { climb(o).held = true; } - "resume"(o) { climb(o).held = false; } - "isPaused"(o) -> bool { climb(o).held } - "setCancellationHandler:"(o, f: Ref) { let f = block::_Block_copy(f as *mut _) as usize; keep(o, 5, f); CFRelease(f); }
    - "kind"(o) -> Ref { field(o, 2) } - "setKind:"(o, k: Ref) { keep(o, 2, k) } - "localizedDescription"(o) -> Ref { field(o, 4) } - "setLocalizedDescription:"(o, t: Ref) { keep(o, 4, t) }
    - "userInfo"(o) -> Ref { if field(o, 3) == 0 { let m = empty_map(); keep(o, 3, m); CFRelease(m); } field(o, 3) } - "setUserInfoObject:forKey:"(o, v: Ref, k: Ref) { let m = send!(o, "userInfo"); if v == 0 { send!(m, "removeObjectForKey:", k => ()) } else { send!(m, "setObject:forKey:", v, k => ()) } }
    - "setCancellable:"(_o, _s: bool) {} - "setPausable:"(_o, _s: bool) {} - "isCancellable"(_o) -> bool { true } - "isPausable"(_o) -> bool { false }
    - "publish"(_o) {} - "unpublish"(_o) {} - "becomeCurrentWithPendingUnitCount:"(_o, _n: i64) {} - "resignCurrent"(_o) {} - "setLocalizedAdditionalDescription:"(_o, _t: Ref) {} - "localizedAdditionalDescription"(_o) -> Ref { 0 }
}
class! { NSProcessInfo: NSObject, 1 dies die1;
    + "processInfo"(_c) -> Ref { static mut P: Ref = 0; only(&raw mut P, &NSProcessInfo) }
    - "arguments"(_o) -> Ref { let (n, v) = (*dyld::_NSGetArgc(), *dyld::_NSGetArgv()); auto(listed((0..n as usize).map(|i| cf::new(&text(*v.add(i)))).collect())) }
    - "environment"(_o) -> Ref { let r = empty_map(); let mut p = stdlib::environ; while !p.is_null() && !(*p).is_null() { let e = text(*p); if let Some((k, v)) = e.split_once('=') { let (k, v) = (words(k), words(v)); CFDictionarySetValue(r, k, v); } p = p.add(1); } auto(r) }
    - "processName"(o) -> Ref { if field(o, 1) == 0 { keep(o, 1, words(&text(dyld::getprogname()))); } field(o, 1) }
    - "setProcessName:"(o, n: Ref) { keep(o, 1, n) }
    - "processIdentifier"(_o) -> i32 { proc::getpid() }
    - "globallyUniqueString"(_o) -> Ref { words(&alloc::format!("{}-{}", shown(auto(CFUUIDCreate(0))), proc::getpid())) }
    - "hostName"(_o) -> Ref { let mut b = [0u8; 256]; mach::gethostname(b.as_mut_ptr(), 256); words(&text(b.as_ptr())) }
    - "userName"(_o) -> Ref { folder::NSUserName() }
    - "fullUserName"(_o) -> Ref { folder::NSUserName() }
    - "operatingSystem"(_o) -> usize { 5 }
    - "operatingSystemName"(_o) -> Ref { words("NSMACHOperatingSystem") }
    - "operatingSystemVersion"(_o) -> Version { version() }
    - "operatingSystemVersionString"(_o) -> Ref { words(&["Version ", mach::VERSION, " (Build 25A354)"].concat()) }
    - "isOperatingSystemAtLeastVersion:"(_o, v: Version) -> bool { let w = version(); (w.major, w.minor, w.patch) >= (v.major, v.minor, v.patch) }
    - "processorCount"(_o) -> usize { mach::cores() as usize }
    - "activeProcessorCount"(_o) -> usize { mach::cores() as usize }
    - "physicalMemory"(_o) -> u64 { let mut s = [0u64; 16]; raw!(99, s.as_mut_ptr()); s[4] * (s[13] as u32 as u64).max(1) }
    - "systemUptime"(_o) -> f64 { time::nanos(1) as f64 / 1e9 }
    - "beginActivityWithOptions:reason:"(_o, _h: usize, _r: Ref) -> Ref { auto(new(&NSObject)) }
    - "performActivityWithOptions:reason:usingBlock:"(_o, _h: usize, _r: Ref, b: usize) { two(b, 0, core::ptr::null_mut()) }
    - "endActivity:"(_o, _a: Ref) {}
    - "disableAutomaticTermination:"(_o, _r: Ref) {}
    - "enableAutomaticTermination:"(_o, _r: Ref) {}
    - "setAutomaticTerminationSupportEnabled:"(_o, _y: bool) {}
    - "disableSuddenTermination"(_o) {}
    - "enableSuddenTermination"(_o) {}
    - "isLowPowerModeEnabled"(_o) -> bool { false }
    - "isMacCatalystApp"(_o) -> bool { false }
    - "isiOSAppOnMac"(_o) -> bool { false }
    - "thermalState"(_o) -> isize { 0 }
}
class! { NSAssertionHandler: NSObject; + "currentHandler"(_c) -> Ref { static mut H: Ref = 0; only(&raw mut H, &NSAssertionHandler) } }
unsafe extern "C" fn v_wrong(_o: Ref, _s: Sel, m: Sel, w: Ref, file: Ref, va: fmt::Va) { let (line, f) = (fmt::next(va), fmt::next(va) as Ref); let r = if f == 0 { String::new() } else { string(auto(CFStringCreateWithFormatAndArguments(0, 0, f, va))) }; say!("*** Assertion failure in -[{} {}], {}:{}\n", name_of(w), text(m as *const u8), t(file), line); raise("NSInternalInconsistencyException", &r) }
unsafe extern "C" fn v_wrong_f(_o: Ref, _s: Sel, n: Ref, file: Ref, line: usize, va: fmt::Va) { let f = fmt::next(va) as Ref; let r = if f == 0 { String::new() } else { string(auto(CFStringCreateWithFormatAndArguments(0, 0, f, va))) }; say!("*** Assertion failure in {}, {}:{}\n", t(n), t(file), line); raise("NSInternalInconsistencyException", &r) }
variadic! { _hmac_wrong 5 v_wrong; _hmac_wrong_f 5 v_wrong_f; }
loose! { NSAssertionHandler; - "handleFailureInMethod:object:file:lineNumber:description:" ";Sel;Ref;Ref;isize;Ref" _hmac_wrong; - "handleFailureInFunction:file:lineNumber:description:" ";Ref;Ref;isize;Ref" _hmac_wrong_f; }

fn span_of(t: &str) -> Vec<f64> { t.split(|c: char| !(c.is_ascii_digit() || ".-+eE".contains(c))).filter_map(|p| p.parse().ok()).collect() }
c! {
    fn NSLogv(f: Ref, va: fmt::Va) {
        let m = CFStringCreateWithFormatAndArguments(0, 0, f, va);
        let n = time::nanos(0) as f64 / 1e9;
        say!("{}.{:03} {}[{}:{}] {}\n", time::written("%Y-%m-%d %H:%M:%S", n, Some("")), ((n - math::floor(n)) * 1000.0) as u32, text(dyld::getprogname()), proc::getpid(), me().tid, string(m));
        CFRelease(m)
    }
    fn NSSetUncaughtExceptionHandler(f: usize) { LAST = f; }
    fn NSGetUncaughtExceptionHandler() -> usize { LAST }
    fn NSClassFromString(n: Ref) -> Ref { if n == 0 { 0 } else { named(string(n).as_bytes()) as Ref } }
    fn NSStringFromClass(c: Ref) -> Ref { if c == 0 { 0 } else { words(&text(class_getName(c as *mut Class))) } }
    fn NSSelectorFromString(n: Ref) -> Sel { if n == 0 { 0 } else { sel_registerName([string(n), "\0".into()].concat().as_ptr()) } }
    fn NSStringFromSelector(s: Sel) -> Ref { if s == 0 { 0 } else { words(&text(s as *const u8)) } }
    fn NSProtocolFromString(n: Ref) -> usize { protocol(string(n).as_bytes()) as usize }
    fn NSStringFromProtocol(p: *const Protocol) -> Ref { words(&text((*p).name)) }
    fn NSGetSizeAndAlignment(t: *const u8, n: *mut usize, a: *mut usize) -> *const u8 { let k = bytes(t); let s = runtime::span(k); let m = measure(&k[..s]); if !n.is_null() { *n = m.0; } if !a.is_null() { *a = m.1; } t.add(s) }
    fn NSPageSize() -> usize { 4096 }
    fn NSAllocateObject(c: Ref, more: usize, _z: usize) -> Ref { make(c as *mut Class, more) }
    fn NSDeallocateObject(o: Ref) { runtime::object_dispose(o); }
    fn NSShouldRetainWithZone(_o: Ref, _z: usize) -> bool { true }
    fn NSDefaultMallocZone() -> usize { 0 }
    fn NSStringFromRange(r: Range) -> Ref { words(&alloc::format!("{{{}, {}}}", r.at, r.n)) }
    fn NSRangeFromString(t: Ref) -> Range { let v = span_of(&string(t)); Range { at: v.first().map_or(0, |v| *v as isize), n: v.get(1).map_or(0, |v| *v as isize) } }
    fn NSIntersectionRange(a: Range, b: Range) -> Range { let s = a.at.max(b.at); let e = (a.at + a.n).min(b.at + b.n); if e <= s { Range { at: 0, n: 0 } } else { Range { at: s, n: e - s } } }
    fn NSUnionRange(a: Range, b: Range) -> Range { let s = a.at.min(b.at); Range { at: s, n: (a.at + a.n).max(b.at + b.n) - s } }
    fn NSStringFromPoint(p: Point) -> Ref { words(&alloc::format!("{{{}, {}}}", p.x, p.y)) }
    fn NSStringFromSize(p: Size) -> Ref { words(&alloc::format!("{{{}, {}}}", p.w, p.h)) }
    fn NSStringFromRect(r: Rect) -> Ref { words(&alloc::format!("{{{{{}, {}}}, {{{}, {}}}}}", r.at.x, r.at.y, r.size.w, r.size.h)) }
    fn NSPointFromString(t: Ref) -> Point { let v = span_of(&string(t)); Point { x: v.first().copied().unwrap_or(0.0), y: v.get(1).copied().unwrap_or(0.0) } }
    fn NSSizeFromString(t: Ref) -> Size { let p = NSPointFromString(t); Size { w: p.x, h: p.y } }
    fn NSRectFromString(t: Ref) -> Rect { let v = span_of(&string(t)); let g = |i: usize| v.get(i).copied().unwrap_or(0.0); Rect { at: Point { x: g(0), y: g(1) }, size: Size { w: g(2), h: g(3) } } }
}
