//! Quello che nei programmi a 32 bit si fa in un altro modo: gli argomenti sono tutti sullo stack, i numeri con la virgola escono in `st(0)`.
use crate::*;
use core::arch::naked_asm;

#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn haiku_start(peb: usize, list: *const usize) -> ! {
    naked_asm!("push [esp+8]", "push [esp+8]", "call {}", "add esp, 8", "jmp eax", sym start::begin)
}

#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    naked_asm!("push edi", "push esi", "mov edi, [esp+12]", "mov esi, [esp+16]", "mov ecx, [esp+20]", "mov eax, edi", "rep movsb", "pop esi", "pop edi", "ret")
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memset(d: *mut u8, v: i32, n: usize) -> *mut u8 {
    naked_asm!("push edi", "mov edi, [esp+8]", "mov eax, [esp+12]", "mov ecx, [esp+16]", "mov edx, edi", "rep stosb", "mov eax, edx", "pop edi", "ret")
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    // Se la destinazione comincia dentro la sorgente si copia dal fondo.
    naked_asm!(
        "mov eax, [esp+4]", "sub eax, [esp+8]", "cmp eax, [esp+12]", "jae {}", "push edi", "push esi", "mov edi, [esp+12]", "mov esi, [esp+16]", "mov ecx, [esp+20]", "mov eax, edi",
        "lea edi, [edi+ecx-1]", "lea esi, [esi+ecx-1]", "std", "rep movsb", "cld", "pop esi", "pop edi", "ret", sym memcpy)
}

/// `setjmp`: `ebp ebx edi esi esp eip`, la lista delle eccezioni, il livello del `__try`, un segno, chi chiude i blocchi.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _setjmp3(b: *mut [usize; 16], n: usize) -> i32 {
    naked_asm!(
        "mov edx, [esp+4]", "mov [edx], ebp", "mov [edx+4], ebx", "mov [edx+8], edi", "mov [edx+12], esi", "mov [edx+16], esp", "mov eax, [esp]", "mov [edx+20], eax",
        "lea eax, [esp+8]", "push eax", "push edx", "call {}", "add esp, 8", "xor eax, eax", "ret", sym marked)
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _setjmp(b: *mut [usize; 16]) -> i32 {
    naked_asm!(
        "mov edx, [esp+4]", "mov [edx], ebp", "mov [edx+4], ebx", "mov [edx+8], edi", "mov [edx+12], esi", "mov [edx+16], esp", "mov eax, [esp]", "mov [edx+20], eax",
        "mov eax, fs:[0]", "mov [edx+24], eax", "mov dword ptr [edx+36], 0", "xor eax, eax", "ret")
}
unsafe extern "C" fn marked(b: *mut [usize; 16], a: *const usize) {
    let (b, n) = (&mut *b, *a);
    (b[6], b[8], b[9]) = (teb(CHAIN), 0x5643_3230, if n > 0 { *a.add(1) } else { 0 });
    if n > 1 { b[7] = *a.add(2); }
    for i in 2..n.min(8) { b[8 + i] = *a.add(1 + i); }
}
#[no_mangle]
pub unsafe extern "C" fn longjmp(b: *const [usize; 16], v: i32) -> ! {
    let to = &*b;
    if to[6] != teb(CHAIN) { seh::RtlUnwind(to[6], 0, core::ptr::null_mut(), 0); }
    if to[9] != 0 { core::mem::transmute::<usize, unsafe extern "system" fn(*const [usize; 16])>(to[9])(b); }
    core::arch::asm!("mov ebp, [edx]", "mov ebx, [edx+4]", "mov edi, [edx+8]", "mov esi, [edx+12]", "mov esp, [edx+16]", "add esp, 4", "jmp [edx+20]", in("edx") b, in("eax") if v == 0 { 1 } else { v }, options(noreturn))
}

