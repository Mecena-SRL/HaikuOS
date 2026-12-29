//! Sega Master System e Game Gear: Z80, grafica a caselle del modo 4 e `sn76489`.
use crate::{sn76489::Sn, z80, Console, HZ};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

const CLOCK: u32 = 3_579_545;

struct Bus {
    rom: Vec<u8>,
    ram: [u8; 0x2000],
    sram: Box<[u8]>,
    dirty: bool,
    /// Registro di controllo e tre banchi da 16 KB.
    map: [u8; 4],
    gg: bool,
    vram: Box<[u8]>,
    cram: [u8; 64],
    reg: [u8; 11],
    addr: u16,
    code: u8,
    latch: Option<u8>,
    buffer: u8,
    status: u8,
    line: u32,
    line_irq: bool,
    line_count: u8,
    scroll_y: u8,
    keys: u16,
    sn: Sn,
    screen: Vec<u32>,
}

impl Bus {
    fn rom_at(&self, bank: u8, a: u16) -> u8 {
        self.rom[(bank as usize * 0x4000 + (a & 0x3fff) as usize) % self.rom.len()]
    }
    fn irq_line(&self) -> bool {
        self.status & 0x80 != 0 && self.reg[1] & 0x20 != 0 || self.line_irq && self.reg[0] & 0x10 != 0
    }

    fn colore(&self, i: usize) -> u32 {
        if self.gg {
            let v = u16::from_le_bytes([self.cram[i * 2], self.cram[i * 2 + 1]]) as u32;
            0xff00_0000 | (v & 15) * 17 << 16 | (v >> 4 & 15) * 17 << 8 | (v >> 8 & 15) * 17
        } else {
            let v = self.cram[i] as u32;
            0xff00_0000 | (v & 3) * 85 << 16 | (v >> 2 & 3) * 85 << 8 | (v >> 4 & 3) * 85
        }
    }

    /// I quattro piani di una riga di casella danno il colore del punto `x`.
    fn punto(&self, at: usize, x: usize) -> u8 {
        let b = 7 - x;
        (0..4).fold(0, |c, p| c | (self.vram[(at + p) & 0x3fff] >> b & 1) << p)
    }

    fn draw(&mut self, y: usize) {
        let mut line = [0u8; 256];
        let mut davanti = [false; 256];
        let bordo = 16 + (self.reg[7] & 15) as usize;
        if self.reg[1] & 0x40 != 0 {
            let scroll = if self.reg[0] & 0x40 != 0 && y < 16 { 0 } else { self.reg[8] };
            let mappa = (self.reg[2] as usize & 0x0e) << 10;
            for x in 0..256 {
                let fisso = self.reg[0] & 0x80 != 0 && x >= 192;
                let vy = if fisso { y } else { (y + self.scroll_y as usize) % 224 };
                let vx = (x + 256 - scroll as usize) & 255;
                let at = mappa + vy / 8 * 64 + vx / 8 * 2;
                let e = u16::from_le_bytes([self.vram[at], self.vram[at + 1]]) as usize;
                let row = if e & 0x400 != 0 { 7 - vy % 8 } else { vy % 8 };
                let col = if e & 0x200 != 0 { 7 - vx % 8 } else { vx % 8 };
                let c = self.punto((e & 0x1ff) * 32 + row * 4, col);
                line[x] = c + if e & 0x800 != 0 { 16 } else { 0 };
                davanti[x] = e & 0x1000 != 0 && c != 0;
            }
            // Le figure: le prime otto della riga, la prima davanti.
            let sat = (self.reg[5] as usize & 0x7e) << 7;
            let (alte, doppie) = (self.reg[1] & 2 != 0, self.reg[1] & 1 != 0);
            let h = if alte { 16 } else { 8 } << doppie as usize;
            let mut n = 0;
            let mut fatto = [false; 256];
            for i in 0..64 {
                let sy = self.vram[sat + i];
                if sy == 0xd0 { break; }
                let row = (y as u8).wrapping_sub(sy.wrapping_add(1)) as usize;
                if row >= h { continue; }
                if n == 8 { self.status |= 0x40; break; }
                n += 1;
                let sx = self.vram[sat + 128 + i * 2] as i32 - if self.reg[0] & 8 != 0 { 8 } else { 0 };
                let mut t = self.vram[sat + 129 + i * 2] as usize + if self.reg[6] & 4 != 0 { 256 } else { 0 };
                if alte { t &= !1; }
                let at = t * 32 + (row >> doppie as usize) * 4;
                for k in 0..(8 << doppie as usize) {
                    let x = sx + k;
                    if !(0..256).contains(&x) { continue; }
                    let x = x as usize;
                    let c = self.punto(at, (k >> doppie as i32) as usize);
                    if c == 0 { continue; }
                    if fatto[x] { self.status |= 0x20; continue; }
                    fatto[x] = true;
                    if !davanti[x] { line[x] = 16 + c; }
                }
            }
        } else {
            line = [bordo as u8; 256];
        }
        if self.reg[0] & 0x20 != 0 { line[..8].fill(bordo as u8); }
        let colori: [u32; 32] = core::array::from_fn(|i| self.colore(i));
        if self.gg {
            if (24..168).contains(&y) {
                for x in 0..160 { self.screen[(y - 24) * 160 + x] = colori[line[x + 48] as usize]; }
            }
        } else {
            for x in 0..256 { self.screen[y * 256 + x] = colori[line[x] as usize]; }
        }
    }
}

