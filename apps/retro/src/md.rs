//! Sega Mega Drive: 68000, Z80 per il suono, video (VDP), `ym2612` e `sn76489`.
//! La macchina è americana (NTSC), con un controller a tre tasti.
use crate::{m68k, sn76489::Sn, ym2612::Ym, z80, Console, A, B, DOWN, HZ, L, LEFT, RIGHT, SELECT, START, UP};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

const LINES: u32 = 262;

struct Vdp {
    reg: [u8; 24],
    vram: Box<[u8]>,
    cram: [u16; 64],
    vsram: [u16; 40],
    addr: u16,
    code: u8,
    first: bool,
    /// Riempimento DMA in attesa del dato.
    fill: bool,
    status: u16,
    line: u32,
    hint: bool,
    screen: Vec<u32>,
    width: usize,
}

struct Bus {
    rom: Vec<u8>,
    ram: Box<[u8]>,
    sram: Box<[u8]>,
    sram_at: u32,
    sram_on: bool,
    dirty: bool,
    zram: Box<[u8]>,
    vdp: Vdp,
    ym: Ym,
    sn: Sn,
    /// Il 68000 ha preso il bus dello Z80; lo Z80 è tenuto in reset.
    busreq: bool,
    zreset: bool,
    bank: u32,
    pad_data: [u8; 3],
    pad_ctrl: [u8; 3],
    keys: u16,
    cycles_line: u32,
}

