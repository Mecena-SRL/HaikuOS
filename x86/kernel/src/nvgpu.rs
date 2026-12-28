//! Le schede NVIDIA Maxwell 2 e Pascal, dalla GTX 950 alla GTX 1080 Ti (docs/gpu-nvidia.md): microkernel di
//! risorsa `gpu-nvidia`. Qui solo PCI, registri e firmware; il driver è `haiku_gpudrv::nvidia`, e da lì in poi è
//! una scheda come le altre (`gpus.rs`). Mai provato su una scheda vera: QEMU non ne imita nessuna.

use alloc::{boxed::Box, format};
use core::cell::OnceCell;
use core::fmt::Arguments;
use core::ptr::{read_volatile, write_volatile};

use haiku_gpu::hal::Error;
use haiku_gpudrv::nvidia::{knows, sound, Card, Nvidia, Regs};
use haiku_mk::{Arch, Kind, Manifest};

use crate::gpus::{self, Kern};
use crate::{blkdev, fwbox, pci};

/// Otto invii in volo (64 KB l'uno) e la loro fila, presi all'avvio.
pub const MANIFEST: Manifest = Manifest {
    name: fwbox::NVIDIA,
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    bytes: 556 << 10,
    queue_depth: 8,
    deps: &[Kind::Memory],
};

/// Dove si vedono i registri (BAR 0), dove sta la finestra sulla memoria (BAR 1, coi byte), e la pagina
/// che ne è aperta.
struct Mmio {
    regs: usize,
    ram: (u64, u64),
    page: usize,
}

impl Regs for Mmio {
    fn r32(&self, at: u32) -> u32 {
        // SAFETY: il driver resta dentro i registri, che sono mappati.
        unsafe { read_volatile((self.regs + at as usize) as *const u32) }
    }
    fn w32(&mut self, at: u32, v: u32) {
        // SAFETY: come sopra.
        unsafe { write_volatile((self.regs + at as usize) as *mut u32, v) }
    }
    fn reach(&mut self, at: u64) -> bool {
        let seen = if at + 4096 <= self.ram.1 { blkdev::window(self.ram.0 + at, 4096) } else { None };
        self.page = seen.unwrap_or(0);
        seen.is_some()
    }
    fn peek(&self, at: u32) -> u32 {
        // SAFETY: il driver resta nella pagina che `reach` ha aperto.
        unsafe { read_volatile((self.page + at as usize) as *const u32) }
    }
    fn poke(&mut self, at: u32, v: u32) {
        // SAFETY: come sopra.
        unsafe { write_volatile((self.page + at as usize) as *mut u32, v) }
    }
    fn note(&self, line: Arguments) {
        kprintln!(&format!("[nvidia] {line}"));
    }
}

fn regs(d: pci::Dev) -> Option<usize> {
    let (at, bytes) = pci::bar(d, 0);
    blkdev::window(at, bytes).filter(|_| bytes >= 16 << 20)
}

/// Il primo registro, che dice che scheda è (`catalog::nvidia`): tutti uno se non risponde.
pub fn boot0(d: pci::Dev) -> u32 {
    // SAFETY: il primo dei registri, che sono mappati.
    regs(d).map_or(!0, |r| unsafe { read_volatile(r as *const u32) })
}

/// Accende le schede che il driver conosce e le consegna a `gpus`. Vero = almeno una lavora.
pub fn init() -> bool {
    gpus::each(0x10de, "nvidia", |d, name| {
        let (regs, ram) = (regs(d).ok_or(Error::Unsupported)?, pci::bar(d, 1));
        // I monitor suonano anche con schede che non calcolano.
        sound(&Kern, &mut Mmio { regs, ram, page: 0 });
        if !knows(name) {
            return Err(Error::Unsupported);
        }
        // Un archivio per generazione: `gp106/acr/bl.bin` sta in `gp.tar.lzma`. Ciò che il driver prende gli resta.
        let tar = OnceCell::new();
        let firmware = |file: &str| fwbox::find(tar.get_or_init(|| gpus::unpack(fwbox::NVIDIA, &file[..2])), file).map(|b| &*b.to_vec().leak());
        let card = Card { name, screen: gpus::screen(ram), firmware: &firmware };
        Ok(Box::new(Nvidia::new(Kern, Mmio { regs, ram, page: 0 }, &gpus::LINES, card)?))
    })
}
