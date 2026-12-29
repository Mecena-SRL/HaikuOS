//! Le schede audio di un PC (PCI, porte di I/O) e ciò che `snd` chiede a questo kernel. Il suo gemello è
//! `arm64/src/sndhw.rs`.
use alloc::{boxed::Box, format, vec::Vec};

use haiku_gpu::host::{Dma, Host};
use haudio::ac97::{self, Ac97};
use haudio::hal::{Bus, Card, Mem};
use haudio::hda::Hda;
use haudio::nhlt::Mics;
use haudio::sdw::Line;
use haudio::sof::{self, Kit};

use crate::gpus::Kern;
use crate::{acpi, fwbox, io, pci, timer};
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

/// I registri di una scheda: in memoria, o porte di I/O (mixer e controller dell'AC97).
enum Regs {
    Mem(usize),
    Io(u16, u16),
}

impl Regs {
    fn port(a: u16, m: u16, off: usize) -> u16 {
        if off < ac97::CTL { a + off as u16 } else { m + (off - ac97::CTL) as u16 }
    }
}

// SAFETY dei blocchi qui sotto: BAR della scheda, verificata in `sndpci`; `off` lo dà il suo driver.
impl Bus for Regs {
    fn read(&self, off: usize, size: u8) -> u32 {
        unsafe {
            match (self, size) {
                (Regs::Mem(b), 1) => ((b + off) as *const u8).read_volatile() as u32,
                (Regs::Mem(b), 2) => ((b + off) as *const u16).read_volatile() as u32,
                (Regs::Mem(b), _) => ((b + off) as *const u32).read_volatile(),
                (&Regs::Io(a, m), 1) => io::inb(Self::port(a, m, off)) as u32,
                (&Regs::Io(a, m), 2) => io::inw(Self::port(a, m, off)) as u32,
                (&Regs::Io(a, m), _) => io::inl(Self::port(a, m, off)),
            }
        }
    }

    fn write(&self, off: usize, size: u8, v: u32) {
        unsafe {
            match (self, size) {
                (Regs::Mem(b), 1) => ((b + off) as *mut u8).write_volatile(v as u8),
                (Regs::Mem(b), 2) => ((b + off) as *mut u16).write_volatile(v as u16),
                (Regs::Mem(b), _) => ((b + off) as *mut u32).write_volatile(v),
                (&Regs::Io(a, m), 1) => io::outb(Self::port(a, m, off), v as u8),
                (&Regs::Io(a, m), 2) => io::outw(Self::port(a, m, off), v as u16),
                (&Regs::Io(a, m), _) => io::outl(Self::port(a, m, off), v),
            }
        }
    }

    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        dma(bytes)
    }

    fn free(&mut self, m: Mem) {
        free(m);
    }

    fn now_us(&self) -> u64 {
        timer::now_us()
    }
}

pub fn dma(bytes: usize) -> Option<Mem> {
    Kern.dma(bytes).map(|d| Mem { at: d.at(), bus: d.bus, len: d.len() })
}

pub fn free(m: Mem) {
    // SAFETY: gli stessi valori dati da `dma`.
    Kern.free(unsafe { Dma::new(m.at, m.len, m.bus) });
}

/// I registri di una scheda in memoria.
pub fn regs(at: usize) -> Box<dyn Bus> {
    Box::new(Regs::Mem(at))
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

/// Le schede che ci sono solo nei PC.
pub fn other(d: pci::Dev) -> Option<Box<dyn Card>> {
    let [lo, hi] = [0x10, 0x14].map(|r| pci::read(d.bus, d.dev, d.func, r));
    match d.sub {
        0x01 if d.vendor == 0x106B => crate::bce::sound(d),
        0x01 if lo & hi & 1 != 0 => Some(Box::new(Ac97::new(Box::new(Regs::Io(lo as u16 & !3, hi as u16 & !3)))?)),
        _ => None,
    }
}
