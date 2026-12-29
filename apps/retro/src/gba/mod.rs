//! Game Boy Advance: memoria, registri, DMA, timer, interruzioni e il giro di un fotogramma.
mod bios;
mod ppu;
mod save;

use crate::{psg::Psg, Console, HZ};
use a32::{Cpu, SVC, SYS};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

const W: usize = 240;
const H: usize = 160;
const CLOCK: u64 = 16_777_216;
const LINE: u64 = 1232;
const HDRAW: u64 = 960;

// Registri (indirizzo - 0x0400_0000).
const DISPSTAT: usize = 0x004;
const VCOUNT: usize = 0x006;
const KEYINPUT: usize = 0x130;
const KEYCNT: usize = 0x132;
const IE: usize = 0x200;
const IF: usize = 0x202;
const IME: usize = 0x208;

#[derive(Default, Clone, Copy)]
struct Timer {
    reload: u16,
    count: u16,
    ctrl: u16,
    /// Quando il conto valeva `count` (solo per quelli che contano il tempo).
    since: u64,
}

impl Timer {
    fn on(&self) -> bool { self.ctrl & 0x80 != 0 }
    fn cascade(&self) -> bool { self.ctrl & 4 != 0 }
    fn shift(&self) -> u32 { [0, 6, 8, 10][(self.ctrl & 3) as usize] }
    fn read(&self, now: u64) -> u16 {
        if self.on() && !self.cascade() { self.count.wrapping_add((now.saturating_sub(self.since) >> self.shift()) as u16) } else { self.count }
    }
    fn next(&self) -> u64 {
        if self.on() && !self.cascade() { self.since + ((0x1_0000 - self.count as u64) << self.shift()) } else { u64::MAX }
    }
}

#[derive(Default, Clone, Copy)]
struct Dma {
    src: u32,
    dst: u32,
    n: u32,
    ctrl: u16,
}

struct Mem {
    rom: Vec<u8>,
    bios: Box<[u8]>,
    ewram: Box<[u8]>,
    iwram: Box<[u8]>,
    pal: Box<[u8]>,
    vram: Box<[u8]>,
    oam: Box<[u8]>,
    io: [u16; 0x200],
    now: u64,
    halted: bool,
    irq_line: bool,
    /// Qualcosa è cambiato nei tempi (timer, DMA): il giro deve rifare i conti.
    again: bool,
    timers: [Timer; 4],
    dma: [Dma; 4],
    save: save::Save,
    psg: Psg,
    fifo: [VecDeque<i8>; 2],
    direct: [i8; 2],
    audio: Vec<i16>,
    /// Punti di partenza degli sfondi ruotati (BG2 e BG3, x e y), a 8 bit di frazione.
    affine: [[i32; 2]; 2],
}

fn get16(m: &[u8], a: usize) -> u16 { u16::from_le_bytes([m[a], m[a + 1]]) }
fn get32(m: &[u8], a: usize) -> u32 { u32::from_le_bytes([m[a], m[a + 1], m[a + 2], m[a + 3]]) }

/// La VRAM è di 96 KB dentro finestre di 128: gli ultimi 32 si ripetono.
fn vram_at(a: u32) -> usize {
    let a = a as usize & 0x1_ffff;
    if a >= 0x1_8000 { a - 0x8000 } else { a }
}

impl Mem {
    fn reg(&self, a: usize) -> u16 { self.io[a / 2] }

    fn irq_check(&mut self) {
        let pend = self.reg(IE) & self.reg(IF) != 0;
        self.irq_line = pend && self.reg(IME) & 1 != 0;
        if pend { self.halted = false; }
    }
    fn raise(&mut self, bit: u32) {
        self.io[IF / 2] |= 1 << bit;
        self.irq_check();
    }

    fn rom8(&self, a: u32) -> u8 {
        let i = a as usize & 0x1ff_ffff;
        // Oltre la fine il bus ripete l'indirizzo.
        self.rom.get(i).copied().unwrap_or((i >> 1 >> (8 * (i & 1))) as u8)
    }

