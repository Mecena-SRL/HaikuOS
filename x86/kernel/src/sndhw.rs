//! Le schede audio di un PC (PCI, porte di I/O) e ciò che `snd` chiede a questo kernel. Il suo gemello è
//! `arm64/src/sndhw.rs`.
use alloc::{boxed::Box, format, vec::Vec};

use haiku_gpu::host::{Dma, Host};
use haudio::ac97::Ac97;
use haudio::acp::{self, Acp};
use haudio::hal::{Card, Mem};
use haudio::hda::Hda;
use haudio::nhlt::Mics;
use haudio::sdw::Line;
use haudio::sof::{self, Kit};

use crate::gpus::Kern;
use crate::{acpi, fwbox, pci};

/// I registri delle schede: comuni col kernel a 32 bit.
#[path = "sndregs.rs"]
mod sndregs;
pub use sndregs::{regs, Regs};
pub use crate::apic::idle;
pub use crate::blkdev::window;
pub use crate::idt::{cpu, CPUS};
pub use crate::mem::heap_free;
pub use crate::sndpci::{cards, wake};
pub use crate::usbhid::sounds as late;
pub use crate::usersnd::{poll, tick};

/// Un core secondario dorme fino al prossimo interrupt: un lavoro, o il suo timer.
pub fn nap() {
    let _t = crate::misure::riposo();
    // SAFETY: interrupt accesi solo per l'attesa, come in `nic::net_loop`.
    unsafe { core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack)) };
}

pub fn dma(bytes: usize) -> Option<Mem> {
    Kern.dma(bytes).map(|d| Mem { at: d.at(), bus: d.bus, len: d.len() })
}

pub fn free(m: Mem) {
    // SAFETY: gli stessi valori dati da `dma`.
    Kern.free(unsafe { Dma::new(m.at, m.len, m.bus) });
}

/// Un controller HDA coi registri a `at`; nei portatili Intel recenti insieme al suo DSP.
pub fn hda(d: pci::Dev, at: usize) -> Option<Box<dyn Card>> {
    match kit(d) {
        Some(k) => sof::card(regs(at), k),
        None => Some(Box::new(Hda::new(regs(at))?)),
    }
}

/// Ciò che serve al DSP. `None`: non c'è, o non ha niente di suo (microfoni, chip su SoundWire), e allora resta spento.
fn kit(d: pci::Dev) -> Option<Kit> {
    let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
    let (gen, archive, file) = (d.vendor == 0x8086 && d.sub != 3).then(|| sof::chip(id))??;
    let mics = acpi::table(b"NHLT").and_then(|t| Mics::find(acpi::bytes(t)));
    let lines: Vec<Line> = crate::battery::soundwire().iter().filter_map(|(n, v)| Line::read(*n, |name| v.get(name).copied())).collect();
    if mics.is_none() && lines.is_empty() {
        return None;
    }
    let (bar, len) = pci::bar(d, 4);
    let dsp = regs(window(bar, len).filter(|_| len >= gen.span())?);
    let tar = fwbox::open(fwbox::SOF, archive).map_err(|e| kprintln!(&format!("[avviso] processore audio: {e}"))).ok()?;
    let pci = Box::new(move |r, off: u32, on| pci::write(d.bus, d.dev, d.func, r, pci::read(d.bus, d.dev, d.func, r) & !off | on));
    let dell = pci::read(d.bus, d.dev, d.func, 0x2C) as u16 == 0x1028;
    Some(Kit { gen, dsp, pci, firmware: fwbox::find(&tar, file)?.to_vec(), mics, lines, dell, log: |s| kprintln!(s) })
}

/// I microfoni attaccati al processore dei portatili AMD. Senza batteria non si chiede: un fisso non ne ha.
fn amd(d: pci::Dev) -> Option<Box<dyn Card>> {
    let said = crate::battery::amd_mics()?;
    let (bar, len) = pci::bar(d, 0);
    let at = window(bar, acp::SPAN as u64).filter(|_| len >= acp::SPAN as u64)?;
    Some(Box::new(Acp::new(regs(at), pci::read(d.bus, d.dev, d.func, 8) as u8, said)?))
}

/// Le schede che ci sono solo nei PC.
pub fn other(d: pci::Dev) -> Option<Box<dyn Card>> {
    let [lo, hi] = [0x10, 0x14].map(|r| pci::read(d.bus, d.dev, d.func, r));
    match d.sub {
        0x01 if d.vendor == 0x106B => crate::bce::sound(d),
        0x80 if (d.vendor, (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16) == (acp::VENDOR, acp::PCI) => amd(d),
        0x01 if lo & hi & 1 != 0 => Some(Box::new(Ac97::new(Box::new(Regs::Io(lo as u16 & !3, hi as u16 & !3)))?)),
        _ => None,
    }
}
