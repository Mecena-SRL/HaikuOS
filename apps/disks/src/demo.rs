//! Dischi di prova per le anteprime e le prove della scrivania: un SSD con EFI, il sistema (protetto)
//! e Windows, un HDD da 4 TB e una chiavetta vergine, in memoria (solo i blocchi scritti) e un pool.
//! Nessun kernel li usa: i dischi veri li dà chi ospita l'app.
use crate::smart::Smart;
use crate::prelude::*;

use crate::app::{Bus, Disk, DiskInfo};
use crate::gpt::{Guid, Kind};
use crate::ops::{self, Format, Op, View};
use crate::pool::{Copies, Every, PoolDev, PoolInfo, PoolVol, Protection};
use crate::sector::{self, Dev};
use alloc::collections::{BTreeMap, BTreeSet};
use kintsugi::dev::DevError;
use kintsugi::{BlockDevice, BS};

/// Disco sparso: solo i blocchi scritti stanno in memoria (dischi da terabyte).
pub struct Sparse {
    blocks: u64,
    data: BTreeMap<u64, Vec<u8>>,
    rot: bool,
}

impl Sparse {
    pub fn dev(bytes: u64, rotational: bool) -> Dev {
        sector::share(Box::new(Sparse { blocks: bytes / BS as u64, data: BTreeMap::new(), rot: rotational }))
    }
}

impl BlockDevice for Sparse {
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        for (i, c) in buf.chunks_mut(BS).enumerate() {
            match self.data.get(&(lba + i as u64)) {
                Some(b) => c.copy_from_slice(b),
                None => c.fill(0),
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, c) in buf.chunks(BS).enumerate() {
            self.data.insert(lba + i as u64, c.to_vec());
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        Ok(())
    }
    fn rotational(&self) -> bool {
        self.rot
    }
}

const GB: u64 = 2048 * 1024;

fn g(s: &str) -> Guid {
    Guid::parse(s).unwrap()
}

/// SSD di sistema, HDD da 4 TB con un pool Kintsugi e chiavetta USB vergine.
pub fn disks() -> Vec<Disk> {
    let ssd = Sparse::dev(1000 * GB * 512, false);
    let (v, _) = View::load(&ssd, BTreeSet::new());
    let sys = g("A1000000-0000-4000-8000-000000000002");
    let plan = [
        Op::NewTable { disk_guid: g("A1000000-0000-4000-8000-0000000000FF") },
        Op::Create { guid: g("A1000000-0000-4000-8000-000000000001"), first: 2048, sectors: 512 * 2048, kind: Kind::Efi, name: "EFI".into(), format: Format::Fat32 { label: "EFI".into() } },
        Op::Create { guid: sys, first: 2048 + 512 * 2048, sectors: 2 * GB, kind: Kind::Kintsugi, name: "Sistema HaikuOS".into(), format: Format::Kintsugi { compress: true, passphrase: None } },
        Op::Create { guid: g("A1000000-0000-4000-8000-000000000003"), first: 2048 + 512 * 2048 + 2 * GB, sectors: 300 * GB, kind: Kind::BasicData, name: "Windows".into(), format: Format::Wipe },
    ];
    ops::apply(&ssd, &v, &plan, b"demo").unwrap();
    // Contenuto finto «NTFS» per mostrare il riconoscimento.
    let mut ntfs = vec![0u8; 512];
    ntfs[3..11].copy_from_slice(b"NTFS    ");
    sector::write(&ssd, 2048 + 512 * 2048 + 2 * GB, &ntfs).unwrap();
    let protected = BTreeSet::from([sys]);
    let hdd = Sparse::dev(4000 * GB * 512, true);
    let (v, _) = View::load(&hdd, BTreeSet::new());
    let plan = [Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: g("B1000000-0000-4000-8000-000000000001"), first: 2048, sectors: 64 * GB, kind: Kind::Kintsugi, name: "Archivio foto".into(), format: Format::Kintsugi { compress: true, passphrase: None } }];
    ops::apply(&hdd, &v, &plan, b"demo").unwrap();
    let usb = Sparse::dev(64 * GB * 512, false);
    let mut v = vec![
        Disk::new(DiskInfo { model: "Samsung 990 PRO 1 TB".into(), bus: Bus::Nvme }, ssd, protected),
        Disk::new(DiskInfo { model: "WD Red Plus 4 TB".into(), bus: Bus::Sata }, hdd, BTreeSet::new()),
        Disk::new(DiskInfo { model: "Chiavetta USB 64 GB".into(), bus: Bus::Usb }, usb, BTreeSet::new()),
    ];
    v[0].smart = Some(Smart { ok: true, warnings: 0, temperature_c: Some(41), power_on_hours: Some(5210), percent_used: Some(7), media_errors: Some(0) });
    v[1].smart = Some(Smart { ok: true, warnings: 0, temperature_c: Some(38), power_on_hours: Some(31_400), percent_used: None, media_errors: Some(3) });
    v
}

/// Un SSD con una partizione vuota: può entrare nel pool.
pub fn empty_ssd() -> Disk {
    let d = Sparse::dev(1000 * GB * 512, false);
    let (v, _) = View::load(&d, BTreeSet::new());
    let plan = [Op::NewTable { disk_guid: Guid::ZERO }, Op::Create { guid: g("C1000000-0000-4000-8000-000000000001"), first: 2048, sectors: 900 * GB, kind: Kind::BasicData, name: "Vuota".into(), format: Format::Wipe }];
    ops::apply(&d, &v, &plan, b"demo").unwrap();
    Disk::new(DiskInfo { model: "Samsung 990 EVO 1 TB".into(), bus: Bus::Nvme }, d, BTreeSet::new())
}

/// Un pool su quattro dischi da 4 TB (uno guasto) con volumi di protezione diversa.
pub fn pool() -> PoolInfo {
    let tb = 1_000_000_000_000u64;
    PoolInfo {
        devs: ["WD Red 4 TB (1)", "WD Red 4 TB (2)", "WD Red 4 TB (3)", "WD Red 4 TB (4)"].iter().enumerate().map(|(i, n)| PoolDev { name: n.to_string(), bytes: 4 * tb, failed: i == 3, ..Default::default() }).collect(),
        vols: vec![
            PoolVol { name: "Foto di famiglia".into(), protection: Protection::Parity(2), used: Some(640_000_000_000), locked: false, to: None, copies: Copies { every: Every::Hour, hold: 7, count: 34, last: 1_800_000_000 }, ..Default::default() },
            PoolVol { name: "Documenti".into(), protection: Protection::Copies3, used: Some(28_000_000_000), locked: false, to: None, quota: 0, reserve: 200 << 30, ..Default::default() },
            PoolVol { name: "Film".into(), protection: Protection::Parity(1), used: Some(1_900_000_000_000), locked: false, to: None, quota: 3 << 40, reserve: 0, nocase: true, ..Default::default() },
            PoolVol { name: "Cache".into(), protection: Protection::None, used: Some(12_000_000_000), locked: true, to: None, ..Default::default() },
        ],
        work: None,
        cover: None,
    }
}