    fn io_read(&mut self, a: usize) -> u16 {
        match a {
            0x060..=0x0a7 => {
                let lo = psg_reg(a).map_or(0, |r| self.psg.read(r));
                let hi = psg_reg(a + 1).map_or(0, |r| self.psg.read(r));
                if psg_reg(a).is_some() || psg_reg(a + 1).is_some() { u16::from_le_bytes([lo, hi]) } else { self.reg(a) }
            }
            0x100..=0x10e => {
                let t = &self.timers[(a - 0x100) / 4];
                if a & 2 == 0 { t.read(self.now) } else { t.ctrl }
            }
            0x400.. => 0,
            _ => self.reg(a),
        }
    }

    fn io_write(&mut self, a: usize, v: u16, mask: u16) {
        if a >= 0x400 { return; }
        let old = self.io_read(a);
        let v = old & !mask | v & mask;
        match a {
            DISPSTAT => self.io[a / 2] = self.io[a / 2] & 7 | v & !7,
            VCOUNT | KEYINPUT => {}
            IF => {
                self.io[IF / 2] &= !(v & mask);
                self.irq_check();
            }
            IE | IME => {
                self.io[a / 2] = v;
                self.irq_check();
            }
            0x028..=0x02e | 0x038..=0x03e => {
                self.io[a / 2] = v;
                // Scrivere il punto di partenza lo ricarica subito.
                let bg = (a - 0x028) / 0x10;
                let y = (a >> 2) & 1;
                let b = 0x028 + bg * 0x10 + y * 4;
                let raw = self.io[b / 2] as u32 | (self.io[b / 2 + 1] as u32) << 16;
                self.affine[bg][y] = (raw << 4) as i32 >> 4;
            }
            0x060..=0x09f => {
                if a == 0x082 {
                    if v & 0x0800 != 0 { self.fifo[0].clear(); }
                    if v & 0x8000 != 0 { self.fifo[1].clear(); }
                }
                self.io[a / 2] = v;
                for i in 0..2 {
                    if mask >> (8 * i) & 0xff != 0 {
                        if let Some(r) = psg_reg(a + i) { self.psg.write(r, (v >> (8 * i)) as u8); }
                    }
                }
            }
            0x0a0..=0x0a6 => {
                let f = &mut self.fifo[(a - 0xa0) / 4];
                for i in 0..2 {
                    if mask >> (8 * i) & 0xff != 0 && f.len() < 32 { f.push_back((v >> (8 * i)) as i8); }
                }
            }
            0x0ba | 0x0c6 | 0x0d2 | 0x0de => {
                let i = (a - 0xba) / 12;
                let was = self.dma[i].ctrl;
                self.dma[i].ctrl = v;
                self.io[a / 2] = v;
                if v & 0x8000 != 0 && was & 0x8000 == 0 {
                    let b = 0xb0 + i * 12;
                    let w = |m: &Mem, o: usize| m.reg(b + o) as u32 | (m.reg(b + o + 2) as u32) << 16;
                    let max = if i == 3 { 0x1_0000 } else { 0x4000 };
                    let n = self.reg(b + 8) as u32 & (max - 1);
                    self.dma[i] = Dma { src: w(self, 0) & 0x0fff_ffff, dst: w(self, 4) & 0x0fff_ffff, n: if n == 0 { max } else { n }, ctrl: v };
                    if v & 0x3000 == 0 { self.run_dma(i); }
                }
            }
            0x100..=0x10e => {
                let i = (a - 0x100) / 4;
                let now = self.now;
                let t = &mut self.timers[i];
                if a & 2 == 0 {
                    // La lettura dà il conto, la scrittura il valore da cui ripartire.
                    t.reload = t.reload & !mask | v & mask;
                } else {
                    let was = t.on();
                    t.count = t.read(now);
                    t.since = now;
                    t.ctrl = v;
                    if t.on() && !was { t.count = t.reload; }
                    self.again = true;
                }
            }
            0x300 => {
                if mask & 0xff00 != 0 { self.halted = true; }
            }
            _ => self.io[a / 2] = v,
        }
    }

