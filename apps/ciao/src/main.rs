//! Prima app fuori dal kernel. Stesso sorgente per x86-64 e ARM64: parla col monolite solo con
//! messaggi da 12 byte (docs/app-sandbox.md). Chiede 1 thread e 64 KB, fa un calcolo, esce.
#![no_std]
#![no_main]

use core::arch::asm;

const SYS_MSG: u64 = 0;
/// `Want`: 1 thread, 0% GPU, 64 KB RAM, 0 VRAM.
const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Inizio della pagina dati, letto dal kernel nella prova: risposte a `Want` e `Exit`, calcolo.
#[repr(C)]
struct Out {
    reply: [u8; 16],
    bye: [u8; 16],
    work: u64,
}
#[link_section = ".data.app"]
static mut OUT: Out = Out { reply: [0; 16], bye: [0; 16], work: 1 };

fn call(msg: &[u8; 12], reply: *mut u8) -> u64 {
    let r;
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") SYS_MSG => r, in("rdi") msg.as_ptr(), in("rsi") reply, options(nostack))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") msg.as_ptr() => r, in("x1") reply, in("x8") SYS_MSG, options(nostack))
    };
    r
}

/// Somma splitmix64 dei primi 65536 numeri (come `haiku_mk::userland::work(0)`).
fn work() -> u64 {
    (0..1u64 << 16).fold(0u64, |s, i| {
        let mut z = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        s.wrapping_add(z ^ (z >> 31))
    })
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    unsafe {
        let out = &mut *core::ptr::addr_of_mut!(OUT);
        call(&WANT, out.reply.as_mut_ptr());
        out.work = work();
        call(&EXIT, out.bye.as_mut_ptr());
    }
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
