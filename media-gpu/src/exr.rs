//! Rust reader/writer for single-part scanline OpenEXR RGB(A), raw or ZIP.
//! Reference: https://openexr.com/en/latest/OpenEXRFileLayout.html
//! No implicit color transforms or alpha conversion. Other EXR variants are rejected.
use alloc::{vec, vec::Vec};
use haiku_gpu::surface::{SurfaceError, View, ViewMut};
use prisma::image::zlib;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    Unsupported,
    Dimensions,
    Output(SurfaceError),
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    None = 0,
    Zips = 2,
    Zip = 3,
}

impl Compression {
    fn lines(self) -> usize {
        if self == Self::Zip {
            16
        } else {
            1
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Fast,
    Balanced,
    /// Compare a bounded set of levels and use the smallest candidate.
    SmallestOfThree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

#[derive(Clone, Copy, Default)]
struct Channel {
    rgba: usize,
    bytes: usize,
}

pub struct Scanlines<'a> {
    file: &'a [u8],
    offset_table: &'a [u8],
    channels: [Channel; 4],
    data: Window,
    display: Window,
    width: u16,
    height: u16,
    compression: Compression,
    row_bytes: usize,
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8], Error> {
    let (a, b) = input.split_at_checked(n).ok_or(Error::Malformed)?;
    *input = b;
    Ok(a)
}

fn u32le(s: &mut &[u8]) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(take(s, 4)?.try_into().unwrap()))
}

fn name<'a>(s: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    // Includes the OpenEXR optional long-name limit (255 UTF-8 bytes).
    let n = s
        .iter()
        .take(256)
        .position(|&b| b == 0)
        .ok_or(Error::Malformed)?;
    Ok(&take(s, n + 1)?[..n])
}

fn window(mut s: &[u8]) -> Result<Window, Error> {
    if s.len() != 16 {
        return Err(Error::Malformed);
    }
    let min = [u32le(&mut s)? as i32, u32le(&mut s)? as i32];
    let max = [u32le(&mut s)? as i32, u32le(&mut s)? as i32];
    if min[0] > max[0] || min[1] > max[1] {
        return Err(Error::Dimensions);
    }
    Ok(Window { min, max })
}

fn channels(mut s: &[u8]) -> Result<[Channel; 4], Error> {
    let mut list = [Channel::default(); 4];
    let mut seen = 0u8;
    for ch in &mut list {
        let c = name(&mut s)?;
        if c.is_empty() {
            if !s.is_empty() || seen & 7 != 7 {
                return Err(Error::Malformed);
            }
            return Ok(list);
        }
        let rgba = match c {
            b"R" => 0,
            b"G" => 1,
            b"B" => 2,
            b"A" => 3,
            _ => return Err(Error::Unsupported),
        };
        if seen & (1 << rgba) != 0 {
            return Err(Error::Malformed);
        }
        seen |= 1 << rgba;
        let bytes = match u32le(&mut s)? {
            1 => 2,
            2 => 4,
            _ => return Err(Error::Unsupported),
        };
        let _linear = take(&mut s, 4)?;
        if u32le(&mut s)? != 1 || u32le(&mut s)? != 1 {
            return Err(Error::Unsupported);
        }
        *ch = Channel { rgba, bytes };
    }
    if s != [0] || seen != 15 {
        return Err(Error::Malformed);
    }
    Ok(list)
}

