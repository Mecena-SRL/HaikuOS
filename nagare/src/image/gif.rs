//! GIF 87a/89a: decodifica con animazione (ritardi, trasparenza, smaltimento 1/2/3,
//! interlacciamento) e codifica LZW, anche animata, con quantizzazione median cut.
use super::{check_dims, check_frames, quant, u16le, zlib::Bits, Frame};
use crate::{Error, Image, Result};
use alloc::{borrow::Cow, vec, vec::Vec};

/// Primo fotogramma.
pub fn decode(b: &[u8]) -> Result<Image> {
    Ok(frames(b, true)?.swap_remove(0).img)
}

/// Tutti i fotogrammi, già composti sulla tela.
pub fn decode_frames(b: &[u8]) -> Result<Vec<Frame>> {
    frames(b, false)
}

fn table(b: &[u8], p: &mut usize, flags: u8) -> Result<Vec<u32>> {
    if flags & 0x80 == 0 {
        return Ok(Vec::new());
    }
    let n = 2usize << (flags & 7);
    let t = b.get(*p..*p + 3 * n).ok_or(Error::Eof)?;
    *p += 3 * n;
    Ok(t.chunks(3).map(|c| super::argb(255, c[0], c[1], c[2])).collect())
}

/// Concatena i sotto-blocchi a partire da `p`.
fn blocks(b: &[u8], p: &mut usize) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    loop {
        let n = *b.get(*p).ok_or(Error::Eof)? as usize;
        *p += 1;
        if n == 0 {
            return Ok(v);
        }
        v.extend_from_slice(b.get(*p..*p + n).ok_or(Error::Eof)?);
        *p += n;
    }
}

fn frames(b: &[u8], first_only: bool) -> Result<Vec<Frame>> {
    if b.len() < 13 || &b[..3] != b"GIF" {
        return Err(Error::Format);
    }
    let (cw, ch) = (u16le(b, 6)? as u32, u16le(b, 8)? as u32);
    check_dims(cw, ch)?;
    let mut p = 13;
    let gct = table(b, &mut p, b[10])?;
    let mut canvas = vec![0u32; (cw * ch) as usize];
    let mut out = Vec::new();
    let (mut delay, mut transp, mut dispose) = (0u32, None::<u8>, 0u8);
    loop {
        match b.get(p).copied() {
            Some(0x21) => {
                let label = *b.get(p + 1).ok_or(Error::Eof)?;
                p += 2;
                let d = blocks(b, &mut p)?;
                if label == 0xF9 && d.len() >= 4 {
                    dispose = (d[0] >> 2) & 7;
                    delay = u16::from_le_bytes([d[1], d[2]]) as u32 * 10;
                    transp = if d[0] & 1 != 0 { Some(d[3]) } else { None };
                }
            }
            Some(0x2C) => {
                let (fx, fy, fw, fh) = (u16le(b, p + 1)? as u32, u16le(b, p + 3)? as u32, u16le(b, p + 5)? as u32, u16le(b, p + 7)? as u32);
                let flags = *b.get(p + 9).ok_or(Error::Eof)?;
                p += 10;
                let lct = table(b, &mut p, flags)?;
                let pal = if lct.is_empty() { &gct } else { &lct };
                let min = *b.get(p).ok_or(Error::Eof)?;
                p += 1;
                let data = blocks(b, &mut p)?;
                // un riquadro più grande dell'intera tela è solo un modo di sprecare memoria
                if min > 11 || fw as u64 * fh as u64 > cw as u64 * ch as u64 {
                    return Err(Error::Corrupt);
                }
                if !first_only {
                    check_frames(out.len() + 1, cw, ch)?;
                }
                let mut idx = lzw_decode(&data, min, (fw * fh) as usize)?;
                if flags & 0x40 != 0 {
                    idx = deinterlace(&idx, fw as usize, fh as usize);
                }
                let saved = if dispose == 3 { Some(canvas.clone()) } else { None };
                for y in 0..fh.min(ch.saturating_sub(fy)) {
                    for x in 0..fw.min(cw.saturating_sub(fx)) {
                        let i = idx[(y * fw + x) as usize];
                        if Some(i) != transp {
                            canvas[((fy + y) * cw + fx + x) as usize] = pal.get(i as usize).copied().unwrap_or(0xFF00_0000);
                        }
                    }
                }
                if first_only {
                    return Ok(vec![Frame { img: Image { w: cw, h: ch, px: canvas }, delay_ms: delay }]);
                }
                out.push(Frame { img: Image { w: cw, h: ch, px: canvas.clone() }, delay_ms: delay });
                match dispose {
                    2 => {
                        for y in fy.min(ch)..(fy + fh).min(ch) {
                            canvas[(y * cw + fx.min(cw)) as usize..(y * cw + (fx + fw).min(cw)) as usize].fill(0);
                        }
                    }
                    3 => canvas = saved.unwrap(),
                    _ => {}
                }
                (delay, transp, dispose) = (0, None, 0);
            }
            Some(0x3B) | None if !out.is_empty() => return Ok(out),
            None => return Err(Error::Eof),
            _ => return Err(Error::Corrupt),
        }
    }
}

