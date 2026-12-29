//! Game Boy e Game Boy Color: processore, grafica, timer, cartucce (MBC1, 2, 3 e 5). Il suono è `psg.rs`.
//! Ogni accesso alla memoria dura quattro battiti, e intanto il resto della macchina va avanti.
use crate::{psg::Psg, Console, HZ};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

const W: usize = 160;
const H: usize = 144;
const CLOCK: u32 = 4_194_304;
/// I quattro toni dello schermo grigio, dal chiaro allo scuro.
const TONI: [u32; 4] = [0xffe8f0dc, 0xffa9b89a, 0xff5c6b55, 0xff1c261c];

const Z: u8 = 0x80;
const N: u8 = 0x40;
const HC: u8 = 0x20;
const C: u8 = 0x10;

struct Bus {
    rom: Vec<u8>,
    ram: Vec<u8>,
    dirty: bool,
    mbc: u8,
    rom_bank: usize,
    ram_bank: usize,
    ram_on: bool,
    mode1: bool,
    rtc: [u8; 5],
    color: bool,
    vram: Box<[u8]>,
    wram: Box<[u8]>,
    oam: [u8; 0xa0],
    hram: [u8; 0x80],
    /// I registri `0xFF00..0xFF80` che non hanno un posto loro.
    io: [u8; 0x80],
    vbank: usize,
    wbank: usize,
    ie: u8,
    iflag: u8,
    keys: u16,
    div: u16,
    /// Grafica: battito nella riga, riga, riga della finestra, linea delle interruzioni STAT.
    dot: u32,
    ly: u8,
    wline: u8,
    stat_line: bool,
    frame_done: bool,
    /// Palette del colore: sfondo e figure, e puntatori.
    pal: [u8; 128],
    pal_at: [u8; 2],
    double: bool,
    hdma: (u16, u16, u8),
    psg: Psg,
    sample_t: u32,
    audio: Vec<i16>,
    screen: Vec<u32>,
}

impl Bus {
    fn lcd_on(&self) -> bool { self.io[0x40] & 0x80 != 0 }

    /// Quattro battiti del processore.
    fn tick(&mut self) {
        let old = self.div;
        self.div = self.div.wrapping_add(4);
        let tac = self.io[7];
        let bit = [9, 3, 5, 7][(tac & 3) as usize];
        if tac & 4 != 0 && old >> bit & 1 != 0 && self.div >> bit & 1 == 0 {
            let (v, over) = self.io[5].overflowing_add(1);
            self.io[5] = if over { self.io[6] } else { v };
            if over { self.iflag |= 4; }
        }
        let dots = if self.double { 2 } else { 4 };
        self.sample_t += dots * HZ;
        if self.sample_t >= CLOCK {
            self.sample_t -= CLOCK;
            let s = self.psg.sample();
            if self.audio.len() < HZ as usize { self.audio.push((s * 32).clamp(-32768, 32767) as i16); }
        }
        if !self.lcd_on() { return; }
        let prima = self.dot;
        self.dot += dots;
        if (prima < 252 && self.dot >= 252) && self.ly < 144 {
            self.line();
            if self.hdma.2 & 0x80 == 0 { self.hdma_block(); }
        }
        if self.dot >= 456 {
            self.dot -= 456;
            self.ly = (self.ly + 1) % 154;
            if self.ly == 144 { self.iflag |= 1; self.frame_done = true; }
            if self.ly == 0 { self.wline = 0; }
        }
        self.stat();
    }

    fn mode(&self) -> u8 {
        if !self.lcd_on() { 0 } else if self.ly >= 144 { 1 } else if self.dot < 80 { 2 } else if self.dot < 252 { 3 } else { 0 }
    }
    fn stat(&mut self) {
        let s = self.io[0x41];
        let m = self.mode();
        let line = s & 0x40 != 0 && self.ly == self.io[0x45] || s & 0x08 != 0 && m == 0 || s & 0x10 != 0 && m == 1 || s & 0x20 != 0 && m == 2;
        if line && !self.stat_line { self.iflag |= 2; }
        self.stat_line = line;
    }