impl<'a> Scanlines<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self, Error> {
        let mut s = file;
        if u32le(&mut s)? != 20_000_630 {
            return Err(Error::Malformed);
        }
        let version = u32le(&mut s)?;
        if version & !(1 << 10) != 2 {
            return Err(Error::Unsupported);
        }
        let (mut data, mut display, mut list, mut compression) = (None, None, None, None);
        let mut increasing = None;
        loop {
            let k = name(&mut s)?;
            if k.is_empty() {
                break;
            }
            let t = name(&mut s)?;
            let n = u32le(&mut s)? as usize;
            let body = take(&mut s, n)?;
            match k {
                b"dataWindow" if t == b"box2i" && data.is_none() => data = Some(window(body)?),
                b"displayWindow" if t == b"box2i" && display.is_none() => {
                    display = Some(window(body)?)
                }
                b"channels" if t == b"chlist" && list.is_none() => list = Some(channels(body)?),
                b"compression" if t == b"compression" && compression.is_none() => {
                    compression = Some(match body {
                        [0] => Compression::None,
                        [2] => Compression::Zips,
                        [3] => Compression::Zip,
                        [_] => return Err(Error::Unsupported),
                        _ => return Err(Error::Malformed),
                    });
                }
                b"dataWindow" | b"displayWindow" | b"channels" | b"compression" => {
                    return Err(Error::Malformed);
                }
                b"lineOrder" if t == b"lineOrder" && increasing.is_none() => {
                    increasing = Some(match body {
                        [0] => true,
                        [1] => false,
                        _ => return Err(Error::Malformed),
                    });
                }
                b"lineOrder" => return Err(Error::Malformed),
                b"chunkCount" | b"tiles" => return Err(Error::Unsupported),
                _ => {}
            }
        }
        let (Some(data), Some(display), Some(channels), Some(compression)) =
            (data, display, list, compression)
        else {
            return Err(Error::Malformed);
        };
        let increasing = increasing.ok_or(Error::Malformed)?;
        let extent = |i: usize| {
            u16::try_from(i64::from(data.max[i]) - i64::from(data.min[i]) + 1)
                .map_err(|_| Error::Dimensions)
        };
        let (width, height) = (extent(0)?, extent(1)?);
        let block_rows = compression.lines();
        let offset_table = take(&mut s, usize::from(height).div_ceil(block_rows) * 8)?;
        let chunks_from = file.len() - s.len();
        let row_bytes = usize::from(width) * channels.iter().map(|ch| ch.bytes).sum::<usize>();
        // Validate chunk topology and payload bounds before any raster writes.
        // The compressed payload checksum is checked only when decoded.
        let mut previous: Option<(usize, usize)> = None;
        for (i, entry) in offset_table.chunks_exact(8).enumerate() {
            let at = usize::try_from(u64::from_le_bytes(entry.try_into().unwrap()))
                .map_err(|_| Error::Malformed)?;
            if at < chunks_from {
                return Err(Error::Malformed);
            }
            let mut chunk = file.get(at..).ok_or(Error::Malformed)?;
            let row = i * block_rows;
            let y = u32le(&mut chunk)? as i32;
            let stored = u32le(&mut chunk)? as usize;
            let raw = (usize::from(height) - row).min(block_rows) * row_bytes;
            if y != data.min[1] + row as i32
                || stored == 0
                || stored > raw
                || (compression == Compression::None && stored != raw)
            {
                return Err(Error::Malformed);
            }
            take(&mut chunk, stored)?;
            let end = at + stored + 8;
            if previous.is_some_and(|(start, prev_end)| {
                if increasing {
                    prev_end > at
                } else {
                    end > start
                }
            }) {
                return Err(Error::Malformed);
            }
            previous = Some((at, end));
        }
        Ok(Self {
            file,
            offset_table,
            channels,
            data,
            display,
            width,
            height,
            compression,
            row_bytes,
        })
    }

    pub const fn windows(&self) -> (Window, Window) {
        (self.data, self.display)
    }
    pub const fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    pub const fn compression(&self) -> Compression {
        self.compression
    }

    /// Preserves FLOAT bit patterns and expands HALF exactly to binary32.
    /// On checksum failure discard the output: earlier chunks may have been written.
    pub fn decode(&self, out: &mut ViewMut<'_, [f32; 4]>) -> Result<(), Error> {
        if out.dimensions() != self.dimensions() {
            return Err(Error::Output(SurfaceError::Region));
        }
        let block_rows = self.compression.lines();
        let mut raw = Vec::new();
        for (i, entry) in self.offset_table.chunks_exact(8).enumerate() {
            let at = u64::from_le_bytes(entry.try_into().unwrap()) as usize;
            let mut pixels = &self.file[at + 4..];
            let stored = u32le(&mut pixels)? as usize;
            let first = i * block_rows;
            let rows = (usize::from(self.height) - first).min(block_rows);
            let len = rows * self.row_bytes;
            let body = take(&mut pixels, stored)?;
            let mut uncompressed = if stored == len {
                body
            } else {
                unzip(body, len, &mut raw)?;
                &raw[..]
            };
            for row in first..first + rows {
                let dst = out.row_mut(row as u16).unwrap();
                dst.fill([0.0, 0.0, 0.0, 1.0]);
                for c in self.channels.into_iter().filter(|c| c.bytes != 0) {
                    let plane = take(&mut uncompressed, usize::from(self.width) * c.bytes)?;
                    for (value, sample) in dst.iter_mut().zip(plane.chunks_exact(c.bytes)) {
                        value[c.rgba] = if c.bytes == 4 {
                            f32::from_le_bytes(sample.try_into().unwrap())
                        } else {
                            half(u16::from_le_bytes(sample.try_into().unwrap()))
                        };
                    }
                }
            }
        }
        Ok(())
    }
}

fn unzip(data: &[u8], len: usize, dst: &mut Vec<u8>) -> Result<(), Error> {
    let mut ordered = zlib::decompress(data, len).map_err(|_| Error::Malformed)?;
    if ordered.len() != len {
        return Err(Error::Malformed);
    }
    for i in 1..len {
        ordered[i] = ordered[i - 1].wrapping_add(ordered[i]).wrapping_sub(128);
    }
    dst.resize(len, 0);
    let mid = len.div_ceil(2);
    for (i, to) in dst.iter_mut().enumerate() {
        *to = ordered[i / 2 + if i % 2 == 0 { 0 } else { mid }];
    }
    Ok(())
}

