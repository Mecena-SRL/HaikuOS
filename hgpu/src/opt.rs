//! Ottimizzatore: riscrive un programma con meno operazioni e meno registri, stessi risultati.
//!
//! I registri scritti una volta sola non cambiano mai: su quelli lavorano costanti, semplificazioni
//! e valori già calcolati. Gli altri sono variabili e restano dove sono: finché nessuno ci riscrive
//! anche i conti su di loro valgono, e chi legge ciò che è appena stato scritto prende quello. Passi, in ordine:
//! 1. `rewrite` rifà il programma operazione per operazione: conta subito ciò che è costante,
//!    toglie i doppioni e i rami mai presi, cambia le divisioni per una costante in prodotti e
//!    scrive con altre operazioni ciò che la scheda non ha (`Target::native`);
//! 2. `sweep` butta ciò che nessuno legge, `hoist` porta fuori dai cicli ciò che non cambia;
//! 3. `assign` riusa i registri appena si liberano.

use crate::math::{self, Calc};
use crate::shape::{self, Same, Shape};
use crate::{BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, BUFS, R, REGS};
use alloc::collections::BTreeMap;
use alloc::{vec, vec::Vec};

/// Programma controllato che tiene da sé le sue operazioni.
#[derive(Clone, Debug)]
pub struct CodeBuf {
    ops: Vec<Op>,
    regs: u32,
    /// Registri da tenere davvero: quelli da qui in su sono i valori di `Target::imm`.
    pub temps: u32,
    block: u32,
    group: u32,
}

impl CodeBuf {
    pub fn code(&self) -> Code<'_> {
        Code { ops: &self.ops, regs: self.regs, block: self.block, group: self.group }
    }
}

/// Che cosa sa fare chi eseguirà il programma.
#[derive(Clone, Copy)]
pub struct Target {
    /// Operazione che ha: le altre si scrivono con quelle di base.
    pub native: fn(&Op) -> bool,
    /// Valori che stanno dentro le istruzioni e non occupano registri: di solito le costanti.
    pub imm: fn(&Op) -> bool,
    /// I fili non vanno a blocchi: blocco e posto nel blocco si ricavano dal numero del filo.
    pub flat: bool,
}

/// Per `Target::imm`: solo le costanti.
pub fn consts(o: &Op) -> bool {
    matches!(o, Op::Const(..))
}

pub fn tune(p: Code<'_>, t: Target) -> Result<CodeBuf, Error> {
    let mut ops = simplify(p, t)?;
    let a = assign(&ops, t.imm);
    ops.iter_mut().for_each(|o| o.map(|r| R(a.real[r.0 as usize])));
    Ok(CodeBuf { ops, regs: a.regs, temps: a.temps, block: p.block(), group: p.group() })
}

/// Il programma semplificato, con registri nuovi non ancora riusati.
pub(crate) fn simplify(p: Code<'_>, t: Target) -> Result<Vec<Op>, Error> {
    let mut ops = rewrite(p.ops(), p.block(), t)?;
    sweep(&mut ops);
    hoist(&mut ops);
    ops = rewrite(&ops, p.block(), t)?;
    sweep(&mut ops);
    merge_moves(&mut ops);
    Ok(ops)
}

/// Quante volte è scritto ogni registro (fino a 2).
pub(crate) fn writes(ops: &[Op]) -> Vec<u8> {
    let mut n = vec![0u8; count(ops)];
    for d in ops.iter().filter_map(|o| o.dst()) {
        n[d.0 as usize] = (n[d.0 as usize] + 1).min(2);
    }
    n
}

/// Quanti registri nomina il programma.
fn count(ops: &[Op]) -> usize {
    ops.iter().flat_map(|o| o.dst().into_iter().chain(o.src())).map(|r| r.0 as usize + 1).max().unwrap_or(0)
}

/// Stesso valore ogni volta, senza toccare niente.
pub(crate) fn pure(o: &Op) -> bool {
    matches!(o, Op::Const(..) | Op::Param(..) | Op::Sys(..) | Op::Un(..) | Op::Bin(..) | Op::Tri(..))
}

type Key = (u32, [u32; 3]);

