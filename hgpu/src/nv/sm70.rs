//! Istruzioni di Turing (GTX 16 e RTX 20, SM 7.5) e Ampere (RTX 30, SM 8.6). Codifiche, tempi e attese
//! dal compilatore NAK di Mesa (`sm70_encode.rs`, `sm75_instr_latencies.rs`, `sm80_instr_latencies.rs`,
//! MIT), confrontate col compilatore vecchio di nouveau (`nv50_ir_emit_gv100.cpp`, MIT).
//!
//! Un'istruzione è di 16 byte, attese comprese. Ogni filo sa da sé a che punto è: chi si separa a un ramo
//! non si riunisce più finché non lo dice il programma. `BSSY` scrive in uno di sedici registri quali fili
//! si aspettano, a `BSYNC` si aspettano, e `BREAK` toglie chi se ne va per un'altra strada.

use super::*;
use crate::{shape::Same, AtomOp};

// Istruzioni di calcolo; da `FLO` in su ci mettono un tempo loro.
const MOV: u128 = 0x002;
const SEL: u128 = 0x007;
const FMNMX: u128 = 0x009;
const FSETP: u128 = 0x00b;
const ISETP: u128 = 0x00c;
const IADD3: u128 = 0x010;
const LOP3: u128 = 0x012;
const IMNMX: u128 = 0x017;
const SHF: u128 = 0x019;
const FMUL: u128 = 0x020;
const FADD: u128 = 0x021;
const FFMA: u128 = 0x023;
const IMAD: u128 = 0x024;
/// Prodotto e somma a 64 bit.
const WIDE: u128 = 0x025;
const FLO: u128 = 0x100;
const BREV: u128 = 0x101;
const F2F: u128 = 0x104;
const F2I: u128 = 0x105;
const I2F: u128 = 0x106;
const FRND: u128 = 0x107;
const MUFU: u128 = 0x108;
const POPC: u128 = 0x109;
// I loro bit in più.
const NEG_A: u128 = 1 << 72;
const NEG_B: u128 = 1 << 63;
const SIGNED: u128 = 1 << 73; // prodotti, minimi e massimi
const MUL: u128 = 7 << 81 | 15 << 87;
const LOGIC: u128 = 7 << 81 | 15 << 87;
const MIN: u128 = 7 << 87; // IMNMX e FMNMX
const MAX: u128 = 15 << 87;
const LEFT: u128 = 2 << 73 | 1 << 75;
const RIGHT: u128 = 3 << 73 | 1 << 75 | 1 << 76 | 1 << 80; // il primo operando è la metà bassa, vuota
const WORDS: u128 = 2 << 75 | 2 << 84; // conversioni: da 32 bit a 32 bit
const TRUNC: u128 = 3 << 78;
const NAN_ZERO: u128 = 1 << 77;

/// Una somma: il riporto va nel predicato `out` ed entra, se non è `NONE`, da `from`.
const fn add(out: u64, from: u64) -> u128 {
    15 << 77 | (out as u128) << 81 | 7 << 84 | (from as u128) << 87 | ((from != NONE) as u128) << 74
}
const NONE: u64 = PT | NOT;
const ADD: u128 = add(PT, NONE);
/// Il predicato del riporto.
const OVER: u64 = 2;

