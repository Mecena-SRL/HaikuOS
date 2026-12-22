//! Traduttore per le GPU AMD RDNA 1 e 2 (GFX10, dal 2019): la Radeon Pro 5300M e 5500M del MacBook
//! Pro 16", le Radeon RX 5000 e 6000, la Steam Deck. Codifiche confrontate con l'assemblatore di
//! LLVM (`tests/rdna.rs`); regole e difetti delle schede da Mesa (`src/amd/compiler/README-ISA.md`
//! e `aco_insert_NOPs.cpp`, Copyright © Valve Corporation, licenza MIT).
//!
//! Un'onda porta avanti 32 fili insieme, uno per corsia; `exec` dice quali sono accesi. Ogni filo ha
//! fino a 256 registri suoi, l'onda 106 uguali per tutti. Costanti e parametri si leggono da dove
//! stanno e non occupano registri dei fili.
//!
//! Senza memoria del blocco né barriere il blocco del programma non conta: ogni gruppo ha 64 fili,
//! due onde. `Kernel::width` dice sempre quanti fili porta un gruppo.
//!
//! Che cosa trova un'onda quando parte: v0 = posto di ogni filo nel gruppo, s0-s1 = indirizzo degli
//! argomenti, s2 = numero del gruppo. Gli argomenti sono `Kernel::words` parole (primo filo, primo
//! blocco, parametri), poi `Kernel::bufs` descrittori (`buffer`). I limiti li controlla la scheda:
//! fuori da un buffer si legge zero e non si scrive.

use crate::opt::{self, Target};
use crate::shape::{self, Near, Shape};
use crate::{math::SIGN, tgsi, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, R};
use alloc::{vec, vec::Vec};

/// Un programma tradotto e ciò che serve a lanciarlo.
pub struct Kernel {
    pub code: Vec<u32>,
    /// Fili di un gruppo.
    pub width: u32,
    /// Parole degli argomenti prima dei descrittori, e quanti descrittori.
    pub words: u32,
    pub bufs: u32,
    /// COMPUTE_PGM_RSRC1 e 2.
    pub rsrc: [u32; 2],
}

/// Parole davanti ai parametri: primo filo e primo blocco del lancio.
pub const HEAD: u32 = 2;

/// Il descrittore di un buffer: dove sta e quanti byte ha (a parole intere; zero = non c'è).
pub fn buffer(va: u64, bytes: u32) -> [u32; 4] {
    // Quattro componenti in ordine, 32 bit, forma di questa generazione, limiti contati in byte.
    [va as u32, (va >> 32) as u32 & 0xffff, bytes & !3, 0xfac | 22 << 12 | 1 << 24 | 3 << 28]
}

const TARGET: Target = Target {
    // La scheda ha seno e coseno, ma perdono precisione lontano da zero.
    native: |o| !matches!(o, Op::Un(U::FNeg | U::FAbs | U::FSin | U::FCos, ..) | Op::Bin(B::IDiv | B::Rem | B::IRem, ..)),
    imm: |o| matches!(o, Op::Const(..) | Op::Param(..) | Op::Sys(_, Sys::Lid | Sys::Group)),
    flat: true,
};

/// Un operando: registro del filo, registro dell'onda, costante.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arg {
    V(u32),
    S(u32),
    K(u32),
}
use Arg::{K, S, V};

/// Registri dell'onda con un mestiere: gli argomenti da `ARGS` in su, il risultato dei confronti,
/// quello che non esiste, le corsie accese.
const ARGS: u32 = 4;
const VCC: u32 = 106;
const NULL: u32 = 125;
const EXEC: u32 = 126;
/// Registri d'appoggio di ogni filo: cinque per i conti, tre per gli operandi (`hold`).
const SPARE: u32 = 8;

impl Arg {
    /// Come si scrive in un'istruzione, e la parola in coda se non ci sta dentro.
    fn code(self) -> (u32, Option<u32>) {
        // ½, 1, 2 e 4 coi due segni, 1/2π.
        const FLOATS: [u32; 9] = [0x3f00_0000, 0xbf00_0000, 0x3f80_0000, 0xbf80_0000, 0x4000_0000, 0xc000_0000, 0x4080_0000, 0xc080_0000, 0x3e22_f983];
        match self {
            V(r) => (256 + r, None),
            S(r) => (r, None),
            K(v @ 0..=64) => (128 + v, None),
            K(v @ 0xffff_fff0..) => (192 + v.wrapping_neg(), None),
            K(v) => FLOATS.iter().position(|f| *f == v).map_or((255, Some(v)), |i| (240 + i as u32, None)),
        }
    }
    fn nr(self) -> u32 {
        self.code().0 & 255
    }
}

