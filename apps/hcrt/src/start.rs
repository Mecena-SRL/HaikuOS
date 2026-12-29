//! Avvio, uscita, argomenti, thread, segnali, salti: quello che la libreria di Microsoft fa prima e dopo `main`.
use crate::*;
#[cfg(target_arch = "x86_64")]
use core::arch::naked_asm;
use core::ptr::null_mut;

type Call = Option<unsafe extern "C" fn()>;

/// Da qui parte il programma: `peb`, e l'elenco di `load_pe` (ingresso, quante librerie, base e avvio di ognuna).
#[cfg(target_arch = "x86_64")]
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn haiku_start(peb: usize, list: *const usize) -> ! {
    naked_asm!("sub rsp, 40", "call {}", "add rsp, 40", "jmp rax", sym begin)
}
pub unsafe extern "C" fn begin(peb: usize, list: *const usize) -> usize {
    SLOT = TlsAlloc();
    low::init();
    stdlib::init();
    old::init();
    for i in 0..*list.add(1) { seh::module(*list.add(2 + 2 * i)); }
    seh::module(*((peb + IMAGE) as *const usize));
    HaikuFault(seh::haiku_fault as *const () as usize);
    if attach(list.add(1), 1) != 0 {
        fmt::complain(format_args!("Una libreria del programma non è partita.\n"));
        ExitProcess(1);
    }
    callbacks(*((peb + IMAGE) as *const usize));
    *list
}
/// Avvia le librerie di `list` (quante, poi base e avvio di ognuna). `early`: col programma, non dopo. Dà la base di quella
/// che non ne vuole sapere, o zero.
unsafe fn attach(list: *const usize, early: usize) -> usize {
    type Main = unsafe extern "system" fn(usize, u32, usize) -> i32;
    for i in 0..*list {
        let (base, main) = (*list.add(1 + 2 * i), *list.add(2 + 2 * i));
        callbacks(base);
        if main != 0 && core::mem::transmute::<usize, Main>(main)(base, 1, early) == 0 { return base; }
    }
    0
}
/// Una libreria alla volta, e chi la chiede aspetta che sia partita.
static mut LOADER: Lock = Lock::new();
k! {
    fn LoadLibraryExW(name: *const u16, _file: usize, how: u32) -> usize {
        if name.is_null() { SetLastError(87); return 0; }
        let lock = &mut *&raw mut LOADER;
        lock.take();
        // Quante, e due numeri per ognuna: al massimo sono 256 (`pe.rs`).
        let mut list = alloc::vec![0usize; 513];
        let mut h = HaikuLoad(name, how as usize, list.as_mut_ptr());
        for i in 0..list[0] { seh::module(list[1 + 2 * i]); }
        // `DONT_RESOLVE_DLL_REFERENCES`: non si avvia.
        let bad = if how & 1 == 0 { attach(list.as_ptr(), 0) } else { 0 };
        if bad != 0 {
            HaikuLoad(core::ptr::null(), bad, null_mut());
            if h != bad { HaikuLoad(core::ptr::null(), h, null_mut()); }
            SetLastError(1114);
            h = 0;
        }
        lock.leave();
        h
    }
    fn LoadLibraryW(name: *const u16) -> usize { LoadLibraryExW(name, 0, 0) }
    fn LoadLibraryExA(name: *const u8, file: usize, how: u32) -> usize { if name.is_null() { return LoadLibraryExW(core::ptr::null(), file, how); } LoadLibraryExW(wide(bytes(name)).as_ptr(), file, how) }
    fn LoadLibraryA(name: *const u8) -> usize { LoadLibraryExA(name, 0, 0) }
    fn FreeLibraryAndExitThread(m: usize, c: u32) -> ! { FreeLibrary(m); ExitThread(c) }
}
/// Funzioni che un modulo vuole chiamate prima di tutto (cartella TLS).
unsafe fn callbacks(base: usize) {
    let u = |at: usize| (at as *const u32).read_unaligned() as usize;
    const N: usize = size_of::<usize>();
    let dir = u(base + u(base + 0x3C) + 24 + 80 + 4 * N + 72);
    if dir == 0 { return; }
    let mut at = *((base + dir + 3 * N) as *const *const Option<unsafe extern "system" fn(usize, u32, usize)>);
    while !at.is_null() {
        let Some(f) = *at else { break };
        f(base, 1, 0);
        at = at.add(1);
    }
}
#[no_mangle]
unsafe extern "system" fn DllMainCRTStartup(_h: usize, _why: u32, _x: usize) -> i32 {
    1
}

