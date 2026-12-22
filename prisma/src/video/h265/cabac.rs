//! Motore aritmetico CABAC di H.265 (stesso motore di H.264, contesti e tabelle propri).
use super::tab::{INIT, NCTX};
use crate::video::h264::tab::{RANGE_LPS, STATE_TRANS};

#[derive(Clone)]
pub struct Cabac<'a> {
    d: &'a [u8],
    pub pos: usize,
    range: u32,
    offset: u32,
    pub st: [u8; NCTX],
}

impl<'a> Cabac<'a> {
    pub fn new(d: &'a [u8]) -> Cabac<'a> {
        Cabac { d, pos: 0, range: 510, offset: 0, st: [0; NCTX] }
    }

    /// Inizializza i contesti per il tipo di fetta (0 = I, 1, 2) e il QP.
    pub fn init_contexts(&mut self, init_type: usize, qp: i32) {
        let q = qp.clamp(0, 51);
        for i in 0..NCTX {
            let v = INIT[init_type][i] as i32;
            let (m, n) = ((v >> 4) * 5 - 45, ((v & 15) << 3) - 16);
            let pre = (((m * q) >> 4) + n).clamp(1, 126);
            self.st[i] = if pre <= 63 { ((63 - pre) as u8) << 1 } else { (((pre - 64) as u8) << 1) | 1 };
        }
    }

    /// (Ri)avvia il motore dal byte `byte`.
    pub fn start(&mut self, byte: usize) {
        self.pos = byte * 8;
        self.range = 510;
        self.offset = self.bits(9);
    }

    pub fn data(&self) -> &'a [u8] {
        self.d
    }

    /// Byte successivo dopo un bit di terminazione.
    pub fn next_byte(&self) -> usize {
        (self.pos + 7) >> 3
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

    pub fn bypass_bits(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bypass();
        }
        v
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
