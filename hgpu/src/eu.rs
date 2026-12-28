//! Traduttore per le GPU Intel dalla 7ª alla 12ª generazione grafica: Ivy Bridge e Haswell (dal 2012;
//! la HD 4000 e la Iris 5100 dei MacBook Pro 2013), Broadwell (2014), Skylake e derivate (la UHD 630
//! del MacBook Pro 2019), Ice Lake, la 12ª di quasi tutti i processori dal 2020 al 2023 (Tiger,
//! Rocket, Alder e Raptor Lake), e la 12,5: le schede Arc A e i Core Ultra (Meteor e Arrow Lake).
//! Codifiche, messaggi e regole da Mesa (`src/intel/compiler`) e, per la 12ª, da IGC (`visa`),
//! Copyright © Intel Corporation, licenza MIT, confrontati con ciò che scrivono `ocloc` e `iga64`, il
//! compilatore e l'assemblatore di Intel (`tests/eu.rs`).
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
//! Alla 12,5 il registro coi posti, che li conta da sé, viene prima degli altri; di questi il lancio
//! ne porta uno: il programma legge le parole dall'ottava in su dalla riga `REST` della tabella.
//!
//! La 12ª ha le stesse istruzioni in altre caselle (`xe`), e non guarda più se un registro è pronto:
//! glielo dice il programma, istruzione per istruzione (`W::put`). Anche la 7ª ne sposta qualcuna
//! (`seven`); azzera da sé i float piccolissimi, sempre, e Ivy Bridge fa meno cose in un colpo (`ivy`).
//! La 12,5 (qui la 13) divide i conti tra float da quelli tra interi, e ha altri messaggi di memoria.

use crate::opt::{self, Target};
use crate::shape::{self, Near};
use crate::{tgsi, AtomOp as A, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, BUFS, R};
use alloc::{vec, vec::Vec};
use core::mem::take;
use core::ops::Range;

/// Ciò che cambia da una scheda all'altra.
#[derive(Clone, Copy, Debug)]
pub struct Chip {
    /// Generazione: 7 (anche 7,5), 8, 9 (anche 9,5), 11, 12, o 13 per la 12,5.
    pub ver: u32,
    /// Ivy Bridge, la prima 7ª: ha la memoria su un'altra porta, e certe istruzioni solo a 8 corsie.
    pub ivy: bool,
    /// Core Ultra, la 12,5 dentro il processore: aspetta la memoria in un altro modo.
    pub ultra: bool,
    /// Moltiplica due interi a 32 bit in un colpo: solo le 8 e le 9, tranne quelle a basso consumo.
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
    /// Non si lancia su due unità appaiate (la 12ª): una porterebbe l'altra a una barriera non sua.
    pub alone: bool,
}

impl Kernel {
    /// Thread di un gruppo.
    pub fn threads(&self) -> u32 {
        self.width.div_ceil(self.lanes)
    }
}

/// Parole davanti ai parametri: primo filo e primo blocco del lancio.
pub const HEAD: u32 = 2;
/// La riga della tabella, dopo i buffer, con le parole che il lancio della 12,5 non porta.
pub const REST: u32 = BUFS as u32;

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
    /// 1: senza segno; 2: cambiato di segno.
    sign: u32,
    imm: u32,
}

