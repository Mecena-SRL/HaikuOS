//! FLAC: decodifica completa (costante, verbatim, fissi, LPC, stereo decorrelato,
//! 4–32 bit) e codifica a 16 bit con predittori fissi e partizioni di Rice.
use super::vorbis::{comments, picture};
use super::{Meta, Tags};
use crate::{Error, Pcm, Result};
use alloc::{vec, vec::Vec};

// ---------------------------------------------------------------- bit MSB-first

struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    /// Fino a 32 bit; oltre la fine → `Eof`.
    fn get(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if self.pos + n as usize > self.b.len() * 8 {
            return Err(Error::Eof);
        }
        let v = (self.peek() << (self.pos & 7)) >> (64 - n);
        self.pos += n as usize;
        Ok(v as u32)
    }
    fn peek(&self) -> u64 {
        let i = self.pos >> 3;
        (0..8).fold(0u64, |w, k| w << 8 | *self.b.get(i + k).unwrap_or(&0) as u64)
    }
    fn signed(&mut self, n: u32) -> Result<i32> {
        Ok(if n == 0 { 0 } else { ((self.get(n)? as i64) << (64 - n) >> (64 - n)) as i32 })
    }
    /// Zeri prima di un 1.
    fn unary(&mut self) -> Result<u32> {
        let mut z = 0;
        loop {
            let lz = (((self.peek() << (self.pos & 7)) >> 32) as u32).leading_zeros();
            if self.pos + lz as usize >= self.b.len() * 8 {
                return Err(Error::Eof);
            }
            z += lz;
            self.pos += lz as usize + (lz < 32) as usize;
            if lz < 32 {
                return Ok(z);
            }
        }
    }
}

// ---------------------------------------------------------------- decodifica

/// Caratteristiche, dove cominciano i fotogrammi e quanto è lungo un blocco (se è sempre uguale).
fn streaminfo(b: &[u8]) -> Result<(Meta, usize, u64)> {
    if !b.starts_with(b"fLaC") {
        return Err(Error::Format);
    }
    let (mut i, mut m, mut block) = (4, None, 0);
    loop {
        let h = b.get(i..i + 4).ok_or(Error::Eof)?;
        let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as usize;
        if h[0] & 0x7F == 0 {
            let s = b.get(i + 4..i + 22).ok_or(Error::Eof)?;
            let x = u64::from_be_bytes(s[10..18].try_into().unwrap());
            block = u16::from_be_bytes([s[0], s[1]]) as u64;
            m = Some(Meta {
                rate: (x >> 44) as u32,
                channels: (x >> 41 & 7) as u16 + 1,
                bits: (x >> 36 & 31) as u16 + 1,
                frames: x & 0xF_FFFF_FFFF,
            });
        }
        i += 4 + len;
        if h[0] & 0x80 != 0 {
            break;
        }
    }
    Ok((m.ok_or(Error::Corrupt)?, i, block))
}

pub fn meta(b: &[u8]) -> Result<Meta> {
    streaminfo(b).map(|r| r.0)
}

/// Titolo, artista, copertina: i blocchi VORBIS_COMMENT e PICTURE.
pub fn tags(b: &[u8]) -> Tags {
    let mut t = Tags::default();
    let mut i = 4;
    while let Some(h) = b.get(i..i + 4) {
        let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as usize;
        let Some(d) = b.get(i + 4..i + 4 + len) else { break };
        match h[0] & 0x7F {
            4 => comments(d, &mut t),
            6 if t.cover.is_none() => t.cover = picture(d).map(|p| p.1),
            _ => {}
        }
        if h[0] & 0x80 != 0 {
            break;
        }
        i += 4 + len;
    }
    t
}

pub fn decode(b: &[u8]) -> Result<Pcm> {
    let mut r = Reader::new(b)?;
    let m = r.m;
    // tetto: i fotogrammi dichiarati, comunque non oltre 1<<27 campioni (256 MB)
    let max = if m.frames > 0 { m.frames * m.channels as u64 } else { 1 << 27 }.min(1 << 27) as usize;
    let mut data = Vec::with_capacity(max.min(b.len() * 2));
    let mut one = Vec::new();
    while data.len() < max && r.next(b, &mut one) {
        data.extend(one.iter().map(|x| (x >> 16) as i16));
    }
    data.truncate(max);
    Ok(Pcm { rate: m.rate, channels: m.channels, data })
}

/// Lettura un fotogramma alla volta, a piena profondità. I byte li dà ogni volta chi chiama.
pub(crate) struct Reader {
    pub m: Meta,
    block: u64,
    start: usize,
    p: usize,
    /// Primo campione da dare (`seek`).
    from: u64,
}

