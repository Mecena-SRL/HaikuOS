//! PCI Express senza I/O: enumerazione di bus, bridge e funzioni, capability, collegamento,
//! MSI/MSI-X, slot con hotplug nativo, BAR e politica del DMA per i dispositivi esterni.
//! Il kernel fornisce l'accesso allo spazio di configurazione (`Config`): porte legacy o ECAM.
//! Documento: docs/thunderbolt-usb4.md.
#![cfg_attr(not(test), no_std)]

pub mod bar;
pub mod caps;
pub mod dma;
pub mod enumerate;
pub mod express;
pub mod hotplug;
pub mod msi;

/// Indirizzo di una funzione: bus, dispositivo (0..32), funzione (0..8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Bdf {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
}

impl Bdf {
    pub const fn new(bus: u8, dev: u8, func: u8) -> Self {
        Bdf { bus, dev: dev & 31, func: func & 7 }
    }
    /// Identificatore a 16 bit (requester id): bus << 8 | dev << 3 | func. Lo usano IOMMU e AER.
    pub const fn rid(self) -> u16 {
        (self.bus as u16) << 8 | (self.dev as u16) << 3 | self.func as u16
    }
    pub const fn from_rid(r: u16) -> Self {
        Bdf { bus: (r >> 8) as u8, dev: (r >> 3) as u8 & 31, func: r as u8 & 7 }
    }
    /// Scostamento nella finestra ECAM (4 KB per funzione, 1 MB per bus).
    pub const fn ecam_offset(self, reg: u16) -> usize {
        (self.bus as usize) << 20 | (self.dev as usize) << 15 | (self.func as usize) << 12 | (reg as usize & 0xFFF)
    }
}

/// Spazio di configurazione. `reg` è lo scostamento nei 4 KB della funzione (256 byte con le porte
/// legacy: oltre, chi implementa restituisce 0xFFFF_FFFF). Le scritture a 16 bit servono perché
/// alcuni registri (Status, Slot Status) hanno bit che si cancellano scrivendo 1: una
/// lettura-modifica-scrittura a 32 bit li cancellerebbe per sbaglio.
pub trait Config {
    fn read32(&mut self, f: Bdf, reg: u16) -> u32;
    fn write32(&mut self, f: Bdf, reg: u16, v: u32);
    fn write16(&mut self, f: Bdf, reg: u16, v: u16);
    /// Vero se lo spazio esteso (0x100..0x1000) è leggibile (ECAM).
    fn extended(&self) -> bool;
    fn read16(&mut self, f: Bdf, reg: u16) -> u16 {
        (self.read32(f, reg & !3) >> ((reg & 2) * 8)) as u16
    }
    fn read8(&mut self, f: Bdf, reg: u16) -> u8 {
        (self.read32(f, reg & !3) >> ((reg & 3) * 8)) as u8
    }
}

/// Registri dell'intestazione comune.
pub mod reg {
    pub const VENDOR: u16 = 0x00;
    pub const COMMAND: u16 = 0x04;
    pub const STATUS: u16 = 0x06;
    pub const CLASS: u16 = 0x08;
    pub const HEADER: u16 = 0x0E;
    pub const BAR0: u16 = 0x10;
    /// Bridge (tipo 1): bus primario, secondario, subordinato.
    pub const BUSES: u16 = 0x18;
    pub const MEM_WINDOW: u16 = 0x20;
    pub const PREF_WINDOW: u16 = 0x24;
    pub const PREF_BASE_HI: u16 = 0x28;
    pub const PREF_LIMIT_HI: u16 = 0x2C;
    pub const CAP_PTR: u16 = 0x34;
    pub const BRIDGE_CONTROL: u16 = 0x3E;
    /// Command: decodifica I/O, decodifica memoria, bus master, INTx spento.
    pub const CMD_IO: u16 = 1;
    pub const CMD_MEM: u16 = 2;
    pub const CMD_MASTER: u16 = 4;
    pub const CMD_INTX_OFF: u16 = 1 << 10;
    /// Status: lista delle capability presente.
    pub const STATUS_CAPS: u16 = 1 << 4;
}

#[cfg(test)]
pub(crate) mod fake {
    //! Spazio di configurazione finto per i test: 4 KB per funzione, assente = 0xFF.
    use super::*;
    use std::collections::BTreeMap;

    pub struct Fake {
        pub fns: BTreeMap<Bdf, Vec<u8>>,
        pub ext: bool,
        /// Byte da trattare come "scrivere 1 cancella" (indirizzo assoluto nella funzione).
        pub rw1c: Vec<(Bdf, u16, u16)>,
    }

    impl Fake {
        pub fn new() -> Self {
            Fake { fns: BTreeMap::new(), ext: true, rw1c: Vec::new() }
        }
        pub fn add(&mut self, f: Bdf, vendor: u16, device: u16, class: u32, header: u8) -> &mut Vec<u8> {
            let mut b = vec![0u8; 4096];
            b[0..2].copy_from_slice(&vendor.to_le_bytes());
            b[2..4].copy_from_slice(&device.to_le_bytes());
            b[8..12].copy_from_slice(&(class << 8).to_le_bytes());
            b[0x0E] = header;
            self.fns.insert(f, b);
            self.fns.get_mut(&f).unwrap()
        }
        pub fn set16(&mut self, f: Bdf, reg: u16, v: u16) {
            self.fns.get_mut(&f).unwrap()[reg as usize..reg as usize + 2].copy_from_slice(&v.to_le_bytes());
        }
        pub fn set32(&mut self, f: Bdf, reg: u16, v: u32) {
            self.fns.get_mut(&f).unwrap()[reg as usize..reg as usize + 4].copy_from_slice(&v.to_le_bytes());
        }
        /// Bridge da `bus` a `sec..=sub`.
        pub fn bridge(&mut self, f: Bdf, sec: u8, sub: u8) {
            self.add(f, 0x8086, 0x1234, 0x06_04_00, 1);
            self.set32(f, reg::BUSES, (sub as u32) << 16 | (sec as u32) << 8 | f.bus as u32);
        }
    }

    impl Config for Fake {
        fn read32(&mut self, f: Bdf, reg: u16) -> u32 {
            if reg >= 0x100 && !self.ext {
                return u32::MAX;
            }
            match self.fns.get(&f) {
                Some(b) => {
                    let r = reg as usize & 0xFFC;
                    u32::from_le_bytes([b[r], b[r + 1], b[r + 2], b[r + 3]])
                }
                None => u32::MAX,
            }
        }
        fn write32(&mut self, f: Bdf, reg: u16, v: u32) {
            self.write16(f, reg, v as u16);
            self.write16(f, reg + 2, (v >> 16) as u16);
        }
        fn write16(&mut self, f: Bdf, reg: u16, v: u16) {
            let mask = self.rw1c.iter().find(|r| r.0 == f && r.1 == reg).map_or(0, |r| r.2);
            if let Some(b) = self.fns.get_mut(&f) {
                let r = reg as usize;
                let old = u16::from_le_bytes([b[r], b[r + 1]]);
                let new = (v & !mask) | (old & mask & !v);
                b[r..r + 2].copy_from_slice(&new.to_le_bytes());
            }
        }
        fn extended(&self) -> bool {
            self.ext
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bdf_rid_ed_ecam() {
        let f = Bdf::new(3, 0x1F, 7);
        assert_eq!(f.rid(), 0x03FF);
        assert_eq!(Bdf::from_rid(0x03FF), f);
        assert_eq!(Bdf::new(1, 2, 3).ecam_offset(0x104), 1 << 20 | 2 << 15 | 3 << 12 | 0x104);
    }
}
