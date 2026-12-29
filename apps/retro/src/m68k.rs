//! Motorola 68000: interprete nostro. I cicli sono approssimati (4 per accesso in memoria).

/// La memoria vista dal processore (indirizzi a 24 bit, parole big-endian).
pub trait Bus {
    fn read8(&mut self, a: u32) -> u8;
    fn read16(&mut self, a: u32) -> u16;
    fn write8(&mut self, a: u32, v: u8);
    fn write16(&mut self, a: u32, v: u16);
}

const C: u16 = 1;
const V: u16 = 2;
const Z: u16 = 4;
const N: u16 = 8;
const X: u16 = 16;
const S: u16 = 0x2000;

#[derive(Default)]
pub struct Cpu {
    pub d: [u32; 8],
    pub a: [u32; 8],
    pub pc: u32,
    pub sr: u16,
    /// Lo stack dell'altro modo (utente se si è in supervisore, e viceversa).
    pub other_sp: u32,
    pub stopped: bool,
    cycles: u32,
}

#[derive(Clone, Copy)]
enum Ea {
    D(usize),
    A(usize),
    M(u32),
    Imm(u32),
}

fn mask(s: u32) -> u32 {
    u32::MAX >> (32 - 8 * s)
}
fn msb(s: u32) -> u32 {
    1 << (8 * s - 1)
}
fn sext(v: u32, s: u32) -> u32 {
    let k = 32 - 8 * s;
    ((v << k) as i32 >> k) as u32
}
/// Misura dai bit 7-6 di molte istruzioni.
fn size(op: u16) -> u32 {
    1 << (op >> 6 & 3)
}

impl Cpu {
    pub fn reset(&mut self, b: &mut impl Bus) {
        self.sr = 0x2700;
        self.a[7] = self.read(b, 0, 4);
        self.pc = self.read(b, 4, 4);
        self.stopped = false;
    }

    fn read(&mut self, b: &mut impl Bus, a: u32, s: u32) -> u32 {
        self.cycles += if s == 4 { 8 } else { 4 };
        let a = a & 0xff_ffff;
        match s {
            1 => b.read8(a) as u32,
            2 => b.read16(a) as u32,
            _ => (b.read16(a) as u32) << 16 | b.read16((a + 2) & 0xff_ffff) as u32,
        }
    }

    fn write(&mut self, b: &mut impl Bus, a: u32, s: u32, v: u32) {
        self.cycles += if s == 4 { 8 } else { 4 };
        let a = a & 0xff_ffff;
        match s {
            1 => b.write8(a, v as u8),
            2 => b.write16(a, v as u16),
            _ => {
                b.write16(a, (v >> 16) as u16);
                b.write16((a + 2) & 0xff_ffff, v as u16);
            }
        }
    }

    fn next(&mut self, b: &mut impl Bus) -> u16 {
        let v = self.read(b, self.pc, 2);
        self.pc = self.pc.wrapping_add(2);
        v as u16
    }

    fn imm(&mut self, b: &mut impl Bus, s: u32) -> u32 {
        match s {
            1 => self.next(b) as u32 & 0xff,
            2 => self.next(b) as u32,
            _ => (self.next(b) as u32) << 16 | self.next(b) as u32,
        }
    }

    fn push(&mut self, b: &mut impl Bus, v: u32, s: u32) {
        self.a[7] = self.a[7].wrapping_sub(s);
        self.write(b, self.a[7], s, v);
    }

    fn pop(&mut self, b: &mut impl Bus, s: u32) -> u32 {
        let v = self.read(b, self.a[7], s);
        self.a[7] = self.a[7].wrapping_add(s);
        v
    }

    pub fn set_sr(&mut self, v: u16) {
        let v = v & 0xa71f;
        if (v ^ self.sr) & S != 0 {
            core::mem::swap(&mut self.a[7], &mut self.other_sp);
        }
        self.sr = v;
    }

