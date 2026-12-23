//! Traduttore per le GPU Qualcomm Adreno 3xx (2012-2014): la 320 è quella del Nexus 7 2013. Codifiche,
//! attese e regole dei rami dal compilatore ir3 di Mesa (`src/freedreno/{isa,ir3}`, Copyright © 2013-2015
//! Rob Clark, 2019-2020 Google, 2019 Igalia, 2023 Valve, MIT); come si lancia un calcolo da
//! `src/freedreno/computerator/a3xx.cc` (Copyright © Qualcomm Technologies, MIT).
//!
//! Sedici fili vanno insieme (otto, se la scheda li vuole così). A un ramo prosegue chi ha
//! l'istruzione più vicina all'inizio e gli altri aspettano dove devono andare: lì ci vuole il segno
//! `JP`. Il risultato di un calcolo si legge tre istruzioni dopo, sei se serve a memoria, funzioni e
//! salti: le istruzioni vuote le mette chi traduce (`put`). Funzioni e memoria hanno un tempo loro, e
//! chi usa ciò che scrivono o leggono li aspetta con `SS` e `SY`.
//!
//! Gli indirizzi hanno 32 bit e i limiti dei buffer li controlla il programma: chi è fuori legge una
//! parola che vale sempre zero, o scrive in una che nessuno legge. La memoria del blocco sta in RAM:
//! questa scheda ne ha una sua, ma nessuno sa dire come la divide tra i blocchi.
//!
//! Senza memoria del blocco né barriere il blocco del programma non conta: ogni gruppo ha 128 fili, e
//! quelli di troppo saltano alla fine. `Kernel::width` dice sempre quanti fili porta un gruppo.

use crate::opt::{self, Target};
use crate::shape::{self, Near, Shape};
use crate::{math::SIGN, tgsi, AtomOp, BinOp as B, Code, Error, Mem, Op, TriOp as T, UnOp as U, R};
use alloc::{vec, vec::Vec};

/// Un programma tradotto e ciò che serve a lanciarlo.
pub struct Kernel {
    pub code: Vec<u32>,
    /// Fili di un gruppo.
    pub width: u32,
    /// Registri di un filo, a quattro a quattro.
    pub regs: u32,
    /// Byte della memoria di un blocco.
    pub shared: u32,
    /// Fili per ogni passo di `FIRST`.
    step: u32,
    /// Parole prima del numero dei fili; dopo vengono i buffer e le costanti del programma.
    words: u32,
    bufs: u32,
    fixed: Vec<u32>,
}

/// Le parole davanti ai parametri: primo blocco del lancio, o primo filo se i blocchi non contano;
/// indirizzi della memoria dei blocchi, della parola sempre a zero e di quella che nessuno legge.
const FIRST: Arg = C(0);
const LOCAL: Arg = C(1);
const ZERO: Arg = C(2);
const TRASH: Arg = C(3);
/// Qui la scheda scrive il numero del blocco nel lancio, sulle tre dimensioni.
pub const BLOCK: u32 = 4;
/// E qui ciò che non serve: vuole sempre un posto anche per quello.
pub const LOST: u32 = 8;
const HEAD: u32 = 12;
/// Parole che la scheda tiene per le costanti di un lancio.
const FILE: usize = 2048;
/// Quanti blocchi porta al più un lancio: si contano con 24 bit.
pub const BLOCKS: u32 = 1 << 24;

impl Kernel {
    /// Le costanti di un lancio di `threads` fili da `first`: `own` sono i tre indirizzi da `LOCAL` a
    /// `TRASH`, di ogni buffer si dà il suo e i byte.
    pub fn consts(&self, first: u32, own: [u32; 3], params: &[u32], threads: u32, bufs: &[(u32, u32)]) -> Vec<u32> {
        let words = self.words as usize;
        let mut c = vec![0; words + 1 + 2 * self.bufs as usize];
        c[0] = first / self.step;
        c[1..4].copy_from_slice(&own);
        c[HEAD as usize..words].iter_mut().zip(params).for_each(|(c, p)| *c = *p);
        c[words] = threads;
        c[words + 1..].chunks_mut(2).zip(bufs).for_each(|(c, b)| c.copy_from_slice(&[b.0, b.1 & !3]));
        c.extend(&self.fixed);
        c.resize(c.len().next_multiple_of(4), 0);
        c
    }
}

const TARGET: Target = Target {
    // La scheda ha anche seno e coseno, ma perdono precisione lontano da zero, e conta i bit solo per
    // finta: le sue istruzioni non scrivono niente.
    native: |o| {
        !matches!(o, Op::Un(U::FNeg | U::FAbs | U::FSin | U::FCos | U::FToH | U::HToF | U::Ones | U::Rev | U::Lsb, ..))
            && !matches!(o, Op::Bin(B::IMulHi | B::IDiv | B::Rem | B::IRem, ..))
    },
    imm: |o| matches!(o, Op::Const(..) | Op::Param(..) | Op::Sys(..)),
    flat: true,
};

/// Un operando: registro, parola delle costanti, valore.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arg {
    V(u8),
    C(u32),
    K(u32),
}
use Arg::{C, K, V};

/// Registri: posto nel blocco (lo scrive la scheda, coi due dopo), blocco, filo, memoria del blocco;
/// da `OWN` quelli del programma, poi `SPARES` d'appoggio, usati a giro.
const LID: u8 = 0;
const GROUP: u8 = 1;
const GID: u8 = 2;
const BASE: u8 = 3;
const OWN: u8 = 4;
const SPARES: u8 = 8;
/// La condizione che guardano i salti.
const FLAG: u8 = 0xf8;
/// Nessun registro.
const NO: u8 = 255;

