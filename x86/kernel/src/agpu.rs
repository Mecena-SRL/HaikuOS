//! Le GPU AMD dalla prima GCN alle RDNA 2: Radeon HD 7000, R7, R9 e Fury, RX 400, 500, Vega, 5000 e 6000, i Mac dal
//! 2013, Steam Deck, Ryzen (docs/gpu-amd.md): microkernel di risorsa `gpu-amd`. Qui solo PCI, registri e firmware; il
//! driver è `haiku_gpudrv::amd`, e da lì in poi è una scheda come le altre (`gpus.rs`). Mai provato su una scheda
//! vera: QEMU non ne imita nessuna.

use alloc::{boxed::Box, format, vec::Vec};
use core::cell::OnceCell;
use core::fmt::Arguments;
use core::ptr::{read_volatile, write_volatile};

use haiku_gpu::hal::Error;
use haiku_gpudrv::amd::{knows, sound, Amd, Card, Regs};
use haiku_mk::{Arch, Kind, Manifest};

use crate::gpus::{self, Kern};
use crate::{blkdev, fwbox, pci};

/// Otto invii in volo (32 KB l'uno), la coda e la sua descrizione, presi all'avvio.
pub const MANIFEST: Manifest = Manifest {
    name: fwbox::AMD,
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    bytes: 512 << 10,
    queue_depth: 8,
    deps: &[Kind::Memory],
};

/// Le finestre della scheda: dove si vedono registri (BAR 5) e campanelli (BAR 2), dove sta la finestra
/// sulla sua memoria (BAR 0, coi byte) e da dove si contano gli indirizzi della parte aperta.
struct Mmio {
    regs: usize,
    bells: usize,
    ram: (u64, u64),
    open: usize,
}

impl Regs for Mmio {
    fn r32(&self, at: u32) -> u32 {
        // SAFETY: il driver resta dentro i registri, che sono mappati.
        unsafe { read_volatile((self.regs + 4 * at as usize) as *const u32) }
    }
    fn w32(&mut self, at: u32, v: u32) {
        // SAFETY: come sopra.
        unsafe { write_volatile((self.regs + 4 * at as usize) as *mut u32, v) }
    }
    fn reach(&mut self, at: u64, len: u64) -> bool {
        let seen = if at + len <= self.ram.1 { blkdev::window(self.ram.0 + at, len) } else { None };
        self.open = seen.map_or(0, |v| v.wrapping_sub(at as usize));
        seen.is_some()
    }
    fn r64(&self, at: u64) -> u64 {
        // SAFETY: il driver resta dove `reach` ha detto di sì.
        unsafe { read_volatile(self.open.wrapping_add(at as usize) as *const u64) }
    }
    fn w64(&mut self, at: u64, v: u64) {
        // SAFETY: come sopra.
        unsafe { write_volatile(self.open.wrapping_add(at as usize) as *mut u64, v) }
    }
    fn ring(&mut self, at: u32, v: u64, wide: bool) {
        let bell = self.bells + at as usize;
        // SAFETY: nella prima pagina dei campanelli, mappata.
        unsafe { if wide { write_volatile(bell as *mut u64, v) } else { write_volatile(bell as *mut u32, v as u32) } }
    }
    fn note(&self, line: Arguments) {
        kprintln!(&format!("[amd] {line}"));
    }
}

/// L'archivio coi firmware di una generazione: `rdna1/navi14_sos.bin` sta in `rdna1.tar.lzma`.
fn unpack(file: &str) -> Vec<u8> {
    fwbox::open(fwbox::AMD, file.split('/').next().unwrap_or(file)).unwrap_or_else(|e| {
        kprintln!(&format!("[amd] firmware {e}"));
        Vec::new()
    })
}

/// Accende le schede che il driver conosce e le consegna a `gpus`. Vero = almeno una lavora.
pub fn init() -> bool {
    gpus::each(0x1002, "amd", |d, name| {
        let cfg = |reg| pci::read(d.bus, d.dev, d.func, reg);
        let (ram, second, last) = (pci::bar(d, 0), pci::bar(d, 2), pci::bar(d, 5));
        // La prima GCN non ha campanelli né il BAR 5: i registri stanno nel BAR 2.
        let (regs, bytes) = if last.1 > 0 { last } else { second };
        let (Some(regs), Some(bells)) = (blkdev::window(regs, bytes), blkdev::window(second.0, 4096)) else { return Err(Error::Unsupported) };
        pci::wake(d);
        let mmio = || Mmio { regs, bells, ram, open: 0 };
        // Il suono dei monitor non dipende dal calcolo: c'è anche su schede che per il resto non si conoscono.
        sound(Kern, mmio(), name);
        if !knows(name) {
            return Err(Error::Unsupported);
        }
        let tar = OnceCell::new();
        let firmware = |file: &str| fwbox::find(tar.get_or_init(|| unpack(file)), file);
        let card = Card { name, device: (cfg(0) >> 16) as u16, revision: cfg(8) as u8, screen: gpus::screen(ram), firmware: &firmware };
        Ok(Box::new(Amd::new(Kern, mmio(), &gpus::LINES, card)?))
    })
}
