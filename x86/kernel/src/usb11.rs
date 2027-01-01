//! USB 1.1 (PCI classe 0C/03: UHCI prog-if 0x00, OHCI prog-if 0x10): strato sul crate
//! `haiku-usb11`. Ricerca dei dispositivi, hub, tastiere e mouse stanno in `usbbus.rs`.
//!
//! **Spento di default** (feature `usb11`, che accende anche `ehci`): prendere questi controller
//! spegne l'emulazione PS/2 del BIOS, e su macchina vera non li ha ancora provati nessuno.
//! docs/driver-sources.md.
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use haiku_usb11::{ohci, uhci, Bus, Mem};

use crate::blkdev::{mapped, Dma};
use crate::io::{inw, outb, outl, outw};
use crate::usbbus::{self, delay};
use crate::{pci, timer};

/// UHCI: porte di I/O e configurazione PCI.
struct Io {
    base: u16,
    d: pci::Dev,
}

impl uhci::Hw for Io {
    fn r16(&mut self, o: u16) -> u16 {
        unsafe { inw(self.base + o) }
    }
    fn w8(&mut self, o: u16, v: u8) {
        unsafe { outb(self.base + o, v) }
    }
    fn w16(&mut self, o: u16, v: u16) {
        unsafe { outw(self.base + o, v) }
    }
    fn w32(&mut self, o: u16, v: u32) {
        unsafe { outl(self.base + o, v) }
    }
    fn cfg_w16(&mut self, off: u8, v: u16) {
        // Metà alta a zero: su 0xC0 non c'è altro nella parola accanto.
        pci::write(self.d.bus, self.d.dev, self.d.func, off, v as u32);
    }
    fn delay_us(&mut self, us: u32) {
        delay(us)
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

/// OHCI: registri in memoria.
struct Mmio(usize);

impl ohci::Hw for Mmio {
    fn r32(&mut self, o: usize) -> u32 {
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn w32(&mut self, o: usize, v: u32) {
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn delay_us(&mut self, us: u32) {
        delay(us)
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

/// Avvia i controller UHCI e OHCI. Va dopo `ehci::init`, che passa loro le porte lente.
pub fn init() {
    if !cfg!(feature = "usb11") {
        return;
    }
    let mut found = Vec::new();
    pci::scan(|d| {
        if d.class == 0x0C && d.sub == 0x03 && matches!(d.prog_if, 0x00 | 0x10) {
            found.push(d);
        }
    });
    if !found.is_empty() {
        // Le porte appena passate dall'EHCI si assestano (USB 2.0 7.1.7.3: 100 ms).
        delay(100_000);
    }
    for d in found {
        let uh = d.prog_if == 0;
        let name = if uh { "UHCI" } else { "OHCI" };
        let bar = pci::read(d.bus, d.dev, d.func, if uh { 0x20 } else { 0x10 });
        let usable = if uh { bar & 1 == 1 && bar & 0xFFE0 != 0 } else { bar & 1 == 0 && mapped((bar & !0xF) as u64, 0x1000) && bar & !0xF != 0 };
        if !usable {
            continue;
        }
        // Bus master e lo spazio della sua BAR.
        let cmd = pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF;
        pci::write(d.bus, d.dev, d.func, 0x04, cmd | if uh { 0x5 } else { 0x6 });
        let Some(mut mem) = Dma::new(1) else { continue };
        let m = Mem { virt: mem.bytes().as_mut_ptr(), phys: mem.phys };
        let r: Result<alloc::boxed::Box<dyn Bus>, _> = if uh {
            uhci::Uhci::init(Io { base: (bar & 0xFFE0) as u16, d }, m, 32).map(|u| alloc::boxed::Box::new(u) as _)
        } else {
            ohci::Ohci::init(Mmio((bar & !0xF) as usize), m).map(|o| alloc::boxed::Box::new(o) as _)
        };
        match r {
            Ok(b) => usbbus::start(name, b, mem),
            Err(e) => usbbus::failed(name, e, mem),
        }
    }
}
