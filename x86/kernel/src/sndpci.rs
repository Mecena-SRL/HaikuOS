//! Le schede audio sul PCI, uguali per i PC e per ARM64: Intel HDA e virtio-sound. Ciò che cambia fra le due macchine
//! (dove si vedono i registri, le schede in più) lo dà `sndhw`.
use alloc::{boxed::Box, format, vec::Vec};

use haiku_virtio::Caps;
use haudio::hal::Card;
use haudio::virtio::{self, Virtio, Way};

use crate::pci;
use crate::sndhw::{hda, other, regs, window};

/// Schede e loro configurazione PCI: dopo S3 va riscritta.
static mut CARDS: Vec<(pci::Dev, pci::Kept)> = Vec::new();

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
pub fn way(d: pci::Dev) -> Option<Way> {
    let mut cfg = [0; 256];
    for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&pci::read(d.bus, d.dev, d.func, 4 * i as u8).to_le_bytes());
    }
    let c = Caps::parse(&cfg).ok()?;
    let at = |c: haiku_virtio::Cap| window(pci::bar(d, Some(c.bar).filter(|n| *n < 6)?).0 + c.offset as u64, c.length as u64);
    Some(Way::Pci { common: at(c.common)?, bell: at(c.notify)?, step: c.notify_mult as usize, conf: at(c.device?)? })
}

/// I registri di un controller HDA. I portatili Intel dal 2018 si dichiarano 01 o 80 (hanno anche un DSP), ma il controller è lo stesso.
fn registers(d: pci::Dev) -> Option<u64> {
    let [lo, hi] = [0x10, 0x14].map(|r| pci::read(d.bus, d.dev, d.func, r));
    let ours = d.sub == 3 || d.vendor == 0x8086 && matches!(d.sub, 1 | 0x80);
    (ours && lo & 1 == 0).then(|| (lo & !15) as u64 | if lo & 6 == 4 { (hi as u64) << 32 } else { 0 })
}

fn card(d: pci::Dev) -> Option<Box<dyn Card>> {
    let reg = |r| pci::read(d.bus, d.dev, d.func, r);
    pci::write(d.bus, d.dev, d.func, 4, reg(4) & 0xFFFF | 0b111);
    if d.vendor == haiku_virtio::VENDOR && reg(0) >> 16 == virtio::PCI as u32 {
        return Some(Box::new(Virtio::new(regs(0), way(d)?)?));
    }
    let Some(at) = registers(d) else { return other(d) };
    let at = window(at, 0x4000)?;
    coherent(d);
    hda(d, at)
}

/// Le schede sul PCI. Dopo l'APIC, prima degli altri core (`window`).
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
        if registers(*d).is_some() {
            coherent(*d);
        }
    }
}
