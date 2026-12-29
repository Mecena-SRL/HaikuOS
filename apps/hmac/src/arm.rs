//! I programmi per Apple Silicon su un processore Intel. Il loro codice lo traduce `apps/a64`; qui c'è il passaggio fra loro e le nostre
//! funzioni, che sono Intel: gli argomenti stanno in registri diversi, e una struttura a volte in un registro e a volte in memoria.
//! Le regole di Apple vengono da «Writing ARM64 code for Apple platforms».
//!
//! Gli indirizzi non cambiano: una nostra funzione, per il programma, è il suo indirizzo Intel, e una sua funzione, per noi, il suo
//! indirizzo Arm. Chi salta a uno dei nostri passa da `call`; se siamo noi a saltare a uno dei suoi, la pagina non si può eseguire e
//! l'errore porta a `fell`. Dove succede spesso ci si va con `to`, che dà un gancio e costa meno.
use crate::ffi::{self, Kind};
use crate::thread::{me, Lock};
use crate::*;
use a64::{jit, Cpu, Stop};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::ptr::null;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

static ON: AtomicBool = AtomicBool::new(false);
/// Il programma è per Apple Silicon?
pub fn on() -> bool { ON.load(Relaxed) }

/// Quello che scrive `instead!`.
pub struct Other(pub *const u8, pub u8, pub *const u8);
// SAFETY: indirizzi fissi.
unsafe impl Sync for Other {}

/// I tipi di una funzione: la risposta, poi gli argomenti; e se è semplice, quanti interi vuole e come risponde (`jit::thunk`).
struct Shape { ret: *mut Kind, args: Vec<*mut Kind>, easy: Option<(usize, usize)>, list: bool }
type Raw = unsafe fn(*mut Cpu);
#[derive(Clone, Copy)]
enum What { Raw(Raw), Fake(usize), Slot(*const usize), Shape(&'static Shape), Variadic(usize, usize, usize), Loose(usize, usize), Same(usize), Closure }

static LOCK: Lock = Lock::new();
/// Le nostre funzioni coi tipi, in ordine d'indirizzo.
static mut TYPED: Vec<(usize, &'static str)> = Vec::new();
/// Quelle già viste, con un `What`: si legge senza chiave, perché può servire a chi arriva con un segnale.
const ROOM: usize = 1 << 15;
static SEEN: [[AtomicUsize; 2]; ROOM] = [const { [const { AtomicUsize::new(0) }; 2] }; ROOM];
unsafe fn seen(pc: usize) -> What {
    let mut i = (pc >> 4 ^ pc) % ROOM;
    loop {
        match SEEN[i][0].load(Acquire) { 0 => break, k if k == pc => return *(SEEN[i][1].load(Relaxed) as *const What), _ => i = (i + 1) % ROOM }
    }
    let w = meet(pc);
    if matches!(w, What::Same(_)) && tramp(pc).is_some() { return w; }
    LOCK.take();
    while !matches!(SEEN[i][0].load(Relaxed), 0) { i = (i + 1) % ROOM; }
    SEEN[i][1].store(Box::into_raw(Box::new(w)) as usize, Relaxed);
    SEEN[i][0].store(pc, Release);
    LOCK.leave();
    w
}
/// I salti che il traduttore dà a chi gira coi suoi registri: a rax, e a x30.
static mut LEAP: usize = 0;
static mut BACK: usize = 0;

/// Il tipo di Rust `t`.
unsafe fn kind(t: &str) -> *mut Kind {
    let t = t.trim();
    let t = t.rsplit("::").next().filter(|_| !t.contains(['<', '(', '*'])).unwrap_or(t);
    ffi::of(match t {
        "" | "()" | "!" => b"v", "f64" => b"d", "f32" => b"f", "bool" | "u8" => b"C", "i8" => b"c", "u16" => b"S", "i16" => b"s", "i32" => b"i", "u32" => b"I",
        "Range" => b"{_NSRange=QQ}", "Point" | "Size" | "Pair" => b"{CGPoint=dd}", "Rect" | "Edges" | "[f64; 4]" => b"{CGRect=dddd}", "[f64; 16]" => b"{m=dddddddddddddddd}", "Affine" => b"{CGAffineTransform=dddddd}", "Version" => b"{v=qqq}", "u128" | "i128" | "Two" => b"{q=QQ}",
        "Ref" | "Sel" | "usize" | "isize" | "u64" | "i64" | "Va" => b"Q",
        _ => { if !t.starts_with(['*', '&']) && !t.starts_with("Option") && !t.contains("extern") && !matches!(t, "Ptr" | "[u32; 2]" | "Cmp" | "Out" | "Drop" | "By" | "Io" | "Render" | "Proc") { say!("arm: che tipo è «{}»?\n", t); } b"Q" }
    })
}
unsafe fn shape(ret: *mut Kind, args: Vec<*mut Kind>, list: bool) -> &'static Shape {
    let (mut ints, mut reals, mut easy) = (0, 0, !list);
    for &k in &args {
        match hfa(k) { Some((n, 8)) if n < 3 => reals += n, Some((1, _)) => reals += 1, None if (*k).size <= 16 && (*k).kind != ffi::LONG => { ints += (*k).size.div_ceil(8); easy &= ffi::places(k).is_some_and(|p| !p.contains(&true)); } _ => easy = false }
    }
    let ret_as = match hfa(ret) { Some((n, 8)) if n < 3 => 0, Some((1, _)) => 0, None if (*ret).kind == 0 => 0, None if (5..=8).contains(&(*ret).kind) => (*ret).kind as usize - 2, None if (*ret).size <= 16 && ffi::places(ret).is_some_and(|p| !p.contains(&true)) => (*ret).size.div_ceil(8), _ => { easy = false; 0 } };
    Box::leak(Box::new(Shape { ret, args, easy: (easy && ints <= 6 && reals <= 8).then_some((ints, ret_as)), list }))
}
/// Numeri con la virgola tutti uguali, al massimo quattro: quanti e di quanti byte. Ognuno va in un registro suo.
unsafe fn hfa(k: *mut Kind) -> Option<(usize, usize)> {
    match (*k).kind {
        ffi::FLOAT => Some((1, 4)), 3 => Some((1, 8)),
        ffi::STRUCT => {
            let mut all = (0, 0);
            for &p in ffi::parts(k) { let (n, s) = hfa(p)?; if all.1 != 0 && all.1 != s { return None; } all = (all.0 + n, s); }
            (1..=4).contains(&all.0).then_some(all)
        }
        _ => None,
    }
}
/// I tipi scritti da Objective-C: risposta, oggetto, selettore, il resto.
unsafe fn from_letters(t: *const u8) -> &'static Shape {
    static mut KNOWN: BTreeMap<Vec<u8>, &'static Shape> = BTreeMap::new();
    let b = bytes(t);
    LOCK.take();
    let old = (*&raw const KNOWN).get(b).copied();
    LOCK.leave();
    if let Some(s) = old { return s; }
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let n = runtime::span(&b[i..]).max(1);
        if !b[i].is_ascii_digit() { v.push(ffi::of(&b[i..i + n])); }
        i += n;
        while i < b.len() && b[i].is_ascii_digit() { i += 1; }
    }
    if v.is_empty() { v.push(ffi::of(b"v")); }
    let s = shape(v[0], v[1..].to_vec(), false);
    LOCK.take();
    (*&raw mut KNOWN).insert(b.to_vec(), s);
    LOCK.leave();
    s
}

