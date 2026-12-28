//! Atomi mass storage: trasporto Bulk-Only (CBW, dati, CSW, ripresa dopo lo stallo) e comandi
//! SCSI (INQUIRY, TEST UNIT READY, REQUEST SENSE, READ CAPACITY, READ, WRITE, SYNCHRONIZE CACHE).
//! Generico su `Pipes`. Un disco nasce in sola lettura: per scrivere, `Disk::enable_write`.
//! Specifica: USB Mass Storage Class Bulk-Only Transport 1.0; SCSI SPC/SBC.

use crate::pipe::{Pipes, XferError};
use crate::setup;

const CBW_SIG: u32 = 0x4342_5355;
const CSW_SIG: u32 = 0x5342_5355;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Xfer(XferError),
    /// CSW con firma, tag o lunghezza sbagliati: dispositivo fuori protocollo.
    BadCsw,
    /// Il dispositivo ha segnalato errore di fase (ripresa con reset già fatta).
    Phase,
    /// Comando fallito; `sense` = (chiave, ASC, ASCQ) se letto.
    Failed(Option<(u8, u8, u8)>),
    /// Non pronto dopo i tentativi (es. lettore senza supporto).
    NotReady,
    /// Risposta più corta del minimo, o dimensione di blocco impossibile.
    Short,
    /// Comando SCSI fuori dall'elenco consentito in questa fase.
    Refused,
}

impl From<XferError> for Error {
    fn from(e: XferError) -> Self {
        Error::Xfer(e)
    }
}

