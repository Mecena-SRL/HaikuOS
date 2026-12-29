//! I cinque generatori del NES: due onde quadre, un triangolo, il rumore e i campioni (DMC).

const LUNGHEZZE: [u8; 32] = [10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30];
const RUMORE: [u16; 16] = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];
const PASSI_DMC: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];

#[derive(Default)]
struct Voce {
    on: bool,
    len: u8,
    periodo: u16,
    conto: u16,
    fase: u16,
    /// Primo registro: volume o onda.
    r: u8,
    env: u8,
    env_t: u8,
    start: bool,
    /// Spazzata (onde quadre) o contatore lineare (triangolo).
    sweep: u8,
    sweep_t: u8,
    sweep_new: bool,
}

impl Voce {
    fn volume(&self) -> u8 { if self.r & 0x10 != 0 { self.r & 15 } else { self.env } }
    fn inviluppo(&mut self) {
        if core::mem::take(&mut self.start) {
            self.env = 15;
            self.env_t = self.r & 15;
        } else if self.env_t == 0 {
            self.env_t = self.r & 15;
            if self.env > 0 { self.env -= 1; } else if self.r & 0x20 != 0 { self.env = 15; }
        } else {
            self.env_t -= 1;
        }
    }
}

#[derive(Default)]
pub struct Apu {
    v: [Voce; 4],
    cicli: u32,
    cinque: bool,
    no_irq: bool,
    frame_irq: bool,
    dmc_reg: [u8; 4],
    dmc_addr: u16,
    dmc_left: u16,
    dmc_t: u16,
    dmc_buf: Option<u8>,
    dmc_bits: u8,
    dmc_n: u8,
    dmc_out: u8,
    dmc_irq: bool,
    /// Il suono medio, da togliere.
    medio: i32,
}

impl Apu {
    pub fn new() -> Apu {
        let mut a = Apu::default();
        a.v[3].fase = 1;
        a
    }
    pub fn irq(&self) -> bool { self.frame_irq || self.dmc_irq }

    pub fn status(&mut self) -> u8 {
        let mut s = (0..4).fold(0, |m, i| m | ((self.v[i].len > 0) as u8) << i);
        s |= ((self.dmc_left > 0) as u8) << 4 | (self.frame_irq as u8) << 6 | (self.dmc_irq as u8) << 7;
        self.frame_irq = false;
        s
    }

    pub fn write(&mut self, a: u16, val: u8) {
        match a {
            0x4000..=0x400f => {
                let i = (a as usize >> 2) & 3;
                let v = &mut self.v[i];
                match a & 3 {
                    0 => v.r = val,
                    1 => { v.sweep = val; v.sweep_new = true; }
                    2 if i == 3 => v.periodo = RUMORE[(val & 15) as usize] | (val as u16 & 0x80) << 8,
                    2 => v.periodo = v.periodo & 0x700 | val as u16,
                    _ => {
                        if i < 3 { v.periodo = v.periodo & 0xff | (val as u16 & 7) << 8; }
                        if v.on { v.len = LUNGHEZZE[(val >> 3) as usize]; }
                        v.start = true;
                        if i < 2 { v.fase = 0; }
                    }
                }
            }
            0x4010..=0x4013 => {
                self.dmc_reg[(a & 3) as usize] = val;
                if a == 0x4010 && val & 0x80 == 0 { self.dmc_irq = false; }
                if a == 0x4011 { self.dmc_out = val & 0x7f; }
            }
            0x4015 => {
                for i in 0..4 {
                    self.v[i].on = val & 1 << i != 0;
                    if !self.v[i].on { self.v[i].len = 0; }
                }
                self.dmc_irq = false;
                if val & 16 == 0 { self.dmc_left = 0; } else if self.dmc_left == 0 { self.dmc_restart(); }
            }
            0x4017 => {
                self.cinque = val & 0x80 != 0;
                self.no_irq = val & 0x40 != 0;
                if self.no_irq { self.frame_irq = false; }
                self.cicli = 0;
                if self.cinque { self.quarto(); self.mezzo(); }
            }
            _ => {}
        }
    }

    fn dmc_restart(&mut self) {
        self.dmc_addr = 0xc000 | (self.dmc_reg[2] as u16) << 6;
        self.dmc_left = (self.dmc_reg[3] as u16) << 4 | 1;
    }

    pub fn dmc_byte(&mut self, v: u8) {
        self.dmc_buf = Some(v);
        self.dmc_addr = self.dmc_addr.wrapping_add(1) | 0x8000;
        self.dmc_left = self.dmc_left.saturating_sub(1);
        if self.dmc_left == 0 {
            if self.dmc_reg[0] & 0x40 != 0 { self.dmc_restart(); }
            else if self.dmc_reg[0] & 0x80 != 0 { self.dmc_irq = true; }
        }
    }

