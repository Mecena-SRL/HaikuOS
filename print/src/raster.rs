//! PWG Raster (PWG 5102.4) e Apple Raster (URF), con la compressione a corse di entrambi.
//!
//! Compressione (PWG 5102.4 §4.3.1.2, uguale in URF): per ogni gruppo di righe uguali
//! un byte "ripeti la riga n+1 volte", poi per i pixel:
//! - `0..=127`: il pixel che segue si ripete n+1 volte;
//! - `129..=255`: seguono 257-n pixel letterali (da 2 a 128);
//! - `128`: il resto della riga è bianco (solo in lettura, non lo generiamo).
//!
//! Sotto gli 8 bit per pixel l'unità è il byte.

use crate::ipp::RasterType;
use crate::{Error, Out};

pub const PWG_SYNC: &[u8; 4] = b"RaS2";
pub const PWG_HEADER_LEN: usize = 1796;
pub const URF_MAGIC: &[u8; 8] = b"UNIRAST\0";
pub const URF_HEADER_LEN: usize = 32;

/// Descrizione di una pagina raster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub kind: RasterType,
    pub duplex: bool,
    pub copies: u32,
    pub total_pages: u32,
}

impl Page {
    pub fn bits_per_pixel(&self) -> u32 {
        match self.kind {
            RasterType::Black1 => 1,
            RasterType::Sgray8 => 8,
            RasterType::Srgb8 => 24,
        }
    }
    pub fn bytes_per_line(&self) -> u32 {
        (self.width * self.bits_per_pixel()).div_ceil(8)
    }
    /// Unità della compressione: un pixel, o un byte sotto gli 8 bit.
    pub fn unit(&self) -> usize {
        (self.bits_per_pixel() as usize / 8).max(1)
    }
    /// Pagina A4 (210 x 297 mm) alla risoluzione data.
    pub fn a4(dpi: u32, kind: RasterType) -> Page {
        Page { width: 8268 * dpi / 1000, height: 11693 * dpi / 1000, dpi, kind, duplex: false, copies: 1, total_pages: 1 }
    }
    /// Il bianco: 0xFF per grigio e sRGB, 0x00 per black_1 (1 = nero).
    pub fn white(&self) -> u8 {
        if self.kind == RasterType::Black1 {
            0
        } else {
            0xFF
        }
    }
}

fn put_u32(h: &mut [u8], off: usize, v: u32) {
    h[off..off + 4].copy_from_slice(&v.to_be_bytes());
}

fn put_str(h: &mut [u8], off: usize, s: &str) {
    let n = s.len().min(63);
    h[off..off + n].copy_from_slice(&s.as_bytes()[..n]);
}

/// Intestazione di pagina PWG (1796 byte, big-endian). Offset da PWG 5102.4 §4.3,
/// identici a `cups_page_header2_t` di CUPS. **Da verificare** su una stampante reale.
pub fn pwg_header(p: &Page) -> [u8; PWG_HEADER_LEN] {
    let mut h = [0u8; PWG_HEADER_LEN];
    put_str(&mut h, 0, "PwgRaster");
    put_u32(&mut h, 272, p.duplex as u32); // Duplex
    put_u32(&mut h, 276, p.dpi); // HWResolution x
    put_u32(&mut h, 280, p.dpi); // HWResolution y
    put_u32(&mut h, 340, p.copies.max(1)); // NumCopies
    put_u32(&mut h, 352, p.width * 72 / p.dpi.max(1)); // PageSize in punti
    put_u32(&mut h, 356, p.height * 72 / p.dpi.max(1));
    put_u32(&mut h, 372, p.width);
    put_u32(&mut h, 376, p.height);
    let (bpc, cs, nc) = match p.kind {
        RasterType::Black1 => (1, 3, 1),  // Black
        RasterType::Sgray8 => (8, 18, 1), // sGray
        RasterType::Srgb8 => (8, 19, 3),  // sRGB
    };
    put_u32(&mut h, 384, bpc);
    put_u32(&mut h, 388, p.bits_per_pixel());
    put_u32(&mut h, 392, p.bytes_per_line());
    put_u32(&mut h, 396, 0); // ColorOrder: chunky
    put_u32(&mut h, 400, cs);
    put_u32(&mut h, 420, nc);
    put_u32(&mut h, 452, p.total_pages);
    put_u32(&mut h, 456, 1); // CrossFeedTransform
    put_u32(&mut h, 460, 1); // FeedTransform
    put_u32(&mut h, 472, p.width); // ImageBoxRight
    put_u32(&mut h, 476, p.height); // ImageBoxBottom
    if (p.width, p.height) == (Page::a4(p.dpi, p.kind).width, Page::a4(p.dpi, p.kind).height) {
        put_str(&mut h, 1732, crate::ipp::MEDIA_A4); // PageSizeName
    }
    h
}

