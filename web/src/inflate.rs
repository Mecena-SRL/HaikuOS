//! Decompressione DEFLATE (RFC 1951) con involucri zlib (RFC 1950) e gzip (RFC 1952).
//! Decodifica Huffman canonica alla maniera di `puff.c` di zlib: lenta ma piccola e leggibile.
//! Controlla CRC-32 (gzip) e Adler-32 (zlib). Limite di output per difendersi dalle "zip bomb".

use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateError {
    /// Dati finiti prima del blocco finale.
    Truncated,
    BadBlockType,
    StoredLengthMismatch,
    BadHuffmanTable,
    BadSymbol,
    /// Distanza oltre l'inizio dell'output.
    BadDistance,
    BadHeader,
    Checksum,
    /// L'output supera il limite richiesto.
    TooLarge,
}

type R<T> = Result<T, InflateError>;

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, bit: 0, nbits: 0 }
    }

    fn need(&mut self, n: u32) -> R<u32> {
        let mut v = self.bit;
        while self.nbits < n {
            let b = *self.data.get(self.pos).ok_or(InflateError::Truncated)?;
            self.pos += 1;
            v |= (b as u32) << self.nbits;
            self.nbits += 8;
        }
        self.bit = if n == 32 { 0 } else { v >> n };
        self.nbits -= n;
        Ok(if n == 32 { v } else { v & ((1 << n) - 1) })
    }

    fn align(&mut self) {
        self.bit = 0;
        self.nbits = 0;
    }
}

const MAXBITS: usize = 15;

struct Huffman {
    count: [u16; MAXBITS + 1],
    symbol: Vec<u16>,
}

impl Huffman {
    /// Costruisce la tabella dalle lunghezze. Ammette codici incompleti solo se c'è un solo simbolo.
    fn new(lengths: &[u8]) -> R<Self> {
        Self::build(lengths, false)
    }

