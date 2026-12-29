//! Scrivere DNxHR (VC-3, SMPTE ST 2019-1): i profili a 8 bit 4:2:2, LB, SQ e HQ, a dimensione fissa per fotogramma.
//! Il fotogramma 4:2:0 di prisma viene alzato a 4:2:2 ripetendo le righe di colore.

use super::dnx_tab as t;
use super::h264::enc::Bits;
use super::{Frame, Matrix};
use crate::container::{Codec, Track};
use crate::image::jpeg::{fdct1, ZZ};
use crate::{Error, Result};
use alloc::{vec, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Bassa banda, per montare (circa 45 Mbit/s a 1080p29,97).
    Lb,
    /// Qualità standard (145 Mbit/s).
    Sq,
    /// Alta qualità (220 Mbit/s).
    Hq,
}

/// Guadagni della DCT veloce di AAN: cos(kπ/16)·√2.
const AAN: [f32; 8] = [1.0, 1.387_039_8, 1.306_563, 1.175_875_6, 1.0, 0.785_694_96, 0.541_196_1, 0.275_899_4];

fn pick<T>(hq: bool, a: T, b: T) -> T {
    if hq { a } else { b }
}

/// Codice e lunghezza di ogni simbolo.
type Code = (u16, u8);

fn codes<const N: usize>(lens: &[u8; 16], syms: impl Iterator<Item = usize>) -> [Code; N] {
    let mut out = [(0, 0); N];
    let (mut code, mut syms) = (0u32, syms);
    for (len, &n) in (1..).zip(lens) {
        code <<= 1;
        for s in syms.by_ref().take(n as usize) {
            out[s] = (code as u16, len);
            code += 1;
        }
    }
    out
}

/// Un macroblocco: 8 blocchi in ordine zigzag, DC già intero, AC diviso per il peso (manca solo la scala).
type Mb = [[f32; 64]; 8];

pub struct DnxEncoder {
    w: u32,
    h: u32,
    mbs: (usize, usize),
    cid: u32,
    /// Scala del fotogramma precedente.
    last: u32,
    size: usize,
    head: usize,
    weights: [[f32; 64]; 2],
    amp: [Code; 257],
    run: [Code; 63],
    dc: [Code; 12],
}

impl DnxEncoder {
    /// Larghezza pari, lati fino a 16384.
    pub fn new(w: u32, h: u32, p: Profile) -> Result<DnxEncoder> {
        if w == 0 || h == 0 || w % 2 != 0 || w > 16384 || h > 16384 {
            return Err(Error::Unsupported);
        }
        let mbs = (w.div_ceil(16) as usize, h.div_ceil(16) as usize);
        let cid = match p {
            Profile::Lb => 1274,
            Profile::Sq => 1273,
            Profile::Hq => 1272,
        };
        let size = Self::size(w, h, p);
        let hq = p == Profile::Hq;
        let weights = [pick(hq, &t::HQ_LUMA, &t::SQ_LUMA), pick(hq, &t::HQ_CHROMA, &t::SQ_CHROMA)].map(|q| {
            core::array::from_fn(|k| {
                let n = ZZ[k] as usize;
                let aan = 8.0 * AAN[n % 8] * AAN[n / 8];
                if k == 0 { 1.0 / aan } else { 32.0 / (aan * q[n] as f32) }
            })
        });
        Ok(DnxEncoder {
            w,
            h,
            mbs,
            cid,
            last: 16,
            size,
            head: 640.max(0x170 + 4 * mbs.1),
            weights,
            amp: codes(pick(hq, &t::HQ_AMP_LENS, &t::SQ_AMP_LENS), pick(hq, &t::HQ_AMP, &t::SQ_AMP).iter().map(|&s| s as usize)),
            run: codes(pick(hq, &t::HQ_RUN_LENS, &t::SQ_RUN_LENS), pick(hq, &t::HQ_RUN, &t::SQ_RUN).iter().map(|&s| s as usize)),
            dc: codes(pick(hq, &t::HQ_DC_LENS, &t::SQ_DC_LENS), pick(hq, &t::HQ_DC, &t::SQ_DC).iter().map(|&s| s as usize)),
        })
    }

