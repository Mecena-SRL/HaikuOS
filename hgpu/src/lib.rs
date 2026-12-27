//! API GPU di HaikuOS (docs/gpu-api.md): la **lingua dei programmi GPU dentro Rust**.
//!
//! Un programma è una lista di operazioni su registri a 32 bit (`op`), scritta con funzioni Rust
//! (`Program::add`, `Program::load`, ...). `Program::code` lo controlla e dà un `Code`, l'unica
//! forma che gli altri accettano:
//! - `cpu`: interprete, sempre disponibile, è il riferimento;
//! - `tgsi`: traduzione in testo TGSI per virgl (virtio-gpu 3D);
//! - `eu` (Intel), `rdna` (AMD), `sm50` (NVIDIA), `ir3` (Qualcomm): istruzioni della scheda, ognuna col
//!   suo traduttore.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod composite;
pub mod conform;
pub mod cpu;
pub mod eu;
pub mod hal;
pub mod host;
pub mod ir3;
#[cfg(target_arch = "x86_64")]
pub mod jit;
pub mod kernels;
pub mod math;
pub mod op;
pub mod opt;
#[cfg(target_arch = "x86_64")]
mod pieces;
pub mod rdna;
pub mod resize;
pub mod rgba32;
pub mod shape;
pub mod sm50;
pub mod soft;
pub mod surface;
pub mod tgsi;
pub mod typed;
#[cfg(target_arch = "x86_64")]
mod x86;

use alloc::vec::Vec;
pub use op::{AtomOp, BinOp, Mem, Op, Sys, TriOp, UnOp, R};

/// Registri per programma (virtuali).
pub const REGS: usize = 1 << 18;
/// Buffer per programma.
pub const BUFS: usize = 8;
/// Parametri (costanti del lancio) per programma: 128 byte, il minimo di Vulkan.
pub const PARAMS: usize = 32;
/// Annidamento massimo di cicli e condizioni.
pub const DEPTH: usize = 16;
/// Fili per blocco e parole di memoria di gruppo, al massimo (i limiti di Direct3D 11).
pub const BLOCK: u32 = 1024;
pub const GROUP: u32 = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Troppe operazioni, registri, buffer o parametri.
    TooBig,
    /// Cicli o condizioni non chiusi, uscite fuori da un ciclo, barriera dove i fili di un blocco
    /// possono non arrivare tutti.
    Unbalanced,
    /// Registro letto quando può non essere ancora stato scritto.
    Unset,
    /// Accesso fuori dal buffer o non allineato (interprete).
    OutOfBounds,
    /// Un filo ha superato il budget di operazioni (interprete).
    Budget,
    /// Il codice tradotto non sta nel buffer di uscita.
    Space,
    /// Operazione che questo traduttore non sa scrivere.
    Unsupported,
}

/// Programma con al massimo `N` operazioni.
#[derive(Clone, Copy, Debug)]
pub struct Program<const N: usize> {
    ops: [Op; N],
    len: usize,
    regs: u32,
    /// Fili per blocco.
    pub block: u32,
    /// Parole di memoria di gruppo.
    pub group: u32,
    bad: bool,
}

impl<const N: usize> Default for Program<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Un metodo per operazione: `name(a, b) -> R`.
macro_rules! named {
    ($($name:ident = $op:ident)*) => { $(pub fn $name(&mut self, a: R, b: R) -> R {
        self.bin(BinOp::$op, a, b)
    })* };
}
macro_rules! named1 {
    ($($name:ident = $op:ident)*) => { $(pub fn $name(&mut self, a: R) -> R {
        self.un(UnOp::$op, a)
    })* };
}

impl<const N: usize> Program<N> {
    pub const fn new() -> Self {
        Program { ops: [Op::Loop; N], len: 0, regs: 0, block: 64, group: 0, bad: false }
    }

    pub fn ops(&self) -> &[Op] {
        &self.ops[..self.len]
    }

    pub fn regs(&self) -> usize {
        self.regs as usize
    }

