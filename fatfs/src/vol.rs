//! Un volume: geometria, catene di cluster, lettura di cartelle e file.

use alloc::string::String;
use alloc::vec::Vec;

use crate::{dir, le16, le32, le64, Blocks, Disk, Entry, Error};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fat12,
    Fat16,
    Fat32,
    ExFat,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Fat12 => "FAT12",
            Kind::Fat16 => "FAT16",
            Kind::Fat32 => "FAT32",
            Kind::ExFat => "exFAT",
        }
    }
}

/// Byte di una cartella al massimo: 65536 voci FAT; exFAT ne ammette di più, qui no.
const DIR_MAX: u64 = 2 << 20;

/// Un volume riconosciuto. Non tiene il disco: lo si passa a ogni lettura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub kind: Kind,
    /// Byte del volume.
    pub bytes: u64,
    /// Inizio del volume, della FAT e dell'area dei cluster, in byte dall'inizio del disco.
    pub(crate) base: u64,
    pub(crate) fat: u64,
    pub(crate) heap: u64,
    pub(crate) cluster: u64,
    pub(crate) clusters: u32,
    /// Byte di una FAT, e copie da tenere uguali a partire da `fat`.
    pub(crate) fat_len: u64,
    pub(crate) copies: u64,
    /// FAT32: posizione del settore FSInfo (0 = non c'è).
    pub(crate) info: u64,
    pub(crate) root: Root,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Root {
    Cluster(u32),
    /// FAT12/16: area fissa (posizione, byte).
    Fixed(u64, u64),
}

impl Volume {
    /// Legge il settore di avvio del volume che sta in `len` byte da `base`.
    pub fn mount<B: Blocks>(d: &mut Disk<B>, base: u64, len: u64) -> Result<Volume, Error> {
        let mut b = [0u8; 512];
        if len < 512 {
            return Err(Error::Format);
        }
        d.read_at(base, &mut b)?;
        if b[510..] != [0x55, 0xAA] {
            return Err(Error::Format);
        }
        let v = if &b[3..11] == b"EXFAT   " { exfat(&b, base)? } else { fat(&b, base)? };
        // La FAT copre tutti i cluster, e l'ultimo cluster sta nella partizione.
        let end = v.heap - base + v.clusters as u64 * v.cluster;
        if end > len || end > v.bytes {
            return Err(Error::Corrupt);
        }
        Ok(v)
    }

    /// Quanti cluster ha: `writable` tiene un bit per ognuno.
    pub fn clusters(&self) -> u32 {
        self.clusters
    }

    /// La cartella principale.
    pub fn root(&self) -> Entry {
        let first = match self.root {
            Root::Cluster(c) => c,
            Root::Fixed(..) => 0,
        };
        Entry { name: String::new(), is_dir: true, hidden: false, size: 0, modified: None, first, contiguous: false, valid: 0 }
    }

    /// Etichetta del volume, se c'è (sta nella cartella principale).
    pub fn label<B: Blocks>(&self, d: &mut Disk<B>) -> Result<Option<String>, Error> {
        let raw = self.dir_bytes(d, &self.root())?;
        Ok(if self.kind == Kind::ExFat { dir::ex_label(&raw) } else { dir::fat_label(&raw) })
    }

    /// Le voci di una cartella, senza "." e "..".
    pub fn list<B: Blocks>(&self, d: &mut Disk<B>, e: &Entry) -> Result<Vec<Entry>, Error> {
        if !e.is_dir {
            return Err(Error::Format);
        }
        let raw = self.dir_bytes(d, e)?;
        Ok(if self.kind == Kind::ExFat { dir::ex_entries(&raw) } else { dir::fat_entries(&raw) })
    }

    /// Tutto il contenuto di un file, al massimo `max` byte.
    pub fn read<B: Blocks>(&self, d: &mut Disk<B>, e: &Entry, max: u32) -> Result<Vec<u8>, Error> {
        if e.is_dir {
            return Err(Error::IsDir);
        }
        if e.size > max as u64 {
            return Err(Error::TooBig);
        }
        let mut out = alloc::vec![0u8; e.size as usize];
        let valid = e.valid.min(e.size) as usize;
        let mut at = 0usize;
        for (off, len) in self.runs(d, e, valid as u64)? {
            let n = (len.min((valid - at) as u64)) as usize;
            d.read_at(off, &mut out[at..at + n])?;
            at += n;
        }
        Ok(out)
    }

    pub(crate) fn at(&self, c: u32) -> Result<u64, Error> {
        if c < 2 || c - 2 >= self.clusters {
            return Err(Error::Corrupt);
        }
        Ok(self.heap + (c - 2) as u64 * self.cluster)
    }

