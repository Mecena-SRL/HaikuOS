//! Tastiere e mouse HID boot sui controller USB senza anelli (EHCI, OHCI, UHCI), anche dietro gli
//! hub: un trait solo (`haiku_usbhost::Bus`), quindi un codice solo per tutti. I rapporti vanno a
//! `usbhid::feed`, come quelli del T2 (`bce.rs`): ripetizione e decodifica sono le stesse di xHCI.
use alloc::boxed::Box;
use alloc::vec::Vec;

use haiku_usbhost::{enumerate, set_configuration, Bus, Device, Ep, SLOTS};

use crate::blkdev::Dma;
use crate::console::{put_dec, puts};
use crate::{timer, usbhid};

pub fn delay(us: u32) {
    let end = timer::now_us() + us as u64;
    while timer::now_us() < end {
        core::hint::spin_loop();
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
    bus: Box<dyn Bus>,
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
        let _ = bus.control(d.addr, d.link, m, [0x21, 0x0B, 0, 0, intf, 0, 0, 0], &mut []);
        let _ = bus.control(d.addr, d.link, m, [0x21, 0x0A, 0, 0, intf, 0, 0, 0], &mut []);
        let ep = Ep { addr: d.addr, num: addr & 0xF, mps: mps as u16, toggle: false, link: d.link };
        let slot = hids.len();
        if bus.submit_in(slot, &ep, mps as usize).is_ok() {
            hids.push(Hid { slot, ep, mouse, errs: 0 });
        }
    }
}

/// Cerca i dispositivi di un controller avviato e lo tiene finché vive il kernel.
pub fn start(name: &str, mut bus: Box<dyn Bus>, mem: Dma) {
    let mut devs = [Device::EMPTY; 16];
    let n = enumerate(&mut *bus, &mut 1, &mut devs);
    let mut hids = Vec::new();
    for d in &devs[..n] {
        attach(&mut *bus, d, &mut hids);
    }
    let hubs = devs[..n].iter().filter(|d| d.is_hub()).count();
    puts(&alloc::format!("[ok] {}: {} dispositivi, {} tra tastiere e mouse", name, n - hubs, hids.len()));
    for (k, what) in [(hubs, " hub"), (bus.released(), " porte al companion")] {
        if k > 0 {
            puts(", ");
            put_dec(k as u32);
            puts(what);
        }
    }
    puts("\n");
    for d in &devs[..n] {
        puts(&alloc::format!("[usb]   {:04x}:{:04x} classe {:02x}, {:?} speed", d.vid, d.pid, d.class, d.link.speed));
        if d.hub != 0 {
            puts(&alloc::format!(", porta {} dell'hub {}", d.port, d.hub));
        }
        puts("\n");
    }
    // SAFETY: solo il core 0, all'avvio.
    unsafe { (*core::ptr::addr_of_mut!(HOSTS)).push(Host { bus, hids, _mem: mem }) };
}

/// Un controller che non parte. Potrebbe non essersi fermato: la sua memoria non si riusa.
pub fn failed(name: &str, e: haiku_usbhost::Error, mem: Dma) {
    puts(&alloc::format!("[usb] {}: avvio fallito: {:?}\n", name, e));
    core::mem::forget(mem);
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