// Segni che ogni istruzione può avere: aspetta le funzioni, aspetta la memoria, qui arrivano dei salti.
const SS: u64 = 1 << 44;
const SY: u64 = 1 << 60;
const JP: u64 = 1 << 59;

// Salti: si contano dall'istruzione stessa.
const BR: u64 = 1 << 55;
const UNLESS: u64 = 1 << 52;
const JUMP: u64 = 2 << 55;
const END: u64 = 6 << 55;

/// Copie e conversioni da un tipo all'altro.
const fn cov(from: u64, to: u64) -> u64 {
    1 << 61 | from << 50 | to << 46
}
const F32: u64 = 1;
const U32: u64 = 3;
const S32: u64 = 5;
const MOV: u64 = cov(U32, U32);

/// Calcoli a due operandi; quelli tra float hanno i numeri più piccoli.
const fn two(op: u64) -> u64 {
    2 << 61 | op << 53 | 1 << 52
}
const FADD: u64 = two(0);
const FMUL: u64 = two(3);
const FCMP: u64 = two(5);
const FFLOOR: u64 = two(9);
const FCEIL: u64 = two(10);
const FROUND: u64 = two(11);
const FTRUNC: u64 = two(13);
const ADD: u64 = two(16);
const SUB: u64 = two(18);
const CMP: u64 = two(20);
const ICMP: u64 = two(21);
const MIN: u64 = two(22);
const IMIN: u64 = two(23);
const MAX: u64 = two(24);
const IMAX: u64 = two(25);
const AND: u64 = two(28);
const OR: u64 = two(29);
const INV: u64 = two(30);
const XOR: u64 = two(31);
/// Prodotto dei 24 bit bassi, e dei 16.
const MUL24: u64 = two(48);
const MUL16: u64 = two(50);
/// Zeri davanti.
const CLZ: u64 = two(53);
const SHL: u64 = two(54);
const SHR: u64 = two(55);
const SAR: u64 = two(56);
/// Confronti: danno uno o zero.
const LT: u64 = 0;
const LE: u64 = 1 << 48;
const GT: u64 = 2 << 48;
const GE: u64 = 3 << 48;
const EQ: u64 = 4 << 48;
const NE: u64 = 5 << 48;
/// Float: l'opposto del secondo operando, il primo senza segno.
const NEG_B: u64 = 1 << 30;
const ABS_A: u64 = 1 << 15;

/// Calcoli a tre operandi.
const fn three(op: u64) -> u64 {
    3 << 61 | op << 55
}
/// I 16 bit bassi di a per i 16 alti di b, spostati in alto, più c.
const MAD_HIGH: u64 = three(3);
const MAD24: u64 = three(4);
const FMAD: u64 = three(7);
/// Se b è vero a, se no c.
const SEL: u64 = three(9);

// Funzioni.
const RCP: u64 = 0;
const RSQ: u64 = 1;
const LOG2: u64 = 2;
const EXP2: u64 = 3;
const SQRT: u64 = 6;

/// Memoria, una parola per volta.
const fn far(op: u64, kind: u64) -> u64 {
    6 << 61 | op << 54 | kind << 49 | 1
}
const LOAD: u64 = far(0, U32) | 1 << 23 | 1 << 24;
const STORE: u64 = far(3, U32) & !1 | 1 << 23 | 1 << 24 | 1 << 40;
const ATOM: u64 = 1 << 52;

/// Attese tra i fili, su tutta la memoria: ciò che è già scritto lo vedono gli altri, e arrivano tutti.
const FENCE: u64 = 7 << 61 | 1 << 55 | 0b11110 << 50 | 1 << 49;
const BAR: u64 = 7 << 61 | 0b11000 << 50 | 1 << 49;

/// Ciò che un registro aspetta: il risultato di una funzione, chi lo sta ancora leggendo, la memoria.
const RESULT: u8 = 1;
const READER: u8 = 2;
const MEMORY: u8 = 4;

/// Un ramo o un ciclo aperto.
#[derive(Default)]
struct Open {
    /// Prima istruzione, se è un ciclo.
    top: Option<usize>,
    /// Salti alla fine (in un ramo anche all'«altrimenti») e al giro dopo, da completare.
    out: Vec<usize>,
    next: Vec<usize>,
}

struct W<'a> {
    code: Vec<u64>,
    ops: &'a [Op],
    /// Operazione in corso.
    at: usize,
    /// Letture di ogni registro.
    reads: Vec<u32>,
    shapes: Vec<Shape>,
    /// Tra quali numeri sta un float (`spans`), e chi può valere uno al posto di `!0` (`brief`).
    spans: Vec<Option<(f32, f32)>>,
    small: Vec<bool>,
    /// Registro vero di ogni registro; da `temps` in su sono i valori di `Target::imm`.
    real: &'a [u32],
    temps: u32,
    given: Vec<Arg>,
    /// Costanti del programma, dalla parola `base` in su.
    fixed: Vec<u32>,
    base: usize,
    /// Parola col numero dei fili: dopo ci sono i buffer.
    count: u32,
    shared: u32,
    /// Prossimo registro d'appoggio, quanti ne ha presi questa operazione, e il registro più alto usato.
    spare: u8,
    held: u8,
    high: u8,
    /// Il registro di cui `FLAG` dice già se è vero.
    flag: Option<u32>,
    open: Vec<Open>,
    /// Segni che spettano alla prossima istruzione, e il suo posto nel tempo.
    mark: u64,
    now: u32,
    /// Da quando ogni registro si può leggere, anche da memoria, funzioni e salti; che cosa aspetta.
    ready: [u32; 256],
    late: [u8; 256],
}

