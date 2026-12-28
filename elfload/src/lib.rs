//! Caricatore ELF minimo, `no_std`, senza allocazione: ELF32 i386 (`parse`) ed ELF64
//! x86-64 / AArch64 (`parse64`).
//! Valida l'intestazione e i segmenti PT_LOAD di un eseguibile statico (ET_EXEC)
//! e copia i segmenti in un buffer che rappresenta la memoria a partire da `base`.
//! Non esegue nulla: il salto all'entry è compito del kernel.

#![no_std]
#[cfg(test)]
extern crate std;

/// Oggetti rilocabili (driver chiusi).
pub mod rel;

const EI_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
/// Macchine ELF64 accettate da `parse64`.
pub const EM_X86_64: u16 = 62;
pub const EM_AARCH64: u16 = 183;
/// Permessi di un segmento (`p_flags`).
pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;
const ELFDATA2LSB: u8 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const PT_DYNAMIC: u32 = 2;
const EM_386: u16 = 3;
const PT_LOAD: u32 = 1;
const PT_NOTE: u32 = 4;
/// Nota dei permessi chiesti dall'app: nome `Haiku`, tipo 1, un u32 (bit di `haiku-caps`).
pub const NOTE_CAPS: u32 = 1;
const EHDR_SIZE: usize = 52;
const PHDR_SIZE: usize = 32;
const MAX_PHNUM: usize = 32;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    /// File più corto dell'intestazione o di una tabella dichiarata.
    Truncated,
    /// Non è un ELF.
    BadMagic,
    /// Classe, ordine dei byte o macchina diversi da quelli chiesti.
    Unsupported,
    /// Tipo diverso da ET_EXEC (niente PIE, niente oggetti).
    NotExec,
    /// Intestazione di programma non valida.
    BadSegment,
    /// Segmento fuori dal buffer di memoria o dal file.
    OutOfRange,
    /// Salto all'entry negato: il programma non è isolato in memoria.
    NotIsolated,
    /// Simbolo che nessuno sa fornire (oggetti rilocabili).
    Missing,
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
    wide: bool,
    machine: u16,
    /// Eseguibile a posizione libera (ELF64 ET_DYN): indirizzi relativi alla base scelta da chi carica.
    pub pie: bool,
    /// Indirizzo di ingresso (e_entry).
    pub entry: u64,
}

/// Un segmento PT_LOAD: bytes da copiare dal file, e dimensione in memoria (con bss).
#[derive(Debug, PartialEq, Eq)]
pub struct Segment<'a> {
    pub vaddr: u64,
    pub file: &'a [u8],
    pub memsz: u64,
    /// `PF_X`, `PF_W`, lettura.
    pub flags: u32,
}

fn u16_at(d: &[u8], o: usize) -> Result<u16, Error> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(Error::Truncated)
}

fn u32_at(d: &[u8], o: usize) -> Result<u32, Error> {
    d.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Error::Truncated)
}

fn u64_at(d: &[u8], o: usize) -> Result<u64, Error> {
    Ok(u32_at(d, o)? as u64 | (u32_at(d, o + 4)? as u64) << 32)
}

/// Valida un ELF32 i386 e restituisce l'immagine.
pub fn parse(data: &[u8]) -> Result<Image<'_>, Error> {
    parse_as(data, false, EM_386, false)
}

/// Valida l'eseguibile di un'app per `machine`: ELF32 se è `EM_386`, se no ELF64.
pub fn parse_app(data: &[u8], machine: u16) -> Result<Image<'_>, Error> {
    parse_as(data, machine != EM_386, machine, true)
}

/// Valida un ELF64 per la macchina `machine` (`EM_X86_64`, `EM_AARCH64`).
pub fn parse64(data: &[u8], machine: u16) -> Result<Image<'_>, Error> {
    parse_as(data, true, machine, true)
}

