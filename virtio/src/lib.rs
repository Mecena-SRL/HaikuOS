//! Trasporto virtio 1.x su PCI moderno (docs/virtio-gpu.md), senza registri e senza heap.
//!
//! - capability PCI virtio (common, notify, isr, device) lette dallo spazio di configurazione;
//! - negoziazione delle feature (solo `VERSION_1` più quelle chieste);
//! - `queue`: virtqueue split a dimensione fissa, sopra una memoria astratta (`Mem`);
//! - `gpu`: codifica dei comandi virtio-gpu 2D e lettura delle risposte.
//!
//! I registri (BAR, porte PCI) restano nel kernel. Qui solo logica, testata sull'host.
#![cfg_attr(not(test), no_std)]

pub mod gpu;
pub mod net;
pub mod queue;
pub mod virgl;

pub use queue::{Mem, Queue, Seg};

/// Produttore PCI dei dispositivi virtio.
pub const VENDOR: u16 = 0x1AF4;
/// Dispositivo PCI moderno: 0x1040 + tipo virtio (16 = GPU).
pub const DEV_GPU: u16 = 0x1050;
/// Feature obbligatoria del trasporto moderno (bit 32).
pub const F_VERSION_1: u64 = 1 << 32;

/// Bit del registro di stato (virtio 1.x §2.1).
pub mod status {
    pub const ACK: u8 = 1;
    pub const DRIVER: u8 = 2;
    pub const DRIVER_OK: u8 = 4;
    pub const FEATURES_OK: u8 = 8;
    pub const NEEDS_RESET: u8 = 0x40;
    pub const FAILED: u8 = 0x80;
}

/// Offset nella struttura comune (virtio 1.x §4.1.4.3).
pub mod common {
    pub const DF_SELECT: usize = 0x00;
    pub const DF: usize = 0x04;
    pub const GF_SELECT: usize = 0x08;
    pub const GF: usize = 0x0C;
    pub const NUM_QUEUES: usize = 0x12;
    pub const STATUS: usize = 0x14;
    pub const Q_SELECT: usize = 0x16;
    pub const Q_SIZE: usize = 0x18;
    pub const Q_MSIX: usize = 0x1A;
    pub const Q_ENABLE: usize = 0x1C;
    pub const Q_NOTIFY_OFF: usize = 0x1E;
    pub const Q_DESC: usize = 0x20;
    pub const Q_DRIVER: usize = 0x28;
    pub const Q_DEVICE: usize = 0x30;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Mancano le capability common o notify.
    NoCaps,
    /// Il dispositivo non offre `VERSION_1` (solo legacy): non supportato.
    NoVersion1,
    /// Il dispositivo ha rifiutato le feature (FEATURES_OK non resta).
    Features,
    /// Dimensione della coda non valida (zero, non potenza di 2, oltre il massimo).
    QueueSize,
    /// Descrittori finiti.
    Full,
    /// Il dispositivo ha restituito un descrittore che non era in volo.
    BadUsed,
    /// Risposta corta o di tipo sbagliato (codice del dispositivo).
    Reply(u32),
    /// Nessuna risposta entro il budget di attesa.
    Timeout,
}

/// Finestra dentro una BAR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cap {
    pub bar: u8,
    pub offset: u32,
    pub length: u32,
}

/// Capability virtio trovate nello spazio di configurazione PCI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub common: Cap,
    pub notify: Cap,
    pub notify_mult: u32,
    pub isr: Option<Cap>,
    pub device: Option<Cap>,
    /// Il dispositivo offre MSI-X (capability 0x11). Usarlo richiede l'APIC: vedi il kernel.
    pub msix: bool,
}

