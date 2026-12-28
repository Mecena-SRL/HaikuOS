//! I quattro generatori del Game Boy (due onde quadre, un'onda disegnata, il rumore), che il Game Boy Advance
//! si porta dietro. I registri sono quelli del Game Boy: `0x10..=0x26` e l'onda a `0x30..0x40`.
use crate::HZ;

#[derive(Default, Clone, Copy)]
struct Ch {
    on: bool,
    /// Durata che resta, in passi da 1/256 s.
    len: u32,
    use_len: bool,
    vol: u8,
    env: u8,
    env_t: u8,
    /// Posizione nell'onda, a 16 bit di frazione.
    pos: u32,
    lfsr: u16,
}

pub struct Psg {
    reg: [u8; 0x30],
    pub wave: [u8; 16],
    ch: [Ch; 4],
    /// Contatore dei passi a 512 Hz (in campioni * 512).
    seq_t: u32,
    seq: u8,
    sweep_t: u8,
}

impl Default for Psg {
    fn default() -> Self { Psg { reg: [0; 0x30], wave: [0; 16], ch: Default::default(), seq_t: 0, seq: 0, sweep_t: 0 } }
}

const DUTY: [u8; 4] = [0b0000_0001, 0b1000_0001, 0b1000_0111, 0b0111_1110];

impl Psg {
    fn r(&self, a: u8) -> u8 { self.reg[(a - 0x10) as usize] }
    fn freq(&self, i: usize) -> u32 {
        let lo = [0x13, 0x18, 0x1d][i];
        self.r(lo) as u32 | (self.r(lo + 1) as u32 & 7) << 8
    }

    pub fn read(&self, a: u8) -> u8 {
        match a {
            0x26 => self.r(0x26) & 0x80 | (0..4).fold(0, |m, i| m | (self.ch[i].on as u8) << i),
            0x30..=0x3f => self.wave[(a - 0x30) as usize],
            0x10..=0x25 => self.r(a),
            _ => 0xff,
        }
    }

    pub fn write(&mut self, a: u8, v: u8) {
        if (0x30..0x40).contains(&a) { self.wave[(a - 0x30) as usize] = v; return; }
        if !(0x10..=0x26).contains(&a) { return; }
        self.reg[(a - 0x10) as usize] = v;
        match a {
            0x11 => self.ch[0].len = 64 - (v as u32 & 63),
            0x16 => self.ch[1].len = 64 - (v as u32 & 63),
            0x1b => self.ch[2].len = 256 - v as u32,
            0x20 => self.ch[3].len = 64 - (v as u32 & 63),
            0x14 | 0x19 | 0x1e | 0x23 => {
                let i = match a { 0x14 => 0, 0x19 => 1, 0x1e => 2, _ => 3 };
                self.ch[i].use_len = v & 0x40 != 0;
                if v & 0x80 != 0 { self.start(i); }
            }
            0x1a if v & 0x80 == 0 => self.ch[2].on = false,
            0x26 if v & 0x80 == 0 => self.ch.iter_mut().for_each(|c| c.on = false),
            _ => {}
        }
    }

    fn start(&mut self, i: usize) {
        let env = [0x12, 0x17, 0x1c, 0x21][i];
        let v = self.r(env);
        let dac = if i == 2 { self.r(0x1a) & 0x80 != 0 } else { v & 0xf8 != 0 };
        let c = &mut self.ch[i];
        c.on = dac;
        if c.len == 0 { c.len = if i == 2 { 256 } else { 64 }; }
        c.vol = v >> 4;
        c.env = v;
        c.env_t = v & 7;
        c.lfsr = 0x7fff;
        if i == 0 { self.sweep_t = self.r(0x10) >> 4 & 7; }
    }