    fn rom_at(&self, bank: usize, a: u16) -> u8 {
        self.rom[(bank * 0x4000 + (a as usize & 0x3fff)) % self.rom.len()]
    }
    fn ram_at(&self, a: u16) -> Option<usize> {
        if !self.ram_on || self.ram.is_empty() { return None; }
        let bank = if self.mbc == 1 && !self.mode1 { 0 } else { self.ram_bank };
        Some((bank * 0x2000 + (a as usize & 0x1fff)) % self.ram.len())
    }
    fn wram_at(&self, a: u16) -> usize {
        let a = a as usize & 0x1fff;
        if a < 0x1000 { a } else { self.wbank * 0x1000 + (a & 0xfff) }
    }

    fn read(&mut self, a: u16) -> u8 {
        match a {
            0..=0x3fff => self.rom_at(if self.mbc == 1 && self.mode1 { self.ram_bank << 5 } else { 0 }, a),
            0x4000..=0x7fff => self.rom_at(self.rom_bank, a),
            0x8000..=0x9fff => self.vram[self.vbank * 0x2000 + (a as usize & 0x1fff)],
            0xa000..=0xbfff if self.mbc == 3 && self.ram_bank >= 8 => self.rtc[(self.ram_bank - 8).min(4)],
            0xa000..=0xbfff => match self.ram_at(a) {
                Some(i) if self.mbc == 2 => self.ram[i & 0x1ff] | 0xf0,
                Some(i) => self.ram[i],
                None => 0xff,
            },
            0xc000..=0xfdff => self.wram[self.wram_at(a)],
            0xfe00..=0xfe9f => self.oam[(a - 0xfe00) as usize],
            0xfea0..=0xfeff => 0xff,
            0xff80..=0xfffe => self.hram[(a - 0xff80) as usize],
            0xffff => self.ie,
            _ => self.io_read(a as u8),
        }
    }

    fn io_read(&mut self, r: u8) -> u8 {
        match r {
            0x00 => {
                // Due gruppi di quattro, scelti dai bit 4 e 5: un tasto premuto si legge 0.
                let s = self.io[0];
                let k = self.keys;
                let mut v = 0x0f;
                if s & 0x10 == 0 { v &= !((k >> 4) as u8 & 0x0f); }
                if s & 0x20 == 0 { v &= !(k as u8 & 0x0f); }
                0xc0 | s & 0x30 | v
            }
            0x04 => (self.div >> 8) as u8,
            0x0f => self.iflag | 0xe0,
            0x10..=0x3f => self.psg.read(r),
            0x41 => 0x80 | self.io[0x41] & 0x78 | ((self.lcd_on() && self.ly == self.io[0x45]) as u8) << 2 | self.mode(),
            0x44 => self.ly,
            0x4d if self.color => (self.double as u8) << 7 | 0x7e | self.io[0x4d] & 1,
            0x4f if self.color => 0xfe | self.vbank as u8,
            0x55 if self.color => self.hdma.2,
            0x69 | 0x6b if self.color => {
                let k = (r == 0x6b) as usize;
                self.pal[k * 64 + (self.pal_at[k] & 63) as usize]
            }
            0x70 if self.color => 0xf8 | self.wbank as u8,
            0x4c.. => 0xff,
            _ => self.io[r as usize],
        }
    }

