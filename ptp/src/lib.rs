//! PTP (ISO 15740, "PIMA 15740") e MTP (USB-IF MTP 1.1) per fotocamere e telefoni.
//! Nessun I/O, nessuna allocazione.
//!
//! Trasporto USB Still Image (classe 6, sottoclasse 1, protocollo 1): ogni scambio è
//! comando → (dati) → risposta, in container con intestazione di 12 byte (little-endian).
#![cfg_attr(not(test), no_std)]

pub mod client;
pub mod usb;

pub const CLASS_STILL_IMAGE: u8 = 0x06;
pub const SUBCLASS_STILL_IMAGE: u8 = 0x01;
pub const PROTO_PIMA15740: u8 = 0x01;

/// Tipi di container (USB Still Image Capture Device Definition §7.1.1).
pub const CONTAINER_COMMAND: u16 = 1;
pub const CONTAINER_DATA: u16 = 2;
pub const CONTAINER_RESPONSE: u16 = 3;
pub const CONTAINER_EVENT: u16 = 4;
pub const HEADER_LEN: usize = 12;

// Operazioni (ISO 15740 §10.4). Tutte di sola lettura tranne Open/CloseSession.
pub const OP_GET_DEVICE_INFO: u16 = 0x1001;
pub const OP_OPEN_SESSION: u16 = 0x1002;
pub const OP_CLOSE_SESSION: u16 = 0x1003;
pub const OP_GET_STORAGE_IDS: u16 = 0x1004;
pub const OP_GET_STORAGE_INFO: u16 = 0x1005;
pub const OP_GET_NUM_OBJECTS: u16 = 0x1006;
pub const OP_GET_OBJECT_HANDLES: u16 = 0x1007;
pub const OP_GET_OBJECT_INFO: u16 = 0x1008;
pub const OP_GET_OBJECT: u16 = 0x1009;
pub const OP_GET_THUMB: u16 = 0x100A;
pub const OP_GET_PARTIAL_OBJECT: u16 = 0x101B;
/// MTP: proprietà degli oggetti (sola lettura).
pub const OP_MTP_GET_OBJECT_PROP_VALUE: u16 = 0x9803;

// Risposte (ISO 15740 §11).
pub const RC_OK: u16 = 0x2001;
pub const RC_GENERAL_ERROR: u16 = 0x2002;
pub const RC_SESSION_NOT_OPEN: u16 = 0x2003;
pub const RC_OPERATION_NOT_SUPPORTED: u16 = 0x2005;
pub const RC_DEVICE_BUSY: u16 = 0x2019;
pub const RC_SESSION_ALREADY_OPEN: u16 = 0x201E;

// Formati di oggetto (ISO 15740 §6.2).
pub const FMT_ASSOCIATION: u16 = 0x3001; // cartella
pub const FMT_EXIF_JPEG: u16 = 0x3801;

/// Parametro speciale: "tutte le memorie" / "tutti i formati" / "radice".
pub const ALL: u32 = 0xFFFF_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    Full,
    /// La risposta non corrisponde alla transazione in corso.
    Transaction,
    /// Il dispositivo ha risposto con un codice diverso da OK.
    Response(u16),
}

fn le16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// Intestazione di container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Container {
    pub length: u32,
    pub kind: u16,
    pub code: u16,
    pub transaction: u32,
}

impl Container {
    pub fn parse(d: &[u8]) -> Result<Container, Error> {
        if d.len() < HEADER_LEN {
            return Err(Error::Malformed);
        }
        let c = Container { length: le32(d, 0), kind: le16(d, 4), code: le16(d, 6), transaction: le32(d, 8) };
        if (c.length as usize) < HEADER_LEN || !(1..=4).contains(&c.kind) {
            return Err(Error::Malformed);
        }
        Ok(c)
    }
}

/// Scrive un container di comando con al più 5 parametri.
pub fn command(out: &mut [u8], code: u16, transaction: u32, params: &[u32]) -> Result<usize, Error> {
    if params.len() > 5 {
        return Err(Error::Malformed);
    }
    let n = HEADER_LEN + 4 * params.len();
    if out.len() < n {
        return Err(Error::Full);
    }
    out[0..4].copy_from_slice(&(n as u32).to_le_bytes());
    out[4..6].copy_from_slice(&CONTAINER_COMMAND.to_le_bytes());
    out[6..8].copy_from_slice(&code.to_le_bytes());
    out[8..12].copy_from_slice(&transaction.to_le_bytes());
    for (i, p) in params.iter().enumerate() {
        out[12 + 4 * i..16 + 4 * i].copy_from_slice(&p.to_le_bytes());
    }
    Ok(n)
}

