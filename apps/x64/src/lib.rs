//! Il processore x86-64 come lo vede un programma: registri interi, x87, SSE2, `syscall`. Niente MMX, AVX, né istruzioni di
//! sistema: CPUID dichiara un x86-64 di base, e librerie e compilatori si regolano su quello. Memoria data da `Bus`.
#![no_std]

pub mod jit;
mod sse;

/// La memoria del programma. `n` è 1, 2, 4 o 8.
pub trait Bus {
    fn load(&mut self, a: u64, n: u32) -> u64;
    fn store(&mut self, a: u64, n: u32, v: u64);
    /// Vero se un accesso è fallito: le istruzioni ripetute si fermano senza contare quel giro.
    fn stopped(&self) -> bool {
        false
    }
}

/// Perché `step` chiede aiuto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stop {
    /// `syscall`: `ip` è già oltre.
    Syscall,
    /// Errore, col numero dell'eccezione: 0 divisione, 3 `int3`, 6 istruzione sconosciuta, 13 vietata.
    Fault(u8),
}

pub const RAX: usize = 0;
pub const RCX: usize = 1;
pub const RDX: usize = 2;
pub const RBX: usize = 3;
pub const RSP: usize = 4;
pub const RBP: usize = 5;
pub const RSI: usize = 6;
pub const RDI: usize = 7;

pub const CF: u64 = 1;
pub const PF: u64 = 1 << 2;
pub const AF: u64 = 1 << 4;
pub const ZF: u64 = 1 << 6;
pub const SF: u64 = 1 << 7;
pub const DF: u64 = 1 << 10;
pub const OF: u64 = 1 << 11;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Cpu {
    pub r: [u64; 16],
    pub ip: u64,
    pub flags: u64,
    pub fs: u64,
    pub gs: u64,
    pub x: [u128; 16],
    pub mxcsr: u32,
    pub x87: x86cpu::Fpu,
    /// Per `rdtsc`: un conto che sale a ogni lettura.
    pub ticks: u64,
}

/// L'operando del byte ModRM: un registro, o un indirizzo (relativo a `ip` se il secondo è vero).
#[derive(Clone, Copy)]
pub(crate) enum Rm {
    Reg(usize),
    Mem(u64, bool),
}

/// I prefissi dell'istruzione.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ins {
    pub rex: u8,
    /// 0x66.
    pub o16: bool,
    /// 0xF2 o 0xF3.
    pub rep: u8,
    /// 0x67.
    pub a32: bool,
    /// 0x64 o 0x65.
    pub seg: u8,
}

impl Ins {
    pub fn size(&self) -> u32 {
        if self.rex & 8 != 0 { 8 } else if self.o16 { 2 } else { 4 }
    }
}

pub(crate) fn mask(n: u32) -> u64 {
    u64::MAX >> (64 - 8 * n)
}

pub(crate) fn sext(v: u64, n: u32) -> u64 {
    let s = 64 - 8 * n;
    ((v << s) as i64 >> s) as u64
}

fn sign(n: u32) -> u64 {
    1 << (8 * n - 1)
}

impl Cpu {
    fn fetch<B: Bus>(&mut self, b: &mut B, n: u32) -> u64 {
        let v = b.load(self.ip, n);
        self.ip = self.ip.wrapping_add(n as u64);
        v
    }
    /// Un immediato col segno; a 64 bit è di 4 byte.
    fn imm<B: Bus>(&mut self, b: &mut B, n: u32) -> u64 {
        let n = n.min(4);
        sext(self.fetch(b, n), n)
    }

    /// Un registro di `n` byte. Senza REX, 4-7 a un byte sono AH CH DH BH.
    pub(crate) fn reg(&self, i: &Ins, g: usize, n: u32) -> u64 {
        if n == 1 && i.rex == 0 && g >= 4 && g < 8 { self.r[g - 4] >> 8 & 0xFF } else { self.r[g] & mask(n) }
    }
    pub(crate) fn set_reg(&mut self, i: &Ins, g: usize, n: u32, v: u64) {
        match n {
            1 if i.rex == 0 && g >= 4 && g < 8 => self.r[g - 4] = self.r[g - 4] & !0xFF00 | (v & 0xFF) << 8,
            1 | 2 => self.r[g] = self.r[g] & !mask(n) | v & mask(n),
            // A 32 bit la metà alta si azzera.
            _ => self.r[g] = v & mask(n),
        }
    }

