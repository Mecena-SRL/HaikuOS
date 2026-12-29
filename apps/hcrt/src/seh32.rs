//! Eccezioni dei programmi a 32 bit: chi le prende sta in una lista sullo stack (`fs:[0]`), e ognuno chiude i suoi blocchi da sé.
//! Le forme sono quelle documentate da Microsoft (`EXCEPTION_REGISTRATION`, `CONTEXT`) e quelle che LLVM scrive per x86.
use crate::*;
use core::arch::naked_asm;
use core::mem::{offset_of, transmute, zeroed};

/// I registri in un momento: la forma di `CONTEXT` a 32 bit.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Context {
    kind: u32,
    dr: [u32; 6],
    float: [u8; 112],
    seg: [u32; 4],
    edi: usize,
    esi: usize,
    ebx: usize,
    edx: usize,
    ecx: usize,
    eax: usize,
    ebp: usize,
    pub eip: usize,
    cs: u32,
    eflags: u32,
    pub esp: usize,
    ss: u32,
    /// Come lo scrive `fxsave`.
    fx: [u8; 512],
}
const _: () = assert!(size_of::<Context>() == 0x2CC && offset_of!(Context, edi) == 0x9C && offset_of!(Context, fx) == 0xCC);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Record {
    pub code: u32,
    pub flags: u32,
    pub next: *mut Record,
    pub at: usize,
    pub n: u32,
    pub info: [usize; 15],
}
const UNWINDING: u32 = 2;
const EXIT: u32 = 4;
/// Si sta chiudendo, non cercando chi prende.
pub const CLOSING: u32 = 0x66;
const END: usize = usize::MAX;

#[repr(C)]
pub struct Pointers {
    rec: *mut Record,
    ctx: *mut Context,
}
type Handler = unsafe extern "C" fn(*mut Record, usize, *mut Context, *mut usize) -> i32;
type Filter = unsafe extern "system" fn(*const Pointers) -> i32;

pub unsafe fn at<T: Copy>(p: usize) -> T {
    (p as *const T).read_unaligned()
}
pub unsafe fn rva(base: usize, p: usize) -> usize {
    base + at::<u32>(p) as usize
}

/// Moduli caricati: inizio e fine.
static mut MODULES: Vec<(usize, usize)> = Vec::new();
static mut VECTORED: [Vec<Filter>; 2] = [Vec::new(), Vec::new()];
static mut LAST: Option<Filter> = None;
pub unsafe fn module(base: usize) {
    (*&raw mut MODULES).reserve(512usize.saturating_sub((*&raw const MODULES).len()));
    (*&raw mut MODULES).push((base, base + at::<u32>(base + at::<u32>(base + 0x3C) as usize + 80) as usize));
}

unsafe fn listed(which: usize, p: &Pointers) -> bool {
    let mut i = 0;
    while let Some(f) = (&(*&raw const VECTORED))[which].get(i) {
        if f(p) == -1 { return true; }
        i += 1;
    }
    false
}
/// Chi è in lista da `n` in poi, dentro lo stack del thread.
unsafe fn node(n: usize) -> Option<[usize; 2]> {
    (n % 4 == 0 && (teb(LOW)..teb(HIGH)).contains(&n)).then(|| at(n))
}
/// Cerca chi prende l'eccezione. Se torna, il programma riprende da `ctx`.
unsafe extern "C" fn dispatch(rec: *mut Record, ctx: *mut Context) {
    let p = Pointers { rec, ctx };
    if !listed(0, &p) && !search(&p) {
        listed(1, &p);
        if UnhandledExceptionFilter(&p) != -1 { die(&*rec); }
    } else {
        listed(1, &p);
    }
}
unsafe fn search(p: &Pointers) -> bool {
    let mut n = teb(CHAIN);
    (*p.rec).flags &= 1;
    while let Some([next, handler]) = node(n) {
        if transmute::<usize, Handler>(handler)(p.rec, n, p.ctx, &mut 0) == 0 { return true; }
        n = next;
    }
    false
}
unsafe fn die(r: &Record) -> ! {
    io::flush_all();
    HaikuDie(r.code, r.at, r.info[0], r.info[1])
}

/// Qui salta il sistema dopo un errore della CPU: sullo stack, dopo 4 byte, i registri e poi l'eccezione (`win_fault`).
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn haiku_fault() {
    naked_asm!("lea eax, [esp+4]", "lea edx, [esp+0x2D0]", "push eax", "push edx", "call {}", "add esp, 8", "lea eax, [esp+4]", "push eax", "call {}", sym dispatch, sym jump)
}
/// Riprende da `c`: gli ultimi registri passano per i 16 byte sotto il suo stack, che nessuno usa.
unsafe extern "C" fn jump(c: *const Context) -> ! {
    #[repr(align(16))]
    struct Fx([u8; 512]);
    if (*c).kind & 0x20 != 0 {
        let f = Fx((*c).fx);
        core::arch::asm!("fxrstor [{}]", in(reg) &f);
    }
    core::arch::asm!(
        "mov eax, [ecx+0xC4]", "mov edx, [ecx+0xB8]", "mov [eax-4], edx", "mov edx, [ecx+0xC0]", "mov [eax-8], edx", "mov edx, [ecx+0xB0]", "mov [eax-12], edx",
        "mov edx, [ecx+0xAC]", "mov [eax-16], edx", "mov edi, [ecx+0x9C]", "mov esi, [ecx+0xA0]", "mov ebx, [ecx+0xA4]", "mov edx, [ecx+0xA8]", "mov ebp, [ecx+0xB4]",
        "lea esp, [eax-16]", "pop ecx", "pop eax", "popfd", "ret", in("ecx") c, options(noreturn))
}

