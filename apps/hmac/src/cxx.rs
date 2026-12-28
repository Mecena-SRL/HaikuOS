//! Quello che un programma in C++ chiede al sistema sotto `libc++`: lanciare e prendere eccezioni, riconoscere i tipi a programma
//! avviato (`dynamic_cast`), `new` e `delete`, le eccezioni della libreria standard. Dalla specifica «Itanium C++ ABI».
use crate::thread::me;
use crate::unwind::*;
use crate::*;
use core::sync::atomic::{AtomicIsize, Ordering::*};
use core::ptr::{null, null_mut};

/// Quello che descrive un tipo: la tabella di funzioni dice di che genere è, poi il nome, poi le cose di quel genere.
#[repr(C)]
pub struct Type { kind: *const usize, name: *const u8, more: [*const u8; 2] }
type Drop = unsafe extern "C" fn(*mut u8) -> *mut u8;

/// Sta subito prima dell'oggetto lanciato.
#[repr(C, align(16))]
pub struct Head {
    refs: usize,
    ty: *const Type,
    drop: Option<Drop>,
    /// L'oggetto vero, se questa è un'altra testa della stessa eccezione (`std::rethrow_exception`).
    first: *mut u8,
    /// Quanti `catch` la tengono; sotto zero: qualcuno l'ha rilanciata.
    holders: isize,
    next: *mut Head,
    /// Deciso nel primo giro: dove riprende il programma, quale `catch`, e l'oggetto come lo vuole lui.
    land: usize,
    pick: isize,
    seen: *mut u8,
    pad: usize,
    thrown: Thrown,
}
const HEAD: usize = size_of::<Head>();
const MINE: u64 = 0x434C_4E47_432B_2B00;

unsafe fn head(e: *mut Thrown) -> *mut Head { e.byte_sub(HEAD - size_of::<Thrown>()).cast() }
unsafe fn of(o: *mut u8) -> *mut Head { o.sub(HEAD).cast() }
unsafe fn object(h: *mut Head) -> *mut u8 { if (*h).first.is_null() { h.cast::<u8>().add(HEAD) } else { (*h).first } }
unsafe fn mine(e: *mut Thrown) -> bool { (*e).class >> 8 == MINE >> 8 }

// I tipi.
unsafe fn is(t: *const Type, k: *const Table) -> bool { (*t).kind == at(k) }
impl Type {
    /// Su Apple Silicon il bit più alto dice che lo stesso nome può stare in più librerie.
    fn name(&self) -> *const u8 { (self.name as usize & !(1 << 63)) as *const u8 }
}
unsafe fn same(a: *const Type, b: *const Type) -> bool { a == b || (*a).name() == (*b).name() || string::strcmp((*a).name(), (*b).name()) == 0 }
/// Passa in rassegna `t` e tutte le sue classi di base: tipo, posto nell'oggetto `p`, e se ci si arriva solo per vie pubbliche.
unsafe fn bases(t: *const Type, p: *mut u8, open: bool, f: &mut dyn FnMut(*const Type, *mut u8, bool)) {
    f(t, p, open);
    if is(t, &ONE) { bases((*t).more[0] as _, p, open, f); }
    if is(t, &MANY) {
        let list = t.cast::<u8>().add(24) as *const [isize; 2];
        for i in 0..(*t).more[0] as usize >> 32 {
            let [b, w] = *list.add(i);
            // Una base virtuale sta dove dice la tabella dell'oggetto; senza oggetto non serve saperlo.
            let off = if w & 1 == 0 { w >> 8 } else if p.is_null() { 0 } else { *(*(p as *const *const u8)).offset(w >> 8).cast::<isize>() };
            bases(b as _, if p.is_null() { p } else { p.offset(off) }, open && w & 2 != 0, f);
        }
    }
}
/// `p`, di tipo `from`, visto come la sua base `to`, se è una sola e pubblica.
unsafe fn up(from: *const Type, p: *mut u8, to: *const Type) -> Option<*mut u8> {
    let (mut found, mut many, mut ok): (Option<*mut u8>, bool, bool) = (None, false, false);
    bases(from, p, true, &mut |t, q, open| if same(t, to) { many |= found.is_some_and(|f| f != q); found = Some(q); ok |= open; });
    found.filter(|_| ok && !many)
}
/// Un `catch` di tipo `want` prende l'oggetto `o` di tipo `t`? Se sì, il puntatore che riceve.
unsafe fn takes(want: *const Type, t: *const Type, o: *mut u8) -> Option<*mut u8> {
    // Un oggetto di Objective-C lo prende chi vuole la sua classe, una sopra, o uno qualunque.
    if is(want, &OBJECT) || is(t, &OBJECT) {
        let c = (*want).more[0] as *const objc::Class;
        return ((*want).kind == (*t).kind && (c.is_null() || objc::is_kind(*(o as *const usize), c))).then_some(o);
    }
    if is(want, &POINTER) || is(want, &MEMBER) {
        if same(t, &raw const TI_NULL) { return Some(null_mut()); }
        if (*t).kind != (*want).kind { return None; }
        let p = *(o as *const *mut u8);
        let (a, b) = ((*want).more, (*t).more);
        // Si può aggiungere `const` e simili, e togliere `noexcept`: mai il contrario.
        if b[0] as usize & !(a[0] as usize) & 7 != 0 || a[0] as usize & !(b[0] as usize) & 0x60 != 0 { return None; }
        let (a, b) = (a[1] as *const Type, b[1] as *const Type);
        if same(a, b) { return Some(if is(want, &POINTER) { p } else { o }); }
        if same(a, &raw const TI_VOID) && !is(b, &FUNCTION) { return Some(p); }
        return if is(b, &ONE) || is(b, &MANY) { up(b, p, a) } else { None };
    }
    if same(want, t) { return Some(o); }
    if is(t, &ONE) || is(t, &MANY) { up(t, o, want) } else { None }
}