/// Un'istruzione intera, che si esegue sempre.
const fn op(code: u128) -> u128 {
    code | (PT as u128) << 12
}
/// La stessa, solo se il predicato è vero.
const fn when(word: u128, p: u64) -> u128 {
    word ^ ((PT ^ p) as u128) << 12
}
/// Il registro che riceve.
const fn to(d: u8) -> u128 {
    (d as u128) << 16
}
const S2R: u128 = op(0x919);
const NOP: u128 = op(0x918);
const BRA: u128 = op(0x947) | 7 << 87;
const EXIT: u128 = op(0x94d) | 7 << 87;
/// Un incontro: vuoto, i fili che ci sono adesso, l'attesa, chi se ne va.
const BCLEAR: u128 = op(0x355) | to(RZ) | 1 << 84;
const BSSY: u128 = op(0x945) | 7 << 87;
const BSYNC: u128 = op(0x941) | 7 << 87;
/// La sua condizione è un predicato che legge, come `SEL`.
const BREAK: u128 = op(0x942);
/// Tutti e 32 i fili si aspettano qui.
const WARPSYNC: u128 = op(0x948) | 0xffff_ffff << 32 | 7 << 87;
// Memoria: `G` i buffer, un registro più una coppia uguale per tutti i fili, `S` la memoria del blocco.
const FAR: u128 = 1 << 72 | 1 << 84 | 1 << 91;
const NEAR: u128 = 1 << 91;
const WORD: u128 = 4 << 73;
const LDG: u128 = op(0x981) | FAR | WORD | 7 << 81;
const STG: u128 = op(0x986) | FAR | WORD;
const LDS: u128 = op(0x984) | NEAR | WORD | 63 << 32;
const STS: u128 = op(0x988) | NEAR | WORD | 63 << 64;
const ATOMG: u128 = op(0x9a8) | FAR | 7 << 81;
/// Senza il valore di prima.
const REDG: u128 = op(0x98e) | FAR | to(RZ);
const ATOMS: u128 = op(0x98c) | NEAR | 63 << 64;
/// L'indirizzo è una coppia di registri.
const CASG: u128 = op(0x3a9) | 1 << 72 | 1 << 84 | 7 << 81;
const CASS: u128 = op(0x38d);
/// Due parole degli argomenti in una coppia uguale per tutti.
const ULDC: u128 = op(0xab9) | 5 << 73;
const BAR: u128 = op(0xb1d);
/// Ciò che si è scritto lo vedono gli altri fili del blocco; con `2 << 76` tutta la scheda.
const MEMBAR: u128 = op(0x992);
/// Le copie vicine ai fili: manda via ciò che si è scritto, dimentica ciò che si è letto.
const FLUSH: u128 = op(0x98f) | (RZ as u128) << 24 | 7 << 87;
const FORGET: u128 = op(0x98f) | (RZ as u128) << 24 | 4 << 87;

/// Un incontro: l'istruzione `BSSY`, da completare con l'arrivo, e il suo registro.
type Meet = Option<(usize, u8)>;

/// Gli incontri nel punto dove si è arrivati.
#[derive(Clone, Copy, Default)]
struct Here {
    /// Registri che servono a chi sta fuori, o a chi intanto fa l'altra metà del ramo.
    busy: u16,
    /// Registri usati da quando si è aperto l'ultimo ramo o ciclo.
    seen: u16,
    /// I fili si sono separati senza un incontro, perché i registri erano finiti: possono essere in due
    /// punti qualunque, e due incontri con lo stesso registro si confonderebbero.
    alone: bool,
}

/// Un ramo o un ciclo aperto.
struct Open {
    before: Here,
    /// L'incontro alla fine, e quello alla fine di ogni giro.
    meet: Meet,
    turn: Meet,
    /// La prima istruzione di un ciclo.
    top: Option<usize>,
    /// Salti da completare: fuori (o all'«altrimenti»), e alla fine del giro.
    out: Vec<usize>,
    next: Vec<usize>,
}

#[derive(Default)]
pub struct New {
    open: Vec<Open>,
    here: Here,
    /// Buffer che nessuno cambia.
    still: u8,
    /// Da qualche parte i fili restano separati: dove possono riunirsi prima di aspettare gli altri.
    lost: bool,
    /// Il predicato dell'ultima lettura.
    turn: u64,
    calls: Vec<usize>,
}

impl Chip for New {
    const GUARD: u32 = 12;
    const JUMP: u32 = 5;
    const SOON: u32 = 5;
    const AGAIN: u32 = 2;
    const REUSE: u32 = 2;
    const KEPT: u32 = 2;