impl W<'_> {
    /// Aggiunge un'istruzione che scrive `d` e legge `s`, con le attese che le servono.
    fn put(&mut self, word: u64, d: u8, s: [u8; 3]) -> usize {
        let kind = word >> 61;
        let plain = matches!(kind, 1..=3);
        let mut at = self.now;
        for (i, r) in s.into_iter().enumerate() {
            // Un prodotto con somma legge due posti dopo ciò che somma.
            let slack = if plain { 3 + 2 * (i == 2 && kind == 3 && word >> 55 & 15 < 8) as u32 } else { 0 };
            at = at.max(self.ready[r as usize].saturating_sub(slack));
        }
        if kind == 0 {
            // Dove si salta non si sa più chi è pronto: qui lo sono già tutti, almeno per i calcoli. Il
            // tempo del salto stesso non si conta, perché nessuno dice quanto dura.
            at = self.ready.iter().fold(at, |at, r| at.max(r.saturating_sub(3)));
        }
        let mut mark = core::mem::take(&mut self.mark);
        for (r, busy) in s.map(|r| (r, RESULT)).into_iter().chain([(d, RESULT | READER)]) {
            let late = self.late[r as usize];
            mark |= if late & busy > 0 { SS } else { 0 } | if late & MEMORY > 0 { SY } else { 0 };
        }
        let done = if mark & SS > 0 { RESULT | READER } else { 0 } | if mark & SY > 0 { MEMORY } else { 0 };
        self.late.iter_mut().for_each(|l| *l &= !done);
        // I segni vanno alla prima istruzione: mai a una di memoria, che non li ha tutti, perché davanti
        // ne ha di vuote ad aspettare il suo indirizzo.
        if at > self.now {
            self.code.push(mark | ((at - self.now) as u64 - 1) << 40);
            self.now = at;
            mark = 0;
        }
        self.code.push(word | mark);
        self.now += 1;
        if d != NO {
            (self.ready[d as usize], self.late[d as usize]) = match kind {
                4 => (0, RESULT),
                6 => (0, MEMORY),
                _ => (self.now + 6, 0),
            };
            self.high = self.high.max(if d == FLAG { 0 } else { d });
        }
        if matches!(kind, 4 | 6) {
            s.into_iter().filter(|r| *r != NO).for_each(|r| self.late[r as usize] |= READER);
        }
        self.code.len() - 1
    }

    /// Qui si arriva da più parti; con `JP` in `mark`, saltando in avanti.
    fn label(&mut self, mark: u64) -> usize {
        self.mark |= mark | SS | SY;
        let now = self.now;
        self.ready.iter_mut().for_each(|r| *r = (*r).max(now + 3));
        self.code.len()
    }

    /// Le istruzioni `from` saltano a `to`.
    fn aim(&mut self, from: Vec<usize>, to: usize) {
        from.into_iter().for_each(|i| self.code[i] |= to.wrapping_sub(i) as u32 as u64);
    }

    fn arg(&self, r: R) -> Arg {
        let i = self.real[r.0 as usize];
        match i.checked_sub(self.temps) {
            Some(k) => self.given[k as usize],
            None => V(OWN + i as u8),
        }
    }

    /// Il registro che riceve un risultato.
    fn out(&self, r: R) -> u8 {
        OWN + self.real[r.0 as usize] as u8
    }

    /// `n` registri d'appoggio di fila. Tornano a chi li chiede dopo un giro: un'operazione non può
    /// prenderne di più.
    fn temp(&mut self, n: u8) -> u8 {
        let at = if self.spare + n > SPARES { 0 } else { self.spare };
        self.spare = at + n;
        self.held += n;
        debug_assert!(self.held <= SPARES);
        OWN + self.temps as u8 + at
    }

    fn cov(&mut self, op: u64, d: u8, a: Arg) {
        let (x, r) = match a {
            V(r) => (r as u64, r),
            C(w) => (1 << 53 | w as u64, NO),
            K(v) => (2 << 53 | v as u64, NO),
        };
        self.put(op | x | (d as u64) << 32, d, [r, NO, NO]);
    }

    fn mov(&mut self, d: u8, a: Arg) {
        if a != V(d) {
            self.cov(MOV, d, a);
        }
    }

    /// Un valore in un registro.
    fn hold(&mut self, a: Arg) -> u8 {
        if let V(r) = a {
            return r;
        }
        let t = self.temp(1);
        self.mov(t, a);
        t
    }

    /// Un operando dentro l'istruzione, e il registro che legge; un valore che non ci sta (`short`) va
    /// tra le costanti.
    fn field(&mut self, a: Arg, short: fn(u32) -> Option<u64>) -> (u64, u8) {
        match a {
            V(r) => (r as u64, r),
            C(w) => (1 << 12 | w as u64, NO),
            K(v) => match short(v) {
                Some(bits) => (1 << 13 | bits, NO),
                None => {
                    let i = self.fixed.iter().position(|f| *f == v).unwrap_or(self.fixed.len());
                    if i == self.fixed.len() {
                        self.fixed.push(v);
                    }
                    (1 << 12 | (self.base + i) as u64, NO)
                }
            },
        }
    }

    /// d = a `op` b.
    fn alu(&mut self, op: u64, d: u8, a: Arg, b: Arg) {
        let short = if op >> 53 & 63 < 16 { float } else { int };
        let ((x, p), (mut y, mut q)) = (self.field(a, short), self.field(b, short));
        // Un'istruzione porta una costante e un valore, non due dello stesso tipo.
        if x & y & 3 << 12 > 0 {
            q = self.hold(b);
            y = q as u64;
        }
        self.put(op | x | y << 16 | (d as u64) << 32, d, [p, q, NO]);
    }

    /// Tre operandi, b in un registro.
    fn tri(&mut self, op: u64, d: u8, a: Arg, b: Arg, c: Arg) {
        let b = self.hold(b);
        let ((x, p), (z, q)) = (self.field(a, |_| None), self.field(c, |_| None));
        self.put(op | x | z << 16 | (b as u64) << 47 | (d as u64) << 32, d, [p, b, q]);
    }

    /// d = a × b + c.
    fn mad(&mut self, op: u64, d: u8, a: Arg, b: Arg, c: Arg) {
        let (a, b) = if matches!(b, V(_)) { (a, b) } else { (b, a) };
        self.tri(op, d, a, b, c);
    }

    fn func(&mut self, f: u64, d: u8, a: Arg) {
        let a = self.hold(a);
        self.put(4 << 61 | f << 53 | 1 << 52 | (d as u64) << 32 | a as u64, d, [a, NO, NO]);
    }

    /// d = a × b, che non superano mai `x` e `y`: fino a 24 bit basta un'istruzione, se no si va a pezzi
    /// da 16.
    fn mul(&mut self, d: u8, (a, x): (Arg, u32), (b, y): (Arg, u32)) {
        if x.max(y) < 1 << 24 {
            return self.alu(MUL24, d, a, b);
        }
        let (a, b) = if x < y { (b, a) } else { (a, b) }; // il più lungo per primo
        let t = self.temp(1);
        self.alu(MUL16, t, a, b);
        if x.min(y) >> 16 > 0 {
            self.tri(MAD_HIGH, t, a, b, V(t));
        }
        self.tri(MAD_HIGH, d, b, a, V(t));
    }

    /// d = la metà alta di a × b.
    fn mul_high(&mut self, d: u8, (a, x): (Arg, u32), (b, y): (Arg, u32)) {
        // Se uno dei due è corto, sta al secondo posto.
        let ((a, x), (b, y)) = if x < y { ((b, y), (a, x)) } else { ((a, x), (b, y)) };
        let [a, b] = [a, b].map(|a| if let C(_) = a { V(self.hold(a)) } else { a });
        let high = |w: &mut Self, a: Arg| match a {
            K(v) => K(v >> 16),
            a => { let t = w.temp(1); w.alu(SHR, t, a, K(16)); V(t) }
        };
        let low = |w: &mut Self, a: Arg, x: u32| match a {
            K(v) => K(v & 0xffff),
            a if x >> 16 == 0 => a,
            a => { let t = w.temp(1); w.alu(AND, t, a, K(0xffff)); V(t) }
        };
        let (t, ah, bl) = (self.temp(1), high(self, a), low(self, b, y));
        self.alu(MUL16, t, a, b);
        self.alu(SHR, t, V(t), K(16));
        self.mad(MAD24, t, ah, bl, V(t));
        if y >> 16 == 0 {
            return self.alu(SHR, d, V(t), K(16));
        }
        let (al, bh, u) = (low(self, a, x), high(self, b), self.temp(1));
        self.alu(AND, u, V(t), K(0xffff));
        self.mad(MAD24, u, al, bh, V(u));
        self.alu(SHR, t, V(t), K(16));
        self.mad(MAD24, t, ah, bh, V(t));
        self.alu(SHR, u, V(u), K(16));
        self.alu(ADD, d, V(t), V(u));
    }

    /// d = a / b senza segno: due quozienti in float, il secondo su ciò che resta al primo, e al più
    /// una correzione. Il reciproco è tenuto un po' sotto, così nessuno dei due è mai troppo grande.
    fn div(&mut self, d: u8, (a, x): (Arg, u32), (b, y): (Arg, u32)) {
        let [r, q, e, t] = core::array::from_fn(|_| self.temp(1));
        let b = V(self.hold(b));
        let y = y.min(x); // se b supera a, il quoziente è zero
        self.cov(cov(U32, F32), t, a);
        self.cov(cov(U32, F32), r, b);
        self.func(RCP, r, V(r));
        self.alu(FMUL, r, V(r), K(0x3f7f_ffe0)); // 1 - 2^-19
        self.alu(FMUL, t, V(t), V(r));
        self.cov(cov(F32, U32), q, V(t));
        self.mul(e, (V(q), x), (b, y));
        self.alu(SUB, e, a, V(e));
        self.cov(cov(U32, F32), t, V(e));
        self.alu(FMUL, t, V(t), V(r));
        self.cov(cov(F32, U32), t, V(t));
        self.alu(ADD, q, V(q), V(t));
        self.mul(t, (V(t), x.min(0xffff)), (b, y));
        self.alu(SUB, e, V(e), V(t));
        self.alu(CMP | GE, e, V(e), b);
        self.alu(ADD, q, V(q), V(e));
        self.alu(CMP | EQ, t, b, K(0));
        self.alu(SUB, t, K(0), V(t));
        self.alu(OR, d, V(q), V(t));
    }

    /// d = a / b tra float. Il reciproco di un numero enorme è troppo piccolo per la scheda: allora si
    /// rimpicciolisce prima il divisore, poi il quoziente.
    fn fdiv(&mut self, d: u8, a: Arg, b: Arg, span: Option<(f32, f32)>) {
        const HUGE: f32 = (1u128 << 96) as f32;
        const TINY: f32 = 1.0 / (1u64 << 32) as f32;
        let r = self.temp(1);
        if span.is_some_and(|(lo, hi)| lo > -HUGE && hi < HUGE) {
            self.func(RCP, r, b);
            return self.alu(FMUL, d, a, V(r));
        }
        let by = self.temp(1);
        self.alu(FCMP | GE | ABS_A, by, b, K(HUGE.to_bits()));
        self.tri(SEL, by, K(TINY.to_bits()), V(by), K(1f32.to_bits()));
        self.alu(FMUL, r, b, V(by));
        self.func(RCP, r, V(r));
        self.alu(FMUL, r, a, V(r));
        self.alu(FMUL, d, V(r), V(by));
    }

    /// Il minimo o il massimo tra float, col secondo a parità e mai un NaN se l'altro non lo è: la
    /// scheda ha le istruzioni, ma non si sa come trattano questi casi.
    fn pick(&mut self, max: bool, d: u8, (a, p): (Arg, bool), (b, q): (Arg, bool)) {
        let (better, worse) = if max { (GT, LE) } else { (LT, GE) };
        let t = self.temp(1);
        if p && !q {
            // Vince b solo se è un numero.
            self.alu(FCMP | worse, t, a, b);
            return self.tri(SEL, d, b, V(t), a);
        }
        self.alu(FCMP | better, t, a, b);
        if !q {
            let u = self.temp(1);
            self.alu(FCMP | NE, u, b, b);
            self.alu(OR, t, V(t), V(u));
        }
        self.tri(SEL, d, a, V(t), b);
    }

    /// Da float a intero. Fuori dai limiti la scheda dà un numero qualsiasi: lì si sceglie a mano.
    fn whole(&mut self, d: u8, a: Arg, signed: bool, span: Option<(f32, f32)>) {
        const TOP: f32 = (1u64 << 31) as f32;
        let to = cov(F32, if signed { S32 } else { U32 });
        let low = if signed { -TOP } else { -0.5 };
        if span.is_some_and(|(lo, hi)| lo > low && hi < TOP) {
            return self.cov(to, d, a);
        }
        let a = V(self.hold(a));
        let [t, c] = core::array::from_fn(|_| self.temp(1));
        self.cov(to, t, a);
        let ends: &[(u64, f32, u32)] = if signed { &[(LE, -TOP, SIGN), (GE, TOP, !SIGN), (NE, 0.0, 0)] } else { &[(GE, 2.0 * TOP, !0)] };
        if !signed {
            self.alu(FCMP | GT, c, a, K(0)); // falso anche per NaN
            self.tri(SEL, t, V(t), V(c), K(0));
        }
        for (i, (how, end, v)) in ends.iter().enumerate() {
            let b = if *how == NE { a } else { K(end.to_bits()) };
            self.alu(FCMP | how, c, a, b);
            self.tri(SEL, if i + 1 == ends.len() { d } else { t }, K(*v), V(c), V(t));
        }
    }

    /// Da intero a float, che non supera mai `top`. Oltre 24 bit non si sa come arrotonda la scheda: si
    /// convertono due metà, giuste, e arrotonda la somma.
    fn real(&mut self, d: u8, a: Arg, top: u32, signed: bool) {
        if top < 1 << 24 {
            return self.cov(cov(U32, F32), d, a);
        }
        let [t, u] = core::array::from_fn(|_| self.temp(1));
        self.alu(AND, t, a, K(0xffff_0000));
        self.alu(AND, u, a, K(0xffff));
        self.cov(cov(if signed { S32 } else { U32 }, F32), t, V(t));
        self.cov(cov(U32, F32), u, V(u));
        self.alu(FADD, d, V(t), V(u));
    }

    fn span(&self, r: R) -> Option<(f32, f32)> {
        self.spans[r.0 as usize]
    }

    /// Un valore e il massimo che può avere.
    fn upto(&self, r: R) -> (Arg, u32) {
        (self.arg(r), self.shapes[r.0 as usize].top)
    }

    /// `FLAG` dice se `r` è vero.
    fn test(&mut self, r: R) {
        let i = self.real[r.0 as usize];
        if self.flag != Some(i) {
            self.alu(CMP | NE, FLAG, self.arg(r), K(0));
            self.flag = Some(i);
        }
    }

    /// Il risultato del confronto in corso lo guardano solo i salti, prima che `FLAG` cambi: non serve
    /// scriverlo in un registro.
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
            if matches!(o, Op::Else | Op::EndIf | Op::Loop | Op::EndLoop) || c.is_some_and(|c| c != d) {
                return false;
            }
        }
        false
    }

    fn bin(&mut self, o: B, dst: R, a: R, b: R) {
        let d = self.out(dst);
        let ((x, p), (y, q)) = (self.upto(a), self.upto(b));
        if let Some(op) = compare(o) {
            if self.brief(dst) {
                self.alu(op, FLAG, x, y);
                self.flag = Some(self.real[dst.0 as usize]);
                return;
            }
            self.alu(op, d, x, y);
            if !self.small[dst.0 as usize] {
                self.alu(SUB, d, K(0), V(d));
            }
            self.flag = self.flag.filter(|f| *f != self.real[dst.0 as usize]);
            return;
        }
        let sure = |w: &Self, r: R| w.span(r).is_some();
        let op = match o {
            B::Add => ADD,
            B::Sub => SUB,
            B::And => AND,
            B::Or => OR,
            B::Xor => XOR,
            B::Shl => SHL,
            B::Shr => SHR,
            B::Sar => SAR,
            B::Min => MIN,
            B::Max => MAX,
            B::IMin => IMIN,
            B::IMax => IMAX,
            B::FAdd => FADD,
            B::FMul => FMUL,
            B::FSub => {
                return match y {
                    K(v) => self.alu(FADD, d, x, K(v ^ SIGN)),
                    _ => self.alu(FADD | NEG_B, d, x, y),
                }
            }
            B::Mul => return self.mul(d, (x, p), (y, q)),
            B::MulHi => return self.mul_high(d, (x, p), (y, q)),
            B::Div => return self.div(d, (x, p), (y, q)),
            B::FDiv => return self.fdiv(d, x, y, self.span(b)),
            B::FMin | B::FMax => return self.pick(o == B::FMax, d, (x, sure(self, a)), (y, sure(self, b))),
            _ => return, // i confronti, già fatti, e ciò che toglie `TARGET`
        };
        self.alu(op, d, x, y);
    }

    fn un(&mut self, o: U, dst: R, r: R) -> Result<(), Error> {
        let (d, (a, top)) = (self.out(dst), self.upto(r));
        match o {
            U::Mov => self.mov(d, a),
            U::Not if self.small[dst.0 as usize] => self.alu(XOR, d, a, K(1)),
            U::Not => self.one(INV, d, a),
            U::Msb => {
                self.one(CLZ, d, a);
                self.alu(SUB, d, K(31), V(d));
            }
            U::FFloor => self.one(FFLOOR, d, a),
            U::FCeil => self.one(FCEIL, d, a),
            U::FRound => self.one(FROUND, d, a),
            U::FTrunc => self.one(FTRUNC, d, a),
            U::FSqrt => self.func(SQRT, d, a),
            U::FRcp => self.func(RCP, d, a),
            U::FRsq => self.func(RSQ, d, a),
            U::FExp2 => self.func(EXP2, d, a),
            U::FLog2 => self.func(LOG2, d, a),
            U::FToI | U::FToU => self.whole(d, a, o == U::FToI, self.span(r)),
            U::IToF | U::UToF => self.real(d, a, top, o == U::IToF),
            _ => return Err(Error::Unsupported), // li toglie `TARGET`
        }
        Ok(())
    }

    /// Un calcolo con un operando solo.
    fn one(&mut self, op: u64, d: u8, a: Arg) {
        let (x, r) = self.field(a, |_| None);
        self.put(op | x | (d as u64) << 32, d, [r, NO, NO]);
    }

    /// Dove sta la parola `at` di `m`, o `other` se è fuori, e il registro che dice se è dentro (nessuno:
    /// lo è sempre).
    fn reach(&mut self, m: Mem, at: R, other: Arg) -> (u8, u8) {
        let shape = self.shapes[at.0 as usize];
        let mut i = self.arg(at);
        if shape.zeros < 2 {
            let t = self.temp(1);
            self.alu(AND, t, i, K(!3));
            i = V(t);
        }
        let (base, bytes) = match m {
            Mem::Buf(b) => (C(self.count + 1 + 2 * b as u32), C(self.count + 2 + 2 * b as u32)),
            Mem::Group => (V(BASE), K(self.shared)),
        };
        let (t, ok) = (self.temp(1), if m == Mem::Group && shape.top < self.shared { NO } else { self.temp(1) });
        if ok != NO {
            self.alu(CMP | LT, ok, i, bytes);
        }
        self.alu(ADD, t, i, base);
        if ok != NO {
            self.tri(SEL, t, V(t), V(ok), other);
        }
        (t, ok)
    }

    /// Un'istruzione che legge e scrive in un colpo; `v` è il valore, o il primo di due.
    fn atom(&mut self, op: u64, dst: R, m: Mem, at: R, v: u8, w: u8) {
        let (d, (a, ok)) = (self.out(dst), self.reach(m, at, TRASH));
        self.put(op | ATOM | (a as u64) << 14 | (v as u64) << 24 | (d as u64) << 32, d, [a, v, w]);
        if self.reads[dst.0 as usize] > 0 && ok != NO {
            self.tri(SEL, d, V(d), V(ok), K(0));
        }
    }

    fn flow(&mut self, op: &Op) {
        match condition(op) {
            Some(c) => self.test(c),
            None => self.flag = None,
        }
        let jump = |w: &mut Self, op: u64| w.put(op, NO, [if op == JUMP { NO } else { FLAG }, NO, NO]);
        match op {
            Op::If(_) => {
                let i = jump(self, BR | UNLESS);
                self.open.push(Open { out: vec![i], ..Open::default() });
            }
            Op::Loop => {
                let top = Some(self.label(0));
                self.open.push(Open { top, ..Open::default() });
            }
            Op::BreakIf(_) | Op::NextIf(_) => {
                let i = jump(self, BR);
                if let Some(o) = self.open.iter_mut().rev().find(|o| o.top.is_some()) {
                    if matches!(op, Op::BreakIf(_)) { &mut o.out } else { &mut o.next }.push(i);
                }
            }
            _ => {
                let Some(mut o) = self.open.pop() else { return };
                if !o.next.is_empty() {
                    let to = self.label(JP);
                    self.aim(core::mem::take(&mut o.next), to);
                }
                // La fine di un ciclo torna in cima, quella di «se» salta l'«altrimenti».
                let last = (*op != Op::EndIf).then(|| jump(self, JUMP));
                if let (Some(top), Some(i)) = (o.top, last) {
                    self.aim(vec![i], top);
                }
                let to = self.label(JP);
                self.aim(o.out, to);
                if *op == Op::Else {
                    self.open.push(Open { out: last.into_iter().collect(), ..Open::default() });
                }
            }
        }
    }

    fn op(&mut self, op: &Op) -> Result<(), Error> {
        match *op {
            Op::Const(d, _) | Op::Param(d, _) | Op::Sys(d, _) if self.real[d.0 as usize] >= self.temps => {}
            Op::Const(..) | Op::Param(..) | Op::Sys(..) => {
                if let Some((d, a)) = given(op) {
                    self.mov(self.out(d), a);
                }
            }
            Op::Un(o, d, a) => self.un(o, d, a)?,
            Op::Bin(o, d, a, b) => self.bin(o, d, a, b),
            Op::Tri(o, dst, a, b, c) => {
                let (d, (x, p), (y, q), z) = (self.out(dst), self.upto(a), self.upto(b), self.arg(c));
                match o {
                    T::Sel => self.tri(SEL, d, y, x, z),
                    T::FMad => self.mad(FMAD, d, x, y, z),
                    T::Mad if p.max(q) < 1 << 24 => self.mad(MAD24, d, x, y, z),
                    T::Mad => {
                        let t = self.temp(1);
                        self.mul(t, (x, p), (y, q));
                        self.alu(ADD, d, V(t), z);
                    }
                }
            }
            Op::Load(d, m, at) => {
                let (d, (a, _)) = (self.out(d), self.reach(m, at, ZERO));
                self.put(LOAD | (a as u64) << 14 | (d as u64) << 32, d, [a, NO, NO]);
            }
            Op::Store(m, at, v) => {
                let v = self.hold(self.arg(v));
                let (a, _) = self.reach(m, at, TRASH);
                self.put(STORE | (v as u64) << 1 | (a as u64) << 41, NO, [a, v, NO]);
            }
            Op::Atom(o, d, m, at, v) => {
                let v = self.hold(self.arg(v));
                let code = [16, 24, 25, 26, 22, 23, 22, 23, 18][o as usize];
                self.atom(far(code, if matches!(o, AtomOp::IMin | AtomOp::IMax) { S32 } else { U32 }), d, m, at, v, NO);
            }
            Op::Cas(d, m, at, old, new) => {
                // Due registri di fila: il nuovo, poi ciò che ci si aspetta.
                let t = self.temp(2);
                self.mov(t, self.arg(new));
                self.mov(t + 1, self.arg(old));
                self.atom(far(21, U32), d, m, at, t, t + 1);
            }
            Op::Barrier => {
                self.put(FENCE, NO, [NO; 3]);
                self.mark = SS | SY;
                self.put(BAR, NO, [NO; 3]);
                self.mark = SS | SY;
            }
            _ => self.flow(op),
        }
        Ok(())
    }
}

