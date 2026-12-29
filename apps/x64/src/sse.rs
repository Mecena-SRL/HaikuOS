//! SSE e SSE2: i registri da 128 bit, a corsie di 8, 16, 32 o 64 bit.
use crate::*;

/// `f` su ogni corsia di `bits` bit.
fn lanes(a: u128, b: u128, bits: u32, f: impl Fn(u64, u64) -> u64) -> u128 {
    let m = u64::MAX >> (64 - bits);
    (0..128 / bits).fold(0, |r, k| {
        let s = k * bits;
        r | ((f((a >> s) as u64 & m, (b >> s) as u64 & m) & m) as u128) << s
    })
}

/// Il valore col segno di una corsia.
fn s(x: u64, bits: u32) -> i64 {
    (x << (64 - bits)) as i64 >> (64 - bits)
}

/// Alterna le corsie di due registri, partendo dalla metà bassa o alta.
fn unpack(a: u128, b: u128, bits: u32, high: bool) -> u128 {
    let m = (1u128 << bits) - 1;
    let from = if high { 64 } else { 0 };
    (0..64 / bits).fold(0, |r, k| {
        let at = from + k * bits;
        r | (a >> at & m) << (2 * k * bits) | (b >> at & m) << ((2 * k + 1) * bits)
    })
}

/// Stringe le corsie di due registri alla metà dei bit, con saturazione.
fn pack(a: u128, b: u128, bits: u32, min: i64, max: i64) -> u128 {
    let n = 128 / bits;
    (0..2 * n).fold(0, |r, k| {
        let x = ((if k < n { a } else { b }) >> (k % n * bits)) as u64;
        let x = s(x & (u64::MAX >> (64 - bits)), bits).clamp(min, max) as u64;
        r | ((x & (u64::MAX >> (64 - bits / 2))) as u128) << (k * bits / 2)
    })
}

/// Scorrimento di ogni corsia: 2 logico a destra, 4 aritmetico, 6 a sinistra.
fn shift(a: u128, kind: usize, count: u64, bits: u32) -> u128 {
    let over = count >= bits as u64;
    lanes(a, 0, bits, |x, _| match kind {
        2 if over => 0,
        2 => x >> count,
        4 => (s(x, bits) >> count.min(bits as u64 - 1)) as u64,
        _ if over => 0,
        _ => x << count,
    })
}

fn f32s(a: u128, b: u128, n: u32, f: impl Fn(f32, f32) -> f32) -> u128 {
    (0..n).fold(a, |r, k| {
        let s = 32 * k;
        let v = f(f32::from_bits((a >> s) as u32), f32::from_bits((b >> s) as u32));
        r & !(0xFFFF_FFFF << s) | (v.to_bits() as u128) << s
    })
}

fn f64s(a: u128, b: u128, n: u32, f: impl Fn(f64, f64) -> f64) -> u128 {
    (0..n).fold(a, |r, k| {
        let s = 64 * k;
        let v = f(f64::from_bits((a >> s) as u64), f64::from_bits((b >> s) as u64));
        r & !((u64::MAX as u128) << s) | (v.to_bits() as u128) << s
    })
}

fn compare(kind: u64, a: f64, b: f64) -> bool {
    let nan = a.is_nan() || b.is_nan();
    match kind & 7 {
        0 => a == b,
        1 => a < b,
        2 => a <= b,
        3 => nan,
        4 => a != b,
        5 => !(a < b),
        6 => !(a <= b),
        _ => !nan,
    }
}