    fn start(w: &mut W<Self>) {
        let ops = w.ops;
        for b in 0..w.bufs as u8 {
            let uses = || ops.iter().filter(move |o| o.mem() == Some(Mem::Buf(b)));
            if uses().next().is_some() {
                let u = UREG + 2 * b as usize;
                w.raw(ULDC | (2 * b as u128) << 16 | (w.buffer(b).0 as u128) << 40, Fixed, &[u, u + 1], &[]);
            }
            // Con una barriera un altro nome della stessa memoria potrebbe cambiarla.
            let calm = uses().all(|o| matches!(o, Op::Load(..))) && !ops.contains(&Op::Barrier);
            w.chip.still |= (calm as u8) << b;
        }
        if w.shared > 0 {
            // Il compilatore di NVIDIA non tocca la memoria del blocco prima di un incontro.
            let m = w.meet(Same::No);
            w.join(m);
            w.chip.here = Here::default();
        }
    }

    fn who(w: &mut W<Self>, d: u8, what: u32) {
        w.raw(S2R | to(d) | (what as u128) << 72, Late, &[d as usize], &[]);
    }

    fn mov(w: &mut W<Self>, d: u8, a: Arg) {
        if a != V(d) {
            w.form(MOV, d, None, a, None, 15 << 72);
        }
    }

    fn alu(w: &mut W<Self>, o: B, d: u8, a: u8, b: Arg, back: bool) {
        let neg = if back { NEG_A } else { NEG_B };
        let zero = Some(V(RZ));
        let (op, c, more) = match o {
            B::Shl => (SHF, zero, LEFT),
            B::Shr => return w.form(SHF, d, Some(RZ), b, Some(V(a)), RIGHT),
            B::Sar => return w.form(SHF, d, Some(RZ), b, Some(V(a)), RIGHT ^ 1 << 73),
            B::Add => (IADD3, zero, ADD),
            B::Sub => (IADD3, zero, ADD | neg),
            B::Mul => (IMAD, zero, MUL),
            B::MulHi | B::IMulHi => {
                let t = w.temp(2);
                w.form(WIDE, t, Some(a), b, zero, if o == B::MulHi { MUL } else { MUL | SIGNED });
                return Self::mov(w, d, V(t + 1));
            }
            B::And => (LOP3, zero, LOGIC | 0xc0 << 72),
            B::Or => (LOP3, zero, LOGIC | 0xfc << 72),
            B::Xor => (LOP3, zero, LOGIC | 0x3c << 72),
            B::Min => (IMNMX, None, MIN),
            B::Max => (IMNMX, None, MAX),
            B::IMin => (IMNMX, None, MIN | SIGNED),
            B::IMax => (IMNMX, None, MAX | SIGNED),
            B::FAdd | B::FSub => {
                // Ciò che non è un registro va al terzo posto.
                let more = if o == B::FSub { neg } else { 0 };
                return if let V(_) = b { w.form(FADD, d, Some(a), b, None, more) } else { w.form(FADD, d, Some(a), V(RZ), Some(b), more) };
            }
            B::FMul => (FMUL, zero, 4 << 84),
            B::FMin => (FMNMX, None, MIN),
            B::FMax => (FMNMX, None, MAX),
            _ => return,
        };
        w.form(op, d, Some(a), b, c, more);
    }

    fn mad(w: &mut W<Self>, o: T, d: u8, a: Arg, b: Arg, c: Arg, neg: bool) {
        let (a, b) = if matches!(a, V(_)) { (a, b) } else { (b, a) };
        let a = w.hold(a);
        // Uno solo può non essere un registro.
        let c = if matches!(b, V(_)) { c } else { V(w.hold(c)) };
        let (op, more) = if o == T::FMad { (FFMA, if neg { NEG_A } else { 0 }) } else { (IMAD, MUL) };
        w.form(op, d, Some(a), b, Some(c), more);
    }

