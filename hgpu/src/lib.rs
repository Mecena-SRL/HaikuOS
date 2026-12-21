//! API GPU di HaikuOS (docs/gpu-api.md): la **lingua dei programmi GPU dentro Rust**.
//!
//! Un programma è una lista fissa di operazioni su registri a 32 bit, scritta con funzioni Rust
//! (`Program::add`, `Program::mul`, ...). Ogni backend lo esegue nel proprio modo:
//! - `cpu`: interprete, sempre disponibile, è il riferimento;
//! - `tgsi`: traduzione in testo TGSI per virgl (virtio-gpu 3D);
//! - poi le GPU native, ognuna col suo traduttore.
//!
//! Regole: niente heap, dimensioni fisse, ogni programma passa da `check` prima dell'uso.
#![cfg_attr(not(test), no_std)]

pub mod commands;
pub mod composite;
pub mod conform;
pub mod cpu;
pub mod hal;
pub mod kernels;
pub mod render;
pub mod rgba32;
pub mod rgba32_hybrid;
pub mod sm50;
pub mod soft;
pub mod resize;
pub mod surface;
pub mod tgsi;

/// Registri per programma.
pub const REGS: usize = 255;
/// Buffer per programma.
pub const BUFS: usize = 4;
/// Parametri (costanti del lancio) per programma.
pub const PARAMS: usize = 16;
/// Annidamento massimo di cicli e condizioni.
pub const DEPTH: usize = 8;

/// Un registro a 32 bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct R(pub u8);

/// Operazioni della lingua. Gli interi sono a 32 bit senza segno; i confronti danno `!0` (vero)
/// o `0`. Gli indirizzi dei buffer sono in byte, allineati a 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Const(R, u32),
    Param(R, u8),
    /// Indice globale del filo: blocco × larghezza del blocco + filo.
    Gid(R),
    Mov(R, R),
    Add(R, R, R),
    /// Float IEEE binary32, conservato nel registro come bit grezzi.
    FAdd(R, R, R),
    FMul(R, R, R),
    Sub(R, R, R),
    Mul(R, R, R),
    /// Metà alta del prodotto a 64 bit.
    MulHi(R, R, R),
    /// a × b + c.
    Mad(R, R, R, R),
    And(R, R, R),
    Or(R, R, R),
    Xor(R, R, R),
    Shl(R, R, R),
    Shr(R, R, R),
    Lt(R, R, R),
    Ge(R, R, R),
    /// Divisione senza segno; per zero dà `!0`.
    Div(R, R, R),
    /// Divisione con segno (troncata verso zero); per zero dà `!0`.
    IDiv(R, R, R),
    /// Confronti con segno.
    ILt(R, R, R),
    IGe(R, R, R),
    /// Minimo e massimo con segno.
    IMin(R, R, R),
    IMax(R, R, R),
    Load(R, u8, R),
    Store(u8, R, R),
    Loop,
    BreakIf(R),
    EndLoop,
    If(R),
    EndIf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Troppe operazioni, registri, buffer o parametri.
    TooBig,
    /// Cicli o condizioni non chiusi, `BreakIf` fuori da un ciclo.
    Unbalanced,
    /// Accesso fuori dal buffer o non allineato (interprete).
    OutOfBounds,
    /// Un filo ha superato il budget di operazioni (interprete).
    Budget,
    /// Testo tradotto più lungo del buffer di uscita.
    Space,
}

/// Vista di un programma già controllato, senza la capienza nel tipo: ciò che ricevono i driver.
#[derive(Clone, Copy, Debug)]
pub struct Code<'a> {
    pub(crate) ops: &'a [Op],
    pub(crate) block: u32,
    pub(crate) regs: u16,
}

impl<'a> Code<'a> {
    pub fn ops(&self) -> &'a [Op] {
        self.ops
    }
    /// Fili per blocco.
    pub fn block(&self) -> u32 {
        self.block
    }
    /// Registri usati.
    pub fn regs(&self) -> u16 {
        self.regs
    }
}

/// Programma con al massimo `N` operazioni.
#[derive(Clone, Copy, Debug)]
pub struct Program<const N: usize> {
    ops: [Op; N],
    len: usize,
    regs: u8,
    top: u8,
    /// Fili per blocco.
    pub block: u32,
    bad: bool,
}

impl<const N: usize> Default for Program<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Program<N> {
    pub const fn new() -> Self {
        Program { ops: [Op::Loop; N], len: 0, regs: 0, top: 0, block: 64, bad: false }
    }

    pub fn ops(&self) -> &[Op] {
        &self.ops[..self.len]
    }

    /// Registri usati (il massimo, contando quelli riusati).
    pub fn regs(&self) -> usize {
        self.top as usize
    }