impl Vdp {
    fn word(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.vram[at & 0xffff], self.vram[(at + 1) & 0xffff]])
    }

    fn put(&mut self, v: u16) {
        let a = self.addr as usize;
        match self.code & 15 {
            1 => {
                let [h, l] = if a & 1 != 0 { v.swap_bytes() } else { v }.to_be_bytes();
                self.vram[a & 0xfffe] = h;
                self.vram[a | 1] = l;
            }
            3 => self.cram[a >> 1 & 63] = v,
            5 => {
                if let Some(s) = self.vsram.get_mut(a >> 1 & 63) {
                    *s = v;
                }
            }
            _ => {}
        }
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
    }

    fn write_data(&mut self, v: u16) {
        self.first = false;
        self.put(v);
        if self.fill {
            self.fill = false;
            for _ in 0..self.dma_len() {
                if self.code & 15 == 1 {
                    self.vram[(self.addr ^ 1) as usize] = (v >> 8) as u8;
                    self.addr = self.addr.wrapping_add(self.reg[15] as u16);
                } else {
                    self.put(v);
                }
            }
            (self.reg[19], self.reg[20]) = (0, 0);
        }
    }

    fn read_data(&mut self) -> u16 {
        self.first = false;
        let a = self.addr as usize;
        let v = match self.code & 15 {
            0 => self.word(a & 0xfffe),
            4 => self.vsram.get(a >> 1 & 63).copied().unwrap_or(0),
            8 => self.cram[a >> 1 & 63],
            _ => 0,
        };
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        v
    }

    fn dma_len(&self) -> u32 {
        match (self.reg[20] as u32) << 8 | self.reg[19] as u32 {
            0 => 0x10000,
            n => n,
        }
    }

    /// Scrittura sulla porta di controllo; vero se parte un DMA dalla memoria.
    fn control(&mut self, v: u16) -> bool {
        if !self.first {
            self.code = self.code & 0x3c | (v >> 14) as u8;
            if v & 0xc000 == 0x8000 {
                if let Some(r) = self.reg.get_mut((v >> 8 & 31) as usize) {
                    *r = v as u8;
                }
            } else {
                self.addr = self.addr & 0xc000 | v & 0x3fff;
                self.first = true;
            }
            return false;
        }
        self.first = false;
        self.addr = self.addr & 0x3fff | v << 14;
        self.code = self.code & 3 | (v >> 2) as u8 & 0x3c;
        if self.code & 0x20 == 0 || self.reg[1] & 0x10 == 0 {
            return false;
        }
        match self.reg[23] >> 6 {
            2 => self.fill = true,
            3 => {
                let mut src = (self.reg[22] as u16) << 8 | self.reg[21] as u16;
                for _ in 0..self.dma_len() {
                    self.vram[(self.addr ^ 1) as usize] = self.vram[(src ^ 1) as usize];
                    src = src.wrapping_add(1);
                    self.addr = self.addr.wrapping_add(self.reg[15] as u16);
                }
                (self.reg[19], self.reg[20]) = (0, 0);
            }
            _ => return true,
        }
        false
    }

    /// Un piano (A, B o finestra) sulla riga `y`: in `out` colore (bit 0-5) e priorità (bit 6).
    #[allow(clippy::too_many_arguments)]
    fn plane(&self, out: &mut [u8], y: usize, base: usize, w: usize, h: usize, hscroll: usize, vs: Option<usize>, from: usize, to: usize) {
        let mut cached = (usize::MAX, 0u16);
        for x in from..to {
            let sy = match vs {
                None => y,
                Some(p) => {
                    let col = if self.reg[11] & 4 != 0 { x / 16 } else { 0 };
                    (y + self.vsram[(col * 2 + p).min(39)] as usize) & (h * 8 - 1)
                }
            };
            let sx = (x + 1024 - (hscroll & 1023)) & (w * 8 - 1);
            let at = base + (sy / 8 * w + sx / 8) * 2;
            if cached.0 != at {
                cached = (at, self.word(at));
            }
            let e = cached.1 as usize;
            let row = if e & 0x1000 != 0 { 7 - sy % 8 } else { sy % 8 };
            let col = if e & 0x800 != 0 { 7 - sx % 8 } else { sx % 8 };
            let byte = self.vram[((e & 0x7ff) * 32 + row * 4 + col / 2) & 0xffff];
            let c = if col & 1 == 0 { byte >> 4 } else { byte & 15 };
            out[x] = if c == 0 { 0 } else { c | (e >> 9 & 0x30) as u8 } | if e & 0x8000 != 0 { 64 } else { 0 };
        }
    }

    fn sprites(&self, out: &mut [u8; 320], y: usize) {
        let h40 = self.reg[12] & 1 != 0;
        let (max, per_line) = if h40 { (80, 20) } else { (64, 16) };
        let table = (self.reg[5] as usize & if h40 { 0x7e } else { 0x7f }) << 9;
        let (mut n, mut seen, mut pixels, mut drawn) = (0, 0, 0, 0);
        loop {
            let at = table + n * 8;
            let sy = (self.word(at) & 0x3ff) as usize;
            let size = self.vram[(at + 2) & 0xffff];
            let (w, h) = ((size >> 2 & 3) as usize + 1, (size & 3) as usize + 1);
            let line = (y + 128).wrapping_sub(sy);
            if line < h * 8 {
                drawn += 1;
                if drawn > per_line || pixels >= self.width {
                    break;
                }
                let e = self.word(at + 4) as usize;
                let x0 = (self.word(at + 6) & 0x1ff) as isize - 128;
                // Una figura a x = 0 nasconde quelle che vengono dopo.
                if x0 == -128 && pixels > 0 {
                    break;
                }
                pixels += w * 8;
                let line = if e & 0x1000 != 0 { h * 8 - 1 - line } else { line };
                for dx in 0..w * 8 {
                    let x = x0 + dx as isize;
                    if x < 0 || x as usize >= self.width || out[x as usize] != 0 {
                        continue;
                    }
                    let sx = if e & 0x800 != 0 { w * 8 - 1 - dx } else { dx };
                    let tile = (e & 0x7ff) + sx / 8 * h + line / 8;
                    let byte = self.vram[(tile * 32 + line % 8 * 4 + sx % 8 / 2) & 0xffff];
                    let c = if sx & 1 == 0 { byte >> 4 } else { byte & 15 };
                    if c != 0 {
                        out[x as usize] = c | (e >> 9 & 0x30) as u8 | if e & 0x8000 != 0 { 64 } else { 0 };
                    }
                }
            }
            seen += 1;
            n = (self.vram[(at + 3) & 0xffff] & 127) as usize;
            if n == 0 || n >= max || seen >= max {
                break;
            }
        }
    }

    fn draw(&mut self, y: usize) {
        let width = if self.reg[12] & 1 != 0 { 320 } else { 256 };
        self.width = width;
        let back = self.reg[7] & 63;
        let (mut a, mut b, mut s) = ([0u8; 320], [0u8; 320], [0u8; 320]);
        let on = self.reg[1] & 0x40 != 0;
        if on {
            let size = |v: u8| [32, 64, 32, 128][(v & 3) as usize];
            let (w, h) = (size(self.reg[16]), size(self.reg[16] >> 4));
            let row = match self.reg[11] & 3 {
                0 => 0,
                1 => y & 7,
                2 => y & !7,
                _ => y,
            };
            let hs = ((self.reg[13] as usize & 0x3f) << 10) + row * 4;
            let base_a = (self.reg[2] as usize & 0x38) << 10;
            let base_b = (self.reg[4] as usize & 7) << 13;
            self.plane(&mut b, y, base_b, w, h, self.word(hs + 2) as usize, Some(1), 0, width);
            // La finestra prende il posto del piano A in una fascia.
            let (wx, wy) = ((self.reg[17] & 31) as usize * 16, (self.reg[18] & 31) as usize * 8);
            let row_in = if self.reg[18] & 0x80 != 0 { y >= wy } else { y < wy };
            let (from, to) = if row_in {
                (0, width)
            } else if self.reg[17] & 0x80 != 0 {
                (wx.min(width), width)
            } else {
                (0, wx.min(width))
            };
            let ha = self.word(hs) as usize;
            if from > 0 {
                self.plane(&mut a, y, base_a, w, h, ha, Some(0), 0, from);
            }
            if to < width {
                self.plane(&mut a, y, base_a, w, h, ha, Some(0), to, width);
            }
            if from < to {
                let win = (self.reg[3] as usize & if width == 320 { 0x3c } else { 0x3e }) << 10;
                self.plane(&mut a, y, win, if width == 320 { 64 } else { 32 }, 32, 0, None, from, to);
            }
            self.sprites(&mut s, y);
        }
        let shade = self.reg[12] & 8 != 0;
        let palette: [u32; 64] = core::array::from_fn(|i| {
            let v = self.cram[i] as u32;
            let level = |n: u32| (v >> n & 7) * 36;
            0xff00_0000 | level(1) << 16 | level(5) << 8 | level(9)
        });
        let line = &mut self.screen[y * 320..y * 320 + width];
        for (x, p) in line.iter_mut().enumerate() {
            let (a, b, mut s) = (a[x], b[x], s[x]);
            // Ombre e luci: la figura con colore 62 schiarisce, con 63 scurisce, senza coprire.
            let mut light = if shade && (a | b) & 64 == 0 { 0 } else { 1 };
            if shade {
                match s & 63 {
                    62 => (light, s) = (light + 1, 0),
                    63 => (light, s) = (0, 0),
                    c if c & 15 == 14 || s & 64 != 0 && c != 0 => light = 1,
                    _ => {}
                }
            }
            let mut c = back;
            for pr in [0, 64] {
                for l in [b, a, s] {
                    if l & 15 != 0 && l & 64 == pr {
                        c = l & 63;
                    }
                }
            }
            let v = palette[c as usize];
            *p = match light {
                0 => 0xff00_0000 | v >> 1 & 0x7f7f7f,
                1 => v,
                _ => v | 0x808080,
            };
        }
    }
}

