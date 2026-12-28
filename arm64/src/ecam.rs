//! Il PCI di una macchina ARM64: la configurazione è in memoria (ECAM), dove dice il device tree (`board.rs`). Chi elenca le
//! schede è lo stesso `pci.rs` del kernel x86-64.
use haiku_tbolt::pci::Cfg;

/// Il registro di configurazione, se c'è un PCI e il bus ci sta.
fn at(bus: u8, dev: u8, func: u8, reg: u8) -> Option<*mut u32> {
    let (base, len) = crate::board::get().pci?.ecam;
    let off = (bus as u64) << 20 | (dev as u64 & 31) << 15 | (func as u64 & 7) << 12 | reg as u64 & 0xFC;
    (off < len).then_some((base + off) as *mut u32)
}

pub fn read(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
    // SAFETY: dentro la zona ECAM, mappata da `mmu::enable`.
    at(bus, dev, func, reg).map_or(!0, |p| unsafe { p.read_volatile() })
}

pub fn write(bus: u8, dev: u8, func: u8, reg: u8, v: u32) {
    if let Some(p) = at(bus, dev, func, reg) {
        // SAFETY: come sopra; la barriera fa arrivare la scrittura prima di ciò che ne dipende.
        unsafe {
            p.write_volatile(v);
            core::arch::asm!("dsb sy", options(nostack));
        }
    }
}

/// Dove il kernel vede `len` byte all'indirizzo `bus` del PCI: solo nelle finestre della scheda.
pub fn window(bus: u64, len: u64) -> Option<usize> {
    crate::board::get().pci?.mem.iter().find_map(|&(from, cpu, size)| {
        let off = bus.checked_sub(from)?;
        (off.checked_add(len)? <= size).then_some((cpu + off) as usize)
    })
}

struct Config;

impl Cfg for Config {
    fn read(&mut self, bdf: u16, reg: u8) -> u32 {
        read((bdf >> 8) as u8, (bdf >> 3) as u8, bdf as u8, reg)
    }
    fn write(&mut self, bdf: u16, reg: u8, v: u32) {
        write((bdf >> 8) as u8, (bdf >> 3) as u8, bdf as u8, reg, v);
    }
}

/// Dà gli indirizzi alle schede, se il firmware non l'ha fatto: sotto i 4 GB del bus. Sul core di avvio;
/// chiamarla di nuovo non cambia niente.
pub fn init() {
    let Some(p) = crate::board::get().pci else { return };
    if let Some(m) = p.mem.iter().find(|m| m.0 + m.2 <= 1 << 32) {
        let last = (p.ecam.1 >> 20).clamp(1, 256) - 1;
        // L'indirizzo zero vuol dire «nessuno».
        haiku_tbolt::pci::root(&mut Config, (m.0.max(0x10_0000), m.0 + m.2), last as u8);
    }
}
