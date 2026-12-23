//! Traduttore per le GPU NVIDIA Maxwell di seconda generazione e Pascal (SM 5.2-6.2, dal 2014): la
//! GTX 1060 è SM 6.1. Codifiche, tempi e regole dal compilatore NAK di Mesa
//! (`src/nouveau/compiler/nak/{sm50,calc_instr_deps,qmd}.rs`, Copyright © 2022-2024 Collabora, MIT),
//! confrontati con quello vecchio di nouveau (`nv50_ir_emit_gm107.cpp`, MIT) e con le tavole di
//! envytools (`envydis/gm107.c`, MIT).
//!
//! Ogni filo ha fino a 255 registri e sette predicati; 32 fili vanno insieme finché fanno la stessa
//! strada, e dopo un ramo la scheda li riunisce da sé. Costanti e parametri si leggono dentro le
//! istruzioni e non occupano registri.
//!
//! La scheda non controlla se un dato è pronto: glielo dice chi traduce, istruzione per istruzione
//! (`put`). Il codice va a gruppi di 32 byte: le attese di tre istruzioni, poi le tre istruzioni.
//!
//! Tutte le app stanno in un solo spazio di indirizzi: i limiti dei buffer li controlla il programma,
//! che fuori legge zero e non scrive. Gli argomenti stanno nel buffer costante 0: `Kernel::words`
//! parole (primo filo, primo blocco, parametri), quanti fili, `Kernel::bufs` descrittori (`buffer`).
//!
//! Senza memoria del blocco né barriere il blocco del programma non conta: ogni gruppo ha 128 fili, e
//! quelli di troppo si fermano subito. `Kernel::width` dice sempre quanti fili porta un gruppo.

use crate::opt::{self, Target};
use crate::shape::{self, Near, Shape};
use crate::{math::SIGN, tgsi, AtomOp, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, R};
use alloc::{vec, vec::Vec};

/// Un programma tradotto e ciò che serve a lanciarlo.
pub struct Kernel {
    pub code: Vec<u32>,
    /// Fili di un gruppo.
    pub width: u32,
    /// Parole degli argomenti prima del numero dei fili, e quanti descrittori dopo.
    pub words: u32,
    pub bufs: u32,
    /// Registri di un filo, byte della memoria del blocco, se i fili si aspettano.
    regs: u32,
    shared: u32,
    barrier: bool,
}

/// Parole davanti ai parametri: primo filo e primo blocco del lancio.
pub const HEAD: u32 = 2;
/// Byte della pila dei rami per ogni gruppo di 32 fili: sedici rami uno dentro l'altro, tre segni l'uno.
pub const STACK: u32 = 0x800;

/// Il descrittore di un buffer: dove sta e quanti byte ha (a parole intere; zero = non c'è).
pub fn buffer(va: u64, bytes: u32) -> [u32; 3] {
    [va as u32, (va >> 32) as u32, bytes & !3]
}