// Argomenti.
#[no_mangle]
pub static mut __argc: i32 = 0;
#[no_mangle]
pub static mut __argv: *mut *mut u8 = null_mut();
#[no_mangle]
pub static mut __wargv: *mut *mut u16 = null_mut();
#[no_mangle]
pub static mut _acmdln: *mut u8 = null_mut();
#[no_mangle]
pub static mut _wcmdln: *const u16 = core::ptr::null();

/// Divide la riga di comando con le regole documentate: `\"` è una virgoletta, `""` fra virgolette pure.
pub fn split(s: &[u16]) -> Vec<Vec<u16>> {
    const Q: u16 = b'"' as u16;
    let (mut o, mut i, mut quoted) = (Vec::new(), 0, false);
    let space = |c: u16| c == 32 || c == 9;
    let mut a = Vec::new();
    while i < s.len() && (quoted || !space(s[i])) {
        if s[i] == Q { quoted = !quoted } else { a.push(s[i]) }
        i += 1;
    }
    o.push(a);
    loop {
        while i < s.len() && space(s[i]) { i += 1; }
        if i >= s.len() { return o; }
        let mut a = Vec::new();
        quoted = false;
        while i < s.len() && (quoted || !space(s[i])) {
            let n = s[i..].iter().take_while(|&&c| c == b'\\' as u16).count();
            i += n;
            if s.get(i) == Some(&Q) {
                a.extend(core::iter::repeat_n(b'\\' as u16, n / 2));
                if n % 2 == 1 || (quoted && s.get(i + 1) == Some(&Q)) { a.push(Q); i += (n % 2 == 0) as usize } else { quoted = !quoted }
                i += 1;
            } else if n > 0 {
                a.extend(core::iter::repeat_n(b'\\' as u16, n));
            } else {
                a.push(s[i]);
                i += 1;
            }
        }
        o.push(a);
    }
}
unsafe fn args() {
    if __argc != 0 { return; }
    _wcmdln = GetCommandLineW();
    let line = units(_wcmdln);
    _acmdln = low::back(null_mut(), 0, narrow(line));
    let v = split(line);
    let a: Vec<_> = v.iter().map(|a| low::back(null_mut(), 0, narrow(a))).chain([null_mut()]).collect();
    let w: Vec<_> = v.iter().map(|a| give(&[a, &[0][..]].concat())).chain([null_mut()]).collect();
    (__argc, __argv, __wargv) = (v.len() as i32, give(&a), give(&w));
    (old::_pgmptr, old::_wpgmptr) = (*__argv, *__wargv);
}

// Uscita.
/// Tabella di `_onexit_t`: inizio, fine, limite. Qui basta un elenco nostro per ognuna, col suo indirizzo.
static mut EXITS: Vec<(usize, Call)> = Vec::new();
static mut LOCK: Lock = Lock::new();
unsafe fn later(table: usize, f: Call) {
    LOCK.take();
    (*&raw mut EXITS).push((table, f));
    LOCK.leave();
}
/// Chiama le funzioni di `table`, dall'ultima; anche quelle aggiunte intanto.
unsafe fn run(table: usize) {
    while let Some(i) = (*&raw const EXITS).iter().rposition(|e| e.0 == table) {
        if let (_, Some(f)) = (*&raw mut EXITS).remove(i) { f(); }
    }
}
static mut QUICK: u8 = 0;

/// Segnali: 2 INT, 4 ILL, 8 FPE, 11 SEGV, 15 TERM, 22 ABRT.
static mut SIGNALS: [usize; 32] = [0; 32];