impl z80::Bus for Bus {
    fn read(&mut self, a: u16) -> u8 {
        match a {
            // Il primo KB resta fermo: ci sono le interruzioni.
            0..=0x3ff => self.rom[a as usize % self.rom.len()],
            0..=0x3fff => self.rom_at(self.map[1], a),
            0x4000..=0x7fff => self.rom_at(self.map[2], a),
            0x8000..=0xbfff if self.map[0] & 8 != 0 => self.sram[(a & 0x3fff) as usize + if self.map[0] & 4 != 0 { 0x4000 } else { 0 }],
            0x8000..=0xbfff => self.rom_at(self.map[3], a),
            _ => self.ram[(a & 0x1fff) as usize],
        }
    }
    fn write(&mut self, a: u16, v: u8) {
        if a >= 0xc000 {
            self.ram[(a & 0x1fff) as usize] = v;
            if a >= 0xfffc { self.map[(a - 0xfffc) as usize] = v; }
        } else if a >= 0x8000 && self.map[0] & 8 != 0 {
            self.sram[(a & 0x3fff) as usize + if self.map[0] & 4 != 0 { 0x4000 } else { 0 }] = v;
            self.dirty = true;
        }
    }
    fn input(&mut self, port: u16) -> u8 {
        let p = port as u8;
        let k = self.keys;
        match p {
            0 if self.gg => if k & crate::START != 0 { 0x40 } else { 0xc0 },
            0x40..=0x7f => if p & 1 == 0 {
                // Il contatore di riga salta indietro in fondo allo schermo.
                (if self.line > 218 { self.line - 6 } else { self.line }) as u8
            } else {
                0x80
            },
            0x80..=0xbf => if p & 1 == 0 {
                self.latch = None;
                let v = self.buffer;
                self.buffer = self.vram[self.addr as usize];
                self.addr = (self.addr + 1) & 0x3fff;
                v
            } else {
                let s = self.status;
                self.status = 0;
                self.line_irq = false;
                self.latch = None;
                s
            },
            0xc0..=0xff if p & 1 == 0 => {
                // Su, giù, sinistra, destra, 1, 2: un tasto premuto si legge 0.
                let bit = [crate::UP, crate::DOWN, crate::LEFT, crate::RIGHT, crate::B, crate::A];
                !bit.iter().enumerate().fold(0, |m, (i, &t)| m | ((k & t != 0) as u8) << i)
            }
            _ => 0xff,
        }
    }
    fn output(&mut self, port: u16, v: u8) {
        match port as u8 {
            0x40..=0x7f => self.sn.write(v),
            p @ 0x80..=0xbf if p & 1 == 0 => {
                self.latch = None;
                if self.code == 3 {
                    let n = if self.gg { 63 } else { 31 };
                    self.cram[self.addr as usize & n] = v;
                } else {
                    self.vram[self.addr as usize] = v;
                }
                self.buffer = v;
                self.addr = (self.addr + 1) & 0x3fff;
            }
            0x80..=0xbf => match self.latch.take() {
                None => {
                    self.latch = Some(v);
                    self.addr = self.addr & 0x3f00 | v as u16;
                }
                Some(low) => {
                    self.code = v >> 6;
                    self.addr = ((v as u16 & 0x3f) << 8) | low as u16;
                    if self.code == 0 {
                        self.buffer = self.vram[self.addr as usize];
                        self.addr = (self.addr + 1) & 0x3fff;
                    }
                    if self.code == 2 && (v & 15) < 11 { self.reg[(v & 15) as usize] = low; }
                }
            },
            _ => {}
        }
    }
}

