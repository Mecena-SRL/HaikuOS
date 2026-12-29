//! Il generatore di suono di Master System, Game Gear e Mega Drive: tre onde quadre e il rumore.
use crate::HZ;

pub struct Sn {
    /// Periodi delle tre onde e modo del rumore.
    reg: [u16; 4],
    vol: [u8; 4],
    /// Quale registro aspetta il secondo byte.
    at: u8,
    conto: [i32; 4],
    alto: [bool; 4],
    lfsr: u16,
    /// Battiti del generatore (frequenza del processore / 16) per campione, a 8 bit di frazione.
    passo: i32,
}

/// Ogni scalino di volume vale 2 dB.
const VOL: [i32; 16] = [1500, 1192, 946, 752, 597, 474, 377, 299, 238, 189, 150, 119, 95, 75, 60, 0];

impl Sn {
    pub fn new(clock: u32) -> Sn {
        Sn { reg: [0; 4], vol: [15; 4], at: 0, conto: [0; 4], alto: [false; 4], lfsr: 0x8000, passo: (clock as u64 * 16 / HZ as u64) as i32 }
    }
    pub fn write(&mut self, v: u8) {
        if v & 0x80 != 0 { self.at = v >> 4 & 7; }
        let (ch, vol) = ((self.at >> 1) as usize, self.at & 1 != 0);
        if vol {
            self.vol[ch] = v & 15;
        } else if ch == 3 {
            self.reg[3] = v as u16 & 7;
            self.lfsr = 0x8000;
        } else if v & 0x80 != 0 {
            self.reg[ch] = self.reg[ch] & 0x3f0 | v as u16 & 15;
        } else {
            self.reg[ch] = self.reg[ch] & 15 | (v as u16 & 63) << 4;
        }
    }
    pub fn sample(&mut self) -> i32 {
        let mut out = 0;
        for i in 0..4 {
            let periodo = if i < 3 { self.reg[i] as i32 } else {
                match self.reg[3] & 3 { 3 => self.reg[2] as i32, n => 16 << n }
            };
            // Un periodo 0 o 1 è una tensione fissa: i giochi la usano per le voci campionate.
            if periodo < 2 && i < 3 {
                out += VOL[self.vol[i] as usize];
                continue;
            }
            self.conto[i] -= self.passo;
            while self.conto[i] <= 0 {
                self.conto[i] += periodo.max(1) << 8;
                self.alto[i] = !self.alto[i];
                if i == 3 && self.alto[3] {
                    let b = if self.reg[3] & 4 != 0 { (self.lfsr ^ self.lfsr >> 3) & 1 } else { self.lfsr & 1 };
                    self.lfsr = self.lfsr >> 1 | b << 15;
                }
            }
            let su = if i == 3 { self.lfsr & 1 != 0 } else { self.alto[i] };
            out += if su { VOL[self.vol[i] as usize] } else { -VOL[self.vol[i] as usize] };
        }
        out
    }
}