/// Sessione: tiene il numero di transazione e controlla le risposte.
/// La sessione PTP ha id ≥ 1; le transazioni partono da 0 con OpenSession, poi 1, 2, ...
pub struct Session {
    pub id: u32,
    next_tx: u32,
    pending: Option<(u16, u32)>,
}

impl Session {
    pub fn new(id: u32) -> Self {
        Self { id: id.max(1), next_tx: 0, pending: None }
    }

    /// Prepara il comando successivo e lo segna come in corso.
    pub fn request(&mut self, out: &mut [u8], code: u16, params: &[u32]) -> Result<usize, Error> {
        let tx = self.next_tx;
        let n = command(out, code, tx, params)?;
        self.next_tx = self.next_tx.wrapping_add(1);
        if self.next_tx == ALL {
            self.next_tx = 1; // 0xFFFFFFFF è riservato
        }
        self.pending = Some((code, tx));
        Ok(n)
    }

    pub fn open(&mut self, out: &mut [u8]) -> Result<usize, Error> {
        self.next_tx = 0;
        let id = self.id;
        self.request(out, OP_OPEN_SESSION, &[id])
    }

    /// Controlla che il container di dati appartenga alla transazione in corso.
    pub fn expect_data(&self, c: &Container) -> Result<(), Error> {
        let (code, tx) = self.pending.ok_or(Error::Transaction)?;
        if c.kind != CONTAINER_DATA || c.code != code || c.transaction != tx {
            return Err(Error::Transaction);
        }
        Ok(())
    }

    /// Legge la fase dati della transazione in corso: ritorna il carico utile.
    pub fn data<'a>(&self, d: &'a [u8]) -> Result<&'a [u8], Error> {
        let c = Container::parse(d)?;
        self.expect_data(&c)?;
        let n = c.length as usize;
        if n > d.len() {
            return Err(Error::Malformed);
        }
        Ok(&d[HEADER_LEN..n])
    }

    /// Legge la risposta e chiude la transazione. Ritorna i parametri (al più 5).
    pub fn response(&mut self, d: &[u8]) -> Result<([u32; 5], usize), Error> {
        let c = Container::parse(d)?;
        let (_, tx) = self.pending.ok_or(Error::Transaction)?;
        if c.kind != CONTAINER_RESPONSE || c.transaction != tx {
            return Err(Error::Transaction);
        }
        self.pending = None;
        if c.code != RC_OK {
            return Err(Error::Response(c.code));
        }
        let n = ((c.length as usize).min(d.len()).saturating_sub(HEADER_LEN) / 4).min(5);
        let mut p = [0u32; 5];
        for (i, v) in p.iter_mut().enumerate().take(n) {
            *v = le32(d, HEADER_LEN + 4 * i);
        }
        Ok((p, n))
    }
}

/// Lettore dei tipi di dati PTP (ISO 15740 §5.3): interi LE, array, stringhe UTF-16.
pub struct Reader<'a> {
    d: &'a [u8],
    pos: usize,
}

/// Stringa PTP: byte UTF-16LE senza il terminatore.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PtpStr<'a>(pub &'a [u8]);

impl PtpStr<'_> {
    pub fn chars(&self) -> impl Iterator<Item = char> + '_ {
        char::decode_utf16(self.0.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])))
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
    }
    /// Copia in UTF-8 dentro `out`, tagliando se non c'è posto.
    pub fn to_utf8<'b>(&self, out: &'b mut [u8]) -> &'b str {
        let mut n = 0;
        for c in self.chars() {
            let l = c.len_utf8();
            if n + l > out.len() {
                break;
            }
            c.encode_utf8(&mut out[n..]);
            n += l;
        }
        core::str::from_utf8(&out[..n]).unwrap_or("")
    }
    pub fn eq_ascii(&self, s: &str) -> bool {
        self.chars().eq(s.chars())
    }
}

/// Array PTP: conteggio u32 e poi gli elementi.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Array<'a> {
    pub width: usize,
    pub raw: &'a [u8],
}

impl Array<'_> {
    pub fn len(&self) -> usize {
        self.raw.len() / self.width
    }
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.raw.chunks_exact(self.width).map(|c| if c.len() == 2 { le16(c, 0) as u32 } else { le32(c, 0) })
    }
    pub fn contains(&self, v: u32) -> bool {
        self.iter().any(|x| x == v)
    }
}

