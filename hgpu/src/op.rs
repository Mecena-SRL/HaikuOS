//! Le operazioni della lingua e il loro significato, scritto una volta sola in `eval`: lo usano
//! l'interprete, la semplificazione delle costanti, il compilatore e le prove dei traduttori.
//!
//! I registri hanno 32 bit e nessun tipo: il tipo sta nell'operazione. Quelle con `F` lavorano su
//! float IEEE binary32, quelle con `I` su interi con segno, le altre su interi senza segno o bit.
//! I confronti danno `!0` (vero) o `0`; una condizione è vera quando è diversa da zero.
//!
//! Precisione: `FAdd`, `FSub` e `FMul` arrotondano al più vicino ovunque (una scheda può azzerare
//! i subnormali). `FMad`, `FDiv`, `FSqrt`, `FRcp`, `FRsq`, `FExp2`, `FLog2`, `FSin` e `FCos` possono
//! cambiare negli ultimi bit da una scheda all'altra: chi vuole pixel identici ovunque le evita.

use crate::math::{self, Conto};

/// Un registro a 32 bit del programma. Sono virtuali: ogni traduttore li porta su quelli veri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct R(pub u32);

/// Dove stanno i dati di una lettura o scrittura. Indirizzi in byte, allineati a 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mem {
    /// Buffer legato al lancio.
    Buf(u8),
    /// Memoria del blocco di fili, a zero all'inizio di ogni blocco.
    Group,
}

/// Valori che la scheda dà a ogni filo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sys {
    /// Indice del filo nel lavoro intero: blocco × fili per blocco + posto nel blocco.
    Gid,
    /// Posto del filo nel suo blocco.
    Lid,
    /// Indice del blocco.
    Group,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Mov,
    Not,
    /// Bit a uno.
    Ones,
    /// Posto del bit a uno più alto e più basso; `!0` se non ce n'è.
    Msb,
    Lsb,
    /// Bit in ordine inverso.
    Rev,
    FNeg,
    FAbs,
    FFloor,
    FCeil,
    FTrunc,
    /// Al più vicino, a metà strada al pari.
    FRound,
    FSqrt,
    FRcp,
    FRsq,
    FExp2,
    FLog2,
    FSin,
    FCos,
    /// Da float a intero: tronca, si ferma ai limiti, NaN dà zero.
    FToI,
    FToU,
    IToF,
    UToF,
    /// Da float a mezzo float nei 16 bit bassi, e ritorno.
    FToH,
    HToF,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    /// Metà alta del prodotto a 64 bit.
    MulHi,
    IMulHi,
    /// Divisione e resto: per zero danno `!0`. Con segno troncano verso zero.
    Div,
    IDiv,
    Rem,
    IRem,
    And,
    Or,
    Xor,
    /// Scorrimenti: conta solo `b & 31`. `Sar` ripete il segno.
    Shl,
    Shr,
    Sar,
    Eq,
    Ne,
    Lt,
    Ge,
    ILt,
    IGe,
    Min,
    Max,
    IMin,
    IMax,
    FAdd,
    FSub,
    FMul,
    FDiv,
    /// Con un NaN danno l'altro operando.
    FMin,
    FMax,
    /// Falsi se c'è un NaN, tranne `FNe` che è vero.
    FEq,
    FNe,
    FLt,
    FGe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriOp {
    /// a × b + c.
    Mad,
    /// a × b + c, arrotondato una o due volte: decide la scheda.
    FMad,
    /// `a` vero? b : c.
    Sel,
}

/// Operazioni in un colpo solo sulla memoria: scrivono `eval(vecchio, v)` e danno il vecchio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtomOp {
    Add,
    And,
    Or,
    Xor,
    Min,
    Max,
    IMin,
    IMax,
    Swap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Const(R, u32),
    /// Parametro del lancio.
    Param(R, u8),
    Sys(R, Sys),
    Un(UnOp, R, R),
    Bin(BinOp, R, R, R),
    Tri(TriOp, R, R, R, R),
    /// d = mem[indirizzo].
    Load(R, Mem, R),
    /// mem[indirizzo] = v.
    Store(Mem, R, R),
    /// d = vecchio, mem[indirizzo] = eval(vecchio, v).
    Atom(AtomOp, R, Mem, R, R),
    /// d = vecchio; se è uguale al primo valore, mem[indirizzo] = secondo.
    Cas(R, Mem, R, R, R),
    /// Tutti i fili del blocco arrivano qui, e ognuno vede ciò che gli altri hanno scritto.
    Barrier,
    Loop,
    /// Esce dal ciclo più vicino, o passa al giro dopo.
    BreakIf(R),
    NextIf(R),
    EndLoop,
    If(R),
    Else,
    EndIf,
}

