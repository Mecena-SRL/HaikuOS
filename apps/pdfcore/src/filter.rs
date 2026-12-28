//! Filtri dei flussi: Flate, LZW, ASCII85, ASCIIHex, RunLength, predittori. Più CCITT (le scansioni).
use crate::obj::{get, hex, Dict, File, MAX_STREAM};
use alloc::vec::Vec;

pub fn apply(f: &File, name: &[u8], p: Option<&Dict>, v: Vec<u8>) -> Option<Vec<u8>> {
    let int = |k: &str, d: i64| p.map(|p| f.key(p, k)).map_or(d, |o| if matches!(o, crate::obj::Obj::Null) { d } else { o.int() });
    Some(match name {
        b"FlateDecode" | b"Fl" => predict(flate(&v)?, int("Predictor", 1), int("Colors", 1), int("BitsPerComponent", 8), int("Columns", 1)),
        b"LZWDecode" | b"LZW" => predict(lzw(&v, int("EarlyChange", 1) as u32), int("Predictor", 1), int("Colors", 1), int("BitsPerComponent", 8), int("Columns", 1)),
        b"ASCII85Decode" | b"A85" => a85(&v),
        b"ASCIIHexDecode" | b"AHx" => {
            let d: Vec<u8> = v.iter().take_while(|&&c| c != b'>').filter_map(|&c| hex(c)).collect();
            d.chunks(2).map(|c| c[0] * 16 + c.get(1).copied().unwrap_or(0)).collect()
        }
        b"RunLengthDecode" | b"RL" => {
            let (mut o, mut i) = (Vec::new(), 0);
            while i < v.len() && v[i] != 128 && o.len() < MAX_STREAM {
                let n = v[i] as usize;
                if n < 128 {
                    o.extend_from_slice(v.get(i + 1..(i + 2 + n).min(v.len()))?);
                    i += n + 2;
                } else {
                    o.extend(core::iter::repeat_n(*v.get(i + 1)?, 257 - n));
                    i += 2;
                }
            }
            o
        }
        b"CCITTFaxDecode" | b"CCF" => {
            let black = p.is_some_and(|p| get(p, "BlackIs1").num() != 0.0);
            let align = p.is_some_and(|p| get(p, "EncodedByteAlign").num() != 0.0);
            ccitt(&v, int("K", 0), int("Columns", 1728).clamp(1, 20_000) as usize, int("Rows", 0).max(0) as usize, black, align)
        }
        // DCT resta compresso: lo apre chi disegna l'immagine.
        _ => v,
    })
}

/// Zlib; se il file è troncato o sporco, quello che si salva.
fn flate(v: &[u8]) -> Option<Vec<u8>> {
    prisma::image::zlib::decompress(v, MAX_STREAM).ok().or_else(|| {
        let mut out = Vec::new();
        let r = prisma::image::zlib::inflate_after(&mut out, v.get(2..)?, MAX_STREAM);
        (r.is_ok() || !out.is_empty()).then_some(out)
    })
}

