//! Tabella delle partizioni GUID (UEFI 2.10, cap. 5): lettura, scrittura, verifica e riparazione.
//! MBR protettiva in LBA 0, intestazione primaria in LBA 1, 128 voci da 128 byte da LBA 2,
//! copia di riserva (voci e intestazione) in fondo al disco. CRC32 su intestazione e voci.
use crate::prelude::*;

use crate::sector::{self, Dev, SECTOR};

pub const ENTRIES: usize = 128;
pub const ENTRY_SIZE: usize = 128;
const ARRAY_SECTORS: u64 = (ENTRIES * ENTRY_SIZE) as u64 / SECTOR;
/// Allineamento delle partizioni: 1 MiB (2048 settori), buono per SSD, HDD 4Kn e RAID.
pub const ALIGN: u64 = 2048;
/// Byte per settore logico della tabella.
pub const SECTOR_BYTES: u64 = 512;

/// GUID nell'ordine dei byte su disco (i primi tre campi little-endian).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, PartialOrd, Ord)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    pub const ZERO: Guid = Guid([0; 16]);

    /// Dal testo canonico "XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX".
    pub fn parse(s: &str) -> Option<Guid> {
        let h: Vec<u8> = s.bytes().filter(|c| *c != b'-').collect();
        if h.len() != 32 {
            return None;
        }
        let mut raw = [0u8; 16];
        for i in 0..16 {
            raw[i] = u8::from_str_radix(core::str::from_utf8(&h[2 * i..2 * i + 2]).ok()?, 16).ok()?;
        }
        let mut g = raw;
        g[0..4].reverse();
        g[4..6].reverse();
        g[6..8].reverse();
        Some(Guid(g))
    }

    pub fn text(&self) -> String {
        let mut r = self.0;
        r[0..4].reverse();
        r[4..6].reverse();
        r[6..8].reverse();
        let h: Vec<String> = r.iter().map(|b| format!("{:02X}", b)).collect();
        format!("{}-{}-{}-{}-{}", h[0..4].concat(), h[4..6].concat(), h[6..8].concat(), h[8..10].concat(), h[10..16].concat())
    }

    /// GUID casuale versione 4 (RFC 4122).
    pub fn random(rng: &mut kintsugi::crypto::Rng) -> Guid {
        let mut b: [u8; 16] = rng.bytes();
        b[7] = (b[7] & 0x0F) | 0x40;
        b[8] = (b[8] & 0x3F) | 0x80;
        Guid(b)
    }
}

/// Tipo di partizione (GUID del tipo) con il nome mostrato all'utente.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Kintsugi,
    Efi,
    /// «BIOS boot»: ospita il nucleo di GRUB per l'avvio BIOS da disco GPT.
    BiosBoot,
    BasicData,
    Linux,
    LinuxSwap,
    Apfs,
    HaikuBfs,
    Other(Guid),
}

pub const KINTSUGI_TYPE: &str = "4B494E54-5355-4749-A0B0-4861696B754F";

impl Kind {
    pub const CHOICES: [Kind; 6] = [Kind::Kintsugi, Kind::BasicData, Kind::Efi, Kind::Linux, Kind::LinuxSwap, Kind::HaikuBfs];

    pub fn guid(&self) -> Guid {
        let s = match self {
            Kind::Kintsugi => KINTSUGI_TYPE,
            Kind::Efi => "C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
            Kind::BiosBoot => "21686148-6449-6E6F-744E-656564454649",
            Kind::BasicData => "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7",
            Kind::Linux => "0FC63DAF-8483-4772-8E79-3D69D8477DE4",
            Kind::LinuxSwap => "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F",
            Kind::Apfs => "7C3457EF-0000-11AA-AA11-00306543ECAC",
            Kind::HaikuBfs => "42465331-3BA3-10F1-802A-4861696B7521",
            Kind::Other(g) => return *g,
        };
        Guid::parse(s).unwrap()
    }

    pub fn from_guid(g: Guid) -> Kind {
        for k in [Kind::Kintsugi, Kind::Efi, Kind::BiosBoot, Kind::BasicData, Kind::Linux, Kind::LinuxSwap, Kind::Apfs, Kind::HaikuBfs] {
            if k.guid() == g {
                return k;
            }
        }
        Kind::Other(g)
    }

