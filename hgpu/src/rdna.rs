//! Traduttore per le GPU AMD dal 2012 a oggi: tutte le GCN (GFX6-9: dalle Radeon HD 7000 alle Vega e ai Ryzen
//! 5000) e tutte le RDNA (GFX10-12: Radeon dalla RX 5000 alla RX 9000, MacBook Pro 16", Steam Deck, Ryzen dal
//! 6000). Codifiche confrontate con l'assemblatore di LLVM (`tests/rdna.rs`); regole e difetti delle schede da
//! Mesa (`src/amd/compiler/README-ISA.md`, `aco_opcodes.py`, `aco_assembler.cpp` e `aco_insert_NOPs.cpp`,
//! Copyright © Valve Corporation, licenza MIT).
//!
//! Un'onda porta avanti insieme 32 fili (RDNA) o 64 (GCN), uno per corsia; `exec` dice quali sono
//! accesi. Ogni filo ha fino a 256 registri suoi, l'onda un centinaio uguali per tutti. Costanti e
//! parametri si leggono da dove stanno e non occupano registri dei fili.
//!
//! Senza memoria del blocco né barriere il blocco del programma non conta: ogni gruppo ha 64 fili.
//! `Kernel::width` dice sempre quanti fili porta un gruppo.
//!
//! Che cosa trova un'onda quando parte: v0 = posto di ogni filo nel gruppo, s0-s1 = indirizzo degli
//! argomenti, s2 = numero del gruppo (`TTMP9` nelle RDNA 4). Gli argomenti sono `Kernel::words` parole (primo filo, primo
//! blocco, parametri), poi `Kernel::bufs` descrittori (`buffer`). I limiti li controlla la scheda:
//! fuori da un buffer si legge zero e non si scrive.

use crate::opt::{self, Target};
use crate::shape::{self, Near, Shape};
use crate::{math::SIGN, tgsi, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, R};
use alloc::{vec, vec::Vec};

/// Le generazioni, in ordine.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Gen {
    /// Radeon HD 7000 (GFX6).
    Gcn1,
    /// Radeon R9 290 (GFX7).
    Gcn2,
    /// GCN 3 e 4: Radeon RX 400 e 500 (GFX8).
    Gcn3,
    /// Vega e Ryzen dal 2000 al 5000 (GFX9).
    Gcn5,
    /// RDNA 1 e 2 (GFX10).
    Rdna,
    /// Radeon RX 7000, Ryzen 7040, 8040 e AI 300 (GFX11).
    Rdna3,
    /// Radeon RX 9000 (GFX12).
    Rdna4,
}
use Gen::{Gcn1, Gcn2, Gcn3, Gcn5, Rdna, Rdna3, Rdna4};

impl Gen {
    /// Le GCN 3 e 5 hanno cambiato numero a quasi tutte le istruzioni.
    fn moved(self) -> bool {
        matches!(self, Gcn3 | Gcn5)
    }

    /// Un'istruzione dei fili nella forma lunga, dal numero che ha per RDNA 1 e 2.
    fn number(self, op: u32) -> u32 {
        match op {
            _ if self == Rdna => op,
            _ if self > Rdna => match op {
                0..=15 => op + 0x10,
                0x80..=0x87 => op - 0x40,
                0xc0..=0xc7 => op - 0x78,
                0x10f | 0x110 if self == Rdna4 => op + 6,
                0x116 => 0x119,
                0x118 => 0x11a,
                0x11a => 0x118,
                0x128 => 0x120,
                0x143 | 0x14b | 0x15f | 0x16f => op + 0xc8,
                0x169 | 0x16a => op + 0x1c3,
                0x16c => 0x32e,
                0x16d => 0x2fc,
                ONES => 0x31e,
                _ => op,
            },
            _ if self < Gcn3 => match op {
                0x101 => 0x100,
                ONES => 0x122,
                _ => op,
            },
            0..=0x87 => op + 0x40,
            0xc0..=0xc7 => op + 8,
            0x101 => 0x100,
            0x103..=0x105 => op - 2,
            0x108..=0x10b => op - 3,
            0x10f..=0x114 => op - 5,
            0x116 => 0x110,
            0x118 => 0x111,
            0x11a..=0x11d => op - 8,
            0x125..=0x127 if self == Gcn5 => op + 15,
            0x125..=0x128 => op - 12,
            0x181..=0x18b => op - 0x40,
            0x1a1..=0x1a5 => op - 0x45,
            0x1a7 => 0x161,
            0x1aa => 0x162,
            0x1ae => 0x164,
            0x1b3..=0x1ba => op - 0x4c,
            0x15f => 0x1de,
            0x169 | 0x16a => op + 0x11c,
            0x16c => 0x287,
            0x16d | 0x16f => op + 0x73,
            ONES => 0x28b,
            _ => op + 0x80,
        }
    }

