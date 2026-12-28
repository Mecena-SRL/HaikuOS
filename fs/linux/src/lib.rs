//! Btrfs e XFS dalla documentazione pubblica («Btrfs on-disk format», «XFS Algorithms & Data
//! Structures»). Si leggono, si controllano e si formattano; i file non si scrivono. `repair` fa solo
//! ciò che si ricava da una copia o da un conto certo, e non scrive niente se resta un guasto.
//! Il disco non è fidato: ogni campo si legge entro i limiti, ogni ciclo ha un tetto.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod btrfs;
pub mod xfs;

use alloc::vec;
use alloc::vec::Vec;
use haiku_vol::{Disk, Error};

pub(crate) type R<T> = Result<T, Error>;

pub(crate) fn crc32c(mut c: u32, b: &[u8]) -> u32 {
    const T: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut j = 0;
            while j < 8 {
                c = if c & 1 != 0 { (c >> 1) ^ 0x82F6_3B78 } else { c >> 1 };
                j += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    for &x in b {
        c = T[((c ^ x as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c
}

/// `n` byte da `o`; vuoto se si esce dal buffer.
pub(crate) fn bytes(b: &[u8], o: usize, n: usize) -> &[u8] {
    o.checked_add(n).and_then(|e| b.get(o..e)).unwrap_or(&[])
}
/// Intero little-endian; fuori dal buffer vale 0.
pub(crate) fn le(b: &[u8], o: usize, n: usize) -> u64 {
    bytes(b, o, n).iter().rev().fold(0, |v, &x| v << 8 | x as u64)
}
/// Intero big-endian; fuori dal buffer vale 0.
pub(crate) fn be(b: &[u8], o: usize, n: usize) -> u64 {
    bytes(b, o, n).iter().fold(0, |v, &x| v << 8 | x as u64)
}

pub(crate) fn load<D: Disk>(d: &mut D, off: u64, len: usize) -> R<Vec<u8>> {
    if off.checked_add(len as u64).is_none_or(|e| e > d.len()) {
        return Err(Error::Corrupt);
    }
    let mut v = vec![0; len];
    d.read(off, &mut v)?;
    Ok(v)
}

/// Il disco come sarebbe dopo le correzioni: si controlla questo, poi le si scrive.
pub(crate) struct Over<'a, D: Disk> {
    disk: &'a mut D,
    pub patches: Vec<(u64, Vec<u8>)>,
}

impl<'a, D: Disk> Over<'a, D> {
    pub fn new(disk: &'a mut D) -> Self {
        Over { disk, patches: Vec::new() }
    }
    pub fn apply(self) -> R<()> {
        for (at, b) in &self.patches {
            self.disk.write(*at, b)?;
        }
        self.disk.flush()
    }
}

impl<D: Disk> Disk for Over<'_, D> {
    fn len(&self) -> u64 {
        self.disk.len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> R<()> {
        self.disk.read(off, buf)?;
        for (at, p) in &self.patches {
            let (from, to) = (off.max(*at), (off + buf.len() as u64).min(at + p.len() as u64));
            if from < to {
                buf[(from - off) as usize..(to - off) as usize].copy_from_slice(&p[(from - at) as usize..(to - at) as usize]);
            }
        }
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8]) -> R<()> {
        Err(Error::ReadOnly(haiku_vol::Why::NotYet))
    }
    fn flush(&mut self) -> R<()> {
        Ok(())
    }
}

/// Le parti di `/a/b`.
pub(crate) fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|p| !p.is_empty())
}