// Le eccezioni.
/// Le tabelle di una funzione: per il punto `ip`, dove si riprende e il numero che dice perché.
enum Found { Nothing, Clean(usize), Catch(usize, isize, *mut u8), Forbidden }
unsafe fn search(f: *mut Frame, e: *mut Thrown) -> Found {
    let mut p = _Unwind_GetLanguageSpecificData(f);
    if p == 0 { return Found::Nothing; }
    let mut before = 0;
    let start = _Unwind_GetRegionStart(f);
    let at = _Unwind_GetIPInfo(f, &mut before) - (before == 0) as usize - start;
    let byte = |p: &mut usize| { *p += 1; rd::<u8>(*p - 1) };
    let how = byte(&mut p);
    let lands = if how == 0xFF { start } else { pointer(&mut p, how) };
    let types = byte(&mut p);
    let last = if types == 0xFF { 0 } else { let n = uleb(&mut p); p + n };
    let how = byte(&mut p);
    let n = uleb(&mut p);
    let actions = p + n;
    let (ty, o) = if mine(e) { let h = head(e); (if (*h).first.is_null() { (*h).ty } else { (*of((*h).first)).ty }, object(h)) } else { (null(), e.add(1).cast()) };
    let size = match types & 15 { 2 | 10 => 2, 3 | 11 => 4, _ => 8 };
    let kind = |i: usize| { let mut p = last - i * size; pointer(&mut p, types) as *const Type };
    while p < actions {
        let (from, len, land, act) = (pointer(&mut p, how & 15), pointer(&mut p, how & 15), pointer(&mut p, how & 15), uleb(&mut p));
        if at < from { break; }
        if at >= from + len { continue; }
        if land == 0 { return Found::Nothing; }
        let land = lands + land;
        if act == 0 { return Found::Clean(land); }
        let (mut a, mut clean) = (actions + act - 1, false);
        loop {
            let k = sleb(&mut a);
            let here = a;
            let next = sleb(&mut a);
            if k > 0 {
                let want = kind(k as usize);
                if want.is_null() { return Found::Catch(land, k, o); }
                if !ty.is_null() { if let Some(o) = takes(want, ty, o) { return Found::Catch(land, k, o); } }
            } else if k < 0 {
                // `throw(A, B)` del C++ vecchio: se non è uno di questi, si ferma qui.
                let mut l = last + (-k) as usize - 1;
                let mut ok = false;
                loop { let i = uleb(&mut l); if i == 0 { break; } ok |= !ty.is_null() && takes(kind(i), ty, o).is_some(); }
                if !ok { return Found::Catch(land, k, o); }
            } else { clean = true; }
            if next == 0 { return if clean { Found::Clean(land) } else { Found::Nothing }; }
            a = here.wrapping_add_signed(next);
        }
    }
    // Un punto che non è in tabella: una funzione `noexcept`.
    Found::Forbidden
}