fn predict(v: Vec<u8>, pred: i64, colors: i64, bpc: i64, cols: i64) -> Vec<u8> {
    if pred < 2 {
        return v;
    }
    let (colors, bpc, cols) = (colors.clamp(1, 32) as usize, bpc.clamp(1, 16) as usize, cols.clamp(1, 100_000) as usize);
    let (bpp, row) = ((colors * bpc).div_ceil(8), (colors * bpc * cols).div_ceil(8));
    if pred == 2 {
        let mut v = v;
        // TIFF: solo componenti a 8 bit.
        for r in v.chunks_mut(row) {
            for i in bpp..r.len() {
                r[i] = r[i].wrapping_add(r[i - bpp]);
            }
        }
        return v;
    }
    let mut out: Vec<u8> = Vec::with_capacity(v.len());
    for line in v.chunks(row + 1) {
        let (t, line) = (line[0], &line[1..]);
        let y = out.len();
        for (i, &x) in line.iter().enumerate() {
            let a = if i >= bpp { out[y + i - bpp] } else { 0 };
            let b = if y >= row { out[y + i - row] } else { 0 };
            let c = if y >= row && i >= bpp { out[y + i - row - bpp] } else { 0 };
            out.push(x.wrapping_add(match t {
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => {
                    let (pa, pb, pc) = ((b as i16 - c as i16).abs(), (a as i16 - c as i16).abs(), (a as i16 + b as i16 - 2 * c as i16).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            }));
        }
    }
    out
}

fn lzw(v: &[u8], early: u32) -> Vec<u8> {
    let mut out = Vec::new();
    // Voci: (inizio, lunghezza) dentro `out`.
    let mut t: Vec<(usize, usize)> = Vec::new();
    let (mut acc, mut n, mut w, mut prev) = (0u32, 0, 9, None::<(usize, usize)>);
    for &b in v {
        acc = acc << 8 | b as u32;
        n += 8;
        while n >= w {
            let c = (acc >> (n - w)) as usize & ((1 << w) - 1);
            n -= w;
            if c == 256 {
                (t.clear(), w = 9, prev = None);
                continue;
            }
            if c == 257 || out.len() > MAX_STREAM {
                return out;
            }
            let s = out.len();
            if c < 256 {
                out.push(c as u8);
            } else if let Some(&(a, l)) = t.get(c - 258) {
                out.extend_from_within(a..a + l);
            } else if let Some((a, l)) = prev {
                out.extend_from_within(a..a + l);
                out.push(out[a]);
            }
            if let Some((a, l)) = prev {
                t.push((a, l + 1));
            }
            prev = Some((s, out.len() - s));
            if t.len() as u32 + 258 + early >= 1 << w && w < 12 {
                w += 1;
            }
        }
    }
    out
}

fn a85(v: &[u8]) -> Vec<u8> {
    let (mut o, mut acc, mut n) = (Vec::new(), 0u32, 0);
    let v = v.strip_prefix(b"<~").unwrap_or(v);
    for &c in v {
        match c {
            b'~' => break,
            b'z' if n == 0 => o.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                acc = acc.wrapping_mul(85).wrapping_add((c - b'!') as u32);
                n += 1;
                if n == 5 {
                    o.extend_from_slice(&acc.to_be_bytes());
                    (acc, n) = (0, 0);
                }
            }
            _ => {}
        }
    }
    if n > 1 {
        for _ in n..5 {
            acc = acc.wrapping_mul(85).wrapping_add(84);
        }
        o.extend_from_slice(&acc.to_be_bytes()[..n - 1]);
    }
    o
}

/// Codici delle corse bianche e nere (T.4): (bit, codice, lunghezza).
const WHITE: &str = "00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 001000 000011 110100 110101 101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 0101000 0101011 0010011 0100100 0011000 00000010 00000011 00011010 00011011 00010010 00010011 00010100 00010101 00010110 00010111 00101000 00101001 00101010 00101011 00101100 00101101 00000100 00000101 00001010 00001011 01010010 01010011 01010100 01010101 00100100 00100101 01011000 01011001 01011010 01011011 01001010 01001011 00110010 00110011 00110100 11011 10010 010111 0110111 00110110 00110111 01100100 01100101 01101000 01100111 011001100 011001101 011010010 011010011 011010100 011010101 011010110 011010111 011011000 011011001 011011010 011011011 010011000 010011001 010011010 011000 010011011";
const BLACK: &str = "0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 0000111 00000100 00000111 000011000 0000010111 0000011000 0000001000 00001100111 00001101000 00001101100 00000110111 00000101000 00000010111 00000011000 000011001010 000011001011 000011001100 000011001101 000001101000 000001101001 000001101010 000001101011 000011010010 000011010011 000011010100 000011010101 000011010110 000011010111 000001101100 000001101101 000011011010 000011011011 000001010100 000001010101 000001010110 000001010111 000001100100 000001100101 000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 000001100111 0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 000000110101 0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 0000001001101 0000001110010 0000001110011 0000001110100 0000001110101 0000001110110 0000001110111 0000001010010 0000001010011 0000001010100 0000001010101 0000001011010 0000001011011 0000001100100 0000001100101";
/// Corse lunghe comuni ai due colori, da 1792 a 2560.
const LONG: &str = "00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 000000010101 000000010110 000000010111 000000011100 000000011101 000000011110 000000011111";

struct Bits<'a> {
    d: &'a [u8],
    i: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let b = *self.d.get(self.i / 8)?;
        let r = (b >> (7 - self.i % 8)) & 1;
        self.i += 1;
        Some(r as u32)
    }
    fn peek(&self, n: usize) -> u32 {
        (0..n).fold(0, |a, k| {
            let i = self.i + k;
            a << 1 | self.d.get(i / 8).map_or(0, |b| (b >> (7 - i % 8)) as u32 & 1)
        })
    }
}

