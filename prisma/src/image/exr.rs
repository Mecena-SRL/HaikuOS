//! OpenEXR in scrittura, per i fotogrammi degli effetti: righe, mezzi float (16 bit) lineari, compressione ZIP a
//! blocchi di 16 righe, col timecode. Il formato è descritto su openexr.com.
use super::zlib;
use crate::timecode::Timecode;
use crate::{Error, Image, Result};
use alloc::vec::Vec;

/// Da float a mezzo float, arrotondando al più vicino.
pub fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = (b >> 16 & 0x8000) as u16;
    let a = b & 0x7FFF_FFFF;
    sign | match a {
        0x7F80_0001.. => 0x7E00,
        // oltre il massimo: infinito
        0x4780_0000.. => 0x7C00,
        0x3880_0000.. => ((a - 0x3800_0000 + 0x0FFF + (a >> 13 & 1)) >> 13) as u16,
        // troppo piccoli per l'esponente: senza il primo uno implicito
        0x3300_0000.. => {
            let (m, shift) = (a & 0x007F_FFFF | 0x0080_0000, 126 - (a >> 23));
            ((m + (1 << (shift - 1)) - 1 + (m >> shift & 1)) >> shift) as u16
        }
        _ => 0,
    }
}

fn attr(o: &mut Vec<u8>, name: &str, kind: &str, v: &[u8]) {
    for s in [name, kind] {
        o.extend(s.as_bytes());
        o.push(0);
    }
    o.extend((v.len() as u32).to_le_bytes());
    o.extend(v);
}

