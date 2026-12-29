//! Il sintetizzatore del SNES: otto voci di campioni BRR con inviluppo.
//! Interpolazione lineare; mancano eco e modulazione dell'altezza.
use crate::HZ;

#[derive(Clone, Copy, Default, PartialEq)]
enum Fase {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

#[derive(Clone, Copy, Default)]
struct Voce {
    fase: Fase,
    env: i32,
    /// Blocco BRR in corso, campioni decodificati e posizione a 12 bit di frazione.
    addr: u16,
    buf: [i16; 16],
    old: [i32; 2],
    prev: i16,
    pos: u32,
}

pub struct Dsp {
    pub regs: [u8; 128],
    voci: [Voce; 8],
    counter: u32,
    lfsr: i32,
    /// Campioni del chip (32 kHz) rimasti, a 16 bit di frazione.
    ticks: u32,
    kon: u8,
}

impl Default for Dsp {
    fn default() -> Dsp {
        let mut regs = [0; 128];
        // All'accensione: muto e in reset.
        regs[0x6c] = 0xe0;
        Dsp { regs, voci: Default::default(), counter: 0, lfsr: 0, ticks: 0, kon: 0 }
    }
}

/// Ogni quanti campioni avanza un inviluppo, per i 32 ritmi.
const PERIOD: [u32; 32] = [0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1];

/// Decodifica un blocco BRR: 9 byte, 16 campioni.
fn brr(v: &mut Voce, ram: &[u8; 0x10000]) {
    let head = ram[v.addr as usize];
    let (shift, filter) = (head >> 4, head >> 2 & 3);
    for i in 0..16 {
        let byte = ram[v.addr.wrapping_add(1 + i as u16 / 2) as usize];
        let n = ((if i & 1 == 0 { byte & 0xf0 } else { byte << 4 }) as i8 >> 4) as i32;
        let mut s = if shift <= 12 { (n << shift) >> 1 } else if n < 0 { -2048 } else { 0 };
        let [a, b] = v.old;
        s += match filter {
            1 => a + ((-a) >> 4),
            2 => a * 2 + ((-a * 3) >> 5) - b + (b >> 4),
            3 => a * 2 + ((-a * 13) >> 6) - b + ((b * 3) >> 4),
            _ => 0,
        };
        let s = (s.clamp(-32768, 32767) << 1) as i16 as i32 >> 1;
        v.old = [s, a];
        v.buf[i] = (s * 2) as i16;
    }
}

impl Dsp {
    pub fn read(&mut self, r: u8) -> u8 {
        let r = (r & 127) as usize;
        match r & 15 {
            8 => (self.voci[r >> 4].env >> 4) as u8,
            _ => self.regs[r],
        }
    }

    pub fn write(&mut self, r: u8, v: u8) {
        if r >= 128 {
            return;
        }
        match r {
            0x4c => self.kon = v,
            // Scrivere ENDX lo azzera.
            0x7c => return self.regs[0x7c] = 0,
            _ => {}
        }
        self.regs[r as usize] = v;
    }

    fn rate(&self, r: u8) -> bool {
        let p = PERIOD[r as usize];
        p != 0 && self.counter % p == 0
    }

    fn start(&mut self, n: usize, ram: &[u8; 0x10000]) {
        let at = self.entry(n, ram);
        let v = &mut self.voci[n];
        *v = Voce { fase: Fase::Attack, addr: at, ..Voce::default() };
        brr(v, ram);
        self.regs[0x7c] &= !(1 << n);
    }

    /// Voce dell'elenco dei campioni: inizio, o punto di ripresa 2 byte dopo.
    fn entry(&self, n: usize, ram: &[u8; 0x10000]) -> u16 {
        let at = ((self.regs[0x5d] as usize) << 8) + self.regs[n * 16 + 4] as usize * 4;
        u16::from_le_bytes([ram[at & 0xffff], ram[(at + 1) & 0xffff]])
    }