fn deinterlace(idx: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; idx.len()];
    let mut src = idx.chunks(w.max(1));
    for (y0, dy) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
        for y in (y0..h).step_by(dy) {
            if let Some(r) = src.next() {
                out[y * w..y * w + w].copy_from_slice(r);
            }
        }
    }
    out
}

/// Decodifica LZW a `n` indici; dati troncati lasciano zeri (come i browser).
fn lzw_decode(d: &[u8], min: u8, n: usize) -> Result<Vec<u8>> {
    let min = min.max(2) as u32;
    let clear = 1u16 << min;
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut first = [0u8; 4096];
    let mut len = [0u16; 4096];
    for i in 0..clear {
        suffix[i as usize] = i as u8;
        first[i as usize] = i as u8;
        len[i as usize] = 1;
    }
    let mut out = Vec::with_capacity(n);
    let mut b = Bits::new(d);
    let (mut size, mut next, mut prev) = (min + 1, clear + 2, None::<u16>);
    while out.len() < n && !b.over() {
        let code = b.get(size) as u16;
        if code == clear {
            (size, next, prev) = (min + 1, clear + 2, None);
            continue;
        }
        if code == clear + 1 {
            break;
        }
        let Some(pv) = prev else {
            if code >= clear {
                return Err(Error::Corrupt);
            }
            out.push(code as u8);
            prev = Some(code);
            continue;
        };
        let f = match code {
            c if c < next => first[c as usize],
            c if c == next => first[pv as usize],
            _ => return Err(Error::Corrupt),
        };
        if next < 4096 {
            prefix[next as usize] = pv;
            suffix[next as usize] = f;
            first[next as usize] = first[pv as usize];
            len[next as usize] = len[pv as usize] + 1;
            next += 1;
            if next == 1 << size && size < 12 {
                size += 1;
            }
        }
        let l = len[code as usize] as usize;
        let s = out.len();
        out.resize(s + l, 0);
        let mut c = code;
        for k in (s..s + l).rev() {
            out[k] = suffix[c as usize];
            c = prefix[c as usize];
        }
        prev = Some(code);
    }
    out.resize(n, 0);
    Ok(out)
}

// ---------------------------------------------------------------- encode

struct BitOut {
    v: Vec<u8>,
    buf: u32,
    n: u32,
}

impl BitOut {
    fn put(&mut self, c: u32, n: u32) {
        self.buf |= c << self.n;
        self.n += n;
        while self.n >= 8 {
            self.v.push(self.buf as u8);
            self.buf >>= 8;
            self.n -= 8;
        }
    }
}

