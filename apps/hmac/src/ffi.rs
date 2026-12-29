//! `libffi`: chiamare una funzione conoscendone i tipi solo a programma avviato (Python, Ruby…), e il contrario. Scritta da noi dalla
//! documentazione pubblica e dalle regole di chiamata di x86-64 («System V ABI»). Le funzioni fatte al volo non sono codice nuovo, che
//! qui è vietato: sono mille ganci già pronti, ognuno col suo numero.
use crate::*;
use alloc::vec::Vec;

pub const FLOAT: u16 = 2;
pub const LONG: u16 = 4;
pub const STRUCT: u16 = 13;
const COMPLEX: u16 = 15;
#[repr(C)]
pub struct Kind { pub size: usize, pub align: u16, pub kind: u16, parts: *const *mut Kind }
// SAFETY: quelli nostri non si scrivono.
unsafe impl Sync for Kind {}
#[repr(C)]
pub struct Call { abi: u32, n: u32, args: *const *mut Kind, ret: *mut Kind, bytes: u32, flags: u32 }
impl Call { pub fn new(ret: *mut Kind, args: &[*mut Kind]) -> Call { Call { abi: 2, n: args.len() as u32, args: args.as_ptr(), ret, bytes: 0, flags: 0 } } }
macro_rules! kinds { ($($n:ident $size:literal $align:literal $kind:literal;)*) => { $( static $n: Kind = Kind { size: $size, align: $align, kind: $kind, parts: core::ptr::null() }; export!(stringify!($n) => &raw const $n); )* } }
kinds! {
    ffi_type_void 1 1 0; ffi_type_float 4 4 2; ffi_type_double 8 8 3; ffi_type_longdouble 16 16 4; ffi_type_uint8 1 1 5; ffi_type_sint8 1 1 6; ffi_type_uint16 2 2 7; ffi_type_sint16 2 2 8;
    ffi_type_uint32 4 4 9; ffi_type_sint32 4 4 10; ffi_type_uint64 8 8 11; ffi_type_sint64 8 8 12; ffi_type_pointer 8 8 14;
    ffi_type_complex_float 8 4 15; ffi_type_complex_double 16 8 15; ffi_type_complex_longdouble 32 16 15;
}

/// I pezzi di una struttura. Se la misura manca la si calcola.
pub unsafe fn parts<'a>(k: *mut Kind) -> &'a [*mut Kind] {
    let mut n = 0;
    while !(*(*k).parts.add(n)).is_null() { n += 1; }
    core::slice::from_raw_parts((*k).parts, n)
}
unsafe fn measure(k: *mut Kind) -> bool {
    if (*k).kind > COMPLEX { return false; }
    if (*k).kind != STRUCT || (*k).size != 0 { return true; }
    if (*k).parts.is_null() { return false; }
    let (mut at, mut most) = (0usize, 1u16);
    for &p in parts(k) {
        if !measure(p) { return false; }
        at = at.next_multiple_of((*p).align.max(1) as usize) + (*p).size;
        most = most.max((*p).align);
    }
    ((*k).size, (*k).align) = (at.next_multiple_of(most as usize), most);
    at > 0
}
/// Dove va: per ogni otto byte, `true` se in un registro dei decimali. `None`: in memoria.
pub unsafe fn places(k: *mut Kind) -> Option<Vec<bool>> {
    unsafe fn look(k: *mut Kind, at: usize, o: &mut [bool; 2]) -> bool {
        if (*k).kind == LONG || at % (*k).align.max(1) as usize != 0 { return false; }
        if (*k).kind == STRUCT {
            let mut q = at;
            return parts(k).iter().all(|&p| { q = q.next_multiple_of((*p).align.max(1) as usize); let ok = look(p, q, o); q += (*p).size; ok });
        }
        if !matches!((*k).kind, FLOAT | 3 | COMPLEX) { o[at / 8] = false; }
        true
    }
    let mut o = [true; 2];
    ((*k).size <= 16 && look(k, 0, &mut o)).then(|| o[..(*k).size.div_ceil(8)].to_vec())
}
/// Un numero intero corto si allarga a otto byte, col suo segno.
pub unsafe fn wide(k: u16, p: *const u8) -> u64 {
    match k { 5 => *p as u64, 6 => *p as i8 as u64, 7 => (p as *const u16).read_unaligned() as u64, 8 => (p as *const i16).read_unaligned() as u64, FLOAT | 9 => (p as *const u32).read_unaligned() as u64, 1 | 10 => (p as *const i32).read_unaligned() as u64, _ => (p as *const u64).read_unaligned() }
}
/// Il risultato come torna nei registri: due interi, due decimali.
#[repr(C)]
#[derive(Default)]
struct Back { int: [u64; 2], real: [u64; 2], long: [u64; 2] }
/// Nei registri i pezzi di una struttura stanno ognuno nella sua fila.
unsafe fn spread(v: &[bool], mut each: impl FnMut(usize, usize, bool)) { let mut n = [0, 0]; for (i, &real) in v.iter().enumerate() { each(i, n[real as usize], real); n[real as usize] += 1; } }