struct Pass {
    t: Target,
    block: u32,
    ops: Vec<Op>,
    /// Come è nato ogni registro che non cambia; `None` per le variabili.
    defs: Vec<Option<Op>>,
    /// Il nome di ogni registro nelle chiavi: una variabile ne prende uno nuovo ogni volta che può cambiare.
    name: Vec<u32>,
    names: u32,
    /// Che cosa si sa del valore di ogni registro.
    shape: Vec<Shape>,
    /// Valori già calcolati, e quelli da dimenticare quando il ramo si chiude.
    seen: BTreeMap<Key, R>,
    undo: Vec<Key>,
    /// Dove si è scritto in ogni variabile che da allora nessuno ha letto: se ci si riscrive, quella copia non serviva.
    idle: BTreeMap<u32, usize>,
    /// Buffer che il programma non scrive: leggerli è come contare.
    fixed: [bool; BUFS],
}

impl Pass {
    fn key(&self, o: &Op) -> Key {
        let n = |r: R| self.name[r.0 as usize];
        match *o {
            Op::Const(_, v) => (0, [v, 0, 0]),
            Op::Param(_, i) => (1, [i as u32, 0, 0]),
            Op::Sys(_, s) => (2, [s as u32, 0, 0]),
            Op::Un(o, _, a) => (3, [o as u32, n(a), 0]),
            Op::Bin(o, _, a, b) => (4, [o as u32, n(a), n(b)]),
            Op::Tri(o, _, a, b, c) => (5 + o as u32, [n(a), n(b), n(c)]),
            Op::Load(_, Mem::Buf(b), a) => (9, [b as u32, n(a), 0]),
            _ => (!0, [0; 3]),
        }
    }

    /// Aggiunge un'operazione pura, o ritrova il registro che ha già il suo valore.
    fn put(&mut self, f: impl FnOnce(R) -> Op) -> R {
        let r = R(self.defs.len() as u32);
        let op = f(r);
        let k = self.key(&op);
        if let Some(&r) = self.seen.get(&k) {
            return r;
        }
        self.push(op);
        self.born(Some(op));
        self.learn(k, r);
        r
    }
    fn push(&mut self, op: Op) {
        if matches!(op, Op::If(_) | Op::Else | Op::EndIf | Op::Loop | Op::EndLoop | Op::BreakIf(_) | Op::NextIf(_)) {
            self.idle.clear(); // da qui in poi non tutti i fili fanno le stesse cose
        }
        op.src().for_each(|r| _ = self.idle.remove(&r.0));
        self.ops.push(op);
    }
    fn learn(&mut self, k: Key, r: R) {
        self.seen.insert(k, r);
        self.undo.push(k);
    }

    /// Una variabile può essere cambiata: ciò che si è contato su di lei non vale più.
    fn renew(&mut self, v: R) {
        self.names += 1;
        self.name[v.0 as usize] = !self.names;
    }
    /// Il registro che non cambia con lo stesso valore, se una variabile adesso ne ha uno.
    fn now(&self, r: R) -> R {
        match self.defs.get(r.0 as usize) {
            Some(None) => self.seen.get(&self.key(&Op::Un(U::Mov, r, r))).copied().unwrap_or(r),
            _ => r,
        }
    }

    /// Registro nuovo: il risultato di `op`, o una variabile.
    fn born(&mut self, op: Option<Op>) {
        let s = op.map_or(Shape::any(Same::No), |o| shape::value(&o, self.block, |r| self.shape[r.0 as usize], |r| self.defs[r.0 as usize]));
        self.shape.push(s);
        self.name.push(self.defs.len() as u32);
        self.defs.push(op);
    }

    /// Un valore che la scheda dà al filo, o il conto che lo ricava dal numero del filo.
    fn sys(&mut self, s: Sys) -> R {
        if !self.t.flat || s == Sys::Gid {
            return self.put(|d| Op::Sys(d, s));
        }
        let g = self.put(|d| Op::Sys(d, Sys::Gid));
        self.bk(if s == Sys::Lid { B::Rem } else { B::Div }, g, self.block)
    }

    fn top(&self, r: R) -> u32 {
        self.shape[r.0 as usize].top
    }

    fn def(&self, r: R) -> Option<Op> {
        self.defs[r.0 as usize]
    }
    fn val(&self, r: R) -> Option<u32> {
        match self.def(r) {
            Some(Op::Const(_, v)) => Some(v),
            _ => None,
        }
    }
    /// `x` se `r` è `x op costante`.
    fn with_k(&self, r: R, o: B) -> Option<(R, u32)> {
        match self.def(r) {
            Some(Op::Bin(p, _, x, k)) if p == o && self.def(x).is_some() => Some((x, self.val(k)?)),
            _ => None,
        }
    }

