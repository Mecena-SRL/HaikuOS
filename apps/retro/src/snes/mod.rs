//! Super Nintendo: 65C816, grafica, processore del suono con il suo sintetizzatore, DMA.
//! Solo cartucce senza chip aggiuntivi (niente SuperFX, SA-1, DSP-1). NTSC.
pub mod cpu;
pub mod dsp;
pub mod ppu;
pub mod spc;

use crate::{Console, A, B, DOWN, HZ, L, LEFT, R, RIGHT, SELECT, START, UP, X, Y};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

const LINES: u32 = 262;
const LINE: u32 = 1364;

/// Come il processore del suono riceve il programma all'accensione. Al posto del ROM di
/// avvio di Nintendo, il protocollo è fatto qui.
#[derive(Clone, Copy, PartialEq)]
enum Boot {
    /// Aspetta il primo comando (0xCC).
    Wait,
    /// Riceve byte: indirizzo e indice atteso.
    Load(u16, u8),
    Run,
}

/// Processore del suono, la sua memoria e le porte verso il 65816.
struct Apu {
    ram: Box<[u8; 0x1_0000]>,
    dsp: dsp::Dsp,
    /// Porte scritte dal 65816 e dallo SPC700.
    from_cpu: [u8; 4],
    to_cpu: [u8; 4],
    control: u8,
    dsp_at: u8,
    target: [u8; 3],
    stage: [u8; 3],
    out: [u8; 3],
    prescale: [u32; 3],
}

impl Apu {
    fn tick(&mut self, cycles: u32) {
        for i in 0..3 {
            let div = if i == 2 { 16 } else { 128 };
            self.prescale[i] += cycles;
            while self.prescale[i] >= div {
                self.prescale[i] -= div;
                if self.control & (1 << i) != 0 {
                    self.stage[i] = self.stage[i].wrapping_add(1);
                    if self.stage[i] == self.target[i] {
                        self.stage[i] = 0;
                        self.out[i] = (self.out[i] + 1) & 15;
                    }
                }
            }
        }
    }
}

impl spc::Bus for Apu {
    fn read(&mut self, a: u16) -> u8 {
        match a {
            0xf2 => self.dsp_at,
            0xf3 => self.dsp.read(self.dsp_at),
            0xf4..=0xf7 => self.from_cpu[a as usize - 0xf4],
            0xfd..=0xff => core::mem::take(&mut self.out[a as usize - 0xfd]),
            0xf0 | 0xf1 | 0xfa..=0xfc => 0,
            _ => self.ram[a as usize],
        }
    }
    fn write(&mut self, a: u16, v: u8) {
        match a {
            0xf1 => {
                for i in 0..3 {
                    if v & (1 << i) != 0 && self.control & (1 << i) == 0 {
                        (self.stage[i], self.out[i]) = (0, 0);
                    }
                }
                if v & 0x10 != 0 {
                    self.from_cpu[..2].fill(0);
                }
                if v & 0x20 != 0 {
                    self.from_cpu[2..].fill(0);
                }
                self.control = v;
            }
            0xf2 => self.dsp_at = v,
            0xf3 => self.dsp.write(self.dsp_at, v),
            0xf4..=0xf7 => self.to_cpu[a as usize - 0xf4] = v,
            0xfa..=0xfc => self.target[a as usize - 0xfa] = v,
            _ => {}
        }
        self.ram[a as usize] = v;
    }
}

struct Sound {
    cpu: spc::Cpu,
    apu: Apu,
    boot: Boot,
    /// Cicli dello SPC700 già fatti, in unità del clock principale.
    done: u64,
    /// Quando il 65816 ha scritto la porta 0 durante l'avvio: si guarda più tardi, così
    /// una scrittura a 16 bit ha già messo anche il dato nella porta 1.
    pending: Option<u64>,
}

