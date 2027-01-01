//! Accesso a settori da 512 byte sopra un dispositivo a blocchi da 4 KiB (`kintsugi::BlockDevice`).
//! Le tabelle delle partizioni ragionano in settori; i dischi del sistema in blocchi.
use crate::prelude::*;

use kintsugi::{BlockDevice, BS};
use alloc::rc::Rc;
use core::cell::RefCell;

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
    let (o, len) = (((lba - b0 * SPB) * SECTOR) as usize, (n * SECTOR) as usize);
    // Al suo posto: un secondo vettore raddoppierebbe la memoria di un file grande.
    buf.copy_within(o..o + len, 0);
    buf.truncate(len);
    Ok(buf)
}

/// Un pezzo di file per volta: i file grandi (kernel, firmware) non si tengono in memoria due volte.
pub const PIECE: usize = 1 << 20;

/// Scrive settori da `lba` (lettura-modifica-scrittura dei blocchi toccati in parte).
pub fn write(d: &Dev, mut lba: u64, mut data: &[u8]) -> Result<(), ()> {
    assert!(data.len() as u64 % SECTOR == 0);
    if data.is_empty() {
        return Ok(());
    }
    // Il primo pezzo arriva a un confine di blocco, così solo i due estremi si rileggono.
    while data.len() > PIECE {
        let (a, b) = data.split_at(PIECE - (lba % SPB * SECTOR) as usize);
        piece(d, lba, a)?;
        (lba, data) = (lba + a.len() as u64 / SECTOR, b);
    }
    piece(d, lba, data)
}

fn piece(d: &Dev, lba: u64, data: &[u8]) -> Result<(), ()> {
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

/// Una partizione vista come dispositivo a blocchi (per formattare e montare Kintsugi).
pub use kintsugi::part::Slice as PartDev;