    pub(crate) fn modrm<B: Bus>(&mut self, b: &mut B, i: &Ins) -> (usize, Rm) {
        let m = self.fetch(b, 1) as u8;
        let (md, rm) = (m >> 6, (m & 7) as usize);
        let g = (m >> 3 & 7) as usize | (i.rex as usize & 4) << 1;
        let ext = (i.rex as usize & 1) << 3;
        if md == 3 {
            return (g, Rm::Reg(rm | ext));
        }
        let mut rel = false;
        let mut at = if rm == 4 {
            let s = self.fetch(b, 1) as usize;
            let (x, base) = (s >> 3 & 7 | (i.rex as usize & 2) << 2, s & 7);
            let index = if x == 4 { 0 } else { self.r[x] << (s >> 6) };
            index.wrapping_add(if base == 5 && md == 0 { self.imm(b, 4) } else { self.r[base | ext] })
        } else if rm == 5 && md == 0 {
            rel = true;
            self.imm(b, 4)
        } else {
            self.r[rm | ext]
        };
        if md == 1 {
            at = at.wrapping_add(self.imm(b, 1));
        } else if md == 2 {
            at = at.wrapping_add(self.imm(b, 4));
        }
        (g, Rm::Mem(at, rel))
    }

    /// L'indirizzo vero. Gli immediati vanno letti prima: quello relativo parte dall'istruzione dopo.
    pub(crate) fn ea(&self, i: &Ins, at: u64, rel: bool) -> u64 {
        let mut a = if rel { at.wrapping_add(self.ip) } else { at };
        if i.a32 {
            a &= 0xFFFF_FFFF;
        }
        a.wrapping_add(match i.seg {
            0x64 => self.fs,
            0x65 => self.gs,
            _ => 0,
        })
    }
    pub(crate) fn get<B: Bus>(&self, b: &mut B, i: &Ins, m: Rm, n: u32) -> u64 {
        match m {
            Rm::Reg(g) => self.reg(i, g, n),
            Rm::Mem(a, rel) => b.load(self.ea(i, a, rel), n),
        }
    }
    pub(crate) fn put<B: Bus>(&mut self, b: &mut B, i: &Ins, m: Rm, n: u32, v: u64) {
        match m {
            Rm::Reg(g) => self.set_reg(i, g, n, v),
            Rm::Mem(a, rel) => b.store(self.ea(i, a, rel), n, v & mask(n)),
        }
    }

    fn push<B: Bus>(&mut self, b: &mut B, v: u64) {
        self.r[RSP] = self.r[RSP].wrapping_sub(8);
        b.store(self.r[RSP], 8, v);
    }
    fn pop<B: Bus>(&mut self, b: &mut B) -> u64 {
        let v = b.load(self.r[RSP], 8);
        self.r[RSP] = self.r[RSP].wrapping_add(8);
        v
    }