    fn passo(&mut self) {
        self.seq = (self.seq + 1) & 7;
        if self.seq & 1 == 0 {
            for c in &mut self.ch {
                if c.use_len && c.len > 0 {
                    c.len -= 1;
                    if c.len == 0 { c.on = false; }
                }
            }
        }
        if self.seq == 2 || self.seq == 6 {
            let s = self.r(0x10);
            let t = s >> 4 & 7;
            if t != 0 {
                self.sweep_t = self.sweep_t.saturating_sub(1);
                if self.sweep_t == 0 {
                    self.sweep_t = t;
                    let f = self.freq(0);
                    let d = f >> (s & 7);
                    let n = if s & 8 != 0 { f.wrapping_sub(d) } else { f + d };
                    if n > 2047 { self.ch[0].on = false; }
                    else if s & 7 != 0 {
                        self.reg[3] = n as u8;
                        self.reg[4] = self.reg[4] & !7 | (n >> 8) as u8;
                    }
                }
            }
        }
        if self.seq == 7 {
            for c in &mut self.ch {
                if c.env & 7 == 0 { continue; }
                c.env_t = c.env_t.saturating_sub(1);
                if c.env_t == 0 {
                    c.env_t = c.env & 7;
                    if c.env & 8 != 0 { c.vol = (c.vol + 1).min(15); } else { c.vol = c.vol.saturating_sub(1); }
                }
            }
        }
    }

    /// Un campione a `HZ`, sinistra e destra sommate: fra circa -480 e 480.
    pub fn sample(&mut self) -> i32 {
        self.seq_t += 512;
        if self.seq_t >= HZ { self.seq_t -= HZ; self.passo(); }
        if self.r(0x26) & 0x80 == 0 { return 0; }
        let (pan, vol) = (self.r(0x25), self.r(0x24));
        let mut out = 0;
        for i in 0..4 {
            if !self.ch[i].on { continue; }
            let s: i32 = match i {
                0 | 1 => {
                    let step = ((131_072u64 << 19) / (2048 - self.freq(i)) as u64 / HZ as u64) as u32;
                    let duty = self.r(if i == 0 { 0x11 } else { 0x16 }) >> 6;
                    let c = &mut self.ch[i];
                    c.pos = c.pos.wrapping_add(step);
                    let alto = DUTY[duty as usize] >> (c.pos >> 16 & 7) & 1 != 0;
                    if alto { c.vol as i32 } else { -(c.vol as i32) }
                }
                2 => {
                    let step = ((2_097_152u64 << 16) / (2048 - self.freq(2)) as u64 / HZ as u64) as u32;
                    self.ch[2].pos = self.ch[2].pos.wrapping_add(step);
                    let p = (self.ch[2].pos >> 16 & 31) as usize;
                    let n = self.wave[p / 2] >> if p & 1 == 0 { 4 } else { 0 } & 15;
                    match self.r(0x1c) >> 5 & 3 { 0 => 0, v => (n as i32 * 2 - 15) >> (v - 1) }
                }
                _ => {
                    let n = self.r(0x22);
                    let div = match n & 7 { 0 => 8, d => 16 * d as u32 };
                    let hz = 4_194_304 / (div << (n >> 4).min(13));
                    let c = &mut self.ch[3];
                    c.pos += ((hz as u64) << 16).wrapping_div(HZ as u64) as u32;
                    for _ in 0..(c.pos >> 16).min(32) {
                        let b = (c.lfsr ^ c.lfsr >> 1) & 1;
                        c.lfsr = c.lfsr >> 1 | b << 14;
                        if n & 8 != 0 { c.lfsr = c.lfsr & !0x40 | b << 6; }
                    }
                    c.pos &= 0xffff;
                    if c.lfsr & 1 == 0 { c.vol as i32 } else { -(c.vol as i32) }
                }
            };
            let lati = (pan >> i & 1) as i32 * (1 + (vol & 7) as i32) + (pan >> (i + 4) & 1) as i32 * (1 + (vol >> 4 & 7) as i32);
            out += s * lati / 2;
        }
        out
    }
}
