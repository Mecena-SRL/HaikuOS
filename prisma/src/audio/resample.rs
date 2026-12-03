//! Ricampionamento in streaming a rapporto arbitrario. Il rapporto `da/a` è
//! razionale esatto (niente deriva su ore di audio); il filtro è un sinc
//! finestrato con Kaiser in tabella polifase (256 fasi interpolate), che in
//! discesa si allarga per non lasciare passare l'aliasing. `Quality::Linear` è
//! la via veloce a interpolazione lineare. Campioni f32 interleaved.
use super::math::{sin, sqrt};
use crate::{Error, Pcm, Result};
use alloc::{vec, vec::Vec};
use core::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// Interpolazione lineare (~55 dB su un tono a 1 kHz): la più veloce, per anteprime.
    Linear,
    /// 16 prese: rapporto segnale/errore ~75 dB.
    Fast,
    /// 32 prese, ~90 dB.
    Good,
    /// 64 prese, ~110 dB.
    Best,
}

const PHASES: usize = 256;

pub struct Resampler {
    ch: usize,
    from: u64,
    to: u64,
    taps: usize,
    /// (PHASES+1) righe di `taps` coefficienti.
    table: Vec<f32>,
    coef: Vec<f32>,
    /// Ultimi `taps` fotogrammi, scritti due volte per avere sempre una finestra contigua.
    hist: Vec<f32>,
    w: usize,
    /// Fotogrammi entrati (veri + zeri di coda) e solo quelli veri.
    n: u64,
    real: u64,
    /// Posizione della prossima uscita: `ipos + frac/to`.
    ipos: u64,
    frac: u64,
    made: u64,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Bessel modificata I0 (serie), per la finestra di Kaiser.
fn i0(x: f32) -> f32 {
    let (mut s, mut t, mut k) = (1.0, 1.0, 1.0);
    while t > s * 1e-9 {
        t *= (x / (2.0 * k)) * (x / (2.0 * k));
        s += t;
        k += 1.0;
    }
    s
}

impl Resampler {
    /// `channels` canali da `from` Hz a `to` Hz.
    pub fn new(channels: usize, from: u32, to: u32, q: Quality) -> Result<Self> {
        if channels == 0 || from == 0 || to == 0 {
            return Err(Error::Unsupported);
        }
        let g = gcd(from as u64, to as u64);
        let (from, to) = (from as u64 / g, to as u64 / g);
        let q = if from == to { Quality::Linear } else { q }; // copia esatta
        let (base, beta, roll) = match q {
            Quality::Linear => (2, 0.0, 1.0),
            Quality::Fast => (16, 6.0, 0.86),
            Quality::Good => (32, 8.5, 0.91),
            Quality::Best => (64, 10.0, 0.94),
        };
        let down = (from as f32 / to as f32).max(1.0);
        let taps = if base == 2 { 2 } else { (((base as f32 * down) as usize).div_ceil(2) * 2).min(1024) };
        let half = taps / 2;
        let fc = roll / down;
        let mut table = vec![0.0; (PHASES + 1) * taps];
        for (p, row) in table.chunks_exact_mut(taps).enumerate() {
            let phi = p as f32 / PHASES as f32;
            for (k, c) in row.iter_mut().enumerate() {
                let t = phi - (k as f32 - (half as f32 - 1.0));
                *c = if base == 2 {
                    (1.0 - t.abs()).max(0.0)
                } else {
                    let x = t / half as f32;
                    let win = i0(beta * sqrt((1.0 - x * x).max(0.0))) / i0(beta);
                    let s = if t.abs() < 1e-6 { 1.0 } else { sin(PI * fc * t) / (PI * fc * t) };
                    fc * s * win
                };
            }
            let sum: f32 = row.iter().sum();
            row.iter_mut().for_each(|c| *c /= sum);
        }
        Ok(Resampler {
            ch: channels,
            from,
            to,
            taps,
            table,
            coef: vec![0.0; taps],
            hist: vec![0.0; 2 * taps * channels],
            w: 0,
            n: 0,
            real: 0,
            ipos: 0,
            frac: 0,
            made: 0,
        })
    }

    /// Ritardo introdotto, in fotogrammi d'ingresso.
    pub fn latency(&self) -> usize {
        self.taps / 2
    }

    /// Ricomincia da capo (dopo un salto di posizione).
    pub fn reset(&mut self) {
        self.hist.fill(0.0);
        (self.w, self.n, self.real, self.ipos, self.frac, self.made) = (0, 0, 0, 0, 0, 0);
    }

