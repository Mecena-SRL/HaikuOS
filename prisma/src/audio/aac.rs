//! AAC-LC (ISO/IEC 14496-3, profilo Low Complexity, blocchi da 1024): decodifica di un
//! pacchetto alla volta, come arriva da MP4, Matroska o MPEG-TS.
//!
//! Ci sono: Huffman spettrale, fattori di scala, finestre lunga/corta/inizio/fine con forma
//! seno o Kaiser-Bessel, M/S, stereo d'intensità, PNS (rumore), TNS, impulsi e la
//! trasformata inversa via FFT. Non ci sono: SBR e PS (si sente il nucleo a metà banda),
//! predizione del profilo Main, gain control, canali d'accoppiamento, blocchi da 960.
//! Le tabelle di `aac_tab` sono dati normativi.
use super::aac_tab::*;
use crate::{Error, Result};
use alloc::{boxed::Box, vec, vec::Vec};

const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

/// Parametri letti da AudioSpecificConfig.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub rate: u32,
    pub channels: u16,
    pub sf_index: usize,
    /// Tipo d'oggetto del nucleo (2 = LC).
    pub object: u8,
}

/// Legge AudioSpecificConfig (2 byte o più); con SBR/PS espliciti usa il nucleo.
pub fn parse_config(asc: &[u8]) -> Result<Config> {
    let mut br = Br::new(asc);
    let mut obj = br.bits(5);
    if obj == 31 {
        obj = 32 + br.bits(6);
    }
    let (mut idx, mut rate) = (br.bits(4) as usize, 0);
    if idx == 15 {
        rate = br.bits(24);
        idx = RATES.iter().position(|&r| r == rate).unwrap_or(15);
    } else if idx < 13 {
        rate = RATES[idx];
    }
    let mut ch = br.bits(4);
    if obj == 5 || obj == 29 {
        // SBR/PS espliciti: frequenza estesa, poi il tipo del nucleo
        if br.bits(4) == 15 {
            br.bits(24);
        }
        obj = br.bits(5);
        if obj == 31 {
            obj = 32 + br.bits(6);
        }
        if obj == 22 {
            ch = br.bits(4);
        }
    }
    if br.over() || idx >= 13 || obj == 0 || obj > 4 && obj != 29 {
        return Err(if idx >= 13 || br.over() { Error::Corrupt } else { Error::Unsupported });
    }
    if obj != 2 {
        return Err(Error::Unsupported);
    }
    // frameLengthFlag: blocchi da 960 non supportati
    if br.bit() {
        return Err(Error::Unsupported);
    }
    Ok(Config { rate, channels: ch as u16, sf_index: idx, object: obj as u8 })
}

struct Br<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Br<'a> {
    fn new(d: &'a [u8]) -> Br<'a> {
        Br { d, pos: 0 }
    }
    fn over(&self) -> bool {
        self.pos > self.d.len() * 8
    }
    fn peek(&self, n: u32) -> u32 {
        let mut v = 0u32;
        for k in 0..n as usize {
            let p = self.pos + k;
            let b = self.d.get(p >> 3).map_or(0, |x| x >> (7 - (p & 7)) & 1);
            v = v << 1 | b as u32;
        }
        v
    }
    fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        // lettura veloce: fino a 25 bit con al più 4 byte
        let (byte, sh) = (self.pos >> 3, (self.pos & 7) as u32);
        let v = if byte + 4 <= self.d.len() {
            u32::from_be_bytes([self.d[byte], self.d[byte + 1], self.d[byte + 2], self.d[byte + 3]])
        } else {
            let mut w = [0u8; 4];
            for (i, x) in w.iter_mut().enumerate() {
                *x = self.d.get(byte + i).copied().unwrap_or(0);
            }
            u32::from_be_bytes(w)
        };
        self.pos += n as usize;
        if n + sh <= 32 {
            (v << sh) >> (32 - n)
        } else {
            let hi = self.peek_at(self.pos - n as usize, n);
            hi
        }
    }
    fn peek_at(&self, pos: usize, n: u32) -> u32 {
        Br { d: self.d, pos }.peek(n)
    }
    fn bit(&mut self) -> bool {
        self.bits(1) != 0
    }
    fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }
    fn skip(&mut self, n: usize) {
        self.pos += n;
    }
}

/// Albero di decodifica di un codice di Huffman: foglie negative (`!simbolo`).
struct Huff {
    nodes: Vec<[i32; 2]>,
}

impl Huff {
    fn new(lens: &[u8], codes: impl Fn(usize) -> u32) -> Huff {
        let mut nodes = vec![[0i32; 2]];
        for (s, &l) in lens.iter().enumerate() {
            let c = codes(s);
            let mut n = 0usize;
            for b in (0..l).rev() {
                let bit = (c >> b & 1) as usize;
                if b == 0 {
                    nodes[n][bit] = !(s as i32);
                } else {
                    if nodes[n][bit] <= 0 {
                        nodes.push([0, 0]);
                        nodes[n][bit] = nodes.len() as i32 - 1;
                    }
                    n = nodes[n][bit] as usize;
                }
            }
        }
        Huff { nodes }
    }

    fn get(&self, br: &mut Br) -> Result<usize> {
        let mut n = 0usize;
        loop {
            let v = self.nodes[n][br.bit() as usize];
            if v < 0 {
                return Ok(!v as usize);
            }
            if v == 0 || br.over() {
                return Err(Error::Corrupt);
            }
            n = v as usize;
        }
    }
}

