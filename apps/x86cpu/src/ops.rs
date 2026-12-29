//! Decodifica ed esecuzione.
use crate::*;

/// L'operando di un byte ModR/M: un registro, o un segmento e una posizione.
#[derive(Clone, Copy)]
pub(crate) enum Rm { Reg(usize), Mem(usize, u32) }

/// L'istruzione che si sta eseguendo: i suoi prefissi.
struct Ins { size: u32, wide_addr: bool, over: Option<usize>, rep: u8 }

fn mask(size: u32) -> u32 { u32::MAX >> (32 - 8 * size) }
fn sign(size: u32) -> u32 { 1 << (8 * size - 1) }
fn sext(v: u32, size: u32) -> u32 { let k = 32 - 8 * size; ((v << k) as i32 >> k) as u32 }

impl Cpu {
    fn flag(&mut self, f: u32, on: bool) { if on { self.flags |= f } else { self.flags &= !f } }
    fn szp(&mut self, r: u32, size: u32) {
        self.flag(ZF, r == 0);
        self.flag(SF, r & sign(size) != 0);
        self.flag(PF, (r as u8).count_ones() & 1 == 0);
    }
    /// Le otto operazioni di base: ADD OR ADC SBB AND SUB XOR CMP.
    fn alu(&mut self, op: u8, a: u32, x: u32, size: u32) -> u32 {
        let c = if op == 2 || op == 3 { self.flags & CF } else { 0 };
        let (r, cf, of) = match op {
            0 | 2 => {
                let w = a as u64 + x as u64 + c as u64;
                let r = w as u32 & mask(size);
                (r, w > mask(size) as u64, (a ^ r) & (x ^ r))
            }
            3 | 5 | 7 => {
                let r = a.wrapping_sub(x).wrapping_sub(c) & mask(size);
                (r, x as u64 + c as u64 > a as u64, (a ^ x) & (a ^ r))
            }
            _ => (match op { 1 => a | x, 4 => a & x, _ => a ^ x }, false, 0),
        };
        self.flag(CF, cf);
        self.flag(OF, of & sign(size) != 0);
        self.flag(AF, !matches!(op, 1 | 4 | 6) && (a ^ x ^ r) & 0x10 != 0);
        self.szp(r, size);
        r
    }
    fn inc(&mut self, v: u32, down: bool, size: u32) -> u32 {
        let c = self.flags & CF;
        let r = self.alu(if down { 5 } else { 0 }, v, 1, size);
        self.flags = self.flags & !CF | c;
        r
    }
    /// ROL ROR RCL RCR SHL SHR SHL SAR, un bit alla volta (al massimo 31).
    fn shift(&mut self, op: u8, mut v: u32, n: u32, size: u32) -> u32 {
        let (top, m) = (8 * size - 1, mask(size));
        let n = n & 31;
        for _ in 0..n {
            let (hi, lo, c) = (v >> top & 1, v & 1, self.flags & CF);
            let (r, cf) = match op {
                0 => ((v << 1 | hi) & m, hi),
                1 => (v >> 1 | lo << top, lo),
                2 => ((v << 1 | c) & m, hi),
                3 => (v >> 1 | c << top, lo),
                5 => (v >> 1, lo),
                7 => (v >> 1 | v & sign(size), lo),
                _ => ((v << 1) & m, hi),
            };
            let of = match op { 1 | 3 => (r >> top ^ r >> (top - 1)) & 1, 5 => hi, 7 => 0, _ => r >> top ^ cf };
            self.flag(CF, cf != 0);
            self.flag(OF, of != 0);
            v = r;
        }
        if n != 0 && op >= 4 { self.szp(v, size); }
        v
    }
    fn cond(&self, c: u8) -> bool {
        let f = |x| self.flags & x != 0;
        let v = match c >> 1 & 7 {
            0 => f(OF),
            1 => f(CF),
            2 => f(ZF),
            3 => f(CF) || f(ZF),
            4 => f(SF),
            5 => f(PF),
            6 => f(SF) != f(OF),
            _ => f(ZF) || f(SF) != f(OF),
        };
        v != (c & 1 != 0)
    }

