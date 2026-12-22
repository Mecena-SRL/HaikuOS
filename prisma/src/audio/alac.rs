//! ALAC, l'Apple Lossless degli M4A: 16, 20, 24 e 32 bit, fino a 7.1, senza perdere un bit. Formato
//! descritto dal lettore di riferimento di Apple (Apache-2.0); qui codice nostro, a soli interi.
use super::mp3::Bits;
use crate::{Error, Result};
use alloc::{vec, vec::Vec};

/// Dove va ogni canale del flusso nell'ordine di WAV, per numero di canali.
const ORDER: [&[usize]; 9] =
    [&[], &[0], &[0, 1], &[1, 2, 0], &[1, 2, 0, 3], &[1, 2, 0, 3, 4], &[1, 2, 0, 5, 3, 4], &[1, 2, 0, 6, 3, 4, 5], &[3, 4, 0, 7, 5, 6, 1, 2]];

pub struct AlacDecoder {
    pub rate: u32,
    pub channels: u16,
    pub bits: u32,
    /// Campioni per canale in un pacchetto intero.
    len: usize,
    /// Parametri dei codici adattivi: storia, partenza, lunghezza massima.
    pb: u32,
    mb: u32,
    kb: u32,
}

impl AlacDecoder {
    /// `head`: i 24 byte di configurazione del contenitore.
    pub fn new(head: &[u8]) -> Result<AlacDecoder> {
        let &[a, b, c, d, _, bits, pb, mb, kb, channels, .., r0, r1, r2, r3] = head.get(..24).ok_or(Error::Corrupt)? else { return Err(Error::Corrupt) };
        let len = u32::from_be_bytes([a, b, c, d]) as usize;
        let rate = u32::from_be_bytes([r0, r1, r2, r3]);
        if !matches!(bits, 16 | 20 | 24 | 32) || !(1..=8).contains(&channels) || !(1..=1 << 16).contains(&len) || rate == 0 || kb > 31 {
            return Err(Error::Unsupported);
        }
        Ok(AlacDecoder { rate, channels: channels as u16, bits: bits as u32, len, pb: pb as u32, mb: mb as u32, kb: kb as u32 })
    }

    /// Quanti campioni per canale ha un pacchetto: l'ultimo di solito è più corto.
    pub fn samples(&self, pk: &[u8]) -> usize {
        let mut b = Bits { b: pk, pos: 19 };
        if b.get(4) >> 3 != 0 { (b.get(32) as usize).min(self.len) } else { self.len }
    }

    /// Aggiunge a `out` i campioni di un pacchetto, Q31, interlacciati nell'ordine di WAV.
    pub fn decode(&self, pk: &[u8], out: &mut Vec<i32>) -> Result<()> {
        let mut b = Bits { b: pk, pos: 0 };
        let (ch, n, at) = (self.channels as usize, self.samples(pk), out.len());
        out.resize(at + n * ch, 0);
        let mut k = 0;
        while k < ch {
            let two = match b.get(3) {
                0 | 3 => 1,
                1 if k + 1 < ch => 2,
                7 => break,
                _ => return Err(Error::Corrupt),
            };
            let x = self.element(&mut b, two, n)?;
            for (c, x) in x.iter().enumerate() {
                let to = ORDER[ch].iter().position(|&o| o == k + c).unwrap_or(k + c);
                for (o, v) in out[at + to..].iter_mut().step_by(ch).zip(x) {
                    *o = v << (32 - self.bits);
                }
            }
            if b.pos > pk.len() * 8 {
                return Err(Error::Corrupt);
            }
            k += two;
        }
        Ok(())
    }

    /// Un canale o una coppia.
    fn element(&self, b: &mut Bits, two: usize, n: usize) -> Result<Vec<Vec<i32>>> {
        b.get(16);
        let (partial, low, plain) = (b.get(1), b.get(2) * 8, b.get(1));
        if partial != 0 && b.get(32) as usize != n || low >= self.bits {
            return Err(Error::Corrupt);
        }
        let mut x = vec![vec![0i32; n]; two];
        if plain != 0 {
            for i in 0..n {
                x.iter_mut().for_each(|x| x[i] = signed(b.get(self.bits), self.bits));
            }
            return Ok(x);
        }
        let (shift, weight) = (b.get(8), b.get(8) as i8 as i32);
        let mut heads = Vec::new();
        for _ in 0..two {
            let (mode, den, pb) = (b.get(4), b.get(4), b.get(3));
            let coefs: Vec<i32> = (0..b.get(5)).map(|_| b.get(16) as i16 as i32).collect();
            heads.push((mode, den, pb, coefs));
        }
        // I bit bassi di ogni campione, a parte e senza compressione.
        let mut tail = Bits { b: b.b, pos: b.pos };
        b.pos += n * two * low as usize;
        let bits = self.bits - low + two as u32 - 1;
        if bits > 32 || shift > 31 {
            return Err(Error::Unsupported);
        }
        for (x, (mode, den, pb, mut coefs)) in x.iter_mut().zip(heads) {
            self.codes(b, self.pb * pb / 4, bits, x)?;
            if mode != 0 {
                rebuild(x, None, 0, bits);
            }
            rebuild(x, Some(&mut coefs), den, bits);
        }
        if let ([l, r], true) = (&mut x[..], weight != 0) {
            for (u, v) in l.iter_mut().zip(r) {
                *u = u.wrapping_add(*v).wrapping_sub(weight.wrapping_mul(*v) >> shift);
                *v = u.wrapping_sub(*v);
            }
        }
        if low > 0 {
            for i in 0..n {
                x.iter_mut().for_each(|x| x[i] = x[i] << low | tail.get(low) as i32);
            }
        }
        Ok(x)
    }

