//! ATA: IDENTIFY DEVICE decodificato, FIS dei comandi e registri AHCI. Vale per IDE (PIO) e
//! per SATA su AHCI: il disco parla ATA in entrambi i casi, cambia solo il trasporto.

use crate::Text;

pub const IDENTIFY: u8 = 0xEC;
pub const READ_DMA_EXT: u8 = 0x25;
pub const WRITE_DMA_EXT: u8 = 0x35;
pub const READ_FPDMA: u8 = 0x60;
pub const WRITE_FPDMA: u8 = 0x61;
pub const FLUSH_EXT: u8 = 0xEA;
pub const DSM: u8 = 0x06;
/// Testine a riposo e motore fermo: prima di togliere corrente.
pub const STANDBY_NOW: u8 = 0xE0;
pub const SMART: u8 = 0xB0;
/// Sottocomandi SMART (registro "features"). Solo lettura.
pub const SMART_READ_DATA: u8 = 0xD0;
pub const SMART_RETURN_STATUS: u8 = 0xDA;

/// Bit del registro di stato ATA (IDE: porta 0x1F7; AHCI: PxTFD bit 0..7).
pub const ST_ERR: u8 = 0x01;
pub const ST_DRQ: u8 = 0x08;
pub const ST_DF: u8 = 0x20;
pub const ST_BSY: u8 = 0x80;

/// Esito della lettura del registro di stato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// 0xFF: bus flottante, nessun disco.
    Absent,
    Busy,
    /// ERR o DF acceso.
    Failed,
    /// Pronto; `drq` = dati pronti per un trasferimento PIO.
    Ready { drq: bool },
}

pub fn state(st: u8) -> State {
    if st == 0xFF {
        State::Absent
    } else if st & ST_BSY != 0 {
        State::Busy
    } else if st & (ST_ERR | ST_DF) != 0 {
        State::Failed
    } else {
        State::Ready { drq: st & ST_DRQ != 0 }
    }
}

/// IDENTIFY DEVICE decodificato (256 parole little endian).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identify {
    pub model: Text<40>,
    pub serial: Text<20>,
    /// Versione del firmware.
    pub firmware: Text<8>,
    pub lba: bool,
    pub lba48: bool,
    pub sectors: u64,
    pub sector_size: u32,
    /// NCQ: profondità dichiarata (0 = niente NCQ).
    pub ncq_depth: u8,
    /// Parola 217: 1 = senza rotazione (SSD), 0401h..FFFEh = giri al minuto, 0 = non dichiarato.
    pub rotational: Option<bool>,
    /// Parola 169 bit 0: DATA SET MANAGEMENT con TRIM.
    pub trim: bool,
    /// Parola 69 bit 5: dopo il TRIM si rileggono zeri (con bit 14, lettura deterministica).
    pub trim_zeroes: bool,
    /// Parola 105: blocchi da 512 byte di intervalli per comando TRIM (almeno 1).
    pub trim_blocks: u16,
    /// Parola 82 bit 0: SMART presente; parola 85 bit 0: SMART acceso.
    pub smart: bool,
    pub smart_enabled: bool,
}

fn word(id: &[u8; 512], w: usize) -> u16 {
    u16::from_le_bytes([id[2 * w], id[2 * w + 1]])
}

/// Stringa ATA: ogni parola contiene due caratteri, il primo nel byte alto.
fn ata_text<const N: usize>(id: &[u8; 512], from: usize, words: usize) -> Text<N> {
    let mut b = [0u8; 64];
    for i in 0..words {
        let w = word(id, from + i);
        b[2 * i] = (w >> 8) as u8;
        b[2 * i + 1] = w as u8;
    }
    Text::from_ascii(&b[..2 * words])
}

/// Parole 82..87: 0 e 0xFFFF vogliono dire "non riportato".
fn valid_set(w: u16) -> bool {
    w != 0 && w != 0xFFFF
}