    fn reg(&self, n: usize, size: u32) -> u32 {
        if size == 1 && n >= 4 { self.r[n - 4] >> 8 & 0xff } else { self.r[n] & mask(size) }
    }
    pub(crate) fn set_reg(&mut self, n: usize, size: u32, v: u32) {
        let (n, at) = if size == 1 && n >= 4 { (n - 4, 8) } else { (n, 0) };
        let m = mask(size) << at;
        self.r[n] = self.r[n] & !m | v << at & m;
    }
    fn fetch<B: Bus>(&mut self, b: &mut B, size: u32) -> u32 {
        let v = self.read(b, self.seg[CS].base.wrapping_add(self.ip), size);
        self.ip = self.ip.wrapping_add(size);
        if !self.seg[CS].big { self.ip &= 0xffff; }
        v
    }
    fn get<B: Bus>(&self, b: &mut B, m: Rm, size: u32) -> u32 {
        match m { Rm::Reg(n) => self.reg(n, size), Rm::Mem(s, o) => self.read(b, self.seg[s].base.wrapping_add(o), size) }
    }
    fn put<B: Bus>(&mut self, b: &mut B, m: Rm, size: u32, v: u32) {
        match m { Rm::Reg(n) => self.set_reg(n, size, v), Rm::Mem(s, o) => self.write(b, self.seg[s].base.wrapping_add(o), size, v) }
    }
    /// Legge ModR/M (con SIB e spostamento): il campo del registro e l'operando.
    fn modrm<B: Bus>(&mut self, b: &mut B, i: &Ins) -> (usize, Rm) {
        let m = self.fetch(b, 1) as u8;
        let (md, reg, rm) = (m >> 6, (m >> 3 & 7) as usize, (m & 7) as usize);
        if md == 3 { return (reg, Rm::Reg(rm)); }
        let r = self.r;
        let (mut s, mut at);
        if i.wide_addr {
            let mut base = rm;
            let mut index = 0;
            if rm == 4 {
                let sib = self.fetch(b, 1) as u8;
                base = (sib & 7) as usize;
                let x = (sib >> 3 & 7) as usize;
                if x != 4 { index = r[x] << (sib >> 6); }
            }
            (s, at) = if base == 5 && md == 0 { (DS, self.fetch(b, 4)) } else { (if base == SP || base == BP { SS } else { DS }, r[base]) };
            at = at.wrapping_add(index);
        } else {
            (s, at) = match rm {
                0 => (DS, r[BX].wrapping_add(r[SI])),
                1 => (DS, r[BX].wrapping_add(r[DI])),
                2 => (SS, r[BP].wrapping_add(r[SI])),
                3 => (SS, r[BP].wrapping_add(r[DI])),
                4 => (DS, r[SI]),
                5 => (DS, r[DI]),
                6 if md == 0 => (DS, self.fetch(b, 2)),
                6 => (SS, r[BP]),
                _ => (DS, r[BX]),
            };
        }
        match md {
            1 => at = at.wrapping_add(sext(self.fetch(b, 1), 1)),
            2 => at = at.wrapping_add(self.fetch(b, if i.wide_addr { 4 } else { 2 })),
            _ => {}
        }
        if let Some(o) = i.over { s = o; }
        (reg, Rm::Mem(s, if i.wide_addr { at } else { at & 0xffff }))
    }
    fn jump(&mut self, to: u32, size: u32) { self.ip = to & mask(size); }
    fn jump_rel(&mut self, d: u32, size: u32) { self.jump(self.ip.wrapping_add(d), size) }
    /// Salto, chiamata o ritorno lontano: carica CS e IP.
    fn far<B: Bus>(&mut self, b: &mut B, cs: u32, ip: u32) -> Step {
        self.load(b, CS, cs as u16)?;
        self.ip = ip;
        Ok(())
    }
    fn call_far<B: Bus>(&mut self, b: &mut B, cs: u32, ip: u32, size: u32) -> Step {
        let back = (self.seg[CS].sel as u32, self.ip);
        self.far(b, cs, ip)?;
        self.push(b, size, back.0);
        self.push(b, size, back.1);
        Ok(())
    }
    fn set_flags(&mut self, v: u32, size: u32) {
        let m = 0x24_7fd5 & mask(size);
        self.flags = self.flags & !m | v & m | 2;
    }

    /// Esegue un'istruzione. Se non si può, `ip` e SP tornano dov'erano.
    pub fn step<B: Bus>(&mut self, b: &mut B) -> Step {
        let (ip, sp) = (self.ip, self.r[SP]);
        let r = self.one(b, ip);
        if let Err(Stop::Fault(_)) = r { self.ip = ip; self.r[SP] = sp; }
        r
    }