static mut TERMINATE: Option<extern "C" fn()> = None;
static mut UNEXPECTED: Option<extern "C" fn()> = None;
static mut NEW: Option<extern "C" fn()> = None;
/// Il nome di un tipo com'è scritto nel sorgente, per i casi semplici.
unsafe fn pretty(t: *const Type) -> alloc::string::String {
    let n = text((*t).name());
    let mut s = n.trim_start_matches(['N', 'K']);
    let mut o = alloc::string::String::new();
    loop {
        if let Some(r) = s.strip_prefix("St3__1") { o += "std::"; s = r; } else if let Some(r) = s.strip_prefix("St") { o += "std::"; s = r; }
        let d = s.bytes().take_while(u8::is_ascii_digit).count();
        let Some(w) = s[..d].parse::<usize>().ok().and_then(|k| s.get(d..d + k)) else { break };
        o += w;
        s = &s[d + w.len()..];
        if s.starts_with(|c: char| c.is_ascii_digit()) { o += "::"; }
    }
    if s.is_empty() || s == "E" { if !o.is_empty() { return o; } }
    match n.as_str() { "i" => "int".into(), "PKc" => "char const*".into(), "Pc" => "char*".into(), "d" => "double".into(), "l" => "long".into(), "j" => "unsigned int".into(), "b" => "bool".into(), _ => n }
}
extern "C" fn unhandled() {
    // SAFETY: la prima della lista, se c'è, è viva: qualcuno la tiene.
    unsafe {
        let h = me().caught;
        if h.is_null() { say!("libc++abi: terminating\n"); sys::abort(); }
        let (o, e) = (object(h), &raw mut (*h).thrown);
        if !mine(e) { say!("libc++abi: terminating due to uncaught foreign exception\n"); sys::abort(); }
        let t = (*of(o)).ty;
        if core::ptr::eq((*t).kind, at(&raw const OBJECT)) { notes::uncaught(*(o as *const usize)); sys::abort(); }
        match takes(&raw const TI_exception, t, o) {
            Some(x) => { let what = *(*(x as *const *const unsafe extern "C" fn(*mut u8) -> *const u8)).add(2); say!("libc++abi: terminating due to uncaught exception of type {}: {}\n", pretty(t), text(arm::fun(what)(x))) }
            None => say!("libc++abi: terminating due to uncaught exception of type {}\n", pretty(t)),
        }
        sys::abort()
    }
}
unsafe fn lose(e: *mut Thrown) -> ! {
    if !e.is_null() { __cxa_begin_catch(e); }
    _ZSt9terminatev()
}
/// L'eccezione parte da `r`, la funzione che l'ha chiesta.
unsafe fn fly(h: *mut Head, r: *const Regs) -> ! {
    me().flying += 1;
    raise(&mut (*h).thrown, r);
    lose(&mut (*h).thrown)
}
unsafe extern "C" fn clean(_why: i32, e: *mut Thrown) {
    let h = head(e);
    let other = !(*h).first.is_null();
    release(object(h));
    if other { malloc::free(h.cast()); }
}
pub unsafe extern "C" fn throw(o: *mut u8, t: *const Type, d: Option<Drop>, r: *const Regs) -> ! {
    __cxa_init_primary_exception(o, t, d);
    (*of(o)).refs = 1;
    fly(of(o), r)
}
unsafe extern "C" fn rethrow(r: *const Regs) -> ! {
    let h = me().caught;
    if h.is_null() { _ZSt9terminatev(); }
    if mine(&mut (*h).thrown) { (*h).holders = -(*h).holders; me().flying += 1; } else { me().caught = null_mut(); }
    again(&mut (*h).thrown, r);
    lose(&mut (*h).thrown)
}
unsafe extern "C" fn rethrow_first(o: *mut u8, r: *const Regs) {
    if o.is_null() { return; }
    let h: *mut Head = malloc::calloc(1, HEAD).cast();
    ((*h).first, (*h).thrown.class, (*h).thrown.clean) = (o, MINE | 1, Some(clean as _));
    __cxa_increment_exception_refcount(o);
    fly(h, r)
}
/// Le eccezioni che lanciamo noi: solo la tabella delle funzioni.
unsafe fn simple(t: *const Type, v: *const Table, r: *const Regs) -> ! {
    let o = __cxa_allocate_exception(8);
    *(o as *mut *const usize) = at(v);
    throw(o, t, None, r)
}
unsafe extern "C" fn bad_alloc(r: *const Regs) -> ! { simple(&raw const TI_bad_alloc, &raw const VT_bad_alloc, r) }
unsafe extern "C" fn bad_length(r: *const Regs) -> ! { simple(&raw const TI_bad_length, &raw const VT_bad_length, r) }
unsafe extern "C" fn bad_cast(r: *const Regs) -> ! { simple(&raw const TI_bad_cast, &raw const VT_bad_cast, r) }
unsafe extern "C" fn bad_typeid(r: *const Regs) -> ! { simple(&raw const TI_bad_typeid, &raw const VT_bad_typeid, r) }
climb! { __cxa_throw "rcx" throw; __cxa_rethrow "rdi" rethrow; __cxa_rethrow_primary_exception "rsi" rethrow_first; __cxa_bad_cast "rdi" bad_cast; __cxa_bad_typeid "rdi" bad_typeid; __cxa_throw_bad_array_new_length "rdi" bad_length; bad_new "rdi" bad_alloc; }