pub fn identify(id: &[u8; 512]) -> Identify {
    let caps = word(id, 49);
    let lba48 = word(id, 83) & (1 << 10) != 0;
    let s28 = word(id, 60) as u64 | (word(id, 61) as u64) << 16;
    let s48 = (0..4).fold(0u64, |a, i| a | (word(id, 100 + i) as u64) << (16 * i));
    let sectors = if lba48 && s48 != 0 { s48 } else { s28 };
    // Parola 106: valida se bit 14 = 1 e bit 15 = 0; bit 12 = settore logico oltre 256 parole.
    let w106 = word(id, 106);
    let mut sector_size = 512;
    if w106 & 0xC000 == 0x4000 && w106 & (1 << 12) != 0 {
        let words = word(id, 117) as u32 | (word(id, 118) as u32) << 16;
        if words >= 256 {
            sector_size = words * 2;
        }
    }
    // Parola 76 (SATA): 0 o 0xFFFF = non riportata. Bit 8 = NCQ; parola 75 bit 0..4 = profondità - 1.
    let w76 = word(id, 76);
    let ncq = w76 != 0 && w76 != 0xFFFF && w76 & (1 << 8) != 0;
    Identify {
        model: ata_text(id, 27, 20),
        serial: ata_text(id, 10, 10),
        firmware: ata_text(id, 23, 4),
        lba: caps & (1 << 9) != 0,
        lba48,
        sectors,
        sector_size,
        ncq_depth: if ncq { (word(id, 75) & 0x1F) as u8 + 1 } else { 0 },
        rotational: match word(id, 217) {
            1 => Some(false),
            0x0401..=0xFFFE => Some(true),
            _ => None,
        },
        trim: word(id, 169) & 1 != 0,
        trim_zeroes: word(id, 69) & (1 << 14 | 1 << 5) == 1 << 14 | 1 << 5,
        trim_blocks: match word(id, 105) {
            0 | 0xFFFF => 1,
            n => n,
        },
        smart: valid_set(word(id, 82)) && word(id, 82) & 1 != 0,
        smart_enabled: valid_set(word(id, 85)) && word(id, 85) & 1 != 0,
    }
}

/// FIS Register Host to Device (20 byte, tipo 0x27) per un comando ATA con LBA a 48 bit.
pub fn fis_h2d(cmd: u8, lba: u64, count: u16, features: u16, device: u8) -> [u8; 20] {
    let mut f = [0u8; 20];
    f[0] = 0x27;
    f[1] = 0x80; // C = 1: registro di comando
    f[2] = cmd;
    f[3] = features as u8;
    f[4] = lba as u8;
    f[5] = (lba >> 8) as u8;
    f[6] = (lba >> 16) as u8;
    f[7] = device;
    f[8] = (lba >> 24) as u8;
    f[9] = (lba >> 32) as u8;
    f[10] = (lba >> 40) as u8;
    f[11] = (features >> 8) as u8;
    f[12] = count as u8;
    f[13] = (count >> 8) as u8;
    f
}

/// Settori in una richiesta ATA a 48 bit: 0 nel campo vuol dire 65536, qui non si usa.
pub const MAX_SECTORS_48: u32 = 65535;

/// Lettura o scrittura DMA a 48 bit (senza coda).
pub fn fis_dma(write: bool, lba: u64, count: u16) -> [u8; 20] {
    fis_h2d(if write { WRITE_DMA_EXT } else { READ_DMA_EXT }, lba, count, 0, 0x40)
}

/// Lettura o scrittura NCQ (FPDMA QUEUED): il numero di settori va in "features", il tag nei
/// bit 7..3 di "count".
pub fn fis_ncq(write: bool, tag: u8, lba: u64, count: u16) -> [u8; 20] {
    fis_h2d(if write { WRITE_FPDMA } else { READ_FPDMA }, lba, ((tag & 0x1F) as u16) << 3, count, 0x40)
}

/// Settori al massimo in una voce di intervallo TRIM (campo a 16 bit).
pub const TRIM_RANGE_MAX: u64 = 0xFFFF;
/// Voci di intervallo in un blocco da 512 byte.
pub const TRIM_PER_BLOCK: usize = 64;

/// Voci di intervallo TRIM (LBA nei bit 0..47, settori nei bit 48..63) per `sectors` settori da
/// `lba`. Riempie `out` finché basta; torna (voci scritte, settori coperti). Il resto si manda
/// con un altro comando. Le voci non usate vanno lasciate a zero (lunghezza 0 = ignorata).
pub fn trim_ranges(lba: u64, sectors: u64, out: &mut [u64]) -> (usize, u64) {
    let (mut at, mut left, mut n) = (lba, sectors, 0);
    while left > 0 && n < out.len() {
        let c = left.min(TRIM_RANGE_MAX);
        out[n] = (at & 0xFFFF_FFFF_FFFF) | c << 48;
        at += c;
        left -= c;
        n += 1;
    }
    (n, sectors - left)
}