fn zip_input(raw: &[u8], ordered: &mut Vec<u8>) {
    ordered.clear();
    ordered.extend(raw.iter().step_by(2).copied());
    ordered.extend(raw.iter().skip(1).step_by(2).copied());
    for i in (1..ordered.len()).rev() {
        ordered[i] = ordered[i].wrapping_sub(ordered[i - 1]).wrapping_add(128);
    }
}

fn attribute(out: &mut Vec<u8>, name: &[u8], ty: &[u8], val: &[u8]) {
    out.extend_from_slice(name);
    out.push(0);
    out.extend_from_slice(ty);
    out.push(0);
    out.extend_from_slice(&(val.len() as u32).to_le_bytes());
    out.extend_from_slice(val);
}

/// Writes one FLOAT RGBA image with a full zero-origin display window. Pixel
/// bit patterns are retained exactly. The caller supplies correctly associated
/// RGBA and is responsible for preserving external metadata in its own project.
pub fn encode_rgba32(
    src: &View<'_, [f32; 4]>,
    compression: Compression,
    effort: Effort,
) -> Vec<u8> {
    let mut out = vec![];
    out.extend_from_slice(&20_000_630u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    let mut channels = Vec::with_capacity(73);
    for ch in b"ABGR" {
        channels.extend_from_slice(&[*ch, 0]);
        for v in [2u32, 0, 1, 1] {
            channels.extend_from_slice(&v.to_le_bytes());
        }
    }
    channels.push(0);
    attribute(&mut out, b"channels", b"chlist", &channels);
    attribute(
        &mut out,
        b"compression",
        b"compression",
        &[compression as u8],
    );
    let (w, h) = src.dimensions();
    let mut bounds = [0; 16];
    bounds[8..12].copy_from_slice(&u32::from(w - 1).to_le_bytes());
    bounds[12..].copy_from_slice(&u32::from(h - 1).to_le_bytes());
    attribute(&mut out, b"dataWindow", b"box2i", &bounds);
    attribute(&mut out, b"displayWindow", b"box2i", &bounds);
    attribute(&mut out, b"lineOrder", b"lineOrder", &[0]);
    attribute(
        &mut out,
        b"pixelAspectRatio",
        b"float",
        &1.0f32.to_le_bytes(),
    );
    attribute(&mut out, b"screenWindowCenter", b"v2f", &[0; 8]);
    attribute(
        &mut out,
        b"screenWindowWidth",
        b"float",
        &1.0f32.to_le_bytes(),
    );
    out.push(0);
    let table = out.len();
    let step = compression.lines();
    out.resize(table + usize::from(h).div_ceil(step) * 8, 0);
    let mut raw = Vec::new();
    let mut ordered = Vec::new();
    let levels: &[u8] = match effort {
        Effort::Fast => &[1],
        Effort::Balanced => &[6],
        Effort::SmallestOfThree => &[1, 6, 9],
    };
    for (i, y) in (0..usize::from(h)).step_by(step).enumerate() {
        let address = out.len() as u64;
        out[table + i * 8..table + i * 8 + 8].copy_from_slice(&address.to_le_bytes());
        raw.clear();
        for row in y..(y + step).min(usize::from(h)) {
            let src = src.row(row as u16).unwrap();
            for c in [3, 2, 1, 0] {
                for p in src {
                    raw.extend_from_slice(&p[c].to_le_bytes());
                }
            }
        }
        let mut best: Option<Vec<u8>> = None;
        if compression != Compression::None {
            zip_input(&raw, &mut ordered);
            for &level in levels {
                let candidate = zlib::compress(&ordered, level, false);
                if candidate.len() < best.as_ref().map_or(raw.len(), Vec::len) {
                    best = Some(candidate);
                }
            }
        }
        let bytes = best.as_deref().unwrap_or(&raw);
        out.extend_from_slice(&(y as u32).to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

fn half(bits: u16) -> f32 {
    let sign = (u32::from(bits & 0x8000)) << 16;
    let exponent = u32::from((bits >> 10) & 31);
    let frac = u32::from(bits & 1023);
    let mag = match exponent {
        0 if frac == 0 => 0,
        0 => {
            let shift = frac.leading_zeros() - 21;
            ((113 - shift) << 23) | (((frac << shift) & 1023) << 13)
        }
        31 => 0x7f800000 | (frac << 13),
        e => ((e + 112) << 23) | (frac << 13),
    };
    f32::from_bits(sign | mag)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn half_special_and_subnormal() {
        for (code, expected) in [
            (0, 0.0f32),
            (0x8000, -0.0),
            (0x0001, 1.0 / 16_777_216.0),
            (0x03ff, 1023.0 / 16_777_216.0),
            (0x0400, 1.0 / 16384.0),
            (0x3c00, 1.0),
            (0xc000, -2.0),
            (0x7bff, 65504.0),
            (0x7c00, f32::INFINITY),
        ] {
            assert_eq!(half(code).to_bits(), expected.to_bits());
        }
        assert!(half(0x7fff).is_nan());
    }
}
