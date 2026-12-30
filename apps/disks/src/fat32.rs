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
    /// Nome non 8.3.
    Name,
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

/// Nome 8.3 di una voce: maiuscolo sul disco, minuscolo segnato nel byte 12 (come Windows).
fn short(name: &str) -> Option<([u8; 11], u8)> {
    let (b, e) = name.rsplit_once('.').unwrap_or((name, ""));
    let ok = |s: &str, n| !s.is_empty() && s.len() <= n && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    if !ok(b, 8) || !(e.is_empty() || ok(e, 3)) {
        return None;
    }
    let mut n = [b' '; 11];
    for (i, c) in b.bytes().enumerate() {
        n[i] = c.to_ascii_uppercase();
    }
    for (i, c) in e.bytes().enumerate() {
        n[8 + i] = c.to_ascii_uppercase();
    }
    let low = |s: &str| s.bytes().any(|c| c.is_ascii_lowercase());
    Some((n, if low(b) { 0x08 } else { 0 } | if low(e) { 0x10 } else { 0 }))
}

/// Voci di nome lungo (LFN) che precedono la voce corta: 0 se il nome è già 8.3.
fn lfn_count(name: &str) -> usize {
    if short(name).is_some() { 0 } else { name.chars().count().div_ceil(13) }
}

/// Nome corto di un nome lungo, unico nella cartella (`KERNEL~1.SIG`).
fn alias(name: &str, used: &[[u8; 11]]) -> [u8; 11] {
    let up = |s: &str, n: usize| -> Vec<u8> { s.bytes().filter(u8::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).take(n).collect() };
    let (b, e) = name.rsplit_once('.').unwrap_or((name, ""));
    (1u32..).map(|k| {
        let tail = format!("~{k}");
        let mut n = [b' '; 11];
        let base = up(b, 8 - tail.len());
        n[..base.len()].copy_from_slice(&base);
        n[base.len()..base.len() + tail.len()].copy_from_slice(tail.as_bytes());
        let ext = up(e, 3);
        n[8..8 + ext.len()].copy_from_slice(&ext);
        n
    }).find(|n| !used.contains(n)).unwrap()
}

/// Voci LFN (dall'ultima alla prima) per `name`, legate al nome corto `short`.
fn lfn_entries(name: &str, short: &[u8; 11]) -> Vec<[u8; 32]> {
    let sum = short.iter().fold(0u8, |s, &c| (s >> 1).wrapping_add((s & 1) << 7).wrapping_add(c));
    let mut u: Vec<u16> = name.encode_utf16().collect();
    if u.len() % 13 != 0 {
        u.push(0);
    }
    u.resize(u.len().div_ceil(13) * 13, 0xFFFF);
    let n = u.len() / 13;
    (0..n).rev().map(|k| {
        let mut e = [0u8; 32];
        e[0] = (k + 1) as u8 | if k + 1 == n { 0x40 } else { 0 };
        e[11] = 0x0F;
        e[13] = sum;
        for (i, c) in u[k * 13..k * 13 + 13].iter().enumerate() {
            let o = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30][i];
            e[o..o + 2].copy_from_slice(&c.to_le_bytes());
        }
        e
    }).collect()
}

