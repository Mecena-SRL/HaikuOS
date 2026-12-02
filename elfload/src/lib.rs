//! Caricatore ELF32 i386 minimo, `no_std`, senza allocazione.
//! Valida l'intestazione e i segmenti PT_LOAD di un eseguibile statico (ET_EXEC)
//! e copia i segmenti in un buffer che rappresenta la memoria a partire da `base`.
//! Non esegue nulla: il salto all'entry è compito del kernel.

#![no_std]
#[cfg(test)]
extern crate std;

const EI_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS32: u8 = 1;
const ELFDATA2LSB: u8 = 1;
const ET_EXEC: u16 = 2;
const EM_386: u16 = 3;
const PT_LOAD: u32 = 1;
const EHDR_SIZE: usize = 52;
const PHDR_SIZE: usize = 32;
const MAX_PHNUM: usize = 32;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    /// File più corto dell'intestazione o di una tabella dichiarata.
    Truncated,
    /// Non è un ELF.
    BadMagic,
    /// Non è ELF32, little-endian, i386.
    Unsupported,
    /// Tipo diverso da ET_EXEC (niente PIE, niente oggetti).
    NotExec,
    /// Intestazione di programma non valida.
    BadSegment,
    /// Segmento fuori dal buffer di memoria o dal file.
    OutOfRange,
    /// Salto all'entry negato: il programma non è isolato in memoria.
    NotIsolated,
}

/// Livello di isolamento richiesto prima di saltare all'entry.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Isolation {
    /// Nessun isolamento: il salto è sempre negato.
    None,
    /// Memoria isolata per il programma. Nessun chiamante deve usarlo finché
    /// la gestione della memoria non è pronta (vedi docs/architecture.md).
    Memory,
}

/// Immagine ELF validata.
pub struct Image<'a> {
    data: &'a [u8],
    phoff: usize,
    phnum: usize,
    /// Indirizzo di ingresso (e_entry).
    pub entry: u32,
}

/// Un segmento PT_LOAD: bytes da copiare dal file, e dimensione in memoria (con bss).
#[derive(Debug, PartialEq, Eq)]
pub struct Segment<'a> {
    pub vaddr: u32,
    pub file: &'a [u8],
    pub memsz: u32,
}

fn u16_at(d: &[u8], o: usize) -> Result<u16, Error> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(Error::Truncated)
}

fn u32_at(d: &[u8], o: usize) -> Result<u32, Error> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Error::Truncated)
}

/// Valida l'intestazione ELF e restituisce l'immagine.
pub fn parse(data: &[u8]) -> Result<Image<'_>, Error> {
    if data.len() < EHDR_SIZE {
        return Err(Error::Truncated);
    }
    if data[0..4] != EI_MAGIC {
        return Err(Error::BadMagic);
    }
    if data[4] != ELFCLASS32 || data[5] != ELFDATA2LSB {
        return Err(Error::Unsupported);
    }
    if u16_at(data, 18)? != EM_386 {
        return Err(Error::Unsupported);
    }
    if u16_at(data, 16)? != ET_EXEC {
        return Err(Error::NotExec);
    }
    let entry = u32_at(data, 24)?;
    let phoff = u32_at(data, 28)? as usize;
    let phentsize = u16_at(data, 42)? as usize;
    let phnum = u16_at(data, 44)? as usize;
    if phentsize != PHDR_SIZE || phnum > MAX_PHNUM {
        return Err(Error::BadSegment);
    }
    let end = phoff.checked_add(phnum * PHDR_SIZE).ok_or(Error::Truncated)?;
    if end > data.len() {
        return Err(Error::Truncated);
    }
    Ok(Image { data, phoff, phnum, entry })
}

impl<'a> Image<'a> {
    /// Segmenti PT_LOAD, nell'ordine del file. Ogni elemento è validato.
    pub fn segments(&self) -> impl Iterator<Item = Result<Segment<'a>, Error>> + '_ {
        (0..self.phnum).filter_map(move |i| {
            let o = self.phoff + i * PHDR_SIZE;
            let ty = match u32_at(self.data, o) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            if ty != PT_LOAD {
                return None;
            }
            Some(self.segment(o))
        })
    }

    fn segment(&self, o: usize) -> Result<Segment<'a>, Error> {
        let off = u32_at(self.data, o + 4)? as usize;
        let vaddr = u32_at(self.data, o + 8)?;
        let filesz = u32_at(self.data, o + 16)? as usize;
        let memsz = u32_at(self.data, o + 20)?;
        if filesz > memsz as usize {
            return Err(Error::BadSegment);
        }
        let end = off.checked_add(filesz).ok_or(Error::OutOfRange)?;
        let file = self.data.get(off..end).ok_or(Error::OutOfRange)?;
        Ok(Segment { vaddr, file, memsz })
    }
}

/// Copia i segmenti in `mem`, che rappresenta la memoria a partire da `base`.
/// Il resto del segmento (bss) viene azzerato. Restituisce l'entry.
pub fn load(image: &Image<'_>, base: u32, mem: &mut [u8]) -> Result<u32, Error> {
    for seg in image.segments() {
        let seg = seg?;
        let start = seg.vaddr.checked_sub(base).ok_or(Error::OutOfRange)? as usize;
        let end = start.checked_add(seg.memsz as usize).ok_or(Error::OutOfRange)?;
        let dst = mem.get_mut(start..end).ok_or(Error::OutOfRange)?;
        let n = seg.file.len();
        dst[..n].copy_from_slice(seg.file);
        dst[n..].fill(0);
    }
    if image.entry < base || image.entry as u64 >= base as u64 + mem.len() as u64 {
        return Err(Error::OutOfRange);
    }
    Ok(image.entry)
}