    pub fn name(&self) -> &'static str {
        match self {
            Kind::Kintsugi => "Kintsugi (HaikuOS)",
            Kind::Efi => "Sistema EFI",
            Kind::BiosBoot => "Avvio BIOS",
            Kind::BasicData => "Dati (Windows, FAT, exFAT)",
            Kind::Linux => "Linux",
            Kind::LinuxSwap => "Swap Linux",
            Kind::Apfs => "Apple APFS",
            Kind::HaikuBfs => "Haiku BFS",
            Kind::Other(_) => "Sconosciuto",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    pub guid: Guid,
    /// Primo e ultimo settore (inclusi).
    pub first: u64,
    pub last: u64,
    pub attrs: u64,
    pub name: String,
}

impl Part {
    pub fn sectors(&self) -> u64 {
        self.last + 1 - self.first
    }
    pub fn bytes(&self) -> u64 {
        self.sectors() * SECTOR
    }
}

/// Attributo "richiesta dalla piattaforma" (bit 0): la usiamo per le partizioni di sistema.
pub const ATTR_REQUIRED: u64 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub disk_guid: Guid,
    /// Settori del disco.
    pub sectors: u64,
    pub parts: Vec<Part>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GptError {
    Io,
    /// Né la copia primaria né quella di riserva sono valide.
    NoTable,
    TooSmall,
    Overlap,
    OutOfRange,
    TooMany,
    BadName,
}

/// Stato delle due copie lette dal disco.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Health {
    pub primary: bool,
    pub backup: bool,
    pub protective_mbr: bool,
}

impl Health {
    pub fn ok(&self) -> bool {
        self.primary && self.backup && self.protective_mbr
    }
}

/// CRC32 IEEE 802.3 (polinomio riflesso 0xEDB88320), come richiesto dalla GPT.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

impl Table {
    pub fn new(sectors: u64, disk_guid: Guid) -> Table {
        Table { disk_guid, sectors, parts: Vec::new() }
    }
    pub fn first_usable(&self) -> u64 {
        2 + ARRAY_SECTORS
    }
    pub fn last_usable(&self) -> u64 {
        self.sectors - 2 - ARRAY_SECTORS
    }
    /// Primo e ultimo settore utili allineati a 1 MiB.
    pub fn aligned_area(&self) -> (u64, u64) {
        let a = (self.first_usable() + ALIGN - 1) / ALIGN * ALIGN;
        let b = (self.last_usable() + 1) / ALIGN * ALIGN;
        (a, b.saturating_sub(1))
    }

    /// Spazi liberi allineati (primo, ultimo settore inclusi), in ordine.
    pub fn free(&self) -> Vec<(u64, u64)> {
        let (a, b) = self.aligned_area();
        let mut parts: Vec<&Part> = self.parts.iter().collect();
        parts.sort_by_key(|p| p.first);
        let mut out = Vec::new();
        let mut cur = a;
        for p in parts {
            if p.first > cur {
                let end = p.first / ALIGN * ALIGN;
                if end > cur {
                    out.push((cur, end - 1));
                }
            }
            cur = cur.max((p.last + 1 + ALIGN - 1) / ALIGN * ALIGN);
        }
        if cur <= b {
            out.push((cur, b));
        }
        out
    }

    pub fn validate(&self) -> Result<(), GptError> {
        if self.sectors < 2 * (2 + ARRAY_SECTORS) + ALIGN * 2 {
            return Err(GptError::TooSmall);
        }
        if self.parts.len() > ENTRIES {
            return Err(GptError::TooMany);
        }
        let mut v: Vec<&Part> = self.parts.iter().collect();
        v.sort_by_key(|p| p.first);
        for p in &v {
            if p.first < self.first_usable() || p.last > self.last_usable() || p.last < p.first {
                return Err(GptError::OutOfRange);
            }
            if p.name.encode_utf16().count() > 36 {
                return Err(GptError::BadName);
            }
        }
        for w in v.windows(2) {
            if w[0].last >= w[1].first {
                return Err(GptError::Overlap);
            }
        }
        Ok(())
    }

    fn entries(&self) -> Vec<u8> {
        let mut a = vec![0u8; ENTRIES * ENTRY_SIZE];
        for (i, p) in self.parts.iter().enumerate() {
            let e = &mut a[i * ENTRY_SIZE..(i + 1) * ENTRY_SIZE];
            e[0..16].copy_from_slice(&p.kind.guid().0);
            e[16..32].copy_from_slice(&p.guid.0);
            e[32..40].copy_from_slice(&p.first.to_le_bytes());
            e[40..48].copy_from_slice(&p.last.to_le_bytes());
            e[48..56].copy_from_slice(&p.attrs.to_le_bytes());
            for (j, u) in p.name.encode_utf16().take(36).enumerate() {
                e[56 + 2 * j..58 + 2 * j].copy_from_slice(&u.to_le_bytes());
            }
        }
        a
    }