fn parse_as(data: &[u8], wide: bool, machine: u16, dyn_ok: bool) -> Result<Image<'_>, Error> {
    let (ehdr, phdr) = if wide { (64, 56) } else { (EHDR_SIZE, PHDR_SIZE) };
    if data.len() < ehdr {
        return Err(Error::Truncated);
    }
    if data[0..4] != EI_MAGIC {
        return Err(Error::BadMagic);
    }
    if data[4] != if wide { ELFCLASS64 } else { ELFCLASS32 } || data[5] != ELFDATA2LSB {
        return Err(Error::Unsupported);
    }
    if u16_at(data, 18)? != machine {
        return Err(Error::Unsupported);
    }
    let ty = u16_at(data, 16)?;
    if ty != ET_EXEC && !(dyn_ok && ty == ET_DYN) {
        return Err(Error::NotExec);
    }
    let (entry, phoff, ph) = if wide {
        (u64_at(data, 24)?, u64_at(data, 32)?, 54)
    } else {
        (u32_at(data, 24)? as u64, u32_at(data, 28)? as u64, 42)
    };
    let phoff = usize::try_from(phoff).map_err(|_| Error::Truncated)?;
    let phentsize = u16_at(data, ph)? as usize;
    let phnum = u16_at(data, ph + 2)? as usize;
    if phentsize != phdr || phnum > MAX_PHNUM {
        return Err(Error::BadSegment);
    }
    let end = phoff.checked_add(phnum * phdr).ok_or(Error::Truncated)?;
    if end > data.len() {
        return Err(Error::Truncated);
    }
    Ok(Image { data, phoff, phnum, wide, machine, pie: ty == ET_DYN, entry })
}

impl<'a> Image<'a> {
    /// Segmenti PT_LOAD, nell'ordine del file. Ogni elemento è validato.
    pub fn segments(&self) -> impl Iterator<Item = Result<Segment<'a>, Error>> + '_ {
        self.of_type(PT_LOAD)
    }

    /// Permessi chiesti nella nota `Haiku`/`NOTE_CAPS` (manifest dentro l'ELF). `None` se manca.
    pub fn caps_note(&self) -> Option<u32> {
        self.of_type(PT_NOTE).filter_map(Result::ok).find_map(|s| {
            let mut n = s.file;
            while n.len() >= 12 {
                let (nsz, dsz, ty) = (u32_at(n, 0).ok()? as usize, u32_at(n, 4).ok()? as usize, u32_at(n, 8).ok()?);
                let d = 12 + (nsz + 3) / 4 * 4;
                if n.get(12..12 + nsz)? == b"Haiku\0" && ty == NOTE_CAPS && dsz == 4 {
                    return u32_at(n, d).ok();
                }
                n = n.get(d + (dsz + 3) / 4 * 4..)?;
            }
            None
        })
    }

    /// Byte per parola rilocata.
    pub fn word(&self) -> usize {
        if self.wide { 8 } else { 4 }
    }

    /// Rilocazioni di un PIE (`DT_RELA`; `DT_REL` a 32 bit): solo del tipo "base + addendo" (`R_*_RELATIVE`), date a
    /// `f` come (indirizzo, addendo) relativi alla base. Altri tipi o tabelle fuori dal file: errore.
    pub fn relocs(&self, mut f: impl FnMut(u64, u64) -> Result<(), Error>) -> Result<(), Error> {
        if !self.wide {
            return self.relocs32(f);
        }
        let Some(dynamic) = self.of_type(PT_DYNAMIC).next() else { return Ok(()) };
        let (mut rela, mut size) = (None, 0u64);
        for e in dynamic?.file.chunks_exact(16) {
            match u64_at(e, 0)? {
                0 => break,
                7 => rela = Some(u64_at(e, 8)?),
                8 => size = u64_at(e, 8)?,
                17 | 23 => return Err(Error::BadSegment), // DT_REL, DT_JMPREL: non usati qui
                _ => {}
            }
        }
        let Some(rela) = rela else { return Ok(()) };
        let seg = self.segments().filter_map(Result::ok).find(|s| s.vaddr <= rela && rela - s.vaddr < s.file.len() as u64).ok_or(Error::OutOfRange)?;
        let start = (rela - seg.vaddr) as usize;
        let table = usize::try_from(size).ok().and_then(|n| seg.file.get(start..start.checked_add(n)?)).ok_or(Error::OutOfRange)?;
        let relative = if self.machine == EM_AARCH64 { 1027 } else { 8 };
        for r in table.chunks_exact(24) {
            if u32_at(r, 8)? != relative {
                return Err(Error::BadSegment);
            }
            f(u64_at(r, 0)?, u64_at(r, 16)?)?;
        }
        Ok(())
    }

