//! Il disco virtuale: virtio-blk su PCI «legacy», tutto a porte, in sola lettura. Con lui il ponte PCI che
//! Linux vuole vedere per credere al bus.
use crate::Disco;

/// Porte del disco (la sua BAR, fissa) e interruzione.
pub const BASE: u16 = 0xC000;
const IRQ: u8 = 11;
const CODA: u16 = 128;

#[derive(Default)]
pub struct Blocco {
    scelto: u32,
    bar: u32,
    feature: u32,
    pfn: u32,
    stato: u8,
    isr: u8,
    /// Richieste già servite (indice nell'anello `avail`).
    fatte: u16,
}

fn leggi<const N: usize>(ram: &[u8], a: u64) -> Option<[u8; N]> {
    ram.get(usize::try_from(a).ok()?..)?.get(..N)?.try_into().ok()
}

fn metti(ram: &mut [u8], a: u64, v: &[u8]) -> Option<()> {
    ram.get_mut(usize::try_from(a).ok()?..)?.get_mut(..v.len())?.copy_from_slice(v);
    Some(())
}

impl Blocco {
    pub const fn new() -> Self {
        Self { scelto: 0, bar: BASE as u32, feature: 0, pfn: 0, stato: 0, isr: 0, fatte: 0 }
    }

    /// Spazio di configurazione: 00:00.0 il ponte, 00:01.0 il disco.
    fn config(&self) -> u32 {
        let (bus_dev, reg) = (self.scelto >> 8 & 0xFFFF, self.scelto & 0xFC);
        match (bus_dev, reg) {
            (0, 0) => 0x1237_8086,
            (0, 8) => 0x0600_0000,
            (8, 0) => 0x1001_1AF4,
            (8, 4) => 1,
            (8, 8) => 0x0100_0000,
            (8, 0x10) => self.bar | 1,
            (8, 0x2C) => 0x0002_1AF4,
            (8, 0x3C) => 0x100 | u32::from(IRQ),
            (0 | 8, _) => 0,
            _ => u32::MAX,
        }
    }

    /// Lettura di `n` byte da una porta di PCI o del disco; `None` = non è sua.
    pub fn porta_leggi(&mut self, porta: u16, settori: u64) -> Option<u32> {
        match porta {
            0xCF8 => Some(self.scelto),
            0xCFC..=0xCFF => Some(self.config() >> (8 * (porta & 3))),
            _ => {
                let r = porta.checked_sub(BASE).filter(|&r| r < 64)?;
                Some(match r {
                    0 => 1 << 5, // VIRTIO_BLK_F_RO
                    4 => self.feature,
                    8 => self.pfn,
                    12 => u32::from(CODA),
                    18 => u32::from(self.stato),
                    19 => u32::from(core::mem::take(&mut self.isr)),
                    20..=27 => (settori >> (8 * (r - 20))) as u32,
                    _ => 0,
                })
            }
        }
    }

    /// Scrittura. Torna l'interruzione da alzare, se il disco ha finito qualcosa.
    pub fn porta_scrivi(&mut self, porta: u16, v: u32, ram: &mut [u8], disco: &mut dyn Disco) -> Option<u8> {
        match porta {
            0xCF8 => self.scelto = v,
            // Solo la BAR si scrive: Linux ci prova tutti uno per sapere quanto è grande.
            0xCFC if self.scelto & 0xFFFF == 0x0810 => self.bar = v & !63 & 0xFFFF,
            _ => match porta.checked_sub(BASE)? {
                4 => self.feature = v,
                8 => self.pfn = v,
                16 => return self.servi(ram, disco),
                18 => {
                    self.stato = v as u8;
                    if self.stato == 0 {
                        (self.pfn, self.isr, self.fatte) = (0, 0, 0);
                    }
                }
                _ => {}
            },
        }
        None
    }

    /// Serve le richieste in coda. Indirizzi fuori dalla memoria dell'ospite: la coda si ferma.
    fn servi(&mut self, ram: &mut [u8], disco: &mut dyn Disco) -> Option<u8> {
        if self.pfn == 0 {
            return None;
        }
        let desc = u64::from(self.pfn) << 12;
        let avail = desc + 16 * u64::from(CODA);
        let used = (avail + 4 + 2 * u64::from(CODA) + 2).next_multiple_of(4096);
        let mut finite = false;
        while self.fatte != u16::from_le_bytes(leggi(ram, avail + 2)?) {
            let testa = u16::from_le_bytes(leggi(ram, avail + 4 + 2 * u64::from(self.fatte % CODA))?) % CODA;
            let (mut i, mut scritti, mut sbagliato) = (testa, 0u32, false);
            let (mut tipo, mut settore) = (0, 0u64);
            for giro in 0..CODA {
                let d: [u8; 16] = leggi(ram, desc + 16 * u64::from(i))?;
                let a = u64::from_le_bytes(d[..8].try_into().ok()?);
                let n = u32::from_le_bytes(d[8..12].try_into().ok()?);
                let segue = d[12] & 1 != 0;
                if giro == 0 {
                    let h: [u8; 16] = leggi(ram, a)?;
                    tipo = u32::from_le_bytes(h[..4].try_into().ok()?);
                    settore = u64::from_le_bytes(h[8..].try_into().ok()?);
                } else if segue {
                    // Dati: si legge (0); il nome del disco (8) resta vuoto, il resto non si può.
                    let buf = ram.get_mut(usize::try_from(a).ok()?..)?.get_mut(..n as usize)?;
                    match tipo {
                        0 => {
                            sbagliato |= !settore.checked_mul(512).is_some_and(|o| disco.leggi(o, buf));
                            settore += u64::from(n / 512);
                        }
                        8 => buf.fill(0),
                        _ => sbagliato = true,
                    }
                    scritti = scritti.wrapping_add(n);
                } else {
                    // L'ultimo è il byte d'esito.
                    metti(ram, a, &[u8::from(sbagliato || tipo != 0 && tipo != 8)])?;
                    scritti = scritti.wrapping_add(1);
                }
                if !segue {
                    break;
                }
                i = u16::from_le_bytes([d[14], d[15]]) % CODA;
            }
            let k = u16::from_le_bytes(leggi(ram, used + 2)?);
            let voce = used + 4 + 8 * u64::from(k % CODA);
            metti(ram, voce, &u32::from(testa).to_le_bytes())?;
            metti(ram, voce + 4, &scritti.to_le_bytes())?;
            metti(ram, used + 2, &k.wrapping_add(1).to_le_bytes())?;
            self.fatte = self.fatte.wrapping_add(1);
            finite = true;
        }
        finite.then(|| {
            self.isr = 1;
            IRQ
        })
    }
}
