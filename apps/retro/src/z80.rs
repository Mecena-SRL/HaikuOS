//! Lo Z80 di Master System, Game Gear e Mega Drive. La memoria e le porte le dà `Bus`; `step` torna i cicli.

pub trait Bus {
    fn read(&mut self, a: u16) -> u8;
    fn write(&mut self, a: u16, v: u8);
    fn input(&mut self, port: u16) -> u8;
    fn output(&mut self, port: u16, v: u8);
}

const CF: u8 = 1;
const NF: u8 = 2;
const PV: u8 = 4;
const XF: u8 = 8;
const HF: u8 = 16;
const YF: u8 = 32;
const ZF: u8 = 64;
const SF: u8 = 128;

const F: usize = 6;
const A: usize = 7;

#[derive(Default, Clone)]
pub struct Cpu {
    /// B C D E H L F A, e la seconda serie.
    pub r: [u8; 8],
    alt: [u8; 8],
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    i: u8,
    rr: u8,
    pub iff1: bool,
    iff2: bool,
    im: u8,
    pub halted: bool,
    ei: bool,
    t: u32,
}

fn parity(v: u8) -> u8 { if v.count_ones() & 1 == 0 { PV } else { 0 } }
fn szxy(v: u8) -> u8 { v & (SF | YF | XF) | if v == 0 { ZF } else { 0 } }

