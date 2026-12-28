//! Objective-C: classi, messaggi, memoria degli oggetti, eccezioni (i blocchi sono in `block.rs`). È scritto dalle forme che il compilatore
//! mette nei programmi e dalla documentazione pubblica, non dal codice di Apple.
//!
//! Un oggetto comincia con la sua classe. Prima, dove nessuno guarda, ci sono due numeri nostri: quanti lo tengono e che cosa ha di speciale;
//! non li hanno le classi, i blocchi e quello che il compilatore scrive già fatto nel programma (`BARE`).
use crate::cxx::{self, Type};
use crate::thread::{me, Lock};
use crate::*;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicUsize, Ordering::*};

use crate::runtime::{class_getName, object_getClass};
pub use crate::runtime::NSObject;
pub type Ref = usize;
pub type Sel = usize;

#[repr(C)]
pub struct Class { pub isa: *mut Class, pub up: *mut Class, cache: *const usize, flags: usize, data: usize }
impl Class { pub fn ours(&self) -> bool { self.flags & OURS != 0 } }
/// Pronta: `data` è un `Rw`. Nostra e non ancora pronta: `data` è un `Def`. Se no è quello che ha scritto il compilatore.
const READY: usize = 1;
const OURS: usize = 2;
/// Ha un `retain` o un `release` suo: si chiede a lei.
const CUSTOM: usize = 4;
const META: usize = 8;
/// `+initialize`: fatto, o qualcuno lo sta facendo.
const DONE: usize = 16;
const BUSY: usize = 32;
const LOADED: usize = 64;
/// I suoi oggetti non hanno i due numeri davanti.
const BARE: usize = 128;
/// Non ce l'abbiamo: sta qui solo perché i programmi la nominano.
const GAP: usize = 1 << 12;

