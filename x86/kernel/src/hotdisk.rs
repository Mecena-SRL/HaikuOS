//! Disco NVMe collegato a caldo (docs/thunderbolt-usb4.md). Il controller può essere ostile: vede
//! solo una finestra di memoria sua (`WINDOW`), con le code del driver e un buffer di passaggio.
//! I dati si copiano da lì; nessun buffer del kernel o delle app gli viene mai esposto.
//!
//! Chi usa il disco (file system, Dischi) tiene un `Front`. Alla rimozione il driver sparisce da
//! dietro e ogni richiesta successiva risponde subito con un errore: nessun puntatore resta appeso.
//!
//! Un caso a parte è il disco da cui il sistema è partito (`system_part`): si monta come uno interno, ma
//! sempre dalla sua finestra. Dopo S3 il driver nuovo torna dietro lo stesso `Front`.
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use core::cell::RefCell;

use haiku_blk::health::Health;
use haiku_blk::{Block, Error, Info, Tuning};
use haiku_disks::gpt::Guid;

use crate::blkdev::{self, Mem, Mmio};
use crate::{kfs, nvme, pci};

/// Finestra concessa: 1 MB (2^8 pagine). La prima metà va al driver, la seconda ai dati.
pub const ORDER: usize = 8;
pub const HALF: usize = (4096 << ORDER) / 2;
/// Settori massimi credibili (2^48 da 512 byte = 128 PB): oltre, il disco mente.
const MAX_SECTORS: u64 = 1 << 48;

/// Il driver, e il buffer di passaggio nella sua finestra (indirizzo fisico = virtuale).
type Slot = Rc<RefCell<Option<(Box<dyn Block>, u64)>>>;

/// Il disco di sistema, se è esterno: resta anche mentre il disco non c'è.
static mut SYSTEM: Option<(Slot, Info)> = None;

fn system() -> &'static mut Option<(Slot, Info)> {
    // SAFETY: solo il core 0 (avvio e ciclo principale).
    unsafe { &mut *core::ptr::addr_of_mut!(SYSTEM) }
}

/// GUID della partizione da cui GRUB ha caricato il kernel. GRUB è firmato, e il GUID è casuale: un disco
/// estraneo non può saperlo.
pub fn system_part() -> Option<Guid> {
    // Nella prova non c'è GRUB: lo dice QEMU.
    #[cfg(feature = "prova-s3")]
    if let Some((_, b)) = crate::fwcfg::file("disco").pop() {
        return Guid::parse(core::str::from_utf8(&b).ok()?.trim());
    }
    // SAFETY: 48 byte lasciati dal loader nella memoria bassa, in identità.
    let line = unsafe { core::slice::from_raw_parts(0x6D0 as *const u8, 48) };
    let line = core::str::from_utf8(line.split(|c| *c == 0).next()?).ok()?;
    Guid::parse(line.split(' ').next_back()?)
}

/// Il disco di sistema è esterno, e adesso manca.
pub fn missing() -> bool {
    system().as_ref().is_some_and(|s| s.0.borrow().is_none())
}

struct Front {
    slot: Slot,
    info: Info,
    tuned: Tuning,
}

impl Front {
    fn with<T>(&self, f: impl FnOnce(&mut dyn Block, &mut [u8]) -> Result<T, Error>) -> Result<T, Error> {
        let mut d = self.slot.borrow_mut();
        let (d, bounce) = d.as_mut().ok_or(Error::Controller)?;
        // SAFETY: la finestra si libera solo dopo `Disk::eject`, che svuota `slot`: finché c'è il
        // driver il buffer è nostro. Un solo thread usa i dischi.
        let b = unsafe { core::slice::from_raw_parts_mut(*bounce as *mut u8, HALF) };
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
    /// È il disco da cui è partito il sistema.
    pub system: bool,
}

/// Avvia il controller `d` (registri a `bar`, lunghi `len`) con la memoria `mem`, prima metà della
/// finestra `window` già concessa, e
/// consegna il disco al sistema con il nome `name`. Non scrive nulla sul disco.
pub fn start(bar: u64, len: u64, d: pci::Dev, window: u64, mem: Mem, name: String) -> Result<Disk, Error> {
    if len < 0x1000 || !blkdev::mapped(bar, len) {
        return Err(Error::Controller);
    }
    let nv = nvme::Nvme::hot(Mmio(bar as usize), len, d, mem)?;
    let info = *nv.info();
    if info.sectors > MAX_SECTORS || info.sector_size as usize > HALF {
        return Err(Error::Controller);
    }
    let slot: Slot = Rc::new(RefCell::new(Some((blkdev::channel(Box::new(nv), &name), window + HALF as u64))));
    let front = |slot: &Slot| Box::new(Front { slot: slot.clone(), info, tuned: info.clamp(Tuning::BASE) });
    // Il disco di sistema, uno solo: una sua copia attaccata insieme è un disco esterno qualunque.
    let mine = (system().is_none() || missing()) && kfs::holds(front(&slot), system_part());
    if let Some((old, was)) = system().as_ref().filter(|_| mine) {
        if (was.sectors, was.sector_size) != (info.sectors, info.sector_size) {
            return Err(Error::Controller);
        }
        *old.borrow_mut() = slot.borrow_mut().take();
        crate::console::puts(&format!("[ok] disco di sistema ritrovato: {}\n", name));
        return Ok(Disk { slot: old.clone(), name, system: true });
    }
    crate::console::puts(&format!("[ok] disco esterno {}: {} ({} MB), dati solo dalla sua finestra\n", name, info.model.as_str(), info.bytes() >> 20));
    let disk = Disk { slot, name, system: mine };
    // Se il file system non lo vuole, `disk` esce di scena qui e il controller si ferma.
    if !kfs::attach(&disk.name, front(&disk.slot), mine) {
        disk.slot.borrow_mut().take();
        return Err(Error::Controller);
    }
    if mine {
        *system() = Some((disk.slot.clone(), info));
        crate::console::puts("[ok] è il disco da cui è partito il sistema: si usa come uno interno\n");
    }
    Ok(disk)
}

impl Disk {
    /// Toglie il disco al sistema e ferma il controller. `asked`: rimozione chiesta, il disco c'è
    /// ancora e i dati in sospeso si scrivono prima.
    pub fn eject(self, asked: bool) {
        if !self.system {
            kfs::detach(&self.name, asked);
        } else if asked {
            kfs::sync();
        }
        self.slot.borrow_mut().take(); // `Drop` del driver: controller spento
    }
}
