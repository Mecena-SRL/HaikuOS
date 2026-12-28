//! Lettori SD ed eMMC su PCI (classe 08.05): registri e memoria per il crate `haiku_sdhci`, e ogni scheda dietro
//! l'interfaccia comune dei dischi. Si cercano all'avvio: una SD infilata dopo non si vede. Polling, senza interrupt.
//!
//! Provato in QEMU (`sdhci-pci` con `sd-card`, scripts/test-sd.sh). Hardware reale: **da verificare**.
use alloc::boxed::Box;
use alloc::format;

use haiku_blk::pump::{self, Done, Engine, Req};
use haiku_blk::recover::{guarded, Recover};
use haiku_blk::{Block, Error, Info, Kind, Tuning};
use haiku_sdhci::{Card, Host, Hw, Media, MAX_REQ};

use crate::blkdev::{self, mem_w32, Dma, Mmio};
use crate::console::puts;
use crate::pci::{self, Dev};

struct Regs {
    m: Mmio,
    table: Dma,
}

impl Hw for Regs {
    fn r8(&self, o: usize) -> u8 {
        // SAFETY: `o` è un registro del posto, dentro la finestra mappata da `probe_one`. Vale per tutti qui sotto.
        unsafe { core::ptr::read_volatile((self.m.0 + o) as *const u8) }
    }
    fn r16(&self, o: usize) -> u16 {
        unsafe { core::ptr::read_volatile((self.m.0 + o) as *const u16) }
    }
    fn r32(&self, o: usize) -> u32 {
        self.m.r32(o)
    }
    fn w8(&mut self, o: usize, v: u8) {
        unsafe { core::ptr::write_volatile((self.m.0 + o) as *mut u8, v) }
    }
    fn w16(&mut self, o: usize, v: u16) {
        unsafe { core::ptr::write_volatile((self.m.0 + o) as *mut u16, v) }
    }
    fn w32(&mut self, o: usize, v: u32) {
        self.m.w32(o, v)
    }
    fn now_us(&self) -> u64 {
        crate::timer::now_us()
    }
    fn table(&self) -> u32 {
        self.table.phys as u32
    }
    fn entry(&mut self, n: usize, v: [u32; 2]) {
        mem_w32(self.table.phys + 8 * n as u64, v[0]);
        mem_w32(self.table.phys + 8 * n as u64 + 4, v[1]);
    }
}

struct Sd {
    card: Card<Regs>,
    pci: Dev,
    cfg: pci::Kept,
    /// Sospensioni viste (`blkdev::sleeps`): dopo una la scheda va riaccesa prima dell'uso.
    slept: u32,
    offline: bool,
    info: Info,
    tuning: Tuning,
}

struct Io<'a> {
    d: &'a mut Sd,
    base: *mut u8,
    done: u64,
}

impl Engine for Io<'_> {
    fn submit(&mut self, r: Req) -> Result<(), Error> {
        let len = r.count * 512;
        // SAFETY: `pump` resta dentro il buffer di chi chiama, che `guarded` tiene finché niente è più in volo.
        unsafe {
            let p = self.base.add(r.offset);
            let phys = blkdev::phys_of(p, len as usize, 1)?;
            self.d.card.transfer(r.lba, p, phys as u32, len, r.write)?;
        }
        self.done |= 1 << r.tag;
        Ok(())
    }
    fn poll(&mut self) -> Result<Done, Error> {
        Ok(Done { mask: core::mem::take(&mut self.done), error: None })
    }
}

impl Sd {
    fn go(&mut self, write: bool, lba: u64, base: *mut u8, len: usize) -> Result<(), Error> {
        let n = self.info.check(lba, len)?;
        let t = self.tuning;
        guarded(self, |d| pump::run(&mut Io { d, base, done: 0 }, write, lba, n, 512, t, 4).map(|_| ()))
    }
}