impl Bus {
    fn pad(&self, port: usize) -> u8 {
        let th = self.pad_ctrl[port] & 0x40 == 0 || self.pad_data[port] & 0x40 != 0;
        let k = |b: u16| port == 0 && self.keys & b != 0;
        let bit = |on: bool, n: u8| (!on as u8) << n;
        let ud = bit(k(UP), 0) | bit(k(DOWN), 1);
        if th {
            0x40 | ud | bit(k(LEFT), 2) | bit(k(RIGHT), 3) | bit(k(B), 4) | bit(k(A), 5)
        } else {
            ud | bit(k(SELECT) || k(L), 4) | bit(k(START), 5)
        }
    }

    fn sram_index(&self, a: u32) -> Option<usize> {
        let i = a.wrapping_sub(self.sram_at) as usize;
        (self.sram_on && i < self.sram.len()).then_some(i)
    }

    fn vdp_control(&mut self, v: u16) {
        if !self.vdp.control(v) {
            return;
        }
        // DMA dalla memoria del 68000: fatto subito.
        let r = &self.vdp.reg;
        let mut src = (r[23] as u32 & 0x7f) << 17 | (r[22] as u32) << 9 | (r[21] as u32) << 1;
        for _ in 0..self.vdp.dma_len() {
            let w = m68k::Bus::read16(self, src);
            self.vdp.put(w);
            src = src & 0xfe_0000 | (src + 2) & 0x1_ffff;
        }
        (self.vdp.reg[19], self.vdp.reg[20]) = (0, 0);
        (self.vdp.reg[21], self.vdp.reg[22]) = ((src >> 1) as u8, (src >> 9) as u8);
    }