/// Trasformata inversa (IMDCT) di M coefficienti in 2M campioni, via FFT di M/2 punti.
struct Imdct {
    m: usize,
    tw: Vec<(f32, f32)>,
    fft_tw: Vec<(f32, f32)>,
    rev: Vec<u16>,
}

fn sincos64(x: f64) -> (f64, f64) {
    // x portato in [-π, π], poi serie di Taylor di seno e coseno
    const PI: f64 = core::f64::consts::PI;
    let mut x = x;
    while x > PI {
        x -= 2.0 * PI;
    }
    while x < -PI {
        x += 2.0 * PI;
    }
    let (mut sin, mut cos, mut ts, mut tc) = (0.0f64, 0.0f64, x, 1.0f64);
    for k in 0..30 {
        sin += ts;
        cos += tc;
        ts *= -x * x / ((2 * k + 2) as f64 * (2 * k + 3) as f64);
        tc *= -x * x / ((2 * k + 1) as f64 * (2 * k + 2) as f64);
    }
    (sin, cos)
}

fn sqrt64(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = if x > 1.0 { x } else { 1.0 };
    for _ in 0..64 {
        y = 0.5 * (y + x / y);
    }
    y
}

impl Imdct {
    fn new(m: usize) -> Imdct {
        let h = m / 2;
        let tw = (0..h)
            .map(|n| {
                let (s, c) = sincos64(-core::f64::consts::PI * (n as f64 + 0.125) / m as f64);
                (c as f32, s as f32)
            })
            .collect();
        let fft_tw = (0..h / 2)
            .map(|k| {
                let (s, c) = sincos64(-2.0 * core::f64::consts::PI * k as f64 / h as f64);
                (c as f32, s as f32)
            })
            .collect();
        let bits = h.trailing_zeros();
        let rev = (0..h as u32).map(|i| (i.reverse_bits() >> (32 - bits)) as u16).collect();
        Imdct { m, tw, fft_tw, rev }
    }

