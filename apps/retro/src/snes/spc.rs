//! Sony SPC700, il processore del suono del SNES: interprete nostro.

pub trait Bus {
    fn read(&mut self, a: u16) -> u8;
    fn write(&mut self, a: u16, v: u8);
}

const C: u8 = 1;
const Z: u8 = 2;
const I: u8 = 4;
const H: u8 = 8;
const B: u8 = 0x10;
const P: u8 = 0x20;
const V: u8 = 0x40;
const N: u8 = 0x80;

#[rustfmt::skip]
const CYCLES: [u8; 256] = [
    2,8,4,5,3,4,3,6,2,6,5,4,5,4,6,8, 2,8,4,5,4,5,5,6,5,5,6,5,2,2,4,6,
    2,8,4,5,3,4,3,6,2,6,5,4,5,4,5,4, 2,8,4,5,4,5,5,6,5,5,6,5,2,2,3,8,
    2,8,4,5,3,4,3,6,2,6,4,4,5,4,6,6, 2,8,4,5,4,5,5,6,5,5,4,5,2,2,4,3,
    2,8,4,5,3,4,3,6,2,6,4,4,5,4,5,5, 2,8,4,5,4,5,5,6,5,5,5,5,2,2,3,6,
    2,8,4,5,3,4,3,6,2,6,5,4,5,2,4,5, 2,8,4,5,4,5,5,6,5,5,5,5,2,2,12,5,
    3,8,4,5,3,4,3,6,2,6,4,4,5,2,4,4, 2,8,4,5,4,5,5,6,5,5,5,5,2,2,3,4,
    3,8,4,5,4,5,4,7,2,5,6,4,5,2,4,9, 2,8,4,5,5,6,6,7,4,5,5,5,2,2,6,3,
    2,8,4,5,3,4,3,6,2,4,5,3,4,3,4,3, 2,8,4,5,4,5,5,6,3,4,5,4,2,2,4,3,
];

#[derive(Default)]
pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub pc: u16,
    pub psw: u8,
    pub stopped: bool,
}

impl Cpu {
    fn fetch(&mut self, b: &mut impl Bus) -> u8 {
        let v = b.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn fetch16(&mut self, b: &mut impl Bus) -> u16 {
        self.fetch(b) as u16 | (self.fetch(b) as u16) << 8
    }
    /// Indirizzo nella pagina diretta.
    fn page(&self, off: u8) -> u16 {
        if self.psw & P != 0 {
            0x100 | off as u16
        } else {
            off as u16
        }
    }
    fn dp(&mut self, b: &mut impl Bus, index: u8) -> u16 {
        let o = self.fetch(b).wrapping_add(index);
        self.page(o)
    }
    fn word(&mut self, b: &mut impl Bus, off: u8) -> u16 {
        let lo = b.read(self.page(off)) as u16;
        lo | (b.read(self.page(off.wrapping_add(1))) as u16) << 8
    }
    fn push(&mut self, b: &mut impl Bus, v: u8) {
        b.write(0x100 | self.sp as u16, v);
        self.sp = self.sp.wrapping_sub(1);
    }
    fn pop(&mut self, b: &mut impl Bus) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        b.read(0x100 | self.sp as u16)
    }
    fn push16(&mut self, b: &mut impl Bus, v: u16) {
        self.push(b, (v >> 8) as u8);
        self.push(b, v as u8);
    }
    fn pop16(&mut self, b: &mut impl Bus) -> u16 {
        self.pop(b) as u16 | (self.pop(b) as u16) << 8
    }

    fn flag(&mut self, f: u8, on: bool) {
        self.psw = if on { self.psw | f } else { self.psw & !f };
    }
    fn nz(&mut self, v: u8) -> u8 {
        self.flag(Z, v == 0);
        self.flag(N, v & 0x80 != 0);
        v
    }

