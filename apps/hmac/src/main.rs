//! I programmi del Mac su HaikuOS (docs/compat-layer.md §0.4). Un Mach-O non parte da solo: il cuscinetto
//! (`Session::load`) avvia questo programma al suo posto, e lui lo mette in memoria (`dyld.rs`) e gli dà le funzioni di
//! `libSystem`, tutte scritte qui. Gira nella sandbox del programma, quindi un suo difetto non tocca il sistema.
//! Sotto chiama il cuscinetto coi numeri di Linux: lo stesso file gira anche su Linux (`hmac PROGRAMMA ARGOMENTI`), per provarlo.
//!
//! Una funzione che manca non impedisce di partire: ferma il programma quando la chiama, e dice il suo nome.
#![no_std]
#![no_main]
#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc, static_mut_refs)]
// I testi fatti al volo per `raw!` vivono fino alla fine della chiamata (`sys.rs`): il compilatore non lo vede.
#![allow(dangling_pointers_from_temporaries)]
extern crate alloc;

/// Una funzione o un dato che i programmi trovano per nome. Il terzo sono i tipi, risposta e argomenti, come li scrive Rust:
/// servono al ponte coi programmi per Apple Silicon (`arm.rs`).
pub struct Export(pub &'static str, pub *const u8, pub &'static str);
// SAFETY: sono indirizzi fissi.
unsafe impl Sync for Export {}