    fn write(&mut self, a: u16, v: u8) {
        match a {
            0..=0x7fff => self.mapper(a, v),
            0x8000..=0x9fff => self.vram[self.vbank * 0x2000 + (a as usize & 0x1fff)] = v,
            0xa000..=0xbfff if self.mbc == 3 && self.ram_bank >= 8 => self.rtc[(self.ram_bank - 8).min(4)] = v,
            0xa000..=0xbfff => {
                if let Some(mut i) = self.ram_at(a) {
                    if self.mbc == 2 { i &= 0x1ff; }
                    self.ram[i] = v;
                    self.dirty = true;
                }
            }
            0xc000..=0xfdff => { let i = self.wram_at(a); self.wram[i] = v; }
            0xfe00..=0xfe9f => self.oam[(a - 0xfe00) as usize] = v,
            0xfea0..=0xfeff => {}
            0xff80..=0xfffe => self.hram[(a - 0xff80) as usize] = v,
            0xffff => self.ie = v,
            _ => self.io_write(a as u8, v),
        }
    }

    fn mapper(&mut self, a: u16, v: u8) {
        match (self.mbc, a >> 13) {
            (2, 0 | 1) => {
                if a < 0x4000 {
                    if a & 0x100 != 0 { self.rom_bank = (v as usize & 15).max(1); } else { self.ram_on = v & 15 == 10; }
                }
            }
            (_, 0) => self.ram_on = v & 15 == 10,
            (1, 1) => self.rom_bank = self.rom_bank & 0x60 | (v as usize & 31).max(1),
            (3, 1) => self.rom_bank = (v as usize & 0x7f).max(1),
            (5, 1) if a < 0x3000 => self.rom_bank = self.rom_bank & 0x100 | v as usize,
            (5, 1) => self.rom_bank = self.rom_bank & 0xff | (v as usize & 1) << 8,
            (1, 2) => {
                self.ram_bank = v as usize & 3;
                self.rom_bank = self.rom_bank & 31 | (v as usize & 3) << 5;
            }
            (3 | 5, 2) => self.ram_bank = v as usize & 15,
            (1, 3) => self.mode1 = v & 1 != 0,
            _ => {}
        }
    }

    fn io_write(&mut self, r: u8, v: u8) {
        match r {
            0x04 => self.div = 0,
            0x0f => self.iflag = v & 0x1f,
            0x10..=0x3f => self.psg.write(r, v),
            0x40 => {
                self.io[0x40] = v;
                if v & 0x80 == 0 { self.ly = 0; self.dot = 0; self.wline = 0; }
            }
            0x46 => {
                for i in 0..0xa0 { self.oam[i as usize] = self.read((v as u16) << 8 | i); }
                self.io[0x46] = v;
            }
            0x4f if self.color => self.vbank = v as usize & 1,
            0x51..=0x54 => {
                let (s, d, _) = &mut self.hdma;
                match r {
                    0x51 => *s = *s & 0x00ff | (v as u16) << 8,
                    0x52 => *s = *s & 0xff00 | (v & 0xf0) as u16,
                    0x53 => *d = *d & 0x00ff | ((v & 0x1f) as u16) << 8,
                    _ => *d = *d & 0xff00 | (v & 0xf0) as u16,
                }
            }
            0x55 if self.color => {
                if v & 0x80 != 0 {
                    // Un blocco a ogni riga.
                    self.hdma.2 = v & 0x7f;
                    if self.mode() == 0 { self.hdma_block(); }
                } else if self.hdma.2 & 0x80 == 0 {
                    self.hdma.2 |= 0x80;
                } else {
                    self.hdma.2 = v;
                    while self.hdma.2 & 0x80 == 0 { self.hdma_block(); }
                }
            }
            0x68 | 0x6a if self.color => self.pal_at[(r == 0x6a) as usize] = v,
            0x69 | 0x6b if self.color => {
                let k = (r == 0x6b) as usize;
                let at = self.pal_at[k];
                self.pal[k * 64 + (at & 63) as usize] = v;
                if at & 0x80 != 0 { self.pal_at[k] = 0x80 | (at + 1) & 63; }
            }
            0x70 if self.color => self.wbank = (v as usize & 7).max(1),
            _ => self.io[r as usize] = v,
        }
    }

