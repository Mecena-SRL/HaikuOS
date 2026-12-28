//! Istruzioni di Maxwell di seconda generazione e Pascal (SM 5.2-6.2, dal 2014): la GTX 1060 è SM 6.1.
//! Codifiche da NAK (`sm50.rs`, MIT), confrontate con il compilatore vecchio di nouveau
//! (`nv50_ir_emit_gm107.cpp`, MIT) e con le tavole di envytools (`envydis/gm107.c`, MIT).
//!
//! Il codice va a gruppi di 32 byte: le attese di tre istruzioni, poi le tre istruzioni. Dopo un ramo
//! la scheda riunisce i fili da sé, con una pila.

use super::*;
use crate::AtomOp;

// Istruzioni di calcolo: il codice della forma con tutti registri.
const FSET: u64 = 0x5800;
const FFMA: u64 = 0x5980;
const IMAD: u64 = 0x5a00;
const ISET: u64 = 0x5b50;
const ISETP: u64 = 0x5b60;
const FSETP: u64 = 0x5bb0;
const BFE: u64 = 0x5c00;
const POPC: u64 = 0x5c08;
const IADD: u64 = 0x5c10;
const IMNMX: u64 = 0x5c20;
const SHR: u64 = 0x5c28;
const FLO: u64 = 0x5c30;
const IMUL: u64 = 0x5c38;
const LOP: u64 = 0x5c40;
const SHL: u64 = 0x5c48;
const FADD: u64 = 0x5c58;
const FMNMX: u64 = 0x5c60;
const FMUL: u64 = 0x5c68;
const RRO: u64 = 0x5c90;
const MOV: u64 = 0x5c98;
const SEL: u64 = 0x5ca0;
const F2F: u64 = 0x5ca8;
const F2I: u64 = 0x5cb0;
const I2F: u64 = 0x5cb8;
// I loro bit in più.
const AND: u64 = PT << 48;
const OR: u64 = PT << 48 | 1 << 41;
const XOR: u64 = PT << 48 | 2 << 41;
const NEG_A: u64 = 1 << 49; // IADD
const NEG_B: u64 = 1 << 48; // IADD, e il prodotto di FFMA
const NEG_MUL: u64 = 1 << 51; // IMAD
const WRAP: u64 = 1 << 39; // SHL e SHR: conta solo b & 31
const HIGH: u64 = 1 << 39; // IMUL
const MIN: u64 = PT << 39; // IMNMX e FMNMX
const MAX: u64 = (PT | NOT) << 39;
const WORDS: u64 = 2 << 8 | 2 << 10; // conversioni: da 32 bit a 32 bit
const TRUNC: u64 = 3 << 39;

/// Un'istruzione intera, che si esegue sempre.
const fn op(code: u64) -> u64 {
    code << 48 | PT << 16
}
/// La stessa, solo se il predicato è vero.
const fn when(word: u64, p: u64) -> u64 {
    word ^ (PT ^ p) << 16
}
const MUFU: u64 = op(0x5080);
const MOV32: u64 = op(0x0100) | 15 << 12;
const S2R: u64 = op(0xf0c8);
const NOP: u64 = op(0x50b0) | 15 << 8;
// Salti: `SSY` dice dove ci si riunisce e `SYNC` ci va, `PBK` e `BRK` per uscire da un ciclo, `PCNT` e
// `CONT` per passare al giro dopo.
const BRA: u64 = op(0xe240) | 15;
const SSY: u64 = op(0xe290) | 15;
const PBK: u64 = op(0xe2a0) | 15;
const PCNT: u64 = op(0xe2b0) | 15;
const EXIT: u64 = op(0xe300) | 15;
const BRK: u64 = op(0xe340) | 15;
const CONT: u64 = op(0xe350) | 15;
const SYNC: u64 = op(0xf0f8) | 15;
// Memoria: `G` i buffer, con un indirizzo di 64 bit, `S` la memoria del blocco. Tutto a 32 bit.
const LDG: u64 = op(0xeed4) | 1 << 45;
const STG: u64 = op(0xeedc) | 1 << 45;
const LDS: u64 = op(0xef4c);
const STS: u64 = op(0xef5c);
const ATOMG: u64 = op(0xed01);
/// Senza il valore di prima.
const REDG: u64 = op(0xebf9);
const ATOMS: u64 = op(0xec00);
const CASG: u64 = op(0xeef1);
const CASS: u64 = op(0xee40);
const BAR: u64 = op(0xf0a8) | (RZ as u64) << 8 | PT << 39;
/// Ciò che si è scritto lo vedono gli altri fili del blocco; con `1 << 8` tutta la scheda.
const MEMBAR: u64 = op(0xef98);
/// Dimentica le copie vicine ai fili.
const FORGET: u64 = op(0xef70) | (RZ as u64) << 8 | 6;