/// Un intero che sta dentro l'istruzione.
fn int(v: u32) -> Option<u64> {
    (v.wrapping_add(511) <= 1022).then_some(v as u64 & 0x7ff)
}

/// Un float che sta dentro l'istruzione: quelli di una tabella della scheda.
fn float(v: u32) -> Option<u64> {
    let i = [0.0f32, 0.5, 1.0, 2.0].iter().position(|f| f.to_bits() == v);
    i.or((v == 4f32.to_bits()).then_some(11)).map(|i| 1 << 11 | i as u64)
}

/// Dove sta un valore che non cambia mai.
fn given(o: &Op) -> Option<(R, Arg)> {
    Some(match *o {
        Op::Const(d, v) => (d, K(v)),
        Op::Param(d, i) => (d, C(HEAD + i as u32)),
        Op::Sys(d, s) => (d, V([GID, LID, GROUP][s as usize])),
        _ => return None,
    })
}

/// Ciò che guarda un salto.
fn condition(o: &Op) -> Option<R> {
    match *o {
        Op::If(c) | Op::BreakIf(c) | Op::NextIf(c) => Some(c),
        _ => None,
    }
}

fn compare(o: B) -> Option<u64> {
    Some(match o {
        B::Eq => CMP | EQ,
        B::Ne => CMP | NE,
        B::Lt => CMP | LT,
        B::Ge => CMP | GE,
        B::ILt => ICMP | LT,
        B::IGe => ICMP | GE,
        B::FEq => FCMP | EQ,
        B::FNe => FCMP | NE,
        B::FLt => FCMP | LT,
        B::FGe => FCMP | GE,
        _ => return None,
    })
}