    /// x / d senza segno, d ≥ 3 e non potenza di due: prodotto alto e scorrimento (Granlund e
    /// Montgomery, "Division by invariant integers using multiplication").
    fn div_k(&mut self, x: R, d: u32) -> R {
        if d > 1 << 31 {
            let q = self.bk(B::Ge, x, d);
            return self.bk(B::And, q, 1);
        }
        let l = 32 - (d - 1).leading_zeros();
        let up = |s: u32| ((1u64 << (32 + s)) - 1) / d as u64 + 1;
        // Il più piccolo scorrimento che dà il quoziente giusto per ogni x a 32 bit.
        let s = (0..l).find(|&s| up(s) * d as u64 - (1 << (32 + s)) <= 1 << s && up(s) >> 32 == 0);
        match s {
            Some(s) => {
                let q = self.bk(B::MulHi, x, up(s) as u32);
                self.bk(B::Shr, q, s)
            }
            // La costante ha 33 bit: il bit in più si somma a parte.
            None => {
                let q = self.bk(B::MulHi, x, up(l) as u32);
                let t = self.bin(B::Sub, x, q);
                let t = self.bk(B::Shr, t, 1);
                let t = self.bin(B::Add, t, q);
                self.bk(B::Shr, t, l - 1)
            }
        }
    }

    /// x / d con segno, |d| ≥ 2.
    fn idiv_k(&mut self, x: R, d: i32) -> R {
        let a = d.unsigned_abs();
        let sign = self.bk(B::Sar, x, 31);
        let l = 32 - (a - 1).leading_zeros();
        let q = if a.is_power_of_two() {
            let t = self.bk(B::Shr, sign, 32 - l);
            let t = self.bin(B::Add, x, t);
            self.bk(B::Sar, t, l)
        } else {
            let m = ((1u64 << (31 + l)) / a as u64 + 1) as u32;
            let q = self.bk(B::IMulHi, x, m);
            let q = self.bin(B::Add, x, q);
            let q = self.bk(B::Sar, q, l - 1);
            self.bin(B::Sub, q, sign)
        };
        if d < 0 {
            let z = self.k(0);
            return self.bin(B::Sub, z, q);
        }
        q
    }

    /// Resto dal quoziente; con divisore zero è `!0`, come il quoziente.
    fn rem(&mut self, div: B, a: R, b: R) -> R {
        let q = self.bin(div, a, b);
        let m = self.bin(B::Mul, q, b);
        let r = self.bin(B::Sub, a, m);
        if self.val(b).is_some_and(|b| b != 0) {
            return r;
        }
        let zero = self.bk(B::Eq, b, 0);
        self.sel(zero, q, r)
    }

    /// Un'operazione scritta con quelle di base, se la scheda non l'ha.
    fn expand(&mut self, o: U, a: R) -> R {
        match o {
            U::FTrunc => math::trunc_int(self, a),
            U::FFloor => math::floor(self, a),
            U::FCeil => math::ceil(self, a),
            U::FRound => math::round(self, a),
            U::FRcp => {
                let one = self.kf(1.0);
                self.bin(B::FDiv, one, a)
            }
            U::FRsq => {
                let s = self.un(U::FSqrt, a);
                self.un(U::FRcp, s)
            }
            U::FExp2 => math::exp2(self, a),
            U::FLog2 => math::log2(self, a),
            U::FSin => math::sin(self, a),
            U::FCos => math::cos(self, a),
            U::FToH => math::to_half(self, a),
            U::HToF => math::from_half(self, a),
            U::FNeg => self.bk(B::Xor, a, math::SIGN),
            U::FAbs => self.bk(B::And, a, !math::SIGN),
            U::UToF if self.top(a) < math::SIGN => self.un(U::IToF, a),
            U::UToF => math::utof(self, a),
            U::FToU if self.shape[a.0 as usize].real.hi < 2_147_483_648.0 => {
                let low = self.bf(B::FMax, a, 0.0);
                self.un(U::FToI, low)
            }
            U::FToU => math::ftou(self, a),
            U::Ones => math::ones(self, a),
            U::Msb => math::msb(self, a),
            U::Lsb => math::lsb(self, a),
            U::Rev => math::rev(self, a),
            _ => self.put(|d| Op::Un(o, d, a)),
        }
    }
}

impl Calc for Pass {
    type V = R;