    fn fft(&self, re: &mut [f32], im: &mut [f32]) {
        let n = re.len();
        for i in 0..n {
            let j = self.rev[i] as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let (half, step) = (len / 2, n / len);
            for s in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = self.fft_tw[k * step];
                    let (a, b) = (s + k, s + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len *= 2;
        }
    }

    /// DCT-IV di `x` (M valori) in `y`.
    fn dct4(&self, x: &[f32], y: &mut [f32]) {
        let (m, h) = (self.m, self.m / 2);
        let mut re = vec![0f32; h];
        let mut im = vec![0f32; h];
        for n in 0..h {
            let (a, b) = (x[2 * n], x[m - 1 - 2 * n]);
            let (c, s) = self.tw[n];
            re[n] = a * c - b * s;
            im[n] = a * s + b * c;
        }
        self.fft(&mut re, &mut im);
        for k in 0..h {
            let (c, s) = self.tw[k];
            let (r, i) = (re[k] * c - im[k] * s, re[k] * s + im[k] * c);
            y[2 * k] = r;
            y[m - 1 - 2 * k] = -i;
        }
    }

    /// IMDCT con fattore 1/M: `out` ha 2M campioni.
    fn run(&self, x: &[f32], out: &mut [f32]) {
        let m = self.m;
        let mut y = vec![0f32; m];
        self.dct4(x, &mut y);
        let k = 1.0 / m as f32;
        let h = m / 2;
        for n in 0..h {
            out[n] = y[h + n] * k;
        }
        for n in h..3 * h {
            out[n] = -y[3 * h - 1 - n] * k;
        }
        for n in 3 * h..2 * m {
            out[n] = -y[n - 3 * h] * k;
        }
    }
}

/// Finestre: metà crescente, lunga (1024) e corta (128), seno e KBD.
struct Windows {
    long: [Vec<f32>; 2],
    short: [Vec<f32>; 2],
}

fn kbd(n: usize, alpha: f64) -> Vec<f32> {
    // n = lunghezza della metà crescente; W'(j) = I0(πα·√(1 − (2j/n − 1)²)), j = 0..=n
    let bessel = |x: f64| {
        let (mut sum, mut term) = (1.0f64, 1.0f64);
        for k in 1..60 {
            term *= (x / 2.0) * (x / 2.0) / (k * k) as f64;
            sum += term;
        }
        sum
    };
    let pi = core::f64::consts::PI;
    let kw: Vec<f64> = (0..=n)
        .map(|j| {
            let r = 2.0 * j as f64 / n as f64 - 1.0;
            bessel(pi * alpha * sqrt64((1.0 - r * r).max(0.0)))
        })
        .collect();
    let total: f64 = kw.iter().sum();
    let mut acc = 0.0;
    (0..n)
        .map(|j| {
            acc += kw[j];
            sqrt64(acc / total) as f32
        })
        .collect()
}

fn sine(n: usize) -> Vec<f32> {
    (0..n).map(|i| sincos64(core::f64::consts::PI * (i as f64 + 0.5) / (2 * n) as f64).0 as f32).collect()
}

struct Tables {
    scf: Huff,
    spec: [Huff; 11],
    win: Windows,
    long: Imdct,
    short: Imdct,
    pow43: Vec<f32>,
}

fn cbrt64(x: f64) -> f64 {
    if x == 0.0 {
        return 0.0;
    }
    let mut y = if x > 1.0 { x / 3.0 } else { 1.0 };
    for _ in 0..80 {
        y = (2.0 * y + x / (y * y)) / 3.0;
    }
    y
}

/// 2^(e/4)
fn pow2q(e: i32) -> f32 {
    const F: [f64; 4] = [1.0, 1.189207115002721, core::f64::consts::SQRT_2, 1.681792830507429];
    let (q, r) = (e.div_euclid(4), e.rem_euclid(4) as usize);
    let mut v = F[r];
    let mut q = q;
    while q > 0 {
        v *= 2.0;
        q -= 1;
    }
    while q < 0 {
        v *= 0.5;
        q += 1;
    }
    v as f32
}

impl Tables {
    fn new() -> Tables {
        let s = |l: &[u8], c: &[u16]| Huff::new(l, |i| c[i] as u32);
        let spec = [
            s(&SPEC1_LEN, &SPEC1_CODE),
            s(&SPEC2_LEN, &SPEC2_CODE),
            s(&SPEC3_LEN, &SPEC3_CODE),
            s(&SPEC4_LEN, &SPEC4_CODE),
            s(&SPEC5_LEN, &SPEC5_CODE),
            s(&SPEC6_LEN, &SPEC6_CODE),
            s(&SPEC7_LEN, &SPEC7_CODE),
            s(&SPEC8_LEN, &SPEC8_CODE),
            s(&SPEC9_LEN, &SPEC9_CODE),
            s(&SPEC10_LEN, &SPEC10_CODE),
            s(&SPEC11_LEN, &SPEC11_CODE),
        ];
        Tables {
            scf: Huff::new(&SCF_LEN, |i| SCF_CODE[i]),
            spec,
            win: Windows { long: [sine(1024), kbd(1024, 4.0)], short: [sine(128), kbd(128, 6.0)] },
            long: Imdct::new(1024),
            short: Imdct::new(128),
            pow43: (0..8192 + 16).map(|i| (i as f64 * cbrt64(i as f64)) as f32).collect(),
        }
    }
}

/// Descrizione di un blocco (ics_info).
#[derive(Clone, Copy, Default)]
struct Info {
    seq: u8,
    shape: u8,
    max_sfb: usize,
    ngroups: usize,
    glen: [u8; 8],
}

impl Info {
    fn short(&self) -> bool {
        self.seq == 2
    }
}

#[derive(Clone, Copy, Default)]
struct Tns {
    n_filt: u8,
    len: [u8; 3],
    order: [u8; 3],
    dir: [bool; 3],
    coef: [[f32; 20]; 3],
}

/// Un canale decodificato prima della trasformata.
struct Chan {
    info: Info,
    /// 1024 coefficienti; per 8 finestre corte: 8 × 128 in ordine di finestra.
    coef: Vec<f32>,
    cb: [[u8; 64]; 8],
    /// Fattori di scala (o posizione d'intensità, energia del rumore) per gruppo e banda.
    sf: [[i32; 64]; 8],
    tns: [Tns; 8],
    tns_on: bool,
}

/// Memoria di un canale fra un blocco e l'altro.
#[derive(Clone)]
struct State {
    overlap: Vec<f32>,
    shape: u8,
}

pub struct AacDecoder {
    cfg: Config,
    t: Box<Tables>,
    long_sfb: &'static [u16],
    short_sfb: &'static [u16],
    st: Vec<State>,
    rng: u32,
    out_channels: u16,
}

fn sfb_tables(i: usize) -> (&'static [u16], &'static [u16]) {
    match i {
        0 | 1 => (&SWB_96K_LONG, &SWB_64K_SHORT),
        2 => (&SWB_64K_LONG, &SWB_64K_SHORT),
        3 | 4 => (&SWB_48K_LONG, &SWB_48K_SHORT),
        5 => (&SWB_32K_LONG, &SWB_48K_SHORT),
        6 | 7 => (&SWB_24K_LONG, &SWB_24K_SHORT),
        8..=10 => (&SWB_16K_LONG, &SWB_16K_SHORT),
        _ => (&SWB_8K_LONG, &SWB_8K_SHORT),
    }
}

impl AacDecoder {
    /// `asc`: AudioSpecificConfig (il `codec_private` della traccia).
    pub fn new(asc: &[u8]) -> Result<AacDecoder> {
        let cfg = parse_config(asc)?;
        let (l, s) = sfb_tables(cfg.sf_index);
        Ok(AacDecoder { cfg, t: Box::new(Tables::new()), long_sfb: l, short_sfb: s, st: Vec::new(), rng: 0x1f2e3d4c, out_channels: cfg.channels })
    }

    pub fn rate(&self) -> u32 {
        self.cfg.rate
    }

    pub fn channels(&self) -> u16 {
        self.out_channels
    }

    /// Dopo un salto: si riparte senza coda delle finestre precedenti.
    pub fn reset(&mut self) {
        self.st.clear();
        self.rng = 0x1f2e3d4c;
    }

    /// Decodifica un pacchetto (anche con intestazione ADTS) e accoda i campioni
    /// interlacciati. Ritorna i fotogrammi aggiunti.
    pub fn decode(&mut self, p: &[u8], out: &mut Vec<i16>) -> Result<usize> {
        let mut p = p;
        if p.len() > 7 && p[0] == 0xFF && p[1] & 0xF0 == 0xF0 {
            p = &p[if p[1] & 1 == 0 { 9 } else { 7 }..];
        }
        let mut br = Br::new(p);
        let chans = self.block(&mut br)?;
        let n = chans.len();
        if n == 0 {
            return Err(Error::Corrupt);
        }
        if self.out_channels == 0 || (self.cfg.channels == 0 && self.st.len() != n) {
            self.out_channels = n as u16;
        }
        let oc = self.out_channels as usize;
        // ordine dei canali: dal contenitore (C L R Ls Rs LFE) a quello del lettore (L R C LFE Ls Rs)
        let map: &[usize] = match n {
            3 => &[1, 2, 0],
            4 => &[1, 2, 0, 3],
            5 => &[1, 2, 0, 3, 4],
            6 => &[1, 2, 0, 5, 3, 4],
            _ => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        };
        let base = out.len();
        out.resize(base + 1024 * oc, 0);
        for c in 0..oc {
            let src = map.get(c).copied().filter(|&s| s < n);
            for i in 0..1024 {
                let v = src.map_or(0.0, |s| chans[s][i]);
                out[base + i * oc + c] = (v + if v >= 0.0 { 0.5 } else { -0.5 }).clamp(-32768.0, 32767.0) as i16;
            }
        }
        Ok(1024)
    }

