//! Lettura e scrittura di FAT12, FAT16, FAT32 ed exFAT a blocchi (docs/atomic-protocols.md, §8).
//! Per chiavette e schede: si legge solo ciò che serve, non il volume intero (a differenza dei
//! lettori di `sim/`). Leggere chiede solo `Blocks`; scrivere passa da `Rw` e vuole `BlocksMut`.
//!
//! I dati vengono da un supporto qualunque: ogni posizione e lunghezza è verificata, le catene
//! hanno un limite, un volume rovinato dà un errore e mai un ciclo senza fine.
//! Fonti: "FAT specification" ed "exFAT file system specification" di Microsoft; provato su
//! immagini scritte da dosfstools, mtools, exfatprogs ed exfat-fuse (`tests/`).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod dir;
mod part;
mod vol;
mod write;

use alloc::string::String;
use alloc::vec::Vec;

pub use part::volumes;
pub use vol::{Kind, Volume};
pub use write::Rw;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Il disco non risponde.
    Io,
    /// Non è un volume che si sa leggere (NTFS, ext4, vuoto...).
    Format,
    /// Strutture fuori dal volume, catene rotte.
    Corrupt,
    /// Oltre il limite chiesto da chi legge, o cartella troppo grande.
    TooBig,
    IsDir,
    /// Spazio o voci di cartella finiti.
    NoSpace,
    /// C'è già una voce con questo nome.
    Exists,
    NotFound,
    /// Cartella con qualcosa dentro.
    NotEmpty,
    /// Nome che questi volumi non ammettono.
    Name,
    /// File protetto (attributo di sola lettura).
    ReadOnly,
}

/// Il disco: settori letti in ordine, niente scrittura.
pub trait Blocks {
    /// Byte per settore (512..4096, potenza di due).
    fn sector_size(&self) -> u32;
    fn sectors(&self) -> u64;
    /// `buf` è un multiplo del settore.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error>;
}

/// Un disco su cui si può scrivere.
pub trait BlocksMut: Blocks {
    /// `buf` è un multiplo del settore.
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error>;
    /// Torna quando tutto ciò che si è scritto è sul supporto, non nella memoria del disco.
    fn flush(&mut self) -> Result<(), Error>;
}

/// Data e ora locali scritte nel volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    /// 1..=12
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub min: u8,
}

/// Una voce di cartella.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    /// Attributo nascosto o di sistema.
    pub hidden: bool,
    pub size: u64,
    pub modified: Option<Date>,
    pub(crate) first: u32,
    /// exFAT: cluster di fila, senza catena nella FAT.
    pub(crate) contiguous: bool,
    /// exFAT: byte scritti davvero; il resto fino a `size` vale zero.
    pub(crate) valid: u64,
}

/// Finestra per le letture piccole (voci di FAT, cartelle): byte.
const WINDOW: usize = 4096;

/// Il disco con una finestra: letture a byte qualunque, quelle grandi dirette.
pub struct Disk<B: Blocks> {
    pub blocks: B,
    win: Vec<u8>,
    /// Posizione della finestra in byte.
    at: Option<u64>,
}

impl<B: Blocks> Disk<B> {
    /// `None` se il settore non è di una misura nota.
    pub fn new(blocks: B) -> Option<Disk<B>> {
        let ss = blocks.sector_size();
        (ss.is_power_of_two() && (512..=4096).contains(&ss) && blocks.sectors() <= u64::MAX / 8192).then(|| Disk { blocks, win: Vec::new(), at: None })
    }

    /// Byte del disco.
    pub fn bytes(&self) -> u64 {
        self.blocks.sectors() * self.blocks.sector_size() as u64
    }

    pub(crate) fn read_at(&mut self, mut off: u64, mut out: &mut [u8]) -> Result<(), Error> {
        let ss = self.blocks.sector_size() as u64;
        let end = off.checked_add(out.len() as u64).ok_or(Error::Corrupt)?;
        if end > self.bytes() {
            return Err(Error::Corrupt);
        }
        while !out.is_empty() {
            if off % ss == 0 && out.len() >= WINDOW {
                let n = out.len() / ss as usize * ss as usize;
                let (a, b) = out.split_at_mut(n);
                self.blocks.read(off / ss, a)?;
                off += n as u64;
                out = b;
                continue;
            }
            let start = off / WINDOW as u64 * WINDOW as u64;
            if self.at != Some(start) {
                let n = (self.bytes() - start).min(WINDOW as u64) as usize;
                self.at = None; // se la lettura fallisce la finestra non vale
                self.win.resize(n, 0);
                self.blocks.read(start / ss, &mut self.win)?;
                self.at = Some(start);
            }
            let k = (off - start) as usize;
            let n = (self.win.len() - k).min(out.len());
            out[..n].copy_from_slice(&self.win[k..k + n]);
            off += n as u64;
            out = &mut out[n..];
        }
        Ok(())
    }
}

impl<B: BlocksMut> Disk<B> {
    /// Scrive byte a una posizione qualunque; i settori toccati in parte si leggono prima.
    pub(crate) fn write_at(&mut self, mut off: u64, mut data: &[u8]) -> Result<(), Error> {
        let ss = self.blocks.sector_size() as usize;
        let end = off.checked_add(data.len() as u64).ok_or(Error::Corrupt)?;
        if end > self.bytes() {
            return Err(Error::Corrupt);
        }
        if self.at.is_some_and(|a| a < end && off < a + self.win.len() as u64) {
            self.at = None;
        }
        while !data.is_empty() {
            let skip = (off % ss as u64) as usize;
            let lba = off / ss as u64;
            let n = if skip == 0 && data.len() >= ss {
                let n = data.len() / ss * ss;
                self.blocks.write(lba, &data[..n])?;
                n
            } else {
                let mut s = [0u8; 4096];
                let s = &mut s[..ss];
                self.blocks.read(lba, s)?;
                let n = (ss - skip).min(data.len());
                s[skip..skip + n].copy_from_slice(&data[..n]);
                self.blocks.write(lba, s)?;
                n
            };
            off += n as u64;
            data = &data[n..];
        }
        Ok(())
    }
}

pub(crate) fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub(crate) fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
pub(crate) fn le64(b: &[u8], o: usize) -> u64 {
    le32(b, o) as u64 | (le32(b, o + 4) as u64) << 32
}
