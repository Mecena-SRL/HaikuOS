//! Decodificatore GIF87a/89a: primo fotogramma, palette globale o locale, LZW, interlacciamento,
//! trasparenza dal Graphic Control Extension. Le animazioni mostrano il primo fotogramma.

use super::{Image, MAX_PIXELS};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GifError {
    Signature,
    Truncated,
    TooLarge,
    NoImage,
    BadLzw,
}

fn u16le(d: &[u8], i: usize) -> Result<usize, GifError> {
    Ok(*d.get(i).ok_or(GifError::Truncated)? as usize | (*d.get(i + 1).ok_or(GifError::Truncated)? as usize) << 8)
}

fn palette(d: &[u8], at: usize, n: usize) -> Result<Vec<u32>, GifError> {
    let b = d.get(at..at + n * 3).ok_or(GifError::Truncated)?;
    Ok(b.chunks(3).map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect())
}

/// Unisce i sotto-blocchi dati (lunghezza + byte, chiusi da 0). Ritorna i byte e la posizione dopo.
fn blocks(d: &[u8], mut i: usize) -> Result<(Vec<u8>, usize), GifError> {
    let mut out = Vec::new();
    loop {
        let n = *d.get(i).ok_or(GifError::Truncated)? as usize;
        i += 1;
        if n == 0 {
            return Ok((out, i));
        }
        out.extend_from_slice(d.get(i..i + n).ok_or(GifError::Truncated)?);
        i += n;
    }
}

fn lzw(data: &[u8], min: u8, want: usize) -> Result<Vec<u8>, GifError> {
    if !(1..=11).contains(&min) {
        return Err(GifError::BadLzw);
    }
    let clear = 1u16 << min;
    let end = clear + 1;
    let mut prefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    let mut stack: Vec<u8> = Vec::new();
    let mut out = Vec::with_capacity(want);
    let (mut size, mut next, mut prev) = (min as u32 + 1, end + 1, None::<u16>);
    for c in 0..clear {
        suffix[c as usize] = c as u8;
    }
    let (mut acc, mut bits, mut pos) = (0u32, 0u32, 0usize);
    while out.len() < want {
        while bits < size {
            match data.get(pos) {
                Some(&b) => {
                    acc |= (b as u32) << bits;
                    bits += 8;
                    pos += 1;
                }
                None => return Ok(out),
            }
        }
        let code = (acc & ((1 << size) - 1)) as u16;
        acc >>= size;
        bits -= size;
        if code == clear {
            size = min as u32 + 1;
            next = end + 1;
            prev = None;
            continue;
        }
        if code == end {
            break;
        }
        let first;
        match prev {
            None => {
                if code >= clear {
                    return Err(GifError::BadLzw);
                }
                out.push(code as u8);
                prev = Some(code);
                continue;
            }
            Some(p) => {
                let mut cur = if code < next { code } else if code == next { p } else { return Err(GifError::BadLzw) };
                while cur >= clear {
                    stack.push(suffix[cur as usize]);
                    cur = prefix[cur as usize];
                }
                stack.push(cur as u8);
                first = cur as u8;
                // L'ordine va rovesciato; il caso code == next aggiunge in coda il primo simbolo.
                let extra = code == next;
                while let Some(b) = stack.pop() {
                    out.push(b);
                }
                if extra {
                    out.push(first);
                }
                if next < 4096 {
                    prefix[next as usize] = p;
                    suffix[next as usize] = first;
                    next += 1;
                    if next == (1 << size) && size < 12 {
                        size += 1;
                    }
                }
                prev = Some(code);
            }
        }
    }
    Ok(out)
}

pub fn decode(d: &[u8]) -> Result<Image, GifError> {
    if !(d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a")) {
        return Err(GifError::Signature);
    }
    let (sw, sh) = (u16le(d, 6)?, u16le(d, 8)?);
    if (sw * sh) as u64 > MAX_PIXELS || sw == 0 || sh == 0 {
        return Err(GifError::TooLarge);
    }
    let flags = *d.get(10).ok_or(GifError::Truncated)?;
    let mut i = 13;
    let mut global = Vec::new();
    if flags & 0x80 != 0 {
        let n = 2usize << (flags & 7);
        global = palette(d, i, n)?;
        i += n * 3;
    }
    let mut trans: Option<u8> = None;
    loop {
        match *d.get(i).ok_or(GifError::Truncated)? {
            0x21 => {
                let label = *d.get(i + 1).ok_or(GifError::Truncated)?;
                if label == 0xF9 && d.get(i + 2) == Some(&4) && d.get(i + 3).map_or(false, |f| f & 1 != 0) {
                    trans = Some(*d.get(i + 6).ok_or(GifError::Truncated)?);
                }
                i = blocks(d, i + 2)?.1;
            }
            0x2C => {
                let (x0, y0, w, h) = (u16le(d, i + 1)?, u16le(d, i + 3)?, u16le(d, i + 5)?, u16le(d, i + 7)?);
                let f = *d.get(i + 9).ok_or(GifError::Truncated)?;
                i += 10;
                let mut pal = global.clone();
                if f & 0x80 != 0 {
                    let n = 2usize << (f & 7);
                    pal = palette(d, i, n)?;
                    i += n * 3;
                }
                let min = *d.get(i).ok_or(GifError::Truncated)?;
                let (data, _) = blocks(d, i + 1)?;
                if (w * h) as u64 > MAX_PIXELS {
                    return Err(GifError::TooLarge);
                }
                let idx = lzw(&data, min, w * h)?;
                let mut pixels = vec![0u32; sw * sh];
                // Riga di destinazione di ogni riga letta (interlacciamento 8/8/4/2).
                let rows: Vec<usize> = if f & 0x40 != 0 {
                    [(0, 8), (4, 8), (2, 4), (1, 2)].iter().flat_map(|&(s, st)| (s..h).step_by(st)).collect()
                } else {
                    (0..h).collect()
                };
                for (r, &y) in rows.iter().enumerate() {
                    for x in 0..w {
                        let Some(&c) = idx.get(r * w + x) else { break };
                        if Some(c) == trans {
                            continue;
                        }
                        let (px, py) = (x0 + x, y0 + y);
                        if px < sw && py < sh {
                            pixels[py * sw + px] = pal.get(c as usize).copied().unwrap_or(0xFF00_0000);
                        }
                    }
                }
                return Ok(Image { width: sw as u32, height: sh as u32, pixels });
            }
            _ => return Err(GifError::NoImage),
        }
    }
}
