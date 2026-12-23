//! Eccezioni: chi le lancia, chi le prende, e come si torna indietro lungo lo stack. Tutto gira nel programma: il
//! sistema mette solo sullo stack l'errore della CPU e salta a `haiku_fault`. I formati sono quelli documentati da
//! Microsoft («x64 exception handling») e quelli che LLVM scrive nei programmi che compila.
use crate::*;
use core::arch::{global_asm, naked_asm};
use core::mem::{offset_of, transmute, zeroed};
use core::ptr::null;

/// I registri in un momento: la forma di `CONTEXT`.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Context {
    home: [usize; 6],
    kind: u32,
    mxcsr: u32,
    seg: [u16; 6],
    eflags: u32,
    dr: [usize; 6],
    /// Nell'ordine dei numeri dei registri: rax, rcx, rdx, rbx, rsp, rbp, rsi, rdi, r8…
    pub r: [usize; 16],
    pub rip: usize,
    fp: [u32; 40],
    xmm: [[u64; 2]; 16],
    rest: [u64; 70],
}
const RAX: usize = 0;
const RSP: usize = 4;
const _: () = assert!(size_of::<Context>() == 0x4D0 && offset_of!(Context, rip) == 0xF8 && offset_of!(Context, xmm) == 0x1A0);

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
pub const UNWINDING: u32 = 2;
const EXIT: u32 = 4;
pub const TARGET: u32 = 0x20;
/// Si sta chiudendo, non cercando chi prende.
pub const CLOSING: u32 = 0x66;
/// A fine corsa si chiama `info[0]`, che dice da dove si riprende.
pub const CALLBACK: u32 = 0x8000_0029;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pointers {
    pub rec: *mut Record,
    pub ctx: *mut Context,
}
#[repr(C)]
pub struct Dispatcher {
    pub pc: usize,
    pub base: usize,
    pub func: *const [u32; 3],
    pub frame: usize,
    pub target: usize,
    pub ctx: *mut Context,
    handler: usize,
    pub data: *const u32,
    history: usize,
    pub scope: u32,
}
type Handler = unsafe extern "C" fn(*mut Record, usize, *mut Context, *mut Dispatcher) -> i32;
type Filter = unsafe extern "C" fn(*const Pointers) -> i32;

pub unsafe fn at<T: Copy>(p: usize) -> T {
    (p as *const T).read_unaligned()
}
pub unsafe fn rva(base: usize, p: usize) -> usize {
    base + at::<u32>(p) as usize
}

/// Moduli caricati: inizio, fine, tabella delle funzioni, quante. Poi quelle aggiunte dal programma.
static mut MODULES: Vec<(usize, usize, usize, usize)> = Vec::new();
static mut VECTORED: [Vec<Filter>; 2] = [Vec::new(), Vec::new()];
static mut LAST: Option<Filter> = None;

/// Un modulo in più: da qui si sa tornare indietro anche attraverso le sue funzioni.
pub unsafe fn module(base: usize) {
    // Posto per tutte subito: chi legge da un altro thread non deve trovarle spostate.
    (*&raw mut MODULES).reserve(512usize.saturating_sub((*&raw const MODULES).len()));
    let h = base + at::<u32>(base + 0x3C) as usize + 24;
    (*&raw mut MODULES).push((base, base + at::<u32>(h + 56) as usize, rva(base, h + 112 + 24), at::<u32>(h + 112 + 28) as usize / 12));
}

/// La riga della funzione che contiene `pc`, e il suo modulo. Una funzione che non tocca lo stack non ne ha.
unsafe fn lookup(pc: usize) -> (usize, *const [u32; 3]) {
    let Some(m) = (*&raw const MODULES).iter().find(|m| (m.0..m.1).contains(&pc)) else { return (0, null()) };
    let (o, t) = ((pc - m.0) as u32, core::slice::from_raw_parts(m.2 as *const [u32; 3], m.3));
    let i = t.partition_point(|f| f[0] <= o);
    if i == 0 || o >= t[i - 1][1] {
        return (m.0, null());
    }
    let mut f = &raw const t[i - 1];
    // Un rimando a un'altra riga.
    while (*f)[2] & 1 != 0 {
        f = (m.0 + ((*f)[2] & !1) as usize) as *const [u32; 3];
    }
    (m.0, f)
}