    fn exception(&mut self, b: &mut impl Bus, vector: u32) {
        let old = self.sr;
        self.set_sr((old | S) & !0x8000);
        let pc = self.pc;
        self.push(b, pc, 4);
        self.push(b, old as u32, 2);
        self.pc = self.read(b, vector * 4, 4);
        self.cycles += 14;
    }

    /// Interrupt autovettorizzato; vero se accettato.
    pub fn irq(&mut self, b: &mut impl Bus, level: u16) -> bool {
        if level < 7 && level <= self.sr >> 8 & 7 {
            return false;
        }
        self.stopped = false;
        self.exception(b, 24 + level as u32);
        self.sr = self.sr & !0x700 | level << 8;
        true
    }

    fn index(&mut self, b: &mut impl Bus, base: u32) -> u32 {
        let x = self.next(b);
        let r = (x >> 12 & 7) as usize;
        let v = if x & 0x8000 != 0 { self.a[r] } else { self.d[r] };
        let v = if x & 0x800 != 0 { v } else { sext(v, 2) };
        self.cycles += 2;
        base.wrapping_add(v).wrapping_add(sext(x as u32, 1))
    }

    fn ea(&mut self, b: &mut impl Bus, mode: u16, reg: u16, s: u32) -> Ea {
        let r = reg as usize;
        // Lo stack resta pari anche con i byte.
        let step = if s == 1 && r == 7 { 2 } else { s };
        match mode {
            0 => Ea::D(r),
            1 => Ea::A(r),
            2 => Ea::M(self.a[r]),
            3 => {
                let a = self.a[r];
                self.a[r] = a.wrapping_add(step);
                Ea::M(a)
            }
            4 => {
                self.a[r] = self.a[r].wrapping_sub(step);
                self.cycles += 2;
                Ea::M(self.a[r])
            }
            5 => {
                let d = sext(self.next(b) as u32, 2);
                Ea::M(self.a[r].wrapping_add(d))
            }
            6 => Ea::M(self.index(b, self.a[r])),
            _ => match reg {
                0 => Ea::M(sext(self.next(b) as u32, 2)),
                1 => Ea::M(self.imm(b, 4)),
                2 => {
                    let base = self.pc;
                    let d = sext(self.next(b) as u32, 2);
                    Ea::M(base.wrapping_add(d))
                }
                3 => {
                    let base = self.pc;
                    Ea::M(self.index(b, base))
                }
                _ => Ea::Imm(self.imm(b, s)),
            },
        }
    }

    fn op_ea(&mut self, b: &mut impl Bus, op: u16, s: u32) -> Ea {
        self.ea(b, op >> 3 & 7, op & 7, s)
    }

    fn load(&mut self, b: &mut impl Bus, e: Ea, s: u32) -> u32 {
        match e {
            Ea::D(r) => self.d[r] & mask(s),
            Ea::A(r) => self.a[r] & mask(s),
            Ea::M(a) => self.read(b, a, s),
            Ea::Imm(v) => v,
        }
    }

    fn store(&mut self, b: &mut impl Bus, e: Ea, s: u32, v: u32) {
        match e {
            Ea::D(r) => self.d[r] = self.d[r] & !mask(s) | v & mask(s),
            Ea::A(r) => self.a[r] = sext(v, s),
            Ea::M(a) => self.write(b, a, s, v),
            Ea::Imm(_) => {}
        }
    }

    fn flag(&mut self, f: u16, on: bool) {
        self.sr = if on { self.sr | f } else { self.sr & !f };
    }

    fn nz(&mut self, v: u32, s: u32) {
        self.flag(N, v & msb(s) != 0);
        self.flag(Z, v & mask(s) == 0);
    }

    /// Flag di MOVE e delle operazioni logiche.
    fn logic(&mut self, v: u32, s: u32) {
        self.nz(v, s);
        self.sr &= !(V | C);
    }