/// Funzioni con la convenzione del C, ritrovabili per nome (`dyld::ours`).
macro_rules! c {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => { $(
        $(#[$m])* pub unsafe extern "C" fn $n($($a: $t),*) $(-> $r)? $b
        export!(stringify!($n) => $n, concat!($(stringify!($r),)? $("|", stringify!($t)),*));
    )* };
}
/// Mette nell'elenco cose già scritte: `nome` o `"nome" => cosa`.
macro_rules! export {
    ($n:ident) => { export!(stringify!($n) => $n); };
    ($k:expr => $n:expr) => { export!($k => $n, ""); };
    ($k:expr => $n:expr, $t:expr) => { const _: () = { #[used] #[link_section = "elenco"] static E: $crate::Export = $crate::Export($k, $n as *const u8, $t); }; };
}
/// Per Apple Silicon la stessa funzione è un'altra: `$k` 0, la seconda al posto della prima; se no la seconda è quella a cui vanno
/// gli argomenti variabili della prima, che cominciano dopo `$k`. Con 8 in più, la nostra li ha scritti come se fossero fissi.
macro_rules! instead { ($n:expr, $k:expr, $to:expr) => { const _: () = { #[used] #[link_section = "altri"] static E: $crate::arm::Other = $crate::arm::Other($n as *const u8, $k, $to as *const u8); }; } }
macro_rules! also { ($($k:literal $n:expr;)*) => { $( export!($k => $n); )* } }
/// Un dato che il programma legge o scrive.
macro_rules! data { ($($n:ident: $t:ty = $v:expr;)*) => { $( pub static mut $n: $t = $v; export!(stringify!($n) => &raw const $n); )* } }
/// Funzioni con argomenti variabili: il blocco `va_list` del C fatto qui, poi si va in `$to` (che lo riceve per `$k`-esimo).
macro_rules! variadic {
    ($($n:ident $k:literal $to:path;)*) => { $(
        #[unsafe(naked)] pub unsafe extern "C" fn $n() {
            core::arch::naked_asm!(
                "push rbp", "mov rbp, rsp", "sub rsp, 208",
                "mov [rsp+32], rdi", "mov [rsp+40], rsi", "mov [rsp+48], rdx", "mov [rsp+56], rcx", "mov [rsp+64], r8", "mov [rsp+72], r9",
                "movaps [rsp+80], xmm0", "movaps [rsp+96], xmm1", "movaps [rsp+112], xmm2", "movaps [rsp+128], xmm3",
                "movaps [rsp+144], xmm4", "movaps [rsp+160], xmm5", "movaps [rsp+176], xmm6", "movaps [rsp+192], xmm7",
                concat!("mov dword ptr [rsp], 8*", $k), "mov dword ptr [rsp+4], 48",
                "lea rax, [rbp+16]", "mov [rsp+8], rax", "lea rax, [rsp+32]", "mov [rsp+16], rax",
                concat!(".if ", $k, " == 1"), "mov rsi, rsp", ".endif",
                concat!(".if ", $k, " == 2"), "mov rdx, rsp", ".endif",
                concat!(".if ", $k, " == 3"), "mov rcx, rsp", ".endif",
                concat!(".if ", $k, " == 4"), "mov r8, rsp", ".endif",
                concat!(".if ", $k, " == 5"), "mov r9, rsp", ".endif",
                "call {}", "leave", "ret", sym $to)
        }
        export!($n);
        instead!($n, $k, $to);
    )* };
}

#[macro_use]
mod unwind;
#[macro_use]
mod objc;
mod runtime;
mod app;
mod arm;
mod assets;
mod band;
mod tools;
mod board;
mod desk;
mod gl;
mod menu;
mod nib;
mod old;
mod sound;
mod split;
mod fit;
mod pages;
mod table;
mod write;
mod knobs;
mod panel;
mod paint;
mod pdf;
mod quartz;
mod shots;
mod text;
mod view;
mod way;
/// I caratteri della scrivania, letti dallo stesso codice.
#[allow(dead_code)]
#[path = "../../../gui/src/ttf.rs"]
mod ttf;
mod block;
mod cf;
mod coll;
mod folder;
mod format;
mod found;
mod gcd;
mod notes;
mod plist;
mod runloop;
mod dyld;
mod file;
mod ffi;
mod fmt;
mod mach;
mod malloc;
mod math;
mod net;
mod proc;
mod regex;
mod sec;
mod stdio;
mod stdlib;
mod string;
mod sys;
mod thread;
mod time;
mod tree;
mod cxx;
mod digest;
mod wide;

use core::arch::{asm, naked_asm};

/// Byte di un testo del C, senza lo zero.
pub unsafe fn bytes<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() { b"(null)" } else { core::slice::from_raw_parts(p, string::strlen(p)) }
}
pub unsafe fn text(p: *const u8) -> alloc::string::String {
    alloc::string::String::from_utf8_lossy(bytes(p)).into_owned()
}
/// Una copia che il programma libera con `free`.
pub unsafe fn give<T: Copy>(v: &[T]) -> *mut T {
    let p = malloc::malloc(core::mem::size_of_val(v)) as *mut T;
    core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
    p
}
/// Copia `v` in `d`, che ha `n` posti, con lo zero in fondo se ci sta.
pub unsafe fn put(d: *mut u8, n: usize, v: &[u8]) {
    if n > 0 {
        let k = v.len().min(n - 1);
        core::ptr::copy_nonoverlapping(v.as_ptr(), d, k);
        *d.add(k) = 0;
    }
}
/// Riga sugli errori, da parte nostra.
#[macro_export]
macro_rules! say { ($($a:tt)*) => { $crate::sys::shout(alloc::format!($($a)*).as_bytes()) } }

#[no_mangle]
#[unsafe(naked)]
unsafe extern "C" fn _start() -> ! {
    naked_asm!("mov rdi, rsp", "and rsp, -16", "xor ebp, ebp", "call {}", "ud2", sym boot)
}

/// Sistema i nostri indirizzi (siamo PIE e non c'è nessuno che lo faccia), prepara il primo thread e va al programma.
unsafe extern "C" fn boot(sp: *const usize) -> ! {
    let (base, mut d): (usize, *const [usize; 2]);
    asm!("lea {}, [rip + __ehdr_start]", "lea {}, [rip + _DYNAMIC]", out(reg) base, out(reg) d);
    let (mut rela, mut size) = (0, 0);
    while (*d)[0] != 0 {
        match (*d)[0] { 7 => rela = (*d)[1], 8 => size = (*d)[1], _ => {} }
        d = d.add(1);
    }
    for i in 0..size / 24 {
        let r = ((base + rela) as *const [usize; 3]).add(i);
        ((base + (*r)[0]) as *mut usize).write(base + (*r)[2]);
    }
    let argc = *sp;
    let argv = sp.add(1) as *mut *mut u8;
    let envp = argv.add(argc + 1);
    let mut aux = envp;
    while !(*aux).is_null() { aux = aux.add(1); }
    let mut aux = aux.add(1) as *const [usize; 2];
    let mut name = core::ptr::null();
    while (*aux)[0] != 0 {
        if (*aux)[0] == 31 { name = (*aux)[1] as *const u8; }
        aux = aux.add(1);
    }
    thread::first(sp as usize);
    sys::first();
    dyld::run(name, argc, argv, envp)
}

// La libreria `alloc` già pronta è compilata per chi risale la pila: qui non succede mai (`panic = "abort"`).
#[no_mangle]
extern "C" fn _Unwind_Resume() {}
#[no_mangle]
extern "C" fn rust_eh_personality() {}

#[panic_handler]
fn panic(i: &core::panic::PanicInfo) -> ! {
    // SAFETY: non torna.
    unsafe {
        say!("hmac: {}\n", i);
        sys::quit(134)
    }
}