    /// Quanti byte pesa un fotogramma: la misura di riferimento a 1920×1080, poi in proporzione (formula 9.1).
    pub fn size(w: u32, h: u32, p: Profile) -> usize {
        let c0 = match p {
            Profile::Lb => 188_416,
            Profile::Sq => 606_208,
            Profile::Hq => 917_504,
        };
        ((c0 * (w.div_ceil(16) as u64 * h.div_ceil(16) as u64) / 8160 + 2048) / 4096 * 4096).max(8192) as usize
    }

    /// Byte di ogni fotogramma.
    pub fn frame_size(&self) -> usize {
        self.size
    }

    pub fn track(&self, timescale: u32) -> Track {
        Track { id: 1, codec: Codec::Dnx, video: true, w: self.w, h: self.h, timescale, codec_private: self.cid.to_be_bytes().to_vec(), ..Default::default() }
    }

    /// Le trasformate di una riga di macroblocchi.
    fn row(&self, f: &Frame, row: usize) -> Vec<Mb> {
        let (w, h) = (self.w as usize, self.h as usize);
        let (cw, ch) = f.chroma();
        let block = |p: usize, x0: usize, y0: usize| -> [f32; 64] {
            let (pl, pw, ph, stride) = match p {
                0 => (&f.y, w, h, w),
                1 => (&f.u, cw, ch, cw),
                _ => (&f.v, cw, ch, cw),
            };
            let mut d: [f32; 64] = core::array::from_fn(|i| {
                let (x, y) = ((x0 + i % 8).min(pw - 1), y0 + i / 8);
                let y = if p == 0 { y } else { y / 2 };
                let v = pl[y.min(ph - 1) * stride + x] as f32 - 128.0;
                match (f.colors.full, p) {
                    // VC-3 vuole la gamma limitata
                    (true, 0) => (v + 128.0) * (219.0 / 255.0) - 112.0,
                    (true, _) => v * (224.0 / 255.0),
                    _ => v,
                }
            });
            (0..8).for_each(|i| fdct1(&mut d, i * 8, 1));
            (0..8).for_each(|i| fdct1(&mut d, i, 8));
            let q = &self.weights[(p > 0) as usize];
            let mut o: [f32; 64] = core::array::from_fn(|k| d[ZZ[k] as usize] * q[k]);
            o[0] = ((o[0] + if o[0] < 0.0 { -0.5 } else { 0.5 }) as i32).clamp(-1024, 1023) as f32;
            o
        };
        (0..self.mbs.0)
            .map(|x| {
                let (x, y) = (x * 16, row * 16);
                let (c, l) = (x / 2, |dx, dy| block(0, x + dx, y + dy));
                [l(0, 0), l(8, 0), block(1, c, y), block(2, c, y), l(0, 8), l(8, 8), block(1, c, y + 8), block(2, c, y + 8)]
            })
            .collect()
    }

    /// I bit di un macroblocco con scala `q`, passati a `put`. `dc` è la predizione di Y, Cb e Cr.
    fn mb(&self, mb: &Mb, q: u32, dc: &mut [i32; 3], put: &mut impl FnMut(u32, u32)) {
        put(12, q << 1);
        let inv = 1.0 / q as f32;
        for (b, k) in mb.iter().zip([0, 0, 1, 2, 0, 0, 1, 2]) {
            let e = b[0] as i32 - core::mem::replace(&mut dc[k], b[0] as i32);
            let n = 32 - e.unsigned_abs().leading_zeros();
            put(self.dc[n as usize].1 as u32, self.dc[n as usize].0 as u32);
            put(n, if e < 0 { e - 1 } else { e } as u32);
            let mut zeros = 0;
            for &c in &b[1..] {
                let v = c * inv;
                let a = (v.abs() as u32).min(1023);
                if a == 0 {
                    zeros += 1;
                    continue;
                }
                let p = (a - 1) >> 6;
                let sym = (a - 1 - 64 * p) as usize + 64 * (zeros > 0) as usize + 128 * (p > 0) as usize;
                put(self.amp[sym].1 as u32, self.amp[sym].0 as u32);
                put(1, (v < 0.0) as u32);
                if p > 0 {
                    put(4, p);
                }
                if zeros > 0 {
                    put(self.run[zeros].1 as u32, self.run[zeros].0 as u32);
                    zeros = 0;
                }
            }
            put(self.amp[256].1 as u32, self.amp[256].0 as u32);
        }
    }

