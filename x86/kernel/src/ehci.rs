//! USB 2.0 EHCI (PCI classe 0C/03, prog-if 0x20): sottile strato sul crate `haiku-ehci`, che ha
//! presa dal BIOS, porte, liste e trasferimenti. Qui ci sono solo la BAR, la regione DMA, la
//! configurazione PCI e i registri in MMIO; dispositivi, hub, tastiere e mouse in `usbbus.rs`.
//!
//! **Spento di default** (feature `ehci`): prendere l'EHCI toglie al BIOS l'emulazione della
//! tastiera USB. Le porte low/full speed passano al controller companion OHCI/UHCI (`usb11.rs`,
//! feature `usb11`) o, nei PC che non ne hanno, stanno dietro un hub interno high speed, che si
//! gestisce ma che in QEMU non c'è: tutto **da verificare** su macchina vera.
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use haiku_ehci::{Ehci, Hw, Mem, REGION};

use crate::blkdev::{reach, Dma};
use crate::console::puts;
use crate::{pci, timer, usbbus};

pub struct Mmio {
    base: usize,
    bus: u8,
    dev: u8,
    func: u8,
}

impl Hw for Mmio {
    fn r32(&mut self, o: usize) -> u32 {
        unsafe { read_volatile((self.base + o) as *const u32) }
    }
    fn w32(&mut self, o: usize, v: u32) {
        unsafe { write_volatile((self.base + o) as *mut u32, v) }
    }
    fn cfg_r32(&mut self, off: u8) -> u32 {
        pci::read(self.bus, self.dev, self.func, off)
    }
    fn cfg_w32(&mut self, off: u8, v: u32) {
        pci::write(self.bus, self.dev, self.func, off, v)
    }
    fn delay_us(&mut self, us: u32) {
        usbbus::delay(us)
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

/// Avvia ogni controller EHCI e ne cerca i dispositivi. Con la feature spenta non fa niente.
pub fn init() {
    if !cfg!(feature = "ehci") {
        return;
    }
    let mut found = Vec::new();
    pci::scan(|d| {
        if d.class == 0x0C && d.sub == 0x03 && d.prog_if == 0x20 {
            found.push(d);
        }
    });
    for d in found {
        let lo = pci::read(d.bus, d.dev, d.func, 0x10);
        if lo & 1 != 0 {
            continue;
        }
        let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
        let base = (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64;
        if base == 0 || !reach(base, 0x1000) {
            puts("[ehci] BAR assente o fuori dalla mappa\n");
            continue;
        }
        pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
        let Some(mut mem) = Dma::new(4) else { continue };
        debug_assert!(mem.len() >= REGION);
        let m = Mem { virt: mem.bytes().as_mut_ptr(), phys: mem.phys };
        let hw = Mmio { base: base as usize, bus: d.bus, dev: d.dev, func: d.func };
        match Ehci::init(hw, m) {
            Ok(hc) => usbbus::start("EHCI", alloc::boxed::Box::new(hc), mem),
            Err(e) => usbbus::failed("EHCI", e, mem),
        }
    }
}