impl Reader {
    pub fn new(b: &[u8]) -> Result<Reader> {
        let (m, start, block) = streaminfo(b)?;
        if m.rate == 0 {
            return Err(Error::Corrupt);
        }
        // Un file tronco può dichiarare metadati oltre la sua fine.
        let start = start.min(b.len());
        Ok(Reader { m, block, start, p: start, from: 0 })
    }

    /// I campioni (Q31, interlacciati) del prossimo fotogramma buono al posto di `out`; falso alla fine. Dopo tanti
    /// fotogrammi rotti di fila `out` resta vuoto, e si riprende alla prossima chiamata.
    pub fn next(&mut self, b: &[u8], out: &mut Vec<i32>) -> bool {
        for _ in 0..16 {
            out.clear();
            let Some(mut r) = self.sync(b, b.len()) else { return false };
            match self.frame(&mut r, out) {
                Ok(first) => {
                    self.p = r.pos / 8;
                    let skip = (self.from.saturating_sub(first) as usize).saturating_mul(self.m.channels as usize).min(out.len());
                    out.drain(..skip);
                    if !out.is_empty() {
                        return true;
                    }
                }
                // Fotogramma rotto: si scarta e si cerca la sincronia successiva.
                Err(_) => self.p += 1,
            }
        }
        out.clear();
        true
    }

    /// Riparte dal campione `t`: cerca a metà e metà il fotogramma che lo contiene.
    pub fn seek(&mut self, b: &[u8], t: u64) {
        let (mut lo, mut hi) = (self.start, b.len());
        while hi - lo > 1 << 14 {
            let mid = lo + (hi - lo) / 2;
            self.p = mid;
            let mut at = None;
            while let Some(mut r) = self.sync(b, hi) {
                if let Ok(h) = self.head(&mut r) {
                    at = Some(h.first);
                    break;
                }
                self.p += 1;
            }
            match at {
                Some(f) if f <= t => lo = self.p,
                _ => hi = mid,
            }
        }
        (self.p, self.from) = (lo, t);
    }

    /// Porta `p` alla prossima possibile sincronia prima di `end`.
    fn sync<'a>(&mut self, b: &'a [u8], end: usize) -> Option<Bits<'a>> {
        while self.p + 2 <= end {
            if b[self.p] == 0xFF && b[self.p + 1] & 0xFE == 0xF8 {
                return Some(Bits { b, pos: self.p * 8 });
            }
            self.p += 1;
        }
        None
    }

    fn head(&self, r: &mut Bits) -> Result<Head> {
        let (start, m) = (r.pos / 8, &self.m);
        let h = r.get(32)?;
        let (bsc, rc, ca, ssc) = (h >> 12 & 15, h >> 8 & 15, h >> 4 & 15, h >> 1 & 7);
        // Numero di fotogramma o di campione, in UTF-8 esteso.
        let x = r.get(8)? as u8;
        let more = x.leading_ones();
        let mut n = (x & (0x7Fu32 >> more.min(7)) as u8) as u64;
        for _ in 0..more.saturating_sub(1) {
            n = n << 6 | (r.get(8)? & 63) as u64;
        }
        let bs = match bsc {
            1 => 192,
            2..=5 => 576 << (bsc - 2),
            6 => r.get(8)? + 1,
            7 => r.get(16)? + 1,
            8..=15 => 256 << (bsc - 8),
            _ => return Err(Error::Corrupt),
        } as usize;
        match rc {
            12 => r.get(8).map(drop)?,
            13 | 14 => r.get(16).map(drop)?,
            15 => return Err(Error::Corrupt),
            _ => {}
        }
        let bps = match ssc {
            0 => m.bits as u32,
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => return Err(Error::Corrupt),
        };
        // CRC dell'intestazione: scarta subito le false sincronie senza decodificarle
        if r.get(8)? as u8 != crc8(&r.b[start..r.pos / 8 - 1]) {
            return Err(Error::Corrupt);
        }
        let nch = match ca {
            0..=7 => ca as usize + 1,
            8..=10 => 2,
            _ => return Err(Error::Corrupt),
        };
        let first = if h >> 16 & 1 != 0 { n } else { n * self.block };
        if nch != m.channels as usize || m.frames > 0 && first >= m.frames {
            return Err(Error::Corrupt);
        }
        Ok(Head { first, bs, ca, bps })
    }

    /// Aggiunge a `out` i campioni di un fotogramma; dà il numero del primo.
    fn frame(&self, r: &mut Bits, out: &mut Vec<i32>) -> Result<u64> {
        let start = r.pos / 8;
        let Head { first, bs, ca, bps } = self.head(r)?;
        let nch = self.m.channels as usize;
        let mut ch: Vec<Vec<i32>> = Vec::with_capacity(nch);
        for c in 0..nch {
            let side = (ca == 8 || ca == 10) && c == 1 || ca == 9 && c == 0;
            ch.push(subframe(r, bs, bps + side as u32)?);
        }
        if nch == 2 {
            let (a, b) = ch.split_at_mut(1);
            for (x, y) in a[0].iter_mut().zip(b[0].iter_mut()) {
                (*x, *y) = match ca {
                    8 => (*x, x.wrapping_sub(*y)),
                    9 => (x.wrapping_add(*y), *y),
                    10 => {
                        let mid = (*x as i64) << 1 | (*y as i64 & 1);
                        (((mid + *y as i64) >> 1) as i32, ((mid - *y as i64) >> 1) as i32)
                    }
                    _ => (*x, *y),
                };
            }
        }
        r.pos = r.pos.div_ceil(8) * 8;
        if r.get(16)? as u16 != crc16(&r.b[start..r.pos / 8 - 2]) {
            return Err(Error::Corrupt);
        }
        for i in 0..bs {
            out.extend(ch.iter().map(|c| c[i] << (32 - bps)));
        }
        Ok(first)
    }
}