impl Kernel {
    /// Il descrittore di un lancio: 2.1 nel Pascal (`clc0c0qmd.h`), 1.7 nel Maxwell (`old`, `clb1c0qmd.h`).
    /// `at` è il posto del codice nella regione dei programmi, `args` l'indirizzo degli argomenti, multiplo
    /// di 256.
    pub fn launch(&self, old: bool, at: u32, args: u64, groups: u32) -> [u32; 64] {
        let mut q = [0; 64];
        let mut put = |rows: &[(usize, u32, u32)]| {
            for &(lo, bits, v) in rows {
                debug_assert!((v as u64) < 1 << bits && lo % 32 + bits as usize <= 32);
                q[lo / 32] |= v << (lo % 32);
            }
        };
        put(&[
            (256, 32, at),                     // PROGRAM_OFFSET
            (366, 1, 1),                       // RELEASE_MEMBAR_TYPE: FE_SYSMEMBAR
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
        // Gli argomenti, a pezzi da 16 byte.
        let size = (self.words + 1 + 3 * self.bufs).div_ceil(4);
        if old {
            put(&[
                (432, 16, 1),                  // CTA_RASTER_DEPTH
                (576, 4, 7),                   // QMD_VERSION, MAJOR_VERSION
                (580, 4, 1),
                (669, 3, self.shared.div_ceil(16 << 10).max(1)), // L1_CONFIGURATION: 16, 32 o 48 KB
                (928, 32, args as u32),        // CONSTANT_BUFFER_ADDR(0)
                (960, 8, (args >> 32) as u32),
                (975, 17, 16 * size),          // CONSTANT_BUFFER_SIZE(0)
                (1467, 5, self.barrier as u32), // BARRIER_COUNT
                (1496, 8, self.regs),          // REGISTER_COUNT
                (1504, 24, STACK),             // SHADER_LOCAL_MEMORY_CRS_SIZE
                (1528, 8, 0x30),               // SASS_VERSION
            ]);
        } else {
            put(&[
                (134, 1, 1),                   // SM_GLOBAL_CACHING_ENABLE
                (448, 16, 1),                  // CTA_RASTER_DEPTH
                (576, 4, 1),                   // QMD_VERSION, MAJOR_VERSION
                (580, 4, 2),
                (955, 5, self.barrier as u32), // BARRIER_COUNT
                (984, 8, self.regs),           // REGISTER_COUNT
                (992, 24, STACK),              // SHADER_LOCAL_MEMORY_CRS_SIZE
                (1024, 32, args as u32),       // CONSTANT_BUFFER_ADDR(0)
                (1056, 17, (args >> 32) as u32),
                (1075, 13, size),              // CONSTANT_BUFFER_SIZE_SHIFTED4(0)
            ]);
        }
        q
    }
}

const TARGET: Target = Target {
    // La scheda ha seno e coseno, ma perdono precisione lontano da zero.
    native: |o| !matches!(o, Op::Un(U::FNeg | U::FAbs | U::FSin | U::FCos, ..) | Op::Bin(B::IDiv | B::Rem | B::IRem, ..)),
    imm: |o| matches!(o, Op::Const(..) | Op::Param(..) | Op::Sys(..)),
    flat: true,
};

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
/// Ciò che un'istruzione aspetta: i registri, poi i predicati, poi il riporto.
const PRED: usize = 256;
const CARRY: usize = PRED + 8;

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
// Confronti (`compare`): tra interi il bit basso dice se hanno il segno.
const EQ: u64 = 2;
const NAN: u64 = 8;
const ILT: u64 = 1 << 1;
const IEQ: u64 = 2 << 1;
const INE: u64 = 5 << 1;
const IGE: u64 = 6 << 1;
// MUFU.
const EXP2: u64 = 2;
const LOG2: u64 = 3;
const RCP: u64 = 4;
const RSQ: u64 = 5;
const SQRT: u64 = 8;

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

/// Quanto ci mette un'istruzione.
#[derive(Clone, Copy, PartialEq)]
enum Pace {
    /// Sei cicli per un registro o il riporto, tredici per un predicato.
    Fixed,
    /// Un tempo suo: quando ha finito alza una di sei barriere.
    Late,
    /// Salti e attese tra i fili: prima dev'essere arrivato tutto.
    Stop,
}
use Pace::*;

/// Una barriera non ancora aspettata: da quando, e che cosa scrive e legge chi la alza.
struct Bar {
    since: u32,
    d: Vec<usize>,
    s: Vec<usize>,
}

/// Un ramo o un ciclo aperto.
struct Open {
    /// `SSY` o `PBK`: si completa alla fine.
    at: usize,
    /// In un ramo il salto di chi non entra, in un ciclo la prima istruzione.
    mid: usize,
    /// Qualcuno passa al giro dopo.
    next: bool,
}

struct W<'a> {
    /// Ogni istruzione con le sue attese.
    code: Vec<(u64, u64)>,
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
    /// Parola degli argomenti col numero dei fili: dopo ci sono i descrittori.
    count: u32,
    bufs: u32,
    shared: u32,
    /// Prossimo registro d'appoggio.
    spare: u8,
    /// Il registro di cui `FLAG` dice già se è vero.
    flag: Option<u16>,
    open: Vec<Open>,
    /// Ciclo dell'ultima istruzione, e quanti ne tiene per sé.
    now: u32,
    hold: u32,
    /// Da quale ciclo ogni cosa si può leggere, e da quale riscrivere.
    ready: [u32; CARRY + 1],
    free: [u32; CARRY + 1],
    bars: [Option<Bar>; 6],
}

impl W<'_> {
    /// Aggiunge un'istruzione che scrive `d` e legge `s`, e dice a quella prima quanto aspettare.
    fn put(&mut self, word: u64, pace: Pace, d: &[usize], s: &[usize]) -> usize {
        let real = |r: &[usize]| r.iter().copied().filter(|r| *r != RZ as usize).collect::<Vec<_>>();
        let (d, s) = (real(d), real(s));
        // Il predicato si guarda subito, anche in un'istruzione che ci mette un tempo suo.
        let guard = PRED + (word >> 16 & 7) as usize;
        let mut at = self.now + self.hold;
        s.iter().chain([&guard]).for_each(|r| at = at.max(self.ready[*r]));
        d.iter().for_each(|r| at = at.max(self.free[*r]));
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
        // Chi legge ci mette fino a quattro cicli.
        s.iter().chain([&guard]).for_each(|r| self.free[*r] = self.free[*r].max(at + 4));
        let (mut wrote, mut read) = (7, 7);
        if pace == Late {
            *(if d.is_empty() { &mut read } else { &mut wrote }) = own as u64;
            self.bars[own] = Some(Bar { since: at, d, s });
        } else {
            for r in d {
                let done = at + if (PRED..CARRY).contains(&r) { 13 } else { 6 };
                (self.ready[r], self.free[r]) = (done, done);
            }
        }
        (self.now, self.hold) = (at, if pace == Stop { 13 } else { 1 });
        self.code.push((word, wrote << 5 | read << 8 | wait << 11));
        self.code.len() - 1
    }

