//! Traduttore per le GPU NVIDIA dal 2014, e come si lancia un programma tradotto. Qui sta ciò che non
//! dipende dai bit delle istruzioni; quelle le scrivono `sm50` (Maxwell di seconda generazione e Pascal)
//! e `sm70` (Turing e Ampere). Tempi, regole e descrittori dal compilatore NAK di Mesa
//! (`src/nouveau/compiler/nak`, Copyright © 2022-2024 Collabora, MIT).
//!
//! Ogni filo ha fino a 255 registri e sette predicati; 32 fili vanno insieme finché fanno la stessa
//! strada. Costanti e parametri si leggono dentro le istruzioni e non occupano registri.
//!
//! La scheda non controlla se un dato è pronto: glielo dice chi traduce, istruzione per istruzione
//! (`put`).
//!
//! Tutte le app stanno in un solo spazio di indirizzi: i limiti dei buffer li controlla il programma,
//! che fuori legge zero e non scrive. Gli argomenti (`Kernel::args`) stanno nel buffer costante 0: primo
//! filo, primo blocco e parametri, quanti fili, poi l'indirizzo di ogni buffer e quanti byte ha ognuno.
//!
//! Senza memoria del blocco né barriere il blocco del programma non conta: ogni gruppo ha 128 fili, e
//! quelli di troppo si fermano subito. `Kernel::width` dice sempre quanti fili porta un gruppo.

mod sm50;
mod sm70;

use crate::opt::{self, Target};
use crate::shape::{self, Near, Shapes};
use crate::{math::SIGN, tgsi, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, R};
use alloc::{vec, vec::Vec};

/// Una generazione di schede.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub enum Arch {
    Maxwell,
    Pascal,
    Turing,
    Ampere,
}

/// Ciò che le schede sanno fare da sé.
const TARGET: Target = Target {
    // Hanno seno e coseno, ma perdono precisione lontano da zero.
    native: |o| !matches!(o, Op::Un(U::FNeg | U::FAbs | U::FSin | U::FCos, ..) | Op::Bin(B::IDiv | B::Rem | B::IRem, ..)),
    imm: |o| matches!(o, Op::Const(..) | Op::Param(..) | Op::Sys(..)),
    flat: true,
};

/// Un programma tradotto e ciò che serve a lanciarlo.
pub struct Kernel {
    pub code: Vec<u32>,
    /// Fili di un gruppo.
    pub width: u32,
    arch: Arch,
    /// Parole degli argomenti prima del numero dei fili, e quanti buffer dopo.
    words: u32,
    bufs: u32,
    /// Registri di un filo, byte della memoria del blocco, se i fili si aspettano.
    regs: u32,
    shared: u32,
    barrier: bool,
}

/// Parole davanti ai parametri: primo filo e primo blocco del lancio.
pub const HEAD: u32 = 2;
/// Byte della pila dei rami per ogni gruppo di 32 fili: sedici rami uno dentro l'altro, tre segni l'uno.
pub const STACK: u32 = 0x800;

/// La parola degli argomenti con l'indirizzo del primo buffer: di 64 bit, a un posto pari.
fn table(words: u32) -> u32 {
    (words + 1).next_multiple_of(2)
}

impl Kernel {
    /// Parole degli argomenti di un lancio.
    pub fn size(&self) -> usize {
        (table(self.words) + 3 * self.bufs) as usize
    }

    /// Gli argomenti di un lancio, in `to` lungo `size` e già a zero: `words` sono primo filo, primo blocco e
    /// parametri, `bufs` dove sta ogni buffer e quanti byte ha (contano le parole intere).
    pub fn args(&self, to: &mut [u32], words: &[u32], threads: u32, bufs: impl Iterator<Item = (u64, u32)>) {
        let (n, at) = (self.bufs as usize, table(self.words) as usize);
        to[..self.words as usize].iter_mut().zip(words).for_each(|(t, w)| *t = *w);
        to[self.words as usize] = threads;
        for (b, (va, bytes)) in bufs.take(n).enumerate() {
            to[at + 2 * b..][..2].copy_from_slice(&[va as u32, (va >> 32) as u32]);
            to[at + 2 * n + b] = bytes & !3;
        }
    }