/// Un ramo o un ciclo aperto.
struct Open {
    /// `SSY` o `PBK`: si completa alla fine.
    at: usize,
    /// In un ramo il salto di chi non entra, in un ciclo la prima istruzione.
    mid: usize,
    /// Qualcuno passa al giro dopo.
    next: bool,
}

#[derive(Default)]
pub struct Old {
    open: Vec<Open>,
}

impl Chip for Old {
    const TARGET: Target = Target {
        // La scheda ha seno e coseno, ma perdono precisione lontano da zero.
        native: |o| !matches!(o, Op::Un(U::FNeg | U::FAbs | U::FSin | U::FCos, ..) | Op::Bin(B::IDiv | B::Rem | B::IRem, ..)),
        imm: |o| matches!(o, Op::Const(..) | Op::Param(..) | Op::Sys(..)),
        flat: true,
    };
    const GUARD: u32 = 16;
    const JUMP: u32 = 13;
    const SOON: u32 = 13;
    const AGAIN: u32 = 13;
    const REUSE: u32 = 4;

    fn who(w: &mut W<Self>, d: u8, what: u32) {
        w.raw(S2R | d as u64 | (what as u64) << 20, Late, &[d as usize], &[]);
    }

    fn mov(w: &mut W<Self>, d: u8, a: Arg) {
        match a {
            V(r) if r == d => {}
            K(v) => {
                w.raw(MOV32 | d as u64 | (v as u64) << 20, Fixed, &[d as usize], &[]);
            }
            _ => w.form(MOV, d, a, 15 << 39, &[]),
        }
    }

    fn alu(w: &mut W<Self>, o: B, d: u8, a: u8, b: Arg, back: bool) {
        let (op, more) = match o {
            B::Shl => (SHL, WRAP),
            B::Shr => (SHR, WRAP),
            B::Sar => (SHR, WRAP | 1 << 48),
            B::Add => (IADD, 0),
            B::Sub => (IADD, if back { NEG_A } else { NEG_B }),
            B::Mul => (IMUL, 0),
            B::MulHi => (IMUL, HIGH),
            B::IMulHi => (IMUL, HIGH | 3 << 40),
            B::And => (LOP, AND),
            B::Or => (LOP, OR),
            B::Xor => (LOP, XOR),
            B::Min => (IMNMX, MIN),
            B::Max => (IMNMX, MAX),
            B::IMin => (IMNMX, MIN | 1 << 48),
            B::IMax => (IMNMX, MAX | 1 << 48),
            B::FAdd => (FADD, 0),
            B::FSub => (FADD, if back { 1 << 48 } else { 1 << 45 }),
            B::FMul => (FMUL, 0),
            B::FMin => (FMNMX, MIN),
            B::FMax => (FMNMX, MAX),
            _ => return,
        };
        w.two(op, d, a, b, more);
    }

    fn mad(w: &mut W<Self>, o: T, d: u8, a: Arg, b: Arg, c: Arg, neg: bool) {
        let (op, more) = if o == T::FMad { (FFMA, NEG_B) } else { (IMAD, NEG_MUL) };
        w.three(op, d, a, b, c, if neg { more } else { 0 });
    }

    fn un(w: &mut W<Self>, o: U, d: u8, a: Arg) {
        let f = match o {
            U::FExp2 => 2,
            U::FLog2 => 3,
            U::FRcp => 4,
            U::FRsq => 5,
            U::FSqrt => 8,
            _ => 0,
        };
        if f > 0 {
            let a = if o == U::FExp2 {
                // La scheda vuole l'esponente preparato.
                let t = w.temp(1);
                w.form(RRO, t, a, 1 << 39, &[]);
                t
            } else {
                w.hold(a)
            };
            w.raw(MUFU | d as u64 | (a as u64) << 8 | f << 20, Late, &[d as usize], &[a as usize]);
            return;
        }
        let (op, more) = match o {
            U::Not => (LOP, PT << 48 | 3 << 41 | 1 << 40 | (RZ as u64) << 8), // il secondo, rovesciato
            U::Ones => (POPC, 0),
            U::Msb => (FLO, 0),
            U::Rev | U::Lsb => {
                let a = w.hold(a);
                let t = if o == U::Rev { d } else { w.temp(1) };
                // Tutti i 32 bit da zero in su, in ordine inverso.
                w.two(BFE, t, a, K(32 << 8), 1 << 40);
                if o == U::Lsb {
                    w.form(FLO, d, V(t), 1 << 41, &[]); // gli zeri davanti
                }
                return;
            }
            U::FRound => (F2F, WORDS | 1 << 42),
            U::FFloor => (F2F, WORDS | 1 << 42 | 1 << 39),
            U::FCeil => (F2F, WORDS | 1 << 42 | 2 << 39),
            U::FTrunc => (F2F, WORDS | 1 << 42 | TRUNC),
            U::FToI => (F2I, WORDS | TRUNC | 1 << 12),
            U::FToU => (F2I, WORDS | TRUNC),
            U::IToF => (I2F, WORDS | 1 << 13),
            U::UToF => (I2F, WORDS),
            U::HToF => (F2F, 2 << 8 | 1 << 10),
            U::FToH => (F2F, 1 << 8 | 2 << 10),
            _ => return,
        };
        // Le conversioni hanno altro al posto del primo operando, che qui non c'è.
        w.form(op, d, a, more, &[]);
    }

