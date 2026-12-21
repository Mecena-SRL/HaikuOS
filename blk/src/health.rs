//! Salute di un disco (SMART), uguale per NVMe e ATA. Solo decodifica: i comandi che leggono
//! questi dati sono in `nvme::get_log` e `ata::fis_smart`. Nessun comando che cambia il disco.
//!
//! - NVMe: pagina di log 02h "SMART / Health Information" (512 byte).
//! - ATA: SMART RETURN STATUS (esito nei registri LBA mid/high) e SMART READ DATA (512 byte,
//!   30 attributi da 12 byte). Le unità dei valori grezzi ATA dipendono dal produttore.

/// Avvisi (maschera di bit). I bit 0..5 sono quelli del "Critical Warning" NVMe.
pub const W_SPARE: u8 = 1 << 0;
pub const W_TEMPERATURE: u8 = 1 << 1;
pub const W_RELIABILITY: u8 = 1 << 2;
pub const W_READ_ONLY: u8 = 1 << 3;
pub const W_BACKUP: u8 = 1 << 4;
pub const W_PMR: u8 = 1 << 5;
/// ATA: SMART RETURN STATUS dice "soglia superata" (guasto previsto).
pub const W_FAILING: u8 = 1 << 7;

const NAMES: [(u8, &str); 7] = [
    (W_SPARE, "riserva quasi finita"),
    (W_TEMPERATURE, "temperatura fuori soglia"),
    (W_RELIABILITY, "affidabilita' ridotta"),
    (W_READ_ONLY, "solo lettura"),
    (W_BACKUP, "memoria di riserva guasta"),
    (W_PMR, "memoria persistente non affidabile"),
    (W_FAILING, "guasto previsto (SMART)"),
];

/// Nomi leggibili degli avvisi accesi in `w`.
pub fn warning_names(w: u8) -> impl Iterator<Item = &'static str> {
    NAMES.iter().filter(move |(b, _)| w & b != 0).map(|(_, n)| *n)
}

/// Stato di salute. `None` in un campo = il disco non lo dichiara.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Nessun avviso acceso.
    pub ok: bool,
    /// Maschera degli avvisi (`W_*`).
    pub warnings: u8,
    pub temperature_c: Option<i16>,
    pub power_on_hours: Option<u64>,
    /// Usura stimata (NVMe "Percentage Used", può superare 100).
    pub percent_used: Option<u8>,
    /// Errori del supporto non corretti (NVMe "Media and Data Integrity Errors", ATA attributo 187).
    pub media_errors: Option<u64>,
}

fn le(b: &[u8]) -> u64 {
    b.iter().take(8).rev().fold(0, |a, x| a << 8 | *x as u64)
}

/// Pagina di log NVMe 02h. I contatori a 128 bit si saturano a u64.
pub fn nvme_log(b: &[u8; 512]) -> Health {
    let warn = b[0] & 0x3F;
    let kelvin = u16::from_le_bytes([b[1], b[2]]);
    let big = |o: usize| if b[o + 8..o + 16].iter().any(|x| *x != 0) { u64::MAX } else { le(&b[o..o + 8]) };
    Health {
        ok: warn == 0,
        warnings: warn,
        temperature_c: (kelvin != 0).then_some(kelvin as i16 - 273),
        power_on_hours: Some(big(128)),
        percent_used: Some(b[5]),
        media_errors: Some(big(160)),
    }
}

/// Esito di SMART RETURN STATUS dai registri LBA mid e LBA high dopo il comando.
/// `Some(true)` = sano, `Some(false)` = soglia superata, `None` = risposta non valida.
pub fn ata_status(lba_mid: u8, lba_high: u8) -> Option<bool> {
    match (lba_mid, lba_high) {
        (0x4F, 0xC2) => Some(true),
        (0xF4, 0x2C) => Some(false),
        _ => None,
    }
}

/// Valore grezzo (6 byte) dell'attributo `id` in SMART READ DATA, se presente.
pub fn ata_attr(b: &[u8; 512], id: u8) -> Option<u64> {
    (0..30).map(|i| &b[2 + 12 * i..14 + 12 * i]).find(|a| a[0] == id && id != 0).map(|a| le(&a[5..11]))
}

pub const ATTR_POWER_ON_HOURS: u8 = 9;
pub const ATTR_UNCORRECTABLE: u8 = 187;
pub const ATTR_AIRFLOW_TEMP: u8 = 190;
pub const ATTR_TEMPERATURE: u8 = 194;

/// Salute ATA da RETURN STATUS (`healthy`) e, se letti, dai dati SMART.
/// Temperatura: attributo 194, altrimenti 190 (temperatura dell'aria); byte basso, in °C.
/// Ore di accensione: attributo 9, 32 bit bassi (alcuni produttori usano altre unità: da verificare).
pub fn ata(healthy: bool, data: Option<&[u8; 512]>) -> Health {
    let warn = if healthy { 0 } else { W_FAILING };
    let mut h = Health { ok: healthy, warnings: warn, ..Health::default() };
    if let Some(d) = data {
        h.temperature_c = ata_attr(d, ATTR_TEMPERATURE).or_else(|| ata_attr(d, ATTR_AIRFLOW_TEMP)).map(|r| (r & 0xFF) as u8 as i16);
        h.power_on_hours = ata_attr(d, ATTR_POWER_ON_HOURS).map(|r| r & 0xFFFF_FFFF);
        h.media_errors = ata_attr(d, ATTR_UNCORRECTABLE).map(|r| r & 0xFFFF_FFFF);
    }
    h
}

