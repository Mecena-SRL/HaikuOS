//! Seriale, dove la mette la scheda (`board.rs`): PL011 oppure 16550 e parenti. Scrittura in polling,
//! ricezione con interrupt. Velocità e formato restano quelli del firmware. Senza seriale non si
//! scrive niente.
use core::ptr::{addr_of, addr_of_mut, read_volatile as rd, write_volatile as wr};

use haiku_mk::fdt::{Uart, UartKind};

static mut UART: Option<Uart> = None;

/// Dopo `mmu::enable`, prima di stampare e degli altri core.
pub fn init(u: Option<Uart>) {
    // SAFETY: un core solo, nessuno sta usando la seriale.
    unsafe { *addr_of_mut!(UART) = u }
}

fn get() -> Option<Uart> {
    // SAFETY: scritta una volta da `init`.
    unsafe { *addr_of!(UART) }
}

/// Il numero dell'interrupt; `None` se la seriale non c'è o il device tree non lo dice.
pub fn irq() -> Option<u32> {
    get().map(|u| u.irq).filter(|i| *i != 0)
}

/// Registro `n`: spostamento in byte nella PL011, numero del registro nella 16550.
fn read(u: &Uart, n: u64) -> u32 {
    // SAFETY: registri della seriale, mappati come dispositivo da `mmu::enable`.
    unsafe {
        match u.kind {
            UartKind::Pl011 => rd((u.base + n) as *const u32),
            UartKind::Ns16550 { shift, width: 4 } => rd((u.base + (n << shift)) as *const u32),
            UartKind::Ns16550 { shift, .. } => rd((u.base + (n << shift)) as *const u8) as u32,
        }
    }
}

fn write(u: &Uart, n: u64, v: u32) {
    // SAFETY: come `read`.
    unsafe {
        match u.kind {
            UartKind::Pl011 => wr((u.base + n) as *mut u32, v),
            UartKind::Ns16550 { shift, width: 4 } => wr((u.base + (n << shift)) as *mut u32, v),
            UartKind::Ns16550 { shift, .. } => wr((u.base + (n << shift)) as *mut u8, v as u8),
        }
    }
}

pub fn put(c: u8) {
    let Some(u) = get() else { return };
    match u.kind {
        UartKind::Pl011 => while read(&u, 0x18) & 1 << 5 != 0 {}, // FR.TXFF
        UartKind::Ns16550 { .. } => while read(&u, 5) & 1 << 5 == 0 {}, // LSR.THRE
    }
    write(&u, 0, c as u32);
}

pub fn rx_irq_on() {
    let Some(u) = get() else { return };
    match u.kind {
        UartKind::Pl011 => {
            write(&u, 0x30, 0x301); // CR: UARTEN, TXE, RXE
            write(&u, 0x38, 1 << 4); // IMSC: RXIM
        }
        UartKind::Ns16550 { .. } => {
            write(&u, 4, read(&u, 4) | 1 << 3); // MCR.OUT2: senza, su alcune l'interrupt non esce
            write(&u, 1, 1); // IER: byte ricevuto
        }
    }
}

pub fn clear_irq() {
    let Some(u) = get() else { return };
    match u.kind {
        UartKind::Pl011 => write(&u, 0x44, 0x7FF), // ICR
        UartKind::Ns16550 { .. } => drop(read(&u, 2)), // IIR; il resto si spegne leggendo i byte
    }
}

/// Svuota la coda di ricezione, un byte alla volta.
pub fn read_all(mut f: impl FnMut(u8)) {
    let Some(u) = get() else { return };
    let empty = || match u.kind {
        UartKind::Pl011 => read(&u, 0x18) & 1 << 4 != 0, // FR.RXFE
        UartKind::Ns16550 { .. } => read(&u, 5) & 1 == 0, // LSR.DR
    };
    while !empty() {
        f(read(&u, 0) as u8);
    }
}