    /// Il programma controllato, pronto per interprete, traduttori e driver.
    pub fn code(&self) -> Result<Code<'_>, Error> {
        if self.bad {
            return Err(Error::TooBig);
        }
        Code::new(self.ops(), self.regs, self.block, self.group)
    }

    pub fn check(&self) -> Result<(), Error> {
        self.code().map(|_| ())
    }

    fn push(&mut self, op: Op) {
        match self.ops.get_mut(self.len) {
            Some(o) => {
                *o = op;
                self.len += 1;
            }
            None => self.bad = true,
        }
    }

    /// Registro nuovo: non si risparmiano, li riusa chi traduce (`opt`).
    pub fn reg(&mut self) -> R {
        if self.regs as usize >= REGS {
            self.bad = true;
            return R(0);
        }
        self.regs += 1;
        R(self.regs - 1)
    }

    fn op1(&mut self, f: impl FnOnce(R) -> Op) -> R {
        let d = self.reg();
        self.push(f(d));
        d
    }

    pub fn konst(&mut self, v: u32) -> R {
        self.op1(|d| Op::Const(d, v))
    }
    pub fn param(&mut self, i: u8) -> R {
        self.op1(|d| Op::Param(d, i))
    }
    pub fn gid(&mut self) -> R {
        self.op1(|d| Op::Sys(d, Sys::Gid))
    }
    pub fn lid(&mut self) -> R {
        self.op1(|d| Op::Sys(d, Sys::Lid))
    }
    pub fn group(&mut self) -> R {
        self.op1(|d| Op::Sys(d, Sys::Group))
    }
    pub fn un(&mut self, o: UnOp, a: R) -> R {
        self.op1(|d| Op::Un(o, d, a))
    }
    pub fn bin(&mut self, o: BinOp, a: R, b: R) -> R {
        self.op1(|d| Op::Bin(o, d, a, b))
    }
    pub fn tri(&mut self, o: TriOp, a: R, b: R, c: R) -> R {
        self.op1(|d| Op::Tri(o, d, a, b, c))
    }
    named1! {
        not = Not fneg = FNeg fabs = FAbs floor = FFloor ceil = FCeil trunc = FTrunc round = FRound
        sqrt = FSqrt rcp = FRcp rsq = FRsq exp2 = FExp2 log2 = FLog2 sin = FSin cos = FCos
        ftoi = FToI ftou = FToU itof = IToF utof = UToF
    }
    named! {
        add = Add sub = Sub mul = Mul mul_hi = MulHi div = Div idiv = IDiv rem = Rem irem = IRem
        and = And or = Or xor = Xor shl = Shl shr = Shr sar = Sar
        eq = Eq ne = Ne lt = Lt ge = Ge ilt = ILt ige = IGe min = Min max = Max imin = IMin imax = IMax
        fadd = FAdd fsub = FSub fmul = FMul fdiv = FDiv fmin = FMin fmax = FMax
        feq = FEq fne = FNe flt = FLt fge = FGe
    }
    /// a × b + c, interi o float.
    pub fn mad(&mut self, a: R, b: R, c: R) -> R {
        self.tri(TriOp::Mad, a, b, c)
    }
    pub fn fmad(&mut self, a: R, b: R, c: R) -> R {
        self.tri(TriOp::FMad, a, b, c)
    }
    /// `c` vero? a : b.
    pub fn sel(&mut self, c: R, a: R, b: R) -> R {
        self.tri(TriOp::Sel, c, a, b)
    }
    pub fn load(&mut self, buf: u8, addr: R) -> R {
        self.op1(|d| Op::Load(d, Mem::Buf(buf), addr))
    }
    /// Copia `src` in `dst` (variabili che cambiano dentro un ciclo).
    pub fn set(&mut self, dst: R, src: R) {
        self.push(Op::Un(UnOp::Mov, dst, src))
    }
    pub fn store(&mut self, buf: u8, addr: R, v: R) {
        self.push(Op::Store(Mem::Buf(buf), addr, v))
    }
    /// Memoria del blocco di fili (`group` parole).
    pub fn gload(&mut self, addr: R) -> R {
        self.op1(|d| Op::Load(d, Mem::Group, addr))
    }
    pub fn gstore(&mut self, addr: R, v: R) {
        self.push(Op::Store(Mem::Group, addr, v))
    }
    /// Operazione in un colpo solo: dà il valore vecchio.
    pub fn atom(&mut self, o: AtomOp, m: Mem, addr: R, v: R) -> R {
        self.op1(|d| Op::Atom(o, d, m, addr, v))
    }
    /// Se la memoria vale `old` ci scrive `new`; dà il valore che c'era.
    pub fn cas(&mut self, m: Mem, addr: R, old: R, new: R) -> R {
        self.op1(|d| Op::Cas(d, m, addr, old, new))
    }
    pub fn barrier(&mut self) {
        self.push(Op::Barrier)
    }
    pub fn begin_loop(&mut self) {
        self.push(Op::Loop)
    }
    pub fn break_if(&mut self, c: R) {
        self.push(Op::BreakIf(c))
    }
    pub fn next_if(&mut self, c: R) {
        self.push(Op::NextIf(c))
    }
    pub fn end_loop(&mut self) {
        self.push(Op::EndLoop)
    }
    pub fn begin_if(&mut self, c: R) {
        self.push(Op::If(c))
    }
    pub fn begin_else(&mut self) {
        self.push(Op::Else)
    }
    pub fn end_if(&mut self) {
        self.push(Op::EndIf)
    }
}

