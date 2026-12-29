//! WDC 65C816, il processore del SNES: interprete nostro.

pub trait Bus {
    fn read(&mut self, a: u32) -> u8;
    fn write(&mut self, a: u32, v: u8);
}

pub const C: u8 = 1;
const Z: u8 = 2;
pub const I: u8 = 4;
const D: u8 = 8;
/// Indici a 8 bit (nel modo emulazione è il flag B).
const XF: u8 = 0x10;
/// Accumulatore a 8 bit.
const M: u8 = 0x20;
const V: u8 = 0x40;
const N: u8 = 0x80;

#[derive(Default)]
pub struct Cpu {
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub d: u16,
    pub pc: u16,
    pub dbr: u8,
    pub pbr: u8,
    pub p: u8,
    pub e: bool,
    pub waiting: bool,
    pub stopped: bool,
    cycles: u32,
}

/// Un operando: indirizzo e se la parola dopo gira nel banco zero.
#[derive(Clone, Copy)]
struct Ea(u32, bool);

impl Ea {
    fn next(self) -> u32 {
        if self.1 {
            (self.0 + 1) & 0xffff
        } else {
            (self.0 + 1) & 0xff_ffff
        }
    }
}

impl Cpu {
    pub fn reset(&mut self, b: &mut impl Bus) {
        *self = Cpu { e: true, p: M | XF | I, s: 0x1ff, ..Default::default() };
        self.pc = b.read(0xfffc) as u16 | (b.read(0xfffd) as u16) << 8;
    }

    fn rd(&mut self, b: &mut impl Bus, a: u32) -> u8 {
        self.cycles += 8;
        b.read(a)
    }
    fn wr(&mut self, b: &mut impl Bus, a: u32, v: u8) {
        self.cycles += 8;
        b.write(a, v)
    }

