//! AIFF e AIFC (non compresso, `NONE`/`twos` big endian o `sowt` little endian).
use super::stream::{Num, Raw};
use super::{to_i16, Meta};
use crate::{Error, Pcm, Result};
use alloc::vec::Vec;

fn parse(b: &[u8]) -> Result<(Meta, bool, &[u8])> {
    let aifc = match b.get(8..12) {
        Some(b"AIFF") => false,
        Some(b"AIFC") => true,
        _ => return Err(Error::Format),
    };
    let (mut i, mut comm, mut ssnd) = (12, None, None);
    while i + 8 <= b.len() {
        let len = u32::from_be_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let c = &b[i + 8..(i + 8).saturating_add(len).min(b.len())];
        match &b[i..i + 4] {
            b"COMM" if c.len() >= 18 => {
                // Frequenza in virgola mobile a 80 bit: esponente e mantissa con 1 esplicito.
                let e = u16::from_be_bytes([c[8], c[9]]) as i32 & 0x7FFF;
                let mant = u64::from_be_bytes(c[10..18].try_into().unwrap());
                let sh = 16383 + 63 - e;
                let rate = if (0..64).contains(&sh) { (mant >> sh) as u32 } else { 0 };
                let le = aifc && c.get(18..22) == Some(b"sowt");
                if aifc && !matches!(c.get(18..22), Some(b"NONE" | b"twos" | b"sowt")) {
                    return Err(Error::Unsupported);
                }
                let m = Meta {
                    rate,
                    channels: u16::from_be_bytes([c[0], c[1]]),
                    bits: u16::from_be_bytes([c[6], c[7]]),
                    frames: u32::from_be_bytes([c[2], c[3], c[4], c[5]]) as u64,
                };
                comm = Some((m, le));
            }
            b"SSND" if c.len() >= 8 => {
                ssnd = Some(&c[(8 + u32::from_be_bytes([c[0], c[1], c[2], c[3]]) as usize).min(c.len())..])
            }
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let (mut m, le) = comm.ok_or(Error::Corrupt)?;
    if m.channels == 0 || m.bits == 0 || m.rate == 0 {
        return Err(Error::Corrupt);
    }
    let fs = m.bits.div_ceil(8) as usize * m.channels as usize;
    let d = ssnd.unwrap_or(&[]);
    let d = &d[..(d.len() / fs).min(m.frames as usize) * fs];
    m.frames = (d.len() / fs) as u64;
    Ok((m, le, d))
}

pub fn meta(b: &[u8]) -> Result<Meta> {
    parse(b).map(|r| r.0)
}

/// Dove stanno i campioni nel file e come si leggono (`stream`).
pub(super) fn raw(b: &[u8]) -> Result<(Meta, Raw)> {
    let (m, le, d) = parse(b)?;
    if m.bits > 32 {
        return Err(Error::Unsupported);
    }
    Ok((m, Raw::new(b, d, if le { Num::Le } else { Num::Be }, m.bits.div_ceil(8) as usize)))
}

pub fn decode(b: &[u8]) -> Result<Pcm> {
    let (m, le, d) = parse(b)?;
    Ok(Pcm { rate: m.rate, channels: m.channels, data: to_i16(d, m.bits, le, false)? })
}

/// AIFF 16 bit big endian.
pub fn encode(p: &Pcm) -> Vec<u8> {
    let n = p.data.len() as u32 * 2;
    let mut o = Vec::with_capacity(54 + n as usize);
    o.extend_from_slice(b"FORM");
    o.extend_from_slice(&(46 + n).to_be_bytes());
    o.extend_from_slice(b"AIFFCOMM\0\0\0\x12");
    o.extend_from_slice(&p.channels.to_be_bytes());
    o.extend_from_slice(&(p.frames() as u32).to_be_bytes());
    o.extend_from_slice(&16u16.to_be_bytes());
    let lz = (p.rate as u64).leading_zeros();
    o.extend_from_slice(&((16383 + 63 - lz) as u16).to_be_bytes());
    o.extend_from_slice(&((p.rate as u64) << lz).to_be_bytes());
    o.extend_from_slice(b"SSND");
    o.extend_from_slice(&(8 + n).to_be_bytes());
    o.extend_from_slice(&[0; 8]);
    p.data.iter().for_each(|s| o.extend_from_slice(&s.to_be_bytes()));
    o
}