c! {
    fn __getmainargs(n: *mut i32, a: *mut *mut *mut u8, e: *mut *mut *mut u8, _glob: i32, _s: usize) -> i32 { args(); (*n, *a, *e) = (__argc, __argv, stdlib::_environ); 0 }
    fn __wgetmainargs(n: *mut i32, a: *mut *mut *mut u16, e: *mut *mut *mut u16, _glob: i32, _s: usize) -> i32 { args(); (*n, *a, *e) = (__argc, __wargv, stdlib::_wenviron); 0 }
    fn _configure_narrow_argv(_m: i32) -> i32 { args(); 0 }
    fn _configure_wide_argv(_m: i32) -> i32 { args(); 0 }
    fn _initialize_narrow_environment() -> i32 { 0 }
    fn _initialize_wide_environment() -> i32 { 0 }
    fn _get_initial_narrow_environment() -> *mut *mut u8 { stdlib::_environ }
    fn _get_initial_wide_environment() -> *mut *mut u16 { stdlib::_wenviron }
    fn _get_narrow_winmain_command_line() -> *mut u8 { args(); tail(_acmdln) }
    fn _get_wide_winmain_command_line() -> *mut u16 { args(); tail(_wcmdln as *mut u16) }
    fn __p___argc() -> *mut i32 { args(); &raw mut __argc }
    fn __p___argv() -> *mut *mut *mut u8 { args(); &raw mut __argv }
    fn __p___wargv() -> *mut *mut *mut u16 { args(); &raw mut __wargv }
    fn __p__acmdln() -> *mut *mut u8 { args(); &raw mut _acmdln }
    fn __p__wcmdln() -> *mut *const u16 { args(); &raw mut _wcmdln }
    fn __p___initenv() -> *mut *mut *mut u8 { &raw mut stdlib::__initenv }
    fn _get_pgmptr(o: *mut *mut u8) -> i32 { args(); *o = *__argv; 0 }
    fn _get_wpgmptr(o: *mut *mut u16) -> i32 { args(); *o = *__wargv; 0 }

    fn _initterm(a: *const Call, b: *const Call) { let mut a = a; while a < b { if let Some(f) = *a { f(); } a = a.add(1); } }
    fn _initterm_e(a: *const Option<unsafe extern "C" fn() -> i32>, b: *const Option<unsafe extern "C" fn() -> i32>) -> i32 {
        let mut a = a;
        while a < b { if let Some(f) = *a { let r = f(); if r != 0 { return r; } } a = a.add(1); }
        0
    }
    fn _set_app_type(_t: i32) {}
    fn __set_app_type(_t: i32) {}
    fn _onexit(f: Call) -> Call { later(0, f); f }
    /// Per chi tiene da sé la sua tabella (`begin`, `end`) e la chiama uscendo.
    fn __dllonexit(f: Call, begin: *mut *mut Call, end: *mut *mut Call) -> Call {
        let n = (*end).offset_from(*begin) as usize;
        let p = stdlib::realloc(*begin as *mut u8, size_of::<Call>() * (n + 1)) as *mut Call;
        if p.is_null() { return None; }
        *p.add(n) = f;
        (*begin, *end) = (p, p.add(n + 1));
        f
    }
    fn atexit(f: Call) -> i32 { later(0, f); 0 }
    fn _crt_atexit(f: Call) -> i32 { later(0, f); 0 }
    fn _crt_at_quick_exit(f: Call) -> i32 { later(&raw const QUICK as usize, f); 0 }
    fn at_quick_exit(f: Call) -> i32 { _crt_at_quick_exit(f) }
    fn _initialize_onexit_table(_t: usize) -> i32 { 0 }
    fn _register_onexit_function(t: usize, f: Call) -> i32 { later(t, f); 0 }
    fn _execute_onexit_table(t: usize) -> i32 { run(t); 0 }
    fn _register_thread_local_exe_atexit_callback(_f: usize) {}
    fn _cexit() { run(0); io::flush_all(); }
    fn _c_exit() {}
    fn exit(c: i32) -> ! { _cexit(); ExitProcess(c as u32) }
    fn _exit(c: i32) -> ! { ExitProcess(c as u32) }
    fn _Exit(c: i32) -> ! { ExitProcess(c as u32) }
    fn quick_exit(c: i32) -> ! { run(&raw const QUICK as usize); ExitProcess(c as u32) }
    fn abort() -> ! { raise(22); ExitProcess(3) }
    fn _amsg_exit(n: i32) { fmt::complain(format_args!("runtime error {n}\n")); ExitProcess(255) }
    fn _wassert(m: *const u16, f: *const u16, l: u32) { fmt::complain(format_args!("Assertion failed: {}, file {}, line {l}\n", stdlib::lossy(m), stdlib::lossy(f))); abort() }
    fn _assert(m: *const u8, f: *const u8, l: u32) { _wassert(wide(bytes(m)).as_ptr(), wide(bytes(f)).as_ptr(), l) }
    fn _set_error_mode(_m: i32) -> i32 { 1 }
    fn _set_abort_behavior(_f: u32, _m: u32) -> u32 { 0 }
    fn _set_invalid_parameter_handler(_f: usize) -> usize { 0 }
    fn _get_invalid_parameter_handler() -> usize { 0 }
    fn _set_thread_local_invalid_parameter_handler(_f: usize) -> usize { 0 }
    fn _invalid_parameter_noinfo() { fail(22); }
    fn _invoke_watson(_e: usize, _f: usize, _file: usize, _line: u32, _r: usize) -> ! { _exit(3) }
    fn _resetstkoflw() -> i32 { 1 }
    fn __fpe_flt_rounds() -> i32 { 1 }
    fn _invalid_parameter_noinfo_noreturn() -> ! { _exit(3) }
    fn _set_purecall_handler(_f: usize) -> usize { 0 }
    fn _get_purecall_handler() -> usize { 0 }
    fn _purecall() -> ! { fmt::complain(format_args!("pure virtual call\n")); _exit(3) }

    fn signal(s: i32, f: usize) -> usize { match (*&raw mut SIGNALS).get_mut(s as usize) { Some(o) => core::mem::replace(o, f), None => { fail(22); usize::MAX } } }
    fn raise(s: i32) -> i32 {
        match signal(s, 0) { 0 | usize::MAX => _exit(3), 1 => { signal(s, 1); } f => core::mem::transmute::<usize, unsafe extern "C" fn(i32)>(f)(s) }
        0
    }

    fn _beginthreadex(sa: usize, stack: u32, f: usize, arg: usize, flags: u32, id: *mut u32) -> Handle {
        let h = CreateThread(sa, stack as usize, f, arg, flags, id);
        if h == 0 { fail_os(); }
        h
    }
    fn _beginthread(f: usize, stack: u32, arg: usize) -> Handle { match _beginthreadex(0, stack, f, arg, 0, null_mut()) { 0 => BAD, h => h } }
    fn _endthreadex(c: u32) -> ! { ExitThread(c) }
    fn _endthread() -> ! { ExitThread(0) }
    fn _lock(_n: i32) { LOCK.take(); }
    fn _unlock(_n: i32) { LOCK.leave(); }

    /// Un errore della CPU nel programma: se ha un `signal` per quello, glielo si dà.
    fn _seh_filter_exe(c: u32, _p: usize) -> i32 {
        let s = match c { 0xC000_0005 => 11, 0xC000_001D | 0xC000_0096 => 4, 0xC000_008D..=0xC000_0095 => 8, _ => return 0 };
        match SIGNALS[s] { 0 => 0, 1 => -1, f => { SIGNALS[s] = 0; core::mem::transmute::<usize, unsafe extern "C" fn(i32)>(f)(s as i32); -1 } }
    }
    fn _seh_filter_dll(c: u32, p: usize) -> i32 { _seh_filter_exe(c, p) }
    fn _XcptFilter(c: u32, p: usize) -> i32 { _seh_filter_exe(c, p) }
    fn __std_exception_copy(a: *const [usize; 2], b: *mut [usize; 2]) { *b = [if (*a)[1] & 255 != 0 { string::_strdup((*a)[0] as *const u8) as usize } else { (*a)[0] }, (*a)[1]]; }
    fn __std_exception_destroy(a: *mut [usize; 2]) { if (*a)[1] & 255 != 0 { stdlib::free((*a)[0] as *mut u8); } *a = [0; 2]; }
    fn __std_type_info_destroy_list(_l: usize) {}
}
/// La riga di comando senza il nome del programma.
unsafe fn tail<T: Copy + Into<u32>>(mut p: *mut T) -> *mut T {
    let mut quoted = false;
    while { let c: u32 = (*p).into(); c != 0 && (quoted || c > 32) } { quoted ^= (*p).into() == 34; p = p.add(1); }
    while matches!((*p).into(), 9 | 32) { p = p.add(1); }
    p
}