    pub(crate) fn flag(&mut self, f: u64, on: bool) {
        self.flags = if on { self.flags | f } else { self.flags & !f };
    }
    /// ZF, SF e PF del risultato.
    fn szp(&mut self, r: u64, n: u32) {
        self.flag(ZF, r & mask(n) == 0);
        self.flag(SF, r & sign(n) != 0);
        self.flag(PF, (r as u8).count_ones() % 2 == 0);
    }
    /// ADD OR ADC SBB AND SUB XOR CMP, coi loro flag.
    fn alu(&mut self, f: u8, a: u64, x: u64, n: u32) -> u64 {
        let (a, x, c) = (a & mask(n), x & mask(n), self.flags & CF);
        let (r, cf, of) = match f {
            0 | 2 => {
                let c = if f == 2 { c } else { 0 };
                let t = a as u128 + x as u128 + c as u128;
                let r = t as u64 & mask(n);
                (r, t > mask(n) as u128, !(a ^ x) & (a ^ r) & sign(n) != 0)
            }
            3 | 5 | 7 => {
                let c = if f == 3 { c } else { 0 };
                let r = a.wrapping_sub(x).wrapping_sub(c) & mask(n);
                (r, (x as u128 + c as u128) > a as u128, (a ^ x) & (a ^ r) & sign(n) != 0)
            }
            1 => (a | x, false, false),
            4 => (a & x, false, false),
            _ => (a ^ x, false, false),
        };
        self.flag(CF, cf);
        self.flag(OF, of);
        self.flag(AF, (a ^ x ^ r) & 0x10 != 0);
        self.szp(r, n);
        r
    }
    /// ROL ROR RCL RCR SHL SHR SHL SAR.
    fn shift(&mut self, f: usize, a: u64, count: u64, n: u32) -> u64 {
        let bits = 8 * n;
        let c = (count & if n == 8 { 63 } else { 31 }) as u32;
        if c == 0 {
            return a;
        }
        let a = a & mask(n);
        let top = |r: u64| r & sign(n) != 0;
        let (r, cf) = match f {
            0 | 1 => {
                let k = if f == 0 { c % bits } else { (bits - c % bits) % bits };
                let r = if k == 0 { a } else { (a << k | a >> (bits - k)) & mask(n) };
                (r, if f == 0 { r & 1 != 0 } else { top(r) })
            }
            2 | 3 => {
                let w = bits + 1;
                let k = if f == 2 { c % w } else { (w - c % w) % w };
                let v = a as u128 | ((self.flags & CF) as u128) << bits;
                let v = if k == 0 { v } else { v << k | v >> (w - k) };
                (v as u64 & mask(n), v >> bits & 1 != 0)
            }
            4 | 6 => {
                let v = (a as u128) << c;
                (v as u64 & mask(n), v >> bits & 1 != 0)
            }
            5 => (if c < 64 { a >> c } else { 0 }, a >> (c - 1) & 1 != 0),
            _ => {
                let s = sext(a, n) as i64;
                ((s >> c.min(63)) as u64 & mask(n), s >> (c - 1).min(63) & 1 != 0)
            }
        };
        self.flag(CF, cf);
        self.flag(OF, match f {
            0 | 2 | 4 | 6 => top(r) != cf,
            1 | 3 => top(r) != (r & sign(n) >> 1 != 0),
            5 => top(a),
            _ => false,
        });
        if f >= 4 {
            self.szp(r, n);
        }
        r
    }
    fn imul(&mut self, a: u64, x: u64, n: u32) -> u64 {
        let t = sext(a, n) as i64 as i128 * sext(x, n) as i64 as i128;
        let r = t as u64 & mask(n);
        let over = sext(r, n) as i64 as i128 != t;
        self.flag(CF, over);
        self.flag(OF, over);
        r
    }
    fn cond(&self, op: u8) -> bool {
        let f = self.flags;
        let has = |x| f & x != 0;
        let v = match op >> 1 & 7 {
            0 => has(OF),
            1 => has(CF),
            2 => has(ZF),
            3 => has(CF | ZF),
            4 => has(SF),
            5 => has(PF),
            6 => has(SF) != has(OF),
            _ => has(ZF) || has(SF) != has(OF),
        };
        v != (op & 1 != 0)
    }

