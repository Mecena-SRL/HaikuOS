//! Il coprocessore (387), con i numeri a 64 bit invece che a 80: ai programmi d'epoca basta.
//! Niente eccezioni: chi divide per zero ha infinito.
use crate::ops::Rm;
use crate::*;

#[derive(Clone, Copy, Debug)]
pub struct Fpu {
    st: [f64; 8],
    top: u8,
    /// Un bit per registro occupato.
    full: u8,
    cw: u16,
    /// Solo C0-C3.
    cc: u16,
}

impl Default for Fpu {
    fn default() -> Self { Fpu { st: [0.0; 8], top: 0, full: 0, cw: 0x37f, cc: 0 } }
}

impl Fpu {
    fn at(&self, i: u8) -> usize { ((self.top + i) & 7) as usize }
    fn get(&self, i: u8) -> f64 { self.st[self.at(i)] }
    fn set(&mut self, i: u8, v: f64) { let a = self.at(i); self.st[a] = v; self.full |= 1 << a; }
    fn push(&mut self, v: f64) { self.top = (self.top + 7) & 7; self.set(0, v); }
    fn pop(&mut self) { self.full &= !(1 << self.top); self.top = (self.top + 1) & 7; }
    fn status(&self) -> u16 { self.cc | (self.top as u16) << 11 }
    fn compare(&mut self, a: f64, b: f64) {
        self.cc = if a > b { 0 } else if a < b { 0x100 } else if a == b { 0x4000 } else { 0x4500 };
    }
    /// L'intero secondo il modo di arrotondamento scelto.
    fn round(&self, v: f64) -> f64 {
        match self.cw >> 10 & 3 { 0 => libm::rint(v), 1 => libm::floor(v), 2 => libm::ceil(v), _ => libm::trunc(v) }
    }
    /// Le otto operazioni: FADD FMUL FCOM FCOMP FSUB FSUBR FDIV FDIVR, col risultato in `st(dst)`.
    fn op(&mut self, f: u8, dst: u8, x: f64) {
        let a = self.get(dst);
        match f {
            0 => self.set(dst, a + x),
            1 => self.set(dst, a * x),
            2 => self.compare(a, x),
            3 => { self.compare(a, x); self.pop() }
            4 => self.set(dst, a - x),
            5 => self.set(dst, x - a),
            6 => self.set(dst, a / x),
            _ => self.set(dst, x / a),
        }
    }
    fn alone(&mut self, m: u8) {
        use core::f64::consts::*;
        let (x, y) = (self.get(0), self.get(1));
        match m {
            0xe0 => self.set(0, -x),
            0xe1 => self.set(0, libm::fabs(x)),
            0xe4 => self.compare(x, 0.0),
            0xe5 => {
                let empty = self.full >> self.top & 1 == 0;
                let k = if empty { 0x4100 } else if x.is_nan() { 0x100 } else if x.is_infinite() { 0x500 } else if x == 0.0 { 0x4000 } else { 0x400 };
                self.cc = k | (x.is_sign_negative() as u16) << 9;
            }
            0xe8..=0xee => self.push([1.0, LOG2_10, LOG2_E, PI, LOG10_2, LN_2, 0.0][(m - 0xe8) as usize]),
            0xf0 => self.set(0, libm::expm1(x * LN_2)),
            0xf1 => { self.set(1, y * libm::log2(x)); self.pop() }
            0xf2 => { self.set(0, libm::tan(x)); self.push(1.0); self.cc = 0 }
            0xf3 => { self.set(1, libm::atan2(y, x)); self.pop() }
            0xf4 => {
                let e = libm::ilogb(x);
                self.set(0, e as f64);
                self.push(libm::scalbn(x, -e));
            }
            // Il resto, e in C0 C3 C1 gli ultimi tre bit del quoziente.
            0xf5 | 0xf8 => {
                let q = if m == 0xf8 { libm::trunc(x / y) } else { libm::rint(x / y) };
                self.set(0, x - q * y);
                let q = libm::fabs(q) as u64;
                self.cc = ((q >> 2 & 1) << 8 | (q >> 1 & 1) << 14 | (q & 1) << 9) as u16;
            }
            0xf6 => self.top = (self.top + 7) & 7,
            0xf7 => self.top = (self.top + 1) & 7,
            0xf9 => { self.set(1, y * libm::log1p(x) * LOG2_E); self.pop() }
            0xfa => self.set(0, libm::sqrt(x)),
            0xfb => { self.set(0, libm::sin(x)); self.push(libm::cos(x)); self.cc = 0 }
            0xfc => { let r = self.round(x); self.set(0, r) }
            0xfd => self.set(0, libm::scalbn(x, libm::trunc(y).clamp(-20000.0, 20000.0) as i32)),
            0xfe => { self.set(0, libm::sin(x)); self.cc = 0 }
            0xff => { self.set(0, libm::cos(x)); self.cc = 0 }
            _ => {}
        }
    }
}

