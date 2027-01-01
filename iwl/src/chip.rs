//! Schede servite: AX200 e AX210 (a sé), AX201 e AX211 (radio accanto a un MAC nel chipset Intel).

/// Come trattare la scheda trovata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub name: &'static str,
    /// File in `intel/iwlwifi/` di linux-firmware.
    pub fw: &'static str,
    /// Generazione 3 (AX210, AX211): altro avvio, altri anelli.
    pub gen3: bool,
    /// Dati della radio a parte, per la radio GF.
    pub pnvm: Option<&'static str>,
    /// MAC trattato come dentro il chipset.
    pub integrated: bool,
    /// Tempo del quarzo (µs) e attesa LTR (codice del comando SOC), per il chipset.
    pub xtal: u32,
    pub ltr: u32,
    pub low_latency: bool,
}

/// ID PCI (Intel) e dati del chipset: (dispositivo, quarzo, LTR, bassa latenza).
const IDS: [(u16, u32, u32, bool); 15] = [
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
    // MAC della generazione 3 nel chipset, da Alder Lake in poi.
    (0x7af0, 500, 1, false),
    (0x7f70, 500, 1, false),
    (0x7a70, 12000, 2, true),
    (0x51f0, 12000, 2, true),
    (0x51f1, 12000, 2, true),
    (0x54f0, 12000, 2, true),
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
pub fn dma_len(_device: u16) -> usize {
    4 << 20
}

impl Chip {
    /// Dal dispositivo PCI, dalla revisione del MAC e dall'identità della radio.
    pub fn detect(device: u16, hw_rev: u32, rf_id: u32) -> Result<Chip, Unsupported> {
        let (mac, step, rf) = ((hw_rev >> 4 & 0xffff) as u16, hw_rev & 0xf, (rf_id >> 12 & 0xfff) as u16);
        let Some(&(_, xtal, ltr, low_latency)) = IDS.iter().find(|i| i.0 == device) else { return Err(Unsupported::Mac(mac)) };
        // MAC Ty (la AX210) e So. Due radio insieme (bit 28, la AX411) vorrebbero un altro firmware.
        if matches!(mac, 0x42 | 0x37 | 0x43) {
            let (name, fw, pnvm) = match (mac, rf, rf_id >> 28 & 1) {
                (0x42, 0x10d, 0) => ("AX210", "iwlwifi-ty-a0-gf-a0-77.ucode", Some("iwlwifi-ty-a0-gf-a0.pnvm")),
                (0x37 | 0x43, 0x10d, 0) => (if device == 0x2725 { "AX210" } else { "AX211" }, "iwlwifi-so-a0-gf-a0-72.ucode", Some("iwlwifi-so-a0-gf-a0.pnvm")),
                (0x37 | 0x43, 0x10a | 0x10c, 0) => ("AX201", "iwlwifi-so-a0-hr-b0-72.ucode", None),
                _ => return Err(Unsupported::Radio(rf)),
            };
            return Ok(Chip { name, fw, gen3: true, pnvm, integrated: true, xtal, ltr, low_latency });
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
        Ok(Chip { name, fw, gen3: false, pnvm: None, integrated: !discrete, xtal, ltr, low_latency })
    }
}
