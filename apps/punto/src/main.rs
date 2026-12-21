//! App isolata interattiva (ring 3 / EL0): un punto nella sua finestra 64x32, mosso dalle
//! frecce; ogni lettera cambia colore. Parla col monolite solo con `Input` e `Draw`.
#![no_std]
#![no_main]

use core::arch::asm;

const W: usize = 64;
const H: usize = 32;
const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
const DRAW: [u8; 12] = [4, 0, 0, 0, 0, W as u8, 0, H as u8, 0, 0, 0, 0];
const INPUT: [u8; 12] = [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// `Idle`: niente da fare, il turno può finire subito.
const IDLE: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Frecce (`haiku_mk::sandbox::KEY_*`): su, giù, sinistra, destra.
const UP: u32 = 0x11_0000;

#[repr(C)]
struct Out {
    px: [u8; W * H],
    reply: [u8; 16],
}
/// Manifest: permessi chiesti (schermo, tasti e background), bit di `haiku-caps`. Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x83];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { px: [0; W * H], reply: [0; 16] };

fn call(msg: &[u8; 12], reply: &mut [u8; 16]) {
    let (m, r) = (msg.as_ptr(), reply.as_mut_ptr());
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") 0u64 => _, in("rdi") m, in("rsi") r, options(nostack))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") m => _, in("x1") r, in("x8") 0u64, options(nostack))
    };
}

fn paint(px: &mut [u8; W * H], (dx, dy): (usize, usize), c: u8) {
    for y in 0..H {
        for x in 0..W {
            let dot = x.abs_diff(dx) <= 1 && y.abs_diff(dy) <= 1;
            px[y * W + x] = if dot { c } else if x == 0 || y == 0 || x == W - 1 || y == H - 1 { 2 } else { 0 };
        }
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let (mut p, mut c, mut dirty) = ((W / 2, H / 2), 1u8, true);
    loop {
        if dirty {
            paint(&mut out.px, p, c);
            call(&DRAW, &mut out.reply);
        }
        call(&INPUT, &mut out.reply);
        dirty = out.reply[0] == 0x85;
        if !dirty {
            call(&IDLE, &mut out.reply);
            continue;
        }
        {
            match u32::from_le_bytes([out.reply[1], out.reply[2], out.reply[3], out.reply[4]]).wrapping_sub(UP) {
                0 => p.1 = p.1.saturating_sub(1).max(2),
                1 => p.1 = (p.1 + 1).min(H - 3),
                2 => p.0 = p.0.saturating_sub(1).max(2),
                3 => p.0 = (p.0 + 1).min(W - 3),
                _ => c = 4 - c, // 1 (testo) e 3 (accento); 2 è il bordo
            }
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
