//! DEFLATE (RFC 1951) con gli involucri zlib (RFC 1950) e gzip (RFC 1952). I bit li legge `prisma::image::zlib`, lo stesso
//! delle immagini; qui stanno il gzip e gli errori per chi legge dalla rete. Ogni lettura ha un tetto: niente «zip bomb».

use alloc::vec::Vec;
use prisma::{image::zlib, Error};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateError {
    /// Dati finiti prima della fine del flusso.
    Truncated,
    BadHeader,
    /// Flusso rovinato, o somma di controllo sbagliata.
    Corrupt,
    /// L'output supera il limite richiesto.
    TooLarge,
}

type R<T> = Result<T, InflateError>;

impl From<Error> for InflateError {
    fn from(e: Error) -> InflateError {
        match e {
            Error::Eof => InflateError::Truncated,
            Error::Format => InflateError::BadHeader,
            Error::Corrupt => InflateError::Corrupt,
            Error::Unsupported => InflateError::TooLarge,
        }
    }
}

/// DEFLATE grezzo. Restituisce l'output e i byte di input consumati.
pub fn inflate_raw(data: &[u8], limit: usize) -> R<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    let n = inflate_dopo(&mut out, data, limit)?;
    Ok((out, n))
}

/// Lo stesso, in coda a `out`, che può richiamare quello che c'è già (gli archivi `.cab`): `limit` è la lunghezza finale.
pub fn inflate_dopo(out: &mut Vec<u8>, data: &[u8], limit: usize) -> R<usize> {
    Ok(zlib::inflate_after(out, data, limit)?)
}

pub fn crc32(data: &[u8]) -> u32 {
    zlib::crc32(0, data)
}

pub fn adler32(data: &[u8]) -> u32 {
    zlib::adler32(1, data)
}

/// zlib: intestazione, DEFLATE, Adler-32 finale.
pub fn zlib_decompress(data: &[u8], limit: usize) -> R<Vec<u8>> {
    Ok(zlib::decompress(data, limit)?)
}