    fn run_dma(&mut self, i: usize) {
        let mut d = self.dma[i];
        let timing = d.ctrl >> 12 & 3;
        let fifo = timing == 3 && (i == 1 || i == 2);
        let word = fifo || d.ctrl & 0x400 != 0;
        let size: u32 = if word { 4 } else { 2 };
        let n = if fifo { 4 } else { d.n };
        let step = |mode: u16| match mode { 1 => size.wrapping_neg(), 2 => 0, _ => size };
        let ss = step(d.ctrl >> 7 & 3);
        let ds = if fifo { 0 } else { step(d.ctrl >> 5 & 3) };
        if d.dst >> 24 == 0x0d || d.src >> 24 == 0x0d { self.save.eeprom_width(n); }
        let dst0 = d.dst;
        for _ in 0..n {
            if word {
                let v = a32::Bus::read32(self, d.src & !3);
                a32::Bus::write32(self, d.dst & !3, v);
            } else {
                let v = a32::Bus::read16(self, d.src & !1);
                a32::Bus::write16(self, d.dst & !1, v);
            }
            d.src = d.src.wrapping_add(ss);
            d.dst = d.dst.wrapping_add(ds);
        }
        if d.ctrl >> 5 & 3 == 3 { d.dst = dst0; }
        if d.ctrl & 0x4000 != 0 { self.raise(8 + i as u32); }
        if d.ctrl & 0x200 == 0 || timing == 0 {
            d.ctrl &= !0x8000;
            self.io[(0xba + i * 12) / 2] = d.ctrl;
        }
        // Il programma può aver riscritto il registro durante il trasferimento.
        if self.dma[i].ctrl & 0x8000 != 0 { self.dma[i] = d; }
    }

    fn dma_when(&mut self, timing: u16) {
        for i in 0..4 {
            if self.dma[i].ctrl & 0x8000 != 0 && self.dma[i].ctrl >> 12 & 3 == timing { self.run_dma(i); }
        }
    }

    fn overflow(&mut self, i: usize) {
        let t = &mut self.timers[i];
        t.since = t.next().min(self.now);
        t.count = t.reload;
        if t.ctrl & 0x40 != 0 { self.raise(3 + i as u32); }
        let h = self.reg(0x082);
        for f in 0..2 {
            if i < 2 && (h >> (10 + 4 * f) & 1) as usize == i {
                if let Some(s) = self.fifo[f].pop_front() { self.direct[f] = s; }
                if self.fifo[f].len() <= 16 {
                    let at = 0x0400_00a0 + 4 * f as u32;
                    for d in 1..3 {
                        if self.dma[d].ctrl & 0xb000 == 0xb000 && self.dma[d].dst == at { self.run_dma(d); }
                    }
                }
            }
        }
        if i < 3 && self.timers[i + 1].on() && self.timers[i + 1].cascade() {
            let n = &mut self.timers[i + 1];
            n.count = n.count.wrapping_add(1);
            if n.count == 0 { self.overflow(i + 1); }
        }
    }

    fn sample(&mut self) {
        let h = self.reg(0x082);
        let mut out = self.psg.sample() * [1, 2, 4, 4][(h & 3) as usize] / 4;
        for f in 0..2 {
            let lati = (h >> (8 + 4 * f) & 1) + (h >> (9 + 4 * f) & 1);
            out += self.direct[f] as i32 * lati as i32 * if h & (4 << f) != 0 { 2 } else { 1 };
        }
        // Se nessuno prende il suono non si accumula senza fine.
        if self.audio.len() < HZ as usize { self.audio.push((out * 24).clamp(-32768, 32767) as i16); }
    }

    /// Cicli in più di un accesso ai dati.
    fn wait(&mut self, a: u32) {
        self.now += match a >> 24 { 2 => 3, 8..=15 => 3, _ => 1 };
    }
}