    fn quarto(&mut self) {
        for i in [0, 1, 3] { self.v[i].inviluppo(); }
        let t = &mut self.v[2];
        if t.start { t.env = t.r & 127; } else if t.env > 0 { t.env -= 1; }
        if t.r & 0x80 == 0 { t.start = false; }
    }

    fn mezzo(&mut self) {
        for i in 0..4 {
            let v = &mut self.v[i];
            let ferma = if i == 2 { v.r & 0x80 } else { v.r & 0x20 };
            if v.len > 0 && ferma == 0 { v.len -= 1; }
            if i < 2 {
                if v.sweep_t == 0 && v.sweep & 0x80 != 0 && v.sweep & 7 != 0 && v.periodo >= 8 {
                    let d = v.periodo >> (v.sweep & 7);
                    let n = if v.sweep & 8 != 0 { v.periodo.saturating_sub(d + (i == 0) as u16) } else { v.periodo + d };
                    if n < 0x800 { v.periodo = n; }
                }
                if v.sweep_t == 0 || v.sweep_new { v.sweep_t = v.sweep >> 4 & 7; v.sweep_new = false; } else { v.sweep_t -= 1; }
            }
        }
    }

    /// Un ciclo del processore: se torna un indirizzo, il DMC vuole quel byte.
    pub fn tick(&mut self) -> Option<u16> {
        self.cicli += 1;
        match self.cicli {
            7457 | 22371 => self.quarto(),
            14913 => { self.quarto(); self.mezzo(); }
            29829 if !self.cinque => {
                self.quarto();
                self.mezzo();
                if !self.no_irq { self.frame_irq = true; }
                self.cicli = 0;
            }
            37281 => { self.quarto(); self.mezzo(); self.cicli = 0; }
            _ => {}
        }
        for i in 0..4 {
            // Il triangolo va a ogni ciclo, gli altri uno sì e uno no (il rumore ha la tabella in cicli).
            if i < 2 && self.cicli & 1 != 0 { continue; }
            let v = &mut self.v[i];
            if v.conto == 0 {
                v.conto = if i == 3 { (v.periodo & 0x7fff) - 1 } else { v.periodo };
                match i {
                    3 => {
                        let b = (v.fase ^ v.fase >> if v.periodo & 0x8000 != 0 { 6 } else { 1 }) & 1;
                        v.fase = v.fase >> 1 | b << 14;
                    }
                    2 => if v.len > 0 && v.env > 0 && v.periodo > 1 { v.fase = (v.fase + 1) & 31; },
                    _ => v.fase = (v.fase + 1) & 7,
                }
            } else {
                v.conto -= 1;
            }
        }
        if self.dmc_t == 0 {
            self.dmc_t = PASSI_DMC[(self.dmc_reg[0] & 15) as usize];
            if self.dmc_n == 0 {
                if let Some(b) = self.dmc_buf.take() { self.dmc_bits = b; self.dmc_n = 8; }
            }
            if self.dmc_n > 0 {
                if self.dmc_bits & 1 != 0 { if self.dmc_out <= 125 { self.dmc_out += 2; } } else if self.dmc_out >= 2 { self.dmc_out -= 2; }
                self.dmc_bits >>= 1;
                self.dmc_n -= 1;
            }
        }
        self.dmc_t -= 1;
        (self.dmc_buf.is_none() && self.dmc_left > 0).then_some(self.dmc_addr)
    }

    pub fn sample(&mut self) -> i16 {
        let quadra = |v: &Voce, onda: u8| {
            let alta = [0b0000_0010u8, 0b0000_0110, 0b0001_1110, 0b1111_1001][onda as usize] >> v.fase & 1;
            if v.len > 0 && v.periodo >= 8 { (alta * v.volume()) as i32 } else { 0 }
        };
        let p = quadra(&self.v[0], self.v[0].r >> 6) + quadra(&self.v[1], self.v[1].r >> 6);
        let t = &self.v[2];
        let tri = (if t.fase < 16 { 15 - t.fase } else { t.fase - 16 }) as i32;
        let n = &self.v[3];
        let rum = if n.len > 0 && n.fase & 1 == 0 { n.volume() as i32 } else { 0 };
        // I pesi del mescolatore vero, approssimati a somme.
        let s = p * 248 + tri * 279 + rum * 162 + self.dmc_out as i32 * 110;
        self.medio += (s - self.medio) >> 8;
        ((s - self.medio) * 2).clamp(-32768, 32767) as i16
    }
}
