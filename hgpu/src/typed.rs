//! La lingua coi tipi: un programma GPU scritto con gli operatori di Rust (docs/gpu-api.md §2).
//!
//! ```
//! use haiku_gpu::{cpu, typed::Shader};
//! // out[g] = se g è pari g × 3, se no in[g]
//! let p = Shader::write(64, |w| {
//!     let (out, inp, g) = (w.buf(0), w.buf(1), w.gid());
//!     let v = w.either((g & 1).eq(0), || g * 3, || inp.at(g));
//!     out.put(g, v);
//! });
//! let (mut out, mut inp) = ([0; 64], [7; 64]);
//! cpu::run_code(p.code().unwrap(), &[], &mut [&mut out, &mut inp], 64).unwrap();
//! assert_eq!(out[..4], [0, 7, 6, 7]);
//! ```
//!
//! Un valore (`V`) si copia come un numero e non cambia più; ciò che cambia è una variabile (`Var`).
//! Un `if` o un `for` di Rust valgono mentre il programma si scrive, `when`, `either`, `each` e
//! `repeat` mentre gira sulla scheda: le funzioni Rust fanno da modelli, i cicli Rust si srotolano.

use crate::{math, AtomOp, BinOp, Code, Error, Mem, Op, Sys, TriOp, UnOp, R, REGS};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::marker::PhantomData;
use core::ops::{Add, BitAnd, BitOr, BitXor, Div, Mul, Neg, Not, Rem, Shl, Shr, Sub};

/// Un programma scritto: `code` lo controlla e lo dà a interprete, traduttori e driver.
pub struct Shader {
    ops: Vec<Op>,
    regs: usize,
    block: u32,
    group: u32,
}

impl Shader {
    /// Scrive un programma da `block` fili per blocco.
    pub fn write(block: u32, f: impl FnOnce(&Writer)) -> Self {
        let w = Writer::default();
        f(&w);
        // Prima le costanti, una volta l'una: valgono in ogni ramo.
        let mut ops: Vec<Op> = w.consts.into_inner().into_iter().map(|(v, r)| Op::Const(r, v)).collect();
        ops.append(&mut w.ops.into_inner());
        Shader { ops, regs: w.regs.get(), block, group: w.group.get() }
    }

    pub fn code(&self) -> Result<Code<'_>, Error> {
        if self.regs > REGS {
            return Err(Error::TooBig);
        }
        Code::new(&self.ops, self.regs as u32, self.block, self.group)
    }
    /// Le operazioni così come sono state scritte, anche se insieme non fanno un programma giusto.
    pub fn ops(&self) -> &[Op] {
        &self.ops
    }
}

/// Chi scrive: raccoglie le operazioni nell'ordine in cui le funzioni le chiedono.
#[derive(Default)]
pub struct Writer {
    ops: RefCell<Vec<Op>>,
    consts: RefCell<BTreeMap<u32, R>>,
    regs: Cell<usize>,
    group: Cell<u32>,
    open: Cell<usize>,
}

/// Un valore di tipo `T` in un registro.
#[derive(Clone, Copy)]
pub struct V<'a, T> {
    w: &'a Writer,
    r: R,
    t: PhantomData<T>,
}

/// Una variabile: `get` ne copia il valore di adesso.
#[derive(Clone, Copy)]
pub struct Var<'a, T>(V<'a, T>);

/// Memoria a parole: un buffer del lancio o un pezzo di quella del blocco.
#[derive(Clone, Copy)]
pub struct Buf<'a> {
    w: &'a Writer,
    m: Mem,
    base: u32,
    /// Si conta a parole, o a byte?
    bytes: bool,
}

/// I tipi che stanno in un registro.
pub trait Word: Copy {
    const EQ: BinOp = BinOp::Eq;
    const NE: BinOp = BinOp::Ne;
    fn word(self) -> u32;
}
/// Quelli con cui si fanno i conti.
pub trait Num: Word {
    const ADD: BinOp = BinOp::Add;
    const SUB: BinOp = BinOp::Sub;
    const MUL: BinOp = BinOp::Mul;
    const DIV: BinOp;
    const LT: BinOp;
    const GE: BinOp;
    const MIN: BinOp;
    const MAX: BinOp;
    const MAD: TriOp = TriOp::Mad;
}
pub trait Int: Num {
    const REM: BinOp;
    const SHR: BinOp;
    const HIGH: BinOp;
}
/// Quelli fatti di bit: gli interi e i veri o falsi.
pub trait Bits: Word {}

