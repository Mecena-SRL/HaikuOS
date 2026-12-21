//! Linguaggi di ripiego e stampanti industriali.
//!
//! - PCL e PostScript: solo riconoscimento dai primi byte (per esempio di un file già pronto).
//! - ZPL (etichette): pochi comandi documentati pubblicamente nel manuale di programmazione ZPL II.
//!   Tutto **da verificare** con una stampante vera.

use crate::{Error, Out};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detected {
    PostScript,
    Pdf,
    /// PCL con o senza intestazione PJL (Universal Exit Language).
    Pcl,
    PwgRaster,
    Urf,
    Zpl,
    Unknown,
}

/// Riconosce un documento dai primi byte.
pub fn detect(d: &[u8]) -> Detected {
    let uel = b"\x1b%-12345X";
    match d {
        _ if d.starts_with(b"%!PS") => Detected::PostScript,
        _ if d.starts_with(b"%PDF-") => Detected::Pdf,
        _ if d.starts_with(crate::raster::PWG_SYNC) => Detected::PwgRaster,
        _ if d.starts_with(crate::raster::URF_MAGIC) => Detected::Urf,
        _ if d.starts_with(uel) => {
            // Dopo l'UEL può seguire @PJL ENTER LANGUAGE=...; il resto si decide lì.
            let rest = &d[uel.len()..];
            if find(rest, b"LANGUAGE=POSTSCRIPT").is_some() {
                Detected::PostScript
            } else {
                Detected::Pcl
            }
        }
        _ if d.starts_with(b"\x1bE") => Detected::Pcl,
        _ if d.starts_with(b"^XA") || d.starts_with(b"~") => Detected::Zpl,
        _ => Detected::Unknown,
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// ZPL: `~HS`, stato della stampante (tre righe di risposta). Sola lettura.
pub fn zpl_host_status(out: &mut Out) -> Result<(), Error> {
    out.bytes(b"~HS")
}

/// ZPL: `~HI`, identificazione (modello, firmware, memoria). Sola lettura.
pub fn zpl_host_identification(out: &mut Out) -> Result<(), Error> {
    out.bytes(b"~HI")
}

/// ZPL: etichetta con una riga di testo in posizione (x, y) in punti, carattere scalabile 0.
/// Il testo non può contenere `^` o `~` (sono i prefissi dei comandi) né caratteri di controllo.
pub fn zpl_text_label(out: &mut Out, x: u32, y: u32, height: u32, text: &str) -> Result<(), Error> {
    if text.bytes().any(|b| b == b'^' || b == b'~' || b < 0x20) || height == 0 || height > 32000 {
        return Err(Error::Range);
    }
    out.bytes(b"^XA^FO")?;
    out.dec(x)?;
    out.u8(b',')?;
    out.dec(y)?;
    out.bytes(b"^A0N,")?;
    out.dec(height)?;
    out.u8(b',')?;
    out.dec(height)?;
    out.bytes(b"^FD")?;
    out.bytes(text.as_bytes())?;
    out.bytes(b"^FS^XZ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riconoscimento() {
        assert_eq!(detect(b"%!PS-Adobe-3.0\n"), Detected::PostScript);
        assert_eq!(detect(b"%PDF-1.7"), Detected::Pdf);
        assert_eq!(detect(b"\x1b%-12345X@PJL ENTER LANGUAGE=PCL\r\n"), Detected::Pcl);
        assert_eq!(detect(b"\x1b%-12345X@PJL ENTER LANGUAGE=POSTSCRIPT\r\n"), Detected::PostScript);
        assert_eq!(detect(b"\x1bE\x1b&l0O"), Detected::Pcl);
        assert_eq!(detect(b"RaS2...."), Detected::PwgRaster);
        assert_eq!(detect(b"^XA^FO0,0^XZ"), Detected::Zpl);
        assert_eq!(detect(b"ciao"), Detected::Unknown);
    }

    #[test]
    fn etichetta_zpl() {
        let mut buf = [0u8; 64];
        let mut out = Out::new(&mut buf);
        zpl_text_label(&mut out, 50, 100, 30, "HaikuOS").unwrap();
        let n = out.len();
        assert_eq!(&buf[..n], b"^XA^FO50,100^A0N,30,30^FDHaikuOS^FS^XZ");
        let mut out = Out::new(&mut buf);
        assert_eq!(zpl_text_label(&mut out, 0, 0, 30, "a^b"), Err(Error::Range));
        let mut out = Out::new(&mut buf);
        zpl_host_status(&mut out).unwrap();
        assert_eq!(out.len(), 3);
    }
}