/// Il posto del prossimo argomento: registri interi, registri con la virgola, pila.
struct Next { g: usize, f: usize, at: u64 }
/// Pezzi (dove nel valore, dove sta, quanti byte), o l'indirizzo di una struttura grande.
enum Place { Bits(Vec<(usize, *mut u8, usize)>), Far(*mut u64) }
unsafe fn place(c: *mut Cpu, n: &mut Next, k: *mut Kind) -> Place {
    let (size, align) = ((*k).size, (*k).align.max(1) as u64);
    // Sulla pila Apple non allarga: ogni cosa sta alla sua misura.
    let push = |n: &mut Next, size: usize, align: u64| { let a = n.at.next_multiple_of(align); n.at = a + size as u64; a as *mut u8 };
    if let Some((m, e)) = hfa(k) {
        if n.f + m <= 8 { n.f += m; return Place::Bits((0..m).map(|i| (i * e, &raw mut (*c).v[n.f - m + i] as *mut u8, e)).collect()); }
        n.f = 8;
        return Place::Bits(alloc::vec![(0, push(n, size, align), size)]);
    }
    let far = size > 16;
    let words = if far { 1 } else { size.div_ceil(8) };
    let at = if n.g + words <= 8 { n.g += words; &raw mut (*c).x[n.g - words] as *mut u8 } else { n.g = 8; if far { push(n, 8, 8) } else { push(n, size, align) } };
    if far { Place::Far(at.cast()) } else { Place::Bits(alloc::vec![(0, at, size)]) }
}

/// Il programma chiama `f`, nostra, coi tipi `s`.
unsafe fn outward(c: *mut Cpu, f: usize, s: &Shape) {
    let me = c;
    let mut n = Next { g: 0, f: 0, at: (*c).x[31] };
    let mut lists: Vec<fmt::List> = Vec::with_capacity(1);
    let mut room: Vec<[u64; 2]> = alloc::vec![[0; 2]; s.args.len()];
    let mut to: Vec<*const u8> = Vec::with_capacity(s.args.len());
    for (i, &k) in s.args.iter().enumerate() {
        match place(me, &mut n, k) {
            Place::Far(p) => to.push(*p as *const u8),
            Place::Bits(v) => { let d = room[i].as_mut_ptr() as *mut u8; for (o, p, z) in v { if o + z <= 16 { core::ptr::copy_nonoverlapping(p, d.add(o), z); } else { return big(c, f, s); } } to.push(d); }
        }
    }
    // Una `va_list` di Apple è un indirizzo nella pila; la nostra lo tiene dentro, ed è sempre l'ultima.
    if s.list { let last = room.last_mut().unwrap(); lists.push(fmt::List::stack(last[0] as *const u8)); last[0] = lists.as_ptr() as u64; }
    finish(c, f, s, &to);
}
/// Gli argomenti di quei tipi con cui il programma ci ha chiamati.
unsafe fn taken(me: *mut Cpu, kinds: &[*mut Kind]) -> Vec<Vec<u64>> {
    let mut n = Next { g: 0, f: 0, at: (*me).x[31] };
    kinds.iter().map(|&k| {
        let mut b = alloc::vec![0u64; (*k).size.div_ceil(8).max(1)];
        match place(me, &mut n, k) { Place::Far(p) => core::ptr::copy_nonoverlapping(*p as *const u8, b.as_mut_ptr().cast(), (*k).size), Place::Bits(v) => for (o, p, z) in v { core::ptr::copy_nonoverlapping(p, (b.as_mut_ptr() as *mut u8).add(o), z); } }
        b
    }).collect()
}
/// Come sopra quando una struttura di decimali supera i 16 byte (un rettangolo).
unsafe fn big(c: *mut Cpu, f: usize, s: &Shape) {
    let room = taken(c, &s.args);
    let to: Vec<*const u8> = room.iter().map(|r| r.as_ptr().cast()).collect();
    finish(c, f, s, &to);
}
unsafe fn finish(c: *mut Cpu, f: usize, s: &Shape, args: &[*const u8]) {
    let k = ffi::Call::new(s.ret, &s.args);
    let mut out = [0u64; 4];
    let (size, reals) = ((*s.ret).size, hfa(s.ret));
    let far = (*s.ret).kind != 0 && size > 16 && reals.is_none();
    ffi::ffi_call(&k, f, if far { (*c).x[8] as *mut u8 } else { out.as_mut_ptr().cast() }, args.as_ptr());
    if !far { reply(c, s.ret, &out); }
}
/// Una risposta di tipo `ret`, al posto dove il programma la cerca.
unsafe fn reply(c: *mut Cpu, ret: *mut Kind, out: &[u64]) {
    let size = (*ret).size;
    if (*ret).kind == 0 { return; }
    match hfa(ret) {
        None if size > 16 => core::ptr::copy_nonoverlapping(out.as_ptr() as *const u8, (*c).x[8] as *mut u8, size),
        Some((n, e)) => for i in 0..n { let mut v = 0u128; core::ptr::copy_nonoverlapping((out.as_ptr() as *const u8).add(i * e), &raw mut v as *mut u8, e); (*c).v[i] = v; },
        None => ((*c).x[0], (*c).x[1]) = (match (*ret).kind { 5 => out[0] as u8 as u64, 6 => out[0] as i8 as u32 as u64, 7 => out[0] as u16 as u64, 8 => out[0] as i16 as u32 as u64, _ => out[0] }, if size > 8 { out[1] } else { (*c).x[1] }),
    }
}

