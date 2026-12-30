//! NVMe: registri del controller, comandi (voci SQ da 64 byte) e completamenti (16 byte),
//! IDENTIFY del controller e del namespace. Solo codifica e decodifica, nessun I/O.

use crate::{Error, Text};

/// Offset dei registri (BAR0).
pub const REG_CAP: usize = 0x00;
pub const REG_VS: usize = 0x08;
pub const REG_CC: usize = 0x14;
pub const REG_CSTS: usize = 0x1C;
pub const REG_AQA: usize = 0x24;
pub const REG_ASQ: usize = 0x28;
pub const REG_ACQ: usize = 0x30;

/// Comandi admin.
pub const ADM_CREATE_SQ: u8 = 0x01;
pub const ADM_CREATE_CQ: u8 = 0x05;
pub const ADM_IDENTIFY: u8 = 0x06;
pub const ADM_GET_LOG: u8 = 0x02;
/// Pagina di log "SMART / Health Information" (512 byte).
pub const LOG_SMART: u8 = 0x02;
/// Namespace "tutti": la salute del controller intero.
pub const NSID_ALL: u32 = 0xFFFF_FFFF;
/// Comandi I/O (NVM).
pub const IO_FLUSH: u8 = 0x00;
pub const IO_WRITE: u8 = 0x01;
pub const IO_READ: u8 = 0x02;
pub const IO_DSM: u8 = 0x09;

/// Registro CAP decodificato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cap {
    /// Voci per coda al massimo (MQES + 1).
    pub mqes: u32,
    /// Attesa massima per il cambio di CC.EN, in millisecondi.
    pub timeout_ms: u32,
    pub dstrd: u8,
    /// Insieme di comandi NVM supportato.
    pub nvm: bool,
    /// Pagina minima e massima: 4 KB << valore.
    pub mps_min: u8,
    pub mps_max: u8,
}

pub fn cap(v: u64) -> Cap {
    Cap {
        mqes: (v & 0xFFFF) as u32 + 1,
        timeout_ms: ((v >> 24) & 0xFF) as u32 * 500,
        dstrd: ((v >> 32) & 0xF) as u8,
        nvm: (v >> 37) & 1 != 0,
        mps_min: ((v >> 48) & 0xF) as u8,
        mps_max: ((v >> 52) & 0xF) as u8,
    }
}

/// CC per abilitare il controller: NVM, pagine da 4 KB, voci SQ 64 byte e CQ 16 byte.
pub const CC_ENABLE: u32 = 1 | 6 << 16 | 4 << 20;

/// CC con la notifica di spegnimento normale (SHN = 01b): il disco svuota la cache e si prepara a
/// perdere corrente.
pub fn cc_shutdown(cc: u32) -> u32 {
    cc & !(3 << 14) | 1 << 14
}

/// CSTS.SHST = 10b: spegnimento finito, si può togliere corrente.
pub fn shutdown_done(csts: u32) -> bool {
    csts >> 2 & 3 == 2
}

/// Stranezze dei controller che toccano questo driver, da Linux 7.4 (`drivers/nvme/host/pci.c`: solo fatti).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Quirks {
    /// Voci delle code I/O da 128 byte (chip T2 di Apple).
    pub wide: bool,
    /// Niente elenco dei namespace (Identify CNS 2).
    pub no_list: bool,
    /// Voci delle code I/O, al posto di quelle dichiarate.
    pub queue: Option<u16>,
    /// Dopo lo spegnimento, millisecondi da aspettare prima di guardare se è pronto.
    pub settle_ms: u32,
}

pub fn quirks(vendor: u16, device: u16) -> Quirks {
    let none = Quirks::default();
    match (vendor, device) {
        // MacBook 12" (2015 e qualche 2017): con più di una richiesta in volo si azzera e perde dati.
        (0x106b, 0x2001) => Quirks { queue: Some(2), ..none },
        (0x106b, 0x2005) => Quirks { wide: true, no_list: true, ..none },
        // Samsung PM1725: certe versioni dichiarano code da una voce sola.
        (0x144d, 0xa821 | 0xa822) => Quirks { queue: Some(64), settle_ms: 2300, ..none },
        // Seagate Nytro, HGST e WD SN200, Memblaze PBlaze4.
        (0x1bb1, 0x0100) | (0x1c58, 0x0003 | 0x0023) | (0x1c5f, 0x0540) => Quirks { settle_ms: 2300, ..none },
        _ => none,
    }
}

/// È un disco NVMe: per classe (01.08.02), e quelli dei Mac per numero, come fa Linux.
pub fn is(vendor: u16, device: u16, class: [u8; 3]) -> bool {
    class == [1, 8, 2] || vendor == 0x106b && matches!(device, 0x2001 | 0x2003 | 0x2005)
}