impl Sound {
    /// Porta il suono al momento `now` (clock principale).
    fn run(&mut self, now: u64) {
        if self.pending.is_some_and(|t| now > t) {
            self.pending = None;
            self.boot_step();
        }
        // 1,024 MHz contro 21,477 MHz: circa un ciclo ogni 21 battiti.
        while self.done < now {
            if self.boot != Boot::Run {
                self.done = now;
                return;
            }
            let c = self.cpu.step(&mut self.apu);
            self.apu.tick(c);
            self.done += c as u64 * 21;
            // Il programma è tornato nel ROM di avvio: ne aspetta un altro.
            if self.cpu.pc >= 0xffc0 && self.apu.control & 0x80 != 0 {
                self.reboot();
            }
        }
    }

    fn reboot(&mut self) {
        self.boot = Boot::Wait;
        self.apu.to_cpu = [0xaa, 0xbb, 0, 0];
    }

    /// Il 65816 ha scritto la porta `p`.
    fn port(&mut self, p: usize, v: u8, now: u64) {
        self.apu.from_cpu[p] = v;
        if p == 0 && self.boot != Boot::Run {
            self.pending = Some(now);
        }
    }

    fn boot_step(&mut self) {
        let [v, more, lo, hi] = self.apu.from_cpu;
        let address = u16::from_le_bytes([lo, hi]);
        match self.boot {
            Boot::Load(at, next) if v == next => {
                self.apu.ram[at as usize] = more;
                self.apu.to_cpu[0] = v;
                self.boot = Boot::Load(at.wrapping_add(1), next.wrapping_add(1));
            }
            // Il primo comando è 0xCC; dopo, un salto dell'indice apre un altro blocco.
            Boot::Wait if v != 0xcc => {}
            Boot::Load(_, next) if v.wrapping_sub(next) >= 0x80 => {}
            _ => {
                self.apu.to_cpu[0] = v;
                if more != 0 {
                    self.boot = Boot::Load(address, 0);
                } else {
                    self.boot = Boot::Run;
                    self.cpu = spc::Cpu { pc: address, sp: 0xef, ..Default::default() };
                    self.apu.control &= 0x7f;
                }
            }
        }
    }
}

struct Bus {
    rom: Vec<u8>,
    hirom: bool,
    sram: Box<[u8]>,
    dirty: bool,
    wram: Box<[u8]>,
    wram_at: u32,
    ppu: ppu::Ppu,
    sound: Sound,
    /// Registri 0x4200-0x420D.
    io: [u8; 14],
    dma: [[u8; 12]; 8],
    hdma_on: u8,
    hdma_do: u8,
    nmi_flag: bool,
    irq_flag: bool,
    quotient: u16,
    product: u16,
    pad: u16,
    keys: u16,
    shift: u32,
    strobe: bool,
    /// Clock principale dall'accensione e posizione nella riga.
    now: u64,
    in_line: u32,
    vblank: bool,
}

/// Byte di ogni giro di DMA per gli otto modi.
const PATTERN: [&[u8]; 8] = [&[0], &[0, 1], &[0, 0], &[0, 0, 1, 1], &[0, 1, 2, 3], &[0, 1, 0, 1], &[0, 0], &[0, 0, 1, 1]];

impl Bus {
    /// Dove cade un indirizzo nella cartuccia: memoria di salvataggio o programma.
    fn cart(&self, bank: u8, a: u16) -> (bool, Option<usize>) {
        let b = (bank & 0x7f) as usize;
        if !self.sram.is_empty() {
            let at = if self.hirom {
                ((0x20..0x40).contains(&b) && (0x6000..0x8000).contains(&a)).then(|| (b & 0x1f) * 0x2000 + (a as usize - 0x6000))
            } else {
                ((0x70..0x7e).contains(&b) && a < 0x8000).then(|| (b - 0x70) * 0x8000 + a as usize)
            };
            if let Some(at) = at {
                return (true, Some(at % self.sram.len()));
            }
        }
        let at = if self.hirom {
            (b >= 0x40 || a >= 0x8000).then(|| (b & 0x3f) << 16 | a as usize)
        } else {
            (a >= 0x8000 || b >= 0x40).then(|| b << 15 | (a & 0x7fff) as usize)
        };
        (false, at.map(|at| at % self.rom.len()))
    }