/// Fa `f` e rimette i registri di chi chiama: `f` può richiamare il programma, e chi viene dopo li vuole com'erano.
unsafe fn kept(c: *mut Cpu, f: impl FnOnce(*mut Cpu) -> u64) -> u64 {
    let (x, v, flags, pc) = ((*c).x, (*c).v, (*c).flags, (*c).pc);
    let r = f(c);
    ((*c).x, (*c).v, (*c).flags, (*c).pc) = (x, v, flags, pc);
    r
}
/// Il programma è saltato a un indirizzo che non è suo.
unsafe fn call(c: *mut Cpu) -> *const usize {
    let (pc, back) = ((*c).pc as usize, (*c).x[30]);
    match seen(pc) {
        What::Slot(p) => return p,
        What::Same(to) => (*c).pc = to as u64,
        What::Raw(f) => { (*c).pc = back; f(c); }
        // L'oggetto è in un registro qualunque, e gli altri non si toccano.
        What::Fake(k) => { (*c).pc = back; if k < 32 { (*c).x[k] = kept(c, |c| objc::objc_retain((*c).x[k] as usize) as u64); } else { kept(c, |c| { objc::objc_release((*c).x[k - 32] as usize); 0 }); } }
        What::Shape(s) => { outward(c, pc, s); (*c).pc = back; }
        // I tipi di un gancio di libffi possono cambiare.
        What::Closure => { let k = ffi::closure(pc).unwrap(); outward(c, pc, &Shape { ret: k.0, args: k.1.to_vec(), easy: None, list: false }); (*c).pc = back; }
        // Come sopra, ma scritta con argomenti fissi: `open`, `fcntl`.
        What::Loose(to, k) => {
            for i in 0..3 { (*c).x[k + i] = *((*c).x[31] as *const u64).add(i); }
            (*c).x[0] = core::mem::transmute::<usize, unsafe extern "C" fn(u64, u64, u64, u64, u64) -> u64>(to)((*c).x[0], (*c).x[1], (*c).x[2], (*c).x[3], (*c).x[4]);
            (*c).pc = back;
        }
        What::Variadic(to, k, fixed) => {
            // Fra quelli fissi e quelli variabili non c'è un confine per chi ne ha più di cinque.
            let mut more = [0u64; 40];
            if fixed > k { more[..fixed - k].copy_from_slice(&(&(*c).x)[k..fixed]); core::ptr::copy_nonoverlapping((*c).x[31] as *const u64, more.as_mut_ptr().add(fixed - k), 32); }
            let mut l = fmt::List::stack(if fixed > k { more.as_ptr().cast() } else { (*c).x[31] as *const u8 });
            let mut a = [(*c).x[0] as usize, (*c).x[1] as usize, (*c).x[2] as usize, (*c).x[3] as usize, (*c).x[4] as usize, (*c).x[5] as usize];
            a[k] = &raw mut l as usize;
            (*c).x[0] = core::mem::transmute::<usize, unsafe extern "C" fn(usize, usize, usize, usize, usize, usize) -> u64>(to)(a[0], a[1], a[2], a[3], a[4], a[5]);
            (*c).pc = back;
        }
    }
    null()
}
fn typed(pc: usize) -> Option<&'static str> { unsafe { let t = &*&raw const TYPED; t.binary_search_by(|e| e.0.cmp(&pc)).ok().map(|i| t[i].1) } }
/// La prima volta che si chiama una nostra funzione.
unsafe fn meet(pc: usize) -> What {
    if let Some(w) = special(pc) { return w; }
    if let Some(to) = tramp(pc) { return What::Same(to); }
    if let Some(i) = dyld::missing(pc) { dyld::absent(i); }
    let s = if let Some(t) = typed(pc) {
        let mut p = t.split('|');
        let ret = kind(p.next().unwrap_or(""));
        let args: Vec<&str> = p.collect();
        shape(ret, args.iter().map(|t| kind(t)).collect(), args.last().is_some_and(|t| t.trim().rsplit("::").next() == Some("Va")))
    } else if ffi::closure(pc).is_some() { return What::Closure } else {
        // Non sappiamo i tipi: va bene per tutte quelle con al massimo sei interi e niente strutture grandi.
        return What::Slot(jit::thunk(6, 2));
    };
    match s.easy { Some((n, r)) => What::Slot(jit::thunk(n, r)), None => What::Shape(s) }
}