impl Cpu {
    fn rd<B: Bus>(&mut self, b: &mut B, a: u16) -> u8 { self.t += 3; b.read(a) }
    fn wr<B: Bus>(&mut self, b: &mut B, a: u16, v: u8) { self.t += 3; b.write(a, v) }
    fn fetch<B: Bus>(&mut self, b: &mut B) -> u8 { let v = self.rd(b, self.pc); self.pc = self.pc.wrapping_add(1); v }
    fn opcode<B: Bus>(&mut self, b: &mut B) -> u8 { self.t += 1; self.rr = self.rr & 0x80 | (self.rr + 1) & 0x7f; self.fetch(b) }
    fn imm16<B: Bus>(&mut self, b: &mut B) -> u16 { let l = self.fetch(b); u16::from_le_bytes([l, self.fetch(b)]) }
    fn rd16<B: Bus>(&mut self, b: &mut B, a: u16) -> u16 { let l = self.rd(b, a); u16::from_le_bytes([l, self.rd(b, a.wrapping_add(1))]) }
    fn wr16<B: Bus>(&mut self, b: &mut B, a: u16, v: u16) { self.wr(b, a, v as u8); self.wr(b, a.wrapping_add(1), (v >> 8) as u8); }
    fn push<B: Bus>(&mut self, b: &mut B, v: u16) {
        self.t += 1;
        self.sp = self.sp.wrapping_sub(1);
        self.wr(b, self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.wr(b, self.sp, v as u8);
    }
    fn pop<B: Bus>(&mut self, b: &mut B) -> u16 { let v = self.rd16(b, self.sp); self.sp = self.sp.wrapping_add(2); v }

    fn pair(&self, i: usize) -> u16 { u16::from_be_bytes([self.r[i], self.r[i + 1]]) }
    fn set_pair(&mut self, i: usize, v: u16) { [self.r[i], self.r[i + 1]] = v.to_be_bytes(); }
    /// HL, o l'indice che il prefisso mette al suo posto (`idx` 1 IX, 2 IY).
    fn hl(&self, idx: u8) -> u16 { match idx { 1 => self.ix, 2 => self.iy, _ => self.pair(4) } }
    fn set_hl(&mut self, idx: u8, v: u16) { match idx { 1 => self.ix = v, 2 => self.iy = v, _ => self.set_pair(4, v) } }
    /// BC DE HL SP, oppure AF al posto di SP.
    fn rp(&self, p: u8, idx: u8, af: bool) -> u16 {
        match p { 0 => self.pair(0), 1 => self.pair(2), 2 => self.hl(idx), _ if af => u16::from_be_bytes([self.r[A], self.r[F]]), _ => self.sp }
    }
    fn set_rp(&mut self, p: u8, idx: u8, af: bool, v: u16) {
        match p { 0 => self.set_pair(0, v), 1 => self.set_pair(2, v), 2 => self.set_hl(idx, v), _ if af => [self.r[A], self.r[F]] = v.to_be_bytes(), _ => self.sp = v }
    }
    /// L'indirizzo di (HL), o di (IX+d).
    fn addr<B: Bus>(&mut self, b: &mut B, idx: u8) -> u16 {
        if idx == 0 { return self.pair(4); }
        let d = self.fetch(b) as i8;
        self.t += 5;
        self.hl(idx).wrapping_add(d as u16)
    }
    /// Un registro a 8 bit (non 6); col prefisso H e L sono le metà dell'indice.
    fn reg(&self, i: u8, idx: u8) -> u8 {
        if idx != 0 && (i == 4 || i == 5) { let v = self.hl(idx); if i == 4 { (v >> 8) as u8 } else { v as u8 } } else { self.r[i as usize] }
    }
    fn set_reg(&mut self, i: u8, idx: u8, v: u8) {
        if idx != 0 && (i == 4 || i == 5) {
            let old = self.hl(idx);
            self.set_hl(idx, if i == 4 { old & 0x00ff | (v as u16) << 8 } else { old & 0xff00 | v as u16 });
        } else {
            self.r[i as usize] = v;
        }
    }
    fn cond(&self, y: u8) -> bool {
        let f = [ZF, CF, PV, SF][(y >> 1) as usize];
        (self.r[F] & f != 0) == (y & 1 != 0)
    }

    fn add(&mut self, v: u8, c: u8) -> u8 {
        let a = self.r[A];
        let s = a as u16 + v as u16 + c as u16;
        let r = s as u8;
        self.r[F] = szxy(r) | (a ^ v ^ r) & HF | if !(a ^ v) & (a ^ r) & 0x80 != 0 { PV } else { 0 } | (s >> 8) as u8;
        r
    }
    fn sub(&mut self, v: u8, c: u8) -> u8 {
        let a = self.r[A];
        let s = (a as u16).wrapping_sub(v as u16).wrapping_sub(c as u16);
        let r = s as u8;
        self.r[F] = szxy(r) | (a ^ v ^ r) & HF | if (a ^ v) & (a ^ r) & 0x80 != 0 { PV } else { 0 } | NF | (s >> 15) as u8;
        r
    }
    /// ADD ADC SUB SBC AND XOR OR CP.
    fn alu(&mut self, k: u8, v: u8) {
        let c = self.r[F] & CF;
        match k {
            0 => self.r[A] = self.add(v, 0),
            1 => self.r[A] = self.add(v, c),
            2 => self.r[A] = self.sub(v, 0),
            3 => self.r[A] = self.sub(v, c),
            4..=6 => {
                let r = match k { 4 => self.r[A] & v, 5 => self.r[A] ^ v, _ => self.r[A] | v };
                self.r[A] = r;
                self.r[F] = szxy(r) | parity(r) | if k == 4 { HF } else { 0 };
            }
            _ => {
                self.sub(v, 0);
                self.r[F] = self.r[F] & !(XF | YF) | v & (XF | YF);
            }
        }
    }
    fn inc(&mut self, v: u8, dec: bool) -> u8 {
        let r = if dec { v.wrapping_sub(1) } else { v.wrapping_add(1) };
        let h = if dec { v & 15 == 0 } else { v & 15 == 15 };
        let o = v == if dec { 0x80 } else { 0x7f };
        self.r[F] = self.r[F] & CF | szxy(r) | if h { HF } else { 0 } | if o { PV } else { 0 } | if dec { NF } else { 0 };
        r
    }
    /// RLC RRC RL RR SLA SRA SLL SRL.
    fn rot(&mut self, k: u8, v: u8) -> u8 {
        let c = self.r[F] & CF;
        let (r, o) = match k {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | c, v >> 7),
            3 => (v >> 1 | c << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | v & 0x80, v & 1),
            6 => (v << 1 | 1, v >> 7),
            _ => (v >> 1, v & 1),
        };
        self.r[F] = szxy(r) | parity(r) | o;
        r
    }
    fn add16(&mut self, a: u16, v: u16) -> u16 {
        let s = a as u32 + v as u32;
        let r = s as u16;
        self.t += 7;
        self.r[F] = self.r[F] & (SF | ZF | PV) | ((a ^ v ^ r) >> 8) as u8 & HF | (r >> 8) as u8 & (XF | YF) | (s >> 16) as u8;
        r
    }
    fn daa(&mut self) {
        let (a, f) = (self.r[A], self.r[F]);
        let mut d = 0;
        let mut c = f & CF;
        if f & HF != 0 || a & 15 > 9 { d |= 6; }
        if c != 0 || a > 0x99 { d |= 0x60; c = CF; }
        let r = if f & NF != 0 { a.wrapping_sub(d) } else { a.wrapping_add(d) };
        self.r[A] = r;
        self.r[F] = szxy(r) | parity(r) | (a ^ r) & HF | f & NF | c;
    }