    fn envelope(&mut self, n: usize) {
        let [adsr1, adsr2, gain] = [self.regs[n * 16 + 5], self.regs[n * 16 + 6], self.regs[n * 16 + 7]];
        let mut v = self.voci[n];
        if v.fase == Fase::Release {
            v.env -= 8;
        } else if adsr1 & 0x80 != 0 {
            match v.fase {
                Fase::Attack => {
                    let r = (adsr1 & 15) * 2 + 1;
                    if self.rate(r) {
                        v.env += if r == 31 { 1024 } else { 32 };
                    }
                    if v.env >= 0x7e0 {
                        v.fase = Fase::Decay;
                    }
                }
                Fase::Decay => {
                    if self.rate((adsr1 >> 4 & 7) * 2 + 16) {
                        v.env -= ((v.env - 1) >> 8) + 1;
                    }
                    if v.env >> 8 <= (adsr2 >> 5) as i32 {
                        v.fase = Fase::Sustain;
                    }
                }
                _ => {
                    if self.rate(adsr2 & 31) {
                        v.env -= ((v.env - 1) >> 8) + 1;
                    }
                }
            }
        } else if gain & 0x80 == 0 {
            v.env = (gain as i32) << 4;
        } else if self.rate(gain & 31) {
            match gain >> 5 & 3 {
                0 => v.env -= 32,
                1 => v.env -= ((v.env - 1) >> 8) + 1,
                2 => v.env += 32,
                _ => v.env += if v.env < 0x600 { 32 } else { 8 },
            }
        }
        v.env = v.env.clamp(0, 0x7ff);
        self.voci[n] = v;
    }

    /// Un campione alla frequenza `HZ`.
    pub fn sample(&mut self, ram: &[u8; 0x10000]) -> i32 {
        let keys = core::mem::take(&mut self.kon);
        let koff = self.regs[0x5c];
        for n in 0..8 {
            if keys & 1 << n != 0 {
                self.start(n, ram);
            }
            if koff & 1 << n != 0 || self.regs[0x6c] & 0x80 != 0 {
                self.voci[n].fase = Fase::Release;
            }
        }
        self.ticks += (32_000u64 * 65536 / HZ as u64) as u32;
        while self.ticks >= 65536 {
            self.ticks -= 65536;
            self.counter = self.counter.wrapping_add(1);
            for n in 0..8 {
                self.envelope(n);
            }
            if self.rate(self.regs[0x6c] & 31) {
                let l = if self.lfsr == 0 { 0x4000 } else { self.lfsr };
                self.lfsr = l >> 1 | ((l ^ l >> 1) & 1) << 14;
            }
        }
        let mut sum = 0;
        for n in 0..8 {
            let r = n * 16;
            if self.voci[n].fase == Fase::Release && self.voci[n].env == 0 {
                self.regs[r + 9] = 0;
                continue;
            }
            let pitch = (self.regs[r + 2] as u32 | (self.regs[r + 3] as u32 & 0x3f) << 8) as u64;
            let step = (pitch * 32_000 / HZ as u64) as u32;
            let noise = self.regs[0x3d] & 1 << n != 0;
            let v = &mut self.voci[n];
            let i = (v.pos >> 12) as usize;
            let a = if i == 0 { v.prev } else { v.buf[i - 1] } as i32;
            let b = v.buf[i] as i32;
            let mut s = a + (((b - a) * (v.pos & 0xfff) as i32) >> 12);
            if noise {
                s = (self.lfsr << 1) as i16 as i32;
            }
            let s = (s * v.env) >> 11;
            v.pos += step;
            while v.pos >= 16 << 12 {
                v.pos -= 16 << 12;
                v.prev = v.buf[15];
                let head = ram[v.addr as usize];
                if head & 1 != 0 {
                    self.regs[0x7c] |= 1 << n;
                    let at = ((self.regs[0x5d] as usize) << 8) + self.regs[r + 4] as usize * 4;
                    v.addr = u16::from_le_bytes([ram[(at + 2) & 0xffff], ram[(at + 3) & 0xffff]]);
                    if head & 2 == 0 {
                        (v.fase, v.env) = (Fase::Release, 0);
                    }
                } else {
                    v.addr = v.addr.wrapping_add(9);
                }
                brr(v, ram);
            }
            self.regs[r + 9] = (s >> 8) as u8;
            // Il suono è mono: la media dei due volumi.
            let vol = ((self.regs[r] as i8 as i32).abs() + (self.regs[r + 1] as i8 as i32).abs()) / 2;
            sum += (s * vol) >> 7;
        }
        if self.regs[0x6c] & 0x40 != 0 {
            return 0;
        }
        let master = ((self.regs[0x0c] as i8 as i32).abs() + (self.regs[0x1c] as i8 as i32).abs()) / 2;
        (sum.clamp(-32768, 32767) * master) >> 7
    }
}