    /// Le differenze: codici di Rice con la lunghezza che segue la media, e corse di zeri.
    fn codes(&self, b: &mut Bits, pb: u32, bits: u32, x: &mut [i32]) -> Result<()> {
        let (mut mean, mut odd, mut i) = (self.mb, 0, 0);
        while i < x.len() {
            let k = (31 - ((mean >> 9) + 3).leading_zeros()).min(self.kb);
            let n = code(b, k, (1 << k) - 1, bits);
            let v = n.wrapping_add(odd);
            x[i] = (v.wrapping_add(1) >> 1) as i32 * if v & 1 != 0 { -1 } else { 1 };
            i += 1;
            mean = if n > 0xFFFF { 0xFFFF } else { pb.wrapping_mul(v).wrapping_add(mean).wrapping_sub(pb.wrapping_mul(mean) >> 9) };
            odd = 0;
            if mean < 128 && i < x.len() {
                let k = mean.leading_zeros() - 24 + ((mean + 16) >> 6);
                let n = code(b, k, (1 << k.min(self.kb)) - 1, 16) as usize;
                if n > x.len() - i {
                    return Err(Error::Corrupt);
                }
                i += n;
                odd = (n < 0xFFFF) as u32;
                mean = 0;
            }
        }
        Ok(())
    }
}

impl crate::codec::AudioDecoder for AlacDecoder {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn samples(&self, p: &[u8]) -> usize {
        AlacDecoder::samples(self, p)
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        AlacDecoder::decode(self, p, out)
    }
}

/// Un codice: fino a otto uni contano a passi di `m`, poi `k` bit; nove uni e il valore è scritto intero.
fn code(b: &mut Bits, k: u32, m: u32, plain: u32) -> u32 {
    let ones = b.peek().leading_ones().min(9);
    b.pos += ones as usize;
    if ones == 9 {
        return b.get(plain);
    }
    b.pos += 1;
    let v = b.get(k);
    if v < 2 {
        // Il codice corto: l'ultimo bit è già del prossimo.
        b.pos -= (k > 0) as usize;
        ones * m
    } else {
        ones * m + v - 1
    }
}

fn signed(v: u32, bits: u32) -> i32 {
    (v << (32 - bits)) as i32 >> (32 - bits)
}

/// Dalle differenze ai campioni. Senza coefficienti ogni campione parte da quello prima; con i
/// coefficienti la previsione guarda gli ultimi, e si corregge a ogni passo.
fn rebuild(x: &mut [i32], coefs: Option<&mut Vec<i32>>, den: u32, bits: u32) {
    let c = match coefs {
        Some(c) if c.is_empty() => return,
        Some(c) if c.len() < 31 => &mut c[..],
        _ => &mut [],
    };
    let n = c.len();
    let half = if den > 0 { 1 << (den - 1) } else { 0 };
    for j in 1..x.len() {
        let d = x[j];
        if n == 0 || j <= n {
            x[j] = signed(d.wrapping_add(x[j - 1]) as u32, bits);
            continue;
        }
        let top = x[j - n - 1];
        let past = &x[j - n..j];
        let sum = c.iter().zip(past.iter().rev()).fold(half, |s: i32, (c, p)| s.wrapping_add(c.wrapping_mul(p.wrapping_sub(top))));
        let new = signed(d.wrapping_add(top).wrapping_add(sum >> den) as u32, bits);
        let (way, mut left) = (d.signum(), d);
        for (k, (c, p)) in c.iter_mut().rev().zip(past).enumerate() {
            if left.signum() != way || way == 0 {
                break;
            }
            let e = top.wrapping_sub(*p);
            let s = e.signum() * way;
            *c = (*c - s) as i16 as i32;
            left = left.wrapping_sub((k as i32 + 1).wrapping_mul(s.wrapping_mul(e) >> den));
        }
        x[j] = new;
    }
}