/// Lancia per conto di chi chiama: i registri sono i suoi, e lì si torna se il gestore dice di andare avanti.
#[export_name = "k_RaiseException"]
#[unsafe(naked)]
pub unsafe extern "system" fn RaiseException(code: u32, flags: u32, n: u32, args: *const usize) {
    naked_asm!(
        "push ebp", "mov ebp, esp", "and esp, -16", "sub esp, 0x2D0",
        "mov [esp+0xB4], eax", "mov [esp+0xB0], ecx", "mov [esp+0xAC], edx", "mov [esp+0xA8], ebx", "mov [esp+0xA4], esi", "mov [esp+0xA0], edi",
        "mov eax, [ebp]", "mov [esp+0xB8], eax", "mov eax, [ebp+4]", "mov [esp+0xBC], eax", "lea eax, [ebp+24]", "mov [esp+0xC8], eax",
        "pushfd", "pop dword ptr [esp+0xC4]", "mov dword ptr [esp+4], 0x10027", "fxsave [esp+0xD0]",
        "lea edx, [esp+4]", "lea eax, [ebp+8]", "push eax", "push edx", "call {}", sym raise)
}
unsafe extern "C" fn raise(c: *mut Context, a: *const usize) -> ! {
    let mut r: Record = zeroed();
    (r.code, r.flags, r.at) = (*a as u32, *a.add(1) as u32 & 1, (*c).eip);
    (*c).seg = [0x2B, 0x53, 0x2B, 0x2B];
    ((*c).cs, (*c).ss) = (0x23, 0x2B);
    let args = *a.add(3) as *const usize;
    if !args.is_null() {
        r.n = (*a.add(2) as u32).min(15);
        core::ptr::copy_nonoverlapping(args, r.info.as_mut_ptr(), r.n as usize);
    }
    dispatch(&mut r, c);
    if r.flags & 1 != 0 { die(&r); }
    jump(c)
}
#[export_name = "k_RtlCaptureContext"]
#[unsafe(naked)]
pub unsafe extern "system" fn RtlCaptureContext(c: *mut Context) {
    naked_asm!(
        "push eax", "mov eax, [esp+8]", "mov [eax+0xAC], ecx", "mov [eax+0xA8], edx", "mov [eax+0xA4], ebx", "mov [eax+0xA0], esi", "mov [eax+0x9C], edi", "mov [eax+0xB4], ebp",
        "pop ecx", "mov [eax+0xB0], ecx", "mov ecx, [esp]", "mov [eax+0xB8], ecx", "lea ecx, [esp+8]", "mov [eax+0xC4], ecx", "pushfd", "pop dword ptr [eax+0xC0]",
        "mov dword ptr [eax], 0x10007", "mov dword ptr [eax+0xBC], 0x23", "mov dword ptr [eax+0xC8], 0x2B", "ret 4")
}

