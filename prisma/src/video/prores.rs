//! Leggere ProRes (SMPTE RDD 36): 4:2:2 e 4:4:4, progressivo e interlacciato. Il fotogramma esce a 8 bit 4:2:0 come
//! quello di tutti i decoder di prisma; l'alfa non si legge. **Solo lettura**: per scrivere ProRes serve il permesso di Apple.

use super::{Colors, Frame, Matrix};
use crate::codec::VideoDecoder;
use crate::container::Track;
use crate::{image, Error, Result};
use alloc::{boxed::Box, vec, vec::Vec};

/// Posto di ogni coefficiente (in ordine di riga) nella scansione a blocco: progressiva e per i campi.
#[rustfmt::skip]
const SCAN: [[u8; 64]; 2] = [[
     0,  1,  4,  5, 16, 17, 21, 22,  2,  3,  6,  7, 18, 20, 23, 28,  8,  9, 12, 13, 19, 24, 27, 29, 10, 11, 14, 15, 25, 26, 30, 31,
    32, 33, 37, 38, 45, 46, 53, 54, 34, 36, 39, 44, 47, 52, 55, 60, 35, 40, 43, 48, 51, 56, 59, 61, 41, 42, 49, 50, 57, 58, 62, 63,
], [
     0,  2,  8, 10, 32, 34, 35, 41,  1,  3,  9, 11, 33, 36, 40, 42,  4,  6, 12, 14, 37, 39, 43, 49,  5,  7, 13, 15, 38, 44, 48, 50,
    16, 18, 19, 25, 45, 47, 51, 57, 17, 20, 24, 26, 46, 52, 56, 58, 21, 23, 27, 30, 53, 55, 59, 62, 22, 28, 29, 31, 54, 60, 61, 63,
]];

/// Codice combinato Golomb-Rice / esponenziale: (ultimo quoziente di Rice, ordine di Rice, ordine esponenziale).
type Book = (i32, u32, u32);

const fn eg(k: u32) -> Book {
    (-1, 0, k)
}

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// I prossimi 32 bit (zeri dopo la fine).
    fn peek(&self) -> u32 {
        let v = (0..5).fold(0u64, |v, i| v << 8 | self.d.get(self.at / 8 + i).map_or(0, |&b| b as u64));
        (v >> (8 - self.at % 8)) as u32
    }

    fn take(&mut self, n: u32) -> u32 {
        let v = (self.peek() as u64 >> (32 - n)) as u32;
        self.at += n as usize;
        v
    }

    fn code(&mut self, (last, rice, exp): Book) -> Result<u32> {
        let mut q = self.peek().leading_zeros() as i32;
        if q <= last {
            self.at += q as usize + 1;
            return Ok((q as u32) << rice | self.take(rice));
        }
        q -= last + 1;
        let len = q as u32 + exp + 1;
        if q > 20 || len > 32 {
            return Err(Error::Corrupt);
        }
        self.at += (last + 1) as usize + q as usize;
        Ok(self.take(len) - (1 << exp) + (((last + 1) as u32) << rice))
    }

    /// Restano solo zeri di riempimento.
    fn done(&self) -> bool {
        let rem = (self.d.len() * 8).saturating_sub(self.at);
        rem == 0 || rem < 32 && self.peek() >> (32 - rem) == 0
    }
}

/// Coefficienti quantizzati di una componente di una fetta: `blocks` blocchi, ognuno in ordine di scansione.
fn coefficients(data: &[u8], blocks: usize) -> Result<Vec<[i32; 64]>> {
    let mut out = vec![[0i32; 64]; blocks];
    let mut b = Bits { d: data, at: 0 };
    let signed = |s: u32| if s & 1 == 0 { (s >> 1) as i32 } else { -((s >> 1) as i32) - 1 };
    let mut dc = signed(b.code(eg(5))?);
    let mut prev = 3i32;
    out[0][0] = dc;
    for o in &mut out[1..] {
        let book = match prev.unsigned_abs() {
            0 => eg(0),
            1 => eg(1),
            2 => (1, 2, 3),
            _ => eg(3),
        };
        let n = signed(b.code(book)?);
        prev = if prev < 0 { -n } else { n };
        dc = dc.wrapping_add(prev);
        o[0] = dc;
    }
    let (mut at, mut run, mut level) = (blocks, 4, 1);
    while !b.done() {
        let book = match run {
            0 | 1 => (2, 0, 1),
            2 | 3 => (1, 0, 1),
            4 => eg(0),
            5..=8 => (1, 1, 2),
            9..=14 => eg(1),
            _ => eg(2),
        };
        run = b.code(book)?;
        let book = match level {
            0 => (2, 0, 2),
            1 => (1, 0, 1),
            2 => (2, 0, 1),
            3 => eg(0),
            4..=7 => eg(1),
            _ => eg(2),
        };
        level = b.code(book)?;
        let v = (level.min(1 << 20) + 1) as i32;
        at += run as usize;
        if at >= 64 * blocks {
            return Err(Error::Corrupt);
        }
        // per frequenza, poi per blocco
        out[at % blocks][at / blocks] = if b.take(1) == 1 { -v } else { v };
        at += 1;
    }
    Ok(out)
}