#[repr(C)]
pub struct Method { pub sel: Sel, pub types: *const u8, pub imp: usize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ivar { pub at: *mut i32, pub name: *const u8, pub types: *const u8, pub align: u32, pub size: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Prop { pub name: *const u8, pub how: *const u8 }
#[repr(C)]
pub struct Protocol { isa: *mut Class, pub name: *const u8, pub above: *const usize, pub lists: [*const u32; 4], props: *const u32, size: u32, flags: u32 }
/// Quello che il compilatore scrive di una classe.
#[repr(C)]
struct Ro { flags: u32, start: u32, size: u32, _r: u32, _layout: usize, name: *const u8, methods: *const u32, protocols: *const usize, ivars: *const u32, _weak: usize, props: *const u32 }
#[repr(C)]
struct Category { name: *const u8, class: *mut Class, methods: *const u32, class_methods: *const u32, protocols: *const usize, props: *const u32 }
/// Una classe nostra: nome e quanti campi da 8 byte tiene, e che cosa fare quando un suo oggetto muore.
pub struct Def { pub name: &'static str, pub fields: usize, pub dies: Option<unsafe extern "C" fn(Ref)> }
/// Un metodo nostro: se è della classe, il nome, i tipi come li scrive Rust (`kinds`), la funzione.
pub struct Entry(pub bool, pub &'static str, pub &'static str, pub *const u8);
/// Metodi in più per una classe nostra.
pub struct Extra(pub *const Pair, pub &'static [Entry]);
#[repr(C)]
pub struct Pair { pub class: Class, pub meta: Class, pub def: Def }
// SAFETY: fissi; si scrivono col lucchetto.
unsafe impl Sync for Pair {}
unsafe impl Sync for Extra {}
impl Pair {
    pub const fn new(this: *const Pair, up: *const Pair, root: *const Pair, name: &'static str, fields: usize, dies: Option<unsafe extern "C" fn(Ref)>) -> Pair {
        // SAFETY: solo indirizzi, niente si legge.
        unsafe {
            Pair {
                class: Class { isa: &raw const (*this).meta as *mut Class, up: if up.is_null() { null_mut() } else { &raw const (*up).class as *mut Class }, cache: &raw const EMPTY as *const usize, flags: OURS, data: 0 },
                meta: Class { isa: &raw const (*root).meta as *mut Class, up: if up.is_null() { &raw const (*this).class as *mut Class } else { &raw const (*up).meta as *mut Class }, cache: &raw const EMPTY as *const usize, flags: OURS | META, data: 0 },
                def: Def { name, fields, dies },
            }
        }
    }
}

/// Una classe pronta.
pub struct Rw {
    pub name: *const u8, pub size: usize, pub own: BTreeMap<Sel, *mut Method>, pub ivars: Vec<*mut Ivar>, pub props: Vec<Prop>, pub protocols: Vec<*const Protocol>,
    /// Costruttore e distruttore dei campi del C++; chi la sta preparando; la versione.
    born: usize, dies: usize, who: i32, pub version: i32,
}
static LOCK: Lock = Lock::new();
static NAMES: Lock = Lock::new();
static mut SELS: BTreeMap<&'static [u8], Sel> = BTreeMap::new();
static mut CLASSES: BTreeMap<&'static [u8], *mut Class> = BTreeMap::new();
static mut PROTOCOLS: BTreeMap<&'static [u8], *mut Protocol> = BTreeMap::new();
/// Quelle già pronte: quando un metodo cambia si dimentica quello che ricordavano.
static mut KNOWN: Vec<*mut Class> = Vec::new();

/// Tutti i nomi uguali diventano lo stesso indirizzo, che è il selettore.
pub unsafe fn sel(p: *const u8) -> Sel {
    if p.is_null() { return 0; }
    let k: &'static [u8] = bytes(p);
    NAMES.take();
    let r = *(*&raw mut SELS).entry(k).or_insert(p as usize);
    NAMES.leave();
    r
}
/// Un selettore scritto da noi: si cerca la prima volta.
pub struct Known(pub AtomicUsize, pub &'static str);
impl Known {
    pub fn get(&self) -> Sel {
        match self.0.load(Relaxed) { 0 => { let s = unsafe { sel(self.1.as_ptr()) }; self.0.store(s, Relaxed); s } s => s }
    }
}
/// `sel!("length")`.
macro_rules! sel { ($s:expr) => {{ static S: $crate::objc::Known = $crate::objc::Known(core::sync::atomic::AtomicUsize::new(0), concat!($s, "\0")); S.get() }} }
macro_rules! hole { ($e:expr) => { _ } }
/// `send!(oggetto, "nome:altro:", a, b => tipo)`.
macro_rules! send {
    ($o:expr, $s:literal $(, $a:expr)* => $r:ty) => {{ let f: unsafe extern "C" fn(usize, usize $(, hole!($a))*) -> $r = core::mem::transmute($crate::objc::objc_msgSend as *const ()); f($o, sel!($s) $(, $a)*) }};
    ($o:expr, $s:literal $(, $a:expr)*) => { send!($o, $s $(, $a)* => usize) };
}
/// Come `send!`, quando la risposta è più lunga di 16 byte (un rettangolo): la scrive in memoria chi risponde.
macro_rules! ask {
    ($o:expr, $s:literal $(, $a:expr)* => $r:ty) => {{ let f: unsafe extern "C" fn(usize, usize $(, hole!($a))*) -> $r = core::mem::transmute($crate::objc::objc_msgSend_stret as *const ()); f($o, sel!($s) $(, $a)*) }};
}
/// Una classe nostra, coi suoi metodi: `-` degli oggetti, `+` della classe. Quello che resta di un suo oggetto lo butta `dies`.
macro_rules! class {
    ($n:ident $(: $up:ident)? $(, $f:literal $(dies $d:path)?)?; $($t:tt)*) => {
        pub static $n: $crate::objc::Pair = $crate::objc::Pair::new(&raw const $n, class!(@up $($up)?), &raw const $crate::objc::NSObject, concat!(stringify!($n), "\0"), 0 $(+ $f)?, class!(@dies $($($d)?)?));
        export!(concat!("OBJC_CLASS_$_", stringify!($n)) => &raw const $n.class);
        export!(concat!("OBJC_METACLASS_$_", stringify!($n)) => &raw const $n.meta);
        const _: () = { #[used] #[link_section = "classi"] static E: &$crate::objc::Pair = &$n; };
        more! { $n; $($t)* }
    };
    (@up) => { core::ptr::null() }; (@up $u:ident) => { &raw const $u };
    (@dies) => { None }; (@dies $d:path) => { Some($d as unsafe extern "C" fn(usize)) };
}
/// Altri metodi di una classe nostra.
macro_rules! more {
    ($n:ident; $($k:tt $s:literal ($me:ident $(, $a:ident: $t:ty)* $(,)?) $(-> $r:ty)? $b:block)*) => {
        const _: () = { #[used] #[link_section = "metodi"] static E: $crate::objc::Extra = $crate::objc::Extra(&raw const $n, &[ $(
            $crate::objc::Entry(more!(@$k), concat!($s, "\0"), concat!($(stringify!($r),)? "|Ref|Sel" $(, "|", stringify!($t))*), { #[allow(unused_variables)] unsafe extern "C" fn f($me: usize, _s: usize $(, $a: $t)*) $(-> $r)? $b f as *const u8 })
        ),* ]); };
    };
    (@-) => { false }; (@+) => { true };
}

/// I nostri metodi dicono i tipi con le parole di Rust: qui diventano le lettere di Objective-C.
fn letters(k: &str) -> *const u8 {
    let one = |t: &str| match t.trim() {
        "" | "()" | "!" => "v", "Ref" => "@", "Sel" => ":", "*mut Class" | "*const Class" => "#", "bool" => "B", "u8" => "C", "i8" => "c", "u16" => "S", "i16" => "s", "i32" => "i", "u32" => "I", "isize" | "i64" => "q", "f64" => "d", "f32" => "f", "*const u8" => "*",
        "Range" => "{_NSRange=QQ}", "Point" => "{CGPoint=dd}", "Size" => "{CGSize=dd}", "Rect" => "{CGRect={CGPoint=dd}{CGSize=dd}}", t if t.starts_with('*') => "^v", _ => "Q",
    };
    let mut p = k.split('|');
    let mut o = String::from(one(p.next().unwrap_or("")));
    o += "@:";
    for t in p.skip(2) { o += one(t); }
    o.push('\0');
    Box::leak(o.into_boxed_str()).as_ptr()
}

extern "C" { static __start_classi: &'static Pair; static __stop_classi: &'static Pair; static __start_metodi: Extra; static __stop_metodi: Extra; }
unsafe fn between<T>(a: *const T, b: *const T) -> &'static [T] { core::slice::from_raw_parts(a, b.offset_from(a) as usize) }

/// Tutti i nostri metodi, coi tipi come li scrive Rust.
pub unsafe fn typed() -> impl Iterator<Item = (usize, &'static str)> {
    between(&raw const __start_metodi, &raw const __stop_metodi).iter().flat_map(|e| e.1).map(|e| (e.3 as usize, e.2))
}
/// Un elenco del compilatore: ogni voce lunga quanto dice lui.
pub unsafe fn entries(l: *const u32) -> impl Iterator<Item = usize> {
    let (step, n) = if l.is_null() { (0, 0) } else { ((*l & 0xFFFC) as usize, *l.add(1) as usize) };
    (0..n).map(move |i| l as usize + 8 + i * step)
}
unsafe fn methods(l: *const u32, own: &mut BTreeMap<Sel, *mut Method>) {
    for m in entries(l) {
        let far = |k: usize| m + k + *((m + k) as *const i32) as isize as usize;
        // La forma corta: tre distanze da dove si è.
        let m = if *l & 0x8000_0000 != 0 { let s = far(0); Method { sel: sel(if *l & 0x4000_0000 != 0 { s as *const u8 } else { *(s as *const *const u8) }), types: far(4) as *const u8, imp: far(8) } } else { let m = &*(m as *const Method); Method { sel: sel(m.sel as *const u8), types: m.types, imp: m.imp } };
        match own.get(&m.sel) { Some(&o) => ((*o).types, (*o).imp) = (m.types, m.imp), None => { own.insert(m.sel, Box::into_raw(Box::new(m))); } }
    }
}
unsafe fn protocols(l: *const usize) -> Vec<*const Protocol> { if l.is_null() { Vec::new() } else { (0..*l).map(|i| canonical(*l.add(1 + i) as *mut Protocol) as *const Protocol).collect() } }
/// Lo stesso protocollo scritto in più file è uno solo.
unsafe fn canonical(p: *mut Protocol) -> *mut Protocol { *(*&raw mut PROTOCOLS).entry(bytes((*p).name)).or_insert_with(|| { (*p).isa = &raw const runtime::Protocol.class as *mut Class; p }) }

/// Prepara una classe (col lucchetto preso): i metodi al loro posto, i campi dopo quelli di chi le sta sopra.
unsafe fn ready(c: *mut Class) -> &'static mut Rw {
    if (*c).flags & READY != 0 { return &mut *((*c).data as *mut Rw); }
    let up = if (*c).up.is_null() { None } else { Some(ready((*c).up)) };
    let above = up.as_ref().map_or(8, |u| u.size);
    // Sopra la metaclasse di una classe senza madre c'è la classe stessa, che l'ha appena preparata.
    if (*c).flags & READY != 0 { return &mut *((*c).data as *mut Rw); }
    let mut own = BTreeMap::new();
    let meta = (*c).flags & META != 0 || (*c).flags & OURS == 0 && (*(((*c).data & !7) as *const Ro)).flags & 1 != 0;
    let mut w = if (*c).flags & OURS != 0 {
        let p = &*((if meta { c.sub(1) } else { c }) as *const Pair);
        for e in between(&raw const __start_metodi, &raw const __stop_metodi).iter().filter(|e| core::ptr::eq(e.0, p)).flat_map(|e| e.1).filter(|e| e.0 == meta) {
            let s = sel(e.1.as_ptr());
            own.insert(s, Box::into_raw(Box::new(Method { sel: s, types: letters(e.2), imp: e.3 as usize })));
        }
        // Le celle usano i metodi dei comandi che fanno lo stesso lavoro.
        for q in knobs::LOANS.iter().filter(|l| !meta && core::ptr::eq(l.0, p)).flat_map(|l| l.1) { for e in between(&raw const __start_metodi, &raw const __stop_metodi).iter().filter(|e| core::ptr::eq(e.0, *q)).flat_map(|e| e.1).filter(|e| !e.0) { let s = sel(e.1.as_ptr()); own.entry(s).or_insert_with(|| Box::into_raw(Box::new(Method { sel: s, types: letters(e.2), imp: e.3 as usize }))); } }
        Rw { name: p.def.name.as_ptr(), size: if meta { 40 } else { above + p.def.fields * 8 }, own, ivars: Vec::new(), props: Vec::new(), protocols: Vec::new(), born: 0, dies: p.def.dies.filter(|_| !meta).map_or(0, |f| f as usize), who: 0, version: 0 }
    } else {
        let ro = &*(((*c).data & !7) as *const Ro);
        methods(ro.methods, &mut own);
        let ivars: Vec<*mut Ivar> = entries(ro.ivars).map(|i| i as *mut Ivar).collect();
        let (start, mut size) = (ro.start as usize, ro.size as usize);
        if !meta && start < above {
            let al = ivars.iter().map(|&i| if (*i).align > 6 { 8 } else { 1 << (*i).align }).max().unwrap_or(8).max(8);
            let by = (above - start + al - 1) & !(al - 1);
            for &i in &ivars { if !(*i).at.is_null() { *(*i).at += by as i32; } }
            size += by;
        }
        let of = |own: &BTreeMap<Sel, *mut Method>, s: Sel| own.get(&s).map_or(0, |&m| (*m).imp);
        let (born, dies) = (of(&own, sel!(".cxx_construct")), of(&own, sel!(".cxx_destruct")));
        Rw { name: ro.name, size, own, ivars, props: entries(ro.props).map(|p| *(p as *const Prop)).collect(), protocols: protocols(ro.protocols), born, dies, who: 0, version: 0 }
    };
    w.props.reverse();
    let root = (*c).up.is_null() || meta && (*(*c).up).flags & META == 0;
    if !(*c).up.is_null() { (*c).flags |= (*(*c).up).flags & (CUSTOM | BARE); }
    if meta { (*c).flags |= META | CUSTOM | BARE; } else if !root && special(&w) { (*c).flags |= if (*c).flags & OURS != 0 { CUSTOM | BARE } else { CUSTOM }; }
    (*c).cache = &raw const EMPTY as *const usize;
    (*c).data = Box::into_raw(Box::new(w)) as usize;
    (*c).flags |= READY;
    (*&raw mut KNOWN).push(c);
    if !meta && !(*c).isa.is_null() { ready((*c).isa); }
    &mut *((*c).data as *mut Rw)
}
/// Conta da sé chi lo tiene.
fn special(w: &Rw) -> bool { w.own.contains_key(&sel!("retain")) || w.own.contains_key(&sel!("release")) || w.own.contains_key(&sel!("autorelease")) }
pub unsafe fn rw(c: *mut Class) -> &'static mut Rw {
    if (*c).flags & READY == 0 { LOCK.take(); ready(c); LOCK.leave(); }
    &mut *((*c).data as *mut Rw)
}
/// Chi le sta sopra, lei per prima.
pub unsafe fn line(c: *mut Class) -> impl Iterator<Item = *mut Class> { core::iter::successors(Some(c).filter(|c| !c.is_null()), |c| Some((**c).up).filter(|c| !c.is_null())) }
pub unsafe fn method(c: *mut Class, s: Sel) -> *mut Method { if !c.is_null() { rw(c); } line(c).find_map(|c| (*((*c).data as *const Rw)).own.get(&s).copied()).unwrap_or(null_mut()) }

/// Quello che una classe ricorda: quanti posti (in byte, meno uno), quanti presi, poi, ogni 32 byte, selettore, funzione come la
/// chiamiamo noi, e come la chiama un programma di Apple Silicon (`arm.rs`).
#[repr(align(16))]
pub struct Cache(#[allow(dead_code)] [usize; 8]);
pub static EMPTY: Cache = Cache([0; 8]);
export!("_objc_empty_cache" => &raw const EMPTY);
export!("_objc_empty_vtable" => &raw const EMPTY);
unsafe fn remember(c: *mut Class, s: Sel, imp: usize, raw: usize) {
    LOCK.take();
    let mut t = (*c).cache as *mut usize;
    let n = if core::ptr::eq(t, &raw const EMPTY as *const usize) { 0 } else { *t / 32 + 1 };
    if (*t.add(1) + 1) * 4 > n * 3 {
        // Quella vecchia resta dov'è: un altro thread può starci guardando dentro.
        let m = (n * 2).max(8);
        let new = malloc::calloc(m + 1, 32) as *mut usize;
        *new = (m - 1) * 32;
        for i in 1..=n { let v = t.add(i * 4); if *v != 0 { fill(new, *v, *v.add(1), *v.add(2)); } }
        t = new;
    }
    fill(t, s, imp, raw);
    AtomicUsize::from_ptr(&raw mut (*c).cache as *mut usize).store(t as usize, Release);
    LOCK.leave();
}
unsafe fn fill(t: *mut usize, s: Sel, imp: usize, raw: usize) {
    let mut i = s & *t & !31;
    loop {
        let p = (t as usize + 32 + i) as *mut usize;
        if *p == s { return; }
        if *p == 0 { (*p.add(1), *p.add(2)) = (imp, raw); AtomicUsize::from_ptr(p).store(s, Release); *t.add(1) += 1; return; }
        i = (i + 32) & *t;
    }
}
pub unsafe fn forget() { LOCK.take(); for &c in &*&raw const KNOWN { (*c).cache = &raw const EMPTY as *const usize; } LOCK.leave(); }

/// `+initialize` la prima volta che una classe riceve qualcosa, prima chi le sta sopra.
unsafe fn wake(c: *mut Class) {
    let state = AtomicUsize::from_ptr(&raw mut (*c).flags);
    if state.load(Acquire) & DONE != 0 { return; }
    let w = rw(c);
    if !(*c).up.is_null() { wake((*c).up); }
    LOCK.take();
    let was = state.fetch_or(BUSY, AcqRel);
    if was & BUSY == 0 { w.who = me().tid; }
    LOCK.leave();
    if was & BUSY != 0 {
        // La sta preparando questo thread, e allora si va avanti, o un altro, e lo si aspetta.
        if w.who != me().tid { while state.load(Acquire) & DONE == 0 { raw!(24); } }
        return;
    }
    if !method((*c).isa, sel!("initialize")).is_null() { send!(c as Ref, "initialize" => ()); }
    state.fetch_or(DONE, AcqRel);
}
/// Chi risponde a `s`, quando la classe non se lo ricorda.
unsafe fn answer(o: Ref, c: *mut Class, s: Sel, st: bool) -> (usize, usize) {
    rw(c);
    if cfg!(feature = "spia") { say!("{}[{} {}]\n", if (*c).flags & META != 0 { '+' } else { '-' }, text(runtime::class_getName(if (*c).flags & META != 0 { o as *mut Class } else { c } as _)), text(s as _)); }
    let mut m = method(c, s);
    if m.is_null() && c != &raw const NSObject.meta as *mut Class {
        // La classe può aggiungerlo adesso.
        let ok: bool = if (*c).flags & META != 0 { send!(o, "resolveClassMethod:", s => bool) } else { send!(c as Ref, "resolveInstanceMethod:", s => bool) };
        if ok { m = method(c, s); }
    }
    let raw = if m.is_null() { if st { forward_stret as *const () as usize } else { forward as *const () as usize } } else { (*m).imp };
    let imp = if m.is_null() { raw } else { arm::method(raw, (*m).types) };
    remember(c, s, imp, raw);
    (imp, raw)
}
unsafe extern "C" fn find(o: *const usize, s: Sel, how: u32) -> usize { who(o, s, how).0 }
/// Le stesse, per un programma di Apple Silicon.
pub unsafe fn seek(o: *const usize, s: Sel) -> usize { who(o, s, 0).1 }
pub unsafe fn over(o: *const usize, s: Sel, two: bool) -> usize { who(o, s, if two { 1 } else { 2 }).1 }
unsafe fn who(o: *const usize, s: Sel, how: u32) -> (usize, usize) {
    match how & 3 {
        0 => { let c = *o as *mut Class; wake(if is_meta(c) { o as *mut Class } else { c }); answer(o as Ref, c, s, how & 4 != 0) }
        1 => answer(*o, (*(*o.add(1) as *const Class)).up, s, how & 4 != 0),
        _ => answer(*o, *o.add(1) as *mut Class, s, how & 4 != 0),
    }
}
pub unsafe fn is_meta(c: *mut Class) -> bool { rw(c); (*c).flags & META != 0 }

/// Le funzioni che portano un messaggio. Toccano solo `r10` e `r11`: tutto il resto è di chi chiama e di chi risponde.
macro_rules! senders { ($($n:ident $o:literal $s:literal $how:literal, $nil:literal $class:literal $hit:literal;)*) => { $(
    #[unsafe(naked)] pub unsafe extern "C" fn $n() {
        naked_asm!($nil, $class, "mov r10, [r10+16]", concat!("mov r11, ", $s), "and r11, [r10]",
            "3:", concat!("cmp ", $s, ", [r10+r11+32]"), "jne 4f", $hit, "jmp [r10+r11+40]",
            "4:", "cmp qword ptr [r10+r11+32], 0", "je 5f", "add r11, 32", "and r11, [r10]", "jmp 3b",
            "5:", "push rbp", "mov rbp, rsp", "sub rsp, 192", "movaps [rsp], xmm0", "movaps [rsp+16], xmm1", "movaps [rsp+32], xmm2", "movaps [rsp+48], xmm3", "movaps [rsp+64], xmm4", "movaps [rsp+80], xmm5", "movaps [rsp+96], xmm6", "movaps [rsp+112], xmm7",
            "mov [rsp+128], rdi", "mov [rsp+136], rsi", "mov [rsp+144], rdx", "mov [rsp+152], rcx", "mov [rsp+160], r8", "mov [rsp+168], r9", "mov [rsp+176], rax",
            concat!("mov r10, ", $s), concat!("mov rdi, ", $o), "mov rsi, r10", concat!("mov edx, ", $how), "call {}", "mov r11, rax",
            "movaps xmm0, [rsp]", "movaps xmm1, [rsp+16]", "movaps xmm2, [rsp+32]", "movaps xmm3, [rsp+48]", "movaps xmm4, [rsp+64]", "movaps xmm5, [rsp+80]", "movaps xmm6, [rsp+96]", "movaps xmm7, [rsp+112]",
            "mov rdi, [rsp+128]", "mov rsi, [rsp+136]", "mov rdx, [rsp+144]", "mov rcx, [rsp+152]", "mov r8, [rsp+160]", "mov r9, [rsp+168]", "mov rax, [rsp+176]", "leave", $hit, "jmp r11",
            // A nessuno: la risposta è zero.
            "7: xor eax, eax", "xor edx, edx", "xorps xmm0, xmm0", "xorps xmm1, xmm1", "ret", "8: mov rax, rdi", "ret", "9: fldz", "ret", sym find)
    }
    export!($n);
)* } }
senders! {
    objc_msgSend "rdi" "rsi" 0, "test rdi, rdi\njz 7f" "mov r10, [rdi]" "";
    objc_msgSend_stret "rsi" "rdx" 4, "test rsi, rsi\njz 8f" "mov r10, [rsi]" "";
    objc_msgSend_fpret "rdi" "rsi" 0, "test rdi, rdi\njz 9f" "mov r10, [rdi]" "";
    objc_msgSendSuper2 "rdi" "rsi" 1, "" "mov r10, [rdi+8]\nmov r10, [r10+8]" "mov rdi, [rdi]";
    objc_msgSendSuper2_stret "rsi" "rdx" 5, "" "mov r10, [rsi+8]\nmov r10, [r10+8]" "mov rsi, [rsi]";
    objc_msgSendSuper "rdi" "rsi" 2, "" "mov r10, [rdi+8]" "mov rdi, [rdi]";
    objc_msgSendSuper_stret "rsi" "rdx" 6, "" "mov r10, [rsi+8]" "mov rsi, [rsi]";
}

/// Gli argomenti di un messaggio che nessuno ha preso: prima quelli con la virgola, poi gli altri; `rax`, e dove continuano sullo stack.
#[repr(C)]
pub struct Regs { pub x: [[f64; 2]; 8], pub r: [usize; 6], pub rax: usize, pub more: *mut usize }
macro_rules! forwards { ($($n:ident $o:literal $st:literal $to:ident;)*) => { $(
    #[unsafe(naked)] pub unsafe extern "C" fn $n() {
        naked_asm!("push rbp", "mov rbp, rsp", "sub rsp, 192", "movaps [rsp], xmm0", "movaps [rsp+16], xmm1", "movaps [rsp+32], xmm2", "movaps [rsp+48], xmm3", "movaps [rsp+64], xmm4", "movaps [rsp+80], xmm5", "movaps [rsp+96], xmm6", "movaps [rsp+112], xmm7",
            "mov [rsp+128], rdi", "mov [rsp+136], rsi", "mov [rsp+144], rdx", "mov [rsp+152], rcx", "mov [rsp+160], r8", "mov [rsp+168], r9", "mov [rsp+176], rax", "lea rax, [rbp+16]", "mov [rsp+184], rax",
            "mov rdi, rsp", concat!("mov esi, ", $st), "call {}", "mov r11, rax",
            "movaps xmm0, [rsp]", "movaps xmm1, [rsp+16]", "movaps xmm2, [rsp+32]", "movaps xmm3, [rsp+48]", "movaps xmm4, [rsp+64]", "movaps xmm5, [rsp+80]", "movaps xmm6, [rsp+96]", "movaps xmm7, [rsp+112]",
            "mov rdi, [rsp+128]", "mov rsi, [rsp+136]", "mov rdx, [rsp+144]", "mov rcx, [rsp+152]", "mov r8, [rsp+160]", "mov r9, [rsp+168]", "mov rax, [rsp+176]", "leave",
            "test r11, r11", "jz 2f", concat!("mov ", $o, ", r11"), "jmp {}", "2: ret", sym hand, sym $to)
    }
)* } }
forwards! { forward "rdi" 0 objc_msgSend; forward_stret "rsi" 1 objc_msgSend_stret; }
/// A chi va il messaggio; zero se ha già risposto qualcuno, e la risposta è in `f`.
unsafe extern "C" fn hand(f: *mut Regs, st: usize) -> Ref {
    let (o, s) = ((*f).r[st], (*f).r[st + 1]);
    let to = send!(o, "forwardingTargetForSelector:", s);
    if to != 0 && to != o { return to; }
    let r = f;
    let take = |ret: *mut ffi::Kind, k: &[*mut ffi::Kind]| {
        let mut all = [0u64; 14];
        for k in 0..6 { all[k] = (*r).r[k] as u64; }
        for k in 0..8 { all[6 + k] = (*r).x[k][0].to_bits(); }
        ffi::gather(ret, k, &all, (*r).more.cast())
    };
    let give = |ret: *mut ffi::Kind, back: &[u64]| {
        if st == 1 { core::ptr::copy_nonoverlapping(back.as_ptr().cast::<u8>(), (*r).r[0] as *mut u8, (*ret).size); (*r).rax = (*r).r[0]; return; }
        let (int, real) = ffi::scatter(ret, back);
        ((*r).rax, (*r).r[2], (*r).x[0][0], (*r).x[1][0]) = (int[0] as usize, int[1] as usize, f64::from_bits(real[0]), f64::from_bits(real[1]));
    };
    if to == 0 && notes::hand_over(o, s, take, give) { return 0; }
    if let Some(a) = Some(st).filter(|&st| st == 0).and_then(|_| shrug(o, s)) { ((*f).rax, (*f).r[2], (*f).x[0], (*f).x[1]) = (a, 0, [0.0; 2], [0.0; 2]); return 0; }
    unknown(o, s);
    0
}
/// Lo stesso per un programma di Apple Silicon: chi risponde, se c'è; `f` legge gli argomenti e scrive la risposta.
pub unsafe fn hand_arm(o: Ref, s: Sel, take: impl FnOnce(*mut ffi::Kind, &[*mut ffi::Kind]) -> Vec<Vec<u64>>, mut give: impl FnMut(*mut ffi::Kind, &[u64])) -> Ref {
    let to = send!(o, "forwardingTargetForSelector:", s);
    if to != 0 && to != o { return to; }
    if to == 0 && notes::hand_over(o, s, take, &mut give) { return 0; }
    match shrug(o, s) { Some(a) => give(ffi::of(b"{r=QQ}"), &[a as u64, 0]), None => unknown(o, s) }
    0
}
unsafe fn unknown(o: Ref, s: Sel) {
    if s == sel!("doesNotRecognizeSelector:") { say!("Objective-C: un oggetto senza radice\n"); sys::abort(); }
    send!(o, "doesNotRecognizeSelector:", s => ());
}
unsafe fn shrug(o: Ref, s: Sel) -> Option<usize> {
    if lenient(o) {
        // Un pezzo di AppKit che ci manca: il programma va avanti, e qui si legge quale.
        static mut SAID: Vec<(usize, Sel)> = Vec::new();
        let c = if is_meta(*(o as *const *mut Class)) { o } else { *(o as *const usize) };
        if !(*&raw const SAID).contains(&(c, s)) { (*&raw mut SAID).push((c, s)); say!("hmac: manca {}[{} {}]\n", if c == o { '+' } else { '-' }, text(runtime::class_getName(c as _)), text(s as _)); }
        return Some(if bytes(s as _).starts_with(b"init") { o } else { 0 });
    }
    None
}

/// Una classe di sistema che non c'è, o una nostra che non sa ancora tutto; i testi, i numeri e gli elenchi invece sanno già dire di no.
unsafe fn lenient(o: Ref) -> bool {
    let meta = is_meta(*(o as *const *mut Class));
    if !meta && (cf::fixed(o) || cf::ours(o)) { return false; }
    line(if meta { o } else { *(o as *const usize) } as *mut Class).any(|c| (*c).flags & GAP != 0 || ((*c).flags & OURS != 0 && !(*c).up.is_null()))
}

// Gli oggetti e chi li tiene.
/// I due numeri davanti a un oggetto.
#[repr(C)]
pub struct Front { pub refs: AtomicUsize, pub info: AtomicUsize }
/// Dentro c'è un `cf::Body`; qualcuno lo guarda senza tenerlo; ha qualcosa attaccato; sta morendo.
pub const BODY: usize = 1;
const WATCHED: usize = 2;
const LADEN: usize = 4;
const DYING: usize = 8;
/// Non muore mai.
pub const EVER: usize = usize::MAX / 2;
pub unsafe fn front(o: Ref) -> &'static Front { &*((o - 16) as *const Front) }
unsafe fn flags(o: Ref) -> usize { let c = *(o as *const *mut Class); if (*c).flags & READY == 0 { rw(c); } (*c).flags }

pub unsafe fn hold(o: Ref) { front(o).refs.fetch_add(1, Relaxed); }
pub unsafe fn let_go(o: Ref) {
    let f = front(o);
    if f.refs.load(Relaxed) < EVER / 2 && f.refs.fetch_sub(1, AcqRel) == 1 && f.info.fetch_or(DYING, AcqRel) & DYING == 0 { send!(o, "dealloc" => ()); }
}
pub unsafe fn make(c: *mut Class, more: usize) -> Ref {
    let w = rw(c);
    let p = malloc::calloc(1, 16 + w.size.max(16) + more) as usize;
    if p == 0 { return 0; }
    (*(p as *const Front)).refs.store(1, Relaxed);
    *((p + 16) as *mut *mut Class) = c;
    build(p + 16, c);
    p + 16
}
unsafe fn build(o: Ref, c: *mut Class) {
    if !(*c).up.is_null() { build(o, (*c).up); }
    let w = rw(c);
    if w.born != 0 { core::mem::transmute::<usize, extern "C" fn(Ref, Sel) -> Ref>(arm::to(w.born))(o, sel!(".cxx_construct")); }
}
static WEAK: Lock = Lock::new();
static mut WATCHERS: BTreeMap<Ref, Vec<*mut Ref>> = BTreeMap::new();
/// Le cose attaccate (`objc_setAssociatedObject`): oggetto e chiave, valore e se lo si tiene.
static mut LOADS: BTreeMap<(Ref, usize), (Ref, usize)> = BTreeMap::new();
static HELD: Lock = Lock::new();
static mut GATES: BTreeMap<Ref, (usize, *mut Gate)> = BTreeMap::new();
struct Gate { lock: Lock, who: i32, deep: usize }

unsafe fn unload(o: Ref) {
    LOCK.take();
    let all = &mut *&raw mut LOADS;
    let k: Vec<_> = all.range((o, 0)..=(o, usize::MAX)).map(|e| *e.0).collect();
    let v: Vec<_> = k.iter().filter_map(|k| all.remove(k)).collect();
    LOCK.leave();
    for (v, how) in v { if how & 3 != 0 { objc_release(v); } }
}
/// Chi lo guardava adesso vede zero.
unsafe fn unseen(o: Ref) { WEAK.take(); for p in (*&raw mut WATCHERS).remove(&o).unwrap_or_default() { if *p == o { *p = 0; } } WEAK.leave(); }
pub unsafe fn bare(o: Ref) -> bool { flags(o) & BARE != 0 }
unsafe fn unwatch(p: *mut Ref) { if let Some(v) = (*&raw mut WATCHERS).get_mut(&*p) { v.retain(|q| *q != p); if v.is_empty() { (*&raw mut WATCHERS).remove(&*p); } } }

/// Il valore di Rust dentro a un oggetto nostro, nel posto `at`; la prima volta si crea.
pub unsafe fn state<'a, T: Default>(o: Ref, at: usize) -> &'a mut T { let p = (o + at * 8) as *mut *mut T; if (*p).is_null() { *p = Box::into_raw(Box::default()); } &mut **p }
pub unsafe fn lose<T>(o: Ref, at: usize) { let p = core::mem::take(&mut *((o + at * 8) as *mut usize)); if p != 0 { drop(Box::from_raw(p as *mut T)); } }
pub unsafe fn is_kind(o: Ref, c: *const Class) -> bool { o != 0 && line(*(o as *const *mut Class)).any(|k| core::ptr::eq(k, c)) }

c! {
    fn objc_retain(o: Ref) -> Ref { if o == 0 { return 0; } if flags(o) & CUSTOM != 0 { return send!(o, "retain"); } hold(o); o }
    fn objc_release(o: Ref) { if o == 0 { return; } if flags(o) & CUSTOM != 0 { return send!(o, "release" => ()); } let_go(o) }
    fn objc_autorelease(o: Ref) -> Ref { if o == 0 { return 0; } if flags(o) & CUSTOM != 0 { return send!(o, "autorelease"); } me().pool.push(o); o }
    fn objc_retainAutorelease(o: Ref) -> Ref { objc_autorelease(objc_retain(o)) }
    fn objc_storeStrong(p: *mut Ref, o: Ref) { objc_retain(o); objc_release(core::mem::replace(&mut *p, o)) }
    fn objc_autoreleasePoolPush() -> usize { let p = &mut me().pool; p.push(0); p.len() }
    fn objc_autoreleasePoolPop(at: usize) { while me().pool.len() >= at.max(1) { if let Some(o) = me().pool.pop() { objc_release(o); } } }

    fn objc_storeWeak(p: *mut Ref, o: Ref) -> Ref {
        WEAK.take();
        if *p != 0 { unwatch(p); }
        *p = o;
        if o != 0 && !bare(o) {
            if front(o).info.fetch_or(WATCHED, AcqRel) & DYING != 0 { *p = 0; } else { (*&raw mut WATCHERS).entry(o).or_default().push(p); }
        }
        WEAK.leave();
        *p
    }
    fn objc_initWeak(p: *mut Ref, o: Ref) -> Ref { *p = 0; objc_storeWeak(p, o) }
    fn objc_destroyWeak(p: *mut Ref) { objc_storeWeak(p, 0); }
    fn objc_loadWeakRetained(p: *mut Ref) -> Ref {
        WEAK.take();
        let mut o = *p;
        if o != 0 && !bare(o) { let f = front(o); if f.info.load(Acquire) & DYING != 0 || f.refs.try_update(AcqRel, Acquire, |n| (n != 0).then_some(n + 1)).is_err() { o = 0; } }
        WEAK.leave();
        if o != 0 && bare(o) { objc_retain(o); }
        o
    }
    fn objc_loadWeak(p: *mut Ref) -> Ref { objc_autorelease(objc_loadWeakRetained(p)) }
    fn objc_copyWeak(to: *mut Ref, from: *mut Ref) { let o = objc_loadWeakRetained(from); objc_initWeak(to, o); objc_release(o); }
    fn objc_moveWeak(to: *mut Ref, from: *mut Ref) { objc_copyWeak(to, from); objc_destroyWeak(from); }

    fn objc_setAssociatedObject(o: Ref, k: usize, v: Ref, how: usize) {
        if o == 0 { return; }
        let v = match how & 3 { 0 => v, 3 => send!(v, "copy"), _ => objc_retain(v) };
        if !bare(o) { front(o).info.fetch_or(LADEN, AcqRel); }
        LOCK.take();
        let old = if v == 0 { (*&raw mut LOADS).remove(&(o, k)) } else { (*&raw mut LOADS).insert((o, k), (v, how)) };
        LOCK.leave();
        if let Some((v, how)) = old { if how & 3 != 0 { objc_release(v); } }
    }
    fn objc_getAssociatedObject(o: Ref, k: usize) -> Ref {
        LOCK.take();
        let r = (*&raw mut LOADS).get(&(o, k)).copied();
        let safe = r.is_some_and(|(v, how)| how & 0x300 != 0 && !bare(v));
        if let Some((v, _)) = r.filter(|_| safe) { hold(v); }
        LOCK.leave();
        r.map_or(0, |(v, _)| if safe { objc_autorelease(v) } else { v })
    }
    fn objc_removeAssociatedObjects(o: Ref) { unload(o) }

    fn objc_sync_enter(o: Ref) -> i32 {
        if o == 0 { return 0; }
        HELD.take();
        let g = (*&raw mut GATES).entry(o).or_insert_with(|| (0, Box::into_raw(Box::new(Gate { lock: Lock::new(), who: 0, deep: 0 }))));
        let p = g.1;
        g.0 += 1;
        HELD.leave();
        if (*p).who != me().tid { (*p).lock.take(); (*p).who = me().tid; }
        (*p).deep += 1;
        0
    }
    fn objc_sync_exit(o: Ref) -> i32 {
        if o == 0 { return 0; }
        HELD.take();
        let all = &mut *&raw mut GATES;
        let Some(&mut (ref mut n, p)) = all.get_mut(&o).filter(|g| (*g.1).who == me().tid) else { HELD.leave(); return -1 };
        *n -= 1;
        let last = *n == 0;
        (*p).deep -= 1;
        if (*p).deep == 0 { (*p).who = 0; (*p).lock.leave(); }
        if last { all.remove(&o); drop(Box::from_raw(p)); }
        HELD.leave();
        0
    }

    // I campi con `@property`.
    fn objc_getProperty(o: Ref, _s: Sel, at: isize, atomic: bool) -> Ref { let p = o.wrapping_add_signed(at) as *const Ref; if !atomic { return *p; } HELD.take(); let v = objc_retain(*p); HELD.leave(); objc_autorelease(v) }
    fn objc_setProperty(o: Ref, _s: Sel, at: isize, v: Ref, atomic: bool, copy: u8) {
        let p = o.wrapping_add_signed(at) as *mut Ref;
        let v = match copy { 0 => objc_retain(v), 2 => send!(v, "mutableCopy"), _ => send!(v, "copy") };
        if atomic { HELD.take(); }
        let old = core::mem::replace(&mut *p, v);
        if atomic { HELD.leave(); }
        objc_release(old)
    }
    fn objc_setProperty_atomic(o: Ref, s: Sel, v: Ref, at: isize) { objc_setProperty(o, s, at, v, true, 0) }
    fn objc_setProperty_nonatomic(o: Ref, s: Sel, v: Ref, at: isize) { objc_setProperty(o, s, at, v, false, 0) }
    fn objc_setProperty_atomic_copy(o: Ref, s: Sel, v: Ref, at: isize) { objc_setProperty(o, s, at, v, true, 1) }
    fn objc_setProperty_nonatomic_copy(o: Ref, s: Sel, v: Ref, at: isize) { objc_setProperty(o, s, at, v, false, 1) }
    fn objc_copyStruct(to: *mut u8, from: *const u8, n: isize, atomic: bool, _strong: bool) { if atomic { HELD.take(); } core::ptr::copy(from, to, n as usize); if atomic { HELD.leave(); } }

    // Le strade corte che il compilatore usa al posto di un messaggio.
    fn objc_alloc(c: Ref) -> Ref { send!(c, "alloc") }
    fn objc_allocWithZone(c: Ref) -> Ref { send!(c, "allocWithZone:", 0usize) }
    fn objc_alloc_init(c: Ref) -> Ref { let o = send!(c, "alloc"); send!(o, "init") }
    fn objc_opt_new(c: Ref) -> Ref { send!(c, "new") }
    fn objc_opt_self(o: Ref) -> Ref { send!(o, "self") }
    fn objc_opt_class(o: Ref) -> Ref { send!(o, "class") }
    fn objc_opt_isKindOfClass(o: Ref, c: Ref) -> bool { send!(o, "isKindOfClass:", c => bool) }
    fn objc_opt_respondsToSelector(o: Ref, s: Sel) -> bool { send!(o, "respondsToSelector:", s => bool) }
    fn objc_enumerationMutation(o: Ref) { notes::raise("NSGenericException", &alloc::format!("*** Collection <{}: {o:#x}> was mutated while being enumerated.", name_of(o))) }
}
also! {
    "objc_retainAutoreleasedReturnValue" objc_retain; "objc_unsafeClaimAutoreleasedReturnValue" objc_self; "objc_claimAutoreleasedReturnValue" objc_retain; "objc_autoreleaseReturnValue" objc_autorelease; "objc_retainAutoreleaseReturnValue" objc_retainAutorelease;
    "_objc_autoreleasePoolPush" objc_autoreleasePoolPush; "_objc_autoreleasePoolPop" objc_autoreleasePoolPop; "objc_begin_catch" begin_catch; "objc_end_catch" cxx::__cxa_end_catch; "objc_exception_rethrow" cxx::__cxa_rethrow; "objc_terminate" cxx::_ZSt9terminatev; "__objc_personality_v0" cxx::__gxx_personality_v0;
    "_objc_msgForward" forward; "_objc_msgForward_stret" forward_stret;
}
unsafe extern "C" fn objc_self(o: Ref) -> Ref { o }
unsafe extern "C" fn begin_catch(e: *mut unwind::Thrown) -> Ref { let p = cxx::__cxa_begin_catch(e) as *const Ref; if p.is_null() { 0 } else { *p } }
pub unsafe fn name_of(o: Ref) -> String { if o == 0 { "nil".into() } else { text(class_getName(object_getClass(o) as *mut Class)) } }

/// Un'eccezione è l'oggetto e, accanto, il suo tipo per chi la prende.
unsafe extern "C" fn throw(o: Ref, r: *const unwind::Regs) -> ! {
    unsafe extern "C" fn over(p: *mut u8) -> *mut u8 { objc_release(*(p as *const Ref)); p }
    let p = cxx::__cxa_allocate_exception(8 + size_of::<Type>()) as *mut Ref;
    let (t, c) = (p.add(1) as *mut Type, if o == 0 { &raw const NSObject.class as *mut Class } else { *(o as *const *mut Class) });
    *p = objc_retain(o);
    *t = Type::object(class_getName(c), c as *const u8);
    cxx::throw(p.cast(), t, Some(over), r)
}
climb! { objc_exception_throw "rsi" throw; }
data! { OBJC_EHTYPE_id: Type = Type::object(c"id".as_ptr().cast(), null()); }
static mut CATCHES: Type = Type::object(c"NSException".as_ptr().cast(), (&raw const notes::NSException.class).cast());
export!("OBJC_EHTYPE_$_NSException" => &raw const CATCHES);

// Quello che un programma porta con sé.
/// Dopo aver messo in memoria un modulo: i nomi diventano selettori, le classi si trovano per nome, le aggiunte vanno al loro posto.
pub unsafe fn arrive(sections: &[(String, usize, usize)]) {
    let all = |n: &'static str| sections.iter().filter(move |s| s.0.split(',').nth(1) == Some(n)).flat_map(|s| (0..s.2 / 8).map(move |i| (s.1 + i * 8) as *mut usize));
    if all("__objc_imageinfo").next().is_none() && all("__objc_selrefs").next().is_none() { return; }
    for p in all("__objc_selrefs") { *p = sel(*p as *const u8); }
    LOCK.take();
    for p in all("__objc_protolist") { *p = canonical(*p as *mut Protocol) as usize; }
    for p in all("__objc_protorefs") { *p = canonical(*p as *mut Protocol) as usize; }
    // Qualche programma ne scrive una solo fra quelle con `+load`.
    for p in all("__objc_classlist").chain(all("__objc_nlclslist")) {
        let c = *p as *mut Class;
        let ro = &*(((*c).data & !7) as *const Ro);
        (*&raw mut CLASSES).entry(bytes(ro.name)).or_insert(c);
        // I programmi vecchi nei nostri segni hanno l'indirizzo di `_objc_empty_vtable`.
        ((*c).flags, (*(*c).isa).flags) = (0, 0);
    }
    for p in all("__objc_catlist").chain(all("__objc_catlist2")) {
        let k = &*(*p as *const Category);
        if k.class.is_null() { continue; }
        let (w, m) = (ready(k.class), ready((*k.class).isa));
        methods(k.methods, &mut w.own);
        // `load` resta di chi l'ha scritto: si chiamano tutti (`loads`).
        let load = m.own.get(&sel!("load")).map(|&m| (*m).imp);
        methods(k.class_methods, &mut m.own);
        if let (Some(f), Some(&m)) = (load, m.own.get(&sel!("load"))) { (*m).imp = f; }
        if special(w) && k.class != &raw const NSObject.class as *mut Class { (*k.class).flags |= CUSTOM; }
        w.props.extend(entries(k.props).map(|p| *(p as *const Prop)));
        w.protocols.extend(protocols(k.protocols));
    }
    LOCK.leave();
    if all("__objc_catlist").next().is_some() { forget(); }
}
/// `+load`, prima dei costruttori del modulo: chi sta sopra per primo, le aggiunte per ultime.
pub unsafe fn loads(sections: &[(String, usize, usize)]) {
    unsafe fn load(c: *mut Class) {
        if c.is_null() { return; }
        let w = rw((*c).isa);
        if (*c).flags & (LOADED | OURS) != 0 { return; }
        (*c).flags |= LOADED;
        load((*c).up);
        if let Some(&m) = w.own.get(&sel!("load")) { call(c as Ref, (*m).imp); }
    }
    unsafe fn call(c: Ref, f: usize) { let p = objc_autoreleasePoolPush(); core::mem::transmute::<usize, extern "C" fn(Ref, Sel)>(arm::to(f))(c, sel!("load")); objc_autoreleasePoolPop(p); }
    let all = |n: &'static str| sections.iter().filter(move |s| s.0.split(',').nth(1) == Some(n)).flat_map(|s| (0..s.2 / 8).map(move |i| *((s.1 + i * 8) as *const usize)));
    for c in all("__objc_nlclslist") { load(c as *mut Class); }
    for k in all("__objc_nlcatlist") {
        let k = &*(k as *const Category);
        let mut own = BTreeMap::new();
        methods(k.class_methods, &mut own);
        if let Some(&m) = own.get(&sel!("load")).filter(|_| !k.class.is_null()) { call(k.class as Ref, (*m).imp); }
    }
}
pub unsafe fn named(n: &[u8]) -> *mut Class {
    LOCK.take();
    let r = (*&raw const CLASSES).get(n).copied().or_else(|| between(&raw const __start_classi, &raw const __stop_classi).iter().find(|p| p.def.name.as_bytes().strip_suffix(b"\0") == Some(n)).map(|p| &raw const p.class as *mut Class));
    LOCK.leave();
    r.unwrap_or(null_mut())
}
pub unsafe fn known(n: &[u8]) -> Option<Sel> { NAMES.take(); let r = (*&raw const SELS).get(n).copied(); NAMES.leave(); r }
pub unsafe fn everyone() -> Vec<usize> { LOCK.take(); let v = (*&raw const CLASSES).values().map(|&c| c as usize).chain(between(&raw const __start_classi, &raw const __stop_classi).iter().map(|p| &raw const p.class as usize)).collect(); LOCK.leave(); v }
pub unsafe fn protocol(n: &[u8]) -> *const Protocol { LOCK.take(); let r = (*&raw const PROTOCOLS).get(n).map_or(null(), |&p| p as *const Protocol); LOCK.leave(); r }
/// Una classe fatta mentre il programma gira.
pub unsafe fn pair(up: *mut Class, name: *mut u8, more: usize) -> *mut Class {
    if !up.is_null() { rw(up); }
    LOCK.take();
    let size = if up.is_null() { 8 } else { (*((*up).data as *const Rw)).size };
    let new = |size, more| Box::into_raw(Box::new(Rw { name, size, own: BTreeMap::new(), ivars: Vec::new(), props: Vec::new(), protocols: Vec::new(), born: 0, dies: 0, who: 0, version: 0 })) as usize + more;
    let c = malloc::calloc(1, 80 + more) as *mut Class;
    let m = c.add(1);
    let root = if up.is_null() { m } else { (*(*up).isa).isa };
    *m = Class { isa: root, up: if up.is_null() { c } else { (*up).isa }, cache: &raw const EMPTY as *const usize, flags: READY | META | CUSTOM | BARE, data: new(40, 0) };
    *c = Class { isa: m, up, cache: &raw const EMPTY as *const usize, flags: READY | if up.is_null() { 0 } else { (*up).flags & (CUSTOM | BARE) }, data: new(size, 0) };
    (*&raw mut KNOWN).extend([c, m]);
    LOCK.leave();
    c
}
pub unsafe fn enter(c: *mut Class) { LOCK.take(); (*&raw mut CLASSES).insert(bytes((*((*c).data as *const Rw)).name), c); LOCK.leave(); }
pub unsafe fn leave(c: *mut Class) { LOCK.take(); (*&raw mut CLASSES).retain(|_, k| *k != c); (*&raw mut KNOWN).retain(|&k| k != c && k != (*c).isa); LOCK.leave(); }
pub unsafe fn add(c: *mut Class, s: Sel, imp: usize, types: *const u8) {
    let w = rw(c);
    LOCK.take();
    w.own.insert(s, Box::into_raw(Box::new(Method { sel: s, types: if types.is_null() { types } else { give(&[bytes(types), b"\0"].concat()) }, imp })));
    if (*c).flags & META == 0 && special(w) { (*c).flags |= CUSTOM; }
    LOCK.leave();
    forget();
}
/// Butta quello che c'è dentro un oggetto: i suoi campi, chi lo guardava, quello che gli era attaccato.
pub unsafe fn ruin(o: Ref) {
    let c = *(o as *const *mut Class);
    for c in line(c) { let f = rw(c).dies; if f != 0 { core::mem::transmute::<usize, extern "C" fn(Ref, Sel)>(arm::to(f))(o, 0); } }
    if bare(o) { return; }
    let i = front(o).info.load(Acquire);
    if i & LADEN != 0 { unload(o); }
    if i & WATCHED != 0 { unseen(o); }
    if i & BODY != 0 { cf::empty(o); }
}
pub unsafe fn free(o: Ref) { malloc::free((o - 16) as *mut u8) }
/// Una classe di sistema che ci manca.
pub unsafe fn absent(n: &str) -> *mut Class {
    let c = named(n.as_bytes());
    if !c.is_null() { return c; }
    let c = pair(&raw const NSObject.class as *mut Class, give(&[n.as_bytes(), b"\0"].concat()), 0);
    (*c).flags |= GAP;
    enter(c);
    c
}
