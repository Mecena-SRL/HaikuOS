//! Decodificatore JPEG (baseline, esteso e **progressivo** Huffman, 8 bit): grigio e YCbCr, qualsiasi
//! sottocampionamento (interpolato), più scansioni, intervalli di riavvio. I coefficienti di tutte le
//! scansioni si accumulano e la IDCT si fa alla fine. Non supportati: aritmetico, lossless,
//! CMYK/YCCK, 12 bit (restituiscono `Unsupported`).

use super::{Image, MAX_PIXELS};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JpegError {
    Signature,
    Truncated,
    Unsupported,
    Corrupt,
    TooLarge,
}

const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56,
    57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct Huff {
    mincode: [i32; 17],
    maxcode: [i32; 18],
    valptr: [usize; 17],
    vals: Vec<u8>,
}

impl Huff {
    fn new(counts: &[u8], vals: &[u8]) -> Huff {
        let mut h = Huff { vals: vals.to_vec(), ..Default::default() };
        let (mut code, mut k) = (0i32, 0usize);
        for l in 1..=16 {
            h.valptr[l] = k;
            h.mincode[l] = code;
            code += counts[l - 1] as i32;
            k += counts[l - 1] as usize;
            h.maxcode[l] = if counts[l - 1] > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        h.maxcode[17] = i32::MAX;
        h
    }
}

#[derive(Clone, Copy, Default)]
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    td: usize,
    ta: usize,
    pred: i32,
}

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    acc: u32,
    n: u32,
    marker: bool,
}

impl<'a> Bits<'a> {
    fn bit(&mut self) -> i32 {
        if self.n == 0 {
            let b = if self.marker || self.pos >= self.d.len() {
                0
            } else {
                let b = self.d[self.pos];
                if b == 0xFF {
                    let nx = self.d.get(self.pos + 1).copied().unwrap_or(0xD9);
                    if nx == 0 {
                        self.pos += 2;
                        0xFF
                    } else {
                        self.marker = true;
                        0
                    }
                } else {
                    self.pos += 1;
                    b
                }
            };
            self.acc = b as u32;
            self.n = 8;
        }
        self.n -= 1;
        ((self.acc >> self.n) & 1) as i32
    }
    fn get(&mut self, n: u32) -> i32 {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bit();
        }
        v
    }
    fn decode(&mut self, h: &Huff) -> Result<u8, JpegError> {
        let mut code = 0i32;
        for l in 1..=16 {
            code = code << 1 | self.bit();
            if h.maxcode[l] >= 0 && code <= h.maxcode[l] && code >= h.mincode[l] {
                return h.vals.get(h.valptr[l] + (code - h.mincode[l]) as usize).copied().ok_or(JpegError::Corrupt);
            }
        }
        Err(JpegError::Corrupt)
    }
    fn receive_extend(&mut self, s: u32) -> i32 {
        if s == 0 {
            return 0;
        }
        let v = self.get(s);
        if v < 1 << (s - 1) { v - (1 << s) + 1 } else { v }
    }
    fn restart(&mut self) {
        self.n = 0;
        self.marker = false;
        // salta fino a RSTn
        while self.pos + 1 < self.d.len() {
            if self.d[self.pos] == 0xFF && (0xD0..=0xD7).contains(&self.d[self.pos + 1]) {
                self.pos += 2;
                return;
            }
            self.pos += 1;
        }
    }
}

fn f2f(x: f32) -> i32 {
    (x * 4096.0 + 0.5) as i32
}

