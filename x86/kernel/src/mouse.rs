//! Controller PS/2: attesa, risposta e avvio del mouse (con la rotella). Comune ai kernel a 64 e 32 bit.
use crate::io::{inb, outb};

pub const DATA: u16 = 0x60;
pub const STATUS: u16 = 0x64;

pub fn wait_write() {
    for _ in 0..100_000 {
        if unsafe { inb(STATUS) } & 2 == 0 {
            return;
        }
    }
}

pub fn read_byte() -> Option<u8> {
    for _ in 0..200_000 {
        let st = unsafe { inb(STATUS) };
        if st & 1 != 0 {
            return Some(unsafe { inb(DATA) });
        }
    }
    None
}

/// Comando al mouse (porta ausiliaria); ritorna la risposta (0xFA = ACK).
fn mouse_cmd(b: u8) -> Option<u8> {
    wait_write();
    unsafe { outb(STATUS, 0xD4) };
    wait_write();
    unsafe { outb(DATA, b) };
    read_byte()
}

/// Attiva mouse e, se c'è, la rotella IntelliMouse (sequenza 200, 100, 80, poi ID = 3).
pub fn init_ps2() -> bool {
    unsafe {
        for _ in 0..32 {
            if inb(STATUS) & 1 == 0 {
                break;
            }
            inb(DATA);
        }
        wait_write();
        outb(STATUS, 0xA8);
    }
    let mut wheel = false;
    if mouse_cmd(0xF6) == Some(0xFA) {
        for r in [200u8, 100, 80] {
            mouse_cmd(0xF3);
            mouse_cmd(r);
        }
        if mouse_cmd(0xF2) == Some(0xFA) {
            wheel = read_byte() == Some(3);
        }
    }
    mouse_cmd(0xF4);
    wheel
}