/// Le istruzioni da `pc` in poi sono la chiusura della funzione? Allora le esegue su `c`.
unsafe fn epilogue(pc: usize, base: usize, f: [u32; 3], frame: usize, c: &mut Context) -> bool {
    let (mut p, mut s) = (pc, c.r[RSP]);
    let b = |p: usize| at::<u8>(p);
    // `add rsp, n` oppure `lea rsp, [rbp + n]`.
    if b(p) == 0x48 && b(p + 1) == 0x83 && b(p + 2) == 0xC4 {
        s = s.wrapping_add(b(p + 3) as i8 as usize);
        p += 4;
    } else if b(p) == 0x48 && b(p + 1) == 0x81 && b(p + 2) == 0xC4 {
        s = s.wrapping_add(at::<i32>(p + 3) as usize);
        p += 7;
    } else if b(p) & 0xFE == 0x48 && b(p + 1) == 0x8D && b(p + 2) >> 3 & 7 == 4 && frame != 0 && (b(p + 2) & 7) as usize | ((b(p) & 1) as usize) << 3 == frame {
        match b(p + 2) >> 6 {
            1 => (s, p) = (c.r[frame].wrapping_add(b(p + 3) as i8 as usize), p + 4),
            2 => (s, p) = (c.r[frame].wrapping_add(at::<i32>(p + 3) as usize), p + 7),
            _ => return false,
        }
    }
    let mut pops = [(0, 0); 16];
    let mut n = 0;
    loop {
        let rex = (b(p) == 0x41) as usize;
        if b(p + rex) & 0xF8 != 0x58 || n == 16 { break; }
        pops[n] = ((b(p + rex) & 7) as usize | rex << 3, s);
        (n, s, p) = (n + 1, s + 8, p + 1 + rex);
    }
    let out = |to: usize| !(base + f[0] as usize..base + f[1] as usize).contains(&to);
    let ok = match b(p) {
        0xC3 | 0xC2 => true,
        0xF3 => b(p + 1) == 0xC3,
        0xEB => out((p + 2).wrapping_add(b(p + 1) as i8 as usize)),
        0xE9 => out((p + 5).wrapping_add(at::<i32>(p + 1) as usize)),
        0xFF => b(p + 1) == 0x25,
        0x48 => b(p + 1) == 0xFF && b(p + 2) & 0x38 == 0x20,
        _ => false,
    };
    if !ok { return false; }
    pops[..n].iter().for_each(|&(r, a)| c.r[r] = at(a));
    (c.rip, c.r[RSP]) = (at(s), s + 8);
    true
}