// Istruzioni corte (`one`, `two`) e lunghe (`three`).
const MOV: u32 = 1;
const RCP: u32 = 42;
const FMUL: u32 = 8;
const FMIN: u32 = 15;
const MIN: u32 = 19;
const AND: u32 = 27;
const ADD: u32 = 37;
const SUB: u32 = 38;
const ADDC: u32 = 40;
const FMA: u32 = 0x14b;
const MUL: u32 = 0x169;
const MULHI: u32 = 0x16a;
const DIV_SCALE: u32 = 0x16d;
// Confronti: float; con 0x80 interi con segno, con 0xc0 senza.
const LT: u32 = 1;
const EQ: u32 = 2;
const LE: u32 = 3;
const GT: u32 = 4;
const NE: u32 = 5;
const GE: u32 = 6;
const NAN: u32 = 8;
const FNE: u32 = 13;
const INT: u32 = 0x80;
const UINT: u32 = 0xc0;
// Istruzioni dell'onda, già intere.
const NOP: u32 = 0xbf80_0000;
const END: u32 = 0xbf81_0000;
const EXECZ: u32 = 0xbf88_0000;
const EXECNZ: u32 = 0xbf89_0000;
const BARRIER: u32 = 0xbf8a_0000;
const WAIT: u32 = 0xbf8c_0000;
const PAD: u32 = 0xbf9f_0000;
/// Aspetta che gli accessi alla memoria abbiano letto i registri dell'onda.
const WAIT_READ: u32 = 0xbfa3_ffe3;
/// Aspetta che ciò che si è scritto sia arrivato.
const WAIT_STORES: u32 = 0xbbfd_0000;

const fn salu(op: u32, d: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | op << 23 | d << 16 | b << 8 | a
}
const fn smov(d: u32, a: u32) -> u32 {
    0xbe80_0300 | d << 16 | a
}
const SAND: u32 = 14;
const SOR: u32 = 16;
const SXOR: u32 = 18;
const SANDN: u32 = 20;

/// Un ramo o un ciclo aperto.
struct Open {
    /// Registro con le corsie da riaccendere; in un ciclo quello dopo ha chi passa al giro dopo.
    mask: u32,
    /// Prima istruzione del ciclo.
    start: usize,
    /// Qualcuno passa al giro dopo.
    next: bool,
    /// Salti che arrivano alla fine di questo pezzo.
    ends: Vec<usize>,
}

struct W<'a> {
    code: Vec<u32>,
    ops: &'a [Op],
    /// Operazione in corso.
    at: usize,
    /// Letture di ogni registro.
    reads: Vec<u32>,
    shapes: Vec<Shape>,
    /// Registro vero di ogni registro; da `temps` in su sono i valori di `Target::imm`.
    real: &'a [u16],
    temps: u16,
    fixed: Vec<Arg>,
    /// Primo registro d'appoggio, primo descrittore, prima maschera.
    t: u32,
    desc: u32,
    masks: u32,
    /// Il registro di cui `vcc` dice già se è vero.
    flag: Option<u16>,
    /// Letture non ancora arrivate, in ordine: dai buffer e dalla memoria del blocco.
    late: [Vec<Arg>; 2],
    open: Vec<Open>,
    /// Un gruppo ha più onde; il programma usa i buffer e la memoria del blocco.
    many: bool,
    mixed: bool,
    /// Un accesso alla memoria forse non ha ancora letto `exec`; dopo un accesso c'è stato un salto.
    busy: bool,
    crossed: bool,
    /// Un salto troppo lungo.
    far: bool,
}