    fn adc(&mut self, x: u8, y: u8) -> u8 {
        let c = (self.psw & C) as u16;
        let r = x as u16 + y as u16 + c;
        self.flag(C, r > 255);
        self.flag(H, (x & 15) + (y & 15) + c as u8 > 15);
        self.flag(V, !(x ^ y) & (x ^ r as u8) & 0x80 != 0);
        self.nz(r as u8)
    }

    fn cmp(&mut self, x: u8, y: u8) {
        self.flag(C, x >= y);
        self.nz(x.wrapping_sub(y));
    }

    /// OR, AND, EOR, CMP, ADC, SBC; CMP ritorna il vecchio valore.
    fn alu(&mut self, k: u8, x: u8, y: u8) -> u8 {
        match k {
            0 => self.nz(x | y),
            1 => self.nz(x & y),
            2 => self.nz(x ^ y),
            3 => {
                self.cmp(x, y);
                x
            }
            4 => self.adc(x, y),
            _ => self.adc(x, !y),
        }
    }

    /// ASL, ROL, LSR, ROR, DEC, INC.
    fn modify(&mut self, k: u8, v: u8) -> u8 {
        let c = self.psw & C;
        let r = match k {
            0 | 1 => {
                self.flag(C, v & 0x80 != 0);
                v << 1 | if k == 1 { c } else { 0 }
            }
            2 | 3 => {
                self.flag(C, v & 1 != 0);
                v >> 1 | if k == 3 { c << 7 } else { 0 }
            }
            4 => v.wrapping_sub(1),
            _ => v.wrapping_add(1),
        };
        self.nz(r)
    }

    fn rmw(&mut self, b: &mut impl Bus, at: u16, k: u8) {
        let v = b.read(at);
        let r = self.modify(k, v);
        b.write(at, r);
    }

    fn branch(&mut self, b: &mut impl Bus, take: bool) -> u32 {
        let d = self.fetch(b) as i8;
        if take {
            self.pc = self.pc.wrapping_add(d as u16);
            2
        } else {
            0
        }
    }