    fn read_a(&mut self, addr: u32) -> u8 {
        let (bank, a) = ((addr >> 16) as u8, addr as u16);
        match (bank, a) {
            (0x7e | 0x7f, _) => self.wram[(addr & 0x1ffff) as usize],
            (0..=0x3f | 0x80..=0xbf, 0..=0x1fff) => self.wram[a as usize],
            (0..=0x3f | 0x80..=0xbf, 0x2100..=0x213f) => self.ppu.read(a as u8),
            (0..=0x3f | 0x80..=0xbf, 0x2140..=0x217f) => {
                self.sound.run(self.now);
                self.sound.apu.to_cpu[a as usize & 3]
            }
            (0..=0x3f | 0x80..=0xbf, 0x2180) => self.wram_port(None),
            (0..=0x3f | 0x80..=0xbf, 0x4016) => {
                let bit = self.shift >> 31;
                self.shift = self.shift << 1 | 1;
                bit as u8
            }
            (0..=0x3f | 0x80..=0xbf, 0x4210) => (core::mem::take(&mut self.nmi_flag) as u8) << 7 | 2,
            (0..=0x3f | 0x80..=0xbf, 0x4211) => (core::mem::take(&mut self.irq_flag) as u8) << 7,
            (0..=0x3f | 0x80..=0xbf, 0x4212) => (self.vblank as u8) << 7 | ((self.in_line > 1096) as u8) << 6,
            (0..=0x3f | 0x80..=0xbf, 0x4214..=0x4217) => {
                let w = if a < 0x4216 { self.quotient } else { self.product };
                w.to_le_bytes()[a as usize & 1]
            }
            (0..=0x3f | 0x80..=0xbf, 0x4218..=0x4219) => self.pad.to_le_bytes()[a as usize & 1],
            (0..=0x3f | 0x80..=0xbf, 0x4300..=0x437f) => self.dma[(a >> 4 & 7) as usize].get(a as usize & 15).copied().unwrap_or(0),
            _ => match self.cart(bank, a) {
                (true, Some(at)) => self.sram[at],
                (false, Some(at)) => self.rom[at],
                _ => 0,
            },
        }
    }

    fn wram_port(&mut self, write: Option<u8>) -> u8 {
        let at = self.wram_at as usize & 0x1ffff;
        self.wram_at = (self.wram_at + 1) & 0x1ffff;
        if let Some(v) = write {
            self.wram[at] = v;
        }
        self.wram[at]
    }

    fn write_b(&mut self, r: u8, v: u8) {
        match r {
            0..=0x3f => self.ppu.write(r, v),
            0x40..=0x7f => {
                self.sound.run(self.now);
                self.sound.port(r as usize & 3, v, self.now);
            }
            0x80 => {
                self.wram_port(Some(v));
            }
            0x81..=0x83 => {
                let k = 8 * (r as u32 - 0x81);
                self.wram_at = self.wram_at & !(0xff << k) | (v as u32) << k;
            }
            _ => {}
        }
    }