    fn hdma_block(&mut self) {
        let (s, d, left) = self.hdma;
        for i in 0..16 {
            let b = self.read(s.wrapping_add(i));
            self.vram[self.vbank * 0x2000 + (d.wrapping_add(i) & 0x1fff) as usize] = b;
        }
        self.hdma = (s.wrapping_add(16), d.wrapping_add(16), left.wrapping_sub(1));
        if left == 0 { self.hdma.2 = 0xff; }
    }

    /// Colore (0..3) del punto `x` della casella `tile` alla riga `row`.
    fn pixel(&self, tile: usize, bank: usize, row: usize, x: usize) -> u8 {
        let a = bank * 0x2000 + tile * 16 + row * 2;
        (self.vram[a] >> (7 - x) & 1) | (self.vram[a + 1] >> (7 - x) & 1) << 1
    }

    fn colore(&self, k: usize, pal: usize, c: u8) -> u32 {
        let i = k * 64 + pal * 8 + c as usize * 2;
        let v = u16::from_le_bytes([self.pal[i], self.pal[i + 1]]);
        let f = |s: u16| { let x = (v >> s & 31) as u32; x << 3 | x >> 2 };
        0xff00_0000 | f(0) << 16 | f(5) << 8 | f(10)
    }

    fn line(&mut self) {
        let lcdc = self.io[0x40];
        let y = self.ly as usize;
        let mut out = [TONI[0]; W];
        // Per la priorità: colore dello sfondo e se la casella vuole stare davanti.
        let mut sotto = [(0u8, false); W];
        let (scy, scx, wy, wx) = (self.io[0x42], self.io[0x43], self.io[0x4a], self.io[0x4b] as usize);
        let finestra = lcdc & 0x20 != 0 && y >= wy as usize && wx < 167;
        if self.color || lcdc & 1 != 0 {
            for x in 0..W {
                let win = finestra && x + 7 >= wx;
                let (mappa, px, py) = if win {
                    (if lcdc & 0x40 != 0 { 0x1c00 } else { 0x1800 }, x + 7 - wx, self.wline as usize)
                } else {
                    (if lcdc & 0x08 != 0 { 0x1c00 } else { 0x1800 }, (x + scx as usize) & 255, (y + scy as usize) & 255)
                };
                let at = mappa + py / 8 * 32 + px / 8;
                let n = self.vram[at];
                let attr = if self.color { self.vram[0x2000 + at] } else { 0 };
                let tile = if lcdc & 0x10 != 0 { n as usize } else { (0x100 + n as i8 as i32) as usize };
                let row = if attr & 0x40 != 0 { 7 - py % 8 } else { py % 8 };
                let col = if attr & 0x20 != 0 { 7 - px % 8 } else { px % 8 };
                let c = self.pixel(tile, (attr >> 3 & 1) as usize, row, col);
                sotto[x] = (c, attr & 0x80 != 0);
                out[x] = if self.color { self.colore(0, (attr & 7) as usize, c) } else { TONI[(self.io[0x47] >> (c * 2) & 3) as usize] };
            }
        }
        if finestra { self.wline += 1; }
        if lcdc & 2 != 0 {
            let alte = if lcdc & 4 != 0 { 16 } else { 8 };
            // Le prime dieci figure che toccano la riga, nell'ordine di priorità.
            let mut f = [(0u8, 0usize); 10];
            let mut n = 0;
            for i in 0..40 {
                let top = self.oam[i * 4] as i32 - 16;
                if n < 10 && (top..top + alte).contains(&(y as i32)) {
                    f[n] = (if self.color { 0 } else { self.oam[i * 4 + 1] }, i);
                    n += 1;
                }
            }
            f[..n].sort_unstable();
            for &(_, i) in f[..n].iter().rev() {
                let [oy, ox, t, a] = [0, 1, 2, 3].map(|k| self.oam[i * 4 + k]);
                let mut row = (y as i32 - (oy as i32 - 16)) as usize;
                if a & 0x40 != 0 { row = alte as usize - 1 - row; }
                let tile = if alte == 16 { (t & 0xfe) as usize + row / 8 } else { t as usize };
                for col in 0..8 {
                    let x = ox as i32 - 8 + col as i32;
                    if !(0..W as i32).contains(&x) { continue; }
                    let x = x as usize;
                    let c = self.pixel(tile, if self.color { (a >> 3 & 1) as usize } else { 0 }, row % 8, if a & 0x20 != 0 { 7 - col } else { col });
                    if c == 0 { continue; }
                    let (bc, davanti) = sotto[x];
                    if bc != 0 && (a & 0x80 != 0 || davanti) && (!self.color || lcdc & 1 != 0) { continue; }
                    out[x] = if self.color {
                        self.colore(1, (a & 7) as usize, c)
                    } else {
                        TONI[(self.io[if a & 0x10 != 0 { 0x49 } else { 0x48 }] >> (c * 2) & 3) as usize]
                    };
                }
            }
        }
        self.screen[y * W..][..W].copy_from_slice(&out);
    }
}

