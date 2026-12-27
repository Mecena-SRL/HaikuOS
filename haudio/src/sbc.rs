//! SBC, il codec che ogni cuffia Bluetooth sa leggere (A2DP 1.4, appendice B), dal lato di chi suona: otto bande, a
//! interi, senza chiedere memoria: gira nel giro del motore. La voce a 16 kHz (mSBC, HFP 1.8) è un suo caso, `Conf::VOICE`,
//! e quella la si legge anche (`Ear`).

/// Il filtro dello standard per otto bande, Q31. I numeri vengono dal codice di Android (`embdrv/sbc`, Apache 2.0,
/// © 1999-2012 Broadcom Corporation).
#[rustfmt::skip]
pub const C: [i32; 80] = [
    0, 336243, 737137, 1191037, 1769353, 2447970, 3170548, 3830503, 4320362, 4517704,
    4283253, 3471542, 1937362, -383981, -3542770, -7510125, 12153672, 17243030, 22459338, 27374475,
    31466060, 34154783, 34834003, 32896036, 27782383, 19021498, 6279423, -10556557, -31440035, -56070530,
    -83913220, -114218863, 146026618, 178208410, 209541558, 238793071, 264708601, 286183152, 302265850, 312222319,
    315583605, 312222319, 302265850, 286183152, 264708601, 238793071, 209541558, 178208410, -146026618, -114218863,
    -83913220, -56070530, -31440035, -10556557, 6279423, 19021498, 27782383, 32896036, 34834003, 34154783,
    31466060, 27374475, 22459338, 17243030, -12153672, -7510125, -3542770, -383981, 1937362, 3471542,
    4283253, 4517704, 4320362, 3830503, 3170548, 2447970, 1769353, 1191037, 737137, 336243,
];
/// cos(n·π/16), Q30.
#[rustfmt::skip]
const COS: [i32; 32] = [
    1073741824, 1053110176, 992008094, 892783698, 759250125, 596538995, 410903207, 209476638,
    0, -209476638, -410903207, -596538995, -759250125, -892783698, -992008094, -1053110176,
    -1073741824, -1053110176, -992008094, -892783698, -759250125, -596538995, -410903207, -209476638,
    0, 209476638, 410903207, 596538995, 759250125, 892783698, 992008094, 1053110176,
];
pub const SUB: usize = 8;
const BLOCKS: usize = 16;
/// Il blocco più grande che esce.
pub const MAX_FRAME: usize = 4 + SUB + (BLOCKS * 2 * 128 + SUB) / 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Mono,
    /// Due canali con metà dei bit ciascuno.
    Dual,
    Stereo,
    /// Stereo che scrive somma e differenza dove costa meno.
    Joint,
}

/// Come è fatto un blocco: lo decidono insieme le due parti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conf {
    pub rate: u32,
    pub mode: Mode,
    /// 4, 8, 12 o 16 gruppi di otto fotogrammi (15 per la voce).
    pub blocks: u8,
    pub bitpool: u8,
}

impl Conf {
    /// mSBC: 120 fotogrammi (7,5 ms) in 57 byte, sempre fatti così.
    pub const VOICE: Conf = Conf { rate: 16_000, mode: Mode::Mono, blocks: 15, bitpool: 26 };

    /// Dai quattro byte con cui le due parti si accordano (A2DP): uno per tipo, l'ultimo i bit.
    pub fn a2dp(b: [u8; 4]) -> Conf {
        let first = |v: u8| v.leading_zeros() as usize & 3;
        Conf { rate: [16_000, 32_000, 44_100, 48_000][first(b[0])], mode: [Mode::Mono, Mode::Dual, Mode::Stereo, Mode::Joint][first(b[0] << 4)], blocks: 4 + 4 * first(b[1]) as u8, bitpool: b[3] }
    }
    pub fn ch(&self) -> usize {
        1 + (self.mode != Mode::Mono) as usize
    }
    /// Fotogrammi per blocco.
    pub fn frames(&self) -> usize {
        self.blocks as usize * SUB
    }
    /// Byte per blocco.
    pub fn bytes(&self) -> usize {
        let own = matches!(self.mode, Mode::Mono | Mode::Dual);
        let bits = self.blocks as usize * self.bitpool as usize * if own { self.ch() } else { 1 } + if self.mode == Mode::Joint { SUB } else { 0 };
        4 + SUB * self.ch() / 2 + bits.div_ceil(8)
    }
    fn index(&self) -> usize {
        [16_000, 32_000, 44_100, 48_000].iter().position(|r| *r == self.rate).unwrap_or(2)
    }
}