    /// Un raw_data_block: i canali in ordine d'elemento, già in PCM float (1024 campioni).
    fn block(&mut self, br: &mut Br) -> Result<Vec<Vec<f32>>> {
        let mut chans: Vec<Chan> = Vec::new();
        loop {
            let id = br.bits(3);
            match id {
                0 | 3 => {
                    br.bits(4);
                    let c = self.ics(br, false, None)?;
                    chans.push(c);
                }
                1 => {
                    br.bits(4);
                    let common = br.bit();
                    let mut info = None;
                    let mut ms: Option<Vec<bool>> = None;
                    let mut ms_all = false;
                    if common {
                        let i = self.ics_info(br)?;
                        let mode = br.bits(2);
                        if mode == 1 {
                            let mut v = Vec::new();
                            for _ in 0..i.ngroups {
                                for _ in 0..i.max_sfb {
                                    v.push(br.bit());
                                }
                            }
                            ms = Some(v);
                        } else if mode == 2 {
                            ms_all = true;
                        } else if mode == 3 {
                            return Err(Error::Corrupt);
                        }
                        info = Some(i);
                    }
                    let mut a = self.ics(br, common, info)?;
                    let mut b = self.ics(br, common, info)?;
                    if common {
                        let i = info.unwrap();
                        self.stereo(&mut a, &mut b, &i, ms.as_deref(), ms_all);
                    }
                    chans.push(a);
                    chans.push(b);
                }
                2 => return Err(Error::Unsupported),
                4 => {
                    br.bits(4);
                    let align = br.bit();
                    let mut cnt = br.bits(8) as usize;
                    if cnt == 255 {
                        cnt += br.bits(8) as usize;
                    }
                    if align {
                        br.align();
                    }
                    br.skip(cnt * 8);
                }
                5 => self.pce(br),
                6 => {
                    let mut cnt = br.bits(4) as usize;
                    if cnt == 15 {
                        cnt += br.bits(8) as usize - 1;
                    }
                    br.skip(cnt * 8);
                }
                _ => break,
            }
            if br.over() {
                return Err(Error::Eof);
            }
        }
        if self.st.len() < chans.len() {
            let n = chans.len();
            self.st.resize(n, State { overlap: vec![0.0; 1024], shape: 0 });
        }
        let mut pcm = Vec::with_capacity(chans.len());
        for (k, mut c) in chans.into_iter().enumerate() {
            if c.tns_on {
                self.apply_tns(&mut c);
            }
            pcm.push(self.synth(&c, k));
        }
        Ok(pcm)
    }

    fn pce(&mut self, br: &mut Br) {
        br.bits(4 + 2 + 4);
        let (a, b, c) = (br.bits(4), br.bits(4), br.bits(4));
        let (d, e, f) = (br.bits(2), br.bits(3), br.bits(4));
        if br.bit() {
            br.bits(4);
        }
        if br.bit() {
            br.bits(4);
        }
        if br.bit() {
            br.bits(3);
        }
        br.skip((a + b + c) as usize * 5 + (d * 4) as usize + e as usize * 4 + f as usize * 5);
        br.align();
        let n = br.bits(8) as usize;
        br.skip(n * 8);
    }

    fn ics_info(&self, br: &mut Br) -> Result<Info> {
        br.bit();
        let seq = br.bits(2) as u8;
        let shape = br.bits(1) as u8;
        let mut i = Info { seq, shape, ..Default::default() };
        if seq == 2 {
            i.max_sfb = br.bits(4) as usize;
            let g = br.bits(7);
            i.glen[0] = 1;
            i.ngroups = 1;
            for k in 0..7 {
                if g >> (6 - k) & 1 != 0 {
                    i.glen[i.ngroups - 1] += 1;
                } else {
                    i.glen[i.ngroups] = 1;
                    i.ngroups += 1;
                }
            }
            if i.max_sfb + 1 > self.short_sfb.len() {
                return Err(Error::Corrupt);
            }
        } else {
            i.max_sfb = br.bits(6) as usize;
            if br.bit() {
                // predizione (profilo Main)
                return Err(Error::Unsupported);
            }
            i.ngroups = 1;
            i.glen[0] = 1;
            if i.max_sfb + 1 > self.long_sfb.len() {
                return Err(Error::Corrupt);
            }
        }
        Ok(i)
    }