pub struct Gb {
    /// B C D E H L F A.
    r: [u8; 8],
    sp: u16,
    pc: u16,
    ime: bool,
    /// `EI` vale dall'istruzione dopo.
    ei: bool,
    halted: bool,
    /// `HALT` con un'interruzione già in attesa e spente: il byte dopo si legge due volte.
    bis: bool,
    b: Bus,
}

const C_: usize = 1;
const F: usize = 6;
const A: usize = 7;

impl Gb {
    pub fn new(rom: Vec<u8>) -> Gb {
        let kind = rom[0x147];
        let mbc = match kind { 1..=3 => 1, 5 | 6 => 2, 0x0f..=0x13 => 3, 0x19..=0x1e => 5, _ => 0 };
        let ram = if mbc == 2 { 512 } else { [0, 0x800, 0x2000, 0x8000, 0x2_0000, 0x1_0000][(rom[0x149] as usize).min(5)] };
        let color = rom[0x143] & 0x80 != 0;
        let mut b = Bus {
            rom, ram: vec![0; ram], dirty: false, mbc, rom_bank: 1, ram_bank: 0, ram_on: mbc == 0, mode1: false, rtc: [0; 5], color,
            vram: vec![0; 0x4000].into_boxed_slice(), wram: vec![0; 0x8000].into_boxed_slice(), oam: [0; 0xa0], hram: [0; 0x80],
            io: [0; 0x80], vbank: 0, wbank: 1, ie: 0, iflag: 1, keys: 0, div: 0xabcc, dot: 0, ly: 0, wline: 0, stat_line: false,
            frame_done: false, pal: [0xff; 128], pal_at: [0; 2], double: false, hdma: (0, 0, 0xff), psg: Psg::default(), sample_t: 0,
            audio: Vec::new(), screen: vec![TONI[0]; W * H],
        };
        // Lo stato che il programma d'avvio lascia al gioco.
        for (r, v) in [(0x40, 0x91), (0x47, 0xfc), (0x48, 0xff), (0x49, 0xff)] { b.io[r] = v; }
        for (r, v) in [(0x26, 0x80), (0x24, 0x77), (0x25, 0xf3)] { b.psg.write(r, v); }
        let r = if color { [0, 0, 0xff, 0x56, 0, 0x0d, 0x80, 0x11] } else { [0x00, 0x13, 0x00, 0xd8, 0x01, 0x4d, 0xb0, 0x01] };
        Gb { r, sp: 0xfffe, pc: 0x100, ime: false, ei: false, halted: false, bis: false, b }
    }