    /// Il descrittore di un lancio: 1.7 nel Maxwell (`clb1c0qmd.h`), 2.1 nel Pascal (`clc0c0qmd.h`), 2.2 nel
    /// Turing (`clc3c0qmd.h`), 3.0 nell'Ampere (`clc6c0qmd.h`). `at` è l'indirizzo del codice, che fino al
    /// Pascal si conta dall'inizio della regione dei programmi, `args` quello degli argomenti, multiplo di 256.
    pub fn launch(&self, at: u64, args: u64, groups: u32) -> [u32; 64] {
        let mut q = [0; 64];
        let mut put = |rows: &[(usize, u32, u32)]| {
            for &(lo, bits, v) in rows {
                debug_assert!((v as u64) < 1 << bits && lo % 32 + bits as usize <= 32);
                q[lo / 32] |= v << (lo % 32);
            }
        };
        let (args_hi, size) = ((args >> 32) as u32, self.size().div_ceil(4) as u32);
        put(&[
            (368, 2, 1),                       // CWD_MEMBAR_TYPE: L1_SYSMEMBAR
            (378, 1, 1),                       // API_VISIBLE_CALL_LIMIT: NO_CHECK
            (384, 32, groups),                 // CTA_RASTER_WIDTH, HEIGHT
            (416, 16, 1),
            (544, 18, self.shared),            // SHARED_MEMORY_SIZE
            (592, 16, self.width),             // CTA_THREAD_DIMENSION
            (608, 16, 1),
            (624, 16, 1),
            (640, 1, 1),                       // CONSTANT_BUFFER_VALID(0)
        ]);
        if self.arch < Arch::Ampere {
            put(&[(366, 1, 1)]);               // RELEASE_MEMBAR_TYPE: FE_SYSMEMBAR
        }
        if self.arch < Arch::Turing {
            put(&[(256, 32, at as u32)]);      // PROGRAM_OFFSET
        } else {
            put(&[
                (1536, 32, at as u32),         // PROGRAM_ADDRESS
                (1568, 17, (at >> 32) as u32),
                (648, 9, self.regs),           // REGISTER_COUNT_V
            ]);
        }
        if self.arch == Arch::Maxwell {
            put(&[
                (432, 16, 1),                  // CTA_RASTER_DEPTH
                (576, 4, 7),                   // QMD_VERSION, MAJOR_VERSION
                (580, 4, 1),
                (669, 3, self.shared.div_ceil(16 << 10).max(1)), // L1_CONFIGURATION: 16, 32 o 48 KB
                (928, 32, args as u32),        // CONSTANT_BUFFER_ADDR(0)
                (960, 8, args_hi),
                (975, 17, 16 * size),          // CONSTANT_BUFFER_SIZE(0)
                (1467, 5, self.barrier as u32), // BARRIER_COUNT
                (1496, 8, self.regs),          // REGISTER_COUNT
                (1504, 24, STACK),             // SHADER_LOCAL_MEMORY_CRS_SIZE
                (1528, 8, 0x30),               // SASS_VERSION
            ]);
            return q;
        }
        put(&[
            (134, 1, 1),                       // SM_GLOBAL_CACHING_ENABLE
            (448, 16, 1),                      // CTA_RASTER_DEPTH
            (1024, 32, args as u32),           // CONSTANT_BUFFER_ADDR(0)
            (1056, 17, args_hi),
            (1075, 13, size),                  // CONSTANT_BUFFER_SIZE_SHIFTED4(0)
        ]);
        // Quanta memoria del blocco dà un'unità, in KB: il codice è la misura / 4 + 1.
        let (version, bars, bits, sizes): (_, _, _, &[u32]) = match self.arch {
            Arch::Turing => ([2, 2], 955, 7, &[32, 64]),
            Arch::Ampere => ([0, 3], 763, 6, &[0, 8, 16, 32, 64, 100]),
            _ => {
                put(&[
                    (984, 8, self.regs),       // REGISTER_COUNT
                    (992, 24, STACK),          // SHADER_LOCAL_MEMORY_CRS_SIZE
                ]);
                ([1, 2], 955, 0, &[])
            }
        };
        put(&[
            (576, 4, version[0]),              // QMD_VERSION, MAJOR_VERSION
            (580, 4, version[1]),
            (bars, 5, self.barrier as u32),    // BARRIER_COUNT
        ]);
        if let Some(most) = sizes.last() {
            // Il meno che basta a un gruppo, e a tutti quelli che ci stanno insieme.
            let warps = (2048 / self.regs.next_multiple_of(8) & !3).min(32);
            let room = (most << 10) / self.shared.max(1);
            let fit = |n: u32| sizes.iter().find(|k| **k << 10 >= n.min(room) * self.shared).unwrap_or(most) / 4 + 1;
            put(&[
                (562, bits, fit(1)),           // MIN_, MAX_ e TARGET_SM_CONFIG_SHARED_MEM_SIZE
                (569, bits, most / 4 + 1),
                (657, bits, fit(warps / self.width.div_ceil(32))),
            ]);
        }
        q
    }
}