const fn grf(at: u32, ty: Ty) -> Arg {
    Arg { file: GRF, at, ty, step: VEC, sign: 0, imm: 0 }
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
/// Quale memoria del blocco usa il thread (Haswell).
const SR1: Arg = Arg { at: 0x70 * 32 + 4, ..arf(0x70, Uw) };

impl Arg {
    fn ty(self, ty: Ty) -> Self {
        Arg { ty, ..self }
    }
    fn minus(self) -> Self {
        match self.ty {
            _ if self.file != IMM => Arg { sign: self.sign ^ 2, ..self },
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
    /// Il posto, come lo scrive la 12ª.
    fn place(&self) -> u128 {
        (self.at as u128) << 1 | self.file as u128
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
const F32TO16: u128 = 19;
const F16TO32: u128 = 20;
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
const X16: u128 = 4 << 21;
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

/// `n` bit di `v` dal `from` in su, messi dal `to` in su.
const fn field(v: u128, from: u32, n: u32, to: u32) -> u128 {
    (v >> from & ((1 << n) - 1)) << to
}

/// La parola di comando nella forma della 12ª: codice, quante corsie, la metà alta, il segno, anche
/// le corsie spente, l'accumulatore, il confronto.
const fn xe(c: u128) -> u128 {
    let op = field(c, 0, 7, 0) + if c & 0x7f < 32 { 96 } else { 0 };
    op | field(c, 21, 3, 16) | field(c, 12, 1, 20) | field(c, 16, 1, 24) | field(c, 20, 1, 28) | field(c, 34, 1, 31) | field(c, 28, 1, 33) | field(c, 24, 4, 92)
}

/// Un'istruzione nelle caselle della 7ª: anche le corsie spente, poi provenienza e tipo dei tre operandi.
const fn seven(w: u128) -> u128 {
    let rest = w & !(0x1fff << 34 | 0x3f << 89);
    rest | field(w, 34, 1, 9) | field(w, 35, 5, 32) | field(w, 41, 5, 37) | field(w, 89, 5, 42)
}

// Istruzioni che ha solo la 12ª, già nella sua forma. Fermarsi: per niente, finché chi è in volo ha
// letto, finché ha finito, alla barriera.
const SYNC: u128 = 1 | 1 << 31 | 1 << 48;
const ALL_READ: u128 = SYNC | 2 << 92;
const ALL_DONE: u128 = SYNC | 3 << 92;
const MEET: u128 = SYNC | 14 << 92;
const NOP: u128 = 96;
/// Riscrive r1 con sé stesso (`csel`): senza, un salto che divide le corsie può bloccare la scheda
/// (Wa_16012061344). Chi legge r1 non lo aspetta: prima o dopo, ci trova lo stesso.
const SELF: u128 = 0x0105_0105_1d05_0105_0104_0d50_8002_0072;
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
/// Chi riceve i messaggi: sincronia, fine del thread, le due porte della memoria; alla 12,5 una per la
/// memoria del blocco e una per il resto.
const GATE: u32 = 3;
const SPAWN: u32 = 7;
const HDC0: u32 = 10;
const HDC1: u32 = 12;
const LOCAL: u32 = 14;
const UGM: u32 = 15;
/// La memoria del blocco nel posto della tabella delle superfici.
const SLM: u32 = 0xfe;
/// Nei messaggi della 12,5: indirizzi e parole da 32 bit; una riga della tabella, senza la cache più
/// vicina, che sui Core Ultra nessuno svuota.
const WORDS: u64 = 2 << 9 | 2 << 7;
const TABLE: u64 = 3 << 29 | 2 << 17;
/// Nel descrittore di un messaggio, dove il programma dice che è l'ultimo.
const EOT: u64 = 1 << 31;

/// Un ramo o un ciclo aperto, coi salti che aspettano di sapere dove arrivare.
struct Open {
    /// L'`if`, o la prima istruzione del ciclo.
    start: usize,
    els: Option<usize>,
    /// Chi salta alla fine di questo pezzo quando nessuna corsia è rimasta accesa.
    ends: Vec<usize>,
    /// Uscite e salti al giro dopo: arrivano al `while`.
    outs: Option<Vec<usize>>,
    /// I registri ancora occupati per chi arriva alla fine con un salto.
    busy: Busy,
}

/// Di che cosa si aspetta la fine: i 128 registri, i segni, la memoria del blocco (chi la sta leggendo).
const FLAGS: usize = 128;
const BLOCK: usize = 129;
const SPOTS: usize = 130;
/// Per ognuno i gettoni di chi lo sta scrivendo, poi per ognuno quelli di chi lo sta leggendo.
type Busy = [u16; 2 * SPOTS];
/// Dove va un'istruzione: in fila coi conti tra float, in fila con quelli tra interi, o per conto suo.
const FLOAT: usize = 0;
const INT: usize = 1;
const SLOW: usize = 2;

/// Due strade si uniscono: è occupato ciò che lo è in una delle due.
fn join(a: &mut Busy, b: &Busy) {
    a.iter_mut().zip(b).for_each(|(a, b)| *a |= b);
}

/// I registri che un'istruzione su `n` corsie tocca.
fn span(a: Arg, n: u32) -> Range<usize> {
    if a.file != GRF {
        return 0..0;
    }
    let size = match a.step {
        ONE => 4,
        VEC if matches!(a.ty, Uw | Iw) => 2 * n,
        _ => 4 * n,
    };
    a.at as usize / 32..(a.at + size).div_ceil(32) as usize
}

struct W<'a> {
    chip: Chip,
    code: Vec<u128>,
    lanes: u32,
    /// Corsie come le vuole l'istruzione.
    x: u128,
    /// Registro vero di ogni registro del programma; da `temps` in su sono costanti e parametri.
    real: &'a [u32],
    temps: u32,
    fixed: &'a [Arg],
    /// Byte: le corsie, le parole uguali per tutti, il primo valore, e i registri d'appoggio per
    /// indirizzi, dati e parole sole.
    lid: u32,
    head: u32,
    base: u32,
    ta: u32,
    td: u32,
    ts: u32,
    /// Il registro di cui il segno dice già se è vero.
    flag: Option<u32>,
    open: Vec<Open>,
    slm: bool,
    alone: bool,
    /// Per la 12ª (`put`): i registri occupati, il prossimo gettone, e in ogni fila l'ultima
    /// istruzione che ha scritto o letto ogni registro.
    busy: Busy,
    token: u32,
    last: [[u32; 2 * SPOTS]; 2],
    /// Istruzioni in ogni fila fin qui, e fin dove si sa che sono finite.
    now: [u32; 2],
    past: [u32; 2],
    /// Qui si arriva da più strade: la prossima aspetta tutte quelle in fila.
    first: bool,
}

impl W<'_> {
    fn ty(&self, a: Arg) -> u128 {
        match (a.ty, self.chip.ver) {
            (Ud, 12..) => 2,
            (D, 12..) => 6,
            (Uw, 12..) => 1,
            (Iw, 12..) => 5,
            (F, 12..) => 10,
            (Hf, 12..) => 9,
            (Ud, _) => 0,
            (D, _) => 1,
            (Uw, _) => 2,
            (Iw, _) => 3,
            (F, 11) => 9,
            (F, _) => 7,
            (Hf, 11) => 8,
            (Hf, _) => 10,
        }
    }

    /// Quante istruzioni indietro sta la `at` nella fila `q`; zero se è già finita.
    fn back(&self, q: usize, at: u32) -> u32 {
        if at > self.past[q] { (self.now[q] + 1 - at).min(7) } else { 0 }
    }

    /// Mette in fila un'istruzione che scrive i registri `d` e legge `s`. Fino all'11ª la scheda sa
    /// da sola chi deve aspettare chi; alla 12ª lo dicono i bit 8-15. Le istruzioni comuni finiscono
    /// nell'ordine in cui partono: basta dire quante indietro sta quella da aspettare. Messaggi e
    /// conti lenti (`SLOW`) finiscono quando vogliono: ognuno prende uno di 16 gettoni, e chi tocca i
    /// suoi registri aspetta il gettone. Chi ne aspetta di più si fa precedere da istruzioni vuote.
    ///
    /// Alla 12,5 le file sono due (`run`), e una non sa a che punto è l'altra: anche chi riscrive un
    /// registro, o i segni, aspetta l'altra fila. La distanza dice quale: 1 la prima, 2 la seconda, 3
    /// tutte e due. Accanto a un gettone non c'è posto per dirlo, e vale `near`: la fila dei numeri che
    /// l'istruzione legge, o tutte per un messaggio.
    fn put(&mut self, mut w: u128, run: usize, near: usize, d: Range<usize>, s: [Range<usize>; 3]) {
        if self.chip.ver >= 12 {
            let slow = run == SLOW;
            let s: Vec<usize> = s.into_iter().flatten().collect();
            let done = d.clone().chain(s.iter().copied()).fold(0, |t, r| t | self.busy[r]);
            let read = d.clone().fold(0, |t, r| t | self.busy[SPOTS + r]) & !done;
            // Chi legge i segni, e chi li scrive: un confronto.
            let (asks, sets) = ((w >> 24 & 1 == 1).then_some(FLAGS), (w & 0x7f == CMP + 96).then_some(FLAGS));
            let back = [FLOAT, INT].map(|q| {
                let last = &self.last[q];
                let mut at = s.iter().fold(0, |at, r| last[*r].max(at));
                if q != run {
                    at = d.clone().chain(sets).fold(at, |at, r| at.max(last[r]).max(last[SPOTS + r]));
                    at = asks.map_or(at, |r| last[r].max(at));
                }
                if self.first { 1 } else { self.back(q, at) }
            });
            if take(&mut self.first) {
                self.past = self.now;
            }
            let need = (back[0] > 0) as usize | (back[1] > 0) as usize * 2;
            let mut back = back.into_iter().filter(|b| *b > 0).min().unwrap_or(0);
            let named = back | if self.chip.ver > 12 { [0, 0x10, 0x18, 8][need] } else { 0 };
            if (slow || done != 0) && need & !near != 0 {
                self.code.push(SYNC | (named as u128) << 8);
                back = 0;
            }
            // Nell'istruzione sta la distanza con un gettone finito, o da sola, o un gettone da solo.
            let (mut more, mut also) = (done, read);
            let far = if back > 0 { 0x80 | back << 4 } else { 0 };
            let wait = if slow {
                self.token | if back > 0 { far } else { 0x40 }
            } else if done != 0 {
                more &= more - 1;
                done.trailing_zeros() | if back > 0 { far } else { 0x20 }
            } else if read != 0 && back == 0 {
                also &= also - 1;
                0x30 | read.trailing_zeros()
            } else {
                named
            };
            for t in 0..16 {
                for (set, kind) in [(more, 0x20), (also, 0x30)] {
                    if set >> t & 1 == 1 {
                        self.code.push(SYNC | (kind | t) << 8);
                    }
                }
            }
            w |= (wait as u128) << 8;
            // Un gettone che si riusa la scheda lo aspetta da sola.
            let done = done | (slow as u16) << self.token;
            self.busy[..SPOTS].iter_mut().for_each(|b| *b &= !done);
            self.busy[SPOTS..].iter_mut().for_each(|b| *b &= !(done | read));
            let to = d.chain(sets).chain(s.into_iter().chain(asks).map(|r| SPOTS + r));
            if slow {
                to.for_each(|r| self.busy[r] |= 1 << self.token);
                self.token = (self.token + 1) % 16;
            } else {
                self.now[run] += 1;
                to.for_each(|r| self.last[run][r] = self.now[run]);
            }
        }
        self.code.push(w);
    }

    /// Un'istruzione con uno o due operandi. Una costante può stare solo nell'ultimo: dal primo
    /// passa in un registro.
    fn alu(&mut self, ctl: u128, d: Arg, s: &[Arg]) {
        if let [a @ Arg { file: IMM, .. }, b] = *s {
            let a = self.held(a, 3);
            return self.alu(ctl, d, &[a, b]);
        }
        // Alla 7ª un confronto che scrive solo il segno lascia il posto a un altro thread
        // (WaCMPInstNullDstForcesThreadSwitch).
        let (ctl, d) = if self.chip.ver == 7 && ctl & 0x7f == CMP && d.file == ARF { (ctl | SWITCH, d.ty(D)) } else { (ctl, d) };
        // Un mezzo float si scrive in una parola intera.
        let step = if matches!(d.ty, Hf | Iw) { 2 } else { 1 };
        let new = self.chip.ver >= 12;
        let mut w = if new {
            xe(ctl) | self.ty(d) << 36 | step << 48 | d.place() << 50
        } else {
            ctl | (d.file as u128) << 35 | self.ty(d) << 37 | (d.at as u128) << 48 | step << 61
        };
        for (i, a) in s.iter().enumerate() {
            let step = a.step as u128;
            w |= match a.file {
                // Una costante a 16 bit va in tutte e due le metà della parola.
                IMM if matches!(a.ty, Uw | Iw | Hf) => (a.imm as u128 & 0xffff) * 0x1_0001 << 96,
                IMM => (a.imm as u128) << 96,
                _ if new => (step & 3 | a.place() << 2 | step >> 2 << 17) << [64, 96][i] | (a.sign as u128) << [44, 120][i],
                _ => (a.at as u128 | (a.sign as u128) << 13 | step << 16) << [64, 96][i],
            };
            w |= if new { self.ty(*a) << [40, 88][i] | ((a.file == IMM) as u128) << (46 + i) } else { (a.file as u128 | self.ty(*a) << 2) << [41, 89][i] };
        }
        if self.chip.ver == 7 {
            w = seven(w);
        }
        let n = 1 << field(ctl, 21, 3, 0);
        let from = [0, 1, 2].map(|i| s.get(i).map_or(0..0, |a| span(*a, n)));
        let real = |a: &Arg| matches!(a.ty, F | Hf);
        let (run, near) = match self.chip.ver {
            13 => (if real(&d) { FLOAT } else { INT }, if s.iter().all(real) { 1 } else { 2 }),
            _ => (FLOAT, 3),
        };
        self.put(w, if ctl & 0x7f == MATH { SLOW } else { run }, near, span(d, n), from);
    }

    /// d = a × b + c, tutti in registri.
    fn mad(&mut self, x: u128, d: Arg, s: [Arg; 3]) {
        let [a, b, c] = s.map(|a| (a.at as u128, a.step == ONE));
        let (op, to) = (MAD | x, (d.at as u128) << 51);
        let w = match self.chip.ver {
            12.. => {
                let one = |(at, one): (u128, bool), lo: u32, far: u128| if one { 0 } else { 1 << lo | far } | (1 | at << 1) << (lo + 2);
                let far = |at: u32| 1 << at | 1 << (at + 8);
                xe(op) | 0xa << 36 | 2 << 40 | 1 << 50 | to | 2 << 80 | 2 << 88 | one(c, 64, far(35)) | one(a, 96, far(83)) | one(b, 112, 0)
            }
            11 => {
                let one = |(at, one): (u128, bool), lo: u32| (1 | if one { 0 } else { 3 << 3 | 1 << 5 } | at << 7) << lo;
                op | 1 << 35 | 1 << 46 | to | one(c, 64) | one(a, 85) | (1 | (!b.1 as u128) << 5 | b.0 << 7) << 106
            }
            _ => {
                // La forma a quattro componenti, l'unica che ha: x, y, z e w in fila, o la stessa parola.
                let four = |(at, one): (u128, bool)| if one { 1 } else { 0xe4 << 1 } | (at / 4 % 8) << 9 | (at / 32) << 12;
                op | 1 << 8 | 0xf << 49 | to | four(c) << 64 | four(a) << 85 | four(b) << 106
            }
        };
        self.put(w, FLOAT, if self.chip.ver == 13 { 1 } else { 3 }, span(d, self.lanes), s.map(|a| span(a, self.lanes)));
    }

    /// Un messaggio: `a` è il primo pacco di registri, `data` il secondo e quanti sono. La metà alta di
    /// `desc` è la riga della tabella, che la 12,5 vuole altrove.
    fn send(&mut self, ctl: u128, unit: u32, d: Arg, a: Arg, data: Option<(Arg, u32)>, desc: u64) {
        let (w, v) = (ctl | cond(unit), desc as u128);
        let nr = |a: Arg| a.at as u128 / 32;
        let w = match data {
            _ if self.chip.ver >= 12 => {
                let (b, n) = data.unwrap_or((NULL, 0));
                xe(w | SEND) | field(v, 31, 1, 34) | field(v, 20, 5, 51) | field(v, 25, 5, 67) | field(v, 30, 1, 122) | field(v, 0, 11, 81) | field(v, 11, 9, 113)
                    | field(v, 32, 2, 64) | field(v, 34, 2, 96) | (n as u128) << 99 | d.place() << 50 | a.place() << 66 | b.place() << 98
            }
            // Alla 7ª anche tipi e passi, come li scrive Mesa, e mai meno di 8 corsie.
            None if self.chip.ver == 7 => {
                let few = if matches!(unit, GATE | SPAWN) { X8 } else { 0 };
                seven(w | few | v << 96 | SEND | (d.file as u128 | 2 << 2) << 35 | nr(d) << 53 | 1 << 61 | 1 << 41 | nr(a) << 69 | 0x8d << 80 | 3 << 89)
            }
            None => w | v << 96 | SEND | (d.file as u128) << 35 | nr(d) << 53 | 1 << 41 | nr(a) << 69 | 3 << 89,
            Some((b, n)) => w | v << 96 | SENDS | (d.file as u128) << 35 | 1 << 36 | nr(b) << 44 | nr(d) << 53 | (n as u128) << 64 | nr(a) << 69,
        };
        let regs = |a: Arg, n: u32| if a.file == GRF { a.at as usize / 32..a.at as usize / 32 + n as usize } else { 0..0 };
        let (long, back) = ((desc >> 25) as u32 & 15, (desc >> 20) as u32 & 31);
        // La 12,5 può scrivere nella memoria del blocco prima di aver risposto a chi la leggeva.
        let local = unit == LOCAL;
        let from = [regs(a, long), data.map_or(0..0, |(b, n)| regs(b, n)), if local && back == 0 { BLOCK..BLOCK + 1 } else { 0..0 }];
        self.put(w, if desc & EOT == 0 { SLOW } else { FLOAT }, 3, regs(d, back), from);
        if local && back > 0 {
            self.busy[BLOCK] |= 1 << ((self.token + 15) % 16);
        }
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

    /// Un valore per corsia, scritto per intero in registri: i messaggi vogliono così. Anche le
    /// costanti dei conti lenti: sulla 12ª un thread spento, appaiato a uno acceso, esegue lo stesso
    /// l'istruzione di `held`, e le cambierebbe a chi le sta ancora leggendo.
    fn full(&mut self, a: Arg, tmp: u32) -> Arg {
        if a.full() {
            return a;
        }
        self.mov(grf(tmp, Ud), a.ty(Ud));
        grf(tmp, a.ty)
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
        } else if self.chip.ver >= 12 {
            self.mach(0, d, a, b);
        } else {
            let (lo, hi) = (grf(self.ta, Ud), grf(self.td, Ud));
            self.alu(MUL | self.x, lo, &[a, b.word(0)]);
            self.alu(MUL | self.x, hi, &[a, b.word(1)]);
            self.alu(SHL | self.x, hi, &[hi, imm(16, Ud)]);
            self.alu(ADD | self.x, d, &[lo, hi]);
        }
    }

    /// Un prodotto a 64 bit in due tempi: con `KEEP` dà la metà alta, senza (la 12ª) quella bassa.
    fn mach(&mut self, keep: u128, d: Arg, a: Arg, b: Arg) {
        self.halves(|w, h, x| {
            let (d, a, b) = (d.half(h), a.half(h), b.half(h));
            // Alla 7ª `mul` prende da sé solo i 16 bit bassi del secondo numero.
            w.alu(MUL | X8 | ALL, ACC.ty(d.ty), &[a, if w.chip.ver == 7 { b } else { b.word(0) }]);
            if w.chip.ivy && h == 1 {
                // Per le corsie dalla 8 in su cercherebbe un altro accumulatore, che non c'è.
                let t = grf(w.ta, d.ty);
                w.alu(MACH | X8 | ALL | keep, t, &[a, b]);
                w.alu(MOV | x, d, &[t]);
            } else {
                w.alu(MACH | x | keep, d, &[a, b]);
            }
        });
    }

    /// Le istruzioni che fanno solo 8 corsie: una volta per metà.
    fn halves(&mut self, mut f: impl FnMut(&mut Self, u32, u128)) {
        for h in 0..self.lanes / 8 {
            f(self, h, X8 | if h == 1 { HIGH } else { 0 });
        }
    }

    /// Una volta per tutte le corsie; a metà per volta dove Ivy Bridge non ne fa 16.
    fn whole(&mut self, mut f: impl FnMut(&mut Self, u32, u128)) {
        if self.chip.ivy {
            return self.halves(f);
        }
        let x = self.x;
        f(self, 0, x);
    }

    /// d = a / b tra float: dalla 12ª non c'è più l'istruzione. I due numeri si spostano della stessa
    /// potenza di due, dove il conto non esce dai limiti; poi il quoziente, e ciò che gli manca. `p` e
    /// `r` hanno il segno cambiato.
    fn fdiv(&mut self, d: Arg, a: Arg, b: Arg) {
        let (x, [p, q, r]) = (self.x, [self.ta, self.td, self.td + 4 * self.lanes].map(|at| grf(at, F)));
        let (by, top) = (r.ty(Ud), imm(0x7e00_0000, Ud));
        self.alu(AND | x, p.ty(Ud), &[a.ty(Ud), top]);
        self.alu(AND | x, q.ty(Ud), &[b.ty(Ud), top]);
        self.alu(ADD | x, by, &[p.ty(Ud), q.ty(Ud)]);
        self.alu(SHR | x, by, &[by, imm(1, Ud)]);
        self.alu(ADD | x, by, &[by.minus(), imm(0x7e80_0000, Ud)]);
        self.alu(MUL | x, p, &[r.minus(), a]);
        self.alu(MUL | x, q, &[r, b]);
        self.alu(MATH | cond(INV) | x, r, &[q.minus()]);
        self.alu(MUL | x, d, &[p, r]);
        self.mad(x, p, [q, d, p]);
        self.mad(x, p, [p, r, d]);
        // Zero, infinito e NaN li dà giusti il primo quoziente: la correzione li perde.
        self.alu(CMP | x | GT, NULL.ty(F), &[Arg { sign: 1, ..p }, imm(0, F)]);
        self.alu(MOV | x | YES, d, &[p]);
        self.flag = None;
    }

    /// d = a / b senza segno: la 12,5 non ha più l'istruzione. Il reciproco in float, un filo più
    /// piccolo del vero, dà un quoziente mai troppo grande; quello del resto vi aggiunge ciò che
    /// manca, tranne al più uno. `b` non è mai una costante: `opt` ne fa un prodotto.
    fn div(&mut self, d: Arg, a: Arg, b: Arg) {
        let (x, a) = (self.x, self.held(a, 0));
        let [t, q, r] = [self.ta, self.td, self.td + 4 * self.lanes].map(|at| grf(at, Ud));
        self.alu(MOV | x, r.ty(F), &[b]);
        self.alu(MATH | cond(INV) | x, r.ty(F), &[r.ty(F)]);
        self.alu(MUL | x, r.ty(F), &[r.ty(F), imm(0x3f7f_ffe0, F)]); // 1 - 2^-19
        self.alu(MOV | x, t.ty(F), &[a]);
        self.alu(MUL | x, t.ty(F), &[t.ty(F), r.ty(F)]);
        self.alu(MOV | x, q, &[t.ty(F)]);
        self.mach(0, t, q, b);
        self.alu(ADD | x, t, &[a, t.minus()]);
        self.halves(|w, h, x| {
            let (s, r) = (grf(w.ts, F), r.half(h).ty(F));
            w.alu(MOV | x, s, &[t.half(h)]);
            w.alu(MUL | x, r, &[s, r]);
        });
        self.alu(MOV | x, r, &[r.ty(F)]);
        self.alu(ADD | x, q, &[q, r]);
        self.alu(MUL | x, r, &[b, r.word(0)]);
        self.alu(ADD | x, t, &[t, r.minus()]);
        self.alu(CMP | x | GE, NULL, &[t, b]);
        self.alu(ADD | x | YES, q, &[q, imm(1, Ud)]);
        self.alu(CMP | x | EQ, NULL, &[b.ty(D), imm(0, D)]);
        self.alu(SEL | x | NO, d, &[q, imm(!0, Ud)]);
        self.flag = None;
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
            let (c, s) = if left { (swapped, [b, a]) } else { (c, [a, b]) };
            self.whole(|w, h, x| w.alu(CMP | x | c, d.half(h), &s.map(|a| a.half(h))));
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
                self.mach(KEEP, d, a, b);
            }
            B::Shl | B::Shr | B::Sar => self.alu([SHL, SHR, ASR][o as usize - B::Shl as usize] | x, d, &[a, b.ty(Ud)]),
            B::Div if self.chip.ver > 12 => self.div(d, a, b),
            B::Div => {
                let (a, b) = (self.full(a, self.ta), self.full(b, self.td));
                self.alu(CMP | x | EQ, NULL, &[b.ty(D), imm(0, D)]);
                self.halves(|w, h, x| w.alu(MATH | cond(IQOT) | x, d.half(h), &[a.half(h), b.half(h)]));
                self.alu(MOV | x | YES, d, &[imm(!0, Ud)]);
                self.flag = None;
            }
            B::FDiv if self.chip.ver >= 12 => self.fdiv(d, a, b),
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
        let old = self.chip.ver == 7;
        let math = |w: &mut Self, f: u32| {
            let a = w.full(af, w.ta);
            // Alla 7ª Mesa dice anche che un secondo numero non c'è.
            w.alu(MATH | cond(f) | x, df, &[a, Arg { step: VEC, ..NULL.ty(F) }][..1 + old as usize]);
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
            // La 7ª non sa che cos'è un mezzo float: lo legge e lo scrive con due istruzioni sue.
            U::HToF if old => {
                let a = self.held(a, 0);
                self.alu(F16TO32 | x, df, &[a.word(0)]);
            }
            U::HToF => self.alu(MOV | x, df, &[a.word(0).ty(Hf)]),
            U::FToH => {
                let a = self.held(af, 0);
                self.alu(CMP | x | NE, NULL.ty(F), &[a, a]);
                let (op, ty) = if old { (F32TO16, Iw) } else { (MOV, Hf) };
                self.alu(op | x, d.ty(ty), &[a]);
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
        let mut desc = (regs << 25 | if d.is_some() { regs << 20 } else { 0 }) as u64;
        let d = d.unwrap_or(NULL);
        if self.chip.ver > 12 {
            // Ai Core Ultra la risposta non può arrivare nei registri che il messaggio manda.
            let apart = |w: &mut Self, s: Arg, tmp: u32| {
                if !w.chip.ultra || s.at != d.at {
                    return s;
                }
                w.mov(grf(tmp, Ud), s);
                grf(tmp, Ud)
            };
            let a = apart(self, a, self.ta);
            let data = data.map(|(b, n)| (apart(self, b, self.td), n * regs));
            let (unit, how) = if m == Mem::Group { (LOCAL, 0) } else { (UGM, TABLE | (table as u64) << 32) };
            return self.send(self.x, unit, d, a, data, desc | how | WORDS | kind as u64);
        }
        // Ivy Bridge riceve gli stessi messaggi all'altra porta, con altri numeri.
        let unit = if self.chip.ivy { HDC0 } else { HDC1 };
        desc += (kind << 8 | table) as u64 + ((self.chip.ivy as u64) << 16);
        match data {
            Some((b, n)) if self.chip.ver < 9 => {
                // Un pacco solo: i dati subito dopo gli indirizzi.
                self.mov(grf(self.ta, Ud), a);
                for i in 0..n {
                    let step = i * 4 * self.lanes;
                    self.mov(grf(self.td + step, Ud), grf(b.at + step, Ud));
                }
                self.send(self.x, unit, d, grf(self.ta, Ud), None, desc + (((n * regs) as u64) << 25));
            }
            _ => self.send(self.x, unit, d, a, data.map(|(b, n)| (b, n * regs)), desc),
        }
    }

    /// Fine di un pezzo: chi la aspettava salta all'istruzione `to`.
    fn land(&mut self, who: &[usize], to: usize, bit: u32) {
        for &i in who {
            let far = to as i32 - i as i32;
            // In byte; la 7ª conta a otto per volta, in 16 bit.
            let far = if self.chip.ver == 7 { far * 2 & 0xffff } else { far * 16 };
            self.code[i] |= (far as u32 as u128) << bit;
        }
    }

    /// Scrive un salto; `jip` e `uip` si riempiono dopo.
    fn jump(&mut self, op: u128) -> usize {
        let one = matches!(op & 0x7f, ENDIF | WHILE);
        if self.chip.ver == 12 && matches!(op & 0x7f, IF | BREAK | WHILE) {
            self.put(SELF, FLOAT, 3, 0..0, [1..2, 0..0, 0..0]);
        }
        let op = op | self.x;
        // Alla 12,5 un salto sta in fila coi conti tra interi, e aspetta il segno scritto dall'altra.
        // Non lo si conta: chi verrà dopo aspetterà al più un'istruzione di troppo.
        let far = if self.chip.ver > 12 && op & YES != 0 { self.back(FLOAT, self.last[FLOAT][FLAGS]) } else { 0 };
        self.code.push(match one {
            _ if self.chip.ver >= 12 => xe(op) | if one { 1 << 46 } else { 3 << 46 } | if far > 0 { (0x10 | far as u128) << 8 } else { 0 },
            // Alla 7ª le distanze stanno dopo operandi che non contano: quelli che scrive Mesa.
            _ if self.chip.ver == 7 => {
                op | match op & 0x7f {
                    IF => 0x2000_3c84,
                    BREAK => 0x8d_0000_2000_1c84,
                    CONT => 0x60_1400_3400_1c00,
                    _ => 0x8d_0000_2000_3c84,
                } << 32
            }
            // Due costanti intere con segno: o solo la seconda, o al posto dei primi operandi.
            true => op | 1 << 61 | 3 << 89 | 1 << 91,
            false => op | 1 << 61 | 3 << 41 | 1 << 43,
        });
        self.code.len() - 1
    }

    /// Qui arriva anche chi salta, con quei registri ancora occupati.
    fn meet(&mut self, busy: &Busy) {
        join(&mut self.busy, busy);
        self.first = true;
    }

    /// Aspetta che sia finito tutto (la 12ª).
    fn all(&mut self) {
        if self.chip.ver >= 12 {
            self.code.extend([ALL_READ, ALL_DONE]);
            self.busy = [0; 2 * SPOTS];
            self.first = true;
        }
    }

    fn flow(&mut self, op: &Op) {
        const JIP: u32 = 96;
        let uip = if self.chip.ver == 7 { 112 } else { 64 };
        match *op {
            Op::If(c) => {
                let when = self.test(c);
                let start = self.jump(IF | when);
                self.open.push(Open { start, els: None, ends: vec![], outs: None, busy: self.busy });
            }
            Op::Loop => {
                self.flag = None;
                self.open.push(Open { start: self.code.len(), els: None, ends: vec![], outs: Some(vec![]), busy: [0; 2 * SPOTS] });
                // Che cosa è in volo alla fine di un giro qui non si sa ancora: si aspetta tutto.
                self.all();
            }
            Op::BreakIf(c) | Op::NextIf(c) => {
                let when = self.test(c);
                let i = self.jump(when | if matches!(op, Op::BreakIf(_)) { BREAK } else { CONT });
                if let Some(o) = self.open.last_mut() {
                    o.ends.push(i);
                    join(&mut o.busy, &self.busy);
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
                    self.meet(&o.busy);
                    o.busy = self.busy;
                    self.open.push(o);
                }
            }
            Op::EndIf => {
                self.flag = None;
                let i = self.jump(ENDIF);
                if let Some(o) = self.open.pop() {
                    self.land(&o.ends, i, JIP);
                    self.land(&[o.start], i, uip);
                    let last = o.els.unwrap_or(o.start);
                    self.land(&[last], i, JIP);
                    if let Some(e) = o.els.filter(|_| self.chip.ver > 7) {
                        self.land(&[e], i, uip);
                    }
                    self.meet(&o.busy);
                }
                match self.open.last_mut() {
                    Some(up) => {
                        up.ends.push(i);
                        join(&mut up.busy, &self.busy);
                    }
                    None => self.land(&[i], i + 1, JIP),
                }
            }
            _ => {
                self.flag = None;
                let i = self.jump(WHILE);
                if let Some(o) = self.open.pop() {
                    self.land(&[i], o.start, JIP);
                    self.land(&o.ends, i, JIP);
                    self.land(&o.outs.unwrap_or_default(), i, uip);
                    self.meet(&o.busy);
                }
            }
        }
    }

    /// Aspetta che ciò che il thread ha scritto lo vedano tutti; dalla 11 la memoria del blocco sta
    /// per conto suo. Alla 12,5 prima finisce tutto ciò che è in volo (Wa_14014063774), e alla fine
    /// del thread (`last`) basta che i buffer siano arrivati (Wa_22013689345).
    fn fence(&mut self, last: bool) {
        let (s, new) = (grf(self.ts, Ud), self.chip.ver > 12);
        let (x, all) = match (self.chip.ultra, last) {
            _ if !new => (X8, [(HDC0, 0x0219_e000), (HDC0, 0x0219_e000 | SLM as u64)]),
            (ultra, true) => (X1, [(UGM, if ultra { 0x0210_641f } else { 0x0214_021f }); 2]),
            (ultra, _) => (X1, [(UGM, if ultra { 0x0210_241f } else { 0x0214_161f }), (LOCAL, 0x0210_001f)]),
        };
        if new {
            self.all();
        }
        let two = self.slm && self.chip.ver >= 11 && !(new && last);
        for (unit, desc) in all.into_iter().take(1 + two as usize) {
            self.send(x | ALL, unit, s, grf(0, Ud), None, desc);
            self.alu(MOV | X8 | ALL, NULL, &[s.ty(D)]);
        }
    }

    fn barrier(&mut self) {
        self.fence(false);
        self.alone |= self.chip.ver >= 12 && !self.open.is_empty();
        // Il numero della barriera sta in r0.2; alla 12,5 quanti thread aspettare, da scrivere due volte.
        let id = match self.chip.ver {
            7 | 8 => 0x0f00_0000,
            9 => 0x8f00_0000,
            13 => 0xff00_0000,
            _ => 0x7f00_0000,
        };
        let (s, t) = (grf(self.ts, Ud), grf(self.ta, Ud));
        self.alu(AND | X8 | ALL, s, &[one(8), imm(id, Ud)]);
        if self.chip.ver > 12 {
            self.alu(SHR | X8 | ALL, t, &[s, imm(8, Ud)]);
            self.alu(OR | X8 | ALL, s, &[s, t]);
        }
        if (8..12).contains(&self.chip.ver) {
            self.alu(MOV | X1 | ALL | SWITCH, N0, &[imm(0, Ud)]);
        }
        self.send(X1 | ALL, GATE, NULL, s, None, 0x0200_0004);
        if self.chip.ver < 12 { self.alu(WAIT | X1 | ALL, N0, &[N0]) } else { self.code.push(MEET) }
    }

    fn op(&mut self, op: &Op, wild: Option<u32>) -> Result<(), Error> {
        // Il tipo del messaggio, e per la 12,5: le atomiche danno in risposta il valore vecchio.
        let new = self.chip.ver > 12;
        let (word, few) = if self.lanes == 16 { (0x1e, 0) } else { (0x2e, 0x10) };
        let atomic = |old: u32, now: u32| if new { now } else { 2 << 6 | 0x20 | few | old };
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
            Op::Param(d, i) => self.mov(self.arg(d, Ud), one(self.head + 4 * (HEAD + i as u32))),
            Op::Sys(d, s) => {
                let (d, lid) = (self.arg(d, Ud), grf(self.lid, Uw));
                match s {
                    Sys::Gid => self.alu(ADD | self.x, d, &[lid, one(self.head)]),
                    Sys::Lid => self.mov(d, lid),
                    Sys::Group => self.mov(d, one(self.head + 4)),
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
                let d = self.arg(d, F);
                self.whole(|w, h, x| w.mad(x, d.half(h), s.map(|a| a.half(h))));
            }
            Op::Tri(T::Mad, ..) => return Err(Error::Unsupported), // lo toglie `TARGET`
            Op::Load(d, m, a) => {
                let a = addr(self, a);
                self.mem(m, if new { 0 } else { 1 << 6 | word }, Some(self.arg(d, Ud)), a, None);
            }
            Op::Store(m, a, v) => {
                let a = addr(self, a);
                let v = data(self, a, v);
                self.mem(m, if new { 4 } else { 9 << 6 | word }, None, a, Some((v, 1)));
            }
            Op::Atom(o, d, m, a, v) => {
                let o = match o {
                    A::And => atomic(1, 24),
                    A::Or => atomic(2, 25),
                    A::Xor => atomic(3, 26),
                    A::Swap => atomic(4, 11),
                    A::Add => atomic(7, 12),
                    A::IMax => atomic(10, 15),
                    A::IMin => atomic(11, 14),
                    A::Max => atomic(12, 17),
                    A::Min => atomic(13, 16),
                };
                let a = addr(self, a);
                let v = data(self, a, v);
                self.mem(m, o, Some(self.arg(d, Ud)), a, Some((v, 1)));
            }
            Op::Cas(d, m, a, old, new) => {
                let a = addr(self, a);
                let t = grf(self.td, Ud);
                self.mov(t, self.arg(old, Ud));
                self.mov(grf(self.td + 4 * self.lanes, Ud), self.arg(new, Ud));
                self.mem(m, atomic(14, 18), Some(self.arg(d, Ud)), a, Some((t, 2)));
            }
            Op::Barrier => self.barrier(),
            _ => self.flow(op),
        }
        Ok(())
    }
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
    let new = chip.ver > 12;
    // Alla 12,5 il registro coi posti delle corsie sta davanti alle parole uguali per tutti.
    let head = if new { 64 } else { 32 };
    let mut words = HEAD;
    for op in &ops {
        let (d, a) = match *op {
            Op::Const(d, v) => (d, imm(v, Ud)),
            Op::Param(d, i) => {
                words = words.max(HEAD + 1 + i as u32);
                (d, one(head + 4 * (HEAD + i as u32)))
            }
            _ => continue,
        };
        if let Some(k) = given.real[d.0 as usize].checked_sub(given.temps) {
            fixed[k as usize] = a;
        }
    }
    // Quelle che il lancio della 12,5 non porta si leggono a 1, 2, 4 registri per volta.
    let consts = match words.div_ceil(8) {
        n if new && n > 1 => 1 + (n - 1).next_power_of_two(),
        n => n,
    };
    // Le corsie: di più è più veloce, se registri e thread bastano.
    let fits = |lanes: u32| {
        let regs = 2 + consts + (given.temps as u32 + 3) * (lanes / 8) + 1;
        lanes <= chip.lanes && regs <= 128 && (!barrier || p.block().div_ceil(lanes) <= chip.threads)
    };
    let lanes = [16, 8].into_iter().find(|l| fits(*l)).ok_or(Error::TooBig)?;
    let shapes = (slm > 0).then(|| shape::of(Code { ops: &ops, regs: given.real.len() as u32, ..p }, Near::Block).regs);
    let width = if barrier { p.block() } else { lanes };
    let value = 4 * lanes;
    let mut w = W {
        chip,
        code: Vec::new(),
        lanes,
        x: if lanes == 16 { X16 } else { X8 },
        real: &given.real,
        temps: given.temps,
        fixed: &fixed,
        lid: if new { 32 } else { 32 * (1 + consts) },
        head,
        base: 32 * (2 + consts),
        ta: 32 * 127 - 3 * value,
        td: 32 * 127 - 2 * value,
        ts: 32 * 127,
        flag: None,
        open: Vec::new(),
        slm: slm > 0,
        alone: false,
        busy: [0; 2 * SPOTS],
        token: 0,
        last: [[0; 2 * SPOTS]; 2],
        now: [0; 2],
        past: [0; 2],
        first: true,
    };
    if chip.ver > 7 {
        // I numeri piccolissimi restano come sono, come fa il processore. La 7ª non lo sa fare.
        w.alu(OR | X1 | ALL | SWITCH, CR0, &[CR0, imm(0x4c0, Uw)]);
        w.first = true;
    } else if slm > 0 && !chip.ivy {
        // A Haswell lo dice il programma quale memoria è di questo gruppo: sta nella metà alta di r0.0.
        w.alu(MOV | X1 | ALL | SWITCH, SR1, &[one(0).word(1)]);
    }
    if new && consts > 1 {
        let (n, at) = (consts - 1, grf(w.ta, Ud));
        w.alu(MOV | X1 | ALL, at, &[imm(0, Ud)]);
        let block = 1 << 15 | (4 + n.trailing_zeros()) << 12; // 8 parole, o 16, o 32, tutte di fila
        w.send(X1 | ALL, UGM, grf(head + 32, Ud), at, None, (REST as u64) << 32 | TABLE | WORDS | (1 << 25 | n << 20 | block) as u64);
    }
    // Il primo filo e il blocco di questo gruppo, al posto di quelli del lancio.
    let uses = |s: Sys| ops.iter().any(|o| matches!(o, Op::Sys(_, t) if *t == s));
    if uses(Sys::Gid) {
        w.alu(MUL | X1 | ALL, one(w.ts), &[one(4), imm(width, Uw)]);
        w.alu(ADD | X1 | ALL, one(head), &[one(head), one(w.ts)]);
    }
    if uses(Sys::Group) {
        w.alu(ADD | X1 | ALL, one(head + 4), &[one(head + 4), one(4)]);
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
    if chip.ver >= 12 {
        // Niente in volo quando il thread finisce, e alla 12ª l'accumulatore a zero (Wa_1807084924,
        // Wa_14013672992, Wa_14010017096).
        w.fence(true);
        w.all();
        if !new {
            w.alu(MOV | X16 | ALL, ACC.ty(F), &[imm(0, F)]);
        }
    } else {
        // Una scheda 9 che finisce col segno appena scritto e mai letto si blocca al thread dopo
        // (WaClearArfDependenciesBeforeEot).
        w.alu(MOV | X1 | ALL, NULL.ty(Ud), &[FLAG]);
    }
    w.alu(MOV | X8 | ALL, grf(w.ts, Ud), &[grf(0, Ud)]);
    w.first = true;
    w.send(X1 | ALL, if new { GATE } else { SPAWN }, NULL, grf(w.ts, Ud), None, EOT | 0x0200_0010);
    if chip.ver >= 12 {
        w.code.push(NOP); // dopo la fine ci vuole un'istruzione vera (Wa_16013338947)
    }
    if chip.ver == 7 && w.code.len() > 1 << 14 {
        return Err(Error::TooBig); // un salto non ci arriverebbe
    }
    Ok(Kernel { code: w.code, lanes, width, consts, slm, barrier, alone: w.alone })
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
