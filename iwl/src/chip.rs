//! Schede servite: AX200 e AX210 (a sé) e AX201 (radio HR accanto a un MAC nel chipset Intel).

/// Come trattare la scheda trovata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub name: &'static str,
    /// File in `intel/iwlwifi/` di linux-firmware.
    pub fw: &'static str,
    /// Dati della radio a parte, solo per la generazione 3 (AX210): altro avvio, altri anelli.
    pub pnvm: Option<&'static str>,
    /// MAC trattato come dentro il chipset.
    pub integrated: bool,
    /// Tempo del quarzo (µs) e attesa LTR (codice del comando SOC), per il chipset.
    pub xtal: u32,
    pub ltr: u32,
    pub low_latency: bool,
}

/// ID PCI (Intel) e dati del chipset: (dispositivo, quarzo, LTR, bassa latenza).
const IDS: [(u16, u32, u32, bool); 9] = [
    (0x2723, 0, 0, false),
    // Per la AX210 Linux usa i valori di un MAC nel chipset, anche se è una scheda a sé.
    (0x2725, 500, 1, false),
    (0x02f0, 500, 1, false),
    (0x06f0, 500, 1, false),
    (0x34f0, 1820, 3, false),
    (0x3df0, 1820, 3, false),
    (0x4df0, 1820, 3, false),
    (0x43f0, 12000, 2, true),
    (0xa0f0, 12000, 2, true),
];

/// Perché una scheda riconosciuta non si può usare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// Radio Jefferson Peak (9560) o altra: serve un altro protocollo.
    Radio(u16),
    /// MAC di un'altra famiglia.
    Mac(u16),
}

pub fn known(vendor: u16, device: u16) -> bool {
    vendor == 0x8086 && IDS.iter().any(|i| i.0 == device)
}

/// Zona DMA per il dispositivo: contigua, 2 MB o 4 MB (generazione 3).
pub fn dma_len(device: u16) -> usize {
    if device == 0x2725 { 4 << 20 } else { 2 << 20 }
}

impl Chip {
    pub fn gen3(&self) -> bool {
        self.pnvm.is_some()
    }

    /// Dal dispositivo PCI, dalla revisione del MAC e dall'identità della radio.
    pub fn detect(device: u16, hw_rev: u32, rf_id: u32) -> Result<Chip, Unsupported> {
        let (mac, step, rf) = ((hw_rev >> 4 & 0xffff) as u16, hw_rev & 0xf, (rf_id >> 12 & 0xfff) as u16);
        let Some(&(_, xtal, ltr, low_latency)) = IDS.iter().find(|i| i.0 == device) else { return Err(Unsupported::Mac(mac)) };
        if device == 0x2725 {
            // MAC Ty con radio GF; con un altro MAC (So) serve un altro firmware.
            return match (mac, rf) {
                (0x42, 0x10d) => Ok(Chip { name: "AX210", fw: "iwlwifi-ty-a0-gf-a0-77.ucode", pnvm: Some("iwlwifi-ty-a0-gf-a0.pnvm"), integrated: true, xtal, ltr, low_latency }),
                (0x42, _) => Err(Unsupported::Radio(rf)),
                _ => Err(Unsupported::Mac(mac)),
            };
        }
        let discrete = device == 0x2723;
        // HR1 e HR2; la AX200 ha la radio nel chip.
        if !discrete && !matches!(rf, 0x10a | 0x10c) {
            return Err(Unsupported::Radio(rf));
        }
        let fw = match (mac, discrete, step) {
            (_, true, _) => "iwlwifi-cc-a0-77.ucode",
            (0x35, false, _) => "iwlwifi-QuZ-a0-hr-b0-77.ucode",
            (0x33, false, 2) => "iwlwifi-Qu-c0-hr-b0-77.ucode",
            (0x33, false, _) => "iwlwifi-Qu-b0-hr-b0-77.ucode",
            _ => return Err(Unsupported::Mac(mac)),
        };
        let name = if discrete { "AX200" } else { "AX201" };
        Ok(Chip { name, fw, pnvm: None, integrated: !discrete, xtal, ltr, low_latency })
    }
}