    fn k(&mut self, v: u32) -> R {
        self.put(|d| Op::Const(d, v))
    }

    fn un(&mut self, o: U, a: R) -> R {
        if let Some(v) = self.val(a) {
            return self.k(o.eval(v));
        }
        let fixed = |s: &Self, x: R| s.def(x).is_some();
        match (o, self.def(a)) {
            (U::Mov, Some(_)) => return a,
            (U::Not, Some(Op::Un(U::Not, _, x))) | (U::FNeg, Some(Op::Un(U::FNeg, _, x))) if fixed(self, x) => return x,
            (U::FAbs, Some(Op::Un(U::FNeg | U::FAbs, _, x))) if fixed(self, x) => return self.un(U::FAbs, x),
            (U::Not, Some(Op::Bin(c, _, x, y))) if fixed(self, x) && fixed(self, y) => {
                let c = match c {
                    B::Eq => B::Ne,
                    B::Ne => B::Eq,
                    B::Lt => B::Ge,
                    B::Ge => B::Lt,
                    B::ILt => B::IGe,
                    B::IGe => B::ILt,
                    B::FEq => B::FNe,
                    B::FNe => B::FEq,
                    _ => return self.put(|d| Op::Un(o, d, a)),
                };
                return self.bin(c, x, y);
            }
            _ => {}
        }
        if (self.t.native)(&Op::Un(o, a, a)) {
            self.put(|d| Op::Un(o, d, a))
        } else {
            self.expand(o, a)
        }
    }

    fn bin(&mut self, o: B, mut a: R, mut b: R) -> R {
        use B::*;
        if let (Some(x), Some(y)) = (self.val(a), self.val(b)) {
            return self.k(o.eval(x, y));
        }
        let swap = matches!(o, Add | Mul | MulHi | IMulHi | And | Or | Xor | Eq | Ne | Min | Max | IMin | IMax | FAdd | FMul | FEq | FNe);
        if swap && (self.val(a).is_some() || self.val(b).is_none() && a.0 > b.0) {
            (a, b) = (b, a);
        }
        if a == b && self.def(a).is_some() {
            match o {
                Sub | Xor | Ne | Lt | ILt => return self.k(0),
                Eq | Ge | IGe => return self.k(!0),
                And | Or | Min | Max | IMin | IMax => return a,
                _ => {}
            }
        }
        // A volte basta sapere fra quali numeri stanno.
        let [x, y] = [a, b].map(|r| self.shape[r.0 as usize].real);
        if let Some(sure) = x.compare(o, y) {
            return self.k(if sure { !0 } else { 0 });
        }
        if o == FMax && x.wins(y) || o == FMin && x.loses(y) {
            return self.un(U::Mov, a);
        }
        // Una variabile che esce così com'è va copiata: può cambiare prima di essere letta.
        if let Some(k) = self.val(b) {
            let one = 1f32.to_bits();
            let same = match o {
                Add | Sub | Or | Xor | Max => k == 0,
                Shl | Shr | Sar => k & 31 == 0,
                Mul | Div => k == 1,
                And => k == !0,
                Min => self.top(a) <= k,
                FAdd => k == math::SIGN || k == 0 && x.plain(),
                FSub => k == 0,
                FMul | FDiv => k == one,
                _ => false,
            };
            if same {
                return self.un(U::Mov, a);
            }
            match o {
                Mul | And | MulHi | IMulHi | Min | Lt if k == 0 => return self.k(0),
                Or | Max if k == !0 => return self.k(!0),
                FMul if k << 1 == 0 && x.plain() && x.finite() => return self.k(k ^ x.lo.to_bits() & math::SIGN),
                Ge if k == 0 => return self.k(!0),
                Div | IDiv | Rem | IRem if k == 0 => return self.k(!0),
                Xor if k == !0 => return self.un(U::Not, a),
                Sub => return self.bk(Add, a, k.wrapping_neg()),
                Mul if k.is_power_of_two() => return self.bk(Shl, a, k.trailing_zeros()),
                Div if k.is_power_of_two() => return self.bk(Shr, a, k.trailing_zeros()),
                Rem if k.is_power_of_two() => return self.bk(And, a, k - 1),
                Div => return self.div_k(a, k),
                IDiv if k == 1 => return self.un(U::Mov, a),
                IDiv if k == !0 => {
                    let z = self.k(0);
                    return self.bin(Sub, z, a);
                }
                IDiv => return self.idiv_k(a, k as i32),
                Rem | IRem => return self.rem(if o == Rem { Div } else { IDiv }, a, b),
                // Due costanti di fila diventano una.
                Add | And | Or | Xor => {
                    if let Some((x, j)) = self.with_k(a, o) {
                        return self.bk(o, x, o.eval(j, k));
                    }
                    let s = self.shape[a.0 as usize];
                    let could = !0u32 >> s.top.leading_zeros().min(31) & !0 << s.zeros.min(31);
                    if o == And && could & !k == 0 {
                        return self.un(U::Mov, a); // la maschera non toglie niente
                    }
                }
                Shl | Shr | Sar if k > 31 => return self.bk(o, a, k & 31),
                Shl | Shr => {
                    if let Some((x, j)) = self.with_k(a, o) {
                        let s = (j & 31) + (k & 31);
                        return if s < 32 { self.bk(o, x, s) } else { self.k(0) };
                    }
                    if let (Shl, Some((x, j))) = (o, self.with_k(a, Shr)) {
                        if j == k {
                            return self.bk(And, x, !0 << k);
                        }
                    }
                    // La somma per ultima: chi legge più parole di fila sposta la prima una volta sola.
                    if let (Shl, Some((x, j))) = (o, self.with_k(a, Add)) {
                        let x = self.bk(Shl, x, k);
                        return self.bk(Add, x, j << k);
                    }
                }
                FDiv if f32::from_bits(k).is_normal() && k & 0x7f_ffff == 0 && (1.0 / f32::from_bits(k)).is_normal() => {
                    return self.bf(FMul, a, 1.0 / f32::from_bits(k));
                }
                Ne if k == 0 => {
                    if let Some(Op::Bin(Eq | Ne | Lt | Ge | ILt | IGe | FEq | FNe | FLt | FGe, ..)) = self.def(a) {
                        return a; // è già un vero o falso
                    }
                }
                _ => {}
            }
        }
        if (self.t.native)(&Op::Bin(o, a, a, b)) {
            return self.put(|d| Op::Bin(o, d, a, b));
        }
        match o {
            Rem => self.rem(Div, a, b),
            IRem => self.rem(IDiv, a, b),
            IDiv => math::idiv(self, a, b),
            IMulHi => math::imul_hi(self, a, b),
            Min | Max | IMin | IMax => {
                let less = self.bin(if matches!(o, Min | Max) { Lt } else { ILt }, a, b);
                if matches!(o, Min | IMin) { self.sel(less, a, b) } else { self.sel(less, b, a) }
            }
            _ => self.put(|d| Op::Bin(o, d, a, b)),
        }
    }