/// Il registro del Game Boy che sta al byte `a` dei registri del suono.
fn psg_reg(a: usize) -> Option<u8> {
    const MAP: [(usize, u8); 21] = [(0x60, 0x10), (0x62, 0x11), (0x63, 0x12), (0x64, 0x13), (0x65, 0x14), (0x68, 0x16), (0x69, 0x17),
        (0x6c, 0x18), (0x6d, 0x19), (0x70, 0x1a), (0x72, 0x1b), (0x73, 0x1c), (0x74, 0x1d), (0x75, 0x1e), (0x78, 0x20), (0x79, 0x21),
        (0x7c, 0x22), (0x7d, 0x23), (0x80, 0x24), (0x81, 0x25), (0x84, 0x26)];
    if (0x90..0xa0).contains(&a) { return Some(0x30 + (a - 0x90) as u8); }
    MAP.iter().find(|m| m.0 == a).map(|m| m.1)
}

impl a32::Bus for Mem {
    fn fetch16(&mut self, a: u32) -> u16 {
        match a >> 24 {
            8..=13 => { self.now += 2; let i = a as usize & 0x1ff_ffff; if i + 1 < self.rom.len() { get16(&self.rom, i) } else { 0 } }
            3 => { self.now += 1; get16(&self.iwram, a as usize & 0x7fff) }
            2 => { self.now += 3; get16(&self.ewram, a as usize & 0x3_ffff) }
            _ => { self.now += 1; let t = self.now; let v = self.read16(a); self.now = t; v }
        }
    }
    fn fetch32(&mut self, a: u32) -> u32 {
        match a >> 24 {
            8..=13 => { self.now += 4; let i = a as usize & 0x1ff_ffff; if i + 3 < self.rom.len() { get32(&self.rom, i) } else { 0 } }
            3 => { self.now += 1; get32(&self.iwram, a as usize & 0x7fff) }
            2 => { self.now += 6; get32(&self.ewram, a as usize & 0x3_ffff) }
            _ => { self.now += 1; let t = self.now; let v = self.read32(a); self.now = t; v }
        }
    }
    fn read8(&mut self, a: u32) -> u8 {
        self.wait(a);
        match a >> 24 {
            0 => self.bios.get(a as usize).copied().unwrap_or(0),
            2 => self.ewram[a as usize & 0x3_ffff],
            3 => self.iwram[a as usize & 0x7fff],
            4 => (self.io_read(a as usize & 0x00ff_fffe) >> (8 * (a & 1))) as u8,
            5 => self.pal[a as usize & 0x3ff],
            6 => self.vram[vram_at(a)],
            7 => self.oam[a as usize & 0x3ff],
            8..=13 => self.rom8(a),
            14 | 15 => self.save.read(a),
            _ => 0,
        }
    }
    fn read16(&mut self, a: u32) -> u16 {
        match a >> 24 {
            4 => { self.wait(a); self.io_read(a as usize & 0x00ff_fffe) }
            13 if self.save.is_eeprom() => self.save.eeprom_read(),
            14 | 15 => self.read8(a) as u16 * 0x0101,
            _ => u16::from_le_bytes([self.read8(a), self.read8(a + 1)]),
        }
    }
    fn read32(&mut self, a: u32) -> u32 {
        match a >> 24 {
            14 | 15 => self.read8(a) as u32 * 0x0101_0101,
            _ => self.read16(a) as u32 | (self.read16(a + 2) as u32) << 16,
        }
    }
    fn write8(&mut self, a: u32, v: u8) {
        self.wait(a);
        match a >> 24 {
            2 => self.ewram[a as usize & 0x3_ffff] = v,
            3 => self.iwram[a as usize & 0x7fff] = v,
            4 => self.io_write(a as usize & 0x00ff_fffe, (v as u16) << (8 * (a & 1)), 0xff << (8 * (a & 1))),
            // Scrivere un byte in palette o nella grafica ne scrive due uguali; in OAM e nelle figure, niente.
            5 => { let i = a as usize & 0x3fe; self.pal[i] = v; self.pal[i + 1] = v; }
            6 => {
                let i = vram_at(a) & !1;
                let limit = if self.io[0] & 7 >= 3 { 0x1_4000 } else { 0x1_0000 };
                if i < limit { self.vram[i] = v; self.vram[i + 1] = v; }
            }
            14 | 15 => self.save.write(a, v),
            _ => {}
        }
    }
    fn write16(&mut self, a: u32, v: u16) {
        let b = v.to_le_bytes();
        self.wait(a);
        match a >> 24 {
            2 => self.ewram[a as usize & 0x3_fffe..][..2].copy_from_slice(&b),
            3 => self.iwram[a as usize & 0x7ffe..][..2].copy_from_slice(&b),
            4 => self.io_write(a as usize & 0x00ff_fffe, v, 0xffff),
            5 => self.pal[a as usize & 0x3fe..][..2].copy_from_slice(&b),
            6 => { let i = vram_at(a) & !1; self.vram[i..i + 2].copy_from_slice(&b); }
            7 => self.oam[a as usize & 0x3fe..][..2].copy_from_slice(&b),
            13 if self.save.is_eeprom() => self.save.eeprom_write(v),
            14 | 15 => self.save.write(a, v.rotate_right(8 * (a & 1)) as u8),
            _ => {}
        }
    }
    fn write32(&mut self, a: u32, v: u32) {
        if a >> 24 >= 14 { return self.save.write(a, v.rotate_right(8 * (a & 3)) as u8); }
        let a = a & !3;
        self.write16(a, v as u16);
        self.write16(a.wrapping_add(2), (v >> 16) as u16);
    }
}