/// `setjmp`: registri da conservare, nella forma di `_JUMP_BUFFER`. `longjmp` li rimette, senza chiudere i blocchi
/// `__finally` in mezzo.
#[cfg(target_arch = "x86_64")]
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn _setjmpex(buf: *mut u8, frame: usize) -> i32 {
    naked_asm!(
        "mov [rcx], rdx", "mov [rcx+8], rbx", "lea rax, [rsp+8]", "mov [rcx+16], rax", "mov [rcx+24], rbp", "mov [rcx+32], rsi", "mov [rcx+40], rdi",
        "mov [rcx+48], r12", "mov [rcx+56], r13", "mov [rcx+64], r14", "mov [rcx+72], r15", "mov rax, [rsp]", "mov [rcx+80], rax",
        "stmxcsr [rcx+88]", "fnstcw [rcx+92]",
        "movups [rcx+96], xmm6", "movups [rcx+112], xmm7", "movups [rcx+128], xmm8", "movups [rcx+144], xmm9", "movups [rcx+160], xmm10",
        "movups [rcx+176], xmm11", "movups [rcx+192], xmm12", "movups [rcx+208], xmm13", "movups [rcx+224], xmm14", "movups [rcx+240], xmm15",
        "xor eax, eax", "ret")
}
#[cfg(target_arch = "x86_64")]
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn longjmp(buf: *mut u8, v: i32) -> ! {
    naked_asm!(
        "mov eax, edx", "test eax, eax", "jne 2f", "inc eax", "2:",
        "mov rbx, [rcx+8]", "mov rsp, [rcx+16]", "mov rbp, [rcx+24]", "mov rsi, [rcx+32]", "mov rdi, [rcx+40]",
        "mov r12, [rcx+48]", "mov r13, [rcx+56]", "mov r14, [rcx+64]", "mov r15, [rcx+72]", "ldmxcsr [rcx+88]", "fldcw [rcx+92]",
        "movups xmm6, [rcx+96]", "movups xmm7, [rcx+112]", "movups xmm8, [rcx+128]", "movups xmm9, [rcx+144]", "movups xmm10, [rcx+160]",
        "movups xmm11, [rcx+176]", "movups xmm12, [rcx+192]", "movups xmm13, [rcx+208]", "movups xmm14, [rcx+224]", "movups xmm15, [rcx+240]",
        "jmp [rcx+80]")
}
#[cfg(target_arch = "x86_64")]
macro_rules! same { ($($n:ident = $t:path;)*) => { $( #[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() { naked_asm!("jmp {}", sym $t) } )* } }
/// I nomi del C++ che i programmi collegati alla vecchia `msvcrt` cercano. A 32 bit ci vuole `_` davanti, che `pe.rs` conosce: il
/// collegatore non esporta quelli che cominciano per `?`.
#[cfg_attr(target_arch = "x86_64", export_name = "?terminate@@YAXXZ")]
#[cfg_attr(target_arch = "x86", export_name = "_?terminate@@YAXXZ")]
unsafe extern "C" fn cxx_terminate() -> ! { cxx::terminate() }
#[cfg_attr(target_arch = "x86_64", export_name = "??1type_info@@UEAA@XZ")]
#[cfg_attr(target_arch = "x86", export_name = "_??1type_info@@UAE@XZ")]
unsafe extern "C" fn type_info_gone(_t: usize) {}
#[cfg(target_arch = "x86_64")]
same! { _setjmp = _setjmpex; setjmp = _setjmpex; __intrinsic_setjmp = _setjmpex; __intrinsic_setjmpex = _setjmpex; }