unsafe fn release(o: *mut u8) {
    if o.is_null() { return; }
    let h = of(o);
    if core::sync::atomic::AtomicUsize::from_ptr(&raw mut (*h).refs).fetch_sub(1, core::sync::atomic::Ordering::AcqRel) == 1 { if let Some(d) = arm::fun((*h).drop) { d(o); } malloc::free(h.cast()); }
}

/// `new`: riprova finché il programma sa liberare memoria (`set_new_handler`); se no dà nullo.
unsafe extern "C" fn fresh(n: usize, al: usize) -> *mut u8 {
    loop {
        let p = if al <= 16 { malloc::malloc(n.max(1)) } else { malloc::aligned_alloc(al, n.max(1)) };
        if !p.is_null() { return p; }
        match arm::fun(NEW) { Some(f) => f(), None => return p }
    }
}
/// Il `new` che lancia: se manca memoria l'eccezione parte da chi l'ha chiamato.
#[unsafe(naked)]
unsafe extern "C" fn new() { core::arch::naked_asm!("mov esi, 16", "jmp {}", sym new_aligned) }
#[unsafe(naked)]
unsafe extern "C" fn new_aligned() { core::arch::naked_asm!("push rbp", "mov rbp, rsp", "call {}", "pop rbp", "test rax, rax", "jz 2f", "ret", "2: jmp {}", sym fresh, sym bad_new) }
unsafe extern "C" fn quiet(n: usize) -> *mut u8 { fresh(n, 16) }
also! {
    "_Znwm" new; "_Znam" new; "_ZnwmSt11align_val_t" new_aligned; "_ZnamSt11align_val_t" new_aligned;
    "_ZnwmRKSt9nothrow_t" quiet; "_ZnamRKSt9nothrow_t" quiet; "_ZnwmSt11align_val_tRKSt9nothrow_t" fresh; "_ZnamSt11align_val_tRKSt9nothrow_t" fresh;
    "_ZdlPv" malloc::free; "_ZdaPv" malloc::free; "_ZdlPvm" malloc::free; "_ZdaPvm" malloc::free; "_ZdlPvSt11align_val_t" malloc::free; "_ZdaPvSt11align_val_t" malloc::free;
    "_ZdlPvmSt11align_val_t" malloc::free; "_ZdaPvmSt11align_val_t" malloc::free; "_ZdlPvRKSt9nothrow_t" malloc::free; "_ZdaPvRKSt9nothrow_t" malloc::free;
    "_ZdlPvSt11align_val_tRKSt9nothrow_t" malloc::free; "_ZdaPvSt11align_val_tRKSt9nothrow_t" malloc::free;
    "__cxa_thread_atexit" thread::_tlv_atexit; "__cxa_deleted_virtual" __cxa_pure_virtual; "__cxa_get_globals_fast" __cxa_get_globals; "__cxa_call_terminate" stop;
}
unsafe extern "C" fn stop(e: *mut Thrown) -> ! { lose(e) }