    /// Cluster dopo `c`; `None` = fine della catena.
    fn next<B: Blocks>(&self, d: &mut Disk<B>, c: u32) -> Result<Option<u32>, Error> {
        let mut b = [0u8; 4];
        let (v, end) = match self.kind {
            Kind::Fat12 => {
                d.read_at(self.fat + c as u64 * 3 / 2, &mut b[..2])?;
                let v = le16(&b, 0);
                ((if c & 1 != 0 { v >> 4 } else { v & 0xFFF }) as u32, 0xFF8)
            }
            Kind::Fat16 => {
                d.read_at(self.fat + c as u64 * 2, &mut b[..2])?;
                (le16(&b, 0) as u32, 0xFFF8)
            }
            Kind::Fat32 => {
                d.read_at(self.fat + c as u64 * 4, &mut b)?;
                (le32(&b, 0) & 0x0FFF_FFFF, 0x0FFF_FFF8)
            }
            Kind::ExFat => {
                d.read_at(self.fat + c as u64 * 4, &mut b)?;
                (le32(&b, 0), 0xFFFF_FFF8)
            }
        };
        if v >= end {
            return Ok(None);
        }
        self.at(v).map(|_| Some(v)) // cluster libero, guasto o fuori: errore
    }

    /// Tratti di disco (posizione, byte) che coprono `need` byte di `e`, uniti se di fila.
    fn runs<B: Blocks>(&self, d: &mut Disk<B>, e: &Entry, need: u64) -> Result<Vec<(u64, u64)>, Error> {
        let mut out: Vec<(u64, u64)> = Vec::new();
        if need == 0 {
            return Ok(out);
        }
        let n = need.div_ceil(self.cluster);
        if n > self.clusters as u64 {
            return Err(Error::Corrupt);
        }
        let first = self.at(e.first)?;
        if e.contiguous {
            self.at(e.first.checked_add(n as u32 - 1).ok_or(Error::Corrupt)?)?;
            out.push((first, n * self.cluster));
            return Ok(out);
        }
        out.push((first, self.cluster));
        let mut c = e.first;
        for _ in 1..n {
            c = self.next(d, c)?.ok_or(Error::Corrupt)?; // catena più corta del file
            self.push(&mut out, c)?;
        }
        Ok(out)
    }

    pub(crate) fn push(&self, out: &mut Vec<(u64, u64)>, c: u32) -> Result<(), Error> {
        let at = self.at(c)?;
        match out.last_mut() {
            Some((a, l)) if *a + *l == at => *l += self.cluster,
            _ => out.push((at, self.cluster)),
        }
        Ok(())
    }

    /// I byte di una cartella. La lunghezza la dice la catena (exFAT: anche la voce).
    fn dir_bytes<B: Blocks>(&self, d: &mut Disk<B>, e: &Entry) -> Result<Vec<u8>, Error> {
        self.dir_runs(d, e).and_then(|r| gather(d, &r))
    }

    /// Dove sta una cartella sul disco: tratti (posizione, byte) in ordine.
    pub(crate) fn dir_runs<B: Blocks>(&self, d: &mut Disk<B>, e: &Entry) -> Result<Vec<(u64, u64)>, Error> {
        Ok(match self.root {
            Root::Fixed(at, len) if e.first == 0 => alloc::vec![(at, len)],
            _ if e.contiguous => {
                if e.size > DIR_MAX {
                    return Err(Error::TooBig);
                }
                self.runs(d, e, e.size)?
            }
            _ => {
                let mut out = Vec::new();
                let (mut c, mut n) = (e.first, 0u64);
                self.push(&mut out, c)?;
                while let Some(x) = self.next(d, c)? {
                    n += self.cluster;
                    if n >= DIR_MAX {
                        return Err(Error::TooBig); // o una catena ad anello
                    }
                    self.push(&mut out, x)?;
                    c = x;
                }
                out
            }
        })
    }

    /// Tutti i cluster di `e`, fino alla fine della catena (che può essere più lunga del file).
    pub(crate) fn chain<B: Blocks>(&self, d: &mut Disk<B>, e: &Entry) -> Result<Vec<u32>, Error> {
        let mut out = Vec::new();
        if e.first == 0 {
            return Ok(out);
        }
        self.at(e.first)?;
        if e.contiguous {
            let n = u32::try_from(e.size.div_ceil(self.cluster).max(1)).map_err(|_| Error::Corrupt)?;
            let last = e.first.checked_add(n - 1).ok_or(Error::Corrupt)?;
            self.at(last)?;
            return Ok((e.first..=last).collect());
        }
        let mut c = e.first;
        out.push(c);
        while let Some(x) = self.next(d, c)? {
            if out.len() >= self.clusters as usize {
                return Err(Error::Corrupt); // catena ad anello
            }
            out.push(x);
            c = x;
        }
        Ok(out)
    }
}