/// Stato del controller da CSTS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Csts {
    pub ready: bool,
    pub fatal: bool,
}

pub fn csts(v: u32) -> Csts {
    Csts { ready: v & 1 != 0, fatal: v & 2 != 0 && v != u32::MAX }
}

/// AQA: dimensioni delle code admin.
pub fn aqa(sq: u16, cq: u16) -> u32 {
    (cq as u32 - 1) << 16 | (sq as u32 - 1)
}

/// Voce di submission queue: 16 dword.
pub type Sqe = [u32; 16];

fn sqe(op: u8, cid: u16, nsid: u32, prp1: u64, prp2: u64) -> Sqe {
    let mut c = [0u32; 16];
    c[0] = op as u32 | (cid as u32) << 16;
    c[1] = nsid;
    c[6] = prp1 as u32;
    c[7] = (prp1 >> 32) as u32;
    c[8] = prp2 as u32;
    c[9] = (prp2 >> 32) as u32;
    c
}

/// IDENTIFY: `cns` 1 = controller, 0 = namespace `nsid`, 2 = lista dei namespace attivi.
pub fn identify(cid: u16, cns: u8, nsid: u32, buf: u64) -> Sqe {
    let mut c = sqe(ADM_IDENTIFY, cid, nsid, buf, 0);
    c[10] = cns as u32;
    c
}

/// Get Log Page: `bytes` (multiplo di 4, al massimo una pagina) della pagina `lid` in `buf`.
pub fn get_log(cid: u16, lid: u8, nsid: u32, bytes: u32, buf: u64) -> Sqe {
    let mut c = sqe(ADM_GET_LOG, cid, nsid, buf, 0);
    c[10] = lid as u32 | ((bytes / 4).saturating_sub(1) & 0xFFFF) << 16;
    c
}

/// Crea la coda di completamento I/O `qid` (contigua, senza interrupt).
pub fn create_cq(cid: u16, qid: u16, size: u16, buf: u64) -> Sqe {
    let mut c = sqe(ADM_CREATE_CQ, cid, 0, buf, 0);
    c[10] = (size as u32 - 1) << 16 | qid as u32;
    c[11] = 1; // PC: fisicamente contigua; IEN = 0
    c
}

/// Crea la coda di invio I/O `qid` legata alla CQ `cqid`.
pub fn create_sq(cid: u16, qid: u16, size: u16, cqid: u16, buf: u64) -> Sqe {
    let mut c = sqe(ADM_CREATE_SQ, cid, 0, buf, 0);
    c[10] = (size as u32 - 1) << 16 | qid as u32;
    c[11] = (cqid as u32) << 16 | 1;
    c
}

/// Lettura o scrittura di `count` blocchi (1..=65536) da `lba`.
pub fn rw(write: bool, cid: u16, nsid: u32, lba: u64, count: u32, prp1: u64, prp2: u64) -> Sqe {
    let mut c = sqe(if write { IO_WRITE } else { IO_READ }, cid, nsid, prp1, prp2);
    c[10] = lba as u32;
    c[11] = (lba >> 32) as u32;
    c[12] = (count - 1) & 0xFFFF;
    c
}

pub fn flush(cid: u16, nsid: u32) -> Sqe {
    sqe(IO_FLUSH, cid, nsid, 0, 0)
}

/// Intervalli al massimo in un comando Dataset Management (una pagina da 4 KB).
pub const DSM_MAX_RANGES: usize = 256;

/// Voci di intervallo Dataset Management (16 byte: attributi, blocchi, LBA iniziale) per
/// `blocks` blocchi da `lba`. Torna (voci scritte, blocchi coperti).
pub fn dsm_ranges(lba: u64, blocks: u64, out: &mut [[u32; 4]]) -> (usize, u64) {
    let (mut at, mut left, mut n) = (lba, blocks, 0);
    let out_len = out.len().min(DSM_MAX_RANGES);
    while left > 0 && n < out_len {
        let c = left.min(u32::MAX as u64);
        out[n] = [0, c as u32, at as u32, (at >> 32) as u32];
        at += c;
        left -= c;
        n += 1;
    }
    (n, blocks - left)
}

/// Dataset Management con Deallocate (AD) per `ranges` voci nel buffer `prp1` (una pagina).
pub fn dsm(cid: u16, nsid: u32, ranges: usize, prp1: u64) -> Sqe {
    let mut c = sqe(IO_DSM, cid, nsid, prp1, 0);
    c[10] = (ranges as u32 - 1) & 0xFF;
    c[11] = 1 << 2;
    c
}

/// Completamento decodificato (dword 2 e 3 della voce CQ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cqe {
    pub sq_head: u16,
    pub sq_id: u16,
    pub cid: u16,
    pub phase: bool,
    /// Tipo (bit 10..8) e codice (bit 7..0) di stato; 0 = successo.
    pub status: u16,
}