    /// Byte del file a partire dall'indirizzo `at`, fino alla fine del suo segmento.
    fn at(&self, at: u64) -> Option<&'a [u8]> {
        let s = self.segments().filter_map(Result::ok).find(|s| s.vaddr <= at && at - s.vaddr < s.file.len() as u64)?;
        s.file.get((at - s.vaddr) as usize..)
    }

    /// ELF32: la tabella è `DT_REL` e l'addendo sta nella parola da rilocare.
    fn relocs32(&self, mut f: impl FnMut(u64, u64) -> Result<(), Error>) -> Result<(), Error> {
        let Some(dynamic) = self.of_type(PT_DYNAMIC).next() else { return Ok(()) };
        let (mut rel, mut size) = (None, 0usize);
        for e in dynamic?.file.chunks_exact(8) {
            match u32_at(e, 0)? {
                0 => break,
                17 => rel = Some(u32_at(e, 4)? as u64),
                18 => size = u32_at(e, 4)? as usize,
                7 | 23 => return Err(Error::BadSegment), // DT_RELA, DT_JMPREL: non usati qui
                _ => {}
            }
        }
        let Some(rel) = rel else { return Ok(()) };
        let table = self.at(rel).and_then(|d| d.get(..size)).ok_or(Error::OutOfRange)?;
        for r in table.chunks_exact(8) {
            if u32_at(r, 4)? != 8 {
                return Err(Error::BadSegment);
            }
            let at = u32_at(r, 0)? as u64;
            // Oltre il file sono zeri.
            f(at, self.at(at).map_or(Ok(0), |d| u32_at(d, 0))? as u64)?;
        }
        Ok(())
    }

    fn of_type(&self, want: u32) -> impl Iterator<Item = Result<Segment<'a>, Error>> + '_ {
        let size = if self.wide { 56 } else { PHDR_SIZE };
        (0..self.phnum).filter_map(move |i| {
            let o = self.phoff + i * size;
            let ty = match u32_at(self.data, o) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
            if ty != want {
                return None;
            }
            Some(self.segment(o))
        })
    }

    fn segment(&self, o: usize) -> Result<Segment<'a>, Error> {
        let d = self.data;
        let (off, vaddr, filesz, memsz, flags) = if self.wide {
            (u64_at(d, o + 8)?, u64_at(d, o + 16)?, u64_at(d, o + 32)?, u64_at(d, o + 40)?, u32_at(d, o + 4)?)
        } else {
            let w = |k| u32_at(d, o + k).map(u64::from);
            (w(4)?, w(8)?, w(16)?, w(20)?, u32_at(d, o + 24)?)
        };
        if filesz > memsz {
            return Err(Error::BadSegment);
        }
        let off = usize::try_from(off).map_err(|_| Error::OutOfRange)?;
        let end = usize::try_from(filesz).ok().and_then(|n| off.checked_add(n)).ok_or(Error::OutOfRange)?;
        let file = d.get(off..end).ok_or(Error::OutOfRange)?;
        Ok(Segment { vaddr, file, memsz, flags })
    }
}