    fn one<B: Bus>(&mut self, b: &mut B, start: u32) -> Step {
        let big = self.seg[CS].big;
        let mut i = Ins { size: if big { 4 } else { 2 }, wide_addr: big, over: None, rep: 0 };
        let mut n = 0;
        let op = loop {
            let p = self.fetch(b, 1) as u8;
            match p {
                0x26 => i.over = Some(ES),
                0x2e => i.over = Some(CS),
                0x36 => i.over = Some(SS),
                0x3e => i.over = Some(DS),
                0x64 => i.over = Some(FS),
                0x65 => i.over = Some(GS),
                0x66 => i.size = if big { 2 } else { 4 },
                0x67 => i.wide_addr = !big,
                0xf0 => {}
                0xf2 | 0xf3 => i.rep = p,
                _ => break p,
            }
            n += 1;
            if n > 14 { return Err(Stop::Fault(13)); }
        };
        let v = i.size;
        // Nei codici a coppie il bit basso dice se l'operando è un byte.
        let w = if op & 1 == 0 { 1 } else { v };
        match op {
            0x00..=0x3f if op & 7 < 6 => {
                let f = op >> 3;
                let (dst, x) = match op & 7 {
                    0 | 1 => { let (g, m) = self.modrm(b, &i); (m, self.reg(g, w)) }
                    2 | 3 => { let (g, m) = self.modrm(b, &i); (Rm::Reg(g), self.get(b, m, w)) }
                    _ => (Rm::Reg(0), self.fetch(b, w)),
                };
                let a = self.get(b, dst, w);
                let r = self.alu(f, a, x, w);
                if f != 7 { self.put(b, dst, w, r); }
            }
            0x06 | 0x0e | 0x16 | 0x1e => { let s = self.seg[(op >> 3) as usize].sel; self.push(b, v, s as u32); }
            0x07 | 0x17 | 0x1f => { let s = self.pop(b, v); self.load(b, (op >> 3) as usize, s as u16)?; }
            0x27 | 0x2f => self.decimal(op == 0x2f),
            0x37 | 0x3f => self.ascii(op == 0x3f),
            0x40..=0x4f => { let g = (op & 7) as usize; let r = self.inc(self.reg(g, v), op >= 0x48, v); self.set_reg(g, v, r); }
            0x50..=0x57 => { let x = self.reg((op & 7) as usize, v); self.push(b, v, x); }
            0x58..=0x5f => { let x = self.pop(b, v); self.set_reg((op & 7) as usize, v, x); }
            0x60 => { let old = self.r; for x in old { self.push(b, v, x); } }
            0x61 => for g in (0..8).rev() { let x = self.pop(b, v); if g != SP { self.set_reg(g, v, x); } },
            0x68 => { let x = self.fetch(b, v); self.push(b, v, x); }
            0x6a => { let x = sext(self.fetch(b, 1), 1); self.push(b, v, x); }
            0x69 | 0x6b => {
                let (g, m) = self.modrm(b, &i);
                let a = self.get(b, m, v);
                let x = if op == 0x69 { self.fetch(b, v) } else { sext(self.fetch(b, 1), 1) };
                let r = self.imul(a, x, v);
                self.set_reg(g, v, r);
            }
            0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf => self.string(b, &i, op, w, start),
            0x70..=0x7f => { let d = sext(self.fetch(b, 1), 1); if self.cond(op) { self.jump_rel(d, v); } }
            0x80..=0x83 => {
                let (f, m) = self.modrm(b, &i);
                let x = if op == 0x81 { self.fetch(b, v) } else { let x = self.fetch(b, 1); if op == 0x83 { sext(x, 1) & mask(v) } else { x } };
                let a = self.get(b, m, w);
                let r = self.alu(f as u8, a, x, w);
                if f != 7 { self.put(b, m, w, r); }
            }
            0x84 | 0x85 => { let (g, m) = self.modrm(b, &i); let a = self.get(b, m, w); self.alu(4, a, self.reg(g, w), w); }
            0x86 | 0x87 => {
                let (g, m) = self.modrm(b, &i);
                let (a, x) = (self.get(b, m, w), self.reg(g, w));
                self.put(b, m, w, x);
                self.set_reg(g, w, a);
            }
            0x88 | 0x89 => { let (g, m) = self.modrm(b, &i); self.put(b, m, w, self.reg(g, w)); }
            0x8a | 0x8b => { let (g, m) = self.modrm(b, &i); let x = self.get(b, m, w); self.set_reg(g, w, x); }
            0x8c => {
                let (s, m) = self.modrm(b, &i);
                if s > GS { return Err(Stop::Fault(6)); }
                // In memoria sono sempre due byte.
                let size = if let Rm::Reg(_) = m { v } else { 2 };
                self.put(b, m, size, self.seg[s].sel as u32);
            }
            0x8d => match self.modrm(b, &i) { (g, Rm::Mem(_, o)) => self.set_reg(g, v, o), _ => return Err(Stop::Fault(6)) },
            0x8e => {
                let (s, m) = self.modrm(b, &i);
                if s > GS || s == CS { return Err(Stop::Fault(6)); }
                let x = self.get(b, m, 2);
                self.load(b, s, x as u16)?;
            }
            0x8f => { let x = self.pop(b, v); let (_, m) = self.modrm(b, &i); self.put(b, m, v, x); }
            0x90..=0x97 => {
                let g = (op & 7) as usize;
                let (a, x) = (self.reg(AX, v), self.reg(g, v));
                self.set_reg(AX, v, x);
                self.set_reg(g, v, a);
            }
            0x98 => { let x = sext(self.reg(AX, v / 2), v / 2); self.set_reg(AX, v, x); }
            0x99 => { let x = if self.reg(AX, v) & sign(v) != 0 { u32::MAX } else { 0 }; self.set_reg(DX, v, x); }
            0x9a => { let ip = self.fetch(b, v); let cs = self.fetch(b, 2); self.call_far(b, cs, ip, v)?; }
            0x9b => {}
            0x9c => self.push(b, v, self.flags),
            0x9d => { let x = self.pop(b, v); self.set_flags(x, v); }
            0x9e => { let x = self.reg(4, 1); self.set_flags(self.flags & !0xff | x, 2); }
            0x9f => self.set_reg(4, 1, self.flags),
            0xa0..=0xa3 => {
                let at = self.fetch(b, if i.wide_addr { 4 } else { 2 });
                let m = Rm::Mem(i.over.unwrap_or(DS), at);
                if op < 0xa2 { let x = self.get(b, m, w); self.set_reg(AX, w, x); } else { self.put(b, m, w, self.reg(AX, w)); }
            }
            0xa8 | 0xa9 => { let x = self.fetch(b, w); self.alu(4, self.reg(AX, w), x, w); }
            0xb0..=0xbf => {
                let size = if op < 0xb8 { 1 } else { v };
                let x = self.fetch(b, size);
                self.set_reg((op & 7) as usize, size, x);
            }
            0xc0 | 0xc1 | 0xd0..=0xd3 => {
                let (f, m) = self.modrm(b, &i);
                let n = match op { 0xc0 | 0xc1 => self.fetch(b, 1), 0xd0 | 0xd1 => 1, _ => self.reg(CX, 1) };
                let a = self.get(b, m, w);
                let r = self.shift(f as u8, a, n, w);
                self.put(b, m, w, r);
            }
            0xc2 | 0xc3 => {
                let extra = if op == 0xc2 { self.fetch(b, 2) } else { 0 };
                let ip = self.pop(b, v);
                self.ip = ip;
                self.r[SP] = self.r[SP].wrapping_add(extra);
            }
            0xc4 | 0xc5 => self.load_far(b, &i, if op == 0xc4 { ES } else { DS })?,
            0xc6 | 0xc7 => { let (_, m) = self.modrm(b, &i); let x = self.fetch(b, w); self.put(b, m, w, x); }
            0xc8 => {
                let (room, depth) = (self.fetch(b, 2), self.fetch(b, 1) & 31);
                self.push(b, v, self.r[BP]);
                let frame = self.r[SP];
                let s = if self.seg[SS].big { 4 } else { 2 };
                for _ in 1..depth {
                    let bp = self.reg(BP, s).wrapping_sub(v);
                    self.set_reg(BP, s, bp);
                    let x = self.read(b, self.seg[SS].base.wrapping_add(bp & mask(s)), v);
                    self.push(b, v, x);
                }
                if depth > 0 { self.push(b, v, frame); }
                self.set_reg(BP, s, frame);
                let sp = self.r[SP].wrapping_sub(room);
                self.set_reg(SP, s, sp);
            }
            0xc9 => {
                let s = if self.seg[SS].big { 4 } else { 2 };
                self.set_reg(SP, s, self.r[BP]);
                let x = self.pop(b, v);
                self.set_reg(BP, v, x);
            }
            0xca | 0xcb => {
                let extra = if op == 0xca { self.fetch(b, 2) } else { 0 };
                let (ip, cs) = (self.pop(b, v), self.pop(b, v));
                self.far(b, cs, ip)?;
                self.r[SP] = self.r[SP].wrapping_add(extra);
            }
            0xcc => return Err(Stop::Int(3)),
            0xcd => return Err(Stop::Int(self.fetch(b, 1) as u8)),
            0xce => if self.flags & OF != 0 { return Err(Stop::Int(4)) },
            0xcf => {
                let (ip, cs, f) = (self.pop(b, v), self.pop(b, v), self.pop(b, v));
                self.far(b, cs, ip)?;
                self.set_flags(f, v);
            }
            0xd4 => {
                let k = self.fetch(b, 1);
                if k == 0 { return Err(Stop::Fault(0)); }
                let al = self.reg(AX, 1);
                self.set_reg(AX, 2, al / k << 8 | al % k);
                self.szp(al % k, 1);
            }
            0xd5 => {
                let k = self.fetch(b, 1);
                let al = (self.reg(AX, 1) + self.reg(4, 1) * k) & 0xff;
                self.set_reg(AX, 2, al);
                self.szp(al, 1);
            }
            0xd7 => {
                let mut at = self.r[BX].wrapping_add(self.reg(AX, 1));
                if !i.wide_addr { at &= 0xffff; }
                let x = self.get(b, Rm::Mem(i.over.unwrap_or(DS), at), 1);
                self.set_reg(AX, 1, x);
            }
            0xd8..=0xdf => {
                // Il byte ModR/M serve anche com'è.
                let byte = self.read(b, self.seg[CS].base.wrapping_add(self.ip), 1) as u8;
                let (g, m) = self.modrm(b, &i);
                self.float(b, op, byte, g, m, v);
            }
            0xe0..=0xe3 => {
                let d = sext(self.fetch(b, 1), 1);
                let a = if i.wide_addr { 4 } else { 2 };
                let mut c = self.reg(CX, a);
                if op != 0xe3 { c = c.wrapping_sub(1) & mask(a); self.set_reg(CX, a, c); }
                let z = self.flags & ZF != 0;
                let go = match op { 0xe0 => c != 0 && !z, 0xe1 => c != 0 && z, 0xe2 => c != 0, _ => c == 0 };
                if go { self.jump_rel(d, v); }
            }
            0xe4..=0xe7 | 0xec..=0xef => {
                let port = if op < 0xec { self.fetch(b, 1) } else { self.reg(DX, 2) } as u16;
                if op & 2 == 0 { let x = b.input(port, w); self.set_reg(AX, w, x); } else { b.output(port, w, self.reg(AX, w)); }
            }
            0xe8 => { let d = self.fetch(b, v); self.push(b, v, self.ip); self.jump_rel(d, v); }
            0xe9 => { let d = self.fetch(b, v); self.jump_rel(d, v); }
            0xea => { let ip = self.fetch(b, v); let cs = self.fetch(b, 2); self.far(b, cs, ip)?; }
            0xeb => { let d = sext(self.fetch(b, 1), 1); self.jump_rel(d, v); }
            0xf4 => return Err(Stop::Halt),
            0xf5 => self.flags ^= CF,
            0xf6 | 0xf7 => {
                let (f, m) = self.modrm(b, &i);
                let a = self.get(b, m, w);
                match f {
                    0 | 1 => { let x = self.fetch(b, w); self.alu(4, a, x, w); }
                    2 => self.put(b, m, w, !a),
                    3 => { let r = self.alu(5, 0, a, w); self.put(b, m, w, r); }
                    4 | 5 => self.multiply(a, w, f == 5),
                    _ => self.divide(a, w, f == 7)?,
                }
            }
            0xf8 | 0xf9 => self.flag(CF, op & 1 != 0),
            0xfa | 0xfb => self.flag(IF, op & 1 != 0),
            0xfc | 0xfd => self.flag(DF, op & 1 != 0),
            0xfe | 0xff => {
                let (f, m) = self.modrm(b, &i);
                match f {
                    0 | 1 => { let a = self.get(b, m, w); let r = self.inc(a, f == 1, w); self.put(b, m, w, r); }
                    _ if op == 0xfe => return Err(Stop::Fault(6)),
                    2 => { let to = self.get(b, m, v); self.push(b, v, self.ip); self.ip = to; }
                    3 | 5 => {
                        let Rm::Mem(s, o) = m else { return Err(Stop::Fault(6)) };
                        let ip = self.get(b, m, v);
                        let cs = self.get(b, Rm::Mem(s, o.wrapping_add(v)), 2);
                        if f == 3 { self.call_far(b, cs, ip, v)? } else { self.far(b, cs, ip)? }
                    }
                    4 => self.ip = self.get(b, m, v),
                    6 => { let x = self.get(b, m, v); self.push(b, v, x); }
                    _ => return Err(Stop::Fault(6)),
                }
            }
            0x0f => self.two(b, &i)?,
            _ => return Err(Stop::Fault(6)),
        }
        Ok(())
    }