    fn div(w: &mut W<Self>, d: u8, a: u8, b: u8) {
        const GE: u64 = PT << 39 | IGE << 48; // vero vale -1
        let [z, r, q, m] = core::array::from_fn(|_| w.temp(1));
        w.form(I2F, z, V(b), WORDS, &[]);
        Self::un(w, U::FRcp, z, V(z));
        w.two(FMUL, z, z, K(0x4f7f_fffe), 0); // 2^32, appena sotto
        w.form(F2I, z, V(z), WORDS | TRUNC, &[]);
        w.three(IMAD, r, V(z), V(b), V(RZ), NEG_MUL);
        w.three(IMAD, z, V(z), V(r), V(z), 1 << 54); // metà alta
        w.two(IMUL, q, a, V(z), HIGH);
        w.three(IMAD, r, V(q), V(b), V(a), NEG_MUL);
        w.two(ISET, m, r, V(b), GE);
        w.two(IADD, q, q, V(m), NEG_B);
        w.two(LOP, m, m, V(b), AND);
        w.two(IADD, r, r, V(m), NEG_B);
        w.two(ISET, m, r, V(b), GE);
        w.two(IADD, q, q, V(m), NEG_B);
        w.two(ISET, m, b, V(RZ), PT << 39 | IEQ << 48);
        w.two(LOP, d, q, V(m), OR);
    }

    fn check(w: &mut W<Self>, float: bool, how: u64, p: u64, a: u8, b: Arg) {
        w.two(if float { FSETP } else { ISETP }, (p << 3 | PT) as u8, a, b, PT << 39 | how << 48);
    }

    fn set(w: &mut W<Self>, float: bool, how: u64, d: u8, a: u8, b: Arg) {
        w.two(if float { FSET } else { ISET }, d, a, b, PT << 39 | how << 48);
    }

    fn sel(w: &mut W<Self>, d: u8, p: u64, a: u8, b: Arg) {
        w.two(SEL, d, a, b, p << 39);
    }

    fn mem(w: &mut W<Self>, op: &Op) {
        match *op {
            Op::Load(d, m, a) => {
                let d = w.out(d);
                let a = w.reach(m, a, d);
                let word = if m == Mem::Group { LDS } else { LDG };
                w.touch(word | d as u64, m, a, d, &[]);
            }
            Op::Store(m, a, v) => {
                let v = w.hold(w.arg(v));
                let a = w.reach(m, a, RZ);
                let word = if m == Mem::Group { STS } else { STG };
                w.touch(word | v as u64, m, a, RZ, &[v]);
            }
            Op::Atom(o, d, m, a, v) => {
                let d = if w.reads[d.0 as usize] > 0 { w.out(d) } else { RZ };
                let v = w.apart(w.arg(v), d);
                let a = w.reach(m, a, d);
                let (code, signed) = ([0, 5, 6, 7, 1, 2, 1, 2, 8][o as usize], matches!(o, AtomOp::IMin | AtomOp::IMax) as u64);
                let (out, data) = (d as u64, v as u64);
                let word = match m {
                    Mem::Group => ATOMS | out | data << 20 | signed << 28 | code << 52,
                    _ if d != RZ => ATOMG | out | data << 20 | signed << 49 | code << 52,
                    _ if o == AtomOp::Swap => STG | data,
                    _ => REDG | data | signed << 20 | code << 23,
                };
                w.touch(word, m, a, d, &[v]);
            }
            Op::Cas(d, m, a, old, new) => {
                // Una coppia di registri: ciò che ci si aspetta, poi il nuovo.
                let (d, t) = (w.out(d), w.temp(2));
                Self::mov(w, t, w.arg(old));
                Self::mov(w, t + 1, w.arg(new));
                let a = w.reach(m, a, d);
                let word = if m == Mem::Group { CASS } else { CASG };
                w.touch(word | d as u64 | (t as u64) << 20, m, a, d, &[t, t + 1]);
            }
            _ => {
                let bufs = w.bufs > 0;
                w.stop(MEMBAR | (bufs as u64) << 8);
                let i = w.stop(BAR);
                w.code[i].1 |= 1 << 4; // intanto lavorano gli altri
                if bufs {
                    w.stop(FORGET);
                }
            }
        }
    }