/// Dagli 80 bit (mantissa, segno ed esponente) ai 64.
fn from80(m: u64, se: u16) -> f64 {
    let e = (se & 0x7fff) as i32;
    let v = if e == 0x7fff {
        if m << 1 == 0 { f64::INFINITY } else { f64::NAN }
    } else {
        libm::scalbn(m as f64, e - 16383 - 63)
    };
    if se & 0x8000 != 0 { -v } else { v }
}
fn to80(v: f64) -> (u64, u16) {
    let sign = (v.is_sign_negative() as u16) << 15;
    if v == 0.0 { return (0, sign); }
    if !v.is_finite() { return (if v.is_nan() { 3 << 62 } else { 1 << 63 }, sign | 0x7fff); }
    let e = libm::ilogb(v);
    (libm::scalbn(libm::fabs(v), 63 - e) as u64, sign | (e + 16383) as u16)
}

impl Cpu {
    /// Un'istruzione da D8 a DF.
    pub(crate) fn float<B: Bus>(&mut self, b: &mut B, op: u8, byte: u8, g: usize, m: Rm, size: u32) {
        let (g, i) = (g as u8, byte & 7);
        let Rm::Mem(s, o) = m else { return self.float_reg(op, byte, g, i) };
        let at = self.seg[s].base.wrapping_add(o);
        let rd = |c: &Cpu, b: &mut B, k: u32, n: u32| c.read(b, at.wrapping_add(k), n);
        let rd64 = |c: &Cpu, b: &mut B| rd(c, b, 0, 4) as u64 | (rd(c, b, 4, 4) as u64) << 32;
        let wr = |c: &Cpu, b: &mut B, k: u32, n: u32, v: u64| {
            c.write(b, at.wrapping_add(k), n.min(4), v as u32);
            if n == 8 { c.write(b, at.wrapping_add(k + 4), 4, (v >> 32) as u32); }
        };
        let top = self.fpu.get(0);
        match (op, g) {
            (0xd8, _) => { let x = f32::from_bits(rd(self, b, 0, 4)) as f64; self.fpu.op(g, 0, x) }
            (0xda, _) => { let x = rd(self, b, 0, 4) as i32 as f64; self.fpu.op(g, 0, x) }
            (0xdc, _) => { let x = f64::from_bits(rd64(self, b)); self.fpu.op(g, 0, x) }
            (0xde, _) => { let x = rd(self, b, 0, 2) as i16 as f64; self.fpu.op(g, 0, x) }
            (0xd9, 0) => { let x = f32::from_bits(rd(self, b, 0, 4)); self.fpu.push(x as f64) }
            (0xd9, 2 | 3) => { wr(self, b, 0, 4, (top as f32).to_bits() as u64); if g == 3 { self.fpu.pop() } }
            (0xd9, 5) => self.fpu.cw = rd(self, b, 0, 2) as u16,
            (0xd9, 7) => wr(self, b, 0, 2, self.fpu.cw as u64),
            (0xdb, 0) => { let x = rd(self, b, 0, 4) as i32; self.fpu.push(x as f64) }
            (0xdf, 0) => { let x = rd(self, b, 0, 2) as i16; self.fpu.push(x as f64) }
            (0xdf, 5) => { let x = rd64(self, b) as i64; self.fpu.push(x as f64) }
            // Interi: 1 tronca sempre, 2 e 3 arrotondano come detto, 3 (e 7 a 64 bit) tolgono dalla pila.
            (0xdb | 0xdf, 1..=3) | (0xdf, 7) | (0xdd, 1) => {
                let n = match (op, g) { (0xdd, _) | (0xdf, 7) => 8, (0xdb, _) => 4, _ => 2 };
                let v = if g == 1 { libm::trunc(top) } else { self.fpu.round(top) };
                let limit = libm::scalbn(1.0, 8 * n as i32 - 1);
                let v = if v >= -limit && v < limit { v as i64 } else { i64::MIN >> (64 - 8 * n) };
                wr(self, b, 0, n, v as u64);
                if g != 2 { self.fpu.pop() }
            }
            (0xdd, 0) => { let x = f64::from_bits(rd64(self, b)); self.fpu.push(x) }
            (0xdd, 2 | 3) => { wr(self, b, 0, 8, top.to_bits()); if g == 3 { self.fpu.pop() } }
            (0xdd, 7) => wr(self, b, 0, 2, self.fpu.status() as u64),
            (0xdb, 5) => { let (lo, hi) = (rd64(self, b), rd(self, b, 8, 2) as u16); self.fpu.push(from80(lo, hi)) }
            (0xdb, 7) => { let (lo, hi) = to80(top); wr(self, b, 0, 8, lo); wr(self, b, 8, 2, hi as u64); self.fpu.pop() }
            // Ambiente (FLDENV, FNSTENV) e stato intero (FRSTOR, FNSAVE).
            (0xd9, 4 | 6) | (0xdd, 4 | 6) => {
                let env = if size == 4 { 28 } else { 14 };
                let step = env / 7;
                let store = g == 6;
                if store {
                    for k in 0..env { self.write(b, at.wrapping_add(k), 1, 0); }
                    let tag = (0..8).fold(0u16, |t, k| t | if self.fpu.full >> k & 1 == 0 { 3 << (2 * k) } else { 0 });
                    for (k, v) in [self.fpu.cw, self.fpu.status(), tag].into_iter().enumerate() { wr(self, b, k as u32 * step, 2, v as u64); }
                } else {
                    self.fpu.cw = rd(self, b, 0, 2) as u16;
                    let sw = rd(self, b, step, 2) as u16;
                    let tag = rd(self, b, 2 * step, 2) as u16;
                    (self.fpu.cc, self.fpu.top) = (sw & 0x4700, (sw >> 11 & 7) as u8);
                    self.fpu.full = (0..8).fold(0, |f, k| f | (((tag >> (2 * k) & 3 != 3) as u8) << k));
                }
                if op == 0xdd {
                    for k in 0..8u8 {
                        let p = env + 10 * k as u32;
                        if store {
                            let (lo, hi) = to80(self.fpu.get(k));
                            wr(self, b, p, 8, lo);
                            wr(self, b, p + 8, 2, hi as u64);
                        } else {
                            let v = from80(rd(self, b, p, 4) as u64 | (rd(self, b, p + 4, 4) as u64) << 32, rd(self, b, p + 8, 2) as u16);
                            let a = self.fpu.at(k);
                            self.fpu.st[a] = v;
                        }
                    }
                    if store { self.fpu = Fpu::default(); }
                }
            }
            // Numeri BCD (FBLD, FBSTP).
            (0xdf, 4) => {
                let mut v = 0.0;
                for k in (0..9).rev() { let d = rd(self, b, k, 1); v = v * 100.0 + ((d >> 4) * 10 + (d & 15)) as f64; }
                if rd(self, b, 9, 1) & 0x80 != 0 { v = -v; }
                self.fpu.push(v)
            }
            (0xdf, 6) => {
                let mut v = libm::fabs(self.fpu.round(top)) as u64;
                for k in 0..9 { wr(self, b, k, 1, (v % 10) | (v / 10 % 10) << 4); v /= 100; }
                wr(self, b, 9, 1, (top.is_sign_negative() as u64) << 7);
                self.fpu.pop()
            }
            _ => {}
        }
    }