impl Op {
    /// Registro scritto.
    pub fn dst(&self) -> Option<R> {
        match *self {
            Op::Const(d, _) | Op::Param(d, _) | Op::Sys(d, _) | Op::Un(_, d, _) | Op::Bin(_, d, ..) | Op::Tri(_, d, ..) | Op::Load(d, ..) | Op::Atom(_, d, ..) | Op::Cas(d, ..) => Some(d),
            _ => None,
        }
    }

    /// Registri letti.
    pub fn src(&self) -> impl Iterator<Item = R> {
        match *self {
            Op::Un(_, _, a) | Op::Load(_, _, a) | Op::BreakIf(a) | Op::NextIf(a) | Op::If(a) => [Some(a), None, None],
            Op::Bin(_, _, a, b) | Op::Store(_, a, b) | Op::Atom(_, _, _, a, b) => [Some(a), Some(b), None],
            Op::Tri(_, _, a, b, c) | Op::Cas(_, _, a, b, c) => [Some(a), Some(b), Some(c)],
            _ => [None; 3],
        }
        .into_iter()
        .flatten()
    }

    /// Cambia tutti i registri, letti e scritti.
    pub(crate) fn map(&mut self, f: impl Fn(R) -> R) {
        match self {
            Op::Const(d, _) | Op::Param(d, _) | Op::Sys(d, _) => *d = f(*d),
            Op::BreakIf(a) | Op::NextIf(a) | Op::If(a) => *a = f(*a),
            Op::Un(_, d, a) | Op::Load(d, _, a) | Op::Store(_, d, a) => (*d, *a) = (f(*d), f(*a)),
            Op::Bin(_, d, a, b) | Op::Atom(_, d, _, a, b) => (*d, *a, *b) = (f(*d), f(*a), f(*b)),
            Op::Tri(_, d, a, b, c) | Op::Cas(d, _, a, b, c) => (*d, *a, *b, *c) = (f(*d), f(*a), f(*b), f(*c)),
            Op::Barrier | Op::Loop | Op::EndLoop | Op::Else | Op::EndIf => {}
        }
    }

    pub(crate) fn set_dst(&mut self, r: R) {
        match self {
            Op::Const(d, _) | Op::Param(d, _) | Op::Sys(d, _) | Op::Un(_, d, _) | Op::Bin(_, d, ..) | Op::Tri(_, d, ..) | Op::Load(d, ..) | Op::Atom(_, d, ..) | Op::Cas(d, ..) => *d = r,
            _ => {}
        }
    }

    /// Memoria toccata.
    pub fn mem(&self) -> Option<Mem> {
        match *self {
            Op::Load(_, m, _) | Op::Store(m, ..) | Op::Atom(_, _, m, ..) | Op::Cas(_, m, ..) => Some(m),
            _ => None,
        }
    }
}

const fn yes(c: bool) -> u32 {
    if c {
        !0
    } else {
        0
    }
}

