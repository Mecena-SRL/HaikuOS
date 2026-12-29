//! Le schede audio di una macchina ARM64 e ciò che `snd` chiede a questo kernel. Il suo gemello è
//! `x86/kernel/src/sndhw.rs`. Le schede sono virtio-sound agli indirizzi
//! fissi del device tree, e quelle sul PCI (`sndpci.rs`).
use alloc::alloc::{alloc_zeroed, dealloc, Layout};
use alloc::boxed::Box;
use core::arch::asm;

use haudio::hal::{Bus, Card, Mem};
use haudio::hda::Hda;
use haudio::virtio::{Virtio, Way, TYPE};

pub use crate::ecam::window;
pub use crate::heap::free as heap_free;
pub use crate::smp::{nap, CPUS};

pub fn cpu() -> usize {
    crate::core_id() as usize
}

/// Il core di avvio, a interrupt accesi, fino al prossimo.
pub fn idle() {
    // SAFETY: il timer periodico sveglia sempre il core.
    unsafe { asm!("wfi", options(nomem, nostack)) };
}

/// I registri di una scheda, in memoria.
struct Regs(usize);

// SAFETY dei blocchi qui sotto: finestra del dispositivo, mappata dalla scheda (`board.rs`); `off` lo dà il
// driver. Le barriere tengono in ordine i registri e gli anelli in RAM: su ARM da soli non lo sono.
impl Bus for Regs {
    fn read(&self, off: usize, size: u8) -> u32 {
        let a = self.0 + off;
        unsafe {
            let v = match size {
                1 => (a as *const u8).read_volatile() as u32,
                2 => (a as *const u16).read_volatile() as u32,
                _ => (a as *const u32).read_volatile(),
            };
            asm!("dsb ld", options(nostack));
            v
        }
    }

    fn write(&self, off: usize, size: u8, v: u32) {
        let a = self.0 + off;
        unsafe {
            asm!("dsb st", options(nostack));
            match size {
                1 => (a as *mut u8).write_volatile(v as u8),
                2 => (a as *mut u16).write_volatile(v as u16),
                _ => (a as *mut u32).write_volatile(v),
            }
        }
    }

    /// Dallo heap: la RAM è mappata uno a uno, e i dispositivi virtio passano dalle cache.
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        let l = Layout::from_size_align(bytes.max(1), 4096).ok()?;
        // SAFETY: misura maggiore di zero; la libera `free` con la stessa `Layout`.
        let at = unsafe { alloc_zeroed(l) } as usize;
        (at != 0).then_some(Mem { at, bus: at as u64, len: l.size() })
    }

    fn free(&mut self, m: Mem) {
        // SAFETY: gli stessi valori dati da `dma`.
        unsafe { dealloc(m.at as *mut u8, Layout::from_size_align_unchecked(m.len, 4096)) };
    }

    fn now_us(&self) -> u64 {
        crate::timer::now_us()
    }
}

/// I registri di una scheda in memoria.
pub fn regs(at: usize) -> Box<dyn Bus> {
    Box::new(Regs(at))
}

/// Un controller HDA coi registri a `at`.
pub fn hda(_: crate::pci::Dev, at: usize) -> Option<Box<dyn Card>> {
    Some(Box::new(Hda::new(regs(at))?))
}

/// Sul PCI non c'è altro che `sndpci` non sappia.
pub fn other(_: crate::pci::Dev) -> Option<Box<dyn Card>> {
    None
}

/// Le schede della macchina.
pub fn cards(mut add: impl FnMut(Box<dyn Card>)) {
    for &base in crate::board::get().virtio.iter() {
        let r = Regs(base as usize);
        // «virt», versione 2, un suono.
        if [0, 4, 8].map(|o| r.read(o, 4)) != [0x7472_6976, 2, TYPE] {
            continue;
        }
        match Virtio::new(Box::new(r), Way::Mmio) {
            Some(c) => add(Box::new(c)),
            None => kprintln!("[avviso] virtio-sound senza porte, o non parte"),
        }
    }
    crate::sndpci::cards(add);
}

/// Ciò che qui non c'è ancora: schede arrivate dopo (USB), app isolate che suonano, sospensione.
pub fn late() -> bool {
    false
}
pub fn poll() {}
pub fn tick() {}
pub fn wake() {}