    fn un(w: &mut W<Self>, o: U, d: u8, a: Arg) {
        let (op, more) = match o {
            U::Not => return w.form(LOP3, d, Some(RZ), a, Some(V(RZ)), LOGIC | 0x33 << 72),
            U::Ones => (POPC, 0),
            U::Msb => (FLO, 7 << 81),
            U::Rev => (BREV, 0),
            U::Lsb => {
                let t = w.temp(1);
                w.form(BREV, t, None, a, None, 0);
                return w.form(FLO, d, None, V(t), None, 7 << 81 | 1 << 74); // gli zeri davanti
            }
            U::FExp2 => (MUFU, 2 << 74),
            U::FLog2 => (MUFU, 3 << 74),
            U::FRcp => (MUFU, 4 << 74),
            U::FRsq => (MUFU, 5 << 74),
            U::FSqrt => (MUFU, 8 << 74),
            U::FRound => (FRND, WORDS),
            U::FFloor => (FRND, WORDS | 1 << 78),
            U::FCeil => (FRND, WORDS | 2 << 78),
            U::FTrunc => (FRND, WORDS | TRUNC),
            U::FToI => (F2I, WORDS | TRUNC | NAN_ZERO | 1 << 72),
            U::FToU => (F2I, WORDS | TRUNC | NAN_ZERO),
            U::IToF => (I2F, WORDS | 1 << 74),
            U::UToF => (I2F, WORDS),
            U::HToF => (F2F, 2 << 75 | 1 << 84),
            U::FToH => (F2F, 1 << 75 | 2 << 84),
            _ => return,
        };
        w.form(op, d, None, a, None, more);
    }

    fn div(w: &mut W<Self>, d: u8, a: u8, b: u8) {
        let (z, t, n, r) = (w.temp(2), w.temp(2), w.temp(1), w.temp(1));
        let (high, q) = (z + 1, t + 1);
        Self::un(w, U::UToF, high, V(b));
        Self::un(w, U::FRcp, high, V(high));
        Self::alu(w, B::FMul, high, high, K(0x4f7f_fffe), false); // 2^32, appena sotto
        Self::un(w, U::FToU, high, V(high));
        Self::alu(w, B::Sub, n, b, V(RZ), true);
        Self::alu(w, B::Mul, r, high, V(n), false);
        Self::mov(w, z, V(RZ));
        w.form(WIDE, z, Some(high), V(r), Some(V(z)), MUL);
        w.form(WIDE, t, Some(a), V(high), Some(V(RZ)), MUL);
        Self::mad(w, T::Mad, r, V(q), V(n), V(a), false);
        for last in [false, true] {
            Self::check(w, false, IGE, TEST, r, V(b));
            w.form(IADD3, q, Some(q), V(RZ), Some(V(RZ)), add(PT, TEST));
            if !last {
                Self::alu(w, B::Add, t, r, V(n), false);
                Self::sel(w, r, TEST, t, V(r));
            }
        }
        Self::check(w, false, INE, TEST, b, V(RZ));
        Self::sel(w, d, TEST, q, K(!0));
    }

    fn check(w: &mut W<Self>, float: bool, how: u64, p: u64, a: u8, b: Arg) {
        let more = (p as u128) << 81 | 7 << 84 | 7 << 87;
        if float {
            w.form(FSETP, 0, Some(a), b, None, more | (how as u128) << 76);
        } else {
            w.form(ISETP, 0, Some(a), b, None, more | 7 << 68 | (how as u128 & 1) << 73 | (how as u128 >> 1) << 76);
        }
    }

    fn set(w: &mut W<Self>, float: bool, how: u64, d: u8, a: u8, b: Arg) {
        Self::check(w, float, how, TEST, a, b);
        Self::sel(w, d, TEST | NOT, RZ, K(!0));
    }

    fn sel(w: &mut W<Self>, d: u8, p: u64, a: u8, b: Arg) {
        w.form(SEL, d, Some(a), b, None, (p as u128) << 87);
    }

