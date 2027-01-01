//! Schede servite: AX200, AX210 e BE200 (a sé), AX201, AX211 e BE201 (radio accanto a un MAC nel chipset Intel).

/// Come trattare la scheda trovata.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub name: &'static str,
    /// File in `intel/iwlwifi/` di linux-firmware.
    pub fw: &'static str,
    /// Generazione 3 (AX210, AX211): altro avvio, altri anelli.
    pub gen3: bool,
    /// Dopo la 3 (BE200, BE201, con `gen3`): altri bit di accensione e altri comandi.
    pub bz: bool,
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
const IDS: [(u16, u32, u32, bool); 19] = [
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
    // BE200, poi il MAC delle BE201 (Lunar Lake e dopo).
    (0x272b, 12000, 0, true),
    (0xa840, 12000, 2, true),
    (0x7740, 12000, 2, true),
    (0x4d40, 12000, 2, true),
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

/// MAC della famiglia di BE200 e BE201, che si accende con bit suoi.
pub fn is_bz(hw_rev: u32) -> bool {
    matches!(hw_rev >> 4 & 0xffff, 0x46 | 0x47 | 0x4b)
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
            return Ok(Chip { name, fw, gen3: true, bz: false, pnvm, integrated: true, xtal, ltr, low_latency });
        }
        // MAC Gl, e Bz nelle due varianti.
        if is_bz(hw_rev) {
            let (name, fw, pnvm) = match (mac, rf, rf_id >> 28 & 1) {
                (0x47, 0x112, 0) => ("BE200", "iwlwifi-gl-c0-fm-c0-92.ucode", "iwlwifi-gl-c0-fm-c0.pnvm"),
                (_, 0x112, 0) => ("BE201", "iwlwifi-bz-b0-fm-c0-93.ucode", "iwlwifi-bz-b0-fm-c0.pnvm"),
                _ => return Err(Unsupported::Radio(rf)),
            };
            return Ok(Chip { name, fw, gen3: true, bz: true, pnvm: Some(pnvm), integrated: mac != 0x47, xtal, ltr, low_latency });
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
        Ok(Chip { name, fw, gen3: false, bz: false, pnvm: None, integrated: !discrete, xtal, ltr, low_latency })
    }
}