k! {
    fn RtlRestoreContext(c: *const Context, _r: usize) -> ! { jump(c) }
    fn RtlRaiseException(r: *const Record) { RaiseException((*r).code, (*r).flags, (*r).n, (*r).info.as_ptr()) }
    /// Chiude quello che c'è in lista fino a `frame`, che resta il primo; senza `frame` tutto. Torna a chi chiama.
    fn RtlUnwind(frame: usize, _ip: usize, r: *mut Record, value: usize) -> usize {
        let (mut own, mut c): (Record, Context) = (zeroed(), zeroed());
        let r = if r.is_null() { own.code = 0xC000_0027; &raw mut own } else { r };
        RtlCaptureContext(&mut c);
        c.eax = value;
        (*r).flags = (*r).flags & 1 | UNWINDING | if frame == 0 { EXIT } else { 0 };
        while teb(CHAIN) != frame {
            let n = teb(CHAIN);
            let Some([next, handler]) = node(n) else { if frame == 0 || frame == END { break } else { die(&*r) } };
            transmute::<usize, Handler>(handler)(r, n, &mut c, &mut 0);
            set_teb(CHAIN, next);
        }
        value
    }
    fn RtlPcToFileHeader(pc: usize, base: *mut usize) -> usize { *base = (*&raw const MODULES).iter().find(|m| (m.0..m.1).contains(&pc)).map_or(0, |m| m.0); *base }
    fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut usize, hash: *mut u32) -> u16 {
        let mut c: Context = zeroed();
        RtlCaptureContext(&mut c);
        let (mut p, mut i, mut got) = (c.ebp, 0, 0);
        while let Some([up, pc]) = node(p).filter(|_| got < n) {
            if i >= skip { *out.add(got as usize) = pc; got += 1; }
            if up <= p { break; }
            (p, i) = (up, i + 1);
        }
        if !hash.is_null() { *hash = got; }
        got as u16
    }

    fn AddVectoredExceptionHandler(first: u32, f: Filter) -> usize { list(0, first, f) }
    fn AddVectoredContinueHandler(first: u32, f: Filter) -> usize { list(1, first, f) }
    fn RemoveVectoredExceptionHandler(f: usize) -> u32 { unlist(0, f) }
    fn RemoveVectoredContinueHandler(f: usize) -> u32 { unlist(1, f) }
    fn SetUnhandledExceptionFilter(f: Option<Filter>) -> Option<Filter> { core::mem::replace(&mut *&raw mut LAST, f) }
    fn UnhandledExceptionFilter(p: *const Pointers) -> i32 {
        match LAST.map_or(0, |f| f(p)) {
            1 => { io::flush_all(); ExitProcess((*(*p).rec).code) }
            r => r,
        }
    }
    fn RaiseFailFastException(r: *const Record, _c: usize, _f: u32) { if r.is_null() { HaikuDie(0xC000_0409, 0, 0, 0) } die(&*r) }
}
unsafe fn list(which: usize, first: u32, f: Filter) -> usize {
    let v = &mut (&mut (*&raw mut VECTORED))[which];
    v.insert(if first != 0 { 0 } else { v.len() }, f);
    f as usize
}
unsafe fn unlist(which: usize, f: usize) -> u32 {
    let v = &mut (&mut (*&raw mut VECTORED))[which];
    let i = v.iter().position(|x| *x as usize == f);
    i.map(|i| v.remove(i)).is_some() as u32
}

/// Chiama un pezzo di una funzione del programma col suo `ebp`.
#[unsafe(naked)]
pub unsafe extern "C" fn inside(code: usize, ebp: usize) -> usize {
    naked_asm!("push ebp", "push ebx", "push esi", "push edi", "mov eax, [esp+20]", "mov ebp, [esp+24]", "call eax", "pop edi", "pop esi", "pop ebx", "pop ebp", "ret")
}

// I blocchi `__try` del C. Dopo la voce in lista (`node`): tabella, livello dove si è; `ebp` è a `node + 16`.
// La tabella, per ogni livello: quello fuori, il filtro (zero: `__finally`), il blocco.
unsafe fn seh(r: *mut Record, node: usize, c: *mut Context, table: usize, none: usize) -> i32 {
    if (*r).flags & CLOSING != 0 { close(node, table, none, none); return 1; }
    let p = Pointers { rec: r, ctx: c };
    *((node - 4) as *mut *const Pointers) = &p;
    let mut l = at::<usize>(node + 12);
    while l != none {
        let [up, filter, to]: [usize; 3] = at(table + 12 * l);
        if filter != 0 {
            match inside(filter, node + 16) as i32 {
                0 => {}
                n if n < 0 => return 0,
                _ => {
                    RtlUnwind(node, 0, r, 0);
                    close(node, table, l, none);
                    *((node + 12) as *mut usize) = up;
                    // Rimette da sé il suo stack, e non torna.
                    inside(to, node + 16);
                }
            }
        }
        l = up;
    }
    1
}
/// Esegue i `__finally` fino al livello `to`, che resta aperto.
unsafe fn close(node: usize, table: usize, to: usize, none: usize) {
    let l = (node + 12) as *mut usize;
    while *l != none && *l != to {
        let [up, filter, code]: [usize; 3] = at(table + 12 * *l);
        *l = up;
        if filter == 0 { inside(code, node + 16); }
    }
}
c! {
    fn _except_handler3(r: *mut Record, node: usize, c: *mut Context, _d: usize) -> i32 { seh(r, node, c, at(node + 8), END) }
    fn _except_handler2(r: *mut Record, node: usize, c: *mut Context, _d: usize) -> i32 { seh(r, node, c, at(node + 8), END) }
    // Dal 2005: la tabella è mascherata col biscotto del modulo, e comincia dopo 16 byte.
    fn _except_handler4_common(k: *const usize, _check: usize, r: *mut Record, node: usize, c: *mut Context, _d: usize) -> i32 { seh(r, node, c, (at::<usize>(node + 8) ^ *k) + 16, END - 1) }
    fn _local_unwind2(node: usize, to: usize) { close(node, at(node + 8), to, END) }
    fn _local_unwind4(k: *const usize, node: usize, to: usize) { close(node, (at::<usize>(node + 8) ^ *k) + 16, to, END - 1) }
    fn _global_unwind2(node: usize) { RtlUnwind(node, 0, core::ptr::null_mut(), 0); }
}
s! { fn _seh_longjmp_unwind(b: *const [usize; 16]) { _local_unwind2((*b)[6], (*b)[7]) } }
