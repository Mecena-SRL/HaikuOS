//! USB 2.0 EHCI (PCI classe 0C/03, prog-if 0x20): sottile strato sul crate `haiku-ehci`, che ha
//! presa dal BIOS, porte, lista asincrona e trasferimenti. Qui ci sono solo la BAR, la regione
//! DMA, la configurazione PCI e i registri in MMIO.
//!
//! **Spento di default** (feature `ehci`): prendere l'EHCI toglie al BIOS l'emulazione della
//! tastiera USB, e le porte low/full speed (quasi tutte le tastiere e i mouse) passano al
//! controller companion OHCI/UHCI (`usb11.rs`, feature `usb11`). Molti PC non hanno companion ma
//! un hub interno, che non gestiamo: lì una tastiera USB smetterebbe di funzionare. Con la feature si elencano i dispositivi
//! high speed (chiavette, dischi, AR9271, webcam) e li si tiene aperti per i driver di classe,
//! che ancora non ci sono. In QEMU è provata l'enumerazione, su macchina vera
//! niente: **da verificare**.
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

use haiku_ehci::{Device, Ehci, Error, Hw, Mem, REGION};

use crate::blkdev::{reach, Dma};
use crate::console::{put_dec, puts};
use crate::{pci, timer};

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
        let end = timer::now_us() + us as u64;
        while timer::now_us() < end {
            core::hint::spin_loop();
        }
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

/// Un controller avviato con i dispositivi high speed trovati.
pub struct Host {
    pub hc: Ehci<Mmio>,
    pub devs: Vec<Device>,
    _mem: Dma,
}

fn hex(v: u32, digits: u32) {
    const H: &[u8; 16] = b"0123456789abcdef";
    for sh in (0..digits).rev() {
        let c = [H[((v >> (4 * sh)) & 0xF) as usize]];
        puts(core::str::from_utf8(&c).unwrap_or("?"));
    }
}

/// Avvia ogni controller EHCI e ne elenca i dispositivi. Con la feature spenta non fa niente.
pub fn init() -> Vec<Host> {
    let mut out = Vec::new();
    if !cfg!(feature = "ehci") {
        return out;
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
            Ok(mut hc) => {
                let mut devs = [Device::EMPTY; 8];
                let n = hc.enumerate(&mut devs);
                puts("[ok] EHCI: ");
                put_dec(n as u32);
                puts(" dispositivi high speed, ");
                put_dec(hc.released as u32);
                puts(" porte al companion\n");
                for dv in &devs[..n] {
                    puts("[ehci]   ");
                    hex(dv.vid as u32, 4);
                    puts(":");
                    hex(dv.pid as u32, 4);
                    puts(" classe ");
                    hex(dv.class as u32, 2);
                    puts("\n");
                }
                out.push(Host { hc, devs: devs[..n].to_vec(), _mem: mem });
            }
            Err(e) => {
                puts("[ehci] avvio fallito: ");
                puts(match e {
                    Error::Timeout(w) => w,
                    Error::Misaligned => "DMA non allineato",
                    Error::HighMemory => "DMA sopra i 4 GiB",
                    Error::NoPorts => "nessuna porta",
                    _ => "errore",
                });
                puts("\n");
            }
        }
    }
    out
}
