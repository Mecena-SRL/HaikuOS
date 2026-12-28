//! Formattare, controllare e riparare i volumi degli altri sistemi (docs/filesystems.md) sopra
//! una partizione. Le librerie vedono solo quella partizione.
use crate::gpt::Part;
use crate::probe::Fs;
use crate::sector::{self, Dev, SECTOR};
use haiku_vol::{Disk, Error, Report};

/// La partizione a byte.
struct Slice<'a> {
    d: &'a Dev,
    first: u64,
    sectors: u64,
}

impl Slice<'_> {
    /// Settori toccati da `len` byte da `off`: primo, quanti, scarto nel primo.
    fn span(&self, off: u64, len: usize) -> Result<(u64, u64, usize), Error> {
        let end = off.checked_add(len as u64).filter(|&e| e <= self.len()).ok_or(Error::Io)?;
        let a = off / SECTOR;
        Ok((self.first + a, end.div_ceil(SECTOR) - a, (off % SECTOR) as usize))
    }
}

impl Disk for Slice<'_> {
    fn len(&self) -> u64 {
        self.sectors * SECTOR
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        let (lba, n, skip) = self.span(off, buf.len())?;
        let all = sector::read(self.d, lba, n).map_err(|_| Error::Io)?;
        buf.copy_from_slice(&all[skip..skip + buf.len()]);
        Ok(())
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error> {
        let (lba, n, skip) = self.span(off, data.len())?;
        if skip == 0 && data.len() as u64 == n * SECTOR {
            return sector::write(self.d, lba, data).map_err(|_| Error::Io);
        }
        let mut all = sector::read(self.d, lba, n).map_err(|_| Error::Io)?;
        all[skip..skip + data.len()].copy_from_slice(data);
        sector::write(self.d, lba, &all).map_err(|_| Error::Io)
    }
    fn flush(&mut self) -> Result<(), Error> {
        sector::flush(self.d).map_err(|_| Error::Io)
    }
}

fn slice<'a>(d: &'a Dev, p: &Part) -> Slice<'a> {
    Slice { d, first: p.first, sectors: p.sectors() }
}

pub fn exfat(d: &Dev, p: &Part, label: &str, serial: u32) -> Result<(), Error> {
    haiku_fatfs::exfat::format(&mut slice(d, p), label, serial)
}
pub fn ntfs(d: &Dev, p: &Part, label: &str, serial: u64) -> Result<(), Error> {
    haiku_ntfs::format(&mut slice(d, p), label, serial)
}
pub fn ext4(d: &Dev, p: &Part, label: &str, serial: u64) -> Result<(), Error> {
    haiku_ext::format(&mut slice(d, p), label, serial)
}

pub fn hfs(d: &Dev, p: &Part, label: &str, serial: u64) -> Result<(), Error> {
    haiku_macfs::format(&mut slice(d, p), label, serial)
}
pub fn btrfs(d: &Dev, p: &Part, label: &str, serial: u64) -> Result<(), Error> {
    haiku_linuxfs::btrfs::format(&mut slice(d, p), label, serial)
}

pub fn apfs(d: &Dev, p: &Part, label: &str, serial: u64) -> Result<(), Error> {
    haiku_macfs::format_apfs(&mut slice(d, p), label, serial)
}
pub fn xfs(d: &Dev, p: &Part, label: &str, serial: u64) -> Result<(), Error> {
    haiku_linuxfs::xfs::format(&mut slice(d, p), label, serial)
}
pub fn ext_old(d: &Dev, p: &Part, label: &str, serial: u64, version: u8) -> Result<(), Error> {
    haiku_ext::format_as(&mut slice(d, p), label, serial, version)
}

/// Il controllo tiene tabelle e record in memoria: oltre questa misura non si prova.
fn limit(fs: &Fs) -> u64 {
    match fs {
        Fs::Ntfs => 32 << 30,
        _ => 128 << 30,
    }
}

/// Controlla (`fix` falso: non scrive) o ripara. `None`: formato senza controllo, o volume troppo grande.
pub fn check(d: &Dev, p: &Part, fs: &Fs, fix: bool) -> Option<Result<Report, Error>> {
    if p.sectors().saturating_mul(SECTOR) > limit(fs) {
        return None;
    }
    let mut s = slice(d, p);
    Some(match fs {
        Fs::Fat | Fs::Fat32 | Fs::ExFat if fix => haiku_fatfs::repair(&mut s),
        Fs::Fat | Fs::Fat32 | Fs::ExFat => haiku_fatfs::check(&mut s),
        Fs::Ntfs if fix => haiku_ntfs::repair(&mut s),
        Fs::Ntfs => haiku_ntfs::check(&mut s),
        Fs::Ext if fix => haiku_ext::repair(&mut s),
        Fs::Ext => haiku_ext::check(&mut s),
        Fs::HfsPlus if fix => haiku_macfs::repair(&mut s),
        Fs::HfsPlus => haiku_macfs::check(&mut s),
        // Btrfs e XFS: si riparano solo superblocchi, copie e contatori.
        Fs::Btrfs if fix => haiku_linuxfs::btrfs::repair(&mut s),
        Fs::Btrfs => haiku_linuxfs::btrfs::check(&mut s),
        Fs::Xfs if fix => haiku_linuxfs::xfs::repair(&mut s),
        Fs::Xfs => haiku_linuxfs::xfs::check(&mut s),
        // APFS: solo controllo.
        Fs::Apfs if !fix => haiku_macfs::check_apfs(&mut s),
        _ => return None,
    })
}
