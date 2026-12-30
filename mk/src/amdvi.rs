//! IOMMU AMD-Vi: tabella dei dispositivi, tabelle di pagine e comandi. Come `vtd`: qui solo il formato
//! (puro, testato sull'host); registri e memoria fisica stanno nel kernel x86.
//!
//! - Tabella dei dispositivi: una voce da 32 byte per ogni bus:dev.fn. Voce azzerata = il dispositivo
//!   passa com'è, interrupt compresi. Voce valida = vede solo ciò che dicono le sue tabelle.
//! - Gli interrupt sono scritture in `0xFEEx_xxxx`: li controlla la stessa voce (`IV`, `IntCtl`).
//! Specifica: AMD I/O Virtualization Technology (IOMMU), 48882, capitolo 2.
use crate::vtd::Pages;

/// Il dispositivo può leggere, scrivere.
pub const R: u64 = 1 << 61;
pub const W: u64 = 1 << 62;
const PRESENT: u64 = 1;
/// Traduzione valida (insieme a `V`, bit 0).
const TV: u64 = 1 << 1;
/// Accessi coerenti con le cache, qualunque cosa chieda il dispositivo.
const FC: u64 = 1 << 60;
const ADDR: u64 = 0x000F_FFFF_FFFF_F000;
const KB4: u64 = 1 << 12;
const MB2: u64 = 1 << 21;
/// Livelli usati: 4 = 48 bit.
pub const LEVELS: u8 = 4;
/// Voci della tabella dei dispositivi per un segmento, e pagine che occupa.
pub const DEVICES: usize = 1 << 16;
pub const DEVICE_PAGES: usize = DEVICES * 32 / 4096;

/// `IV` acceso e `IntCtl` a zero: ogni interrupt del dispositivo è scartato, anche INIT, NMI ed esterni.
const NO_IRQ: u64 = 1;

/// Voce di un dispositivo esterno senza finestre: niente memoria, niente interrupt.
pub fn deny(did: u16) -> [u64; 4] {
    [PRESENT | TV, did as u64, NO_IRQ, 0]
}

/// Voce di un dispositivo con le sue tabelle: vede solo ciò che `map` ha messo in `top`, e non manda interrupt.
pub fn window(top: u64, did: u16) -> [u64; 4] {
    [PRESENT | TV | (LEVELS as u64) << 9 | top & ADDR | R | W, did as u64, NO_IRQ, 0]
}

/// Come `window`, ma gli interrupt passano: un dispositivo interno di cui si limita solo la memoria.
pub fn window_irq(top: u64, did: u16) -> [u64; 4] {
    let w = window(top, did);
    [w[0], w[1], 0, 0]
}

/// Tabelle a cui punta la voce, se ne ha.
pub fn top(q0: u64) -> Option<u64> {
    (q0 & TV != 0 && q0 >> 9 & 7 != 0).then_some(q0 & ADDR)
}

/// Mappa `[start, end)` in identità con permessi `perm` (`R`, `W`), a pagine da 2 MB dove si può (se `big`).
/// `None` se mancano pagine di tabella o se i bordi non sono allineati a 4 KB.
pub fn map(p: &mut impl Pages, top: u64, start: u64, end: u64, perm: u64, big: bool) -> Option<()> {
    if (start | end) & (KB4 - 1) != 0 || end > 1 << 48 {
        return None;
    }
    let mut a = start;
    while a < end {
        let large = big && a % MB2 == 0 && a + MB2 <= end;
        let leaf = if large { 2 } else { 1 };
        let mut t = top;
        for lvl in (leaf + 1..=LEVELS).rev() {
            let i = index(a, lvl);
            let e = p.table(t)[i];
            t = if e & PRESENT == 0 {
                let n = p.alloc()?;
                p.table(t)[i] = n | PRESENT | (lvl as u64 - 1) << 9 | R | W;
                n
            } else if e >> 9 & 7 == 0 {
                return None; // già pagina grande: non si spezza qui
            } else {
                e & ADDR
            };
        }
        // Livello seguente 0: è una pagina, grande quanto il livello in cui sta.
        p.table(t)[index(a, leaf)] = a | PRESENT | FC | perm;
        a += if large { MB2 } else { KB4 };
    }
    Some(())
}

fn index(a: u64, lvl: u8) -> usize {
    (a >> (12 + 9 * (lvl as u64 - 1))) as usize & 511
}

/// Tabella sotto la voce `e`, se non è una pagina.
pub fn below(e: u64) -> Option<u64> {
    (e & PRESENT != 0 && e >> 9 & 7 != 0).then_some(e & ADDR)
}

