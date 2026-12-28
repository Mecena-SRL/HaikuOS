//! Le immagini di una pagina: JPEG, dati grezzi a 1-16 bit, maschere e trasparenza.
use crate::color::Space;
use crate::obj::{get, Dict, File, Obj};
use alloc::vec;
use alloc::vec::Vec;

pub struct Image {
    pub w: usize,
    pub h: usize,
    /// 0xAARRGGBB, non premoltiplicato.
    pub px: Vec<u32>,
    /// Maschera a un bit: prende il colore corrente.
    pub stencil: bool,
}

const MAX_PIXELS: usize = 1 << 25;

/// `d` il dizionario, `data` i byte già senza i filtri generali.
pub fn decode(f: &File, d: &Dict, data: &[u8], res: &Dict, depth: u8) -> Option<Image> {
    let key = |a: &str, b: &str| {
        let o = f.key(d, a);
        if matches!(o, Obj::Null) {
            f.key(d, b)
        } else {
            o
        }
    };
    let (mut w, mut h) = (key("Width", "W").int().max(0) as usize, key("Height", "H").int().max(0) as usize);
    if w == 0 || h == 0 || w.saturating_mul(h) > MAX_PIXELS {
        return None;
    }
    let filter = match key("Filter", "F") {
        Obj::Arr(a) => a.last().map(|o| f.resolve(o)).unwrap_or_default(),
        o => o,
    };
    let stencil = matches!(key("ImageMask", "IM"), Obj::Bool(true));
    let decode: Vec<f32> = key("Decode", "D").arr().iter().map(|o| o.num() as f32).collect();
    let mut px;
    match filter.name() {
        b"DCTDecode" | b"DCT" => {
            let img = prisma::image::decode(data).ok()?;
            (w, h) = (img.w as usize, img.h as usize);
            px = img.px;
            px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
        }
        b"JPXDecode" | b"JBIG2Decode" => return None,
        _ => {
            let bpc = if stencil { 1 } else { key("BitsPerComponent", "BPC").int().clamp(1, 16) as usize };
            let space = if stencil { Space::Gray } else { Space::load(f, &key("ColorSpace", "CS"), res, 0) };
            let n = space.n().clamp(1, 32);
            let stride = (w * n * bpc).div_ceil(8);
            let max = ((1u32 << bpc) - 1) as f32;
            let indexed = matches!(space, Space::Indexed(_));
            let range = |k: usize| match decode.get(2 * k..2 * k + 2) {
                Some(r) => (r[0], r[1]),
                None if indexed => (0.0, max),
                None => (0.0, 1.0),
            };
            let ranges: Vec<(f32, f32)> = (0..n).map(range).collect();
            // Color key: campioni dentro gli intervalli = trasparenti.
            let ckey: Vec<u32> = f.key(d, "Mask").arr().iter().map(|o| o.int() as u32).collect();
            let color = |s: &[u32]| {
                let c: Vec<f32> = s.iter().zip(&ranges).map(|(&v, r)| r.0 + v as f32 / max * (r.1 - r.0)).collect();
                let hole = ckey.len() == 2 * n && s.iter().enumerate().all(|(k, &v)| v >= ckey[2 * k] && v <= ckey[2 * k + 1]);
                if stencil {
                    // 0 = dipingi (con Decode normale).
                    if c[0] < 0.5 {
                        0xFF00_0000
                    } else {
                        0
                    }
                } else {
                    space.color(&c) | if hole { 0 } else { 0xFF00_0000 }
                }
            };
            // Un componente solo: tavola pronta.
            let lut: Vec<u32> = if n == 1 && bpc <= 8 { (0..1u32 << bpc).map(|v| color(&[v])).collect() } else { Vec::new() };
            px = vec![0u32; w * h];
            let mut s = vec![0u32; n];
            let mut last = (vec![u32::MAX; n], 0);
            for y in 0..h {
                let Some(row) = data.get(y * stride..(y + 1) * stride) else { break };
                for x in 0..w {
                    for (k, s) in s.iter_mut().enumerate() {
                        let bit = (x * n + k) * bpc;
                        *s = match bpc {
                            8 => row[bit / 8] as u32,
                            16 => (row[bit / 8] as u32) << 8 | row[bit / 8 + 1] as u32,
                            _ => (row[bit / 8] >> (8 - bpc - bit % 8)) as u32 & ((1 << bpc) - 1),
                        };
                    }
                    px[y * w + x] = if !lut.is_empty() {
                        lut[s[0] as usize]
                    } else {
                        if last.0 != s {
                            last = (s.clone(), color(&s));
                        }
                        last.1
                    };
                }
            }
        }
    }
    let mut img = Image { w, h, px, stencil };
    // Trasparenza morbida o maschera a parte, anche di misura diversa.
    let soft = get(d, "SMask").clone();
    let hard = get(d, "Mask").clone();
    let (mask, is_soft) = if matches!(soft, Obj::Null) { (hard, false) } else { (soft, true) };
    if depth == 0 {
        if let Obj::Stream(md, ..) = f.resolve(&mask) {
            if let Some(m) = f.stream_data(&mask).and_then(|data| decode_mask(f, &md, &data, res)) {
                for y in 0..img.h {
                    for x in 0..img.w {
                        let v = m.px[y * m.h / img.h * m.w + x * m.w / img.w];
                        let a = if is_soft { v & 255 } else { v >> 24 };
                        let p = &mut img.px[y * img.w + x];
                        *p = *p & 0xFF_FFFF | a << 24;
                    }
                }
            }
        }
    }
    Some(img)
}

fn decode_mask(f: &File, d: &Dict, data: &[u8], res: &Dict) -> Option<Image> {
    decode(f, d, data, res, 1)
}
