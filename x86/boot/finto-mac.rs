//! Solo per `scripts/test-setos.sh`: il pezzo di firmware che i Mac hanno e OVMF no. Scrive sulla seriale ciò
//! che gli si dice.
#![no_std]
#![no_main]

use core::arch::asm;
use core::ffi::{c_char, c_void, CStr};
use core::ptr::null_mut;

/// c5c5da95-7d5c-45e6-b2f1-3fd52bb10077, byte per byte come sta in memoria.
static WHO: [u8; 16] = [0x95, 0xda, 0xc5, 0xc5, 0x5c, 0x7d, 0xe6, 0x45, 0xb2, 0xf1, 0x3f, 0xd5, 0x2b, 0xb1, 0x00, 0x77];

type Say = extern "efiapi" fn(*const c_char) -> usize;
#[repr(C)]
struct SetOs(usize, Say, Say);
static SET_OS: SetOs = SetOs(2, system, vendor);
type Install = extern "efiapi" fn(*mut *mut c_void, *const [u8; 16], usize, *const c_void) -> usize;

extern "efiapi" fn system(s: *const c_char) -> usize {
    say("system", s)
}
extern "efiapi" fn vendor(s: *const c_char) -> usize {
    say("vendor", s)
}

fn say(who: &str, s: *const c_char) -> usize {
    // SAFETY: una frase che finisce per zero; la porta è la prima seriale.
    let s = unsafe { CStr::from_ptr(s) };
    for b in b"\n[mac] ".iter().chain(who.as_bytes()).chain(b" = ").chain(s.to_bytes()).chain(b"\n") {
        unsafe { asm!("out dx, al", in("dx") 0x3f8u16, in("al") *b) };
    }
    0
}

#[no_mangle]
extern "efiapi" fn efi_main(_: *mut c_void, table: *const *const Install) -> usize {
    // SAFETY: come in `setos.rs`; `InstallProtocolInterface` è la sedicesima voce. Un driver resta in memoria.
    unsafe { (*(*table.add(12)).add(16))(&mut null_mut(), &WHO, 0, (&raw const SET_OS).cast()) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