impl Word for u32 {
    fn word(self) -> u32 {
        self
    }
}
impl Word for i32 {
    fn word(self) -> u32 {
        self as u32
    }
}
impl Word for f32 {
    const EQ: BinOp = BinOp::FEq;
    const NE: BinOp = BinOp::FNe;
    fn word(self) -> u32 {
        self.to_bits()
    }
}
impl Word for bool {
    fn word(self) -> u32 {
        if self { !0 } else { 0 }
    }
}
impl Num for u32 {
    const DIV: BinOp = BinOp::Div;
    const LT: BinOp = BinOp::Lt;
    const GE: BinOp = BinOp::Ge;
    const MIN: BinOp = BinOp::Min;
    const MAX: BinOp = BinOp::Max;
}
impl Num for i32 {
    const DIV: BinOp = BinOp::IDiv;
    const LT: BinOp = BinOp::ILt;
    const GE: BinOp = BinOp::IGe;
    const MIN: BinOp = BinOp::IMin;
    const MAX: BinOp = BinOp::IMax;
}
impl Num for f32 {
    const ADD: BinOp = BinOp::FAdd;
    const SUB: BinOp = BinOp::FSub;
    const MUL: BinOp = BinOp::FMul;
    const DIV: BinOp = BinOp::FDiv;
    const LT: BinOp = BinOp::FLt;
    const GE: BinOp = BinOp::FGe;
    const MIN: BinOp = BinOp::FMin;
    const MAX: BinOp = BinOp::FMax;
    const MAD: TriOp = TriOp::FMad;
}
impl Int for u32 {
    const REM: BinOp = BinOp::Rem;
    const SHR: BinOp = BinOp::Shr;
    const HIGH: BinOp = BinOp::MulHi;
}
impl Int for i32 {
    const REM: BinOp = BinOp::IRem;
    const SHR: BinOp = BinOp::Sar;
    const HIGH: BinOp = BinOp::IMulHi;
}
impl Bits for u32 {}
impl Bits for i32 {}
impl Bits for bool {}

/// Ciò che si può dare dove serve un `T`: un valore o un numero di Rust.
pub trait Arg<'a, T> {
    fn reg(self, w: &'a Writer) -> R;
}
impl<'a, T: Word> Arg<'a, T> for T {
    fn reg(self, w: &'a Writer) -> R {
        w.k(self).r
    }
}
impl<'a, T: Word> Arg<'a, T> for V<'a, T> {
    fn reg(self, _: &'a Writer) -> R {
        self.r
    }
}

