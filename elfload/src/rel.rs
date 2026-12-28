//! Caricatore di oggetti ELF64 x86-64 rilocabili (ET_REL): serve ai driver chiusi, dati dal
//! produttore come un `.o` (docs/driver-chiusi.md). Chi carica dà un indirizzo per ogni simbolo
//! mancante; codice, costanti e dati finiscono in tre zone separate, da proteggere (W^X).
//! Il codice di questi oggetti vuole stare sotto i 2 GB (modello "kernel", `R_X86_64_32S`).

extern crate alloc;

use crate::{u16_at, u32_at, u64_at, Error, EI_MAGIC, EM_X86_64};
use alloc::vec::Vec;
use core::ops::Range;

/// Come soddisfare un simbolo che l'oggetto non definisce.
pub enum Import {
    /// Funzione a questo indirizzo, ovunque: ci si arriva da un salto messo accanto al codice.
    Func(u64),
    /// Variabile di tanti byte, azzerata, dentro la zona dei dati.
    Data(u64),
}

/// Oggetto caricato: zone (offset da `base`, multipli di pagina) e simboli.
pub struct Loaded<'a> {
    pub code: Range<usize>,
    pub ro: Range<usize>,
    pub rw: Range<usize>,
    syms: Vec<(&'a str, u64)>,
}

impl Loaded<'_> {
    /// Indirizzo di un simbolo globale dell'oggetto, o di un import.
    pub fn symbol(&self, name: &str) -> Option<u64> {
        self.syms.iter().find(|s| s.0 == name).map(|s| s.1)
    }
}

const PAGE: usize = 4096;
/// `jmp [rip+0]` seguito dall'indirizzo: 14 byte, arrotondati a 16.
const VENEER: usize = 16;

struct Sec {
    kind: u32,
    flags: u64,
    off: usize,
    size: usize,
    link: usize,
    info: usize,
    align: usize,
}

struct Sym<'a> {
    name: &'a str,
    bind: u8,
    shndx: u16,
    value: u64,
}

fn bytes(d: &[u8], off: usize, len: usize) -> Result<&[u8], Error> {
    off.checked_add(len).and_then(|e| d.get(off..e)).ok_or(Error::Truncated)
}

fn size_at(d: &[u8], o: usize) -> Result<usize, Error> {
    usize::try_from(u64_at(d, o)?).map_err(|_| Error::OutOfRange)
}

fn sections(d: &[u8]) -> Result<Vec<Sec>, Error> {
    if bytes(d, 0, 4)? != EI_MAGIC {
        return Err(Error::BadMagic);
    }
    if bytes(d, 4, 2)? != [2, 1] || u16_at(d, 16)? != 1 || u16_at(d, 18)? != EM_X86_64 || u16_at(d, 58)? != 64 {
        return Err(Error::Unsupported);
    }
    let (shoff, n) = (size_at(d, 40)?, u16_at(d, 60)? as usize);
    bytes(d, shoff, n * 64)?;
    (0..n)
        .map(|i| {
            let o = shoff + i * 64;
            Ok(Sec {
                kind: u32_at(d, o + 4)?,
                flags: u64_at(d, o + 8)?,
                off: size_at(d, o + 24)?,
                size: size_at(d, o + 32)?,
                link: u32_at(d, o + 40)? as usize,
                info: u32_at(d, o + 44)? as usize,
                align: size_at(d, o + 48)?.max(1),
            })
        })
        .collect()
}

fn symbols<'a>(d: &'a [u8], secs: &[Sec]) -> Result<Vec<Sym<'a>>, Error> {
    let tab = secs.iter().find(|s| s.kind == 2).ok_or(Error::BadSegment)?;
    let strs = secs.get(tab.link).ok_or(Error::BadSegment)?;
    let strs = bytes(d, strs.off, strs.size)?;
    bytes(d, tab.off, tab.size)?
        .chunks_exact(24)
        .map(|s| {
            let name = strs.get(u32_at(s, 0)? as usize..).ok_or(Error::BadSegment)?;
            let name = name.split(|&c| c == 0).next().unwrap_or(&[]);
            Ok(Sym {
                name: core::str::from_utf8(name).map_err(|_| Error::BadSegment)?,
                bind: s[4] >> 4,
                shndx: u16_at(s, 6)?,
                value: u64_at(s, 8)?,
            })
        })
        .collect()
}

fn up(v: usize, a: usize) -> Result<usize, Error> {
    v.checked_next_multiple_of(a).ok_or(Error::OutOfRange)
}

/// Carica `d` in `mem`, che il programma vedrà all'indirizzo `base` (multiplo di pagina).
/// `import` è chiamata una volta per ogni simbolo mancante; `None` ferma tutto.
pub fn load<'a>(d: &'a [u8], base: u64, mem: &mut [u8], import: impl FnMut(&str) -> Option<Import>) -> Result<Loaded<'a>, Error> {
    load_aligned(d, base, mem, PAGE, import)
}