fn lzw_encode(idx: &[u8], min: u8) -> Vec<u8> {
    let min = min as u32;
    let clear = 1u32 << min;
    const H: usize = 8192;
    let mut keys = vec![0u32; H]; // chiave+1, 0 = vuoto
    let mut vals = vec![0u16; H];
    let mut o = BitOut { v: Vec::new(), buf: 0, n: 0 };
    let (mut size, mut next) = (min + 1, clear + 2);
    o.put(clear, size);
    let Some((&f, rest)) = idx.split_first() else {
        o.put(clear + 1, size);
        return o.v;
    };
    let mut cur = f as u32;
    for &c in rest {
        let key = (cur << 8 | c as u32) + 1;
        let mut h = (key.wrapping_mul(0x9E37_79B1) >> 19) as usize;
        while keys[h] != 0 && keys[h] != key {
            h = (h + 1) & (H - 1);
        }
        if keys[h] == key {
            cur = vals[h] as u32;
            continue;
        }
        o.put(cur, size);
        if next < 4096 {
            keys[h] = key;
            vals[h] = next as u16;
            if next == 1 << size {
                size += 1;
            }
            next += 1;
        } else {
            o.put(clear, size);
            keys.fill(0);
            (size, next) = (min + 1, clear + 2);
        }
        cur = c as u32;
    }
    o.put(cur, size);
    o.put(clear + 1, size);
    if o.n > 0 {
        o.v.push(o.buf as u8);
    }
    o.v
}

/// Indici e palette di un'immagine: esatta se bastano 256 colori, altrimenti
/// median cut (con retinatura se `dither`). Restituisce anche l'indice trasparente.
fn quantize(img: &Image, dither: bool) -> (Vec<u8>, Vec<u32>, Option<u8>) {
    let has_t = img.px.iter().any(|&p| p >> 24 < 128);
    let max = if has_t { 255 } else { 256 };
    let solid: Vec<u32> = img.px.iter().filter(|&&p| p >> 24 >= 128).map(|&p| p | 0xFF00_0000).collect();
    let (mut pal, exact) = match super::png::palette_of(&solid, max) {
        Some(p) => (p, true),
        None => (quant::median_cut(&img.px, max), false),
    };
    if pal.is_empty() {
        pal.push(0xFF00_0000);
    }
    let t = if has_t { pal.push(0); Some((pal.len() - 1) as u8) } else { None };
    let idx = quant::remap(&img.px, img.w as usize, &pal[..pal.len() - has_t as usize], t, dither && !exact);
    (idx, pal, t)
}

/// Codifica un'immagine fissa. `quality` > 0 attiva la retinatura.
pub fn encode(img: &Image, quality: u8) -> Result<Vec<u8>> {
    write(&[(img, 0)], quality, false)
}

/// Codifica un'animazione (ripetuta all'infinito). I fotogrammi devono avere le
/// dimensioni del primo; senza trasparenze si scrive solo il rettangolo cambiato.
pub fn encode_frames(frames: &[Frame], quality: u8) -> Result<Vec<u8>> {
    write(&frames.iter().map(|f| (&f.img, f.delay_ms)).collect::<Vec<_>>(), quality, true)
}