/// Bit per ogni banda, dai fattori di scala: la stessa divisione che rifà chi ascolta.
pub fn share(c: &Conf, sf: &[[u8; SUB]; 2]) -> [[u8; SUB]; 2] {
    const LOUD: [[i32; SUB]; 4] = [[-2, 0, 0, 0, 0, 0, 0, 1], [-3, 0, 0, 0, 0, 0, 1, 2], [-4, 0, 0, 0, 0, 0, 1, 2], [-4, 0, 0, 0, 0, 0, 1, 2]];
    let loud = &LOUD[c.index()];
    let need = sf.map(|sf| {
        core::array::from_fn::<i32, SUB, _>(|b| match sf[b] as i32 - loud[b] {
            _ if sf[b] == 0 => -5,
            l if l > 0 => l / 2,
            l => l,
        })
    });
    let mut bits = [[0u8; SUB]; 2];
    let pool = c.bitpool as i32;
    // I canali insieme, o uno per volta ciascuno col suo totale.
    let groups: &[&[usize]] = match c.mode {
        Mode::Mono => &[&[0]],
        Mode::Dual => &[&[0], &[1]],
        _ => &[&[0, 1]],
    };
    for g in groups {
        let all = || (0..SUB).flat_map(|b| g.iter().map(move |&c| (c, b)));
        let mut slice = all().map(|(c, b)| need[c][b]).max().unwrap_or(0) + 1;
        let (mut count, mut more) = (0, 0);
        loop {
            slice -= 1;
            count += more;
            more = all().map(|(c, b)| need[c][b] - slice).map(|n| if n == 1 { 2 } else { (n > 1 && n < 16) as i32 }).sum();
            if count + more >= pool {
                break;
            }
        }
        if count + more == pool {
            count += more;
            slice -= 1;
        }
        for (c, b) in all() {
            let n = need[c][b] - slice;
            bits[c][b] = if n < 2 { 0 } else { n.min(16) as u8 };
        }
        for (c, b) in all() {
            if count < pool && (2..16).contains(&bits[c][b]) {
                bits[c][b] += 1;
                count += 1;
            } else if need[c][b] == slice + 1 && pool > count + 1 {
                bits[c][b] = 2;
                count += 2;
            }
        }
        for (c, b) in all() {
            if count < pool && bits[c][b] < 16 {
                bits[c][b] += 1;
                count += 1;
            }
        }
    }
    bits
}

/// Scrive bit dal più alto, e intanto fa il controllo (x⁸+x⁴+x³+x²+1).
struct Out<'a> {
    to: &'a mut [u8],
    at: usize,
    crc: u8,
}

impl Out<'_> {
    fn put(&mut self, v: u32, n: usize) {
        for i in (0..n).rev() {
            let bit = (v >> i & 1) as u8;
            self.to[self.at / 8] |= bit << (7 - self.at % 8);
            self.at += 1;
            self.crc = self.crc << 1 ^ if self.crc >> 7 ^ bit != 0 { 0x1D } else { 0 };
        }
    }
}

pub struct Sbc {
    c: Conf,
    /// Per canale gli ultimi 72 campioni, poi quelli del blocco.
    x: [[i32; 72 + BLOCKS * SUB]; 2],
}

impl Sbc {
    pub fn new(mut c: Conf) -> Sbc {
        c.bitpool = c.bitpool.min(if matches!(c.mode, Mode::Mono | Mode::Dual) { 128 } else { 250 });
        Sbc { c, x: [[0; 72 + BLOCKS * SUB]; 2] }
    }
    pub fn conf(&self) -> Conf {
        self.c
    }

    /// Un blocco (`Conf::frames` fotogrammi interi a 32 bit, i canali alternati) in `to`: `Conf::bytes` byte.
    pub fn frame(&mut self, pcm: &[i32], to: &mut [u8]) -> usize {
        let (c, ch, n) = (self.c, self.c.ch(), self.c.frames());
        // Le bande: Q28.
        let mut s = [[[0i32; SUB]; BLOCKS]; 2];
        for k in 0..ch {
            let x = &mut self.x[k];
            pcm.iter().skip(k).step_by(ch).zip(&mut x[72..72 + n]).for_each(|(p, x)| *x = *p);
            for (b, s) in s[k][..c.blocks as usize].iter_mut().enumerate() {
                let x = &x[b * SUB..][..80];
                let y: [i64; 16] = core::array::from_fn(|k| (k..80).step_by(16).map(|i| C[i] as i64 * x[79 - i] as i64).sum::<i64>() >> 31);
                for (b, s) in s.iter_mut().enumerate() {
                    let v = y.iter().enumerate().map(|(k, y)| y * COS[(2 * b + 1) * (k + 28) % 32] as i64).sum::<i64>() >> 33;
                    *s = v.clamp(1 - (1 << 29), (1 << 29) - 1) as i32;
                }
            }
            x.copy_within(n..n + 72, 0);
        }
        // Quanto è forte ogni banda: il più piccolo 2^(f+1) che la contiene, coi campioni a 16 bit.
        let scale = |s: &dyn Fn(usize) -> i32| (32 - (0..c.blocks as usize).fold(0, |m, t| m | s(t).unsigned_abs()).leading_zeros()).saturating_sub(14) as u8;
        let mut sf = [[0u8; SUB]; 2];
        for k in 0..ch {
            sf[k] = core::array::from_fn(|b| scale(&|t| s[k][t][b]));
        }
        let mut join = 0;
        if c.mode == Mode::Joint {
            for b in 0..SUB - 1 {
                let half = |s: &[[[i32; SUB]; BLOCKS]; 2], t: usize| (s[0][t][b] / 2 + s[1][t][b] / 2, s[0][t][b] / 2 - s[1][t][b] / 2);
                let (m, d) = (scale(&|t| half(&s, t).0), scale(&|t| half(&s, t).1));
                if (1u32 << sf[0][b]) + (1 << sf[1][b]) > (1 << m) + (1 << d) {
                    for t in 0..c.blocks as usize {
                        (s[0][t][b], s[1][t][b]) = half(&s, t);
                    }
                    (sf[0][b], sf[1][b], join) = (m, d, join | 1 << (7 - b));
                }
            }
        }
        let len = c.bytes();
        to[..len].fill(0);
        // La voce non dice com'è fatta: lo si sa.
        let voice = c == Conf::VOICE;
        to[0] = if voice { 0xAD } else { 0x9C };
        let mut o = Out { to: &mut to[..len], at: 8, crc: 0x0F };
        o.put(if voice { 0 } else { (c.index() as u32) << 6 | (c.blocks as u32 / 4 - 1) << 4 | (c.mode as u32) << 2 | 1 }, 8);
        o.put(if voice { 0 } else { c.bitpool as u32 }, 8);
        o.at += 8;
        if c.mode == Mode::Joint {
            o.put(join, 8);
        }
        sf[..ch].iter().flatten().for_each(|f| o.put(*f as u32, 4));
        o.to[3] = o.crc;
        let bits = share(&c, &sf);
        for t in 0..c.blocks as usize {
            for k in 0..ch {
                for b in (0..SUB).filter(|b| bits[k][*b] > 0) {
                    let (n, f) = (bits[k][b], sf[k][b] as u32 + 14);
                    let levels = (1i64 << n) - 1;
                    o.put((((s[k][t][b] as i64 + (1 << f)) * levels) >> (f + 1)).clamp(0, levels) as u32, n as usize);
                }
            }
        }
        len
    }
}

