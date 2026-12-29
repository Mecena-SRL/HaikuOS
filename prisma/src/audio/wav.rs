//! WAV (RIFF): PCM intero 8–32 bit, float 32/64, WAVE_FORMAT_EXTENSIBLE.
use super::stream::{Num, Raw};
use super::{to_i16, Meta};
use crate::container::{Codec, ReadAt, Track};
use crate::timecode::Timecode;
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

/// Un WAV che si legge a pezzi, anche oltre i 4 GB (RF64): com'è fatto, dove cominciano i campioni e quanti byte sono, e
/// l'ora del primo (`bext`), in campioni da mezzanotte.
pub fn open(len: u64, read: &mut ReadAt) -> Result<(Track, u64, u64, u64)> {
    let mut b = [0; 40];
    let mut get = |at: u64, n: usize| {
        b.fill(0);
        if read(at, &mut b[..n]) < n { Err(Error::Eof) } else { Ok(b) }
    };
    let le = |b: &[u8], at: usize, n: usize| b[at..at + n].iter().rev().fold(0u64, |v, &x| v << 8 | x as u64);
    let h = get(0, 12)?;
    if !matches!(&h[..4], b"RIFF" | b"RF64" | b"BW64") || &h[8..12] != b"WAVE" {
        return Err(Error::Format);
    }
    let (mut at, mut big, mut time, mut t) = (12, 0, 0, None);
    while at + 8 <= len {
        let h = get(at, 8)?;
        let (n, body) = (le(&h, 4, 4), at + 8);
        match &h[..4] {
            b"ds64" => big = le(&get(body, 16)?, 8, 8),
            b"bext" if n >= 346 => time = le(&get(body + 338, 8)?, 0, 8),
            b"fmt " if n >= 16 => {
                let f = get(body, n.min(40) as usize)?;
                let (tag, bits) = (if le(&f, 0, 2) == 0xFFFE { le(&f, 24, 2) } else { le(&f, 0, 2) }, le(&f, 14, 2) as u16);
                let codec = match (tag, bits) {
                    (1, 1..=32) => Codec::Pcm,
                    (3, 32) => Codec::PcmF32,
                    _ => return Err(Error::Unsupported),
                };
                let rate = le(&f, 4, 4) as u32;
                t = Some(Track { codec, rate, timescale: rate, channels: le(&f, 2, 2) as u16, bits, ..Default::default() }).filter(|t| t.rate > 0 && t.channels > 0);
            }
            b"data" => {
                let mut t = t.ok_or(Error::Corrupt)?;
                let one = t.bits.div_ceil(8) as u64 * t.channels as u64;
                // chi registra e perde la corrente lascia una misura sbagliata: vale quella del file
                let n = if n == u32::MAX as u64 { big } else { n }.min(len - body);
                let n = if n == 0 { len - body } else { n } / one * one;
                t.duration_ms = n / one * 1000 / t.rate as u64;
                return Ok((t, body, n, time));
            }
            _ => {}
        }
        at = body + n + (n & 1);
    }
    Err(Error::Eof)
}