/// Command Block Wrapper (31 byte).
pub fn cbw(tag: u32, len: u32, input: bool, lun: u8, cb: &[u8]) -> [u8; 31] {
    let mut b = [0u8; 31];
    b[0..4].copy_from_slice(&CBW_SIG.to_le_bytes());
    b[4..8].copy_from_slice(&tag.to_le_bytes());
    b[8..12].copy_from_slice(&len.to_le_bytes());
    b[12] = if input { 0x80 } else { 0 };
    b[13] = lun & 0x0F;
    let n = cb.len().min(16);
    b[14] = n as u8;
    b[15..15 + n].copy_from_slice(&cb[..n]);
    b
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Csw {
    pub residue: u32,
    pub status: u8,
}

pub fn parse_csw(b: &[u8], tag: u32) -> Result<Csw, Error> {
    if b.len() != 13 {
        return Err(Error::BadCsw);
    }
    let le = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    if le(0) != CSW_SIG || le(4) != tag || b[12] > 2 {
        return Err(Error::BadCsw);
    }
    Ok(Csw { residue: le(8), status: b[12] })
}

// Codici operativi SCSI usati.
pub const TEST_UNIT_READY: u8 = 0x00;
pub const REQUEST_SENSE: u8 = 0x03;
pub const INQUIRY: u8 = 0x12;
pub const READ_CAPACITY_10: u8 = 0x25;
pub const READ_10: u8 = 0x28;
pub const MODE_SENSE_6: u8 = 0x1A;
pub const WRITE_10: u8 = 0x2A;
pub const SYNCHRONIZE_CACHE_10: u8 = 0x35;

/// Comandi che leggono soltanto: gli unici ammessi durante la scoperta.
pub fn scsi_read_only(op: u8) -> bool {
    matches!(op, TEST_UNIT_READY | REQUEST_SENSE | INQUIRY | READ_CAPACITY_10 | READ_10 | MODE_SENSE_6)
}

pub fn inquiry(len: u8) -> [u8; 6] {
    [INQUIRY, 0, 0, 0, len, 0]
}

/// INQUIRY di una pagina VPD (0x00 elenco pagine, 0x80 numero di serie, 0x83 identificatori).
pub fn inquiry_vpd(page: u8, len: u8) -> [u8; 6] {
    [INQUIRY, 1, page, 0, len, 0]
}

pub fn request_sense(len: u8) -> [u8; 6] {
    [REQUEST_SENSE, 0, 0, 0, len, 0]
}

pub fn read_capacity10() -> [u8; 10] {
    [READ_CAPACITY_10, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// READ(10): indirizzi big-endian, come tutto SCSI.
pub fn read10(lba: u32, blocks: u16) -> [u8; 10] {
    let l = lba.to_be_bytes();
    let n = blocks.to_be_bytes();
    [READ_10, 0, l[0], l[1], l[2], l[3], 0, n[0], n[1], 0]
}

/// WRITE(10): come READ(10), coi dati verso il disco.
pub fn write10(lba: u32, blocks: u16) -> [u8; 10] {
    let mut c = read10(lba, blocks);
    c[0] = WRITE_10;
    c
}

/// SYNCHRONIZE CACHE(10) su tutto il disco.
pub fn synchronize_cache10() -> [u8; 10] {
    [SYNCHRONIZE_CACHE_10, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// MODE SENSE(6) di tutte le pagine: serve solo l'intestazione, che dice se il disco è protetto.
pub fn mode_sense6(len: u8) -> [u8; 6] {
    [MODE_SENSE_6, 0, 0x3F, 0, len, 0]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inquiry {
    /// Tipo di periferica (0 = disco a blocchi, 5 = CD/DVD...).
    pub peripheral: u8,
    pub removable: bool,
    pub vendor: [u8; 8],
    pub product: [u8; 16],
    pub revision: [u8; 4],
}

pub fn parse_inquiry(b: &[u8]) -> Result<Inquiry, Error> {
    if b.len() < 36 {
        return Err(Error::Short);
    }
    let mut i = Inquiry { peripheral: b[0] & 0x1F, removable: b[1] & 0x80 != 0, vendor: [0; 8], product: [0; 16], revision: [0; 4] };
    i.vendor.copy_from_slice(&b[8..16]);
    i.product.copy_from_slice(&b[16..32]);
    i.revision.copy_from_slice(&b[32..36]);
    Ok(i)
}

/// Testo ASCII stampabile di un campo INQUIRY, senza spazi in coda.
pub fn ascii(b: &[u8]) -> &str {
    let end = b.iter().rposition(|&c| c != b' ' && c != 0).map_or(0, |p| p + 1);
    let s = &b[..end];
    if s.iter().all(|c| (0x20..0x7F).contains(c)) {
        core::str::from_utf8(s).unwrap_or("?")
    } else {
        "?"
    }
}

/// (ultimo LBA, byte per blocco) da READ CAPACITY(10).
pub fn parse_capacity(b: &[u8]) -> Result<(u32, u32), Error> {
    if b.len() < 8 {
        return Err(Error::Short);
    }
    let last = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let size = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
    if !(512..=65536).contains(&size) || !size.is_power_of_two() {
        return Err(Error::Short);
    }
    Ok((last, size))
}

/// (chiave, ASC, ASCQ) da REQUEST SENSE (formato fisso 0x70/0x71).
pub fn parse_sense(b: &[u8]) -> Option<(u8, u8, u8)> {
    (b.len() >= 14 && matches!(b[0] & 0x7F, 0x70 | 0x71)).then(|| (b[2] & 0x0F, b[12], b[13]))
}

/// Fase dati di un comando.
pub enum Data<'a> {
    None,
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

/// Trasporto Bulk-Only di un'interfaccia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bot {
    pub iface: u8,
    pub ep_in: u8,
    pub ep_out: u8,
    pub lun: u8,
    tag: u32,
    /// Se vero, solo comandi `scsi_read_only` (scoperta).
    pub read_only: bool,
}

impl Bot {
    pub fn new(iface: u8, ep_in: u8, ep_out: u8) -> Bot {
        Bot { iface, ep_in, ep_out, lun: 0, tag: 1, read_only: true }
    }

    fn clear(&self, p: &mut impl Pipes, ep: u8) {
        let _ = p.control(setup::clear_halt(ep), &mut []);
        let _ = p.reset_endpoint(ep);
    }

    /// Ripresa dopo un errore di fase (BOT 5.3.4): reset di classe, poi via gli stalli.
    pub fn reset_recovery(&self, p: &mut impl Pipes) {
        let _ = p.control(setup::msc_reset(self.iface), &mut []);
        self.clear(p, self.ep_in);
        self.clear(p, self.ep_out);
    }

    /// Un comando completo. Byte di dati trasferiti.
    pub fn command(&mut self, p: &mut impl Pipes, cb: &[u8], data: Data<'_>) -> Result<usize, Error> {
        if cb.is_empty() || (self.read_only && !scsi_read_only(cb[0])) {
            return Err(Error::Refused);
        }
        let tag = self.tag;
        self.tag = self.tag.wrapping_add(1).max(1);
        let (len, input) = match &data {
            Data::None => (0, false),
            Data::In(b) => (b.len(), true),
            Data::Out(b) => (b.len(), false),
        };
        let w = cbw(tag, len as u32, input, self.lun, cb);
        if let Err(e) = p.bulk_out(self.ep_out, &w) {
            self.reset_recovery(p);
            return Err(e.into());
        }
        let mut got = 0;
        let r = match data {
            Data::None => Ok(0),
            Data::In(b) => p.bulk_in(self.ep_in, b),
            Data::Out(b) => p.bulk_out(self.ep_out, b),
        };
        match r {
            Ok(n) => got = n,
            Err(XferError::Stall) => self.clear(p, if input { self.ep_in } else { self.ep_out }),
            Err(e) => {
                self.reset_recovery(p);
                return Err(e.into());
            }
        }
        // CSW; uno stallo qui si toglie e si riprova una volta (BOT 6.7.2).
        let mut b = [0u8; 13];
        let n = match p.bulk_in(self.ep_in, &mut b) {
            Err(XferError::Stall) => {
                self.clear(p, self.ep_in);
                p.bulk_in(self.ep_in, &mut b)
            }
            r => r,
        };
        let csw = match n.map_err(Error::from).and_then(|n| parse_csw(&b[..n], tag)) {
            Ok(c) => c,
            Err(e) => {
                self.reset_recovery(p);
                return Err(e);
            }
        };
        match csw.status {
            // Il trasporto dice quanti byte sono arrivati davvero; il residuo del CSW è solo un indizio.
            0 => Ok(got.min(len)),
            1 => Err(Error::Failed(None)),
            _ => {
                self.reset_recovery(p);
                Err(Error::Phase)
            }
        }
    }

    /// Ultimo errore del dispositivo (REQUEST SENSE).
    pub fn sense(&mut self, p: &mut impl Pipes) -> Option<(u8, u8, u8)> {
        let mut b = [0u8; 18];
        let n = self.command(p, &request_sense(18), Data::In(&mut b)).ok()?;
        parse_sense(&b[..n])
    }
}

/// Un disco aperto: BOT + SCSI, con la geometria letta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disk {
    pub bot: Bot,
    pub info: Inquiry,
    pub blocks: u64,
    pub block_size: u32,
    pub max_lun: u8,
    /// Il disco ha rifiutato SYNCHRONIZE CACHE: non ha una cache da svuotare, non lo si chiede più.
    no_sync: bool,
}

/// Apre il disco con soli comandi di lettura: GET_MAX_LUN, INQUIRY, TEST UNIT READY (con
/// REQUEST SENSE e nuovi tentativi per "unit attention" e "in avvio"), READ CAPACITY.
pub fn open(p: &mut impl Pipes, iface: u8, ep_in: u8, ep_out: u8) -> Result<Disk, Error> {
    let mut bot = Bot::new(iface, ep_in, ep_out);
    // GET_MAX_LUN: stallo = un solo LUN (BOT 3.2).
    let mut l = [0u8; 1];
    let max_lun = match p.control(setup::msc_get_max_lun(iface), &mut l) {
        Ok(1) => l[0].min(15),
        _ => 0,
    };
    let mut b = [0u8; 36];
    let n = bot.command(p, &inquiry(36), Data::In(&mut b))?;
    let info = parse_inquiry(&b[..n])?;
    let mut ready = false;
    for _ in 0..5 {
        match bot.command(p, &[TEST_UNIT_READY, 0, 0, 0, 0, 0], Data::None) {
            Ok(_) => {
                ready = true;
                break;
            }
            Err(Error::Failed(_)) => match bot.sense(p) {
                // Unit attention (6) o in avvio (2/04): si riprova. Supporto assente (2/3A): fermo.
                Some((6, _, _)) | Some((2, 0x04, _)) | None => continue,
                Some(s) => return Err(Error::Failed(Some(s))),
            },
            Err(e) => return Err(e),
        }
    }
    if !ready {
        return Err(Error::NotReady);
    }
    let mut c = [0u8; 8];
    let n = bot.command(p, &read_capacity10(), Data::In(&mut c))?;
    let (last, block_size) = parse_capacity(&c[..n])?;
    Ok(Disk { bot, info, blocks: last as u64 + 1, block_size, max_lun, no_sync: false })
}

impl Disk {
    /// Legge `buf.len() / block_size` blocchi da `lba`. Byte letti.
    pub fn read(&mut self, p: &mut impl Pipes, lba: u32, buf: &mut [u8]) -> Result<usize, Error> {
        let blocks = buf.len() / self.block_size as usize;
        if blocks == 0 || blocks > u16::MAX as usize || lba as u64 + blocks as u64 > self.blocks {
            return Err(Error::Short);
        }
        let len = blocks * self.block_size as usize;
        for last in [false, true] {
            match self.bot.command(p, &read10(lba, blocks as u16), Data::In(&mut buf[..len])) {
                Ok(n) if n == len => return Ok(n),
                Ok(_) => return Err(Error::Short),
                Err(Error::Failed(_)) => match self.bot.sense(p) {
                    Some((6, _, _)) if !last => {}
                    s => return Err(Error::Failed(s)),
                },
                Err(e) => return Err(e),
            }
        }
        Err(Error::NotReady)
    }

    /// Permette di scrivere, se il disco non è protetto (interruttore, sola lettura di fabbrica).
    /// Va chiesto: un disco appena aperto si può solo leggere. `false`: resta così.
    pub fn enable_write(&mut self, p: &mut impl Pipes) -> bool {
        let mut b = [0u8; 192];
        match self.bot.command(p, &mode_sense6(192), Data::In(&mut b)) {
            // Byte 2, bit 7: protetto dalla scrittura.
            Ok(n) if n >= 4 => self.bot.read_only = b[2] & 0x80 != 0,
            // Molte chiavette non conoscono MODE SENSE: se è protetta lo dirà la prima scrittura.
            Ok(_) | Err(Error::Failed(_)) => {
                let _ = self.bot.sense(p);
                self.bot.read_only = false;
            }
            Err(_) => {}
        }
        !self.bot.read_only
    }

    pub fn writable(&self) -> bool {
        !self.bot.read_only
    }

    /// Scrive `buf` (blocchi interi) da `lba`. Riscrivere gli stessi blocchi non fa danni: dopo una
    /// "unit attention" si riprova una volta.
    pub fn write(&mut self, p: &mut impl Pipes, lba: u32, buf: &[u8]) -> Result<(), Error> {
        let bs = self.block_size as usize;
        let blocks = buf.len() / bs;
        if blocks == 0 || buf.len() % bs != 0 || blocks > u16::MAX as usize || lba as u64 + blocks as u64 > self.blocks {
            return Err(Error::Short);
        }
        for last in [false, true] {
            match self.bot.command(p, &write10(lba, blocks as u16), Data::Out(buf)) {
                Ok(n) if n == buf.len() => return Ok(()),
                Ok(_) => return Err(Error::Short),
                Err(Error::Failed(_)) => match self.bot.sense(p) {
                    Some((6, _, _)) if !last => {}
                    Some(s) => {
                        // Protetto (7): da qui in poi si legge soltanto.
                        self.bot.read_only |= s.0 == 7;
                        return Err(Error::Failed(Some(s)));
                    }
                    None => return Err(Error::Failed(None)),
                },
                Err(e) => return Err(e),
            }
        }
        Err(Error::NotReady)
    }

    /// Ciò che è stato scritto finisce davvero sul supporto.
    pub fn flush(&mut self, p: &mut impl Pipes) -> Result<(), Error> {
        for last in [false, true] {
            if self.no_sync {
                break;
            }
            match self.bot.command(p, &synchronize_cache10(), Data::None) {
                Ok(_) => break,
                Err(Error::Failed(_)) => match self.bot.sense(p) {
                    // Comando sconosciuto: niente cache.
                    Some((5, _, _)) => self.no_sync = true,
                    Some((6, _, _)) if !last => {}
                    s => return Err(Error::Failed(s)),
                },
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Pagine VPD supportate (scoperta, sola lettura). Numero di pagine scritte in `out`.
    pub fn vpd_pages(&mut self, p: &mut impl Pipes, out: &mut [u8]) -> usize {
        let mut b = [0u8; 64];
        let Ok(n) = self.bot.command(p, &inquiry_vpd(0, 64), Data::In(&mut b)) else {
            let _ = self.bot.sense(p); // azzera la condizione di errore
            return 0;
        };
        if n < 4 || b[1] != 0 {
            return 0;
        }
        let k = (b[3] as usize).min(n - 4).min(out.len());
        out[..k].copy_from_slice(&b[4..4 + k]);
        k
    }
}