/// Fotogrammi e byte di un blocco della voce.
pub const VOICE_FRAMES: usize = 120;
pub const VOICE_BYTES: usize = 57;

/// Chi legge la voce. Un blocco perso si copre con le bande di quello prima, sempre più piano: il filtro le lega a
/// ciò che c'era, senza scrocchi.
pub struct Ear {
    v: [f32; 160],
    last: [[f32; SUB]; 15],
}

impl Default for Ear {
    fn default() -> Ear {
        Ear { v: [0.0; 160], last: [[0.0; SUB]; 15] }
    }
}

impl Ear {
    /// Le bande di un blocco. `None` se è rovinato.
    fn bands(b: &[u8]) -> Option<[[f32; SUB]; 15]> {
        let b = b.get(..VOICE_BYTES).filter(|b| b[..3] == [0xAD, 0, 0])?;
        let mut at = 32;
        let mut get = |n: usize| {
            let v = (0..n).fold(0, |v, i| v << 1 | (b[(at + i) / 8] >> (7 - (at + i) % 8) & 1) as u32);
            at += n;
            v
        };
        let sf: [u8; SUB] = core::array::from_fn(|_| get(4) as u8);
        // Il controllo copre i primi due byte e i fattori di scala: lo stesso conto di chi scrive.
        let mut head = [0; 6];
        let mut o = Out { to: &mut head, at: 0, crc: 0x0F };
        o.put(0, 16);
        sf.iter().for_each(|f| o.put(*f as u32, 4));
        if o.crc != b[3] {
            return None;
        }
        let bits = share(&Conf::VOICE, &[sf, [0; SUB]])[0];
        let mut s = [[0.0; SUB]; 15];
        for (b, s) in s.iter_mut().flat_map(|s| s.iter_mut().enumerate()).filter(|(b, _)| bits[*b] > 0) {
            let (n, top) = (bits[b] as usize, (2u32 << sf[b]) as f32);
            *s = top * ((get(n) * 2 + 1) as f32 / ((1u32 << n) - 1) as f32 - 1.0);
        }
        Some(s)
    }

    /// Un blocco, o quello che lo copre. Falso se era rovinato.
    pub fn frame(&mut self, b: &[u8], out: &mut [i32; VOICE_FRAMES]) -> bool {
        let s = Ear::bands(b);
        match s {
            Some(s) => self.last = s,
            None => self.last.iter_mut().flatten().for_each(|s| *s *= 0.6),
        }
        let v = &mut self.v;
        for (s, out) in self.last.iter().zip(out.chunks_exact_mut(SUB)) {
            v.copy_within(..144, 16);
            for (i, v) in v[..16].iter_mut().enumerate() {
                *v = s.iter().enumerate().map(|(b, s)| s * COS[(2 * b + 1) * (i + 4) % 32] as f32).sum::<f32>() * (1.0 / (1 << 30) as f32);
            }
            for (j, o) in out.iter_mut().enumerate() {
                let x: f32 = (0..10).map(|i| v[i * 16 + j + i % 2 * 8] * C[i * 8 + j] as f32).sum();
                *o = (x * (-1.0 / 4096.0)) as i32;
            }
        }
        s.is_some()
    }
}
