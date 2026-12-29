//! Il disco virtuale: virtio-blk su PCI «legacy», tutto a porte, in sola lettura. Con lui il ponte PCI che
//! Linux vuole vedere per credere al bus.
use crate::Disco;

/// Porte del disco (la sua BAR, fissa) e interruzione.
pub const BASE: u16 = 0xC000;
const IRQ: u8 = 11;
/// Porte e interruzione della scheda di rete.
pub const RETE: u16 = 0xC040;
const IRQ_RETE: u8 = 10;
const CODA: u16 = 128;

#[derive(Default)]
pub struct Blocco {
    scelto: u32,
    bar: u32,
    bar_rete: u32,
    feature: u32,
    coda: Coda,
    stato: u8,
    isr: u8,
}

fn pezzo(ram: &mut [u8], a: u64, n: u32) -> Option<&mut [u8]> {
    ram.get_mut(usize::try_from(a).ok()?..)?.get_mut(..n as usize)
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
        Self { scelto: 0, bar: BASE as u32, bar_rete: RETE as u32, feature: 0, coda: Coda::nuova_vuota(), stato: 0, isr: 0 }
    }

    /// Spazio di configurazione: 00:00.0 il ponte, 00:01.0 il disco, 00:02.0 la rete.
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
            (16, 0) => 0x1000_1AF4,
            (16, 4) => 1,
            (16, 8) => 0x0200_0000,
            (16, 0x10) => self.bar_rete | 1,
            (16, 0x2C) => 0x0001_1AF4,
            (16, 0x3C) => 0x100 | u32::from(IRQ_RETE),
            (0 | 8 | 16, _) => 0,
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
                    8 => self.coda.pfn,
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
            0xCFC if self.scelto & 0xFFFF == 0x1010 => self.bar_rete = v & !63 & 0xFFFF,
            _ => match porta.checked_sub(BASE)? {
                4 => self.feature = v,
                8 => self.coda = Coda { pfn: v, fatte: 0 },
                16 => return self.servi(ram, disco),
                18 => {
                    self.stato = v as u8;
                    if self.stato == 0 {
                        (self.coda, self.isr) = (Coda::default(), 0);
                    }
                }
                _ => {}
            },
        }
        None
    }

    /// Serve le richieste in coda. Indirizzi fuori dalla memoria dell'ospite: la coda si ferma.
    fn servi(&mut self, ram: &mut [u8], disco: &mut dyn Disco) -> Option<u8> {
        let mut finite = false;
        while let Some(testa) = self.coda.nuova(ram) {
            let (mut scritti, mut sbagliato, mut giro) = (0u32, false, 0);
            let (mut tipo, mut settore) = (0, 0u64);
            self.coda.catena(ram, testa, |ram, a, n, segue| {
                if giro == 0 {
                    let h: [u8; 16] = leggi(ram, a)?;
                    tipo = u32::from_le_bytes(h[..4].try_into().ok()?);
                    settore = u64::from_le_bytes(h[8..].try_into().ok()?);
                } else if segue {
                    // Dati: si legge (0); il nome del disco (8) resta vuoto, il resto non si può.
                    let buf = pezzo(ram, a, n)?;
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
                giro += 1;
                Some(())
            })?;
            self.coda.resa(ram, testa, scritti)?;
            finite = true;
        }
        finite.then(|| {
            self.isr = 1;
            IRQ
        })
    }
}

/// Una coda virtio «legacy»: descrittori, anello `avail`, anello `used`.
#[derive(Default, Clone, Copy)]
pub struct Coda {
    pfn: u32,
    /// Richieste già servite (indice nell'anello `avail`).
    fatte: u16,
}

impl Coda {
    const fn nuova_vuota() -> Self {
        Self { pfn: 0, fatte: 0 }
    }

    fn avail(&self) -> u64 {
        (u64::from(self.pfn) << 12) + 16 * u64::from(CODA)
    }

    /// La testa della prossima richiesta, se ce n'è.
    fn nuova(&self, ram: &[u8]) -> Option<u16> {
        let avail = self.avail();
        if self.pfn == 0 || self.fatte == u16::from_le_bytes(leggi(ram, avail + 2)?) {
            return None;
        }
        Some(u16::from_le_bytes(leggi(ram, avail + 4 + 2 * u64::from(self.fatte % CODA))?) % CODA)
    }

    /// Passa a `f` i pezzi di una richiesta: (indirizzo, byte, ne segue un altro).
    fn catena(&self, ram: &mut [u8], testa: u16, mut f: impl FnMut(&mut [u8], u64, u32, bool) -> Option<()>) -> Option<()> {
        let (desc, mut i) = (u64::from(self.pfn) << 12, testa);
        for _ in 0..CODA {
            let d: [u8; 16] = leggi(ram, desc + 16 * u64::from(i))?;
            let a = u64::from_le_bytes(d[..8].try_into().ok()?);
            let n = u32::from_le_bytes(d[8..12].try_into().ok()?);
            let segue = d[12] & 1 != 0;
            f(ram, a, n, segue)?;
            if !segue {
                break;
            }
            i = u16::from_le_bytes([d[14], d[15]]) % CODA;
        }
        Some(())
    }