/// Copia i segmenti in `mem`, che rappresenta la memoria a partire da `base`.
/// Il resto del segmento (bss) viene azzerato. Restituisce l'entry.
pub fn load(image: &Image<'_>, base: u64, mem: &mut [u8]) -> Result<u64, Error> {
    for seg in image.segments() {
        let seg = seg?;
        let start = usize::try_from(seg.vaddr.checked_sub(base).ok_or(Error::OutOfRange)?).map_err(|_| Error::OutOfRange)?;
        let end = usize::try_from(seg.memsz).ok().and_then(|n| start.checked_add(n)).ok_or(Error::OutOfRange)?;
        let dst = mem.get_mut(start..end).ok_or(Error::OutOfRange)?;
        let n = seg.file.len();
        dst[..n].copy_from_slice(seg.file);
        dst[n..].fill(0);
    }
    if image.entry < base || image.entry - base >= mem.len() as u64 {
        return Err(Error::OutOfRange);
    }
    Ok(image.entry)
}

/// Carica e restituisce l'entry solo se l'isolamento richiesto è `Isolation::Memory`.
/// Senza isolamento il programma viene validato e copiato, ma il salto è negato.
pub fn entry_checked(image: &Image<'_>, base: u64, mem: &mut [u8], iso: Isolation) -> Result<u64, Error> {
    let entry = load(image, base, mem)?;
    match iso {
        Isolation::Memory => Ok(entry),
        Isolation::None => Err(Error::NotIsolated),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_nella_nota() {
        let elf = include_bytes!("../../apps/bin/punto-x86_64.elf");
        assert_eq!(parse64(elf, EM_X86_64).unwrap().caps_note(), Some(0x83));
        let ciao = include_bytes!("../../apps/bin/ciao-x86_64.elf");
        assert_eq!(parse64(ciao, EM_X86_64).unwrap().caps_note(), None);
    }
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

    /// ELF64 con un PT_LOAD eseguibile `code` a `vaddr`.
    fn elf64(machine: u16, vaddr: u64, code: &[u8], memsz: u64) -> Vec<u8> {
        let mut b = vec![0u8; 64 + 56];
        b[0..4].copy_from_slice(&EI_MAGIC);
        b[4] = ELFCLASS64;
        b[5] = ELFDATA2LSB;
        b[16..18].copy_from_slice(&ET_EXEC.to_le_bytes());
        b[18..20].copy_from_slice(&machine.to_le_bytes());
        b[24..32].copy_from_slice(&vaddr.to_le_bytes());
        b[32..40].copy_from_slice(&64u64.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&1u16.to_le_bytes());
        b[64..68].copy_from_slice(&PT_LOAD.to_le_bytes());
        b[68..72].copy_from_slice(&(PF_X | 4).to_le_bytes());
        b[72..80].copy_from_slice(&120u64.to_le_bytes());
        b[80..88].copy_from_slice(&vaddr.to_le_bytes());
        b[96..104].copy_from_slice(&(code.len() as u64).to_le_bytes());
        b[104..112].copy_from_slice(&memsz.to_le_bytes());
        b.extend_from_slice(code);
        b
    }

    #[test]
    fn elf64_loads_and_checks_machine() {
        let b = elf64(EM_AARCH64, 0x8000_0000, &[1, 2, 3, 4], 8);
        assert_eq!(parse64(&b, EM_X86_64).err(), Some(Error::Unsupported));
        assert_eq!(parse(&b).err(), Some(Error::Unsupported));
        let img = parse64(&b, EM_AARCH64).unwrap();
        let s = img.segments().next().unwrap().unwrap();
        assert_eq!((s.vaddr, s.memsz, s.flags), (0x8000_0000, 8, PF_X | 4));
        let mut mem = [0xffu8; 16];
        assert_eq!(load(&img, 0x8000_0000, &mut mem), Ok(0x8000_0000));
        assert_eq!(&mem[..9], &[1, 2, 3, 4, 0, 0, 0, 0, 0xff]);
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
