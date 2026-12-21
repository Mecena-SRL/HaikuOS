//! Audio Intel HD Audio (PCI classe 04/03): sottile strato sul crate `haiku-hda`, che ha il
//! controller, il codec e l'anello. Qui ci sono solo la BAR, la regione DMA e i registri in MMIO.
//! Polling, niente interrupt. Provato solo con il modello software del crate (QEMU di questo
//! progetto non lancia `intel-hda`): su scheda vera **da verificare**. docs/driver-sources.md.
use core::ptr::{read_volatile, write_volatile};

use haiku_hda::{Error, Hda, Hw, Mem, REGION};

use crate::blkdev::{reach, Dma};
use crate::console::puts;
use crate::{pci, timer};

struct Mmio(usize);

impl Hw for Mmio {
    fn r8(&mut self, o: usize) -> u8 {
        unsafe { read_volatile((self.0 + o) as *const u8) }
    }
    fn r16(&mut self, o: usize) -> u16 {
        unsafe { read_volatile((self.0 + o) as *const u16) }
    }
    fn r32(&mut self, o: usize) -> u32 {
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn w8(&mut self, o: usize, v: u8) {
        unsafe { write_volatile((self.0 + o) as *mut u8, v) }
    }
    fn w16(&mut self, o: usize, v: u16) {
        unsafe { write_volatile((self.0 + o) as *mut u16, v) }
    }
    fn w32(&mut self, o: usize, v: u32) {
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn delay_us(&mut self, us: u32) {
        let end = timer::now_us() + us as u64;
        while timer::now_us() < end {
            core::hint::spin_loop();
        }
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

pub struct HdaCard {
    hda: Hda<Mmio>,
    _mem: Dma,
}

impl HdaCard {
    pub fn pump(&mut self, avail: u32, fill: impl FnMut(&mut [i16])) {
        self.hda.pump(avail, fill)
    }
}

/// Cerca il primo controller HDA e lo avvia. `None` se non c'è o non parte.
pub fn probe() -> Option<HdaCard> {
    let mut found = None;
    pci::scan(|d| {
        if d.class == 0x04 && d.sub == 0x03 {
            found.get_or_insert(d);
        }
    });
    let d = found?;
    let lo = pci::read(d.bus, d.dev, d.func, 0x10);
    if lo & 1 != 0 {
        puts("[hda] BAR0 non è di memoria\n");
        return None;
    }
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
    let base = (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64;
    if base == 0 || !reach(base, 0x4000) {
        puts("[hda] BAR di memoria assente o fuori dalla mappa: non avviato\n");
        return None;
    }
    // Bus master e memoria accesi; classi di traffico (TCSEL, byte 0x44 bit 2..0) a 0 come Linux.
    pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
    let t = pci::read(d.bus, d.dev, d.func, 0x44);
    pci::write(d.bus, d.dev, d.func, 0x44, t & !0x7);
    let mut mem = Dma::new(6)?;
    debug_assert!(mem.len() >= REGION);
    let m = Mem { virt: mem.bytes().as_mut_ptr(), phys: mem.phys };
    match Hda::init(Mmio(base as usize), m) {
        Ok(hda) => {
            puts("[ok] audio HDA 48 kHz stereo\n");
            Some(HdaCard { hda, _mem: mem })
        }
        Err(e) => {
            puts("[hda] avvio fallito: ");
            puts(match e {
                Error::Timeout(w) => w,
                Error::NoCodec => "nessun codec",
                Error::NoOutput => "nessuna uscita analogica",
                Error::Unsupported => "il DAC non fa 48 kHz / 16 bit",
                Error::Misaligned => "DMA non allineato",
            });
            puts("\n");
            None
        }
    }
}