    /// `extend`: entra X e Z si può solo azzerare (ADDX, SUBX, NEGX).
    fn add(&mut self, src: u32, dst: u32, s: u32, extend: bool) -> u32 {
        let x = (extend && self.sr & X != 0) as u64;
        let r = dst as u64 + src as u64 + x;
        let c = r > mask(s) as u64;
        let r = r as u32 & mask(s);
        self.flag(C, c);
        self.flag(X, c);
        self.flag(V, (src ^ r) & (dst ^ r) & msb(s) != 0);
        self.flag(N, r & msb(s) != 0);
        self.flag(Z, r == 0 && (!extend || self.sr & Z != 0));
        r
    }

    fn sub(&mut self, src: u32, dst: u32, s: u32, extend: bool) -> u32 {
        let x = (extend && self.sr & X != 0) as u32;
        let r = dst.wrapping_sub(src).wrapping_sub(x) & mask(s);
        let c = src as u64 + x as u64 > dst as u64;
        self.flag(C, c);
        self.flag(X, c);
        self.flag(V, (src ^ dst) & (r ^ dst) & msb(s) != 0);
        self.flag(N, r & msb(s) != 0);
        self.flag(Z, r == 0 && (!extend || self.sr & Z != 0));
        r
    }

    fn cmp(&mut self, src: u32, dst: u32, s: u32) {
        let x = self.sr & X;
        self.sub(src, dst, s, false);
        self.sr = self.sr & !X | x;
    }

    fn abcd(&mut self, src: u32, dst: u32) -> u32 {
        let x = (self.sr & X != 0) as u32;
        let lo = (src & 15) + (dst & 15) + x;
        let mut r = (src & 0xf0) + (dst & 0xf0) + lo;
        let before = r;
        if lo > 9 {
            r += 6;
        }
        let c = r > 0x99;
        if c {
            r += 0x60;
        }
        let v = !before & r;
        self.bcd_flags(r, c, v)
    }

    fn sbcd(&mut self, src: u32, dst: u32) -> u32 {
        let x = (self.sr & X != 0) as i32;
        let lo = (dst & 15) as i32 - (src & 15) as i32 - x;
        let mut r = dst as i32 - src as i32 - x;
        let before = r as u32;
        let c_bin = r < 0;
        if lo < 0 {
            r -= 6;
        }
        let c = r < 0;
        if c_bin {
            r -= 0x60;
        }
        let v = before & !(r as u32);
        self.bcd_flags(r as u32, c, v)
    }

    fn bcd_flags(&mut self, r: u32, c: bool, v: u32) -> u32 {
        self.flag(C, c);
        self.flag(X, c);
        self.flag(N, r & 0x80 != 0);
        self.flag(V, v & 0x80 != 0);
        if r & 0xff != 0 {
            self.sr &= !Z;
        }
        r & 0xff
    }

    fn cond(&self, c: u16) -> bool {
        let f = |b| self.sr & b != 0;
        let lt = f(N) != f(V);
        let r = match c >> 1 {
            0 => true,
            1 => !f(C) && !f(Z),
            2 => !f(C),
            3 => !f(Z),
            4 => !f(V),
            5 => !f(N),
            6 => !lt,
            _ => !lt && !f(Z),
        };
        r != (c & 1 != 0)
    }

    /// Scorrimenti e rotazioni: `kind` 0 AS, 1 LS, 2 ROX, 3 RO.
    fn shift(&mut self, kind: u16, left: bool, mut v: u32, n: u32, s: u32) -> u32 {
        let top = msb(s);
        let mut c = kind == 2 && self.sr & X != 0;
        let mut over = false;
        for _ in 0..n {
            let out = if left { v & top != 0 } else { v & 1 != 0 };
            let fill = match kind {
                0 => !left && v & top != 0,
                1 => false,
                2 => c,
                _ => out,
            };
            let old = v;
            v = if left { (v << 1 | fill as u32) & mask(s) } else { v >> 1 | if fill { top } else { 0 } };
            over |= (old ^ v) & top != 0;
            c = out;
        }
        if n == 0 && kind != 2 {
            c = false;
        }
        self.flag(C, c);
        if kind != 3 && n != 0 {
            self.flag(X, c);
        }
        self.nz(v, s);
        self.flag(V, kind == 0 && left && over);
        self.cycles += 2 * n;
        v
    }