/// Comando SMART: `sub` in "features", firma 4Fh/C2h in LBA mid/high. READ DATA porta 512 byte
/// (PIO in), RETURN STATUS nessun dato (esito nei registri: `health::ata_status`).
pub fn fis_smart(sub: u8) -> [u8; 20] {
    fis_h2d(SMART, 0xC2_4F00, 0, sub as u16, 0)
}

/// DATA SET MANAGEMENT con TRIM: `blocks` blocchi da 512 byte di intervalli nel buffer (DMA).
pub fn fis_trim(blocks: u16) -> [u8; 20] {
    fis_h2d(DSM, 0, blocks, 1, 0x40)
}

/// Registro CAP dell'HBA AHCI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AhciCap {
    pub ports: u8,
    pub slots: u8,
    pub ncq: bool,
    pub addr64: bool,
}

pub fn ahci_cap(cap: u32) -> AhciCap {
    AhciCap { ports: (cap & 0x1F) as u8 + 1, slots: ((cap >> 8) & 0x1F) as u8 + 1, ncq: cap & (1 << 30) != 0, addr64: cap & (1 << 31) != 0 }
}

/// Intestazione di comando AHCI (8 dword; si scrivono le prime 4). FIS da 5 dword.
pub fn cmd_header(write: bool, prdtl: u16, ctba: u64) -> [u32; 4] {
    let dw0 = 5 | (write as u32) << 6 | (prdtl as u32) << 16;
    [dw0, 0, ctba as u32, (ctba >> 32) as u32]
}

/// PxSSTS: dispositivo presente e collegamento stabilito.
pub fn link_up(ssts: u32) -> bool {
    ssts & 0xF == 3
}

/// Firma (PxSIG) di un disco ATA (non ATAPI, non moltiplicatore).
pub const SIG_ATA: u32 = 0x0000_0101;
pub const SIG_ATAPI: u32 = 0xEB14_0101;

/// PxIS: bit di errore (TFES, HBFS, HBDS, IFS).
pub const IS_ERRORS: u32 = (1 << 30) | (1 << 29) | (1 << 28) | (1 << 27);

