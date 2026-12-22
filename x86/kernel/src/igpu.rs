//! La grafica dentro i processori Intel (docs/gpu-intel.md): microkernel di risorsa `gpu-intel`. Qui
//! solo PCI e registri; il driver è `haiku_gpudrv::intel`, e da lì in poi è una scheda come le altre
//! (`gpus.rs`). Mai provato su una scheda vera: QEMU non ne imita nessuna.

use alloc::{boxed::Box, format, vec::Vec};
use core::fmt::Arguments;
use core::ptr::{read_volatile, write_volatile};

use haiku_gpu::hal::Error;
use haiku_gpudrv::catalog;
use haiku_gpudrv::intel::{Card, Frame, Intel, Regs};
use haiku_mk::{Arch, Kind, Manifest};

use crate::gpus::{self, Kern};
use crate::{blkdev, fb, pci};

/// Otto invii in volo (36 KB l'uno), anello, contesto e tabelle delle pagine, presi all'avvio.
pub const MANIFEST: Manifest = Manifest {
    name: "gpu-intel",
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    bytes: 512 << 10,
    queue_depth: 8,
    deps: &[Kind::Memory],
};

/// I registri, nella BAR 0.
struct Mmio(usize);

impl Regs for Mmio {
    fn r32(&self, at: u32) -> u32 {
        // SAFETY: il driver resta dentro la BAR, che è mappata.
        unsafe { read_volatile((self.0 + at as usize) as *const u32) }
    }
    fn w32(&mut self, at: u32, v: u32) {
        // SAFETY: come sopra.
        unsafe { write_volatile((self.0 + at as usize) as *mut u32, v) }
    }
    fn note(&self, line: Arguments) {
        kprintln!(&format!("[intel] {line}"));
    }
}

/// Accende le schede che il driver conosce e le consegna a `gpus`. Vero = almeno una lavora.
pub fn init() -> bool {
    let mut found = Vec::new();
    pci::scan(|d| {
        if d.vendor == 0x8086 && d.class == 3 {
            found.push(d);
        }
    });
    let mut up = false;
    for d in found {
        let cfg = |reg| pci::read(d.bus, d.dev, d.func, reg);
        let Some(name) = catalog::pci(0x8086, (cfg(0) >> 16) as u16).and_then(|f| f.chip) else { continue };
        let ((regs, bytes), (window, span)) = (pci::bar(d, 0), pci::bar(d, 2));
        if regs == 0 || !blkdev::reach(regs, bytes) {
            continue;
        }
        // Lo schermo del firmware è di questa scheda se cade nella sua finestra sulla memoria.
        let screen = fb::init().filter(|f| f.std32()).zip(fb::span()).and_then(|(f, (at, len))| {
            let at = at.checked_sub(window).filter(|at| at + len <= span)?;
            Some(Frame { at, pitch: f.pitch() as u32, w: f.w as u16, h: f.h as u16 })
        });
        // Memoria e bus master accesi.
        pci::write(d.bus, d.dev, d.func, 0x04, cfg(0x04) & 0xFFFF | 0x6);
        let card = Card { name, gmch: cfg(0x50), bar: bytes as u32, screen };
        match Intel::new(Kern, Mmio(regs as usize), &gpus::LINES, card) {
            Ok(g) => match gpus::add(Box::new(g)) {
                Ok(()) => up = true,
                Err((what, e)) => kprintln!(&format!("[intel] prova fallita: {what}, {e:?}")),
            },
            Err(Error::Unsupported) => {} // un'altra generazione
            Err(e) => kprintln!(&format!("[intel] {name}: errore {e:?}")),
        }
    }
    up
}
