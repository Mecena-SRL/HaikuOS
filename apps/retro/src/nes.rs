//! NES: processore 6502, grafica a righe, i cinque generatori di suono e le schede di cartuccia più diffuse
//! (0, 1, 2, 3, 4, 7, 11, 66). Ogni accesso alla memoria dura un ciclo, e intanto il resto va avanti.
use crate::{Console, HZ};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

mod apu;
mod cart;

const W: usize = 256;
const H: usize = 240;
const CPU_HZ: u32 = 1_789_773;

/// I 64 colori della macchina.
const PALETTE: [u32; 64] = [
    0x626262, 0x001fb2, 0x2404c8, 0x5200b2, 0x730076, 0x800024, 0x730b00, 0x522800, 0x244400, 0x005700, 0x005c00, 0x005324, 0x003c76, 0, 0, 0,
    0xababab, 0x0d57ff, 0x4b30ff, 0x8a13ff, 0xbc08d6, 0xd21269, 0xc72e00, 0x9d5400, 0x607b00, 0x209800, 0x00a300, 0x009942, 0x007db4, 0, 0, 0,
    0xffffff, 0x53aeff, 0x9085ff, 0xd365ff, 0xff57ff, 0xff5dcf, 0xff7757, 0xfa9e00, 0xbdc700, 0x7ae700, 0x43f611, 0x26ef7e, 0x2cd5f6, 0x4e4e4e, 0, 0,
    0xffffff, 0xb6e1ff, 0xced1ff, 0xe9c3ff, 0xffbcff, 0xffbdf4, 0xffc6c3, 0xffd59a, 0xe9e681, 0xcef481, 0xb6fb9a, 0xa9fac3, 0xa9f0f4, 0xb8b8b8, 0, 0,
];

struct Ppu {
    ctrl: u8,
    mask: u8,
    status: u8,
    oam_at: u8,
    oam: [u8; 256],
    /// Posizione corrente e d'inizio nella mappa, scorrimento fine e primo o secondo byte scritto.
    v: u16,
    t: u16,
    x: u8,
    w: bool,
    buffer: u8,
    nt: [u8; 0x800],
    pal: [u8; 32],
    dot: u32,
    line: u32,
    /// Punto della riga in cui la figura 0 tocca lo sfondo.
    hit_at: u32,
    nmi_line: bool,
    nmi: bool,
}

struct Bus {
    ram: [u8; 0x800],
    cart: cart::Cart,
    ppu: Ppu,
    apu: apu::Apu,
    keys: u8,
    pad: u8,
    strobe: bool,
    /// Ultimo valore passato sul bus.
    open: u8,
    cycles: u32,
    sample_t: u32,
    audio: Vec<i16>,
    screen: Box<[u32]>,
    frame_done: bool,
}

impl Bus {
    fn tick(&mut self) {
        self.cycles = self.cycles.wrapping_add(1);
        for _ in 0..3 { self.ppu_dot(); }
        if let Some(a) = self.apu.tick() {
            let v = self.cart.read(a).unwrap_or(0);
            self.apu.dmc_byte(v);
        }
        self.sample_t += HZ;
        if self.sample_t >= CPU_HZ {
            self.sample_t -= CPU_HZ;
            let s = self.apu.sample();
            if self.audio.len() < HZ as usize { self.audio.push(s); }
        }
    }

    fn rendering(&self) -> bool { self.ppu.mask & 0x18 != 0 }

    fn ppu_dot(&mut self) {
        let p = &mut self.ppu;
        p.dot += 1;
        if p.dot == 341 {
            p.dot = 0;
            p.line = (p.line + 1) % 262;
        }
        let (dot, line) = (p.dot, p.line);
        if line == 241 && dot == 1 {
            p.status |= 0x80;
            self.frame_done = true;
        }
        if line == 261 && dot == 1 { p.status &= 0x1f; }
        if p.hit_at != 0 && dot >= p.hit_at { p.status |= 0x40; p.hit_at = 0; }
        let on = self.rendering();
        let line = self.ppu.line;
        if (line < 240 || line == 261) && on {
            match dot {
                // Si disegna la riga tutta insieme quando è finita.
                256 => {
                    if line < 240 { self.draw(line as usize); }
                    self.scroll_y();
                }
                257 => self.ppu.v = self.ppu.v & !0x041f | self.ppu.t & 0x041f,
                260 => self.cart.scanline(),
                304 if line == 261 => self.ppu.v = self.ppu.v & !0x7be0 | self.ppu.t & 0x7be0,
                _ => {}
            }
        } else if line < 240 && dot == 256 {
            let c = self.ppu.pal[0];
            let c = self.colore(c);
            self.screen[line as usize * W..][..W].fill(c);
        }
        let n = self.ppu.status & self.ppu.ctrl & 0x80 != 0;
        if n && !self.ppu.nmi_line { self.ppu.nmi = true; }
        self.ppu.nmi_line = n;
    }