/// Chi scrive la matematica (`math`) dentro un programma.
impl<const N: usize> math::Calc for Program<N> {
    type V = R;
    fn k(&mut self, v: u32) -> R {
        self.konst(v)
    }
    fn un(&mut self, o: UnOp, a: R) -> R {
        Program::un(self, o, a)
    }
    fn bin(&mut self, o: BinOp, a: R, b: R) -> R {
        Program::bin(self, o, a, b)
    }
    fn tri(&mut self, o: TriOp, a: R, b: R, c: R) -> R {
        Program::tri(self, o, a, b, c)
    }
}

/// Programma controllato: registri, buffer e parametri nei limiti, cicli e condizioni chiusi,
/// nessun registro letto prima di essere scritto. Lo ricevono interprete, traduttori e driver.
#[derive(Clone, Copy, Debug)]
pub struct Code<'a> {
    ops: &'a [Op],
    regs: u32,
    block: u32,
    group: u32,
}

impl<'a> Code<'a> {
    pub fn new(ops: &'a [Op], regs: u32, block: u32, group: u32) -> Result<Self, Error> {
        if block == 0 || block > BLOCK || group > GROUP || regs as usize > REGS {
            return Err(Error::TooBig);
        }
        // Ogni ramo aperto ha un numero; `set[r]` è il ramo in cui `r` è stato scritto e vale
        // finché quel ramo resta aperto (0 = programma, NONE = mai).
        const NONE: u32 = !0;
        struct Open {
            id: u32,
            kind: Op,
            /// Registri scritti nel ramo «se»: valgono dopo se li scrive anche l'«altrimenti».
            then: Vec<u32>,
        }
        let mut set = alloc::vec![NONE; regs as usize];
        let mut open: Vec<Open> = Vec::new();
        let (mut ids, mut loops, mut deep) = (0u32, 0usize, false);
        for op in ops {
            for r in op.src() {
                let at = *set.get(r.0 as usize).ok_or(Error::TooBig)?;
                if at == NONE {
                    return Err(Error::Unset);
                }
            }
            if let Some(Mem::Buf(b)) = op.mem() {
                if b as usize >= BUFS {
                    return Err(Error::TooBig);
                }
            }
            match *op {
                Op::Param(_, i) if i as usize >= PARAMS => return Err(Error::TooBig),
                Op::BreakIf(_) | Op::NextIf(_) if loops == 0 => return Err(Error::Unbalanced),
                Op::Barrier => deep |= !open.is_empty(),
                Op::Loop | Op::If(_) => {
                    if open.len() == DEPTH {
                        return Err(Error::TooBig);
                    }
                    ids += 1;
                    loops += matches!(op, Op::Loop) as usize;
                    open.push(Open { id: ids, kind: *op, then: Vec::new() });
                }
                Op::Else => {
                    let o = open.last_mut().filter(|o| matches!(o.kind, Op::If(_))).ok_or(Error::Unbalanced)?;
                    ids += 1;
                    for (r, s) in set.iter_mut().enumerate().filter(|(_, s)| **s == o.id) {
                        o.then.push(r as u32);
                        *s = NONE;
                    }
                    (o.id, o.kind) = (ids, Op::Else);
                }
                Op::EndLoop | Op::EndIf => {
                    let o = open.pop().filter(|o| matches!(o.kind, Op::Loop) == matches!(op, Op::EndLoop)).ok_or(Error::Unbalanced)?;
                    loops -= matches!(op, Op::EndLoop) as usize;
                    let up = open.last().map_or(0, |p| p.id);
                    for r in o.then.iter().filter(|r| set[**r as usize] == o.id).copied().collect::<Vec<_>>() {
                        set[r as usize] = up;
                    }
                    set.iter_mut().filter(|s| **s == o.id).for_each(|s| *s = NONE);
                }
                _ => {}
            }
            if let Some(d) = op.dst() {
                let s = set.get_mut(d.0 as usize).ok_or(Error::TooBig)?;
                if *s == NONE {
                    *s = open.last().map_or(0, |o| o.id);
                }
            }
        }
        if !open.is_empty() {
            return Err(Error::Unbalanced);
        }
        let code = Code { ops, regs, block, group };
        // In un ramo la barriera va bene se il blocco intero sceglie la stessa strada.
        if deep && ops.iter().zip(shape::of(code, shape::Near::Block).path).any(|(o, s)| *o == Op::Barrier && s == shape::Same::No) {
            return Err(Error::Unbalanced);
        }
        Ok(code)
    }