c! {
    fn __gxx_personality_v0(_v: i32, act: i32, _class: u64, e: *mut Thrown, f: *mut Frame) -> i32 {
        // La funzione che ha detto di sì al primo giro: la risposta è già pronta.
        let (land, pick) = if act & 4 != 0 && mine(e) { ((*head(e)).land, (*head(e)).pick) } else {
            match search(f, e) {
                Found::Nothing => return 8,
                Found::Forbidden => lose(e),
                Found::Catch(l, k, o) => {
                    if act & 1 != 0 { if mine(e) { let h = head(e); ((*h).land, (*h).pick, (*h).seen) = (l, k, o); } return 6; }
                    if act & 4 == 0 && act & 8 == 0 { return 8; }
                    (l, k)
                }
                Found::Clean(l) => { if act & 1 != 0 { return 8; } (l, 0) }
            }
        };
        _Unwind_SetGR(f, 0, e as usize);
        _Unwind_SetGR(f, 1, pick as usize);
        _Unwind_SetIP(f, land);
        7
    }
    fn __cxa_allocate_exception(n: usize) -> *mut u8 { let p = malloc::calloc(1, HEAD + n); if p.is_null() { _ZSt9terminatev(); } p.add(HEAD) }
    fn __cxa_free_exception(o: *mut u8) { malloc::free(o.sub(HEAD)) }
    fn __cxa_init_primary_exception(o: *mut u8, t: *const Type, d: Option<Drop>) -> *mut Head { let h = of(o); ((*h).ty, (*h).drop, (*h).thrown.class, (*h).thrown.clean) = (t, d, MINE, Some(clean as _)); h }
    fn __cxa_get_exception_ptr(e: *mut Thrown) -> *mut u8 { (*head(e)).seen }
    fn __cxa_begin_catch(e: *mut Thrown) -> *mut u8 {
        let (h, t) = (head(e), me());
        if !mine(e) { if !t.caught.is_null() { _ZSt9terminatev(); } t.caught = h; return e.add(1).cast(); }
        (*h).holders = (*h).holders.abs() + 1;
        if h != t.caught { (*h).next = t.caught; t.caught = h; }
        t.flying = t.flying.saturating_sub(1);
        (*h).seen
    }
    fn __cxa_end_catch() {
        let (h, t) = (me().caught, me());
        if h.is_null() { return; }
        if !mine(&mut (*h).thrown) { t.caught = null_mut(); return _Unwind_DeleteException(&mut (*h).thrown); }
        if (*h).holders < 0 { (*h).holders += 1; if (*h).holders == 0 { t.caught = (*h).next; } return; }
        (*h).holders -= 1;
        if (*h).holders == 0 { t.caught = (*h).next; clean(0, &mut (*h).thrown); }
    }
    fn __cxa_current_exception_type() -> *const Type { let h = me().caught; if h.is_null() || !mine(&mut (*h).thrown) { null() } else { (*of(object(h))).ty } }
    fn __cxa_current_primary_exception() -> *mut u8 { let h = me().caught; if h.is_null() || !mine(&mut (*h).thrown) { return null_mut(); } let o = object(h); __cxa_increment_exception_refcount(o); o }
    fn __cxa_increment_exception_refcount(o: *mut u8) { if !o.is_null() { core::sync::atomic::AtomicUsize::from_ptr(&raw mut (*of(o)).refs).fetch_add(1, core::sync::atomic::Ordering::AcqRel); } }
    fn __cxa_decrement_exception_refcount(o: *mut u8) { release(o) }
    fn __cxa_uncaught_exceptions() -> u32 { me().flying }
    fn __cxa_uncaught_exception() -> bool { me().flying > 0 }
    fn __cxa_get_globals() -> *mut u8 { (&raw mut me().caught).cast() }
    fn __cxa_call_unexpected(e: *mut Thrown) { __cxa_begin_catch(e); if let Some(f) = arm::fun(UNEXPECTED) { f(); } _ZSt9terminatev() }
    fn __cxa_pure_virtual() { say!("libc++abi: Pure virtual function called!\n"); sys::abort() }
    fn _ZSt9terminatev() -> ! { arm::fun(TERMINATE).unwrap_or(unhandled)(); sys::abort() }
    fn _ZSt10unexpectedv() { if let Some(f) = arm::fun(UNEXPECTED) { f(); } _ZSt9terminatev() }
    fn _ZSt13set_terminatePFvvE(f: Option<extern "C" fn()>) -> Option<extern "C" fn()> { core::mem::replace(&mut TERMINATE, f).or(Some(unhandled)) }
    fn _ZSt13get_terminatev() -> Option<extern "C" fn()> { TERMINATE.or(Some(unhandled)) }
    fn _ZSt14set_unexpectedPFvvE(f: Option<extern "C" fn()>) -> Option<extern "C" fn()> { core::mem::replace(&mut UNEXPECTED, f) }
    fn _ZSt14get_unexpectedv() -> Option<extern "C" fn()> { UNEXPECTED }
    fn _ZSt15set_new_handlerPFvvE(f: Option<extern "C" fn()>) -> Option<extern "C" fn()> { core::mem::replace(&mut NEW, f) }
    fn _ZSt15get_new_handlerv() -> Option<extern "C" fn()> { NEW }

    // Una variabile `static` dentro una funzione si prepara una volta sola: il primo byte dice «pronta», la seconda metà a che punto è.
    fn __cxa_guard_acquire(g: *mut u32) -> i32 {
        let s = core::sync::atomic::AtomicU32::from_ptr(g.add(1));
        loop {
            if core::ptr::read_volatile(g as *const u8) != 0 { return 0; }
            match s.compare_exchange(0, 1, core::sync::atomic::Ordering::Acquire, core::sync::atomic::Ordering::Acquire) {
                Ok(_) => if core::ptr::read_volatile(g as *const u8) != 0 { settle(g); return 0; } else { return 1; },
                Err(v) => if v == 2 || s.compare_exchange(1, 2, core::sync::atomic::Ordering::Relaxed, core::sync::atomic::Ordering::Relaxed).is_ok() { raw!(202, g.add(1), 128, 2, 0); },
            }
        }
    }
    fn __cxa_guard_release(g: *mut u32) { core::sync::atomic::AtomicU8::from_ptr(g.cast()).store(1, core::sync::atomic::Ordering::Release); settle(g); }
    fn __cxa_guard_abort(g: *mut u32) { settle(g); }

    /// `p` è un `from` dentro un oggetto più grande: dov'è lì dentro il `to`?
    fn __dynamic_cast(p: *mut u8, from: *const Type, to: *const Type, _hint: isize) -> *mut u8 {
        let v = *(p as *const *const isize);
        let (whole, t) = (p.offset(*v.sub(2)), *v.sub(1) as *const Type);
        // Verso il basso: il `to` che contiene proprio questo `from`. Di lato: l'unico `to` pubblico, se anche `from` lo è.
        let (mut down, mut downs, mut side, mut sides, mut open) = (null_mut(), 0, null_mut(), 0, false);
        bases(t, whole, true, &mut |b, q, public| {
            if same(b, to) {
                if public && q != side { (side, sides) = (q, sides + 1); }
                let mut has = false;
                bases(b, q, true, &mut |c, r, ok| has |= ok && r == p && same(c, from));
                if has && q != down { (down, downs) = (q, downs + 1); }
            }
            open |= public && q == p && same(b, from);
        });
        if downs == 1 { down } else if downs == 0 && open && sides == 1 { side } else { null_mut() }
    }
    // Il nome «bello» di un simbolo: per ora si dice che non si sa, e chi chiede mostra quello che ha.
    fn __cxa_demangle(_n: *const u8, _b: usize, _l: usize, s: *mut i32) -> *mut u8 { if !s.is_null() { *s = -2; } null_mut() }
    fn __cxa_vec_ctor(a: *mut u8, n: usize, size: usize, f: Option<Drop>, _d: Option<Drop>) { if let Some(f) = arm::fun(f) { for i in 0..n { f(a.add(i * size)); } } }
    fn __cxa_vec_dtor(a: *mut u8, n: usize, size: usize, d: Option<Drop>) { if let Some(d) = arm::fun(d) { for i in (0..n).rev() { d(a.add(i * size)); } } }
}
unsafe fn settle(g: *mut u32) {
    if core::sync::atomic::AtomicU32::from_ptr(g.add(1)).swap(0, core::sync::atomic::Ordering::Release) == 2 { raw!(202, g.add(1), 129, i32::MAX); }
}