/// Da dove una nostra funzione, chiamata dal programma, l'ha richiamato: chi risale le chiamate o salta indietro ne ha bisogno.
#[repr(C)]
pub struct Level { pub up: *mut Level, base: u64, pub x: [u64; 13], pub d: [u64; 8] }
/// Il processore di questo thread, con la pila del programma: la prima volta si fa.
pub unsafe fn cpu() -> *mut Cpu {
    let t = me();
    if t.cpu.is_null() {
        let room = size_of::<Cpu>() + 4095 & !4095;
        let n = t.room() + room + 4096;
        let p = malloc::map(n) as usize;
        if p == 0 { say!("hmac: manca la memoria per un thread\n"); sys::quit(134); }
        raw!(10, p, 4096, 0);
        let c = (p + n - room) as *mut Cpu;
        c.write(Cpu::new(|| time::nanos(1)));
        ((*c).call, (*c).trouble) = (call, trouble);
        // Le variabili del thread, dove le cerca chi salta la libreria.
        (*c).tls = [0, t as *mut _ as u64];
        (*c).x[31] = c as u64 - 256;
        t.cpu = c;
        t.arm = (p, n);
    }
    t.cpu
}
/// Il thread finisce.
pub unsafe fn gone() { let t = me(); if !t.cpu.is_null() { t.cpu = core::ptr::null_mut(); raw!(11, t.arm.0, t.arm.1); } }
unsafe fn trouble(c: *mut Cpu, s: Stop) {
    let sig = if matches!(s, Stop::Brk(_)) { 5 } else { 4 };
    say!("{}: {} a {:x}\n", core::str::from_utf8(&*&raw const dyld::EXE).unwrap_or(""), match s { Stop::Brk(_) => "si è fermato da sé", Stop::Svc(_) => "chiama il sistema da solo", _ => "un'istruzione che non esiste" }, (*c).pc);
    sys::raise(sig);
    sys::quit(128 + sig)
}

/// Chiama `pc`, del programma, con gli argomenti messi da `set`; poi `get` prende la risposta, e chi chiamava ritrova i suoi registri.
unsafe fn visit(pc: u64, set: impl FnOnce(*mut Cpu), get: impl FnOnce(*mut Cpu)) {
    let c = cpu();
    let mut l = Level { up: me().level, base: (*c).base, x: [0; 13], d: [0; 8] };
    l.x.copy_from_slice(&(&(*c).x)[19..]);
    for i in 0..8 { l.d[i] = (*c).v[8 + i] as u64; }
    me().level = &mut l;
    let (sp, link, top) = ((*c).x[31], (*c).x[30], (*c).top);
    set(c);
    ((*c).x[30], (*c).pc) = (jit::EXIT, pc);
    jit::enter(c);
    get(c);
    ((*c).x[30], (*c).x[31], (*c).top) = (link, sp, top);
    me().level = l.up;
}
/// Lo stesso, coi tipi: `args` dice dove sono i valori, `fixed` quanti non sono variabili, e la risposta va in `to`.
pub unsafe fn direct(pc: usize, ret: *mut Kind, kinds: &[*mut Kind], fixed: usize, args: &[*const u8], to: *mut u8) {
    let reals = hfa(ret);
    visit(pc as u64, |c| {
        let regs = &raw const (*c).x as usize..&raw const (*c).x as usize + 256;
        let base = (*c).x[31];
        for write in [false, true] {
            let mut n = Next { g: 0, f: 0, at: if write { (*c).x[31] } else { 0 } };
            for (i, (&k, &a)) in kinds.iter().zip(args).enumerate() {
                if i >= fixed { (n.g, n.f, n.at) = (8, 8, n.at.next_multiple_of(8)); }
                match place(c, &mut n, k) {
                    _ if !write => {}
                    Place::Far(p) => *p = a as u64,
                    Place::Bits(v) => for (o, p, z) in v { if regs.contains(&(p as usize)) && z < 8 { *(p as *mut u64) = ffi::wide((*k).kind, a); } else { core::ptr::copy_nonoverlapping(a.add(o), p, z); } }
                }
            }
            if !write { (*c).x[31] = base - n.at - 8 & !15; }
        }
        (*c).x[8] = to as u64;
    }, |c| {
        let size = (*ret).size;
        match reals {
            Some((n, e)) => for i in 0..n { core::ptr::copy_nonoverlapping(&raw const (*c).v[i] as *const u8, to.add(i * e), e); },
            None if (*ret).kind == 0 || size > 16 => {}
            None => core::ptr::copy_nonoverlapping((*c).x.as_ptr() as *const u8, to, size),
        }
    });
}
/// Il programma ha risposto: due interi e due decimali, come li vuole Intel.
#[repr(C)]
struct Back { int: [u64; 2], real: [u64; 2] }
/// Noi (o chi per noi) chiamiamo `pc`, una funzione del programma. Senza tipi: gli interi e i decimali dove capitano.
unsafe extern "C" fn inward(pc: u64, s: *const Shape, regs: &[u64; 14], stack: *const u64, back: *mut Back) {
    let b = &mut *back;
    if s.is_null() {
        return visit(pc, |c| {
            for i in 0..6 { (*c).x[i] = regs[i]; }
            ((*c).x[6], (*c).x[7]) = (*stack, *stack.add(1));
            for i in 0..8 { (*c).v[i] = regs[6 + i] as u128; }
            (*c).x[31] &= !15;
        }, |c| (b.int, b.real) = ([(*c).x[0], (*c).x[1]], [(*c).v[0] as u64, (*c).v[1] as u64]));
    }
    let s = &*s;
    let args = ffi::gather(s.ret, &s.args, regs, stack);
    let at: Vec<*const u8> = args.iter().map(|a| a.as_ptr().cast()).collect();
    let far = (*s.ret).kind != 0 && ffi::places(s.ret).is_none();
    let mut v = [0u64; 2];
    direct(pc as usize, s.ret, &s.args, usize::MAX, &at, if far { regs[0] as *mut u8 } else { v.as_mut_ptr().cast() });
    if far { b.int[0] = regs[0]; } else { (b.int, b.real) = ffi::scatter(s.ret, &v); }
}
/// r10 la funzione, r11 i suoi tipi.
#[unsafe(naked)]
unsafe extern "C" fn inside() {
    naked_asm!("push rbp", "mov rbp, rsp", "sub rsp, 144", "mov [rsp], rdi", "mov [rsp+8], rsi", "mov [rsp+16], rdx", "mov [rsp+24], rcx", "mov [rsp+32], r8", "mov [rsp+40], r9",
        "movsd [rsp+48], xmm0", "movsd [rsp+56], xmm1", "movsd [rsp+64], xmm2", "movsd [rsp+72], xmm3", "movsd [rsp+80], xmm4", "movsd [rsp+88], xmm5", "movsd [rsp+96], xmm6", "movsd [rsp+104], xmm7",
        "mov rdi, r10", "mov rsi, r11", "mov rdx, rsp", "lea rcx, [rbp+16]", "lea r8, [rsp+112]", "call {}",
        "mov rax, [rsp+112]", "mov rdx, [rsp+120]", "movsd xmm0, [rsp+128]", "movsd xmm1, [rsp+136]", "leave", "ret", sym inward)
}
/// Un salto nostro a una funzione del programma: `regs` sono i registri di Linux nel contesto del segnale.
pub unsafe fn fell(regs: *mut u64) -> bool {
    let pc = *regs.add(16);
    if !on() || !jit::holds(pc) { return false; }
    if cfg!(feature = "spia") { say!("spia: caduta su {}\n", dyld::where_is(pc as usize)); }
    (*regs.add(2), *regs.add(3), *regs.add(16)) = (pc, 0, inside as *const () as u64);
    true
}