/// `f` coi registri `gp`, `fp` e `n` parole sullo stack.
#[unsafe(naked)]
unsafe extern "C" fn go(f: usize, regs: *const [u64; 14], stack: *const u64, n: usize, back: *mut Back, kind: usize) {
    core::arch::naked_asm!(
        "push rbp", "mov rbp, rsp", "push rbx", "push r12", "push r13", "push r14", "mov rbx, rdi", "mov r12, rsi", "mov r13, r8", "mov r14, r9",
        "lea rax, [rcx*8+15]", "and rax, -16", "sub rsp, rax", "mov rdi, rsp", "mov rsi, rdx", "rep movsq",
        "movsd xmm0, [r12+48]", "movsd xmm1, [r12+56]", "movsd xmm2, [r12+64]", "movsd xmm3, [r12+72]", "movsd xmm4, [r12+80]", "movsd xmm5, [r12+88]", "movsd xmm6, [r12+96]", "movsd xmm7, [r12+104]",
        "mov rdi, [r12]", "mov rsi, [r12+8]", "mov rdx, [r12+16]", "mov rcx, [r12+24]", "mov r8, [r12+32]", "mov r9, [r12+40]", "mov eax, 8", "call rbx",
        "mov [r13], rax", "mov [r13+8], rdx", "movsd [r13+16], xmm0", "movsd [r13+24], xmm1", "cmp r14, 4", "jne 2f", "fstp tbyte ptr [r13+32]",
        "2: lea rsp, [rbp-32]", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp", "ret")
}

/// Gli argomenti di una chiamata arrivata, presi dai registri (sei interi e otto decimali) e dallo stack.
pub unsafe fn gather(ret: *mut Kind, args: &[*mut Kind], regs: &[u64; 14], mut stack: *const u64) -> Vec<Vec<u64>> {
    let (mut g, mut x) = (((*ret).kind != 0 && (*ret).kind != LONG && places(ret).is_none()) as usize, 0);
    args.iter().map(|&k| {
        let reals = |p: &[bool]| p.iter().filter(|r| **r).count();
        match places(k).filter(|p| x + reals(p) <= 8 && g + p.len() - reals(p) <= 6) {
            Some(p) => { let mut v = alloc::vec![0; 2]; spread(&p, |i, n, real| v[i] = if real { regs[6 + x + n] } else { regs[g + n] }); x += reals(&p); g += p.len() - reals(&p); v }
            None => { if (*k).align > 8 { stack = (stack as usize).next_multiple_of(16) as _; } let n = (*k).size.div_ceil(8); let v = core::slice::from_raw_parts(stack, n).to_vec(); stack = stack.add(n); v }
        }
    }).collect()
}
/// Una risposta di quel tipo, divisa come torna nei registri: due interi, due decimali.
pub unsafe fn scatter(ret: *mut Kind, from: &[u64]) -> ([u64; 2], [u64; 2]) {
    let (mut int, mut real) = ([0; 2], [0; 2]);
    if (*ret).kind != 0 { if let Some(p) = places(ret) { spread(&p, |i, n, r| if r { real[n] = from[i] } else { int[n] = from[i] }); } }
    (int, real)
}
/// Il tipo scritto con le lettere di Objective-C.
pub unsafe fn of(t: &[u8]) -> *mut Kind {
    let t = &t[t.iter().take_while(|c| b"rnNoORVA".contains(c)).count()..];
    let k = match t.first() {
        Some(b'v') | None => &ffi_type_void, Some(b'c') => &ffi_type_sint8, Some(b'C' | b'B') => &ffi_type_uint8, Some(b's') => &ffi_type_sint16, Some(b'S') => &ffi_type_uint16, Some(b'i' | b'l') => &ffi_type_sint32, Some(b'I' | b'L') => &ffi_type_uint32,
        Some(b'f') => &ffi_type_float, Some(b'd') => &ffi_type_double, Some(b'D') => &ffi_type_longdouble,
        Some(b'{' | b'[') => {
            static mut SEEN: alloc::collections::BTreeMap<Vec<u8>, usize> = alloc::collections::BTreeMap::new();
            LOCK.take();
            let old = (*&raw const SEEN).get(t).copied();
            LOCK.leave();
            if let Some(k) = old { return k as *mut Kind; }
            let mut v = Vec::new();
            if t[0] == b'[' { let d = t[1..].iter().take_while(|c| c.is_ascii_digit()).count(); let n = t[1..1 + d].iter().fold(0, |n, c| n * 10 + (c - b'0') as usize); v.extend(core::iter::repeat_n(of(&t[1 + d..t.len() - 1]), n)); }
            else { let mut i = t.iter().position(|&c| c == b'=').map_or(t.len(), |i| i + 1); while i < t.len() && t[i] != b'}' { let n = runtime::span(&t[i..]).max(1); v.push(of(&t[i..i + n])); i += n; } }
            v.push(core::ptr::null_mut());
            let k = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Kind { size: 0, align: 0, kind: STRUCT, parts: v.leak().as_ptr() }));
            measure(k);
            LOCK.take();
            (*&raw mut SEEN).insert(t.to_vec(), k as usize);
            LOCK.leave();
            return k;
        }
        _ => &ffi_type_pointer,
    };
    k as *const Kind as *mut Kind
}
/// Chiama `f`; `k`: il tipo della risposta e poi quelli degli argomenti.
pub unsafe fn plain(k: &[*mut Kind], f: usize, to: *mut u8, args: &[*const u8]) { let c = Call::new(k[0], &k[1..]); ffi_call(&c, f, to, args.as_ptr()) }