// Le tabelle: i generi di tipo, i tipi di base, le classi della libreria standard.
pub struct Table(#[allow(dead_code)] [*const u8; 8]);
// SAFETY: tabelle fisse, mai scritte.
unsafe impl Sync for Table {}
unsafe impl Sync for Type {}
/// Su Arm chi fa e chi disfa un oggetto lo rende.
unsafe extern "C" fn nothing(p: *mut u8) -> *mut u8 { p }
/// Un genere di tipo: conta solo il suo indirizzo, il resto non lo chiama nessuno.
macro_rules! kinds { ($($v:ident $t:ident $n:literal;)*) => { $(
    static $v: Table = Table([null(), &raw const $t as *const u8, nothing as *const u8, nothing as *const u8, nothing as *const u8, nothing as *const u8, nothing as *const u8, nothing as *const u8]);
    static $t: Type = Type { kind: at(&raw const ONE), name: concat!("N10__cxxabiv1", $n, "E\0").as_ptr(), more: [null(); 2] };
    export!(concat!("_ZTVN10__cxxabiv1", $n, "E") => &raw const $v); export!(concat!("_ZTIN10__cxxabiv1", $n, "E") => &raw const $t);
)* } }
/// Il tipo di un oggetto di Objective-C lanciato: la terza parola è la classe, zero per «uno qualunque».
pub static OBJECT: Table = Table([null(); 8]);
export!("objc_ehtype_vtable" => &raw const OBJECT);
impl Type { pub const fn object(name: *const u8, class: *const u8) -> Type { Type { kind: at(&OBJECT), name, more: [class, null()] } } }
const fn at(t: *const Table) -> *const usize { (t as *const usize).wrapping_add(2) }
kinds! {
    CLASS TI_K1 "17__class_type_info"; ONE TI_K2 "20__si_class_type_info"; MANY TI_K3 "21__vmi_class_type_info"; POINTER TI_K4 "19__pointer_type_info"; MEMBER TI_K5 "29__pointer_to_member_type_info";
    BASIC TI_K6 "23__fundamental_type_info"; FUNCTION TI_K7 "20__function_type_info"; ENUM TI_K8 "16__enum_type_info"; ARRAY TI_K9 "17__array_type_info"; PBASE TI_K10 "17__pbase_type_info";
}
static TI_VOID: Type = Type { kind: at(&raw const BASIC), name: c"v".as_ptr().cast(), more: [null(); 2] };
static TI_NULL: Type = Type { kind: at(&raw const BASIC), name: c"Dn".as_ptr().cast(), more: [null(); 2] };
/// Un puntatore: `const` o no, e a che cosa.
#[repr(C)]
pub struct Pointer { kind: *const usize, name: *const u8, flags: usize, to: *const Type }
// SAFETY: come `Table`.
unsafe impl Sync for Pointer {}
macro_rules! basics { ($($n:literal)*) => { $( const _: () = {
    static A: Type = Type { kind: at(&raw const BASIC), name: concat!($n, "\0").as_ptr(), more: [null(); 2] };
    static B: Pointer = Pointer { kind: at(&raw const POINTER), name: concat!("P", $n, "\0").as_ptr(), flags: 0, to: &A };
    static C: Pointer = Pointer { kind: at(&raw const POINTER), name: concat!("PK", $n, "\0").as_ptr(), flags: 1, to: &A };
    export!(concat!("_ZTI", $n) => &raw const A); export!(concat!("_ZTIP", $n) => &raw const B); export!(concat!("_ZTIPK", $n) => &raw const C);
    export!(concat!("_ZTS", $n) => concat!($n, "\0").as_ptr()); export!(concat!("_ZTSP", $n) => concat!("P", $n, "\0").as_ptr()); export!(concat!("_ZTSPK", $n) => concat!("PK", $n, "\0").as_ptr());
}; )* } }
basics! { "v" "b" "w" "c" "a" "h" "s" "t" "i" "j" "l" "m" "x" "y" "n" "o" "f" "d" "e" "g" "Dn" "Dh" "Du" "Ds" "Di" }

/// Le eccezioni di `std`: nome, base, come si distruggono, che cosa dicono. Quelle con un testo lo tengono in comune con le copie:
/// prima delle lettere c'è quanti lo usano (la forma la decide `libc++`, che le costruisce).
macro_rules! classes { ($($v:ident $t:ident $n:literal $($base:ident)?: $end:ident $gone:ident $what:ident;)*) => { $(
    static $v: Table = Table([null(), &raw const $t as *const u8, $end as *const u8, $gone as *const u8, $what as *const u8, null(), null(), null()]);
    static $t: Type = Type { kind: classes!(@kind $($base)?), name: concat!("St", $n, "\0").as_ptr(), more: [classes!(@base $($base)?), null()] };
    export!(concat!("_ZTVSt", $n) => &raw const $v); export!(concat!("_ZTISt", $n) => &raw const $t); export!(concat!("_ZTSSt", $n) => concat!("St", $n, "\0").as_ptr());
    export!(concat!("_ZNSt", $n, "D0Ev") => $gone); export!(concat!("_ZNSt", $n, "D1Ev") => $end); export!(concat!("_ZNSt", $n, "D2Ev") => $end); export!(concat!("_ZNKSt", $n, "4whatEv") => $what);
)* };
    (@kind) => { at(&raw const CLASS) }; (@kind $b:ident) => { at(&raw const ONE) };
    (@base) => { null() }; (@base $b:ident) => { &raw const $b as *const u8 };
}
unsafe extern "C" fn unshare(p: *mut u8) -> *mut u8 {
    let count = (*(p as *const *mut u8).add(1)).sub(8).cast::<i32>();
    if core::sync::atomic::AtomicI32::from_ptr(count).fetch_sub(1, core::sync::atomic::Ordering::AcqRel) <= 0 { malloc::free(count.byte_sub(16).cast()); }
    p
}
unsafe extern "C" fn unshare_free(p: *mut u8) { unshare(p); malloc::free(p); }
unsafe extern "C" fn said(p: *const *const u8) -> *const u8 { *p.add(1) }
macro_rules! says { ($($f:ident $t:literal;)*) => { $( unsafe extern "C" fn $f(_p: *const u8) -> *const u8 { $t.as_ptr().cast() } )* } }
says! { s_exc c"std::exception"; s_alloc c"std::bad_alloc"; s_len c"bad_array_new_length"; s_cast c"std::bad_cast"; s_type c"std::bad_typeid"; s_bad c"std::bad_exception"; }
use malloc::free as gone;
classes! {
    VT_exception TI_exception "9exception": nothing gone s_exc;
    VT_type_info TI_type_info "9type_info": nothing gone s_exc;
    VT_bad_alloc TI_bad_alloc "9bad_alloc" TI_exception: nothing gone s_alloc;
    VT_bad_length TI_bad_length "20bad_array_new_length" TI_bad_alloc: nothing gone s_len;
    VT_bad_cast TI_bad_cast "8bad_cast" TI_exception: nothing gone s_cast;
    VT_bad_typeid TI_bad_typeid "10bad_typeid" TI_exception: nothing gone s_type;
    VT_bad_exception TI_bad_exception "13bad_exception" TI_exception: nothing gone s_bad;
    VT_logic TI_logic "11logic_error" TI_exception: unshare unshare_free said;
    VT_domain TI_domain "12domain_error" TI_logic: unshare unshare_free said;
    VT_invalid TI_invalid "16invalid_argument" TI_logic: unshare unshare_free said;
    VT_length TI_length "12length_error" TI_logic: unshare unshare_free said;
    VT_out TI_out "12out_of_range" TI_logic: unshare unshare_free said;
    VT_runtime TI_runtime "13runtime_error" TI_exception: unshare unshare_free said;
    VT_range TI_range "11range_error" TI_runtime: unshare unshare_free said;
    VT_overflow TI_overflow "14overflow_error" TI_runtime: unshare unshare_free said;
    VT_underflow TI_underflow "15underflow_error" TI_runtime: unshare unshare_free said;
}
macro_rules! makers { ($($f:ident $n:literal $v:ident;)*) => { $( unsafe extern "C" fn $f(p: *mut *const usize) -> *mut *const usize { *p = at(&raw const $v); p } export!(concat!("_ZNSt", $n, "C1Ev") => $f); export!(concat!("_ZNSt", $n, "C2Ev") => $f); )* } }
makers! { m_alloc "9bad_alloc" VT_bad_alloc; m_len "20bad_array_new_length" VT_bad_length; m_cast "8bad_cast" VT_bad_cast; m_type "10bad_typeid" VT_bad_typeid; }
data! { _ZSt7nothrow: u64 = 0; __cxa_new_handler: usize = 0; __cxa_terminate_handler: usize = 0; __cxa_unexpected_handler: usize = 0; }

/// Nomi che la libreria di Apple tiene ancora per i programmi vecchi, e quella di LLVM non più: i conti di `shared_ptr` e due errori.
#[repr(C)]
pub struct Shared { table: *const [usize; 5], owners: AtomicIsize, weak: AtomicIsize }
unsafe fn slot(s: *mut Shared, i: usize) { core::mem::transmute::<usize, unsafe extern "C" fn(*mut Shared)>(arm::to((*(*s).table)[i]))(s) }
unsafe extern "C" fn shared_add(s: *mut Shared) { (*s).owners.fetch_add(1, Relaxed); }
unsafe extern "C" fn weak_add(s: *mut Shared) { (*s).weak.fetch_add(1, Relaxed); }
/// Si conta da zero: chi trova zero era l'ultimo.
unsafe extern "C" fn shared_drop(s: *mut Shared) -> bool { let last = (*s).owners.fetch_sub(1, AcqRel) == 0; if last { slot(s, 2); } last }
unsafe extern "C" fn both_drop(s: *mut Shared) { if shared_drop(s) && (*s).weak.fetch_sub(1, AcqRel) == 0 { slot(s, 4); } }
unsafe fn worded(t: *const Type, table: *const Table, say: &str, r: *const Regs) -> ! {
    // Il testo in comune: 24 byte di conti e poi le lettere, come lo libera `unshare`.
    let p = malloc::calloc(1, 25 + say.len());
    core::ptr::copy_nonoverlapping(say.as_ptr(), p.add(24), say.len());
    let o = __cxa_allocate_exception(16) as *mut [usize; 2];
    *o = [at(table) as usize, p as usize + 24];
    throw(o.cast(), t, Some(unshare), r)
}
unsafe extern "C" fn long_vector(r: *const Regs) -> ! { worded(&raw const TI_length, &raw const VT_length, "vector", r) }
unsafe extern "C" fn long_string(r: *const Regs) -> ! { worded(&raw const TI_length, &raw const VT_length, "basic_string", r) }
unsafe extern "C" fn out_vector(r: *const Regs) -> ! { worded(&raw const TI_out, &raw const VT_out, "vector", r) }
unsafe extern "C" fn out_string(r: *const Regs) -> ! { worded(&raw const TI_out, &raw const VT_out, "basic_string", r) }
climb! { vector_long "rdi" long_vector; string_long "rdi" long_string; vector_out "rdi" out_vector; string_out "rdi" out_string; }
also! {
    "_ZNSt3__114__shared_count12__add_sharedEv" shared_add; "_ZNSt3__114__shared_count16__release_sharedEv" shared_drop; "_ZNSt3__119__shared_weak_count12__add_sharedEv" shared_add;
    "_ZNSt3__119__shared_weak_count10__add_weakEv" weak_add; "_ZNSt3__119__shared_weak_count16__release_sharedEv" both_drop;
    "_ZNKSt3__120__vector_base_commonILb1EE20__throw_length_errorEv" vector_long; "_ZNKSt3__121__basic_string_commonILb1EE20__throw_length_errorEv" string_long;
    "_ZNKSt3__120__vector_base_commonILb1EE20__throw_out_of_rangeEv" vector_out; "_ZNKSt3__121__basic_string_commonILb1EE20__throw_out_of_rangeEv" string_out;
}