impl<'a> Reader<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Self { d, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.d.len()).ok_or(Error::Malformed)?;
        let s = &self.d[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16, Error> {
        Ok(le16(self.take(2)?, 0))
    }
    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(le32(self.take(4)?, 0))
    }
    pub fn u64(&mut self) -> Result<u64, Error> {
        let b = self.take(8)?;
        Ok(le32(b, 0) as u64 | (le32(b, 4) as u64) << 32)
    }
    /// Stringa: un byte con il numero di caratteri (terminatore incluso), poi UTF-16LE.
    pub fn string(&mut self) -> Result<PtpStr<'a>, Error> {
        let n = self.u8()? as usize;
        let s = self.take(n * 2)?;
        Ok(PtpStr(if n > 0 { &s[..(n - 1) * 2] } else { s }))
    }
    pub fn array(&mut self, width: usize) -> Result<Array<'a>, Error> {
        let n = self.u32()? as usize;
        let raw = self.take(n.checked_mul(width).ok_or(Error::Malformed)?)?;
        Ok(Array { width, raw })
    }
}

/// GetDeviceInfo (ISO 15740 §5.5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceInfo<'a> {
    pub standard_version: u16,
    pub vendor_extension_id: u32,
    pub vendor_extension_desc: PtpStr<'a>,
    pub operations: Array<'a>,
    pub events: Array<'a>,
    pub properties: Array<'a>,
    pub capture_formats: Array<'a>,
    pub image_formats: Array<'a>,
    pub manufacturer: PtpStr<'a>,
    pub model: PtpStr<'a>,
    pub version: PtpStr<'a>,
    pub serial: PtpStr<'a>,
}

impl<'a> DeviceInfo<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Self, Error> {
        let mut r = Reader::new(d);
        let standard_version = r.u16()?;
        let vendor_extension_id = r.u32()?;
        let _vext_version = r.u16()?;
        let vendor_extension_desc = r.string()?;
        let _functional_mode = r.u16()?;
        Ok(DeviceInfo {
            standard_version,
            vendor_extension_id,
            vendor_extension_desc,
            operations: r.array(2)?,
            events: r.array(2)?,
            properties: r.array(2)?,
            capture_formats: r.array(2)?,
            image_formats: r.array(2)?,
            manufacturer: r.string()?,
            model: r.string()?,
            version: r.string()?,
            serial: r.string()?,
        })
    }

    /// MTP si dichiara con l'estensione Microsoft (id 6) o con "microsoft.com" nella descrizione.
    pub fn is_mtp(&self) -> bool {
        self.vendor_extension_id == 6 || contains_ascii(self.vendor_extension_desc, "microsoft.com")
    }

    pub fn supports(&self, op: u16) -> bool {
        self.operations.contains(op as u32)
    }
}

/// Vero se la stringa contiene `needle` (ASCII, senza maiuscole). Senza allocare.
fn contains_ascii(s: PtpStr, needle: &str) -> bool {
    let n = needle.len();
    let units: usize = s.0.len() / 2;
    (0..units.saturating_sub(n - 1)).any(|start| {
        PtpStr(&s.0[start * 2..]).chars().take(n).map(|c| c.to_ascii_lowercase()).eq(needle.chars())
    })
}

/// GetObjectInfo (ISO 15740 §5.5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectInfo<'a> {
    pub storage: u32,
    pub format: u16,
    pub size: u32,
    pub image_width: u32,
    pub image_height: u32,
    pub parent: u32,
    pub filename: PtpStr<'a>,
    pub capture_date: PtpStr<'a>,
}

impl<'a> ObjectInfo<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Self, Error> {
        let mut r = Reader::new(d);
        let storage = r.u32()?;
        let format = r.u16()?;
        let _protection = r.u16()?;
        let size = r.u32()?;
        let _thumb_format = r.u16()?;
        let _thumb_size = r.u32()?;
        let _thumb_w = r.u32()?;
        let _thumb_h = r.u32()?;
        let image_width = r.u32()?;
        let image_height = r.u32()?;
        let _depth = r.u32()?;
        let parent = r.u32()?;
        let _assoc_type = r.u16()?;
        let _assoc_desc = r.u32()?;
        let _seq = r.u32()?;
        let filename = r.string()?;
        let capture_date = r.string()?;
        Ok(ObjectInfo { storage, format, size, image_width, image_height, parent, filename, capture_date })
    }

    pub fn is_folder(&self) -> bool {
        self.format == FMT_ASSOCIATION
    }
}

/// Comando per elencare gli oggetti di una memoria (`storage` = [`ALL`] per tutte) dentro `parent`.
/// Nota: ISO 15740 usa 0xFFFFFFFF come "radice" nel terzo parametro di GetObjectHandles;
/// alcuni dispositivi MTP vogliono 0. **Da verificare** per famiglia di dispositivo.
pub fn list_objects(s: &mut Session, out: &mut [u8], storage: u32, parent: u32) -> Result<usize, Error> {
    s.request(out, OP_GET_OBJECT_HANDLES, &[storage, 0, parent])
}

#[cfg(test)]
mod tests;
