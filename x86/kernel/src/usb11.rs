//! USB 1.1 (PCI classe 0C/03: UHCI prog-if 0x00, OHCI prog-if 0x10): strato sul crate
//! `haiku-usb11`. Tastiere e mouse HID boot sulle porte radice; i rapporti vanno a
//! `usbhid::feed`, come quelli del T2 (`bce.rs`), quindi ripetizione e decodifica sono le stesse.
//!
//! **Spento di default** (feature `usb11`, che accende anche `ehci`): prendere questi controller
//! spegne l'emulazione PS/2 del BIOS, e una tastiera dietro un hub (anche quello interno dei
//! chipset Intel serie 5-9) non verrebbe trovata. docs/driver-sources.md.
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use haiku_usb11::{enumerate, ohci, set_configuration, uhci, Bus, Device, Ep, Mem, SLOTS};

use crate::blkdev::{reach, Dma};
use crate::console::{put_dec, puts};
use crate::io::{inw, outb, outl, outw};
use crate::{pci, timer, usbhid};

fn delay(us: u32) {
    let end = timer::now_us() + us as u64;
    while timer::now_us() < end {
        core::hint::spin_loop();
    }
}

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

/// Un'interfaccia HID boot sul suo slot; `errs` = errori di fila (a 8 si lascia perdere).
struct Hid {
    slot: usize,
    ep: Ep,
    mouse: bool,
    errs: u8,
}

struct Host {
    bus: alloc::boxed::Box<dyn Bus>,
    hids: Vec<Hid>,
    _mem: Dma,
}

static mut HOSTS: Vec<Host> = Vec::new();

/// Configura le interfacce HID boot di `d` e le mette in attesa.
fn attach(bus: &mut dyn Bus, d: &Device, hids: &mut Vec<Hid>) {
    let ifs = usbhid::boot_ifs(&d.cfg[..d.cfg_len]);
    if ifs.is_empty() || set_configuration(bus, d, d.cfg[5]).is_err() {
        return;
    }
    for (intf, mouse, addr, mps, _) in ifs {
        if hids.len() == SLOTS {
            return;
        }
        // Protocollo boot, rapporti solo quando cambiano; errori ignorati, come su xHCI.
        let m = d.mps0 as u16;
        let _ = bus.control(d.addr, d.low, m, [0x21, 0x0B, 0, 0, intf, 0, 0, 0], &mut []);
        let _ = bus.control(d.addr, d.low, m, [0x21, 0x0A, 0, 0, intf, 0, 0, 0], &mut []);
        let ep = Ep { addr: d.addr, num: addr & 0xF, mps: mps as u16, toggle: false, low: d.low };
        let slot = hids.len();
        if bus.submit_in(slot, &ep, mps as usize).is_ok() {
            hids.push(Hid { slot, ep, mouse, errs: 0 });
        }
    }
}

fn start(name: &str, mut bus: alloc::boxed::Box<dyn Bus>, mem: Dma) {
    let mut devs = [Device::EMPTY; 8];
    let n = enumerate(&mut *bus, &mut 1, &mut devs);
    let mut hids = Vec::new();
    for d in &devs[..n] {
        attach(&mut *bus, d, &mut hids);
    }
    puts("[ok] ");
    puts(name);
    puts(": ");
    put_dec(n as u32);
    puts(" dispositivi, ");
    put_dec(hids.len() as u32);
    puts(" tra tastiere e mouse\n");
    // SAFETY: solo il core 0, all'avvio. Il controller tiene la sua memoria finché vive.
    unsafe { (*core::ptr::addr_of_mut!(HOSTS)).push(Host { bus, hids, _mem: mem }) };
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
        let usable = if uh { bar & 1 == 1 && bar & 0xFFE0 != 0 } else { bar & 1 == 0 && bar & !0xF != 0 && reach((bar & !0xF) as u64, 0x1000) };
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
            Ok(b) => start(name, b, mem),
            Err(e) => {
                puts("[usb11] ");
                puts(name);
                puts(": avvio fallito: ");
                puts(&alloc::format!("{:?}\n", e));
                // Il controller potrebbe non essersi fermato: la sua memoria non si riusa.
                core::mem::forget(mem);
            }
        }
    }
}

/// Raccoglie i rapporti e rimette in attesa gli endpoint. Dal core 0, non aspetta mai.
pub fn poll() {
    // SAFETY: solo il core 0 legge l'ingresso.
    let hosts = unsafe { &mut *core::ptr::addr_of_mut!(HOSTS) };
    for h in hosts {
        let bus = &mut h.bus;
        h.hids.retain_mut(|k| {
            let mut r = [0u8; 64];
            match bus.poll_in(k.slot, &mut k.ep, &mut r) {
                Ok(None) => return true,
                Ok(Some(n)) => {
                    k.errs = 0;
                    usbhid::feed(k.mouse, &r[..n]);
                }
                Err(_) => k.errs += 1,
            }
            // Staccato o rotto: si smette (niente collegamento a caldo).
            k.errs < 8 && bus.submit_in(k.slot, &k.ep, k.ep.mps as usize).is_ok()
        });
    }
}
