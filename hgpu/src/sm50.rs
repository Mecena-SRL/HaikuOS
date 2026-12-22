//! Traduttore per le GPU NVIDIA Maxwell e Pascal (SM 5.x/6.x, GTX 1060 = SM 6.1): dal
//! programma alle istruzioni macchina. Codifiche prese dal compilatore NAK di Mesa
//! (`src/nouveau/compiler/nak/sm50.rs`, Copyright © 2023 Collabora, licenza MIT), con i codici
//! operativi confrontati con l'emettitore di nouveau (`nv50_ir_emit_gm107.cpp`, MIT).
//!
//! Forma del codice: gruppi di 32 byte, una parola di controllo (attese e barriere di 3
//! istruzioni da 21 bit) e 3 istruzioni da 64 bit. Le etichette cadono a inizio gruppo.
//! Programmazione prudente: ogni istruzione aspetta 15 cicli e le barriere 0 e 1; chi ha
//! latenza variabile (S2R, LDG, IMUL, IMAD, MUFU, conversioni) alza la barriera 0, STG la 1.
//!
//! ABI del lancio (buffer costante 0): parametri a `c[0][4 × i]`, indirizzi a 64 bit dei buffer a
//! `c[0][0x40 + 8 × b]`. Registri: R0..R7 di servizio (R3 = !0), quelli del programma da R8.

use crate::{BinOp, Code, Error, Mem, Op, Sys, TriOp, UnOp, BUFS, DEPTH, PARAMS, R};

/// Primo registro del programma; quelli sotto servono al traduttore.
const BASE: u8 = 8;
const RZ: u8 = 255;
const PT: u8 = 7;
/// Offset dei buffer nel buffer costante 0.
pub const CB_BUFS: u32 = 4 * PARAMS as u32;
/// Byte del buffer costante 0 da preparare al lancio.
pub const CB_SIZE: u32 = CB_BUFS + 8 * BUFS as u32;

const SR_TID_X: u64 = 0x21;
const SR_CTAID_X: u64 = 0x25;
/// Confronti di ISETP.
const LT: u64 = 1;
const EQ: u64 = 2;
const NE: u64 = 5;
const GE: u64 = 6;

/// Pezzo di bit in una parola.
const fn f(v: u64, lo: u32) -> u64 {
    v << lo
}

/// Istruzione con codice operativo e predicato sempre vero.
const fn op(code: u64) -> u64 {
    code << 48 | f(PT as u64, 16)
}

const fn r(x: u8) -> u64 {
    x as u64
}

fn reg(x: R) -> u8 {
    BASE + x.0 as u8
}

/// Destinazione, primo e secondo registro.
const fn alu(code: u64, d: u8, a: u8, b: u8) -> u64 {
    op(code) | r(d) | f(r(a), 8) | f(r(b), 20)
}

