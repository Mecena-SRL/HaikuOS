//! Operazioni in coda (come GParted): si preparano, si vedono in anteprima sul modello del
//! disco (`simulate`) e solo alla fine si applicano (`apply`), una alla volta e nell'ordine sicuro.
//! Ogni operazione è prima validata: niente sovrapposizioni, allineamento a 1 MiB, partizioni
//! di sistema protette, nessuna riduzione sotto lo spazio occupato.
use crate::prelude::*;

use crate::fat32;
use crate::gpt::{Guid, Kind, Part, Table, ALIGN};
use crate::probe::{self, Fs, Volume};
use crate::sector::{self, Dev, SECTOR, SPB};
use kintsugi::{BlockDevice, FsOpts, Pool};
use alloc::collections::{BTreeMap, BTreeSet};

/// Taglia minima di una partizione: 8 MiB.
pub const MIN_SECTORS: u64 = 8 * ALIGN;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Format {
    /// Cancella le firme: la partizione risulta vuota.
    Wipe,
    Kintsugi { compress: bool, passphrase: Option<String> },
    Fat32 { label: String },
    ExFat { label: String },
    Ntfs { label: String },
    Ext4 { label: String },
    HfsPlus { label: String },
    Btrfs { label: String },
    Apfs { label: String },
    Xfs { label: String },
    Ext3 { label: String },
    Ext2 { label: String },
}