    /// Un fotogramma in coda (`None`: silenzio).
    fn push(&mut self, f: Option<&[f32]>) {
        let (ch, t) = (self.ch, self.taps);
        for k in [self.w, self.w + t] {
            let d = &mut self.hist[k * ch..][..ch];
            match f {
                Some(f) => d.copy_from_slice(f),
                None => d.fill(0.0),
            }
        }
        self.w = (self.w + 1) % t;
        self.n += 1;
    }

    fn emit(&mut self, out: &mut [f32]) {
        let (ch, t) = (self.ch, self.taps);
        let win = &self.hist[self.w * ch..][..t * ch]; // dal più vecchio al più nuovo
        let num = self.frac * PHASES as u64;
        let p = (num / self.to) as usize;
        let a = (num % self.to) as f32 / self.to as f32;
        if t == 2 {
            let b = (p as f32 + a) / PHASES as f32;
            for c in 0..ch {
                out[c] = win[c] + (win[ch + c] - win[c]) * b;
            }
        } else {
            let (h0, h1) = (&self.table[p * t..][..t], &self.table[(p + 1) * t..][..t]);
            for ((c, x), y) in self.coef.iter_mut().zip(h0).zip(h1) {
                *c = x + (y - x) * a;
            }
            for (c, o) in out.iter_mut().enumerate() {
                *o = self.coef.iter().zip(win[c..].iter().step_by(ch)).map(|(h, x)| h * x).sum();
            }
        }
        self.frac += self.from;
        self.ipos += self.frac / self.to;
        self.frac %= self.to;
        self.made += 1;
    }

    fn run(&mut self, input: &[f32], out: &mut [f32], zeros: u64) -> (usize, usize) {
        let ch = self.ch;
        let half = (self.taps / 2) as u64;
        let (mut i, mut o, mut z) = (0, 0, zeros);
        loop {
            while self.ipos + half < self.n && o + ch <= out.len() {
                if zeros > 0 && self.made >= self.want() {
                    return (i / ch, o / ch);
                }
                self.emit(&mut out[o..o + ch]);
                o += ch;
            }
            if o + ch > out.len() {
                break;
            }
            if i + ch <= input.len() {
                self.push(Some(&input[i..i + ch]));
                self.real += 1;
                i += ch;
            } else if z > 0 {
                self.push(None);
                z -= 1;
            } else {
                break;
            }
        }
        (i / ch, o / ch)
    }

    fn want(&self) -> u64 {
        (self.real * self.to).div_ceil(self.from)
    }

    /// Consuma ingresso e produce uscita finché c'è posto: (fotogrammi letti, scritti).
    pub fn process(&mut self, input: &[f32], out: &mut [f32]) -> (usize, usize) {
        self.run(input, out, 0)
    }

    /// Fine del flusso: svuota la coda del filtro. Va richiamata finché scrive
    /// qualcosa; in totale l'uscita è lunga `ceil(ingresso · a / da)`.
    pub fn flush(&mut self, out: &mut [f32]) -> usize {
        self.run(&[], out, (self.taps as u64) + 2).1
    }
}

/// Ricampiona un intero `Pcm` (fuori dal tempo reale).
pub fn resample(p: &Pcm, rate: u32, q: Quality) -> Result<Pcm> {
    let ch = p.channels as usize;
    if ch == 0 || !p.data.len().is_multiple_of(ch) {
        return Err(Error::Corrupt);
    }
    if rate == p.rate {
        return Ok(p.clone());
    }
    let mut r = Resampler::new(ch, p.rate, rate, q)?;
    let input: Vec<f32> = p.data.iter().map(|&x| x as f32 * (1.0 / 32768.0)).collect();
    let frames = (input.len() / ch) as u64;
    let mut out = vec![0f32; ((frames * rate as u64).div_ceil(p.rate as u64) as usize + 1) * ch];
    let (_, mut o) = r.process(&input, &mut out);
    loop {
        let k = r.flush(&mut out[o * ch..]);
        if k == 0 {
            break;
        }
        o += k;
    }
    out.truncate(o * ch);
    let data = out.iter().map(|&x| (x * 32768.0 + 0.5).clamp(-32768.0, 32767.0) as i32 as i16).collect();
    Ok(Pcm { rate, channels: p.channels, data })
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::audio::math::Rng;

    fn tone(rate: u32, f: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (0.5 * (2.0 * std::f64::consts::PI * f as f64 * i as f64 / rate as f64).sin()) as f32).collect()
    }

