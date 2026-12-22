//! Codifica entropica di H.264: motore aritmetico CABAC e tabelle VLC per CAVLC.
use super::tab::*;
use alloc::vec::Vec;

pub struct Cabac<'a> {
    d: &'a [u8],
    pub pos: usize,
    range: u32,
    offset: u32,
    st: [u8; 460],
}

impl<'a> Cabac<'a> {
    /// Avvia il motore a partire dal byte `byte` di `d` con i contesti inizializzati per `qp`.
    /// `model` è 0 per le fette I, `cabac_init_idc + 1` per le altre.
    pub fn new(d: &'a [u8], byte: usize, qp: i32, model: usize) -> Cabac<'a> {
        let mut st = [0u8; 460];
        let q = qp.clamp(0, 51);
        for (i, s) in st.iter_mut().enumerate() {
            let [m, n] = CABAC_INIT[i][model];
            let pre = (((m as i32 * q) >> 4) + n as i32).clamp(1, 126);
            *s = if pre <= 63 { ((63 - pre) as u8) << 1 } else { (((pre - 64) as u8) << 1) | 1 };
        }
        let mut c = Cabac { d, pos: byte * 8, range: 510, offset: 0, st };
        c.offset = c.bits(9);
        c
    }

    /// Riavvia il motore (dopo i campioni PCM) dalla posizione in byte.
    pub fn restart(&mut self, byte: usize) {
        self.pos = byte * 8;
        self.range = 510;
        self.offset = self.bits(9);
    }

    #[inline]
    fn bits(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            let b = self.d.get(self.pos >> 3).map_or(0, |x| (x >> (7 - (self.pos & 7))) & 1);
            self.pos += 1;
            v = v << 1 | b as u32;
        }
        v
    }

    /// I dati sono finiti molto oltre la fine (flusso troncato).
    pub fn overrun(&self) -> bool {
        self.pos > self.d.len() * 8 + 64
    }

    #[inline]
    pub fn decision(&mut self, ctx: usize) -> u32 {
        let s = self.st[ctx];
        let (p, mps) = ((s >> 1) as usize, (s & 1) as u32);
        let lps = RANGE_LPS[p][((self.range >> 6) & 3) as usize] as u32;
        self.range -= lps;
        let bin;
        if self.offset >= self.range {
            bin = 1 - mps;
            self.offset -= self.range;
            self.range = lps;
            let m = if p == 0 { 1 - mps } else { mps };
            self.st[ctx] = (STATE_TRANS[p][0] << 1) | m as u8;
        } else {
            bin = mps;
            self.st[ctx] = (STATE_TRANS[p][1] << 1) | mps as u8;
        }
        if self.range < 256 {
            let sh = self.range.leading_zeros() - 23;
            self.range <<= sh;
            self.offset = (self.offset << sh) | self.bits(sh);
        }
        bin
    }

    #[inline]
    pub fn bypass(&mut self) -> u32 {
        self.offset = (self.offset << 1) | self.bits(1);
        if self.offset >= self.range {
            self.offset -= self.range;
            1
        } else {
            0
        }
    }

    pub fn terminate(&mut self) -> bool {
        self.range -= 2;
        if self.offset >= self.range {
            true
        } else {
            if self.range < 256 {
                self.range <<= 1;
                self.offset = (self.offset << 1) | self.bits(1);
            }
            false
        }
    }
}

/// Tabella VLC con ricerca diretta su `bits` bit: (lunghezza, valore).
pub struct Vlc {
    bits: u32,
    lut: Vec<(u8, u8)>,
}

impl Vlc {
    fn build(bits: u32, entries: impl Iterator<Item = (u8, u32, u8)>) -> Vlc {
        let mut lut = alloc::vec![(0u8, 0u8); 1 << bits];
        for (len, code, val) in entries {
            if len == 0 || len as u32 > bits {
                continue;
            }
            let sh = bits - len as u32;
            let base = (code << sh) as usize;
            for k in 0..(1usize << sh) {
                lut[base + k] = (len, val);
            }
        }
        Vlc { bits, lut }
    }

    /// Cerca il codice all'inizio di `peek` (`bits` bit allineati a sinistra): (lunghezza, valore).
    #[inline]
    pub fn get(&self, peek: u32) -> (u8, u8) {
        self.lut[(peek >> 0) as usize & ((1 << self.bits) - 1)]
    }
    pub fn bits(&self) -> u32 {
        self.bits
    }
}

pub struct Vlcs {
    /// coeff_token: 5 tabelle, valore = total_coeff*4 + trailing_ones.
    pub coeff_token: Vec<Vlc>,
    /// total_zeros per tzVlcIdx 1..=15 (indice 0 non usato).
    pub total_zeros: Vec<Vlc>,
    pub total_zeros_cdc: Vec<Vlc>,
    /// run_before per zerosLeft 1..=7.
    pub run_before: Vec<Vlc>,
}

impl Vlcs {
    pub fn new() -> Vlcs {
        let coeff_token = (0..5)
            .map(|t| {
                Vlc::build(
                    16,
                    (0..17).flat_map(move |tc| (0..4).map(move |t1| (tc, t1))).filter(|&(tc, t1)| t1 <= tc.min(3)).map(move |(tc, t1)| {
                        let [code, len] = COEFF_TOKEN[t][tc][t1];
                        (len, code as u32, (tc * 4 + t1) as u8)
                    }),
                )
            })
            .collect();
        let mut total_zeros = Vec::new();
        for i in 0..16 {
            total_zeros.push(Vlc::build(9, (0..16).map(|z| (TOTAL_ZEROS[i][z][1], TOTAL_ZEROS[i][z][0] as u32, z as u8))));
        }
        let mut total_zeros_cdc = Vec::new();
        for i in 0..4 {
            total_zeros_cdc.push(Vlc::build(3, (0..4).map(|z| (TOTAL_ZEROS_CDC[i][z][1], TOTAL_ZEROS_CDC[i][z][0] as u32, z as u8))));
        }
        let mut run_before = Vec::new();
        for i in 0..8 {
            run_before.push(Vlc::build(11, (0..15).map(|z| (RUN_BEFORE[i][z][1], RUN_BEFORE[i][z][0] as u32, z as u8))));
        }
        Vlcs { coeff_token, total_zeros, total_zeros_cdc, run_before }
    }
}