    /// `fixed`: la tabella fissa delle distanze (30 codici su 32) è incompleta per definizione.
    fn build(lengths: &[u8], fixed: bool) -> R<Self> {
        let mut count = [0u16; MAXBITS + 1];
        for &l in lengths {
            count[l as usize] += 1;
        }
        if count[0] as usize == lengths.len() {
            return Ok(Self { count, symbol: Vec::new() });
        }
        let mut left: i32 = 1;
        for len in 1..=MAXBITS {
            left <<= 1;
            left -= count[len] as i32;
            if left < 0 {
                return Err(InflateError::BadHuffmanTable);
            }
        }
        let mut offs = [0u16; MAXBITS + 1];
        for len in 1..MAXBITS {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = alloc::vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        // Incompleto con più di un codice: vietato tranne il caso del singolo codice di distanza.
        let codes: u16 = count[1..].iter().sum();
        if left > 0 && codes > 1 && !fixed {
            return Err(InflateError::BadHuffmanTable);
        }
        Ok(Self { count, symbol })
    }

    fn decode(&self, b: &mut Bits) -> R<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAXBITS {
            code |= b.need(1)? as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok(self.symbol[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(InflateError::BadSymbol)
    }
}

const LBASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097,
    6145, 8193, 12289, 16385, 24577,
];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn codes(b: &mut Bits, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman, limit: usize) -> R<()> {
    loop {
        let sym = lit.decode(b)?;
        if sym < 256 {
            if out.len() >= limit {
                return Err(InflateError::TooLarge);
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let s = (sym - 257) as usize;
            if s >= 29 {
                return Err(InflateError::BadSymbol);
            }
            let len = LBASE[s] as usize + b.need(LEXT[s] as u32)? as usize;
            let ds = dist.decode(b)? as usize;
            if ds >= 30 {
                return Err(InflateError::BadSymbol);
            }
            let d = DBASE[ds] as usize + b.need(DEXT[ds] as u32)? as usize;
            if d > out.len() {
                return Err(InflateError::BadDistance);
            }
            if out.len() + len > limit {
                return Err(InflateError::TooLarge);
            }
            let start = out.len() - d;
            for i in 0..len {
                let byte = out[start + i];
                out.push(byte);
            }
        }
    }
}

fn fixed_tables() -> R<(Huffman, Huffman)> {
    let mut l = [0u8; 288];
    l[..144].fill(8);
    l[144..256].fill(9);
    l[256..280].fill(7);
    l[280..].fill(8);
    Ok((Huffman::new(&l)?, Huffman::build(&[5u8; 30], true)?))
}

fn dynamic_tables(b: &mut Bits) -> R<(Huffman, Huffman)> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nlen = b.need(5)? as usize + 257;
    let ndist = b.need(5)? as usize + 1;
    let ncode = b.need(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(InflateError::BadHuffmanTable);
    }
    let mut cl = [0u8; 19];
    for &o in ORDER.iter().take(ncode) {
        cl[o] = b.need(3)? as u8;
    }
    let lencode = Huffman::new(&cl)?;
    let mut lengths = [0u8; 316];
    let mut i = 0;
    while i < nlen + ndist {
        let sym = lencode.decode(b)?;
        if sym < 16 {
            lengths[i] = sym as u8;
            i += 1;
        } else {
            let (val, rep) = match sym {
                16 => {
                    if i == 0 {
                        return Err(InflateError::BadHuffmanTable);
                    }
                    (lengths[i - 1], 3 + b.need(2)?)
                }
                17 => (0, 3 + b.need(3)?),
                _ => (0, 11 + b.need(7)?),
            };
            if i + rep as usize > nlen + ndist {
                return Err(InflateError::BadHuffmanTable);
            }
            for _ in 0..rep {
                lengths[i] = val;
                i += 1;
            }
        }
    }
    if lengths[256] == 0 {
        return Err(InflateError::BadHuffmanTable);
    }
    Ok((Huffman::new(&lengths[..nlen])?, Huffman::new(&lengths[nlen..nlen + ndist])?))
}

/// DEFLATE grezzo. Restituisce l'output e i byte di input consumati.
pub fn inflate_raw(data: &[u8], limit: usize) -> R<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    let n = inflate_dopo(&mut out, data, limit)?;
    Ok((out, n))
}
/// Lo stesso, in coda a `out`, che può richiamare quello che c'è già (gli archivi `.cab`): `limit` è la lunghezza finale.
pub fn inflate_dopo(out: &mut Vec<u8>, data: &[u8], limit: usize) -> R<usize> {
    let mut b = Bits::new(data);
    loop {
        let last = b.need(1)?;
        match b.need(2)? {
            0 => {
                b.align();
                let d = b.data;
                let p = b.pos;
                if p + 4 > d.len() {
                    return Err(InflateError::Truncated);
                }
                let len = u16::from_le_bytes([d[p], d[p + 1]]) as usize;
                let nlen = u16::from_le_bytes([d[p + 2], d[p + 3]]) as usize;
                if len != !nlen & 0xffff {
                    return Err(InflateError::StoredLengthMismatch);
                }
                if p + 4 + len > d.len() {
                    return Err(InflateError::Truncated);
                }
                if out.len() + len > limit {
                    return Err(InflateError::TooLarge);
                }
                out.extend_from_slice(&d[p + 4..p + 4 + len]);
                b.pos = p + 4 + len;
            }
            1 => {
                let (l, d) = fixed_tables()?;
                codes(&mut b, out, &l, &d, limit)?;
            }
            2 => {
                let (l, d) = dynamic_tables(&mut b)?;
                codes(&mut b, out, &l, &d, limit)?;
            }
            _ => return Err(InflateError::BadBlockType),
        }
        if last == 1 {
            return Ok(b.pos);
        }
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &byte in data {
        c ^= byte as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// zlib (RFC 1950): intestazione CMF/FLG, DEFLATE, Adler-32 finale.
pub fn zlib_decompress(data: &[u8], limit: usize) -> R<Vec<u8>> {
    if data.len() < 6 {
        return Err(InflateError::Truncated);
    }
    let (cmf, flg) = (data[0], data[1]);
    if cmf & 0x0f != 8 || (cmf as u16 * 256 + flg as u16) % 31 != 0 || flg & 0x20 != 0 {
        return Err(InflateError::BadHeader);
    }
    let (out, used) = inflate_raw(&data[2..], limit)?;
    let t = 2 + used;
    let want = data.get(t..t + 4).ok_or(InflateError::Truncated)?;
    if u32::from_be_bytes([want[0], want[1], want[2], want[3]]) != adler32(&out) {
        return Err(InflateError::Checksum);
    }
    Ok(out)
}

/// gzip (RFC 1952): un solo membro, campi opzionali saltati, CRC-32 e ISIZE controllati.
pub fn gzip_decompress(data: &[u8], limit: usize) -> R<Vec<u8>> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err(InflateError::BadHeader);
    }
    let flg = data[3];
    let mut p = 10;
    if flg & 4 != 0 {
        let xlen = u16::from_le_bytes([data[p], *data.get(p + 1).ok_or(InflateError::Truncated)?]) as usize;
        p += 2 + xlen;
    }
    for bit in [8u8, 16] {
        if flg & bit != 0 {
            while *data.get(p).ok_or(InflateError::Truncated)? != 0 {
                p += 1;
            }
            p += 1;
        }
    }
    if flg & 2 != 0 {
        p += 2;
    }
    let body = data.get(p..).ok_or(InflateError::Truncated)?;
    // La misura finale è dichiarata in coda: prenotarla evita di raddoppiare la memoria strada facendo.
    // Non ci si fida oltre 16 volte i byte arrivati.
    let size = data[data.len() - 4..].iter().rev().fold(0usize, |n, &b| n << 8 | b as usize);
    let mut out = Vec::with_capacity(size.min(limit).min(body.len().saturating_mul(16)));
    let used = inflate_dopo(&mut out, body, limit)?;
    let t = body.get(used..used + 8).ok_or(InflateError::Truncated)?;
    let crc = u32::from_le_bytes([t[0], t[1], t[2], t[3]]);
    let isize = u32::from_le_bytes([t[4], t[5], t[6], t[7]]);
    if crc != crc32(&out) || isize != out.len() as u32 {
        return Err(InflateError::Checksum);
    }
    Ok(out)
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
        assert_eq!(inflate_raw(&d, LIM).unwrap().0, b"hello");
        let bad = [0x01, 0x05, 0x00, 0x00, 0x00, b'h'];
        assert_eq!(inflate_raw(&bad, LIM), Err(InflateError::StoredLengthMismatch));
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
        assert_eq!(zlib_decompress(&broken, LIM), Err(InflateError::Checksum));
    }

    #[test]
    fn gzip_member_and_limit() {
        // gzip.compress(b"ciao ciao ciao ciao ciao\n", mtime=0) di Python.
        let d = [
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0x4b, 0xce, 0x4c, 0xcc, 0x57, 0x48, 0xc6,
            0x24, 0xb8, 0x00, 0x0e, 0x23, 0x92, 0x57, 0x19, 0x00, 0x00, 0x00,
        ];
        assert_eq!(gzip_decompress(&d, LIM).unwrap(), b"ciao ciao ciao ciao ciao\n");
        assert_eq!(gzip_decompress(&d, 10), Err(InflateError::TooLarge));
        assert_eq!(gzip_decompress(&d[..20], LIM), Err(InflateError::Truncated));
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
        assert_eq!(inflate_raw(&[0x07], LIM), Err(InflateError::BadBlockType));
        assert!(inflate_raw(&[], LIM).is_err());
        // Distanza oltre l'inizio: blocco fisso con match iniziale.
        assert!(inflate_raw(&[0x03, 0x02, 0x00], LIM).is_err());
        for n in 0..=255u8 {
            let _ = inflate_raw(&[n, n.wrapping_mul(7), 0x55, n], LIM);
        }
    }
}