/// Byte di `encode`: per passare la salute attraverso un canale a messaggi.
pub const ENCODED: usize = 32;

impl Health {
    /// Formato fisso: [presenza, ok, avvisi, usura, temp i16, ore u64, errori u64].
    pub fn encode(&self) -> [u8; ENCODED] {
        let mut o = [0u8; ENCODED];
        o[0] = 1
            | (self.temperature_c.is_some() as u8) << 1
            | (self.power_on_hours.is_some() as u8) << 2
            | (self.percent_used.is_some() as u8) << 3
            | (self.media_errors.is_some() as u8) << 4;
        o[1] = self.ok as u8;
        o[2] = self.warnings;
        o[3] = self.percent_used.unwrap_or(0);
        o[4..6].copy_from_slice(&self.temperature_c.unwrap_or(0).to_le_bytes());
        o[8..16].copy_from_slice(&self.power_on_hours.unwrap_or(0).to_le_bytes());
        o[16..24].copy_from_slice(&self.media_errors.unwrap_or(0).to_le_bytes());
        o
    }

    pub fn decode(b: &[u8]) -> Option<Health> {
        if b.len() < ENCODED || b[0] & 1 == 0 {
            return None;
        }
        let f = b[0];
        Some(Health {
            ok: b[1] != 0,
            warnings: b[2],
            percent_used: (f & 8 != 0).then_some(b[3]),
            temperature_c: (f & 2 != 0).then_some(i16::from_le_bytes([b[4], b[5]])),
            power_on_hours: (f & 4 != 0).then(|| le(&b[8..16])),
            media_errors: (f & 16 != 0).then(|| le(&b[16..24])),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_nvme() {
        let mut b = [0u8; 512];
        b[1..3].copy_from_slice(&(273u16 + 41).to_le_bytes());
        b[5] = 3;
        b[128..136].copy_from_slice(&1234u64.to_le_bytes());
        b[160] = 2;
        let h = nvme_log(&b);
        assert_eq!(h, Health { ok: true, warnings: 0, temperature_c: Some(41), power_on_hours: Some(1234), percent_used: Some(3), media_errors: Some(2) });
        // Avvisi accesi, temperatura non dichiarata, contatore oltre 64 bit.
        b[0] = W_TEMPERATURE | W_READ_ONLY | 0x80;
        b[1] = 0;
        b[2] = 0;
        b[140] = 1;
        let h = nvme_log(&b);
        assert_eq!((h.ok, h.warnings, h.temperature_c, h.power_on_hours), (false, W_TEMPERATURE | W_READ_ONLY, None, Some(u64::MAX)));
        let names: [&str; 2] = {
            let mut it = warning_names(h.warnings);
            [it.next().unwrap(), it.next().unwrap()]
        };
        assert_eq!(names, ["temperatura fuori soglia", "solo lettura"]);
    }

    #[test]
    fn stato_ata() {
        assert_eq!(ata_status(0x4F, 0xC2), Some(true));
        assert_eq!(ata_status(0xF4, 0x2C), Some(false));
        assert_eq!(ata_status(0, 0), None);
    }

    fn attr(b: &mut [u8; 512], slot: usize, id: u8, raw: u64) {
        let a = &mut b[2 + 12 * slot..14 + 12 * slot];
        a[0] = id;
        a[5..11].copy_from_slice(&raw.to_le_bytes()[..6]);
    }

    #[test]
    fn attributi_ata() {
        let mut d = [0u8; 512];
        attr(&mut d, 0, 1, 0);
        attr(&mut d, 3, ATTR_POWER_ON_HOURS, 0x0000_1234_0000_0042);
        attr(&mut d, 7, ATTR_AIRFLOW_TEMP, 0x001F_0016);
        let h = ata(true, Some(&d));
        assert_eq!((h.ok, h.temperature_c, h.power_on_hours, h.media_errors, h.percent_used), (true, Some(0x16), Some(0x42), None, None));
        // Il 194 vince sul 190; il 187 dà gli errori.
        attr(&mut d, 9, ATTR_TEMPERATURE, 0x0032_0028);
        attr(&mut d, 10, ATTR_UNCORRECTABLE, 5);
        let h = ata(false, Some(&d));
        assert_eq!((h.ok, h.warnings, h.temperature_c, h.media_errors), (false, W_FAILING, Some(40), Some(5)));
        assert_eq!(ata_attr(&d, 0), None);
        assert_eq!(ata(true, None), Health { ok: true, ..Health::default() });
    }

    #[test]
    fn codifica_andata_e_ritorno() {
        let h = Health { ok: false, warnings: W_SPARE, temperature_c: Some(-5), power_on_hours: Some(u64::MAX), percent_used: Some(130), media_errors: None };
        assert_eq!(Health::decode(&h.encode()), Some(h));
        let e = Health::default();
        assert_eq!(Health::decode(&e.encode()), Some(e));
        assert_eq!(Health::decode(&[0u8; ENCODED]), None);
        assert_eq!(Health::decode(&[1u8; 4]), None);
    }
}
