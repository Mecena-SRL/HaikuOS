//! Formattazione FAT32 secondo la specifica Microsoft (fatgen103): cluster dimensionati sulla
//! taglia del volume, FSInfo, copia del settore di avvio, etichetta. Per chiavette e schede SD
//! da leggere anche su altri sistemi.
use crate::prelude::*;

use crate::gpt::Part;
use crate::sector::{self, Dev, SECTOR};

const RSVD: u64 = 32;
const NFATS: u64 = 2;

#[derive(Debug, PartialEq, Eq)]
pub enum FatError {
    /// Troppo piccolo per FAT32 (servono almeno 65525 cluster).
    TooSmall,
    /// Oltre 2 TiB (limite dei 32 bit di settori).
    TooBig,
    Io,
}

/// Settori per cluster raccomandati (tabella di fatgen103, settori da 512 byte).
fn spc_for(total: u64) -> u64 {
    match total {
        0..=532_480 => 1,
        532_481..=16_777_216 => 8,
        16_777_217..=33_554_432 => 16,
        33_554_433..=67_108_864 => 32,
        _ => 64,
    }
}

/// Formatta la partizione. `id`: numero di serie del volume.
pub fn format(d: &Dev, p: &Part, label: &str, id: u32) -> Result<(), FatError> {
    let tot = p.sectors();
    if tot > u32::MAX as u64 {
        return Err(FatError::TooBig);
    }
    let spc = spc_for(tot);
    // Formula di fatgen103 per la taglia della FAT.
    let t1 = tot - RSVD;
    let t2 = (256 * spc + NFATS) / 2;
    let fsz = (t1 + t2 - 1) / t2;
    let data = RSVD + NFATS * fsz;
    if tot <= data {
        return Err(FatError::TooSmall);
    }
    let clusters = (tot - data) / spc;
    if clusters < 65_525 {
        return Err(FatError::TooSmall);
    }
    let mut lab = [b' '; 11];
    for (i, c) in label.bytes().filter(|c| c.is_ascii_graphic() || *c == b' ').take(11).enumerate() {
        lab[i] = c.to_ascii_uppercase();
    }
    let mut bs = vec![0u8; 512];
    bs[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    bs[3..11].copy_from_slice(b"HAIKUOS ");
    bs[11..13].copy_from_slice(&512u16.to_le_bytes());
    bs[13] = spc as u8;
    bs[14..16].copy_from_slice(&(RSVD as u16).to_le_bytes());
    bs[16] = NFATS as u8;
    bs[21] = 0xF8;
    bs[24..26].copy_from_slice(&63u16.to_le_bytes());
    bs[26..28].copy_from_slice(&255u16.to_le_bytes());
    bs[28..32].copy_from_slice(&(p.first as u32).to_le_bytes());
    bs[32..36].copy_from_slice(&(tot as u32).to_le_bytes());
    bs[36..40].copy_from_slice(&(fsz as u32).to_le_bytes());
    bs[44..48].copy_from_slice(&2u32.to_le_bytes());
    bs[48..50].copy_from_slice(&1u16.to_le_bytes());
    bs[50..52].copy_from_slice(&6u16.to_le_bytes());
    bs[64] = 0x80;
    bs[66] = 0x29;
    bs[67..71].copy_from_slice(&id.to_le_bytes());
    bs[71..82].copy_from_slice(&lab);
    bs[82..90].copy_from_slice(b"FAT32   ");
    bs[510] = 0x55;
    bs[511] = 0xAA;
    let mut fsi = vec![0u8; 512];
    fsi[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    fsi[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    fsi[488..492].copy_from_slice(&((clusters - 1) as u32).to_le_bytes());
    fsi[492..496].copy_from_slice(&3u32.to_le_bytes());
    fsi[508..512].copy_from_slice(&0xAA55_0000u32.to_le_bytes());
    let io = |r: Result<(), ()>| r.map_err(|_| FatError::Io);
    // Area riservata, FAT e cluster della radice azzerati a pezzi da 1 MiB.
    let zero_end = data + spc;
    let chunk = 2048u64;
    let zeros = vec![0u8; (chunk * SECTOR) as usize];
    let mut s = 0;
    while s < zero_end {
        let n = chunk.min(zero_end - s);
        io(sector::write(d, p.first + s, &zeros[..(n * SECTOR) as usize]))?;
        s += n;
    }
    let mut fat0 = vec![0u8; 512];
    fat0[0..4].copy_from_slice(&0x0FFF_FFF8u32.to_le_bytes());
    fat0[4..8].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    fat0[8..12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    for k in 0..NFATS {
        io(sector::write(d, p.first + RSVD + k * fsz, &fat0))?;
    }
    if label.trim().is_empty() {
        bs[71..82].copy_from_slice(b"NO NAME    ");
    } else {
        // Voce "etichetta di volume" nella radice.
        let mut root = vec![0u8; 512];
        root[0..11].copy_from_slice(&lab);
        root[11] = 0x08;
        io(sector::write(d, p.first + data, &root))?;
    }
    io(sector::write(d, p.first + 1, &fsi))?;
    io(sector::write(d, p.first + 7, &fsi))?;
    io(sector::write(d, p.first + 6, &bs))?;
    // Il settore di avvio per ultimo: finché non c'è, il volume non è riconosciuto.
    io(sector::flush(d))?;
    io(sector::write(d, p.first, &bs))?;
    io(sector::flush(d))
}