/// Carica e restituisce l'entry solo se l'isolamento richiesto è `Isolation::Memory`.
/// Senza isolamento il programma viene validato e copiato, ma il salto è negato.
pub fn entry_checked(image: &Image<'_>, base: u32, mem: &mut [u8], iso: Isolation) -> Result<u32, Error> {
    let entry = load(image, base, mem)?;
    match iso {
        Isolation::Memory => Ok(entry),
        Isolation::None => Err(Error::NotIsolated),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    /// ELF32 i386 ET_EXEC con un solo PT_LOAD: `code` a 0x1000 (file), memsz `memsz`.
    fn elf(entry: u32, code: &[u8], memsz: u32, vaddr: u32) -> Vec<u8> {
        let mut b = vec![0u8; EHDR_SIZE + PHDR_SIZE];
        b[0..4].copy_from_slice(&EI_MAGIC);
        b[4] = ELFCLASS32;
        b[5] = ELFDATA2LSB;
        b[16..18].copy_from_slice(&ET_EXEC.to_le_bytes());
        b[18..20].copy_from_slice(&EM_386.to_le_bytes());
        b[24..28].copy_from_slice(&entry.to_le_bytes());
        b[28..32].copy_from_slice(&(EHDR_SIZE as u32).to_le_bytes());
        b[42..44].copy_from_slice(&(PHDR_SIZE as u16).to_le_bytes());
        b[44..46].copy_from_slice(&1u16.to_le_bytes());
        let p = EHDR_SIZE;
        let data_off = (EHDR_SIZE + PHDR_SIZE) as u32;
        b[p..p + 4].copy_from_slice(&PT_LOAD.to_le_bytes());
        b[p + 4..p + 8].copy_from_slice(&data_off.to_le_bytes());
        b[p + 8..p + 12].copy_from_slice(&vaddr.to_le_bytes());
        b[p + 16..p + 20].copy_from_slice(&(code.len() as u32).to_le_bytes());
        b[p + 20..p + 24].copy_from_slice(&memsz.to_le_bytes());
        b.extend_from_slice(code);
        b
    }

    #[test]
    fn loads_code_and_zeroes_bss() {
        let img_bytes = elf(0x1000, &[0x90, 0xc3], 8, 0x1000);
        let img = parse(&img_bytes).unwrap();
        assert_eq!(img.entry, 0x1000);
        let mut mem = [0xffu8; 16];
        let e = load(&img, 0x1000, &mut mem).unwrap();
        assert_eq!(e, 0x1000);
        assert_eq!(&mem[..8], &[0x90, 0xc3, 0, 0, 0, 0, 0, 0]);
        assert_eq!(mem[8], 0xff); // fuori dal segmento: intatto
    }

    #[test]
    fn rejects_bad_headers() {
        let mut b = elf(0x1000, &[0x90], 1, 0x1000);
        assert_eq!(parse(&b[..40]).err(), Some(Error::Truncated));
        b[0] = 0;
        assert_eq!(parse(&b).err(), Some(Error::BadMagic));
        let mut b = elf(0x1000, &[0x90], 1, 0x1000);
        b[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        assert_eq!(parse(&b).err(), Some(Error::NotExec));
        let mut b = elf(0x1000, &[0x90], 1, 0x1000);
        b[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86-64
        assert_eq!(parse(&b).err(), Some(Error::Unsupported));
    }

    #[test]
    fn rejects_segments_outside_memory_or_file() {
        // memoria troppo piccola per il segmento
        let img_bytes = elf(0x1000, &[0x90; 8], 8, 0x1000);
        let img = parse(&img_bytes).unwrap();
        let mut small = [0u8; 4];
        assert_eq!(load(&img, 0x1000, &mut small), Err(Error::OutOfRange));
        // vaddr sotto la base
        let mut mem = [0u8; 16];
        assert_eq!(load(&img, 0x2000, &mut mem), Err(Error::OutOfRange));
        // filesz oltre la fine del file
        let mut bad = elf(0x1000, &[0x90; 4], 4, 0x1000);
        bad[EHDR_SIZE + 16..EHDR_SIZE + 20].copy_from_slice(&100u32.to_le_bytes());
        bad[EHDR_SIZE + 20..EHDR_SIZE + 24].copy_from_slice(&100u32.to_le_bytes());
        let img = parse(&bad).unwrap();
        assert!(matches!(img.segments().next(), Some(Err(Error::OutOfRange))));
    }

    #[test]
    fn entry_must_be_inside_memory() {
        let img_bytes = elf(0x5000, &[0x90], 1, 0x1000);
        let img = parse(&img_bytes).unwrap();
        let mut mem = [0u8; 16];
        assert_eq!(load(&img, 0x1000, &mut mem), Err(Error::OutOfRange));
    }

    #[test]
    fn entry_is_refused_without_isolation() {
        let img_bytes = elf(0x1000, &[0x90], 1, 0x1000);
        let img = parse(&img_bytes).unwrap();
        let mut mem = [0u8; 16];
        assert_eq!(entry_checked(&img, 0x1000, &mut mem, Isolation::None), Err(Error::NotIsolated));
        assert_eq!(entry_checked(&img, 0x1000, &mut mem, Isolation::Memory), Ok(0x1000));
    }
}