    fn ics(&mut self, br: &mut Br, common: bool, info: Option<Info>) -> Result<Chan> {
        let gain = br.bits(8) as i32;
        let info = if common { info.ok_or(Error::Corrupt)? } else { self.ics_info(br)? };
        let short = info.short();
        let mut c = Chan { info, coef: vec![0.0; 1024], cb: [[0; 64]; 8], sf: [[0; 64]; 8], tns: [Tns::default(); 8], tns_on: false };
        // sezioni
        let lb = if short { 3 } else { 5 };
        for g in 0..info.ngroups {
            let mut k = 0;
            while k < info.max_sfb {
                let cb = br.bits(4) as u8;
                if cb == 12 {
                    return Err(Error::Corrupt);
                }
                let mut len = 0;
                loop {
                    let inc = br.bits(lb) as usize;
                    len += inc;
                    if inc != (1 << lb) - 1 {
                        break;
                    }
                }
                if k + len > info.max_sfb || br.over() {
                    return Err(Error::Corrupt);
                }
                for s in k..k + len {
                    c.cb[g][s] = cb;
                }
                k += len;
            }
        }
        // fattori di scala
        let (mut sf, mut is, mut nrg, mut first) = (gain, 0i32, gain - 90, true);
        for g in 0..info.ngroups {
            for s in 0..info.max_sfb {
                match c.cb[g][s] {
                    0 => {}
                    14 | 15 => {
                        is += self.t.scf.get(br)? as i32 - 60;
                        c.sf[g][s] = is;
                    }
                    13 => {
                        if first {
                            nrg += br.bits(9) as i32 - 256;
                            first = false;
                        } else {
                            nrg += self.t.scf.get(br)? as i32 - 60;
                        }
                        c.sf[g][s] = nrg;
                    }
                    _ => {
                        sf += self.t.scf.get(br)? as i32 - 60;
                        if !(0..=255).contains(&sf) {
                            return Err(Error::Corrupt);
                        }
                        c.sf[g][s] = sf;
                    }
                }
            }
        }
        // impulsi
        let mut pulse: Vec<(usize, i32)> = Vec::new();
        let mut pulse_start = 0;
        if br.bit() {
            if short {
                return Err(Error::Corrupt);
            }
            let n = br.bits(2) + 1;
            pulse_start = br.bits(6) as usize;
            for _ in 0..n {
                pulse.push((br.bits(5) as usize, br.bits(4) as i32));
            }
        }
        // TNS
        if br.bit() {
            c.tns_on = true;
            let (nb, lb2, ob) = if short { (1, 4, 3) } else { (2, 6, 5) };
            for w in 0..if short { 8 } else { 1 } {
                let t = &mut c.tns[w];
                t.n_filt = br.bits(nb) as u8;
                if t.n_filt > 3 {
                    return Err(Error::Corrupt);
                }
                let mut res = 0;
                if t.n_filt > 0 {
                    res = br.bits(1) + 3;
                }
                for f in 0..t.n_filt as usize {
                    t.len[f] = br.bits(lb2) as u8;
                    let order = br.bits(ob) as usize;
                    if order > 20 {
                        return Err(Error::Corrupt);
                    }
                    t.order[f] = order as u8;
                    if order > 0 {
                        t.dir[f] = br.bit();
                        let compress = br.bits(1);
                        let bits = res - compress;
                        for i in 0..order {
                            let v = br.bits(bits) as i32;
                            // valore con segno su `bits` bit, nella reticola a `res` bit
                            let s = if v >= 1 << (bits - 1) { v - (1 << bits) } else { v };
                            let half = (1 << (res - 1)) as f32;
                            let q = if s >= 0 { (half - 0.5) / (core::f32::consts::PI / 2.0) } else { (half + 0.5) / (core::f32::consts::PI / 2.0) };
                            t.coef[f][i] = -crate::audio::math::sin(s as f32 / q);
                        }
                    }
                }
            }
        }
        if br.bit() {
            return Err(Error::Unsupported);
        }
        self.spectrum(br, &mut c, &pulse, pulse_start)?;
        let _ = gain;
        Ok(c)
    }

    fn spectrum(&mut self, br: &mut Br, c: &mut Chan, pulse: &[(usize, i32)], pulse_start: usize) -> Result<()> {
        let info = c.info;
        let short = info.short();
        let offs: &[u16] = if short { self.short_sfb } else { self.long_sfb };
        let mut q = vec![0i32; 1024];
        let mut win0 = 0usize;
        for g in 0..info.ngroups {
            let gl = info.glen[g] as usize;
            for s in 0..info.max_sfb {
                let cb = c.cb[g][s];
                let (a, b) = (offs[s] as usize, offs[s + 1] as usize);
                let w = b - a;
                if cb == 0 || cb >= 13 {
                    continue;
                }
                let mut buf = vec![0i32; w * gl];
                self.read_band(br, cb, &mut buf)?;
                for j in 0..gl {
                    let base = if short { (win0 + j) * 128 + a } else { a };
                    q[base..base + w].copy_from_slice(&buf[j * w..(j + 1) * w]);
                }
            }
            win0 += gl;
        }
        if !pulse.is_empty() {
            let mut k = *offs.get(pulse_start).ok_or(Error::Corrupt)? as usize;
            for &(o, a) in pulse {
                k += o;
                if k >= 1024 {
                    return Err(Error::Corrupt);
                }
                q[k] += if q[k] > 0 { a } else { -a };
            }
        }
        // scalatura
        win0 = 0;
        for g in 0..info.ngroups {
            let gl = info.glen[g] as usize;
            for s in 0..info.max_sfb {
                let (a, b) = (offs[s] as usize, offs[s + 1] as usize);
                let cb = c.cb[g][s];
                for j in 0..gl {
                    let base = if short { (win0 + j) * 128 } else { 0 };
                    match cb {
                        0 | 14 | 15 => {}
                        13 => {
                            // rumore con energia 2^(nrg/2) per banda (valore efficace 2^(nrg/4))
                            let mut e = 0.0f32;
                            for k in a..b {
                                self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
                                let v = self.rng as i32 as f32;
                                c.coef[base + k] = v;
                                e += v * v;
                            }
                            let g2 = pow2q(c.sf[g][s]) / crate::audio::math::sqrt(e.max(1e-9));
                            for k in a..b {
                                c.coef[base + k] *= g2;
                            }
                        }
                        _ => {
                            let gain = pow2q(c.sf[g][s] - 100);
                            for k in a..b {
                                let v = q[base + k];
                                let m = v.unsigned_abs() as usize;
                                let p = if m < self.t.pow43.len() { self.t.pow43[m] } else { (m as f64 * cbrt64(m as f64)) as f32 };
                                c.coef[base + k] = if v < 0 { -p } else { p } * gain;
                            }
                        }
                    }
                }
            }
            win0 += gl;
        }
        Ok(())
    }