    /// Bit di ogni macroblocco di una riga con scala `q`.
    fn count(&self, row: &[Mb], q: u32) -> Vec<u32> {
        let mut dc = [0; 3];
        row.iter()
            .map(|m| {
                let mut n = 0;
                self.mb(m, q, &mut dc, &mut |l, _| n += l);
                n
            })
            .collect()
    }

    /// Un fotogramma, sempre di [`DnxEncoder::frame_size`] byte.
    pub fn encode(&mut self, f: &Frame) -> Result<Vec<u8>> {
        if (f.w, f.h) != (self.w, self.h) {
            return Err(Error::Unsupported);
        }
        let mut rows: Vec<(usize, Vec<Mb>, Vec<u32>, Vec<u8>)> = (0..self.mbs.1).map(|y| (y, Vec::new(), Vec::new(), Vec::new())).collect();
        hvideo::share(&mut rows, |r| r.1 = self.row(f, r.0));
        let room = self.size - self.head - 4;
        let bytes = |bits: &[u32]| (bits.iter().sum::<u32>() as usize).div_ceil(32) * 4;
        // la scala più fine che ci sta per tutti: si parte da quella del fotogramma prima, che di solito è vicina
        let (mut lo, mut hi, mut q, mut step) = (1, 2048, self.last, 1);
        let mut seen = (false, false);
        while lo < hi {
            hvideo::share(&mut rows, |r| r.2 = self.count(&r.1, q));
            if rows.iter().map(|r| bytes(&r.2)).sum::<usize>() <= room {
                (hi, seen.1) = (q, true);
            } else {
                (lo, seen.0) = (q + 1, true);
            }
            // finché non è stretta da due parti si allunga il passo, poi si dimezza
            q = match seen {
                (true, true) => (lo + hi) / 2,
                (true, false) => (lo + step).min(2047),
                _ => hi.saturating_sub(step).max(lo),
            };
            step *= 2;
        }
        let q = lo;
        self.last = q.min(2047);
        if q > 2047 {
            return Err(Error::Unsupported);
        }
        hvideo::share(&mut rows, |r| r.2 = self.count(&r.1, q));
        // lo spazio avanzato va ai primi macroblocchi, con un passo più fine
        let mut used: usize = rows.iter().map(|r| bytes(&r.2)).sum();
        let mut scale = vec![q; self.mbs.0 * self.mbs.1];
        if q > 1 {
            let mut fine: Vec<_> = rows.iter().map(|r| (r, Vec::new())).collect();
            hvideo::share(&mut fine, |(r, n)| *n = self.count(&r.1, q - 1));
            let fine: Vec<Vec<u32>> = fine.into_iter().map(|x| x.1).collect();
            'all: for (y, (r, n)) in rows.iter_mut().zip(fine).enumerate() {
                for (x, n) in n.into_iter().enumerate() {
                    let was = (bytes(&r.2), r.2[x]);
                    r.2[x] = n;
                    let now = used + bytes(&r.2) - was.0;
                    if now > room {
                        r.2[x] = was.1;
                        break 'all;
                    }
                    used = now;
                    scale[y * self.mbs.0 + x] = q - 1;
                }
            }
        }
        hvideo::share(&mut rows, |r| {
            let (mut b, mut dc) = (Bits::default(), [0; 3]);
            for (m, &q) in r.1.iter().zip(&scale[r.0 * self.mbs.0..]) {
                self.mb(m, q, &mut dc, &mut |l, v| b.put(l, v));
            }
            b.put((32 - (b.v.len() as u32 * 8 + b.n) % 32) % 32, 0);
            r.3 = b.v;
        });