/// DCT inversa 8x8 in pixel a 8 bit; `c` è il blocco in ordine di riga.
fn idct(c: &[f32; 64], out: &mut [u8], stride: usize) {
    const COS: [f32; 9] = [1.0, 0.980_785_25, 0.923_879_5, 0.831_469_6, core::f32::consts::FRAC_1_SQRT_2, 0.555_570_24, 0.382_683_43, 0.195_090_32, 0.0];
    // base[u][x] = C(u)/2 · cos((2x+1)uπ/16)
    const BASE: [[f32; 8]; 8] = {
        let mut b = [[0.0; 8]; 8];
        let mut i = 0;
        while i < 64 {
            let (u, x) = (i / 8, i % 8);
            let k = (2 * x + 1) * u % 32;
            let k = if k > 16 { 32 - k } else { k };
            let v = if k > 8 { -COS[16 - k] } else { COS[k] };
            b[u][x] = 0.5 * if u == 0 { COS[4] } else { v };
            i += 1;
        }
        b
    };
    let mut t = [0.0f32; 64];
    for v in 0..8 {
        for u in 0..8 {
            let f = c[v * 8 + u];
            if f != 0.0 {
                (0..8).for_each(|x| t[v * 8 + x] += f * BASE[u][x]);
            }
        }
    }
    for y in 0..8 {
        let mut row = [128.5f32; 8];
        for v in 0..8 {
            (0..8).for_each(|x| row[x] += t[v * 8 + x] * BASE[v][y] * 0.5);
        }
        out[y * stride..][..8].iter_mut().zip(row).for_each(|(o, v)| *o = v as u8);
    }
}

/// Ciò che serve di un'intestazione di fotogramma.
struct Head {
    w: usize,
    full_chroma: bool,
    interlace: u8,
    colors: Colors,
    alpha: bool,
    weights: [[u8; 64]; 2],
}

/// Un'immagine (fotogramma o campo) a piani larghi quanto i suoi macroblocchi.
fn picture(d: &[u8], head: &Head, h: usize, planes: &mut [Vec<u8>; 3]) -> Result<usize> {
    let size = |i: usize| d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize).ok_or(Error::Corrupt);
    let hs = (*d.first().ok_or(Error::Corrupt)? >> 3) as usize;
    let total = u32::from_be_bytes(d.get(1..5).ok_or(Error::Corrupt)?.try_into().unwrap()) as usize;
    let log = *d.get(7).ok_or(Error::Corrupt)? >> 4 & 3;
    if hs < 8 || total > d.len() {
        return Err(Error::Corrupt);
    }
    let (mw, mh) = (head.w.div_ceil(16), h.div_ceil(16));
    let cw = if head.full_chroma { 16 } else { 8 };
    // le fette di una riga: la larghezza voluta finché ci sta, poi le potenze di due più piccole
    let mut row = Vec::new();
    let (mut x, mut n) = (0, 1 << log);
    while x < mw {
        while x + n > mw {
            n /= 2;
        }
        row.push((x, n));
        x += n;
    }
    let mut at = hs + 2 * row.len() * mh;
    let mut slices = Vec::with_capacity(row.len() * mh);
    for i in 0..row.len() * mh {
        let len = size(hs + 2 * i)?;
        slices.push(d.get(at..at + len).ok_or(Error::Corrupt)?);
        at += len;
    }
    *planes = [vec![0; mw * 16 * mh * 16], vec![128; mw * cw * mh * 16], vec![128; mw * cw * mh * 16]];
    let [y, u, v] = planes;
    let mut jobs: Vec<_> = y.chunks_mut(mw * 256).zip(u.chunks_mut(mw * cw * 16)).zip(v.chunks_mut(mw * cw * 16)).zip(slices.chunks(row.len())).map(|(((y, u), v), s)| (y, u, v, s, Ok::<(), Error>(()))).collect();
    let scan = &SCAN[(head.interlace != 0) as usize];
    hvideo::share(&mut jobs, |(y, u, v, slices, done)| {
        *done = slices.iter().zip(&row).try_for_each(|(s, &(x, n))| {
            let be = |i: usize| s.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize).ok_or(Error::Corrupt);
            let hs = (*s.first().ok_or(Error::Corrupt)? >> 3) as usize;
            let q = (*s.get(1).ok_or(Error::Corrupt)? as u32).clamp(1, 224);
            let q = if q > 128 { 128 + 4 * (q - 128) } else { q };
            let (ny, nu) = (be(2)?, be(4)?);
            let nv = if head.alpha { be(6)? } else { s.len().checked_sub(hs + ny + nu).ok_or(Error::Corrupt)? };
            let mut at = hs;
            for (p, (plane, len)) in [(&mut *y, ny), (&mut *u, nu), (&mut *v, nv)].into_iter().enumerate() {
                let data = s.get(at..at + len).ok_or(Error::Corrupt)?;
                at += len;
                // blocchi di un macroblocco: larghezza in pixel, e il posto di ognuno
                let wide = if p == 0 { 16 } else { cw };
                let per = if wide == 16 { 4 } else { 2 };
                let stride = mw * wide;
                let w = &head.weights[(p > 0) as usize];
                for (b, c) in coefficients(data, per * n)?.iter().enumerate() {
                    let f: [f32; 64] = core::array::from_fn(|i| (c[scan[i] as usize] as f32 * (w[i] as u32 * q) as f32 / 8.0).clamp(-4096.0, 4096.0));
                    // la croma 4:4:4 va per colonne, la luma per righe
                    let (bx, by) = match (p, per) {
                        (0, _) => (b % 2, b % 4 / 2),
                        (_, 4) => (b % 4 / 2, b % 2),
                        _ => (0, b % 2),
                    };
                    idct(&f, &mut plane[by * 8 * stride + (x + b / per) * wide + bx * 8..], stride);
                }
            }
            Ok(())
        });
    });
    jobs.into_iter().try_for_each(|j| j.4)?;
    Ok(total)
}

