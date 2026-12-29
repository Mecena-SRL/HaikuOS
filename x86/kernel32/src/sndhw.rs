//! Ciò che `snd` e `sndpci` (comuni) chiedono al kernel, sul PC a 32 bit: un solo core, niente DSP né USB.
use alloc::boxed::Box;

use haudio::ac97::Ac97;
use haudio::hal::{Card, Mem};
use haudio::hda::Hda;

#[path = "../../kernel/src/sndregs.rs"]
mod sndregs;
pub use sndregs::{regs, Regs};

pub use crate::blkdev::window;
pub use crate::mem::heap_free;
pub use crate::sndpci::{cards, wake};

pub const CPUS: usize = 1;

pub fn cpu() -> usize {
    0
}
pub fn nap() {}
/// L'attesa delle prove del suono: i giri li fa chi aspetta.
pub fn idle() {
    // SAFETY: interrupt accesi, il timer risveglia.
    unsafe { core::arch::asm!("hlt") };
    crate::snd::tick();
}
pub fn tick() {}
pub fn poll() {}
pub fn late() -> bool {
    false
}

/// Memoria che la scheda legge: pagine contigue, in identità.
pub fn dma(bytes: usize) -> Option<Mem> {
    let order = bytes.max(1).div_ceil(4096).next_power_of_two().trailing_zeros() as usize;
    let at = crate::mem::alloc_pages(order)? as usize;
    // SAFETY: pagine appena prese, in identità.
    unsafe { core::ptr::write_bytes(at as *mut u8, 0, 4096 << order) };
    Some(Mem { at, bus: at as u64, len: 4096 << order })
}

pub fn free(m: Mem) {
    crate::mem::free_pages(m.bus, (m.len / 4096).trailing_zeros() as usize);
}

pub fn hda(_: crate::pci::Dev, at: usize) -> Option<Box<dyn Card>> {
    Some(Box::new(Hda::new(regs(at))?))
}

/// Le schede che ci sono solo nei PC: l'AC97 dei PC più vecchi.
pub fn other(d: crate::pci::Dev) -> Option<Box<dyn Card>> {
    let [lo, hi] = [0x10, 0x14].map(|r| crate::pci::read(d.bus, d.dev, d.func, r));
    (d.sub == 0x01 && lo & hi & 1 != 0).then(|| Some(Box::new(Ac97::new(Box::new(Regs::Io(lo as u16 & !3, hi as u16 & !3)))?) as Box<dyn Card>))?
}