impl Writer {
    fn push(&self, op: Op) {
        match op {
            Op::If(_) | Op::Loop => self.open.set(self.open.get() + 1),
            Op::EndIf | Op::EndLoop => self.open.set(self.open.get().saturating_sub(1)),
            _ => {}
        }
        self.ops.borrow_mut().push(op);
    }
    /// Quanti rami e cicli sono aperti: `Shader::code` ne accetta `DEPTH`.
    pub fn depth(&self) -> usize {
        self.open.get()
    }
    /// Se il programma ha già più registri di quanti `Shader::code` ne accetta: chi lo scrive da sé può smettere.
    pub fn full(&self) -> bool {
        self.regs.get() > REGS
    }
    /// Un registro nuovo.
    fn reg(&self) -> R {
        R(self.regs.replace(self.regs.get() + 1) as u32)
    }
    fn op<T>(&self, f: impl FnOnce(R) -> Op) -> V<'_, T> {
        let r = self.reg();
        self.push(f(r));
        V { w: self, r, t: PhantomData }
    }
    fn un<T>(&self, o: UnOp, a: R) -> V<'_, T> {
        self.op(|d| Op::Un(o, d, a))
    }
    fn bin<'a, T, U>(&'a self, o: BinOp, a: impl Arg<'a, T>, b: impl Arg<'a, T>) -> V<'a, U> {
        let (a, b) = (a.reg(self), b.reg(self));
        self.op(|d| Op::Bin(o, d, a, b))
    }

    /// Una costante, dove Rust non capisce da sé che serve un valore.
    pub fn k<T: Word>(&self, v: T) -> V<'_, T> {
        let r = *self.consts.borrow_mut().entry(v.word()).or_insert_with(|| self.reg());
        V { w: self, r, t: PhantomData }
    }
    /// Indice del filo nel lavoro intero, posto nel blocco, indice del blocco.
    pub fn gid(&self) -> V<'_, u32> {
        self.op(|d| Op::Sys(d, Sys::Gid))
    }
    pub fn lid(&self) -> V<'_, u32> {
        self.op(|d| Op::Sys(d, Sys::Lid))
    }
    pub fn block(&self) -> V<'_, u32> {
        self.op(|d| Op::Sys(d, Sys::Group))
    }
    /// I primi `N` parametri del lancio: `let [larga, alta] = w.params();`
    pub fn params<const N: usize>(&self) -> [V<'_, u32>; N] {
        core::array::from_fn(|i| self.op(|d| Op::Param(d, i as u8)))
    }
    pub fn buf(&self, i: u8) -> Buf<'_> {
        Buf { w: self, m: Mem::Buf(i), base: 0, bytes: false }
    }
    /// Altre `words` parole della memoria del blocco, a zero all'inizio di ogni blocco.
    pub fn shared(&self, words: u32) -> Buf<'_> {
        Buf { w: self, m: Mem::Group, base: self.group.replace(self.group.get().saturating_add(words)), bytes: false }
    }
    /// Tutti i fili del blocco si aspettano, e ognuno vede ciò che gli altri hanno scritto.
    pub fn barrier(&self) {
        self.push(Op::Barrier);
    }
    pub fn var<'a, T: Word>(&'a self, v: impl Arg<'a, T>) -> Var<'a, T> {
        let v = v.reg(self);
        Var(self.un(UnOp::Mov, v))
    }

    pub fn when(&self, c: V<bool>, f: impl FnOnce()) {
        self.push(Op::If(c.r));
        f();
        self.push(Op::EndIf);
    }
    /// Il valore di un ramo o dell'altro. Se costano poco: `V::sel`.
    pub fn either<'a, T: Word, A: Arg<'a, T>, B: Arg<'a, T>>(&'a self, c: V<bool>, a: impl FnOnce() -> A, b: impl FnOnce() -> B) -> V<'a, T> {
        let v = |r: R| alloc::vec![V { w: self, r, t: PhantomData }];
        self.either_all(c, || v(a().reg(self)), || v(b().reg(self)))[0]
    }
    /// Lo stesso per tanti valori insieme, quanti ne dà il primo ramo.
    pub fn either_all<'a, T: Word>(&'a self, c: V<bool>, a: impl FnOnce() -> Vec<V<'a, T>>, b: impl FnOnce() -> Vec<V<'a, T>>) -> Vec<V<'a, T>> {
        self.push(Op::If(c.r));
        let r: Vec<V<'a, T>> = a().into_iter().map(|v| self.un(UnOp::Mov, v.r)).collect();
        self.push(Op::Else);
        b().into_iter().zip(&r).for_each(|(v, r)| self.push(Op::Un(UnOp::Mov, r.r, v.r)));
        self.push(Op::EndIf);
        r
    }
    /// Ripete finché `stop_if` non esce; `next_if` passa al giro dopo.
    pub fn repeat(&self, f: impl FnOnce()) {
        self.push(Op::Loop);
        f();
        self.push(Op::EndLoop);
    }
    /// `f` una volta sola: lì dentro `stop_if` salta alla fine.
    pub fn once(&self, f: impl FnOnce()) {
        self.repeat(|| {
            f();
            self.stop_if(self.k(true));
        });
    }
    /// `when` e `repeat` a pezzi, per chi trova i rami già scritti in un'altra lingua.
    pub fn open_if(&self, c: V<bool>) {
        self.push(Op::If(c.r));
    }
    pub fn open_else(&self) {
        self.push(Op::Else);
    }
    pub fn close_if(&self) {
        self.push(Op::EndIf);
    }
    pub fn open_loop(&self) {
        self.push(Op::Loop);
    }
    pub fn close_loop(&self) {
        self.push(Op::EndLoop);
    }
    pub fn stop_if(&self, c: V<bool>) {
        self.push(Op::BreakIf(c.r));
    }
    pub fn next_if(&self, c: V<bool>) {
        self.push(Op::NextIf(c.r));
    }
    /// `f` per ogni numero da 0 a `n` escluso.
    pub fn each<'a>(&'a self, n: impl Arg<'a, u32>, f: impl FnOnce(V<'a, u32>)) {
        let (n, i) = (V { w: self, r: n.reg(self), t: PhantomData }, self.var(0));
        self.repeat(|| {
            let now = i.get();
            self.stop_if(now.ge(n));
            i.set(now + 1); // prima del corpo: così `next_if` non lo salta
            f(now);
        });
    }
}