    fn flow(w: &mut W<Self>, op: &Op) {
        match op {
            Op::If(_) => {
                // Chi non entra aspetta alla fine; se c'è un «altrimenti», va lì.
                let (at, mid) = (w.stop(SSY), w.stop(when(SYNC, FLAG | NOT)));
                w.chip.open.push(Open { at, mid, next: false });
            }
            Op::Loop => {
                let (at, mid, next) = (w.stop(PBK), w.label(), w.skips());
                if next {
                    let i = w.stop(PCNT);
                    w.aim(i, mid);
                }
                w.chip.open.push(Open { at, mid, next });
            }
            Op::BreakIf(_) => {
                w.stop(when(BRK, FLAG));
            }
            Op::NextIf(_) => {
                w.stop(when(CONT, FLAG));
            }
            _ => {
                let Some(o) = w.chip.open.pop() else { return };
                if *op == Op::EndLoop && !o.next {
                    let i = w.stop(BRA);
                    w.aim(i, o.mid);
                } else {
                    w.stop(if *op == Op::EndLoop { CONT } else { SYNC });
                }
                let to = w.label();
                if *op == Op::Else {
                    w.code[o.mid].0 = when(BRA, FLAG | NOT) as u128;
                    w.aim(o.mid, to);
                    w.chip.open.push(o);
                } else {
                    w.aim(o.at, to);
                }
            }
        }
    }

    fn exit(w: &mut W<Self>, p: u64) {
        w.stop(when(EXIT, p));
    }

    fn pack(mut w: W<Self>) -> Option<Vec<u32>> {
        w.label();
        // Un salto arriva a otto milioni di byte.
        if w.code.len() > 1 << 19 {
            return None;
        }
        let mut code = Vec::with_capacity(w.code.len() / 3 * 8);
        for g in w.code.chunks(3) {
            let waits = g.iter().rev().fold(0, |c, i| c << 21 | i.1);
            code.extend([waits, g[0].0 as u64, g[1].0 as u64, g[2].0 as u64].iter().flat_map(|w| [*w as u32, (w >> 32) as u32]));
        }
        Some(code)
    }
}