    fn hv(&self) -> u16 {
        let v = if self.vdp.line > 0xea { self.vdp.line - 6 } else { self.vdp.line };
        ((v as u16) << 8) | (self.cycles_line / 3) as u16 & 255
    }
}

impl m68k::Bus for Bus {
    fn read16(&mut self, a: u32) -> u16 {
        match a >> 16 {
            0x00..=0x3f => {
                if let Some(i) = self.sram_index(a) {
                    return u16::from_be_bytes([self.sram[i], self.sram[(i + 1) % self.sram.len()]]);
                }
                let i = a as usize;
                if i + 1 < self.rom.len() {
                    u16::from_be_bytes([self.rom[i], self.rom[i + 1]])
                } else {
                    0
                }
            }
            0xc0..=0xdf => match a & 0x1f {
                0..=3 => self.vdp.read_data(),
                4..=7 => {
                    self.vdp.first = false;
                    // L'attesa del ritorno orizzontale: l'ultimo quarto della riga.
                    let hblank = if self.cycles_line > 366 { 4 } else { 0 };
                    let vblank = if self.vdp.reg[1] & 0x40 == 0 { 8 } else { 0 };
                    0x3600 | self.vdp.status | hblank | vblank
                }
                8..=15 => self.hv(),
                _ => 0,
            },
            0xe0..=0xff => {
                let i = a as usize & 0xfffe;
                u16::from_be_bytes([self.ram[i], self.ram[i + 1]])
            }
            _ => {
                let v = self.read8(a);
                (v as u16) << 8 | v as u16
            }
        }
    }

    fn read8(&mut self, a: u32) -> u8 {
        match a >> 16 {
            0x00..=0x3f => match self.sram_index(a) {
                Some(i) => self.sram[i],
                None => self.rom.get(a as usize).copied().unwrap_or(0),
            },
            0xa0 => match a & 0xffff {
                0x4000..=0x5fff => self.ym.status(),
                0..=0x3fff => self.zram[a as usize & 0x1fff],
                _ => 0xff,
            },
            0xa1 => match a & 0xffff {
                0x0001 => 0xa0,
                p @ (0x0003 | 0x0005 | 0x0007) => self.pad(p as usize / 2 - 1),
                p @ (0x0009 | 0x000b | 0x000d) => self.pad_ctrl[p as usize / 2 - 4],
                // Bit 0 a zero: il bus dello Z80 è nostro.
                0x1100 => (!self.busreq || self.zreset) as u8,
                _ => 0,
            },
            0xc0..=0xdf | 0xe0..=0xff => {
                let w = self.read16(a & !1);
                if a & 1 == 0 {
                    (w >> 8) as u8
                } else {
                    w as u8
                }
            }
            _ => 0,
        }
    }