impl<'a, T: Word> Var<'a, T> {
    pub fn get(self) -> V<'a, T> {
        self.0.w.un(UnOp::Mov, self.0.r)
    }
    /// Il suo registro, senza copiarlo: vale finché nessuno la cambia.
    pub fn live(self) -> V<'a, T> {
        self.0
    }
    pub fn set(self, v: impl Arg<'a, T>) {
        let v = v.reg(self.0.w);
        self.0.w.push(Op::Un(UnOp::Mov, self.0.r, v));
    }
}

impl<'a> Buf<'a> {
    /// La stessa memoria, contata a byte: `at`, `put`, `atom` e `cas` vogliono un multiplo di 4.
    pub fn bytes(self) -> Self {
        Buf { bytes: true, ..self }
    }
    fn addr(self, i: impl Arg<'a, u32>) -> R {
        let i = V::<u32> { w: self.w, r: i.reg(self.w), t: PhantomData };
        match (self.bytes, self.base) {
            (true, 0) => i,
            (true, b) => i + b * 4,
            (false, 0) => i << 2,
            (false, b) => i + b << 2,
        }
        .r
    }
    /// La parola `i`.
    pub fn at(self, i: impl Arg<'a, u32>) -> V<'a, u32> {
        let a = self.addr(i);
        self.w.op(|d| Op::Load(d, self.m, a))
    }
    pub fn put<T: Word>(self, i: impl Arg<'a, u32>, v: impl Arg<'a, T>) {
        let (a, v) = (self.addr(i), v.reg(self.w));
        self.w.push(Op::Store(self.m, a, v));
    }
    /// Il byte `i`, per i dati a 8 bit.
    pub fn byte(self, i: V<'a, u32>) -> V<'a, u32> {
        self.at(i >> 2) >> (i << 3) & 255 // si sposta di quanto dicono i cinque bit bassi
    }
    /// In un colpo solo: dà il valore vecchio.
    pub fn atom<T: Word>(self, o: AtomOp, i: impl Arg<'a, u32>, v: impl Arg<'a, T>) -> V<'a, T> {
        let (a, v) = (self.addr(i), v.reg(self.w));
        self.w.op(|d| Op::Atom(o, d, self.m, a, v))
    }
    /// Se la parola vale `old` ci scrive `new`; dà il valore che c'era.
    pub fn cas(self, i: impl Arg<'a, u32>, old: impl Arg<'a, u32>, new: impl Arg<'a, u32>) -> V<'a, u32> {
        let (a, old, new) = (self.addr(i), old.reg(self.w), new.reg(self.w));
        self.w.op(|d| Op::Cas(d, self.m, a, old, new))
    }
}

macro_rules! ops {
    ($($tr:ident $f:ident $of:ident $by:ty, $k:expr;)*) => { $(
        impl<'a, T: $of, A: Arg<'a, $by>> $tr<A> for V<'a, T> {
            type Output = V<'a, T>;
            fn $f(self, b: A) -> V<'a, T> {
                let b = b.reg(self.w);
                self.w.op(|d| Op::Bin($k, d, self.r, b))
            }
        }
    )* };
}
ops! {
    Add add Num T, T::ADD;
    Sub sub Num T, T::SUB;
    Mul mul Num T, T::MUL;
    Div div Num T, T::DIV;
    Rem rem Int T, T::REM;
    BitAnd bitand Bits T, BinOp::And;
    BitOr bitor Bits T, BinOp::Or;
    BitXor bitxor Bits T, BinOp::Xor;
    Shl shl Int u32, BinOp::Shl;
    Shr shr Int u32, T::SHR;
}
/// Il numero di Rust a sinistra: `256 - t`.
macro_rules! left {
    ($($t:ty)*) => { $(
        left! { $t: Add add; Sub sub; Mul mul; Div div; }
    )* };
    ($t:ty: $($tr:ident $f:ident;)*) => { $(
        impl<'a> $tr<V<'a, $t>> for $t {
            type Output = V<'a, $t>;
            fn $f(self, b: V<'a, $t>) -> V<'a, $t> {
                b.w.k(self).$f(b)
            }
        }
    )* };
}
left! { u32 i32 f32 }

impl<'a, T: Bits> Not for V<'a, T> {
    type Output = V<'a, T>;
    fn not(self) -> V<'a, T> {
        self.w.un(UnOp::Not, self.r)
    }
}
impl<'a> Neg for V<'a, f32> {
    type Output = V<'a, f32>;
    fn neg(self) -> V<'a, f32> {
        self.w.un(UnOp::FNeg, self.r)
    }
}
impl<'a> Neg for V<'a, i32> {
    type Output = V<'a, i32>;
    fn neg(self) -> V<'a, i32> {
        0 - self
    }
}