    fn supervisor(&mut self, b: &mut impl Bus, at: u32) -> bool {
        if self.sr & S != 0 {
            return true;
        }
        self.pc = at;
        self.exception(b, 8);
        false
    }

    fn illegal(&mut self, b: &mut impl Bus, at: u32) {
        self.pc = at;
        self.exception(b, 4);
    }

    /// Esegue un'istruzione e ritorna i cicli spesi.
    pub fn step(&mut self, b: &mut impl Bus) -> u32 {
        if self.stopped {
            return 4;
        }
        self.cycles = 0;
        let at = self.pc;
        let op = self.next(b);
        let rx = (op >> 9 & 7) as usize;
        let ry = (op & 7) as usize;
        let mode = op >> 3 & 7;
        match op >> 12 {
            0x0 => self.group0(b, op, at),
            0x1..=0x3 => {
                let s = [0, 1, 4, 2][(op >> 12) as usize];
                let src = self.op_ea(b, op, s);
                let v = self.load(b, src, s);
                let dm = op >> 6 & 7;
                if dm == 1 {
                    self.a[rx] = sext(v, s);
                } else {
                    let dst = self.ea(b, dm, rx as u16, s);
                    self.logic(v, s);
                    self.store(b, dst, s, v);
                }
            }
            0x4 => self.group4(b, op, at),
            0x5 if op & 0xc0 == 0xc0 => {
                let c = op >> 8 & 15;
                if mode == 1 {
                    let base = self.pc;
                    let d = sext(self.next(b) as u32, 2);
                    if !self.cond(c) {
                        let v = (self.d[ry] as u16).wrapping_sub(1);
                        self.d[ry] = self.d[ry] & 0xffff_0000 | v as u32;
                        if v != 0xffff {
                            self.pc = base.wrapping_add(d);
                        }
                    }
                } else {
                    let e = self.op_ea(b, op, 1);
                    let v = if self.cond(c) { 0xff } else { 0 };
                    self.store(b, e, 1, v);
                }
            }
            0x5 => {
                let s = size(op);
                let q = if rx == 0 { 8 } else { rx as u32 };
                let minus = op & 0x100 != 0;
                if mode == 1 {
                    self.a[ry] = if minus { self.a[ry].wrapping_sub(q) } else { self.a[ry].wrapping_add(q) };
                } else {
                    let e = self.op_ea(b, op, s);
                    let v = self.load(b, e, s);
                    let r = if minus { self.sub(q, v, s, false) } else { self.add(q, v, s, false) };
                    self.store(b, e, s, r);
                }
            }
            0x6 => {
                let c = op >> 8 & 15;
                let base = self.pc;
                let d = match op & 0xff {
                    0 => sext(self.next(b) as u32, 2),
                    n => sext(n as u32, 1),
                };
                if c == 1 {
                    let ret = self.pc;
                    self.push(b, ret, 4);
                    self.pc = base.wrapping_add(d);
                } else if c == 0 || self.cond(c) {
                    self.pc = base.wrapping_add(d);
                    self.cycles += 2;
                }
            }
            0x7 if op & 0x100 == 0 => {
                self.d[rx] = sext(op as u32, 1);
                self.logic(self.d[rx], 4);
            }
            0x8 | 0xc => {
                let and = op >> 12 == 0xc;
                if op & 0xc0 == 0xc0 {
                    let signed = op & 0x100 != 0;
                    let e = self.op_ea(b, op, 2);
                    let v = self.load(b, e, 2);
                    if and {
                        let r = if signed {
                            (v as i16 as i32 * self.d[rx] as i16 as i32) as u32
                        } else {
                            v * (self.d[rx] & 0xffff)
                        };
                        self.d[rx] = r;
                        self.logic(r, 4);
                        self.cycles += 60;
                    } else {
                        self.divide(b, rx, v, signed);
                    }
                } else if op & 0x1f0 == 0x100 {
                    // ABCD, SBCD
                    let (src, dst) = if op & 8 != 0 {
                        let src = self.ea(b, 4, ry as u16, 1);
                        let dst = self.ea(b, 4, rx as u16, 1);
                        (src, dst)
                    } else {
                        (Ea::D(ry), Ea::D(rx))
                    };
                    let x = self.load(b, src, 1);
                    let y = self.load(b, dst, 1);
                    let r = if and { self.abcd(x, y) } else { self.sbcd(x, y) };
                    self.store(b, dst, 1, r);
                } else if and && matches!(op & 0x1f8, 0x140 | 0x148 | 0x188) {
                    match op & 0x1f8 {
                        0x140 => self.d.swap(rx, ry),
                        0x148 => self.a.swap(rx, ry),
                        _ => core::mem::swap(&mut self.d[rx], &mut self.a[ry]),
                    }
                    self.cycles += 2;
                } else {
                    let s = size(op);
                    let e = self.op_ea(b, op, s);
                    let v = self.load(b, e, s);
                    let d = self.d[rx] & mask(s);
                    let r = if and { v & d } else { v | d };
                    self.logic(r, s);
                    let dst = if op & 0x100 != 0 { e } else { Ea::D(rx) };
                    self.store(b, dst, s, r);
                }
            }
            0x9 | 0xd => {
                let plus = op >> 12 == 0xd;
                if op & 0xc0 == 0xc0 {
                    let s = if op & 0x100 != 0 { 4 } else { 2 };
                    let e = self.op_ea(b, op, s);
                    let v = sext(self.load(b, e, s), s);
                    self.a[rx] = if plus { self.a[rx].wrapping_add(v) } else { self.a[rx].wrapping_sub(v) };
                } else if op & 0x130 == 0x100 {
                    let s = size(op);
                    let (src, dst) = if op & 8 != 0 {
                        let src = self.ea(b, 4, ry as u16, s);
                        let dst = self.ea(b, 4, rx as u16, s);
                        (src, dst)
                    } else {
                        (Ea::D(ry), Ea::D(rx))
                    };
                    let x = self.load(b, src, s);
                    let y = self.load(b, dst, s);
                    let r = if plus { self.add(x, y, s, true) } else { self.sub(x, y, s, true) };
                    self.store(b, dst, s, r);
                } else {
                    let s = size(op);
                    let e = self.op_ea(b, op, s);
                    let v = self.load(b, e, s);
                    let (src, dst) = if op & 0x100 != 0 { (Ea::D(rx), e) } else { (e, Ea::D(rx)) };
                    let x = if op & 0x100 != 0 { self.load(b, src, s) } else { v };
                    let y = if op & 0x100 != 0 { v } else { self.load(b, dst, s) };
                    let r = if plus { self.add(x, y, s, false) } else { self.sub(x, y, s, false) };
                    self.store(b, dst, s, r);
                }
            }
            0xb => {
                if op & 0xc0 == 0xc0 {
                    let s = if op & 0x100 != 0 { 4 } else { 2 };
                    let e = self.op_ea(b, op, s);
                    let v = sext(self.load(b, e, s), s);
                    self.cmp(v, self.a[rx], 4);
                } else {
                    let s = size(op);
                    if op & 0x100 == 0 {
                        let e = self.op_ea(b, op, s);
                        let v = self.load(b, e, s);
                        self.cmp(v, self.d[rx] & mask(s), s);
                    } else if mode == 1 {
                        let src = self.ea(b, 3, ry as u16, s);
                        let x = self.load(b, src, s);
                        let dst = self.ea(b, 3, rx as u16, s);
                        let y = self.load(b, dst, s);
                        self.cmp(x, y, s);
                    } else {
                        let e = self.op_ea(b, op, s);
                        let r = self.load(b, e, s) ^ self.d[rx] & mask(s);
                        self.logic(r, s);
                        self.store(b, e, s, r);
                    }
                }
            }
            0xe => {
                let left = op & 0x100 != 0;
                if op & 0xc0 == 0xc0 {
                    let e = self.op_ea(b, op, 2);
                    let v = self.load(b, e, 2);
                    let r = self.shift(op >> 9 & 3, left, v, 1, 2);
                    self.store(b, e, 2, r);
                } else {
                    let s = size(op);
                    let n = if op & 0x20 != 0 {
                        self.d[rx] & 63
                    } else if rx == 0 {
                        8
                    } else {
                        rx as u32
                    };
                    let v = self.d[ry] & mask(s);
                    let r = self.shift(op >> 3 & 3, left, v, n, s);
                    self.store(b, Ea::D(ry), s, r);
                }
            }
            0xa => {
                self.pc = at;
                self.exception(b, 10);
            }
            0xf => {
                self.pc = at;
                self.exception(b, 11);
            }
            _ => self.illegal(b, at),
        }
        self.cycles.max(4)
    }