impl Format {
    pub fn name(&self) -> &'static str {
        match self {
            Format::Wipe => "nessuno",
            Format::Kintsugi { passphrase: Some(_), .. } => "Kintsugi cifrato",
            Format::Kintsugi { .. } => "Kintsugi",
            Format::Fat32 { .. } => "FAT32",
            Format::ExFat { .. } => "exFAT",
            Format::Ntfs { .. } => "NTFS",
            Format::Ext4 { .. } => "ext4",
            Format::HfsPlus { .. } => "HFS+",
            Format::Btrfs { .. } => "Btrfs",
            Format::Apfs { .. } => "APFS",
            Format::Xfs { .. } => "XFS",
            Format::Ext3 { .. } => "ext3",
            Format::Ext2 { .. } => "ext2",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// Nuova tabella GPT vuota (inizializza il disco).
    NewTable { disk_guid: Guid },
    Create { guid: Guid, first: u64, sectors: u64, kind: Kind, name: String, format: Format },
    Delete { guid: Guid },
    /// Nuova lunghezza in settori (l'inizio resta fermo).
    Resize { guid: Guid, sectors: u64 },
    Rename { guid: Guid, name: String },
    SetKind { guid: Guid, kind: Kind },
    Format { guid: Guid, format: Format },
}

impl Op {
    /// Descrizione per la lista delle operazioni in sospeso.
    pub fn describe(&self, v: &View) -> String {
        let name = |g: &Guid| v.part(*g).map(|p| if p.name.is_empty() { "partizione".to_string() } else { p.name.clone() }).unwrap_or_else(|| "partizione".into());
        match self {
            Op::NewTable { .. } => "Inizializza il disco con una tabella GPT vuota".into(),
            Op::Create { sectors, name, format, .. } => format!("Crea \"{}\" da {} ({})", name, human(sectors * SECTOR), format.name()),
            Op::Delete { guid } => format!("Elimina \"{}\"", name(guid)),
            Op::Resize { guid, sectors } => format!("Ridimensiona \"{}\" a {}", name(guid), human(sectors * SECTOR)),
            Op::Rename { guid, name: n } => format!("Rinomina \"{}\" in \"{}\"", name(guid), n),
            Op::SetKind { guid, kind } => format!("Tipo di \"{}\": {}", name(guid), kind.name()),
            Op::Format { guid, format } => format!("Formatta \"{}\" come {}", name(guid), format.name()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpError {
    NoTable,
    NotFound,
    Overlap,
    OutOfRange,
    Misaligned,
    TooSmall,
    /// Partizione di sistema o in uso: operazione distruttiva rifiutata.
    Protected,
    /// Ridurre sotto lo spazio occupato.
    DataLoss,
    Unsupported(&'static str),
    BadName,
    Io,
    Fs(String),
}

impl OpError {
    pub fn text(&self) -> String {
        match self {
            OpError::NoTable => "il disco non ha una tabella delle partizioni: inizializzalo".into(),
            OpError::NotFound => "partizione non trovata".into(),
            OpError::Overlap => "si sovrapporrebbe a un'altra partizione".into(),
            OpError::OutOfRange => "fuori dallo spazio del disco".into(),
            OpError::Misaligned => "inizio e taglia devono essere multipli di 1 MiB".into(),
            OpError::TooSmall => "troppo piccola".into(),
            OpError::Protected => "partizione di sistema in uso: non si può".into(),
            OpError::DataLoss => "più piccola dello spazio occupato: si perderebbero dati".into(),
            OpError::Unsupported(s) => (*s).into(),
            OpError::BadName => "nome troppo lungo (massimo 36 caratteri)".into(),
            OpError::Io => "errore del disco".into(),
            OpError::Fs(s) => format!("file system: {s}"),
        }
    }
}

/// Modello del disco: tabella, volumi riconosciuti e partizioni protette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub sectors: u64,
    pub table: Option<Table>,
    pub vols: BTreeMap<Guid, Volume>,
    /// Partizioni in uso dal sistema (pool di avvio montato): niente operazioni distruttive,
    /// niente ridimensionamento né verifica da qui (il pool è già aperto dal sistema).
    pub protected: BTreeSet<Guid>,
    /// Il disco intero è in uso dal sistema (pool senza tabella delle partizioni).
    pub busy: bool,
}

impl View {
    /// Legge il disco. `protected`: partizioni in uso dal sistema (es. il pool di avvio).
    pub fn load(d: &Dev, protected: BTreeSet<Guid>) -> (View, Option<crate::gpt::Health>) {
        let sectors = sector::sectors(d);
        let (table, health) = match Table::read(d) {
            Ok((t, h)) => (Some(t), Some(h)),
            Err(_) => (None, None),
        };
        let mut vols = BTreeMap::new();
        if let Some(t) = &table {
            for p in &t.parts {
                vols.insert(p.guid, probe::probe(d, p));
            }
        }
        (View { sectors, table, vols, protected, busy: false }, health)
    }

    pub fn part(&self, g: Guid) -> Option<&Part> {
        self.table.as_ref()?.parts.iter().find(|p| p.guid == g)
    }

    pub fn is_protected(&self, g: Guid) -> bool {
        self.protected.contains(&g) || self.part(g).map(|p| p.attrs & crate::gpt::ATTR_REQUIRED != 0).unwrap_or(false)
    }

    /// Spazio libero massimo dopo la partizione (per ingrandirla).
    pub fn max_sectors(&self, g: Guid) -> Option<u64> {
        let t = self.table.as_ref()?;
        let p = self.part(g)?;
        let (_, end) = t.aligned_area();
        let next = t.parts.iter().filter(|q| q.first > p.first).map(|q| q.first).min().unwrap_or(end + 1);
        Some((next - p.first) / ALIGN * ALIGN)
    }

    /// Taglia minima a cui si può ridurre (occupato + margine), se il file system lo permette.
    pub fn min_sectors(&self, g: Guid) -> Result<u64, OpError> {
        let v = self.vols.get(&g).ok_or(OpError::NotFound)?;
        let used = match v.fs {
            Fs::Empty | Fs::Swap => 0,
            Fs::Kintsugi => {
                match &v.pool {
                    Some(p) if p.devices == 1 => {}
                    Some(_) => return Err(OpError::Unsupported("pool Kintsugi su più dischi: ridimensionalo dalla vista del pool")),
                    None => return Err(OpError::Unsupported("pool Kintsugi non montabile: prima il primo soccorso")),
                }
                v.used.ok_or(OpError::DataLoss)?
            }
            Fs::Ntfs => v.used.ok_or(OpError::Unsupported("NTFS non leggibile (volume sporco o danneggiato): riducilo da Windows"))?,
            Fs::Ext => v.used.ok_or(OpError::Unsupported("ext4 non leggibile o da controllare (e2fsck): riducilo da Linux"))?,
            Fs::Unknown => return Err(OpError::DataLoss),
            _ => return Err(OpError::Unsupported("questo file system non si ridimensiona da qui: solo Kintsugi, NTFS e ext4 (riduzione)")),
        };
        let need = used + (used / 10).max(16 << 20);
        Ok(((need / SECTOR + ALIGN - 1) / ALIGN * ALIGN).max(MIN_SECTORS))
    }
}

fn check_name(n: &str) -> Result<(), OpError> {
    if n.encode_utf16().count() > 36 {
        Err(OpError::BadName)
    } else {
        Ok(())
    }
}

fn check_format(f: &Format, sectors: u64) -> Result<(), OpError> {
    let (min, why) = match f {
        // Almeno 65525 cluster da 512 byte più FAT e area riservata.
        Format::Fat32 { .. } => (66_600 + 32 + 2 * 520, "FAT32 richiede almeno 34 MB"),
        Format::ExFat { .. } | Format::Ntfs { .. } | Format::Ext4 { .. } | Format::Ext3 { .. } | Format::Ext2 { .. } | Format::HfsPlus { .. } => (32 * 2048, "Servono almeno 32 MB"),
        Format::Btrfs { .. } => (128 * 2048, "Btrfs richiede almeno 128 MB"),
        Format::Xfs { .. } => (300 * 2048, "XFS richiede almeno 300 MB"),
        Format::Apfs { .. } => (512 * 2048, "APFS richiede almeno 512 MB"),
        _ => return Ok(()),
    };
    if sectors < min {
        return Err(OpError::Unsupported(why));
    }
    Ok(())
}

fn formatted(f: &Format) -> Volume {
    match f {
        Format::Wipe => Volume::empty(),
        Format::Kintsugi { .. } => Volume { fs: Fs::Kintsugi, label: "root".into(), used: Some(0), pool: None },
        Format::Fat32 { label } => Volume { fs: Fs::Fat32, label: label.clone(), used: Some(0), pool: None },
        Format::ExFat { label } => Volume { fs: Fs::ExFat, label: label.clone(), used: None, pool: None },
        Format::Ntfs { label } => Volume { fs: Fs::Ntfs, label: label.clone(), used: Some(0), pool: None },
        Format::Ext4 { label } => Volume { fs: Fs::Ext, label: label.clone(), used: Some(0), pool: None },
        Format::HfsPlus { label } => Volume { fs: Fs::HfsPlus, label: label.clone(), used: None, pool: None },
        Format::Btrfs { label } => Volume { fs: Fs::Btrfs, label: label.clone(), used: None, pool: None },
        Format::Apfs { label } => Volume { fs: Fs::Apfs, label: label.clone(), used: None, pool: None },
        Format::Xfs { label } => Volume { fs: Fs::Xfs, label: label.clone(), used: None, pool: None },
        Format::Ext3 { label } | Format::Ext2 { label } => Volume { fs: Fs::Ext, label: label.clone(), used: Some(0), pool: None },
    }
}

/// Effetto di un'operazione sul modello, con tutti i controlli. Pura: non tocca il disco.
pub fn step(v: &View, op: &Op) -> Result<View, OpError> {
    let mut n = v.clone();
    match op {
        Op::NewTable { disk_guid } => {
            if v.busy {
                return Err(OpError::Protected);
            }
            if let Some(t) = &v.table {
                if t.parts.iter().any(|p| v.is_protected(p.guid)) {
                    return Err(OpError::Protected);
                }
            }
            n.table = Some(Table::new(v.sectors, *disk_guid));
            n.vols.clear();
        }
        Op::Create { guid, first, sectors, kind, name, format } => {
            let t = n.table.as_mut().ok_or(OpError::NoTable)?;
            if first % ALIGN != 0 || sectors % ALIGN != 0 {
                return Err(OpError::Misaligned);
            }
            if *sectors < MIN_SECTORS {
                return Err(OpError::TooSmall);
            }
            check_name(name)?;
            check_format(format, *sectors)?;
            let (a, b) = t.aligned_area();
            let last = first + sectors - 1;
            if *first < a || last > b {
                return Err(OpError::OutOfRange);
            }
            if t.parts.iter().any(|p| p.first <= last && *first <= p.last) {
                return Err(OpError::Overlap);
            }
            t.parts.push(Part { kind: *kind, guid: *guid, first: *first, last, attrs: 0, name: name.clone() });
            t.validate().map_err(|_| OpError::OutOfRange)?;
            n.vols.insert(*guid, formatted(format));
        }
        Op::Delete { guid } => {
            if v.is_protected(*guid) {
                return Err(OpError::Protected);
            }
            let t = n.table.as_mut().ok_or(OpError::NoTable)?;
            let i = t.parts.iter().position(|p| p.guid == *guid).ok_or(OpError::NotFound)?;
            t.parts.remove(i);
            n.vols.remove(guid);
        }
        Op::Resize { guid, sectors } => {
            let p = v.part(*guid).ok_or(OpError::NotFound)?.clone();
            if sectors % ALIGN != 0 {
                return Err(OpError::Misaligned);
            }
            if *sectors < MIN_SECTORS {
                return Err(OpError::TooSmall);
            }
            if *sectors > v.max_sectors(*guid).ok_or(OpError::NotFound)? {
                return Err(OpError::Overlap);
            }
            if v.is_protected(*guid) {
                // Il pool di sistema è montato: un secondo montaggio per ridimensionarlo lo
                // corromperebbe. Si ridimensiona dal sistema, non da qui.
                return Err(OpError::Protected);
            }
            if *sectors < p.sectors() {
                if *sectors < v.min_sectors(*guid)? {
                    return Err(OpError::DataLoss);
                }
            } else if *sectors > p.sectors() {
                match v.vols.get(guid).map(|x| &x.fs) {
                    Some(Fs::Kintsugi) => {
                        v.min_sectors(*guid)?;
                    }
                    Some(Fs::Empty) | Some(Fs::Swap) | Some(Fs::Unknown) | None => {}
                    Some(_) => return Err(OpError::Unsupported("questo file system non si ridimensiona da qui: solo Kintsugi")),
                }
            }
            let t = n.table.as_mut().unwrap();
            let q = t.parts.iter_mut().find(|q| q.guid == *guid).unwrap();
            q.last = q.first + sectors - 1;
        }
        Op::Rename { guid, name } => {
            check_name(name)?;
            let t = n.table.as_mut().ok_or(OpError::NoTable)?;
            t.parts.iter_mut().find(|q| q.guid == *guid).ok_or(OpError::NotFound)?.name = name.clone();
        }
        Op::SetKind { guid, kind } => {
            if v.is_protected(*guid) {
                return Err(OpError::Protected);
            }
            let t = n.table.as_mut().ok_or(OpError::NoTable)?;
            t.parts.iter_mut().find(|q| q.guid == *guid).ok_or(OpError::NotFound)?.kind = *kind;
        }
        Op::Format { guid, format } => {
            if v.is_protected(*guid) {
                return Err(OpError::Protected);
            }
            let p = v.part(*guid).ok_or(OpError::NotFound)?;
            check_format(format, p.sectors())?;
            n.vols.insert(*guid, formatted(format));
            if let (Format::Kintsugi { .. }, Some(t)) = (format, n.table.as_mut()) {
                t.parts.iter_mut().find(|q| q.guid == *guid).unwrap().kind = Kind::Kintsugi;
            }
        }
    }
    Ok(n)
}

/// Anteprima dell'intera coda: il modello finale, o la prima operazione che fallirebbe.
pub fn simulate(v: &View, ops: &[Op]) -> Result<View, (usize, OpError)> {
    let mut cur = v.clone();
    for (i, op) in ops.iter().enumerate() {
        cur = step(&cur, op).map_err(|e| (i, e))?;
    }
    Ok(cur)
}

/// Cancella le firme a inizio e fine della partizione (come `wipefs`): niente avanzi di vecchi
/// file system o pool che potrebbero essere riconosciuti per sbaglio.
fn wipe(d: &Dev, p: &Part) -> Result<(), OpError> {
    let n = (16 * SPB).min(p.sectors());
    let z = vec![0u8; (n * SECTOR) as usize];
    sector::write(d, p.first, &z).map_err(|_| OpError::Io)?;
    sector::write(d, p.last + 1 - n, &z).map_err(|_| OpError::Io)?;
    sector::flush(d).map_err(|_| OpError::Io)
}

fn do_format(d: &Dev, p: &Part, f: &Format, seed: &[u8]) -> Result<(), OpError> {
    wipe(d, p)?;
    let h = kintsugi::blake3::hash(seed);
    let serial = u64::from_le_bytes(h[..8].try_into().unwrap());
    let fs = |r: Result<(), haiku_vol::Error>| r.map_err(|e| OpError::Fs(format!("{e:?}")));
    match f {
        Format::ExFat { label } => fs(crate::vols::exfat(d, p, label, serial as u32)),
        Format::Ntfs { label } => fs(crate::vols::ntfs(d, p, label, serial)),
        Format::Ext4 { label } => fs(crate::vols::ext4(d, p, label, serial)),
        Format::HfsPlus { label } => fs(crate::vols::hfs(d, p, label, serial)),
        Format::Btrfs { label } => fs(crate::vols::btrfs(d, p, label, serial)),
        Format::Apfs { label } => fs(crate::vols::apfs(d, p, label, serial)),
        Format::Xfs { label } => fs(crate::vols::xfs(d, p, label, serial)),
        Format::Ext3 { label } => fs(crate::vols::ext_old(d, p, label, serial, 3)),
        Format::Ext2 { label } => fs(crate::vols::ext_old(d, p, label, serial, 2)),
        Format::Wipe => Ok(()),
        Format::Fat32 { label } => {
            let id = u32::from_le_bytes(kintsugi::blake3::hash(seed)[..4].try_into().unwrap());
            fat32::format(d, p, label, id).map_err(|e| OpError::Fs(format!("{e:?}")))
        }
        Format::Kintsugi { compress, passphrase } => {
            let pd = probe::part_dev(d, p).ok_or(OpError::Misaligned)?;
            let mut pool = Pool::format(vec![Box::new(pd) as Box<dyn BlockDevice>], seed).map_err(|e| OpError::Fs(format!("{e:?}")))?;
            if let Some(pass) = passphrase {
                let opts = FsOpts { props: kintsugi::Props { compress: *compress, ..Default::default() }, passphrase: Some(pass.as_bytes()), kdf: None, ..Default::default() };
                pool.create_fs("privato", opts).map_err(|e| OpError::Fs(format!("{e:?}")))?;
            }
            pool.sync().map_err(|e| OpError::Fs(format!("{e:?}")))
        }
    }
}

/// Ridimensiona il pool Kintsugi della partizione (un solo disco).
fn resize_pool(d: &Dev, p: &Part, new_sectors: u64) -> Result<(), OpError> {
    let mut big = p.clone();
    big.last = big.first + new_sectors.max(p.sectors()) - 1;
    let pd = probe::part_dev(d, &big).ok_or(OpError::Misaligned)?;
    let mut pool = Pool::mount(vec![Some(Box::new(pd) as Box<dyn BlockDevice>)], b"dischi").map_err(|e| OpError::Fs(format!("{e:?}")))?;
    pool.resize_device(0, new_sectors / SPB).map_err(|e| match e {
        kintsugi::Error::NoSpace | kintsugi::Error::Busy => OpError::DataLoss,
        e => OpError::Fs(format!("{e:?}")),
    })?;
    pool.sync().map_err(|e| OpError::Fs(format!("{e:?}")))
}

/// Esegue la coda sul disco. Ogni operazione è prima validata sul modello aggiornato; in caso
/// di errore si ferma e ritorna l'indice dell'operazione: le precedenti restano applicate.
pub fn apply(d: &Dev, v: &View, ops: &[Op], seed: &[u8]) -> Result<View, (usize, OpError)> {
    let mut cur = v.clone();
    for (i, op) in ops.iter().enumerate() {
        let next = step(&cur, op).map_err(|e| (i, e))?;
        let fail = |e: OpError| (i, e);
        let mut s = seed.to_vec();
        s.extend_from_slice(&(i as u64).to_le_bytes());
        match op {
            Op::NewTable { .. } | Op::Rename { .. } | Op::SetKind { .. } => {
                next.table.as_ref().unwrap().write(d).map_err(|_| fail(OpError::Io))?;
            }
            Op::Create { guid, format, .. } => {
                next.table.as_ref().unwrap().write(d).map_err(|_| fail(OpError::Io))?;
                let p = next.part(*guid).unwrap().clone();
                do_format(d, &p, format, &s).map_err(fail)?;
            }
            Op::Delete { guid } => {
                let p = cur.part(*guid).unwrap().clone();
                next.table.as_ref().unwrap().write(d).map_err(|_| fail(OpError::Io))?;
                // Spazio liberato: firme cancellate e TRIM per SSD e schede SD.
                wipe(d, &p).map_err(fail)?;
                let _ = d.borrow_mut().discard(p.first / SPB, p.sectors() / SPB);
            }
            Op::Resize { guid, sectors } => {
                let p = cur.part(*guid).unwrap().clone();
                let kintsugi = cur.vols.get(guid).map(|x| x.fs == Fs::Kintsugi).unwrap_or(false);
                if *sectors < p.sectors() {
                    // Riduzione: prima il file system, poi la partizione.
                    if kintsugi {
                        resize_pool(d, &p, *sectors).map_err(fail)?;
                    } else if cur.vols.get(guid).map(|x| x.fs == Fs::Ntfs).unwrap_or(false) {
                        crate::ntfs::shrink(d, &p, *sectors).map_err(|e| fail(OpError::Fs(e)))?;
                    } else if cur.vols.get(guid).map(|x| x.fs == Fs::Ext).unwrap_or(false) {
                        crate::ext4::shrink(d, &p, *sectors).map_err(|e| fail(OpError::Fs(e)))?;
                    }
                    next.table.as_ref().unwrap().write(d).map_err(|_| fail(OpError::Io))?;
                } else {
                    // Ingrandimento: prima la partizione, poi il file system.
                    next.table.as_ref().unwrap().write(d).map_err(|_| fail(OpError::Io))?;
                    if kintsugi {
                        resize_pool(d, &p, *sectors).map_err(fail)?;
                    }
                }
            }
            Op::Format { guid, format } => {
                if let Format::Kintsugi { .. } = format {
                    next.table.as_ref().unwrap().write(d).map_err(|_| fail(OpError::Io))?;
                }
                let p = next.part(*guid).unwrap().clone();
                do_format(d, &p, format, &s).map_err(fail)?;
            }
        }
        cur = next;
        // Volumi riletti dal disco: l'anteprima diventa la realtà.
        if let Some(t) = cur.table.clone() {
            for p in &t.parts {
                let touched = match op {
                    Op::NewTable { .. } => true,
                    Op::Create { guid, .. } | Op::Resize { guid, .. } | Op::Format { guid, .. } => *guid == p.guid,
                    _ => false,
                };
                if touched {
                    cur.vols.insert(p.guid, probe::probe(d, p));
                }
            }
        }
    }
    Ok(cur)
}

/// Taglia leggibile in italiano (base 1024, come Utility Disco e GParted).
pub fn human(b: u64) -> String {
    const U: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 || v >= 100.0 {
        format!("{:.0} {}", v, U[i])
    } else {
        format!("{:.1} {}", v, U[i]).replace('.', ",")
    }
}