    fn scroll_y(&mut self) {
        let v = &mut self.ppu.v;
        if *v & 0x7000 != 0x7000 { *v += 0x1000; return; }
        *v &= !0x7000;
        let mut y = *v >> 5 & 31;
        if y == 29 { y = 0; *v ^= 0x0800; } else if y == 31 { y = 0; } else { y += 1; }
        *v = *v & !0x03e0 | y << 5;
    }

    fn colore(&self, c: u8) -> u32 {
        0xff00_0000 | PALETTE[(c & if self.ppu.mask & 1 != 0 { 0x30 } else { 0x3f }) as usize]
    }

    fn draw(&mut self, y: usize) {
        let mut bg = [0u8; W + 16];
        let p = &self.ppu;
        if p.mask & 8 != 0 {
            let mut v = p.v;
            let base = (p.ctrl as u16 & 0x10) << 8;
            for i in 0..33 {
                let tile = p.nt[self.cart.mirror(0x2000 | v & 0x0fff)];
                let attr = p.nt[self.cart.mirror(0x23c0 | v & 0x0c00 | v >> 4 & 0x38 | v >> 2 & 7)];
                let pal = (attr >> (v >> 4 & 4 | v & 2) & 3) << 2;
                let a = base + tile as u16 * 16 + (v >> 12);
                let (lo, hi) = (self.cart.chr(a), self.cart.chr(a + 8));
                for k in 0..8 {
                    let c = (lo >> (7 - k) & 1) | (hi >> (7 - k) & 1) << 1;
                    bg[i * 8 + k] = if c == 0 { 0 } else { pal | c };
                }
                if v & 31 == 31 { v = v & !31 ^ 0x0400; } else { v += 1; }
            }
        }
        let fine = p.x as usize;
        let mut line = [0u8; W];
        line.copy_from_slice(&bg[fine..fine + W]);
        if p.mask & 2 == 0 { line[..8].fill(0); }
        let mut hit = 0;
        if p.mask & 0x10 != 0 {
            let alte = if p.ctrl & 0x20 != 0 { 16 } else { 8 };
            let mut presi = [0usize; 8];
            let mut n = 0;
            for i in 0..64 {
                let row = y as i32 - p.oam[i * 4] as i32 - 1;
                if (0..alte).contains(&row) {
                    if n == 8 { self.ppu.status |= 0x20; break; }
                    presi[n] = i;
                    n += 1;
                }
            }
            let p = &self.ppu;
            let mut fatto = [false; W];
            for &i in &presi[..n] {
                let [sy, t, a, sx] = [0, 1, 2, 3].map(|k| p.oam[i * 4 + k]);
                let mut row = (y as i32 - sy as i32 - 1) as u16;
                if a & 0x80 != 0 { row = alte as u16 - 1 - row; }
                let at = if alte == 16 {
                    (t as u16 & 1) << 12 | ((t as u16 & 0xfe) + row / 8) << 4 | row & 7
                } else {
                    (p.ctrl as u16 & 8) << 9 | (t as u16) << 4 | row
                };
                let (lo, hi) = (self.cart.chr(at), self.cart.chr(at + 8));
                for k in 0..8 {
                    let x = sx as usize + k;
                    let bit = if a & 0x40 != 0 { k } else { 7 - k };
                    let c = (lo >> bit & 1) | (hi >> bit & 1) << 1;
                    if x >= W || c == 0 || fatto[x] || x < 8 && p.mask & 4 == 0 { continue; }
                    fatto[x] = true;
                    if i == 0 && line[x] != 0 && x != 255 && hit == 0 { hit = x as u32 + 1; }
                    if a & 0x20 == 0 || line[x] == 0 || line[x] >= 16 { line[x] = 16 | (a & 3) << 2 | c; }
                }
            }
        }
        // La riga si disegna quando è già passata: il tocco si segna subito.
        if hit != 0 { self.ppu.status |= 0x40; }
        let colori: [u32; 32] = core::array::from_fn(|i| self.colore(self.ppu.pal[i]));
        for (o, c) in self.screen[y * W..][..W].iter_mut().zip(line) { *o = colori[c as usize]; }
    }