/// I permessi di una pagina come li vuole chi traduce: il testo si legge soltanto.
pub fn text(p: i32) -> i32 { if on() && p & 4 != 0 { p & 3 | 1 } else { p & 7 } }
/// Memoria nuova dove poteva esserci del testo, e forse ce n'è ancora; memoria che se ne va; testo riscritto.
pub unsafe fn fresh(a: usize, n: usize, p: i32) { changed(a, n); if p & 4 != 0 { jit::cover(a as u64, n.next_multiple_of(4) as u64); } }
pub unsafe fn lost(a: usize, n: usize) { if on() { jit::gone(me().cpu, a as u64, n as u64); } }
pub unsafe fn changed(a: usize, n: usize) { if on() { jit::forget(me().cpu, a as u64, n as u64); } }

/// Il programma è già sulla sua pila per i segnali?
pub unsafe fn aside() -> bool { ((*me().cpu).x[31] as usize).wrapping_sub(me().alt[0]) < me().alt[1] }

/// Arriva un segnale: chi risponde usa lo stesso processore, su un pezzo libero della pila del programma; poi si rimette tutto.
pub struct Pause(core::mem::MaybeUninit<Cpu>, bool);
impl Pause {
    pub unsafe fn new(regs: *const u64, apart: bool) -> Pause {
        let mut p = Pause(core::mem::MaybeUninit::uninit(), !me().cpu.is_null());
        if p.1 {
            let c = me().cpu;
            core::ptr::copy_nonoverlapping(c, p.0.as_mut_ptr(), 1);
            // Sotto la pila un programma può usare ancora 128 byte.
            if jit::guest(*regs.add(16)) { (*c).x[31] = *regs.add(7); }
            (*c).x[31] = if apart && me().alt[1] != 0 && !aside() { (me().alt[0] + me().alt[1]) as u64 } else { (*c).x[31] - 128 } & !15;
        }
        p
    }
}
impl Drop for Pause { fn drop(&mut self) { if self.1 { unsafe { core::ptr::copy_nonoverlapping(self.0.as_ptr(), me().cpu, 1); } } } }

/// I registri interrotti da un segnale come li racconta il Mac, in parole da 8 byte: errore, x0-x30, pila, pc, segni, v0-v31.
pub type Context = [u64; 102];
/// Dove tiene `jit` i registri che non sono in `Cpu`: quale x, e il suo posto nel contesto di Linux.
const LIVE: [(usize, usize); 11] = [(0, 8), (1, 9), (2, 0), (3, 1), (8, 2), (9, 3), (19, 11), (20, 4), (21, 5), (22, 6), (31, 7)];
pub unsafe fn context(regs: *const u64, at: u64) -> Context {
    let (c, rip, mut m) = (&*me().cpu, *regs.add(16), [0; 102]);
    m[0] = at;
    // Un dato che non c'è, in lettura o in scrittura.
    m[1] = 0x9200_0006 | (*regs.add(19) & 2) << 5;
    m[2..34].copy_from_slice(&c.x);
    m[34] = if c.busy != 0 { c.busy } else { c.x[30] };
    m[35] = (c.flags >> 14 & 3) << 30 | (c.flags >> 8 & 1) << 29 | (c.flags & 1) << 28;
    core::ptr::copy_nonoverlapping(c.v.as_ptr() as *const u64, m.as_mut_ptr().add(36), 64);
    m[100] = c.fpcr << 32;
    if jit::guest(rip) {
        for (x, k) in LIVE { m[2 + x] = *regs.add(k); }
        if let Some(pc) = jit::origin(rip) { m[34] = pc; }
        let xmm = (*regs.add(23) + 160) as *const u64;
        for k in 0..12 { core::ptr::copy_nonoverlapping(xmm.add(k * 2), m.as_mut_ptr().add(36 + if k < 8 { k } else { k + 8 } * 2), 2); }
    }
    m
}
/// Chi ha risposto al segnale ha cambiato i registri: si va avanti da lì.
pub unsafe fn resume(regs: *mut u64, m: &Context) {
    let c = &mut *me().cpu;
    c.x.copy_from_slice(&m[2..34]);
    core::ptr::copy_nonoverlapping(m.as_ptr().add(36), c.v.as_mut_ptr() as *mut u64, 64);
    (c.pc, c.flags, c.top, c.busy) = (m[34], (m[35] >> 30 & 3) << 14 | (m[35] >> 29 & 1) << 8 | m[35] >> 28 & 1, c.base, 0);
    (*regs.add(8), *regs.add(16)) = (c as *mut Cpu as u64, jit::jump as *const () as u64);
}

