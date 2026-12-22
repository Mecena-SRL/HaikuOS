//! Traduttore per le GPU Intel dall'8ª all'11ª generazione: Broadwell (2014), Skylake e derivate (la
//! UHD 630 del MacBook Pro 2019), Ice Lake. Codifiche, messaggi e regole da Mesa
//! (`src/intel/compiler`, Copyright © Intel Corporation, licenza MIT), confrontati con ciò che
//! scrivono `ocloc` e `iga64`, il compilatore e l'assemblatore di Intel (`tests/eu.rs`).
//!
//! Un thread della scheda porta avanti 16 fili insieme, uno per corsia, o 8 se i registri non
//! bastano: ogni istruzione lavora su tutte le corsie accese. I registri sono 128 da 32 byte; un
//! valore ne occupa uno ogni 8 corsie. Costanti e parametri stanno dentro le istruzioni.
//!
//! Senza memoria del blocco né barriere il blocco del programma non conta: ogni thread è un gruppo
//! a sé, largo quanto le sue corsie. `Kernel::width` dice sempre quanti fili porta un gruppo.
//!
//! Che cosa trova un thread quando parte: r0 dalla scheda (r0.1 = numero del gruppo), poi
//! `Kernel::consts` registri uguali per tutti (primo filo, primo blocco, parametri), poi un
//! registro suo con 16 numeri a 16 bit, il posto di ogni corsia nel gruppo. Il buffer `b` è la riga
//! `b` della tabella delle superfici, grezza e coi suoi limiti: fuori si legge zero e non si scrive.

use crate::opt::{self, Target};
use crate::shape::{self, Near};
use crate::{tgsi, AtomOp as A, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, R};
use alloc::{vec, vec::Vec};

/// Ciò che cambia da una scheda all'altra.
#[derive(Clone, Copy, Debug)]
pub struct Chip {
    /// Generazione: 8, 9 (anche 9,5) o 11.
    pub ver: u32,
    /// Moltiplica due interi a 32 bit in un colpo: non la 11, né le 8 e 9 a basso consumo.
    pub mul32: bool,
    /// Thread al massimo in un gruppo: quelli di una fetta di scheda.
    pub threads: u32,
    /// Corsie al massimo: 16.
    pub lanes: u32,
}

/// Un programma tradotto e ciò che serve a lanciarlo.
pub struct Kernel {
    /// Istruzioni da 16 byte.
    pub code: Vec<u128>,
    /// Corsie di un thread: 16 o 8.
    pub lanes: u32,
    /// Fili di un gruppo.
    pub width: u32,
    /// Registri uguali per tutti i thread.
    pub consts: u32,
    /// Byte di memoria del blocco: zero, o una potenza di due da 1024 in su.
    pub slm: u32,
    pub barrier: bool,
}

impl Kernel {
    /// Thread di un gruppo.
    pub fn threads(&self) -> u32 {
        self.width.div_ceil(self.lanes)
    }
}

/// Parole davanti ai parametri: primo filo e primo blocco del lancio.
pub const HEAD: u32 = 2;

const TARGET: Target = Target {
    // La scheda ha seno e coseno, ma perdono precisione lontano da zero.
    native: |o| !matches!(o, Op::Un(U::FNeg | U::FAbs | U::FSin | U::FCos, ..) | Op::Bin(B::IDiv | B::Rem | B::IRem, ..) | Op::Tri(T::Mad, ..)),
    imm: |o| matches!(o, Op::Const(..) | Op::Param(..)),
    flat: true,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Ud,
    D,
    Uw,
    W,
    F,
    Hf,
}
use Ty::{Hf, Ud, Uw, D, F, W as Iw};

/// Dove sta un operando.
const ARF: u32 = 0;
const GRF: u32 = 1;
const IMM: u32 = 3;
/// Come si leggono le corsie: una dopo l'altra, sempre la stessa, una sì e una no (a 16 bit).
const VEC: u32 = 0x8d;
const ONE: u32 = 0;
const EVEN: u32 = 0xae;

#[derive(Clone, Copy)]
struct Arg {
    file: u32,
    /// Byte dal primo registro.
    at: u32,
    ty: Ty,
    step: u32,
    neg: bool,
    imm: u32,
}