#[allow(clippy::should_implement_trait)] // danno un `V<bool>`, non un `bool`
impl<'a, T: Word> V<'a, T> {
    pub fn eq(self, b: impl Arg<'a, T>) -> V<'a, bool> {
        self.w.bin(T::EQ, self, b)
    }
    pub fn ne(self, b: impl Arg<'a, T>) -> V<'a, bool> {
        self.w.bin(T::NE, self, b)
    }
    /// È proprio lo stesso registro?
    pub fn same(self, b: Self) -> bool {
        self.r == b.r
    }
    /// Il numero del registro.
    pub fn id(self) -> u32 {
        self.r.0
    }
}
#[allow(clippy::should_implement_trait)]
impl<'a, T: Num> V<'a, T> {
    pub fn lt(self, b: impl Arg<'a, T>) -> V<'a, bool> {
        self.w.bin(T::LT, self, b)
    }
    pub fn ge(self, b: impl Arg<'a, T>) -> V<'a, bool> {
        self.w.bin(T::GE, self, b)
    }
    pub fn gt(self, b: impl Arg<'a, T>) -> V<'a, bool> {
        self.w.bin(T::LT, b, self)
    }
    pub fn le(self, b: impl Arg<'a, T>) -> V<'a, bool> {
        self.w.bin(T::GE, b, self)
    }
    pub fn min(self, b: impl Arg<'a, T>) -> V<'a, T> {
        self.w.bin(T::MIN, self, b)
    }
    pub fn max(self, b: impl Arg<'a, T>) -> V<'a, T> {
        self.w.bin(T::MAX, self, b)
    }
    pub fn clamp(self, a: impl Arg<'a, T>, b: impl Arg<'a, T>) -> V<'a, T> {
        self.max(a).min(b)
    }
    /// self × b + c; coi float arrotonda una o due volte, decide la scheda.
    pub fn mad(self, b: impl Arg<'a, T>, c: impl Arg<'a, T>) -> V<'a, T> {
        let (b, c) = (b.reg(self.w), c.reg(self.w));
        self.w.op(|d| Op::Tri(T::MAD, d, self.r, b, c))
    }
    /// Gli stessi 32 bit letti come un altro tipo.
    pub fn bits<U: Num>(self) -> V<'a, U> {
        V { w: self.w, r: self.r, t: PhantomData }
    }
}
impl<'a, T: Int> V<'a, T> {
    /// Metà alta del prodotto a 64 bit.
    pub fn mul_hi(self, b: impl Arg<'a, T>) -> V<'a, T> {
        self.w.bin(T::HIGH, self, b)
    }
}
impl<'a> V<'a, bool> {
    /// Tutti i bit accesi se è vero, spenti se è falso, e ritorno.
    pub fn mask(self) -> V<'a, u32> {
        V { w: self.w, r: self.r, t: PhantomData }
    }
    pub fn from_mask(m: V<'a, u32>) -> Self {
        V { w: m.w, r: m.r, t: PhantomData }
    }
    /// Vero? `a` : `b`; conta tutti e due.
    pub fn sel<T: Word>(self, a: impl Arg<'a, T>, b: impl Arg<'a, T>) -> V<'a, T> {
        let (a, b) = (a.reg(self.w), b.reg(self.w));
        self.w.op(|d| Op::Tri(TriOp::Sel, d, self.r, a, b))
    }
}

/// Funzioni di un valore solo: `nome = operazione -> tipo che ne esce`.
macro_rules! funs {
    ($($t:ty { $($f:ident = $op:ident -> $u:ty;)* })*) => { $(impl<'a> V<'a, $t> {
        $(pub fn $f(self) -> V<'a, $u> {
            self.w.un(UnOp::$op, self.r)
        })*
    })* };
}
funs! {
    f32 {
        abs = FAbs -> f32; floor = FFloor -> f32; ceil = FCeil -> f32; trunc = FTrunc -> f32; round = FRound -> f32;
        sqrt = FSqrt -> f32; rcp = FRcp -> f32; rsq = FRsq -> f32; exp2 = FExp2 -> f32; log2 = FLog2 -> f32;
        sin = FSin -> f32; cos = FCos -> f32; i = FToI -> i32; u = FToU -> u32; half = FToH -> u32;
    }
    u32 {
        ones = Ones -> u32; msb = Msb -> u32; lsb = Lsb -> u32; rev = Rev -> u32;
        f = UToF -> f32; i = Mov -> i32; unhalf = HToF -> f32;
    }
    i32 { f = IToF -> f32; u = Mov -> u32; }
}
impl<'a> V<'a, i32> {
    pub fn abs(self) -> V<'a, i32> {
        self.max(-self)
    }
}
impl<'a> V<'a, u32> {
    /// Radice intera (`math::isqrt`).
    pub fn isqrt(self) -> V<'a, u32> {
        V { r: math::isqrt(&mut { self.w }, self.r), ..self }
    }
}

impl math::Calc for &Writer {
    type V = R;
    fn k(&mut self, v: u32) -> R {
        Writer::k(self, v).r
    }
    fn un(&mut self, o: UnOp, a: R) -> R {
        Writer::un::<u32>(self, o, a).r
    }
    fn bin(&mut self, o: BinOp, a: R, b: R) -> R {
        self.op::<u32>(|d| Op::Bin(o, d, a, b)).r
    }
    fn tri(&mut self, o: TriOp, a: R, b: R, c: R) -> R {
        self.op::<u32>(|d| Op::Tri(o, d, a, b, c)).r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu;
    use alloc::vec;

    /// Lo stesso conto scritto due volte: coi numeri di Rust e coi valori della lingua.
    #[test]
    fn come_rust() {
        let p = Shader::write(16, |w| {
            let (out, inp, g) = (w.buf(0), w.buf(1), w.gid());
            let (x, y) = (inp.at(g * 2), inp.at(g * 2 + 1));
            let (i, j) = (x.i(), y.i());
            let (f, h) = (i.f() / 1024.0, j.f() * 0.25);
            let u = [(x ^ y) + (x & !y | 7) - (3 - y), x / y, x % y, (x << 3) >> (y & 7), x.mul_hi(y), x.mad(y, 5), x.min(y).max(9)];
            let s = [i / j, i % j, i >> 5, -i, j.abs(), i.min(j), i.clamp(-50, 90), i.mul_hi(j)];
            let r = [f + h, f - h, f * h, -f, f.floor(), h.abs().sqrt(), 2.0 - f, f.min(h)];
            let b = [x.lt(y), i.lt(j), f.lt(h), x.gt(y), i.le(j), f.ge(h), x.eq(y), i.ne(j), x.lt(9) | y.ge(9) & !i.gt(0)];
            let all = u.into_iter().chain(s.map(|v| v.u())).chain(r.map(|v| v.bits())).chain(b.map(|c| c.sel(1, 0)));
            all.chain([x.isqrt(), h.i().u(), x.ones() + y.msb()]).enumerate().for_each(|(k, v)| out.put(g * 40 + k as u32, v));
        });
        let mut input: Vec<u32> = (0..32u32).map(|i| i.wrapping_mul(0x9e37_79b9) >> (i % 23)).map(|v| v.max(1)).collect();
        let mut out = vec![0u32; 40 * 16];
        cpu::run_code(p.code().unwrap(), &[], &mut [&mut out, &mut input], 16).unwrap();
        for (g, o) in out.chunks(40).enumerate() {
            let (x, y) = (input[g * 2], input[g * 2 + 1]);
            let (i, j) = (x as i32, y as i32);
            let (f, h) = (i as f32 / 1024.0, j as f32 * 0.25);
            let high = |a: i64, b: i64| ((a * b) >> 32) as u32;
            let u = [(x ^ y).wrapping_add(x & !y | 7).wrapping_sub(3u32.wrapping_sub(y)), x / y, x % y, (x << 3) >> (y & 7), ((x as u64 * y as u64) >> 32) as u32, x.wrapping_mul(y).wrapping_add(5), x.min(y).max(9)];
            let s = [i / j, i % j, i >> 5, i.wrapping_neg(), j.wrapping_abs(), i.min(j), i.clamp(-50, 90), high(i as i64, j as i64) as i32];
            let r = [f + h, f - h, f * h, -f, f.floor(), h.abs().sqrt(), 2.0 - f, f.min(h)];
            let b = [x < y, i < j, f < h, x > y, i <= j, f >= h, x == y, i != j, x < 9 || y >= 9 && i <= 0];
            let want: Vec<u32> = u.into_iter().chain(s.map(|v| v as u32)).chain(r.map(f32::to_bits)).chain(b.map(u32::from)).chain([x.isqrt(), h as i32 as u32, x.count_ones() + y.ilog2()]).collect();
            assert_eq!(o[..want.len()], want[..], "filo {g}: {x} {y}");
        }
    }

    /// Rami, cicli, variabili, memoria del blocco: quante parole di ogni resto, e la somma dei dispari.
    #[test]
    fn rami_e_cicli() {
        let p = Shader::write(8, |w| {
            let (inp, out, [n]) = (w.buf(0), w.buf(1), w.params());
            let (count, sum) = (w.shared(4), w.shared(1));
            let l = w.lid();
            w.each(n, |i| {
                let v = inp.byte(i * 8 + l);
                count.atom(AtomOp::Add, v & 3, 1u32);
                w.next_if((v & 1).eq(0));
                sum.atom(AtomOp::Add, 0, v);
            });
            w.barrier();
            let steps = w.var(0u32);
            let left = w.var(sum.at(0));
            w.repeat(|| {
                w.stop_if(left.get().eq(0));
                left.set(left.get() >> 1);
                steps.set(steps.get() + 1);
            });
            w.when(l.lt(4), || out.put(l, count.at(l)));
            let v = w.either(l.eq(4), || sum.at(0), || steps.get());
            w.when(l.ge(4), || out.put(l, v));
        });
        let bytes: Vec<u8> = (0..40u32).map(|i| (i * 37 % 251) as u8).collect();
        let mut words: Vec<u32> = bytes.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        let mut out = vec![0u32; 8];
        cpu::run_code(p.code().unwrap(), &[5], &mut [&mut words, &mut out], 8).unwrap();
        let sum: u32 = bytes.iter().filter(|b| *b % 2 == 1).map(|&b| b as u32).sum();
        let count = |k| bytes.iter().filter(|b| *b % 4 == k).count() as u32;
        let steps = 32 - sum.leading_zeros();
        assert_eq!(out, [count(0), count(1), count(2), count(3), sum, steps, steps, steps]);
    }

    #[test]
    fn troppo_grande() {
        let p = Shader::write(64, |w| (0..REGS as u32 + 1).for_each(|i| w.buf(0).put(0, i)));
        assert!(matches!(p.code(), Err(Error::TooBig)));
        assert!(matches!(Shader::write(0, |_| ()).code(), Err(Error::TooBig)));
    }
}