pub struct Gba {
    cpu: Cpu,
    mem: Mem,
    screen: Vec<u32>,
    line: u32,
    /// Inizio della riga in corso, e se il suo tratto disegnato è già passato.
    line_at: u64,
    hblank: bool,
    /// Prossimo campione di suono, in cicli * HZ.
    sample_at: u64,
    /// `IntrWait` in attesa.
    waiting: bool,
}

/// Il nostro gestore delle interruzioni, al posto di quello del BIOS: chiama la funzione che il gioco
/// lascia in `0x03007FFC`.
const IRQ_STUB: [u32; 6] = [0xe92d500f, 0xe3a00301, 0xe28fe000, 0xe510f004, 0xe8bd500f, 0xe25ef004];

impl Gba {
    pub fn new(rom: Vec<u8>) -> Gba {
        let mut bios = vec![0u8; 0x4000].into_boxed_slice();
        bios[0x18..0x1c].copy_from_slice(&0xea00_0042u32.to_le_bytes()); // b 0x128
        for (i, w) in IRQ_STUB.iter().enumerate() {
            bios[0x128 + 4 * i..][..4].copy_from_slice(&w.to_le_bytes());
        }
        let save = save::Save::detect(&rom);
        let zero = |n: usize| vec![0u8; n].into_boxed_slice();
        let mut mem = Mem {
            rom, bios, ewram: zero(0x4_0000), iwram: zero(0x8000), pal: zero(0x400), vram: zero(0x1_8000), oam: zero(0x400),
            io: [0; 0x200], now: 0, halted: false, irq_line: false, again: false, timers: Default::default(), dma: Default::default(),
            save, psg: Psg::default(), fifo: Default::default(), direct: [0; 2], audio: Vec::new(), affine: [[0; 2]; 2],
        };
        mem.io[KEYINPUT / 2] = 0x3ff;
        mem.io[0x088 / 2] = 0x200;
        mem.io[0] = 0x80;
        for r in [0x20, 0x26, 0x30, 0x36] { mem.io[r / 2] = 0x100; }
        // Lo stato che il BIOS lascia al gioco.
        let mut cpu = Cpu::default();
        cpu.set_sp(SVC, 0x0300_7fe0);
        cpu.set_sp(a32::IRQ, 0x0300_7fa0);
        cpu.set_sp(SYS, 0x0300_7f00);
        cpu.r[15] = 0x0800_0000;
        Gba { cpu, mem, screen: vec![0xff00_0000; W * H], line: 0, line_at: 0, hblank: false, sample_at: 0, waiting: false }
    }

