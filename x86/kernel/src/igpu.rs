//! Le GPU Intel, dentro i processori e sulle schede Arc (docs/gpu-intel.md): microkernel di risorsa `gpu-intel`. Qui
//! solo PCI e registri; il driver è `haiku_gpudrv::intel`, e da lì in poi è una scheda come le altre
//! (`gpus.rs`). Mai provato su una scheda vera: QEMU non ne imita nessuna.

use alloc::{boxed::Box, format};
use core::fmt::Arguments;
use core::ptr::{read_volatile, write_volatile};

use haiku_gpu::hal::Error;
use haiku_gpudrv::intel::{sound, Card, Intel, Panel, Regs};
use haiku_mk::{Arch, Kind, Manifest};

use crate::gpus::{self, Kern};
use crate::{blkdev, pci};

/// Otto invii in volo (36 KB l'uno), anello, contesto e tabelle delle pagine, presi all'avvio. In una Arc stanno
/// quasi tutti nella memoria della scheda.
pub const MANIFEST: Manifest = Manifest {
    name: "gpu-intel",
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    bytes: 512 << 10,
    queue_depth: 8,
    deps: &[Kind::Memory],
};

/// I registri, nella BAR 0, e la finestra sulla memoria della scheda, se ne ha (BAR 2, coi byte).
#[derive(Clone, Copy)]
pub struct Mmio(usize, (u64, u64));

impl Regs for Mmio {
    fn r32(&self, at: u32) -> u32 {
        // SAFETY: il driver resta dentro la BAR, che è mappata.
        unsafe { read_volatile((self.0 + at as usize) as *const u32) }
    }
    fn w32(&mut self, at: u32, v: u32) {
        // SAFETY: come sopra.
        unsafe { write_volatile((self.0 + at as usize) as *mut u32, v) }
    }
    fn reach(&mut self, at: u64, len: usize) -> Option<usize> {
        let (window, span) = self.1;
        if at + len as u64 <= span { blkdev::window(window + at, len as u64) } else { None }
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

/// Haswell e Broadwell hanno una scheda audio solo per i monitor (0:3.0): va al passo dell'orologio dello schermo, e
/// questi due numeri le dicono quanto è veloce. Restano anche quando il suo driver la fa ripartire.
fn beat(pace: [u16; 2]) {
    pci::scan(|d| {
        if (d.vendor, d.class, d.bus, d.dev) == (0x8086, 4, 0, 3) {
            pci::wake(d);
            let (at, bytes) = pci::bar(d, 0);
            if let Some(at) = blkdev::window(at, bytes) {
                // SAFETY: registri della scheda appena mappati, che nessuno usa ancora.
                unsafe { write_volatile((at + 0x100c) as *mut u16, pace[0]) };
                unsafe { write_volatile((at + 0x1010) as *mut u16, pace[1]) };
            }
        }
    });
}

/// Accende le schede che il driver conosce e le consegna a `gpus`. Vero = almeno una lavora.
pub fn init() -> bool {
    gpus::each(0x8086, "intel", |d, name| {
        let ((regs, bytes), ram) = (pci::bar(d, 0), pci::bar(d, 2));
        let io = Mmio(blkdev::window(regs, bytes).ok_or(Error::Unsupported)?, ram);
        pci::wake(d);
        let cfg = |at| pci::read(d.bus, d.dev, d.func, at);
        let card = Card { name, device: (cfg(0) >> 16) as u16, gmch: cfg(0x50), bar: bytes as u32, screen: gpus::screen(ram) };
        // Il chipset sta sempre lì, e dice come sono numerati i fili dei monitor.
        if let (_, Some(pace)) = sound(Kern, io, card, (pci::read(0, 0x1f, 0, 0) >> 16) as u16) {
            beat(pace);
        }
        *panel() = panel().take().or_else(|| Panel::find(Kern, io, card));
        Ok(Box::new(Intel::new(Kern, io, &gpus::LINES, card)?))
    })
}