const HOOKS: usize = 1024;
/// Di ogni gancio: preso, che tipi ha, chi chiama, con che cosa.
static mut USED: [(bool, *mut Call, usize, usize); HOOKS] = [(false, core::ptr::null_mut(), 0, 0); HOOKS];
static LOCK: thread::Lock = thread::Lock::new();
#[unsafe(naked)]
unsafe extern "C" fn hooks() {
    core::arch::naked_asm!(
        ".set gancio, 0", ".rept 1024", ".byte 0x68", ".long gancio", ".byte 0xE9", ".long 9f - . - 4", ".set gancio, gancio + 1", ".endr",
        "9: push rbp", "mov rbp, rsp", "sub rsp, 168", "mov [rsp], rdi", "mov [rsp+8], rsi", "mov [rsp+16], rdx", "mov [rsp+24], rcx", "mov [rsp+32], r8", "mov [rsp+40], r9",
        "movsd [rsp+48], xmm0", "movsd [rsp+56], xmm1", "movsd [rsp+64], xmm2", "movsd [rsp+72], xmm3", "movsd [rsp+80], xmm4", "movsd [rsp+88], xmm5", "movsd [rsp+96], xmm6", "movsd [rsp+104], xmm7",
        "mov rdi, [rbp+8]", "mov rsi, rsp", "lea rdx, [rbp+24]", "lea rcx, [rsp+112]", "call {}", "cmp eax, 4", "jne 2f", "fld tbyte ptr [rsp+144]",
        "2: mov rax, [rsp+112]", "mov rdx, [rsp+120]", "movsd xmm0, [rsp+128]", "movsd xmm1, [rsp+136]", "leave", "add rsp, 8", "ret", sym hooked)
}
/// `pc` è un gancio: i tipi della risposta e degli argomenti.
pub unsafe fn closure<'a>(pc: usize) -> Option<(*mut Kind, &'a [*mut Kind])> {
    let i = pc.wrapping_sub(hooks as *const () as usize) / 10;
    (i < HOOKS && !USED[i].1.is_null()).then(|| ((*USED[i].1).ret, core::slice::from_raw_parts((*USED[i].1).args, (*USED[i].1).n as usize)))
}
unsafe extern "C" fn hooked(i: usize, regs: *const [u64; 14], stack: *const u64, back: *mut Back) -> u32 {
    let (_, call, f, with) = USED[i];
    let (c, ret) = (&*call, (*call).ret);
    let kept = if (*ret).kind == 0 { Some(Vec::new()) } else { places(ret) };
    let hidden = kept.is_none() && (*ret).kind != LONG;
    let whole = gather(ret, core::slice::from_raw_parts(c.args, c.n as usize), &*regs, stack);
    let args: Vec<*const u8> = whole.iter().map(|v| v.as_ptr().cast()).collect();
    *back = Back::default();
    let mut room = [0u64; 2];
    let to = if hidden { (*regs)[0] as *mut u8 } else { room.as_mut_ptr().cast() };
    core::mem::transmute::<usize, extern "C" fn(*mut Call, *mut u8, *const *const u8, usize)>(f)(call, to, args.as_ptr(), with);
    if hidden { (*back).int[0] = to as u64; }
    if let Some(p) = kept { spread(&p, |i, n, real| if real { (*back).real[n] = room[i] } else { (*back).int[n] = room[i] }); }
    (*back).long = room;
    (*ret).kind as u32
}