    /// Segno per riusare i registri: dopo `release(m)` quelli creati dopo `mark` tornano liberi.
    /// Un valore che serve dopo va copiato con `set` in un registro creato prima del segno.
    pub fn mark(&self) -> u8 {
        self.regs
    }
    pub fn release(&mut self, m: u8) {
        self.regs = m.min(self.regs);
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

    /// Registro nuovo.
    pub fn reg(&mut self) -> R {
        if self.regs as usize >= REGS {
            self.bad = true;
            return R(0);
        }
        self.regs += 1;
        self.top = self.top.max(self.regs);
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
        self.op1(Op::Gid)
    }
    pub fn add(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Add(d, a, b))
    }
    pub(crate) fn fadd(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::FAdd(d, a, b))
    }
    pub(crate) fn fmul(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::FMul(d, a, b))
    }
    pub fn sub(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Sub(d, a, b))
    }
    pub fn mul(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Mul(d, a, b))
    }
    pub fn mul_hi(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::MulHi(d, a, b))
    }
    pub fn mad(&mut self, a: R, b: R, c: R) -> R {
        self.op1(|d| Op::Mad(d, a, b, c))
    }
    pub fn and(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::And(d, a, b))
    }
    pub fn or(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Or(d, a, b))
    }
    pub fn xor(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Xor(d, a, b))
    }
    pub fn shl(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Shl(d, a, b))
    }
    pub fn shr(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Shr(d, a, b))
    }
    pub fn lt(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Lt(d, a, b))
    }
    pub fn ge(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Ge(d, a, b))
    }
    pub fn div(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::Div(d, a, b))
    }
    pub fn idiv(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::IDiv(d, a, b))
    }
    pub fn ilt(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::ILt(d, a, b))
    }
    pub fn ige(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::IGe(d, a, b))
    }
    pub fn imin(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::IMin(d, a, b))
    }
    pub fn imax(&mut self, a: R, b: R) -> R {
        self.op1(|d| Op::IMax(d, a, b))
    }
    pub fn load(&mut self, buf: u8, addr: R) -> R {
        self.op1(|d| Op::Load(d, buf, addr))
    }
    /// Copia `src` in `dst` (variabili che cambiano dentro un ciclo).
    pub fn set(&mut self, dst: R, src: R) {
        self.push(Op::Mov(dst, src))
    }
    pub fn store(&mut self, buf: u8, addr: R, v: R) {
        self.push(Op::Store(buf, addr, v))
    }
    pub fn begin_loop(&mut self) {
        self.push(Op::Loop)
    }
    pub fn break_if(&mut self, c: R) {
        self.push(Op::BreakIf(c))
    }
    pub fn end_loop(&mut self) {
        self.push(Op::EndLoop)
    }
    pub fn begin_if(&mut self, c: R) {
        self.push(Op::If(c))
    }
    pub fn end_if(&mut self) {
        self.push(Op::EndIf)
    }

    /// Il programma controllato, da dare a un driver.
    pub fn code(&self) -> Result<Code<'_>, Error> {
        self.check()?;
        Ok(Code { ops: self.ops(), block: self.block.max(1), regs: self.top as u16 })
    }

    /// Controlla dimensioni e annidamento. Va chiamato prima di eseguire o tradurre.
    pub fn check(&self) -> Result<(), Error> {
        if self.bad {
            return Err(Error::TooBig);
        }
        let mut stack = [false; DEPTH]; // true = ciclo
        let mut depth = 0;
        let mut loops = 0;
        for op in self.ops() {
            match *op {
                Op::Loop | Op::If(_) => {
                    let l = matches!(op, Op::Loop);
                    *stack.get_mut(depth).ok_or(Error::TooBig)? = l;
                    depth += 1;
                    loops += l as usize;
                }
                Op::EndLoop | Op::EndIf => {
                    let l = matches!(op, Op::EndLoop);
                    if depth == 0 || stack[depth - 1] != l {
                        return Err(Error::Unbalanced);
                    }
                    depth -= 1;
                    loops -= l as usize;
                }
                Op::BreakIf(_) if loops == 0 => return Err(Error::Unbalanced),
                Op::Param(_, i) if i as usize >= PARAMS => return Err(Error::TooBig),
                Op::Load(_, b, _) | Op::Store(b, _, _) if b as usize >= BUFS => return Err(Error::TooBig),
                _ => {}
            }
        }
        if depth != 0 {
            return Err(Error::Unbalanced);
        }
        Ok(())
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
        let mut p = Program::<200>::new();
        for _ in 0..=REGS {
            p.konst(0);
        }
        assert_eq!(p.check(), Err(Error::TooBig));
    }
}