    /// Le istruzioni che cominciano con 0F (dal 386 in poi).
    fn two<B: Bus>(&mut self, b: &mut B, i: &Ins) -> Step {
        let op = self.fetch(b, 1) as u8;
        let v = i.size;
        match op {
            0x80..=0x8f => { let d = self.fetch(b, v); if self.cond(op) { self.jump_rel(d, v); } }
            0x90..=0x9f => { let (_, m) = self.modrm(b, i); self.put(b, m, 1, self.cond(op) as u32); }
            // Quello che i compilatori di oggi usano anche a 32 bit: CMOVcc, i NOP lunghi (e `endbr32`), CMPXCHG e XADD.
            0x40..=0x4f => { let (g, m) = self.modrm(b, i); let x = self.get(b, m, v); if self.cond(op) { self.set_reg(g, v, x); } }
            0x18..=0x1f => { self.modrm(b, i); }
            0xb0 | 0xb1 | 0xc0 | 0xc1 => {
                let w = if op & 1 == 0 { 1 } else { v };
                let (g, m) = self.modrm(b, i);
                let a = self.get(b, m, w);
                if op < 0xc0 {
                    let acc = self.reg(AX, w);
                    self.alu(7, acc, a, w);
                    if acc == a { self.put(b, m, w, self.reg(g, w)); } else { self.set_reg(AX, w, a); }
                } else {
                    let r = self.alu(0, a, self.reg(g, w), w);
                    self.set_reg(g, w, a);
                    self.put(b, m, w, r);
                }
            }
            0xa0 | 0xa8 => { let s = self.seg[if op == 0xa0 { FS } else { GS }].sel; self.push(b, v, s as u32); }
            0xa1 | 0xa9 => { let x = self.pop(b, v); self.load(b, if op == 0xa1 { FS } else { GS }, x as u16)?; }
            0xa3 | 0xab | 0xb3 | 0xbb | 0xba => {
                let (g, mut m) = self.modrm(b, i);
                let (f, mut bit) = if op == 0xba {
                    (g as u8, self.fetch(b, 1) % (8 * v))
                } else {
                    let bit = self.reg(g, v);
                    // Con un registro come indice si può uscire dall'operando in memoria.
                    if let Rm::Mem(s, o) = m {
                        let skip = (sext(bit, v) as i32 >> (3 + v / 2 + 1)) * v as i32;
                        m = Rm::Mem(s, o.wrapping_add(skip as u32));
                    }
                    (4 + (op >> 3 & 3), bit)
                };
                if f < 4 { return Err(Stop::Fault(6)); }
                bit %= 8 * v;
                let a = self.get(b, m, v);
                self.flag(CF, a >> bit & 1 != 0);
                let r = match f { 5 => a | 1 << bit, 6 => a & !(1 << bit), 7 => a ^ 1 << bit, _ => a };
                if f != 4 { self.put(b, m, v, r); }
            }
            0xa4 | 0xa5 | 0xac | 0xad => {
                let (g, m) = self.modrm(b, i);
                let n = if op & 1 == 0 { self.fetch(b, 1) } else { self.reg(CX, 1) } & 31;
                if n != 0 {
                    let (a, x, bits) = (self.get(b, m, v) as u64, self.reg(g, v) as u64, 8 * v);
                    let left = op < 0xac;
                    // Oltre i 16 bit il risultato non è definito: si ripete la coppia.
                    let (r, cf) = if left {
                        let t = if v == 2 { a << 32 | x << 16 | a } else { a << 32 | x };
                        let top = if v == 2 { 48 } else { 64 };
                        ((t >> (top - bits - n)) as u32 & mask(v), t >> (top - n) & 1)
                    } else {
                        let t = if v == 2 { a << 32 | x << 16 | a } else { x << 32 | a };
                        ((t >> n) as u32 & mask(v), t >> (n - 1) & 1)
                    };
                    self.flag(CF, cf != 0);
                    self.flag(OF, (r ^ a as u32) & sign(v) != 0);
                    self.szp(r, v);
                    self.put(b, m, v, r);
                }
            }
            // SLDT, STR, VERR, VERW.
            0x00 => {
                let (f, m) = self.modrm(b, i);
                match f {
                    0 | 1 => self.put(b, m, 2, 0),
                    4 | 5 => {
                        let sel = self.get(b, m, 2) as u16;
                        let ok = self.descriptor(b, sel).is_some_and(|d| {
                            let a = d[5];
                            a & 0x90 == 0x90 && if f == 4 { a & 0x0a != 0x08 } else { a & 0x0a == 0x02 }
                        });
                        self.flag(ZF, ok);
                    }
                    _ => return Err(Stop::Fault(6)),
                }
            }
            // SMSW e la lettura di CR0: si sa solo se è il modo protetto.
            0x01 => {
                let (f, m) = self.modrm(b, i);
                if f != 4 { return Err(Stop::Fault(6)); }
                self.put(b, m, 2, 0x10 | self.protected as u32);
            }
            0x20 => {
                let (g, m) = self.modrm(b, i);
                let Rm::Reg(r) = m else { return Err(Stop::Fault(6)) };
                self.set_reg(r, 4, if g == 0 { 0x10 | self.protected as u32 } else { 0 });
            }
            // CPUID: un 486 col coprocessore.
            0xa2 => {
                let v = match self.r[AX] {
                    0 => [1, 0x756e_6547, 0x4965_6e69, 0x6c65_746e],
                    _ => [0x480, 0, 1, 0],
                };
                for (g, x) in [AX, BX, DX, CX].into_iter().zip([v[0], v[1], v[2], v[3]]) { self.r[g] = x; }
            }
            // LAR e LSL: diritti e limite di un selettore.
            0x02 | 0x03 => {
                let (g, m) = self.modrm(b, i);
                let sel = self.get(b, m, 2) as u16;
                let d = self.descriptor(b, sel).filter(|d| d[5] != 0);
                self.flag(ZF, d.is_some());
                if let Some(d) = d {
                    let x = if op == 0x02 {
                        u32::from_le_bytes([0, d[5], d[6] & 0xf0, 0])
                    } else {
                        let l = u32::from_le_bytes([d[0], d[1], d[6] & 15, 0]);
                        if d[6] & 0x80 != 0 { l << 12 | 0xfff } else { l }
                    };
                    self.set_reg(g, v, x & mask(v));
                }
            }
            0xaf => { let (g, m) = self.modrm(b, i); let x = self.get(b, m, v); let r = self.imul(self.reg(g, v), x, v); self.set_reg(g, v, r); }
            0xb2 => self.load_far(b, i, SS)?,
            0xb4 => self.load_far(b, i, FS)?,
            0xb5 => self.load_far(b, i, GS)?,
            0xb6 | 0xb7 | 0xbe | 0xbf => {
                let from = 1 + (op & 1) as u32;
                let (g, m) = self.modrm(b, i);
                let x = self.get(b, m, from);
                self.set_reg(g, v, if op >= 0xbe { sext(x, from) } else { x });
            }
            0xbc | 0xbd => {
                let (g, m) = self.modrm(b, i);
                let a = self.get(b, m, v);
                self.flag(ZF, a == 0);
                if a != 0 { self.set_reg(g, v, if op == 0xbc { a.trailing_zeros() } else { 31 - a.leading_zeros() }); }
            }
            0xc8..=0xcf => { let g = (op & 7) as usize; self.r[g] = self.r[g].swap_bytes(); }
            _ => return Err(Stop::Fault(6)),
        }
        Ok(())
    }