impl Recover for Sd {
    fn offline(&self) -> bool {
        self.offline
    }
    fn in_flight(&self) -> bool {
        self.card.in_flight()
    }
    fn stale(&self) -> bool {
        self.slept != blkdev::sleeps()
    }
    fn reset(&mut self) -> bool {
        if self.stale() {
            // Ogni scrittura è già finita nella scheda (`settled`): spegnerla non perde niente.
            pci::restore(self.pci, self.cfg);
            self.slept = blkdev::sleeps();
        } else {
            blkdev::warn("sd: la scheda non risponde, la riaccendo");
        }
        self.card.restart()
    }
    fn shut(&mut self) {
        if !self.card.stop() {
            blkdev::no_dma(&self.pci);
        }
        self.offline = true;
        blkdev::warn("sd: scheda fuori servizio");
    }
}

/// Prima di liberare la tabella nessun trasferimento può essere in corso.
impl Drop for Sd {
    fn drop(&mut self) {
        if !self.card.stop() {
            blkdev::no_dma(&self.pci);
        }
    }
}

impl Block for Sd {
    fn info(&self) -> &Info {
        &self.info
    }
    fn tuning(&self) -> Tuning {
        self.tuning
    }
    fn set_tuning(&mut self, t: Tuning) {
        self.tuning = self.info.clamp(t);
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.go(false, lba, buf.as_mut_ptr(), buf.len())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        self.go(true, lba, buf.as_ptr() as *mut u8, buf.len())
    }
    fn flush(&mut self) -> Result<(), Error> {
        // Ogni scrittura aspetta che la scheda abbia programmato; la cache delle eMMC resta spenta.
        guarded(self, |d| d.card.settled())
    }
}

/// Cerca i lettori e registra le schede che ci sono. Ritorna quante.
pub fn probe() -> u32 {
    let mut devs = [None; 4];
    let mut n = 0;
    pci::scan(|d| {
        if (d.class, d.sub) == (0x08, 0x05) && n < devs.len() {
            devs[n] = Some(d);
            n += 1;
        }
    });
    devs.iter().flatten().map(|d| probe_one(*d)).sum()
}

fn probe_one(d: Dev) -> u32 {
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF | 0b110 | 1 << 10);
    // Registro 0x40: quanti posti (bit 4..6) e da quale finestra (bit 0..2).
    let slots = pci::read(d.bus, d.dev, d.func, 0x40);
    let (first, count) = (slots & 7, (slots >> 4 & 7) + 1);
    let mut cards = 0;
    for b in first..(first + count).min(6) {
        let Some(m) = blkdev::window(pci::bar(d, b as u8).0, 0x100) else { continue };
        let Some(table) = Dma::new(0) else { return cards };
        let Some(mut h) = Host::new(Regs { m: Mmio(m), table }) else {
            puts("[sd] il lettore non risponde\n");
            continue;
        };
        if !h.present() {
            puts("[sd] lettore senza scheda\n");
            continue;
        }
        match Card::open(h) {
            Ok(c) => {
                let (kind, what) = if c.media == Media::Sd { (Kind::Sd, "SD") } else { (Kind::Emmc, "eMMC") };
                puts(&format!("[ok] scheda {what}: {} fili a {} MHz{}\n", c.wires, c.mhz, if c.read_only() { ", sola lettura" } else { "" }));
                let info = Info { kind, sectors: c.sectors, sector_size: 512, max_depth: 1, max_req: MAX_REQ, model: c.name, serial: c.serial, rotational: Some(false), trim: false, trim_zeroes: false };
                blkdev::register(Box::new(Sd { card: c, pci: d, cfg: pci::save(d), slept: blkdev::sleeps(), offline: false, info, tuning: Tuning { depth: 1, req_bytes: 256 << 10 } }));
                cards += 1;
            }
            Err((_, e)) => puts(&format!("[sd] scheda non riconosciuta: {:?}\n", e)),
        }
    }
    cards
}