    fn tri(&mut self, o: T, a: R, b: R, c: R) -> R {
        // Dove non si fa in un colpo solo sono due conti, anche fra costanti.
        if o == T::FMad && !(self.t.native)(&Op::Tri(o, a, a, b, c)) {
            let m = self.bin(B::FMul, a, b);
            return self.bin(B::FAdd, m, c);
        }
        let (x, y, z) = (self.val(a), self.val(b), self.val(c));
        if let (Some(x), Some(y), Some(z)) = (x, y, z) {
            return self.k(o.eval(x, y, z));
        }
        let one = Some(1f32.to_bits());
        let real = |r: &R| self.shape[r.0 as usize].real;
        match o {
            T::FMad if x == one || y == one => self.bin(B::FAdd, if x == one { b } else { a }, c),
            T::FMad if z == Some(math::SIGN) => self.bin(B::FMul, a, b),
            // Un numero per zero fa zero: resta ciò che si somma.
            T::FMad if [(x, b), (y, a)].iter().any(|(k, o)| k.is_some_and(|k| k << 1 == 0) && !real(o).nan && real(o).finite()) && real(&c).plain() => self.un(U::Mov, c),
            // Con una costante o senza l'istruzione conviene spezzarla.
            T::Mad if x.is_some() && y.is_some() || z == Some(0) || [x, y].iter().flatten().any(|k| *k < 2 || k.is_power_of_two()) || !(self.t.native)(&Op::Tri(o, a, a, b, c)) => {
                let m = self.bin(B::Mul, a, b);
                self.bin(B::Add, m, c)
            }
            T::Sel if x.is_some() => self.un(U::Mov, if x == Some(0) { c } else { b }),
            T::Sel if b == c => self.un(U::Mov, b),
            _ => self.put(|d| Op::Tri(o, d, a, b, c)),
        }
    }
}