/// Traduzione come la farebbe l'IOMMU: `Some(fisico)` se mappato con almeno `perm`.
pub fn walk(p: &mut impl Pages, top: u64, iova: u64, perm: u64) -> Option<u64> {
    let (mut t, mut lvl) = (top, LEVELS);
    loop {
        let e = p.table(t)[index(iova, lvl)];
        if e & PRESENT == 0 || e & perm != perm {
            return None;
        }
        match below(e) {
            Some(n) if lvl > 1 => (t, lvl) = (n, lvl - 1),
            _ => {
                let low = (1u64 << (12 + 9 * (lvl as u64 - 1))) - 1;
                return Some(e & ADDR & !low | iova & low);
            }
        }
    }
}

/// Attesa: finiti i comandi prima, l'unità scrive `mark` in `at` (allineato a 8).
pub fn wait(at: u64, mark: u64) -> [u64; 2] {
    [1 << 60 | at & 0x000F_FFFF_FFFF_FFF8 | 1, mark]
}
/// Dimentica la voce del dispositivo `rid`.
pub fn forget_device(rid: u16) -> [u64; 2] {
    [2 << 60 | rid as u64, 0]
}
/// Dimentica tutte le traduzioni del dominio `did`, tabelle intermedie comprese.
pub fn forget_pages(did: u16) -> [u64; 2] {
    [3 << 60 | (did as u64) << 32, 0x7FFF_FFFF_FFFF_F000 | 3]
}
/// Dimentica la tabella degli interrupt di `rid`.
pub fn forget_irqs(rid: u16) -> [u64; 2] {
    [5 << 60 | rid as u64, 0]
}
/// Dimentica tutto (se l'unità lo sa fare: `EFR` bit 6).
pub const FORGET_ALL: [u64; 2] = [8 << 60, 0];

/// Evento del registro: accesso rifiutato (tipo 2). Sorgente, motivo (0: AMD non lo dà), indirizzo, scrittura.
pub fn fault(e: [u64; 2]) -> Option<(u16, u8, u64, bool)> {
    (e[0] >> 60 == 2).then_some((e[0] as u16, 0, e[1] & !0xFFF, e[0] >> 53 & 1 != 0))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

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
    fn finestra_e_buco() {
        let mut a = Arena(Vec::new());
        let top = a.alloc().unwrap();
        let hole = 0x40_3000;
        map(&mut a, top, 0, hole, R | W, true).unwrap();
        map(&mut a, top, hole + 4096, 64 << 20, R | W, true).unwrap();
        assert_eq!(walk(&mut a, top, 0x23_4567, R | W), Some(0x23_4567));
        assert_eq!(walk(&mut a, top, 0x234_5678, R | W), Some(0x234_5678), "pagina da 2 MB");
        assert_eq!(walk(&mut a, top, hole + 8, R), None);
        assert_eq!(walk(&mut a, top, hole + 4096, W), Some(hole + 4096));
        assert_eq!(walk(&mut a, top, 64 << 20, R), None);
        assert!(a.0.len() < 8, "{} tabelle", a.0.len());
        assert_eq!(map(&mut a, top, 32 << 20, (32 << 20) + 4096, R, false), None, "dentro una pagina grande");
        assert_eq!(map(&mut a, top, 0x3800, 0x5000, R, false), None, "bordi non allineati");
    }

    #[test]
    fn sola_lettura() {
        let mut a = Arena(Vec::new());
        let top = a.alloc().unwrap();
        map(&mut a, top, 0x1000, 0x2000, R, false).unwrap();
        assert_eq!(walk(&mut a, top, 0x1010, R), Some(0x1010));
        assert_eq!(walk(&mut a, top, 0x1010, W), None);
        // Radice → livelli 3, 2, 1: ogni voce dice il livello di quella dopo, la pagina dice 0.
        assert_eq!(a.0[0][0] >> 9 & 7, 3);
        assert_eq!(a.0[3][1] >> 9 & 7, 0);
    }

    #[test]
    fn voci_e_comandi() {
        let d = deny(2);
        assert_eq!((d, top(d[0])), ([3, 2, 1, 0], None));
        assert_eq!(d[0] & (R | W), 0, "senza tabelle e senza permessi: niente memoria");
        let w = window(0x5000, 7);
        assert_eq!((w[0], w[1], top(w[0])), (0x6000_0000_0000_5803, 7, Some(0x5000)));
        assert_eq!((w[2] & 1, w[2] >> 60 & 3), (1, 0), "interrupt scartati");
        assert_eq!(window_irq(0x5000, 7)[2], 0);
        assert_eq!(wait(0x1238, 9), [1 << 60 | 0x1239, 9]);
        assert_eq!(forget_device(0x0100), [0x2000_0000_0000_0100, 0]);
        assert_eq!(forget_pages(3), [0x3000_0003_0000_0000, 0x7FFF_FFFF_FFFF_F003]);
        assert_eq!(forget_irqs(8)[0] >> 60, 5);
        assert_eq!(fault([2 << 60 | 1 << 53 | 0x100, 0x1234]), Some((0x100, 0, 0x1000, true)));
        assert_eq!(fault([1 << 60, 0]), None);
    }
}
