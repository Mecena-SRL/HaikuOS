//! Lettura di FAT12, FAT16, FAT32 ed exFAT a blocchi (docs/atomic-protocols.md, §8).
//! Per chiavette e schede: si legge solo ciò che serve, non il volume intero (a differenza dei
//! lettori di `sim/`). Da [`Blocks`] si legge soltanto; scrittura, controllo e
//! formattazione (docs/filesystems.md) passano da `haiku_vol::Disk`: [`Vol`], [`check`], [`repair`],
//! [`fat`] ed [`exfat`].
//!
//! I dati vengono da un supporto qualunque: ogni posizione e lunghezza è verificata, le catene
//! hanno un limite, un volume rovinato dà un errore e mai un ciclo senza fine.
//! Fonti: "FAT specification" ed "exFAT file system specification" di Microsoft; provato su
//! immagini scritte da dosfstools, mtools, exfatprogs ed exfat-fuse (`tests/`).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod check;
mod dir;
mod mkfs;
mod part;
mod rw;
mod vol;

use alloc::string::String;
use alloc::vec::Vec;

pub use check::{check, repair};
pub use mkfs::{exfat, fat};
pub use part::{parts, volumes};
pub use rw::Vol;
pub use vol::{read_from, Kind, Volume};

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
}

/// Il disco: settori letti in ordine, niente scrittura.
pub trait Blocks {
    /// Byte per settore (512..4096, potenza di due).
    fn sector_size(&self) -> u32;
    fn sectors(&self) -> u64;
    /// `buf` è un multiplo del settore.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error>;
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
    /// Posti occupati nella cartella: il primo e quanti.
    pub(crate) slot: (usize, usize),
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

    /// Butta la finestra: il disco è stato scritto per un'altra via (`Vol`).
    pub fn changed(&mut self) {
        self.at = None;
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

pub(crate) fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub(crate) fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
pub(crate) fn le64(b: &[u8], o: usize) -> u64 {
    le32(b, o) as u64 | (le32(b, o + 4) as u64) << 32
}