/// Per chi cerca un difetto: dov'è caduto il programma.
pub unsafe fn tell(regs: *const u64, at: u64) {
    if !cfg!(feature = "spia") { return; }
    say!("spia: errore a {:x} toccando {at:x}, noi iniziamo a {:x}\n", *regs.add(16), dyld::ours_from());
    say!("spia: rdi {:x} rsi {:x} rdx {:x} rcx {:x} rax {:x}; x19 {:x} x20 {:x} x21 {:x} x22 {:x} sp {:x}\n", *regs.add(8), *regs.add(9), *regs.add(12), *regs.add(14), *regs.add(13), *regs.add(11), *regs.add(4), *regs.add(5), *regs.add(6), *regs.add(7));
    if me().cpu.is_null() { return; }
    let c = &*me().cpu;
    if c.busy != 0 { say!("spia: con step, {:08x} a {}\n", *(c.busy as *const u32), dyld::where_is(c.busy as usize)); }
    let m = context(regs, at);
    for r in 0..31 { say!("x{r} {:x}{}", m[2 + r], if r % 8 == 7 { "\n" } else { "  " }); }
    say!("\n");
    for k in 0..12 { if raw!(21, m[33] + k * 8, 0) != -14 { say!("[sp+{:x}] {:x}  ", k * 8, *((m[33] + k * 8) as *const u64)); } }
    say!("\n");
    if let Some(pc) = jit::origin(*regs.add(16)) { say!("spia: nel programma a {}\n", dyld::where_is(pc as usize)); }
    say!("spia: ultima chiamata a noi da {}\n", dyld::where_is((*c).x[30] as usize));
    let mut f = (*c).x[29] as *const u64;
    for _ in 0..24 { if raw!(21, f, 0) == -14 || f as u64 & 7 != 0 { break; } say!("spia:   da {}\n", dyld::where_is(*f.add(1) as usize)); f = *f as *const u64; }
}
/// I ganci: 16 byte ognuno, a pagine; `HOOKS` dice di chi sono.
const MOST: usize = 1 << 17;
static mut HOOKS: *mut [usize; 2] = core::ptr::null_mut();
static MANY: AtomicUsize = AtomicUsize::new(0);
static mut PAGES: Vec<usize> = Vec::new();
static mut MADE: BTreeMap<(usize, usize), usize> = BTreeMap::new();
#[unsafe(naked)]
unsafe extern "C" fn hook() { naked_asm!("shl r11, 4", "add r11, [rip+{}]", "mov r10, [r11]", "mov r11, [r11+8]", "jmp {}", sym HOOKS, sym inside) }
/// `f` in una forma che possiamo chiamare.
pub unsafe fn to(f: usize) -> usize { if on() { bridge(f, null()) } else { f } }
/// Come `to`, per chi ha in mano una funzione e non un numero.
pub unsafe fn fun<F: Copy>(f: F) -> F { core::mem::transmute_copy(&to(core::mem::transmute_copy(&f))) }
/// Lo stesso per un metodo, di cui si sanno i tipi.
pub unsafe fn method(f: usize, types: *const u8) -> usize { if on() && jit::holds(f as u64) { bridge(f, if types.is_null() { null() } else { from_letters(types) }) } else { f } }
unsafe fn bridge(f: usize, s: *const Shape) -> usize {
    if !jit::holds(f as u64) { return f; }
    // Se è semplice i tipi non servono.
    let s = if !s.is_null() && (*s).easy.is_some() { null() } else { s };
    LOCK.take();
    if let Some(&a) = (*&raw const MADE).get(&(f, s as usize)) { LOCK.leave(); return a; }
    if HOOKS.is_null() { HOOKS = malloc::map(MOST * 16).cast(); }
    let i = MANY.fetch_add(1, AcqRel);
    if i == MOST { say!("hmac: troppe funzioni\n"); sys::quit(134); }
    if i % 255 == 0 {
        (*&raw mut PAGES).push(jit::piece(|c| {
            for k in 0..255u32 { c.b(&[0x41, 0xBB]); c.d(i as u32 + k); c.b(&[0xFF, 0x25]); c.d(4080 - k * 16 - 12); c.b(&[0xCC; 4]); }
            c.b(&(hook as *const () as u64).to_le_bytes());
        }));
    }
    *HOOKS.add(i) = [f, s as usize];
    let a = (&*&raw const PAGES)[i / 255] + i % 255 * 16;
    (*&raw mut MADE).insert((f, s as usize), a);
    LOCK.leave();
    a
}
/// Un gancio torna indietro dal programma: la sua funzione.
unsafe fn tramp(pc: usize) -> Option<usize> { let v = &*&raw const PAGES; let i = v.iter().position(|&p| (p..p + 4080).contains(&pc))?; Some((*HOOKS.add(i * 255 + (pc - v[i]) / 16))[0]) }