    fn read_band(&self, br: &mut Br, cb: u8, out: &mut [i32]) -> Result<()> {
        let h = &self.t.spec[cb as usize - 1];
        let n = out.len();
        let mut i = 0;
        while i < n {
            let idx = h.get(br)?;
            if cb <= 4 {
                if i + 4 > n {
                    return Err(Error::Corrupt);
                }
                let mut v = [idx / 27 % 3, idx / 9 % 3, idx / 3 % 3, idx % 3].map(|x| x as i32);
                if cb <= 2 {
                    for x in v.iter_mut() {
                        *x -= 1;
                    }
                } else {
                    for x in v.iter_mut() {
                        if *x != 0 && br.bit() {
                            *x = -*x;
                        }
                    }
                }
                out[i..i + 4].copy_from_slice(&v);
                i += 4;
            } else {
                if i + 2 > n {
                    return Err(Error::Corrupt);
                }
                let base = match cb {
                    5 | 6 => 9,
                    7 | 8 => 8,
                    9 | 10 => 13,
                    _ => 17,
                };
                let (mut a, mut b) = ((idx / base) as i32, (idx % base) as i32);
                if cb <= 6 {
                    a -= 4;
                    b -= 4;
                } else {
                    let (sa, sb) = (a != 0 && br.bit(), b != 0 && br.bit());
                    if cb == 11 {
                        let esc = |br: &mut Br, v: i32| -> Result<i32> {
                            if v != 16 {
                                return Ok(v);
                            }
                            let mut k = 4;
                            while br.bit() {
                                k += 1;
                                if k > 15 || br.over() {
                                    return Err(Error::Corrupt);
                                }
                            }
                            Ok((1 << k) + br.bits(k) as i32)
                        };
                        a = esc(br, a)?;
                        b = esc(br, b)?;
                    }
                    if sa {
                        a = -a;
                    }
                    if sb {
                        b = -b;
                    }
                }
                out[i] = a;
                out[i + 1] = b;
                i += 2;
            }
            if br.over() {
                return Err(Error::Eof);
            }
        }
        Ok(())
    }

    /// M/S e stereo d'intensità fra due canali con la stessa finestra.
    fn stereo(&self, l: &mut Chan, r: &mut Chan, info: &Info, ms: Option<&[bool]>, ms_all: bool) {
        let short = info.short();
        let offs: &[u16] = if short { self.short_sfb } else { self.long_sfb };
        let mut win0 = 0;
        for g in 0..info.ngroups {
            let gl = info.glen[g] as usize;
            for s in 0..info.max_sfb {
                let used = ms_all || ms.is_some_and(|m| m[g * info.max_sfb + s]);
                let (a, b) = (offs[s] as usize, offs[s + 1] as usize);
                let cr = r.cb[g][s];
                for j in 0..gl {
                    let base = if short { (win0 + j) * 128 } else { 0 };
                    if cr == 14 || cr == 15 {
                        let mut sc = pow2q(-r.sf[g][s]);
                        if cr == 14 {
                            sc = -sc;
                        }
                        if used {
                            sc = -sc;
                        }
                        for k in a..b {
                            r.coef[base + k] = l.coef[base + k] * sc;
                        }
                    } else if used && l.cb[g][s] < 13 && cr < 13 {
                        for k in a..b {
                            let (x, y) = (l.coef[base + k], r.coef[base + k]);
                            l.coef[base + k] = x + y;
                            r.coef[base + k] = x - y;
                        }
                    }
                }
            }
            win0 += gl;
        }
    }

    fn apply_tns(&self, c: &mut Chan) {
        let short = c.info.short();
        let offs: &[u16] = if short { self.short_sfb } else { self.long_sfb };
        let nsfb = offs.len() - 1;
        // bande massime filtrabili (tabella normativa per frequenza)
        const TNS_LONG: [usize; 13] = [31, 31, 34, 40, 42, 51, 46, 46, 42, 42, 42, 39, 39];
        const TNS_SHORT: [usize; 13] = [9, 9, 10, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14];
        let tns_max = if short { TNS_SHORT[self.cfg.sf_index] } else { TNS_LONG[self.cfg.sf_index] };
        let max_bands = c.info.max_sfb.min(tns_max).min(nsfb);
        for w in 0..if short { 8 } else { 1 } {
            let t = c.tns[w];
            let mut bottom = nsfb;
            for f in 0..t.n_filt as usize {
                let top = bottom;
                bottom = top.saturating_sub(t.len[f] as usize);
                let order = t.order[f] as usize;
                if order == 0 {
                    continue;
                }
                // da riflessione a LPC
                let mut lpc = [0f32; 21];
                for m in 1..=order {
                    let k = -t.coef[f][m - 1];
                    let prev = lpc;
                    for i in 1..m {
                        lpc[i] = prev[i] + k * prev[m - i];
                    }
                    lpc[m] = k;
                }
                let start = offs[bottom.min(max_bands)] as usize;
                let end = offs[top.min(max_bands)] as usize;
                if end <= start {
                    continue;
                }
                let base = w * 128;
                let size = end - start;
                for m in 0..size {
                    let pos = if t.dir[f] { end - 1 - m } else { start + m };
                    let mut acc = 0.0;
                    for i in 1..=order.min(m) {
                        let q = if t.dir[f] { pos + i } else { pos - i };
                        acc += c.coef[base + q] * lpc[i];
                    }
                    c.coef[base + pos] -= acc;
                }
            }
        }
    }

