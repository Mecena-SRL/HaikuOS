//! Scoperta di un dispositivo con sole richieste standard in lettura (docs/atomic-protocols.md, §5):
//! device descriptor, tutte le configurazioni con le impostazioni alternative, stringhe, BOS,
//! GET_STATUS. Passa per `ReadOnly`: una richiesta fuori regola non parte e si conta.

use crate::desc::{self, Bos, Config, Device};
use crate::pipe::{Pipes, ReadOnly, XferError};
use crate::setup;

pub const CFG_MAX: usize = 1024;
pub const STR_MAX: usize = 64;
pub const MAX_CONFIGS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Xfer(XferError),
    Desc(desc::Error),
    /// Configurazione più grande dello spazio previsto.
    TooBig,
}

impl From<XferError> for Error {
    fn from(e: XferError) -> Self {
        Error::Xfer(e)
    }
}
impl From<desc::Error> for Error {
    fn from(e: desc::Error) -> Self {
        Error::Desc(e)
    }
}

/// Riassunto di una configurazione non scelta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OtherConfig {
    pub index: u8,
    pub value: u8,
    pub ifaces: u8,
    pub total: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    pub b: [u8; STR_MAX],
    pub n: u8,
}

impl Text {
    const EMPTY: Text = Text { b: [0; STR_MAX], n: 0 };
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n as usize]).unwrap_or("?")
    }
}

/// Tutto ciò che il dispositivo dice di sé, senza averlo cambiato.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub dev: Device,
    /// Configurazione 0 completa (la prima, quella che si attiva).
    pub cfg: [u8; CFG_MAX],
    pub cfg_len: usize,
    pub others: [OtherConfig; MAX_CONFIGS],
    pub n_others: u8,
    pub lang: u16,
    pub manufacturer: Text,
    pub product: Text,
    pub serial: Text,
    pub bos: Option<Bos>,
    /// GET_STATUS del device: bit 0 alimentato da sé, bit 1 remote wakeup attivo.
    pub status: Option<u16>,
    /// Richieste bloccate dalla regola (deve restare 0).
    pub refused: u32,
}

impl Found {
    pub fn config(&self) -> Result<Config, desc::Error> {
        desc::parse_config(&self.cfg[..self.cfg_len])
    }
    pub fn others(&self) -> &[OtherConfig] {
        &self.others[..self.n_others as usize]
    }
}

fn string<P: Pipes>(p: &mut ReadOnly<P>, idx: u8, lang: u16) -> Text {
    let mut t = Text::EMPTY;
    if idx == 0 {
        return t;
    }
    let mut b = [0u8; 255];
    if let Ok(n) = p.control(setup::get_descriptor(desc::STRING, idx, lang, 255), &mut b) {
        if let Ok(k) = desc::parse_string(&b[..n], &mut t.b) {
            t.n = k as u8;
        }
    }
    t
}

/// Scoperta completa. L'indirizzo e il pacchetto massimo di EP0 li ha già sistemati la piattaforma.
pub fn discover<P: Pipes>(pipes: &mut P) -> Result<Found, Error> {
    let mut p = ReadOnly::new(pipes);
    let mut b = [0u8; 18];
    let n = p.control(setup::get_descriptor(desc::DEVICE, 0, 0, 18), &mut b)?;
    let (dev, complete) = desc::parse_device(&b[..n])?;
    if !complete {
        return Err(Error::Desc(desc::Error::Truncated));
    }
    let mut f = Found {
        dev,
        cfg: [0; CFG_MAX],
        cfg_len: 0,
        others: [OtherConfig::default(); MAX_CONFIGS],
        n_others: 0,
        lang: 0,
        manufacturer: Text::EMPTY,
        product: Text::EMPTY,
        serial: Text::EMPTY,
        bos: None,
        status: None,
        refused: 0,
    };
    // Configurazioni: prima l'intestazione (9 byte), poi tutto. La 0 si tiene intera.
    for idx in 0..dev.configs.min(MAX_CONFIGS as u8 + 1) {
        let mut h = [0u8; 9];
        let k = p.control(setup::get_descriptor(desc::CONFIGURATION, idx, 0, 9), &mut h)?;
        if k < 9 || h[1] != desc::CONFIGURATION {
            return Err(Error::Desc(desc::Error::BadType));
        }
        let total = u16::from_le_bytes([h[2], h[3]]);
        if idx == 0 {
            if total as usize > CFG_MAX {
                return Err(Error::TooBig);
            }
            let k = p.control(setup::get_descriptor(desc::CONFIGURATION, 0, 0, total), &mut f.cfg[..total as usize])?;
            f.cfg_len = k;
            desc::parse_config(&f.cfg[..k])?; // fail closed subito se non si legge
        } else if (f.n_others as usize) < MAX_CONFIGS {
            f.others[f.n_others as usize] = OtherConfig { index: idx, value: h[5], ifaces: h[4], total };
            f.n_others += 1;
        }
    }
    if dev.i_manufacturer | dev.i_product | dev.i_serial != 0 {
        let mut l = [0u8; 4];
        if let Ok(k) = p.control(setup::get_descriptor(desc::STRING, 0, 0, 4), &mut l) {
            f.lang = desc::first_lang(&l[..k]).unwrap_or(0x0409);
        }
        f.manufacturer = string(&mut p, dev.i_manufacturer, f.lang);
        f.product = string(&mut p, dev.i_product, f.lang);
        f.serial = string(&mut p, dev.i_serial, f.lang);
    }
    if dev.usb >= 0x0201 {
        let mut h = [0u8; 5];
        if let Ok(5) = p.control(setup::get_descriptor(desc::BOS, 0, 0, 5), &mut h) {
            if let Ok(total) = desc::bos_total(&h) {
                let mut all = [0u8; 256];
                let t = (total as usize).min(all.len());
                if let Ok(k) = p.control(setup::get_descriptor(desc::BOS, 0, 0, t as u16), &mut all[..t]) {
                    f.bos = desc::parse_bos(&all[..k]).ok();
                }
            }
        }
    }
    let mut s = [0u8; 2];
    if let Ok(2) = p.control(setup::get_status_device(), &mut s) {
        f.status = Some(u16::from_le_bytes(s));
    }
    f.refused = p.refused;
    Ok(f)
}