// Le funzioni con regole loro.
/// Indirizzi finti per i nomi che non hanno una funzione: `objc_retain_x0`… `objc_release_x31`, poi le strade lente.
static FAKE: [u8; 80] = [1; 80];
pub fn named(n: &str) -> Option<usize> {
    if !on() { return None; }
    let (k, at) = if let Some(k) = n.strip_prefix("objc_retain_x") { (k, 0) } else { (n.strip_prefix("objc_release_x")?, 32) };
    k.parse::<usize>().ok().filter(|k| *k < 31).map(|k| &raw const FAKE as usize + at + k)
}
/// Le strade lente di `variable` e di `message`, qui sotto.
const OWN: usize = 64;
const SEEK: usize = 65;
const BEGIN: usize = 66;
const AFTER: usize = 67;
unsafe fn special(pc: usize) -> Option<What> {
    match pc.wrapping_sub(&raw const FAKE as usize) {
        k @ 0..64 => return Some(What::Fake(k)),
        OWN => return Some(What::Raw(|c| { (*c).x[0] = kept(c, |c| { let d = (*c).x[0] as *const usize; (dyld::own(*d.add(1)) + *d.add(2)) as u64 }) })),
        SEEK => return Some(What::Raw(|c| (*c).pc = kept(c, |c| objc::seek((*c).x[0] as *const usize, (*c).x[1] as usize) as u64))),
        BEGIN => return Some(What::Raw(|c| { (*c).x.copy_within(21..29, 0); ((*c).pc, (*c).x[30]) = ((*c).x[20], &raw const FAKE as u64 + AFTER as u64); })),
        AFTER => return Some(What::Raw(|c| { let u = *((*c).x[19] as *const *const u64).add(4); if u.is_null() { thread::pthread_exit(0); } turn(c, u); })),
        _ => {}
    }
    OWNS.iter().find(|o| o.0 as usize == pc).map(|o| o.1).or_else(|| {
        extern "C" { static __start_altri: Other; static __stop_altri: Other; }
        let (a, b) = (&raw const __start_altri, &raw const __stop_altri);
        let o = core::slice::from_raw_parts(a, b.offset_from(a) as usize).iter().find(|o| o.0 as usize == pc)?;
        let fixed = if [old::_hmac_alert as *const u8 as usize, notes::_hmac_wrong as *const u8 as usize].contains(&pc) { 7 } else if pc == notes::_hmac_wrong_f as *const u8 as usize { 6 } else { 0 };
        Some(match o.1 as usize { 0 => What::Same(o.2 as usize), k @ 1..8 => What::Variadic(o.2 as usize, k, fixed), k => What::Loose(o.2 as usize, k & 7) })
    })
}
/// Le nostre funzioni che per il programma Arm sono un'altra cosa: i messaggi, i salti all'indietro, le variabili del thread.
struct Own(*const u8, What);
// SAFETY: indirizzi fissi.
unsafe impl Sync for Own {}
struct Word(*const u8);
unsafe impl Sync for Word {}
static MESSAGE: Word = Word(message as *const u8);
static VARIABLE: Word = Word(variable as *const u8);
static OWNS: [Own; 14] = [
    Own(mach::stack_ok as *const u8, What::Raw(|_| {})),
    Own(objc::forward as *const u8, What::Raw(|c| unsafe { stray(c) })),
    Own(objc::objc_msgSend as *const u8, What::Slot(&raw const MESSAGE as *const usize)), Own(dyld::variable as *const u8, What::Slot(&raw const VARIABLE as *const usize)),
    Own(objc::objc_msgSendSuper2 as *const u8, What::Raw(|c| unsafe { above(c, true) })), Own(objc::objc_msgSendSuper as *const u8, What::Raw(|c| unsafe { above(c, false) })),
    Own(sys::_setjmp as *const u8, What::Raw(|c| unsafe { save(c, false) })), Own(sys::setjmp as *const u8, What::Raw(|c| unsafe { save(c, true) })), Own(sys::sigsetjmp as *const u8, What::Raw(|c| unsafe { let w = (*c).x[1] as u32 != 0; save(c, w) })),
    Own(sys::_longjmp as *const u8, What::Raw(leap)), Own(sys::siglongjmp as *const u8, What::Raw(leap)),
    Own(thread::getcontext as *const u8, What::Raw(|c| unsafe { keep(c, (*c).x[0] as *mut u64); (*c).x[0] = 0; })), Own(thread::setcontext as *const u8, What::Raw(|c| unsafe { turn(c, (*c).x[0] as *const u64) })), Own(thread::swapcontext as *const u8, What::Raw(|c| unsafe { keep(c, (*c).x[0] as *mut u64); turn(c, (*c).x[1] as *const u64) })),
];