pub const fn exit() -> u64 {
    op(0xe300) | 0xf
}
pub const fn nop() -> u64 {
    op(0x50b0) | f(0xf, 8)
}
/// MOV32I: costante a 32 bit.
pub const fn mov32i(d: u8, v: u32) -> u64 {
    op(0x0100) | r(d) | f(0xf, 12) | f(v as u64, 20)
}
/// MOV da registro.
pub const fn mov(d: u8, s: u8) -> u64 {
    op(0x5c98) | r(d) | f(r(s), 20) | f(0xf, 39)
}
/// MOV da `c[0][off]`.
pub const fn mov_c(d: u8, off: u32) -> u64 {
    op(0x4c98) | r(d) | f((off >> 2) as u64, 20) | f(0xf, 39)
}
pub const fn s2r(d: u8, sr: u64) -> u64 {
    op(0xf0c8) | r(d) | f(sr, 20)
}
/// IADD con secondo operando negato a scelta.
pub const fn iadd(d: u8, a: u8, b: u8, neg_b: bool) -> u64 {
    alu(0x5c10, d, a, b) | f(neg_b as u64, 48)
}
/// IADD32I.
pub const fn iadd32i(d: u8, a: u8, v: u32) -> u64 {
    op(0x1c00) | r(d) | f(r(a), 8) | f(v as u64, 20)
}
/// IADD con `c[0][off]`: `cc` scrive il riporto, `x` lo somma.
pub const fn iadd_c(d: u8, a: u8, off: u32, cc: bool, x: bool) -> u64 {
    op(0x4c10) | r(d) | f(r(a), 8) | f((off >> 2) as u64, 20) | f(x as u64, 43) | f(cc as u64, 47)
}
/// ISETP: `p` = a `cmp` b, senza segno o con.
pub const fn isetp(p: u8, a: u8, b: u8, cmp: u64, signed: bool) -> u64 {
    op(0x5b60) | PT as u64 | f(p as u64, 3) | f(r(a), 8) | f(r(b), 20) | f(PT as u64, 39) | f(signed as u64, 48) | f(cmp, 49)
}
/// SEL: `p` ? a : b.
pub const fn sel(d: u8, a: u8, b: u8, p: u8) -> u64 {
    alu(0x5ca0, d, a, b) | f(p as u64, 39)
}
pub const fn imnmx(d: u8, a: u8, b: u8, min: bool) -> u64 {
    alu(0x5c20, d, a, b) | f(PT as u64, 39) | f(!min as u64, 42) | f(1, 48)
}
/// LOP: 0 and, 1 or, 2 xor.
pub const fn lop(d: u8, a: u8, b: u8, o: u64) -> u64 {
    alu(0x5c40, d, a, b) | f(o, 41) | f(PT as u64, 48)
}
/// SHL e SHR logico con giro dello spostamento (`& 31`).
pub const fn shl(d: u8, a: u8, b: u8) -> u64 {
    alu(0x5c48, d, a, b) | f(1, 39)
}
pub const fn shr(d: u8, a: u8, b: u8) -> u64 {
    alu(0x5c28, d, a, b) | f(1, 39)
}
/// IMUL senza segno, metà bassa o alta.
pub const fn imul(d: u8, a: u8, b: u8, hi: bool) -> u64 {
    alu(0x5c38, d, a, b) | f(hi as u64, 39)
}
/// IMAD senza segno: a × b + c.
pub const fn imad(d: u8, a: u8, b: u8, c: u8) -> u64 {
    alu(0x5a00, d, a, b) | f(r(c), 39)
}
/// IMAD con costante a 20 bit positiva: a × v + c.
pub const fn imad_i(d: u8, a: u8, v: u32, c: u8) -> u64 {
    op(0x3400) | r(d) | f(r(a), 8) | f((v & 0x7_ffff) as u64, 20) | f(r(c), 39)
}
pub const fn fadd(d: u8, a: u8, b: u8) -> u64 {
    alu(0x5c58, d, a, b)
}
pub const fn fmul(d: u8, a: u8, b: u8) -> u64 {
    alu(0x5c68, d, a, b)
}
/// FMUL32I.
pub const fn fmul32i(d: u8, a: u8, v: u32) -> u64 {
    op(0x1e00) | r(d) | f(r(a), 8) | f(v as u64, 20)
}
/// MUFU.RCP.
pub const fn rcp(d: u8, a: u8) -> u64 {
    op(0x5080) | r(d) | f(r(a), 8) | f(4, 20)
}
/// I2F.F32.U32 (al pari più vicino).
pub const fn i2f(d: u8, a: u8) -> u64 {
    op(0x5cb8) | r(d) | f(2, 8) | f(2, 10) | f(r(a), 20)
}
/// F2I.U32.F32.TRUNC.
pub const fn f2u(d: u8, a: u8) -> u64 {
    op(0x5cb0) | r(d) | f(2, 8) | f(2, 10) | f(r(a), 20) | f(3, 39)
}
/// LDG.E.32 e STG.E.32 all'indirizzo a 64 bit in (a, a+1).
pub const fn ldg(d: u8, a: u8) -> u64 {
    op(0xeed0) | r(d) | f(r(a), 8) | f(1, 45) | f(4, 48)
}
pub const fn stg(a: u8, v: u8) -> u64 {
    op(0xeed8) | r(v) | f(r(a), 8) | f(1, 45) | f(4, 48)
}
/// Salti relativi (offset dall'istruzione dopo): SSY, PBK, PCNT, BRA; SYNC, BRK, CONT.
pub const SSY: u64 = 0xe290;
pub const PBK: u64 = 0xe2a0;
pub const PCNT: u64 = 0xe2b0;
pub const BRA: u64 = 0xe240;
pub const SYNC: u64 = 0xf0f8;
pub const BRK: u64 = 0xe340;
pub const CONT: u64 = 0xe350;
pub const fn flow(code: u64) -> u64 {
    op(code) | 0xf
}
/// Offset relativo a 24 bit: bersaglio meno (indirizzo dell'istruzione + 8).
const fn rel(i: u64, off: i32) -> u64 {
    i & !f(0xff_ffff, 20) | f(off as u32 as u64 & 0xff_ffff, 20)
}
/// Predicato dell'istruzione: `p`, oppure `!p`.
const fn when(i: u64, p: u8, not: bool) -> u64 {
    i & !f(0xf, 16) | f(p as u64, 16) | f(not as u64, 19)
}

