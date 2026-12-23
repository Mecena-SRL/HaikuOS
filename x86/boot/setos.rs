//! Dice al firmware di un MacBook Pro con due schede grafiche che parte un sistema Apple: se no spegne la
//! Intel prima che il kernel la veda. Lo lancia GRUB (scripts/grub.cfg), solo su quei modelli, e poi va
//! avanti. Protocollo, frasi e modelli da Linux (`apple_set_os`, solo i fatti). Mai provato su un Mac vero.
#![no_std]
#![no_main]

use core::ffi::{c_char, c_void};
use core::ptr::{null, null_mut};

/// `APPLE_SET_OS_PROTOCOL_GUID`: c5c5da95-7d5c-45e6-b2f1-3fd52bb10077.
#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
static WHO: Guid = Guid(0xc5c5_da95, 0x7d5c, 0x45e6, [0xb2, 0xf1, 0x3f, 0xd5, 0x2b, 0xb1, 0x00, 0x77]);

type Say = extern "efiapi" fn(*const c_char) -> usize;
#[repr(C)]
struct SetOs {
    version: usize,
    system: Say,
    vendor: Say,
}
type Locate = extern "efiapi" fn(*const Guid, *mut c_void, *mut *const SetOs) -> usize;

#[no_mangle]
extern "efiapi" fn efi_main(_: *mut c_void, table: *const *const Locate) -> usize {
    let mut p = null();
    // SAFETY: le tabelle le dà il firmware, coi posti fissati da UEFI: `BootServices` è la dodicesima voce
    // da otto byte di una, `LocateProtocol` la quarantesima dell'altra.
    unsafe {
        let locate = *(*table.add(12)).add(40);
        if locate(&WHO, null_mut(), &mut p) == 0 {
            let p: &SetOs = &*p;
            if p.version > 1 {
                (p.vendor)(c"Apple Inc.".as_ptr());
            }
            if p.version > 0 {
                (p.system)(c"Mac OS X 10.9".as_ptr());
            }
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