/// Legge di nuovo le voci essenziali di un'intestazione PWG.
pub fn pwg_header_parse(h: &[u8]) -> Result<Page, Error> {
    if h.len() < PWG_HEADER_LEN || &h[..10] != b"PwgRaster\0" {
        return Err(Error::Malformed);
    }
    let g = |o: usize| u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let kind = match (g(400), g(388)) {
        (3, 1) => RasterType::Black1,
        (18, 8) => RasterType::Sgray8,
        (19, 24) => RasterType::Srgb8,
        _ => return Err(Error::Range),
    };
    Ok(Page { width: g(372), height: g(376), dpi: g(276), kind, duplex: g(272) != 0, copies: g(340), total_pages: g(452) })
}

/// Intestazione di file URF: magia e numero di pagine.
pub fn urf_file_header(out: &mut Out, pages: u32) -> Result<(), Error> {
    out.bytes(URF_MAGIC)?;
    out.u32be(pages)
}

/// Intestazione di pagina URF (32 byte). Layout come nel codice di CUPS (`raster-stream.c`):
/// bpp, spazio colore (0 = sGray, 1 = sRGB), duplex (1 = no), qualità, larghezza, altezza, dpi.
/// **Da verificare**: URF non ha una specifica pubblica ufficiale.
pub fn urf_page_header(p: &Page) -> Result<[u8; URF_HEADER_LEN], Error> {
    let mut h = [0u8; URF_HEADER_LEN];
    let (bpp, cs) = match p.kind {
        RasterType::Sgray8 => (8, 0),
        RasterType::Srgb8 => (24, 1),
        RasterType::Black1 => return Err(Error::Range),
    };
    h[0] = bpp;
    h[1] = cs;
    h[2] = if p.duplex { 3 } else { 1 };
    h[3] = 4; // qualità normale (IPP print-quality 4)
    put_u32(&mut h, 12, p.width);
    put_u32(&mut h, 16, p.height);
    put_u32(&mut h, 20, p.dpi);
    Ok(h)
}

/// Comprime una riga. `unit` = byte per pixel (1 sotto gli 8 bit).
pub fn encode_line(line: &[u8], unit: usize, out: &mut Out) -> Result<(), Error> {
    if unit == 0 || line.len() % unit != 0 {
        return Err(Error::Range);
    }
    let px = |i: usize| &line[i * unit..(i + 1) * unit];
    let n = line.len() / unit;
    let mut i = 0;
    while i < n {
        // Corsa di pixel uguali.
        let mut run = 1;
        while i + run < n && run < 128 && px(i + run) == px(i) {
            run += 1;
        }
        if run >= 2 || i + 1 == n {
            out.u8((run - 1) as u8)?;
            out.bytes(px(i))?;
            i += run;
            continue;
        }
        // Letterali: fino al prossimo paio di pixel uguali.
        let mut lit = 1;
        while i + lit < n && lit < 128 && !(i + lit + 1 < n && px(i + lit) == px(i + lit + 1)) {
            lit += 1;
        }
        if lit == 1 {
            out.u8(0)?;
        } else {
            out.u8((257 - lit) as u8)?;
        }
        out.bytes(&line[i * unit..(i + lit) * unit])?;
        i += lit;
    }
    Ok(())
}

/// Comprime una pagina intera (`data` = righe senza spazi tra loro).
pub fn encode_page(p: &Page, data: &[u8], out: &mut Out) -> Result<(), Error> {
    let bpl = p.bytes_per_line() as usize;
    if data.len() != bpl * p.height as usize {
        return Err(Error::Range);
    }
    let mut y = 0;
    let h = p.height as usize;
    while y < h {
        let line = &data[y * bpl..(y + 1) * bpl];
        let mut rep = 1;
        while y + rep < h && rep < 256 && &data[(y + rep) * bpl..(y + rep + 1) * bpl] == line {
            rep += 1;
        }
        out.u8((rep - 1) as u8)?;
        encode_line(line, p.unit(), out)?;
        y += rep;
    }
    Ok(())
}