    pub fn ops(&self) -> &'a [Op] {
        self.ops
    }
    pub fn regs(&self) -> usize {
        self.regs as usize
    }
    /// Fili per blocco.
    pub fn block(&self) -> u32 {
        self.block
    }
    /// Parole di memoria di gruppo.
    pub fn group(&self) -> u32 {
        self.group
    }

    /// Lo stesso programma sopra una copia delle sue operazioni (per chi le tiene da parte).
    pub(crate) fn with(self, ops: &[Op]) -> Code<'_> {
        Code { ops, regs: self.regs, block: self.block, group: self.group }
    }

    /// Dove salta ogni operazione: `Loop` alla sua fine, `EndLoop`, `BreakIf` e `NextIf` al loro
    /// inizio di ciclo, `If` al suo `Else` o alla fine, `Else` alla fine.
    pub fn jumps(&self) -> Vec<u32> {
        let mut to = alloc::vec![0u32; self.ops.len()];
        let (mut open, mut loops) = (Vec::new(), Vec::new());
        for (i, op) in self.ops.iter().enumerate() {
            match op {
                Op::Loop => {
                    loops.push(i);
                    open.push(i);
                }
                Op::If(_) => open.push(i),
                Op::BreakIf(_) | Op::NextIf(_) => to[i] = loops[loops.len() - 1] as u32,
                Op::Else | Op::EndIf | Op::EndLoop => {
                    let start = open.pop().unwrap_or(0);
                    to[start] = i as u32;
                    match op {
                        Op::Else => open.push(i),
                        Op::EndLoop => to[i] = loops.pop().unwrap_or(0) as u32,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controlli() {
        let mut p = Program::<16>::new();
        p.begin_loop();
        assert_eq!(p.check(), Err(Error::Unbalanced));
        p.end_loop();
        assert_eq!(p.check(), Ok(()));
        let c = p.konst(1);
        p.break_if(c);
        assert_eq!(p.check(), Err(Error::Unbalanced));
        let mut p = Program::<16>::new();
        let c = p.konst(1);
        p.begin_if(c);
        p.end_loop();
        assert_eq!(p.check(), Err(Error::Unbalanced));
        let mut p = Program::<16>::new();
        let a = p.konst(0);
        p.store(BUFS as u8, a, a);
        assert_eq!(p.check(), Err(Error::TooBig));
        let mut p = Program::<2>::new();
        for _ in 0..3 {
            p.konst(0);
        }
        assert_eq!(p.check(), Err(Error::TooBig));
        let mut p = Program::<16>::new();
        p.block = 0;
        assert_eq!(p.check(), Err(Error::TooBig));
        // Registro mai creato, come in un programma arrivato da fuori.
        assert!(matches!(Code::new(&[Op::Store(Mem::Group, R(0), R(9))], 4, 64, 0), Err(Error::Unset | Error::TooBig)));
        assert!(matches!(Code::new(&[Op::Const(R(4), 0)], 4, 64, 0), Err(Error::TooBig)));
    }

    #[test]
    fn registri_scritti_prima_di_leggerli() {
        // Scritto in un ramo solo: dopo non vale. In tutti e due: vale.
        let build = |both: bool| {
            let mut p = Program::<16>::new();
            let (c, v) = (p.konst(1), p.reg());
            p.begin_if(c);
            p.set(v, c);
            p.begin_else();
            if both {
                p.set(v, c);
            }
            p.end_if();
            p.store(0, c, v);
            p.check()
        };
        assert_eq!(build(true), Ok(()));
        assert_eq!(build(false), Err(Error::Unset));
        // Scritto dentro un ciclo e letto fuori, o letto al primo giro prima di essere scritto.
        let mut p = Program::<16>::new();
        let (c, v) = (p.konst(1), p.reg());
        p.begin_loop();
        p.set(v, c);
        p.break_if(c);
        p.end_loop();
        p.store(0, c, v);
        assert_eq!(p.check(), Err(Error::Unset));
        let mut p = Program::<16>::new();
        let (c, v) = (p.konst(1), p.reg());
        p.begin_loop();
        p.break_if(v);
        p.set(v, c);
        p.end_loop();
        assert_eq!(p.check(), Err(Error::Unset));
    }

    #[test]
    fn barriere_nei_rami() {
        // `kind`: 0 condizione uguale per tutti, 1 per il blocco, 2 diversa, 3 letta dalla memoria
        // che il programma scrive, 4 come 0 ma in un ciclo da cui i fili escono in momenti diversi.
        let build = |kind: u8| {
            let mut p = Program::<32>::new();
            let c = match kind {
                0 | 4 => p.param(0),
                1 => p.group(),
                2 => p.lid(),
                _ => {
                    let z = p.konst(0);
                    p.store(0, z, z);
                    p.load(0, z)
                }
            };
            let l = p.lid();
            p.begin_loop();
            if kind == 4 {
                p.break_if(l);
            }
            p.begin_if(c);
            p.barrier();
            p.end_if();
            p.break_if(c);
            p.end_loop();
            p.check()
        };
        assert_eq!([0, 1, 2, 3, 4].map(build), [Ok(()), Ok(()), Err(Error::Unbalanced), Err(Error::Unbalanced), Err(Error::Unbalanced)]);
    }
}