    fn rd(&mut self, a: u16) -> u8 { self.b.tick(); self.b.read(a) }
    fn wr(&mut self, a: u16, v: u8) { self.b.tick(); self.b.write(a, v) }
    fn fetch(&mut self) -> u8 { let v = self.rd(self.pc); self.pc = self.pc.wrapping_add(1); v }
    fn fetch16(&mut self) -> u16 { let l = self.fetch(); u16::from_le_bytes([l, self.fetch()]) }
    fn push(&mut self, v: u16) {
        self.b.tick();
        for b in [(v >> 8) as u8, v as u8] { self.sp = self.sp.wrapping_sub(1); self.wr(self.sp, b); }
    }
    fn pop(&mut self) -> u16 {
        let l = self.rd(self.sp);
        let h = self.rd(self.sp.wrapping_add(1));
        self.sp = self.sp.wrapping_add(2);
        u16::from_le_bytes([l, h])
    }

    /// BC, DE, HL (`i` 0..3) e SP.
    fn rr(&self, i: u8) -> u16 {
        if i == 3 { self.sp } else { u16::from_be_bytes([self.r[i as usize * 2], self.r[i as usize * 2 + 1]]) }
    }
    fn set_rr(&mut self, i: u8, v: u16) {
        if i == 3 { self.sp = v; return; }
        [self.r[i as usize * 2], self.r[i as usize * 2 + 1]] = v.to_be_bytes();
    }
    /// I registri nell'ordine delle istruzioni: B C D E H L (HL) A.
    fn get(&mut self, i: u8) -> u8 {
        match i { 6 => { let a = self.rr(2); self.rd(a) } _ => self.r[i as usize] }
    }
    fn set(&mut self, i: u8, v: u8) {
        match i { 6 => { let a = self.rr(2); self.wr(a, v) } _ => self.r[i as usize] = v }
    }
    fn flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.r[F] = if z { Z } else { 0 } | if n { N } else { 0 } | if h { HC } else { 0 } | if c { C } else { 0 };
    }
    fn cond(&self, i: u8) -> bool {
        match i & 3 { 0 => self.r[F] & Z == 0, 1 => self.r[F] & Z != 0, 2 => self.r[F] & C == 0, _ => self.r[F] & C != 0 }
    }

    /// ADD ADC SUB SBC AND XOR OR CP fra A e `v`.
    fn alu(&mut self, op: u8, v: u8) {
        let a = self.r[A];
        let c = if op & 1 != 0 && op < 4 && self.r[F] & C != 0 { 1 } else { 0 };
        let r = match op {
            0 | 1 => {
                let r = a.wrapping_add(v).wrapping_add(c);
                self.flags(r == 0, false, (a & 15) + (v & 15) + c > 15, a as u16 + v as u16 + c as u16 > 255);
                r
            }
            2 | 3 | 7 => {
                let r = a.wrapping_sub(v).wrapping_sub(c);
                self.flags(r == 0, true, (a & 15) < (v & 15) + c, (a as u16) < v as u16 + c as u16);
                if op == 7 { return; }
                r
            }
            _ => {
                let r = match op { 4 => a & v, 5 => a ^ v, _ => a | v };
                self.flags(r == 0, false, op == 4, false);
                r
            }
        };
        self.r[A] = r;
    }

    /// RLC RRC RL RR SLA SRA SWAP SRL.
    fn shift(&mut self, op: u8, v: u8) -> u8 {
        let c = (self.r[F] & C != 0) as u8;
        let (r, fuori) = match op {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | c, v >> 7),
            3 => (v >> 1 | c << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | v & 0x80, v & 1),
            6 => (v.rotate_left(4), 0),
            _ => (v >> 1, v & 1),
        };
        self.flags(r == 0, false, false, fuori != 0);
        r
    }

    fn sp_piu(&mut self) -> u16 {
        let e = self.fetch() as i8 as u16;
        let s = self.sp;
        self.flags(false, false, (s & 15) + (e & 15) > 15, (s & 255) + (e & 255) > 255);
        self.b.tick();
        s.wrapping_add(e)
    }

    fn step(&mut self) {
        let pending = self.b.ie & self.b.iflag & 0x1f;
        if pending != 0 {
            self.halted = false;
            if self.ime {
                self.ime = false;
                let i = pending.trailing_zeros();
                self.b.iflag &= !(1 << i);
                self.b.tick();
                self.b.tick();
                self.push(self.pc);
                self.pc = 0x40 + 8 * i as u16;
                return;
            }
        }
        if self.halted { return self.b.tick(); }
        if core::mem::take(&mut self.ei) { self.ime = true; }
        let op = self.fetch();
        if core::mem::take(&mut self.bis) { self.pc = self.pc.wrapping_sub(1); }
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match (x, z) {
            (1, _) => {
                if op == 0x76 {
                    if !self.ime && self.b.ie & self.b.iflag & 0x1f != 0 { self.bis = true; } else { self.halted = true; }
                    return;
                }
                let v = self.get(z);
                self.set(y, v);
            }
            (2, _) => { let v = self.get(z); self.alu(y, v); }
            (0, 0) => match y {
                0 => {}
                1 => {
                    let a = self.fetch16();
                    let [l, h] = self.sp.to_le_bytes();
                    self.wr(a, l);
                    self.wr(a.wrapping_add(1), h);
                }
                2 => {
                    // STOP: sul Color cambia la velocità.
                    self.fetch();
                    if self.b.color && self.b.io[0x4d] & 1 != 0 { self.b.double = !self.b.double; self.b.io[0x4d] = 0; }
                }
                _ => {
                    let e = self.fetch() as i8;
                    if y == 3 || self.cond(y) { self.pc = self.pc.wrapping_add(e as u16); self.b.tick(); }
                }
            },
            (0, 1) if q == 0 => { let v = self.fetch16(); self.set_rr(p, v); }
            (0, 1) => {
                let (h, v) = (self.rr(2), self.rr(p));
                let zf = self.r[F] & Z != 0;
                self.flags(zf, false, (h & 0xfff) + (v & 0xfff) > 0xfff, h.checked_add(v).is_none());
                self.set_rr(2, h.wrapping_add(v));
                self.b.tick();
            }
            (0, 2) => {
                let a = self.rr(p.min(2));
                if p == 2 { self.set_rr(2, a.wrapping_add(1)); }
                if p == 3 { self.set_rr(2, a.wrapping_sub(1)); }
                if q == 0 { self.wr(a, self.r[A]); } else { self.r[A] = self.rd(a); }
            }
            (0, 3) => {
                let v = self.rr(p);
                self.set_rr(p, if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                self.b.tick();
            }
            (0, 4 | 5) => {
                let v = self.get(y);
                let r = if z == 4 { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                let c = self.r[F] & C != 0;
                self.flags(r == 0, z == 5, if z == 4 { v & 15 == 15 } else { v & 15 == 0 }, c);
                self.set(y, r);
            }
            (0, 6) => { let v = self.fetch(); self.set(y, v); }
            (0, _) => match y {
                0..=3 => { self.r[A] = self.shift(y, self.r[A]); self.r[F] &= !Z; }
                4 => {
                    // DAA: rimette A in cifre decimali.
                    let (mut a, f) = (self.r[A], self.r[F]);
                    let mut c = f & C != 0;
                    if f & N == 0 {
                        if c || a > 0x99 { a = a.wrapping_add(0x60); c = true; }
                        if f & HC != 0 || a & 15 > 9 { a = a.wrapping_add(6); }
                    } else {
                        if c { a = a.wrapping_sub(0x60); }
                        if f & HC != 0 { a = a.wrapping_sub(6); }
                    }
                    self.r[A] = a;
                    self.flags(a == 0, f & N != 0, false, c);
                }
                5 => { self.r[A] = !self.r[A]; self.r[F] |= N | HC; }
                6 => self.r[F] = self.r[F] & Z | C,
                _ => self.r[F] = self.r[F] & (Z | C) ^ C,
            },
            (3, 0) => match y {
                0..=3 => {
                    self.b.tick();
                    if self.cond(y) { self.pc = self.pop(); self.b.tick(); }
                }
                4 => { let a = 0xff00 | self.fetch() as u16; self.wr(a, self.r[A]); }
                5 => { self.sp = self.sp_piu(); self.b.tick(); }
                6 => { let a = 0xff00 | self.fetch() as u16; self.r[A] = self.rd(a); }
                _ => { let v = self.sp_piu(); self.set_rr(2, v); }
            },
            (3, 1) if q == 0 => {
                let v = self.pop();
                if p == 3 { [self.r[A], self.r[F]] = (v & 0xfff0).to_be_bytes(); } else { self.set_rr(p, v); }
            }
            (3, 1) => match p {
                0 | 1 => { self.pc = self.pop(); self.b.tick(); if p == 1 { self.ime = true; } }
                2 => self.pc = self.rr(2),
                _ => { self.sp = self.rr(2); self.b.tick(); }
            },
            (3, 2) => match y {
                0..=3 => {
                    let a = self.fetch16();
                    if self.cond(y) { self.pc = a; self.b.tick(); }
                }
                4 => self.wr(0xff00 | self.r[C_] as u16, self.r[A]),
                5 => { let a = self.fetch16(); self.wr(a, self.r[A]); }
                6 => self.r[A] = self.rd(0xff00 | self.r[C_] as u16),
                _ => { let a = self.fetch16(); self.r[A] = self.rd(a); }
            },
            (3, 3) => match y {
                0 => { self.pc = self.fetch16(); self.b.tick(); }
                1 => {
                    let op = self.fetch();
                    let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
                    let v = self.get(z);
                    match x {
                        0 => { let r = self.shift(y, v); self.set(z, r); }
                        1 => self.r[F] = self.r[F] & C | HC | if v & 1 << y == 0 { Z } else { 0 },
                        2 => self.set(z, v & !(1 << y)),
                        _ => self.set(z, v | 1 << y),
                    }
                }
                6 => { self.ime = false; self.ei = false; }
                7 => self.ei = true,
                _ => {}
            },
            (3, 4) if y < 4 => {
                let a = self.fetch16();
                if self.cond(y) { self.push(self.pc); self.pc = a; }
            }
            (3, 5) if q == 0 => {
                let v = if p == 3 { u16::from_be_bytes([self.r[A], self.r[F]]) } else { self.rr(p) };
                self.push(v);
            }
            (3, 5) if p == 0 => { let a = self.fetch16(); self.push(self.pc); self.pc = a; }
            (3, 6) => { let v = self.fetch(); self.alu(y, v); }
            (3, 7) => { self.push(self.pc); self.pc = y as u16 * 8; }
            _ => {}
        }
    }
}

impl Console for Gb {
    fn name(&self) -> &'static str { if self.b.color { "Game Boy Color" } else { "Game Boy" } }
    fn frame_us(&self) -> u32 { 16_743 }
    fn frame(&mut self, keys: u16) {
        // L'ordine dei tasti è quello del Game Boy Advance: i primi otto coincidono.
        if keys & !self.b.keys != 0 { self.b.iflag |= 16; }
        self.b.keys = keys;
        self.b.frame_done = false;
        // Con lo schermo spento non c'è fine del fotogramma: ci si ferma al tempo di uno.
        let limite = 70_224 / 4 * if self.b.double { 2 } else { 1 };
        let mut passi = 0;
        while !self.b.frame_done && passi < limite {
            self.step();
            passi += 1;
        }
    }
    fn video(&self) -> (usize, usize, &[u32]) { (W, H, &self.b.screen) }
    fn audio(&mut self) -> &mut Vec<i16> { &mut self.b.audio }
    fn save(&mut self) -> Option<&[u8]> { core::mem::take(&mut self.b.dirty).then_some(&self.b.ram[..]) }
    fn restore(&mut self, data: &[u8]) {
        let n = data.len().min(self.b.ram.len());
        self.b.ram[..n].copy_from_slice(&data[..n]);
    }
}
