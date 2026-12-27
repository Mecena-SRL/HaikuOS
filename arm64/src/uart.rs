//! Seriale PL011, dove la mette la scheda (`board.rs`): scrittura in polling, ricezione con interrupt.
//! Senza seriale non si scrive niente.
use core::ptr::{read_volatile as rd, write_volatile as wr};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

static BASE: AtomicUsize = AtomicUsize::new(0);
static IRQ: AtomicU32 = AtomicU32::new(0);
const FR: usize = 0x18;
const RXFE: u32 = 1 << 4;
const TXFF: u32 = 1 << 5;

pub fn init(base: u64, irq: u32) {
    BASE.store(base as usize, Ordering::Relaxed);
    IRQ.store(irq, Ordering::Relaxed);
}

fn base() -> Option<usize> {
    Some(BASE.load(Ordering::Relaxed)).filter(|b| *b != 0)
}

/// Il numero dell'interrupt; `None` se la seriale non c'è o il device tree non lo dice.
pub fn irq() -> Option<u32> {
    base().map(|_| IRQ.load(Ordering::Relaxed)).filter(|i| *i != 0)
}

pub fn put(c: u8) {
    let Some(b) = base() else { return };
    // SAFETY: registri della PL011, mappati come dispositivo da `mmu::enable`.
    unsafe {
        while rd((b + FR) as *const u32) & TXFF != 0 {}
        wr(b as *mut u32, c as u32);
    }
}

pub fn rx_irq_on() {
    let Some(b) = base() else { return };
    // SAFETY: come `put`.
    unsafe {
        wr((b + 0x30) as *mut u32, 0x301); // CR: UARTEN, TXE, RXE
        wr((b + 0x38) as *mut u32, 1 << 4); // IMSC: RXIM
    }
}

pub fn clear_irq() {
    let Some(b) = base() else { return };
    // SAFETY: come `put`.
    unsafe { wr((b + 0x44) as *mut u32, 0x7FF) } // ICR
}

/// Svuota la coda di ricezione; ritorna i byte letti.
pub fn read_all(mut f: impl FnMut(u8)) {
    let Some(b) = base() else { return };
    // SAFETY: come `put`.
    unsafe {
        while rd((b + FR) as *const u32) & RXFE == 0 {
            f(rd(b as *const u32) as u8);
        }
    }
}