pub fn cqe(dw2: u32, dw3: u32) -> Cqe {
    Cqe { sq_head: dw2 as u16, sq_id: (dw2 >> 16) as u16, cid: dw3 as u16, phase: dw3 & (1 << 16) != 0, status: ((dw3 >> 17) & 0x7FF) as u16 }
}

impl Cqe {
    pub fn result(&self) -> Result<(), Error> {
        if self.status == 0 {
            Ok(())
        } else {
            Err(Error::Device(self.status))
        }
    }
}

/// IDENTIFY del controller (4096 byte), i campi che servono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ctrl {
    pub vendor: u16,
    pub serial: Text<20>,
    pub model: Text<40>,
    pub firmware: Text<8>,
    /// Trasferimento massimo in unità di pagina minima, come potenza di 2 (0 = senza limite).
    pub mdts: u8,
    pub namespaces: u32,
    pub volatile_cache: bool,
    /// ONCS bit 2: Dataset Management (Deallocate, cioè TRIM).
    pub dsm: bool,
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn le64(b: &[u8], o: usize) -> u64 {
    le32(b, o) as u64 | (le32(b, o + 4) as u64) << 32
}

pub fn ctrl(b: &[u8; 4096]) -> Ctrl {
    Ctrl {
        vendor: le16(b, 0),
        serial: Text::from_ascii(&b[4..24]),
        model: Text::from_ascii(&b[24..64]),
        firmware: Text::from_ascii(&b[64..72]),
        mdts: b[77],
        namespaces: le32(b, 516),
        volatile_cache: b[525] & 1 != 0,
        dsm: le16(b, 520) & (1 << 2) != 0,
    }
}

/// Byte al massimo per comando: MDTS in pagine minime (`mps_min`); 0 = senza limite.
pub fn max_transfer(mdts: u8, mps_min: u8) -> u64 {
    if mdts == 0 {
        u64::MAX
    } else {
        (4096u64 << mps_min) << mdts.min(20)
    }
}

/// IDENTIFY del namespace: dimensione e formato in uso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ns {
    pub blocks: u64,
    pub block_size: u32,
    /// Metadati per blocco nel formato in uso (deve essere 0 per questo driver).
    pub meta: u16,
    /// DLFEAT bit 0..2 = 001b: un blocco deallocato si rilegge a zeri.
    pub dealloc_zeroes: bool,
}

pub fn ns(b: &[u8; 4096]) -> Ns {
    let flbas = b[26];
    let idx = ((flbas & 0xF) | ((flbas >> 5) & 0x3) << 4) as usize;
    let f = 128 + 4 * idx.min(63);
    let lbads = b[f + 2];
    Ns { blocks: le64(b, 0), block_size: if (9..=16).contains(&lbads) { 1 << lbads } else { 0 }, meta: le16(b, f), dealloc_zeroes: b[33] & 0x7 == 1 }
}

