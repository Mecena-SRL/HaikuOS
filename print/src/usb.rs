//! Stampanti USB (classe 7). Due cose standard e di sola lettura:
//! - le interfacce IPP-over-USB (sottoclasse 1, protocollo 4; specifica USB-IF "IPP over USB" 1.0);
//! - l'IEEE 1284 Device ID (richiesta di classe GET_DEVICE_ID, USB Printer Class 1.1 §4.2.1).
//!
//! Descrittori e pacchetti SETUP vengono da `haiku-usb`. Il compositore guarda solo
//! l'impostazione alternativa 0; molte stampanti mettono IPP-over-USB nelle altre, che qui si leggono tutte.

use crate::{Error, Out};
use haiku_usb::desc;
use haiku_usb::setup::{self, Setup};

pub const CLASS_PRINTER: u8 = 0x07;
pub const SUBCLASS_PRINTER: u8 = 0x01;
pub const PROTO_UNIDIR: u8 = 0x01;
pub const PROTO_BIDIR: u8 = 0x02;
pub const PROTO_1284_4: u8 = 0x03;
pub const PROTO_IPP_USB: u8 = 0x04;

/// Un'interfaccia di stampa trovata nel descrittore di configurazione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrinterIface {
    pub number: u8,
    pub alt: u8,
    pub protocol: u8,
    /// Endpoint bulk (indirizzo), 0 se assente.
    pub bulk_in: u8,
    pub bulk_out: u8,
    /// I loro pacchetti (`wMaxPacketSize`).
    pub in_packet: u16,
    pub out_packet: u16,
}