/// Intestazione di un fotogramma: primo campione, quanti sono, come sono messi i canali, bit.
/// FLAC dentro un filmato: un fotogramma per pacchetto.
pub(crate) struct FlacPackets(Reader);

impl FlacPackets {
    pub(crate) fn new(cp: &[u8]) -> Result<FlacPackets> {
        let mut r = Reader::new(cp)?;
        // Quanti ne dichiara l'intestazione non conta: decidono i pacchetti.
        r.m.frames = 0;
        Ok(FlacPackets(r))
    }
}

impl crate::codec::AudioDecoder for FlacPackets {
    fn rate(&self) -> u32 {
        self.0.m.rate
    }
    fn channels(&self) -> u16 {
        self.0.m.channels
    }
    fn samples(&self, p: &[u8]) -> usize {
        self.0.head(&mut Bits { b: p, pos: 0 }).map_or(0, |h| h.bs)
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        self.0.frame(&mut Bits { b: p, pos: 0 }, out).map(drop)
    }
}

struct Head {
    first: u64,
    bs: usize,
    ca: u32,
    bps: u32,
}

fn subframe(r: &mut Bits, n: usize, bps: u32) -> Result<Vec<i32>> {
    let h = r.get(8)?;
    let wasted = if h & 1 != 0 { r.unary()? + 1 } else { 0 };
    if h & 0x80 != 0 || wasted >= bps || bps > 32 {
        return Err(Error::Corrupt);
    }
    let bps = bps - wasted;
    let t = h >> 1 & 63;
    let mut s = Vec::with_capacity(n);
    match t {
        0 => s.resize(n, r.signed(bps)?),
        1 => (0..n).try_for_each(|_| r.signed(bps).map(|v| s.push(v)))?,
        8..=12 | 32..=63 => {
            let lpc = t >= 32;
            let order = if lpc { t - 31 } else { t - 8 } as usize;
            if order > n {
                return Err(Error::Corrupt);
            }
            (0..order).try_for_each(|_| r.signed(bps).map(|v| s.push(v)))?;
            let (coef, shift) = if lpc {
                let prec = r.get(4)? + 1;
                let shift = r.signed(5)?;
                if prec == 16 || shift < 0 {
                    return Err(Error::Corrupt);
                }
                let c: Vec<i64> = (0..order).map(|_| r.signed(prec).map(|v| v as i64)).collect::<Result<_>>()?;
                (c, shift as u32)
            } else {
                (FIXED[order][..order].to_vec(), 0)
            };
            residual(r, n, order, &mut s)?;
            for i in order..n {
                let p: i64 = coef.iter().enumerate().map(|(j, c)| c * s[i - 1 - j] as i64).sum();
                s[i] = (s[i] as i64 + (p >> shift)) as i32;
            }
        }
        _ => return Err(Error::Corrupt),
    }
    if wasted > 0 {
        s.iter_mut().for_each(|v| *v <<= wasted);
    }
    Ok(s)
}

const FIXED: [[i64; 4]; 5] = [[0; 4], [1, 0, 0, 0], [2, -1, 0, 0], [3, -3, 1, 0], [4, -6, 4, -1]];