    fn divide(&mut self, b: &mut impl Bus, rx: usize, v: u32, signed: bool) {
        if v == 0 {
            self.sr &= !(N | Z | V | C);
            self.exception(b, 5);
            return;
        }
        let d = self.d[rx];
        self.cycles += 130;
        self.sr &= !(C | V);
        let (q, r, fits) = if signed {
            let (d, v) = (d as i32 as i64, v as i16 as i64);
            let q = d / v;
            (q as u32, (d % v) as u32, q == q as i16 as i64)
        } else {
            let q = d / v;
            (q, d % v, q <= 0xffff)
        };
        if fits {
            self.d[rx] = r << 16 | q & 0xffff;
            self.nz(q, 2);
        } else {
            self.sr |= V;
        }
    }

    /// Immediati, operazioni sui bit e MOVEP.
    fn group0(&mut self, b: &mut impl Bus, op: u16, at: u32) {
        let rx = (op >> 9 & 7) as usize;
        let mode = op >> 3 & 7;
        if op & 0x100 != 0 && mode == 1 {
            // MOVEP: un byte sì e uno no.
            let s = if op & 0x40 != 0 { 4 } else { 2 };
            let d = sext(self.next(b) as u32, 2);
            let mut a = self.a[(op & 7) as usize].wrapping_add(d);
            let mut v = if op & 0x80 != 0 { self.d[rx] } else { 0 };
            for i in (0..s).rev() {
                if op & 0x80 != 0 {
                    self.write(b, a, 1, v >> (8 * i));
                } else {
                    v = v << 8 | self.read(b, a, 1);
                }
                a = a.wrapping_add(2);
            }
            if op & 0x80 == 0 {
                self.store(b, Ea::D(rx), s, v);
            }
        } else if op & 0x100 != 0 || rx == 4 {
            let n = if op & 0x100 != 0 { self.d[rx] } else { self.next(b) as u32 };
            let s = if mode == 0 { 4 } else { 1 };
            let e = self.op_ea(b, op, s);
            let v = self.load(b, e, s);
            let bit = 1u32 << (n % (8 * s));
            self.flag(Z, v & bit == 0);
            match op >> 6 & 3 {
                0 => {}
                1 => self.store(b, e, s, v ^ bit),
                2 => self.store(b, e, s, v & !bit),
                _ => self.store(b, e, s, v | bit),
            }
        } else if rx == 7 || op & 0xc0 == 0xc0 {
            self.illegal(b, at);
        } else {
            let s = size(op);
            let k = self.imm(b, s);
            if op & 0x3f == 0x3c && matches!(rx, 0 | 1 | 5) {
                // ORI, ANDI, EORI su CCR (byte) o SR (parola).
                if s == 2 && !self.supervisor(b, at) {
                    return;
                }
                let old = self.sr as u32 & mask(s);
                let r = match rx {
                    0 => old | k,
                    1 => old & k,
                    _ => old ^ k,
                };
                let sr = self.sr & !(mask(s) as u16) | r as u16;
                self.set_sr(sr);
                self.cycles += 12;
                return;
            }
            let e = self.op_ea(b, op, s);
            let v = self.load(b, e, s);
            let r = match rx {
                0 | 1 | 5 => {
                    let r = match rx {
                        0 => v | k,
                        1 => v & k,
                        _ => v ^ k,
                    };
                    self.logic(r, s);
                    r
                }
                2 => self.sub(k, v, s, false),
                3 => self.add(k, v, s, false),
                _ => return self.cmp(k, v, s),
            };
            self.store(b, e, s, r);
        }
    }

