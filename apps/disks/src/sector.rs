//! Accesso a settori da 512 byte sopra un dispositivo a blocchi da 4 KiB (`kintsugi::BlockDevice`).
//! Le tabelle delle partizioni ragionano in settori; i dischi del sistema in blocchi.

use kintsugi::{BlockDevice, BS};
use std::cell::RefCell;
use std::rc::Rc;

pub const SECTOR: u64 = 512;
pub const SPB: u64 = BS as u64 / SECTOR;

/// Dispositivo condiviso tra tabella, file system e anteprima.
pub type Dev = Rc<RefCell<Box<dyn BlockDevice>>>;

pub fn share(d: Box<dyn BlockDevice>) -> Dev {
    Rc::new(RefCell::new(d))
}

/// Settori totali del dispositivo.
pub fn sectors(d: &Dev) -> u64 {
    d.borrow().blocks() * SPB
}

/// Legge `n` settori da `lba`.
pub fn read(d: &Dev, lba: u64, n: u64) -> Result<Vec<u8>, ()> {
    let b0 = lba / SPB;
    let b1 = (lba + n + SPB - 1) / SPB;
    let mut buf = vec![0u8; ((b1 - b0) * BS as u64) as usize];
    d.borrow_mut().read(b0, &mut buf).map_err(|_| ())?;
    let o = ((lba - b0 * SPB) * SECTOR) as usize;
    Ok(buf[o..o + (n * SECTOR) as usize].to_vec())
}

/// Scrive settori da `lba` (lettura-modifica-scrittura dei blocchi toccati in parte).
pub fn write(d: &Dev, lba: u64, data: &[u8]) -> Result<(), ()> {
    assert!(data.len() as u64 % SECTOR == 0);
    let n = data.len() as u64 / SECTOR;
    let b0 = lba / SPB;
    let b1 = (lba + n + SPB - 1) / SPB;
    let mut buf = vec![0u8; ((b1 - b0) * BS as u64) as usize];
    let partial = lba % SPB != 0 || (lba + n) % SPB != 0;
    if partial {
        d.borrow_mut().read(b0, &mut buf).map_err(|_| ())?;
    }
    let o = ((lba - b0 * SPB) * SECTOR) as usize;
    buf[o..o + data.len()].copy_from_slice(data);
    d.borrow_mut().write(b0, &buf).map_err(|_| ())
}

pub fn flush(d: &Dev) -> Result<(), ()> {
    d.borrow_mut().flush().map_err(|_| ())
}

/// Vista di una partizione come dispositivo a blocchi: serve per formattare e montare Kintsugi
/// dentro una partizione. Inizio e lunghezza in blocchi da 4 KiB (partizioni allineate a 1 MiB).
pub struct PartDev {
    pub dev: Dev,
    pub start: u64,
    pub blocks: u64,
}

impl BlockDevice for PartDev {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), kintsugi::dev::DevError> {
        if lba + (buf.len() / BS) as u64 > self.blocks {
            return Err(kintsugi::dev::DevError);
        }
        self.dev.borrow_mut().read(self.start + lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), kintsugi::dev::DevError> {
        if lba + (buf.len() / BS) as u64 > self.blocks {
            return Err(kintsugi::dev::DevError);
        }
        self.dev.borrow_mut().write(self.start + lba, buf)
    }
    fn flush(&mut self) -> Result<(), kintsugi::dev::DevError> {
        self.dev.borrow_mut().flush()
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), kintsugi::dev::DevError> {
        if lba + n > self.blocks {
            return Err(kintsugi::dev::DevError);
        }
        self.dev.borrow_mut().discard(self.start + lba, n)
    }
    fn rotational(&self) -> bool {
        self.dev.borrow().rotational()
    }
}
