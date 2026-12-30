//! IOMMU Intel VT-d: tabelle che dicono a ogni dispositivo quale memoria può toccare con il DMA.
//! Qui solo il formato (puro, testato sull'host); registri e memoria fisica stanno nel kernel x86.
//!
//! - Tabella radice (256 bus) → tabella di contesto (256 dev.fn) → tabelle di pagine di secondo
//!   livello (formato IA-32e, 3 o 4 livelli). Indirizzo del dispositivo = indirizzo fisico (identità).
//! - Un dominio senza una pagina mappata = il dispositivo non la vede: il DMA lì dà un guasto.
//! Specifica: Intel VT-d, capitoli 9 (formati) e 10 (registri).

/// Pagine di tabella: chi costruisce fornisce pagine azzerate da 4 KB.
pub trait Pages {
    /// Nuova pagina azzerata: indirizzo fisico.
    fn alloc(&mut self) -> Option<u64>;
    /// Le 512 voci della pagina all'indirizzo fisico `pa`.
    fn table(&mut self, pa: u64) -> &mut [u64; 512];
}

pub const R: u64 = 1;
pub const W: u64 = 2;
const PS: u64 = 1 << 7;
const ADDR: u64 = 0x000F_FFFF_FFFF_F000;
const MB2: u64 = 1 << 21;
const KB4: u64 = 1 << 12;

/// Voce della tabella radice per un bus: punta alla tabella di contesto.
pub fn root_entry(ctx: u64) -> [u64; 2] {
    [ctx & ADDR | 1, 0]
}

/// Voce di contesto per un dispositivo: traduzione con tabelle di secondo livello `slpt`,
/// larghezza `levels` (3 = 39 bit, 4 = 48 bit), dominio `did`.
pub fn context_entry(slpt: u64, levels: u8, did: u16) -> [u64; 2] {
    [slpt & ADDR | 1, (levels as u64 - 2) | (did as u64) << 8]
}

/// Voce di contesto a passaggio diretto (tipo 2): il dispositivo vede la memoria com'è, senza tabelle.
/// Solo se l'unità lo dichiara (ECAP bit 6).
pub fn passthrough_entry(levels: u8, did: u16) -> [u64; 2] {
    [2 << 2 | 1, (levels as u64 - 2) | (did as u64) << 8]
}

/// Livelli di tabella comuni a più unità dai registri CAP (campo SAGAW): 4 (48 bit) se tutte lo
/// hanno, se no 3 (39 bit).
pub fn levels(caps: impl Iterator<Item = u64>) -> Option<u8> {
    let common = caps.fold(0x1F, |a, c| a & (c >> 8) & 0x1F);
    if common & 4 != 0 { Some(4) } else if common & 2 != 0 { Some(3) } else { None }
}

/// Descrittori della coda di invalidazione (128 bit): cache di contesto e IOTLB, tutto.
pub const QI_CONTEXT: [u64; 2] = [1 | 1 << 4, 0];
/// Con lo svuotamento di letture (bit 7) e scritture (bit 6) in volo, se l'unità lo sa fare.
pub fn qi_iotlb(cap: u64) -> [u64; 2] {
    [2 | 1 << 4 | (cap >> 54 & 1) << 6 | (cap >> 55 & 1) << 7, 0]
}
/// Attesa: finite le precedenti, l'unità scrive `mark` all'indirizzo `at`.
pub fn qi_wait(at: u64, mark: u32) -> [u64; 2] {
    [5 | 1 << 5 | (mark as u64) << 32, at & !3]
}

/// Dimentica tutte le voci di rimappatura degli interrupt.
pub const QI_INTERRUPTS: [u64; 2] = [4, 0];

/// Voci nella tabella degli interrupt: una pagina.
pub const IRQS: usize = 256;

/// Registro IRTA per la tabella `table` di `IRQS` voci, con APIC a 8 bit.
pub fn irq_table(table: u64) -> u64 {
    table & ADDR | (IRQS.trailing_zeros() as u64 - 1)
}

/// Voce della tabella degli interrupt: vettore `vector` all'APIC `apic`, consegna fissa, e solo se a
/// chiederlo è `rid`. Una voce azzerata scarta l'interrupt.
pub fn irq_entry(rid: u16, apic: u8, vector: u8) -> [u64; 2] {
    [1 | (vector as u64) << 16 | (apic as u64) << 40, rid as u64 | 1 << 18]
}

/// Indirizzo e dato MSI che chiedono la voce `n`.
pub fn irq_message(n: u16) -> (u64, u32) {
    (0xFEE0_0000 | (n as u64 & 0x7FFF) << 5 | 1 << 4 | 1 << 3 | (n as u64 >> 15) << 2, 0)
}

/// Mappa `[start, end)` in identità con permessi `perm`, pagine da 2 MB dove allineate (se
/// `big`), da 4 KB altrove. `None` se mancano pagine di tabella o se `start`/`end` non sono
/// allineati a 4 KB (arrotondare aprirebbe al DMA i bordi di una zona protetta).
pub fn map(p: &mut impl Pages, top: u64, levels: u8, start: u64, end: u64, perm: u64, big: bool) -> Option<()> {
    if (start | end) & (KB4 - 1) != 0 {
        return None;
    }
    let mut a = start;
    while a < end {
        let large = big && a % MB2 == 0 && a + MB2 <= end;
        let leaf_level = if large { 2 } else { 1 };
        let mut t = top;
        for lvl in (leaf_level + 1..=levels).rev() {
            let i = (a >> (12 + 9 * (lvl as u64 - 1))) as usize & 511;
            let e = p.table(t)[i];
            t = if e & 3 == 0 {
                let n = p.alloc()?;
                p.table(t)[i] = n | R | W;
                n
            } else if e & PS != 0 {
                return None; // già pagina grande: non si spezza qui
            } else {
                e & ADDR
            };
        }
        let i = (a >> (12 + 9 * (leaf_level as u64 - 1))) as usize & 511;
        p.table(t)[i] = a | perm | if large { PS } else { 0 };
        a += if large { MB2 } else { KB4 };
    }
    Some(())
}

