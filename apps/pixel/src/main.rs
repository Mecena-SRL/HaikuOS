//! App di prova per la superficie di pixel (x86-64): tiene due bitmap 16x8 con la riga di 20 pixel,
//! consegna la prima e poi la seconda (`Call::Pixels`), e prova due consegne sbagliate (indirizzo fuori
//! dall'app, larghezza 0). Il kernel controlla le risposte e i pixel (`haiku_mk::userland::pixel_pattern`).
#![no_std]
#![no_main]

use core::arch::asm;

const W: usize = 16;
const H: usize = 8;
const STRIDE: usize = 20;
const WANT: [u8; 12] = [1, 1, 0, 0, 64, 0, 0, 0, 0, 0, 0, 0];
const EXIT: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// `Pixels` con un record di 16 byte (`b[0]` 18).
const PIXELS: [u8; 12] = [18, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// Pagina dati: il record di `Pixels` all'inizio, poi le risposte (a 16, una ogni 16 byte).
#[repr(C)]
struct Out {
    rec: [u8; 16],
    reply: [[u8; 16]; 6],
}
#[link_section = ".bss.app"]
static mut OUT: Out = Out { rec: [0; 16], reply: [[0; 16]; 6] };
static mut BUF: [[u32; STRIDE * H]; 2] = [[0; STRIDE * H]; 2];

fn call(msg: &[u8; 12], reply: &mut [u8; 16]) {
    // SAFETY: unica porta verso il monolite; il kernel controlla i puntatori.
    unsafe { asm!("int 0x80", inlateout("rax") 0u64 => _, in("rdi") msg.as_ptr(), in("rsi") reply.as_mut_ptr(), options(nostack)) };
}

/// Stesso disegno di `haiku_mk::userland::pixel_pattern`; il riempimento oltre la larghezza è 0xFFFFFFFF.
fn paint(b: usize) {
    // SAFETY: un solo thread.
    let buf = unsafe { &mut (*core::ptr::addr_of_mut!(BUF))[b] };
    for y in 0..H {
        for x in 0..STRIDE {
            buf[y * STRIDE + x] = if x < W { ((b as u32) << 20) ^ ((x as u32) << 8) ^ ((y as u32) << 16) ^ 0x5A5A } else { u32::MAX };
        }
    }
}

fn record(out: &mut Out, va: u64, stride: u32, sw: u16, sh: u16) {
    out.rec[..8].copy_from_slice(&va.to_le_bytes());
    out.rec[8..12].copy_from_slice(&stride.to_le_bytes());
    out.rec[12..14].copy_from_slice(&sw.to_le_bytes());
    out.rec[14..16].copy_from_slice(&sh.to_le_bytes());
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` e `BUF` sono nelle pagine dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    let bufs = core::ptr::addr_of_mut!(BUF) as *mut [u32; STRIDE * H];
    call(&WANT, &mut out.reply[0]);
    for b in 0..2 {
        paint(b);
        // SAFETY: indirizzo di una statica dell'app.
        record(out, unsafe { bufs.add(b) } as u64, STRIDE as u32, W as u16, H as u16);
        call(&PIXELS, &mut out.reply[1 + b]);
    }
    record(out, 0x1000, STRIDE as u32, W as u16, H as u16);
    call(&PIXELS, &mut out.reply[3]);
    record(out, bufs as u64, STRIDE as u32, 0, H as u16);
    call(&PIXELS, &mut out.reply[4]);
    call(&EXIT, &mut out.reply[5]);
    loop {}
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