    fn mem(w: &mut W<Self>, op: &Op) {
        match *op {
            Op::Load(d, m, a) => {
                let d = w.out(d);
                if let Mem::Buf(b) = m {
                    // A chi è fuori dai limiti la scheda dà zero da sé. Ognuna col suo predicato: rifarlo vuol
                    // dire aspettare chi lo sta leggendo.
                    w.chip.turn = (w.chip.turn + 1) % 5;
                    let (a, p) = w.reach(m, a, RZ, OVER + w.chip.turn);
                    let word = LDG | to(d) | w.order(b) | (b as u128) << 33 | ((PT ^ p) as u128) << 64;
                    w.touch(word, m, a, d, &[PRED + p as usize]);
                } else {
                    let (a, p) = w.reach(m, a, d, TEST);
                    w.touch(when(LDS | to(d), p), m, a, d, &[]);
                }
            }
            Op::Store(m, a, v) => {
                let v = w.hold(w.arg(v));
                let (a, p) = w.reach(m, a, RZ, TEST);
                let word = if let Mem::Buf(b) = m { STG | w.order(b) | (b as u128) << 65 } else { STS };
                w.touch(when(word | (v as u128) << 32, p), m, a, RZ, &[v as usize]);
            }
            Op::Atom(o, d, m, a, v) => {
                let d = if w.reads[d.0 as usize] > 0 { w.out(d) } else { RZ };
                let v = w.apart(w.arg(v), d);
                let (a, p) = w.reach(m, a, d, TEST);
                let code = [0, 5, 6, 7, 1, 2, 1, 2, 8][o as usize] << 87 | (matches!(o, AtomOp::IMin | AtomOp::IMax) as u128) << 73;
                let word = match m {
                    Mem::Group => ATOMS | to(d) | code,
                    Mem::Buf(b) => {
                        w.order(b) | (b as u128) << 65 | if d != RZ {
                            ATOMG | to(d) | code
                        } else if o == AtomOp::Swap {
                            STG
                        } else {
                            REDG | code
                        }
                    }
                };
                w.touch(when(word | (v as u128) << 32, p), m, a, d, &[v as usize]);
            }
            Op::Cas(d, m, a, old, new) => {
                let d = w.out(d);
                let (old, new) = (w.apart(w.arg(old), d), w.apart(w.arg(new), d));
                let (mut a, p) = w.reach(m, a, d, TEST);
                let word = if let Mem::Buf(b) = m {
                    let (t, at) = (w.temp(2), w.buffer(b).0);
                    w.form(IADD3, t, Some(a), C(at), Some(V(RZ)), add(OVER, NONE));
                    w.form(IADD3, t + 1, Some(RZ), C(at + 1), Some(V(RZ)), add(PT, OVER));
                    a = t;
                    CASG | w.order(b)
                } else {
                    CASS
                };
                let mut s = vec![old as usize, new as usize];
                if let Mem::Buf(_) = m {
                    s.push(a as usize + 1);
                }
                w.touch(when(word | to(d) | (old as u128) << 32 | (new as u128) << 64, p), Mem::Group, a, d, &s);
            }
            _ => {
                let bufs = w.bufs > 0;
                if bufs {
                    w.rest(FLUSH, 11);
                }
                w.rest(MEMBAR | if bufs { 2 << 76 } else { 0 }, 6);
                let i = w.stop(NOP);
                w.chip.calls.push(i);
                let i = w.rest(BAR, 6);
                w.code[i].1 |= 1 << 4; // intanto lavorano gli altri
                if bufs {
                    w.rest(FORGET, 11);
                }
            }
        }
    }