    fn float_reg(&mut self, op: u8, byte: u8, g: u8, i: u8) {
        let x = self.fpu.get(i);
        let top = self.fpu.get(0);
        // In DC e DE il risultato va in st(i) e le sottrazioni e divisioni sono scambiate.
        let swapped = if g >= 4 { g ^ 1 } else { g };
        // Quelle del Pentium Pro, che parlano coi flag: FCOMI e FUCOMI (DF anche toglie), FCMOVcc.
        if let (0xdb | 0xdf, 0xe8..=0xf7) = (op, byte) {
            let k = if top > x { 0 } else if top < x { CF } else if top == x { ZF } else { ZF | PF | CF };
            self.flags = self.flags & !(ZF | PF | CF | OF | SF | AF) | k;
            if op == 0xdf { self.fpu.pop() }
            return;
        }
        if let (0xda | 0xdb, 0xc0..=0xdf) = (op, byte) {
            let mask = [CF, ZF, CF | ZF, PF][g as usize & 3];
            if (self.flags & mask != 0) == (op == 0xda) { self.fpu.set(0, x) }
            return;
        }
        let f = &mut self.fpu;
        match (op, byte) {
            (0xd8, _) => f.op(g, 0, x),
            (0xdc, _) => f.op(swapped, i, top),
            (0xde, 0xd9) => { f.compare(top, f.get(1)); f.pop(); f.pop() }
            (0xde, _) => { f.op(swapped, i, top); f.pop() }
            (0xd9, 0xc0..=0xc7) => f.push(x),
            (0xd9, 0xc8..=0xcf) => { f.set(0, x); f.set(i, top) }
            (0xd9, 0xd0) => {}
            (0xd9, _) => f.alone(byte),
            (0xda, 0xe9) => { f.compare(top, f.get(1)); f.pop(); f.pop() }
            (0xdb, 0xe2) => f.cc = 0,
            (0xdb, 0xe3) => *f = Fpu::default(),
            (0xdd, 0xc0..=0xc7) => f.full &= !(1 << f.at(i)),
            (0xdd, 0xd0..=0xdf) => { f.set(i, top); if g == 3 { f.pop() } }
            (0xdd, 0xe0..=0xef) => { f.compare(top, x); if g == 5 { f.pop() } }
            (0xdf, 0xe0) => { let s = f.status() as u32; self.set_reg(AX, 2, s) }
            _ => {}
        }
    }
}