fn rewrite(src: &[Op], block: u32, t: Target) -> Result<Vec<Op>, Error> {
    let writes = writes(src);
    let regs = writes.len();
    let fixed = core::array::from_fn(|b| !src.iter().any(|o| o.mem() == Some(Mem::Buf(b as u8)) && !matches!(o, Op::Load(..))));
    let mut p = Pass { t, block, shape: Vec::new(), ops: Vec::new(), defs: Vec::new(), name: Vec::new(), names: 0, seen: BTreeMap::new(), undo: Vec::new(), idle: BTreeMap::new(), fixed };
    let mut map = vec![R(0); regs];
    let mut born = vec![false; regs];
    // Una variabile in cui si scrive sempre la stessa costante è quella costante.
    let mut known: Vec<Option<u32>> = vec![None; regs];
    let mut only: BTreeMap<usize, Option<u32>> = BTreeMap::new();
    for op in src {
        let v = match *op {
            Op::Const(_, v) => Some(v),
            Op::Un(U::Mov, _, a) => known[a.0 as usize],
            _ => None,
        };
        match op.dst().map(|d| d.0 as usize) {
            Some(d) if writes[d] == 1 => known[d] = v,
            Some(d) => _ = only.entry(d).and_modify(|o| *o = o.filter(|o| v == Some(*o))).or_insert(v),
            None => {}
        }
    }
    only.retain(|_, v| v.is_some());
    for (&d, v) in &only {
        map[d] = p.k(v.unwrap_or(0));
    }
    // Rami aperti: quanti valori dimenticare alla chiusura, o `None` se la condizione è nota e il
    // ramo è sparito. `skip` > 0: dentro un ramo che non si esegue mai.
    let mut open: Vec<Option<usize>> = Vec::new();
    let mut skip = 0usize;
    for (i, op) in src.iter().enumerate() {
        // Un'operazione può diventarne tante: chi ne scrive troppe non si prende tutta la memoria.
        if p.defs.len() > 2 * REGS {
            return Err(Error::TooBig);
        }
        if skip > 0 {
            match op {
                Op::If(_) | Op::Loop => skip += 1,
                Op::Else if skip == 1 => skip = 0,
                Op::EndIf | Op::EndLoop => {
                    skip -= 1;
                    if skip == 0 {
                        open.pop();
                    }
                }
                _ => {}
            }
            continue;
        }
        let close = |p: &mut Pass, n: usize| p.undo.drain(n..).for_each(|k| { p.seen.remove(&k); });
        let dst = op.dst().map(|d| d.0 as usize);
        let mut op = *op;
        op.map(|r| p.now(map[r.0 as usize]));
        let r = match op {
            Op::Const(_, v) => p.k(v),
            Op::Param(_, i) => p.put(|d| Op::Param(d, i)),
            Op::Sys(_, s) => p.sys(s),
            Op::Un(o, _, a) => p.un(o, a),
            Op::Bin(o, _, a, b) => p.bin(o, a, b),
            Op::Tri(o, _, a, b, c) => p.tri(o, a, b, c),
            Op::Load(_, Mem::Buf(b), a) if p.fixed[b as usize] => p.put(|d| Op::Load(d, Mem::Buf(b), a)),
            Op::Load(..) | Op::Atom(..) | Op::Cas(..) => {
                let d = R(p.defs.len() as u32);
                op.set_dst(d);
                p.push(op);
                p.born(Some(op));
                d
            }
            Op::Store(..) | Op::Barrier => {
                p.push(op);
                continue;
            }
            Op::If(c) => {
                match p.val(c) {
                    None => {
                        p.push(op);
                        open.push(Some(p.undo.len()));
                    }
                    Some(v) => {
                        open.push(None);
                        skip = (v == 0) as usize;
                    }
                }
                continue;
            }
            Op::Else => {
                match open.last() {
                    Some(&Some(n)) => {
                        close(&mut p, n);
                        p.push(op);
                    }
                    _ => skip = 1,
                }
                continue;
            }
            Op::Loop => {
                p.push(op);
                open.push(Some(p.undo.len()));
                // Dal secondo giro in poi ciò che il ciclo scrive è già cambiato.
                let mut depth = 0;
                for o in &src[i..] {
                    depth += matches!(o, Op::Loop) as u32;
                    depth -= matches!(o, Op::EndLoop) as u32;
                    if depth == 0 {
                        break;
                    }
                    if let Some(d) = o.dst().map(|d| d.0 as usize).filter(|&d| born[d]) {
                        p.renew(map[d]);
                    }
                }
                continue;
            }
            Op::EndIf | Op::EndLoop => {
                if let Some(Some(n)) = open.pop() {
                    close(&mut p, n);
                    p.push(op);
                }
                continue;
            }
            Op::BreakIf(c) | Op::NextIf(c) => {
                if p.val(c) != Some(0) {
                    p.push(op);
                }
                continue;
            }
        };
        let Some(d) = dst else { continue };
        if only.contains_key(&d) {
            continue;
        }
        if writes[d] == 1 {
            map[d] = r;
            continue;
        }
        if !born[d] {
            born[d] = true;
            map[d] = R(p.defs.len() as u32);
            p.born(None);
        }
        let v = map[d];
        if p.now(v) != r {
            if let Some(i) = p.idle.insert(v.0, p.ops.len()) {
                p.ops[i] = Op::Un(U::Mov, v, v);
            }
            p.ops.push(Op::Un(U::Mov, v, r));
            p.renew(v);
            if p.def(r).is_some() {
                p.learn(p.key(&Op::Un(U::Mov, v, v)), r);
            }
        }
    }
    p.ops.retain(|o| !matches!(o, Op::Un(U::Mov, a, b) if a == b));
    Ok(p.ops)
}