impl Cpu {
    /// L'operando sorgente di `n` byte (4, 8 o 16) in un registro da 128 bit.
    fn src<B: Bus>(&self, b: &mut B, i: &Ins, m: Rm, n: u32) -> u128 {
        match m {
            Rm::Reg(g) => self.x[g],
            Rm::Mem(a, rel) => {
                let at = self.ea(i, a, rel);
                if n == 16 {
                    b.load(at, 8) as u128 | (b.load(at.wrapping_add(8), 8) as u128) << 64
                } else {
                    b.load(at, n) as u128
                }
            }
        }
    }
    /// Scrive i primi `n` byte di `v`; in un registro lascia il resto.
    fn dst<B: Bus>(&mut self, b: &mut B, i: &Ins, m: Rm, n: u32, v: u128) {
        match m {
            Rm::Reg(g) => {
                let k = u128::MAX >> (128 - 8 * n);
                self.x[g] = self.x[g] & !k | v & k;
            }
            Rm::Mem(a, rel) => {
                let at = self.ea(i, a, rel);
                b.store(at, n.min(8), v as u64 & mask(n.min(8)));
                if n == 16 {
                    b.store(at.wrapping_add(8), 8, (v >> 64) as u64);
                }
            }
        }
    }
    /// Arrotonda come dice MXCSR; fuori dai limiti dà il «numero impossibile».
    fn to_int(&self, f: f64, n: u32, cut: bool) -> u64 {
        let f = match if cut { 3 } else { self.mxcsr >> 13 & 3 } {
            0 => libm::rint(f),
            1 => libm::floor(f),
            2 => libm::ceil(f),
            _ => libm::trunc(f),
        };
        let top = if n == 8 { 9.223372036854775807e18 } else { 2147483648.0 };
        if f >= -top && f < top { f as i64 as u64 & mask(n) } else { 1 << (8 * n - 1) }
    }

    fn fetch_byte<B: Bus>(&mut self, b: &mut B) -> u32 {
        let x = b.load(self.ip, 1) as u32;
        self.ip = self.ip.wrapping_add(1);
        x
    }