    fn group4(&mut self, b: &mut impl Bus, op: u16, at: u32) {
        let rx = (op >> 9 & 7) as usize;
        let ry = (op & 7) as usize;
        let mode = op >> 3 & 7;
        if op & 0x1c0 == 0x1c0 {
            // LEA
            if let Ea::M(a) = self.op_ea(b, op, 4) {
                self.a[rx] = a;
            }
            return;
        }
        if op & 0x1c0 == 0x180 {
            // CHK
            let e = self.op_ea(b, op, 2);
            let limit = self.load(b, e, 2) as u16 as i16;
            let v = self.d[rx] as u16 as i16;
            self.sr &= !(Z | V | C);
            if v < 0 || v > limit {
                self.flag(N, v < 0);
                self.exception(b, 6);
            }
            return;
        }
        match op >> 6 & 0x3f {
            // NEGX, CLR, NEG, NOT
            0o00..=0o02 | 0o10..=0o12 | 0o20..=0o22 | 0o30..=0o32 => {
                let s = size(op);
                let e = self.op_ea(b, op, s);
                let v = self.load(b, e, s);
                let r = match rx {
                    0 => self.sub(v, 0, s, true),
                    1 => {
                        self.logic(0, s);
                        0
                    }
                    2 => self.sub(v, 0, s, false),
                    _ => {
                        let r = !v & mask(s);
                        self.logic(r, s);
                        r
                    }
                };
                self.store(b, e, s, r);
            }
            0o03 => {
                let e = self.op_ea(b, op, 2);
                self.store(b, e, 2, self.sr as u32);
            }
            0o23 => {
                let e = self.op_ea(b, op, 2);
                let v = self.load(b, e, 2);
                self.set_sr(self.sr & !0xff | v as u16 & 0x1f);
                self.cycles += 8;
            }
            0o33 => {
                if !self.supervisor(b, at) {
                    return;
                }
                let e = self.op_ea(b, op, 2);
                let v = self.load(b, e, 2);
                self.set_sr(v as u16);
                self.cycles += 8;
            }
            0o40 => {
                // NBCD
                let e = self.op_ea(b, op, 1);
                let v = self.load(b, e, 1);
                let r = self.sbcd(v, 0);
                self.store(b, e, 1, r);
            }
            0o41 if mode == 0 => {
                self.d[ry] = self.d[ry].rotate_left(16);
                self.logic(self.d[ry], 4);
            }
            0o41 => {
                // PEA
                if let Ea::M(a) = self.op_ea(b, op, 4) {
                    self.push(b, a, 4);
                }
            }
            0o42 | 0o43 if mode == 0 => {
                let s = if op & 0x40 != 0 { 4 } else { 2 };
                let v = sext(self.d[ry], s / 2);
                self.store(b, Ea::D(ry), s, v);
                self.logic(v, s);
            }
            0o42 | 0o43 => self.movem(b, op, false),
            0o62 | 0o63 => self.movem(b, op, true),
            0o50..=0o52 => {
                let s = size(op);
                let e = self.op_ea(b, op, s);
                let v = self.load(b, e, s);
                self.logic(v, s);
            }
            0o53 if op != 0x4afc => {
                // TAS
                let e = self.op_ea(b, op, 1);
                let v = self.load(b, e, 1);
                self.logic(v, 1);
                self.store(b, e, 1, v | 0x80);
            }
            0o71 => self.misc(b, op, at),
            0o72 => {
                if let Ea::M(a) = self.op_ea(b, op, 4) {
                    let ret = self.pc;
                    self.push(b, ret, 4);
                    self.pc = a;
                }
            }
            0o73 => {
                if let Ea::M(a) = self.op_ea(b, op, 4) {
                    self.pc = a;
                }
            }
            _ => self.illegal(b, at),
        }
    }