/// Un operando: registro, parola degli argomenti, costante.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arg {
    V(u8),
    C(u32),
    K(u32),
}
use Arg::{C, K, V};

/// Registri: 0-2 chi è il filo (come `Sys`), da `SPARE` quelli d'appoggio, usati a giro, da `OWN`
/// quelli del programma. `RZ` vale zero e butta ciò che riceve.
const SPARE: u8 = 4;
const OWN: u8 = 16;
const RZ: u8 = 255;
/// Predicati: la condizione che il programma guarda, uno d'appoggio, quello sempre vero; `NOT` rovescia.
const FLAG: u64 = 0;
const TEST: u64 = 1;
const PT: u64 = 7;
const NOT: u64 = 8;
/// Ciò che un'istruzione aspetta: i registri, i predicati, il riporto, i registri uguali per tutti i fili.
const PRED: usize = 256;
const CARRY: usize = PRED + 8;
const UREG: usize = CARRY + 1;
const ALL: usize = UREG + 64;

// Confronti (`compare`): tra interi il bit basso dice se hanno il segno.
const EQ: u64 = 2;
const NAN: u64 = 8;
const ILT: u64 = 1 << 1;
const IEQ: u64 = 2 << 1;
const INE: u64 = 5 << 1;
const IGE: u64 = 6 << 1;

/// Quanto ci mette un'istruzione.
#[derive(Clone, Copy, PartialEq)]
enum Pace {
    /// Sei cicli per un registro o il riporto, `FLAGS` per un predicato.
    Fixed,
    /// Un tempo suo: quando ha finito alza una di sei barriere.
    Late,
    /// Salti e attese tra i fili: prima dev'essere arrivato tutto.
    Stop,
}
use Pace::*;
/// Cicli prima che un predicato decida se un'istruzione si esegue.
const FLAGS: u32 = 13;

/// Una barriera non ancora aspettata: da quando, e che cosa scrive e legge chi la alza.
struct Bar {
    since: u32,
    d: Vec<usize>,
    s: Vec<usize>,
}

/// Le istruzioni di una generazione, scritte in `W`.
trait Chip: Default {
    /// Dove comincia, in un'istruzione, il predicato che decide se si esegue.
    const GUARD: u32;
    /// Cicli dopo un salto.
    const JUMP: u32;
    /// Cicli prima che un calcolo usi un predicato, prima di riscriverlo, prima di riscrivere ciò che qualcuno legge.
    const SOON: u32;
    const AGAIN: u32;
    const REUSE: u32;
    /// Registri che la scheda tiene per sé.
    const KEPT: u32;

