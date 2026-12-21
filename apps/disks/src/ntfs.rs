//! NTFS: fin dove è occupato il volume e riduzione **senza spostare file** (docs/boot-plan.md §6).
//! Si riduce solo la coda libera: l'ultimo cluster usato dice il minimo. Come `ntfsresize` si
//! aggiornano il settore di avvio e la sua copia in fondo e si segna il volume «sporco», così
//! Windows ripassa `chkdsk` al prossimo avvio (sistema la bitmap). Si rifiuta se il volume è già
//! sporco o il `$LogFile` non è pulito (Windows non spento del tutto: Avvio rapido, ibernazione).
use crate::prelude::*;

use crate::gpt::Part;
use crate::sector::{self, Dev};

struct Geo {
    spc: u64,
    /// Settori del volume (senza la copia del settore di avvio).
    total: u64,
    /// Cluster del volume: l'ultimo (anche se corto) ospita la copia del settore di avvio.
    clusters: u64,
    mft: u64,
    mirror: u64,
    rec: usize,
}

type Runs = Vec<(u64, u64)>;

fn le16(b: &[u8], o: usize) -> usize {
    u16::from_le_bytes([b[o], b[o + 1]]) as usize
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

fn geo(d: &Dev, p: &Part) -> Result<Geo, String> {
    let b = sector::read(d, p.first, 1).map_err(|_| "lettura")?;
    if &b[3..11] != b"NTFS    " || le16(&b, 11) != 512 || b[13] == 0 {
        return Err("non è un volume NTFS da 512 byte per settore".into());
    }
    let spc = b[13] as u64;
    let cs = b[0x40] as i8;
    let rec = if cs > 0 { cs as usize * spc as usize * 512 } else { 1usize << (-(cs as i32)) };
    let total = le64(&b, 0x28);
    if !(1024..=4096).contains(&rec) || rec % 512 != 0 || total == 0 || total >= p.sectors() {
        return Err("NTFS: parametri strani".into());
    }
    Ok(Geo { spc, total, clusters: total.div_ceil(spc), mft: le64(&b, 0x30), mirror: le64(&b, 0x38), rec })
}

/// Toglie i byte di controllo (update sequence) da un record; falso se non torna.
fn fix(r: &mut [u8]) -> bool {
    let (o, n) = (le16(r, 4), le16(r, 6));
    if r.len() < 512 || n < 2 || o + n * 2 > r.len() || n > r.len() / 512 + 1 {
        return false;
    }
    for i in 1..n {
        let pos = i * 512 - 2;
        if r[pos..pos + 2] != r[o..o + 2] {
            return false;
        }
        let (a, b) = (r[o + i * 2], r[o + i * 2 + 1]);
        r[pos] = a;
        r[pos + 1] = b;
    }
    true
}

/// Rimette i byte di controllo prima di scrivere.
fn unfix(r: &mut [u8]) {
    let (o, n) = (le16(r, 4), le16(r, 6));
    for i in 1..n {
        let pos = i * 512 - 2;
        r[o + i * 2] = r[pos];
        r[o + i * 2 + 1] = r[pos + 1];
        r[pos] = r[o];
        r[pos + 1] = r[o + 1];
    }
}

/// Attributo `ty` senza nome del record: (offset, non residente?).
fn attr(r: &[u8], ty: u32) -> Option<(usize, bool)> {
    let mut o = le16(r, 0x14);
    while o + 8 <= r.len() {
        let t = le32(r, o);
        let l = le32(r, o + 4) as usize;
        if t == 0xFFFF_FFFF || l == 0 {
            return None;
        }
        if t == ty && r[o + 9] == 0 {
            return Some((o, r[o + 8] == 1));
        }
        o += l;
    }
    None
}

/// Estensioni (lcn, cluster) e byte del flusso di un attributo non residente.
fn runs(r: &[u8], ty: u32) -> Option<(Runs, u64)> {
    let (o, nr) = attr(r, ty)?;
    if !nr {
        return None;
    }
    let size = le64(r, o + 0x30);
    let mut p = o + le16(r, o + 0x20);
    let (mut lcn, mut out) = (0i64, Vec::new());
    while p < r.len() && r[p] != 0 {
        let (ls, os) = ((r[p] & 15) as usize, (r[p] >> 4) as usize);
        p += 1;
        if ls == 0 || ls > 8 || os > 8 || p + ls + os > r.len() {
            return None;
        }
        let len = r[p..p + ls].iter().rev().fold(0u64, |a, &b| a << 8 | b as u64);
        p += ls;
        if os == 0 {
            out.push((u64::MAX, len)); // vuoto (sparso)
        } else {
            let mut d = r[p..p + os].iter().rev().fold(0i64, |a, &b| a << 8 | b as i64);
            if r[p + os - 1] & 0x80 != 0 && os < 8 {
                d -= 1i64 << (8 * os);
            }
            lcn += d;
            out.push((lcn as u64, len));
        }
        p += os;
    }
    Some((out, size))
}

/// Settore (LBA del disco) del byte `off` del flusso, e quanti byte restano nell'estensione.
fn at(p: &Part, g: &Geo, runs: &Runs, off: u64) -> Option<(u64, u64)> {
    let cb = g.spc * 512;
    let mut v = 0;
    for &(lcn, len) in runs {
        if off < (v + len) * cb {
            if lcn == u64::MAX {
                return None;
            }
            let inside = off - v * cb;
            return Some((p.first + lcn * g.spc + inside / 512, len * cb - inside));
        }
        v += len;
    }
    None
}

fn read_at(d: &Dev, p: &Part, g: &Geo, runs: &Runs, mut off: u64, mut n: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    while n > 0 {
        let (lba, left) = at(p, g, runs, off).ok_or("NTFS: lettura fuori dal flusso")?;
        let k = n.min(left);
        out.extend(sector::read(d, lba, k.div_ceil(512)).map_err(|_| "lettura")?.into_iter().take(k as usize));
        off += k;
        n -= k;
    }
    Ok(out)
}

fn mft_runs(d: &Dev, p: &Part, g: &Geo) -> Result<Runs, String> {
    let mut r = sector::read(d, p.first + g.mft * g.spc, (g.rec / 512) as u64).map_err(|_| "lettura")?;
    if &r[..4] != b"FILE" || !fix(&mut r) {
        return Err("NTFS: record $MFT illeggibile".into());
    }
    if attr(&r, 0x20).is_some() {
        return Err("NTFS: $MFT frammentato (lista di attributi): riducilo da Windows".into());
    }
    Ok(runs(&r, 0x80).ok_or("NTFS: $MFT senza dati")?.0)
}

fn record(d: &Dev, p: &Part, g: &Geo, m: &Runs, n: u64) -> Result<Vec<u8>, String> {
    let mut r = read_at(d, p, g, m, n * g.rec as u64, g.rec as u64)?;
    if &r[..4] != b"FILE" || !fix(&mut r) {
        return Err(format!("NTFS: record {n} illeggibile"));
    }
    Ok(r)
}

/// Cluster occupati: indice dell'ultimo cluster in uso + 1, senza l'ultimo del volume (la copia
/// del settore di avvio, sempre segnata come usata).
fn extent_clusters(d: &Dev, p: &Part, g: &Geo, m: &Runs) -> Result<u64, String> {
    let r = record(d, p, g, m, 6)?;
    let (bm, size) = runs(&r, 0x80).ok_or("NTFS: $Bitmap illeggibile")?;
    let clusters = g.clusters - 1;
    let limit = size.min(clusters.div_ceil(8));
    let mut end = limit;
    while end > 0 {
        let start = end.saturating_sub(1 << 20);
        let buf = read_at(d, p, g, &bm, start, end - start)?;
        for i in (0..buf.len()).rev() {
            let mut b = buf[i];
            if start + i as u64 == limit - 1 && clusters % 8 != 0 {
                b &= (1u8 << (clusters % 8)) - 1; // i bit oltre il volume non contano
            }
            if b != 0 {
                return Ok((start + i as u64) * 8 + (8 - b.leading_zeros() as u64));
            }
        }
        end = start;
    }
    Err("NTFS: bitmap vuota".into())
}

/// Byte occupati fin dove arriva l'ultimo cluster usato (il minimo a cui si può ridurre).
pub fn extent(d: &Dev, p: &Part) -> Result<u64, String> {
    let g = geo(d, p)?;
    let m = mft_runs(d, p, &g)?;
    Ok(extent_clusters(d, p, &g, &m)? * g.spc * 512)
}

/// Windows non spento del tutto? (volume sporco o `$LogFile` non pulito)
fn check_clean(d: &Dev, p: &Part, g: &Geo, m: &Runs) -> Result<(), String> {
    const DIRTY: &str = "Windows non è stato spento del tutto (Avvio rapido o ibernazione): spegnilo con Maiusc+Arresta e riprova";
    let v = record(d, p, g, m, 3)?;
    let (o, nr) = attr(&v, 0x70).ok_or("NTFS: $Volume senza informazioni")?;
    if nr {
        return Err("NTFS: $Volume strano".into());
    }
    let flags = le16(&v, o + le16(&v, o + 0x14) + 10);
    if flags & 1 != 0 {
        return Err(DIRTY.into());
    }
    let l = record(d, p, g, m, 2)?;
    let (lr, _) = runs(&l, 0x80).ok_or("NTFS: $LogFile illeggibile")?;
    let head = read_at(d, p, g, &lr, 0, 4096)?;
    if &head[..4] == b"RSTR" {
        let area = le16(&head, 0x18);
        if le16(&head, area + 14) & 2 == 0 {
            return Err(DIRTY.into());
        }
        Ok(())
    } else if head[..8].iter().all(|&b| b == 0xFF) {
        Ok(())
    } else {
        Err(DIRTY.into())
    }
}

/// Riduce il volume a `new_sectors` settori (la partizione la riduce chi chiama, dopo).
pub fn shrink(d: &Dev, p: &Part, new_sectors: u64) -> Result<(), String> {
    let g = geo(d, p)?;
    let m = mft_runs(d, p, &g)?;
    let new_total = new_sectors.checked_sub(1).ok_or("troppo piccola")?;
    let new_clusters = new_total.div_ceil(g.spc);
    if new_total >= g.total || new_clusters < extent_clusters(d, p, &g, &m)? + 1 {
        return Err("NTFS: sotto lo spazio occupato".into());
    }
    check_clean(d, p, &g, &m)?;
    // 1. L'ultimo cluster nuovo ospita la copia del settore di avvio: va segnato usato nella bitmap.
    let (bm, _) = runs(&record(d, p, &g, &m, 6)?, 0x80).ok_or("NTFS: $Bitmap")?;
    let bit = new_clusters - 1;
    let (lba, _) = at(p, &g, &bm, bit / 8 / 512 * 512).ok_or("NTFS: $Bitmap corta")?;
    let mut s = sector::read(d, lba, 1).map_err(|_| "lettura")?;
    s[(bit / 8 % 512) as usize] |= 1 << (bit % 8);
    sector::write(d, lba, &s).map_err(|_| "scrittura")?;
    // 2. Volume sporco, nel $MFT e nella copia ($MFTMirr: i due record 3 devono restare uguali).
    let mut v = record(d, p, &g, &m, 3)?;
    let (o, _) = attr(&v, 0x70).ok_or("NTFS: $Volume")?;
    let f = o + le16(&v, o + 0x14) + 10;
    v[f] |= 1;
    unfix(&mut v);
    let (lba, _) = at(p, &g, &m, 3 * g.rec as u64).ok_or("NTFS: record 3")?;
    sector::write(d, lba, &v).map_err(|_| "scrittura")?;
    sector::write(d, p.first + g.mirror * g.spc + 3 * g.rec as u64 / 512, &v).map_err(|_| "scrittura")?;
    sector::flush(d).map_err(|_| "scrittura non confermata")?;
    // 3. Settore di avvio con i settori nuovi, e la sua copia nell'ultimo settore.
    let mut b = sector::read(d, p.first, 1).map_err(|_| "lettura")?;
    b[0x28..0x30].copy_from_slice(&new_total.to_le_bytes());
    sector::write(d, p.first, &b).map_err(|_| "scrittura")?;
    sector::write(d, p.first + new_total, &b).map_err(|_| "scrittura")?;
    sector::flush(d).map_err(|_| "scrittura non confermata".into())
}