fn residual(r: &mut Bits, n: usize, order: usize, s: &mut Vec<i32>) -> Result<()> {
    let method = r.get(2)?;
    if method > 1 {
        return Err(Error::Corrupt);
    }
    let (pb, esc) = if method == 0 { (4, 15) } else { (5, 31) };
    let po = r.get(4)?;
    let part = n >> po;
    if part << po != n || part < order {
        return Err(Error::Corrupt);
    }
    for k in 0..1usize << po {
        let cnt = part - if k == 0 { order } else { 0 };
        let p = r.get(pb)?;
        if p == esc {
            let bits = r.get(5)?;
            (0..cnt).try_for_each(|_| r.signed(bits).map(|v| s.push(v)))?;
        } else {
            for _ in 0..cnt {
                let q = r.unary()?;
                let v = q.wrapping_shl(p) | r.get(p)?;
                s.push((v >> 1) as i32 ^ -((v & 1) as i32));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- codifica

struct W {
    v: Vec<u8>,
    acc: u64,
    n: u32,
}

impl W {
    fn put(&mut self, bits: u32, val: u64) {
        if bits == 0 {
            return;
        }
        self.acc = self.acc << bits | (val & (u64::MAX >> (64 - bits)));
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.v.push((self.acc >> self.n) as u8);
        }
    }
    fn align(&mut self) {
        self.put((8 - self.n % 8) % 8, 0);
    }
}

/// Scelta per un sottofotogramma: costante, verbatim o fisso con ordine,
/// ordine di partizione, parametri di Rice e residui già calcolati.
enum Sub {
    Const,
    Verbatim,
    Fixed(usize, u32, Vec<u8>, Vec<u32>),
}

const BLOCK: usize = 4096;

fn fixed_residual(x: &[i32], o: usize) -> Vec<u32> {
    (o..x.len())
        .map(|i| {
            let p: i64 = FIXED[o][..o].iter().enumerate().map(|(j, c)| c * x[i - 1 - j] as i64).sum();
            let e = x[i] as i64 - p;
            ((e << 1) ^ (e >> 63)) as u32
        })
        .collect()
}

/// Miglior parametro di Rice per una partizione: (bit, k).
fn rice(u: &[u32]) -> (u64, u8) {
    let sum: u64 = u.iter().map(|&v| v as u64).sum();
    let k0 = (64 - (sum / u.len().max(1) as u64).leading_zeros()).min(14);
    (k0.saturating_sub(1)..=(k0 + 1).min(14))
        .map(|k| (u.len() as u64 * (k as u64 + 1) + u.iter().map(|&v| (v >> k) as u64).sum::<u64>() + 4, k as u8))
        .min()
        .unwrap()
}

/// Piano e costo in bit di un canale.
fn plan(x: &[i32], bps: u32) -> (u64, Sub) {
    let n = x.len();
    if x.iter().all(|&v| v == x[0]) {
        return (8 + bps as u64, Sub::Const);
    }
    let mut best = (8 + n as u64 * bps as u64, Sub::Verbatim);
    for o in 0..=4.min(n - 1) {
        let (u, mut won) = (fixed_residual(x, o), None);
        for po in 0..=8u32 {
            let part = n >> po;
            if part << po != n || part <= o || (po > 0 && part < 16) {
                break;
            }
            let (mut bits, mut ks) = (8 + 6 + o as u64 * bps as u64, Vec::new());
            for k in 0..1usize << po {
                let a = if k == 0 { 0 } else { k * part - o };
                let (b, p) = rice(&u[a..(k + 1) * part - o]);
                bits += b;
                ks.push(p);
            }
            if bits < best.0 {
                (best.0, won) = (bits, Some((po, ks)));
            }
        }
        if let Some((po, ks)) = won {
            best.1 = Sub::Fixed(o, po, ks, u);
        }
    }
    best
}

fn write_sub(w: &mut W, x: &[i32], bps: u32, s: &Sub) {
    match s {
        Sub::Const => {
            w.put(8, 0);
            w.put(bps, x[0] as u64);
        }
        Sub::Verbatim => {
            w.put(8, 2);
            x.iter().for_each(|&v| w.put(bps, v as u64));
        }
        Sub::Fixed(o, po, ks, u) => {
            w.put(8, (8 + *o as u64) << 1);
            x[..*o].iter().for_each(|&v| w.put(bps, v as u64));
            w.put(2, 0);
            w.put(4, *po as u64);
            let part = x.len() >> po;
            for (k, &p) in ks.iter().enumerate() {
                w.put(4, p as u64);
                let a = if k == 0 { 0 } else { k * part - o };
                for &v in &u[a..(k + 1) * part - o] {
                    let mut q = v >> p;
                    while q >= 32 {
                        w.put(32, 0);
                        q -= 32;
                    }
                    w.put(q + 1, 1);
                    w.put(p as u32, v as u64);
                }
            }
        }
    }
}

fn crc8(d: &[u8]) -> u8 {
    d.iter().fold(0u8, |mut c, &b| {
        c ^= b;
        (0..8).for_each(|_| c = if c & 0x80 != 0 { c << 1 ^ 7 } else { c << 1 });
        c
    })
}

fn crc16(d: &[u8]) -> u16 {
    d.iter().fold(0u16, |mut c, &b| {
        c ^= (b as u16) << 8;
        (0..8).for_each(|_| c = if c & 0x8000 != 0 { c << 1 ^ 0x8005 } else { c << 1 });
        c
    })
}

/// FLAC 16 bit, blocchi da 4096; per lo stereo sceglie la decorrelazione migliore.
pub fn encode(p: &Pcm) -> Result<Vec<u8>> {
    let nch = p.channels as usize;
    if nch == 0 || nch > 8 || p.rate == 0 || p.rate >= 1 << 20 {
        return Err(Error::Unsupported);
    }
    let total = p.frames() as u64;
    let mut w = W { v: Vec::from(*b"fLaC\x80\0\0\x22"), acc: 0, n: 0 };
    w.put(16, BLOCK as u64);
    w.put(16, BLOCK as u64);
    w.put(48, 0);
    w.put(20, p.rate as u64);
    w.put(3, nch as u64 - 1);
    w.put(5, 15);
    w.put(36, total);
    w.v.extend_from_slice(&[0; 16]);
    for (fnum, blk) in p.data.chunks(BLOCK * nch).enumerate() {
        let n = blk.len() / nch;
        let mut ch: Vec<Vec<i32>> = vec![Vec::with_capacity(n); nch];
        for f in blk.chunks(nch) {
            f.iter().zip(ch.iter_mut()).for_each(|(&s, c)| c.push(s as i32));
        }
        let mut subs: Vec<(Vec<i32>, u32, Sub)> = Vec::new();
        let mut ca = nch as u64 - 1;
        if nch == 2 {
            let side: Vec<i32> = ch[0].iter().zip(&ch[1]).map(|(l, r)| l - r).collect();
            let mid: Vec<i32> = ch[0].iter().zip(&ch[1]).map(|(l, r)| (l + r) >> 1).collect();
            let (l, r, s, m) = (plan(&ch[0], 16), plan(&ch[1], 16), plan(&side, 17), plan(&mid, 16));
            let costs = [l.0 + r.0, l.0 + s.0, s.0 + r.0, m.0 + s.0];
            let best = (0..4).min_by_key(|&i| costs[i]).unwrap();
            let [c0, c1]: [Vec<i32>; 2] = ch.try_into().unwrap();
            subs = match best {
                0 => vec![(c0, 16, l.1), (c1, 16, r.1)],
                1 => vec![(c0, 16, l.1), (side, 17, s.1)],
                2 => vec![(side, 17, s.1), (c1, 16, r.1)],
                _ => vec![(mid, 16, m.1), (side, 17, s.1)],
            };
            ca = if best == 0 { 1 } else { 7 + best as u64 };
        } else {
            for c in ch {
                let s = plan(&c, 16).1;
                subs.push((c, 16, s));
            }
        }
        let start = w.v.len();
        w.put(16, 0xFFF8);
        w.put(4, 7);
        w.put(4, 0);
        w.put(4, ca);
        w.put(4, 4 << 1);
        // Numero di fotogramma in UTF-8.
        let f = fnum as u64;
        if f < 0x80 {
            w.put(8, f);
        } else {
            let k = match f {
                ..0x800 => 2,
                0x800..0x1_0000 => 3,
                0x1_0000..0x20_0000 => 4,
                0x20_0000..0x400_0000 => 5,
                _ => 6,
            };
            w.put(8, (0xFF00 >> k & 0xFF) | f >> (6 * (k - 1)));
            (1..k).rev().for_each(|i| w.put(8, 0x80 | (f >> (6 * (i - 1)) & 63)));
        }
        w.put(16, n as u64 - 1);
        let c = crc8(&w.v[start..]);
        w.put(8, c as u64);
        for (x, bps, s) in &subs {
            write_sub(&mut w, x, *bps, s);
        }
        w.align();
        let c = crc16(&w.v[start..]);
        w.put(16, c as u64);
    }
    Ok(w.v)
}