    fn vram(&mut self, write: Option<u8>) -> u8 {
        let a = self.ppu.v & 0x3fff;
        self.ppu.v = self.ppu.v.wrapping_add(if self.ppu.ctrl & 4 != 0 { 32 } else { 1 });
        if a >= 0x3f00 {
            // 0x10, 0x14, 0x18, 0x1C sono gli stessi di 0x00, 0x04...
            let mut i = a as usize & 31;
            if i & 0x13 == 0x10 { i &= 0x0f; }
            match write {
                Some(v) => self.ppu.pal[i] = v & 0x3f,
                None => self.ppu.buffer = self.ppu.nt[self.cart.mirror(a & 0x2fff)],
            }
            return self.ppu.pal[i];
        }
        let out = self.ppu.buffer;
        match (a < 0x2000, write) {
            (true, Some(v)) => self.cart.chr_write(a, v),
            (true, None) => self.ppu.buffer = self.cart.chr(a),
            (false, w) => {
                let i = self.cart.mirror(a);
                match w { Some(v) => self.ppu.nt[i] = v, None => self.ppu.buffer = self.ppu.nt[i] }
            }
        }
        out
    }

    fn read(&mut self, a: u16) -> u8 {
        let v = match a {
            0..=0x1fff => self.ram[a as usize & 0x7ff],
            0x2000..=0x3fff => match a & 7 {
                2 => {
                    let v = self.ppu.status | self.open & 0x1f;
                    self.ppu.status &= 0x7f;
                    self.ppu.w = false;
                    v
                }
                4 => self.ppu.oam[self.ppu.oam_at as usize],
                7 => self.vram(None),
                _ => self.open,
            },
            0x4015 => self.apu.status(),
            0x4016 => {
                if self.strobe { self.pad = self.keys; }
                let b = self.pad & 1;
                self.pad = self.pad >> 1 | 0x80;
                0x40 | b
            }
            0x4017 => 0x40,
            0x4000..=0x401f => self.open,
            _ => self.cart.read(a).unwrap_or(self.open),
        };
        self.open = v;
        v
    }

    fn write(&mut self, a: u16, v: u8) {
        self.open = v;
        match a {
            0..=0x1fff => self.ram[a as usize & 0x7ff] = v,
            0x2000..=0x3fff => {
                let p = &mut self.ppu;
                match a & 7 {
                    0 => { p.ctrl = v; p.t = p.t & !0x0c00 | (v as u16 & 3) << 10; }
                    1 => p.mask = v,
                    3 => p.oam_at = v,
                    4 => { p.oam[p.oam_at as usize] = v; p.oam_at = p.oam_at.wrapping_add(1); }
                    5 => {
                        if !p.w { p.t = p.t & !31 | (v >> 3) as u16; p.x = v & 7; }
                        else { p.t = p.t & !0x73e0 | (v as u16 & 7) << 12 | (v as u16 & 0xf8) << 2; }
                        p.w = !p.w;
                    }
                    6 => {
                        if !p.w { p.t = p.t & 0x00ff | (v as u16 & 0x3f) << 8; }
                        else { p.t = p.t & 0xff00 | v as u16; p.v = p.t; }
                        p.w = !p.w;
                    }
                    7 => { self.vram(Some(v)); }
                    _ => {}
                }
            }
            0x4014 => {
                // Le figure si copiano tutte insieme: il processore aspetta 513 cicli.
                for i in 0..256 {
                    let b = self.read((v as u16) << 8 | i);
                    self.ppu.oam[(self.ppu.oam_at as usize + i as usize) & 255] = b;
                    self.tick();
                    self.tick();
                }
                self.tick();
            }
            0x4016 => {
                self.strobe = v & 1 != 0;
                if self.strobe { self.pad = self.keys; }
            }
            0x4000..=0x4017 => self.apu.write(a, v),
            0x4018..=0x401f => {}
            _ => self.cart.write(a, v),
        }
    }
}

const CF: u8 = 1;
const ZF: u8 = 2;
const IF: u8 = 4;
const DF: u8 = 8;
const VF: u8 = 0x40;
const NF: u8 = 0x80;