impl W<'_> {
    fn arg(&self, r: R) -> Arg {
        let i = self.real[r.0 as usize];
        match i.checked_sub(self.temps) {
            Some(k) => self.fixed[k as usize],
            None => V(1 + i as u32),
        }
    }

    /// Aspetta le letture che servono: arrivano nell'ordine in cui sono partite.
    fn settle(&mut self, regs: &[Arg]) {
        let mut left = [63; 2];
        for (late, left) in self.late.iter_mut().zip(&mut left) {
            if let Some(k) = late.iter().rposition(|r| regs.contains(r)) {
                late.drain(..=k);
                *left = late.len().min(62) as u32;
            }
        }
        if left != [63; 2] {
            self.code.push(WAIT | left[0] & 15 | 7 << 4 | left[1] << 8 | left[0] >> 4 << 14);
        }
    }

    /// Un'istruzione dei fili; in coda la costante che non ci sta dentro.
    fn valu(&mut self, words: &[u32], d: Arg, s: &[Arg]) {
        self.settle(&[&[d], s].concat());
        self.code.extend(words);
        self.code.extend(s.iter().find_map(|a| a.code().1));
        self.busy = false;
    }

    fn one(&mut self, op: u32, d: Arg, a: Arg) {
        self.valu(&[0x7e00_0000 | d.nr() << 17 | op << 9 | a.code().0], d, &[a]);
    }

    /// Il secondo operando dev'essere un registro del filo: se no ci vuole la forma lunga.
    fn two(&mut self, op: u32, d: Arg, a: Arg, b: Arg) {
        match b {
            V(r) => self.valu(&[op << 25 | d.nr() << 17 | r << 9 | a.code().0], d, &[a, b]),
            _ => self.three(0x100 | op, d, &[a, b]),
        }
    }

    /// La forma lunga legge in tutto due valori tra registri dell'onda e costanti in coda, e di
    /// queste una sola: gli altri passano da un registro del filo.
    fn three(&mut self, op: u32, d: Arg, s: &[Arg]) {
        let mut s = s.to_vec();
        let mut seen: Vec<Arg> = Vec::new();
        for i in (0..s.len()).rev() {
            let (code, tail) = s[i].code();
            if code >= 128 && tail.is_none() || seen.contains(&s[i]) {
                continue;
            }
            if seen.len() == 2 || tail.is_some() && seen.iter().any(|a| a.code().1.is_some()) {
                s[i] = self.hold(s[i], i as u32);
            } else {
                seen.push(s[i]);
            }
        }
        let more = if op == DIV_SCALE { VCC << 8 } else { 0 };
        let srcs = s.iter().rev().fold(0, |w, a| w << 9 | a.code().0);
        self.valu(&[0xd400_0000 | op << 16 | more | d.nr(), srcs], d, &s);
    }

    /// Un valore in un registro del filo.
    fn hold(&mut self, a: Arg, slot: u32) -> Arg {
        if let V(_) = a {
            return a;
        }
        let t = V(self.t + 5 + slot);
        self.one(MOV, t, a);
        t
    }

    /// `vcc` = a `op` b, corsia per corsia.
    fn cmp(&mut self, op: u32, a: Arg, b: Arg) {
        match b {
            V(r) => self.valu(&[0x7c00_0000 | op << 17 | r << 9 | a.code().0], S(VCC), &[a, b]),
            _ => self.three(op, S(VCC), &[a, b]),
        }
    }

    /// d = `vcc` vero? yes : no.
    fn pick(&mut self, d: Arg, no: Arg, yes: Arg) {
        match yes {
            V(_) => self.two(1, d, no, yes),
            _ => self.three(0x101, d, &[no, yes, S(VCC)]),
        }
    }

    /// `vcc` dice se `r` è vero.
    fn test(&mut self, r: R) {
        let i = self.real[r.0 as usize];
        if self.flag != Some(i) {
            self.cmp(UINT | NE, K(0), self.arg(r));
            self.flag = Some(i);
        }
    }

    /// Il risultato del confronto in corso lo leggono solo condizioni, prima che `vcc` cambi: non
    /// serve scriverlo in un registro.
    fn brief(&self, d: R) -> bool {
        let mut left = self.reads[d.0 as usize] as usize;
        for o in &self.ops[self.at + 1..] {
            let c = condition(o);
            let n = o.src().filter(|r| *r == d).count();
            if n > (c == Some(d)) as usize {
                return false;
            }
            left -= n;
            if left == 0 {
                return true;
            }
            let lost = match o {
                Op::Bin(b, ..) => compare(*b).is_some() || matches!(b, B::Div | B::FDiv | B::FMin | B::FMax),
                Op::Un(o, ..) => *o == U::FToH,
                Op::Else | Op::EndIf | Op::Loop | Op::EndLoop => true,
                _ => c.is_some_and(|c| c != d),
            };
            if lost {
                return false;
            }
        }
        false
    }

    /// Due fattori sotto 2^24: si moltiplicano in un colpo solo.
    fn small(&self, a: R, b: R) -> bool {
        [a, b].iter().all(|r| self.shapes[r.0 as usize].top < 1 << 24)
    }

    fn bin(&mut self, o: B, d: R, a: R, b: R) {
        let small = self.small(a, b);
        let (dst, d, a, b) = (d, self.arg(d), self.arg(a), self.arg(b));
        // Al secondo posto un registro del filo, se c'è.
        let back = !matches!(b, V(_));
        let (x, y) = if back { (b, a) } else { (a, b) };
        if let Some((c, swapped)) = compare(o) {
            self.cmp(if back { swapped } else { c }, x, y);
            self.flag = Some(self.real[dst.0 as usize]);
            if !self.brief(dst) {
                self.pick(d, K(0), K(!0));
            }
            return;
        }
        let [t0, t1, t2, t3, t4] = core::array::from_fn(|i| V(self.t + i as u32));
        let op = match o {
            B::Add => ADD,
            B::Sub => SUB + back as u32,
            B::And => AND,
            B::Or => 28,
            B::Xor => 29,
            B::Min => MIN,
            B::Max => 20,
            B::IMin => 17,
            B::IMax => 18,
            B::FAdd => 3,
            B::FSub => 4 + back as u32,
            B::FMul => FMUL,
            B::Mul if small => 11,
            B::Mul => return self.three(MUL, d, &[a, b]),
            B::MulHi => return self.three(MULHI, d, &[a, b]),
            B::IMulHi => return self.three(0x16c, d, &[a, b]),
            B::Shl => return self.two(26, d, b, a),
            B::Shr => return self.two(22, d, b, a),
            B::Sar => return self.two(24, d, b, a),
            B::FMin | B::FMax => {
                let op = if o == B::FMin { FMIN } else { FMIN + 1 };
                // A parità vince il secondo: conta solo tra +0 e -0, che la scheda mette in ordine.
                let last = K(if o == B::FMin { SIGN } else { 0 });
                if b != last && ![a, b].iter().any(|k| matches!(k, K(v) if v << 1 != 0)) {
                    self.two(op, t0, x, y);
                    self.cmp(EQ, x, y);
                    self.flag = None;
                    return self.pick(d, t0, b);
                }
                op
            }
            B::Div => {
                // Reciproco in float, un giro per affinarlo, quoziente e al più due correzioni.
                let (z, r, q) = (t0, t1, t2);
                self.one(6, z, b);
                self.one(RCP, z, z);
                self.two(FMUL, z, K(0x4f7f_fffe), z); // 2^32, appena sotto
                self.one(7, z, z);
                self.two(SUB, r, K(0), b);
                self.three(MUL, r, &[r, z]);
                self.three(MULHI, r, &[z, r]);
                self.two(ADD, z, z, r);
                self.three(MULHI, q, &[a, z]);
                self.three(MUL, r, &[q, b]);
                self.two(SUB, r, a, r);
                self.cmp(UINT | LE, b, r);
                self.two(SUB + 1, t3, b, r);
                self.pick(r, r, t3);
                self.two(ADDC, q, K(0), q);
                self.cmp(UINT | LE, b, r);
                self.two(ADDC, q, K(0), q);
                self.cmp(UINT | NE, K(0), b);
                self.flag = None;
                return self.pick(d, K(!0), q);
            }
            B::FDiv => {
                // Il metodo di AMD: i due numeri si portano dove il conto non esce dai limiti,
                // reciproco e quoziente si affinano, poi si rimette la scala.
                let (den, num, r, e, q) = (t0, t1, t2, t3, t4);
                // d = c - den × b.
                let rest = |w: &mut Self, d: Arg, b: Arg, c: Arg| {
                    w.three(FMA, d, &[den, b, c]);
                    if let Some(last) = w.code.last_mut() {
                        *last |= 1 << 29;
                    }
                };
                self.three(DIV_SCALE, den, &[b, b, a]);
                self.three(DIV_SCALE, num, &[a, b, a]);
                self.one(RCP, r, den);
                rest(self, e, r, K(0x3f80_0000));
                self.three(FMA, r, &[e, r, r]);
                self.two(FMUL, q, num, r);
                rest(self, e, q, num);
                self.three(FMA, q, &[e, r, q]);
                rest(self, e, q, num);
                self.three(0x16f, q, &[e, r, q]);
                // Se il quoziente esce dai limiti il conto dà NaN: qui è infinito.
                self.two(FMIN, q, K(f32::INFINITY.to_bits()), q);
                self.flag = None;
                return self.three(0x15f, d, &[q, b, a]);
            }
            _ => return, // i confronti, già fatti
        };
        self.two(op, d, x, y);
    }

    fn un(&mut self, o: U, d: R, a: R) -> Result<(), Error> {
        let (d, a, t) = (self.arg(d), self.arg(a), V(self.t));
        let op = match o {
            U::Mov if d == a => return Ok(()),
            U::Mov => MOV,
            U::Not => 55,
            U::Rev => 56,
            U::Lsb => 58,
            U::Ones => {
                self.three(0x364, d, &[a, K(0)]);
                return Ok(());
            }
            U::Msb => {
                // Gli zeri davanti; -1 se è tutto zero.
                self.one(57, t, a);
                self.two(MIN, t, K(32), t);
                self.two(SUB, d, K(31), t);
                return Ok(());
            }
            U::FFloor => 36,
            U::FCeil => 34,
            U::FTrunc => 33,
            U::FRound => 35,
            U::FSqrt => 51,
            U::FRcp => RCP,
            U::FRsq => 46,
            U::FExp2 => 37,
            U::FLog2 => 39,
            U::FToI => 8,
            U::FToU => 7,
            U::IToF => 5,
            U::UToF => 6,
            U::HToF => 11,
            U::FToH => {
                // I 16 bit alti restano com'erano; un solo NaN.
                self.one(10, t, a);
                self.two(AND, t, K(0xffff), t);
                self.cmp(NAN, a, a);
                self.flag = None;
                self.pick(d, t, K(0x7e00));
                return Ok(());
            }
            U::FNeg | U::FAbs | U::FSin | U::FCos => return Err(Error::Unsupported), // li toglie `TARGET`
        };
        self.one(op, d, a);
        Ok(())
    }

    /// Prima di un accesso alla memoria. Tra uno ai buffer e uno alla memoria del blocco, con un
    /// salto in mezzo, le RDNA 1 si confondono.
    fn access(&mut self, regs: &[Arg]) {
        self.settle(regs);
        if core::mem::take(&mut self.crossed) && self.mixed {
            self.code.push(WAIT_STORES);
        }
        self.busy = true;
    }

    /// Un accesso a un buffer; con `back` in `data` arriva il valore letto.
    fn buf(&mut self, op: u32, b: u8, at: Arg, data: Arg, back: bool) {
        self.access(&[at, data]);
        let old = (back && op >= 48) as u32;
        self.code.extend([0xe000_1000 | op << 18 | old << 14, 0x8000_0000 | (self.desc / 4 + b as u32) << 16 | data.nr() << 8 | at.nr()]);
        if back {
            self.late[0].push(data);
        }
    }

    /// Un accesso alla memoria del blocco; `d` è `S(NULL)` se non torna niente.
    fn lds(&mut self, op: u32, d: Arg, at: Arg, v: [Arg; 2]) {
        let to = if let V(r) = d { r } else { 0 };
        self.access(&[V(to), at, v[0], v[1]]);
        self.code.extend([0xd800_0000 | op << 18, to << 24 | v[1].nr() << 16 | v[0].nr() << 8 | at.nr()]);
        self.late[1].push(d);
    }

    /// Chi salta alla fine di questo pezzo arriva qui.
    fn land(&mut self, ends: &[usize]) {
        // Un salto di 63 parole le RDNA 1 lo sbagliano.
        while ends.iter().any(|i| self.code.len() - i - 1 == 63) {
            self.code.push(NOP);
        }
        for &i in ends {
            let by = self.code.len() - i - 1;
            self.far |= by > i16::MAX as usize;
            self.code[i] |= by as u32 & 0xffff;
        }
    }

    /// Se nessuna corsia è rimasta accesa salta alla fine del pezzo più vicino.
    fn leave(&mut self) {
        let i = self.code.len();
        if let Some(o) = self.open.last_mut() {
            o.ends.push(i);
            self.code.push(EXECZ);
        }
    }

    fn flow(&mut self, op: &Op) {
        if let Some(c) = condition(op) {
            self.test(c);
        } else {
            self.flag = None;
        }
        let late: Vec<Arg> = self.late.iter_mut().flat_map(core::mem::take).filter(|a| matches!(a, V(_))).collect();
        if !late.is_empty() {
            self.code.push(WAIT | 7 << 4);
        }
        if core::mem::take(&mut self.busy) {
            self.code.push(WAIT_READ);
        }
        self.crossed = true;
        match op {
            Op::If(_) => {
                // La maschera tiene chi va all'«altrimenti».
                let mask = self.masks + 2 * self.open.len() as u32;
                self.code.extend([0xbe80_3c00 | mask << 16 | VCC, salu(SXOR, mask, mask, EXEC)]);
                self.open.push(Open { mask, start: 0, next: false, ends: vec![] });
                self.leave();
            }
            Op::Loop => {
                let mask = self.masks + 2 * self.open.len() as u32;
                self.code.extend([smov(mask, EXEC), smov(mask + 1, 128)]);
                self.open.push(Open { mask, start: self.code.len(), next: false, ends: vec![] });
            }
            Op::BreakIf(_) => {
                self.code.push(salu(SANDN, EXEC, EXEC, VCC));
                self.leave();
            }
            Op::NextIf(_) => {
                if let Some(o) = self.open.iter_mut().rev().find(|o| o.start > 0) {
                    o.next = true;
                    let next = o.mask + 1;
                    self.code.extend([salu(SAND, VCC, EXEC, VCC), salu(SOR, next, next, VCC), salu(SANDN, EXEC, EXEC, VCC)]);
                }
                self.leave();
            }
            _ => {
                let Some(o) = self.open.pop() else { return };
                self.land(&o.ends);
                match op {
                    Op::Else => {
                        self.code.extend([0xbe80_3d00 | o.mask << 16 | o.mask, salu(SXOR, EXEC, EXEC, o.mask)]);
                        self.open.push(Open { ends: vec![], ..o });
                        self.leave();
                    }
                    Op::EndIf => self.code.push(salu(SOR, EXEC, EXEC, o.mask)),
                    _ => {
                        if o.next {
                            self.code.extend([salu(SOR, EXEC, EXEC, o.mask + 1), smov(o.mask + 1, 128)]);
                        }
                        let by = o.start as i32 - self.code.len() as i32 - 1;
                        self.far |= by < i16::MIN as i32;
                        self.code.extend([EXECNZ | by as u32 & 0xffff, smov(EXEC, o.mask)]);
                    }
                }
            }
        }
    }

    fn op(&mut self, op: &Op) -> Result<(), Error> {
        match *op {
            Op::Const(d, _) | Op::Param(d, _) | Op::Sys(d, _) if self.real[d.0 as usize] >= self.temps => {}
            Op::Const(d, v) => self.one(MOV, self.arg(d), K(v)),
            Op::Param(d, i) => self.one(MOV, self.arg(d), param(i)),
            Op::Sys(d, Sys::Gid) => self.two(ADD, self.arg(d), S(ARGS), V(0)),
            Op::Sys(d, Sys::Lid) => self.one(MOV, self.arg(d), V(0)),
            Op::Sys(d, Sys::Group) => self.one(MOV, self.arg(d), S(ARGS + 1)),
            Op::Un(o, d, a) => self.un(o, d, a)?,
            Op::Bin(o, d, a, b) => self.bin(o, d, a, b),
            Op::Tri(T::Sel, d, c, a, b) => {
                self.test(c);
                self.pick(self.arg(d), self.arg(b), self.arg(a));
            }
            Op::Tri(o, d, a, b, c) => {
                let (small, d, a, b, c) = (self.small(a, b), self.arg(d), self.arg(a), self.arg(b), self.arg(c));
                match o {
                    T::FMad => self.three(FMA, d, &[a, b, c]),
                    _ if small => self.three(0x143, d, &[a, b, c]),
                    _ => {
                        let t = V(self.t);
                        self.three(MUL, t, &[a, b]);
                        self.two(ADD, d, c, t);
                    }
                }
            }
            Op::Load(d, m, a) => {
                let (d, a) = (self.arg(d), self.arg(a));
                let a = self.hold(a, 0);
                match m {
                    Mem::Buf(b) => self.buf(12, b, a, d, true),
                    Mem::Group => self.lds(54, d, a, [V(0); 2]),
                }
            }
            Op::Store(m, a, v) => {
                let (a, v) = (self.arg(a), self.arg(v));
                let (a, v) = (self.hold(a, 0), self.hold(v, 1));
                match m {
                    Mem::Buf(b) => self.buf(28, b, a, v, false),
                    Mem::Group => self.lds(13, S(NULL), a, [v, V(0)]),
                }
            }
            Op::Atom(o, d, m, a, v) => {
                let used = self.reads[d.0 as usize] > 0;
                let (d, a, v) = (self.arg(d), self.arg(a), self.arg(v));
                let mut a = self.hold(a, 0);
                match m {
                    Mem::Buf(b) => {
                        let op = [50, 57, 58, 59, 54, 56, 53, 55, 48][o as usize];
                        if !used {
                            let v = self.hold(v, 1);
                            return Ok(self.buf(op, b, a, v, false));
                        }
                        // Il valore parte e il vecchio torna nello stesso registro.
                        if a == d {
                            a = V(self.t);
                            self.one(MOV, a, d);
                        }
                        if v != d {
                            self.one(MOV, d, v);
                        }
                        self.buf(op, b, a, d, true);
                    }
                    Mem::Group => {
                        let v = self.hold(v, 1);
                        self.lds([32, 41, 42, 43, 39, 40, 37, 38, 45][o as usize], d, a, [v, V(0)]);
                    }
                }
            }
            Op::Cas(d, m, a, old, new) => {
                let (d, a, old, new) = (self.arg(d), self.arg(a), self.arg(old), self.arg(new));
                let a = self.hold(a, 0);
                match m {
                    Mem::Buf(b) => {
                        // Una coppia di registri: il nuovo, poi quello che ci si aspetta.
                        let t = V(self.t);
                        self.one(MOV, t, new);
                        self.one(MOV, V(self.t + 1), old);
                        self.buf(49, b, a, t, true);
                        self.one(MOV, d, t);
                    }
                    Mem::Group => {
                        let v = [self.hold(old, 1), self.hold(new, 2)];
                        self.lds(48, d, a, v);
                    }
                }
            }
            // Da sola, un'onda fa le cose in ordine.
            Op::Barrier if self.many => {
                self.late = Default::default();
                self.code.extend([WAIT, WAIT_STORES, BARRIER]);
                (self.busy, self.crossed) = (false, false);
            }
            Op::Barrier => {}
            _ => self.flow(op),
        }
        Ok(())
    }
}