impl W<'_, Old> {
    fn raw(&mut self, word: u64, pace: Pace, d: &[usize], s: &[usize]) -> usize {
        self.put(word as u128, pace, d, s)
    }

    /// Un salto, o un'attesa tra i fili; dopo, il compilatore di NVIDIA mette sempre due cicli di niente.
    fn stop(&mut self, word: u64) -> usize {
        let i = self.raw(word, Stop, &[], &[]);
        self.raw(NOP, Fixed, &[], &[]);
        self.hold = 2;
        i
    }

    /// Si salta solo all'inizio di un gruppo di tre istruzioni.
    fn label(&mut self) -> usize {
        while self.code.len() % 3 > 0 {
            self.raw(NOP, Fixed, &[], &[]);
        }
        self.code.len()
    }

    /// L'istruzione `i` salta a `to`: i byte si contano da quella dopo.
    fn aim(&mut self, i: usize, to: usize) {
        let byte = |i: usize| i / 3 * 32 + 8 + i % 3 * 8;
        let by = byte(to) as i64 - byte(i) as i64 - 8;
        self.code[i].0 |= (by as u128 & 0xff_ffff) << 20;
    }

    /// Un calcolo con un operando che sta in un registro, tra gli argomenti o nell'istruzione; `rest`
    /// sono gli altri registri che legge, già scritti in `more`.
    fn form(&mut self, op: u64, d: u8, b: Arg, more: u64, rest: &[u8]) {
        let float = matches!(op, FADD | FMUL | FMNMX | FFMA | FSET | FSETP);
        let mut s: Vec<usize> = rest.iter().map(|r| *r as usize).collect();
        let mut out = vec![d as usize];
        match op {
            ISETP | FSETP => out[0] = PRED + (d >> 3) as usize,
            SEL => s.push(PRED + (more >> 39 & 7) as usize),
            IADD if more >> 47 & 1 == 1 => out.push(CARRY),
            IADD if more >> 43 & 1 == 1 => s.push(CARRY),
            _ => {}
        }
        let word = match b {
            V(r) => {
                s.push(r as usize);
                op << 48 | more | (r as u64) << 20
            }
            C(w) => (op - 0x1000) << 48 | more | (w as u64) << 20,
            K(v) if fits(v, float) => {
                let v = (if float { v >> 12 } else { v & 0xf_ffff }) as u64;
                (op - 0x2800 + ((op >> 8) - 0x58 << 8)) << 48 | more | (v & 0x7_ffff) << 20 | v >> 19 << 56
            }
            K(v) => match wide(op, more) {
                Some(w) => w | (v as u64) << 20,
                None => {
                    let t = self.hold(b);
                    return self.form(op, d, V(t), more, rest);
                }
            },
        };
        let late = matches!(op, IMAD | IMUL | FLO | POPC | RRO | F2F | F2I | I2F);
        self.raw(word | PT << 16 | d as u64, if late { Late } else { Fixed }, &out, &s);
    }

    /// d = a `op` b.
    fn two(&mut self, op: u64, d: u8, a: u8, b: Arg, more: u64) {
        self.form(op, d, b, more | (a as u64) << 8, &[a]);
    }

    /// d = a × b + c.
    fn three(&mut self, op: u64, d: u8, a: Arg, b: Arg, c: Arg, more: u64) {
        let (a, b) = if matches!(a, V(_)) { (a, b) } else { (b, a) };
        let a = self.hold(a);
        if let (V(b), C(w)) = (b, c) {
            // La forma con l'argomento al terzo posto.
            let (code, pace) = if op == FFMA { (0x5180, Fixed) } else { (0x5200, Late) };
            self.raw(self::op(code) | more | d as u64 | (a as u64) << 8 | (w as u64) << 20 | (b as u64) << 39, pace, &[d as usize], &[a as usize, b as usize]);
            return;
        }
        let c = self.hold(c);
        self.form(op, d, b, more | (a as u64) << 8 | (c as u64) << 39, &[a, c]);
    }

    /// L'indirizzo `at` di `m` pronto per un'istruzione, e il predicato che dice se è nei limiti: se
    /// no in `d` resta zero.
    fn reach(&mut self, m: Mem, at: R, d: u8) -> (u8, u64) {
        let i = self.whole(at);
        match m {
            Mem::Buf(b) => {
                let (w, t) = (self.count + 1 + 3 * b as u32, self.temp(2));
                Old::check(self, false, ILT, TEST, i, C(w + 2));
                self.two(IADD, t, i, C(w), 1 << 47);
                Old::mov(self, d, V(RZ));
                self.two(IADD, t + 1, RZ, C(w + 1), 1 << 43);
                (t, TEST)
            }
            Mem::Group if self.shapes.regs[at.0 as usize].top < self.shared => (i, PT),
            Mem::Group => {
                let i = self.apart(V(i), d);
                Old::check(self, false, ILT, TEST, i, K(self.shared));
                Old::mov(self, d, V(RZ));
                (i, TEST)
            }
        }
    }

    /// Un accesso alla memoria: `word` va completata con indirizzo e predicato, `v` sono i dati.
    fn touch(&mut self, word: u64, m: Mem, (a, p): (u8, u64), d: u8, v: &[u8]) {
        let pair = matches!(m, Mem::Buf(_)) as u8;
        let s: Vec<usize> = (a..=a + pair).chain(v.iter().copied()).map(|r| r as usize).collect();
        self.raw(when(word | (a as u64) << 8, p), Late, &[d as usize], &s);
    }
}

/// La costante sta in 20 bit: un intero col segno, o la parte alta di un float.
fn fits(v: u32, float: bool) -> bool {
    if float { v & 0xfff == 0 } else { (v as i32) << 12 >> 12 == v as i32 }
}

/// La forma che porta tutti i 32 bit di una costante, se c'è, con gli altri bit al loro posto.
fn wide(op: u64, more: u64) -> Option<u64> {
    let (code, bits): (u64, &[(u32, u32)]) = match op {
        IADD => (0x1c00, &[(49, 56)]),
        LOP => (0x0400, &[(41, 53), (42, 54)]),
        FADD => (0x0800, &[(48, 56)]),
        FMUL => (0x1e00, &[]),
        IMUL => (0x1f00, &[(39, 53), (40, 54), (41, 55)]),
        _ => return None,
    };
    Some(bits.iter().fold(code << 48 | more & 0xff00, |w, (from, to)| w | (more >> from & 1) << to))
}
