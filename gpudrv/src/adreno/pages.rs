//! Ciò che la GPU vede della RAM: 512 MB di indirizzi suoi, e di quelli solo le pagine mostrate. Li
//! traducono due unità uguali dell'APQ8064, che si dividono le letture e le scritture e guardano le stesse
//! tabelle: due livelli in RAM, nel formato corto dei processori ARM a 32 bit. Registri, valori e ordine,
//! non codice, da Linux (`drivers/iommu/msm_iommu.c`, GPL-2.0).

use haiku_gpu::hal::{Error, Space};
use haiku_gpu::host::{Dma, Host};

use super::chip::Hw;
use super::Regs;
use crate::board::{dma, MEMS, PAGE, PIPES};

const UNITS: [u32; 2] = [0x07c0_0000, 0x07d0_0000];
/// Chi chiede qualcosa, trentadue per unità, e il contesto che usa.
const WHO: u32 = 0xf_f000;
/// Un contesto: acceso, come cerca, tabelle, prova di un indirizzo e risposta, errore e dove, letture in
/// anticipo, dimentica tutto.
const ENABLE: u32 = 0x00;
const HOW: u32 = 0x04;
const TABLES: u32 = 0x10;
const ANSWER: u32 = 0x1c;
const FAULT: u32 = 0x20;
const AT: u32 = 0x28;
const AHEAD: u32 = 0x4c;
const FORGET: u32 = 0x800;
const TRY: u32 = 0x810;

const MB: u64 = 1 << 20;
/// Dove comincia ciò che vede, e quanto è.
const WINDOW: u64 = 256 * MB;
pub const SIZE: u64 = 512 * MB;

/// Voci della tabella alta, una per MB: sta a un multiplo di 16 KB. Dopo vengono quelle basse, una voce per
/// pagina, tutte in fila.
const TOP: usize = 4096;
/// Voci: una tabella bassa; una pagina da leggere e scrivere, che sta in RAM e mai in cache.
const TABLE: u32 = 1;
const SHOWN: u32 = 0xc72;

pub struct Pages {
    tables: Dma,
    /// Parole prima della tabella alta.
    skip: usize,
    /// Memorie e programmi, poi la RAM della coda e lo schermo.
    space: Space<{ MEMS + PIPES + 5 }>,
    /// Le unità si possono toccare.
    on: bool,
}

impl Pages {
    pub fn new(host: &mut impl Host) -> Result<Pages, Error> {
        let mut tables = dma(host, 4 * (2 * TOP as u64 + SIZE / PAGE))?;
        let skip = (tables.bus.next_multiple_of(16 << 10) - tables.bus) as usize / 4;
        let low = tables.bus as u32 + 4 * (skip + TOP) as u32;
        let first = skip + (WINDOW / MB) as usize;
        for (w, k) in tables.words()[first..][..(SIZE / MB) as usize].iter_mut().zip(0..) {
            *w = low + 1024 * k | TABLE;
        }
        Ok(Pages { tables, skip, space: Space::new(SIZE), on: false })
    }

    /// Trova posto a `n` pagine di RAM.
    pub fn map<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, n: u64, bus: &dyn Fn(u64) -> u64) -> Result<u64, Error> {
        let at = self.space.alloc(n * PAGE, PAGE).ok_or(Error::NoSpace)?;
        self.set(hw, at, n, |k| bus(k) as u32 | SHOWN);
        Ok(WINDOW + at)
    }

    pub fn unmap<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, va: u64, n: u64) {
        self.set(hw, va - WINDOW, n, |_| 0);
        self.space.free(va - WINDOW);
    }

    fn set<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, at: u64, n: u64, entry: impl Fn(u64) -> u32) {
        let first = self.skip + TOP + (at / PAGE) as usize;
        for (w, k) in self.tables.words()[first..][..n as usize].iter_mut().zip(0..) {
            *w = entry(k);
        }
        for u in UNITS.into_iter().filter(|_| self.on) {
            hw.io.w32(u + FORGET, 0);
        }
    }

    /// Accende le due unità, con la GPU ferma, e controlla che traducano davvero: senza, la GPU
    /// scriverebbe ovunque. `va` è una pagina mostrata, e sta a `bus`.
    pub fn guard<H: Host, R: Regs>(&mut self, hw: &mut Hw<H, R>, va: u64, bus: u64) -> Result<(), Error> {
        self.on = true;
        for u in UNITS {
            // Niente prove, niente filtri, niente errori vecchi, niente voci vecchie; e quelle fissate si
            // possono cambiare.
            for (at, v) in [(0xf_ff80, 0), (0xf_ff8c, 0), (0xf_fe8c, 0), (0xf_fe00, 0), (0xf_ff00, 0), (0xf_fffc, 0), (0xf_ff80, 1 << 6)] {
                hw.io.w32(u + at, v);
            }
            // Tutti usano il contesto 0, che riparte vuoto.
            for at in [ENABLE, HOW, 0x08, TABLES, 0x14, 0x18, ANSWER, 0x24, AT, 0x3c, 0x44, 0x48, AHEAD, FORGET, 0xf_f800] {
                hw.io.w32(u + at, 0);
            }
            (0..32).for_each(|who| hw.io.w32(u + WHO + 4 * who, 3 << 22));
            // Ciò che non sa lo cerca nelle tabelle, anche per una prova. Un indirizzo sbagliato non ferma
            // nessuno: si legge un numero qualsiasi, e una scrittura si perde.
            hw.io.w32(u + HOW, 3 << 12 | 3 << 16);
            hw.io.w32(u + TABLES, self.tables.bus as u32 + 4 * self.skip as u32);
            hw.io.w32(u + AHEAD, 1);
            hw.io.w32(u + ENABLE, 1);
            hw.io.w32(u + TRY, va as u32);
            if !hw.until(1000, |h| h.io.r32(u + ANSWER) & 0xffff_f001 == bus as u32) {
                let got = hw.io.r32(u + ANSWER);
                hw.io.note(format_args!("la protezione della memoria non risponde: {got:#x}, non {bus:#x}"));
                return Err(Error::Lost);
            }
        }
        Ok(())
    }

    /// Le unità restano senza orologio, o la GPU ferma: non si toccano più.
    pub fn leave(&mut self) {
        self.on = false;
    }

    /// Che errore ha visto ogni unità, e a che indirizzo.
    pub fn faults<H: Host, R: Regs>(&self, hw: &Hw<H, R>) -> [[u32; 2]; 2] {
        UNITS.map(|u| [FAULT, AT].map(|r| hw.io.r32(u + r)))
    }
}