const fn grf(at: u32, ty: Ty) -> Arg {
    Arg { file: GRF, at, ty, step: VEC, neg: false, imm: 0 }
}
/// Una parola sola per tutte le corsie.
const fn one(at: u32) -> Arg {
    Arg { step: ONE, ..grf(at, Ud) }
}
const fn imm(v: u32, ty: Ty) -> Arg {
    Arg { file: IMM, imm: v, step: ONE, ..grf(0, ty) }
}
/// Registro speciale: nullo, accumulatore, segni, controllo, notifiche.
const fn arf(nr: u32, ty: Ty) -> Arg {
    Arg { file: ARF, step: ONE, ..grf(nr * 32, ty) }
}
const NULL: Arg = arf(0, D);
const ACC: Arg = arf(0x20, Ud);
const FLAG: Arg = arf(0x30, Ud);
const CR0: Arg = arf(0x80, Ud);
const N0: Arg = arf(0x90, Ud);

impl Arg {
    fn ty(self, ty: Ty) -> Self {
        Arg { ty, ..self }
    }
    fn minus(self) -> Self {
        match self.ty {
            _ if self.file != IMM => Arg { neg: !self.neg, ..self },
            F => Arg { imm: self.imm ^ 1 << 31, ..self },
            _ => Arg { imm: self.imm.wrapping_neg(), ..self },
        }
    }
    /// Le corsie dalla 8 in su, se `h` = 1.
    fn half(self, h: u32) -> Self {
        Arg { at: self.at + if self.step == VEC && self.file == GRF { 32 * h } else { 0 }, ..self }
    }
    /// I 16 bit bassi (`hi` = 0) o alti di ogni parola.
    fn word(self, hi: u32) -> Self {
        let step = if self.step == VEC { EVEN } else { self.step };
        Arg { at: self.at + 2 * hi, ty: Uw, step, imm: self.imm >> (16 * hi) & 0xffff, ..self }
    }
    fn full(&self) -> bool {
        self.file == GRF && self.step == VEC
    }
}

// Codici delle istruzioni.
const MOV: u128 = 1;
const SEL: u128 = 2;
const NOT: u128 = 4;
const AND: u128 = 5;
const OR: u128 = 6;
const XOR: u128 = 7;
const SHR: u128 = 8;
const SHL: u128 = 9;
const ASR: u128 = 12;
const CMP: u128 = 16;
const BFREV: u128 = 23;
const IF: u128 = 34;
const ELSE: u128 = 36;
const ENDIF: u128 = 37;
const WHILE: u128 = 39;
const BREAK: u128 = 40;
const CONT: u128 = 41;
const WAIT: u128 = 48;
const SEND: u128 = 49;
const SENDS: u128 = 51;
const MATH: u128 = 56;
const ADD: u128 = 64;
const MUL: u128 = 65;
const RNDU: u128 = 68;
const RNDD: u128 = 69;
const RNDE: u128 = 70;
const RNDZ: u128 = 71;
const MACH: u128 = 73;
const LZD: u128 = 74;
const FBL: u128 = 76;
const CBIT: u128 = 77;
const MAD: u128 = 91;

// Il resto della parola di comando.
const X1: u128 = 0;
const X8: u128 = 3 << 21;
/// Le corsie dalla 8 in su.
const HIGH: u128 = 1 << 12;
/// Anche le corsie spente.
const ALL: u128 = 1 << 34;
/// Lascia il posto a un altro thread: dopo aver toccato i registri speciali.
const SWITCH: u128 = 2 << 14;
/// Scrive anche l'accumulatore.
const KEEP: u128 = 1 << 28;
/// Solo dove il segno è vero, o falso.
const YES: u128 = 1 << 16;
const NO: u128 = YES | 1 << 20;
/// Confronti: scrivono il segno di ogni corsia. Lo stesso posto dice la funzione a `MATH` e chi
/// riceve il messaggio a `SEND`.
const fn cond(c: u32) -> u128 {
    (c as u128) << 24
}
const EQ: u128 = cond(1);
const NE: u128 = cond(2);
const GT: u128 = cond(3);
const GE: u128 = cond(4);
const LT: u128 = cond(5);
const LE: u128 = cond(6);
const INV: u32 = 1;
const LOG: u32 = 2;
const EXP: u32 = 3;
const SQRT: u32 = 4;
const RSQ: u32 = 5;
const FDIV: u32 = 9;
const IQOT: u32 = 12;
/// Chi riceve i messaggi: sincronia, fine del thread, le due porte della memoria.
const GATE: u32 = 3;
const SPAWN: u32 = 7;
const HDC0: u32 = 10;
const HDC1: u32 = 12;
/// La memoria del blocco nel posto della tabella delle superfici.
const SLM: u32 = 0xfe;