/// Un parametro, tra gli argomenti.
fn param(i: u8) -> Arg {
    S(ARGS + HEAD + i as u32)
}

fn condition(o: &Op) -> Option<R> {
    match *o {
        Op::If(c) | Op::BreakIf(c) | Op::NextIf(c) | Op::Tri(T::Sel, _, c, ..) => Some(c),
        _ => None,
    }
}

/// Un confronto, e lo stesso a operandi scambiati.
fn compare(o: B) -> Option<(u32, u32)> {
    let kind = match o {
        B::Eq | B::Ne | B::Lt | B::Ge => UINT,
        B::ILt | B::IGe => INT,
        _ => 0,
    };
    let (c, swapped) = match o {
        B::Eq | B::FEq => (EQ, EQ),
        B::Ne => (NE, NE),
        B::FNe => (FNE, FNE), // vero coi NaN
        B::Lt | B::ILt | B::FLt => (LT, GT),
        B::Ge | B::IGe | B::FGe => (GE, LE),
        _ => return None,
    };
    Some((kind | c, kind | swapped))
}

pub fn emit(p: Code<'_>) -> Result<Kernel, Error> {
    let barrier = p.ops().contains(&Op::Barrier) || p.group() > 0;
    // La memoria del blocco si prende a pezzi da 512 byte: si azzerano tutti interi.
    let p = Code { group: p.group().next_multiple_of(128), ..p };
    let clean = tgsi::clear(p);
    let p = clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p });
    let ops = opt::simplify(p, Target { flat: !barrier, ..TARGET })?;
    let given = opt::assign(&ops, TARGET.imm);
    let width = if barrier { p.block() } else { 64 };
    // Tutte le onde di un gruppo devono stare insieme nelle due metà di un'unità, 1024 registri l'una.
    let regs = 1 + given.temps as u32 + SPARE;
    if regs > 256 || regs.next_multiple_of(16) * width.div_ceil(64) > 1024 {
        return Err(Error::TooBig);
    }
    let mut fixed = vec![V(0); (given.regs - given.temps) as usize];
    let mut reads = vec![0; given.real.len()];
    let (mut words, mut bufs) = (HEAD, 0);
    for op in &ops {
        op.src().for_each(|r| reads[r.0 as usize] += 1);
        if let Some(Mem::Buf(b)) = op.mem() {
            bufs = bufs.max(b as u32 + 1);
        }
        let (d, a) = match *op {
            Op::Const(d, v) => (d, K(v)),
            Op::Param(d, i) => {
                words = words.max(HEAD + 1 + i as u32);
                (d, param(i))
            }
            Op::Sys(d, Sys::Lid) => (d, V(0)),
            Op::Sys(d, Sys::Group) => (d, S(ARGS + 1)),
            _ => continue,
        };
        if let Some(k) = given.real[d.0 as usize].checked_sub(given.temps) {
            fixed[k as usize] = a;
        }
    }
    let words = words.next_multiple_of(4);
    let uses = |f: fn(&Op) -> bool| ops.iter().any(f);
    let mut w = W {
        code: Vec::new(),
        ops: &ops,
        at: 0,
        reads,
        shapes: shape::of(Code { ops: &ops, regs: given.real.len() as u16, ..p }, Near::Block).regs,
        real: &given.real,
        temps: given.temps,
        fixed,
        t: 1 + given.temps as u32,
        desc: ARGS + words,
        masks: ARGS + words + 4 * bufs,
        flag: None,
        late: Default::default(),
        open: Vec::new(),
        many: width > 32,
        mixed: bufs > 0 && p.group() > 0,
        busy: false,
        crossed: false,
        far: false,
    };
    // Gli argomenti, a pezzi da 16, 8 e 4 parole.
    let (mut at, end) = (0, words + 4 * bufs);
    while at < end {
        let size = (end - at).ilog2().min(4);
        w.code.extend([0xf400_0000 | size << 18 | (ARGS + at) << 6, NULL << 25 | 4 * at]);
        at += 1 << size;
    }
    w.code.push(WAIT | 0xc07f);
    // Il primo filo e il blocco di questo gruppo, al posto di quelli del lancio.
    if uses(|o| matches!(o, Op::Sys(_, Sys::Gid))) {
        let (k, tail) = K(width).code();
        w.code.push(salu(38, 3, 2, k));
        w.code.extend(tail);
        w.code.push(salu(0, ARGS, ARGS, 3));
    }
    if uses(|o| matches!(o, Op::Sys(_, Sys::Group))) {
        w.code.push(salu(0, ARGS + 1, ARGS + 1, 2));
    }
    for (i, op) in ops.iter().enumerate() {
        w.at = i;
        w.op(op)?;
        // Il registro di cui parlava `vcc` ora vale altro.
        let d = op.dst().map(|d| given.real[d.0 as usize]);
        if d.is_some() && d == w.flag && !matches!(op, Op::Bin(o, ..) if compare(*o).is_some()) {
            w.flag = None;
        }
    }
    if w.far {
        return Err(Error::TooBig);
    }
    // La scheda legge le istruzioni in anticipo, fino a tre righe da 64 byte oltre la fine.
    w.code.push(END);
    let end = (w.code.len() + 48).next_multiple_of(16);
    w.code.resize(end, PAD);
    // Numeri piccolissimi compresi, arrotondati al più vicino; due registri d'ingresso e il gruppo.
    let rsrc = [regs.div_ceil(8) - 1 | 0xf0 << 12 | 1 << 21 | 1 << 30, 2 << 1 | 1 << 7 | p.group() / 128 << 15];
    Ok(Kernel { code: w.code, width, words, bufs, rsrc })
}