fn run(b: &mut Bits, table: &[(u8, u16, u16)]) -> Option<usize> {
    let mut total = 0;
    loop {
        let (mut code, mut len) = (0u16, 0u8);
        let n = loop {
            code = code << 1 | b.bit()? as u16;
            len += 1;
            if let Some(e) = table.iter().find(|e| e.0 == len && e.1 == code) {
                break e.2 as usize;
            }
            if len > 13 {
                return None;
            }
        };
        total += n;
        if n < 64 || total > 100_000 {
            return Some(total);
        }
    }
}

fn table(s: &str) -> Vec<(u8, u16, u16)> {
    let code = |c: &str| (c.len() as u8, u16::from_str_radix(c, 2).unwrap_or(0));
    let short = s.split(' ').enumerate().map(|(i, c)| (code(c), if i < 64 { i } else { (i - 63) * 64 }));
    let long = LONG.split(' ').enumerate().map(|(i, c)| (code(c), 1792 + i * 64));
    short.chain(long).map(|((l, c), n)| (l, c, n as u16)).collect()
}

/// Fax T.4 (K = 0 a una dimensione, K > 0 mista) e T.6 (K < 0): un bit per punto, 1 = bianco
/// (a meno di `BlackIs1`), righe allineate al byte.
fn ccitt(d: &[u8], k: i64, cols: usize, rows: usize, black_is_1: bool, align: bool) -> Vec<u8> {
    let (white, black) = (table(WHITE), table(BLACK));
    let mut b = Bits { d, i: 0 };
    let mut out = Vec::new();
    // La riga di prima come posizioni dei cambi di colore.
    let mut prev: Vec<usize> = Vec::new();
    let stride = cols.div_ceil(8);
    let mut y = 0;
    while (rows == 0 || y < rows) && out.len() + stride <= MAX_STREAM {
        if align {
            b.i = b.i.div_ceil(8) * 8;
        }
        // EOL e riempimento.
        let mut eols = 0;
        while b.peek(11) == 0 && b.i < d.len() * 8 {
            while b.bit() == Some(0) {}
            eols += 1;
        }
        if eols > 1 || b.i >= d.len() * 8 {
            break;
        }
        let two = k < 0 || (k > 0 && b.bit() == Some(0));
        let mut cur: Vec<usize> = Vec::new();
        let (mut a0, mut color) = (0usize, 0usize);
        let mut first = true;
        let mut ok = true;
        while a0 < cols && ok {
            if !two {
                let Some(n) = run(&mut b, if color == 0 { &white } else { &black }) else { break };
                a0 += n;
                cur.push(a0.min(cols));
                color ^= 1;
                continue;
            }
            // b1: primo cambio della riga sopra oltre a0 verso il colore opposto; b2 il seguente.
            let mut j = if first { 0 } else { prev.partition_point(|&p| p <= a0) };
            if j % 2 != color {
                j += 1;
            }
            let b1 = prev.get(j).copied().unwrap_or(cols);
            let b2 = prev.get(j + 1).copied().unwrap_or(cols);
            let v = |x: i64| (b1 as i64 + x).clamp(0, cols as i64) as usize;
            let mut zeros = 0;
            while zeros < 7 {
                match b.bit() {
                    Some(1) => break,
                    Some(_) => zeros += 1,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                break;
            }
            match zeros {
                // V0
                0 => {
                    a0 = v(0);
                    cur.push(a0);
                    color ^= 1;
                }
                // V±1
                1 => {
                    a0 = v(if b.bit() == Some(1) { 1 } else { -1 });
                    cur.push(a0);
                    color ^= 1;
                }
                // Orizzontale
                2 => {
                    let (t1, t2) = if color == 0 { (&white, &black) } else { (&black, &white) };
                    let (Some(n1), Some(n2)) = (run(&mut b, t1), run(&mut b, t2)) else { break };
                    cur.push((a0 + n1).min(cols));
                    a0 += n1 + n2;
                    cur.push(a0.min(cols));
                }
                // Passante
                3 => a0 = b2,
                // V±2, V±3
                4 | 5 => {
                    let n = zeros as i64 - 2;
                    a0 = v(if b.bit() == Some(1) { n } else { -n });
                    cur.push(a0);
                    color ^= 1;
                }
                _ => ok = false,
            }
            first = false;
        }
        let start = out.len();
        out.resize(start + stride, if black_is_1 { 0 } else { 0xFF });
        for pair in cur.chunks(2) {
            for x in pair[0]..pair.get(1).copied().unwrap_or(cols).min(cols) {
                out[start + x / 8] ^= 0x80 >> (x % 8);
            }
        }
        prev = cur;
        y += 1;
        if !ok {
            break;
        }
    }
    out
}