/// Primo namespace attivo dalla lista (CNS 2): 0 se vuota.
pub fn first_ns(list: &[u8; 4096]) -> u32 {
    le32(list, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registro_cap() {
        // QEMU: MQES 2047, CQR, TO 15 (7,5 s), DSTRD 0, CSS NVM, MPSMIN 0, MPSMAX 4.
        let v: u64 = 0x07FF | 1 << 16 | 0x0F << 24 | 1 << 37 | 4 << 52;
        assert_eq!(cap(v), Cap { mqes: 2048, timeout_ms: 7500, dstrd: 0, nvm: true, mps_min: 0, mps_max: 4 });
        assert_eq!(cap(2u64 << 32).dstrd, 2);
    }

    #[test]
    fn stranezze() {
        assert_eq!(quirks(0x8086, 0x5845), Quirks::default());
        assert_eq!(quirks(0x106b, 0x2001).queue, Some(2));
        assert_eq!(quirks(0x144d, 0xa822), Quirks { queue: Some(64), settle_ms: 2300, ..Quirks::default() });
        let t2 = quirks(0x106b, 0x2005);
        assert!(t2.wide && t2.no_list && t2.queue.is_none());
        assert!(is(0x144d, 0xa808, [1, 8, 2]) && is(0x106b, 0x2003, [1, 0x80, 2]) && !is(0x144d, 0x2003, [1, 0x80, 2]) && !is(0x144d, 0xa808, [1, 8, 1]));
    }

    #[test]
    fn stato_e_code_admin() {
        assert_eq!(csts(1), Csts { ready: true, fatal: false });
        assert_eq!(csts(3), Csts { ready: true, fatal: true });
        // Tutti 1: dispositivo sparito, non "fatale".
        assert!(!csts(u32::MAX).fatal);
        assert_eq!(aqa(32, 32), 0x001F_001F);
        assert_eq!(CC_ENABLE, 0x0046_0001);
        assert_eq!(cc_shutdown(CC_ENABLE | 2 << 14), 0x0046_4001);
        assert!(shutdown_done(0b1001) && !shutdown_done(0b0101) && !shutdown_done(1));
    }

    #[test]
    fn comandi() {
        let c = identify(7, 1, 0, 0x1000);
        assert_eq!((c[0], c[1], c[6], c[10]), (0x0007_0006, 0, 0x1000, 1));
        let q = create_cq(1, 1, 64, 0x2000);
        assert_eq!((q[0] & 0xFF, q[10], q[11]), (0x05, 63 << 16 | 1, 1));
        let s = create_sq(2, 1, 64, 1, 0x3000);
        assert_eq!((s[0] & 0xFF, s[10], s[11]), (0x01, 63 << 16 | 1, 1 << 16 | 1));
        let r = rw(false, 9, 1, 0x1_0000_0002, 8, 0x4000, 0x5000_0000_0000);
        assert_eq!((r[0], r[1], r[10], r[11], r[12]), (0x0009_0002, 1, 2, 1, 7));
        assert_eq!((r[8], r[9]), (0, 0x5000));
        assert_eq!(rw(true, 0, 1, 0, 1, 0, 0)[0] & 0xFF, 0x01);
        assert_eq!(flush(3, 1)[0], 0x0003_0000);
        let g = get_log(5, LOG_SMART, NSID_ALL, 512, 0x7000);
        assert_eq!((g[0], g[1], g[6], g[10]), (0x0005_0002, 0xFFFF_FFFF, 0x7000, 127 << 16 | 2));
        let d = dsm(4, 1, 3, 0x6000);
        assert_eq!((d[0], d[1], d[6], d[10], d[11]), (0x0004_0009, 1, 0x6000, 2, 4));
    }

    #[test]
    fn intervalli_dsm() {
        let mut r = [[0u32; 4]; 2];
        assert_eq!(dsm_ranges(0x1_0000_0010, 64, &mut r), (1, 64));
        assert_eq!(r[0], [0, 64, 0x10, 1]);
        let big = 2 * u32::MAX as u64 + 7;
        assert_eq!(dsm_ranges(0, big, &mut r), (2, 2 * u32::MAX as u64));
        let mut many = [[0u32; 4]; 300];
        assert_eq!(dsm_ranges(0, 10, &mut many).0, 1);
    }

    #[test]
    fn completamento() {
        let c = cqe(0x0001_0005, 0x0001_0009);
        assert_eq!(c, Cqe { sq_head: 5, sq_id: 1, cid: 9, phase: true, status: 0 });
        assert_eq!(c.result(), Ok(()));
        // SCT 0, SC 0x80 (LBA fuori intervallo), fase 0.
        let e = cqe(0, 0x80 << 17 | 3);
        assert_eq!((e.phase, e.status, e.result()), (false, 0x80, Err(Error::Device(0x80))));
    }

    #[test]
    fn identify_controller_e_namespace() {
        let mut b = [0u8; 4096];
        b[0..2].copy_from_slice(&0x1B36u16.to_le_bytes());
        b[4..12].copy_from_slice(b"haiku   ");
        b[24..39].copy_from_slice(b"QEMU NVMe Ctrl ");
        b[64..72].copy_from_slice(b"8.2.2   ");
        b[77] = 7;
        b[516..520].copy_from_slice(&256u32.to_le_bytes());
        b[525] = 1;
        b[520] = 1 << 2;
        let c = ctrl(&b);
        assert!(c.dsm);
        assert_eq!((c.vendor, c.serial.as_str(), c.model.as_str(), c.firmware.as_str()), (0x1B36, "haiku", "QEMU NVMe Ctrl", "8.2.2"));
        assert_eq!((c.mdts, c.namespaces, c.volatile_cache), (7, 256, true));
        assert_eq!(max_transfer(7, 0), 512 * 1024);
        assert_eq!(max_transfer(0, 0), u64::MAX);

        let mut n = [0u8; 4096];
        n[0..8].copy_from_slice(&65536u64.to_le_bytes());
        n[26] = 1; // formato 1
        n[128 + 4 + 2] = 12; // 4096 byte
        n[128 + 2] = 9;
        assert_eq!(ns(&n), Ns { blocks: 65536, block_size: 4096, meta: 0, dealloc_zeroes: false });
        n[33] = 0x9;
        assert!(ns(&n).dealloc_zeroes);
        n[26] = 0;
        assert_eq!(ns(&n).block_size, 512);
        n[128 + 2] = 3;
        assert_eq!(ns(&n).block_size, 0);
        let mut l = [0u8; 4096];
        l[0] = 1;
        assert_eq!(first_ns(&l), 1);
    }
}