pub struct Sms {
    cpu: z80::Cpu,
    bus: Bus,
    debt: i32,
    sample_t: u32,
    audio: Vec<i16>,
}

impl Sms {
    pub fn new(mut rom: Vec<u8>, gg: bool) -> Sms {
        // Certe copie hanno 512 byte di intestazione davanti.
        if rom.len() % 0x4000 == 512 { rom.drain(..512); }
        let mut reg = [0; 11];
        (reg[1], reg[2], reg[10]) = (0, 0xff, 0xff);
        let bus = Bus {
            rom, ram: [0; 0x2000], sram: vec![0; 0x8000].into_boxed_slice(), dirty: false, map: [0, 0, 1, 2], gg,
            vram: vec![0; 0x4000].into_boxed_slice(), cram: [0; 64], reg, addr: 0, code: 0, latch: None, buffer: 0, status: 0,
            line: 0, line_irq: false, line_count: 0xff, scroll_y: 0, keys: 0, sn: Sn::new(CLOCK),
            screen: vec![0xff00_0000; if gg { 160 * 144 } else { 256 * 192 }],
        };
        let mut cpu = z80::Cpu::default();
        cpu.sp = 0xdff0;
        Sms { cpu, bus, debt: 0, sample_t: 0, audio: Vec::new() }
    }
}

impl Console for Sms {
    fn name(&self) -> &'static str { if self.bus.gg { "Game Gear" } else { "Master System" } }
    fn frame_us(&self) -> u32 { 16_688 }
    fn frame(&mut self, keys: u16) {
        // Sul Master System «Start» è il tasto Pausa della console.
        if !self.bus.gg && keys & !self.bus.keys & crate::START != 0 { self.cpu.nmi(&mut self.bus); }
        self.bus.keys = keys;
        for line in 0..262 {
            self.bus.line = line;
            if line == 0 { self.bus.scroll_y = self.bus.reg[9]; }
            if line < 192 { self.bus.draw(line as usize); }
            if line <= 192 {
                if self.bus.line_count == 0 {
                    self.bus.line_count = self.bus.reg[10];
                    self.bus.line_irq = true;
                } else {
                    self.bus.line_count -= 1;
                }
            } else {
                self.bus.line_count = self.bus.reg[10];
            }
            if line == 193 { self.bus.status |= 0x80; }
            let mut t = -self.debt;
            while t < 228 {
                let n = if self.bus.irq_line() && self.cpu.irq(&mut self.bus) { 13 } else { self.cpu.step(&mut self.bus) };
                t += n as i32;
                self.sample_t += n * HZ;
                while self.sample_t >= CLOCK {
                    self.sample_t -= CLOCK;
                    let s = self.bus.sn.sample();
                    if self.audio.len() < HZ as usize { self.audio.push((s * 4).clamp(-32768, 32767) as i16); }
                }
            }
            self.debt = t - 228;
        }
    }
    fn video(&self) -> (usize, usize, &[u32]) {
        if self.bus.gg { (160, 144, &self.bus.screen) } else { (256, 192, &self.bus.screen) }
    }
    fn audio(&mut self) -> &mut Vec<i16> { &mut self.audio }
    fn save(&mut self) -> Option<&[u8]> { core::mem::take(&mut self.bus.dirty).then_some(&self.bus.sram[..]) }
    fn restore(&mut self, data: &[u8]) {
        let n = data.len().min(self.bus.sram.len());
        self.bus.sram[..n].copy_from_slice(&data[..n]);
    }
}