/// Toglie ciò che non arriva a una scrittura in memoria o a una condizione, e i rami vuoti.
fn sweep(ops: &mut Vec<Op>) {
    loop {
        let mut need = vec![false; count(ops)];
        let kept = |o: &Op, need: &[bool]| o.dst().is_none_or(|d| need[d.0 as usize]) || matches!(o, Op::Atom(..) | Op::Cas(..));
        // All'indietro; un ciclo può leggere in cima ciò che scrive in fondo, quindi si ripete.
        let mut more = true;
        while core::mem::take(&mut more) {
            for op in ops.iter().rev() {
                if kept(op, &need) {
                    op.src().for_each(|r| more |= !core::mem::replace(&mut need[r.0 as usize], true));
                }
            }
        }
        let before = ops.len();
        let mut out: Vec<Op> = Vec::with_capacity(before);
        for op in ops.drain(..).filter(|o| kept(o, &need)) {
            if op == Op::EndIf {
                out.pop_if(|o| *o == Op::Else);
                if out.pop_if(|o| matches!(o, Op::If(_))).is_some() {
                    continue;
                }
            }
            out.push(op);
        }
        *ops = out;
        if ops.len() == before {
            return; // senza rami vuoti da togliere, nessuna condizione è rimasta senza scopo
        }
    }
}

/// Porta prima del ciclo le operazioni pure i cui operandi nascono fuori.
fn hoist(ops: &mut Vec<Op>) {
    let n = writes(ops);
    let mut out: Vec<Op> = Vec::with_capacity(ops.len());
    let mut open: Vec<usize> = Vec::new();
    for op in ops.drain(..) {
        out.push(op);
        match op {
            Op::Loop | Op::If(_) => open.push(out.len() - 1),
            Op::EndIf => {
                open.pop();
            }
            Op::EndLoop => {
                let body = out.split_off(open.pop().unwrap_or(0));
                let mut inside = vec![false; n.len()];
                body.iter().filter_map(|o| o.dst()).for_each(|d| inside[d.0 as usize] = true);
                let mut depth = 0;
                let mut rest = Vec::with_capacity(body.len());
                for op in body {
                    match op {
                        Op::Loop | Op::If(_) => depth += 1,
                        Op::EndLoop | Op::EndIf => depth -= 1,
                        _ => {}
                    }
                    // Dentro un «se» solo ciò che non costa niente.
                    let cheap = matches!(op, Op::Const(..) | Op::Param(..) | Op::Sys(..));
                    match op.dst() {
                        Some(d) if pure(&op) && n[d.0 as usize] == 1 && (depth == 1 || cheap) && op.src().all(|r| !inside[r.0 as usize]) => {
                            inside[d.0 as usize] = false;
                            out.push(op);
                        }
                        _ => rest.push(op),
                    }
                }
                out.extend(rest);
            }
            _ => {}
        }
    }
    *ops = out;
}

