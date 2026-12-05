//! Rust reader for single-part, uncompressed scanline OpenEXR RGB(A), HALF/FLOAT.
//! Reference: https://openexr.com/en/latest/OpenEXRFileLayout.html
//! No implicit color transforms or alpha conversion. Other EXR variants are rejected.
use haiku_gpu::surface::{SurfaceError, ViewMut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Malformed,
    Unsupported,
    Dimensions,
    Output(SurfaceError),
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
        let (mut data, mut display, mut list, mut compression) = (None, None, None, false);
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
                b"compression" if t == b"compression" && !compression => {
                    if body.len() != 1 {
                        return Err(Error::Malformed);
                    }
                    if body != [0] {
                        return Err(Error::Unsupported);
                    }
                    compression = true;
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
        let (Some(data), Some(display), Some(channels), true) = (data, display, list, compression)
        else {
            return Err(Error::Malformed);
        };
        let increasing = increasing.ok_or(Error::Malformed)?;
        let extent = |i: usize| {
            u16::try_from(i64::from(data.max[i]) - i64::from(data.min[i]) + 1)
                .map_err(|_| Error::Dimensions)
        };
        let (width, height) = (extent(0)?, extent(1)?);
        let offset_table = take(&mut s, usize::from(height) * 8)?;
        let chunks_from = file.len() - s.len();
        let row_bytes = usize::from(width) * channels.iter().map(|ch| ch.bytes).sum::<usize>();
        // Fully validate visible row payloads before constructing a decodable view.
        // Pixel offsets must reference the corresponding y even for decreasing file order.
        let mut previous: Option<usize> = None;
        for (row, entry) in offset_table.chunks_exact(8).enumerate() {
            let at = usize::try_from(u64::from_le_bytes(entry.try_into().unwrap()))
                .map_err(|_| Error::Malformed)?;
            if at < chunks_from {
                return Err(Error::Malformed);
            }
            let mut chunk = file.get(at..).ok_or(Error::Malformed)?;
            if u32le(&mut chunk)? as i32 != data.min[1] + row as i32
                || u32le(&mut chunk)? as usize != row_bytes
            {
                return Err(Error::Malformed);
            }
            take(&mut chunk, row_bytes)?;
            let chunk_bytes = row_bytes + 8;
            if previous.is_some_and(|p| {
                if increasing {
                    p + chunk_bytes > at
                } else {
                    at + chunk_bytes > p
                }
            }) {
                return Err(Error::Malformed);
            }
            previous = Some(at);
        }
        Ok(Self {
            file,
            offset_table,
            channels,
            data,
            display,
            width,
            height,
        })
    }

    pub const fn windows(&self) -> (Window, Window) {
        (self.data, self.display)
    }
    pub const fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// Preserves FLOAT bit patterns and expands HALF exactly to binary32.
    pub fn decode(&self, out: &mut ViewMut<'_, [f32; 4]>) -> Result<(), Error> {
        if out.dimensions() != self.dimensions() {
            return Err(Error::Output(SurfaceError::Region));
        }
        for (row, entry) in self.offset_table.chunks_exact(8).enumerate() {
            let at = u64::from_le_bytes(entry.try_into().unwrap()) as usize;
            let mut pixels = &self.file[at + 8..];
            let dst = out.row_mut(row as u16).unwrap();
            dst.fill([0.0, 0.0, 0.0, 1.0]);
            for c in self.channels.into_iter().filter(|c| c.bytes != 0) {
                let plane = take(&mut pixels, usize::from(self.width) * c.bytes)?;
                for (value, sample) in dst.iter_mut().zip(plane.chunks_exact(c.bytes)) {
                    value[c.rgba] = if c.bytes == 4 {
                        f32::from_le_bytes(sample.try_into().unwrap())
                    } else {
                        half(u16::from_le_bytes(sample.try_into().unwrap()))
                    };
                }
            }
        }
        Ok(())
    }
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
