//! WAV (RIFF): PCM intero 8–32 bit, float 32/64, WAVE_FORMAT_EXTENSIBLE.
use super::stream::{Num, Raw};
use super::{to_i16, Meta};
use crate::{Error, Pcm, Result};
use alloc::vec::Vec;

struct Wav<'a> {
    tag: u16,
    m: Meta,
    data: &'a [u8],
}

fn parse(b: &[u8]) -> Result<Wav<'_>> {
    if b.get(8..12) != Some(b"WAVE") {
        return Err(Error::Format);
    }
    let (mut i, mut fmt) = (12, None);
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let body = &b[i + 8..(i + 8).saturating_add(len).min(b.len())];
        match &b[i..i + 4] {
            b"fmt " if body.len() >= 16 => {
                let u = |k: usize| u16::from_le_bytes([body[k], body[k + 1]]);
                let mut tag = u(0);
                if tag == 0xFFFE && body.len() >= 26 {
                    tag = u(24);
                }
                let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                fmt = Some((tag, Meta { rate, channels: u(2), bits: u(14), frames: 0 }));
            }
            b"data" => {
                let (tag, mut m) = fmt.ok_or(Error::Corrupt)?;
                if m.channels == 0 || m.bits == 0 || m.rate == 0 {
                    return Err(Error::Corrupt);
                }
                let fs = m.bits.div_ceil(8) as usize * m.channels as usize;
                let data = &body[..body.len() / fs * fs];
                m.frames = (data.len() / fs) as u64;
                return Ok(Wav { tag, m, data });
            }
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    Err(Error::Eof)
}

pub fn meta(b: &[u8]) -> Result<Meta> {
    parse(b).map(|w| w.m)
}

/// Dove stanno i campioni nel file e come si leggono (`stream`).
pub(super) fn raw(b: &[u8]) -> Result<(Meta, Raw)> {
    let w = parse(b)?;
    let num = match (w.tag, w.m.bits) {
        (1, 1..=8) => Num::U8,
        (1, 9..=32) => Num::Le,
        (3, 32) => Num::F32,
        (3, 64) => Num::F64,
        _ => return Err(Error::Unsupported),
    };
    Ok((w.m, Raw::new(b, w.data, num, w.m.bits.div_ceil(8) as usize)))
}

pub fn decode(b: &[u8]) -> Result<Pcm> {
    let w = parse(b)?;
    let data = match (w.tag, w.m.bits) {
        (1, _) => to_i16(w.data, w.m.bits, true, true)?,
        (3, 32) => w.data.chunks_exact(4).map(|s| f2i(f32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f64)).collect(),
        (3, 64) => w.data.chunks_exact(8).map(|s| f2i(f64::from_le_bytes(s.try_into().unwrap()))).collect(),
        _ => return Err(Error::Unsupported),
    };
    Ok(Pcm { rate: w.m.rate, channels: w.m.channels, data })
}

/// Float in [-1, 1] → i16 arrotondato e saturato.
fn f2i(f: f64) -> i16 {
    let v = f * 32768.0;
    (if v >= 0.0 { v + 0.5 } else { v - 0.5 }).clamp(-32768.0, 32767.0) as i16
}

/// L'inizio di un WAV PCM: dopo questi 44 byte vengono i campioni, `n` byte.
pub fn head(rate: u32, channels: u16, bits: u16, n: u32) -> [u8; 44] {
    let frame = channels * bits.div_ceil(8);
    let mut o = *b"RIFF    WAVEfmt \x10\0\0\0\x01\0              data    ";
    o[4..8].copy_from_slice(&n.saturating_add(36).to_le_bytes());
    o[22..24].copy_from_slice(&channels.to_le_bytes());
    o[24..28].copy_from_slice(&rate.to_le_bytes());
    o[28..32].copy_from_slice(&(rate * frame as u32).to_le_bytes());
    o[32..34].copy_from_slice(&frame.to_le_bytes());
    o[34..36].copy_from_slice(&bits.to_le_bytes());
    o[40..].copy_from_slice(&n.to_le_bytes());
    o
}

/// WAV PCM 16 bit.
pub fn encode(p: &Pcm) -> Vec<u8> {
    let n = p.data.len() * 2;
    let mut o = Vec::with_capacity(44 + n);
    o.extend_from_slice(&head(p.rate, p.channels, 16, n as u32));
    p.data.iter().for_each(|s| o.extend_from_slice(&s.to_le_bytes()));
    o
}