pub struct Nes {
    a: u8,
    x: u8,
    y: u8,
    s: u8,
    p: u8,
    pc: u16,
    bus: Box<Bus>,
}

impl Nes {
    pub fn new(rom: Vec<u8>) -> Result<Nes, &'static str> {
        let cart = cart::Cart::new(rom)?;
        let ppu = Ppu { ctrl: 0, mask: 0, status: 0, oam_at: 0, oam: [0; 256], v: 0, t: 0, x: 0, w: false, buffer: 0, nt: [0; 0x800], pal: [0x0f; 32], dot: 0, line: 0, hit_at: 0, nmi_line: false, nmi: false };
        let bus = Box::new(Bus { ram: [0; 0x800], cart, ppu, apu: apu::Apu::new(), keys: 0, pad: 0, strobe: false, open: 0, cycles: 0, sample_t: 0, audio: Vec::new(), screen: vec![0xff00_0000; W * H].into_boxed_slice(), frame_done: false });
        let mut n = Nes { a: 0, x: 0, y: 0, s: 0xfd, p: 0x24, pc: 0, bus };
        n.pc = n.rd16(0xfffc);
        Ok(n)
    }

    fn rd(&mut self, a: u16) -> u8 { self.bus.tick(); self.bus.read(a) }
    fn wr(&mut self, a: u16, v: u8) { self.bus.tick(); self.bus.write(a, v) }
    fn idle(&mut self) { self.bus.tick() }
    fn fetch(&mut self) -> u8 { let v = self.rd(self.pc); self.pc = self.pc.wrapping_add(1); v }
    fn fetch16(&mut self) -> u16 { let l = self.fetch(); u16::from_le_bytes([l, self.fetch()]) }
    fn rd16(&mut self, a: u16) -> u16 { let l = self.rd(a); u16::from_le_bytes([l, self.rd(a.wrapping_add(1))]) }
    fn push(&mut self, v: u8) { self.wr(0x100 | self.s as u16, v); self.s = self.s.wrapping_sub(1); }
    fn pop(&mut self) -> u8 { self.s = self.s.wrapping_add(1); self.rd(0x100 | self.s as u16) }
    fn push16(&mut self, v: u16) { self.push((v >> 8) as u8); self.push(v as u8); }
    fn pop16(&mut self) -> u16 { let l = self.pop(); u16::from_le_bytes([l, self.pop()]) }
    fn flag(&mut self, f: u8, on: bool) { self.p = if on { self.p | f } else { self.p & !f }; }
    fn nz(&mut self, v: u8) -> u8 { self.flag(ZF, v == 0); self.flag(NF, v & 0x80 != 0); v }

    fn interrupt(&mut self, vettore: u16, brk: u8) {
        self.push16(self.pc);
        self.push(self.p & !0x10 | 0x20 | brk);
        self.p |= IF;
        self.pc = self.rd16(vettore);
    }

    /// Indirizzo indicizzato: cambiare pagina costa un ciclo; chi scrive lo paga sempre.
    fn indice(&mut self, base: u16, i: u8, scrive: bool) -> u16 {
        let a = base.wrapping_add(i as u16);
        if scrive || a & 0xff00 != base & 0xff00 { self.idle(); }
        a
    }

    /// L'indirizzo secondo il modo (bit 4..2 dell'istruzione).
    fn operando(&mut self, op: u8, scrive: bool) -> u16 {
        // STX, LDX, SAX e LAX usano Y dove gli altri usano X.
        let usa_y = op & 0xc2 == 0x82;
        match op >> 2 & 7 {
            0 if op & 1 != 0 => {
                let z = self.fetch().wrapping_add(self.x);
                self.idle();
                let l = self.rd(z as u16);
                u16::from_le_bytes([l, self.rd(z.wrapping_add(1) as u16)])
            }
            0 => { let a = self.pc; self.pc = self.pc.wrapping_add(1); a }
            1 => self.fetch() as u16,
            2 => { let a = self.pc; self.pc = self.pc.wrapping_add(1); a }
            3 => self.fetch16(),
            4 => {
                let z = self.fetch();
                let l = self.rd(z as u16);
                let b = u16::from_le_bytes([l, self.rd(z.wrapping_add(1) as u16)]);
                self.indice(b, self.y, scrive)
            }
            5 => {
                let i = if usa_y { self.y } else { self.x };
                self.idle();
                self.fetch().wrapping_add(i) as u16
            }
            6 => { let b = self.fetch16(); self.indice(b, self.y, scrive) }
            _ => {
                let i = if usa_y { self.y } else { self.x };
                let b = self.fetch16();
                self.indice(b, i, scrive)
            }
        }
    }

    fn adc(&mut self, v: u8) {
        let s = self.a as u16 + v as u16 + (self.p & CF) as u16;
        self.flag(CF, s > 255);
        self.flag(VF, !(self.a ^ v) & (self.a ^ s as u8) & 0x80 != 0);
        self.a = self.nz(s as u8);
    }
    fn cmp(&mut self, r: u8, v: u8) {
        self.flag(CF, r >= v);
        self.nz(r.wrapping_sub(v));
    }

    /// ORA AND EOR ADC STA LDA CMP SBC.
    fn alu(&mut self, k: u8, v: u8) {
        match k {
            0 => self.a = self.nz(self.a | v),
            1 => self.a = self.nz(self.a & v),
            2 => self.a = self.nz(self.a ^ v),
            3 => self.adc(v),
            5 => self.a = self.nz(v),
            6 => self.cmp(self.a, v),
            7 => self.adc(!v),
            _ => {}
        }
    }

    /// ASL ROL LSR ROR, -, -, DEC INC.
    fn modifica(&mut self, k: u8, v: u8) -> u8 {
        let c = self.p & CF;
        let r = match k {
            0 | 1 => { self.flag(CF, v & 0x80 != 0); v << 1 | if k == 1 { c } else { 0 } }
            2 | 3 => { self.flag(CF, v & 1 != 0); v >> 1 | if k == 3 { c << 7 } else { 0 } }
            6 => v.wrapping_sub(1),
            _ => v.wrapping_add(1),
        };
        self.nz(r)
    }

    fn step(&mut self) {
        if core::mem::take(&mut self.bus.ppu.nmi) {
            self.idle();
            self.idle();
            return self.interrupt(0xfffa, 0);
        }
        if self.p & IF == 0 && (self.bus.cart.irq || self.bus.apu.irq()) {
            self.idle();
            self.idle();
            return self.interrupt(0xfffe, 0);
        }
        let op = self.fetch();
        match op {
            0x00 => { self.fetch(); self.interrupt(0xfffe, 0x10); }
            0x20 => {
                let a = self.fetch16();
                self.idle();
                self.push16(self.pc.wrapping_sub(1));
                self.pc = a;
            }
            0x40 => {
                self.idle();
                self.idle();
                self.p = self.pop() & !0x10 | 0x20;
                self.pc = self.pop16();
            }
            0x60 => { self.idle(); self.idle(); self.pc = self.pop16().wrapping_add(1); self.idle(); }
            0x4c => self.pc = self.fetch16(),
            0x6c => {
                let a = self.fetch16();
                let l = self.rd(a);
                // Il salto indiretto non passa di pagina.
                self.pc = u16::from_le_bytes([l, self.rd(a & 0xff00 | (a as u8).wrapping_add(1) as u16)]);
            }
            0x08 => { self.idle(); self.push(self.p | 0x30); }
            0x28 => { self.idle(); self.idle(); self.p = self.pop() & !0x10 | 0x20; }
            0x48 => { self.idle(); self.push(self.a); }
            0x68 => { self.idle(); self.idle(); let v = self.pop(); self.a = self.nz(v); }
            0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xb0 | 0xd0 | 0xf0 => {
                let f = [NF, VF, CF, ZF][(op >> 6) as usize];
                let e = self.fetch() as i8;
                if (self.p & f != 0) == (op & 0x20 != 0) {
                    let a = self.pc.wrapping_add(e as u16);
                    self.idle();
                    if a & 0xff00 != self.pc & 0xff00 { self.idle(); }
                    self.pc = a;
                }
            }
            // Istruzioni senza operando.
            0x18 | 0x38 | 0x58 | 0x78 | 0xb8 | 0xd8 | 0xf8 | 0x88 | 0xc8 | 0xe8 | 0xca | 0xea | 0x8a | 0x98 | 0x9a | 0xa8 | 0xaa | 0xba => {
                self.idle();
                match op {
                    0x18 => self.p &= !CF,
                    0x38 => self.p |= CF,
                    0x58 => self.p &= !IF,
                    0x78 => self.p |= IF,
                    0xb8 => self.p &= !VF,
                    0xd8 => self.p &= !DF,
                    0xf8 => self.p |= DF,
                    0x88 => self.y = self.nz(self.y.wrapping_sub(1)),
                    0xc8 => self.y = self.nz(self.y.wrapping_add(1)),
                    0xe8 => self.x = self.nz(self.x.wrapping_add(1)),
                    0xca => self.x = self.nz(self.x.wrapping_sub(1)),
                    0x8a => self.a = self.nz(self.x),
                    0x98 => self.a = self.nz(self.y),
                    0x9a => self.s = self.x,
                    0xa8 => self.y = self.nz(self.a),
                    0xaa => self.x = self.nz(self.a),
                    0xba => self.x = self.nz(self.s),
                    _ => {}
                }
            }
            0x0a | 0x2a | 0x4a | 0x6a => { self.idle(); self.a = self.modifica(op >> 5, self.a); }
            0x1a | 0x3a | 0x5a | 0x7a | 0xda | 0xfa => self.idle(),
            _ => self.con_operando(op),
        }
    }

    fn con_operando(&mut self, op: u8) {
        let (k, c) = (op >> 5, op & 3);
        let scrive = k == 4 || c >= 2 && k != 5;
        match c {
            1 => {
                let a = self.operando(op, k == 4);
                if k == 4 { if op != 0x89 { self.wr(a, self.a); } } else { let v = self.rd(a); self.alu(k, v); }
            }
            0 => {
                let a = self.operando(if op & 0x1c == 0 { op & !1 } else { op }, false);
                // STY LDY CPY CPX e BIT; il resto sono letture a vuoto.
                match (k, op >> 2 & 7) {
                    (4, 1 | 3 | 5) => self.wr(a, self.y),
                    (5, _) => { let v = self.rd(a); self.y = self.nz(v); }
                    (6, 0 | 1 | 3) => { let v = self.rd(a); self.cmp(self.y, v); }
                    (7, 0 | 1 | 3) => { let v = self.rd(a); self.cmp(self.x, v); }
                    (1, 1 | 3) => {
                        let v = self.rd(a);
                        self.flag(ZF, self.a & v == 0);
                        self.p = self.p & !(NF | VF) | v & (NF | VF);
                    }
                    _ => { self.rd(a); }
                }
            }
            2 => {
                let a = self.operando(if op & 0x1c == 0 { op & !1 } else { op }, scrive);
                match k {
                    4 => self.wr(a, self.x),
                    5 => { let v = self.rd(a); self.x = self.nz(v); }
                    _ if op & 0x1c == 0 => { self.rd(a); }
                    _ => {
                        let v = self.rd(a);
                        self.idle();
                        let r = self.modifica(k, v);
                        self.wr(a, r);
                    }
                }
            }
            // Le istruzioni non ufficiali: insieme quella di colonna 1 e quella di colonna 2.
            _ => {
                let a = self.operando(op, k != 5);
                match k {
                    4 => self.wr(a, self.a & self.x),
                    5 => { let v = self.rd(a); self.a = self.nz(v); self.x = v; }
                    _ if op >> 2 & 7 == 2 => { let v = self.rd(a); self.alu(k, v); }
                    _ => {
                        let v = self.rd(a);
                        self.idle();
                        let r = self.modifica(k, v);
                        self.wr(a, r);
                        self.alu(k, r);
                    }
                }
            }
        }
    }
}

impl Console for Nes {
    fn name(&self) -> &'static str { "NES" }
    fn frame_us(&self) -> u32 { 16_639 }
    fn frame(&mut self, keys: u16) {
        // Il NES vuole A, B, Select, Start, su, giù, sinistra, destra.
        let k = keys as u8;
        self.bus.keys = k & 0x0f | (k & 0x40) >> 2 | (k & 0x80) >> 2 | (k & 0x20) << 1 | (k & 0x10) << 3;
        self.bus.frame_done = false;
        while !self.bus.frame_done { self.step(); }
    }
    fn video(&self) -> (usize, usize, &[u32]) { (W, H, &self.bus.screen) }
    fn audio(&mut self) -> &mut Vec<i16> { &mut self.bus.audio }
    fn save(&mut self) -> Option<&[u8]> { self.bus.cart.save() }
    fn restore(&mut self, data: &[u8]) { self.bus.cart.restore(data) }
}
