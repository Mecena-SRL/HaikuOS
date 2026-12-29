//! Libreria C di Windows per il layer di HaikuOS (docs/compat-layer.md §0.1). È una DLL: la carica
//! `cushion/src/win/pe.rs` al posto di `msvcrt`, `ucrtbase` e `vcruntime140`, e gira nella sandbox del programma,
//! quindi un suo difetto non tocca il sistema. Sotto usa solo `kernel32`.
//!
//! Due scelte nostre: il testo stretto è sempre UTF-8, e scrivendo «\n» resta «\n» (leggendo in modo testo
//! «\r\n» diventa «\n»). Mancano: numeri larghi 80 bit, finestre di debug.
#![no_std]
#![no_builtins]
#![allow(non_snake_case, non_upper_case_globals, clippy::missing_safety_doc, static_mut_refs)]
extern crate alloc;

/// Funzioni esportate con la convenzione del C.
macro_rules! c {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[no_mangle] pub unsafe extern "C" fn $n($($a: $t),*) $(-> $r)? $b)*
    };
}
/// Come `c!`, per quelle che a 32 bit tolgono da sé i loro argomenti dallo stack.
macro_rules! s {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[no_mangle] pub unsafe extern "system" fn $n($($a: $t),*) $(-> $r)? $b)*
    };
}
/// Le funzioni di sistema che si fanno qui: `Nome` esce come `k_Nome`, dove la cerca `pe.rs`.
macro_rules! k {
    ($($(#[$m:meta])* fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)? $b:block)*) => {
        $($(#[$m])* #[export_name = concat!("k_", stringify!($n))] pub unsafe extern "system" fn $n($($a: $t),*) $(-> $r)? $b)*
    };
}
/// Funzioni con argomenti variabili: li mettono in fila sullo stack e passano il loro indirizzo a `$to`.
#[cfg(target_arch = "x86_64")]
macro_rules! variadic {
    ($($n:ident $k:literal $to:path;)*) => {
        $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() {
            core::arch::naked_asm!(
                "mov [rsp+16], rdx", "mov [rsp+24], r8", "mov [rsp+32], r9",
                concat!(".if ", $k, " == 1"), "lea rdx, [rsp+16]", ".endif",
                concat!(".if ", $k, " == 2"), "lea r8, [rsp+24]", ".endif",
                concat!(".if ", $k, " == 3"), "lea r9, [rsp+32]", ".endif",
                // Il quinto argomento va sullo stack.
                concat!(".if ", $k, " == 4"), "lea rax, [rsp+40]", "sub rsp, 56", "mov [rsp+32], rax", "call {0}", "add rsp, 56", "ret", ".endif",
                "jmp {0}", sym $to)
        })*
    };
}
/// A 32 bit sono già in fila: si ripetono i primi `$k` e si aggiunge dove cominciano gli altri.
#[cfg(target_arch = "x86")]
macro_rules! variadic {
    ($($n:ident $k:literal $to:path;)*) => {
        $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() {
            core::arch::naked_asm!("lea eax, [esp+4+4*{k}]", "push eax", ".rept {k}", "push [esp+4+4*{k}]", ".endr", "call {}", "add esp, 4+4*{k}", "ret", sym $to, k = const $k)
        })*
    };
}

mod conio;
mod cxx;
#[cfg_attr(target_arch = "x86_64", path = "cxx64.rs")]
#[cfg_attr(target_arch = "x86", path = "cxx32.rs")]
mod cxxf;
mod fmt;
mod hash;
mod heap;
mod io;
mod k32;
mod low;
mod math;
mod nt;
mod old;
mod poi;
mod ole;
mod path;
mod reg;
#[cfg_attr(target_arch = "x86", path = "seh32.rs")]
mod seh;
mod shell;
mod spawn;
mod start;
mod stdlib;
mod string;
mod time;
mod ver;
mod ws;
mod xp;
#[cfg(target_arch = "x86")]
mod x86;

use alloc::string::String;
use alloc::vec::Vec;
pub use heap::*;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
#[cfg(target_arch = "x86")]
use core::arch::x86::_rdtsc as tsc;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::_rdtsc as tsc;
use core::sync::atomic::{AtomicU32, Ordering};

pub type Handle = usize;
/// Un programma a 32 bit.
pub const SMALL: bool = cfg!(target_arch = "x86");
/// Quanto è lungo un puntatore.
pub const P: usize = size_of::<usize>();
pub const BAD: Handle = usize::MAX;

#[link(name = "kernel32")]
extern "system" {
    pub fn GetProcessHeap() -> usize;
    pub fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn ExitProcess(code: u32) -> !;
    pub fn ExitThread(code: u32) -> !;
    pub fn FreeLibrary(m: usize) -> i32;
    pub fn CreateThread(sa: usize, stack: usize, f: usize, arg: usize, flags: u32, id: *mut u32) -> Handle;
    pub fn GetStdHandle(n: i32) -> Handle;
    pub fn CloseHandle(h: Handle) -> i32;
    pub fn DuplicateHandle(a: Handle, h: Handle, b: Handle, out: *mut Handle, access: u32, inherit: i32, opts: u32) -> i32;
    pub fn CreateFileW(p: *const u16, access: u32, share: u32, sa: usize, how: u32, attr: u32, t: usize) -> Handle;
    pub fn ReadFile(h: Handle, b: *mut u8, n: u32, got: *mut u32, o: usize) -> i32;
    pub fn WriteFile(h: Handle, b: *const u8, n: u32, got: *mut u32, o: usize) -> i32;
    pub fn SetFilePointerEx(h: Handle, d: i64, at: *mut i64, how: u32) -> i32;
    pub fn GetFileType(h: Handle) -> u32;
    pub fn GetConsoleMode(h: Handle, m: *mut u32) -> i32;
    pub fn SetConsoleMode(h: Handle, m: u32) -> i32;
    pub fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    pub fn GetFileInformationByHandle(h: Handle, i: *mut u8) -> i32;
    pub fn SetFileInformationByHandle(h: Handle, class: i32, b: *const u8, n: u32) -> i32;
    pub fn GetFileAttributesW(p: *const u16) -> u32;
    pub fn GetFullPathNameW(p: *const u16, n: u32, out: *mut u16, name: *mut *mut u16) -> u32;
    pub fn GetCurrentDirectoryW(n: u32, out: *mut u16) -> u32;
    pub fn SetCurrentDirectoryW(p: *const u16) -> i32;
    pub fn CreateDirectoryW(p: *const u16, sa: usize) -> i32;
    pub fn RemoveDirectoryW(p: *const u16) -> i32;
    pub fn DeleteFileW(p: *const u16) -> i32;
    pub fn MoveFileExW(a: *const u16, b: *const u16, flags: u32) -> i32;
    pub fn FindFirstFileW(p: *const u16, d: *mut u8) -> Handle;
    pub fn FindNextFileW(h: Handle, d: *mut u8) -> i32;
    pub fn GetCommandLineW() -> *const u16;
    pub fn GetEnvironmentStringsW() -> *const u16;
    pub fn SetEnvironmentVariableW(k: *const u16, v: *const u16) -> i32;
    pub fn GetSystemTimeAsFileTime(t: *mut u64);
    pub fn GetTickCount64() -> u64;
    pub fn SwitchToThread() -> i32;
    pub fn Sleep(ms: u32);
    pub fn TlsAlloc() -> u32;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetCurrentThreadId() -> u32;
}
// Nostre: chi riceve gli errori della CPU, le librerie caricate a programma avviato, e la fine per un'eccezione che nessuno ha preso.
#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    pub fn HaikuFault(to: usize);
    pub fn HaikuAlloc(flags: u32, n: usize) -> *mut u8;
    pub fn HaikuFree(p: *mut u8) -> i32;
    pub fn HaikuLoad(name: *const u16, how: usize, list: *mut usize) -> usize;
    pub fn HaikuDie(code: u32, at: usize, a: usize, b: usize) -> !;
}
#[link(name = "bcryptprimitives", kind = "raw-dylib")]
extern "system" {
    pub fn ProcessPrng(b: *mut u8, n: usize) -> i32;
}

struct Heap;
// SAFETY: `malloc` dà pezzi allineati a 16.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        stdlib::malloc(l.size())
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        stdlib::free(p)
    }
    unsafe fn realloc(&self, p: *mut u8, _: Layout, n: usize) -> *mut u8 {
        stdlib::realloc(p, n)
    }
}
#[global_allocator]
static HEAP: Heap = Heap;