    fn flow(w: &mut W<Self>, op: &Op) {
        let before = w.chip.here;
        match op {
            Op::If(_) | Op::Loop => {
                w.chip.here.seen = 0;
                let mut o = Open { before, meet: None, turn: None, top: None, out: vec![], next: vec![] };
                if *op == Op::Loop {
                    o.meet = w.meet(w.shapes.quit[w.at]);
                    o.top = Some(w.code.len());
                    if w.skips() {
                        o.turn = w.meet(w.shapes.fork[w.at]);
                    }
                } else {
                    o.meet = w.meet(w.shapes.fork[w.at]);
                    o.out.push(w.stop(when(BRA, FLAG | NOT)));
                }
                w.chip.open.push(o);
            }
            Op::BreakIf(_) | Op::NextIf(_) => {
                let quit = matches!(op, Op::BreakIf(_));
                let Some(at) = w.chip.open.iter().rposition(|o| o.top.is_some()) else { return };
                // Chi salta non arriva più agli incontri che si lascia dietro. Prima quelli più dentro: chi aspettava
                // in uno più fuori riparte, e i registri di quelli dentro li usa di nuovo.
                let turn = w.chip.open[at].turn.filter(|_| quit);
                let left: Vec<u8> = w.chip.open[at + 1..].iter().rev().map(|o| o.meet).chain([turn]).flatten().map(|m| m.1).collect();
                for b in left {
                    w.raw(BREAK | to(b) | (FLAG as u128) << 87, Stop, &[], &[PRED + FLAG as usize]);
                    w.hold = 1;
                }
                let i = w.stop(when(BRA, FLAG));
                let o = &mut w.chip.open[at];
                if quit { &mut o.out } else { &mut o.next }.push(i);
            }
            _ => {
                let Some(mut o) = w.chip.open.pop() else { return };
                if *op == Op::Else {
                    let i = w.stop(BRA);
                    w.land(&o.out);
                    o.out = vec![i];
                    if o.meet.is_some() {
                        // Le due metà vanno avanti un po' per uno.
                        w.chip.here = Here { busy: before.busy | before.seen, alone: false, ..before };
                    }
                    return w.chip.open.push(o);
                }
                if let Some(top) = o.top {
                    w.land(&o.next);
                    w.join(o.turn);
                    let i = w.stop(BRA);
                    w.aim(i, top);
                }
                w.land(&o.out);
                w.join(o.meet);
                let alone = if o.meet.is_some() { o.before.alone } else { before.alone };
                w.chip.here = Here { busy: o.before.busy, seen: o.before.seen | before.seen, alone };
            }
        }
    }

    fn exit(w: &mut W<Self>, p: u64) {
        w.stop(when(EXIT, p));
    }

    fn pack(mut w: W<Self>) -> Option<Vec<u32>> {
        if w.chip.lost {
            w.chip.calls.iter().for_each(|i| w.code[*i].0 = WARPSYNC);
        }
        w.code.last_mut()?.1 |= Self::JUMP as u64;
        let words = |(word, wait): &(u128, u64)| {
            let v = word | (*wait as u128) << 105;
            [0, 32, 64, 96].map(|k| (v >> k) as u32)
        };
        Some(w.code.iter().flat_map(words).collect())
    }
}