/// IDCT intera a 8×8 (stessa forma di jidctint). `inp` dequantizzato in ordine naturale.
fn idct(inp: &[i32; 64], out: &mut [u8; 64]) {
    let mut tmp = [0i32; 64];
    macro_rules! one {
        ($s0:expr,$s1:expr,$s2:expr,$s3:expr,$s4:expr,$s5:expr,$s6:expr,$s7:expr) => {{
            let (mut p2, mut p3) = ($s2, $s6);
            let mut p1 = (p2 + p3) * f2f(0.5411961);
            let t2 = p1 + p3 * f2f(-1.847759065);
            let t3 = p1 + p2 * f2f(0.765366865);
            p2 = $s0;
            p3 = $s4;
            let t0 = (p2 + p3) * 4096;
            let t1 = (p2 - p3) * 4096;
            let (x0, x3, x1, x2) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);
            let (mut t0, mut t1, mut t2, mut t3) = ($s7, $s5, $s3, $s1);
            p3 = t0 + t2;
            let mut p4 = t1 + t3;
            p1 = t0 + t3;
            p2 = t1 + t2;
            let p5 = (p3 + p4) * f2f(1.175875602);
            t0 *= f2f(0.298631336);
            t1 *= f2f(2.053119869);
            t2 *= f2f(3.072711026);
            t3 *= f2f(1.501321110);
            p1 = p5 + p1 * f2f(-0.899976223);
            p2 = p5 + p2 * f2f(-2.562915447);
            p3 *= f2f(-1.961570560);
            p4 *= f2f(-0.390180644);
            t3 += p1 + p4;
            t2 += p2 + p3;
            t1 += p2 + p4;
            t0 += p1 + p3;
            (x0, x1, x2, x3, t0, t1, t2, t3)
        }};
    }
    for c in 0..8 {
        let v = |r: usize| inp[r * 8 + c];
        let (mut x0, mut x1, mut x2, mut x3, t0, t1, t2, t3) = one!(v(0), v(1), v(2), v(3), v(4), v(5), v(6), v(7));
        x0 += 512;
        x1 += 512;
        x2 += 512;
        x3 += 512;
        tmp[c] = (x0 + t3) >> 10;
        tmp[56 + c] = (x0 - t3) >> 10;
        tmp[8 + c] = (x1 + t2) >> 10;
        tmp[48 + c] = (x1 - t2) >> 10;
        tmp[16 + c] = (x2 + t1) >> 10;
        tmp[40 + c] = (x2 - t1) >> 10;
        tmp[24 + c] = (x3 + t0) >> 10;
        tmp[32 + c] = (x3 - t0) >> 10;
    }
    for r in 0..8 {
        let v = |c: usize| tmp[r * 8 + c];
        let (mut x0, mut x1, mut x2, mut x3, t0, t1, t2, t3) = one!(v(0), v(1), v(2), v(3), v(4), v(5), v(6), v(7));
        let bias = 65536 + (128 << 17);
        x0 += bias;
        x1 += bias;
        x2 += bias;
        x3 += bias;
        let cl = |x: i32| (x >> 17).clamp(0, 255) as u8;
        out[r * 8] = cl(x0 + t3);
        out[r * 8 + 7] = cl(x0 - t3);
        out[r * 8 + 1] = cl(x1 + t2);
        out[r * 8 + 6] = cl(x1 - t2);
        out[r * 8 + 2] = cl(x2 + t1);
        out[r * 8 + 5] = cl(x2 - t1);
        out[r * 8 + 3] = cl(x3 + t0);
        out[r * 8 + 4] = cl(x3 - t0);
    }
}

struct Frame {
    comps: Vec<Comp>,
    w: usize,
    h: usize,
    hmax: usize,
    vmax: usize,
    mcux: usize,
    mcuy: usize,
    progressive: bool,
    /// Coefficienti per componente (blocchi in ordine di riga, 64 per blocco, ordine naturale).
    coefs: Vec<Vec<i16>>,
}

impl Frame {
    /// Larghezza in blocchi (con riempimento al MCU) del piano della componente.
    fn bw(&self, c: &Comp) -> usize {
        self.mcux * c.h
    }
    /// Dimensioni in blocchi reali della componente (per le scansioni non interleaved).
    fn real_blocks(&self, c: &Comp) -> (usize, usize) {
        ((self.w * c.h).div_ceil(self.hmax).div_ceil(8), (self.h * c.v).div_ceil(self.vmax).div_ceil(8))
    }
}