/// Codice d'errore unico da PxTFD: registro errore nel byte alto, stato nel basso.
pub fn tfd_code(tfd: u32) -> u16 {
    (tfd & 0xFFFF) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(id: &mut [u8; 512], w: usize, v: u16) {
        id[2 * w..2 * w + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put_text(id: &mut [u8; 512], w: usize, s: &[u8]) {
        for (i, c) in s.chunks(2).enumerate() {
            put(id, w + i, (c[0] as u16) << 8 | *c.get(1).unwrap_or(&b' ') as u16);
        }
    }

    fn sample() -> [u8; 512] {
        let mut id = [0u8; 512];
        put_text(&mut id, 27, b"QEMU HARDDISK");
        put_text(&mut id, 10, b"QM00001");
        put_text(&mut id, 23, b"2.5+");
        put(&mut id, 49, 1 << 9 | 1 << 8);
        put(&mut id, 60, 0x8000);
        put(&mut id, 61, 0x0000);
        put(&mut id, 83, 1 << 10);
        put(&mut id, 100, 0x0000);
        put(&mut id, 101, 0x0002); // 2^17 settori = 64 MB
        put(&mut id, 75, 31);
        put(&mut id, 76, 1 << 8 | 1 << 2);
        id
    }

    #[test]
    fn identify_sata() {
        let i = identify(&sample());
        assert_eq!(i.firmware.as_str(), "2.5+");
        assert_eq!(i.model.as_str(), "QEMU HARDDISK");
        assert_eq!(i.serial.as_str(), "QM00001");
        assert!(i.lba && i.lba48);
        assert_eq!((i.sectors, i.sector_size, i.ncq_depth), (1 << 17, 512, 32));
        assert_eq!((i.rotational, i.trim), (None, false));
    }

    #[test]
    fn identify_ssd_e_disco_a_piatti() {
        let mut id = sample();
        put(&mut id, 217, 1);
        put(&mut id, 169, 1);
        let i = identify(&id);
        assert_eq!((i.rotational, i.trim), (Some(false), true));
        put(&mut id, 217, 7200);
        assert_eq!(identify(&id).rotational, Some(true));
        assert_eq!((identify(&id).trim_zeroes, identify(&id).trim_blocks), (false, 1));
        put(&mut id, 69, 1 << 14 | 1 << 5);
        put(&mut id, 105, 8);
        assert_eq!((identify(&id).trim_zeroes, identify(&id).trim_blocks), (true, 8));
        put(&mut id, 69, 1 << 5);
        assert!(!identify(&id).trim_zeroes);
        assert_eq!((identify(&id).smart, identify(&id).smart_enabled), (false, false));
        put(&mut id, 82, 1 | 1 << 14);
        put(&mut id, 85, 1 | 1 << 14);
        assert_eq!((identify(&id).smart, identify(&id).smart_enabled), (true, true));
        put(&mut id, 85, 0xFFFF);
        assert!(!identify(&id).smart_enabled);
        let f = fis_smart(SMART_RETURN_STATUS);
        assert_eq!((f[2], f[3], f[4], f[5], f[6]), (SMART, 0xDA, 0x00, 0x4F, 0xC2));
    }

    #[test]
    fn intervalli_trim() {
        let mut r = [0u64; 4];
        assert_eq!(trim_ranges(0x1234, 8, &mut r), (1, 8));
        assert_eq!(r[0], 0x1234 | 8 << 48);
        // 3 voci piene e un resto; con 2 voci il resto resta per il comando dopo.
        let mut r = [0u64; 4];
        assert_eq!(trim_ranges(100, 3 * 0xFFFF + 5, &mut r), (4, 3 * 0xFFFF + 5));
        assert_eq!((r[1] & 0xFFFF_FFFF_FFFF, r[3] >> 48), (100 + 0xFFFF, 5));
        let mut r2 = [0u64; 2];
        assert_eq!(trim_ranges(0, 3 * 0xFFFF, &mut r2), (2, 2 * 0xFFFF));
        assert_eq!(trim_ranges(0, 0, &mut r2), (0, 0));
        let f = fis_trim(1);
        assert_eq!((f[2], f[3], f[7], f[12]), (DSM, 1, 0x40, 1));
    }

    #[test]
    fn identify_ide_senza_ncq_e_senza_lba48() {
        let mut id = sample();
        put(&mut id, 83, 0);
        put(&mut id, 76, 0xFFFF);
        let i = identify(&id);
        assert_eq!((i.sectors, i.ncq_depth, i.lba48), (0x8000, 0, false));
    }

    #[test]
    fn identify_settore_4k() {
        let mut id = sample();
        put(&mut id, 106, 0x4000 | 1 << 12);
        put(&mut id, 117, 2048);
        assert_eq!(identify(&id).sector_size, 4096);
    }

    #[test]
    fn stato_ata() {
        assert_eq!(state(0xFF), State::Absent);
        assert_eq!(state(0x80), State::Busy);
        assert_eq!(state(0x51), State::Failed);
        assert_eq!(state(0x58), State::Ready { drq: true });
        assert_eq!(state(0x50), State::Ready { drq: false });
    }

    #[test]
    fn fis_ncq_e_dma() {
        let f = fis_ncq(false, 5, 0x0102_0304_0506, 256);
        assert_eq!(&f[..14], &[0x27, 0x80, 0x60, 0x00, 0x06, 0x05, 0x04, 0x40, 0x03, 0x02, 0x01, 0x01, 5 << 3, 0]);
        let d = fis_dma(true, 7, 8);
        assert_eq!((d[2], d[4], d[7], d[12]), (0x35, 7, 0x40, 8));
    }

    #[test]
    fn registri_ahci() {
        let c = ahci_cap(0xC000_1F05 | 1 << 30);
        assert_eq!(c, AhciCap { ports: 6, slots: 32, ncq: true, addr64: true });
        assert_eq!(cmd_header(true, 2, 0x1_2345_6780), [5 | 1 << 6 | 2 << 16, 0, 0x2345_6780, 1]);
        assert!(link_up(0x113) && !link_up(0x101));
        assert_eq!(tfd_code(0x0451), 0x0451);
    }
}