impl Caps {
    /// Legge la lista delle capability dai 256 byte di configurazione. Per ogni tipo vale la
    /// prima trovata (virtio 1.x §4.1.4). Al massimo 48 passi: una lista circolare non blocca.
    pub fn parse(cfg: &[u8; 256]) -> Result<Caps, Error> {
        let rd = |o: usize| u32::from_le_bytes([cfg[o], cfg[o + 1], cfg[o + 2], cfg[o + 3]]);
        if cfg[6] & 0x10 == 0 {
            return Err(Error::NoCaps);
        }
        let (mut common, mut notify, mut c) = (None, None, Caps::default());
        let mut p = (cfg[0x34] & 0xFC) as usize;
        for _ in 0..48 {
            if p < 0x40 || p + 16 > 256 {
                break;
            }
            match cfg[p] {
                0x11 => c.msix = true,
                0x09 => {
                    let cap = Cap { bar: cfg[p + 4], offset: rd(p + 8), length: rd(p + 12) };
                    match cfg[p + 3] {
                        1 if common.is_none() => common = Some(cap),
                        2 if notify.is_none() && p + 20 <= 256 => {
                            notify = Some(cap);
                            c.notify_mult = rd(p + 16);
                        }
                        3 if c.isr.is_none() => c.isr = Some(cap),
                        4 if c.device.is_none() => c.device = Some(cap),
                        _ => {}
                    }
                }
                _ => {}
            }
            p = (cfg[p + 1] & 0xFC) as usize;
        }
        match (common, notify) {
            (Some(a), Some(b)) if a.length >= 0x38 && b.length >= 2 => Ok(Caps { common: a, notify: b, ..c }),
            _ => Err(Error::NoCaps),
        }
    }

    /// Offset (nella BAR di notify) del campanello di una coda.
    pub fn notify_at(&self, queue_notify_off: u16) -> u32 {
        self.notify.offset + queue_notify_off as u32 * self.notify_mult
    }
}

/// Feature accettate: `VERSION_1` più quelle volute che il dispositivo offre. Nient'altro.
pub fn negotiate(offered: u64, wanted: u64) -> Result<u64, Error> {
    if offered & F_VERSION_1 == 0 {
        return Err(Error::NoVersion1);
    }
    Ok(offered & (wanted | F_VERSION_1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spazio di configurazione come quello di QEMU virtio-gpu-pci: MSI-X, poi 5 capability virtio.
    pub fn qemu_cfg() -> [u8; 256] {
        let mut c = [0u8; 256];
        c[6] = 0x10;
        c[0x34] = 0x98;
        let mut put = |at: usize, next: u8, ty: u8, bar: u8, off: u32, len: u32| {
            c[at] = 0x09;
            c[at + 1] = next;
            c[at + 2] = if ty == 2 { 20 } else { 16 };
            c[at + 3] = ty;
            c[at + 4] = bar;
            c[at + 8..at + 12].copy_from_slice(&off.to_le_bytes());
            c[at + 12..at + 16].copy_from_slice(&len.to_le_bytes());
            if ty == 2 {
                c[at + 16..at + 20].copy_from_slice(&4u32.to_le_bytes());
            }
        };
        put(0x84, 0x74, 1, 4, 0x0000, 0x1000);
        put(0x74, 0x64, 3, 4, 0x1000, 0x1000);
        put(0x64, 0x50, 4, 4, 0x2000, 0x1000);
        put(0x50, 0x40, 2, 4, 0x3000, 0x1000);
        put(0x40, 0x00, 5, 0, 0, 4);
        c[0x98] = 0x11;
        c[0x99] = 0x84;
        c
    }

    #[test]
    fn capability_di_qemu() {
        let c = Caps::parse(&qemu_cfg()).unwrap();
        assert_eq!(c.common, Cap { bar: 4, offset: 0, length: 0x1000 });
        assert_eq!(c.notify.offset, 0x3000);
        assert_eq!(c.notify_at(3), 0x3000 + 12);
        assert_eq!(c.isr.unwrap().offset, 0x1000);
        assert_eq!(c.device.unwrap().offset, 0x2000);
        assert!(c.msix);
    }

    #[test]
    fn capability_mancanti_o_circolari() {
        let mut c = qemu_cfg();
        c[6] = 0;
        assert_eq!(Caps::parse(&c), Err(Error::NoCaps));
        let mut c = qemu_cfg();
        c[0x51] = 0x98; // notify punta di nuovo a MSI-X: lista circolare, senza common
        c[0x99] = 0x50;
        assert_eq!(Caps::parse(&c), Err(Error::NoCaps));
    }

    #[test]
    fn feature_solo_version_1() {
        assert_eq!(negotiate(0x3, 0x1), Err(Error::NoVersion1));
        assert_eq!(negotiate(F_VERSION_1 | 0b111, 0b100), Ok(F_VERSION_1 | 0b100));
        assert_eq!(negotiate(F_VERSION_1, 0b1), Ok(F_VERSION_1));
    }
}