    /// Quante letture in viaggio sa contare, dai buffer e dalla memoria del blocco: aspettarne tante è
    /// non aspettare.
    fn most(self) -> [u32; 2] {
        [if self < Gcn5 { 15 } else { 63 }, if self < Rdna { 15 } else { 63 }]
    }
}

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
pub fn buffer(gen: Gen, va: u64, bytes: u32) -> [u32; 4] {
    // Quattro componenti in ordine, 32 bit, limiti contati in byte.
    let how = if gen >= Rdna { 22 << 12 | ((gen == Rdna) as u32) << 24 | 3 << 28 } else { 7 << 12 | 4 << 15 };
    [va as u32, (va >> 32) as u32 & 0xffff, bytes & !3, 0xfac | how]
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

/// Registri dell'onda con un mestiere: gli argomenti da `ARGS` in su, il risultato dei confronti, il
/// permesso di usare la memoria del blocco (GCN), quello che non esiste (RDNA 1 e 2), le corsie accese. I primi quattro
/// servono solo all'inizio.
const ARGS: u32 = 4;
const VCC: u32 = 106;
const M0: u32 = 124;
const NULL: u32 = 125;
const EXEC: u32 = 126;
/// Registri d'appoggio di ogni filo: cinque per i conti, tre per gli operandi (`hold`).
const SPARE: u32 = 8;

impl Arg {
    /// Come si scrive in un'istruzione, e la parola in coda se non ci sta dentro.
    fn code(self) -> (u32, Option<u32>) {
        // ½, 1, 2 e 4 coi due segni. Da GCN 3 c'è anche 1/2π.
        const FLOATS: [u32; 8] = [0x3f00_0000, 0xbf00_0000, 0x3f80_0000, 0xbf80_0000, 0x4000_0000, 0xc000_0000, 0x4080_0000, 0xc080_0000];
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
    /// Viene dall'onda o dalla coda dell'istruzione: di questi se ne leggono pochi per volta.
    fn shared(self) -> bool {
        let (code, tail) = self.code();
        code < 128 || tail.is_some()
    }
}

// Istruzioni corte (`one`, `two`) e lunghe (`three`), coi numeri di RDNA 1 e 2: `Gen::number` dà gli altri.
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
const DIV_FMAS: u32 = 0x16f;
const ONES: u32 = 0x364;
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
/// Aspetta che i conti dei fili abbiano scritto i loro registri (RDNA 3), o `vcc` (RDNA 4).
const WAIT_VALU: u32 = 0xbf88_0fff;
const WAIT_VCC: u32 = 0xbf88_fffd;

// Conti sulle maschere delle corsie (`mask`).
const SAND: u32 = 14;
const SOR: u32 = 16;
const SXOR: u32 = 18;
const SANDN: u32 = 20;

/// Un ramo o un ciclo aperto.
struct Open {
    /// Dove stanno le corsie da riaccendere; in un ciclo subito dopo c'è chi passa al giro dopo.
    mask: u32,
    /// Prima istruzione del ciclo.
    start: usize,
    /// Qualcuno passa al giro dopo.
    next: bool,
    /// Salti che arrivano alla fine di questo pezzo.
    ends: Vec<usize>,
}

struct W<'a> {
    gen: Gen,
    code: Vec<u32>,
    ops: &'a [Op],
    /// Operazione in corso.
    at: usize,
    /// Letture di ogni registro.
    reads: Vec<u32>,
    shapes: Vec<Shape>,
    /// Registro vero di ogni registro; da `temps` in su sono i valori di `Target::imm`.
    real: &'a [u32],
    temps: u32,
    fixed: Vec<Arg>,
    /// Primo registro d'appoggio, primo descrittore, prima maschera libera e fin dove si è arrivati.
    t: u32,
    desc: u32,
    masks: u32,
    high: u32,
    /// Il registro di cui `vcc` dice già se è vero.
    flag: Option<u32>,
    /// Letture non ancora arrivate, in ordine: dai buffer e dalla memoria del blocco. Le GCN contano
    /// anche le scritture.
    late: [Vec<Arg>; 2],
    open: Vec<Open>,
    /// Un gruppo ha più onde; il programma usa i buffer e la memoria del blocco.
    many: bool,
    mixed: bool,
    /// Un accesso alla memoria forse non ha ancora letto `exec`; dopo un accesso c'è stato un salto.
    busy: bool,
    crossed: bool,
    /// Registri scritti da funzioni lente (reciproco, radici, esponenziale, logaritmo), e quante istruzioni fa:
    /// le RDNA 3 prima di leggerli ne vogliono sei, o un'attesa.
    hot: Vec<(Arg, u32)>,
    /// I fili hanno appena riscritto `vcc`: le RDNA 4 possono rileggere quello vecchio.
    told: bool,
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

    /// Un conto dell'onda.
    fn salu(&mut self, op: u32, d: u32, a: u32, b: u32) {
        let op = match op {
            2.. if self.gen.moved() => op - 2,
            14..=19 if self.gen > Rdna => op + 8,
            20 if self.gen > Rdna => 34,
            38 if self.gen > Rdna => 44,
            _ => op,
        };
        self.code.push(0x8000_0000 | op << 23 | d << 16 | b << 8 | a);
    }

    /// Lo stesso sulle maschere delle corsie: con 64 fili occupano due registri.
    fn mask(&mut self, op: u32, d: u32, a: u32, b: u32) {
        self.salu(op + (self.gen < Rdna) as u32, d, a, b);
    }

    /// d = a, una maschera.
    fn keep(&mut self, d: u32, a: u32) {
        let op = [4, 4, 1, 1, 3, 0, 0][self.gen as usize];
        self.code.push(0xbe80_0000 | d << 16 | op << 8 | a);
    }

    /// d = le corsie accese, che poi diventano quelle anche in `a`, o con `or` = 1 anche quelle di `a`.
    fn save(&mut self, or: u32, d: u32, a: u32) {
        let op = [0x24, 0x24, 0x20, 0x20, 0x3c, 0x20, 0x20][self.gen as usize] + (or << (self.gen > Rdna) as u32);
        self.code.push(0xbe80_0000 | d << 16 | op << 8 | a);
    }

    /// Il posto di altre `n` maschere.
    fn room(&mut self, n: u32) -> u32 {
        let at = self.masks;
        self.masks += self.step() * n;
        self.high = self.high.max(self.masks);
        at
    }
    fn step(&self) -> u32 {
        1 + (self.gen < Rdna) as u32
    }

    /// Aspetta che restino in viaggio al più tante letture.
    fn wait(&mut self, [bufs, group]: [u32; 2]) {
        self.code.push(match self.gen {
            Rdna3 => 0xbf89_0007 | bufs << 10 | group << 4,
            Rdna4 => 0xbfc8_0000 | bufs << 8 | group,
            _ => WAIT | bufs & 15 | 7 << 4 | group << 8 | bufs >> 4 << 14,
        });
    }

    /// Aspetta le letture che servono: arrivano nell'ordine in cui sono partite.
    fn settle(&mut self, regs: &[Arg]) {
        let most = self.gen.most();
        let mut left = most;
        for (late, left) in self.late.iter_mut().zip(&mut left) {
            if let Some(k) = late.iter().rposition(|r| regs.contains(r)) {
                late.drain(..=k);
                *left = (*left - 1).min(late.len() as u32);
            }
        }
        if left != most {
            self.wait(left);
        }
    }

    /// Un'istruzione dei fili; in coda la costante che non ci sta dentro.
    fn valu(&mut self, words: &[u32], d: Arg, s: &[Arg]) {
        self.settle(&[&[d], s].concat());
        if self.hot.iter().any(|h| s.contains(&h.0)) {
            self.cool();
        }
        self.code.extend(words);
        self.code.extend(s.iter().find_map(|a| a.code().1));
        self.busy = false;
        self.told |= d == S(VCC);
        self.hot.retain_mut(|h| {
            h.1 += 1;
            h.1 < 6
        });
    }

    /// Aspetta le funzioni lente.
    fn cool(&mut self) {
        self.hot.clear();
        self.code.push(WAIT_VALU);
    }

    /// Prima che i fili leggano `vcc`.
    fn ask(&mut self) {
        if core::mem::take(&mut self.told) && self.gen == Rdna4 {
            self.code.push(WAIT_VCC);
        }
    }

    fn one(&mut self, op: u32, d: Arg, a: Arg) {
        // Dalle RDNA 3 la forma corta tiene i numeri a 16 bit solo nei primi 128 registri.
        if self.gen > Rdna && matches!((op, d, a), (10, V(128..), _) | (11, _, V(128..))) {
            return self.three(0x180 | op, d, &[a]);
        }
        let n = self.gen.number(0x180 | op) & 63;
        self.valu(&[0x7e00_0000 | d.nr() << 17 | n << 9 | a.code().0], d, &[a]);
        if self.gen == Rdna3 && matches!(op, 37 | 39 | RCP | 46 | 51) {
            self.hot.push((d, 0));
        }
    }

    /// Il secondo operando dev'essere un registro del filo: se no ci vuole la forma lunga. Fino a GCN 4
    /// una somma corta cambia `vcc`; quella lunga cambia s0-s1, che non servono più.
    fn two(&mut self, op: u32, d: Arg, a: Arg, b: Arg) {
        let spoils = self.gen < Gcn5 && (ADD..=SUB + 1).contains(&op) && self.flag.is_some();
        if matches!(op, 1 | ADDC) {
            self.ask();
        }
        match b {
            V(r) if !spoils => self.valu(&[(self.gen.number(0x100 | op) & 63) << 25 | d.nr() << 17 | r << 9 | a.code().0], d, &[a, b]),
            _ => self.three(0x100 | op, d, &[a, b]),
        }
    }

    /// La forma lunga legge in tutto due valori tra registri dell'onda e costanti in coda, e di
    /// queste una sola; le GCN un registro e basta. Gli altri passano da un registro del filo.
    fn three(&mut self, op: u32, d: Arg, s: &[Arg]) {
        let old = self.gen < Rdna;
        let mut s = s.to_vec();
        let (mut seen, mut held): (Vec<Arg>, Vec<(Arg, Arg)>) = Default::default();
        for i in (0..s.len()).rev() {
            let a = s[i];
            if !a.shared() || seen.contains(&a) {
                continue;
            }
            let tail = a.code().1.is_some();
            if let Some(h) = held.iter().find(|h| h.0 == a) {
                s[i] = h.1;
            } else if seen.len() == 2 - old as usize || tail && (old || seen.iter().any(|a| a.code().1.is_some())) {
                s[i] = self.hold(a, i as u32);
                held.push((a, s[i]));
            } else {
                seen.push(a);
            }
        }
        if matches!(op, 0x101 | DIV_FMAS) {
            self.ask();
        }
        let more = if op == DIV_SCALE { VCC << 8 } else { 0 };
        let srcs = s.iter().rev().fold(0, |w, a| w << 9 | a.code().0);
        let n = self.gen.number(op);
        let word = match self.gen {
            Gcn1 | Gcn2 => 0xd000_0000 | n << 17,
            Gcn3 | Gcn5 => 0xd000_0000 | n << 16,
            _ => 0xd400_0000 | n << 16,
        };
        self.valu(&[word | more | d.nr(), srcs], d, &s);
        self.told |= op == DIV_SCALE;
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

    /// `vcc` = a `op` b, corsia per corsia. Chi chiama dice poi in `flag` se resta buono.
    fn cmp(&mut self, op: u32, a: Arg, b: Arg) {
        match b {
            V(r) => self.valu(&[0x7c00_0000 | self.gen.number(op) << 17 | r << 9 | a.code().0], S(VCC), &[a, b]),
            _ => self.three(op, S(VCC), &[a, b]),
        }
        self.flag = Some(!0);
    }

    /// d = `vcc` vero? yes : no.
    fn pick(&mut self, d: Arg, no: Arg, yes: Arg) {
        // Dall'onda le GCN leggono un valore solo, e qui è `vcc`.
        let no = if self.gen < Rdna && no.shared() { self.hold(no, 0) } else { no };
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
                if self.gen == Gcn1 {
                    // A 64 bit qui `vcc` è sbagliato, a 32 non si sa. Direbbe se dei due numeri ne è cambiato uno solo.
                    self.three(UINT | EQ, S(0), &[b, den]);
                    self.cmp(UINT | EQ, a, num);
                    self.mask(SXOR, VCC, VCC, 0);
                }
                self.one(RCP, r, den);
                rest(self, e, r, K(0x3f80_0000));
                self.three(FMA, r, &[e, r, r]);
                self.two(FMUL, q, num, r);
                rest(self, e, q, num);
                self.three(FMA, q, &[e, r, q]);
                rest(self, e, q, num);
                self.three(DIV_FMAS, q, &[e, r, q]);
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
                self.three(ONES, d, &[a, K(0)]);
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
        self.busy = self.gen == Rdna;
    }

    /// Un accesso a un buffer; con `back` in `data` arriva il valore letto.
    fn buf(&mut self, op: u32, b: u8, at: Arg, data: Arg, back: bool) {
        self.access(&[at, data]);
        let atom = op >= 48;
        let old = (back && atom) as u32;
        let op = match op {
            12 if self.gen.moved() || self.gen > Rdna => 20,
            28 if self.gen > Rdna => 26,
            48.. if self.gen > Rdna => op + 3,
            48..=51 if self.gen.moved() => op + 16,
            52.. if self.gen.moved() => op + 15,
            _ => op,
        };
        let (desc, v, at) = (self.desc / 4 + b as u32, data.nr(), at.nr());
        match self.gen {
            // Le RDNA 4 vogliono sapere fin dove vale: le atomiche per tutta la scheda.
            Rdna4 => self.code.extend([0xc400_0000 | op << 14 | 124, 1 << 30 | 1 << 23 | old << 20 | (atom as u32) << 19 | desc << 11 | v, at]),
            Rdna3 => self.code.extend([0xe000_0000 | op << 18 | old << 14, 0x8040_0000 | desc << 16 | v << 8 | at]),
            _ => self.code.extend([0xe000_1000 | op << 18 | old << 14, 0x8000_0000 | desc << 16 | v << 8 | at]),
        }
        if back || self.gen < Rdna {
            self.late[0].push(if back { data } else { S(NULL) });
        }
    }

    /// Un accesso alla memoria del blocco; `d` è `S(NULL)` se non torna niente.
    fn lds(&mut self, op: u32, d: Arg, at: Arg, v: [Arg; 2]) {
        let to = if let V(r) = d { r } else { 0 };
        self.access(&[V(to), at, v[0], v[1]]);
        self.code.extend([0xd800_0000 | op << (18 - self.gen.moved() as u32), to << 24 | v[1].nr() << 16 | v[0].nr() << 8 | at.nr()]);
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
            self.code.push(if self.gen > Rdna { 0xbfa5_0000 } else { EXECZ });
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
            self.wait([0; 2]);
        }
        if !self.hot.is_empty() {
            self.cool();
        }
        if core::mem::take(&mut self.busy) {
            self.code.push(WAIT_READ);
        }
        self.crossed = true;
        let step = self.step();
        match op {
            Op::If(_) => {
                // La maschera tiene chi va all'«altrimenti».
                let mask = self.room(1);
                self.save(0, mask, VCC);
                self.mask(SXOR, mask, mask, EXEC);
                self.open.push(Open { mask, start: 0, next: false, ends: vec![] });
                self.leave();
            }
            Op::Loop => {
                let mask = self.room(2);
                self.keep(mask, EXEC);
                self.keep(mask + step, 128);
                self.open.push(Open { mask, start: self.code.len(), next: false, ends: vec![] });
            }
            Op::BreakIf(_) => {
                self.mask(SANDN, EXEC, EXEC, VCC);
                self.leave();
            }
            Op::NextIf(_) => {
                if let Some(o) = self.open.iter_mut().rev().find(|o| o.start > 0) {
                    o.next = true;
                    let next = o.mask + step;
                    self.mask(SAND, 0, EXEC, VCC);
                    self.mask(SOR, next, next, 0);
                    self.mask(SANDN, EXEC, EXEC, VCC);
                }
                self.leave();
            }
            _ => {
                let Some(o) = self.open.pop() else { return };
                self.land(&o.ends);
                match op {
                    Op::Else => {
                        self.save(1, o.mask, o.mask);
                        self.mask(SXOR, EXEC, EXEC, o.mask);
                        self.open.push(Open { ends: vec![], ..o });
                        self.leave();
                        return;
                    }
                    Op::EndIf => self.mask(SOR, EXEC, EXEC, o.mask),
                    _ => {
                        if o.next {
                            self.mask(SOR, EXEC, EXEC, o.mask + step);
                            self.keep(o.mask + step, 128);
                        }
                        let by = o.start as i32 - self.code.len() as i32 - 1;
                        self.far |= by < i16::MIN as i32;
                        self.code.push(if self.gen > Rdna { 0xbfa6_0000 } else { EXECNZ } | by as u32 & 0xffff);
                        self.keep(EXEC, o.mask);
                    }
                }
                self.masks = o.mask;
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
                        let mut v = [self.hold(old, 1), self.hold(new, 2)];
                        if self.gen > Rdna {
                            v.reverse();
                        }
                        self.lds(48, d, a, v);
                    }
                }
            }
            // Da sola, un'onda fa le cose in ordine.
            Op::Barrier if self.many => {
                self.late = Default::default();
                self.wait([0; 2]);
                self.code.extend(match self.gen {
                    Rdna => &[WAIT_STORES, BARRIER][..],
                    Rdna3 => &[0xbc7c_0000, 0xbfbd_0000],
                    // Chi arriva lo dice, poi aspetta gli altri.
                    Rdna4 => &[0xbfc1_0000, 0xbe80_4ec1, 0xbf94_ffff],
                    _ => &[BARRIER],
                });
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

pub fn emit(gen: Gen, p: Code<'_>) -> Result<Kernel, Error> {
    let barrier = p.ops().contains(&Op::Barrier) || p.group() > 0;
    // La memoria del blocco si prende a pezzi da 512 byte: si azzerano tutti interi.
    let p = Code { group: p.group().next_multiple_of(128), ..p };
    let clean = tgsi::clear(p);
    let p = clean.as_ref().map_or(p, |(ops, regs)| Code { ops, regs: *regs, ..p });
    let ops = opt::simplify(p, Target { flat: !barrier, ..TARGET })?;
    let given = opt::assign(&ops, TARGET.imm);
    let width = if barrier { p.block() } else { 64 };
    // Tutte le onde di un gruppo devono stare insieme in un'unità: nelle due metà di quelle RDNA, da 1024
    // registri, o nei quattro quarti delle GCN, da 256.
    let regs = 1 + given.temps as u32 + SPARE;
    let there = if gen >= Rdna { regs.next_multiple_of(16) * width.div_ceil(64) / 4 } else { regs.next_multiple_of(4) * width.div_ceil(256) };
    if regs > 256 || there > 256 {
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
        gen,
        code: Vec::new(),
        ops: &ops,
        at: 0,
        reads,
        shapes: shape::of(Code { ops: &ops, regs: given.real.len() as u32, ..p }, Near::Block).regs,
        real: &given.real,
        temps: given.temps,
        fixed,
        t: 1 + given.temps as u32,
        desc: ARGS + words,
        masks: ARGS + words + 4 * bufs,
        high: ARGS + words + 4 * bufs,
        flag: None,
        late: Default::default(),
        open: Vec::new(),
        many: width > if gen >= Rdna { 32 } else { 64 },
        mixed: gen == Rdna && bufs > 0 && p.group() > 0,
        busy: false,
        crossed: false,
        hot: Vec::new(),
        told: false,
        far: false,
    };
    // Gli argomenti, a pezzi da 16, 8 e 4 parole.
    let (mut at, end) = (0, words + 4 * bufs);
    while at < end {
        let size = (end - at).ilog2().min(4);
        match gen {
            Gcn1 | Gcn2 => w.code.push(0xc000_0100 | size << 22 | (ARGS + at) << 15 | at),
            Gcn3 | Gcn5 => w.code.extend([0xc002_0000 | size << 18 | (ARGS + at) << 6, 4 * at]),
            Rdna => w.code.extend([0xf400_0000 | size << 18 | (ARGS + at) << 6, NULL << 25 | 4 * at]),
            Rdna3 | Rdna4 => w.code.extend([0xf400_0000 | size << if gen == Rdna3 { 18 } else { 13 } | (ARGS + at) << 6, 124 << 25 | 4 * at]),
        }
        at += 1 << size;
    }
    match gen {
        Rdna4 => w.code.push(0xbfc7_0000),
        _ => w.wait([gen.most()[0], 0]),
    }
    // Fino a GCN 4 la memoria del blocco vuole sapere fin dove si può arrivare: ovunque.
    if gen < Gcn5 && p.group() > 0 {
        w.code.push(0xbe80_0000 | M0 << 16 | if gen == Gcn3 { 0 } else { 3 << 8 } | 193);
    }
    // Il primo filo e il blocco di questo gruppo, al posto di quelli del lancio.
    let group = if gen == Rdna4 { 117 } else { 2 };
    if uses(|o| matches!(o, Op::Sys(_, Sys::Gid))) {
        let (k, tail) = K(width).code();
        w.salu(38, 3, group, k);
        w.code.extend(tail);
        w.salu(0, ARGS, ARGS, 3);
    }
    if uses(|o| matches!(o, Op::Sys(_, Sys::Group))) {
        w.salu(0, ARGS + 1, ARGS + 1, group);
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
    // I registri dell'onda. Alle GCN si chiedono contando in fondo anche `vcc`, e da GCN 3 altri quattro; per
    // un difetto di alcune, le GCN 3 ne vogliono sempre 96.
    let (all, shared) = match gen {
        Gcn1 | Gcn2 => (102, (w.high + 2).div_ceil(8) - 1),
        Gcn3 => (90, 96 / 8 - 1),
        Gcn5 => (102, 2 * (w.high + 6).div_ceil(16) - 2),
        _ => (106, 0),
    };
    if w.far || w.high > all {
        return Err(Error::TooBig);
    }
    // La scheda legge le istruzioni in anticipo, fino a tre righe da 64 byte oltre la fine.
    w.code.push(if gen > Rdna { 0xbfb0_0000 } else { END });
    let end = (w.code.len() + 48).next_multiple_of(if gen > Rdna { 32 } else { 16 });
    w.code.resize(end, if gen >= Rdna { PAD } else { NOP });
    // Numeri piccolissimi compresi, arrotondati al più vicino; due registri d'ingresso e il gruppo.
    let own = match gen {
        Rdna | Rdna3 => regs.div_ceil(8) - 1 | 1 << 30, // le letture tornano in ordine
        Rdna4 => regs.div_ceil(8) - 1,
        _ => regs.div_ceil(4) - 1 | shared << 6,
    };
    let group = if gen == Gcn1 { p.group() / 64 } else { p.group() / 128 };
    Ok(Kernel { code: w.code, width, words, bufs, rsrc: [own | 0xf0 << 12 | ((gen <= Rdna) as u32) << 21, 2 << 1 | 1 << 7 | group << 15] })
}