    /// Un'istruzione; ritorna i cicli (a 1,024 MHz).
    pub fn step(&mut self, b: &mut impl Bus) -> u32 {
        if self.stopped {
            return 2;
        }
        let op = self.fetch(b);
        let mut extra = 0;
        let row = op >> 4;
        let odd = row & 1 != 0;
        match op & 15 {
            0 => {
                let f = |x: u8| self.psw & x != 0;
                if odd {
                    let take = match row >> 1 {
                        0 => !f(N),
                        1 => f(N),
                        2 => !f(V),
                        3 => f(V),
                        4 => !f(C),
                        5 => f(C),
                        6 => !f(Z),
                        _ => f(Z),
                    };
                    extra = self.branch(b, take);
                } else {
                    match row {
                        2 => self.psw &= !P,
                        4 => self.psw |= P,
                        6 => self.psw &= !C,
                        8 => self.psw |= C,
                        10 => self.psw |= I,
                        12 => self.psw &= !I,
                        14 => self.psw &= !(V | H),
                        _ => {}
                    }
                }
            }
            1 => {
                self.push16(b, self.pc);
                let at = 0xffde - 2 * row as u16;
                self.pc = b.read(at) as u16 | (b.read(at + 1) as u16) << 8;
            }
            2 => {
                let at = self.dp(b, 0);
                let bit = 1 << (op >> 5);
                let v = b.read(at);
                b.write(at, if odd { v & !bit } else { v | bit });
            }
            3 => {
                let at = self.dp(b, 0);
                let on = b.read(at) & 1 << (op >> 5) != 0;
                extra = self.branch(b, on != odd);
            }
            4..=9 if op < 0xc0 => {
                let k = row >> 1;
                let low = op & 15;
                if low == 9 || (low == 8 && odd) {
                    // Destinazione in memoria.
                    let (dst, src) = match (low, odd) {
                        (9, false) => {
                            let s = self.dp(b, 0);
                            let src = b.read(s);
                            (self.dp(b, 0), src)
                        }
                        (9, true) => {
                            let src = b.read(self.page(self.y));
                            (self.page(self.x), src)
                        }
                        _ => {
                            let src = self.fetch(b);
                            (self.dp(b, 0), src)
                        }
                    };
                    let x = b.read(dst);
                    let r = self.alu(k, x, src);
                    if k != 3 {
                        b.write(dst, r);
                    }
                } else {
                    let v = if low == 8 {
                        self.fetch(b)
                    } else {
                        let at = self.operand(b, op);
                        b.read(at)
                    };
                    self.a = self.alu(k, self.a, v);
                }
            }
            4..=7 => {
                let at = self.operand(b, op);
                if op & 0x20 == 0 {
                    b.write(at, self.a);
                } else {
                    self.a = b.read(at);
                    self.nz(self.a);
                }
            }
            8 => match op {
                0xc8 => {
                    let v = self.fetch(b);
                    self.cmp(self.x, v);
                }
                0xd8 => {
                    let at = self.dp(b, 0);
                    b.write(at, self.x);
                }
                0xe8 => {
                    let v = self.fetch(b);
                    self.a = self.nz(v);
                }
                _ => {
                    let at = self.dp(b, 0);
                    let v = b.read(at);
                    self.x = self.nz(v);
                }
            },
            9 => match op {
                0xc9 => {
                    let at = self.fetch16(b);
                    b.write(at, self.x);
                }
                0xd9 => {
                    let at = self.dp(b, self.y);
                    b.write(at, self.x);
                }
                _ => {
                    let at = if op == 0xe9 { self.fetch16(b) } else { self.dp(b, self.y) };
                    let v = b.read(at);
                    self.x = self.nz(v);
                }
            },
            0xa => self.column_a(b, op),
            0xb => match op {
                0xcb => {
                    let at = self.dp(b, 0);
                    b.write(at, self.y);
                }
                0xdb => {
                    let at = self.dp(b, self.x);
                    b.write(at, self.y);
                }
                0xeb | 0xfb => {
                    let at = self.dp(b, if op == 0xfb { self.x } else { 0 });
                    let v = b.read(at);
                    self.y = self.nz(v);
                }
                _ => {
                    let at = self.dp(b, if odd { self.x } else { 0 });
                    self.rmw(b, at, row >> 1);
                }
            },
            0xc => match op {
                0xcc => {
                    let at = self.fetch16(b);
                    b.write(at, self.y);
                }
                0xec => {
                    let at = self.fetch16(b);
                    let v = b.read(at);
                    self.y = self.nz(v);
                }
                0xdc => self.y = self.modify(4, self.y),
                0xfc => self.y = self.modify(5, self.y),
                _ if odd => self.a = self.modify(row >> 1, self.a),
                _ => {
                    let at = self.fetch16(b);
                    self.rmw(b, at, row >> 1);
                }
            },
            0xd => match row {
                0 => self.push(b, self.psw),
                1 => self.x = self.modify(4, self.x),
                2 => self.push(b, self.a),
                3 => self.x = self.modify(5, self.x),
                4 => self.push(b, self.x),
                5 => self.x = self.nz(self.a),
                6 => self.push(b, self.y),
                7 => self.a = self.nz(self.x),
                8 => {
                    let v = self.fetch(b);
                    self.y = self.nz(v);
                }
                9 => self.x = self.nz(self.sp),
                10 => {
                    let v = self.fetch(b);
                    self.cmp(self.y, v);
                }
                11 => self.sp = self.x,
                12 => {
                    let v = self.fetch(b);
                    self.x = self.nz(v);
                }
                13 => self.a = self.nz(self.y),
                14 => self.psw ^= C,
                _ => self.y = self.nz(self.a),
            },
            0xe => match op {
                0x0e | 0x4e => {
                    let at = self.fetch16(b);
                    let v = b.read(at);
                    self.nz(self.a.wrapping_sub(v));
                    b.write(at, if op == 0x0e { v | self.a } else { v & !self.a });
                }
                0x1e | 0x5e => {
                    let at = self.fetch16(b);
                    let v = b.read(at);
                    self.cmp(if op == 0x1e { self.x } else { self.y }, v);
                }
                0x3e | 0x7e => {
                    let at = self.dp(b, 0);
                    let v = b.read(at);
                    self.cmp(if op == 0x3e { self.x } else { self.y }, v);
                }
                0x2e | 0xde => {
                    let at = self.dp(b, if op == 0xde { self.x } else { 0 });
                    let v = b.read(at);
                    extra = self.branch(b, v != self.a);
                }
                0x6e => {
                    let at = self.dp(b, 0);
                    let v = b.read(at).wrapping_sub(1);
                    b.write(at, v);
                    extra = self.branch(b, v != 0);
                }
                0xfe => {
                    self.y = self.y.wrapping_sub(1);
                    extra = self.branch(b, self.y != 0);
                }
                0x8e => self.psw = self.pop(b),
                0xae => self.a = self.pop(b),
                0xce => self.x = self.pop(b),
                0xee => self.y = self.pop(b),
                0x9e => self.div(),
                _ => {
                    // DAS
                    if self.psw & C == 0 || self.a > 0x99 {
                        self.a = self.a.wrapping_sub(0x60);
                        self.psw &= !C;
                    }
                    if self.psw & H == 0 || self.a & 15 > 9 {
                        self.a = self.a.wrapping_sub(6);
                    }
                    self.nz(self.a);
                }
            },
            _ => self.column_f(b, op),
        }
        CYCLES[op as usize] as u32 + extra
    }