    /// D8-DF: li esegue il coprocessore di `x86cpu`, a cui si prestano flag, AX e l'operando.
    fn x87<B: Bus>(&mut self, b: &mut B, i: &Ins, op: u8) {
        struct At<'a, B>(&'a mut B, u64);
        impl<B: Bus> x86cpu::Bus for At<'_, B> {
            fn read(&mut self, a: u32) -> u8 {
                self.0.load(self.1.wrapping_add(a as u64), 1) as u8
            }
            fn write(&mut self, a: u32, v: u8) {
                self.0.store(self.1.wrapping_add(a as u64), 1, v as u64)
            }
            fn load(&mut self, a: u32, n: u32) -> u32 {
                self.0.load(self.1.wrapping_add(a as u64), n) as u32
            }
            fn store(&mut self, a: u32, n: u32, v: u32) {
                self.0.store(self.1.wrapping_add(a as u64), n, v as u64)
            }
        }
        let byte = b.load(self.ip, 1) as u8;
        let at = match self.modrm(b, i).1 {
            Rm::Mem(a, rel) => self.ea(i, a, rel),
            Rm::Reg(_) => 0,
        };
        let mut c = x86cpu::Cpu { flags: self.flags as u32, fpu: self.x87, ..Default::default() };
        c.r[0] = self.r[RAX] as u32;
        c.x87(&mut At(b, at), op, byte);
        self.x87 = c.fpu;
        self.flags = c.flags as u64;
        self.r[RAX] = self.r[RAX] & !0xFFFF | c.r[0] as u64 & 0xFFFF;
    }

    /// MOVS CMPS STOS LODS SCAS.
    fn string<B: Bus>(&mut self, b: &mut B, i: &Ins, op: u8, n: u32, start: u64) {
        let d = if self.flags & DF != 0 { (n as u64).wrapping_neg() } else { n as u64 };
        let mut left = 4096;
        while i.rep == 0 || self.r[RCX] != 0 {
            if left == 0 {
                self.ip = start;
                return;
            }
            left -= 1;
            let (src, dst) = (self.ea(i, self.r[RSI], false), self.r[RDI]);
            let ax = self.r[RAX] & mask(n);
            let (mut si, mut di) = (false, false);
            match op & !1 {
                0xA4 => {
                    let x = b.load(src, n);
                    b.store(dst, n, x);
                    (si, di) = (true, true);
                }
                0xA6 => {
                    let (x, y) = (b.load(src, n), b.load(dst, n));
                    self.alu(7, x, y, n);
                    (si, di) = (true, true);
                }
                0xAA => {
                    b.store(dst, n, ax);
                    di = true;
                }
                0xAC => {
                    let x = b.load(src, n);
                    self.set_reg(i, RAX, n, x);
                    si = true;
                }
                _ => {
                    let y = b.load(dst, n);
                    self.alu(7, ax, y, n);
                    di = true;
                }
            }
            if b.stopped() {
                return;
            }
            if si {
                self.r[RSI] = self.r[RSI].wrapping_add(d);
            }
            if di {
                self.r[RDI] = dst.wrapping_add(d);
            }
            if i.rep == 0 {
                break;
            }
            self.r[RCX] -= 1;
            if matches!(op & !1, 0xA6 | 0xAE) && (self.flags & ZF != 0) != (i.rep == 0xF3) {
                break;
            }
        }
    }

    /// Esegue un'istruzione. Con un errore `ip` resta dov'era.
    pub fn step<B: Bus>(&mut self, b: &mut B) -> Result<(), Stop> {
        let start = self.ip;
        let r = self.one(b, start);
        if let Err(Stop::Fault(_)) = r {
            self.ip = start;
        }
        r
    }

    fn one<B: Bus>(&mut self, b: &mut B, start: u64) -> Result<(), Stop> {
        let mut i = Ins::default();
        let mut left = 14;
        let op = loop {
            let p = self.fetch(b, 1) as u8;
            match p {
                0x66 => i.o16 = true,
                0x67 => i.a32 = true,
                0xF2 | 0xF3 => i.rep = p,
                0x64 | 0x65 => i.seg = p,
                0xF0 | 0x26 | 0x2E | 0x36 | 0x3E => {}
                0x40..=0x4F => {
                    // REX vale solo se è l'ultimo prefisso.
                    i.rex = p;
                    let p = self.fetch(b, 1) as u8;
                    break p;
                }
                _ => break p,
            }
            left -= 1;
            if left == 0 {
                return Err(Stop::Fault(13));
            }
        };
        let v = i.size();
        // Nei codici a coppie il bit basso dice se l'operando è un byte.
        let w = if op & 1 == 0 { 1 } else { v };
        let low = (op & 7) as usize | (i.rex as usize & 1) << 3;
        match op {
            0x00..=0x3F if op & 7 < 6 && op != 0x0F => {
                let f = op >> 3;
                let (dst, x) = match op & 7 {
                    0 | 1 => {
                        let (g, m) = self.modrm(b, &i);
                        (m, self.reg(&i, g, w))
                    }
                    2 | 3 => {
                        let (g, m) = self.modrm(b, &i);
                        (Rm::Reg(g), self.get(b, &i, m, w))
                    }
                    _ => (Rm::Reg(RAX), self.imm(b, w)),
                };
                let a = self.get(b, &i, dst, w);
                let r = self.alu(f, a, x, w);
                if f != 7 {
                    self.put(b, &i, dst, w, r);
                }
            }
            0x0F => return self.two(b, &i),
            0x50..=0x57 => self.push(b, self.r[low]),
            0x58..=0x5F => self.r[low] = self.pop(b),
            0x63 => {
                let (g, m) = self.modrm(b, &i);
                let x = self.get(b, &i, m, 4);
                self.set_reg(&i, g, v, sext(x, 4));
            }
            0x68 | 0x6A => {
                let x = self.imm(b, if op == 0x68 { 4 } else { 1 });
                self.push(b, x);
            }
            0x69 | 0x6B => {
                let (g, m) = self.modrm(b, &i);
                let x = self.imm(b, if op == 0x69 { v } else { 1 });
                let a = self.get(b, &i, m, v);
                let r = self.imul(a, x, v);
                self.set_reg(&i, g, v, r);
            }
            0x70..=0x7F => {
                let d = self.imm(b, 1);
                if self.cond(op) {
                    self.ip = self.ip.wrapping_add(d);
                }
            }
            0x80 | 0x81 | 0x83 => {
                let (f, m) = self.modrm(b, &i);
                let x = self.imm(b, if op == 0x81 { v } else { 1 });
                let a = self.get(b, &i, m, w);
                let r = self.alu(f as u8 & 7, a, x, w);
                if f & 7 != 7 {
                    self.put(b, &i, m, w, r);
                }
            }
            0x84 | 0x85 => {
                let (g, m) = self.modrm(b, &i);
                let a = self.get(b, &i, m, w);
                self.alu(4, a, self.reg(&i, g, w), w);
            }
            0x86 | 0x87 => {
                let (g, m) = self.modrm(b, &i);
                let (a, x) = (self.get(b, &i, m, w), self.reg(&i, g, w));
                self.put(b, &i, m, w, x);
                self.set_reg(&i, g, w, a);
            }
            0x88 | 0x89 => {
                let (g, m) = self.modrm(b, &i);
                let x = self.reg(&i, g, w);
                self.put(b, &i, m, w, x);
            }
            0x8A | 0x8B => {
                let (g, m) = self.modrm(b, &i);
                let x = self.get(b, &i, m, w);
                self.set_reg(&i, g, w, x);
            }
            0x8D => {
                let (g, Rm::Mem(a, rel)) = self.modrm(b, &i) else { return Err(Stop::Fault(6)) };
                let a = self.ea(&Ins { seg: 0, ..i }, a, rel);
                self.set_reg(&i, g, v, a);
            }
            0x8F => {
                let x = self.pop(b);
                let (_, m) = self.modrm(b, &i);
                self.put(b, &i, m, 8, x);
            }
            0x90..=0x97 => {
                if low != 0 {
                    let (a, x) = (self.reg(&i, RAX, v), self.reg(&i, low, v));
                    self.set_reg(&i, RAX, v, x);
                    self.set_reg(&i, low, v, a);
                }
            }
            // CBW CWDE CDQE.
            0x98 => {
                let x = sext(self.r[RAX], v / 2);
                self.set_reg(&i, RAX, v, x);
            }
            // CWD CDQ CQO.
            0x99 => {
                let x = if self.r[RAX] & sign(v) != 0 { u64::MAX } else { 0 };
                self.set_reg(&i, RDX, v, x);
            }
            0x9B => {}
            0xD8..=0xDF => self.x87(b, &i, op),
            0x9C => self.push(b, self.flags | 2),
            0x9D => self.flags = self.pop(b) & 0x24_0CD5 | 0x202,
            0x9E => self.flags = self.flags & !0xD5 | self.r[RAX] >> 8 & 0xD5,
            0x9F => self.r[RAX] = self.r[RAX] & !0xFF00 | (self.flags & 0xD5 | 2) << 8,
            0xA4..=0xA7 | 0xAA..=0xAF => self.string(b, &i, op, w, start),
            0xA8 | 0xA9 => {
                let x = self.imm(b, w);
                self.alu(4, self.r[RAX], x, w);
            }
            0xB0..=0xB7 => {
                let x = self.fetch(b, 1);
                self.set_reg(&i, low, 1, x);
            }
            0xB8..=0xBF => {
                let x = self.fetch(b, v);
                self.set_reg(&i, low, v, x);
            }
            0xC0 | 0xC1 | 0xD0..=0xD3 => {
                let (f, m) = self.modrm(b, &i);
                let c = match op {
                    0xC0 | 0xC1 => self.fetch(b, 1),
                    0xD0 | 0xD1 => 1,
                    _ => self.r[RCX] & 0xFF,
                };
                let a = self.get(b, &i, m, w);
                let r = self.shift(f & 7, a, c, w);
                self.put(b, &i, m, w, r);
            }
            0xC2 | 0xC3 => {
                let n = if op == 0xC2 { self.fetch(b, 2) } else { 0 };
                self.ip = self.pop(b);
                self.r[RSP] = self.r[RSP].wrapping_add(n);
            }
            0xC6 | 0xC7 => {
                let (_, m) = self.modrm(b, &i);
                let x = self.imm(b, w);
                self.put(b, &i, m, w, x);
            }
            0xC9 => {
                self.r[RSP] = self.r[RBP];
                self.r[RBP] = self.pop(b);
            }
            0xCC => return Err(Stop::Fault(3)),
            0xE8 | 0xE9 | 0xEB => {
                let d = self.imm(b, if op == 0xEB { 1 } else { 4 });
                if op == 0xE8 {
                    self.push(b, self.ip);
                }
                self.ip = self.ip.wrapping_add(d);
            }
            // LOOPNE LOOPE LOOP JRCXZ.
            0xE0..=0xE3 => {
                let d = self.imm(b, 1);
                let go = if op == 0xE3 {
                    self.r[RCX] == 0
                } else {
                    self.r[RCX] = self.r[RCX].wrapping_sub(1);
                    self.r[RCX] != 0 && (op == 0xE2 || (self.flags & ZF != 0) == (op == 0xE1))
                };
                if go {
                    self.ip = self.ip.wrapping_add(d);
                }
            }
            0xF5 => self.flags ^= CF,
            0xF8 | 0xF9 => self.flag(CF, op == 0xF9),
            0xFC | 0xFD => self.flag(DF, op == 0xFD),
            0xF6 | 0xF7 => {
                let (f, m) = self.modrm(b, &i);
                let f = f & 7;
                let x = if f < 2 { self.imm(b, w) } else { 0 };
                let a = self.get(b, &i, m, w);
                match f {
                    0 | 1 => {
                        self.alu(4, a, x, w);
                    }
                    2 => self.put(b, &i, m, w, !a),
                    3 => {
                        let r = self.alu(5, 0, a, w);
                        self.put(b, &i, m, w, r);
                    }
                    _ => self.muldiv(&i, f, a, w)?,
                }
            }
            0xFE | 0xFF => {
                let (f, m) = self.modrm(b, &i);
                match f & 7 {
                    0 | 1 => {
                        // INC e DEC lasciano CF.
                        let c = self.flags & CF;
                        let a = self.get(b, &i, m, w);
                        let r = self.alu(if f & 7 == 0 { 0 } else { 5 }, a, 1, w);
                        self.flag(CF, c != 0);
                        self.put(b, &i, m, w, r);
                    }
                    2 if op == 0xFF => {
                        let to = self.get(b, &i, m, 8);
                        self.push(b, self.ip);
                        self.ip = to;
                    }
                    4 if op == 0xFF => self.ip = self.get(b, &i, m, 8),
                    6 if op == 0xFF => {
                        let x = self.get(b, &i, m, 8);
                        self.push(b, x);
                    }
                    _ => return Err(Stop::Fault(6)),
                }
            }
            0xF4 => return Err(Stop::Fault(13)),
            _ => return Err(Stop::Fault(6)),
        }
        Ok(())
    }

    /// MUL IMUL DIV IDIV su `RDX:RAX` (a un byte su `AX`).
    fn muldiv(&mut self, i: &Ins, f: usize, a: u64, n: u32) -> Result<(), Stop> {
        let bits = 8 * n;
        let signed = f == 5 || f == 7;
        let wide = |x: u64| if signed { sext(x, n) as i64 as i128 } else { (x & mask(n)) as i128 };
        let (lo, hi) = if f < 6 {
            let t = if signed { (wide(self.r[RAX]) * wide(a)) as u128 } else { (self.r[RAX] & mask(n)) as u128 * a as u128 };
            let (lo, hi) = (t as u64 & mask(n), (t >> bits) as u64 & mask(n));
            let over = if signed { sext(lo, n) as i64 as i128 != t as i128 } else { hi != 0 };
            self.flag(CF, over);
            self.flag(OF, over);
            (lo, hi)
        } else {
            if a == 0 {
                return Err(Stop::Fault(0));
            }
            let high = if n == 1 { self.r[RAX] >> 8 & 0xFF } else { self.r[RDX] & mask(n) };
            let t = (high as u128) << bits | (self.r[RAX] & mask(n)) as u128;
            if signed {
                let s = 128 - 2 * bits;
                let t = (t << s) as i128 >> s;
                let d = wide(a);
                let q = t.checked_div(d).ok_or(Stop::Fault(0))?;
                if q != sext(q as u64, n) as i64 as i128 {
                    return Err(Stop::Fault(0));
                }
                (q as u64 & mask(n), (t % d) as u64 & mask(n))
            } else {
                let q = t / a as u128;
                if q > mask(n) as u128 {
                    return Err(Stop::Fault(0));
                }
                (q as u64, (t % a as u128) as u64)
            }
        };
        if n == 1 {
            self.set_reg(i, RAX, 2, hi << 8 | lo);
        } else {
            self.set_reg(i, RAX, n, lo);
            self.set_reg(i, RDX, n, hi);
        }
        Ok(())
    }

    /// Le istruzioni che cominciano con 0F, tranne quelle SSE.
    fn two<B: Bus>(&mut self, b: &mut B, i: &Ins) -> Result<(), Stop> {
        let op = self.fetch(b, 1) as u8;
        let v = i.size();
        match op {
            0x05 => return Err(Stop::Syscall),
            0x0B => return Err(Stop::Fault(6)),
            0x0D | 0x18..=0x1F => {
                self.modrm(b, i);
            }
            0x31 => {
                self.ticks += 1000;
                (self.r[RAX], self.r[RDX]) = (self.ticks & 0xFFFF_FFFF, self.ticks >> 32);
            }
            0x40..=0x4F => {
                let (g, m) = self.modrm(b, i);
                let x = self.get(b, i, m, v);
                // A 32 bit la metà alta si azzera anche se la condizione è falsa.
                let x = if self.cond(op) { x } else { self.reg(i, g, v) };
                self.set_reg(i, g, v, x);
            }
            0x80..=0x8F => {
                let d = self.imm(b, 4);
                if self.cond(op) {
                    self.ip = self.ip.wrapping_add(d);
                }
            }
            0x90..=0x9F => {
                let (_, m) = self.modrm(b, i);
                self.put(b, i, m, 1, self.cond(op) as u64);
            }
            // CPUID: un x86-64 di base (TSC, CMOV, CX8, FXSR, SSE, SSE2; `syscall` e modo lungo).
            0xA2 => {
                let [a, c, d, bx] = match self.r[RAX] as u32 {
                    0 => [1, 0x6C65_746E, 0x4965_6E69, 0x756E_6547],
                    1 => [0x600, 0, 1 << 4 | 1 << 8 | 1 << 15 | 1 << 24 | 1 << 25 | 1 << 26, 0],
                    0x8000_0000 => [0x8000_0001, 0, 0, 0],
                    0x8000_0001 => [0, 0, 1 << 11 | 1 << 29, 0],
                    _ => [0; 4],
                };
                (self.r[RAX], self.r[RCX], self.r[RDX], self.r[RBX]) = (a, c, d, bx);
            }
            0xA3 | 0xAB | 0xB3 | 0xBB | 0xBA => {
                let (g, mut m) = self.modrm(b, i);
                let (f, bit) = if op == 0xBA {
                    (g & 7, self.fetch(b, 1) % (8 * v as u64))
                } else {
                    let bit = self.reg(i, g, v);
                    // Con un registro come indice si può uscire dall'operando in memoria.
                    if let Rm::Mem(a, rel) = m {
                        let skip = (sext(bit, v) as i64 >> (3 + v.trailing_zeros())) * v as i64;
                        m = Rm::Mem(a.wrapping_add(skip as u64), rel);
                    }
                    (4 + (op as usize >> 3 & 3), bit % (8 * v as u64))
                };
                if f < 4 {
                    return Err(Stop::Fault(6));
                }
                let a = self.get(b, i, m, v);
                self.flag(CF, a >> bit & 1 != 0);
                if f != 4 {
                    let r = match f {
                        5 => a | 1 << bit,
                        6 => a & !(1 << bit),
                        _ => a ^ 1 << bit,
                    };
                    self.put(b, i, m, v, r);
                }
            }
            0xA4 | 0xA5 | 0xAC | 0xAD => {
                let (g, m) = self.modrm(b, i);
                let c = if op & 1 == 0 { self.fetch(b, 1) } else { self.r[RCX] };
                let c = (c & if v == 8 { 63 } else { 31 }) as u32;
                let (a, x, bits) = (self.get(b, i, m, v), self.reg(i, g, v), 8 * v);
                if c != 0 && c < bits {
                    let (r, cf) = if op < 0xAC {
                        ((a << c | x >> (bits - c)) & mask(v), a >> (bits - c) & 1)
                    } else {
                        ((a >> c | x << (bits - c)) & mask(v), a >> (c - 1) & 1)
                    };
                    self.flag(CF, cf != 0);
                    self.flag(OF, (r ^ a) & sign(v) != 0);
                    self.szp(r, v);
                    self.put(b, i, m, v, r);
                }
            }
            0xAF => {
                let (g, m) = self.modrm(b, i);
                let x = self.get(b, i, m, v);
                let r = self.imul(self.reg(i, g, v), x, v);
                self.set_reg(i, g, v, r);
            }
            0xB0 | 0xB1 | 0xC0 | 0xC1 => {
                let w = if op & 1 == 0 { 1 } else { v };
                let (g, m) = self.modrm(b, i);
                let a = self.get(b, i, m, w);
                if op < 0xC0 {
                    let acc = self.reg(i, RAX, w);
                    self.alu(7, acc, a, w);
                    if acc == a {
                        self.put(b, i, m, w, self.reg(i, g, w));
                    } else {
                        self.set_reg(i, RAX, w, a);
                    }
                } else {
                    let r = self.alu(0, a, self.reg(i, g, w), w);
                    self.set_reg(i, g, w, a);
                    self.put(b, i, m, w, r);
                }
            }
            0xB6 | 0xB7 | 0xBE | 0xBF => {
                let from = 1 + (op & 1) as u32;
                let (g, m) = self.modrm(b, i);
                let x = self.get(b, i, m, from);
                self.set_reg(i, g, v, if op >= 0xBE { sext(x, from) } else { x });
            }
            // BSF BSR; con F3 sono TZCNT e LZCNT solo dove CPUID li dichiara: qui no, e il prefisso non conta.
            0xBC | 0xBD => {
                let (g, m) = self.modrm(b, i);
                let a = self.get(b, i, m, v);
                self.flag(ZF, a == 0);
                if a != 0 {
                    let r = if op == 0xBC { a.trailing_zeros() } else { 63 - a.leading_zeros() };
                    self.set_reg(i, g, v, r as u64);
                }
            }
            // CMPXCHG8B e 16B.
            0xC7 => {
                let (f, Rm::Mem(a, rel)) = self.modrm(b, i) else { return Err(Stop::Fault(6)) };
                if f & 7 != 1 {
                    return Err(Stop::Fault(6));
                }
                let (at, n) = (self.ea(i, a, rel), if i.rex & 8 != 0 { 8 } else { 4 });
                let (lo, hi) = (b.load(at, n), b.load(at.wrapping_add(n as u64), n));
                let same = (lo, hi) == (self.r[RAX] & mask(n), self.r[RDX] & mask(n));
                if same {
                    b.store(at, n, self.r[RBX] & mask(n));
                    b.store(at.wrapping_add(n as u64), n, self.r[RCX] & mask(n));
                } else {
                    (self.r[RAX], self.r[RDX]) = (lo, hi);
                }
                self.flag(ZF, same);
            }
            0xC8..=0xCF => {
                let g = (op & 7) as usize | (i.rex as usize & 1) << 3;
                self.r[g] = if v == 8 { self.r[g].swap_bytes() } else { (self.r[g] as u32).swap_bytes() as u64 };
            }
            _ => return self.sse(b, i, op),
        }
        Ok(())
    }
}