/// Chi può tenere uno al posto di `!0`, che la scheda non dà: i risultati dei confronti che guardano
/// solo salti, scelte e altri come loro.
fn small(ops: &[Op], regs: usize) -> Vec<bool> {
    let mut small = vec![true; regs];
    let mut more = true;
    while core::mem::take(&mut more) {
        for op in ops {
            let logic = matches!(op, Op::Un(U::Mov | U::Not, ..) | Op::Bin(B::And | B::Or | B::Xor, ..));
            let test = condition(op).or(if let Op::Tri(T::Sel, _, c, ..) = op { Some(*c) } else { None });
            let fine = logic && op.src().chain(op.dst()).all(|r| small[r.0 as usize]);
            let is = matches!(op, Op::Bin(o, ..) if compare(*o).is_some());
            // Una scelta può avere lo stesso registro come condizione e come valore.
            let values = op.src().filter(|r| Some(*r) != test || op.src().filter(|s| s == r).count() > 1);
            for r in values.chain(op.dst().filter(|_| !is)).filter(|_| !fine) {
                more |= core::mem::take(&mut small[r.0 as usize]);
            }
        }
    }
    small
}

/// Tra quali numeri sta ogni float scritto una volta sola, a meno degli ultimi bit: chi ha dei limiti
/// non è mai NaN.
fn spans(ops: &[Op], shapes: &[Shape]) -> Vec<Option<(f32, f32)>> {
    let writes = opt::writes(ops);
    let mut out: Vec<Option<(f32, f32)>> = vec![None; shapes.len()];
    for op in ops {
        let at = |r: R| out[r.0 as usize];
        let top = |r: R| shapes[r.0 as usize].top;
        // Un conto che cresce o cala sempre con ogni operando ha gli estremi agli angoli.
        let corners = |r: &[R], f: &dyn Fn(&[u32; 3]) -> u32| {
            let mut s: Option<(f32, f32)> = None;
            for k in 0..1 << r.len() {
                let mut v = [0; 3];
                for (i, r) in r.iter().enumerate() {
                    let (lo, hi) = at(*r).filter(|(lo, hi)| lo.is_finite() && hi.is_finite())?;
                    v[i] = if k >> i & 1 == 0 { lo } else { hi }.to_bits();
                }
                let x = f32::from_bits(f(&v));
                s = Some(s.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x))));
            }
            s
        };
        let s = match *op {
            Op::Const(_, v) => Some(f32::from_bits(v)).filter(|f| !f.is_nan()).map(|f| (f, f)),
            Op::Un(U::Mov, _, a) => at(a),
            Op::Un(U::UToF, _, a) => Some((0.0, top(a) as f32)),
            Op::Un(U::IToF, _, a) if top(a) < SIGN => Some((0.0, top(a) as f32)),
            Op::Un(U::IToF, ..) => Some((SIGN as i32 as f32, SIGN as f32)),
            Op::Un(o @ (U::FFloor | U::FCeil | U::FRound | U::FTrunc), _, a) => corners(&[a], &|v| o.eval(v[0])),
            Op::Bin(o @ (B::FAdd | B::FSub | B::FMul), _, a, b) => corners(&[a, b], &|v| o.eval(v[0], v[1])),
            Op::Bin(o @ B::FDiv, _, a, b) if at(b).is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0) => corners(&[a, b], &|v| o.eval(v[0], v[1])),
            Op::Bin(o @ (B::FMin | B::FMax), _, a, b) if at(a).or(at(b)).is_some() => {
                let [(p, q), (r, s)] = [a, b].map(|r| at(r).unwrap_or((f32::NEG_INFINITY, f32::INFINITY)));
                Some(if o == B::FMin { (p.min(r), q.min(s)) } else { (p.max(r), q.max(s)) })
            }
            Op::Tri(T::FMad, _, a, b, c) => corners(&[a, b, c], &|v| T::FMad.eval(v[0], v[1], v[2])),
            Op::Tri(T::Sel, _, _, a, b) => at(a).zip(at(b)).map(|((p, q), (r, s))| (p.min(r), q.max(s))),
            _ => None,
        };
        if let Some(d) = op.dst().filter(|d| writes[d.0 as usize] == 1) {
            out[d.0 as usize] = s;
        }
    }
    out
}