struct Scan {
    /// Indici delle componenti nella scansione.
    idx: Vec<usize>,
    ss: usize,
    se: usize,
    ah: u32,
    al: u32,
}

fn decode_block(b: &mut Bits, f: &mut Frame, ci: usize, blk: usize, sc: &Scan, hdc: &[Huff; 4], hac: &[Huff; 4], eobrun: &mut u32) -> Result<(), JpegError> {
    let c = f.comps[ci];
    let off = blk * 64;
    if !f.progressive {
        let t = b.decode(&hdc[c.td])? as u32;
        if t > 16 {
            return Err(JpegError::Corrupt);
        }
        f.comps[ci].pred += b.receive_extend(t);
        let co = &mut f.coefs[ci];
        co[off] = f.comps[ci].pred as i16;
        let mut k = 1;
        while k < 64 {
            let rs = b.decode(&hac[c.ta])?;
            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
            if s == 0 {
                if r == 15 {
                    k += 16;
                    continue;
                }
                break;
            }
            k += r;
            if k > 63 {
                return Err(JpegError::Corrupt);
            }
            co[off + ZIGZAG[k] as usize] = b.receive_extend(s) as i16;
            k += 1;
        }
        return Ok(());
    }
    if sc.ss == 0 {
        // DC
        if sc.ah == 0 {
            let t = b.decode(&hdc[c.td])? as u32;
            if t > 16 {
                return Err(JpegError::Corrupt);
            }
            f.comps[ci].pred += b.receive_extend(t);
            f.coefs[ci][off] = (f.comps[ci].pred << sc.al) as i16;
        } else if b.bit() == 1 {
            f.coefs[ci][off] |= (1 << sc.al) as i16;
        }
        return Ok(());
    }
    let co = &mut f.coefs[ci][off..off + 64];
    let mut k = sc.ss;
    if sc.ah == 0 {
        // AC, prima passata
        if *eobrun > 0 {
            *eobrun -= 1;
            return Ok(());
        }
        while k <= sc.se {
            let rs = b.decode(&hac[c.ta])?;
            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
            if s == 0 {
                if r < 15 {
                    *eobrun = (1 << r) - 1;
                    if r > 0 {
                        *eobrun += b.get(r as u32) as u32;
                    }
                    break;
                }
                k += 16;
                continue;
            }
            k += r;
            if k > 63 {
                return Err(JpegError::Corrupt);
            }
            co[ZIGZAG[k] as usize] = (b.receive_extend(s) << sc.al) as i16;
            k += 1;
        }
        return Ok(());
    }
    // AC, raffinamento
    let (p1, m1) = (1i16 << sc.al, -1i16 << sc.al);
    let refine = |b: &mut Bits, v: &mut i16| {
        if b.bit() == 1 && *v & p1 == 0 {
            *v += if *v >= 0 { p1 } else { m1 };
        }
    };
    if *eobrun == 0 {
        while k <= sc.se {
            let rs = b.decode(&hac[c.ta])?;
            let (mut r, s) = ((rs >> 4) as i32, rs & 15);
            let mut val = 0i16;
            if s != 0 {
                val = if b.bit() == 1 { p1 } else { m1 };
            } else if r != 15 {
                *eobrun = 1 << r;
                if r > 0 {
                    *eobrun += b.get(r as u32) as u32;
                }
                break;
            }
            while k <= sc.se {
                let z = ZIGZAG[k] as usize;
                if co[z] != 0 {
                    refine(b, &mut co[z]);
                } else {
                    r -= 1;
                    if r < 0 {
                        break;
                    }
                }
                k += 1;
            }
            if val != 0 && k <= sc.se {
                co[ZIGZAG[k] as usize] = val;
            }
            k += 1;
        }
    }
    if *eobrun > 0 {
        while k <= sc.se {
            let z = ZIGZAG[k] as usize;
            if co[z] != 0 {
                refine(b, &mut co[z]);
            }
            k += 1;
        }
        *eobrun -= 1;
    }
    Ok(())
}