/// `t = a + b; v = t` diventa `v = a + b`, se `t` serve solo lì e nel mezzo nessuno tocca `v`.
fn merge_moves(ops: &mut Vec<Op>) {
    let writes = writes(ops);
    let mut reads = vec![0u32; writes.len()];
    ops.iter().flat_map(|o| o.src()).for_each(|r| reads[r.0 as usize] += 1);
    for i in 0..ops.len() {
        let Op::Un(U::Mov, v, t) = ops[i] else { continue };
        if writes[t.0 as usize] != 1 || reads[t.0 as usize] != 1 {
            continue;
        }
        for k in (0..i).rev() {
            let o = &mut ops[k];
            if o.dst() == Some(t) {
                o.set_dst(v);
                ops[i] = Op::Un(U::Mov, v, v);
                break;
            }
            if o.dst() == Some(v) || o.src().any(|r| r == v) || o.dst().is_none() && !matches!(o, Op::Store(..)) {
                break;
            }
        }
    }
    let before = ops.len();
    ops.retain(|o| !matches!(o, Op::Un(U::Mov, a, b) if a == b));
    if ops.len() < before {
        sweep(ops); // una copia può essere stata sola nel suo ramo
    }
}

/// Registro vero di ogni registro, quanti sono, e quanti senza le costanti.
pub(crate) struct Assigned {
    pub real: Vec<u32>,
    pub regs: u32,
    pub temps: u32,
}

/// Da quale a quale operazione vive ogni registro; `(usize::MAX, 0)` per quelli mai nominati. Un valore nato prima di un ciclo e
/// letto dentro serve fino alla fine del ciclo. `before`: è nato prima della prima operazione.
pub(crate) fn lives(ops: &[Op], n: usize, before: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut life = vec![(usize::MAX, 0); n];
    let mut loops: Vec<(usize, usize)> = Vec::new();
    let mut open = Vec::new();
    // Le operazioni si contano da uno: lo zero è prima di tutte.
    for (i, op) in (1..).zip(ops) {
        for r in op.src().chain(op.dst()).map(|r| r.0 as usize) {
            life[r] = (if before(r) { 0 } else { life[r].0.min(i) }, i);
        }
        match op {
            Op::Loop => open.push(i),
            Op::EndLoop => loops.push((open.pop().unwrap_or(0), i)), // prima i cicli interni
            _ => {}
        }
    }
    for (from, to) in &mut life {
        for &(s, e) in loops.iter().filter(|_| *from != usize::MAX) {
            if *from < s && *to > s {
                *to = e.max(*to);
            }
        }
    }
    life
}

/// Un posto a ognuno di `order`, che va dal primo a nascere all'ultimo: torna libero dopo l'ultima lettura. Dà quanti ne servono.
pub(crate) fn places(order: &[usize], life: &[(usize, usize)], real: &mut [u32]) -> u32 {
    let mut free: Vec<u32> = Vec::new(); // liberi, il più piccolo in fondo
    let mut ends: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    let mut top = 0u32;
    for &r in order {
        let (from, to) = life[r];
        // Chi finisce dove questo comincia gli lascia il posto: si legge prima di scrivere.
        while let Some(e) = ends.first_entry().filter(|e| *e.key() <= from) {
            free.extend(e.remove());
        }
        free.sort_by(|a, b| b.cmp(a));
        real[r] = free.pop().unwrap_or_else(|| {
            top += 1;
            top - 1
        });
        // Una scrittura mai letta tiene il registro per la sua operazione.
        ends.entry(to.max(from + (to == from) as usize)).or_default().push(real[r]);
    }
    top
}

/// Registri veri: le costanti stanno in fondo.
pub(crate) fn assign(ops: &[Op], imm: fn(&Op) -> bool) -> Assigned {
    let writes = writes(ops);
    let n = writes.len();
    let life = lives(ops, n, |_| false);
    let mut constant = vec![false; n];
    for d in ops.iter().filter(|o| imm(o)).filter_map(|o| o.dst()).filter(|d| writes[d.0 as usize] == 1) {
        constant[d.0 as usize] = true;
    }
    let mut real = vec![0u32; n];
    let mut order: Vec<usize> = (0..n).filter(|&r| life[r].0 != usize::MAX && !constant[r]).collect();
    order.sort_by_key(|&r| life[r].0);
    let temps = places(&order, &life, &mut real);
    let mut regs = temps;
    for r in (0..n).filter(|&r| constant[r]) {
        real[r] = regs;
        regs += 1;
    }
    Assigned { real, regs, temps }
}