    fn fetch(&mut self, b: &mut impl Bus) -> u8 {
        let v = self.rd(b, (self.pbr as u32) << 16 | self.pc as u32);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn fetch16(&mut self, b: &mut impl Bus) -> u16 {
        self.fetch(b) as u16 | (self.fetch(b) as u16) << 8
    }

    fn load(&mut self, b: &mut impl Bus, e: Ea, wide: bool) -> u16 {
        let lo = self.rd(b, e.0) as u16;
        if wide {
            lo | (self.rd(b, e.next()) as u16) << 8
        } else {
            lo
        }
    }
    fn store(&mut self, b: &mut impl Bus, e: Ea, v: u16, wide: bool) {
        self.wr(b, e.0, v as u8);
        if wide {
            self.wr(b, e.next(), (v >> 8) as u8);
        }
    }

    fn push8(&mut self, b: &mut impl Bus, v: u8) {
        self.wr(b, self.s as u32, v);
        self.s = self.s.wrapping_sub(1);
        if self.e {
            self.s = 0x100 | self.s & 0xff;
        }
    }
    fn pull8(&mut self, b: &mut impl Bus) -> u8 {
        self.s = self.s.wrapping_add(1);
        if self.e {
            self.s = 0x100 | self.s & 0xff;
        }
        self.rd(b, self.s as u32)
    }
    fn push(&mut self, b: &mut impl Bus, v: u16, wide: bool) {
        if wide {
            self.push8(b, (v >> 8) as u8);
        }
        self.push8(b, v as u8);
    }
    fn pull(&mut self, b: &mut impl Bus, wide: bool) -> u16 {
        let lo = self.pull8(b) as u16;
        if wide {
            lo | (self.pull8(b) as u16) << 8
        } else {
            lo
        }
    }

    fn flag(&mut self, f: u8, on: bool) {
        self.p = if on { self.p | f } else { self.p & !f };
    }
    fn nz(&mut self, v: u16, wide: bool) {
        self.flag(Z, v & if wide { 0xffff } else { 0xff } == 0);
        self.flag(N, v & if wide { 0x8000 } else { 0x80 } != 0);
    }
    fn wide_a(&self) -> bool {
        self.p & M == 0
    }
    fn wide_x(&self) -> bool {
        self.p & XF == 0
    }

    fn set_a(&mut self, v: u16) {
        let wide = self.wide_a();
        self.a = if wide { v } else { self.a & 0xff00 | v & 0xff };
        self.nz(v, wide);
    }
    /// Valore per un registro indice.
    fn index(&mut self, v: u16) -> u16 {
        let wide = self.wide_x();
        self.nz(v, wide);
        if wide {
            v
        } else {
            v & 0xff
        }
    }

    pub fn set_p(&mut self, v: u8) {
        self.p = v;
        if self.e {
            self.p |= M | XF;
        }
        if self.p & XF != 0 {
            self.x &= 0xff;
            self.y &= 0xff;
        }
    }

    // Modi di indirizzamento.

    fn direct(&mut self, b: &mut impl Bus, index: u16) -> u16 {
        let off = self.fetch(b) as u16;
        if self.d & 0xff != 0 {
            self.cycles += 6;
        }
        if self.e && self.d & 0xff == 0 {
            self.d | off.wrapping_add(index) & 0xff
        } else {
            self.d.wrapping_add(off).wrapping_add(index)
        }
    }
    fn dp(&mut self, b: &mut impl Bus, index: u16) -> Ea {
        Ea(self.direct(b, index) as u32, true)
    }
    fn pointer(&mut self, b: &mut impl Bus, at: u16) -> u16 {
        let next = if self.e && self.d & 0xff == 0 { at & 0xff00 | at.wrapping_add(1) & 0xff } else { at.wrapping_add(1) };
        self.rd(b, at as u32) as u16 | (self.rd(b, next as u32) as u16) << 8
    }
    fn data(&self, a: u16, index: u16) -> Ea {
        Ea((((self.dbr as u32) << 16 | a as u32) + index as u32) & 0xff_ffff, false)
    }
    fn long_pointer(&mut self, b: &mut impl Bus, index: u16) -> Ea {
        let at = self.direct(b, 0);
        let p = self.load(b, Ea(at as u32, true), true) as u32;
        let bank = self.rd(b, at.wrapping_add(2) as u32) as u32;
        Ea((bank << 16 | p).wrapping_add(index as u32) & 0xff_ffff, false)
    }
    fn stack_relative(&mut self, b: &mut impl Bus) -> u16 {
        let off = self.fetch(b) as u16;
        self.s.wrapping_add(off)
    }
    fn absolute(&mut self, b: &mut impl Bus, index: u16) -> Ea {
        let a = self.fetch16(b);
        self.data(a, index)
    }
    fn long(&mut self, b: &mut impl Bus, index: u16) -> Ea {
        let a = self.fetch16(b) as u32;
        let bank = self.fetch(b) as u32;
        Ea((bank << 16 | a).wrapping_add(index as u32) & 0xff_ffff, false)
    }

    /// Il modo delle operazioni sull'accumulatore, dai 5 bit bassi.
    fn group1(&mut self, b: &mut impl Bus, mode: u8) -> Ea {
        match mode {
            0x01 => {
                let at = self.direct(b, self.x);
                let p = self.pointer(b, at);
                self.data(p, 0)
            }
            0x03 => Ea(self.stack_relative(b) as u32, true),
            0x05 => self.dp(b, 0),
            0x07 => self.long_pointer(b, 0),
            0x09 => {
                let a = (self.pbr as u32) << 16 | self.pc as u32;
                self.pc = self.pc.wrapping_add(if self.wide_a() { 2 } else { 1 });
                Ea(a, false)
            }
            0x0d => self.absolute(b, 0),
            0x0f => self.long(b, 0),
            0x11 => {
                let at = self.direct(b, 0);
                let p = self.pointer(b, at);
                self.data(p, self.y)
            }
            0x12 => {
                let at = self.direct(b, 0);
                let p = self.pointer(b, at);
                self.data(p, 0)
            }
            0x13 => {
                let at = self.stack_relative(b);
                let p = self.load(b, Ea(at as u32, true), true);
                self.data(p, self.y)
            }
            0x15 => self.dp(b, self.x),
            0x17 => self.long_pointer(b, self.y),
            0x19 => self.absolute(b, self.y),
            0x1d => self.absolute(b, self.x),
            _ => self.long(b, self.x),
        }
    }

    fn adc(&mut self, v: u16, subtract: bool) {
        let wide = self.wide_a();
        let (bits, top) = if wide { (16, 0x8000u32) } else { (8, 0x80) };
        let max = (1u32 << bits) - 1;
        let a = self.a as u32 & max;
        let v = if subtract { !v as u32 & max } else { v as u32 & max };
        let mut carry = (self.p & C) as u32;
        let r;
        if self.p & D == 0 {
            r = a + v + carry;
            self.flag(V, !(a ^ v) & (a ^ r) & top != 0);
            self.flag(C, r > max);
        } else {
            let mut sum = 0i32;
            for k in (0..bits).step_by(4) {
                let mut n = (a >> k & 15) as i32 + (v >> k & 15) as i32 + carry as i32;
                if k == bits - 4 {
                    let raw = (sum + (n << k)) as u32;
                    self.flag(V, !(a ^ v) & (a ^ raw) & top != 0);
                }
                if subtract {
                    if n <= 15 {
                        n -= 6;
                    }
                    carry = (n > 15) as u32;
                } else {
                    if n > 9 {
                        n += 6;
                    }
                    carry = (n > 15) as u32;
                }
                sum += (n & 15) << k;
            }
            r = sum as u32;
            self.flag(C, carry != 0);
        }
        self.set_a((r & max) as u16);
    }

    fn compare(&mut self, reg: u16, v: u16, wide: bool) {
        let max = if wide { 0xffff } else { 0xff };
        let (a, v) = (reg & max, v & max);
        self.flag(C, a >= v);
        self.nz(a.wrapping_sub(v), wide);
    }

    /// ASL, ROL, LSR, ROR, DEC, INC secondo `op` (i tre bit alti del codice).
    fn modify(&mut self, op: u8, v: u16, wide: bool) -> u16 {
        let top = if wide { 0x8000 } else { 0x80 };
        let c = (self.p & C) as u16;
        let r = match op {
            0 | 1 => {
                self.flag(C, v & top != 0);
                v << 1 | if op == 1 { c } else { 0 }
            }
            2 | 3 => {
                self.flag(C, v & 1 != 0);
                v >> 1 | if op == 3 && c != 0 { top } else { 0 }
            }
            6 => v.wrapping_sub(1),
            _ => v.wrapping_add(1),
        };
        let r = if wide { r } else { r & 0xff };
        self.nz(r, wide);
        r
    }

    fn rmw(&mut self, b: &mut impl Bus, e: Ea, op: u8) {
        let wide = self.wide_a();
        let v = self.load(b, e, wide);
        let r = self.modify(op, v, wide);
        self.cycles += 6;
        self.store(b, e, r, wide);
    }

    fn bit(&mut self, b: &mut impl Bus, e: Ea) {
        let wide = self.wide_a();
        let v = self.load(b, e, wide);
        let shift = if wide { 8 } else { 0 };
        self.p = self.p & !(N | V) | (v >> shift) as u8 & (N | V);
        self.flag(Z, v & self.a & if wide { 0xffff } else { 0xff } == 0);
    }

    fn test_set(&mut self, b: &mut impl Bus, e: Ea, set: bool) {
        let wide = self.wide_a();
        let v = self.load(b, e, wide);
        let a = if wide { self.a } else { self.a & 0xff };
        self.flag(Z, v & a == 0);
        self.store(b, e, if set { v | a } else { v & !a }, wide);
    }

    fn branch(&mut self, b: &mut impl Bus, take: bool) {
        let d = self.fetch(b) as i8;
        if take {
            self.pc = self.pc.wrapping_add(d as u16);
            self.cycles += 6;
        }
    }

    /// Salta al vettore di un'interruzione, salvando lo stato.
    fn vector(&mut self, b: &mut impl Bus, native: u16, emulation: u16, brk: bool) {
        if !self.e {
            self.push8(b, self.pbr);
        }
        self.push(b, self.pc, true);
        let p = if self.e && !brk { self.p & !XF } else { self.p };
        self.push8(b, p);
        self.p = (self.p | I) & !D;
        self.pbr = 0;
        let at = if self.e { emulation } else { native } as u32;
        self.pc = self.load(b, Ea(at, true), true);
    }

    pub fn nmi(&mut self, b: &mut impl Bus) {
        self.waiting = false;
        self.vector(b, 0xffea, 0xfffa, false);
    }

    /// Linea IRQ alta: sveglia da WAI e salta se non mascherata.
    pub fn irq(&mut self, b: &mut impl Bus) {
        self.waiting = false;
        if self.p & I == 0 {
            self.vector(b, 0xffee, 0xfffe, false);
        }
    }

    /// Un'istruzione; ritorna i battiti del clock principale spesi (approssimati).
    pub fn step(&mut self, b: &mut impl Bus) -> u32 {
        if self.waiting || self.stopped {
            return 8;
        }
        self.cycles = 6;
        let op = self.fetch(b);
        let (wa, wx) = (self.wide_a(), self.wide_x());
        let mode = op & 0x1f;
        if matches!(mode, 0x01 | 0x03 | 0x05 | 0x07 | 0x09 | 0x0d | 0x0f | 0x11 | 0x12 | 0x13 | 0x15 | 0x17 | 0x19 | 0x1d | 0x1f) && op != 0x89 {
            let e = self.group1(b, mode);
            if op >> 5 == 4 {
                self.store(b, e, self.a, wa);
            } else {
                let v = self.load(b, e, wa);
                match op >> 5 {
                    0 => self.set_a(self.a | v),
                    1 => self.set_a(self.a & v),
                    2 => self.set_a(self.a ^ v),
                    3 => self.adc(v, false),
                    5 => self.set_a(v),
                    6 => self.compare(self.a, v, wa),
                    _ => self.adc(v, true),
                }
            }
            return self.cycles;
        }
        match op {
            0x06 | 0x26 | 0x46 | 0x66 | 0xc6 | 0xe6 => {
                let e = self.dp(b, 0);
                self.rmw(b, e, op >> 5);
            }
            0x0e | 0x2e | 0x4e | 0x6e | 0xce | 0xee => {
                let e = self.absolute(b, 0);
                self.rmw(b, e, op >> 5);
            }
            0x16 | 0x36 | 0x56 | 0x76 | 0xd6 | 0xf6 => {
                let e = self.dp(b, self.x);
                self.rmw(b, e, op >> 5);
            }
            0x1e | 0x3e | 0x5e | 0x7e | 0xde | 0xfe => {
                let e = self.absolute(b, self.x);
                self.rmw(b, e, op >> 5);
            }
            0x0a | 0x2a | 0x4a | 0x6a | 0x1a | 0x3a => {
                let kind = match op {
                    0x1a => 7,
                    0x3a => 6,
                    _ => op >> 5,
                };
                let v = if wa { self.a } else { self.a & 0xff };
                let r = self.modify(kind, v, wa);
                self.a = if wa { r } else { self.a & 0xff00 | r };
            }
            0x04 | 0x14 => {
                let e = self.dp(b, 0);
                self.test_set(b, e, op == 0x04);
            }
            0x0c | 0x1c => {
                let e = self.absolute(b, 0);
                self.test_set(b, e, op == 0x0c);
            }
            0x24 => {
                let e = self.dp(b, 0);
                self.bit(b, e);
            }
            0x2c => {
                let e = self.absolute(b, 0);
                self.bit(b, e);
            }
            0x34 => {
                let e = self.dp(b, self.x);
                self.bit(b, e);
            }
            0x3c => {
                let e = self.absolute(b, self.x);
                self.bit(b, e);
            }
            0x89 => {
                // BIT immediato tocca solo Z.
                let e = self.group1(b, 0x09);
                let v = self.load(b, e, wa);
                self.flag(Z, v & self.a & if wa { 0xffff } else { 0xff } == 0);
            }
            0x64 | 0x74 | 0x9c | 0x9e => {
                let e = match op {
                    0x64 => self.dp(b, 0),
                    0x74 => self.dp(b, self.x),
                    0x9c => self.absolute(b, 0),
                    _ => self.absolute(b, self.x),
                };
                self.store(b, e, 0, wa);
            }
            0x84 | 0x86 | 0x8c | 0x8e | 0x94 | 0x96 => {
                let e = match op {
                    0x84 | 0x86 => self.dp(b, 0),
                    0x8c | 0x8e => self.absolute(b, 0),
                    0x94 => self.dp(b, self.x),
                    _ => self.dp(b, self.y),
                };
                let v = if op & 2 != 0 { self.x } else { self.y };
                self.store(b, e, v, wx);
            }
            0xa0 | 0xa2 | 0xc0 | 0xe0 => {
                let lo = self.fetch(b) as u16;
                let v = if wx { lo | (self.fetch(b) as u16) << 8 } else { lo };
                match op {
                    0xa0 => self.y = self.index(v),
                    0xa2 => self.x = self.index(v),
                    0xc0 => self.compare(self.y, v, wx),
                    _ => self.compare(self.x, v, wx),
                }
            }
            0xa4 | 0xac | 0xb4 | 0xbc | 0xa6 | 0xae | 0xb6 | 0xbe | 0xc4 | 0xcc | 0xe4 | 0xec => {
                let e = match op {
                    0xa4 | 0xa6 | 0xc4 | 0xe4 => self.dp(b, 0),
                    0xac | 0xae | 0xcc | 0xec => self.absolute(b, 0),
                    0xb4 => self.dp(b, self.x),
                    0xb6 => self.dp(b, self.y),
                    0xbc => self.absolute(b, self.x),
                    _ => self.absolute(b, self.y),
                };
                let v = self.load(b, e, wx);
                match op {
                    0xa4 | 0xac | 0xb4 | 0xbc => self.y = self.index(v),
                    0xa6 | 0xae | 0xb6 | 0xbe => self.x = self.index(v),
                    0xc4 | 0xcc => self.compare(self.y, v, wx),
                    _ => self.compare(self.x, v, wx),
                }
            }
            0x10 => self.branch(b, self.p & N == 0),
            0x30 => self.branch(b, self.p & N != 0),
            0x50 => self.branch(b, self.p & V == 0),
            0x70 => self.branch(b, self.p & V != 0),
            0x80 => self.branch(b, true),
            0x90 => self.branch(b, self.p & C == 0),
            0xb0 => self.branch(b, self.p & C != 0),
            0xd0 => self.branch(b, self.p & Z == 0),
            0xf0 => self.branch(b, self.p & Z != 0),
            0x82 => {
                let d = self.fetch16(b);
                self.pc = self.pc.wrapping_add(d);
            }
            0x4c => self.pc = self.fetch16(b),
            0x5c => {
                let a = self.fetch16(b);
                self.pbr = self.fetch(b);
                self.pc = a;
            }
            0x6c => {
                let at = self.fetch16(b);
                self.pc = self.load(b, Ea(at as u32, true), true);
            }
            0x7c | 0xfc => {
                let at = self.fetch16(b).wrapping_add(self.x);
                if op == 0xfc {
                    self.push(b, self.pc.wrapping_sub(1), true);
                }
                let bank = (self.pbr as u32) << 16;
                let lo = self.rd(b, bank | at as u32) as u16;
                self.pc = lo | (self.rd(b, bank | at.wrapping_add(1) as u32) as u16) << 8;
            }
            0xdc => {
                let at = self.fetch16(b);
                self.pc = self.load(b, Ea(at as u32, true), true);
                self.pbr = self.rd(b, at.wrapping_add(2) as u32);
            }
            0x20 => {
                let a = self.fetch16(b);
                self.push(b, self.pc.wrapping_sub(1), true);
                self.pc = a;
            }
            0x22 => {
                let a = self.fetch16(b);
                self.push8(b, self.pbr);
                let bank = self.fetch(b);
                self.push(b, self.pc.wrapping_sub(1), true);
                (self.pc, self.pbr) = (a, bank);
            }
            0x60 => self.pc = self.pull(b, true).wrapping_add(1),
            0x6b => {
                self.pc = self.pull(b, true).wrapping_add(1);
                self.pbr = self.pull8(b);
            }
            0x40 => {
                let p = self.pull8(b);
                self.set_p(p);
                self.pc = self.pull(b, true);
                if !self.e {
                    self.pbr = self.pull8(b);
                }
            }
            0x00 => {
                self.pc = self.pc.wrapping_add(1);
                self.vector(b, 0xffe6, 0xfffe, true);
            }
            0x02 => {
                self.pc = self.pc.wrapping_add(1);
                self.vector(b, 0xffe4, 0xfff4, true);
            }
            0x48 => self.push(b, self.a, wa),
            0x68 => {
                let v = self.pull(b, wa);
                self.set_a(v);
            }
            0xda => self.push(b, self.x, wx),
            0x5a => self.push(b, self.y, wx),
            0xfa => {
                let v = self.pull(b, wx);
                self.x = self.index(v);
            }
            0x7a => {
                let v = self.pull(b, wx);
                self.y = self.index(v);
            }
            0x08 => self.push8(b, self.p),
            0x28 => {
                let p = self.pull8(b);
                self.set_p(p);
            }
            0x8b => self.push8(b, self.dbr),
            0x4b => self.push8(b, self.pbr),
            0xab => {
                self.dbr = self.pull8(b);
                self.nz(self.dbr as u16, false);
            }
            0x0b => self.push(b, self.d, true),
            0x2b => {
                self.d = self.pull(b, true);
                self.nz(self.d, true);
            }
            0xf4 => {
                let v = self.fetch16(b);
                self.push(b, v, true);
            }
            0xd4 => {
                let at = self.direct(b, 0);
                let v = self.load(b, Ea(at as u32, true), true);
                self.push(b, v, true);
            }
            0x62 => {
                let d = self.fetch16(b);
                self.push(b, self.pc.wrapping_add(d), true);
            }
            0xaa => self.x = self.index(self.a),
            0xa8 => self.y = self.index(self.a),
            0x8a => self.set_a(self.x),
            0x98 => self.set_a(self.y),
            0x9b => self.y = self.index(self.x),
            0xbb => self.x = self.index(self.y),
            0xba => self.x = self.index(self.s),
            0x9a => self.s = if self.e { 0x100 | self.x & 0xff } else { self.x },
            0x1b => self.s = if self.e { 0x100 | self.a & 0xff } else { self.a },
            0x3b => {
                self.a = self.s;
                self.nz(self.a, true);
            }
            0x5b => {
                self.d = self.a;
                self.nz(self.d, true);
            }
            0x7b => {
                self.a = self.d;
                self.nz(self.a, true);
            }
            0xeb => {
                self.a = self.a.swap_bytes();
                self.nz(self.a, false);
            }
            0xfb => {
                let c = self.p & C != 0;
                self.flag(C, self.e);
                self.e = c;
                if c {
                    self.s = 0x100 | self.s & 0xff;
                }
                self.set_p(self.p);
            }
            0x18 => self.p &= !C,
            0x38 => self.p |= C,
            0x58 => self.p &= !I,
            0x78 => self.p |= I,
            0xb8 => self.p &= !V,
            0xd8 => self.p &= !D,
            0xf8 => self.p |= D,
            0xc2 => {
                let v = self.fetch(b);
                self.set_p(self.p & !v);
            }
            0xe2 => {
                let v = self.fetch(b);
                self.set_p(self.p | v);
            }
            0xe8 => self.x = self.index(self.x.wrapping_add(1)),
            0xc8 => self.y = self.index(self.y.wrapping_add(1)),
            0xca => self.x = self.index(self.x.wrapping_sub(1)),
            0x88 => self.y = self.index(self.y.wrapping_sub(1)),
            0x42 => {
                self.fetch(b);
            }
            0xcb => self.waiting = true,
            0xdb => self.stopped = true,
            // MVN e MVP: un byte per volta, l'istruzione si ripete.
            0x54 | 0x44 => {
                self.dbr = self.fetch(b);
                let src = (self.fetch(b) as u32) << 16;
                let v = self.rd(b, src | self.x as u32);
                self.wr(b, (self.dbr as u32) << 16 | self.y as u32, v);
                let step = if op == 0x54 { 1 } else { 0xffff };
                let mask = if wx { 0xffff } else { 0xff };
                self.x = self.x.wrapping_add(step) & mask;
                self.y = self.y.wrapping_add(step) & mask;
                self.a = self.a.wrapping_sub(1);
                if self.a != 0xffff {
                    self.pc = self.pc.wrapping_sub(3);
                }
            }
            0xea => {}
            _ => {}
        }
        self.cycles
    }
}