/// Un ramo o un ciclo aperto, coi salti che aspettano di sapere dove arrivare.
struct Open {
    /// L'`if`, o la prima istruzione del ciclo.
    start: usize,
    els: Option<usize>,
    /// Chi salta alla fine di questo pezzo quando nessuna corsia è rimasta accesa.
    ends: Vec<usize>,
    /// Uscite e salti al giro dopo: arrivano al `while`.
    outs: Option<Vec<usize>>,
}

struct W<'a> {
    chip: Chip,
    code: Vec<u128>,
    lanes: u32,
    /// Corsie come le vuole l'istruzione.
    x: u128,
    /// Registro vero di ogni registro del programma; da `temps` in su sono costanti e parametri.
    real: &'a [u16],
    temps: u16,
    fixed: &'a [Arg],
    /// Byte: le corsie, il primo valore, e i registri d'appoggio per indirizzi, dati e parole sole.
    lid: u32,
    base: u32,
    ta: u32,
    td: u32,
    ts: u32,
    /// Il registro di cui il segno dice già se è vero.
    flag: Option<u16>,
    open: Vec<Open>,
}

impl W<'_> {
    fn ty(&self, a: Arg) -> u128 {
        match a.ty {
            Ud => 0,
            D => 1,
            Uw => 2,
            Iw => 3,
            F if self.chip.ver == 11 => 9,
            F => 7,
            Hf if self.chip.ver == 11 => 8,
            Hf => 10,
        }
    }

    /// Un'istruzione con uno o due operandi. Una costante può stare solo nell'ultimo: dal primo
    /// passa in un registro.
    fn alu(&mut self, ctl: u128, d: Arg, s: &[Arg]) {
        if let [a @ Arg { file: IMM, .. }, b] = *s {
            let a = self.held(a, 3);
            return self.alu(ctl, d, &[a, b]);
        }
        // Un mezzo float si scrive in una parola intera.
        let step = if d.ty == Hf { 2 } else { 1 };
        let mut w = ctl | (d.file as u128) << 35 | self.ty(d) << 37 | (d.at as u128) << 48 | step << 61;
        for (a, (kind, at)) in s.iter().zip([(41, 64), (89, 96)]) {
            w |= (a.file as u128) << kind | self.ty(*a) << (kind + 2);
            w |= if a.file == IMM { (a.imm as u128) << 96 } else { (a.at as u128 | (a.neg as u128) << 14 | (a.step as u128) << 16) << at };
        }
        self.code.push(w);
    }

    /// d = a × b + c, tutti in registri.
    fn mad(&mut self, d: Arg, s: [Arg; 3]) {
        let mut w = MAD | self.x | (d.at as u128 / 32) << 56;
        let [a, b, c] = s.map(|a| (a.at as u128, a.step == ONE));
        w |= if self.chip.ver == 11 {
            let one = |(at, one): (u128, bool), lo: u32| (1 | if one { 0 } else { 3 << 3 | 1 << 5 } | at << 7) << lo;
            1 << 35 | 1 << 46 | one(c, 64) | one(a, 85) | (1 | (!b.1 as u128) << 5 | b.0 << 7) << 106
        } else {
            // La forma a quattro componenti, l'unica che ha: x, y, z e w in fila, o la stessa parola.
            let four = |(at, one): (u128, bool)| if one { 1 } else { 0xe4 << 1 } | (at / 4 % 8) << 9 | (at / 32) << 12;
            1 << 8 | 0xf << 49 | four(c) << 64 | four(a) << 85 | four(b) << 106
        };
        self.code.push(w);
    }

    /// Un messaggio: `a` è il primo pacco di registri, `data` il secondo e quanti sono.
    fn send(&mut self, ctl: u128, unit: u32, d: Arg, a: Arg, data: Option<(Arg, u32)>, desc: u32) {
        let w = ctl | cond(unit) | (desc as u128) << 96;
        let nr = |a: Arg| a.at as u128 / 32;
        self.code.push(match data {
            None => w | SEND | (d.file as u128) << 35 | nr(d) << 53 | 1 << 41 | nr(a) << 69 | 3 << 89,
            Some((b, n)) => w | SENDS | (d.file as u128) << 35 | 1 << 36 | nr(b) << 44 | nr(d) << 53 | (n as u128) << 64 | nr(a) << 69,
        });
    }

    fn mov(&mut self, d: Arg, a: Arg) {
        if !(a.full() && d.at == a.at) {
            self.alu(MOV | self.x, d, &[a]);
        }
    }

    fn arg(&self, r: R, ty: Ty) -> Arg {
        let i = self.real[r.0 as usize];
        match i.checked_sub(self.temps) {
            Some(k) => self.fixed[k as usize].ty(ty),
            None => grf(self.base + i as u32 * 4 * self.lanes, ty),
        }
    }

    /// Una costante dove ci vuole un registro.
    fn held(&mut self, a: Arg, slot: u32) -> Arg {
        if a.file != IMM {
            return a;
        }
        let t = one(self.ts + 4 * slot);
        self.alu(MOV | X1 | ALL, t, &[a.ty(Ud)]);
        t.ty(a.ty)
    }

    /// Un valore per corsia, scritto per intero in registri: i messaggi vogliono così.
    fn full(&mut self, a: Arg, tmp: u32) -> Arg {
        if a.full() {
            return a;
        }
        self.mov(grf(tmp, Ud), a);
        grf(tmp, Ud)
    }

    /// Il segno di ogni corsia dice se `r` è vero. Una costante qui è sempre vera.
    fn test(&mut self, r: R) -> u128 {
        let a = self.arg(r, D);
        if a.file == IMM {
            return 0;
        }
        let i = self.real[r.0 as usize];
        if self.flag != Some(i) {
            self.alu(CMP | self.x | NE, NULL, &[a, imm(0, D)]);
            self.flag = Some(i);
        }
        YES
    }

    fn mul(&mut self, d: Arg, a: Arg, b: Arg) {
        // Con una costante a 16 bit basta un'istruzione su tutte le schede.
        let v = b.imm as i32;
        if b.file == IMM && v == v as i16 as i32 {
            self.alu(MUL | self.x, d.ty(D), &[a.ty(D), b.ty(Iw)]);
        } else if b.file == IMM && v == v as u16 as i32 {
            self.alu(MUL | self.x, d, &[a, b.ty(Uw)]);
        } else if self.chip.mul32 {
            self.alu(MUL | self.x, d, &[a, b]);
        } else {
            let (lo, hi) = (grf(self.ta, Ud), grf(self.td, Ud));
            self.alu(MUL | self.x, lo, &[a, b.word(0)]);
            self.alu(MUL | self.x, hi, &[a, b.word(1)]);
            self.alu(SHL | self.x, hi, &[hi, imm(16, Ud)]);
            self.alu(ADD | self.x, d, &[lo, hi]);
        }
    }

    /// Le istruzioni che fanno solo 8 corsie: una volta per metà.
    fn halves(&mut self, mut f: impl FnMut(&mut Self, u32, u128)) {
        for h in 0..self.lanes / 8 {
            f(self, h, X8 | if h == 1 { HIGH } else { 0 });
        }
    }

    fn bin(&mut self, o: B, d: R, a: R, b: R) {
        let ty = match o {
            B::IMulHi | B::Sar | B::ILt | B::IGe | B::IMin | B::IMax => D,
            B::FAdd | B::FSub | B::FMul | B::FDiv | B::FMin | B::FMax | B::FEq | B::FNe | B::FLt | B::FGe => F,
            _ => Ud,
        };
        let to = self.real[d.0 as usize];
        let (d, mut a, mut b) = (self.arg(d, ty), self.arg(a, ty), self.arg(b, ty));
        let x = self.x;
        let simple = match o {
            B::Add | B::FAdd => Some(ADD),
            B::FMul => Some(MUL),
            B::And => Some(AND),
            B::Or => Some(OR),
            B::Xor => Some(XOR),
            _ => None,
        };
        let left = a.file == IMM;
        if let Some(op) = simple {
            if left {
                (a, b) = (b, a);
            }
            return self.alu(op | x, d, &[a, b]);
        }
        if let Some((c, swapped)) = compare(o) {
            if left {
                self.alu(CMP | x | swapped, d, &[b, a]);
            } else {
                self.alu(CMP | x | c, d, &[a, b]);
            }
            self.flag = Some(to);
            return;
        }
        match o {
            B::Sub | B::FSub if left => self.alu(ADD | x, d, &[b.minus(), a]),
            B::Sub | B::FSub => self.alu(ADD | x, d, &[a, b.minus()]),
            B::Mul if left => self.mul(d, b, a),
            B::Mul => self.mul(d, a, b),
            B::MulHi | B::IMulHi => {
                if left {
                    (a, b) = (b, a);
                }
                self.halves(|w, h, x| {
                    let (a, b) = (a.half(h), b.half(h));
                    w.alu(MUL | X8 | ALL, ACC.ty(ty), &[a, b.word(0)]);
                    w.alu(MACH | x | KEEP, d.half(h), &[a, b]);
                });
            }
            B::Shl | B::Shr | B::Sar => self.alu([SHL, SHR, ASR][o as usize - B::Shl as usize] | x, d, &[a, b.ty(Ud)]),
            B::Div => {
                let (a, b) = (self.held(a, 0), self.held(b, 1));
                self.alu(CMP | x | EQ, NULL, &[b.ty(D), imm(0, D)]);
                self.halves(|w, h, x| w.alu(MATH | cond(IQOT) | x, d.half(h), &[a.half(h), b.half(h)]));
                self.alu(MOV | x | YES, d, &[imm(!0, Ud)]);
                self.flag = None;
            }
            B::FDiv => {
                let (a, b) = (self.held(a, 0), self.held(b, 1));
                self.alu(MATH | cond(FDIV) | x, d, &[a, b]);
            }
            B::Min | B::IMin => self.alu(SEL | x | LT, d, &if left { [b, a] } else { [a, b] }),
            B::Max | B::IMax => self.alu(SEL | x | GE, d, &if left { [b, a] } else { [a, b] }),
            // A parità vince il secondo: conta solo tra +0 e -0.
            _ => {
                let c = if o == B::FMin { LT } else { GE };
                if o == B::FMax {
                    (a, b) = (b, a);
                }
                if a.file == IMM && a.imm << 1 != 0 {
                    (a, b) = (b, a);
                }
                self.alu(SEL | x | c, d, &[a, b]);
            }
        }
    }

    fn un(&mut self, o: U, d: R, a: R) -> Result<(), Error> {
        let (d, a, x) = (self.arg(d, Ud), self.arg(a, Ud), self.x);
        let (df, af) = (d.ty(F), a.ty(F));
        let math = |w: &mut Self, f: u32| {
            let a = w.held(af, 0);
            w.alu(MATH | cond(f) | x, df, &[a]);
        };
        match o {
            U::Mov => self.mov(d, a),
            U::Not => self.alu(NOT | x, d, &[a]),
            U::Ones => self.alu(CBIT | x, d, &[a]),
            U::Rev => self.alu(BFREV | x, d, &[a]),
            U::Lsb => self.alu(FBL | x, d, &[a]),
            U::Msb => {
                self.alu(LZD | x, d, &[a]);
                self.alu(ADD | x, d.ty(D), &[d.ty(D).minus(), imm(31, D)]);
            }
            U::FFloor => self.alu(RNDD | x, df, &[af]),
            U::FCeil => self.alu(RNDU | x, df, &[af]),
            U::FRound => self.alu(RNDE | x, df, &[af]),
            U::FTrunc => self.alu(RNDZ | x, df, &[af]),
            U::FRcp => math(self, INV),
            U::FLog2 => math(self, LOG),
            U::FExp2 => math(self, EXP),
            U::FSqrt => math(self, SQRT),
            U::FRsq => math(self, RSQ),
            U::FToI => self.alu(MOV | x, d.ty(D), &[af]),
            U::FToU => self.alu(MOV | x, d, &[af]),
            U::IToF => self.alu(MOV | x, df, &[a.ty(D)]),
            U::UToF => self.alu(MOV | x, df, &[a]),
            U::HToF => self.alu(MOV | x, df, &[a.word(0).ty(Hf)]),
            U::FToH => {
                let a = self.held(af, 0);
                self.alu(CMP | x | NE, NULL.ty(F), &[a, a]);
                self.alu(MOV | x, d.ty(Hf), &[a]);
                self.alu(MOV | x, d, &[d.word(0)]);
                self.alu(MOV | x | YES, d, &[imm(0x7e00, Ud)]); // un solo NaN
                self.flag = None;
            }
            U::FNeg | U::FAbs | U::FSin | U::FCos => return Err(Error::Unsupported), // li toglie `TARGET`
        }
        Ok(())
    }

    fn sel(&mut self, d: R, c: R, a: R, b: R) {
        let (d, a, b) = (self.arg(d, Ud), self.arg(a, Ud), self.arg(b, Ud));
        match self.test(c) {
            0 => self.mov(d, a),
            _ if a.file != IMM => self.alu(SEL | self.x | YES, d, &[a, b]),
            _ if b.file != IMM => self.alu(SEL | self.x | NO, d, &[b, a]),
            _ => {
                self.mov(d, b);
                self.alu(MOV | self.x | YES, d, &[a]);
            }
        }
    }

    /// Un messaggio di memoria, una parola per corsia. `kind`: il tipo e, per le atomiche, quale.
    fn mem(&mut self, m: Mem, kind: u32, d: Option<Arg>, a: Arg, data: Option<(Arg, u32)>) {
        let regs = self.lanes / 8;
        let table = match m {
            Mem::Buf(b) => b as u32,
            Mem::Group => SLM,
        };
        let mut desc = regs << 25 | kind << 8 | table;
        if d.is_some() {
            desc |= regs << 20;
        }
        let d = d.unwrap_or(NULL);
        match data {
            Some((b, n)) if self.chip.ver == 8 => {
                // Un pacco solo: i dati subito dopo gli indirizzi.
                self.mov(grf(self.ta, Ud), a);
                for i in 0..n {
                    let step = i * 4 * self.lanes;
                    self.mov(grf(self.td + step, Ud), grf(b.at + step, Ud));
                }
                self.send(self.x, HDC1, d, grf(self.ta, Ud), None, desc + (n * regs << 25));
            }
            _ => self.send(self.x, HDC1, d, a, data.map(|(b, n)| (b, n * regs)), desc),
        }
    }

    /// Fine di un pezzo: chi la aspettava salta all'istruzione `to`.
    fn land(&mut self, who: &[usize], to: usize, bit: u32) {
        for &i in who {
            self.code[i] |= ((to as i32 - i as i32) as u32 as u128 * 16 & 0xffff_ffff) << bit;
        }
    }

    /// Scrive un salto; `jip` e `uip` si riempiono dopo.
    fn jump(&mut self, op: u128) -> usize {
        // Due costanti intere con segno: o al posto dei primi operandi, o solo la seconda.
        let two = 3 << 41 | 1 << 43;
        self.code.push(op | self.x | 1 << 61 | if matches!(op & 0x7f, ENDIF | WHILE) { 3 << 89 | 1 << 91 } else { two });
        self.code.len() - 1
    }

    fn flow(&mut self, op: &Op) {
        const JIP: u32 = 96;
        const UIP: u32 = 64;
        match *op {
            Op::If(c) => {
                let when = self.test(c);
                let start = self.jump(IF | when);
                self.open.push(Open { start, els: None, ends: vec![], outs: None });
            }
            Op::Loop => {
                self.flag = None;
                self.open.push(Open { start: self.code.len(), els: None, ends: vec![], outs: Some(vec![]) });
            }
            Op::BreakIf(c) | Op::NextIf(c) => {
                let when = self.test(c);
                let i = self.jump(when | if matches!(op, Op::BreakIf(_)) { BREAK } else { CONT });
                if let Some(o) = self.open.last_mut() {
                    o.ends.push(i);
                }
                if let Some(outs) = self.open.iter_mut().rev().find_map(|o| o.outs.as_mut()) {
                    outs.push(i);
                }
            }
            Op::Else => {
                self.flag = None;
                let i = self.jump(ELSE);
                if let Some(mut o) = self.open.pop() {
                    self.land(&o.ends, i, JIP);
                    self.land(&[o.start], i + 1, JIP);
                    (o.els, o.ends) = (Some(i), vec![]);
                    self.open.push(o);
                }
            }
            Op::EndIf => {
                self.flag = None;
                let i = self.jump(ENDIF);
                if let Some(o) = self.open.pop() {
                    self.land(&o.ends, i, JIP);
                    self.land(&[o.start], i, UIP);
                    let last = o.els.unwrap_or(o.start);
                    self.land(&[last], i, JIP);
                    if let Some(e) = o.els {
                        self.land(&[e], i, UIP);
                    }
                }
                match self.open.last_mut() {
                    Some(up) => up.ends.push(i),
                    None => self.land(&[i], i + 1, JIP),
                }
            }
            _ => {
                self.flag = None;
                let i = self.jump(WHILE);
                if let Some(o) = self.open.pop() {
                    self.land(&[i], o.start, JIP);
                    self.land(&o.ends, i, JIP);
                    self.land(&o.outs.unwrap_or_default(), i, UIP);
                }
            }
        }
    }

    fn barrier(&mut self) {
        let s = grf(self.ts, Ud);
        // La memoria risponde quando ciò che il thread ha scritto lo vedono tutti; dalla 11 quella
        // del blocco sta per conto suo.
        for table in [0, SLM].into_iter().take(1 + (self.chip.ver == 11) as usize) {
            self.send(X8 | ALL, HDC0, s, grf(0, Ud), None, 0x0219_e000 | table);
            self.alu(MOV | X8 | ALL, NULL, &[s.ty(D)]);
        }
        // Il numero della barriera sta in r0.2.
        let id = if self.chip.ver == 11 { 0x7f00_0000 } else { 0x8f00_0000 };
        self.alu(AND | X8 | ALL, s, &[one(8), imm(id, Ud)]);
        self.alu(MOV | X1 | ALL | SWITCH, N0, &[imm(0, Ud)]);
        self.send(X1 | ALL, GATE, NULL, s, None, 0x0200_0004);
        self.alu(WAIT | X1 | ALL, N0, &[N0]);
    }

    fn op(&mut self, op: &Op, wild: Option<u32>) -> Result<(), Error> {
        let atomic = |o: u32| 2 << 6 | 0x20 | o; // con il valore vecchio in risposta
        let (word, few) = if self.lanes == 16 { (0x1e, 0) } else { (0x2e, 0x10) };
        // Un indirizzo per corsia. La scheda non dice che cosa fa fuori dalla memoria del blocco:
        // se non è certo che ci resti, gira dentro la sua.
        let addr = |w: &mut Self, a: R| {
            let a = w.arg(a, Ud);
            match wild {
                Some(mask) => {
                    let t = grf(w.ta, Ud);
                    w.alu(AND | w.x, t, &[a, imm(mask, Ud)]);
                    t
                }
                None => w.full(a, w.ta),
            }
        };
        // I due pacchi di un messaggio non possono essere gli stessi registri.
        let data = |w: &mut Self, a: Arg, v: R| {
            let v = w.arg(v, Ud);
            if v.full() && v.at != a.at {
                return v;
            }
            let t = grf(w.td, Ud);
            w.alu(MOV | w.x, t, &[v]);
            t
        };
        match *op {
            Op::Const(d, _) | Op::Param(d, _) if self.real[d.0 as usize] >= self.temps => {}
            Op::Const(d, v) => self.mov(self.arg(d, Ud), imm(v, Ud)),
            Op::Param(d, i) => self.mov(self.arg(d, Ud), param(i)),
            Op::Sys(d, s) => {
                let (d, lid) = (self.arg(d, Ud), grf(self.lid, Uw));
                match s {
                    Sys::Gid => self.alu(ADD | self.x, d, &[one(32), lid]),
                    Sys::Lid => self.mov(d, lid),
                    Sys::Group => self.mov(d, one(36)),
                }
            }
            Op::Un(o, d, a) => self.un(o, d, a)?,
            Op::Bin(o, d, a, b) => self.bin(o, d, a, b),
            Op::Tri(T::Sel, d, c, a, b) => self.sel(d, c, a, b),
            Op::Tri(T::FMad, d, a, b, c) => {
                let mut s = [a, b, c].map(|r| self.arg(r, F));
                for (i, s) in s.iter_mut().enumerate() {
                    *s = self.held(*s, i as u32);
                }
                self.mad(self.arg(d, F), s);
            }
            Op::Tri(T::Mad, ..) => return Err(Error::Unsupported), // lo toglie `TARGET`
            Op::Load(d, m, a) => {
                let a = addr(self, a);
                self.mem(m, 1 << 6 | word, Some(self.arg(d, Ud)), a, None);
            }
            Op::Store(m, a, v) => {
                let a = addr(self, a);
                let v = data(self, a, v);
                self.mem(m, 9 << 6 | word, None, a, Some((v, 1)));
            }
            Op::Atom(o, d, m, a, v) => {
                let o = match o {
                    A::And => 1,
                    A::Or => 2,
                    A::Xor => 3,
                    A::Swap => 4,
                    A::Add => 7,
                    A::IMax => 10,
                    A::IMin => 11,
                    A::Max => 12,
                    A::Min => 13,
                };
                let a = addr(self, a);
                let v = data(self, a, v);
                self.mem(m, atomic(o) | few, Some(self.arg(d, Ud)), a, Some((v, 1)));
            }
            Op::Cas(d, m, a, old, new) => {
                let a = addr(self, a);
                let t = grf(self.td, Ud);
                self.mov(t, self.arg(old, Ud));
                self.mov(grf(self.td + 4 * self.lanes, Ud), self.arg(new, Ud));
                self.mem(m, atomic(14) | few, Some(self.arg(d, Ud)), a, Some((t, 2)));
            }
            Op::Barrier => self.barrier(),
            _ => self.flow(op),
        }
        Ok(())
    }
}