    pub(crate) fn sse<B: Bus>(&mut self, b: &mut B, i: &Ins, op: u8) -> Result<(), Stop> {
        // MFENCE e compagni, LDMXCSR, STMXCSR.
        if op == 0xAE {
            let (f, m) = self.modrm(b, i);
            match (f & 7, m) {
                (2, Rm::Mem(..)) => self.mxcsr = self.get(b, i, m, 4) as u32,
                (3, Rm::Mem(..)) => self.put(b, i, m, 4, self.mxcsr as u64),
                (5..=7, _) => {}
                _ => return Err(Stop::Fault(6)),
            }
            return Ok(());
        }
        // Il prefisso che sceglie la forma: nessuno, 66, F3, F2.
        let p = match i.rep {
            0xF3 => 2,
            0xF2 => 3,
            _ => i.o16 as u8,
        };
        let (g, m) = self.modrm(b, i);
        let a = self.x[g];
        let to = Rm::Reg(g);
        let gp = if i.rex & 8 != 0 { 8 } else { 4 };
        match op {
            // MOVUPS MOVUPD MOVSS MOVSD.
            0x10 | 0x11 => {
                let n = [16, 16, 4, 8][p as usize];
                let (from, into) = if op == 0x10 { (m, to) } else { (to, m) };
                let v = self.src(b, i, from, n);
                if let (Rm::Mem(..), Rm::Reg(g), true) = (from, into, n < 16) {
                    self.x[g] = 0;
                }
                self.dst(b, i, into, n, v);
            }
            // MOVLPS MOVHLPS e MOVHPS MOVLHPS.
            0x12 | 0x16 if p < 2 => {
                let v = self.src(b, i, m, 8);
                self.x[g] = match (op, m) {
                    (0x12, Rm::Reg(_)) => a >> 64 << 64 | v >> 64,
                    (0x12, _) => a >> 64 << 64 | v as u64 as u128,
                    _ => a as u64 as u128 | v << 64,
                };
            }
            0x13 => self.dst(b, i, m, 8, a),
            0x17 => self.dst(b, i, m, 8, a >> 64),
            0x14 | 0x15 => {
                let v = self.src(b, i, m, 16);
                self.x[g] = unpack(a, v, if p == 1 { 64 } else { 32 }, op == 0x15);
            }
            0x28 | 0x6F => self.x[g] = self.src(b, i, m, 16),
            0x29 | 0x2B | 0x7F | 0xE7 => self.dst(b, i, m, 16, a),
            0x2A => {
                let x = sext(self.get(b, i, m, gp), gp) as i64;
                let (n, v) = if p == 2 { (4, (x as f32).to_bits() as u128) } else { (8, (x as f64).to_bits() as u128) };
                self.dst(b, i, to, n, v);
            }
            0x2C | 0x2D => {
                let v = self.src(b, i, m, if p == 2 { 4 } else { 8 });
                let f = if p == 2 { f32::from_bits(v as u32) as f64 } else { f64::from_bits(v as u64) };
                let r = self.to_int(f, gp, op == 0x2C);
                self.set_reg(i, g, gp, r);
            }
            // UCOMISS COMISS e le gemelle a 64 bit.
            0x2E | 0x2F => {
                let v = self.src(b, i, m, if p == 0 { 4 } else { 8 });
                let (x, y) = if p == 0 { (f32::from_bits(a as u32) as f64, f32::from_bits(v as u32) as f64) } else { (f64::from_bits(a as u64), f64::from_bits(v as u64)) };
                let k = if x > y { 0 } else if x < y { CF } else if x == y { ZF } else { ZF | PF | CF };
                self.flags = self.flags & !(ZF | PF | CF | OF | SF | AF) | k;
            }
            0x50 => {
                let v = self.src(b, i, m, 16);
                let bits = if p == 1 { 64 } else { 32 };
                let r = (0..128 / bits).fold(0, |r, k| r | ((v >> (k * bits + bits - 1)) as u64 & 1) << k);
                self.set_reg(i, g, 4, r);
            }
            0x51 | 0x58 | 0x59 | 0x5C..=0x5F => {
                let v = self.src(b, i, m, [16, 16, 4, 8][p as usize]);
                self.x[g] = if p == 0 || p == 2 {
                    f32s(a, v, if p == 0 { 4 } else { 1 }, |x, y| match op {
                        0x51 => libm::sqrtf(y),
                        0x58 => x + y,
                        0x59 => x * y,
                        0x5C => x - y,
                        0x5D => if x < y { x } else { y },
                        0x5E => x / y,
                        _ => if x > y { x } else { y },
                    })
                } else {
                    f64s(a, v, if p == 1 { 2 } else { 1 }, |x, y| match op {
                        0x51 => libm::sqrt(y),
                        0x58 => x + y,
                        0x59 => x * y,
                        0x5C => x - y,
                        0x5D => if x < y { x } else { y },
                        0x5E => x / y,
                        _ => if x > y { x } else { y },
                    })
                };
            }
            0x54..=0x57 => {
                let v = self.src(b, i, m, 16);
                self.x[g] = match op {
                    0x54 => a & v,
                    0x55 => !a & v,
                    0x56 => a | v,
                    _ => a ^ v,
                };
            }
            // CVTPS2PD CVTPD2PS CVTSS2SD CVTSD2SS.
            0x5A => {
                let v = self.src(b, i, m, [8, 16, 4, 8][p as usize]);
                let wide = |k: u32| f32::from_bits((v >> (32 * k)) as u32) as f64;
                let narrow = |k: u32| (f64::from_bits((v >> (64 * k)) as u64) as f32).to_bits() as u128;
                match p {
                    0 => self.x[g] = wide(0).to_bits() as u128 | (wide(1).to_bits() as u128) << 64,
                    1 => self.x[g] = narrow(0) | narrow(1) << 32,
                    2 => self.dst(b, i, to, 8, wide(0).to_bits() as u128),
                    _ => self.dst(b, i, to, 4, narrow(0)),
                }
            }
            // CVTDQ2PS CVTPS2DQ CVTTPS2DQ.
            0x5B => {
                let v = self.src(b, i, m, 16);
                self.x[g] = lanes(v, 0, 32, |x, _| match p {
                    0 => (x as i32 as f32).to_bits() as u64,
                    _ => self.to_int(f32::from_bits(x as u32) as f64, 4, p == 2),
                });
            }
            // CVTDQ2PD (F3), CVTTPD2DQ (66), CVTPD2DQ (F2).
            0xE6 => {
                let v = self.src(b, i, m, if p == 2 { 8 } else { 16 });
                self.x[g] = if p == 2 {
                    (v as i32 as f64).to_bits() as u128 | (((v >> 32) as i32 as f64).to_bits() as u128) << 64
                } else {
                    let one = |k: u32| self.to_int(f64::from_bits((v >> (64 * k)) as u64), 4, p == 1) as u128;
                    one(0) | one(1) << 32
                };
            }
            // MOVD MOVQ verso e da un registro intero.
            0x6E => self.x[g] = self.get(b, i, m, gp) as u128,
            0x7E if p == 1 => self.put(b, i, m, gp, a as u64),
            0x7E => self.x[g] = self.src(b, i, m, 8) as u64 as u128,
            0xD6 => {
                self.dst(b, i, m, 8, a);
                if let Rm::Reg(r) = m {
                    self.x[r] = a as u64 as u128;
                }
            }
            0x70 => {
                // L'immediato si legge prima dell'operando: un indirizzo relativo parte dall'istruzione dopo.
                let o = self.fetch_byte(b);
                let v = self.src(b, i, m, 16);
                // Il byte dice quale delle quattro va in ogni posto.
                let pick = |v: u128, bits: u32| (0..4).fold(0u128, |r, k| r | (v >> ((o >> (2 * k) & 3) * bits) & ((1u128 << bits) - 1)) << (k * bits));
                self.x[g] = match p {
                    1 => pick(v, 32),
                    3 => v >> 64 << 64 | pick(v, 16),
                    _ => v as u64 as u128 | pick(v >> 64, 16) << 64,
                };
            }
            // Scorrimenti di un numero fisso.
            0x71..=0x73 => {
                let n = self.fetch_byte(b) as u64;
                let Rm::Reg(r) = m else { return Err(Stop::Fault(6)) };
                let v = self.x[r];
                self.x[r] = match g & 7 {
                    3 if op == 0x73 => if n < 16 { v >> (8 * n) } else { 0 },
                    7 if op == 0x73 => if n < 16 { v << (8 * n) } else { 0 },
                    k @ (2 | 4 | 6) => shift(v, k, n, 16 << (op - 0x71)),
                    _ => return Err(Stop::Fault(6)),
                };
            }
            0xC2 => {
                let k = self.fetch_byte(b) as u64;
                let v = self.src(b, i, m, [16, 16, 4, 8][p as usize]);
                let ones = |c: bool| if c { u64::MAX } else { 0 };
                self.x[g] = match p {
                    0 => lanes(a, v, 32, |x, y| ones(compare(k, f32::from_bits(x as u32) as f64, f32::from_bits(y as u32) as f64))),
                    1 => lanes(a, v, 64, |x, y| ones(compare(k, f64::from_bits(x), f64::from_bits(y)))),
                    2 => a >> 32 << 32 | ones(compare(k, f32::from_bits(a as u32) as f64, f32::from_bits(v as u32) as f64)) as u32 as u128,
                    _ => a >> 64 << 64 | ones(compare(k, f64::from_bits(a as u64), f64::from_bits(v as u64))) as u128,
                };
            }
            // PINSRW, PEXTRW.
            0xC4 => {
                let k = 16 * (self.fetch_byte(b) as u32 & 7);
                let x = self.get(b, i, m, if let Rm::Reg(_) = m { 4 } else { 2 }) as u16;
                self.x[g] = a & !(0xFFFF << k) | (x as u128) << k;
            }
            0xC5 => {
                let v = self.src(b, i, m, 16);
                let k = 16 * (self.fetch_byte(b) as u32 & 7);
                self.set_reg(i, g, 4, (v >> k) as u16 as u64);
            }
            0xC6 => {
                let o = self.fetch_byte(b) as u32;
                let v = self.src(b, i, m, 16);
                self.x[g] = if p == 1 {
                    (a >> (64 * (o & 1))) as u64 as u128 | ((v >> (64 * (o >> 1 & 1))) as u64 as u128) << 64
                } else {
                    (0..4).fold(0, |r, k| r | ((if k < 2 { a } else { v }) >> (32 * (o >> (2 * k) & 3)) & 0xFFFF_FFFF) << (32 * k))
                };
            }
            0xD7 => {
                let v = self.src(b, i, m, 16);
                let r = (0..16).fold(0, |r, k| r | ((v >> (8 * k + 7)) as u64 & 1) << k);
                self.set_reg(i, g, 4, r);
            }
            // Il resto sono operazioni fra interi a corsie, tutte col prefisso 66.
            _ if p == 1 => {
                let v = self.src(b, i, m, 16);
                let n = v as u64;
                let sat = |x: i64, bits: u32| x.clamp(-(1 << (bits - 1)), (1 << (bits - 1)) - 1) as u64;
                let usat = |x: i64, bits: u32| x.clamp(0, (1 << bits) - 1) as u64;
                let ones = |c: bool| if c { u64::MAX } else { 0 };
                self.x[g] = match op {
                    0x60..=0x62 => unpack(a, v, 8 << (op - 0x60), false),
                    0x68..=0x6A => unpack(a, v, 8 << (op - 0x68), true),
                    0x6C | 0x6D => unpack(a, v, 64, op == 0x6D),
                    0x63 => pack(a, v, 16, -128, 127),
                    0x67 => pack(a, v, 16, 0, 255),
                    0x6B => pack(a, v, 32, -32768, 32767),
                    0x64..=0x66 => { let w = 8 << (op - 0x64); lanes(a, v, w, |x, y| ones(s(x, w) > s(y, w))) }
                    0x74..=0x76 => lanes(a, v, 8 << (op - 0x74), |x, y| ones(x == y)),
                    0xD1..=0xD3 => shift(a, 2, n, 16 << (op - 0xD1)),
                    0xE1 | 0xE2 => shift(a, 4, n, 16 << (op - 0xE1)),
                    0xF1..=0xF3 => shift(a, 6, n, 16 << (op - 0xF1)),
                    0xD4 => lanes(a, v, 64, u64::wrapping_add),
                    0xD5 => lanes(a, v, 16, |x, y| x.wrapping_mul(y)),
                    0xD8 | 0xD9 => lanes(a, v, 8 << (op - 0xD8), |x, y| x.saturating_sub(y)),
                    0xDA => lanes(a, v, 8, |x, y| x.min(y)),
                    0xDB => a & v,
                    0xDC | 0xDD => { let w = 8 << (op - 0xDC); lanes(a, v, w, |x, y| usat((x + y) as i64, w)) }
                    0xDE => lanes(a, v, 8, |x, y| x.max(y)),
                    0xDF => !a & v,
                    0xE0 => lanes(a, v, 8, |x, y| (x + y + 1) >> 1),
                    0xE3 => lanes(a, v, 16, |x, y| (x + y + 1) >> 1),
                    0xE4 => lanes(a, v, 16, |x, y| x * y >> 16),
                    0xE5 => lanes(a, v, 16, |x, y| (s(x, 16) * s(y, 16) >> 16) as u64),
                    0xE8 | 0xE9 => { let w = 8 << (op - 0xE8); lanes(a, v, w, |x, y| sat(s(x, w) - s(y, w), w)) }
                    0xEA => lanes(a, v, 16, |x, y| s(x, 16).min(s(y, 16)) as u64),
                    0xEB => a | v,
                    0xEC | 0xED => { let w = 8 << (op - 0xEC); lanes(a, v, w, |x, y| sat(s(x, w) + s(y, w), w)) }
                    0xEE => lanes(a, v, 16, |x, y| s(x, 16).max(s(y, 16)) as u64),
                    0xEF => a ^ v,
                    0xF4 => lanes(a, v, 64, |x, y| (x & 0xFFFF_FFFF) * (y & 0xFFFF_FFFF)),
                    0xF5 => lanes(a, v, 32, |x, y| (s(x, 16) * s(y, 16) + s(x >> 16, 16) * s(y >> 16, 16)) as u64),
                    0xF6 => lanes(a, v, 64, |x, y| (0..8).map(|k| ((x >> (8 * k)) as u8).abs_diff((y >> (8 * k)) as u8) as u64).sum()),
                    0xF8..=0xFB => lanes(a, v, 8 << (op - 0xF8), u64::wrapping_sub),
                    0xFC..=0xFE => lanes(a, v, 8 << (op - 0xFC), u64::wrapping_add),
                    _ => return Err(Stop::Fault(6)),
                };
            }
            _ => return Err(Stop::Fault(6)),
        }
        Ok(())
    }
}