fn decode_scan(d: &[u8], at: usize, f: &mut Frame, sc: &Scan, ri: usize, hdc: &[Huff; 4], hac: &[Huff; 4]) -> Result<usize, JpegError> {
    let mut bits = Bits { d, pos: at, acc: 0, n: 0, marker: false };
    let mut eobrun = 0u32;
    for &ci in &sc.idx {
        f.comps[ci].pred = 0;
    }
    let mut count = 0usize;
    let step = |bits: &mut Bits, f: &mut Frame, eobrun: &mut u32, count: &mut usize| {
        if ri > 0 && *count > 0 && *count % ri == 0 {
            bits.restart();
            *eobrun = 0;
            for &ci in &sc.idx {
                f.comps[ci].pred = 0;
            }
        }
        *count += 1;
    };
    if sc.idx.len() == 1 {
        let ci = sc.idx[0];
        let c = f.comps[ci];
        let (rw, rh) = f.real_blocks(&c);
        let bw = f.bw(&c);
        for by in 0..rh {
            for bx in 0..rw {
                step(&mut bits, f, &mut eobrun, &mut count);
                decode_block(&mut bits, f, ci, by * bw + bx, sc, hdc, hac, &mut eobrun)?;
            }
        }
    } else {
        for my in 0..f.mcuy {
            for mx in 0..f.mcux {
                step(&mut bits, f, &mut eobrun, &mut count);
                for &ci in &sc.idx {
                    let c = f.comps[ci];
                    let bw = f.bw(&c);
                    for by in 0..c.v {
                        for bx in 0..c.h {
                            decode_block(&mut bits, f, ci, (my * c.v + by) * bw + mx * c.h + bx, sc, hdc, hac, &mut eobrun)?;
                        }
                    }
                }
            }
        }
    }
    Ok(bits.pos)
}