    /// TRAP, LINK, UNLK, ritorni e simili (0x4E40-0x4E7F).
    fn misc(&mut self, b: &mut impl Bus, op: u16, at: u32) {
        let r = (op & 7) as usize;
        match op & 0x3f {
            0x00..=0x0f => self.exception(b, 32 + (op & 15) as u32),
            0x10..=0x17 => {
                let d = sext(self.next(b) as u32, 2);
                self.a[7] = self.a[7].wrapping_sub(4);
                self.write(b, self.a[7], 4, self.a[r]);
                self.a[r] = self.a[7];
                self.a[7] = self.a[7].wrapping_add(d);
            }
            0x18..=0x1f => {
                self.a[7] = self.a[r];
                self.a[r] = self.pop(b, 4);
            }
            0x20..=0x2f => {
                if !self.supervisor(b, at) {
                    return;
                }
                if op & 8 == 0 {
                    self.other_sp = self.a[r];
                } else {
                    self.a[r] = self.other_sp;
                }
            }
            0x30 => {
                self.supervisor(b, at);
            }
            0x31 => {}
            0x32 => {
                if self.supervisor(b, at) {
                    let v = self.next(b);
                    self.set_sr(v);
                    self.stopped = true;
                }
            }
            0x33 => {
                if self.supervisor(b, at) {
                    let sr = self.pop(b, 2);
                    self.pc = self.pop(b, 4);
                    self.set_sr(sr as u16);
                }
            }
            0x35 => self.pc = self.pop(b, 4),
            0x36 => {
                if self.sr & V != 0 {
                    self.exception(b, 7);
                }
            }
            0x37 => {
                let ccr = self.pop(b, 2);
                self.sr = self.sr & !0x1f | ccr as u16 & 0x1f;
                self.pc = self.pop(b, 4);
            }
            _ => self.illegal(b, at),
        }
    }

    fn movem(&mut self, b: &mut impl Bus, op: u16, to_regs: bool) {
        let list = self.next(b);
        let s = if op & 0x40 != 0 { 4 } else { 2 };
        let (mode, r) = (op >> 3 & 7, (op & 7) as usize);
        let mut a = match mode {
            3 | 4 => self.a[r],
            _ => match self.op_ea(b, op, s) {
                Ea::M(a) => a,
                _ => return,
            },
        };
        for i in 0..16usize {
            if list & 1 << i == 0 {
                continue;
            }
            // In predecremento l'elenco è al contrario: bit 0 = A7.
            let n = if mode == 4 { 15 - i } else { i };
            if mode == 4 {
                a = a.wrapping_sub(s);
            }
            if to_regs {
                let v = sext(self.read(b, a, s), s);
                if n < 8 {
                    self.d[n] = v;
                } else {
                    self.a[n - 8] = v;
                }
            } else {
                let v = if n < 8 { self.d[n] } else { self.a[n - 8] };
                self.write(b, a, s, v);
            }
            if mode != 4 {
                a = a.wrapping_add(s);
            }
        }
        if matches!(mode, 3 | 4) {
            self.a[r] = a;
        }
    }
}