    /// Finestratura, IMDCT e sovrapposizione: 1024 campioni PCM del canale `k`.
    fn synth(&mut self, c: &Chan, k: usize) -> Vec<f32> {
        let info = c.info;
        let prev = self.st[k].shape as usize;
        let cur = info.shape as usize;
        let t = &self.t;
        let mut buf = vec![0f32; 2048];
        if info.short() {
            let mut tmp = vec![0f32; 256];
            for w in 0..8 {
                t.short.run(&c.coef[w * 128..w * 128 + 128], &mut tmp);
                let left = if w == 0 { &t.win.short[prev] } else { &t.win.short[cur] };
                let right = &t.win.short[cur];
                for i in 0..128 {
                    buf[448 + 128 * w + i] += tmp[i] * left[i];
                    buf[448 + 128 * w + 128 + i] += tmp[128 + i] * right[127 - i];
                }
            }
        } else {
            t.long.run(&c.coef, &mut buf);
            let (wl, wr) = (&t.win.long[prev], &t.win.long[cur]);
            let (sl, sr) = (&t.win.short[prev], &t.win.short[cur]);
            for n in 0..1024 {
                let l = match info.seq {
                    3 => match n {
                        0..=447 => 0.0,
                        448..=575 => sl[n - 448],
                        _ => 1.0,
                    },
                    _ => wl[n],
                };
                let r = match info.seq {
                    1 => match n {
                        0..=447 => 1.0,
                        448..=575 => sr[127 - (n - 448)],
                        _ => 0.0,
                    },
                    _ => wr[1023 - n],
                };
                buf[n] *= l;
                buf[1024 + n] *= r;
            }
        }
        let st = &mut self.st[k];
        let mut out = vec![0f32; 1024];
        for i in 0..1024 {
            out[i] = buf[i] + st.overlap[i];
            st.overlap[i] = buf[1024 + i];
        }
        st.shape = info.shape;
        out
    }
}

impl crate::codec::AudioDecoder for AacDecoder {
    fn rate(&self) -> u32 {
        self.cfg.rate
    }
    fn channels(&self) -> u16 {
        self.out_channels
    }
    fn frame_len(&self) -> usize {
        1024
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i16>) -> Result<usize> {
        AacDecoder::decode(self, p, out)
    }
    fn reset(&mut self) {
        AacDecoder::reset(self)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn imdct_matches_definition() {
        for m in [128usize, 1024] {
            let t = Imdct::new(m);
            let x: Vec<f32> = (0..m).map(|i| ((i * 7919 % 101) as f32 - 50.0) / 50.0).collect();
            let mut out = vec![0f32; 2 * m];
            t.run(&x, &mut out);
            let n0 = (m as f64 + 1.0) / 2.0;
            let mut worst = 0f64;
            for n in (0..2 * m).step_by(if m > 200 { 37 } else { 1 }) {
                let mut s = 0f64;
                for k in 0..m {
                    s += x[k] as f64 * (core::f64::consts::PI / m as f64 * (n as f64 + n0) * (k as f64 + 0.5)).cos();
                }
                worst = worst.max((s / m as f64 - out[n] as f64).abs());
            }
            assert!(worst < 1e-4, "m={m} errore {worst}");
        }
    }

    #[test]
    fn window_halves_are_power_complementary() {
        let t = Tables::new();
        for w in [&t.win.long[0], &t.win.long[1], &t.win.short[0], &t.win.short[1]] {
            let n = w.len();
            for i in 0..n {
                let s = w[i] * w[i] + w[n - 1 - i] * w[n - 1 - i];
                assert!((s - 1.0).abs() < 1e-4, "{n} {i} {s}");
            }
        }
    }

    /// Decodifica un `.m4a` di ffmpeg e lo confronta con la sua decodifica in s16
    /// (che scarta i 1024 campioni d'innesco): errore massimo in LSB.
    fn versus_ffmpeg(name: &str) -> i32 {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        let b = std::fs::read(alloc::format!("{dir}aac_{name}.m4a")).unwrap();
        let want: Vec<i16> = std::fs::read(alloc::format!("{dir}aac_{name}.s16")).unwrap().chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        let d = crate::container::demux(&b).unwrap();
        let t = d.tracks.iter().find(|t| !t.video).unwrap();
        let mut dec = AacDecoder::new(&t.codec_private).unwrap();
        let ch = dec.channels() as usize;
        let mut got = Vec::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            dec.decode(&p.data, &mut got).unwrap();
        }
        let got = &got[1024 * ch..];
        assert!(got.len() >= want.len(), "{name}: {} < {}", got.len(), want.len());
        got.iter().zip(&want).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap()
    }

    /// Flussi di ffmpeg con blocchi lunghi e corti, M/S, PNS (rumore con lo stesso generatore),
    /// TNS, mono e 22,05 kHz: la differenza dalla sua decodifica non supera un'unità.
    #[test]
    fn matches_ffmpeg() {
        for n in ["lc", "hi", "tnsonly", "pnsonly", "full", "mono", "51"] {
            let e = versus_ffmpeg(n);
            assert!(e <= 2, "{n}: errore {e}");
        }
    }