impl UnOp {
    pub fn eval(self, a: u32) -> u32 {
        let f = f32::from_bits(a);
        match self {
            UnOp::Mov => a,
            UnOp::Not => !a,
            UnOp::Ones => a.count_ones(),
            UnOp::Msb => a.checked_ilog2().unwrap_or(!0),
            UnOp::Lsb => if a == 0 { !0 } else { a.trailing_zeros() },
            UnOp::Rev => a.reverse_bits(),
            UnOp::FNeg => a ^ math::SIGN,
            UnOp::FAbs => a & !math::SIGN,
            UnOp::FTrunc => math::trunc(a),
            UnOp::FSqrt => math::sqrt(a),
            UnOp::FRcp => (1.0 / f).to_bits(),
            UnOp::FRsq => (1.0 / f32::from_bits(math::sqrt(a))).to_bits(),
            UnOp::FToI => f as i32 as u32,
            UnOp::FToU => f as u32,
            UnOp::IToF => (a as i32 as f32).to_bits(),
            UnOp::UToF => (a as f32).to_bits(),
            UnOp::FFloor => math::floor(&mut Conto, a),
            UnOp::FCeil => math::ceil(&mut Conto, a),
            UnOp::FRound => math::round(&mut Conto, a),
            UnOp::FExp2 => math::exp2(&mut Conto, a),
            UnOp::FLog2 => math::log2(&mut Conto, a),
            UnOp::FSin => math::sin(&mut Conto, a),
            UnOp::FCos => math::cos(&mut Conto, a),
            UnOp::FToH => math::to_half(&mut Conto, a),
            UnOp::HToF => math::from_half(&mut Conto, a),
        }
    }
}

impl BinOp {
    pub fn eval(self, a: u32, b: u32) -> u32 {
        let (x, y) = (a as i32, b as i32);
        let (f, g) = (f32::from_bits(a), f32::from_bits(b));
        match self {
            BinOp::Add => a.wrapping_add(b),
            BinOp::Sub => a.wrapping_sub(b),
            BinOp::Mul => a.wrapping_mul(b),
            BinOp::MulHi => ((a as u64 * b as u64) >> 32) as u32,
            BinOp::IMulHi => ((x as i64 * y as i64) >> 32) as u32,
            BinOp::Div => a.checked_div(b).unwrap_or(!0),
            BinOp::Rem => a.checked_rem(b).unwrap_or(!0),
            BinOp::IDiv => if b == 0 { !0 } else { x.wrapping_div(y) as u32 },
            BinOp::IRem => if b == 0 { !0 } else { x.wrapping_rem(y) as u32 },
            BinOp::And => a & b,
            BinOp::Or => a | b,
            BinOp::Xor => a ^ b,
            BinOp::Shl => a << (b & 31),
            BinOp::Shr => a >> (b & 31),
            BinOp::Sar => (x >> (b & 31)) as u32,
            BinOp::Eq => yes(a == b),
            BinOp::Ne => yes(a != b),
            BinOp::Lt => yes(a < b),
            BinOp::Ge => yes(a >= b),
            BinOp::ILt => yes(x < y),
            BinOp::IGe => yes(x >= y),
            BinOp::Min => a.min(b),
            BinOp::Max => a.max(b),
            BinOp::IMin => x.min(y) as u32,
            BinOp::IMax => x.max(y) as u32,
            BinOp::FAdd => (f + g).to_bits(),
            BinOp::FSub => (f - g).to_bits(),
            BinOp::FMul => (f * g).to_bits(),
            BinOp::FDiv => (f / g).to_bits(),
            // Scritte per esteso: con +0 e -0 vince sempre il secondo, come `minps` a operandi scambiati.
            BinOp::FMin => if g.is_nan() || f < g { a } else { b },
            BinOp::FMax => if g.is_nan() || f > g { a } else { b },
            BinOp::FEq => yes(f == g),
            BinOp::FNe => yes(f != g),
            BinOp::FLt => yes(f < g),
            BinOp::FGe => yes(f >= g),
        }
    }
}

impl TriOp {
    pub fn eval(self, a: u32, b: u32, c: u32) -> u32 {
        match self {
            TriOp::Mad => a.wrapping_mul(b).wrapping_add(c),
            TriOp::FMad => math::fma(f32::from_bits(a), f32::from_bits(b), f32::from_bits(c)).to_bits(),
            TriOp::Sel => if a != 0 { b } else { c },
        }
    }
}

impl AtomOp {
    pub fn eval(self, old: u32, v: u32) -> u32 {
        let o = match self {
            AtomOp::Add => BinOp::Add,
            AtomOp::And => BinOp::And,
            AtomOp::Or => BinOp::Or,
            AtomOp::Xor => BinOp::Xor,
            AtomOp::Min => BinOp::Min,
            AtomOp::Max => BinOp::Max,
            AtomOp::IMin => BinOp::IMin,
            AtomOp::IMax => BinOp::IMax,
            AtomOp::Swap => return v,
        };
        o.eval(old, v)
    }
}
