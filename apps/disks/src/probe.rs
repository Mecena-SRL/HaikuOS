//! Riconoscimento del contenuto di una partizione (come `blkid`) e lettura dell'occupazione.
use crate::prelude::*;

use crate::gpt::Part;
use crate::sector::{self, Dev, PartDev, SECTOR, SPB};
use kintsugi::{BlockDevice, Pool};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fs {
    /// Solo zeri all'inizio: nessun file system.
    Empty,
    Kintsugi,
    Fat32,
    Fat,
    ExFat,
    Ntfs,
    Ext,
    Apfs,
    Btrfs,
    Xfs,
    HfsPlus,
    Swap,
    Unknown,
}

impl Fs {
    pub fn name(&self) -> &'static str {
        match self {
            Fs::Empty => "Vuota",
            Fs::Kintsugi => "Kintsugi",
            Fs::Fat32 => "FAT32",
            Fs::Fat => "FAT",
            Fs::ExFat => "exFAT",
            Fs::Ntfs => "NTFS",
            Fs::Ext => "ext2/3/4",
            Fs::Apfs => "APFS",
            Fs::Btrfs => "Btrfs",
            Fs::Xfs => "XFS",
            Fs::HfsPlus => "HFS+",
            Fs::Swap => "Swap",
            Fs::Unknown => "Sconosciuto",
        }
    }
}

/// Pool Kintsugi trovato in una partizione.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolInfo {
    pub devices: usize,
    pub datasets: Vec<String>,
    pub encrypted: usize,
    pub txg: u64,
    pub healthy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub fs: Fs,
    pub label: String,
    /// Byte occupati, se il file system si sa leggere.
    pub used: Option<u64>,
    pub pool: Option<PoolInfo>,
}

impl Volume {
    pub fn empty() -> Volume {
        Volume { fs: Fs::Empty, label: String::new(), used: Some(0), pool: None }
    }
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn trim(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches([' ', '\0']).to_string()
}

/// La partizione come dispositivo a blocchi (`None` se non è allineata a 4 KiB).
pub fn part_dev(d: &Dev, p: &Part) -> Option<PartDev> {
    if p.first % SPB != 0 || p.sectors() < SPB {
        return None;
    }
    Some(PartDev { dev: d.clone(), start: p.first / SPB, blocks: p.sectors() / SPB })
}

/// Riconosce il file system dalle firme note nei primi 128 KiB.
pub fn detect(head: &[u8]) -> Fs {
    let s0 = &head[..512];
    for slot in 2..10 {
        let o = slot * 4096;
        if head.len() >= o + 8 && &head[o..o + 8] == b"KINTSUGI" {
            return Fs::Kintsugi;
        }
    }
    let sig = s0[510] == 0x55 && s0[511] == 0xAA;
    if &s0[3..11] == b"EXFAT   " {
        return Fs::ExFat;
    }
    if &s0[3..11] == b"NTFS    " {
        return Fs::Ntfs;
    }
    if sig && &s0[82..87] == b"FAT32" {
        return Fs::Fat32;
    }
    if sig && &s0[54..57] == b"FAT" {
        return Fs::Fat;
    }
    if &s0[..4] == b"XFSB" {
        return Fs::Xfs;
    }
    if head.len() >= 0x10048 && &head[0x10040..0x10048] == b"_BHRfS_M" {
        return Fs::Btrfs;
    }
    if le16(head, 1024 + 56) == 0xEF53 {
        return Fs::Ext;
    }
    if &head[32..36] == b"NXSB" {
        return Fs::Apfs;
    }
    if &head[1024..1026] == b"H+" || &head[1024..1026] == b"HX" {
        return Fs::HfsPlus;
    }
    if &head[4086..4096] == b"SWAPSPACE2" {
        return Fs::Swap;
    }
    if head.iter().all(|b| *b == 0) {
        return Fs::Empty;
    }
    Fs::Unknown
}

/// Esamina una partizione: tipo di file system, etichetta, occupazione, pool Kintsugi.
pub fn probe(d: &Dev, p: &Part) -> Volume {
    let n = (128 * 1024 / SECTOR).min(p.sectors());
    let Ok(head) = sector::read(d, p.first, n) else {
        return Volume { fs: Fs::Unknown, label: String::new(), used: None, pool: None };
    };
    let mut head = head;
    head.resize(128 * 1024, 0);
    let fs = detect(&head);
    let mut v = Volume { fs: fs.clone(), label: String::new(), used: None, pool: None };
    match fs {
        Fs::Empty => v.used = Some(0),
        Fs::Fat32 => {
            v.label = trim(&head[71..82]);
            v.used = fat32_used(d, p, &head);
        }
        // NTFS: «occupato» = fin dove arriva l'ultimo cluster in uso (il minimo per ridurre).
        Fs::Ntfs => v.used = crate::ntfs::extent(d, p).ok(),
        Fs::Ext => v.used = crate::ext4::extent(d, p).ok(),
        Fs::ExFat => {}
        Fs::Kintsugi => {
            let pool = part_dev(d, p).and_then(|pd| Pool::mount(vec![Some(Box::new(pd) as Box<dyn BlockDevice>)], b"dischi").ok());
            if let Some(mut pool) = pool {
                let (free, total) = pool.space();
                v.used = Some(total - free);
                let infos = pool.datasets();
                let mut names: Vec<String> = infos.iter().filter(|i| i.kind == kintsugi::DsKind::Fs).map(|i| i.name.clone()).collect();
                names.sort();
                v.label = names.first().cloned().unwrap_or_default();
                let healthy = pool.verify().map(|r| r.errors.is_empty() && r.free_but_used == 0).unwrap_or(false);
                v.pool = Some(PoolInfo {
                    devices: pool.devices().iter().filter(|d| !d.2).count(),
                    encrypted: infos.iter().filter(|i| i.encrypted() && i.kind == kintsugi::DsKind::Fs).count(),
                    datasets: names,
                    txg: pool.mounted_txg,
                    healthy,
                });
            }
        }
        _ => {}
    }
    v
}

fn fat32_used(d: &Dev, p: &Part, b: &[u8]) -> Option<u64> {
    let bps = le16(b, 11) as u64;
    let spc = b[13] as u64;
    let rsvd = le16(b, 14) as u64;
    let nf = b[16] as u64;
    let tot = le32(b, 32) as u64;
    let fsz = le32(b, 36) as u64;
    if bps != 512 || spc == 0 || nf == 0 || tot == 0 || tot > p.sectors() {
        return None;
    }
    let data = rsvd + nf * fsz;
    let clusters = (tot - data) / spc;
    // FSInfo: conteggio dei cluster liberi, se valido.
    let fsi = le16(b, 48) as usize * 512;
    let free = if fsi > 0 && le32(b, fsi) == 0x4161_5252 && le32(b, fsi + 484) == 0x6141_7272 && le32(b, fsi + 488) != u32::MAX {
        le32(b, fsi + 488) as u64
    } else {
        // Senza FSInfo: si contano gli zeri della FAT.
        let fat = sector::read(d, p.first + rsvd, fsz).ok()?;
        (2..clusters + 2).filter(|c| le32(&fat, *c as usize * 4) & 0x0FFF_FFFF == 0).count() as u64
    };
    Some(clusters.saturating_sub(free) * spc * bps)
}