/// Il gestore delle nostre funzioni: lascia passare le eccezioni del programma. Un panic qui lo chiude.
#[no_mangle]
extern "C" fn rust_eh_personality() -> i32 {
    1
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: non torna.
    unsafe { ExitProcess(3) }
}

/// Dove il `TEB` del thread tiene i limiti dello stack, chi è, il `PEB`, i posti dei `Tls…` e quello di COM; e nel `PEB` il programma.
#[cfg(target_arch = "x86_64")]
mod teb {
    pub const HIGH: usize = 8;
    pub const LOW: usize = 0x10;
    pub const TID: usize = 0x48;
    pub const PEB: usize = 0x60;
    pub const SLOTS: usize = 0x1480;
    pub const OLE: usize = 0x1758;
    pub const IMAGE: usize = 0x10;
    macro_rules! seg { ($a:literal, $b:literal) => { concat!($a, "gs", $b) } }
    pub(crate) use seg;
}
#[cfg(target_arch = "x86")]
mod teb {
    /// Chi prende le eccezioni: il primo della lista.
    pub const CHAIN: usize = 0;
    pub const HIGH: usize = 4;
    pub const LOW: usize = 8;
    pub const TID: usize = 0x24;
    pub const PEB: usize = 0x30;
    pub const SLOTS: usize = 0xE10;
    pub const OLE: usize = 0xF80;
    pub const IMAGE: usize = 8;
    macro_rules! seg { ($a:literal, $b:literal) => { concat!($a, "fs", $b) } }
    pub(crate) use seg;
}
pub use teb::*;
unsafe fn teb(at: usize) -> usize {
    let v;
    asm!(teb::seg!("mov {}, ", ":[{}]"), out(reg) v, in(reg) at, options(nostack, readonly));
    v
}
unsafe fn set_teb(at: usize, v: usize) {
    asm!(teb::seg!("mov ", ":[{}], {}"), in(reg) at, in(reg) v, options(nostack));
}

