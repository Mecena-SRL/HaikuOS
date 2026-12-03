//! Netpbm: PBM/PGM/PPM (P1..P6, ASCII e binari, fino a 16 bit) e PAM (P7).
use super::{argb, check_dims, Format};
use crate::{Error, Image, Result};
use alloc::{format, vec::Vec};

struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}

impl Rd<'_> {
    /// Salta spazi e commenti `#`.
    fn ws(&mut self) {
        while let Some(&c) = self.b.get(self.p) {
            if c == b'#' {
                while self.b.get(self.p).is_some_and(|&c| c != b'\n') {
                    self.p += 1;
                }
            } else if c.is_ascii_whitespace() {
                self.p += 1;
            } else {
                break;
            }
        }
    }
    fn word(&mut self) -> &[u8] {
        self.ws();
        let s = self.p;
        while self.b.get(self.p).is_some_and(|c| !c.is_ascii_whitespace()) {
            self.p += 1;
        }
        &self.b[s..self.p]
    }
    fn num(&mut self) -> Result<u32> {
        let w = self.word();
        if w.is_empty() || w.len() > 9 || !w.iter().all(u8::is_ascii_digit) {
            return Err(Error::Corrupt);
        }
        Ok(w.iter().fold(0, |a, &d| a * 10 + (d - b'0') as u32))
    }
}

/// Intestazione: (tipo 1..=7, larghezza, altezza, canali, valore massimo, lettore).
fn header(b: &[u8]) -> Result<(u8, u32, u32, u32, u32, Rd<'_>)> {
    let kind = match b.get(..2) {
        Some([b'P', k @ b'1'..=b'7']) => k - b'0',
        _ => return Err(Error::Format),
    };
    let mut r = Rd { b, p: 2 };
    let (w, h, depth, max) = if kind == 7 {
        let (mut w, mut h, mut d, mut m) = (0, 0, 0, 0);
        loop {
            let k = r.word();
            match k {
                b"WIDTH" => w = r.num()?,
                b"HEIGHT" => h = r.num()?,
                b"DEPTH" => d = r.num()?,
                b"MAXVAL" => m = r.num()?,
                b"TUPLTYPE" => {
                    r.word();
                }
                b"ENDHDR" => break,
                _ => return Err(Error::Corrupt),
            }
        }
        (w, h, d, m)
    } else {
        let (w, h) = (r.num()?, r.num()?);
        let m = if kind == 1 || kind == 4 { 1 } else { r.num()? };
        (w, h, [1, 1, 3, 1, 1, 3][kind as usize - 1], m)
    };
    Ok((kind, w, h, depth, max, r))
}

/// Solo le dimensioni, dall'intestazione.
pub fn dims(b: &[u8]) -> Option<(u32, u32)> {
    header(b).ok().map(|h| (h.1, h.2))
}