    fn write16(&mut self, a: u32, v: u16) {
        match a >> 16 {
            0x00..=0x3f => {
                if let Some(i) = self.sram_index(a) {
                    self.sram[i] = (v >> 8) as u8;
                    let j = (i + 1) % self.sram.len();
                    self.sram[j] = v as u8;
                    self.dirty = true;
                }
            }
            0xc0..=0xdf => match a & 0x1f {
                0..=3 => self.vdp.write_data(v),
                4..=7 => self.vdp_control(v),
                0x10..=0x17 => self.sn.write(v as u8),
                _ => {}
            },
            0xe0..=0xff => {
                let i = a as usize & 0xfffe;
                self.ram[i..i + 2].copy_from_slice(&v.to_be_bytes());
            }
            _ => self.write8(a, (v >> 8) as u8),
        }
    }

    fn write8(&mut self, a: u32, v: u8) {
        match a >> 16 {
            0x00..=0x3f => {
                if let Some(i) = self.sram_index(a) {
                    self.sram[i] = v;
                    self.dirty = true;
                }
            }
            0xa0 => match a & 0xffff {
                0..=0x3fff => self.zram[a as usize & 0x1fff] = v,
                0x4000..=0x5fff => self.ym.write(a as u16 & 3, v),
                _ => {}
            },
            0xa1 => match a & 0xffff {
                p @ (0x0003 | 0x0005 | 0x0007) => self.pad_data[p as usize / 2 - 1] = v,
                p @ (0x0009 | 0x000b | 0x000d) => self.pad_ctrl[p as usize / 2 - 4] = v,
                0x1100 => self.busreq = v & 1 != 0,
                0x1200 => self.zreset = v & 1 == 0,
                // La memoria della cartuccia al posto della ROM.
                0x30f1 => self.sram_on = v & 1 != 0,
                _ => {}
            },
            0xc0..=0xdf => {
                if a & 0x1f >= 0x10 {
                    if a & 1 != 0 {
                        self.sn.write(v);
                    }
                } else {
                    self.write16(a & !1, (v as u16) << 8 | v as u16);
                }
            }
            0xe0..=0xff => self.ram[a as usize & 0xffff] = v,
            _ => {}
        }
    }
}

impl z80::Bus for Bus {
    fn read(&mut self, a: u16) -> u8 {
        match a {
            0..=0x3fff => self.zram[a as usize & 0x1fff],
            0x4000..=0x5fff => self.ym.status(),
            0x8000.. => {
                let at = self.bank | (a & 0x7fff) as u32;
                m68k::Bus::read8(self, at)
            }
            _ => 0xff,
        }
    }
    fn write(&mut self, a: u16, v: u8) {
        match a {
            0..=0x3fff => self.zram[a as usize & 0x1fff] = v,
            0x4000..=0x5fff => self.ym.write(a & 3, v),
            // Il banco si scrive un bit per volta.
            0x6000..=0x60ff => self.bank = (self.bank >> 1 | (v as u32 & 1) << 23) & 0xff_8000,
            0x7f11 => self.sn.write(v),
            0x8000.. => {
                let at = self.bank | (a & 0x7fff) as u32;
                m68k::Bus::write8(self, at, v)
            }
            _ => {}
        }
    }
    fn input(&mut self, _port: u16) -> u8 {
        0xff
    }
    fn output(&mut self, _port: u16, _v: u8) {}
}

pub struct MegaDrive {
    cpu: m68k::Cpu,
    z: z80::Cpu,
    bus: Bus,
    audio: Vec<i16>,
    /// Cicli avanzati dalla riga precedente e frazione di campione audio.
    over: i32,
    zover: i32,
    frac: u32,
}