    /// Prima di tutto il resto.
    fn start(_: &mut W<Self>) {}
    /// Il posto nel gruppo (`0x21`) o il gruppo (`0x25`) del filo.
    fn who(w: &mut W<Self>, d: u8, what: u32);
    fn mov(w: &mut W<Self>, d: u8, a: Arg);
    /// d = a `o` b; con `back` b `o` a. Tutto tranne confronti e divisioni.
    fn alu(w: &mut W<Self>, o: B, d: u8, a: u8, b: Arg, back: bool);
    /// d = a × b + c, o c − a × b.
    fn mad(w: &mut W<Self>, o: T, d: u8, a: Arg, b: Arg, c: Arg, neg: bool);
    fn un(w: &mut W<Self>, o: U, d: u8, a: Arg);
    /// d = a / b senza segno: reciproco in float, un giro per affinarlo, quoziente e al più due
    /// correzioni.
    fn div(w: &mut W<Self>, d: u8, a: u8, b: u8);
    /// Il predicato `p` = a `how` b.
    fn check(w: &mut W<Self>, float: bool, how: u64, p: u64, a: u8, b: Arg);
    /// La stessa cosa in un registro.
    fn set(w: &mut W<Self>, float: bool, how: u64, d: u8, a: u8, b: Arg);
    /// d = `p` vero? a : b.
    fn sel(w: &mut W<Self>, d: u8, p: u64, a: u8, b: Arg);
    /// Memoria e barriere.
    fn mem(w: &mut W<Self>, op: &Op);
    /// Rami e cicli: `FLAG` dice già la condizione.
    fn flow(w: &mut W<Self>, op: &Op);
    /// Il filo finisce, se `p`.
    fn exit(w: &mut W<Self>, p: u64);
    /// Il codice da caricare; `None` se è troppo lungo per i salti.
    fn pack(w: W<Self>) -> Option<Vec<u32>>;
}

struct W<'a, G> {
    /// Ciò che serve a una generazione sola.
    chip: G,
    /// Ogni istruzione con le sue attese.
    code: Vec<(u128, u64)>,
    ops: &'a [Op],
    /// Operazione in corso.
    at: usize,
    /// Letture di ogni registro.
    reads: Vec<u32>,
    shapes: Shapes,
    /// Registro vero di ogni registro; da `temps` in su sono i valori di `Target::imm`.
    real: &'a [u32],
    temps: u32,
    fixed: Vec<Arg>,
    arch: Arch,
    /// Parole degli argomenti prima del numero dei fili, e quanti buffer dopo.
    words: u32,
    bufs: u32,
    shared: u32,
    /// Trentadue fili in fila stanno sempre in un blocco solo.
    near: bool,
    /// Prossimo registro d'appoggio.
    spare: u8,
    /// Il registro di cui `FLAG` dice già se è vero.
    flag: Option<u32>,
    /// Ciclo dell'ultima istruzione, e quanti ne tiene per sé.
    now: u32,
    hold: u32,
    /// Da quale ciclo ogni cosa si può leggere, e da quale riscrivere.
    ready: [u32; ALL],
    free: [u32; ALL],
    bars: [Option<Bar>; 6],
}