    fn all(r: &mut Resampler, x: &[f32], ch: usize) -> Vec<f32> {
        let mut out = vec![0.0; x.len() * 8 + 4096];
        let (i, mut o) = r.process(x, &mut out);
        assert_eq!(i * ch, x.len());
        loop {
            let k = r.flush(&mut out[o * ch..]);
            if k == 0 {
                break;
            }
            o += k;
        }
        out.truncate(o * ch);
        out
    }

    /// Rapporto segnale/errore (dB) rispetto al seno ideale, lontano dai bordi.
    fn snr(y: &[f32], rate: u32, f: f32) -> f32 {
        let (mut s, mut e) = (0f64, 0f64);
        for (i, &v) in y.iter().enumerate().skip(200).take(y.len() - 400) {
            let want = 0.5 * (2.0 * std::f64::consts::PI * f as f64 * i as f64 / rate as f64).sin();
            s += want * want;
            e += (v as f64 - want).powi(2);
        }
        (10.0 * (s / e).log10()) as f32
    }

    #[test]
    fn quality_and_length() {
        let x = tone(44100, 1000.0, 20000);
        for (q, min) in [(Quality::Linear, 50.0), (Quality::Fast, 70.0), (Quality::Good, 85.0), (Quality::Best, 100.0)] {
            for to in [48000, 96000, 22050, 8000, 44101] {
                let mut r = Resampler::new(1, 44100, to, q).unwrap();
                let y = all(&mut r, &x, 1);
                assert_eq!(y.len() as u64, (20000u64 * to as u64).div_ceil(44100), "{q:?} {to}");
                let s = snr(&y, to, 1000.0);
                assert!(s > min, "{q:?} {to}: {s}");
            }
        }
    }

    #[test]
    fn identity() {
        let mut g = Rng(5);
        let x: Vec<f32> = (0..3000).map(|_| g.f()).collect();
        for q in [Quality::Linear, Quality::Fast, Quality::Best] {
            let mut r = Resampler::new(2, 48000, 48000, q).unwrap();
            let y = all(&mut r, &x, 2);
            assert_eq!(y.len(), x.len());
            assert!(y.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6), "{q:?}");
        }
    }

    #[test]
    fn antialias() {
        // 15 kHz a 48 kHz → 22050: deve sparire (sopra la nuova Nyquist).
        let x = tone(48000, 15000.0, 48000);
        for (q, max) in [(Quality::Fast, -70.0), (Quality::Good, -90.0), (Quality::Best, -100.0)] {
            let mut r = Resampler::new(1, 48000, 22050, q).unwrap();
            let y = all(&mut r, &x, 1);
            let e = y[500..y.len() - 500].iter().map(|v| v * v).sum::<f32>() / (y.len() - 1000) as f32;
            let db = 10.0 * e.log10() - 10.0 * (0.125f32).log10();
            assert!(db < max, "{q:?} {db}");
        }
    }

    #[test]
    fn streaming_matches_one_shot() {
        let mut g = Rng(9);
        let x: Vec<f32> = (0..6000).map(|_| g.f()).collect();
        let mut a = Resampler::new(2, 44100, 48000, Quality::Good).unwrap();
        let want = all(&mut a, &x, 2);
        let mut b = Resampler::new(2, 44100, 48000, Quality::Good).unwrap();
        let (mut got, mut i) = (Vec::new(), 0);
        let mut buf = [0f32; 64];
        while i < x.len() {
            let n = ((g.bits() % 300) as usize * 2).min(x.len() - i);
            let mut part = &x[i..i + n];
            while !part.is_empty() {
                let (c, o) = b.process(part, &mut buf[..(g.bits() % 30 + 2) as usize * 2]);
                got.extend_from_slice(&buf[..o * 2]);
                part = &part[c * 2..];
            }
            i += n;
        }
        loop {
            let o = b.flush(&mut buf);
            if o == 0 {
                break;
            }
            got.extend_from_slice(&buf[..o * 2]);
        }
        assert_eq!(got, want);
    }

    #[test]
    fn pcm() {
        let p = crate::audio::tone(44100, 2, 4410);
        let q = resample(&p, 48000, Quality::Good).unwrap();
        assert_eq!((q.rate, q.channels, q.data.len()), (48000, 2, 4800 * 2));
        assert!(Resampler::new(0, 1, 1, Quality::Fast).is_err() && Resampler::new(1, 0, 1, Quality::Fast).is_err());
    }
}