pub fn decode(b: &[u8]) -> Result<Image> {
    let (kind, w, h, depth, max, mut r) = header(b)?;
    check_dims(w, h)?;
    if !(1..=4).contains(&depth) || max == 0 || max > 65535 {
        return Err(Error::Corrupt);
    }
    let (n, ch) = ((w * h) as usize, depth as usize);
    let sc = |v: u32| ((v.min(max) * 255 + max / 2) / max) as u8;
    let pix = |c: &[u32]| match ch {
        1 => argb(255, sc(c[0]), sc(c[0]), sc(c[0])),
        2 => argb(sc(c[1]), sc(c[0]), sc(c[0]), sc(c[0])),
        3 => argb(255, sc(c[0]), sc(c[1]), sc(c[2])),
        _ => argb(sc(c[3]), sc(c[0]), sc(c[1]), sc(c[2])),
    };
    let px: Vec<u32> = match kind {
        1..=3 => {
            // ogni campione ASCII occupa almeno un byte: niente allocazioni oltre il file
            if n * ch > b.len() {
                return Err(Error::Eof);
            }
            let mut px = Vec::with_capacity(n);
            let mut c = [0u32; 4];
            for _ in 0..n {
                for v in &mut c[..ch] {
                    *v = if kind == 1 {
                        r.ws();
                        let d = *b.get(r.p).ok_or(Error::Eof)?;
                        r.p += 1;
                        (d != b'1') as u32
                    } else {
                        r.num()?
                    };
                }
                px.push(pix(&c));
            }
            px
        }
        4 => {
            let rl = (w as usize).div_ceil(8);
            let d = b.get(r.p + 1..r.p + 1 + rl * h as usize).ok_or(Error::Eof)?;
            (0..n).map(|i| pix(&[!(d[i / w as usize * rl + i % w as usize / 8] >> (7 - i % w as usize % 8)) as u32 & 1])).collect()
        }
        _ => {
            let bs = if max > 255 { 2 } else { 1 };
            let d = b.get(r.p + 1..r.p + 1 + n * ch * bs).ok_or(Error::Eof)?;
            let mut c = [0u32; 4];
            d.chunks_exact(ch * bs)
                .map(|t| {
                    for (k, v) in c[..ch].iter_mut().enumerate() {
                        *v = if bs == 1 { t[k] as u32 } else { u16::from_be_bytes([t[2 * k], t[2 * k + 1]]) as u32 };
                    }
                    pix(&c)
                })
                .collect()
        }
    };
    Ok(Image { w, h, px })
}

/// P6 (Ppm), P5 (Pgm, luminanza BT.601) o P7 RGB_ALPHA (Pam).
pub fn encode(img: &Image, f: Format) -> Vec<u8> {
    let (w, h) = (img.w, img.h);
    let (hdr, ch) = match f {
        Format::Pgm => (format!("P5\n{w} {h}\n255\n"), 1),
        Format::Pam => (format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"), 4),
        _ => (format!("P6\n{w} {h}\n255\n"), 3),
    };
    let mut o = hdr.into_bytes();
    o.reserve(img.px.len() * ch);
    for &p in &img.px {
        let [b, g, r, a] = p.to_le_bytes();
        match ch {
            1 => o.push(((r as u32 * 299 + g as u32 * 587 + b as u32 * 114 + 500) / 1000) as u8),
            3 => o.extend_from_slice(&[r, g, b]),
            _ => o.extend_from_slice(&[r, g, b, a]),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::testutil::{maxdiff, pattern};

    #[test]
    fn roundtrip() {
        let img = pattern(20, 10, true);
        assert_eq!(decode(&encode(&img, Format::Pam)).unwrap(), img);
        let op = pattern(20, 10, false);
        assert_eq!(decode(&encode(&op, Format::Ppm)).unwrap(), op);
        let g = decode(&encode(&op, Format::Pgm)).unwrap();
        assert_eq!(g.px[0], 0xFF05_0505); // (0, 0, 40) → luma 5
    }

    #[test]
    fn ascii_with_comments() {
        let img = decode(b"P3 # commento\n2 1 # altro\n15\n15 0 0  0 0 15").unwrap();
        assert_eq!(img.px, [0xFFFF_0000, 0xFF00_00FF]);
        let bw = decode(b"P1\n3 1\n101").unwrap();
        assert_eq!(bw.px, [0xFF00_0000, 0xFFFF_FFFF, 0xFF00_0000]);
    }

    #[test]
    fn reference_files() {
        let all = [
            fixture!("pnm_p6.ppm"),
            fixture!("pnm_p3.ppm"),
            fixture!("pnm_p6_16.ppm"),
            fixture!("pnm_p5.pgm"),
            fixture!("pnm_p2.pgm"),
            fixture!("pnm_p4.pbm"),
            fixture!("pnm_p1.pbm"),
            fixture!("pnm_rgba.pam"),
        ];
        for (i, (f, want)) in all.iter().enumerate() {
            assert_eq!(maxdiff(&decode(f).unwrap(), &want[0].img), 0, "fixture {i}");
        }
    }
}