    fn header(&self, my: u64, alt: u64, entries_lba: u64, array_crc: u32) -> Vec<u8> {
        let mut h = vec![0u8; SECTOR as usize];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&my.to_le_bytes());
        h[32..40].copy_from_slice(&alt.to_le_bytes());
        h[40..48].copy_from_slice(&self.first_usable().to_le_bytes());
        h[48..56].copy_from_slice(&self.last_usable().to_le_bytes());
        h[56..72].copy_from_slice(&self.disk_guid.0);
        h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
        h[80..84].copy_from_slice(&(ENTRIES as u32).to_le_bytes());
        h[84..88].copy_from_slice(&(ENTRY_SIZE as u32).to_le_bytes());
        h[88..92].copy_from_slice(&array_crc.to_le_bytes());
        let c = crc32(&h[..92]);
        h[16..20].copy_from_slice(&c.to_le_bytes());
        h
    }

    fn protective_mbr(&self) -> Vec<u8> {
        let mut m = vec![0u8; SECTOR as usize];
        let e = 446;
        m[e + 1..e + 4].copy_from_slice(&[0x00, 0x02, 0x00]);
        m[e + 4] = 0xEE;
        m[e + 5..e + 8].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
        m[e + 8..e + 12].copy_from_slice(&1u32.to_le_bytes());
        let size = (self.sectors - 1).min(0xFFFF_FFFF) as u32;
        m[e + 12..e + 16].copy_from_slice(&size.to_le_bytes());
        m[510] = 0x55;
        m[511] = 0xAA;
        m
    }

    /// Scrive la tabella: prima la copia di riserva, poi la primaria, poi la MBR protettiva, con
    /// barriere in mezzo. Un'interruzione lascia sempre almeno una copia valida.
    pub fn write(&self, d: &Dev) -> Result<(), GptError> {
        self.validate()?;
        let n = self.sectors;
        let arr = self.entries();
        let ac = crc32(&arr);
        let backup_arr = n - 1 - ARRAY_SECTORS;
        let io = |r: Result<(), ()>| r.map_err(|_| GptError::Io);
        io(sector::write(d, backup_arr, &arr))?;
        io(sector::write(d, n - 1, &self.header(n - 1, 1, backup_arr, ac)))?;
        io(sector::flush(d))?;
        io(sector::write(d, 2, &arr))?;
        io(sector::write(d, 1, &self.header(1, n - 1, 2, ac)))?;
        io(sector::flush(d))?;
        io(sector::write(d, 0, &self.protective_mbr()))?;
        io(sector::flush(d))
    }

    fn parse_copy(d: &Dev, lba: u64, sectors: u64) -> Option<Table> {
        let h = sector::read(d, lba, 1).ok()?;
        if &h[0..8] != b"EFI PART" {
            return None;
        }
        let hs = u32le(&h, 12) as usize;
        if !(92..=SECTOR as usize).contains(&hs) {
            return None;
        }
        let mut hh = h[..hs].to_vec();
        hh[16..20].fill(0);
        if crc32(&hh) != u32le(&h, 16) || u64le(&h, 24) != lba {
            return None;
        }
        let n = u32le(&h, 80) as usize;
        let es = u32le(&h, 84) as usize;
        if es < 128 || es % 8 != 0 || n == 0 || n > 4096 {
            return None;
        }
        let elba = u64le(&h, 72);
        let bytes = n * es;
        let arr = sector::read(d, elba, (bytes as u64 + SECTOR - 1) / SECTOR).ok()?;
        if crc32(&arr[..bytes]) != u32le(&h, 88) {
            return None;
        }
        let mut disk_guid = [0u8; 16];
        disk_guid.copy_from_slice(&h[56..72]);
        let mut t = Table::new(sectors, Guid(disk_guid));
        for i in 0..n {
            let e = &arr[i * es..i * es + es];
            if e[0..16].iter().all(|b| *b == 0) {
                continue;
            }
            let mut tg = [0u8; 16];
            tg.copy_from_slice(&e[0..16]);
            let mut ug = [0u8; 16];
            ug.copy_from_slice(&e[16..32]);
            let units: Vec<u16> = (0..36).map(|j| u16::from_le_bytes([e[56 + 2 * j], e[57 + 2 * j]])).take_while(|u| *u != 0).collect();
            t.parts.push(Part {
                kind: Kind::from_guid(Guid(tg)),
                guid: Guid(ug),
                first: u64le(e, 32),
                last: u64le(e, 40),
                attrs: u64le(e, 48),
                name: String::from_utf16_lossy(&units),
            });
        }
        if t.parts.len() > ENTRIES {
            t.parts.truncate(ENTRIES);
        }
        Some(t)
    }

    /// Legge la tabella: la primaria se valida, altrimenti la copia di riserva.
    pub fn read(d: &Dev) -> Result<(Table, Health), GptError> {
        let n = sector::sectors(d);
        if n < 2 * (2 + ARRAY_SECTORS) + 2 {
            return Err(GptError::TooSmall);
        }
        let p = Self::parse_copy(d, 1, n);
        let b = Self::parse_copy(d, n - 1, n);
        let mbr = sector::read(d, 0, 1).map_err(|_| GptError::Io)?;
        let pm = mbr[510] == 0x55 && mbr[511] == 0xAA && mbr[446 + 4] == 0xEE;
        let health = Health { primary: p.is_some(), backup: b.is_some(), protective_mbr: pm };
        match p.or(b) {
            Some(t) if t.validate().is_ok() => Ok((t, health)),
            _ => Err(GptError::NoTable),
        }
    }

    /// Riscrive le copie mancanti o rotte da quella valida (primo soccorso della tabella).
    pub fn repair(d: &Dev) -> Result<Health, GptError> {
        let (t, h) = Self::read(d)?;
        if !h.ok() {
            t.write(d)?;
        }
        Ok(h)
    }
}