    fn write_a(&mut self, addr: u32, v: u8) {
        let (bank, a) = ((addr >> 16) as u8, addr as u16);
        match (bank, a) {
            (0x7e | 0x7f, _) => self.wram[(addr & 0x1ffff) as usize] = v,
            (0..=0x3f | 0x80..=0xbf, 0..=0x1fff) => self.wram[a as usize] = v,
            (0..=0x3f | 0x80..=0xbf, 0x2100..=0x21ff) => self.write_b(a as u8, v),
            (0..=0x3f | 0x80..=0xbf, 0x4016) => {
                if self.strobe && v & 1 == 0 {
                    self.shift = (self.keys_pad() as u32) << 16 | 0xffff;
                }
                self.strobe = v & 1 != 0;
            }
            (0..=0x3f | 0x80..=0xbf, 0x4200..=0x420d) => {
                let r = a as usize - 0x4200;
                self.io[r] = v;
                match r {
                    0 if v & 0x30 == 0 => self.irq_flag = false,
                    3 => self.product = self.io[2] as u16 * v as u16,
                    6 => {
                        let n = u16::from_le_bytes([self.io[4], self.io[5]]);
                        (self.quotient, self.product) = if v == 0 { (0xffff, n) } else { (n / v as u16, n % v as u16) };
                    }
                    11 => self.run_dma(v),
                    12 => self.hdma_on = v,
                    _ => {}
                }
            }
            (0..=0x3f | 0x80..=0xbf, 0x4300..=0x437f) => {
                if let Some(r) = self.dma[(a >> 4 & 7) as usize].get_mut(a as usize & 15) {
                    *r = v;
                }
            }
            _ => {
                if let (true, Some(at)) = self.cart(bank, a) {
                    self.sram[at] = v;
                    self.dirty = true;
                }
            }
        }
    }

    /// Un byte tra il bus A (memoria) e il bus B (0x21xx).
    fn transfer(&mut self, a: u32, b: u8, to_a: bool) {
        if to_a {
            let v = match b {
                0..=0x3f => self.ppu.read(b),
                0x80 => self.wram_port(None),
                _ => 0,
            };
            self.write_a(a, v);
        } else {
            let v = self.read_a(a);
            self.write_b(b, v);
        }
        self.now += 8;
    }

    fn run_dma(&mut self, channels: u8) {
        for c in 0..8 {
            if channels & (1 << c) == 0 {
                continue;
            }
            let [mode, port, lo, hi, bank, slo, shi, ..] = self.dma[c];
            let pattern = PATTERN[(mode & 7) as usize];
            let mut a = u16::from_le_bytes([lo, hi]);
            let count = match u16::from_le_bytes([slo, shi]) {
                0 => 0x10000,
                n => n as u32,
            };
            for i in 0..count {
                let b = port.wrapping_add(pattern[i as usize % pattern.len()]);
                self.transfer((bank as u32) << 16 | a as u32, b, mode & 0x80 != 0);
                match mode >> 3 & 3 {
                    0 => a = a.wrapping_add(1),
                    2 => a = a.wrapping_sub(1),
                    _ => {}
                }
            }
            [self.dma[c][2], self.dma[c][3]] = a.to_le_bytes();
            (self.dma[c][5], self.dma[c][6]) = (0, 0);
        }
    }

    /// Legge il prossimo byte della tabella HDMA del canale.
    fn table(&mut self, c: usize) -> u8 {
        let d = &self.dma[c];
        let (bank, at) = (d[4], u16::from_le_bytes([d[8], d[9]]));
        let v = self.read_a((bank as u32) << 16 | at as u32);
        [self.dma[c][8], self.dma[c][9]] = at.wrapping_add(1).to_le_bytes();
        v
    }

    /// Nuova voce della tabella: righe e, se indiretta, l'indirizzo dei dati.
    fn entry(&mut self, c: usize) {
        self.dma[c][10] = self.table(c);
        if self.dma[c][0] & 0x40 != 0 {
            self.dma[c][5] = self.table(c);
            self.dma[c][6] = self.table(c);
        }
        if self.dma[c][10] == 0 {
            self.hdma_on &= !(1 << c);
        }
    }

    fn hdma_start(&mut self) {
        self.hdma_on = self.io[12];
        self.hdma_do = 0xff;
        for c in 0..8 {
            if self.hdma_on & (1 << c) != 0 {
                (self.dma[c][8], self.dma[c][9]) = (self.dma[c][2], self.dma[c][3]);
                self.entry(c);
            }
        }
    }

