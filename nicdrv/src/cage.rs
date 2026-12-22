//! Corazza dei driver di rete (docs/rete-architettura.md, docs/firmware-sandbox.md): tra il driver
//! e la scheda c'è un elenco chiuso di registri. Ogni registro ha un accesso permesso (sola lettura,
//! lettura e scrittura, solo certi valori o certi bit, indirizzo DMA dentro la zona concessa).
//! Un accesso fuori elenco non arriva alla scheda: si conta come guasto e, oltre la soglia, la
//! corazza si chiude (scritture scartate, letture a tutti 1 come una scheda assente). Il kernel lo
//! vede con `stopped` e lo passa al supervisore.
//!
//! Protegge da driver sbagliati o compromessi: niente scrittura della EEPROM o della flash della
//! scheda, niente DMA puntato fuori dalla zona del driver tramite i registri d'indirizzo. Gli
//! indirizzi scritti dentro i descrittori (in memoria) la corazza non li vede: lì serve l'IOMMU
//! (`x86/kernel/src/iommu.rs`), che limita la scheda alla stessa zona.

use crate::{Hw, W};

/// Cosa si può fare su un registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acc {
    /// Solo lettura.
    Ro,
    /// Lettura e scrittura libere.
    Rw,
    /// Scrittura solo di questi valori (comandi ammessi).
    Values(&'static [u32]),
    /// Scrittura solo dei bit nella maschera; gli altri devono essere 0.
    Bits(u32),
    /// Indirizzo DMA a 32 bit: tutto `[v, v+span)` dentro la zona concessa (0 = disattivato).
    Dma32 { span: u32 },
    /// Finestra Realtek sui registri interni (OCP): bit 31 = scrittura, registro (pari) nei bit
    /// 16-30, dato nei bit 0-15. Passano solo i registri interni di questo elenco, anche in lettura.
    Ocp(&'static [u16]),
    /// Metà alta di un indirizzo DMA a 64 bit: deve essere quella della zona concessa.
    DmaHi,
}

/// Un intervallo di registri `[off, off+len)` con lo stesso accesso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reg {
    pub off: u32,
    pub len: u32,
    pub acc: Acc,
}

pub const fn reg(off: u32, len: u32, acc: Acc) -> Reg {
    Reg { off, len, acc }
}

/// Elenco dei registri di un driver. Il primo intervallo che contiene l'accesso decide.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub name: &'static str,
    pub regs: &'static [Reg],
    /// Guasti tollerati prima di chiudere la corazza (0 = chiude al primo).
    pub max_faults: u32,
}

/// Un accesso rifiutato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub off: u32,
    pub w: W,
    pub write: bool,
    pub value: u32,
    /// Accesso alla zona DMA fuori dai suoi limiti (offset nella zona in `off`).
    pub dma: bool,
}

pub struct Cage<H: Hw> {
    hw: H,
    policy: Policy,
    faults: u32,
    last: Option<Fault>,
    stopped: bool,
}

impl<H: Hw> Cage<H> {
    pub fn new(hw: H, policy: Policy) -> Self {
        Cage { hw, policy, faults: 0, last: None, stopped: false }
    }
    pub fn faults(&self) -> u32 {
        self.faults
    }
    pub fn last_fault(&self) -> Option<Fault> {
        self.last
    }
    /// La corazza si è chiusa: il driver va fermato o riavviato.
    pub fn stopped(&self) -> bool {
        self.stopped
    }
    pub fn policy(&self) -> &Policy {
        &self.policy
    }
    /// La macchina vera, per il supervisore (non per il driver).
    pub fn inner(&mut self) -> &mut H {
        &mut self.hw
    }

    fn fault(&mut self, f: Fault) {
        self.faults = self.faults.saturating_add(1);
        self.last = Some(f);
        if self.faults > self.policy.max_faults {
            self.stopped = true;
        }
    }

    fn find(&self, w: W, off: u32) -> Option<Acc> {
        let end = off.checked_add(w.bytes())?;
        self.policy.regs.iter().find(|r| off >= r.off && end <= r.off.saturating_add(r.len)).map(|r| r.acc)
    }

    fn in_zone(&self, addr: u64, span: u64) -> bool {
        let base = self.hw.dma_base();
        let len = self.hw.dma_len() as u64;
        addr >= base && addr.checked_add(span).is_some_and(|e| e <= base + len)
    }

    fn write_ok(&self, acc: Acc, v: u32) -> bool {
        match acc {
            Acc::Ro => false,
            Acc::Rw => true,
            Acc::Values(vs) => vs.contains(&v),
            Acc::Bits(m) => v & !m == 0,
            Acc::Dma32 { span } => v == 0 || self.in_zone(v as u64, span as u64),
            Acc::Ocp(regs) => regs.contains(&((v >> 15) as u16 & 0xFFFE)),
            Acc::DmaHi => v == (self.hw.dma_base() >> 32) as u32,
        }
    }

    fn dma_ok(&self, off: usize, len: usize) -> bool {
        off.checked_add(len).is_some_and(|e| e <= self.hw.dma_len())
    }
}

impl<H: Hw> Hw for Cage<H> {
    fn read(&mut self, w: W, off: u32) -> u32 {
        if self.stopped {
            return u32::MAX;
        }
        if self.find(w, off).is_none() {
            self.fault(Fault { off, w, write: false, value: 0, dma: false });
            return u32::MAX;
        }
        self.hw.read(w, off)
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        if self.stopped {
            return;
        }
        match self.find(w, off) {
            Some(acc) if self.write_ok(acc, v) => self.hw.write(w, off, v),
            _ => self.fault(Fault { off, w, write: true, value: v, dma: false }),
        }
    }
    fn dma_base(&self) -> u64 {
        self.hw.dma_base()
    }
    fn dma_len(&self) -> usize {
        self.hw.dma_len()
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        if !self.stopped && self.dma_ok(off, out.len()) {
            self.hw.dma_read(off, out)
        } else {
            out.fill(0xFF);
            if !self.stopped {
                self.fault(Fault { off: off as u32, w: W::B8, write: false, value: out.len() as u32, dma: true });
            }
        }
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        if !self.stopped && self.dma_ok(off, data.len()) {
            self.hw.dma_write(off, data)
        } else if !self.stopped {
            self.fault(Fault { off: off as u32, w: W::B8, write: true, value: data.len() as u32, dma: true });
        }
    }
    fn now_us(&mut self) -> u64 {
        self.hw.now_us()
    }
}