    /// Un tratto di schermo: fa finire il pezzo disegnato o la riga.
    fn video_event(&mut self) -> bool {
        let m = &mut self.mem;
        if !self.hblank {
            self.hblank = true;
            m.io[DISPSTAT / 2] |= 2;
            if m.reg(DISPSTAT) & 0x10 != 0 { m.raise(1); }
            if (self.line as usize) < H {
                ppu::line(m, self.line as usize, &mut self.screen[self.line as usize * W..][..W]);
                for bg in 0..2 {
                    for y in 0..2 {
                        m.affine[bg][y] += m.reg(0x022 + bg * 0x10 + y * 4) as i16 as i32;
                    }
                }
                m.dma_when(2);
            }
            return false;
        }
        self.hblank = false;
        self.line_at += LINE;
        self.line = (self.line + 1) % 228;
        m.io[VCOUNT / 2] = self.line as u16;
        let mut st = m.reg(DISPSTAT) & !7;
        if (160..227).contains(&self.line) { st |= 1; }
        if self.line == (st >> 8) as u32 {
            st |= 4;
            if st & 0x20 != 0 { m.raise(2); }
        }
        m.io[DISPSTAT / 2] = st;
        if self.line == H as u32 {
            if st & 8 != 0 { m.raise(0); }
            for bg in 0..2 {
                for y in 0..2 {
                    let a = 0x028 + bg * 0x10 + y * 4;
                    let raw = m.reg(a) as u32 | (m.reg(a + 2) as u32) << 16;
                    m.affine[bg][y] = (raw << 4) as i32 >> 4;
                }
            }
            m.dma_when(1);
            return true;
        }
        false
    }

    fn run_frame(&mut self) {
        loop {
            let line = self.line_at + if self.hblank { LINE } else { HDRAW };
            let sample = self.sample_at / HZ as u64;
            let next = self.mem.timers.iter().map(Timer::next).fold(line.min(sample), u64::min);
            self.mem.again = false;
            while self.mem.now < next && !self.mem.again {
                if self.mem.irq_line && self.cpu.irq() { self.mem.halted = false; }
                if self.mem.halted { self.mem.now = next; break; }
                if let Some(n) = self.cpu.step(&mut self.mem) { self.swi(n); }
            }
            let now = self.mem.now;
            for i in 0..4 {
                while self.mem.timers[i].next() <= now { self.mem.overflow(i); }
            }
            while self.sample_at / HZ as u64 <= now {
                self.mem.sample();
                self.sample_at += CLOCK;
            }
            let mut fine = false;
            while now >= self.line_at + if self.hblank { LINE } else { HDRAW } { fine |= self.video_event(); }
            if fine { return; }
        }
    }
}

impl Console for Gba {
    fn name(&self) -> &'static str { "Game Boy Advance" }
    fn frame_us(&self) -> u32 { 16_743 }
    fn frame(&mut self, keys: u16) {
        let m = &mut self.mem;
        m.io[KEYINPUT / 2] = !keys & 0x3ff;
        let c = m.reg(KEYCNT);
        if c & 0x4000 != 0 && if c & 0x8000 != 0 { keys & c & 0x3ff == c & 0x3ff } else { keys & c != 0 } { m.raise(12); }
        self.run_frame();
    }
    fn video(&self) -> (usize, usize, &[u32]) { (W, H, &self.screen) }
    fn audio(&mut self) -> &mut Vec<i16> { &mut self.mem.audio }
    fn save(&mut self) -> Option<&[u8]> { self.mem.save.changed() }
    fn restore(&mut self, data: &[u8]) { self.mem.save.restore(data) }
}