impl<G: Chip> W<'_, G> {
    /// Aggiunge un'istruzione che scrive `d` e legge `s`, e dice a quella prima quanto aspettare.
    fn put(&mut self, word: u128, pace: Pace, d: &[usize], s: &[usize]) -> usize {
        let real = |r: &[usize]| r.iter().copied().filter(|r| ![RZ as usize, PRED + PT as usize].contains(r)).collect::<Vec<_>>();
        let (d, s) = (real(d), real(s));
        // Il predicato si guarda subito, anche in un'istruzione che ci mette un tempo suo.
        let guard = PRED + (word >> G::GUARD & 7) as usize;
        let mut at = self.now + self.hold;
        for r in &s {
            let early = if pace == Fixed && (PRED..CARRY).contains(r) { FLAGS - G::SOON } else { 0 };
            at = at.max(self.ready[*r].saturating_sub(early));
        }
        at = at.max(self.ready[guard]);
        d.iter().for_each(|r| at = at.max(self.free[*r]));
        if pace == Stop {
            // Chi arriva da un salto trova tutto pronto.
            at = self.ready.iter().chain(&self.free).fold(at, |a, r| a.max(r.saturating_sub(G::JUMP)));
        }
        // Chi sta ancora scrivendo ciò che serve qui, o leggendo ciò che qui cambia.
        let clash = |b: &Bar| b.d.iter().any(|r| d.contains(r) || s.contains(r)) || b.s.iter().any(|r| d.contains(r));
        let mut wait = 0;
        for (k, b) in self.bars.iter().enumerate() {
            wait |= (b.as_ref().is_some_and(|b| pace == Stop || clash(b)) as u64) << k;
        }
        // La prima barriera libera, o quella di chi è partito da più tempo.
        let since = |k: &usize| self.bars[*k].as_ref().filter(|_| wait >> k & 1 == 0).map_or(0, |b| b.since);
        let own = (0..6).min_by_key(since).unwrap_or(0);
        if pace == Late {
            wait |= (self.bars[own].is_some() as u64) << own;
        }
        for k in (0..6).filter(|k| wait >> k & 1 == 1) {
            // Si può aspettare solo due cicli dopo che è stata presa.
            at = at.max(self.bars[k].take().map_or(0, |b| b.since + 2));
        }
        if let Some(last) = self.code.last_mut() {
            last.1 |= (at - self.now) as u64;
        }
        s.iter().chain([&guard]).for_each(|r| self.free[*r] = self.free[*r].max(at + G::REUSE));
        let (mut wrote, mut read) = (7, 7);
        if pace == Late {
            *(if d.is_empty() { &mut read } else { &mut wrote }) = own as u64;
            self.bars[own] = Some(Bar { since: at, d, s });
        } else {
            for r in d {
                let (done, again) = if (PRED..CARRY).contains(&r) { (FLAGS, G::AGAIN) } else { (6, 6) };
                (self.ready[r], self.free[r]) = (at + done, at + again);
            }
        }
        (self.now, self.hold) = (at, if pace == Stop { G::JUMP } else { 1 });
        self.code.push((word, wrote << 5 | read << 8 | wait << 11));
        self.code.len() - 1
    }

    /// Le parole degli argomenti con l'indirizzo del buffer `b` e con quanti byte ha.
    fn buffer(&self, b: u8) -> (u32, u32) {
        let at = table(self.words);
        (at + 2 * b as u32, at + 2 * self.bufs + b as u32)
    }

    fn arg(&self, r: R) -> Arg {
        let i = self.real[r.0 as usize];
        match i.checked_sub(self.temps) {
            Some(k) => self.fixed[k as usize],
            None => V(OWN + i as u8),
        }
    }

    /// Il registro che riceve un risultato.
    fn out(&self, r: R) -> u8 {
        OWN + self.real[r.0 as usize] as u8
    }

    /// `n` registri d'appoggio di fila: una coppia comincia da uno pari.
    fn temp(&mut self, n: u8) -> u8 {
        let at = self.spare.next_multiple_of(n) % (OWN - SPARE);
        self.spare = at + n;
        SPARE + at
    }

    /// Un valore in un registro.
    fn hold(&mut self, a: Arg) -> u8 {
        if let V(r) = a {
            return r;
        }
        let t = self.temp(1);
        G::mov(self, t, a);
        t
    }

    /// Un valore in un registro che non è `d`: `d` cambia prima che serva.
    fn apart(&mut self, a: Arg, d: u8) -> u8 {
        if a != V(d) || d == RZ {
            return self.hold(a);
        }
        let t = self.temp(1);
        G::mov(self, t, a);
        t
    }

    /// d = `p` vero? yes : no.
    fn pick(&mut self, d: u8, p: u64, yes: Arg, no: Arg) {
        let (p, a, b) = if matches!(yes, V(_)) { (p, yes, no) } else { (p ^ NOT, no, yes) };
        let a = self.hold(a);
        G::sel(self, d, p, a, b);
    }

    /// `FLAG` dice se `r` è vero.
    fn test(&mut self, r: R) {
        let i = self.real[r.0 as usize];
        if self.flag != Some(i) {
            let a = self.hold(self.arg(r));
            G::check(self, false, INE, FLAG, a, V(RZ));
            self.flag = Some(i);
        }
    }

    /// Il risultato del confronto in corso lo leggono solo condizioni, prima che `FLAG` cambi: non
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
            if matches!(o, Op::Else | Op::EndIf | Op::Loop | Op::EndLoop) || c.is_some_and(|c| c != d) {
                return false;
            }
        }
        false
    }

    /// d = a / b tra float. I due numeri si moltiplicano per la stessa potenza di due, che porta i
    /// conti lontano dai limiti; il quoziente si corregge col resto esatto, e quasi sempre è giusto
    /// anche l'ultimo bit.
    fn fdiv(&mut self, d: u8, a: u8, b: u8) {
        let [by, p, q, r, first, e] = core::array::from_fn(|_| self.temp(1));
        G::alu(self, B::And, p, a, K(0x7e00_0000), false);
        G::alu(self, B::And, q, b, K(0x7e00_0000), false);
        G::alu(self, B::Add, by, p, V(q), false);
        G::alu(self, B::Shr, by, by, K(1), false);
        G::alu(self, B::Sub, by, by, K(0x7e80_0000), true);
        G::alu(self, B::FMul, p, a, V(by), false);
        G::alu(self, B::FMul, q, b, V(by), false);
        G::un(self, U::FRcp, r, V(q));
        G::alu(self, B::FMul, first, p, V(r), false);
        G::mad(self, T::FMad, e, V(q), V(first), V(p), true);
        G::mad(self, T::FMad, e, V(e), V(r), V(first), false);
        // Zero, infinito e NaN li dà giusti il primo quoziente: la correzione li perde.
        G::check(self, true, EQ | NAN, TEST, e, V(RZ));
        self.pick(d, TEST, V(first), V(e));
    }

    fn bin(&mut self, o: B, dst: R, a: R, b: R) {
        let (d, a, b) = (self.out(dst), self.arg(a), self.arg(b));
        if let B::Shl | B::Shr | B::Sar = o {
            let a = self.hold(a);
            return G::alu(self, o, d, a, b, false);
        }
        if let B::Div | B::FDiv = o {
            let (a, b) = (self.hold(a), self.hold(b));
            return if o == B::Div { G::div(self, d, a, b) } else { self.fdiv(d, a, b) };
        }
        // Al primo posto ci va un registro.
        let back = !matches!(a, V(_)) && matches!(b, V(_));
        let (x, y) = if back { (b, a) } else { (a, b) };
        let x = self.hold(x);
        if let Some((float, how, swapped)) = compare(o) {
            let how = if back { swapped } else { how };
            if self.brief(dst) {
                G::check(self, float, how, FLAG, x, y);
                self.flag = Some(self.real[dst.0 as usize]);
            } else {
                G::set(self, float, how, d, x, y);
                self.flag = self.flag.filter(|f| *f != self.real[dst.0 as usize]);
            }
            return;
        }
        let (o, y) = match (o, y) {
            (B::Sub, K(v)) if !back => (B::Add, K(v.wrapping_neg())),
            (B::FSub, K(v)) if !back => (B::FAdd, K(v ^ SIGN)),
            (B::FMin | B::FMax, _) => {
                // A parità vince il secondo: conta solo tra +0 e -0, che la scheda mette in ordine.
                let last = if o == B::FMin { K(SIGN) } else { V(RZ) };
                if b != last && ![a, b].iter().any(|k| matches!(k, K(v) if v << 1 != 0)) {
                    let t = self.temp(1);
                    G::alu(self, o, t, x, y, back);
                    G::check(self, true, EQ, TEST, x, y);
                    return self.pick(d, TEST, b, V(t));
                }
                (o, y)
            }
            _ => (o, y),
        };
        G::alu(self, o, d, x, y, back);
    }

    fn un(&mut self, o: U, d: R, a: R) -> Result<(), Error> {
        let (d, a) = (self.out(d), self.arg(a));
        match o {
            U::Mov => G::mov(self, d, a),
            U::FNeg | U::FAbs | U::FSin | U::FCos => return Err(Error::Unsupported), // li toglie `TARGET`
            U::FToH => {
                // Un solo NaN.
                let (a, t) = (self.hold(a), self.temp(1));
                G::un(self, o, t, V(a));
                G::alu(self, B::And, t, t, K(0xffff), false);
                G::check(self, true, NAN, TEST, a, V(a));
                self.pick(d, TEST, K(0x7e00), V(t));
            }
            _ => {
                let a = if let K(_) = a { V(self.hold(a)) } else { a };
                G::un(self, o, d, a);
            }
        }
        Ok(())
    }

    /// L'indirizzo `at`, a parole intere.
    fn whole(&mut self, at: R) -> u8 {
        let i = self.hold(self.arg(at));
        if self.shapes.regs[at.0 as usize].zeros >= 2 {
            return i;
        }
        let t = self.temp(1);
        G::alu(self, B::And, t, i, K(!3), false);
        t
    }

    /// Nel ciclo che comincia qui qualcuno passa al giro dopo.
    fn skips(&self) -> bool {
        let mut deep = 0;
        for o in &self.ops[self.at..] {
            match o {
                Op::NextIf(_) if deep == 1 => return true,
                Op::Loop => deep += 1,
                Op::EndLoop if deep == 1 => return false,
                Op::EndLoop => deep -= 1,
                _ => {}
            }
        }
        false
    }

    fn op(&mut self, op: &Op) -> Result<(), Error> {
        match *op {
            Op::Const(d, _) | Op::Param(d, _) | Op::Sys(d, _) if self.real[d.0 as usize] >= self.temps => {}
            Op::Const(..) | Op::Param(..) | Op::Sys(..) => {
                if let Some((d, a)) = given(op) {
                    G::mov(self, self.out(d), a);
                }
            }
            Op::Un(o, d, a) => self.un(o, d, a)?,
            Op::Bin(o, d, a, b) => self.bin(o, d, a, b),
            Op::Tri(T::Sel, d, c, a, b) => {
                self.test(c);
                self.pick(self.out(d), FLAG, self.arg(a), self.arg(b));
            }
            Op::Tri(o, d, a, b, c) => G::mad(self, o, self.out(d), self.arg(a), self.arg(b), self.arg(c), false),
            Op::Load(..) | Op::Store(..) | Op::Atom(..) | Op::Cas(..) | Op::Barrier => G::mem(self, op),
            _ => {
                if let Some(c) = condition(op) {
                    self.test(c);
                } else {
                    self.flag = None;
                }
                G::flow(self, op);
            }
        }
        Ok(())
    }
}