    /// Interruzione mascherabile (modo 1, o il vettore 0xFF degli altri). Falso se spente.
    pub fn irq<B: Bus>(&mut self, b: &mut B) -> bool {
        if !self.iff1 || self.ei { return false; }
        self.halted = false;
        self.iff1 = false;
        self.iff2 = false;
        self.push(b, self.pc);
        self.pc = if self.im == 2 { self.rd16(b, (self.i as u16) << 8 | 0xff) } else { 0x38 };
        true
    }
    pub fn nmi<B: Bus>(&mut self, b: &mut B) {
        self.halted = false;
        self.iff1 = false;
        self.push(b, self.pc);
        self.pc = 0x66;
    }

    pub fn step<B: Bus>(&mut self, b: &mut B) -> u32 {
        self.t = 0;
        self.ei = false;
        if self.halted { return 4; }
        let mut idx = 0;
        let mut op = self.opcode(b);
        while op == 0xdd || op == 0xfd {
            idx = if op == 0xdd { 1 } else { 2 };
            op = self.opcode(b);
        }
        match op {
            0xcb => self.cb(b, idx),
            0xed => { let op = self.opcode(b); self.ed(b, op); }
            _ => self.base(b, op, idx),
        }
        self.t
    }

    fn base<B: Bus>(&mut self, b: &mut B, op: u8, idx: u8) {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        match (x, z) {
            (1, _) => {
                if op == 0x76 { self.halted = true; }
                else if y == 6 { let a = self.addr(b, idx); self.wr(b, a, self.r[z as usize]); }
                else if z == 6 { let a = self.addr(b, idx); self.r[y as usize] = self.rd(b, a); }
                else { let v = self.reg(z, idx); self.set_reg(y, idx, v); }
            }
            (2, _) => {
                let v = if z == 6 { let a = self.addr(b, idx); self.rd(b, a) } else { self.reg(z, idx) };
                self.alu(y, v);
            }
            (0, 0) => match y {
                0 => {}
                1 => { core::mem::swap(&mut self.r[F], &mut self.alt[F]); core::mem::swap(&mut self.r[A], &mut self.alt[A]); }
                _ => {
                    let d = self.fetch(b) as i8;
                    let va = match y {
                        2 => { self.r[0] = self.r[0].wrapping_sub(1); self.t += 1; self.r[0] != 0 }
                        3 => true,
                        _ => self.cond(y - 4),
                    };
                    if va { self.pc = self.pc.wrapping_add(d as u16); self.t += 5; }
                }
            },
            (0, 1) if q == 0 => { let v = self.imm16(b); self.set_rp(p, idx, false, v); }
            (0, 1) => { let r = self.add16(self.hl(idx), self.rp(p, idx, false)); self.set_hl(idx, r); }
            (0, 2) => match (p, q) {
                (0 | 1, _) => {
                    let a = self.pair(p as usize * 2);
                    if q == 0 { self.wr(b, a, self.r[A]) } else { self.r[A] = self.rd(b, a) }
                }
                (2, 0) => { let a = self.imm16(b); self.wr16(b, a, self.hl(idx)); }
                (2, _) => { let a = self.imm16(b); let v = self.rd16(b, a); self.set_hl(idx, v); }
                (_, 0) => { let a = self.imm16(b); self.wr(b, a, self.r[A]); }
                _ => { let a = self.imm16(b); self.r[A] = self.rd(b, a); }
            },
            (0, 3) => {
                let v = self.rp(p, idx, false);
                self.set_rp(p, idx, false, if q == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                self.t += 2;
            }
            (0, 4 | 5) => {
                if y == 6 {
                    let a = self.addr(b, idx);
                    let v = self.rd(b, a);
                    let r = self.inc(v, z == 5);
                    self.t += 1;
                    self.wr(b, a, r);
                } else {
                    let v = self.reg(y, idx);
                    let r = self.inc(v, z == 5);
                    self.set_reg(y, idx, r);
                }
            }
            (0, 6) => {
                if y == 6 { let a = self.addr(b, idx); let v = self.fetch(b); self.wr(b, a, v); }
                else { let v = self.fetch(b); self.set_reg(y, idx, v); }
            }
            (0, _) => match y {
                0..=3 => {
                    let f = self.r[F] & (SF | ZF | PV);
                    self.r[A] = self.rot(y, self.r[A]);
                    self.r[F] = f | self.r[F] & CF | self.r[A] & (XF | YF);
                }
                4 => self.daa(),
                5 => { self.r[A] = !self.r[A]; self.r[F] = self.r[F] & (SF | ZF | PV | CF) | HF | NF | self.r[A] & (XF | YF); }
                6 => self.r[F] = self.r[F] & (SF | ZF | PV) | CF | self.r[A] & (XF | YF),
                _ => {
                    let c = self.r[F] & CF;
                    self.r[F] = self.r[F] & (SF | ZF | PV) | if c != 0 { HF } else { CF } | self.r[A] & (XF | YF);
                }
            },
            (3, 0) => { self.t += 1; if self.cond(y) { self.pc = self.pop(b); } }
            (3, 1) if q == 0 => { let v = self.pop(b); self.set_rp(p, idx, true, v); }
            (3, 1) => match p {
                0 => self.pc = self.pop(b),
                1 => for i in 0..6 { core::mem::swap(&mut self.r[i], &mut self.alt[i]); },
                2 => self.pc = self.hl(idx),
                _ => self.sp = self.hl(idx),
            },
            (3, 2) => { let a = self.imm16(b); if self.cond(y) { self.pc = a; } }
            (3, 3) => match y {
                0 => self.pc = self.imm16(b),
                2 => { let n = self.fetch(b); self.t += 4; b.output((self.r[A] as u16) << 8 | n as u16, self.r[A]); }
                3 => { let n = self.fetch(b); self.t += 4; self.r[A] = b.input((self.r[A] as u16) << 8 | n as u16); }
                4 => {
                    let v = self.rd16(b, self.sp);
                    self.t += 3;
                    self.wr16(b, self.sp, self.hl(idx));
                    self.set_hl(idx, v);
                }
                5 => for i in 2..4 { self.r.swap(i, i + 2); },
                6 => { self.iff1 = false; self.iff2 = false; }
                7 => { self.iff1 = true; self.iff2 = true; self.ei = true; }
                _ => {}
            },
            (3, 4) => { let a = self.imm16(b); if self.cond(y) { self.push(b, self.pc); self.pc = a; } }
            (3, 5) if q == 0 => { let v = self.rp(p, idx, true); self.push(b, v); }
            (3, 5) => { let a = self.imm16(b); self.push(b, self.pc); self.pc = a; }
            (3, 6) => { let v = self.fetch(b); self.alu(y, v); }
            _ => { self.push(b, self.pc); self.pc = y as u16 * 8; }
        }
    }

    fn cb<B: Bus>(&mut self, b: &mut B, idx: u8) {
        // Con l'indice lo spostamento viene prima del codice.
        let a = if idx != 0 { self.addr(b, idx) } else { self.pair(4) };
        let op = self.opcode(b);
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let mem = idx != 0 || z == 6;
        let v = if mem { self.t += 1; self.rd(b, a) } else { self.r[z as usize] };
        let r = match x {
            0 => self.rot(y, v),
            1 => {
                let t = v & 1 << y;
                let xy = if mem { (a >> 8) as u8 } else { v };
                self.r[F] = self.r[F] & CF | HF | xy & (XF | YF) | if t == 0 { ZF | PV } else { t & SF };
                return;
            }
            2 => v & !(1 << y),
            _ => v | 1 << y,
        };
        if mem { self.wr(b, a, r); }
        if z != 6 { self.r[z as usize] = r; }
    }

    fn ed<B: Bus>(&mut self, b: &mut B, op: u8) {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let (p, q) = (y >> 1, y & 1);
        if x == 2 && z <= 3 && y >= 4 { return self.blocco(b, y, z); }
        if x != 1 { return; }
        match z {
            0 => {
                let v = b.input(self.pair(0));
                self.t += 4;
                if y != 6 { self.r[y as usize] = v; }
                self.r[F] = self.r[F] & CF | szxy(v) | parity(v);
            }
            1 => { self.t += 4; b.output(self.pair(0), if y == 6 { 0 } else { self.r[y as usize] }); }
            2 => {
                let (a, v, c) = (self.pair(4), self.rp(p, 0, false), (self.r[F] & CF) as u32);
                let (s, o) = if q == 0 {
                    ((a as u32).wrapping_sub(v as u32).wrapping_sub(c), (a ^ v) & (a ^ (a.wrapping_sub(v).wrapping_sub(c as u16))))
                } else {
                    (a as u32 + v as u32 + c, !(a ^ v) & (a ^ (a.wrapping_add(v).wrapping_add(c as u16))))
                };
                let r = s as u16;
                self.set_pair(4, r);
                self.t += 7;
                self.r[F] = (r >> 8) as u8 & (SF | XF | YF) | if r == 0 { ZF } else { 0 } | ((a ^ v ^ r) >> 8) as u8 & HF
                    | if o & 0x8000 != 0 { PV } else { 0 } | if q == 0 { NF } else { 0 } | (s >> 16) as u8 & CF;
            }
            3 => {
                let a = self.imm16(b);
                if q == 0 { self.wr16(b, a, self.rp(p, 0, false)); } else { let v = self.rd16(b, a); self.set_rp(p, 0, false, v); }
            }
            4 => { let v = self.r[A]; self.r[A] = 0; self.r[A] = self.sub(v, 0); }
            5 => { self.iff1 = self.iff2; self.pc = self.pop(b); }
            6 => self.im = [0, 0, 1, 2][(y & 3) as usize],
            _ => match y {
                0 => { self.i = self.r[A]; self.t += 1; }
                1 => { self.rr = self.r[A]; self.t += 1; }
                2 | 3 => {
                    self.r[A] = if y == 2 { self.i } else { self.rr };
                    self.t += 1;
                    self.r[F] = self.r[F] & CF | szxy(self.r[A]) | if self.iff2 { PV } else { 0 };
                }
                4 | 5 => {
                    // RRD e RLD: le cifre ruotano fra A e (HL).
                    let a = self.pair(4);
                    let v = self.rd(b, a);
                    let ac = self.r[A];
                    let (nv, na) = if y == 4 { (ac << 4 | v >> 4, ac & 0xf0 | v & 15) } else { (v << 4 | ac & 15, ac & 0xf0 | v >> 4) };
                    self.t += 4;
                    self.wr(b, a, nv);
                    self.r[A] = na;
                    self.r[F] = self.r[F] & CF | szxy(na) | parity(na);
                }
                _ => {}
            },
        }
    }

    /// LDI CPI INI OUTI e le loro forme ripetute.
    fn blocco<B: Bus>(&mut self, b: &mut B, y: u8, z: u8) {
        let d: u16 = if y & 1 != 0 { 0xffff } else { 1 };
        let (mut hl, mut bc) = (self.pair(4), self.pair(0));
        let mut again;
        match z {
            0 => {
                let v = self.rd(b, hl);
                let de = self.pair(2);
                self.wr(b, de, v);
                self.set_pair(2, de.wrapping_add(d));
                bc = bc.wrapping_sub(1);
                let n = v.wrapping_add(self.r[A]);
                self.r[F] = self.r[F] & (SF | ZF | CF) | n & XF | (n << 4) & YF | if bc != 0 { PV } else { 0 };
                again = bc != 0;
                self.t += 2;
            }
            1 => {
                let v = self.rd(b, hl);
                let c = self.r[F] & CF;
                let r = self.r[A].wrapping_sub(v);
                let h = (self.r[A] ^ v ^ r) & HF;
                bc = bc.wrapping_sub(1);
                let n = r.wrapping_sub(h >> 4);
                self.r[F] = r & SF | if r == 0 { ZF } else { 0 } | h | n & XF | (n << 4) & YF | if bc != 0 { PV } else { 0 } | NF | c;
                again = bc != 0 && r != 0;
                self.t += 5;
            }
            _ => {
                let v;
                if z == 2 {
                    v = b.input(bc);
                    self.wr(b, hl, v);
                    self.r[0] = self.r[0].wrapping_sub(1);
                } else {
                    v = self.rd(b, hl);
                    self.r[0] = self.r[0].wrapping_sub(1);
                    b.output(self.pair(0), v);
                }
                bc = self.pair(0);
                again = self.r[0] != 0;
                self.t += 5;
                let l = if z == 3 { hl.wrapping_add(d) as u8 } else { self.r[1].wrapping_add(d as u8) };
                let k = v as u16 + l as u16;
                self.r[F] = szxy(self.r[0]) | if v & 0x80 != 0 { NF } else { 0 } | if k > 255 { HF | CF } else { 0 } | parity(k as u8 & 7 ^ self.r[0]);
            }
        }
        hl = hl.wrapping_add(d);
        self.set_pair(4, hl);
        self.set_pair(0, bc);
        again &= y >= 6;
        if again { self.pc = self.pc.wrapping_sub(2); self.t += 5; }
    }
}