/// Come `load`, con le tre zone a multipli di `page` (una potenza di due: la grandezza delle pagine con cui
/// chi carica le protegge).
pub fn load_aligned<'a>(d: &'a [u8], base: u64, mem: &mut [u8], page: usize, mut import: impl FnMut(&str) -> Option<Import>) -> Result<Loaded<'a>, Error> {
    let secs = sections(d)?;
    let syms = symbols(d, &secs)?;
    mem.fill(0);
    let mut addr = alloc::vec![None; secs.len()];
    let mut at = 0usize;
    // Zone: 0 codice, 1 sola lettura, 2 scrivibile. In coda al codice i salti, ai dati gli import.
    let mut zones: [Range<usize>; 3] = [0..0, 0..0, 0..0];
    let mut got: Vec<u64> = alloc::vec![0; syms.len()];
    let mut data: Vec<Option<u64>> = alloc::vec![None; syms.len()];
    for zone in 0..3 {
        at = up(at, page)?;
        let start = at;
        for (i, s) in secs.iter().enumerate() {
            let z = if s.flags & 4 != 0 { 0 } else if s.flags & 1 != 0 { 2 } else { 1 };
            if s.flags & 2 == 0 || z != zone {
                continue;
            }
            if s.align > PAGE {
                return Err(Error::Unsupported);
            }
            at = up(at, s.align)?;
            let end = at.checked_add(s.size).filter(|&e| e <= mem.len()).ok_or(Error::OutOfRange)?;
            if s.kind != 8 {
                mem[at..end].copy_from_slice(bytes(d, s.off, s.size)?);
            }
            addr[i] = Some(base + at as u64);
            at = end;
        }
        for (i, s) in syms.iter().enumerate().skip(1) {
            let common = s.shndx == 0xFFF2;
            if zone == 0 && s.shndx == 0 && s.bind != 0 {
                match import(s.name) {
                    Some(Import::Func(target)) => {
                        at = up(at, VENEER)?;
                        let v = mem.get_mut(at..at + VENEER).ok_or(Error::OutOfRange)?;
                        v[..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
                        v[6..14].copy_from_slice(&target.to_le_bytes());
                        got[i] = base + at as u64;
                        at += VENEER;
                    }
                    // L'indirizzo si assegna nella zona dei dati.
                    Some(Import::Data(len)) => data[i] = Some(len),
                    None => return Err(Error::Missing),
                }
            }
            if zone == 2 && (common || data[i].is_some()) {
                // Nei simboli comuni `value` è l'allineamento e la misura sta nel campo dopo.
                let (len, align) = if common {
                    let tab = secs.iter().find(|s| s.kind == 2).ok_or(Error::BadSegment)?;
                    (u64_at(d, tab.off + i * 24 + 16)?, s.value.max(1) as usize)
                } else {
                    (data[i].unwrap_or(0), 16)
                };
                at = up(at, align.min(PAGE))?;
                got[i] = base + at as u64;
                at = usize::try_from(len).ok().and_then(|n| at.checked_add(n)).filter(|&e| e <= mem.len()).ok_or(Error::OutOfRange)?;
            }
        }
        zones[zone] = start..up(at, page)?;
    }
    // Indirizzo di ogni simbolo.
    for (i, s) in syms.iter().enumerate() {
        if let Some(Some(a)) = addr.get(s.shndx as usize) {
            got[i] = a.wrapping_add(s.value);
        } else if s.shndx == 0xFFF1 {
            got[i] = s.value;
        }
    }
    for r in secs.iter().filter(|s| s.kind == 4) {
        let Some(&Some(target)) = addr.get(r.info) else { continue };
        let room = secs[r.info].size as u64;
        for e in bytes(d, r.off, r.size)?.chunks_exact(24) {
            let (off, info, add) = (u64_at(e, 0)?, u64_at(e, 8)?, u64_at(e, 16)?);
            let sym = (info >> 32) as usize;
            let s = *got.get(sym).ok_or(Error::BadSegment)?;
            let value = s.wrapping_add(add);
            let place = target.wrapping_add(off);
            let (v, n) = match info as u32 {
                0 => continue,
                1 => (value, 8),
                2 | 4 => (i32::try_from(value.wrapping_sub(place) as i64).map_err(|_| Error::OutOfRange)? as u64, 4),
                10 => (u32::try_from(value).map_err(|_| Error::OutOfRange)? as u64, 4),
                11 => (i32::try_from(value as i64).map_err(|_| Error::OutOfRange)? as u64, 4),
                _ => return Err(Error::Unsupported),
            };
            if off.checked_add(n as u64).map_or(true, |end| end > room) {
                return Err(Error::OutOfRange);
            }
            let p = (place - base) as usize;
            mem[p..p + n].copy_from_slice(&v.to_le_bytes()[..n]);
        }
    }
    let [code, ro, rw] = zones;
    let syms = syms.iter().zip(got).filter(|(s, _)| s.bind != 0 && !s.name.is_empty()).map(|(s, a)| (s.name, a)).collect();
    Ok(Loaded { code, ro, rw, syms })
}
