//! Prima app fuori dal kernel. Stesso sorgente per x86-64 e ARM64: parla col monolite solo con
//! messaggi da 12 byte (docs/app-sandbox.md). Chiede 1 thread e 64 KB, disegna "CIAO" nella sua
//! finestra (64x32), fa un calcolo, esce.
#![no_std]
#![no_main]

use core::arch::asm;

const SYS_MSG: u64 = 0;
const W: usize = 64;
const H: usize = 32;
/// `Want`: 1 thread, 0% GPU, 64 KB RAM, 0 VRAM.
const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
/// `Draw` di tutta la finestra: x 0, y 0, w 64, h 32.
const DRAW: [u8; 12] = [4, 0, 0, 0, 0, W as u8, 0, H as u8, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// Lettere 5x7, una riga per byte (bit 4 = colonna sinistra).
const FONT: [[u8; 7]; 4] = [
    [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E], // C
    [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E], // I
    [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // A
    [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E], // O
];

/// Pagina dati: i pixel all'inizio (li legge `Draw`), poi le risposte e il calcolo.
#[repr(C)]
struct Out {
    px: [u8; W * H],
    reply: [[u8; 16]; 3],
    work: u64,
}
#[link_section = ".bss.app"]
static mut OUT: Out = Out { px: [0; W * H], reply: [[0; 16]; 3], work: 0 };

fn call(msg: &[u8; 12], reply: &mut [u8; 16]) -> u64 {
    let (m, r, out) = (msg.as_ptr(), reply.as_mut_ptr(), SYS_MSG);
    let res;
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        asm!("int 0x80", inlateout("rax") out => res, in("rdi") m, in("rsi") r, options(nostack))
    };
    // A 32 bit: numero in eax, puntatori in ecx ed edx.
    #[cfg(target_arch = "x86")]
    unsafe {
        let e: u32;
        asm!("int 0x80", inlateout("eax") out as u32 => e, in("ecx") m, in("edx") r, options(nostack));
        res = e as u64;
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        asm!("svc #0", inlateout("x0") m => res, in("x1") r, in("x8") out, options(nostack))
    };
    res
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

/// Bordo (colore 2) e "CIAO" a doppia grandezza (colore 1) al centro.
fn paint(px: &mut [u8; W * H]) {
    for y in 0..H {
        for x in 0..W {
            let edge = x == 0 || y == 0 || x == W - 1 || y == H - 1;
            let (cx, cy) = (x.wrapping_sub(8), y.wrapping_sub(9));
            let (ch, col, row) = (cx / 12, cx % 12 / 2, cy / 2);
            let on = ch < 4 && col < 5 && row < 7 && FONT[ch][row] >> (4 - col) & 1 != 0;
            px[y * W + x] = if edge { 2 } else { on as u8 };
        }
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply[0]);
    paint(&mut out.px);
    call(&DRAW, &mut out.reply[1]);
    out.work = work();
    call(&EXIT, &mut out.reply[2]);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