/// Latenza variabile: alza la barriera 0.
fn variable(i: u64) -> bool {
    matches!(i >> 48, 0xf0c8 | 0xeed0 | 0x5c38 | 0x5a00 | 0x3400 | 0x5080 | 0x5cb8 | 0x5cb0)
}

/// Codice in uscita, a gruppi di 3.
struct W<'a> {
    out: &'a mut [u32],
    n: usize,
    slot: usize,
    ctl: usize,
}

impl W<'_> {
    fn put(&mut self, i: u64) -> Result<usize, Error> {
        if self.slot == 0 {
            self.ctl = self.n;
            self.word(0)?;
            self.word(0)?;
        }
        // 15 cicli, attese sulle barriere 0 e 1, barriere scritte/lette se servono.
        let wr = if variable(i) { 0 } else { 7 };
        let rd = if i >> 48 == 0xeed8 { 1 } else { 7 };
        let s = (15 | wr << 5 | rd << 8 | 3 << 11) << (21 * self.slot);
        let c = self.out[self.ctl] as u64 | (self.out[self.ctl + 1] as u64) << 32 | s;
        (self.out[self.ctl], self.out[self.ctl + 1]) = (c as u32, (c >> 32) as u32);
        let at = self.n;
        self.word(i as u32)?;
        self.word((i >> 32) as u32)?;
        self.slot = (self.slot + 1) % 3;
        Ok(at)
    }
    fn word(&mut self, v: u32) -> Result<(), Error> {
        *self.out.get_mut(self.n).ok_or(Error::Space)? = v;
        self.n += 1;
        Ok(())
    }
    /// Inizio di un gruppo nuovo: byte dell'istruzione che verrà.
    fn label(&mut self) -> Result<i32, Error> {
        while self.slot != 0 {
            self.put(nop())?;
        }
        Ok(((self.n + 2) * 4) as i32)
    }
    /// Scrive in `at` l'offset verso `to`.
    fn patch(&mut self, at: usize, to: i32) {
        let i = self.out[at] as u64 | (self.out[at + 1] as u64) << 32;
        let i = rel(i, to - (at * 4) as i32 - 8);
        (self.out[at], self.out[at + 1]) = (i as u32, (i >> 32) as u32);
    }
}

/// `n / d` senza segno in `q` (`emit_udiv` di `nir_lower_idiv.c`, Mesa, MIT): reciproco in
/// virgola mobile, un passo di Newton intero, due correzioni; per zero `!0`. Usa R0..R2 e P0.
fn udiv(w: &mut W, q: u8, n: u8, d: u8) -> Result<(), Error> {
    for i in [
        i2f(0, d),
        rcp(0, 0),
        fmul32i(0, 0, 0x4f7f_fffe), // 4294966784.0
        f2u(0, 0),
        iadd(1, RZ, d, true),
        imul(1, 0, 1, false),
        imul(1, 0, 1, true),
        iadd(0, 0, 1, false),
        imul(2, n, 0, true),
        imul(1, 2, d, false),
        iadd(1, n, 1, true),
        isetp(0, 1, d, GE, false),
        when(iadd32i(2, 2, 1), 0, false),
        when(iadd(1, 1, d, true), 0, false),
        isetp(0, 1, d, GE, false),
        when(iadd32i(2, 2, 1), 0, false),
        isetp(0, d, RZ, EQ, false),
        sel(q, 3, 2, 0),
    ] {
        w.put(i)?;
    }
    Ok(())
}

/// Valore assoluto con segno di `a` in `d` (R7 di appoggio, P1).
fn iabs(w: &mut W, d: u8, a: u8) -> Result<(), Error> {
    for i in [isetp(1, a, RZ, LT, true), iadd(7, RZ, a, true), sel(d, 7, a, 1)] {
        w.put(i)?;
    }
    Ok(())
}