/// Porta `c` da dentro la funzione `f` a chi l'ha chiamata. Dà il gestore di tipo `kind`, i suoi dati e il riquadro.
unsafe fn step(kind: u8, base: usize, pc: usize, f: *const [u32; 3], c: &mut Context) -> (usize, *const u32, usize) {
    let mut f = *f;
    let mut u = base + f[2] as usize;
    let off = pc - base - f[0] as usize;
    let (flags, prolog) = (at::<u8>(u) >> 3, at::<u8>(u + 1) as usize);
    let (reg, up) = { let b: u8 = at(u + 3); ((b & 15) as usize, (b >> 4) as usize * 16) };
    let code = |u: usize, i: usize| (at::<u8>(u + 4 + 2 * i) as usize, at::<u8>(u + 5 + 2 * i) & 15, (at::<u8>(u + 5 + 2 * i) >> 4) as usize);
    let inside = off < prolog;
    // Il riquadro della funzione: rsp, o il registro che lo tiene se è già stato messo.
    let set = reg != 0 && (!inside || flags & 4 != 0 || (0..at::<u8>(u + 2) as usize).any(|i| code(u, i).1 == 3 && code(u, i).0 <= off));
    let frame = if set { c.r[reg] - up } else { c.r[RSP] };
    if !inside && epilogue(pc, base, f, reg, c) {
        return (0, null(), frame);
    }
    let (mut first, mut machine) = (true, false);
    let (mut handler, mut data) = (0, null());
    loop {
        let (n, mut i) = (at::<u8>(u + 2) as usize, 0);
        while i < n {
            let (when, op, info) = code(u, i);
            let (short, long) = (at::<u16>(u + 6 + 2 * i) as usize, at::<u32>(u + 6 + 2 * i) as usize);
            let done = !first || when <= off;
            let s = c.r[RSP];
            // I salvataggi si contano dal riquadro.
            let from = if set { frame } else { s };
            i += match op {
                0 => { if done { (c.r[info], c.r[RSP]) = (at(s), s + 8); } 1 }
                1 if info == 0 => { if done { c.r[RSP] = s + short * 8; } 2 }
                1 => { if done { c.r[RSP] = s + long; } 3 }
                2 => { if done { c.r[RSP] = s + info * 8 + 8; } 1 }
                3 => { if done { c.r[RSP] = c.r[reg] - up; } 1 }
                4 => { if done { c.r[info] = at(from + short * 8); } 2 }
                5 => { if done { c.r[info] = at(from + long); } 3 }
                8 => { if done { c.xmm[info] = at(from + short * 16); } 2 }
                9 => { if done { c.xmm[info] = at(from + long); } 3 }
                10 => { if done { let m = s + info * 8; (c.rip, c.r[RSP], machine) = (at(m), at(m + 24), true); } 1 }
                6 => 2,
                _ => 3,
            };
        }
        let tail = u + 4 + 2 * (n + n % 2);
        let flags = at::<u8>(u) >> 3;
        if flags & 4 == 0 {
            if first && !inside && flags & kind != 0 { (handler, data) = (rva(base, tail), (tail + 4) as *const u32); }
            break;
        }
        // Il seguito della descrizione è di un'altra riga; il gestore anche.
        f = at(tail);
        u = base + f[2] as usize;
        first = false;
        if (at::<u8>(u) >> 3) & 4 == 0 && (at::<u8>(u) >> 3) & kind != 0 {
            let n = at::<u8>(u + 2) as usize;
            let t = u + 4 + 2 * (n + n % 2);
            (handler, data) = (rva(base, t), (t + 4) as *const u32);
        }
    }
    if !machine {
        (c.rip, c.r[RSP]) = (at(c.r[RSP]), c.r[RSP] + 8);
    }
    (handler, data, frame)
}

/// Un passo indietro da `c`: riempie `d`. Vero se la funzione ha un gestore.
unsafe fn back(kind: u8, c: &mut Context, d: &mut Dispatcher) -> bool {
    let s = c.r[RSP];
    d.pc = c.rip;
    (d.base, d.func) = lookup(c.rip);
    if d.func.is_null() {
        (c.rip, c.r[RSP], d.frame) = (at(s), s + 8, s);
        return false;
    }
    (d.handler, d.data, d.frame) = step(kind, d.base, d.pc, d.func, c);
    d.handler != 0
}
/// `c` è ancora dentro lo stack del thread?
unsafe fn inside(c: &Context) -> bool {
    c.r[RSP] % 8 == 0 && (teb(0x10)..teb(8)).contains(&c.r[RSP]) && c.rip != 0
}

/// Prima di tutti chi si è messo in lista: vero se si riprende. Usa poco stack: Go ne ha poco.
#[inline(never)]
unsafe fn listed(which: usize, p: &Pointers) -> bool {
    let mut i = 0;
    while let Some(f) = (&(*&raw const VECTORED))[which].get(i) {
        if f(p) == -1 { return true; }
        i += 1;
    }
    false
}