/// Tutte le interfacce di stampa (ogni impostazione alternativa). Ritorna quante.
/// Un descrittore rotto è un errore: non si usa una lista a metà.
pub fn printer_ifaces(cfg: &[u8], out: &mut [PrinterIface]) -> Result<usize, Error> {
    let mut n = 0;
    let mut cur: Option<PrinterIface> = None;
    let mut flush = |c: Option<PrinterIface>, n: &mut usize| {
        if let Some(c) = c {
            if *n < out.len() {
                out[*n] = c;
                *n += 1;
            }
        }
    };
    for d in desc::iter(cfg) {
        let desc::Desc { kind, bytes: d } = d.map_err(|_| Error::Malformed)?;
        match kind {
            desc::INTERFACE if d.len() >= 9 => {
                flush(cur.take(), &mut n);
                if d[5] == CLASS_PRINTER && d[6] == SUBCLASS_PRINTER {
                    cur = Some(PrinterIface { number: d[2], alt: d[3], protocol: d[7], ..Default::default() });
                }
            }
            desc::ENDPOINT if d.len() >= 7 => {
                if let Some(c) = cur.as_mut() {
                    let size = u16::from_le_bytes([d[4], d[5]]) & 0x7FF;
                    if d[3] & 3 == 2 {
                        if d[2] & 0x80 != 0 {
                            (c.bulk_in, c.in_packet) = (d[2], size);
                        } else {
                            (c.bulk_out, c.out_packet) = (d[2], size);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    flush(cur, &mut n);
    Ok(n)
}

/// Interfacce IPP-over-USB utilizzabili. La specifica ne chiede almeno due:
/// una per le richieste e una per gli stati asincroni. **Da verificare** con stampanti vere.
pub fn ipp_usb(ifaces: &[PrinterIface]) -> impl Iterator<Item = &PrinterIface> {
    ifaces.iter().filter(|i| i.protocol == PROTO_IPP_USB && i.bulk_in != 0 && i.bulk_out != 0)
}

/// GET_DEVICE_ID. Richiesta di classe, sola lettura.
pub fn get_device_id(config_index: u8, iface: u8, alt: u8, len: u16) -> Setup {
    let w_index = ((iface as u16) << 8) | alt as u16;
    Setup::new(setup::IN | setup::CLASS | setup::INTERFACE, setup::PRN_GET_DEVICE_ID, config_index as u16, w_index, len)
}

/// Risposta di GET_DEVICE_ID: due byte big-endian di lunghezza (inclusi), poi il testo.
pub fn device_id_text(resp: &[u8]) -> Result<&[u8], Error> {
    if resp.len() < 2 {
        return Err(Error::Malformed);
    }
    let n = u16::from_be_bytes([resp[0], resp[1]]) as usize;
    if n < 2 || n > resp.len() {
        return Err(Error::Malformed);
    }
    Ok(&resp[2..n])
}

/// Linguaggi dichiarati nel campo CMD / COMMAND SET.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Pcl,
    PclXl,
    PostScript,
    Pdf,
    Urf,
    PwgRaster,
    Zpl,
    Epl,
    EscPos,
    Pjl,
}

impl Lang {
    fn from_token(t: &[u8]) -> Option<Lang> {
        let up = |s: &[u8]| t.eq_ignore_ascii_case(s);
        Some(match () {
            _ if up(b"PCL") || up(b"PCL5") || up(b"PCL5E") || up(b"PCL5C") || up(b"PCL3GUI") => Lang::Pcl,
            _ if up(b"PCLXL") || up(b"PCL6") => Lang::PclXl,
            _ if up(b"POSTSCRIPT") || up(b"PS") || up(b"BR-SCRIPT") => Lang::PostScript,
            _ if up(b"PDF") => Lang::Pdf,
            _ if up(b"URF") => Lang::Urf,
            _ if up(b"PWG") || up(b"PWGRASTER") || up(b"PWG_RASTER") => Lang::PwgRaster,
            _ if up(b"ZPL") || up(b"ZPL2") => Lang::Zpl,
            _ if up(b"EPL") || up(b"EPL2") => Lang::Epl,
            _ if up(b"ESC/POS") || up(b"ESCPOS") => Lang::EscPos,
            _ if up(b"PJL") => Lang::Pjl,
            _ => return None,
        })
    }
    const fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// IEEE 1284 Device ID: "MFG:HP;MDL:LaserJet;CMD:PCL,PJL,URF;CLS:PRINTER;".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceId<'a> {
    pub manufacturer: &'a [u8],
    pub model: &'a [u8],
    pub class: &'a [u8],
    langs: u16,
}

impl<'a> DeviceId<'a> {
    pub fn parse(text: &'a [u8]) -> DeviceId<'a> {
        let mut d = DeviceId::default();
        for field in text.split(|&b| b == b';') {
            let Some(colon) = field.iter().position(|&b| b == b':') else { continue };
            let key = trim(&field[..colon]);
            let val = trim(&field[colon + 1..]);
            let k = |s: &[u8]| key.eq_ignore_ascii_case(s);
            if k(b"MFG") || k(b"MANUFACTURER") {
                d.manufacturer = val;
            } else if k(b"MDL") || k(b"MODEL") {
                d.model = val;
            } else if k(b"CLS") || k(b"CLASS") {
                d.class = val;
            } else if k(b"CMD") || k(b"COMMAND SET") {
                for t in val.split(|&b| b == b',') {
                    if let Some(l) = Lang::from_token(trim(t)) {
                        d.langs |= l.bit();
                    }
                }
            }
        }
        d
    }
    pub fn has(&self, l: Lang) -> bool {
        self.langs & l.bit() != 0
    }
}

fn trim(s: &[u8]) -> &[u8] {
    let a = s.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(s.len());
    let b = s.iter().rposition(|b| !b.is_ascii_whitespace()).map_or(a, |p| p + 1);
    &s[a..b]
}

/// Scrive l'URI IPP da usare su IPP-over-USB. La specifica usa "localhost"; la porta e il
/// percorso "/ipp/print" sono una convenzione comune (ipp-usb di Linux). **Da verificare.**
pub fn ipp_usb_uri(out: &mut Out) -> Result<(), Error> {
    out.bytes(b"ipp://localhost/ipp/print")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Configurazione di una multifunzione: interfaccia 0 stampante bidirezionale classica,
    /// interfacce 1 e 2 IPP-over-USB, interfaccia 3 vendor (ignorata).
    fn config() -> Vec<u8> {
        let mut c = vec![9, 2, 0, 0, 4, 1, 0, 0xC0, 50];
        let iface = |n: u8, class: u8, proto: u8| vec![9, 4, n, 0, 2, class, if class == 7 { 1 } else { 0xFF }, proto, 0];
        let ep = |addr: u8| vec![7, 5, addr, 2, 0, 2, 0];
        for (n, class, proto) in [(0u8, 7u8, 2u8), (1, 7, 4), (2, 7, 4), (3, 0xFF, 0xFF)] {
            c.extend(iface(n, class, proto));
            c.extend(ep(0x81 + n));
            c.extend(ep(0x01 + n));
        }
        let total = c.len() as u16;
        c[2..4].copy_from_slice(&total.to_le_bytes());
        c
    }

    #[test]
    fn trova_ipp_over_usb() {
        let cfg = config();
        let mut out = [PrinterIface::default(); 8];
        let n = printer_ifaces(&cfg, &mut out).unwrap();
        assert_eq!(n, 3);
        assert_eq!(out[0].protocol, PROTO_BIDIR);
        let ipp: Vec<_> = ipp_usb(&out[..n]).map(|i| i.number).collect();
        assert_eq!(ipp, [1, 2]);
        assert_eq!((out[1].bulk_in, out[1].bulk_out), (0x82, 0x02));
    }

    #[test]
    fn descrittore_rotto_rifiutato() {
        let mut cfg = config();
        cfg[9] = 1; // lunghezza 1: non valida
        let mut out = [PrinterIface::default(); 8];
        assert_eq!(printer_ifaces(&cfg, &mut out), Err(Error::Malformed));
    }

    #[test]
    fn device_id() {
        let setup = get_device_id(0, 1, 0, 1024);
        assert_eq!(setup.to_bytes(), [0xA1, 0, 0, 0, 0, 1, 0, 4]);
        assert!(setup.discovery_safe(CLASS_PRINTER));
        let mut resp = vec![0, 0];
        resp.extend_from_slice(b"MFG:Esempio;MDL:Laser 100;CMD:PJL, PCL, PCLXL, URF;CLS:PRINTER;");
        let n = resp.len() as u16;
        resp[..2].copy_from_slice(&n.to_be_bytes());
        resp.extend_from_slice(&[0xEE; 8]); // spazzatura oltre la lunghezza
        let id = DeviceId::parse(device_id_text(&resp).unwrap());
        assert_eq!(id.manufacturer, b"Esempio");
        assert_eq!(id.model, b"Laser 100");
        assert!(id.has(Lang::Pcl) && id.has(Lang::PclXl) && id.has(Lang::Urf) && id.has(Lang::Pjl));
        assert!(!id.has(Lang::PostScript));
        assert_eq!(device_id_text(&[0, 99, 1]), Err(Error::Malformed));
    }

    #[test]
    fn device_id_etichettatrice() {
        let id = DeviceId::parse(b"MANUFACTURER:Zebra Technologies;COMMAND SET:ZPL;MODEL:ZTC GK420d;CLASS:PRINTER;");
        assert!(id.has(Lang::Zpl));
        assert_eq!(id.model, b"ZTC GK420d");
    }
}