/// Un fotogramma ProRes intero, com'è in un pacchetto di MOV.
pub fn decode(d: &[u8]) -> Result<Frame> {
    let b = d.get(..28).ok_or(Error::Corrupt)?;
    if &b[4..8] != b"icpf" {
        return Err(Error::Format);
    }
    let be = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]) as usize;
    let (hs, version) = (be(8), b[11]);
    let (w, h) = (be(16), be(18));
    if version > 1 || w == 0 || h == 0 {
        return Err(Error::Unsupported);
    }
    image::check_dims(w as u32, h as u32)?;
    let flags = *d.get(27).ok_or(Error::Corrupt)?;
    let mut weights = [[4u8; 64]; 2];
    let mut at = 28;
    for (i, bit) in [2, 1].into_iter().enumerate() {
        if flags & bit != 0 {
            weights[i].copy_from_slice(d.get(at..at + 64).ok_or(Error::Corrupt)?);
            at += 64;
        } else if i == 1 {
            weights[1] = weights[0];
        }
    }
    let matrix = if b[24] == 6 { Matrix::Bt601 } else { Matrix::Bt709 };
    let head = Head { w, full_chroma: b[20] >> 6 == 3, interlace: b[20] >> 2 & 3, colors: Colors { matrix, full: false }, alpha: b[25] & 15 != 0, weights };
    let fields = if head.interlace == 0 { 1 } else { 2 };
    let mut at = 8 + hs;
    let mut planes: [[Vec<u8>; 3]; 2] = Default::default();
    for (i, p) in planes.iter_mut().enumerate().take(fields) {
        // il campo di sopra ha la riga in più
        let top = i == (head.interlace == 2) as usize;
        let ph = if fields == 1 { h } else { (h + top as usize) / 2 };
        at += picture(d.get(at..).ok_or(Error::Corrupt)?, &head, ph, p)?;
    }

    let mut f = Frame::new(w as u32, h as u32);
    f.colors = head.colors;
    let (mw, cw) = (w.div_ceil(16), if head.full_chroma { 16 } else { 8 });
    // riga `y` del fotogramma: in quale campo sta, e a che riga
    let line = |y: usize| if fields == 1 { (0, y) } else { ((y % 2) ^ (head.interlace == 2) as usize, y / 2) };
    for (y, out) in f.y.chunks_mut(w).enumerate() {
        let (k, l) = line(y);
        out.copy_from_slice(&planes[k][0][l * mw * 16..][..w]);
    }
    let (ow, _) = f.chroma();
    let stride = mw * cw;
    for (p, out) in [(1, &mut f.u), (2, &mut f.v)] {
        for (c, out) in out.chunks_mut(ow).enumerate() {
            // due righe dello stesso campo diventano una
            let (a, z) = if fields == 1 { (2 * c, 2 * c + 1) } else { (4 * (c / 2) + c % 2, 4 * (c / 2) + c % 2 + 2) };
            let row = |y: usize| {
                let (k, l) = line(y.min(h - 1));
                &planes[k][p][l * stride..][..stride]
            };
            let (a, z) = (row(a), row(z));
            for (x, o) in out.iter_mut().enumerate() {
                *o = if head.full_chroma {
                    let r = (2 * x + 1).min(w - 1);
                    ((a[2 * x] as u32 + a[r] as u32 + z[2 * x] as u32 + z[r] as u32 + 2) / 4) as u8
                } else {
                    (a[x] as u32 + z[x] as u32).div_ceil(2) as u8
                };
            }
        }
    }
    Ok(f)
}