/// Indirizzo a 64 bit del buffer `b` + `idx` in (R0, R1).
fn addr(w: &mut W, b: u8, idx: u8) -> Result<(), Error> {
    let off = CB_BUFS + 8 * b as u32;
    w.put(iadd_c(0, idx, off, true, false))?;
    w.put(iadd_c(1, RZ, off + 4, false, true))?;
    Ok(())
}

/// Traduce `p` in `out` (parole a 32 bit); ritorna quante.
pub fn emit(p: Code<'_>, out: &mut [u32]) -> Result<usize, Error> {
    if p.regs() > (RZ - BASE) as usize {
        return Err(Error::TooBig);
    }
    let mut w = W { out, n: 0, slot: 0, ctl: 0 };
    // Pila dei salti da completare: posizione di SSY o PBK.
    let mut open = [0usize; DEPTH];
    let mut top = 0;
    w.put(mov32i(3, !0))?;
    for &o in p.ops() {
        let i = match o {
            Op::Const(d, v) => mov32i(reg(d), v),
            Op::Param(d, k) => mov_c(reg(d), 4 * k as u32),
            Op::Sys(d, Sys::Gid) => {
                w.put(s2r(0, SR_TID_X))?;
                w.put(s2r(2, SR_CTAID_X))?;
                imad_i(reg(d), 2, p.block(), 0)
            }
            Op::Sys(d, Sys::Lid) => s2r(reg(d), SR_TID_X),
            Op::Sys(d, Sys::Group) => s2r(reg(d), SR_CTAID_X),
            Op::Un(UnOp::Mov, d, a) => mov(reg(d), reg(a)),
            Op::Bin(BinOp::Add, d, a, b) => iadd(reg(d), reg(a), reg(b), false),
            Op::Bin(BinOp::Sub, d, a, b) => iadd(reg(d), reg(a), reg(b), true),
            Op::Bin(BinOp::FAdd, d, a, b) => fadd(reg(d), reg(a), reg(b)),
            Op::Bin(BinOp::FMul, d, a, b) => fmul(reg(d), reg(a), reg(b)),
            Op::Bin(BinOp::Mul, d, a, b) => imul(reg(d), reg(a), reg(b), false),
            Op::Bin(BinOp::MulHi, d, a, b) => imul(reg(d), reg(a), reg(b), true),
            Op::Tri(TriOp::Mad, d, a, b, c) => imad(reg(d), reg(a), reg(b), reg(c)),
            Op::Bin(BinOp::And, d, a, b) => lop(reg(d), reg(a), reg(b), 0),
            Op::Bin(BinOp::Or, d, a, b) => lop(reg(d), reg(a), reg(b), 1),
            Op::Bin(BinOp::Xor, d, a, b) => lop(reg(d), reg(a), reg(b), 2),
            Op::Bin(BinOp::Shl, d, a, b) => shl(reg(d), reg(a), reg(b)),
            Op::Bin(BinOp::Shr, d, a, b) => shr(reg(d), reg(a), reg(b)),
            Op::Bin(c @ (BinOp::Lt | BinOp::Ge | BinOp::ILt | BinOp::IGe), d, a, b) => {
                let (cmp, s) = match c {
                    BinOp::Lt => (LT, false),
                    BinOp::Ge => (GE, false),
                    BinOp::ILt => (LT, true),
                    _ => (GE, true),
                };
                w.put(isetp(0, reg(a), reg(b), cmp, s))?;
                sel(reg(d), 3, RZ, 0)
            }
            Op::Bin(BinOp::IMin, d, a, b) => imnmx(reg(d), reg(a), reg(b), true),
            Op::Bin(BinOp::IMax, d, a, b) => imnmx(reg(d), reg(a), reg(b), false),
            Op::Bin(BinOp::Div, d, a, b) => {
                udiv(&mut w, 6, reg(a), reg(b))?;
                mov(reg(d), 6)
            }
            Op::Bin(BinOp::IDiv, d, a, b) => {
                // |a| / |b|, negato se i segni sono diversi (`emit_idiv`); per zero `!0`.
                iabs(&mut w, 4, reg(a))?;
                iabs(&mut w, 5, reg(b))?;
                udiv(&mut w, 6, 4, 5)?;
                for i in [lop(7, reg(a), reg(b), 2), isetp(1, 7, RZ, LT, true), iadd(7, RZ, 6, true), sel(6, 7, 6, 1), isetp(0, reg(b), RZ, EQ, false)] {
                    w.put(i)?;
                }
                sel(reg(d), 3, 6, 0)
            }
            Op::Load(d, Mem::Buf(b), idx) => {
                addr(&mut w, b, reg(idx))?;
                ldg(reg(d), 0)
            }
            Op::Store(Mem::Buf(b), idx, v) => {
                addr(&mut w, b, reg(idx))?;
                stg(0, reg(v))
            }
            Op::If(c) => {
                // SSY verso la fine; chi ha la condizione falsa ci va subito con SYNC.
                w.put(isetp(0, reg(c), RZ, NE, false))?;
                open[top] = w.put(flow(SSY))?;
                top += 1;
                when(flow(SYNC), 0, true)
            }
            Op::EndIf => {
                w.put(flow(SYNC))?;
                top -= 1;
                let to = w.label()?;
                w.patch(open[top], to);
                continue;
            }
            Op::Loop => {
                // PBK verso l'uscita, PCNT verso la testa (come NAK per SM < 70).
                open[top] = w.put(flow(PBK))?;
                top += 1;
                let head = w.label()?;
                let at = w.put(flow(PCNT))?;
                w.patch(at, head);
                continue;
            }
            Op::BreakIf(c) => {
                w.put(isetp(0, reg(c), RZ, NE, false))?;
                when(flow(BRK), 0, false)
            }
            Op::EndLoop => {
                w.put(flow(CONT))?;
                top -= 1;
                let to = w.label()?;
                w.patch(open[top], to);
                continue;
            }
            _ => return Err(Error::Unsupported),
        };
        w.put(i)?;
    }
    w.put(exit())?;
    w.label()?;
    Ok(w.n)
}

