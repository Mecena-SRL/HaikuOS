//! Stampa senza driver (docs/peripheral-classes.md). Nessun I/O, nessuna allocazione.
//!
//! - [`ipp`]: codifica e decodifica IPP/2.0 (RFC 8010, RFC 8011) e lettura delle capacità.
//! - [`raster`]: PWG Raster (PWG 5102.4) e Apple Raster (URF) con compressione PackBits.
//! - [`usb`]: IPP-over-USB (classe 7, protocollo 4) e IEEE 1284 Device ID.
//! - [`http`]: richiesta POST e risposta HTTP/1.1 minime, quelle che servono a IPP.
//! - [`lang`]: PCL, PostScript, ZPL: solo riconoscimento e pochi comandi pubblici.
#![cfg_attr(not(test), no_std)]

pub mod http;
pub mod ipp;
pub mod lang;
pub mod raster;
pub mod usb;

/// Errori comuni a tutti i moduli.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Il buffer di uscita è pieno.
    Full,
    /// Dati in ingresso troncati o malformati.
    Malformed,
    /// Valore fuori dai limiti del formato (per esempio una stringa troppo lunga).
    Range,
}

/// Scrittore su una fetta di byte. Base comune di tutti i codificatori.
pub struct Out<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> Out<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    pub fn len(&self) -> usize {
        self.pos
    }
    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }
    pub fn bytes(&mut self, b: &[u8]) -> Result<(), Error> {
        let end = self.pos.checked_add(b.len()).ok_or(Error::Full)?;
        if end > self.buf.len() {
            return Err(Error::Full);
        }
        self.buf[self.pos..end].copy_from_slice(b);
        self.pos = end;
        Ok(())
    }
    pub fn u8(&mut self, v: u8) -> Result<(), Error> {
        self.bytes(&[v])
    }
    pub fn u16be(&mut self, v: u16) -> Result<(), Error> {
        self.bytes(&v.to_be_bytes())
    }
    pub fn u32be(&mut self, v: u32) -> Result<(), Error> {
        self.bytes(&v.to_be_bytes())
    }
    /// Numero decimale senza segno, in ASCII.
    pub fn dec(&mut self, mut v: u32) -> Result<(), Error> {
        let mut tmp = [0u8; 10];
        let mut i = tmp.len();
        loop {
            i -= 1;
            tmp[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.bytes(&tmp[i..])
    }
}