/// Matematica con gli argomenti nei registri della virgola mobile, come la chiama Visual C++ quando ottimizza.
macro_rules! inline {
    ($($n:ident $f:ident;)* / $($n2:ident $f2:ident;)*) => {
        $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() { naked_asm!("sub esp, 8", "fstp qword ptr [esp]", "call {}", "add esp, 8", "ret", sym math::$f) })*
        $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n2() { naked_asm!("sub esp, 16", "fstp qword ptr [esp+8]", "fstp qword ptr [esp]", "call {}", "add esp, 16", "ret", sym math::$f2) })*
    };
}
inline! {
    _CIacos acos; _CIasin asin; _CIatan atan; _CIcos cos; _CIcosh cosh; _CIexp exp; _CIlog log; _CIlog10 log10; _CIsin sin; _CIsinh sinh; _CIsqrt sqrt; _CItan tan; _CItanh tanh;
    / _CIatan2 atan2; _CIfmod fmod; _CIpow pow;
}
/// Lo stesso coi numeri in `xmm0` e `xmm1`: così le chiama Visual C++ dal 2005, coi nomi vecchi e con quelli nuovi.
macro_rules! sse {
    ($($f:ident $old:ident $new:ident;)* / $($f2:ident $old2:ident $new2:ident;)* / $($f3:ident $one:ident;)*) => {
        $(sse!(@ $old, $f, "sub esp, 8", ""); sse!(@ $new, $f, "sub esp, 8", "");)*
        $(sse!(@ $old2, $f2, "sub esp, 16", "movsd [esp+8], xmm1"); sse!(@ $new2, $f2, "sub esp, 16", "movsd [esp+8], xmm1");)*
        $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $one() { naked_asm!("push eax", "movss [esp], xmm0", "call {}", "fstp dword ptr [esp]", "movss xmm0, [esp]", "pop eax", "ret", sym math::$f3) })*
    };
    (@ $n:ident, $f:ident, $room:literal, $b:literal) => {
        #[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() { naked_asm!("push ebp", "mov ebp, esp", $room, "movsd [esp], xmm0", $b, "call {}", "fstp qword ptr [esp]", "movsd xmm0, [esp]", "leave", "ret", sym math::$f) }
    };
}
sse! {
    acos __libm_sse2_acos _libm_sse2_acos_precise; asin __libm_sse2_asin _libm_sse2_asin_precise; atan __libm_sse2_atan _libm_sse2_atan_precise; cos __libm_sse2_cos _libm_sse2_cos_precise; exp __libm_sse2_exp _libm_sse2_exp_precise;
    log __libm_sse2_log _libm_sse2_log_precise; log10 __libm_sse2_log10 _libm_sse2_log10_precise; sin __libm_sse2_sin _libm_sse2_sin_precise; tan __libm_sse2_tan _libm_sse2_tan_precise; sqrt __libm_sse2_sqrt _libm_sse2_sqrt_precise;
    / pow __libm_sse2_pow _libm_sse2_pow_precise; atan2 __libm_sse2_atan2 _libm_sse2_atan2_precise;
    / acosf __libm_sse2_acosf; asinf __libm_sse2_asinf; atanf __libm_sse2_atanf; cosf __libm_sse2_cosf; expf __libm_sse2_expf; logf __libm_sse2_logf; log10f __libm_sse2_log10f; sinf __libm_sse2_sinf; tanf __libm_sse2_tanf;
}
/// Da `st(0)` a un intero, tagliando.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _ftol() -> i64 {
    naked_asm!("sub esp, 12", "fnstcw [esp]", "mov ax, [esp]", "or ah, 12", "mov [esp+2], ax", "fldcw [esp+2]", "fistp qword ptr [esp+4]", "fldcw [esp]", "mov eax, [esp+4]", "mov edx, [esp+8]", "add esp, 12", "ret")
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _ftol2() -> i64 { naked_asm!("jmp {}", sym _ftol) }
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _ftol2_sse() -> i64 { naked_asm!("jmp {}", sym _ftol) }
/// Il difetto della divisione dei primi Pentium: qui no.
#[no_mangle]
pub static _adjust_fdiv: i32 = 0;

/// L'inizio di una funzione che ha qualcosa da distruggere (in `eax` il suo gestore): `ebp` e la voce nella lista delle eccezioni.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _EH_prolog() {
    naked_asm!("push -1", "push eax", "mov eax, fs:[0]", "push eax", "mov eax, [esp+12]", "mov fs:[0], esp", "mov [esp+12], ebp", "lea ebp, [esp+12]", "push eax", "ret")
}
/// Tocca `eax` byte di stack, una pagina alla volta, e li prende.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _chkstk() {
    naked_asm!("push ecx", "lea ecx, [esp+8]", "2:", "cmp eax, 4096", "jb 3f", "sub ecx, 4096", "test [ecx], ecx", "sub eax, 4096", "jmp 2b", "3:", "sub ecx, eax", "test [ecx], ecx",
        "mov eax, esp", "mov esp, ecx", "mov ecx, [eax]", "push [eax+4]", "ret")
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _alloca_probe() { naked_asm!("jmp {}", sym _chkstk) }

// A 64 bit sono istruzioni che scrive il compilatore; qui `kernel32` le ha davvero.
use core::sync::atomic::{AtomicI32, AtomicI64};
k! {
    fn InterlockedIncrement(p: *const AtomicI32) -> i32 { (*p).fetch_add(1, Ordering::SeqCst) + 1 }
    fn InterlockedDecrement(p: *const AtomicI32) -> i32 { (*p).fetch_sub(1, Ordering::SeqCst) - 1 }
    fn InterlockedExchange(p: *const AtomicI32, v: i32) -> i32 { (*p).swap(v, Ordering::SeqCst) }
    fn InterlockedExchangeAdd(p: *const AtomicI32, v: i32) -> i32 { (*p).fetch_add(v, Ordering::SeqCst) }
    fn InterlockedCompareExchange(p: *const AtomicI32, v: i32, was: i32) -> i32 { (*p).compare_exchange(was, v, Ordering::SeqCst, Ordering::SeqCst).unwrap_or_else(|x| x) }
    fn InterlockedCompareExchange64(p: *const AtomicI64, v: i64, was: i64) -> i64 { (*p).compare_exchange(was, v, Ordering::SeqCst, Ordering::SeqCst).unwrap_or_else(|x| x) }
}
c! {
    fn _longjmpex(b: *const [usize; 16], v: i32) { longjmp(b, v) }
    fn _abnormal_termination() -> i32 { 0 }
    fn _set_SSE2_enable(_on: i32) -> i32 { 1 }
    fn __control87_2(_n: u32, _m: u32, a: *mut u32, b: *mut u32) -> i32 { for p in [a, b] { if !p.is_null() { *p = math::_controlfp(0, 0); } } 1 }
    fn _statusfp2(a: *mut u32, b: *mut u32) { for p in [a, b] { if !p.is_null() { *p = 0; } } }
}
/// Dopo una chiamata, nei programmi compilati per le prove: lo stack è tornato com'era?
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _chkesp() { naked_asm!("jne 2f", "ret", "2:", "int3") }