/// Registri da dichiarare al lancio: quelli di servizio più quelli del programma.
pub fn regs(p: Code<'_>) -> u32 {
    BASE as u32 + p.regs() as u32
}

/// Byte per warp della pila dei salti (SSY/PBK/PCNT) nella memoria locale, come nvc0.
pub const CRS: u32 = 0x800;

/// Lancio di un programma tradotto con `PASCAL_COMPUTE_B`: `prog` è l'offset dalla regione del
/// codice, `cbuf` l'indirizzo GPU del buffer costante 0 (allineato a 256 byte).
pub struct Launch {
    pub prog: u32,
    pub regs: u32,
    pub block: u32,
    pub groups: u32,
    pub cbuf: u64,
}

impl Launch {
    /// Descrittore QMD V02_01 (`clc0c0qmd.h`, 256 byte), campi come NAK `Qmd2_1` e nvc0
    /// `gp100_compute_setup_launch_desc` (Mesa, MIT).
    pub fn qmd(&self) -> [u32; 64] {
        let mut q = [0u32; 64];
        let mut set = |lo: u32, hi: u32, v: u64| {
            for b in lo..=hi {
                q[b as usize / 32] |= ((v >> (b - lo) & 1) as u32) << (b % 32);
            }
        };
        set(134, 134, 1); // SM_GLOBAL_CACHING_ENABLE
        set(256, 287, self.prog as u64); // PROGRAM_OFFSET
        set(366, 366, 1); // RELEASE_MEMBAR_TYPE = FE_SYSMEMBAR
        set(368, 369, 1); // CWD_MEMBAR_TYPE = L1_SYSMEMBAR
        set(378, 378, 1); // API_VISIBLE_CALL_LIMIT = NO_CHECK
        set(384, 415, self.groups as u64); // CTA_RASTER_WIDTH
        set(416, 431, 1); // HEIGHT
        set(448, 463, 1); // DEPTH
        set(576, 579, 1); // QMD_VERSION
        set(580, 583, 2); // QMD_MAJOR_VERSION
        set(592, 607, self.block as u64); // CTA_THREAD_DIMENSION0
        set(608, 623, 1);
        set(624, 639, 1);
        set(640, 640, 1); // CONSTANT_BUFFER_VALID(0)
        set(984, 991, self.regs as u64); // REGISTER_COUNT
        set(992, 1015, CRS as u64); // SHADER_LOCAL_MEMORY_CRS_SIZE
        set(1024, 1055, self.cbuf & 0xffff_ffff); // CONSTANT_BUFFER_ADDR_LOWER(0)
        set(1056, 1072, self.cbuf >> 32); // ADDR_UPPER(0)
        set(1075, 1087, CB_SIZE.div_ceil(16) as u64); // SIZE_SHIFTED4(0)
        q
    }
}