/// I byte di una fila di tratti.
pub(crate) fn gather<B: Blocks>(d: &mut Disk<B>, runs: &[(u64, u64)]) -> Result<Vec<u8>, Error> {
    let mut raw = Vec::new();
    for &(off, len) in runs {
        let k = raw.len();
        raw.resize(k + len as usize, 0);
        d.read_at(off, &mut raw[k..])?;
    }
    Ok(raw)
}

fn fat(b: &[u8], base: u64) -> Result<Volume, Error> {
    let bps = le16(b, 11) as u64;
    let (spc, reserved, fats) = (b[13] as u64, le16(b, 14) as u64, b[16] as u64);
    let root_entries = le16(b, 17) as u64;
    let nz = |a: u64, b: u64| if a != 0 { a } else { b };
    let total = nz(le16(b, 19) as u64, le32(b, 32) as u64);
    let fat32 = le16(b, 22) == 0;
    let fat_len = nz(le16(b, 22) as u64, le32(b, 36) as u64);
    if !matches!(bps, 512 | 1024 | 2048 | 4096)
        || !spc.is_power_of_two()
        || reserved == 0
        || !(1..=2).contains(&fats)
        || fat_len == 0
        || fat32 != (root_entries == 0)
        || !matches!(b[21], 0xF0 | 0xF8..=0xFF)
    {
        return Err(Error::Format);
    }
    let root_at = reserved + fats * fat_len;
    let data = root_at + (root_entries * 32).div_ceil(bps);
    let clusters = total.checked_sub(data).ok_or(Error::Corrupt)? / spc;
    if clusters == 0 || clusters > 0x0FFF_FFF5 {
        return Err(Error::Corrupt);
    }
    // Il tipo lo dice il numero di cluster; con i campi FAT32 è FAT32 anche se sono pochi (Linux).
    let kind = match clusters {
        _ if fat32 => Kind::Fat32,
        0..=4084 => Kind::Fat12,
        4085..=65524 => Kind::Fat16,
        _ => return Err(Error::Corrupt),
    };
    let table = match kind {
        Kind::Fat12 => ((clusters + 2) * 3).div_ceil(2),
        Kind::Fat16 => (clusters + 2) * 2,
        _ => (clusters + 2) * 4,
    };
    if table > fat_len * bps {
        return Err(Error::Corrupt);
    }
    // FAT32 può tenere aggiornata una sola copia della FAT (bit 7 di ExtFlags).
    let flags = le16(b, 40) as u64;
    let active = if fat32 && flags & 0x80 != 0 { flags & 0xF } else { 0 };
    if active >= fats {
        return Err(Error::Corrupt);
    }
    Ok(Volume {
        kind,
        base,
        fat_len: fat_len * bps,
        copies: if fat32 && flags & 0x80 != 0 { 1 } else { fats },
        info: match le16(b, 48) as u64 {
            s if fat32 && s > 0 && s < reserved => base + s * bps,
            _ => 0,
        },
        bytes: total * bps,
        fat: base + (reserved + active * fat_len) * bps,
        heap: base + data * bps,
        cluster: spc * bps,
        clusters: clusters as u32,
        root: if fat32 { Root::Cluster(le32(b, 44) & 0x0FFF_FFFF) } else { Root::Fixed(base + root_at * bps, root_entries * 32) },
    })
}

fn exfat(b: &[u8], base: u64) -> Result<Volume, Error> {
    let (bits, spc_bits) = (b[108] as u32, b[109] as u32);
    // Due FAT (TexFAT) non si usano in pratica.
    if !(9..=12).contains(&bits) || spc_bits > 25 - bits || b[110] != 1 {
        return Err(Error::Format);
    }
    let (fat_at, fat_len, heap) = (le32(b, 80) as u64, le32(b, 84) as u64, le32(b, 88) as u64);
    let clusters = le32(b, 92);
    let bytes = le64(b, 72).checked_mul(1 << bits).ok_or(Error::Corrupt)?;
    if clusters == 0 || clusters > 0xFFFF_FFF5 || (clusters as u64 + 2) * 4 > fat_len << bits || fat_at + fat_len > heap {
        return Err(Error::Corrupt);
    }
    Ok(Volume {
        kind: Kind::ExFat,
        base,
        fat_len: fat_len << bits,
        copies: 1,
        info: 0,
        bytes,
        fat: base + (fat_at << bits),
        heap: base + (heap << bits),
        cluster: 1 << (bits + spc_bits),
        clusters,
        root: Root::Cluster(le32(b, 96)),
    })
}