/// Dove sta un valore che non cambia mai.
fn given(o: &Op) -> Option<(R, Arg)> {
    Some(match *o {
        Op::Const(d, 0) => (d, V(RZ)),
        Op::Const(d, v) => (d, K(v)),
        Op::Param(d, i) => (d, C(HEAD + i as u32)),
        Op::Sys(d, s) => (d, V(s as u8)),
        _ => return None,
    })
}

fn condition(o: &Op) -> Option<R> {
    match *o {
        Op::If(c) | Op::BreakIf(c) | Op::NextIf(c) | Op::Tri(T::Sel, _, c, ..) => Some(c),
        _ => None,
    }
}

/// Un confronto: se è tra float, il suo codice e quello a operandi scambiati.
fn compare(o: B) -> Option<(bool, u64, u64)> {
    let (c, swapped) = match o {
        B::Eq | B::FEq => (EQ, EQ),
        B::Ne => (5, 5),
        B::FNe => (5 | NAN, 5 | NAN), // vero coi NaN
        B::Lt | B::ILt | B::FLt => (1, 4),
        B::Ge | B::IGe | B::FGe => (6, 3),
        _ => return None,
    };
    let signed = matches!(o, B::ILt | B::IGe) as u64;
    Some(match o {
        B::FEq | B::FNe | B::FLt | B::FGe => (true, c, swapped),
        _ => (false, c << 1 | signed, swapped << 1 | signed),
    })
}