/// Decompressione: serve ai test e a verificare ciò che si spedisce. Quanti byte di `src` prende la pagina.
pub fn decode_page(p: &Page, mut src: &[u8], dst: &mut [u8]) -> Result<usize, Error> {
    let tutti = src.len();
    let bpl = p.bytes_per_line() as usize;
    let unit = p.unit();
    let h = p.height as usize;
    if dst.len() < bpl * h {
        return Err(Error::Full);
    }
    let mut take = |n: usize| -> Result<&[u8], Error> {
        if src.len() < n {
            return Err(Error::Malformed);
        }
        let (a, b) = src.split_at(n);
        src = b;
        Ok(a)
    };
    let mut y = 0;
    while y < h {
        let rep = take(1)?[0] as usize + 1;
        let start = y * bpl;
        let mut x = 0;
        while x < bpl {
            let c = take(1)?[0];
            match c {
                0..=127 => {
                    let v = take(unit)?;
                    for _ in 0..=c {
                        if x + unit > bpl {
                            return Err(Error::Malformed);
                        }
                        dst[start + x..start + x + unit].copy_from_slice(v);
                        x += unit;
                    }
                }
                128 => {
                    dst[start + x..start + bpl].fill(p.white());
                    x = bpl;
                }
                _ => {
                    let n = (257 - c as usize) * unit;
                    if x + n > bpl {
                        return Err(Error::Malformed);
                    }
                    dst[start + x..start + x + n].copy_from_slice(take(n)?);
                    x += n;
                }
            }
        }
        for r in 1..rep {
            if y + r >= h {
                return Err(Error::Malformed);
            }
            dst.copy_within(start..start + bpl, start + r * bpl);
        }
        y += rep;
    }
    Ok(tutti - src.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(p: &Page, data: &[u8]) -> usize {
        let mut buf = vec![0u8; data.len() * 2 + 64];
        let mut out = Out::new(&mut buf);
        encode_page(p, data, &mut out).unwrap();
        let n = out.len();
        let mut back = vec![0u8; data.len()];
        decode_page(p, &buf[..n], &mut back).unwrap();
        assert_eq!(back, data);
        n
    }

    #[test]
    fn riga_esempio_della_specifica() {
        // Grigio 8 bit: 4 pixel bianchi, poi 3 diversi, poi 1 nero.
        let line = [255, 255, 255, 255, 1, 2, 3, 0];
        let mut buf = [0u8; 32];
        let mut out = Out::new(&mut buf);
        encode_line(&line, 1, &mut out).unwrap();
        let n = out.len();
        // 0x03 FF = 4 volte FF; 0xFD 01 02 03 00 = 4 letterali (l'ultimo pixel entra nei letterali).
        assert_eq!(&buf[..n], &[0x03, 0xFF, 0xFD, 1, 2, 3, 0]);
    }

    #[test]
    fn pagina_srgb_con_righe_ripetute() {
        let p = Page { width: 300, height: 40, dpi: 300, kind: RasterType::Srgb8, duplex: false, copies: 1, total_pages: 1 };
        let mut data = vec![0xFFu8; 300 * 3 * 40];
        // Una banda colorata con rumore sulle righe 10..20.
        for y in 10..20 {
            for x in 0..300 {
                let o = (y * 300 + x) * 3;
                data[o] = (x * 7 + y) as u8;
                data[o + 1] = 0x20;
                data[o + 2] = (x / 3) as u8;
            }
        }
        let n = roundtrip(&p, &data);
        assert!(n < data.len() / 3, "compressione inefficace: {n}");
    }

    #[test]
    fn corse_lunghe_e_letterali_lunghi() {
        let p = Page { width: 1000, height: 3, dpi: 600, kind: RasterType::Sgray8, duplex: false, copies: 1, total_pages: 1 };
        let mut data = vec![0u8; 3000];
        for (i, b) in data[1000..2000].iter_mut().enumerate() {
            *b = (i % 251) as u8; // nessun pixel uguale al vicino
        }
        roundtrip(&p, &data);
    }

    #[test]
    fn bianco_e_nero_un_bit() {
        let p = Page { width: 20, height: 2, dpi: 300, kind: RasterType::Black1, duplex: false, copies: 1, total_pages: 1 };
        assert_eq!(p.bytes_per_line(), 3);
        roundtrip(&p, &[0xF0, 0x0F, 0x80, 0, 0, 0]);
    }

    #[test]
    fn codice_128_riempie_di_bianco() {
        let p = Page { width: 4, height: 1, dpi: 300, kind: RasterType::Sgray8, duplex: false, copies: 1, total_pages: 1 };
        let mut dst = [0u8; 4];
        decode_page(&p, &[0, 0, 0x10, 128], &mut dst).unwrap();
        assert_eq!(dst, [0x10, 0xFF, 0xFF, 0xFF]);
        assert_eq!(decode_page(&p, &[0, 5, 0x10], &mut dst), Err(Error::Malformed));
    }

    #[test]
    fn intestazione_pwg() {
        let p = Page::a4(300, RasterType::Sgray8);
        assert_eq!((p.width, p.height), (2480, 3507));
        let h = pwg_header(&p);
        assert_eq!(&h[372..376], &2480u32.to_be_bytes());
        assert_eq!(&h[392..396], &2480u32.to_be_bytes());
        // A4 in punti: 595 x 841 (arrotondato per difetto).
        assert_eq!(&h[352..356], &595u32.to_be_bytes());
        assert_eq!(pwg_header_parse(&h).unwrap(), p);
    }

    #[test]
    fn intestazioni_urf() {
        let mut buf = [0u8; 12];
        let mut out = Out::new(&mut buf);
        urf_file_header(&mut out, 2).unwrap();
        assert_eq!(&buf, b"UNIRAST\0\0\0\0\x02");
        let h = urf_page_header(&Page::a4(600, RasterType::Srgb8)).unwrap();
        assert_eq!((h[0], h[1], h[2]), (24, 1, 1));
        assert_eq!(&h[20..24], &600u32.to_be_bytes());
        assert!(urf_page_header(&Page::a4(600, RasterType::Black1)).is_err());
    }
}