    fn hdma_line(&mut self) {
        for c in 0..8 {
            if self.hdma_on & (1 << c) == 0 {
                continue;
            }
            if self.hdma_do & (1 << c) != 0 {
                let mode = self.dma[c][0];
                let indirect = mode & 0x40 != 0;
                for &off in PATTERN[(mode & 7) as usize] {
                    let d = self.dma[c];
                    let (bank, lo, hi) = if indirect { (d[7], 5, 6) } else { (d[4], 8, 9) };
                    let at = u16::from_le_bytes([d[lo], d[hi]]);
                    self.transfer((bank as u32) << 16 | at as u32, d[1].wrapping_add(off), mode & 0x80 != 0);
                    [self.dma[c][lo], self.dma[c][hi]] = at.wrapping_add(1).to_le_bytes();
                }
            }
            let n = self.dma[c][10].wrapping_sub(1);
            self.dma[c][10] = n;
            self.hdma_do = self.hdma_do & !(1 << c) | (n >> 7) << c;
            if n & 0x7f == 0 {
                self.entry(c);
                self.hdma_do |= 1 << c;
            }
        }
    }

    /// I tasti nell'ordine del controller: B Y Select Start frecce A X L R.
    fn keys_pad(&self) -> u16 {
        [B, Y, SELECT, START, UP, DOWN, LEFT, RIGHT, A, X, L, R]
            .iter()
            .enumerate()
            .fold(0, |p, (i, &k)| p | ((self.keys & k != 0) as u16) << (15 - i))
    }
}

impl cpu::Bus for Bus {
    fn read(&mut self, a: u32) -> u8 {
        self.read_a(a)
    }
    fn write(&mut self, a: u32, v: u8) {
        self.write_a(a, v)
    }
}

/// Quanto l'intestazione a `at` sembra vera.
fn score(rom: &[u8], at: usize, hirom: bool) -> i32 {
    let Some(h) = rom.get(at..at + 0x40) else { return -100 };
    let mut s = 0;
    if u16::from_le_bytes([h[0x1c], h[0x1d]]) ^ u16::from_le_bytes([h[0x1e], h[0x1f]]) == 0xffff {
        s += 4;
    }
    if h[0x15] & 1 == hirom as u8 && h[0x15] & 0xe0 == 0x20 {
        s += 3;
    }
    if u16::from_le_bytes([h[0x3c], h[0x3d]]) >= 0x8000 {
        s += 2;
    }
    s + h[..21].iter().all(|c| (0x20..0x7f).contains(c)) as i32
}

pub struct Snes {
    cpu: cpu::Cpu,
    bus: Box<Bus>,
    audio: Vec<i16>,
    over: u32,
    frac: u32,
}

impl Snes {
    pub fn new(mut rom: Vec<u8>) -> Result<Snes, &'static str> {
        // Alcuni file hanno 512 byte in testa messi dal copiatore.
        if rom.len() % 1024 == 512 {
            rom.drain(..512);
        }
        let (lo, hi) = (score(&rom, 0x7fc0, false), score(&rom, 0xffc0, true));
        let hirom = hi > lo;
        let head = if hirom { 0xffc0 } else { 0x7fc0 };
        let Some(h) = rom.get(head..head + 0x40) else { return Err("non è una cartuccia SNES") };
        // Il tipo di cartuccia oltre 2 indica un chip che non abbiamo.
        if h[0x16] > 2 && h[0x16] != 0xff && lo.max(hi) >= 4 {
            return Err("cartuccia con un chip aggiuntivo non supportato");
        }
        let sram = match h[0x18] {
            n @ 1..=7 => 1024usize << n,
            _ => 0,
        };
        let mut bus = Box::new(Bus {
            hirom,
            sram: vec![0; sram].into_boxed_slice(),
            rom,
            dirty: false,
            wram: vec![0; 0x2_0000].into_boxed_slice(),
            wram_at: 0,
            ppu: ppu::Ppu::default(),
            sound: Sound {
                cpu: spc::Cpu::default(),
                apu: Apu {
                    ram: vec![0; 0x1_0000].into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!()),
                    dsp: dsp::Dsp::default(),
                    from_cpu: [0; 4],
                    to_cpu: [0; 4],
                    control: 0x80,
                    dsp_at: 0,
                    target: [0; 3],
                    stage: [0; 3],
                    out: [0; 3],
                    prescale: [0; 3],
                },
                boot: Boot::Wait,
                done: 0,
                pending: None,
            },
            io: [0; 14],
            dma: [[0xff; 12]; 8],
            hdma_on: 0,
            hdma_do: 0,
            nmi_flag: false,
            irq_flag: false,
            quotient: 0,
            product: 0,
            pad: 0,
            keys: 0,
            shift: 0,
            strobe: false,
            now: 0,
            in_line: 0,
            vblank: false,
        });
        bus.sound.reboot();
        let mut cpu = cpu::Cpu::default();
        cpu.reset(&mut *bus);
        Ok(Snes { cpu, bus, audio: Vec::new(), over: 0, frac: 0 })
    }
}

