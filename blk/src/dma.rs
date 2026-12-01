//! Descrittori DMA: liste PRP (NVMe) e tabelle PRDT (AHCI), per un buffer fisicamente
//! contiguo da `addr` lungo `len` byte. Nessun accesso alla memoria: il chiamante scrive le
//! voci calcolate qui nella pagina o tabella che il controller leggerà.

use crate::Error;

pub const PAGE: u64 = 4096;
/// Voci PRP in una pagina di lista (senza catena: fino a 2 MB + una pagina per richiesta).
pub const PRP_PER_PAGE: usize = (PAGE / 8) as usize;

/// Puntatori PRP di un comando NVMe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prp {
    pub prp1: u64,
    /// 0, la seconda pagina, oppure l'indirizzo della lista (`list_phys`).
    pub prp2: u64,
    /// Voci scritte in `list` (0 se la lista non serve).
    pub list_len: usize,
}

/// PRP per un buffer contiguo con pagine da 4 KB. `list` è la pagina di lista (mappata) e
/// `list_phys` il suo indirizzo fisico; si usa solo se il buffer tocca più di due pagine.
pub fn prp(addr: u64, len: usize, list: &mut [u64], list_phys: u64) -> Result<Prp, Error> {
    if len == 0 || addr & 3 != 0 {
        return Err(Error::Misaligned);
    }
    let first = PAGE - (addr % PAGE);
    if len as u64 <= first {
        return Ok(Prp { prp1: addr, prp2: 0, list_len: 0 });
    }
    let second = addr - addr % PAGE + PAGE;
    let rest = len as u64 - first;
    if rest <= PAGE {
        return Ok(Prp { prp1: addr, prp2: second, list_len: 0 });
    }
    let n = rest.div_ceil(PAGE) as usize;
    if n > list.len().min(PRP_PER_PAGE) || !list_phys.is_multiple_of(PAGE) {
        return Err(Error::OutOfRange);
    }
    for (i, e) in list[..n].iter_mut().enumerate() {
        *e = second + i as u64 * PAGE;
    }
    Ok(Prp { prp1: addr, prp2: list_phys, list_len: n })
}

/// Byte al massimo per una voce PRDT (campo DBC a 22 bit, byte - 1).
pub const PRD_MAX: u64 = 4 << 20;

/// Voce della tabella PRDT di AHCI (4 dword).
pub fn prd(addr: u64, bytes: u32, irq: bool) -> [u32; 4] {
    [addr as u32, (addr >> 32) as u32, 0, (bytes - 1) & 0x3F_FFFF | (irq as u32) << 31]
}

/// Riempie `out` con le voci PRDT per il buffer. Indirizzo e lunghezza devono essere pari.
/// Torna il numero di voci.
pub fn prdt(addr: u64, len: usize, out: &mut [[u32; 4]]) -> Result<usize, Error> {
    if len == 0 || addr & 1 != 0 || len & 1 != 0 {
        return Err(Error::Misaligned);
    }
    let mut a = addr;
    let mut left = len as u64;
    let mut n = 0;
    while left > 0 {
        let e = out.get_mut(n).ok_or(Error::OutOfRange)?;
        let b = left.min(PRD_MAX);
        *e = prd(a, b as u32, false);
        a += b;
        left -= b;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prp_una_e_due_pagine() {
        let mut l = [0u64; 4];
        assert_eq!(prp(0x10000, 4096, &mut l, 0x9000), Ok(Prp { prp1: 0x10000, prp2: 0, list_len: 0 }));
        assert_eq!(prp(0x10000, 8192, &mut l, 0x9000), Ok(Prp { prp1: 0x10000, prp2: 0x11000, list_len: 0 }));
        // Con offset: 512 byte a fine pagina più 4 KB nella seconda.
        assert_eq!(prp(0x10E00, 512 + 4096, &mut l, 0x9000), Ok(Prp { prp1: 0x10E00, prp2: 0x11000, list_len: 0 }));
    }

    #[test]
    fn prp_con_lista() {
        let mut l = [0u64; 8];
        let p = prp(0x20000, 5 * 4096, &mut l, 0x9000).unwrap();
        assert_eq!(p, Prp { prp1: 0x20000, prp2: 0x9000, list_len: 4 });
        assert_eq!(&l[..4], &[0x21000, 0x22000, 0x23000, 0x24000]);
        // 128 KB: 1 + 31 pagine.
        let mut big = [0u64; PRP_PER_PAGE];
        assert_eq!(prp(0x100000, 128 * 1024, &mut big, 0x9000).unwrap().list_len, 31);
    }

    #[test]
    fn prp_errori() {
        let mut l = [0u64; 2];
        assert_eq!(prp(0x10002, 512, &mut l, 0x9000), Err(Error::Misaligned));
        assert_eq!(prp(0x10000, 0, &mut l, 0x9000), Err(Error::Misaligned));
        assert_eq!(prp(0x10000, 5 * 4096, &mut l, 0x9000), Err(Error::OutOfRange));
        assert_eq!(prp(0x10000, 4 * 4096, &mut [0u64; 8], 0x9001), Err(Error::OutOfRange));
    }

    #[test]
    fn prdt_spezza_a_4_mb() {
        let mut t = [[0u32; 4]; 3];
        assert_eq!(prdt(0x1000, 512, &mut t), Ok(1));
        assert_eq!(t[0], [0x1000, 0, 0, 511]);
        assert_eq!(prdt(0x1_0000_0000, 9 << 20, &mut t), Ok(3));
        assert_eq!(t[0], [0, 1, 0, (4 << 20) - 1]);
        assert_eq!(t[1][0], 4 << 20);
        assert_eq!(t[2][3], (1 << 20) - 1);
        assert_eq!(prdt(0x1001, 512, &mut t), Err(Error::Misaligned));
        assert_eq!(prdt(0, 13 << 20, &mut t), Err(Error::OutOfRange));
    }

    #[test]
    fn prd_con_interrupt() {
        assert_eq!(prd(0x2000, 4096, true)[3], 0x8000_0FFF);
    }
}