    /// Indirizzo dell'operando delle colonne 4-7.
    fn operand(&mut self, b: &mut impl Bus, op: u8) -> u16 {
        let odd = op & 0x10 != 0;
        match (op & 15, odd) {
            (4, false) => self.dp(b, 0),
            (4, true) => self.dp(b, self.x),
            (5, false) => self.fetch16(b),
            (5, true) => self.fetch16(b).wrapping_add(self.x as u16),
            (6, false) => self.page(self.x),
            (6, true) => self.fetch16(b).wrapping_add(self.y as u16),
            (_, false) => {
                let o = self.fetch(b).wrapping_add(self.x);
                self.word(b, o)
            }
            (_, true) => {
                let o = self.fetch(b);
                self.word(b, o).wrapping_add(self.y as u16)
            }
        }
    }

    fn column_a(&mut self, b: &mut impl Bus, op: u8) {
        if op & 0x10 == 0 {
            // Operazioni su un bit: 13 bit di indirizzo e 3 di posizione.
            let w = self.fetch16(b);
            let (at, bit) = (w & 0x1fff, w >> 13);
            let v = b.read(at);
            let on = v >> bit & 1 != 0;
            let c = self.psw & C != 0;
            match op >> 5 {
                0 => self.flag(C, c | on),
                1 => self.flag(C, c | !on),
                2 => self.flag(C, c & on),
                3 => self.flag(C, c & !on),
                4 => self.flag(C, c ^ on),
                5 => self.flag(C, on),
                6 => b.write(at, v & !(1 << bit) | (c as u8) << bit),
                _ => b.write(at, v ^ 1 << bit),
            }
            return;
        }
        if op == 0xfa {
            let s = self.dp(b, 0);
            let v = b.read(s);
            let d = self.dp(b, 0);
            b.write(d, v);
            return;
        }
        let off = self.fetch(b);
        let v = self.word(b, off);
        let ya = (self.y as u16) << 8 | self.a as u16;
        let store = |cpu: &mut Cpu, b: &mut dyn FnMut(u16, u8), v: u16| {
            b(cpu.page(off), v as u8);
            b(cpu.page(off.wrapping_add(1)), (v >> 8) as u8);
        };
        let r = match op {
            0x1a | 0x3a => {
                let r = if op == 0x1a { v.wrapping_sub(1) } else { v.wrapping_add(1) };
                store(self, &mut |a, x| b.write(a, x), r);
                r
            }
            0x5a => {
                self.flag(C, ya >= v);
                ya.wrapping_sub(v)
            }
            0x7a | 0x9a => {
                // Due somme a 8 bit: i flag sono quelli del byte alto.
                let sub = op == 0x9a;
                self.flag(C, sub);
                let m = if sub { !v } else { v };
                let lo = self.adc(self.a, m as u8);
                let hi = self.adc(self.y, (m >> 8) as u8);
                (self.a, self.y) = (lo, hi);
                (hi as u16) << 8 | lo as u16
            }
            0xba => {
                (self.a, self.y) = (v as u8, (v >> 8) as u8);
                v
            }
            _ => return store(self, &mut |a, x| b.write(a, x), ya),
        };
        self.flag(Z, r == 0);
        self.flag(N, r & 0x8000 != 0);
    }