        let mut o = vec![0; self.size];
        o[..5].copy_from_slice(&[0, 0, (self.head >> 8) as u8, self.head as u8, 3]);
        o[5..8].copy_from_slice(&[0x01, 0x80, 0xA0]);
        let (w, h) = ((self.w as u16).to_be_bytes(), (self.h as u16).to_be_bytes());
        o[0x18..0x1A].copy_from_slice(&h);
        o[0x1A..0x1C].copy_from_slice(&w);
        o[0x1D..0x1F].copy_from_slice(&h);
        o[0x21..0x23].copy_from_slice(&[0x38, 0x88]);
        o[0x28..0x2C].copy_from_slice(&self.cid.to_be_bytes());
        // fotogramma intero, 4:2:2, BT.709 (o «dichiarato fuori» per BT.601)
        o[0x2C] = if f.colors.matrix == Matrix::Bt709 { 0x80 } else { 0x86 };
        o[0x5F] = 0x01;
        o[0x167] = 0x02;
        o[0x16A..0x16C].copy_from_slice(&(4 * self.mbs.1 as u16 + 4).to_be_bytes());
        o[0x16C..0x16E].copy_from_slice(&(self.mbs.1 as u16).to_be_bytes());
        o[0x16F] = 0x10;
        let mut at = 0;
        for r in &rows {
            o[0x170 + 4 * r.0..][..4].copy_from_slice(&(at as u32).to_be_bytes());
            o[self.head + at..][..r.3.len()].copy_from_slice(&r.3);
            at += r.3.len();
        }
        let n = o.len();
        o[n - 4..].copy_from_slice(&[0x60, 0x0D, 0xC0, 0xDE]);
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{format, println, string::String};

    /// Con `ffmpeg` installato: apre il file e ridà l'immagine di partenza.
    #[test]
    fn ffmpeg_reads_it() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join("prisma_dnx");
        std::fs::create_dir_all(&dir).unwrap();
        // lati non multipli di 16, e uno oltre le 68 righe di macroblocchi (intestazione lunga)
        for (w, h, p) in [(1280, 720, Profile::Hq), (322, 182, Profile::Lb), (256, 1200, Profile::Sq)] {
            let mut f = Frame::new(w, h);
            f.colors.matrix = Matrix::Bt709;
            let mut seed = 1u32;
            for (i, v) in f.y.iter_mut().enumerate() {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                *v = (40 + (i as u32 % w + i as u32 / w) % 150 + (seed >> 29)) as u8;
            }
            let cw = f.chroma().0;
            f.u.iter_mut().enumerate().for_each(|(i, v)| *v = (64 + i % cw % 128) as u8);
            let mut e = DnxEncoder::new(w, h, p).unwrap();
            let data = e.encode(&f).unwrap();
            assert_eq!(data.len(), e.frame_size());
            let (src, out) = (dir.join(format!("{w}.dnxhd")), dir.join(format!("{w}.yuv")));
            std::fs::write(&src, &data).unwrap();
            let ran = std::process::Command::new("ffmpeg").args(["-v", "error", "-xerror", "-y", "-f", "dnxhd", "-i"]).arg(&src).args(["-f", "rawvideo", "-pix_fmt", "yuv422p"]).arg(&out).output().unwrap();
            assert!(ran.status.success() && ran.stderr.is_empty(), "{}", String::from_utf8_lossy(&ran.stderr));
            let got = std::fs::read(&out).unwrap();
            let n = (w * h) as usize;
            assert_eq!(got.len(), 2 * n);
            let psnr = |a: &[u8], b: &[u8]| 10.0 * (65025.0 * a.len() as f64 / a.iter().zip(b).map(|(a, b)| (a.abs_diff(*b) as f64).powi(2)).sum::<f64>().max(1.0)).log10();
            let u: Vec<u8> = got[n..n + n / 2].chunks(cw).step_by(2).flatten().copied().collect();
            let (y, c) = (psnr(&f.y, &got[..n]), psnr(&f.u[..u.len()], &u));
            println!("{w}x{h} {p:?}: Y {y:.1} dB, U {c:.1} dB");
            assert!(y > 38.0 && c > 38.0, "{y} {c}");
        }
    }
}