/// Un messaggio, coi registri del programma nel processore: x0 è rdi, x1 è rsi, e solo rax, rcx e rdx sono liberi. La classe si
/// ricorda chi risponde (`objc::Cache`).
#[unsafe(naked)]
#[unsafe(link_section = "guest")]
unsafe extern "C" fn message() {
    naked_asm!("test rdi, rdi", "jz 7f", "mov rcx, [rdi]", "mov rcx, [rcx+16]", "mov rdx, rsi", "and rdx, [rcx]",
        "3: cmp rsi, [rcx+rdx+32]", "jne 4f", "mov rax, [rcx+rdx+48]", "jmp [rip+{leap}]",
        "4: cmp qword ptr [rcx+rdx+32], 0", "je 5f", "add rdx, 32", "and rdx, [rcx]", "jmp 3b",
        "5: lea rax, [rip+{fake}+65]", "jmp [rip+{leap}]",
        "7: xor esi, esi", "xorps xmm0, xmm0", "xorps xmm1, xmm1", "xorps xmm2, xmm2", "xorps xmm3, xmm3", "jmp [rip+{back}]", leap = sym LEAP, back = sym BACK, fake = sym FAKE)
}
/// L'indirizzo di una variabile del thread: x0 è la sua scheda.
#[unsafe(naked)]
#[unsafe(link_section = "guest")]
unsafe extern "C" fn variable() {
    naked_asm!("mov rcx, [rdi+8]", "mov rcx, gs:[rcx]", "test rcx, rcx", "jz 2f", "add rcx, [rdi+16]", "mov rdi, rcx", "jmp [rip+{back}]", "2: lea rax, [rip+{fake}+64]", "jmp [rip+{leap}]", leap = sym LEAP, back = sym BACK, fake = sym FAKE)
}
/// Un messaggio che nessuno ha preso.
unsafe fn stray(c: *mut Cpu) {
    let (mut old, mut said) = (core::ptr::read(c), None);
    let s = (*c).x[1] as usize;
    let to = objc::hand_arm((*c).x[0] as usize, s, |_, k| taken(&mut old, k), |ret, out| said = Some((ret, out.to_vec())));
    let at = if to != 0 { objc::seek(to as *const usize, s) } else { 0 };
    ((*c).x, (*c).v, (*c).flags, (*c).pc) = (old.x, old.v, old.flags, old.pc);
    if to != 0 { ((*c).x[0], (*c).pc) = (to as u64, at as u64); } else if let Some((ret, out)) = said { ((*c).v[0], (*c).v[1]) = (0, 0); reply(c, ret, &out); }
}
/// A chi sta sopra: x0 è la coppia oggetto e classe.
unsafe fn above(c: *mut Cpu, two: bool) {
    let p = (*c).x[0] as *const usize;
    (*c).pc = kept(c, |c| objc::over(p, (*c).x[1] as usize, two) as u64);
    (*c).x[0] = *p as u64;
}

/// `setjmp`: x19-x30, la pila, d8-d15, le nostre due pile e i segnali bloccati. I 24 posti di `jmp_buf`.
unsafe fn save(c: *mut Cpu, signals: bool) {
    let b = (*c).x[0] as *mut u64;
    for k in 0..13 { *b.add(k) = (*c).x[19 + k]; }
    for k in 0..8 { *b.add(13 + k) = (*c).v[8 + k] as u64; }
    let mut m = 0u32;
    if signals { sys::sigprocmask(1, null(), &mut m); }
    (*b.add(21), *b.add(23)) = ((*c).base, (signals as u64) << 32 | m as u64);
    (*c).x[0] = 0;
}
unsafe fn leap(c: *mut Cpu) {
    let (b, v) = ((*c).x[0] as *const u64, (*c).x[1] as u32);
    for k in 0..13 { (*c).x[19 + k] = *b.add(k); }
    for k in 0..8 { (*c).v[8 + k] = *b.add(13 + k) as u128; }
    if *b.add(23) >> 32 != 0 { let m = *b.add(23) as u32; sys::sigprocmask(3, &m, core::ptr::null_mut()); }
    sink(c, *b.add(21));
    ((*c).pc, (*c).x[0]) = ((*c).x[30], v.max(1) as u64);
}
/// Lascia le chiamate nostre in mezzo, fino a quella con la pila `base`. Chi torna da lì in su lo fa per la strada lunga, perché
/// quello che c'era scritto sulla nostra pila può non valere più.
unsafe fn sink(c: *mut Cpu, base: u64) {
    while (*c).base != base && !me().level.is_null() { let l = &*me().level; (*c).base = l.base; me().level = l.up; }
    (*c).top = (*c).base;
}
/// Lo stesso, fino al livello `l`.
pub unsafe fn drop_to(c: *mut Cpu, l: *mut Level) {
    while me().level != l && !me().level.is_null() { let k = &*me().level; (*c).base = k.base; me().level = k.up; }
    (*c).top = (*c).base;
}
/// `ucontext.h`: dal byte 56 x19-x30, la pila, d8-d15 e il livello.
unsafe fn keep(c: *mut Cpu, u: *mut u64) { for k in 0..13 { *u.add(7 + k) = (*c).x[19 + k]; } for k in 0..8 { *u.add(20 + k) = (*c).v[8 + k] as u64; } *u.add(28) = (*c).base; }
unsafe fn turn(c: *mut Cpu, u: *const u64) {
    for k in 0..13 { (*c).x[19 + k] = *u.add(7 + k); }
    for k in 0..8 { (*c).v[8 + k] = *u.add(20 + k) as u128; }
    sink(c, *u.add(28));
    ((*c).pc, (*c).x[0]) = ((*c).x[30], 0);
}
/// Una pila nuova comincia da `BEGIN` e finisce in `AFTER`: x19 è il contesto, x20 la funzione, poi gli argomenti.
pub unsafe fn make_context(u: *mut u64, f: usize, n: i32, va: *mut fmt::List) {
    for i in 0..n.clamp(0, 8) as usize { *u.add(9 + i) = fmt::next(va); }
    (*u.add(7), *u.add(8), *u.add(17), *u.add(18), *u.add(19), *u.add(28)) = (u as u64, f as u64, 0, &raw const FAKE as u64 + BEGIN as u64, *u.add(1) + *u.add(2) & !15, (*cpu()).base);
}

/// Il programma è per Apple Silicon: si prepara tutto quello che serve prima di metterlo in memoria.
pub unsafe fn start(own: impl Iterator<Item = (usize, &'static str)>) {
    [LEAP, BACK] = jit::ways();
    TYPED = own.filter(|e| !e.1.is_empty()).collect();
    (*&raw mut TYPED).sort_unstable_by_key(|e| e.0);
    ON.store(true, Release);
    sys::catch();
    if cfg!(feature = "spia") && !stdlib::getenv(c"TIPI".as_ptr().cast()).is_null() { for e in &*&raw const TYPED { meet(e.0); } for e in dyld::exports().iter().filter(|e| e.2.is_empty() && special(e.1 as usize).is_none()) { say!("spia: senza tipi {}\n", e.0); } }
}