    /// Un salto, o un'attesa tra i fili; dopo, il compilatore di NVIDIA mette sempre due cicli di niente.
    fn stop(&mut self, word: u64) -> usize {
        let i = self.put(word, Stop, &[], &[]);
        self.put(NOP, Fixed, &[], &[]);
        self.hold = 2;
        i
    }

    /// Si salta solo all'inizio di un gruppo di tre istruzioni.
    fn label(&mut self) -> usize {
        while self.code.len() % 3 > 0 {
            self.put(NOP, Fixed, &[], &[]);
        }
        self.code.len()
    }

    /// L'istruzione `i` salta a `to`: i byte si contano da quella dopo.
    fn aim(&mut self, i: usize, to: usize) {
        let byte = |i: usize| i / 3 * 32 + 8 + i % 3 * 8;
        let by = byte(to) as i64 - byte(i) as i64 - 8;
        self.code[i].0 |= (by as u64 & 0xff_ffff) << 20;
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

    fn mov(&mut self, d: u8, a: Arg) {
        match a {
            V(r) if r == d => {}
            K(v) => {
                self.put(MOV32 | d as u64 | (v as u64) << 20, Fixed, &[d as usize], &[]);
            }
            _ => self.form(MOV, d, a, 15 << 39, &[]),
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

    /// Un valore in un registro che non è `d`: `d` cambia prima che serva.
    fn apart(&mut self, a: Arg, d: u8) -> u8 {
        if a != V(d) || d == RZ {
            return self.hold(a);
        }
        let t = self.temp(1);
        self.mov(t, a);
        t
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
        self.put(word | PT << 16 | d as u64, if late { Late } else { Fixed }, &out, &s);
    }

    /// d = a `op` b.
    fn alu(&mut self, op: u64, d: u8, a: u8, b: Arg, more: u64) {
        self.form(op, d, b, more | (a as u64) << 8, &[a]);
    }

    /// d = a × b + c.
    fn mad(&mut self, op: u64, d: u8, a: Arg, b: Arg, c: Arg, more: u64) {
        let (a, b) = if matches!(a, V(_)) { (a, b) } else { (b, a) };
        let a = self.hold(a);
        if let (V(b), C(w)) = (b, c) {
            // La forma con l'argomento al terzo posto.
            let (code, pace) = if op == FFMA { (0x5180, Fixed) } else { (0x5200, Late) };
            self.put(self::op(code) | more | d as u64 | (a as u64) << 8 | (w as u64) << 20 | (b as u64) << 39, pace, &[d as usize], &[a as usize, b as usize]);
            return;
        }
        let c = self.hold(c);
        self.form(op, d, b, more | (a as u64) << 8 | (c as u64) << 39, &[a, c]);
    }

    fn mufu(&mut self, f: u64, d: u8, a: u8) {
        self.put(MUFU | d as u64 | (a as u64) << 8 | f << 20, Late, &[d as usize], &[a as usize]);
    }

    /// Il predicato `p` = a `how` b.
    fn check(&mut self, op: u64, p: u64, a: u8, b: Arg, how: u64) {
        self.alu(op, (p << 3 | PT) as u8, a, b, PT << 39 | how << 48);
    }

    /// d = `p` vero? yes : no.
    fn pick(&mut self, d: u8, p: u64, yes: Arg, no: Arg) {
        let (p, a, b) = if matches!(yes, V(_)) { (p, yes, no) } else { (p ^ NOT, no, yes) };
        let a = self.hold(a);
        self.alu(SEL, d, a, b, p << 39);
    }

    /// `FLAG` dice se `r` è vero.
    fn test(&mut self, r: R) {
        let i = self.real[r.0 as usize];
        if self.flag != Some(i) {
            let a = self.hold(self.arg(r));
            self.check(ISETP, FLAG, a, V(RZ), INE);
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

    /// d = a / b senza segno: reciproco in float, un giro per affinarlo, quoziente e al più due
    /// correzioni.
    fn div(&mut self, d: u8, a: u8, b: u8) {
        const GE: u64 = PT << 39 | IGE << 48; // vero vale -1
        let [z, r, q, m] = core::array::from_fn(|_| self.temp(1));
        self.form(I2F, z, V(b), WORDS, &[]);
        self.mufu(RCP, z, z);
        self.alu(FMUL, z, z, K(0x4f7f_fffe), 0); // 2^32, appena sotto
        self.form(F2I, z, V(z), WORDS | TRUNC, &[]);
        self.mad(IMAD, r, V(z), V(b), V(RZ), NEG_MUL);
        self.mad(IMAD, z, V(z), V(r), V(z), 1 << 54); // metà alta
        self.alu(IMUL, q, a, V(z), HIGH);
        self.mad(IMAD, r, V(q), V(b), V(a), NEG_MUL);
        self.alu(ISET, m, r, V(b), GE);
        self.alu(IADD, q, q, V(m), NEG_B);
        self.alu(LOP, m, m, V(b), AND);
        self.alu(IADD, r, r, V(m), NEG_B);
        self.alu(ISET, m, r, V(b), GE);
        self.alu(IADD, q, q, V(m), NEG_B);
        self.alu(ISET, m, b, V(RZ), PT << 39 | IEQ << 48);
        self.alu(LOP, d, q, V(m), OR);
    }

    /// d = a / b tra float. I due numeri si moltiplicano per la stessa potenza di due, che porta i
    /// conti lontano dai limiti; il quoziente si corregge col resto esatto, e quasi sempre è giusto
    /// anche l'ultimo bit.
    fn fdiv(&mut self, d: u8, a: u8, b: u8) {
        let [by, p, q, r, first, e] = core::array::from_fn(|_| self.temp(1));
        self.alu(LOP, p, a, K(0x7e00_0000), AND);
        self.alu(LOP, q, b, K(0x7e00_0000), AND);
        self.alu(IADD, by, p, V(q), 0);
        self.alu(SHR, by, by, K(1), WRAP);
        self.alu(IADD, by, by, K(0x7e80_0000), NEG_A);
        self.alu(FMUL, p, a, V(by), 0);
        self.alu(FMUL, q, b, V(by), 0);
        self.mufu(RCP, r, q);
        self.alu(FMUL, first, p, V(r), 0);
        self.mad(FFMA, e, V(q), V(first), V(p), NEG_B);
        self.mad(FFMA, e, V(e), V(r), V(first), 0);
        // Zero, infinito e NaN li dà giusti il primo quoziente: la correzione li perde.
        self.check(FSETP, TEST, e, V(RZ), EQ | NAN);
        self.pick(d, TEST, V(first), V(e));
    }

    fn bin(&mut self, o: B, dst: R, a: R, b: R) {
        let (d, a, b) = (self.out(dst), self.arg(a), self.arg(b));
        if let B::Shl | B::Shr | B::Sar = o {
            let a = self.hold(a);
            let (op, sign) = if o == B::Shl { (SHL, 0) } else { (SHR, (o == B::Sar) as u64) };
            return self.alu(op, d, a, b, WRAP | sign << 48);
        }
        if let B::Div | B::FDiv = o {
            let (a, b) = (self.hold(a), self.hold(b));
            return if o == B::Div { self.div(d, a, b) } else { self.fdiv(d, a, b) };
        }
        // Al primo posto ci va un registro.
        let back = !matches!(a, V(_)) && matches!(b, V(_));
        let (x, y) = if back { (b, a) } else { (a, b) };
        let x = self.hold(x);
        if let Some((float, how, swapped)) = compare(o) {
            let how = if back { swapped } else { how };
            if self.brief(dst) {
                self.check(if float { FSETP } else { ISETP }, FLAG, x, y, how);
                self.flag = Some(self.real[dst.0 as usize]);
            } else {
                self.alu(if float { FSET } else { ISET }, d, x, y, PT << 39 | how << 48);
                self.flag = self.flag.filter(|f| *f != self.real[dst.0 as usize]);
            }
            return;
        }
        let (op, more, y) = match (o, y) {
            (B::Add, _) => (IADD, 0, y),
            (B::Sub, _) if back => (IADD, NEG_A, y),
            (B::Sub, _) => (IADD, NEG_B, y),
            (B::Mul, _) => (IMUL, 0, y),
            (B::MulHi, _) => (IMUL, HIGH, y),
            (B::IMulHi, _) => (IMUL, HIGH | 3 << 40, y),
            (B::And, _) => (LOP, AND, y),
            (B::Or, _) => (LOP, OR, y),
            (B::Xor, _) => (LOP, XOR, y),
            (B::Min, _) => (IMNMX, MIN, y),
            (B::Max, _) => (IMNMX, MAX, y),
            (B::IMin, _) => (IMNMX, MIN | 1 << 48, y),
            (B::IMax, _) => (IMNMX, MAX | 1 << 48, y),
            (B::FAdd, _) => (FADD, 0, y),
            (B::FSub, _) if back => (FADD, 1 << 48, y),
            (B::FSub, K(v)) => (FADD, 0, K(v ^ SIGN)),
            (B::FSub, _) => (FADD, 1 << 45, y),
            (B::FMul, _) => (FMUL, 0, y),
            (B::FMin | B::FMax, _) => {
                let (more, last) = if o == B::FMin { (MIN, K(SIGN)) } else { (MAX, V(RZ)) };
                // A parità vince il secondo: conta solo tra +0 e -0, che la scheda mette in ordine.
                if b != last && ![a, b].iter().any(|k| matches!(k, K(v) if v << 1 != 0)) {
                    let t = self.temp(1);
                    self.alu(FMNMX, t, x, y, more);
                    self.check(FSETP, TEST, x, y, EQ);
                    return self.pick(d, TEST, b, V(t));
                }
                (FMNMX, more, y)
            }
            _ => return, // confronti, scorrimenti e divisioni: già fatti
        };
        self.alu(op, d, x, y, more);
    }

    fn un(&mut self, o: U, d: R, a: R) -> Result<(), Error> {
        let (d, a) = (self.out(d), self.arg(a));
        if o == U::Mov {
            self.mov(d, a);
            return Ok(());
        }
        let a = if let K(_) = a { V(self.hold(a)) } else { a };
        let (op, more) = match o {
            U::Not => (LOP, PT << 48 | 3 << 41 | 1 << 40 | (RZ as u64) << 8), // il secondo, rovesciato
            U::Ones => (POPC, 0),
            U::Msb => (FLO, 0),
            U::Rev | U::Lsb => {
                let a = self.hold(a);
                let t = if o == U::Rev { d } else { self.temp(1) };
                // Tutti i 32 bit da zero in su, in ordine inverso.
                self.alu(BFE, t, a, K(32 << 8), 1 << 40);
                if o == U::Lsb {
                    self.form(FLO, d, V(t), 1 << 41, &[]); // gli zeri davanti
                }
                return Ok(());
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
            U::FToH => {
                // Un solo NaN.
                let (a, t) = (self.hold(a), self.temp(1));
                self.form(F2F, t, V(a), 1 << 8 | 2 << 10, &[]);
                self.alu(LOP, t, t, K(0xffff), AND);
                self.check(FSETP, TEST, a, V(a), NAN);
                self.pick(d, TEST, K(0x7e00), V(t));
                return Ok(());
            }
            U::FExp2 => {
                // La scheda vuole l'esponente preparato.
                let t = self.temp(1);
                self.form(RRO, t, a, 1 << 39, &[]);
                self.mufu(EXP2, d, t);
                return Ok(());
            }
            U::FLog2 | U::FRcp | U::FRsq | U::FSqrt => {
                let a = self.hold(a);
                self.mufu(match o { U::FLog2 => LOG2, U::FRcp => RCP, U::FRsq => RSQ, _ => SQRT }, d, a);
                return Ok(());
            }
            U::Mov | U::FNeg | U::FAbs | U::FSin | U::FCos => return Err(Error::Unsupported), // li toglie `TARGET`
        };
        // Le conversioni hanno altro al posto del primo operando, che qui non c'è.
        self.form(op, d, a, more, &[]);
        Ok(())
    }

    /// L'indirizzo `at` di `m` pronto per un'istruzione, e il predicato che dice se è nei limiti: se
    /// no in `d` resta zero.
    fn reach(&mut self, m: Mem, at: R, d: u8) -> (u8, u64) {
        let shape = self.shapes[at.0 as usize];
        let mut i = self.hold(self.arg(at));
        if shape.zeros < 2 {
            let t = self.temp(1);
            self.alu(LOP, t, i, K(!3), AND);
            i = t;
        }
        match m {
            Mem::Buf(b) => {
                let (w, t) = (self.count + 1 + 3 * b as u32, self.temp(2));
                self.check(ISETP, TEST, i, C(w + 2), ILT);
                self.alu(IADD, t, i, C(w), 1 << 47);
                self.mov(d, V(RZ));
                self.alu(IADD, t + 1, RZ, C(w + 1), 1 << 43);
                (t, TEST)
            }
            Mem::Group if shape.top < self.shared => (i, PT),
            Mem::Group => {
                let i = self.apart(V(i), d);
                self.check(ISETP, TEST, i, K(self.shared), ILT);
                self.mov(d, V(RZ));
                (i, TEST)
            }
        }
    }

    /// Un accesso alla memoria: `word` va completata con indirizzo e predicato, `v` sono i dati.
    fn touch(&mut self, word: u64, m: Mem, (a, p): (u8, u64), d: u8, v: &[u8]) {
        let pair = matches!(m, Mem::Buf(_)) as u8;
        let s: Vec<usize> = (a..=a + pair).chain(v.iter().copied()).map(|r| r as usize).collect();
        self.put(when(word | (a as u64) << 8, p), Late, &[d as usize], &s);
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

    fn flow(&mut self, op: &Op) {
        if let Some(c) = condition(op) {
            self.test(c);
        } else {
            self.flag = None;
        }
        match op {
            Op::If(_) => {
                // Chi non entra aspetta alla fine; se c'è un «altrimenti», va lì.
                let (at, mid) = (self.stop(SSY), self.stop(when(SYNC, FLAG | NOT)));
                self.open.push(Open { at, mid, next: false });
            }
            Op::Loop => {
                let (at, mid, next) = (self.stop(PBK), self.label(), self.skips());
                if next {
                    let i = self.stop(PCNT);
                    self.aim(i, mid);
                }
                self.open.push(Open { at, mid, next });
            }
            Op::BreakIf(_) => {
                self.stop(when(BRK, FLAG));
            }
            Op::NextIf(_) => {
                self.stop(when(CONT, FLAG));
            }
            _ => {
                let Some(o) = self.open.pop() else { return };
                if *op == Op::EndLoop && !o.next {
                    let i = self.stop(BRA);
                    self.aim(i, o.mid);
                } else {
                    self.stop(if *op == Op::EndLoop { CONT } else { SYNC });
                }
                let to = self.label();
                if *op == Op::Else {
                    self.code[o.mid].0 = when(BRA, FLAG | NOT);
                    self.aim(o.mid, to);
                    self.open.push(o);
                } else {
                    self.aim(o.at, to);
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
            Op::Tri(T::Sel, d, c, a, b) => {
                self.test(c);
                self.pick(self.out(d), FLAG, self.arg(a), self.arg(b));
            }
            Op::Tri(o, d, a, b, c) => {
                let op = if o == T::FMad { FFMA } else { IMAD };
                self.mad(op, self.out(d), self.arg(a), self.arg(b), self.arg(c), 0);
            }
            Op::Load(d, m, a) => {
                let d = self.out(d);
                let a = self.reach(m, a, d);
                let word = if m == Mem::Group { LDS } else { LDG };
                self.touch(word | d as u64, m, a, d, &[]);
            }
            Op::Store(m, a, v) => {
                let v = self.hold(self.arg(v));
                let a = self.reach(m, a, RZ);
                let word = if m == Mem::Group { STS } else { STG };
                self.touch(word | v as u64, m, a, RZ, &[v]);
            }
            Op::Atom(o, d, m, a, v) => {
                let d = if self.reads[d.0 as usize] > 0 { self.out(d) } else { RZ };
                let v = self.apart(self.arg(v), d);
                let a = self.reach(m, a, d);
                let (code, signed) = ([0, 5, 6, 7, 1, 2, 1, 2, 8][o as usize], matches!(o, AtomOp::IMin | AtomOp::IMax) as u64);
                let (out, data) = (d as u64, v as u64);
                let word = match m {
                    Mem::Group => ATOMS | out | data << 20 | signed << 28 | code << 52,
                    _ if d != RZ => ATOMG | out | data << 20 | signed << 49 | code << 52,
                    _ if o == AtomOp::Swap => STG | data,
                    _ => REDG | data | signed << 20 | code << 23,
                };
                self.touch(word, m, a, d, &[v]);
            }
            Op::Cas(d, m, a, old, new) => {
                // Una coppia di registri: ciò che ci si aspetta, poi il nuovo.
                let (d, t) = (self.out(d), self.temp(2));
                self.mov(t, self.arg(old));
                self.mov(t + 1, self.arg(new));
                let a = self.reach(m, a, d);
                let word = if m == Mem::Group { CASS } else { CASG };
                self.touch(word | d as u64 | (t as u64) << 20, m, a, d, &[t, t + 1]);
            }
            Op::Barrier => {
                let bufs = self.bufs > 0;
                self.stop(MEMBAR | (bufs as u64) << 8);
                let i = self.stop(BAR);
                self.code[i].1 |= 1 << 4; // intanto lavorano gli altri
                if bufs {
                    self.stop(FORGET);
                }
            }
            _ => self.flow(op),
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

pub fn emit(p: Code<'_>) -> Result<Kernel, Error> {
    let many = p.ops().contains(&Op::Barrier) || p.group() > 0;
    // La memoria del blocco si prende a pezzi da 256 byte: si azzerano tutti interi.
    let p = Code { group: p.group().next_multiple_of(64), ..p };
    let clean = tgsi::clear(p);
    let p = clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p });
    let ops = opt::simplify(p, Target { flat: !many, ..TARGET })?;
    let real = opt::assign(&ops, TARGET.imm);
    let width = if many { p.block() } else { 128 };
    // Tutti i fili di un gruppo stanno insieme nei 65536 registri di un'unità.
    let regs = OWN as u32 + real.temps as u32;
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
        code: Vec::new(),
        ops: &ops,
        at: 0,
        reads,
        shapes: shape::of(Code { ops: &ops, regs: real.real.len() as u16, ..p }, Near::Block).regs,
        real: &real.real,
        temps: real.temps,
        fixed,
        count: words,
        bufs,
        shared: 4 * p.group(),
        spare: 0,
        flag: None,
        open: Vec::new(),
        now: 0,
        hold: 1,
        ready: [0; CARRY + 1],
        free: [0; CARRY + 1],
        bars: Default::default(),
    };
    // Chi è il filo: il posto nel gruppo e il gruppo li dice la scheda.
    let [gid, lid, group] = [Sys::Gid, Sys::Lid, Sys::Group].map(|s| s as u8);
    let read = |w: &mut W, d: u8, what: u64| w.put(S2R | d as u64 | what << 20, Late, &[d as usize], &[]);
    if !many || uses(Sys::Lid) || uses(Sys::Gid) {
        read(&mut w, lid, 0x21); // SR_TID.X
    }
    if !many || uses(Sys::Group) || uses(Sys::Gid) {
        read(&mut w, group, 0x25); // SR_CTAID.X
    }
    if !many || uses(Sys::Gid) {
        w.mad(IMAD, gid, V(group), K(width), V(lid), 0);
        if !many {
            w.check(ISETP, TEST, gid, C(words), IGE);
            w.stop(when(EXIT, TEST));
        }
        w.alu(IADD, gid, gid, C(0), 0);
    }
    if uses(Sys::Group) {
        w.alu(IADD, group, group, C(1), 0);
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
    w.stop(EXIT);
    w.label();
    // Un salto arriva a otto milioni di byte.
    if w.code.len() > 1 << 19 {
        return Err(Error::TooBig);
    }
    let mut code = Vec::with_capacity(w.code.len() / 3 * 8);
    for g in w.code.chunks(3) {
        let waits = g.iter().rev().fold(0, |c, i| c << 21 | i.1);
        code.extend([waits, g[0].0, g[1].0, g[2].0].iter().flat_map(|w| [*w as u32, (w >> 32) as u32]));
    }
    Ok(Kernel { code, width, words, bufs, regs, shared: 4 * p.group(), barrier: ops.contains(&Op::Barrier) })
}