struct ProresDecoder;

impl VideoDecoder for ProresDecoder {
    fn decode(&mut self, p: &[u8]) -> Result<Option<Frame>> {
        decode(p).map(Some)
    }
    // ogni fotogramma sta da sé
    fn skip(&mut self, _: &[u8]) {}
}

pub fn make(_: &Track) -> Result<Box<dyn VideoDecoder>> {
    Ok(Box::new(ProresDecoder))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{format, println, process::Command, string::String, vec};

    /// Con `ffmpeg` installato: i file del suo codificatore escono come li decodifica lui.
    #[test]
    fn same_as_ffmpeg() {
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join("prisma_prores");
        std::fs::create_dir_all(&dir).unwrap();
        // 4:2:2 con lati storti, 4:4:4 con alfa, interlacciato
        for (name, size, args) in [
            ("sq", "322x182", &["-profile:v", "2", "-pix_fmt", "yuv422p10le"][..]),
            ("4444", "320x192", &["-profile:v", "4", "-pix_fmt", "yuva444p10le"]),
            ("campi", "320x200", &["-profile:v", "3", "-pix_fmt", "yuv422p10le", "-flags", "+ildct", "-top", "1"]),
        ] {
            let mov = dir.join(format!("{name}.mov"));
            let src = format!("testsrc2=s={size}:r=25");
            let ok = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-frames:v", "2", "-c:v", "prores_ks"]).args(args).arg(&mov).status().unwrap();
            assert!(ok.success());
            let mut m = crate::video::Movie::open(&std::fs::read(&mov).unwrap()).unwrap();
            m.seek(m.frame_ms(1), usize::MAX);
            let f = m.shot.as_ref().unwrap().frame();
            let raw = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&mov).args(["-vf", "select=eq(n\\,1)", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt"]).args([if name == "4444" { "yuv444p" } else { "yuv422p" }, "-"]).output().unwrap();
            assert!(raw.status.success(), "{}", String::from_utf8_lossy(&raw.stderr));
            let (w, h) = (f.w as usize, f.h as usize);
            let worst = |a: &mut dyn Iterator<Item = (u8, u8)>| {
                let (mut n, mut s, mut max) = (0u32, 0u64, 0);
                for (a, b) in a {
                    (n, s, max) = (n + 1, s + (a.abs_diff(b) as u64).pow(2), max.max(a.abs_diff(b)));
                }
                (s as f64 / n as f64, max)
            };
            let y = worst(&mut f.y.iter().copied().zip(raw.stdout[..w * h].iter().copied()));
            // croma: la loro ridotta a 4:2:0 come la nostra
            let cw = if name == "4444" { w } else { w / 2 };
            let theirs: vec::Vec<u8> = (0..h / 2)
                .flat_map(|c| (0..w / 2).map(move |x| (c, x)))
                .map(|(c, x)| {
                    let (a, z) = if name == "campi" { (4 * (c / 2) + c % 2, 4 * (c / 2) + c % 2 + 2) } else { (2 * c, 2 * c + 1) };
                    let at = |y: usize, dx: usize| raw.stdout[w * h + y.min(h - 1) * cw + x * (cw * 2 / w) + dx] as u32;
                    let step = cw * 2 / w - 1;
                    ((at(a, 0) + at(a, step) + at(z, 0) + at(z, step) + 2) / 4) as u8
                })
                .collect();
            let u = worst(&mut f.u.iter().copied().zip(theirs));
            println!("{name}: Y errore medio² {:.3} max {}, U {:.3} max {}", y.0, y.1, u.0, u.1);
            assert!(y.0 < 0.6 && u.0 < 1.5, "{y:?} {u:?}");
        }
    }
}
