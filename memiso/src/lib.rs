//! Isolamento di memoria per i programmi, i686 con paginazione a 2 livelli.
//! Qui: una tabella di pagine (1024 voci = 4 MiB) con le sole pagine del programma
//! marcate utente. Niente CR3, niente kernel: la struttura è testabile sull'host.
//! Il kernel la caricherà in CR3 solo quando la regola in docs/architecture.md lo permette.

#![no_std]

pub const PAGE: u32 = 4096;
/// Inizio dello spazio del kernel (convenzione 3G/1G): nessuna pagina utente sopra.
pub const USER_TOP: u32 = 0xC000_0000;
/// Dimensione coperta da una tabella di pagine.
pub const TABLE_SPAN: u32 = 1024 * PAGE;

const PRESENT: u32 = 1 << 0;
const WRITE: u32 = 1 << 1;
const USER: u32 = 1 << 2;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    /// Indirizzo o lunghezza non multipli di una pagina, o lunghezza zero.
    Unaligned,
    /// Pagina già mappata: nessuna sovrapposizione.
    Overlap,
    /// Intervallo che entra nello spazio del kernel o fuori dalla tabella.
    OutOfRange,
}

/// Tabella di pagine: 1024 voci a 32 bit, allineata a 4 KiB.
#[repr(C, align(4096))]
pub struct Table {
    pub entries: [u32; 1024],
}

impl Table {
    pub const fn new() -> Self {
        Table { entries: [0; 1024] }
    }
}

fn index_of(virt: u32, base: u32) -> Result<usize, Error> {
    let off = virt.checked_sub(base).ok_or(Error::OutOfRange)?;
    if off >= TABLE_SPAN {
        return Err(Error::OutOfRange);
    }
    Ok((off / PAGE) as usize)
}

/// Mappa `len` byte da `phys` a `virt` come pagine utente. `base` è l'indirizzo
/// virtuale che la tabella copre (multiplo di TABLE_SPAN, sotto USER_TOP).
pub fn map_user(t: &mut Table, base: u32, virt: u32, phys: u32, len: u32, writable: bool) -> Result<(), Error> {
    if len == 0 || virt % PAGE != 0 || phys % PAGE != 0 || len % PAGE != 0 {
        return Err(Error::Unaligned);
    }
    let end = virt.checked_add(len).ok_or(Error::OutOfRange)?;
    if end > USER_TOP {
        return Err(Error::OutOfRange);
    }
    let first = index_of(virt, base)?;
    let last = index_of(end - PAGE, base)?;
    // Controllo completo prima di scrivere: niente mappature parziali.
    if t.entries[first..=last].iter().any(|e| e & PRESENT != 0) {
        return Err(Error::Overlap);
    }
    let flags = PRESENT | USER | if writable { WRITE } else { 0 };
    for (k, i) in (first..=last).enumerate() {
        t.entries[i] = (phys + k as u32 * PAGE) | flags;
    }
    Ok(())
}

/// Rimuove le mappature di `len` byte da `virt`.
pub fn unmap_user(t: &mut Table, base: u32, virt: u32, len: u32) -> Result<(), Error> {
    if len == 0 || virt % PAGE != 0 || len % PAGE != 0 {
        return Err(Error::Unaligned);
    }
    let first = index_of(virt, base)?;
    let last = index_of(virt + len - PAGE, base)?;
    for e in &mut t.entries[first..=last] {
        *e = 0;
    }
    Ok(())
}

/// Vero se la pagina di `virt` è mappata e accessibile dall'utente.
pub fn is_user(t: &Table, base: u32, virt: u32) -> bool {
    match index_of(virt, base) {
        Ok(i) => t.entries[i] & (PRESENT | USER) == (PRESENT | USER),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x0040_0000;

    #[test]
    fn maps_pages_as_user_only() {
        let mut t = Table::new();
        map_user(&mut t, BASE, BASE, 0x0010_0000, 2 * PAGE, true).unwrap();
        assert!(is_user(&t, BASE, BASE));
        assert!(is_user(&t, BASE, BASE + PAGE));
        assert!(!is_user(&t, BASE, BASE + 2 * PAGE));
        assert_eq!(t.entries[0], 0x0010_0000 | 0b111);
        assert_eq!(t.entries[1], 0x0010_1000 | 0b111);
    }

    #[test]
    fn read_only_pages_have_no_write_bit() {
        let mut t = Table::new();
        map_user(&mut t, BASE, BASE, 0x0010_0000, PAGE, false).unwrap();
        assert_eq!(t.entries[0] & 2, 0);
    }

    #[test]
    fn refuses_overlap_without_partial_write() {
        let mut t = Table::new();
        map_user(&mut t, BASE, BASE + PAGE, 0x0020_0000, PAGE, true).unwrap();
        let before = t.entries;
        // copre BASE..BASE+3*PAGE: la pagina BASE+PAGE è già occupata
        assert_eq!(map_user(&mut t, BASE, BASE, 0x0030_0000, 3 * PAGE, true), Err(Error::Overlap));
        assert_eq!(t.entries, before);
    }

    #[test]
    fn refuses_kernel_range_and_bad_alignment() {
        let mut t = Table::new();
        assert_eq!(map_user(&mut t, BASE, USER_TOP, 0, PAGE, true), Err(Error::OutOfRange));
        assert_eq!(map_user(&mut t, BASE, BASE, 0, PAGE - 1, true), Err(Error::Unaligned));
        assert_eq!(map_user(&mut t, BASE, BASE + 1, 0, PAGE, true), Err(Error::Unaligned));
        assert_eq!(map_user(&mut t, BASE, BASE, 0, 0, true), Err(Error::Unaligned));
    }

    #[test]
    fn unmap_then_remap() {
        let mut t = Table::new();
        map_user(&mut t, BASE, BASE, 0x0010_0000, 4 * PAGE, true).unwrap();
        unmap_user(&mut t, BASE, BASE, 4 * PAGE).unwrap();
        assert!(!is_user(&t, BASE, BASE));
        map_user(&mut t, BASE, BASE, 0x0050_0000, PAGE, true).unwrap();
        assert!(is_user(&t, BASE, BASE));
    }
}