impl MegaDrive {
    pub fn new(mut rom: Vec<u8>) -> MegaDrive {
        rom.resize(rom.len().max(0x200).next_multiple_of(2), 0);
        // La memoria di salvataggio è dichiarata nell'intestazione.
        let long = |at: usize| u32::from_be_bytes([rom[at], rom[at + 1], rom[at + 2], rom[at + 3]]);
        let (mut sram_at, mut len) = (0x20_0000, 0);
        if &rom[0x1b0..0x1b2] == b"RA" {
            let (start, end) = (long(0x1b4) & 0xff_fffe, long(0x1b8));
            if start < 0x40_0000 && end >= start && end - start < 0x1_0000 {
                (sram_at, len) = (start, (end - start + 2) as usize & !1);
            }
        }
        let vdp = Vdp {
            reg: [0; 24],
            vram: vec![0; 0x1_0000].into_boxed_slice(),
            cram: [0; 64],
            vsram: [0; 40],
            addr: 0,
            code: 0,
            first: false,
            fill: false,
            status: 0,
            line: 0,
            hint: false,
            screen: vec![0xff00_0000; 320 * 224],
            width: 320,
        };
        let mut bus = Bus {
            sram_on: len > 0 && sram_at as usize >= rom.len(),
            rom,
            ram: vec![0; 0x1_0000].into_boxed_slice(),
            sram: vec![0xff; len].into_boxed_slice(),
            sram_at,
            dirty: false,
            zram: vec![0; 0x2000].into_boxed_slice(),
            vdp,
            ym: Ym::default(),
            sn: Sn::new(3_579_545),
            busreq: false,
            zreset: true,
            bank: 0,
            pad_data: [0; 3],
            pad_ctrl: [0; 3],
            keys: 0,
            cycles_line: 0,
        };
        let mut cpu = m68k::Cpu::default();
        cpu.reset(&mut bus);
        MegaDrive { cpu, z: z80::Cpu::default(), bus, audio: Vec::new(), over: 0, zover: 0, frac: 0 }
    }
}

impl Console for MegaDrive {
    fn name(&self) -> &'static str {
        "Mega Drive"
    }
    fn frame_us(&self) -> u32 {
        16_688
    }

    fn frame(&mut self, keys: u16) {
        self.bus.keys = keys;
        let mut hcount = self.bus.vdp.reg[10];
        for line in 0..LINES {
            self.bus.vdp.line = line;
            if line == 0 {
                self.bus.vdp.status &= !8;
                hcount = self.bus.vdp.reg[10];
            }
            if line < 224 {
                self.bus.vdp.draw(line as usize);
            }
            if line <= 224 {
                if hcount == 0 {
                    hcount = self.bus.vdp.reg[10];
                    self.bus.vdp.hint = true;
                } else {
                    hcount -= 1;
                }
            }
            if line == 224 {
                self.bus.vdp.status |= 0x88;
            }
            let mut c = self.over;
            while c < 488 {
                self.bus.cycles_line = c as u32;
                let v = &self.bus.vdp;
                if v.status & 0x80 != 0 && v.reg[1] & 0x20 != 0 {
                    if self.cpu.irq(&mut self.bus, 6) {
                        self.bus.vdp.status &= !0x80;
                    }
                } else if v.hint && v.reg[0] & 0x10 != 0 && self.cpu.irq(&mut self.bus, 4) {
                    self.bus.vdp.hint = false;
                }
                c += self.cpu.step(&mut self.bus) as i32;
            }
            self.over = c - 488;
            if self.bus.zreset {
                self.z = z80::Cpu::default();
            } else if !self.bus.busreq {
                if line == 224 {
                    self.z.irq(&mut self.bus);
                }
                let mut c = self.zover;
                while c < 228 {
                    c += self.z.step(&mut self.bus) as i32;
                }
                self.zover = c - 228;
            }
            self.bus.ym.timers(53_267 * 256 / (60 * LINES));
            self.frac += HZ;
            while self.frac >= 60 * LINES {
                self.frac -= 60 * LINES;
                let s = self.bus.ym.sample() * 3 / 4 + self.bus.sn.sample();
                self.audio.push(s.clamp(-32768, 32767) as i16);
            }
        }
    }

    fn video(&self) -> (usize, usize, &[u32]) {
        // Le righe sono larghe 320; in modo 256 la coda resta nera.
        (320, 224, &self.bus.vdp.screen)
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