/// Traduce `p` per una scheda che manda avanti insieme `wave` fili, sedici o otto.
pub fn emit(p: Code<'_>, wave: u32) -> Result<Kernel, Error> {
    let many = p.ops().contains(&Op::Barrier) || p.group() > 0;
    let clean = tgsi::clear(p);
    let p = clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p });
    let ops = opt::simplify(p, Target { flat: !many, ..TARGET })?;
    let real = opt::assign(&ops, TARGET.imm);
    let width = if many { p.block() } else { 128 };
    if real.temps > 128 - (OWN + SPARES) as u32 {
        return Err(Error::TooBig);
    }
    let mut values = vec![K(0); (real.regs - real.temps) as usize];
    let mut reads = vec![0; real.real.len()];
    let (mut words, mut bufs) = (HEAD, 0);
    for op in &ops {
        op.src().for_each(|r| reads[r.0 as usize] += 1);
        if let Some(Mem::Buf(b)) = op.mem() {
            bufs = bufs.max(b as u32 + 1);
        }
        if let Some((d, a)) = given(op) {
            if let C(w) = a {
                words = words.max(w + 1);
            }
            if let Some(k) = real.real[d.0 as usize].checked_sub(real.temps) {
                values[k as usize] = a;
            }
        }
    }
    let shapes = shape::of(Code { ops: &ops, regs: real.real.len() as u32, ..p }, Near::Block).regs;
    let mut w = W {
        code: Vec::new(),
        ops: &ops,
        at: 0,
        reads,
        spans: spans(&ops, &shapes),
        small: small(&ops, shapes.len()),
        shapes,
        real: &real.real,
        temps: real.temps,
        given: values,
        fixed: Vec::new(),
        base: (words + 1 + 2 * bufs) as usize,
        count: words,
        shared: 4 * p.group(),
        spare: 0,
        held: 0,
        high: 0,
        flag: None,
        open: Vec::new(),
        mark: 0,
        now: 0,
        ready: [0; 256],
        late: [0; 256],
    };
    // Chi è il filo: il posto nel gruppo sta già in `LID`.
    let mut over = Vec::new();
    if w.shared > 0 {
        w.mov(GROUP, C(BLOCK));
        w.mad(MAD24, BASE, K(w.shared), V(GROUP), LOCAL);
    }
    if many {
        w.alu(ADD, GROUP, C(BLOCK), FIRST);
        w.mul(GID, (V(GROUP), !0), (K(width), width));
    } else {
        w.alu(MUL24, GID, C(BLOCK), K(width));
    }
    w.alu(ADD, GID, V(GID), V(LID));
    if !many {
        w.alu(CMP | GE, FLAG, V(GID), C(words));
        over.push(w.put(BR, NO, [FLAG, NO, NO]));
        w.alu(ADD, GID, V(GID), FIRST);
    }
    for (i, op) in ops.iter().enumerate() {
        (w.at, w.held) = (i, 0);
        w.op(op)?;
        // Il registro di cui parlava `FLAG` ora vale altro.
        let d = op.dst().map(|d| real.real[d.0 as usize]);
        if d.is_some() && d == w.flag && !matches!(op, Op::Bin(o, ..) if compare(*o).is_some()) {
            w.flag = None;
        }
    }
    let end = w.label(JP);
    w.aim(over, end);
    // La fine vuole tutto arrivato, e quattro istruzioni vuote dopo; il codice si carica a quattro a quattro.
    w.code.extend([w.mark, END, 0, 0, 0, 0]);
    w.code.resize(w.code.len().next_multiple_of(4), 0);
    let regs = w.high as u32 / 4 + 1;
    // La scheda tiene al più sedici gruppi di fili, a coppie, in 64 posti: quelli di un blocco che si
    // aspettano devono starci tutti.
    let waves = if many { width.div_ceil(wave) } else { 1 };
    if waves > 16 || waves.div_ceil(2) * regs * wave / 8 > 64 || w.base + w.fixed.len() > FILE || w.code.len() > 1 << 15 {
        return Err(Error::TooBig);
    }
    let code = w.code.iter().flat_map(|w| [*w as u32, (w >> 32) as u32]).collect();
    Ok(Kernel { code, width, regs, shared: w.shared, step: if many { width } else { 1 }, words, bufs, fixed: w.fixed })
}