/// Traduzione come la farebbe l'IOMMU: `Some(fisico)` se mappato con almeno `perm`.
pub fn walk(p: &mut impl Pages, top: u64, levels: u8, iova: u64, perm: u64) -> Option<u64> {
    let mut t = top;
    for lvl in (1..=levels).rev() {
        let sh = 12 + 9 * (lvl as u64 - 1);
        let e = p.table(t)[(iova >> sh) as usize & 511];
        if e & perm != perm {
            return None;
        }
        if lvl == 1 || e & PS != 0 {
            return Some((e & ADDR & !((1 << sh) - 1)) | (iova & ((1 << sh) - 1)));
        }
        t = e & ADDR;
    }
    None
}

/// Registro di guasto (128 bit): (sorgente bus:dev.fn, motivo, indirizzo, scrittura).
pub fn fault(lo: u64, hi: u64) -> Option<(u16, u8, u64, bool)> {
    (hi >> 63 != 0).then_some((hi as u16, (hi >> 32) as u8, lo & !0xFFF, (hi >> 62) & 1 == 0))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// Pagine finte: indirizzo fisico = (indice + 1) * 4096.
    struct Arena(Vec<[u64; 512]>);
    impl Pages for Arena {
        fn alloc(&mut self) -> Option<u64> {
            self.0.push([0; 512]);
            Some(self.0.len() as u64 * 4096)
        }
        fn table(&mut self, pa: u64) -> &mut [u64; 512] {
            &mut self.0[(pa / 4096 - 1) as usize]
        }
    }

    #[test]
    fn identita_con_buco() {
        for levels in [3u8, 4] {
            let mut a = Arena(Vec::new());
            let top = a.alloc().unwrap();
            let hole = 0x0040_3000;
            map(&mut a, top, levels, 0, hole, R | W, true).unwrap();
            map(&mut a, top, levels, hole + 4096, 64 << 20, R | W, true).unwrap();
            assert_eq!(walk(&mut a, top, levels, 0x1234_5678 & 0x3FF_FFFF, R | W), Some(0x1234_5678 & 0x3FF_FFFF));
            assert_eq!(walk(&mut a, top, levels, hole + 8, R), None); // il buco
            assert_eq!(walk(&mut a, top, levels, hole + 4096, R | W), Some(hole + 4096));
            assert_eq!(walk(&mut a, top, levels, 64 << 20, R), None); // oltre la fine
            // Pagine grandi dove si può: poche tabelle.
            assert!(a.0.len() < 8, "{} tabelle", a.0.len());
        }
    }

    #[test]
    fn passaggio_livelli_e_coda() {
        assert_eq!(passthrough_entry(4, 1), [9, 2 | 1 << 8]);
        // SAGAW: 39 e 48 bit insieme a solo 39 bit = 39; niente in comune = nessuna tabella.
        assert_eq!(levels([6 << 8, 6 << 8].into_iter()), Some(4));
        assert_eq!(levels([6 << 8, 2 << 8].into_iter()), Some(3));
        assert_eq!(levels([4 << 8, 2 << 8].into_iter()), None);
        assert_eq!(QI_CONTEXT, [0x11, 0]);
        assert_eq!((qi_iotlb(0)[0], qi_iotlb(3 << 54)[0]), (0x12, 0xD2));
        assert_eq!(qi_wait(0x5000, 7), [7 << 32 | 0x25, 0x5000]);
    }

    #[test]
    fn interrupt_rimappati() {
        assert_eq!(irq_table(0x7000), 0x7007); // 2^(7+1) voci
        // Presente, vettore 51 all'APIC 3, verificato sul mittente 00:03.0.
        assert_eq!(irq_entry(0x18, 3, 51), [1 | 51 << 16 | 3 << 40, 0x18 | 1 << 18]);
        assert_eq!(irq_message(5), (0xFEE0_00B8, 0));
        assert_eq!(irq_message(0x8001).0, 0xFEE0_003C);
        assert_eq!(QI_INTERRUPTS, [4, 0]);
    }

    #[test]
    fn sola_lettura_e_voci() {
        let mut a = Arena(Vec::new());
        let top = a.alloc().unwrap();
        map(&mut a, top, 3, 0x1000, 0x2000, R, false).unwrap();
        assert_eq!(walk(&mut a, top, 3, 0x1010, R), Some(0x1010));
        assert_eq!(walk(&mut a, top, 3, 0x1010, R | W), None);
        assert_eq!(map(&mut a, top, 3, 0x3800, 0x5000, R, false), None, "bordi non allineati");
        assert_eq!(context_entry(0x5000, 4, 7), [0x5001, 2 | 7 << 8]);
        assert_eq!(root_entry(0x9000), [0x9001, 0]);
        assert_eq!(fault(0x4_0123, 1 << 63 | 6 << 32 | 0x0010), Some((0x10, 6, 0x4_0000, true)));
        assert_eq!(fault(0, 0), None);
    }
}