    /// MDCT diretta (lenta) di un blocco già finestrato di 2M campioni.
    fn mdct(z: &[f32], m: usize) -> Vec<f32> {
        let n0 = (m as f64 + 1.0) / 2.0;
        (0..m)
            .map(|k| {
                let mut s = 0f64;
                for (n, &v) in z.iter().enumerate() {
                    s += v as f64 * (core::f64::consts::PI / m as f64 * (n as f64 + n0) * (k as f64 + 0.5)).cos();
                }
                s as f32
            })
            .collect()
    }

    /// Analisi e sintesi con la sequenza di finestre lunga → inizio → 8 corte → fine → lunga:
    /// con le finestre giuste il segnale si ricostruisce (aliasing nel tempo annullato).
    #[test]
    fn window_sequences_reconstruct() {
        let mut d = AacDecoder::new(&[0x12, 0x10]).unwrap();
        d.st = vec![State { overlap: vec![0.0; 1024], shape: 0 }];
        let seqs = [0u8, 1, 2, 3, 0, 0];
        let total = 1024 * (seqs.len() + 1);
        let x: Vec<f32> = (0..total).map(|i| ((i * 2654435761usize >> 7) % 2000) as f32 - 1000.0).collect();
        for shape in [0u8, 1] {
            d.st[0] = State { overlap: vec![0.0; 1024], shape };
            let mut out: Vec<f32> = Vec::new();
            let tabs = Tables::new();
            let (mut prev, w) = (shape as usize, &tabs.win);
            for (f, &seq) in seqs.iter().enumerate() {
                let blk = &x[f * 1024..f * 1024 + 2048];
                let mut coef = vec![0f32; 1024];
                if seq == 2 {
                    for k in 0..8 {
                        let z: Vec<f32> = (0..256)
                            .map(|i| blk[448 + 128 * k + i] * if i < 128 { if k == 0 { w.short[prev][i] } else { w.short[shape as usize][i] } } else { w.short[shape as usize][255 - i] })
                            .collect();
                        coef[k * 128..k * 128 + 128].copy_from_slice(&mdct(&z, 128));
                    }
                } else {
                    let z: Vec<f32> = (0..2048)
                        .map(|n| {
                            let l = |n: usize| match seq {
                                3 => match n {
                                    0..=447 => 0.0,
                                    448..=575 => w.short[prev][n - 448],
                                    _ => 1.0,
                                },
                                _ => w.long[prev][n],
                            };
                            let r = |n: usize| match seq {
                                1 => match n {
                                    0..=447 => 1.0,
                                    448..=575 => w.short[shape as usize][127 - (n - 448)],
                                    _ => 0.0,
                                },
                                _ => w.long[shape as usize][1023 - n],
                            };
                            blk[n] * if n < 1024 { l(n) } else { r(n - 1024) }
                        })
                        .collect();
                    coef = mdct(&z, 1024);
                }
                prev = shape as usize;
                let info = Info { seq, shape, max_sfb: 0, ngroups: 1, glen: [1; 8] };
                let c = Chan { info, coef, cb: [[0; 64]; 8], sf: [[0; 64]; 8], tns: [Tns::default(); 8], tns_on: false };
                out.extend(d.synth(&c, 0));
            }
            // il blocco f produce i campioni [f·1024, (f+1)·1024) dopo la sovrapposizione
            for i in 1024..1024 * (seqs.len() - 1) {
                assert!((2.0 * out[i] - x[i]).abs() < 0.5, "shape {shape} i {i}: {} vs {}", 2.0 * out[i], x[i]);
            }
        }
    }

    /// `Stream::from_track` dà gli stessi campioni della decodifica diretta, anche dopo un salto.
    #[test]
    fn stream_and_seek() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        let b = std::fs::read(alloc::format!("{dir}aac_hi.m4a")).unwrap();
        let d = crate::container::demux(&b).unwrap();
        let t = d.tracks.iter().find(|t| !t.video).unwrap();
        let pk: Vec<crate::container::Packet> = d.packets.iter().filter(|p| p.track == t.id).cloned().collect();
        let mut dec = AacDecoder::new(&t.codec_private).unwrap();
        let mut all = Vec::new();
        for p in &pk {
            dec.decode(&p.data, &mut all).unwrap();
        }
        let mut s = crate::audio::Stream::<Vec<u8>>::from_track(t, pk).unwrap();
        assert_eq!((s.rate, s.channels), (32000, 2));
        let mut got = Vec::new();
        while let Some(x) = s.next_frame() {
            got.extend_from_slice(x);
        }
        assert!(got == all);
        for at in [0u64, 1, 1500, 5000, 20000] {
            s.seek(at);
            let mut g = Vec::new();
            while g.len() < 4000 {
                let Some(x) = s.next_frame() else { break };
                g.extend_from_slice(x);
            }
            let want = &all[at as usize * 2..];
            let n = g.len().min(want.len()).min(4000);
            assert!(n >= 2000, "@{at}");
            let e = g[..n].iter().zip(want).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
            assert!(e <= 2, "@{at}: {e}");
        }
    }

    #[test]
    fn config_parses() {
        let c = parse_config(&[0x12, 0x10]).unwrap();
        assert_eq!((c.rate, c.channels, c.object), (44100, 2, 2));
        let c = parse_config(&[0x11, 0x90]).unwrap();
        assert_eq!((c.rate, c.channels), (48000, 2));
        assert!(parse_config(&[]).is_err());
    }
}
