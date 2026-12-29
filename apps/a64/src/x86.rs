//! Scrive istruzioni Intel. Solo le forme che servono a `jit`.
use alloc::vec::Vec;

pub const AX: u8 = 0;
pub const CX: u8 = 1;
pub const DX: u8 = 2;
pub const BP: u8 = 5;

/// Il secondo operando: un registro o un posto in memoria.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Rm {
    R(u8),
    /// [base + distanza]
    M(u8, i32),
    /// [base + indice × 2^s + distanza]
    X(u8, u8, u8, i32),
    /// Un indirizzo vicino al codice.
    P(u64),
}
use Rm::*;

/// Un salto ancora senza meta: dove stanno i suoi quattro byte.
#[derive(Clone, Copy)]
pub struct Hole(pub usize);

pub struct Code { pub buf: Vec<u8>, pub base: u64 }

impl Code {
    pub fn here(&self) -> usize { self.buf.len() }
    pub fn b(&mut self, v: &[u8]) { self.buf.extend_from_slice(v); }
    pub fn d(&mut self, v: u32) { self.b(&v.to_le_bytes()); }
    /// Prefisso (0 nessuno), 64 bit?, codice, registro, operando. `more`: byte che seguono, per gli indirizzi vicini.
    pub fn op(&mut self, pre: u8, w: bool, code: &[u8], reg: u8, rm: Rm, more: u32) {
        if pre != 0 { self.buf.push(pre); }
        let (x, b) = match rm { R(r) => (0, r), M(b, _) => (0, b), X(b, i, _, _) => (i, b), P(_) => (0, 0) };
        let rex = (w as u8) << 3 | (reg >> 3 & 1) << 2 | (x >> 3) << 1 | b >> 3;
        // Con `w` a 32 bit nessun prefisso; i byte bassi di rsi e rdi lo vogliono (bit 7 di `reg`).
        if rex != 0 || reg & 0x80 != 0 { self.buf.push(0x40 | rex); }
        self.b(code);
        let g = (reg & 7) << 3;
        let (b, d, x) = match rm {
            R(r) => { self.buf.push(0xC0 | g | r & 7); return; }
            P(a) => {
                self.buf.push(5 | g);
                let next = self.base + self.here() as u64 + 4 + more as u64;
                self.d(a.wrapping_sub(next) as u32);
                return;
            }
            M(b, d) => (b, d, None),
            X(b, i, s, d) => (b, d, Some(s << 6 | (i & 7) << 3)),
        };
        let size = if d == 0 && b & 7 != 5 { 0 } else if d as i8 as i32 == d { 1 } else { 2 };
        self.buf.push(size << 6 | g | if x.is_some() { 4 } else { b & 7 });
        if let Some(x) = x { self.buf.push(x | b & 7); } else if b & 7 == 4 { self.buf.push(0x24); }
        match size { 1 => self.buf.push(d as u8), 2 => self.d(d as u32), _ => {} }
    }
    /// Un conto con un numero: 0 add, 1 or, 4 and, 5 sub, 6 xor, 7 cmp.
    pub fn alu(&mut self, w: bool, k: u8, rm: Rm, v: i32) {
        if v as i8 as i32 == v { self.op(0, w, &[0x83], k, rm, 1); self.buf.push(v as u8); } else { self.op(0, w, &[0x81], k, rm, 4); self.d(v as u32); }
    }
    pub fn load(&mut self, w: bool, r: u8, rm: Rm) { if rm != R(r) || !w { self.op(0, w, &[0x8B], r, rm, 0); } }
    pub fn store(&mut self, w: bool, r: u8, rm: Rm) { self.op(0, w, &[0x89], r, rm, 0); }
    pub fn lea(&mut self, w: bool, r: u8, rm: Rm) { self.op(0, w, &[0x8D], r, rm, 0); }
    /// Un numero in un registro, senza toccare i segni.
    pub fn set(&mut self, r: u8, v: u64) {
        if v >> 32 == 0 { if r > 7 { self.buf.push(0x41); } self.buf.push(0xB8 | r & 7); self.d(v as u32); } else if v as i32 as i64 as u64 == v { self.op(0, true, &[0xC7], 0, R(r), 4); self.d(v as u32); } else {
            self.b(&[0x48 | r >> 3, 0xB8 | r & 7]);
            self.b(&v.to_le_bytes());
        }
    }
    /// 4 shl, 5 shr, 7 sar, 1 ror.
    pub fn shift(&mut self, w: bool, k: u8, r: u8, by: u32) { if by != 0 { self.op(0, w, &[0xC1], k, R(r), 1); self.buf.push(by as u8); } }
    pub fn jump(&mut self) -> Hole { self.b(&[0xE9]); self.d(0); Hole(self.here() - 4) }
    pub fn jump_if(&mut self, cc: u8) -> Hole { self.b(&[0x0F, 0x80 | cc]); self.d(0); Hole(self.here() - 4) }
    pub fn call(&mut self, to: u64) { self.b(&[0xE8]); let next = self.base + self.here() as u64 + 4; self.d(to.wrapping_sub(next) as u32); }
    pub fn go(&mut self, to: u64) { self.b(&[0xE9]); let next = self.base + self.here() as u64 + 4; self.d(to.wrapping_sub(next) as u32); }
    pub fn fill(&mut self, h: Hole, to: usize) { let v = (to as i64 - h.0 as i64 - 4) as i32; self.buf[h.0..h.0 + 4].copy_from_slice(&v.to_le_bytes()); }
    pub fn land(&mut self, h: Hole) { let to = self.here(); self.fill(h, to); }
}