pub fn emit(p: Code<'_>, arch: Arch) -> Result<Kernel, Error> {
    if arch < Arch::Turing { build::<sm50::Old>(p, arch) } else { build::<sm70::New>(p, arch) }
}

fn build<G: Chip>(p: Code<'_>, arch: Arch) -> Result<Kernel, Error> {
    let many = p.ops().contains(&Op::Barrier) || p.group() > 0;
    // La memoria del blocco si prende a pezzi da 256 byte: si azzerano tutti interi.
    let p = Code { group: p.group().next_multiple_of(64), ..p };
    let clean = tgsi::clear(p);
    let p = clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p });
    let ops = opt::simplify(p, Target { flat: !many, ..TARGET })?;
    let real = opt::assign(&ops, TARGET.imm);
    let width = if many { p.block() } else { 128 };
    // Tutti i fili di un gruppo stanno insieme nei 65536 registri di un'unità.
    let regs = OWN as u32 + real.temps as u32 + G::KEPT;
    if regs > (65536 / width.next_multiple_of(128) & !7).min(255) {
        return Err(Error::TooBig);
    }
    let mut fixed = vec![V(RZ); (real.regs - real.temps) as usize];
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
                fixed[k as usize] = a;
            }
        }
    }
    let uses = |s: Sys| ops.iter().any(|o| matches!(o, Op::Sys(_, k) if *k == s));
    let mut w = W {
        chip: G::default(),
        code: Vec::new(),
        ops: &ops,
        at: 0,
        reads,
        shapes: shape::of(Code { ops: &ops, regs: real.real.len() as u32, ..p }, Near::Block),
        real: &real.real,
        temps: real.temps,
        fixed,
        arch,
        words,
        bufs,
        shared: 4 * p.group(),
        near: many || p.block() % 32 == 0,
        spare: 0,
        flag: None,
        now: 0,
        hold: 1,
        ready: [0; ALL],
        free: [0; ALL],
        bars: Default::default(),
    };
    G::start(&mut w);
    // Chi è il filo: il posto nel gruppo e il gruppo li dice la scheda.
    let [gid, lid, group] = [Sys::Gid, Sys::Lid, Sys::Group].map(|s| s as u8);
    if !many || uses(Sys::Lid) || uses(Sys::Gid) {
        G::who(&mut w, lid, 0x21); // SR_TID.X
    }
    if !many || uses(Sys::Group) || uses(Sys::Gid) {
        G::who(&mut w, group, 0x25); // SR_CTAID.X
    }
    if !many || uses(Sys::Gid) {
        G::mad(&mut w, T::Mad, gid, V(group), K(width), V(lid), false);
        if !many {
            G::check(&mut w, false, IGE, TEST, gid, C(words));
            G::exit(&mut w, TEST);
        }
        G::alu(&mut w, B::Add, gid, gid, C(0), false);
    }
    if uses(Sys::Group) {
        G::alu(&mut w, B::Add, group, group, C(1), false);
    }
    for (i, op) in ops.iter().enumerate() {
        w.at = i;
        w.op(op)?;
        // Il registro di cui parlava `FLAG` ora vale altro.
        let d = op.dst().map(|d| real.real[d.0 as usize]);
        if d.is_some() && d == w.flag && !matches!(op, Op::Bin(o, ..) if compare(*o).is_some()) {
            w.flag = None;
        }
    }
    G::exit(&mut w, PT);
    let code = G::pack(w).ok_or(Error::TooBig)?;
    Ok(Kernel { code, width, words, bufs, arch, regs, shared: 4 * p.group(), barrier: ops.contains(&Op::Barrier) })
}