    fn load_far<B: Bus>(&mut self, b: &mut B, i: &Ins, s: usize) -> Step {
        let (g, Rm::Mem(ms, o)) = self.modrm(b, i) else { return Err(Stop::Fault(6)) };
        let x = self.get(b, Rm::Mem(ms, o), i.size);
        let sel = self.get(b, Rm::Mem(ms, o.wrapping_add(i.size)), 2);
        self.load(b, s, sel as u16)?;
        self.set_reg(g, i.size, x);
        Ok(())
    }
    /// IMUL a due o tre operandi: resta la metà bassa.
    fn imul(&mut self, a: u32, x: u32, size: u32) -> u32 {
        let full = sext(a, size) as i32 as i64 * sext(x, size) as i32 as i64;
        let r = full as u32 & mask(size);
        let lost = sext(r, size) as i32 as i64 != full;
        self.flag(CF, lost);
        self.flag(OF, lost);
        r
    }
    fn multiply(&mut self, x: u32, size: u32, signed: bool) {
        let a = self.reg(AX, size);
        let full = if signed { (sext(a, size) as i32 as i64 * sext(x, size) as i32 as i64) as u64 } else { a as u64 * x as u64 };
        let (lo, hi) = (full as u32 & mask(size), (full >> (8 * size)) as u32 & mask(size));
        if size == 1 { self.set_reg(AX, 2, hi << 8 | lo); } else { self.set_reg(AX, size, lo); self.set_reg(DX, size, hi); }
        let lost = if signed { sext(lo, size) as i32 as i64 != full as i64 } else { hi != 0 };
        self.flag(CF, lost);
        self.flag(OF, lost);
    }
    fn divide(&mut self, d: u32, size: u32, signed: bool) -> Step {
        let bits = 8 * size;
        let n = if size == 1 { self.reg(AX, 2) as u64 } else { (self.reg(DX, size) as u64) << bits | self.reg(AX, size) as u64 };
        let (q, r) = if signed {
            let n = (n << (64 - 2 * bits)) as i64 >> (64 - 2 * bits);
            let d = sext(d, size) as i32 as i64;
            let q = n.checked_div(d).ok_or(Stop::Fault(0))?;
            if sext(q as u32, size) as i32 as i64 != q { return Err(Stop::Fault(0)); }
            (q as u32, (n % d) as u32)
        } else {
            let q = n.checked_div(d as u64).ok_or(Stop::Fault(0))?;
            if q > mask(size) as u64 { return Err(Stop::Fault(0)); }
            (q as u32, (n % d as u64) as u32)
        };
        if size == 1 { self.set_reg(AX, 2, (r & 0xff) << 8 | q & 0xff); } else { self.set_reg(AX, size, q); self.set_reg(DX, size, r); }
        Ok(())
    }
    /// MOVS CMPS STOS LODS SCAS INS OUTS, con REP. Al massimo 65536 giri per passo, poi si riprende da `start`.
    fn string<B: Bus>(&mut self, b: &mut B, i: &Ins, op: u8, size: u32, start: u32) {
        let a = if i.wide_addr { 4 } else { 2 };
        let d = if self.flags & DF != 0 { size.wrapping_neg() } else { size };
        let from = i.over.unwrap_or(DS);
        let mut left = 0x10000;
        while i.rep == 0 || self.reg(CX, a) != 0 {
            if left == 0 { self.ip = start; return; }
            left -= 1;
            let (src, dst) = (Rm::Mem(from, self.reg(SI, a)), Rm::Mem(ES, self.reg(DI, a)));
            let port = self.reg(DX, 2) as u16;
            let (mut si, mut di) = (false, false);
            match op & !1 {
                0xa4 => { let x = self.get(b, src, size); self.put(b, dst, size, x); (si, di) = (true, true); }
                0xa6 => { let (x, y) = (self.get(b, src, size), self.get(b, dst, size)); self.alu(7, x, y, size); (si, di) = (true, true); }
                0xaa => { self.put(b, dst, size, self.reg(AX, size)); di = true; }
                0xac => { let x = self.get(b, src, size); self.set_reg(AX, size, x); si = true; }
                0xae => { let y = self.get(b, dst, size); self.alu(7, self.reg(AX, size), y, size); di = true; }
                0x6c => { let x = b.input(port, size); self.put(b, dst, size, x); di = true; }
                _ => { let x = self.get(b, src, size); b.output(port, size, x); si = true; }
            }
            if b.stopped() { return; }
            if si { self.set_reg(SI, a, self.reg(SI, a).wrapping_add(d)); }
            if di { self.set_reg(DI, a, self.reg(DI, a).wrapping_add(d)); }
            if i.rep == 0 { break; }
            self.set_reg(CX, a, self.reg(CX, a).wrapping_sub(1));
            if matches!(op & !1, 0xa6 | 0xae) && (self.flags & ZF != 0) != (i.rep == 0xf3) { break; }
        }
    }
    /// DAA e DAS.
    fn decimal(&mut self, sub: bool) {
        let old = self.reg(AX, 1);
        let (c, af) = (self.flags & CF != 0, old & 15 > 9 || self.flags & AF != 0);
        let high = old > 0x99 || c;
        let k = if af { 6 } else { 0 } + if high { 0x60 } else { 0 };
        let r = if sub { old.wrapping_sub(k) } else { old + k } & 0xff;
        self.set_reg(AX, 1, r);
        self.flag(AF, af);
        self.flag(CF, high || (sub && af && old < 6));
        self.szp(r, 1);
    }
    /// AAA e AAS.
    fn ascii(&mut self, sub: bool) {
        let ax = self.reg(AX, 2);
        let adjust = ax & 15 > 9 || self.flags & AF != 0;
        let mut r = ax;
        if adjust { r = if sub { ax.wrapping_sub(0x106) } else { ax + 0x106 }; }
        self.set_reg(AX, 2, r & 0xff0f);
        self.flag(AF, adjust);
        self.flag(CF, adjust);
    }
}