/// Un parametro, nei registri uguali per tutti.
fn param(i: u8) -> Arg {
    one(32 + 4 * (HEAD + i as u32))
}

pub fn emit(p: Code<'_>, chip: Chip) -> Result<Kernel, Error> {
    let barrier = p.ops().contains(&Op::Barrier) || p.group() > 0;
    // La memoria del blocco ha per misura una potenza di due: si azzera tutta.
    let p = Code { group: if p.group() > 0 { p.group().next_power_of_two().max(256) } else { 0 }, ..p };
    let slm = 4 * p.group();
    let clean = tgsi::clear(p);
    let p = clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p });
    let ops = opt::simplify(p, Target { flat: !barrier, ..TARGET })?;
    let given = opt::assign(&ops, TARGET.imm);
    let mut fixed = vec![NULL; (given.regs - given.temps) as usize];
    let mut words = HEAD;
    for op in &ops {
        let (d, a) = match *op {
            Op::Const(d, v) => (d, imm(v, Ud)),
            Op::Param(d, i) => {
                words = words.max(HEAD + 1 + i as u32);
                (d, param(i))
            }
            _ => continue,
        };
        if let Some(k) = given.real[d.0 as usize].checked_sub(given.temps) {
            fixed[k as usize] = a;
        }
    }
    let consts = words.div_ceil(8);
    // Le corsie: di più è più veloce, se registri e thread bastano.
    let fits = |lanes: u32| {
        let regs = 2 + consts + (given.temps as u32 + 3) * (lanes / 8) + 1;
        lanes <= chip.lanes && regs <= 128 && (!barrier || p.block().div_ceil(lanes) <= chip.threads)
    };
    let lanes = [16, 8].into_iter().find(|l| fits(*l)).ok_or(Error::TooBig)?;
    let shapes = (slm > 0).then(|| shape::of(Code { ops: &ops, regs: given.real.len() as u16, ..p }, Near::Block).regs);
    let width = if barrier { p.block() } else { lanes };
    let value = 4 * lanes;
    let mut w = W {
        chip,
        code: Vec::new(),
        lanes,
        x: if lanes == 16 { 4 << 21 } else { X8 },
        real: &given.real,
        temps: given.temps,
        fixed: &fixed,
        lid: 32 * (1 + consts),
        base: 32 * (2 + consts),
        ta: 32 * 127 - 3 * value,
        td: 32 * 127 - 2 * value,
        ts: 32 * 127,
        flag: None,
        open: Vec::new(),
    };
    // I numeri piccolissimi restano come sono, come fa il processore.
    w.alu(OR | X1 | ALL | SWITCH, CR0, &[CR0, imm(0x4c0, Uw)]);
    // Il primo filo e il blocco di questo gruppo, al posto di quelli del lancio.
    let uses = |s: Sys| ops.iter().any(|o| matches!(o, Op::Sys(_, t) if *t == s));
    if uses(Sys::Gid) {
        w.alu(MUL | X1 | ALL, one(w.ts), &[one(4), imm(width, Uw)]);
        w.alu(ADD | X1 | ALL, one(32), &[one(32), one(w.ts)]);
    }
    if uses(Sys::Group) {
        w.alu(ADD | X1 | ALL, one(36), &[one(36), one(4)]);
    }
    for op in &ops {
        // Un indirizzo della memoria del blocco che potrebbe uscirne.
        let wild = match (op.mem(), &shapes) {
            (Some(Mem::Group), Some(s)) => op.src().next().filter(|a| s[a.0 as usize].top >= slm).map(|_| slm - 4),
            _ => None,
        };
        w.op(op, wild)?;
        // Il registro di cui parlava il segno ora vale altro.
        let d = op.dst().map(|d| given.real[d.0 as usize]);
        if d == w.flag && !matches!(op, Op::Bin(o, ..) if compare(*o).is_some()) {
            w.flag = None;
        }
    }
    // Una scheda 9 che finisce col segno appena scritto e mai letto si blocca al thread dopo
    // (WaClearArfDependenciesBeforeEot).
    w.alu(MOV | X1 | ALL, NULL.ty(Ud), &[FLAG]);
    w.alu(MOV | X8 | ALL, grf(w.ts, Ud), &[grf(0, Ud)]);
    w.send(X1 | ALL, SPAWN, NULL, grf(w.ts, Ud), None, 1 << 31 | 0x0200_0010);
    Ok(Kernel { code: w.code, lanes, width, consts, slm, barrier })
}

/// Un confronto, e lo stesso a operandi scambiati.
fn compare(o: B) -> Option<(u128, u128)> {
    Some(match o {
        B::Eq | B::FEq => (EQ, EQ),
        B::Ne | B::FNe => (NE, NE),
        B::Lt | B::ILt | B::FLt => (LT, GT),
        B::Ge | B::IGe | B::FGe => (GE, LE),
        _ => return None,
    })
}