impl W<'_, New> {
    fn raw(&mut self, word: u128, pace: Pace, d: &[usize], s: &[usize]) -> usize {
        self.put(word, pace, d, s)
    }

    /// Un salto, o un'attesa tra i fili.
    fn stop(&mut self, word: u128) -> usize {
        self.raw(word, Stop, &[], &[])
    }

    /// Un'attesa che tiene per sé `cycles` cicli; dopo, il compilatore di NVIDIA ne mette sempre due di
    /// niente.
    fn rest(&mut self, word: u128, cycles: u32) -> usize {
        let i = self.stop(word);
        self.hold = cycles;
        self.raw(NOP, Fixed, &[], &[]);
        self.hold = 2;
        i
    }

    /// L'istruzione `i` porta a `to`: parole di 32 bit, contate da quella dopo.
    fn aim(&mut self, i: usize, to: usize) {
        let by = 4 * (to as i64 - i as i64 - 1);
        self.code[i].0 |= (by as u128 & 0xffff_ffff_ffff) << 34;
    }

    /// Questi salti arrivano qui.
    fn land(&mut self, all: &[usize]) {
        all.iter().for_each(|i| self.aim(*i, self.code.len()));
    }

    /// I fili di `same` si separano: si dice dove si riuniranno. Niente se vanno insieme, o se non c'è più
    /// un registro.
    fn meet(&mut self, same: Same) -> Meet {
        if same == Same::All || same == Same::Near && self.near {
            return None;
        }
        let here = &mut self.chip.here;
        let b = here.busy.trailing_ones() as u8;
        if here.alone || b > 15 {
            (here.alone, self.chip.lost) = (true, true);
            return None;
        }
        here.busy |= 1 << b;
        here.seen |= 1 << b;
        self.raw(BCLEAR | (b as u128) << 24, Fixed, &[], &[]);
        Some((self.raw(BSSY | to(b), Fixed, &[], &[]), b))
    }

    /// Qui ci si aspetta, e si va avanti insieme.
    fn join(&mut self, m: Meet) {
        if let Some((from, b)) = m {
            let i = self.raw(BSYNC | to(b), Fixed, &[], &[]);
            self.code[i].1 |= 1 << 4; // intanto lavorano gli altri
            self.hold = New::JUMP;
            self.land(&[from]);
        }
    }

    /// Un calcolo coi suoi operandi, che possono mancare: tra `b` e `c` uno solo può non essere un registro.
    fn form(&mut self, op: u128, d: u8, a: Option<u8>, b: Arg, c: Option<Arg>, more: u128) {
        let at = |v: Arg| match v {
            V(r) => (r as u128) << 32,
            C(w) => (w as u128) << 40,
            K(v) => (v as u128) << 32,
        };
        let reg = |v: Option<Arg>| if let Some(V(r)) = v { r } else { RZ };
        let pred = |lo: u32| PRED + (more >> lo & 7) as usize;
        // La forma dice dov'è ciò che non è un registro.
        let (form, rest) = match (b, c) {
            (V(r), Some(k @ (K(_) | C(_)))) => (if let K(_) = k { 2 } else { 3 }, (r as u128) << 64 | at(k)),
            _ => {
                let c = if let Some(V(r)) = c { r as u128 } else { 0 };
                (match b { V(_) => 1, K(_) => 4, C(_) => 5 }, c << 64 | at(b))
            }
        };
        let mut s = vec![a.unwrap_or(RZ) as usize, reg(Some(b)) as usize, reg(c) as usize];
        let mut out = vec![d as usize];
        match op {
            ISETP | FSETP => out[0] = pred(81),
            IADD3 => {
                out.push(pred(81));
                s.push(pred(87));
            }
            SEL => s.push(pred(87)),
            WIDE => {
                out.push(d as usize + 1);
                s.extend((s[2] != RZ as usize).then_some(s[2] + 1));
            }
            _ => {}
        }
        let word = self::op(op) | form << 9 | to(d) | (a.unwrap_or(0) as u128) << 24 | rest | more;
        self.raw(word, if op < FLO { Fixed } else { Late }, &out, &s);
    }

    /// Con quale ordine si tocca il buffer `b`: ciò che qualcuno scrive lo vede subito tutta la scheda, il
    /// resto può venire da una copia vicina.
    fn order(&self, b: u8) -> u128 {
        let code = if self.chip.still >> b & 1 == 1 {
            4
        } else if self.arch == Arch::Turing {
            10
        } else {
            7
        };
        code << 77
    }

    /// L'indirizzo `at` di `m` e il predicato, `p`, che dice se è nei limiti: se no in `d` resta zero.
    fn reach(&mut self, m: Mem, at: R, d: u8, p: u64) -> (u8, u64) {
        let i = self.whole(at);
        let size = match m {
            Mem::Buf(b) => C(self.buffer(b).1),
            Mem::Group if self.shapes.regs[at.0 as usize].top < self.shared => return (i, PT),
            Mem::Group => K(self.shared),
        };
        let i = self.apart(V(i), d);
        New::check(self, false, ILT, p, i, size);
        New::mov(self, d, V(RZ));
        (i, p)
    }

    /// Un accesso alla memoria: `word` va completata con l'indirizzo, `s` è ciò che legge oltre a quello.
    fn touch(&mut self, word: u128, m: Mem, a: u8, d: u8, s: &[usize]) {
        let mut all = vec![a as usize];
        all.extend(s);
        if let Mem::Buf(b) = m {
            all.extend([0, 1].map(|k| UREG + 2 * b as usize + k));
        }
        self.raw(word | (a as u128) << 24, Late, &[d as usize], &all);
    }
}