pub fn decode(d: &[u8]) -> Result<Image, JpegError> {
    if d.len() < 4 || d[0] != 0xFF || d[1] != 0xD8 {
        return Err(JpegError::Signature);
    }
    let mut q = [[1i32; 64]; 4];
    let mut hdc: [Huff; 4] = Default::default();
    let mut hac: [Huff; 4] = Default::default();
    let mut f: Option<Frame> = None;
    let mut ri = 0usize;
    let mut i = 2;
    let mut scans = 0;
    loop {
        // cerca il marcatore (salta i dati entropici e i byte 0xFF0x00)
        while d.get(i).map_or(false, |&b| b != 0xFF) {
            i += 1;
        }
        while d.get(i) == Some(&0xFF) {
            i += 1;
        }
        // File finito senza EOI: con almeno una scansione si tiene quanto c'è.
        let Some(&m) = d.get(i) else {
            if scans > 0 {
                break;
            }
            return Err(JpegError::Truncated);
        };
        i += 1;
        if m == 0xD9 {
            break;
        }
        if m == 0x00 || m == 0x01 || (0xD0..=0xD7).contains(&m) {
            continue;
        }
        let (Some(&l0), Some(&l1)) = (d.get(i), d.get(i + 1)) else { if scans > 0 { break } else { return Err(JpegError::Truncated) } };
        let len = (l0 as usize) << 8 | l1 as usize;
        let Some(seg) = d.get(i + 2..i + len.max(2)) else { if scans > 0 { break } else { return Err(JpegError::Truncated) } };
        i += len;
        match m {
            0xDB => {
                let mut s = seg;
                while !s.is_empty() {
                    let (pq, tq) = (s[0] >> 4, (s[0] & 15) as usize);
                    if tq > 3 {
                        return Err(JpegError::Corrupt);
                    }
                    let n = if pq == 0 { 64 } else { 128 };
                    let body = s.get(1..1 + n).ok_or(JpegError::Corrupt)?;
                    for k in 0..64 {
                        q[tq][ZIGZAG[k] as usize] = if pq == 0 { body[k] as i32 } else { (body[2 * k] as i32) << 8 | body[2 * k + 1] as i32 };
                    }
                    s = &s[1 + n..];
                }
            }
            0xC4 => {
                let mut s = seg;
                while s.len() >= 17 {
                    let (tc, th) = (s[0] >> 4, (s[0] & 15) as usize);
                    let counts = &s[1..17];
                    let total: usize = counts.iter().map(|&c| c as usize).sum();
                    let vals = s.get(17..17 + total).ok_or(JpegError::Corrupt)?;
                    if th > 3 {
                        return Err(JpegError::Corrupt);
                    }
                    let t = Huff::new(counts, vals);
                    if tc == 0 { hdc[th] = t } else { hac[th] = t }
                    s = &s[17 + total..];
                }
            }
            0xC0..=0xC2 => {
                if f.is_some() || seg.len() < 6 || seg[0] != 8 {
                    return Err(JpegError::Unsupported);
                }
                let h = (seg[1] as usize) << 8 | seg[2] as usize;
                let w = (seg[3] as usize) << 8 | seg[4] as usize;
                let n = seg[5] as usize;
                if w == 0 || h == 0 || (w * h) as u64 > MAX_PIXELS {
                    return Err(JpegError::TooLarge);
                }
                if (n != 1 && n != 3) || seg.len() < 6 + 3 * n {
                    return Err(JpegError::Unsupported);
                }
                let comps: Vec<Comp> = (0..n)
                    .map(|k| {
                        let c = &seg[6 + 3 * k..];
                        Comp { id: c[0], h: (c[1] >> 4) as usize, v: (c[1] & 15) as usize, tq: (c[2] & 3) as usize, ..Default::default() }
                    })
                    .collect();
                if comps.iter().any(|c| c.h == 0 || c.v == 0 || c.h > 4 || c.v > 4) {
                    return Err(JpegError::Corrupt);
                }
                let (hmax, vmax) = (comps.iter().map(|c| c.h).max().unwrap(), comps.iter().map(|c| c.v).max().unwrap());
                let (mcux, mcuy) = (w.div_ceil(8 * hmax), h.div_ceil(8 * vmax));
                let coefs = comps.iter().map(|c| vec![0i16; mcux * c.h * mcuy * c.v * 64]).collect();
                f = Some(Frame { comps, w, h, hmax, vmax, mcux, mcuy, progressive: m == 0xC2, coefs });
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err(JpegError::Unsupported),
            0xDD => {
                if seg.len() >= 2 {
                    ri = (seg[0] as usize) << 8 | seg[1] as usize;
                }
            }
            0xDA => {
                let fr = f.as_mut().ok_or(JpegError::Corrupt)?;
                let ns = *seg.first().ok_or(JpegError::Corrupt)? as usize;
                if ns == 0 || ns > fr.comps.len() || seg.len() < 4 + 2 * ns {
                    return Err(JpegError::Corrupt);
                }
                let mut idx = Vec::new();
                for k in 0..ns {
                    let (cs, t) = (seg[1 + 2 * k], seg[2 + 2 * k]);
                    let ci = fr.comps.iter().position(|c| c.id == cs).ok_or(JpegError::Corrupt)?;
                    fr.comps[ci].td = (t >> 4) as usize & 3;
                    fr.comps[ci].ta = (t & 15) as usize & 3;
                    idx.push(ci);
                }
                let sc = if fr.progressive {
                    let (ss, se, a) = (seg[1 + 2 * ns] as usize, seg[2 + 2 * ns] as usize, seg[3 + 2 * ns]);
                    if ss > se || se > 63 || (ss == 0 && se != 0) || (ss > 0 && ns != 1) {
                        return Err(JpegError::Corrupt);
                    }
                    Scan { idx, ss, se, ah: (a >> 4) as u32, al: (a & 15) as u32 }
                } else {
                    Scan { idx, ss: 0, se: 63, ah: 0, al: 0 }
                };
                match decode_scan(d, i, fr, &sc, ri, &hdc, &hac) {
                    Ok(p) => i = p,
                    // Dati troncati o rovinati a metà: si tiene quanto già decodificato.
                    Err(_) if scans > 0 => break,
                    Err(e) => return Err(e),
                }
                scans += 1;
            }
            _ => {}
        }
    }
    let fr = f.ok_or(JpegError::Corrupt)?;
    if scans == 0 {
        return Err(JpegError::Corrupt);
    }
    let (w, h, hmax, vmax) = (fr.w, fr.h, fr.hmax, fr.vmax);
    // IDCT di ogni blocco in un piano per componente (multiplo del MCU).
    let mut planes: Vec<(Vec<u8>, usize)> = Vec::new();
    let (mut blk, mut px) = ([0i32; 64], [0u8; 64]);
    for (ci, c) in fr.comps.iter().enumerate() {
        let (bw, bh) = (fr.mcux * c.h, fr.mcuy * c.v);
        let stride = bw * 8;
        let mut pl = vec![0u8; stride * bh * 8];
        for by in 0..bh {
            for bx in 0..bw {
                let co = &fr.coefs[ci][(by * bw + bx) * 64..][..64];
                for k in 0..64 {
                    blk[k] = co[k] as i32 * q[c.tq][k];
                }
                idct(&blk, &mut px);
                for r in 0..8 {
                    pl[(by * 8 + r) * stride + bx * 8..][..8].copy_from_slice(&px[r * 8..r * 8 + 8]);
                }
            }
        }
        planes.push((pl, stride));
    }
    let comps = &fr.comps;
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let s = |ci: usize| {
                let c = &comps[ci];
                let (pl, stride) = &planes[ci];
                if c.h == hmax && c.v == vmax {
                    return pl[y * stride + x] as i32;
                }
                // Sottocampionata: interpolazione bilineare tra i campioni vicini (1/16 di pixel).
                let (cw, ch) = ((w * c.h).div_ceil(hmax) as i32, (h * c.v).div_ceil(vmax) as i32);
                let at = |p: usize, n: usize, k: usize| (((2 * p + 1) * k * 16) / (2 * n)) as i32 - 8;
                let (fx, fy) = (at(x, hmax, c.h), at(y, vmax, c.v));
                let (x0, y0) = (fx.div_euclid(16), fy.div_euclid(16));
                let (ax, ay) = (fx.rem_euclid(16), fy.rem_euclid(16));
                let g = |xx: i32, yy: i32| pl[yy.clamp(0, ch - 1) as usize * stride + xx.clamp(0, cw - 1) as usize] as i32;
                let top = g(x0, y0) * (16 - ax) + g(x0 + 1, y0) * ax;
                let bot = g(x0, y0 + 1) * (16 - ax) + g(x0 + 1, y0 + 1) * ax;
                (top * (16 - ay) + bot * ay + 128) >> 8
            };
            let (r, g, b) = if comps.len() == 1 {
                let v = s(0);
                (v, v, v)
            } else {
                let (yy, cb, cr) = (s(0), s(1) - 128, s(2) - 128);
                (yy + ((91881 * cr) >> 16), yy - ((22554 * cb + 46802 * cr) >> 16), yy + ((116130 * cb) >> 16))
            };
            let c = |v: i32| v.clamp(0, 255) as u32;
            pixels.push(0xFF00_0000 | c(r) << 16 | c(g) << 8 | c(b));
        }
    }
    Ok(Image { width: w as u32, height: h as u32, pixels })
}