c! {
    fn ffi_prep_cif(c: *mut Call, abi: u32, n: u32, ret: *mut Kind, args: *const *mut Kind) -> i32 {
        if abi != if arm::on() { 1 } else { 2 } { return 2; }
        if !measure(ret) || (0..n as usize).any(|i| !measure(*args.add(i))) { return 1; }
        *c = Call { abi, n, args, ret, bytes: 0, flags: u32::MAX };
        0
    }
    fn ffi_prep_cif_var(c: *mut Call, abi: u32, fixed: u32, n: u32, ret: *mut Kind, args: *const *mut Kind) -> i32 { let r = ffi_prep_cif(c, abi, n, ret, args); (*c).flags = fixed; r }
    fn ffi_get_struct_offsets(_abi: u32, k: *mut Kind, o: *mut usize) -> i32 {
        if (*k).kind != STRUCT || !measure(k) { return 1; }
        let mut at = 0;
        for (i, &p) in parts(k).iter().enumerate() { at = usize::next_multiple_of(at, (*p).align.max(1) as usize); *o.add(i) = at; at += (*p).size; }
        0
    }
    fn ffi_call(c: *const Call, f: usize, to: *mut u8, args: *const *const u8) {
        if arm::on() && a64::jit::holds(f as u64) {
            let (ret, n, mut out) = ((*c).ret, (*c).n as usize, alloc::vec![0u64; (*(*c).ret).size.div_ceil(8)]);
            arm::direct(f, ret, core::slice::from_raw_parts((*c).args, n), (*c).flags as usize, core::slice::from_raw_parts(args, n), out.as_mut_ptr().cast());
            if to.is_null() || (*ret).kind == 0 { return; }
            if matches!((*ret).kind, STRUCT | COMPLEX | FLOAT) { core::ptr::copy_nonoverlapping(out.as_ptr().cast(), to, (*ret).size); } else { (to as *mut u64).write_unaligned(wide((*ret).kind, out.as_ptr().cast())); }
            return;
        }
        let (mut regs, mut stack, mut g, mut x, ret) = ([0u64; 14], Vec::new(), 0, 0, (*c).ret);
        let kept = if (*ret).kind == 0 { Some(Vec::new()) } else { places(ret) };
        // Un risultato grande lo scrive chi è chiamato, dove gli si dice.
        let mut spare = Vec::<u64>::new();
        if kept.is_none() && (*ret).kind != LONG { let p = if to.is_null() { spare.resize((*ret).size.div_ceil(8), 0); spare.as_mut_ptr().cast() } else { to }; regs[0] = p as u64; g = 1; }
        for i in 0..(*c).n as usize {
            let (k, p) = (*(*c).args.add(i), *args.add(i));
            let mut v = alloc::vec![0u64; (*k).size.div_ceil(8)];
            if matches!((*k).kind, STRUCT | COMPLEX | LONG) { core::ptr::copy_nonoverlapping(p, v.as_mut_ptr().cast(), (*k).size); } else { v[0] = wide((*k).kind, p); }
            let pieces = places(k).filter(|p| { let reals = p.iter().filter(|r| **r).count(); x + reals <= 8 && g + p.len() - reals <= 6 });
            match pieces {
                Some(p) => for (i, &real) in p.iter().enumerate() { if real { regs[6 + x] = v[i]; x += 1; } else { regs[g] = v[i]; g += 1; } },
                None => { if (*k).align > 8 && stack.len() % 2 == 1 { stack.push(0); } stack.extend(v); }
            }
        }
        if stack.len() % 2 == 1 { stack.push(0); }
        let mut b = Back::default();
        go(f, &regs, stack.as_ptr(), stack.len(), &mut b, (*ret).kind as usize);
        if to.is_null() { return; }
        match (kept, (*ret).kind) {
            (_, 0) => {}
            (_, LONG) => core::ptr::copy_nonoverlapping(b.long.as_ptr().cast(), to, 16),
            (Some(p), k) => {
                let mut v = [0u64; 2];
                spread(&p, |i, n, real| v[i] = if real { b.real[n] } else { b.int[n] });
                if matches!(k, STRUCT | COMPLEX | FLOAT) { core::ptr::copy_nonoverlapping(v.as_ptr().cast(), to, (*ret).size); } else { (to as *mut u64).write_unaligned(wide(k, v.as_ptr().cast())); }
            }
            _ => {}
        }
    }
    fn ffi_closure_alloc(n: usize, code: *mut usize) -> *mut u8 {
        LOCK.take();
        let i = (*&raw const USED).iter().position(|u| !u.0);
        if let Some(i) = i { USED[i].0 = true; }
        LOCK.leave();
        let Some(i) = i else { return core::ptr::null_mut() };
        *code = hooks as *const () as usize + i * 10;
        // Davanti, il numero del gancio: serve a renderlo.
        let p = malloc::malloc(n + 16) as *mut usize;
        *p = i;
        p.add(2).cast()
    }
    fn ffi_closure_free(p: *mut u8) { if p.is_null() { return; } let p = p.sub(16) as *mut usize; LOCK.take(); USED[*p % HOOKS] = (false, core::ptr::null_mut(), 0, 0); LOCK.leave(); malloc::free(p.cast()) }
    fn ffi_prep_closure_loc(_p: *mut u8, c: *mut Call, f: usize, with: usize, code: usize) -> i32 {
        let i = code.wrapping_sub(hooks as *const () as usize) / 10;
        if i >= HOOKS { return 2; }
        USED[i] = (true, c, f, with);
        0
    }
}