fn entry(name: [u8; 11], case: u8, attr: u8, cl: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(&name);
    e[11] = attr;
    e[12] = case;
    e[16..18].copy_from_slice(&0x5D8Cu16.to_le_bytes()); // date 2026-12-12
    e[24..26].copy_from_slice(&0x5D8Cu16.to_le_bytes());
    e[20..22].copy_from_slice(&((cl >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(cl as u16).to_le_bytes());
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}

/// Quanto di un file si scrive o rilegge per volta: un multiplo di ogni cluster.
const CHUNK: usize = 1 << 20;

/// Copia file (percorso con `/`, nomi 8.3 o lunghi con LFN, come `kernel.bin.sig`) su un volume appena formattato da `format`:
/// cartelle create, cluster contigui. Non adatto a volumi già usati.
pub fn write_files(d: &Dev, p: &Part, files: &[(&str, &[u8])]) -> Result<(), FatError> {
    use alloc::collections::BTreeMap;
    let io = |r: Result<(), ()>| r.map_err(|_| FatError::Io);
    let rd = |lba| sector::read(d, lba, 1).map_err(|_| FatError::Io);
    let bs = rd(p.first)?;
    let (spc, rsvd) = (bs[13] as u64, u16::from_le_bytes([bs[14], bs[15]]) as u64);
    let fsz = u32::from_le_bytes(bs[36..40].try_into().unwrap()) as u64;
    let data = rsvd + bs[16] as u64 * fsz;
    let csz = spc * SECTOR;
    // Cartelle: percorso -> voci (nome, cartella?, indice file). La radice è "".
    let mut dirs: BTreeMap<String, Vec<(String, Option<usize>)>> = BTreeMap::new();
    dirs.insert(String::new(), Vec::new());
    for (i, (path, _)) in files.iter().enumerate() {
        let mut parent = String::new();
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        for (k, name) in parts.iter().enumerate() {
            if name.len() > 255 || !name.is_ascii() || name.contains(['\\', ':', '*', '?', '"', '<', '>', '|']) {
                return Err(FatError::Name);
            }
            let me = if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") };
            let last = k + 1 == parts.len();
            let list = dirs.get_mut(&parent).unwrap();
            if !list.iter().any(|(n, _)| n == name) {
                list.push((name.to_string(), last.then_some(i)));
            }
            if !last {
                dirs.entry(me.clone()).or_default();
            }
            parent = me;
        }
    }
    // Cluster: radice da 2, poi cartelle, poi file; catene contigue nella FAT.
    let mut fat: Vec<u32> = vec![0x0FFF_FFF8, 0x0FFF_FFFF];
    let mut chain = |n: u64| -> u32 {
        let first = fat.len() as u32;
        for k in 0..n.max(1) {
            fat.push(if k + 1 == n.max(1) { 0x0FFF_FFFF } else { first + k as u32 + 1 });
        }
        first
    };
    let dir_cl: BTreeMap<String, u32> = dirs.iter().map(|(k, v)| (k.clone(), chain(((v.iter().map(|(n, _)| 1 + lfn_count(n)).sum::<usize>() as u64 + 2) * 32).div_ceil(csz)))).collect();
    let file_cl: Vec<u32> = files.iter().map(|(_, b)| if b.is_empty() { 0 } else { chain((b.len() as u64).div_ceil(csz)) }).collect();
    let at = |cl: u32| p.first + data + (cl as u64 - 2) * spc;
    // Contenuto delle cartelle (la radice tiene l'etichetta scritta da `format`).
    for (path, list) in &dirs {
        let cl = dir_cl[path];
        let mut buf = Vec::new();
        if path.is_empty() {
            buf.extend_from_slice(&rd(at(2))?[..32]);
        } else {
            let up = path.rsplit_once('/').map_or(0, |(u, _)| dir_cl[u]);
            buf.extend_from_slice(&entry(*b".          ", 0, 0x10, cl, 0));
            buf.extend_from_slice(&entry(*b"..         ", 0, 0x10, up, 0));
        }
        let mut used: Vec<[u8; 11]> = list.iter().filter_map(|(n, _)| short(n).map(|s| s.0)).collect();
        for (name, f) in list {
            let (n, case) = short(name).unwrap_or_else(|| {
                let a = alias(name, &used);
                used.push(a);
                (a, 0)
            });
            if lfn_count(name) > 0 {
                for e in lfn_entries(name, &n) {
                    buf.extend_from_slice(&e);
                }
            }
            let me = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
            buf.extend_from_slice(&match f {
                Some(i) => entry(n, case, 0x20, file_cl[*i], files[*i].1.len() as u32),
                None => entry(n, case, 0x10, dir_cl[&me], 0),
            });
        }
        buf.resize(buf.len().div_ceil(csz as usize).max(1) * csz as usize, 0);
        io(sector::write(d, at(cl), &buf))?;
    }
    for ((_, b), cl) in files.iter().zip(&file_cl) {
        if !b.is_empty() {
            // A pezzi: `kernel.bin` intero, copiato, sarebbe un quarto di tutto l'heap.
            for (i, c) in b.chunks(CHUNK).enumerate() {
                let to = at(*cl) + (i * CHUNK) as u64 / SECTOR;
                let end = c.len().next_multiple_of(csz as usize);
                if end == c.len() {
                    io(sector::write(d, to, c))?;
                } else {
                    let mut last = Vec::with_capacity(end);
                    last.extend_from_slice(c);
                    last.resize(end, 0);
                    io(sector::write(d, to, &last))?;
                }
            }
        }
    }
    let mut raw: Vec<u8> = fat.iter().flat_map(|e| e.to_le_bytes()).collect();
    raw.resize(raw.len().div_ceil(512) * 512, 0);
    if raw.len() as u64 > fsz * SECTOR {
        return Err(FatError::TooSmall);
    }
    for k in 0..bs[16] as u64 {
        io(sector::write(d, p.first + rsvd + k * fsz, &raw))?;
    }
    // FSInfo: spazio libero "sconosciuto", prossimo cluster libero dopo i nostri.
    let mut fsi = rd(p.first + 1)?;
    fsi[488..492].copy_from_slice(&u32::MAX.to_le_bytes());
    fsi[492..496].copy_from_slice(&(fat.len() as u32).to_le_bytes());
    io(sector::write(d, p.first + 1, &fsi))?;
    io(sector::write(d, p.first + 7, &fsi))?;
    io(sector::flush(d))
}

/// Trova un file (percorso con `/`, nomi 8.3) e ne dà (primo settore, byte). Solo file a
/// cluster contigui, come quelli scritti da `write_files`: per riscriverli sul posto.
pub fn find(d: &Dev, p: &Part, path: &str) -> Option<(u64, u32)> {
    let rd = |lba| sector::read(d, lba, 1).ok();
    let bs = rd(p.first)?;
    let (spc, rsvd) = (bs[13] as u64, u16::from_le_bytes([bs[14], bs[15]]) as u64);
    let fsz = u32::from_le_bytes(bs[36..40].try_into().ok()?) as u64;
    let data = rsvd + bs[16] as u64 * fsz;
    // Un file vuoto non ha cluster (0).
    let at = |cl: u32| p.first + data + (cl as u64).saturating_sub(2) * spc;
    let next = |cl: u32| {
        let s = rd(p.first + rsvd + cl as u64 * 4 / SECTOR)?;
        let o = (cl as usize * 4) % 512;
        Some(u32::from_le_bytes(s[o..o + 4].try_into().ok()?) & 0x0FFF_FFFF)
    };
    let mut cl = u32::from_le_bytes(bs[44..48].try_into().ok()?);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    for (k, name) in parts.iter().enumerate() {
        let want = short(name).map(|s| s.0);
        // Voci della cartella, cluster per cluster.
        let mut hit = None;
        let mut lname: Vec<u16> = Vec::new();
        let mut c = cl;
        'dir: while (2..0x0FFF_FFF8).contains(&c) {
            let buf = sector::read(d, at(c), spc).ok()?;
            for e in buf.chunks(32) {
                if e[0] == 0 {
                    break 'dir;
                }
                if e[0] == 0xE5 {
                    lname.clear();
                } else if e[11] == 0x0F {
                    // Voce di nome lungo: 13 caratteri UTF-16 al posto (seq-1)*13.
                    let at = (e[0] as usize & 0x3F).saturating_sub(1) * 13;
                    if lname.len() < at + 13 {
                        lname.resize(at + 13, 0);
                    }
                    for (i, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].into_iter().enumerate() {
                        lname[at + i] = u16::from_le_bytes([e[o], e[o + 1]]);
                    }
                } else {
                    let long = char::decode_utf16(lname.iter().copied().take_while(|&c| c != 0 && c != 0xFFFF)).flatten().collect::<String>();
                    if want.map_or(!long.is_empty() && long.eq_ignore_ascii_case(name), |w| e[..11] == w) {
                        hit = Some(e.to_vec());
                        break 'dir;
                    }
                    lname.clear();
                }
            }
            c = next(c)?;
        }
        let e = hit?;
        let first = (u16::from_le_bytes([e[20], e[21]]) as u32) << 16 | u16::from_le_bytes([e[26], e[27]]) as u32;
        if k + 1 < parts.len() {
            cl = first;
            continue;
        }
        let size = u32::from_le_bytes(e[28..32].try_into().ok()?);
        // Contiguo: ogni cluster punta al successivo.
        let n = (size as u64).div_ceil(spc * SECTOR);
        for i in 0..n.saturating_sub(1) as u32 {
            (next(first + i)? == first + i + 1).then_some(())?;
        }
        return Some((at(first), size));
    }
    None
}

/// Legge per intero un file contiguo (vedi `find`).
pub fn read_file(d: &Dev, p: &Part, path: &str) -> Option<Vec<u8>> {
    let (lba, size) = find(d, p, path)?;
    let mut v = sector::read(d, lba, (size as u64).div_ceil(SECTOR).max(1)).ok()?;
    v.truncate(size as usize);
    Some(v)
}

/// Vero se il file `path` ha proprio questi byte: letto a pezzi, senza tenerlo intero.
pub fn same(d: &Dev, p: &Part, path: &str, data: &[u8]) -> bool {
    find(d, p, path).is_some_and(|(lba, size)| {
        size as usize == data.len()
            && data.chunks(CHUNK).enumerate().all(|(i, c)| {
                let at = lba + (i * CHUNK) as u64 / SECTOR;
                sector::read(d, at, (c.len() as u64).div_ceil(SECTOR)).is_ok_and(|v| v.get(..c.len()) == Some(c))
            })
    })
}