/// Dove stanno i campioni nel file e come si leggono (`stream`).
pub(super) fn raw(b: &[u8]) -> Result<(Meta, Raw)> {
    let w = parse(b)?;
    let num = match (w.tag, w.m.bits) {
        (1, 1..=8) => Num::U8,
        (1, 9..=32) => Num::Le,
        (7, 8) => Num::Mu,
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

/// WAV da consegna (Broadcast Wave, EBU Tech 3285): 24 bit, con l'ora del primo campione scritta nel file, così un
/// altro programma lo rimette al suo posto. `pcm` è Q31 interlacciato; `time` il timecode del primo campione.
pub fn broadcast(rate: u32, channels: u16, pcm: &[i32], time: Option<Timecode>) -> Result<Vec<u8>> {
    let n = pcm.len() / channels.max(1) as usize;
    let mut o = broadcast_head(rate, channels, n as u64, time)?;
    o.extend(bytes24(&pcm[..n * channels as usize]));
    if o.len() % 2 == 1 {
        o.push(0);
    }
    Ok(o)
}

/// Q31 → 24 bit, tre byte dal meno pesante.
pub fn bytes24(pcm: &[i32]) -> Vec<u8> {
    pcm.iter().flat_map(|s| <[u8; 3]>::try_from(&(s.saturating_add(0x80) >> 8).to_le_bytes()[..3]).unwrap()).collect()
}

/// Ciò che in [`broadcast`] sta prima dei campioni (`n` per canale): chi esporta un film lungo li scrive man mano. Se i loro byte
/// sono dispari, in fondo ne va uno in più.
pub fn broadcast_head(rate: u32, channels: u16, n: u64, time: Option<Timecode>) -> Result<Vec<u8>> {
    let n = n * channels as u64 * 3;
    if channels == 0 || rate == 0 || n > u32::MAX as u64 - 4096 {
        return Err(Error::Unsupported);
    }
    let mut bext = alloc::vec![0u8; 602];
    bext[256..262].copy_from_slice(b"Prisma");
    let mut ixml = Vec::new();
    if let Some(t) = time {
        // campioni da mezzanotte: è ciò che leggono Avid, Pro Tools, Resolve e Premiere
        let at = t.frame as u64 * t.rate.1 as u64 * rate as u64 / t.rate.0.max(1) as u64;
        bext[338..346].copy_from_slice(&at.to_le_bytes());
        ixml = alloc::format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><BWFXML><IXML_VERSION>1.61</IXML_VERSION><SPEED><TIMECODE_RATE>{}/{}</TIMECODE_RATE><TIMECODE_FLAG>{}</TIMECODE_FLAG></SPEED></BWFXML>",
            t.rate.0,
            t.rate.1,
            if t.drop { "DF" } else { "NDF" }
        )
        .into_bytes();
        ixml.resize(ixml.len().next_multiple_of(2), b' ');
    }
    bext[346] = 1; // versione
    let mut o = b"RIFF\0\0\0\0WAVE".to_vec();
    let mut chunk = |id: &[u8; 4], body: &[u8]| {
        o.extend(id);
        o.extend((body.len() as u32).to_le_bytes());
        o.extend(body);
    };
    chunk(b"bext", &bext);
    if !ixml.is_empty() {
        chunk(b"iXML", &ixml);
    }
    let mut fmt = head(rate, channels, 24, 0)[20..36].to_vec();
    fmt[..2].copy_from_slice(&1u16.to_le_bytes());
    chunk(b"fmt ", &fmt);
    o.extend(b"data");
    o.extend((n as u32).to_le_bytes());
    let size = o.len() as u32 - 8 + (n + n % 2) as u32;
    o[4..8].copy_from_slice(&size.to_le_bytes());
    Ok(o)
}

/// WAV PCM 16 bit.
pub fn encode(p: &Pcm) -> Vec<u8> {
    let n = p.data.len() * 2;
    let mut o = Vec::with_capacity(44 + n);
    o.extend_from_slice(&head(p.rate, p.channels, 16, n as u32));
    p.data.iter().for_each(|s| o.extend_from_slice(&s.to_le_bytes()));
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcast_wav_keeps_time_and_bits() {
        let t = Timecode { frame: 10 * 3600 * 25, rate: (25, 1), drop: false };
        let pcm: Vec<i32> = (0..301).map(|i| (i - 150) << 20).collect();
        let w = broadcast(48000, 1, &pcm, Some(t)).unwrap();
        assert_eq!(&w[12..16], b"bext");
        assert_eq!(u64::from_le_bytes(w[20 + 338..][..8].try_into().unwrap()), 36000 * 48000);
        let back = decode(&w).unwrap();
        assert_eq!((back.rate, back.channels, back.data.len()), (48000, 1, 301));
        assert_eq!(back.data[0], (-150i32 << 4) as i16);
        // A pezzi si leggono le stesse cose.
        let (t, off, len, time) = open(w.len() as u64, &mut crate::container::from_slice(&w)).unwrap();
        assert_eq!((t.codec, t.rate, t.channels, t.bits, len, time), (Codec::Pcm, 48000, 1, 24, 903, 36000 * 48000));
        assert_eq!(&w[off as usize - 8..][..4], b"data");
    }
}