    fn column_f(&mut self, b: &mut impl Bus, op: u8) {
        match op {
            0x0f => {
                self.push16(b, self.pc);
                self.push(b, self.psw);
                self.psw = (self.psw | B) & !I;
                self.pc = b.read(0xffde) as u16 | (b.read(0xffdf) as u16) << 8;
            }
            0x1f => {
                let at = self.fetch16(b).wrapping_add(self.x as u16);
                self.pc = b.read(at) as u16 | (b.read(at.wrapping_add(1)) as u16) << 8;
            }
            0x2f => {
                self.branch(b, true);
            }
            0x3f => {
                let to = self.fetch16(b);
                self.push16(b, self.pc);
                self.pc = to;
            }
            0x4f => {
                let to = 0xff00 | self.fetch(b) as u16;
                self.push16(b, self.pc);
                self.pc = to;
            }
            0x5f => self.pc = self.fetch16(b),
            0x6f => self.pc = self.pop16(b),
            0x7f => {
                self.psw = self.pop(b);
                self.pc = self.pop16(b);
            }
            0x8f => {
                let v = self.fetch(b);
                let at = self.dp(b, 0);
                b.write(at, v);
            }
            0x9f => {
                self.a = self.a.rotate_left(4);
                self.nz(self.a);
            }
            0xaf => {
                b.write(self.page(self.x), self.a);
                self.x = self.x.wrapping_add(1);
            }
            0xbf => {
                let v = b.read(self.page(self.x));
                self.a = self.nz(v);
                self.x = self.x.wrapping_add(1);
            }
            0xcf => {
                let r = self.y as u16 * self.a as u16;
                (self.a, self.y) = (r as u8, (r >> 8) as u8);
                self.nz(self.y);
            }
            0xdf => {
                if self.psw & C != 0 || self.a > 0x99 {
                    self.a = self.a.wrapping_add(0x60);
                    self.psw |= C;
                }
                if self.psw & H != 0 || self.a & 15 > 9 {
                    self.a = self.a.wrapping_add(6);
                }
                self.nz(self.a);
            }
            _ => self.stopped = true,
        }
    }

    fn div(&mut self) {
        let ya = (self.y as u32) << 8 | self.a as u32;
        let x = self.x as u32;
        self.flag(V, self.y >= self.x);
        self.flag(H, self.y & 15 >= self.x & 15);
        let (q, r) = if (self.y as u32) < x * 2 {
            (ya / x, ya % x)
        } else {
            (255 - (ya - x * 512) / (256 - x), x + (ya - x * 512) % (256 - x))
        };
        (self.a, self.y) = (q as u8, r as u8);
        self.nz(self.a);
    }
}
