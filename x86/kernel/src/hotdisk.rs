//! Disco NVMe collegato a caldo (docs/thunderbolt-usb4.md). Il controller può essere ostile: vede
//! solo una finestra di memoria sua (`WINDOW`), con le code del driver e un buffer di passaggio.
//! I dati si copiano da lì; nessun buffer del kernel o delle app gli viene mai esposto.
//!
//! Chi usa il disco (file system, Dischi) tiene un `Front`. Alla rimozione il driver sparisce da
//! dietro e ogni richiesta successiva risponde subito con un errore: nessun puntatore resta appeso.
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::sync::Arc;
use core::cell::RefCell;

use haiku_blk::health::Health;
use haiku_blk::{Block, Error, Info, Tuning};

use crate::blkdev::{self, Arena, Mem, Mmio};
use crate::{kfs, nvme, pci};

/// Finestra concessa: 1 MB (2^8 pagine). La prima metà va al driver, la seconda ai dati.
pub const ORDER: usize = 8;
const HALF: usize = (4096 << ORDER) / 2;
/// Settori massimi credibili (2^48 da 512 byte = 128 PB): oltre, il disco mente.
const MAX_SECTORS: u64 = 1 << 48;

type Slot = Rc<RefCell<Option<Box<dyn Block>>>>;

struct Front {
    slot: Slot,
    info: Info,
    tuned: Tuning,
    /// Buffer di passaggio nella finestra (indirizzo fisico = virtuale).
    bounce: u64,
}

impl Front {
    fn with<T>(&self, f: impl FnOnce(&mut dyn Block, &mut [u8]) -> Result<T, Error>) -> Result<T, Error> {
        let mut d = self.slot.borrow_mut();
        let d = d.as_mut().ok_or(Error::Controller)?;
        // SAFETY: la finestra si libera solo dopo `Disk::eject`, che svuota `slot`: finché c'è il
        // driver il buffer è nostro. Un solo thread usa i dischi.
        let b = unsafe { core::slice::from_raw_parts_mut(self.bounce as *mut u8, HALF) };
        f(&mut **d, b)
    }
    fn step(&self) -> u64 {
        HALF as u64 / self.info.sector_size as u64
    }
}

impl Block for Front {
    fn info(&self) -> &Info {
        &self.info
    }
    fn tuning(&self) -> Tuning {
        self.tuned
    }
    fn set_tuning(&mut self, t: Tuning) {
        let t = self.info.clamp(t);
        if self.with(|d, _| { d.set_tuning(t); Ok(()) }).is_ok() {
            self.tuned = t;
        }
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.info.check(lba, buf.len())?;
        let step = self.step();
        for (i, c) in buf.chunks_mut(HALF).enumerate() {
            self.with(|d, b| {
                d.read(lba + i as u64 * step, &mut b[..c.len()])?;
                c.copy_from_slice(&b[..c.len()]);
                Ok(())
            })?;
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        self.info.check(lba, buf.len())?;
        let step = self.step();
        for (i, c) in buf.chunks(HALF).enumerate() {
            self.with(|d, b| {
                b[..c.len()].copy_from_slice(c);
                d.write(lba + i as u64 * step, &b[..c.len()])
            })?;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.with(|d, _| d.flush())
    }
    fn discard(&mut self, lba: u64, sectors: u64) -> Result<(), Error> {
        self.with(|d, _| d.discard(lba, sectors))
    }
    fn health(&mut self) -> Result<Option<Health>, Error> {
        self.with(|d, _| d.health())
    }
}

/// Il disco dal lato di chi gestisce lo slot.
pub struct Disk {
    slot: Slot,
    name: String,
}

/// Avvia il controller `d` (registri a `bar`, lunghi `len`) nella finestra `window` già concessa, e
/// consegna il disco al sistema con il nome `name`. Non scrive nulla sul disco.
pub fn start(bar: u64, len: u64, d: pci::Dev, window: u64, name: String) -> Result<Disk, Error> {
    if len < 0x1000 || !blkdev::mapped(bar, len) {
        return Err(Error::Controller);
    }
    let mem = Mem::Window(Arc::new(Arena::new(window)));
    let nv = nvme::Nvme::hot(Mmio(bar as usize), len, d, mem)?;
    let info = *nv.info();
    if info.sectors > MAX_SECTORS || info.sector_size as usize > HALF {
        return Err(Error::Controller);
    }
    let slot: Slot = Rc::new(RefCell::new(Some(blkdev::channel(Box::new(nv)))));
    let front = Front { slot: slot.clone(), info, tuned: info.clamp(Tuning::BASE), bounce: window + HALF as u64 };
    crate::console::puts(&format!("[ok] disco esterno {}: {} ({} MB), dati solo dalla sua finestra\n", name, info.model.as_str(), info.bytes() >> 20));
    let disk = Disk { slot, name };
    // Se il file system non lo vuole, `disk` esce di scena qui e il controller si ferma.
    if !kfs::attach(&disk.name, Box::new(front)) {
        disk.slot.borrow_mut().take();
        return Err(Error::Controller);
    }
    Ok(disk)
}

impl Disk {
    /// Toglie il disco al sistema e ferma il controller. `asked`: rimozione chiesta, il disco c'è
    /// ancora e i dati in sospeso si scrivono prima.
    pub fn eject(self, asked: bool) {
        kfs::detach(&self.name, asked);
        self.slot.borrow_mut().take(); // `Drop` del driver: controller spento
    }
}