    /// La richiesta è servita, con `scritti` byte per l'ospite.
    fn resa(&mut self, ram: &mut [u8], testa: u16, scritti: u32) -> Option<()> {
        let used = (self.avail() + 4 + 2 * u64::from(CODA) + 2).next_multiple_of(4096);
        let k = u16::from_le_bytes(leggi(ram, used + 2)?);
        let voce = used + 4 + 8 * u64::from(k % CODA);
        metti(ram, voce, &u32::from(testa).to_le_bytes())?;
        metti(ram, voce + 4, &scritti.to_le_bytes())?;
        metti(ram, used + 2, &k.wrapping_add(1).to_le_bytes())?;
        self.fatte = self.fatte.wrapping_add(1);
        Some(())
    }
}

/// La scheda di rete virtio-net: 00:02.0, coda 0 verso l'ospite e coda 1 da lui.
#[derive(Default)]
pub struct Scheda {
    scelta: usize,
    feature: u32,
    code: [Coda; 2],
    stato: u8,
    isr: u8,
}

pub const MAC: [u8; 6] = [0x52, 0x54, 0, 0x12, 0x34, 0x56];
/// Davanti a ogni pacchetto c'è l'intestazione virtio-net, sempre a zero.
const TESTA: usize = 10;

impl Scheda {
    pub const fn new() -> Self {
        Self { scelta: 0, feature: 0, code: [Coda::nuova_vuota(); 2], stato: 0, isr: 0 }
    }

    pub fn porta_leggi(&mut self, porta: u16) -> Option<u32> {
        let r = porta.checked_sub(RETE).filter(|&r| r < 64)?;
        Some(match r {
            0 => 1 << 5, // VIRTIO_NET_F_MAC
            4 => self.feature,
            8 => self.code.get(self.scelta).map_or(0, |c| c.pfn),
            12 => self.code.get(self.scelta).map_or(0, |_| u32::from(CODA)),
            18 => u32::from(self.stato),
            19 => u32::from(core::mem::take(&mut self.isr)),
            20..=25 => (0..4).map(|i| u32::from(*MAC.get(usize::from(r - 20) + i).unwrap_or(&0)) << (8 * i)).sum(),
            _ => 0,
        })
    }

    /// Vero se l'ospite ha detto che c'è da trasmettere.
    pub fn porta_scrivi(&mut self, porta: u16, v: u32) -> bool {
        match porta.wrapping_sub(RETE) {
            4 => self.feature = v,
            8 => {
                if let Some(c) = self.code.get_mut(self.scelta) {
                    *c = Coda { pfn: v, fatte: 0 };
                }
            }
            14 => self.scelta = v as usize,
            16 => return v == 1,
            18 => {
                self.stato = v as u8;
                if self.stato == 0 {
                    (self.code, self.isr) = ([Coda::default(); 2], 0);
                }
            }
            _ => {}
        }
        false
    }

    /// Passa a `f` i pacchetti che l'ospite ha mandato. Torna l'interruzione da alzare.
    pub fn trasmessi(&mut self, ram: &mut [u8], mut f: impl FnMut(&[u8])) -> Option<u8> {
        let mut finite = false;
        let mut pacchetto = [0u8; TESTA + 1514];
        while let Some(testa) = self.code[1].nuova(ram) {
            let mut n = 0;
            self.code[1].catena(ram, testa, |ram, a, l, _| {
                let buf = pezzo(ram, a, l)?;
                let l = buf.len().min(pacchetto.len() - n);
                pacchetto[n..n + l].copy_from_slice(&buf[..l]);
                n += l;
                Some(())
            })?;
            if n > TESTA {
                f(&pacchetto[TESTA..n]);
            }
            self.code[1].resa(ram, testa, 0)?;
            finite = true;
        }
        self.avvisa(finite)
    }

    /// Dà un pacchetto all'ospite; `None` = non ha posto, si riprova.
    pub fn ricevi(&mut self, ram: &mut [u8], dati: &[u8]) -> Option<u8> {
        let testa = self.code[0].nuova(ram)?;
        let (mut fatti, tutto) = (0, TESTA + dati.len());
        self.code[0].catena(ram, testa, |ram, a, l, _| {
            let buf = pezzo(ram, a, l)?;
            for b in buf.iter_mut().take(tutto - fatti) {
                *b = fatti.checked_sub(TESTA).map_or(0, |i| dati[i]);
                fatti += 1;
            }
            Some(())
        })?;
        self.code[0].resa(ram, testa, fatti as u32)?;
        self.avvisa(true)
    }

    fn avvisa(&mut self, si: bool) -> Option<u8> {
        si.then(|| {
            self.isr = 1;
            IRQ_RETE
        })
    }
}