fn write(frames: &[(&Image, u32)], quality: u8, anim: bool) -> Result<Vec<u8>> {
    let first = frames.first().ok_or(Error::Corrupt)?.0;
    let (w, h) = (first.w, first.h);
    if w > 65535 || h > 65535 || frames.iter().any(|f| (f.0.w, f.0.h) != (w, h) || f.0.px.len() != (w * h) as usize) {
        return Err(Error::Unsupported);
    }
    let mut o = b"GIF89a".to_vec();
    o.extend_from_slice(&(w as u16).to_le_bytes());
    o.extend_from_slice(&(h as u16).to_le_bytes());
    o.extend_from_slice(&[0x70, 0, 0]);
    if anim {
        o.extend_from_slice(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
    }
    let opaque = frames.iter().all(|f| super::opaque(f.0));
    for (k, &(img, delay)) in frames.iter().enumerate() {
        // rettangolo cambiato rispetto al fotogramma precedente (solo se opachi)
        let (mut x0, mut y0, mut x1, mut y1) = (0, 0, w, h);
        if anim && opaque && k > 0 {
            let prev = &frames[k - 1].0.px;
            let diff = |x: u32, y: u32| prev[(y * w + x) as usize] != img.px[(y * w + x) as usize];
            (x0, y0, x1, y1) = (w, h, 0, 0);
            for y in 0..h {
                for x in 0..w {
                    if diff(x, y) {
                        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                    }
                }
            }
            if x1 == 0 {
                (x0, y0, x1, y1) = (0, 0, 1, 1);
            }
        }
        let sub = if (x0, y0, x1, y1) == (0, 0, w, h) { Cow::Borrowed(img) } else { Cow::Owned(super::ops::crop(img, x0, y0, x1 - x0, y1 - y0)) };
        let (idx, pal, t) = quantize(&sub, quality > 0);
        if anim || t.is_some() {
            let disp = if opaque { 1 } else { 2 };
            let d = ((delay + 5) / 10).min(65535) as u16;
            o.extend_from_slice(&[0x21, 0xF9, 4, disp << 2 | t.is_some() as u8]);
            o.extend_from_slice(&d.to_le_bytes());
            o.extend_from_slice(&[t.unwrap_or(0), 0]);
        }
        let bits = (32 - (pal.len() as u32 - 1).leading_zeros()).max(1);
        o.push(0x2C);
        for v in [x0, y0, x1 - x0, y1 - y0] {
            o.extend_from_slice(&(v as u16).to_le_bytes());
        }
        o.push(0x80 | (bits - 1) as u8);
        for i in 0..1usize << bits {
            let c = pal.get(i).copied().unwrap_or(0);
            o.extend_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8]);
        }
        let min = bits.max(2) as u8;
        o.push(min);
        for c in lzw_encode(&idx, min).chunks(255) {
            o.push(c.len() as u8);
            o.extend_from_slice(c);
        }
        o.push(0);
    }
    o.push(0x3B);
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn lzw_roundtrip() {
        let mut s = 1u32;
        let data: Vec<u8> = (0..50_000)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                if i % 1000 < 500 { (i / 50 % 4) as u8 } else { (s >> 28) as u8 }
            })
            .collect();
        for min in [4, 8] {
            let e = lzw_encode(&data, min);
            assert_eq!(lzw_decode(&e, min, data.len()).unwrap(), data);
        }
    }

    #[test]
    fn exact_roundtrip() {
        let mut img = Image::new(40, 30);
        img.px.iter_mut().enumerate().for_each(|(i, p)| *p = [0xFFFF_0000, 0xFF00_FF00, 0, 0xFF12_3456][(i / 7) % 4]);
        let e = encode(&img, 80).unwrap();
        assert_eq!(decode(&e).unwrap(), img);
    }

    #[test]
    fn photo_close() {
        let img = pattern(80, 60, false);
        let got = decode(&encode(&img, 0).unwrap()).unwrap();
        assert!(maxdiff(&got, &img) < 40);
        let got = decode(&encode(&img, 80).unwrap()).unwrap();
        assert!(maxdiff(&got, &img) < 60);
    }

    #[test]
    fn anim_roundtrip() {
        for alpha in [false, true] {
            let frames: Vec<Frame> = (0..4)
                .map(|k| {
                    let mut img = Image::new(24, 16);
                    img.px.iter_mut().enumerate().for_each(|(i, p)| {
                        *p = if alpha && i % 5 == 0 { 0 } else { [0xFFFF_0000, 0xFF00_00FF][(i + k) / 9 % 2] }
                    });
                    img.px[k * 30] = 0xFF00_FF00;
                    Frame { img, delay_ms: 30 + 10 * k as u32 }
                })
                .collect();
            let got = decode_frames(&encode_frames(&frames, 50).unwrap()).unwrap();
            assert_eq!(got, frames);
        }
    }

    #[test]
    fn reference_files() {
        for (f, want) in [fixture!("gif_photo.gif"), fixture!("gif_few_i.gif")] {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0);
        }
        for (f, want) in [fixture!("gif_anim.gif"), fixture!("gif_anim_im.gif")] {
            let got = decode_frames(f).unwrap();
            assert_eq!(got.len(), want.len());
            for (g, w) in got.iter().zip(&want) {
                assert_eq!(g.delay_ms, w.delay_ms);
                assert_eq!(maxdiff(&g.img, &w.img), 0);
            }
        }
    }
}
