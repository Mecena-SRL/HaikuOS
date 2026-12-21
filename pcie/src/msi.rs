//! MSI e MSI-X: un interrupt è una scrittura in memoria verso l'APIC locale (x86: 0xFEE0_0000).
//! Qui solo formati e calcoli; il kernel scrive la tabella MSI-X nella BAR e i registri MSI.

/// Indirizzo e dato di un messaggio per x86 (Intel SDM vol. 3, §11.11): consegna fissa, fronte.
pub fn x86_message(apic_id: u8, vector: u8) -> (u64, u32) {
    (0xFEE0_0000 | (apic_id as u64) << 12, vector as u32)
}

/// Controllo MSI (capability + 2).
pub const MSI_ENABLE: u16 = 1;
pub const MSI_64: u16 = 1 << 7;
pub const MSI_MASKABLE: u16 = 1 << 8;

/// Scostamenti di dato e maschera nella capability MSI, secondo il controllo.
pub fn msi_layout(ctl: u16) -> (u16, Option<u16>) {
    let data = if ctl & MSI_64 != 0 { 0x0C } else { 0x08 };
    (data, (ctl & MSI_MASKABLE != 0).then_some(data + 4))
}

/// Vettori MSI richiesti dalla funzione (1, 2, 4, ... 32).
pub fn msi_vectors(ctl: u16) -> u8 {
    1 << ((ctl >> 1) & 7).min(5)
}

/// Controllo MSI-X (capability + 2).
pub const MSIX_ENABLE: u16 = 1 << 15;
pub const MSIX_MASK_ALL: u16 = 1 << 14;
/// Bit 0 del controllo di ogni voce della tabella: vettore mascherato.
pub const ENTRY_MASKED: u32 = 1;

/// Capability MSI-X letta: dimensione della tabella e dove sta (BAR e scostamento).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msix {
    pub vectors: u16,
    pub table_bar: u8,
    pub table_off: u32,
    pub pba_bar: u8,
    pub pba_off: u32,
}

impl Msix {
    /// `ctl` = capability + 2, `table` = + 4, `pba` = + 8.
    pub fn decode(ctl: u16, table: u32, pba: u32) -> Option<Self> {
        let m = Msix {
            vectors: (ctl & 0x7FF) + 1,
            table_bar: (table & 7) as u8,
            table_off: table & !7,
            pba_bar: (pba & 7) as u8,
            pba_off: pba & !7,
        };
        // BIR 6 e 7 sono riservati.
        (m.table_bar < 6 && m.pba_bar < 6).then_some(m)
    }
    /// Byte della tabella (16 per voce).
    pub fn table_len(&self) -> u32 {
        self.vectors as u32 * 16
    }
    /// Scostamento della voce `i` nella BAR.
    pub fn entry_off(&self, i: u16) -> Option<u32> {
        (i < self.vectors).then(|| self.table_off + i as u32 * 16)
    }
}

/// Voce della tabella MSI-X: indirizzo basso, alto, dato, controllo.
pub fn entry(addr: u64, data: u32, masked: bool) -> [u32; 4] {
    [addr as u32, (addr >> 32) as u32, data, masked as u32]
}

/// Vettori dell'APIC liberi per i dispositivi: il monolite li dà e li riprende (revoca).
pub struct Vectors {
    used: [u64; 4],
    first: u8,
    last: u8,
}

impl Vectors {
    /// Intervallo `[first, last]` riservato ai dispositivi (gli altri li usa il kernel).
    pub const fn new(first: u8, last: u8) -> Self {
        Vectors { used: [0; 4], first, last }
    }
    pub fn take(&mut self) -> Option<u8> {
        let v = (self.first..=self.last).find(|&v| self.used[v as usize / 64] & 1 << (v % 64) == 0)?;
        self.used[v as usize / 64] |= 1 << (v % 64);
        Some(v)
    }
    pub fn give_back(&mut self, v: u8) {
        self.used[v as usize / 64] &= !(1 << (v % 64));
    }
    pub fn in_use(&self) -> u32 {
        self.used.iter().map(|w| w.count_ones()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messaggio_x86() {
        assert_eq!(x86_message(0, 0x60), (0xFEE0_0000, 0x60));
        assert_eq!(x86_message(3, 0x61), (0xFEE0_3000, 0x61));
        assert_eq!(entry(0xFEE0_3000, 0x61, true), [0xFEE0_3000, 0, 0x61, 1]);
    }

    #[test]
    fn layout_msi() {
        assert_eq!(msi_layout(0), (0x08, None));
        assert_eq!(msi_layout(MSI_64 | MSI_MASKABLE), (0x0C, Some(0x10)));
        assert_eq!(msi_vectors(3 << 1), 8);
        assert_eq!(msi_vectors(7 << 1), 32);
    }

    #[test]
    fn tabella_msix() {
        // 1 vettore, tabella in BAR 0 a 0, PBA in BAR 0 a 0x800 (come pcie-root-port di QEMU).
        let m = Msix::decode(0, 0, 0x800).unwrap();
        assert_eq!((m.vectors, m.table_bar, m.table_off, m.pba_off), (1, 0, 0, 0x800));
        assert_eq!(m.entry_off(0), Some(0));
        assert_eq!(m.entry_off(1), None);
        let m = Msix::decode(0x7FF, 0x2000 | 4, 0x3000 | 4).unwrap();
        assert_eq!((m.vectors, m.table_bar, m.table_len()), (2048, 4, 32768));
        assert_eq!(Msix::decode(0, 6, 0), None);
    }

    #[test]
    fn vettori_dati_e_ripresi() {
        let mut v = Vectors::new(0x60, 0x62);
        assert_eq!((v.take(), v.take(), v.take(), v.take()), (Some(0x60), Some(0x61), Some(0x62), None));
        v.give_back(0x61);
        assert_eq!((v.in_use(), v.take()), (2, Some(0x61)));
    }
}
