//! Le schede audio di un PC (PCI, porte di I/O) e ciò che `snd` chiede a questo kernel. Il suo gemello è
//! `arm64/src/sndhw.rs`.
use alloc::{boxed::Box, format, vec::Vec};

use haiku_gpu::host::{Dma, Host};
use haiku_virtio::Caps;
use haudio::ac97::{self, Ac97};
use haudio::hal::{Bus, Card, Mem};
use haudio::hda::Hda;
use haudio::virtio::{self, Virtio, Way};

use crate::gpus::Kern;
use crate::{blkdev, io, pci, timer};
pub use crate::apic::idle;
pub use crate::idt::{cpu, CPUS};
pub use crate::mem::heap_free;
pub use crate::usbhid::sounds as late;
pub use crate::usersnd::{poll, tick};

/// Schede e loro configurazione PCI: dopo S3 va riscritta.
static mut CARDS: Vec<(pci::Dev, pci::Kept)> = Vec::new();

/// Un core secondario dorme fino al prossimo interrupt: un lavoro, o il suo timer.
pub fn nap() {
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

// SAFETY dei blocchi qui sotto: BAR della scheda, verificata in `card`; `off` lo dà il suo driver.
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

/// La scheda legge e scrive la RAM passando dalle cache della CPU: niente copie vecchie nell'anello.
fn coherent(d: pci::Dev) {
    let edit = |reg: u8, clear: u32, set: u32| pci::write(d.bus, d.dev, d.func, reg, pci::read(d.bus, d.dev, d.func, reg) & !clear | set);
    let mut cap = pci::read(d.bus, d.dev, d.func, 0x34) as u8 & 0xFC;
    for _ in 0..48 {
        let head = if cap == 0 { break } else { pci::read(d.bus, d.dev, d.func, cap) };
        if head as u8 == 0x10 {
            edit(cap + 8, 1 << 11 | 0xF << 16, 0); // PCI Express: "no snoop" spento, stati intatti
        }
        cap = (head >> 8) as u8 & 0xFC;
    }
    // Le parti fuori standard: classe di traffico (Intel), snoop (chipset AMD, NVIDIA).
    match d.vendor {
        0x8086 => edit(0x44, 7, 0),
        0x1002 | 0x1022 if d.func != 1 => edit(0x40, 7 << 16, 2 << 16),
        0x10DE => edit(0x4C, 0, 0xF << 16),
        _ => {}
    }
}

/// I registri di una scheda virtio, ognuno dov'è davvero.
fn way(d: pci::Dev) -> Option<Way> {
    let mut cfg = [0; 256];
    for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&pci::read(d.bus, d.dev, d.func, 4 * i as u8).to_le_bytes());
    }
    let c = Caps::parse(&cfg).ok()?;
    let at = |c: haiku_virtio::Cap| blkdev::window(pci::bar(d, Some(c.bar).filter(|n| *n < 6)?).0 + c.offset as u64, c.length as u64);
    Some(Way::Pci { common: at(c.common)?, bell: at(c.notify)?, step: c.notify_mult as usize, conf: at(c.device?)? })
}

fn card(d: pci::Dev) -> Option<Box<dyn Card>> {
    let bar = |r| pci::read(d.bus, d.dev, d.func, r);
    let (lo, hi) = (bar(0x10), bar(0x14));
    pci::write(d.bus, d.dev, d.func, 4, bar(4) & 0xFFFF | 0b111);
    match d.sub {
        _ if d.vendor == haiku_virtio::VENDOR && bar(0) >> 16 == virtio::PCI as u32 => Some(Box::new(Virtio::new(Box::new(Regs::Mem(0)), way(d)?)?)),
        0x01 if d.vendor == 0x106B => crate::bce::sound(d),
        // I portatili Intel dal 2018 si dichiarano 01 (hanno anche un DSP), ma il controller è lo stesso.
        0x03 | 0x01 if lo & 1 == 0 && (d.sub == 3 || d.vendor == 0x8086) => {
            let at = (lo & !15) as u64 | if lo & 6 == 4 { (hi as u64) << 32 } else { 0 };
            let at = blkdev::window(at, 0x4000)?;
            coherent(d);
            Some(Box::new(Hda::new(Box::new(Regs::Mem(at)))?))
        }
        0x01 if lo & hi & 1 != 0 => Some(Box::new(Ac97::new(Box::new(Regs::Io(lo as u16 & !3, hi as u16 & !3)))?)),
        _ => None,
    }
}

/// Le schede sul PCI. Dopo l'APIC, prima degli altri core (`blkdev::window`).
pub fn cards(mut add: impl FnMut(Box<dyn Card>)) {
    let mut found = Vec::new();
    pci::scan(|d| if d.class == 4 { found.push(d) });
    for d in found {
        let Some(c) = card(d) else {
            let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
            let what = haudio::catalog::card(d.vendor, id).unwrap_or("sconosciuta");
            kprintln!(&format!("[avviso] scheda audio {:04x}:{id:04x} senza driver o muta: {what}", d.vendor));
            continue;
        };
        add(c);
        // SAFETY: solo qui e in `wake`, sul core 0.
        unsafe { (*core::ptr::addr_of_mut!(CARDS)).push((d, pci::save(d))) };
    }
}

/// Dopo S3: le schede riprendono il loro posto sul PCI.
pub fn wake() {
    // SAFETY: core 0, come `cards`.
    for (d, r) in unsafe { &*core::ptr::addr_of!(CARDS) } {
        pci::restore(*d, *r);
        if d.sub == 3 {
            coherent(*d);
        }
    }
}