/// gzip: uno o più pezzi in fila, ognuno coi suoi campi opzionali (saltati), il CRC-32 e la misura (controllati).
pub fn gzip_decompress(data: &[u8], limit: usize) -> R<Vec<u8>> {
    let word = |b: &[u8]| b.iter().rev().fold(0, |n, &b| n << 8 | b as u32);
    // La misura finale è dichiarata in coda: prenotarla evita di raddoppiare la memoria strada facendo.
    // Non ci si fida oltre 16 volte i byte arrivati.
    let size = word(&data[data.len().saturating_sub(4)..]) as usize;
    let mut out = Vec::with_capacity(size.min(limit).min(data.len().saturating_mul(16)));
    let mut b = data;
    loop {
        if b.len() < 18 || !b.starts_with(&[0x1f, 0x8b, 8]) {
            return Err(InflateError::BadHeader);
        }
        let (flags, mut p) = (b[3], 10);
        if flags & 4 != 0 {
            p += 2 + word(&b[p..p + 2]) as usize;
        }
        for bit in [8, 16] {
            if flags & bit != 0 {
                let name = b.get(p..).ok_or(InflateError::Truncated)?;
                p += 1 + name.iter().position(|c| *c == 0).ok_or(InflateError::Truncated)?;
            }
        }
        if flags & 2 != 0 {
            p += 2;
        }
        b = b.get(p..).ok_or(InflateError::Truncated)?;
        let from = out.len();
        let used = inflate_dopo(&mut out, b, limit)?;
        let sums = b.get(used..used + 8).ok_or(InflateError::Truncated)?;
        if word(&sums[..4]) != crc32(&out[from..]) || word(&sums[4..]) != (out.len() - from) as u32 {
            return Err(InflateError::Corrupt);
        }
        b = &b[used + 8..];
        if !b.starts_with(&[0x1f, 0x8b]) {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIM: usize = 1 << 20;

    #[test]
    fn checksums_known_values() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn stored_block() {
        // BFINAL=1, BTYPE=00, LEN=5, NLEN=!5, "hello".
        let d = [0x01, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o'];
        assert_eq!(inflate_raw(&d, LIM).unwrap(), (b"hello".to_vec(), d.len()));
        assert_eq!(inflate_raw(&d, 4), Err(InflateError::TooLarge));
        assert_eq!(inflate_raw(&[0x01, 0x05, 0x00, 0x00, 0x00, b'h'], LIM), Err(InflateError::Corrupt));
        // un altro pezzo può richiamare quello di prima: 3 byte da 5 indietro
        let mut out = b"hello".to_vec();
        assert_eq!(inflate_dopo(&mut out, &[0x03, 0x12, 0x00], LIM), Ok(3));
        assert_eq!(out, b"hellohel");
    }

    #[test]
    fn fixed_huffman_zlib() {
        // zlib.compress(b"hello hello hello hello") di Python.
        let d = [
            0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03, 0x08, 0xb1,
        ];
        assert_eq!(zlib_decompress(&d, LIM).unwrap(), b"hello hello hello hello");
        let mut broken = d;
        broken[15] ^= 1;
        assert_eq!(zlib_decompress(&broken, LIM), Err(InflateError::Corrupt));
    }

    #[test]
    fn gzip_members_and_limit() {
        // gzip.compress(b"ciao ciao ciao ciao ciao\n", mtime=0) di Python.
        let d = [
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x4b, 0xce, 0x4c, 0xcc, 0x57, 0x48, 0xc6,
            0x24, 0xb8, 0x00, 0x0e, 0x23, 0x92, 0x57, 0x19, 0x00, 0x00, 0x00,
        ];
        let want = &b"ciao ciao ciao ciao ciao\n"[..];
        assert_eq!(gzip_decompress(&d, LIM).unwrap(), want);
        assert_eq!(gzip_decompress(&[d, d].concat(), LIM).unwrap(), [want, want].concat());
        assert_eq!(gzip_decompress(&d, 10), Err(InflateError::TooLarge));
        assert_eq!(gzip_decompress(&d[..20], LIM), Err(InflateError::Truncated));
        // i campi opzionali: extra, nome, commento, controllo dell'intestazione
        let mut full = d.to_vec();
        full[3] = 0x1e;
        full.splice(10..10, *b"\x03\0abcnome\0nota\0??");
        assert_eq!(gzip_decompress(&full, LIM).unwrap(), want);
        assert_eq!(gzip_decompress(&full[..18], LIM), Err(InflateError::Truncated));
    }

    #[test]
    fn dynamic_huffman_blocks() {
        use std::format;
        let mut want = std::vec::Vec::new();
        for i in 0..200 {
            want.extend_from_slice(format!("riga {i}: il browser di HaikuOS impara a decomprimere\n").as_bytes());
        }
        let z = include_bytes!("../testdata/dyn.zlib");
        assert_eq!(z[2] & 6, 4, "il vettore deve usare un blocco dinamico");
        assert_eq!(zlib_decompress(z, LIM).unwrap(), want);
        assert_eq!(gzip_decompress(include_bytes!("../testdata/dyn.gz"), LIM).unwrap(), want);
    }

    #[test]
    fn errors_do_not_panic() {
        assert_eq!(inflate_raw(&[0x07], LIM), Err(InflateError::Corrupt));
        assert!(inflate_raw(&[], LIM).is_err() && gzip_decompress(&[], LIM).is_err());
        // Distanza oltre l'inizio: blocco fisso con match iniziale.
        assert!(inflate_raw(&[0x03, 0x02, 0x00], LIM).is_err());
        for n in 0..=255u8 {
            let _ = inflate_raw(&[n, n.wrapping_mul(7), 0x55, n], LIM);
        }
    }
}
