//! La grafica dentro i processori Intel (docs/gpu-intel.md): microkernel di risorsa `gpu-intel`. Qui
//! solo PCI e registri; il driver è `haiku_gpudrv::intel`, e da lì in poi è una scheda come le altre
//! (`gpus.rs`). Mai provato su una scheda vera: QEMU non ne imita nessuna.

use alloc::{boxed::Box, format};
use core::fmt::Arguments;
use core::ptr::{read_volatile, write_volatile};

use haiku_gpu::hal::Error;
use haiku_gpudrv::intel::{Card, Intel, Panel, Regs};
use haiku_mk::{Arch, Kind, Manifest};

use crate::gpus::{self, Kern};
use crate::{blkdev, pci};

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
pub struct Mmio(usize);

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

/// Lo schermo del portatile, da spegnere prima di S3 e riaccendere dopo. Nessuno, se non lo si sa fare.
pub fn panel() -> &'static mut Option<Panel<Kern, Mmio>> {
    static mut PANEL: Option<Panel<Kern, Mmio>> = None;
    // SAFETY: lo tocca solo il core di avvio, all'accensione e intorno a S3.
    unsafe { &mut *core::ptr::addr_of_mut!(PANEL) }
}

/// Accende le schede che il driver conosce e le consegna a `gpus`. Vero = almeno una lavora.
pub fn init() -> bool {
    gpus::each(0x8086, "intel", |d, name| {
        let (regs, bytes) = pci::bar(d, 0);
        let regs = blkdev::window(regs, bytes).ok_or(Error::Unsupported)?;
        pci::wake(d);
        let cfg = |at| pci::read(d.bus, d.dev, d.func, at);
        let card = Card { name, device: (cfg(0) >> 16) as u16, gmch: cfg(0x50), bar: bytes as u32, screen: gpus::screen(pci::bar(d, 2)) };
        *panel() = panel().take().or_else(|| Panel::find(Kern, Mmio(regs), card));
        Ok(Box::new(Intel::new(Kern, Mmio(regs), &gpus::LINES, card)?))
    })
}