/// `px`: RGB o RGBA lineari, `channels` (3 o 4) valori per pixel, riga per riga.
pub fn encode(w: u32, h: u32, channels: usize, px: &[f32], time: Option<Timecode>) -> Result<Vec<u8>> {
    let (wu, hu) = (w as usize, h as usize);
    if w == 0 || h == 0 || w > 1 << 16 || h > 1 << 16 || !(3..=4).contains(&channels) || Some(px.len()) != wu.checked_mul(hu).and_then(|n| n.checked_mul(channels)) {
        return Err(Error::Unsupported);
    }
    // i canali nel file sono in ordine alfabetico: (nome, posto nel pixel)
    let list: &[(u8, usize)] = if channels == 4 { &[(b'A', 3), (b'B', 2), (b'G', 1), (b'R', 0)] } else { &[(b'B', 2), (b'G', 1), (b'R', 0)] };
    let mut o = Vec::new();
    o.extend([0x76, 0x2F, 0x31, 0x01, 2, 0, 0, 0]);
    let mut ch = Vec::new();
    for &(name, _) in list {
        ch.extend([name, 0]);
        ch.extend([1u32, 0, 1, 1].iter().flat_map(|v| v.to_le_bytes())); // half, passo 1×1
    }
    ch.push(0);
    attr(&mut o, "channels", "chlist", &ch);
    attr(&mut o, "compression", "compression", &[3]);
    let window: Vec<u8> = [0, 0, w - 1, h - 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    attr(&mut o, "dataWindow", "box2i", &window);
    attr(&mut o, "displayWindow", "box2i", &window);
    attr(&mut o, "lineOrder", "lineOrder", &[0]);
    attr(&mut o, "pixelAspectRatio", "float", &1f32.to_le_bytes());
    attr(&mut o, "screenWindowCenter", "v2f", &[0; 8]);
    attr(&mut o, "screenWindowWidth", "float", &1f32.to_le_bytes());
    if let Some(t) = time {
        let [hh, mm, ss, ff] = t.parts().map(|v| (v / 10) << 4 | v % 10);
        let code = u32::from_le_bytes([ff | (t.drop as u8) << 6, ss, mm, hh]);
        attr(&mut o, "timeCode", "timecode", &[code.to_le_bytes(), [0; 4]].concat());
        attr(&mut o, "framesPerSecond", "rational", &[t.rate.0.to_le_bytes(), t.rate.1.to_le_bytes()].concat());
    }
    o.push(0);
    let blocks = hu.div_ceil(16);
    let table = o.len();
    o.resize(table + 8 * blocks, 0);
    for b in 0..blocks {
        let rows = b * 16..(b * 16 + 16).min(hu);
        let mut raw = Vec::with_capacity(rows.len() * wu * channels * 2);
        for y in rows {
            for &(_, c) in list {
                px[y * wu * channels..][..wu * channels].iter().skip(c).step_by(channels).for_each(|&v| raw.extend(half(v).to_le_bytes()));
            }
        }
        // prima i byte pari e poi i dispari, poi le differenze: zlib stringe molto di più
        let mut mixed: Vec<u8> = raw.iter().step_by(2).chain(raw.iter().skip(1).step_by(2)).copied().collect();
        let mut last = mixed[0];
        for v in &mut mixed[1..] {
            let now = *v;
            *v = now.wrapping_sub(last).wrapping_add(128);
            last = now;
        }
        let packed = zlib::compress(&mixed, 4, false);
        let data = if packed.len() < raw.len() { &packed } else { &raw };
        let at = o.len() as u64;
        o[table + 8 * b..][..8].copy_from_slice(&at.to_le_bytes());
        o.extend((b as u32 * 16).to_le_bytes());
        o.extend((data.len() as u32).to_le_bytes());
        o.extend(data);
    }
    Ok(o)
}

/// Un fotogramma a 8 bit sRGB (o Rec. 709 mostrato come sRGB) portato in lineare.
pub fn from_image(img: &Image, time: Option<Timecode>) -> Result<Vec<u8>> {
    let table: Vec<f32> = (0..256)
        .map(|v| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { super::ops::m::pow((v + 0.055) / 1.055, 2.4) }
        })
        .collect();
    let alpha = img.px.iter().any(|p| p >> 24 != 255);
    let px: Vec<f32> = img
        .px
        .iter()
        .flat_map(|&p| {
            let c = |s: u32| table[(p >> s) as usize & 255];
            [c(16), c(8), c(0), (p >> 24) as f32 / 255.0].into_iter().take(3 + alpha as usize)
        })
        .collect();
    encode(img.w, img.h, 3 + alpha as usize, &px, time)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::process::Command;

    #[test]
    fn half_floats() {
        for (v, h) in [(0.0, 0), (1.0, 0x3C00), (-2.0, 0xC000), (65504.0, 0x7BFF), (1e9, 0x7C00), (6.1035156e-5, 0x0400), (5.9604645e-8, 1), (0.5 + 1.0 / 4096.0, 0x3800)] {
            assert_eq!(half(v), h, "{v}");
        }
    }

    #[test]
    fn readable_by_ffmpeg() {
        let (w, h) = (37u32, 21u32);
        let px: Vec<f32> = (0..w * h * 3).map(|i| (i % 97) as f32 / 64.0).collect();
        let t = Timecode { frame: 90000, rate: (25, 1), drop: false };
        let file = encode(w, h, 3, &px, Some(t)).unwrap();
        if Command::new("ffmpeg").arg("-version").output().is_ok() {
            let path = std::env::temp_dir().join(std::format!("prisma-{}.exr", std::process::id()));
            std::fs::write(&path, &file).unwrap();
            let o = Command::new("ffmpeg").args(["-v", "error", "-xerror", "-i"]).arg(&path).args(["-f", "rawvideo", "-pix_fmt", "gbrpf32le", "-"]).output().unwrap();
            assert!(o.status.success() && o.stderr.is_empty(), "{}", std::string::String::from_utf8_lossy(&o.stderr));
            let got: Vec<f32> = o.stdout.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
            // piani G, B, R
            let n = (w * h) as usize;
            for i in 0..n {
                for (plane, c) in [(0, 1), (1, 2), (2, 0)] {
                    assert!((got[plane * n + i] - px[i * 3 + c]).abs() < 1e-3, "{i} {c}");
                }
            }
            let _ = std::fs::remove_file(path);
        }
    }
}