/// Lancia `r` per conto di chi ha chiamato chi chiama questa: da lì si cerca, e lì si torna se il gestore dice di andare avanti.
#[inline(never)]
unsafe fn throw(r: &mut Record) -> ! {
    let (mut c, mut d): (Context, Dispatcher) = (zeroed(), zeroed());
    RtlCaptureContext(&mut c);
    back(0, &mut c, &mut d);
    r.at = c.rip;
    back(0, &mut c, &mut d);
    dispatch(r, &mut c);
    if r.flags & 1 != 0 { die(r); }
    jump(&c)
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
#[inline(never)]
unsafe fn search(p: &Pointers) -> bool {
    let (mut c, mut d): (Context, Dispatcher) = (*p.ctx, zeroed());
    d.ctx = &mut c;
    (*p.rec).flags &= 1;
    while inside(&c) {
        let yes = back(1, &mut c, &mut d);
        d.scope = 0;
        if yes && transmute::<usize, Handler>(d.handler)(p.rec, d.frame, p.ctx, &mut d) == 0 {
            return true;
        }
    }
    false
}
unsafe fn die(r: &Record) -> ! {
    io::flush_all();
    HaikuDie(r.code, r.at, r.info[0], r.info[1])
}

// Lo stack come lo lascia il sistema dopo un errore della CPU (`Session::fault`), e come lo prepara `resume`:
// 32 byte liberi, i registri, l'eccezione, poi rip, cs, rflags, rsp, ss. Così si torna indietro anche da qui.
#[repr(C, align(16))]
struct Block {
    home: [usize; 4],
    ctx: Context,
    rec: Record,
    machine: [usize; 5],
}
const _: () = assert!(offset_of!(Block, rec) == 0x4F0 && offset_of!(Block, machine) == 0x588);
global_asm!(
    ".def haiku_fault; .scl 2; .type 32; .endef",
    ".globl haiku_fault", ".globl haiku_callback",
    ".seh_proc haiku_fault",
    "haiku_fault:",
    ".seh_pushframe",
    ".seh_stackalloc 0x588",
    ".seh_savereg rbx, 0xB0", ".seh_savereg rbp, 0xC0", ".seh_savereg rsi, 0xC8", ".seh_savereg rdi, 0xD0",
    ".seh_savereg r12, 0xF8", ".seh_savereg r13, 0x100", ".seh_savereg r14, 0x108", ".seh_savereg r15, 0x110",
    ".seh_savexmm xmm6, 0x220", ".seh_savexmm xmm7, 0x230", ".seh_savexmm xmm8, 0x240", ".seh_savexmm xmm9, 0x250", ".seh_savexmm xmm10, 0x260",
    ".seh_savexmm xmm11, 0x270", ".seh_savexmm xmm12, 0x280", ".seh_savexmm xmm13, 0x290", ".seh_savexmm xmm14, 0x2A0", ".seh_savexmm xmm15, 0x2B0",
    ".seh_endprologue",
    "lea rcx, [rsp+0x4F0]", "lea rdx, [rsp+0x20]", "call {dispatch}",
    "2:", "lea rcx, [rsp+0x20]", "xor edx, edx", "call {restore}", "int3",
    "haiku_callback:",
    "lea rcx, [rsp+0x4F0]", "call [rcx+0x20]", "mov [rsp+0x118], rax", "jmp 2b",
    ".seh_endproc",
    dispatch = sym dispatch, restore = sym RtlRestoreContext);
extern "C" {
    pub fn haiku_fault();
    fn haiku_callback();
}

#[export_name = "k_RtlCaptureContext"]
#[unsafe(naked)]
pub unsafe extern "C" fn RtlCaptureContext(c: *mut Context) {
    naked_asm!(
        "mov [rcx+0x78], rax", "mov [rcx+0x80], rcx", "mov [rcx+0x88], rdx", "mov [rcx+0x90], rbx", "mov [rcx+0xA0], rbp", "mov [rcx+0xA8], rsi",
        "mov [rcx+0xB0], rdi", "mov [rcx+0xB8], r8", "mov [rcx+0xC0], r9", "mov [rcx+0xC8], r10", "mov [rcx+0xD0], r11", "mov [rcx+0xD8], r12",
        "mov [rcx+0xE0], r13", "mov [rcx+0xE8], r14", "mov [rcx+0xF0], r15", "lea rax, [rsp+8]", "mov [rcx+0x98], rax", "mov rax, [rsp]", "mov [rcx+0xF8], rax",
        "pushfq", "pop rax", "mov [rcx+0x44], eax", "mov dword ptr [rcx+0x30], 0x10000F", "mov [rcx+0x38], cs", "mov [rcx+0x42], ss",
        "stmxcsr [rcx+0x34]", "stmxcsr [rcx+0x118]", "fnstcw [rcx+0x100]",
        "movups [rcx+0x1A0], xmm0", "movups [rcx+0x1B0], xmm1", "movups [rcx+0x1C0], xmm2", "movups [rcx+0x1D0], xmm3", "movups [rcx+0x1E0], xmm4",
        "movups [rcx+0x1F0], xmm5", "movups [rcx+0x200], xmm6", "movups [rcx+0x210], xmm7", "movups [rcx+0x220], xmm8", "movups [rcx+0x230], xmm9",
        "movups [rcx+0x240], xmm10", "movups [rcx+0x250], xmm11", "movups [rcx+0x260], xmm12", "movups [rcx+0x270], xmm13", "movups [rcx+0x280], xmm14",
        "movups [rcx+0x290], xmm15", "mov rax, [rcx+0x78]", "ret")
}
/// Riprende da `c`: indirizzo e flag passano per i 16 byte sotto il suo stack, che nessuno usa.
#[unsafe(naked)]
unsafe extern "C" fn jump(c: *const Context) -> ! {
    naked_asm!(
        "mov rax, [rcx+0x98]", "mov rdx, [rcx+0xF8]", "mov [rax-8], rdx", "mov edx, [rcx+0x44]", "mov [rax-16], rdx",
        "movups xmm0, [rcx+0x1A0]", "movups xmm1, [rcx+0x1B0]", "movups xmm2, [rcx+0x1C0]", "movups xmm3, [rcx+0x1D0]", "movups xmm4, [rcx+0x1E0]",
        "movups xmm5, [rcx+0x1F0]", "movups xmm6, [rcx+0x200]", "movups xmm7, [rcx+0x210]", "movups xmm8, [rcx+0x220]", "movups xmm9, [rcx+0x230]",
        "movups xmm10, [rcx+0x240]", "movups xmm11, [rcx+0x250]", "movups xmm12, [rcx+0x260]", "movups xmm13, [rcx+0x270]", "movups xmm14, [rcx+0x280]",
        "movups xmm15, [rcx+0x290]", "ldmxcsr [rcx+0x34]",
        "mov rax, [rcx+0x78]", "mov rdx, [rcx+0x88]", "mov rbx, [rcx+0x90]", "mov rbp, [rcx+0xA0]", "mov rsi, [rcx+0xA8]", "mov rdi, [rcx+0xB0]",
        "mov r8, [rcx+0xB8]", "mov r9, [rcx+0xC0]", "mov r10, [rcx+0xC8]", "mov r11, [rcx+0xD0]", "mov r12, [rcx+0xD8]", "mov r13, [rcx+0xE0]",
        "mov r14, [rcx+0xE8]", "mov r15, [rcx+0xF0]", "mov rsp, [rcx+0x98]", "lea rsp, [rsp-16]", "mov rcx, [rcx+0x80]", "popfq", "ret")
}

k! {
    fn RtlRestoreContext(c: *mut Context, r: *mut Record) -> ! {
        if r.is_null() || (*r).code != CALLBACK { jump(c); }
        // Da adesso lo stack di prima non serve più: per chi guarda indietro, dopo questo blocco viene `c`.
        let mut b = Block { home: [0; 4], ctx: *c, rec: *r, machine: [(*c).rip, 0, 0, (*c).r[RSP], 0] };
        asm!("mov rsp, {}", "jmp {}", in(reg) &mut b, sym haiku_callback, options(noreturn));
    }
    fn RaiseException(code: u32, flags: u32, n: u32, args: *const usize) {
        let mut r: Record = zeroed();
        (r.code, r.flags) = (code, flags & 1);
        if !args.is_null() {
            r.n = n.min(15);
            core::ptr::copy_nonoverlapping(args, r.info.as_mut_ptr(), r.n as usize);
        }
        throw(&mut r)
    }
    fn RtlRaiseException(r: *mut Record) {
        let mut r = *r;
        throw(&mut r)
    }
    fn RtlUnwind(frame: usize, ip: usize, r: *mut Record, value: usize) { let mut c = zeroed(); RtlUnwindEx(frame, ip, r, value, &mut c, 0) }
    /// Chiude tutto quello che c'è fino al riquadro `frame` e riprende da `ip`, con `value` in rax.
    fn RtlUnwindEx(frame: usize, ip: usize, r: *mut Record, value: usize, c: *mut Context, _h: usize) {
        let mut own: Record = zeroed();
        let r = if r.is_null() { own.code = 0xC000_0027; &raw mut own } else { r };
        RtlCaptureContext(c);
        let mut d: Dispatcher = zeroed();
        (d.target, d.ctx) = (ip, c);
        (*r).flags = (*r).flags & 1 | UNWINDING | if frame == 0 { EXIT } else { 0 };
        loop {
            let mut up = *c;
            if !inside(&up) { break; }
            let yes = back(2, &mut up, &mut d);
            let last = d.frame == frame;
            if frame != 0 && d.frame > frame { break; }
            if last { (*r).flags |= TARGET; }
            if yes {
                (*c).r[RAX] = value;
                d.scope = 0;
                transmute::<usize, Handler>(d.handler)(r, d.frame, c, &mut d);
            }
            if last {
                (*c).r[RAX] = value;
                if (*r).code != CALLBACK { (*c).rip = ip; }
                RtlRestoreContext(c, r);
            }
            *c = up;
        }
        if frame == 0 { jump(c); }
        die(&*r)
    }
    fn RtlLookupFunctionEntry(pc: usize, base: *mut usize, _h: usize) -> *const [u32; 3] { let (b, f) = lookup(pc); *base = b; f }
    fn RtlVirtualUnwind(kind: u32, base: usize, pc: usize, f: *const [u32; 3], c: *mut Context, data: *mut *const u32, frame: *mut usize, _p: usize) -> usize {
        let r = step(kind as u8, base, pc, f, &mut *c);
        (*data, *frame) = (r.1, r.2);
        r.0
    }
    fn RtlPcToFileHeader(pc: usize, base: *mut usize) -> usize { *base = (*&raw const MODULES).iter().find(|m| (m.0..m.1).contains(&pc)).map_or(0, |m| m.0); *base }
    fn RtlAddFunctionTable(t: usize, n: u32, base: usize) -> i32 {
        let end = if n == 0 { 0 } else { at::<[u32; 3]>(t + 12 * (n as usize - 1))[1] };
        (*&raw mut MODULES).push((base, base + end as usize, t, n as usize));
        1
    }
    fn RtlDeleteFunctionTable(t: usize) -> i32 { (*&raw mut MODULES).retain(|m| m.2 != t); 1 }
    // Quelle che crescono, di chi scrive codice mentre gira (V8): la maniglia è la tabella stessa.
    fn RtlAddGrowableFunctionTable(h: *mut usize, t: usize, n: u32, _max: u32, base: usize, end: usize) -> u32 { (*&raw mut MODULES).push((base, end, t, n as usize)); *h = t; 0 }
    fn RtlGrowFunctionTable(h: usize, n: u32) { (*&raw mut MODULES).iter_mut().filter(|m| m.2 == h).for_each(|m| m.3 = n as usize); }
    fn RtlDeleteGrowableFunctionTable(h: usize) { RtlDeleteFunctionTable(h); }
    fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut usize, hash: *mut u32) -> u16 {
        let (mut c, mut d): (Context, Dispatcher) = (zeroed(), zeroed());
        RtlCaptureContext(&mut c);
        let (mut i, mut got) = (0, 0);
        while got < n && inside(&c) {
            back(0, &mut c, &mut d);
            if i >= skip { *out.add(got as usize) = c.rip; got += 1; }
            i += 1;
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
c! {
    /// I blocchi `__try` del C: chi prende (`__except`) e cosa si fa comunque (`__finally`).
    fn __C_specific_handler(r: *mut Record, frame: usize, c: *mut Context, d: *mut Dispatcher) -> i32 {
        let d = &mut *d;
        let (pc, t) = ((d.pc - d.base) as u32, d.data as usize);
        let closing = (*r).flags & CLOSING != 0;
        while d.scope < at::<u32>(t) {
            let [begin, end, handler, to]: [u32; 4] = at(t + 4 + 16 * d.scope as usize);
            d.scope += 1;
            if !(begin..end).contains(&pc) { continue; }
            let to_pc = d.target.wrapping_sub(d.base) as u32;
            if closing {
                // Il salto arriva qui dentro, o nel blocco che ha preso: il resto rimane aperto.
                if (*r).flags & TARGET != 0 && ((begin..end).contains(&to_pc) || to != 0 && to == to_pc) { return 1; }
                if to == 0 { transmute::<usize, unsafe extern "C" fn(u8, usize)>(d.base + handler as usize)(1, frame); }
            } else if to != 0 {
                let p = Pointers { rec: r, ctx: c };
                match if handler == 1 { 1 } else { transmute::<usize, unsafe extern "C" fn(*const Pointers, usize) -> i32>(d.base + handler as usize)(&p, frame) } {
                    0 => {}
                    n if n < 0 => return 0,
                    _ => RtlUnwindEx(frame, d.base + to as usize, r, (*r).code as usize, &mut zeroed(), 0),
                }
            }
        }
        1
    }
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