impl Console for Snes {
    fn name(&self) -> &'static str {
        "Super Nintendo"
    }
    fn frame_us(&self) -> u32 {
        16_639
    }

    fn frame(&mut self, keys: u16) {
        let b = &mut *self.bus;
        b.keys = keys;
        for line in 0..LINES {
            b.ppu.vcount = line as u16;
            if line == 0 {
                b.vblank = false;
                b.nmi_flag = false;
                b.hdma_start();
            }
            if line == 225 {
                b.vblank = true;
                b.nmi_flag = true;
                if b.io[0] & 1 != 0 {
                    b.pad = b.keys_pad();
                }
                if b.io[0] & 0x80 != 0 {
                    self.cpu.nmi(b);
                }
            }
            b.ppu.draw(line as usize);
            let mode = b.io[0] >> 4 & 3;
            let vtime = u16::from_le_bytes([b.io[9], b.io[10]]) as u32 & 511;
            let htime = u16::from_le_bytes([b.io[7], b.io[8]]) as u32 & 511;
            let mut irq_at = match mode {
                1 => Some(htime * 4),
                2 if line == vtime => Some(0),
                3 if line == vtime => Some(htime * 4),
                _ => None,
            };
            let start = b.now;
            let mut c = self.over;
            let mut hdma = line <= 224;
            while c < LINE {
                b.in_line = c;
                b.ppu.hcount = (c / 4) as u16;
                if irq_at.is_some_and(|at| c >= at) {
                    irq_at = None;
                    b.irq_flag = true;
                }
                if hdma && c >= 1096 {
                    hdma = false;
                    b.hdma_line();
                }
                if b.irq_flag {
                    self.cpu.irq(b);
                }
                let before = b.now;
                let spent = self.cpu.step(b);
                // Il DMA ha già mandato avanti il tempo.
                c += spent + (b.now - before) as u32;
                b.now += spent as u64;
            }
            self.over = c - LINE;
            b.now = b.now.max(start + LINE as u64);
            b.sound.run(b.now);
            self.frac += HZ;
            while self.frac >= 60 * LINES {
                self.frac -= 60 * LINES;
                let s = b.sound.apu.dsp.sample(&b.sound.apu.ram);
                self.audio.push(s.clamp(-32768, 32767) as i16);
            }
        }
    }

    fn video(&self) -> (usize, usize, &[u32]) {
        (256, 224, &self.bus.ppu.screen)
    }
    fn audio(&mut self) -> &mut Vec<i16> {
        &mut self.audio
    }
    fn save(&mut self) -> Option<&[u8]> {
        core::mem::take(&mut self.bus.dirty).then(|| &*self.bus.sram)
    }
    fn restore(&mut self, data: &[u8]) {
        let n = data.len().min(self.bus.sram.len());
        self.bus.sram[..n].copy_from_slice(&data[..n]);
    }
}
