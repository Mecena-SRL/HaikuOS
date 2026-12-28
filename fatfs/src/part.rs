//! Volumi di un disco: tutto il disco (senza partizioni), MBR con partizioni logiche, GPT.

use alloc::vec::Vec;

use crate::{le32, le64, Blocks, Disk, Error, Volume};

/// Partizioni guardate al massimo.
const MAX: usize = 16;

/// I volumi del disco, uno per partizione usata; `Err` per quelle che non si sanno leggere.
/// Elenco vuoto: disco senza partizioni e senza un volume noto.
pub fn volumes<B: Blocks>(d: &mut Disk<B>) -> Result<Vec<Result<Volume, Error>>, Error> {
    let all = d.bytes();
    // Una chiavetta senza partizioni ha il volume dal settore 0.
    match Volume::mount(d, 0, all) {
        Ok(v) => return Ok(alloc::vec![Ok(v)]),
        Err(Error::Io) => return Err(Error::Io),
        Err(_) => {}
    }
    let mut out = Vec::new();
    for (start, len) in table(d)? {
        match Volume::mount(d, start, len) {
            Err(Error::Io) => return Err(Error::Io),
            r => out.push(r),
        }
    }
    Ok(out)
}

/// Dove provare a leggere altri formati: le partizioni, o tutto il disco se non ce ne sono.
pub fn parts<B: Blocks>(d: &mut Disk<B>) -> Result<Vec<(u64, u64)>, Error> {
    let t = table(d)?;
    Ok(if t.is_empty() { alloc::vec![(0, d.bytes())] } else { t })
}

/// (posizione, lunghezza) in byte delle partizioni. Quelle fuori dal disco si saltano.
fn table<B: Blocks>(d: &mut Disk<B>) -> Result<Vec<(u64, u64)>, Error> {
    let ss = d.blocks.sector_size() as u64;
    let all = d.bytes();
    let mut out: Vec<(u64, u64)> = Vec::new();
    let mut add = |lba: u64, n: u64| {
        if let (Some(a), Some(l)) = (lba.checked_mul(ss), n.checked_mul(ss)) {
            if lba > 0 && l > 0 && out.len() < MAX && a.checked_add(l).is_some_and(|e| e <= all) {
                out.push((a, l));
            }
        }
    };
    let mut b = [0u8; 512];
    d.read_at(0, &mut b)?;
    if b[510..] != [0x55, 0xAA] {
        return Ok(out);
    }
    let slot = |b: &[u8], k: usize| {
        let o = 446 + 16 * k;
        (b[o + 4], le32(b, o + 8) as u64, le32(b, o + 12) as u64)
    };
    if (0..4).any(|k| slot(&b, k).0 == 0xEE) {
        let mut h = [0u8; 92];
        d.read_at(ss, &mut h)?;
        let (at, n, size) = (le64(&h, 72), le32(&h, 80), le32(&h, 84));
        if &h[..8] != b"EFI PART" || !(128..=4096).contains(&size) {
            return Ok(out);
        }
        for k in 0..n.min(128) as u64 {
            let mut e = [0u8; 48];
            let Some(o) = at.checked_mul(ss).and_then(|a| a.checked_add(k * size as u64)) else { break };
            match d.read_at(o, &mut e) {
                Err(Error::Io) => return Err(Error::Io),
                Err(_) => break,
                Ok(()) => {}
            }
            let (first, last) = (le64(&e, 32), le64(&e, 40));
            if e[..16].iter().any(|&x| x != 0) && last >= first {
                add(first, (last - first).saturating_add(1));
            }
        }
        return Ok(out);
    }
    for k in 0..4 {
        let (kind, start, len) = slot(&b, k);
        if !matches!(kind, 0x05 | 0x0F | 0x85) {
            if kind != 0 {
                add(start, len);
            }
            continue;
        }
        // Estesa: una fila di tabelle, ognuna con una logica e la posizione della prossima.
        let mut at = start;
        for _ in 0..MAX {
            let mut t = [0u8; 512];
            match at.checked_mul(ss).ok_or(Error::Corrupt).and_then(|o| d.read_at(o, &mut t)) {
                Err(Error::Io) => return Err(Error::Io),
                Err(_) => break,
                Ok(()) => {}
            }
            if t[510..] != [0x55, 0xAA] {
                break;
            }
            let (kind, s, l) = slot(&t, 0);
            if kind != 0 {
                add(at + s, l);
            }
            let (next, s, _) = slot(&t, 1);
            if !matches!(next, 0x05 | 0x0F | 0x85) || s == 0 {
                break;
            }
            at = start + s;
        }
    }
    Ok(out)
}
