//! App di prova per le app grandi (x86-64): 256 pagine di dati. Il kernel la carica in modo che le
//! attraversino due tabelle delle pagine. Scrive un valore diverso in ogni pagina e li somma: due
//! pagine sovrapposte (tabelle sbagliate) darebbero un'altra somma. Stesso calcolo di
//! `haiku_mk::userland::grande_sum`.
#![no_std]
#![no_main]

use core::arch::asm;

const SYS_MSG: u64 = 0;
const PAGES: usize = 256;
const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Pagina dati: le risposte, poi la somma (a 32, `GRANDE_SUM_AT`).
#[repr(C)]
struct Out {
    reply: [[u8; 16]; 2],
    sum: u64,
}
#[link_section = ".bss.app"]
static mut OUT: Out = Out { reply: [[0; 16]; 2], sum: 0 };
static mut BIG: [[u8; 4096]; PAGES] = [[0; 4096]; PAGES];

fn call(msg: &[u8; 12], reply: &mut [u8; 16]) {
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    unsafe { asm!("int 0x80", inlateout("rax") SYS_MSG => _, in("rdi") msg.as_ptr(), in("rsi") reply.as_mut_ptr(), options(nostack)) };
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` e `BIG` sono nelle pagine dati dell'app.
    let (out, big) = unsafe { (&mut *core::ptr::addr_of_mut!(OUT), &mut *core::ptr::addr_of_mut!(BIG)) };
    call(&WANT, &mut out.reply[0]);
    for (k, p) in big.iter_mut().enumerate() {
        p[7] = (k as u8).wrapping_mul(7) ^ 0x5A;
        p[4095] = (k >> 4) as u8 ^ 0xA5;
    }
    out.sum = big.iter().enumerate().fold(0u64, |s, (k, p)| s + p[7] as u64 * (k as u64 + 1) + p[4095] as u64);
    call(&EXIT, &mut out.reply[1]);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
