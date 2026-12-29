//! Il gestore della macchina virtuale: carica Linux e finge il poco hardware che gli serve (PIC, PIT,
//! seriale, CMOS). Senza `unsafe` e senza kernel: si prova sul PC (`cargo test`).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod abi;
pub mod carica;
pub mod disp;
pub mod iso;
pub mod rete;
pub mod virtio;

use abi::*;

/// L'immagine che l'ospite vede come disco.
pub trait Disco {
    /// Riempie `buf` da `da`; falso se esce dall'immagine.
    fn leggi(&mut self, da: u64, buf: &mut [u8]) -> bool;
    fn lungo(&self) -> u64;
}

impl Disco for &[u8] {
    fn leggi(&mut self, da: u64, buf: &mut [u8]) -> bool {
        let pezzo = usize::try_from(da).ok().and_then(|a| self.get(a..a.checked_add(buf.len())?));
        pezzo.map(|p| buf.copy_from_slice(p)).is_some()
    }
    fn lungo(&self) -> u64 {
        self.len() as u64
    }
}

/// Ciò che il gestore chiede a chi lo ospita.
pub trait Casa {
    fn ora_us(&mut self) -> u64;
    /// Un byte uscito dalla seriale dell'ospite.
    fn scrive(&mut self, b: u8);
    /// CPUID della macchina vera.
    fn cpuid(&mut self, foglia: u32, sotto: u32) -> [u32; 4];
    /// Un pacchetto ethernet uscito dalla scheda di rete dell'ospite.
    fn trasmesso(&mut self, _pacchetto: &[u8]) {}
}

pub struct Macchina {
    pub d: disp::Dispositivi,
    pub blocco: virtio::Blocco,
    pub scheda: virtio::Scheda,
}

impl Macchina {
    pub const fn new() -> Self {
        Self { d: disp::Dispositivi::new(), blocco: virtio::Blocco::new(), scheda: virtio::Scheda::new() }
    }

    /// Prima di rientrare nell'ospite: consegna l'interruzione più urgente, se si può.
    pub fn prepara(&mut self, s: &mut Stato, casa: &mut impl Casa) {
        self.d.tempo(casa.ora_us());
        (s.inietta, s.vuole) = (0, 0);
        if self.d.pic.pronta().is_some() {
            if s.accetta != 0 {
                s.inietta = 1 << 31 | u32::from(self.d.pic.prendi());
                s.accetta = 0;
            } else {
                s.vuole = 1;
            }
        }
    }

    /// Serve l'uscita. `Some` = il giro finisce (`ANCORA`, `FERMO` o `SPENTO`).
    pub fn esce(&mut self, s: &mut Stato, casa: &mut impl Casa, ram: &mut [u8], disco: &mut dyn Disco) -> Option<u64> {
        match s.uscita {
            U_KERNEL => {}
            U_IO => {
                let (porta, n, entra) = (s.info as u16, (s.info >> 16) as u8, s.info >> 24 & 1 != 0);
                let maschera = u64::MAX >> (64 - 8 * u32::from(n.clamp(1, 4)));
                if entra {
                    let v = self.blocco.porta_leggi(porta, disco.lungo() / 512).or_else(|| self.scheda.porta_leggi(porta));
                    let v = v.unwrap_or_else(|| self.d.leggi(porta, casa.ora_us()));
                    let v = u64::from(v) & maschera;
                    // A 32 bit si azzera la metà alta, a 8 e 16 no.
                    s.r[RAX] = if n == 4 { v } else { s.r[RAX] & !maschera | v };
                } else {
                    let v = (s.r[RAX] & maschera) as u32;
                    if let Some(irq) = self.blocco.porta_scrivi(porta, v, ram, disco) {
                        self.d.pic.alza(irq);
                    }
                    if self.scheda.porta_scrivi(porta, v) {
                        if let Some(irq) = self.scheda.trasmessi(ram, |p| casa.trasmesso(p)) {
                            self.d.pic.alza(irq);
                        }
                    }
                    if let Some(b) = self.d.scrivi(porta, v, casa.ora_us()) {
                        casa.scrive(b);
                    }
                    // Riavvio dalla tastiera (`reboot=k`).
                    if porta == 0x64 && v & 0xFF == 0xFE {
                        return Some(SPENTO);
                    }
                }
                s.rip += s.lunga;
            }
            U_CPUID => {
                let (f, sotto) = (s.r[RAX] as u32, s.r[RCX] as u32);
                let v = cpuid(f, casa.cpuid(f, sotto));
                (s.r[RAX], s.r[RBX], s.r[RCX], s.r[RDX]) = (v[0].into(), v[1].into(), v[2].into(), v[3].into());
                s.rip += s.lunga;
            }
            U_MSR => {
                msr(s);
                s.rip += s.lunga;
            }
            U_HLT => {
                s.rip += s.lunga;
                self.d.tempo(casa.ora_us());
                if self.d.pic.pronta().is_none() {
                    return Some(if s.rflags & 1 << 9 == 0 { SPENTO } else { FERMO });
                }
            }
            _ => return Some(SPENTO),
        }
        None
    }
}

impl Default for Macchina {
    fn default() -> Self {
        Self::new()
    }
}

/// Cosa l'ospite sa del processore: niente virtualizzazione, APIC, AVX, XSAVE, MONITOR.
fn cpuid(foglia: u32, mut v: [u32; 4]) -> [u32; 4] {
    let [a, b, c, d] = &mut v;
    match foglia {
        1 => {
            *b &= 0x00FF_FFFF;
            // MONITOR, VMX, PCID, x2APIC, scadenza TSC, XSAVE, OSXSAVE, AVX, F16C; poi «sono in una VM».
            *c &= !(1 << 3 | 1 << 5 | 1 << 17 | 1 << 21 | 1 << 24 | 1 << 26 | 1 << 27 | 1 << 28 | 1 << 29);
            *c |= 1 << 31;
            *d &= !(1 << 9 | 1 << 12 | 1 << 28);
        }
        // AVX2, AVX-512, INVPCID e il resto che vuole XSAVE o MSR nostri.
        7 => (*b, *c, *d) = (*b & (1 | 1 << 3 | 1 << 8 | 1 << 9 | 1 << 18 | 1 << 19 | 1 << 20), 0, 0),
        6 | 0xA | 0xD => (*a, *b, *c, *d) = (0, 0, 0, 0),
        0x8000_0001 => *c &= !(1 << 2 | 1 << 12),
        0x8000_000A => (*a, *b, *c, *d) = (0, 0, 0, 0),
        _ => {}
    }
    v
}

/// Gli MSR che non passano diritti: quelli che contano stanno in `Stato`, gli altri valgono zero.
fn msr(s: &mut Stato) {
    const EFER: u32 = 0xC000_0080;
    const PAT: u32 = 0x277;
    const APIC_BASE: u32 = 0x1B;
    let n = s.r[RCX] as u32;
    let v = s.r[RDX] << 32 | s.r[RAX] & 0xFFFF_FFFF;
    if s.info != 0 {
        match n {
            EFER => s.efer = v & (1 | 1 << 8 | 1 << 10 | 1 << 11),
            PAT => s.pat = v,
            _ => {}
        }
    } else {
        let v = match n {
            EFER => s.efer,
            PAT => s.pat,
            APIC_BASE => 0xFEE0_0100,
            _ => 0,
        };
        (s.r[RAX], s.r[RDX]) = (v & 0xFFFF_FFFF, v >> 32);
    }
}

#[cfg(test)]
mod prove;