/// Quello che ogni thread ha di suo.
#[repr(C)]
pub struct Thread {
    pub errno: i32,
    pub doserrno: u32,
    pub token: *mut u8,
    pub tm: [i32; 9],
    pub text: [u8; 128],
    /// `catch` in corso, l'eccezione dell'ultimo, e quante sono in volo.
    pub catches: *mut cxx::Active,
    pub current: *mut seh::Record,
    pub flying: i32,
}
pub static mut SLOT: u32 = 0;

pub unsafe fn thread() -> &'static mut Thread {
    let at = SLOTS + size_of::<usize>() * SLOT as usize;
    if teb(at) == 0 { set_teb(at, HeapAlloc(GetProcessHeap(), 8, size_of::<Thread>()) as usize); }
    &mut *(teb(at) as *mut Thread)
}

/// Mette `errno` e dà -1.
pub unsafe fn fail(e: i32) -> i32 {
    thread().errno = e;
    -1
}

/// L'errore di Windows appena successo come `errno`; dà -1.
pub unsafe fn fail_os() -> i32 {
    let e = GetLastError();
    thread().doserrno = e;
    fail(match e {
        2 | 3 | 267 => 2,
        4 => 24,
        5 => 13,
        6 => 9,
        8 => 12,
        80 | 183 => 17,
        109 => 32,
        112 => 28,
        145 => 41,
        _ => 22,
    })
}

/// Serratura che lo stesso thread può prendere più volte.
#[repr(C)]
pub struct Lock(AtomicU32, u32);
impl Lock {
    pub const fn new() -> Lock {
        Lock(AtomicU32::new(0), 0)
    }
    pub unsafe fn take(&mut self) {
        let me = teb(TID) as u32;
        while self.0.load(Ordering::Relaxed) != me && self.0.compare_exchange(0, me, Ordering::Acquire, Ordering::Relaxed).is_err() {
            SwitchToThread();
        }
        self.1 += 1;
    }
    pub unsafe fn leave(&mut self) {
        self.1 -= 1;
        if self.1 == 0 {
            self.0.store(0, Ordering::Release);
        }
    }
}

/// Byte di un testo del C, senza lo zero.
pub unsafe fn bytes<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() { b"(null)" } else { core::slice::from_raw_parts(p, string::strlen(p)) }
}
pub unsafe fn units<'a>(p: *const u16) -> &'a [u16] {
    core::slice::from_raw_parts(p, string::wcslen(p))
}
pub fn narrow(w: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(w).into_bytes()
}
/// UTF-16 con lo zero in fondo.
pub fn wide(b: &[u8]) -> Vec<u16> {
    testo(b).encode_utf16().chain([0]).collect()
}
/// Un testo stretto è UTF-8, come dice `GetACP`; se non lo è l'ha scritto un programma vecchio, coi 256 caratteri di Windows (pagina 1252).
pub fn testo(b: &[u8]) -> String {
    match core::str::from_utf8(b) {
        Ok(s) => s.into(),
        // Aveva già lettere accentate giuste: è UTF-8 tagliato male.
        Err(e) if !b[..e.valid_up_to()].is_ascii() => String::from_utf8_lossy(b).into_owned(),
        Err(_) => b.iter().map(|&c| latin(c)).collect(),
    }
}
/// I caratteri da 128 a 159 della pagina 1252; gli altri hanno il numero di Unicode.
pub const LATIN: [u16; 32] = [0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152, 0x8D, 0x17D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178];
pub fn latin(c: u8) -> char { if c & 0xE0 == 0x80 { char::from_u32(LATIN[c as usize - 128] as u32).unwrap_or('?') } else { c as char } }
/// Una copia che il programma libera con `free`.
pub unsafe fn give<T: Copy>(v: &[T]) -> *mut T {
    let p = stdlib::malloc(core::mem::size_of_val(v)) as *mut T;
    if !p.is_null() {
        core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
    }
    p
}
