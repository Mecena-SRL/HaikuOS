//! Compilatore della lingua per il processore: per chi non ha una GPU riconosciuta, e per i lavori
//! che conviene fare lì. Il programma ottimizzato (`opt`) diventa istruzioni vere che fanno 4 fili
//! per volta (SSE) o 8 (AVX2); gli stessi bit dell'interprete, su più core a tratti (`run`).
//!
//! - **Fili insieme.** Ciò che è uguale per tutti, per una riga o per un blocco si conta una volta sola: chi divide il programma, e chi
//!   sceglie i registri, è `pieces`.
//! - **Rami.** Se tutti i fili scelgono insieme (`shape`) è un salto; altrimenti `EXEC` dice quali fili sono accesi e si scrivono solo
//!   le variabili di quelli.
//! - **Memoria.** Indirizzi in fila o uguali: un accesso solo, con un controllo. Gli altri, uno per filo. Fuori dal buffer si legge zero,
//!   non si scrive, e il lancio dà `OutOfBounds`.

use crate::opt::{self, Target};
use crate::pieces::{self, Kind, Ops, Piece, Place, Plan};
use crate::shape::{self, Same, Shape, Shapes};
use crate::x86::{Rm::{I, L, M}, *};
use crate::{AtomOp, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, BUFS, DEPTH, PARAMS, R};
use alloc::{vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub use crate::x86::Level;

/// Giri di ciclo per gruppo di fili: un ciclo senza uscita non blocca il sistema.
const BUDGET: i32 = 1 << 24;

// Quadro del lancio (`rbp`): parole, tabella dei buffer (la memoria del blocco è l'ultimo), parametri, poi vettori da 32 byte.
const LEFT: i32 = 0; // fili ancora da fare, o blocchi
const NOW: i32 = 4; // fili rimasti in questa riga
const FAULT: i32 = 8;
const LOOPS: i32 = 12; // giri che restano ai cicli di un vettore, e a quelli che il blocco fa insieme
const ROUNDS: i32 = 16;
const WET: i32 = 20; // qualcuno ha scritto nella memoria del blocco
const QUIT: i32 = 24; // il blocco esce dal ciclo che sta attorno al pezzo
const START: i32 = 32; // indirizzo del quadro del primo vettore, e di quello dopo l'ultimo intero
const LAST: i32 = START; // a righe: l'ultimo perno, e un bit per dire che c'è
const FINISH: i32 = 40;
const TABLE: i32 = 48; // indirizzo, byte, limite per un vettore intero
const PRM: i32 = TABLE + 16 * (BUFS as i32 + 1);
const VECS: i32 = (PRM + 4 * PARAMS as i32 + 31) & !31;
/// Il numero di ogni filo; a blocchi, quello del primo del blocco.
const GID: i32 = VECS;
const GROUP: i32 = VECS + 32;
/// Passaggio di valori a chi lavora un filo per volta: indirizzi, fili accesi, valori, risultati.
const ADDR: i32 = VECS + 64;
const MASK: i32 = VECS + 96;
const VAL: i32 = VECS + 128;
const RES: i32 = VECS + 160;
/// Tre maschere per ogni ramo aperto; i posti di `pieces`; una parola per ogni segno.
const MASKS: i32 = VECS + 192;
const SLOTS: i32 = MASKS + 32 * 3 * (DEPTH as i32 + 1);
// Quadro di ogni vettore di un blocco (`rdi`): il posto dei fili nel blocco, poi i posti di `pieces`.
const LID: i32 = 0;
const OWN: i32 = 32;

const SIGN: u32 = 1 << 31;
const TWO31: u32 = 0x4f00_0000; // 2^31 in float

/// Pezzo del quadro, allineato per AVX.
#[repr(C, align(32))]
#[derive(Clone, Copy)]
struct V([u32; 8]);

/// Programma compilato. `code` va copiato in memoria eseguibile, allineato a 64 byte.
pub struct Native {
    pub code: Vec<u8>,
    level: Level,
    block: u32,
    group: u32,
    by_block: bool,
    /// Pezzi da 32 byte del quadro, e di quello di ogni vettore.
    size: usize,
    own: usize,
}

/// Le operazioni che `level` ha: `opt::tune` con questo dà il programma che si compila.
pub fn target(level: Level) -> Target {
    let native: fn(&Op) -> bool = match level {
        Level::Sse2 => |o| base(o) && !matches!(o, Op::Un(U::FFloor | U::FCeil | U::FTrunc | U::FRound, ..) | Op::Bin(B::Min | B::Max | B::IMin | B::IMax, ..)),
        Level::Sse41 => base,
        Level::Avx2 | Level::Gather => |o| base(o) || matches!(o, Op::Tri(T::FMad, ..) | Op::Un(U::HToF | U::FToH, ..)),
    };
    Target { native, imm: opt::consts, flat: false }
}

fn base(o: &Op) -> bool {
    match o {
        Op::Un(o, ..) => matches!(o, U::Mov | U::Not | U::FNeg | U::FAbs | U::FFloor | U::FCeil | U::FTrunc | U::FRound | U::FSqrt | U::FToI | U::IToF),
        Op::Bin(o, ..) => !matches!(o, B::Rem | B::IRem | B::IDiv | B::IMulHi),
        Op::Tri(o, ..) => *o == T::Sel,
        _ => true,
    }
}

/// Ramo aperto.
struct Open {
    varied: bool,
    /// Un ciclo da cui si esce tutti insieme, anche se in un giro qualcuno salta la fine.
    whole: bool,
    is_loop: bool,
    /// Prima del ramo alcuni fili potevano essere già spenti.
    was: bool,
    /// Ciclo: cima, fondo, uscita. Condizione: altrimenti, fine.
    to: [Label; 3],
    /// Condizione: siamo nell'altrimenti.
    other: bool,
    /// Dentro la condizione qualcuno ha lasciato il ciclo che la contiene.
    left: bool,
    /// Non è un ramo del pezzo ma il ciclo che gli sta attorno.
    around: bool,
}

struct Gen<'a> {
    a: Asm,
    /// Dove sta adesso ogni valore, e dove fra un pezzo e l'altro.
    place: Vec<Place>,
    home: &'a [Option<Place>],
    shapes: &'a Shapes,
    row: Option<usize>,
    /// Il segno di ogni lettura fatta in anticipo, e dove stanno i segni.
    early: &'a [u32],
    marks: i32,
    /// Le scritture che lasciano com'era a chi è spento ([`shape::keeps`]), e se quella di adesso lo è.
    keeps: Vec<bool>,
    keep: bool,
    /// I registri che sono solo tutto acceso o spento.
    truth: Vec<bool>,
    pool: Vec<[u32; 8]>,
    lanes: usize,
    /// Byte del quadro di un vettore.
    own: i32,
    masked: bool,
    open: Vec<Open>,
    by_block: bool,
    /// Si è fuori dai pezzi che fa ogni vettore: un ramo o un ciclo è di tutto il blocco.
    outside: bool,
    /// Da questo pezzo il blocco può uscire dal ciclo che gli sta attorno.
    quits: bool,
    consts: Label,
    /// Accessi a indirizzi qualsiasi, scritti in fondo e chiamati; per le letture, se gli indirizzi sono per forza multipli di 4; se
    /// qualche filo può essere spento.
    subs: Vec<((Op, bool, bool), Label)>,
    /// Il pezzo che si sta scrivendo.
    now: usize,
    rare: Vec<Rare>,
    stop: Label,
}

/// Strada rara di un accesso in fila, o il controllo di un segno: si scrive in fondo.
struct Rare {
    op: Op,
    /// Dove comincia, e dove torna.
    to: [Label; 2],
    masked: bool,
    keep: bool,
    piece: usize,
    /// Dove si nota un indirizzo fuori posto.
    note: i32,
}

const Z: R = R(0);

/// Un posto che non è una costante, per un'istruzione.
fn at(p: Place) -> Rm {
    match p {
        Place::X(x) => Rm::X(x),
        Place::Own(k) => M(RDI, OWN + 32 * k as i32),
        Place::Slot(k) | Place::Konst(k) => M(RBP, SLOTS + 32 * k as i32),
    }
}

impl Gen<'_> {
    fn konst(&mut self, v: u32) -> Rm {
        self.table([v; 8])
    }
    fn table(&mut self, v: [u32; 8]) -> Rm {
        let at = self.pool.iter().position(|e| *e == v).unwrap_or_else(|| {
            self.pool.push(v);
            self.pool.len() - 1
        });
        M(RBX, (at * 4 * self.lanes) as i32)
    }
    fn rm(&mut self, r: R) -> Rm {
        match self.place[r.0 as usize] {
            Place::Konst(v) => self.konst(v),
            p => at(p),
        }
    }
    /// Il valore in un registro: il suo, o `t`.
    fn x(&mut self, r: R, t: X) -> X {
        match self.rm(r) {
            Rm::X(x) => x,
            m => {
                self.a.mov(t, m);
                t
            }
        }
    }
    fn known(&self, r: R) -> Option<u32> {
        if let Place::Konst(v) = self.place[r.0 as usize] { Some(v) } else { None }
    }
    fn shape(&self, r: R) -> Shape {
        self.shapes.regs[r.0 as usize]
    }
    /// Tutti i fili del vettore hanno lo stesso valore.
    fn flat(&self, r: R) -> bool {
        self.shape(r).flat() != Same::No
    }

    /// Di una variabile che serve ancora a chi è spento cambiano solo i fili accesi. Se vale lo stesso per tutti non occorre: chi la legge
    /// guarda il primo filo, che lì è sempre acceso.
    fn blend(&self, d: R) -> bool {
        self.masked && self.keep && !self.flat(d)
    }
    /// Dove calcolare il risultato: il registro di `d`, o `T1` se poi va fuso o salvato.
    fn out(&self, d: R) -> X {
        match self.place[d.0 as usize] {
            Place::X(x) if !self.blend(d) => x,
            _ => T1,
        }
    }
    /// Porta in `d` il risultato che sta in `t`, che non è `T2`.
    fn put(&mut self, d: R, t: X) {
        let blend = self.blend(d);
        match self.place[d.0 as usize] {
            Place::X(x) if blend => self.a.blend(x, x, Rm::X(t), EXEC),
            Place::X(x) => self.a.mov(x, Rm::X(t)),
            Place::Konst(_) => return,
            p => {
                let mut t = t;
                if blend {
                    self.a.mov(T2, at(p));
                    self.a.blend(T2, T2, Rm::X(t), EXEC);
                    t = T2;
                }
                return self.a.save(at(p), t);
            }
        }
        // Chi serve anche altrove va subito a casa.
        if let (Place::X(x), Some(p)) = (self.place[d.0 as usize], self.home[d.0 as usize]) {
            self.a.save(at(p), x);
        }
    }

    /// t = a op b, con `a` portato in un registro.
    fn into(&mut self, e: Enc, t: X, a: R, b: Rm, imm: Option<u8>) {
        let a = match self.rm(a) {
            Rm::X(x) => x,
            m => {
                let l = if b == Rm::X(t) { T2 } else { t };
                self.a.mov(l, m);
                l
            }
        };
        self.a.bin(e, t, a, b);
        if let Some(i) = imm {
            self.a.bytes(&[i]);
        }
    }
    fn two(&mut self, e: Enc, d: R, a: R, b: R, imm: Option<u8>) {
        let (t, b) = (self.out(d), self.rm(b));
        self.into(e, t, a, b, imm);
        self.put(d, t);
    }
    /// Come `two` quando l'ordine non conta: in memoria sta meglio il secondo.
    fn comm(&mut self, e: Enc, d: R, a: R, b: R, imm: Option<u8>) {
        let mem = |g: &Self, r: R| !matches!(g.place[r.0 as usize], Place::X(_));
        let (a, b) = if mem(self, a) && !mem(self, b) { (b, a) } else { (a, b) };
        self.two(e, d, a, b, imm);
    }
    /// d = a op costante.
    fn with(&mut self, e: Enc, d: R, a: R, v: u32) {
        let (t, k) = (self.out(d), self.konst(v));
        self.into(e, t, a, k, None);
        self.put(d, t);
    }
    /// d = non (risultato di `f`, che lo lascia in `t`).
    fn not(&mut self, d: R, f: impl FnOnce(&mut Self, X)) {
        let t = self.out(d);
        f(self, t);
        let k = self.konst(!0);
        self.a.bin(PXOR, t, t, k);
        self.put(d, t);
    }

    /// Un filo per volta su valori interi: `f` trova l'indice del filo in `rdx`.
    fn each(&mut self, f: impl FnOnce(&mut Asm, Label)) {
        let w = self.lanes as i32;
        let a = &mut self.a;
        a.bytes(&[0x31, 0xd2]); // xor edx, edx
        let top = a.here();
        let next = a.label();
        f(a, next);
        a.place(next);
        a.bytes(&[0xff, 0xc2]); // inc edx
        a.alu_i(7, Rm::X(RDX), w);
        a.jcc(JB, top);
    }
    fn div(&mut self, d: R, a: R, b: R) {
        let (x, y) = (self.x(a, T1), self.x(b, T2));
        if self.a.level == Level::Sse2 {
            self.a.save(M(RBP, VAL), x);
            self.a.save(M(RBP, ADDR), y);
            self.each(|a, _| {
                a.load32(RCX, L(ADDR));
                a.load32(RAX, L(VAL));
                a.bytes(&[0x89, 0xd6, 0x31, 0xd2, 0x85, 0xc9]); // mov esi, edx; xor edx, edx; test ecx, ecx
                let (zero, go) = (a.label(), a.label());
                a.jcc(JE, zero);
                a.bytes(&[0xf7, 0xf1]); // div ecx
                a.jmp(go);
                a.place(zero);
                a.bytes(&[0x83, 0xc8, 0xff]); // or eax, -1
                a.place(go);
                a.bytes(&[0x89, 0xf2]); // mov edx, esi
                a.store32(L(RES), RAX);
            });
            self.a.mov(T1, M(RBP, RES));
            return self.put(d, T1);
        }
        // Due metà in doppia precisione: con 53 bit il quoziente troncato di due interi a 32 bit è
        // esatto. 2^52 + n ha n nei 32 bit bassi, all'andata e al ritorno.
        let hi = self.konst(0x4330_0000);
        let bias = self.table([0, 0x4330_0000, 0, 0x4330_0000, 0, 0x4330_0000, 0, 0x4330_0000]);
        self.a.save(M(RBP, VAL), x);
        self.a.save(M(RBP, ADDR), y);
        for (e, at) in [(UNPCKLPS, RES), (UNPCKHPS, MASK)] {
            let a = &mut self.a;
            a.mov(T2, M(RBP, ADDR));
            a.bin(e, T2, T2, hi);
            a.bin(SUBPD, T2, T2, bias);
            a.save(M(RBP, at), T2);
            a.mov(T2, M(RBP, VAL));
            a.bin(e, T2, T2, hi);
            a.bin(SUBPD, T2, T2, bias);
            a.bin(DIVPD, T2, T2, M(RBP, at));
            a.un_i(ROUNDPD, T2, Rm::X(T2), 3);
            a.bin(ADDPD, T2, T2, bias);
            a.save(M(RBP, at), T2);
        }
        let zero = self.konst(0);
        let a = &mut self.a;
        a.mov(T1, M(RBP, RES));
        a.bin_i(SHUFPS, T1, T1, M(RBP, MASK), 0x88);
        a.mov(T2, M(RBP, ADDR));
        a.bin(PCMPEQD, T2, T2, zero);
        a.bin(POR, T1, T1, Rm::X(T2)); // per zero: tutto uno
        self.put(d, T1);
    }

    fn shift(&mut self, o: B, d: R, a: R, b: R) {
        let (n, e, v) = match o {
            B::Shl => (6, PSLLD, VPSLLVD),
            B::Shr => (2, PSRLD, VPSRLVD),
            _ => (4, PSRAD, VPSRAVD),
        };
        let t = self.out(d);
        if let Some(k) = self.known(b) {
            let x = self.x(a, t);
            self.a.shift(n, t, x, k as u8 & 31);
        } else if self.flat(b) {
            self.first(b, RAX);
            self.a.bytes(&[0x83, 0xe0, 31]); // and eax, 31
            self.a.word(MOVD, T2, Rm::X(RAX));
            let x = self.x(a, t);
            self.a.bin(e, t, x, Rm::X(T2));
        } else if self.a.avx() {
            let k = self.konst(31);
            self.into(PAND, T2, b, k, None);
            let x = self.x(a, T1);
            self.a.bin(v, t, x, Rm::X(T2));
        } else {
            let (x, y) = (self.x(a, T1), self.x(b, T2));
            self.a.save(M(RBP, VAL), x);
            self.a.save(M(RBP, ADDR), y);
            self.each(|a, _| {
                a.load32(RCX, L(ADDR));
                a.load32(RAX, L(VAL));
                a.bytes(&[0xd3, [0xe0, 0xe8, 0xf8][(n as usize != 6) as usize + (n == 4) as usize]]); // per cl
                a.store32(L(RES), RAX);
            });
            self.a.mov(t, M(RBP, RES));
        }
        self.put(d, t);
    }

    fn mul(&mut self, d: R, a: R, b: R) {
        if self.shape(a).top <= 0x7fff && self.shape(b).top <= 0x7fff {
            return self.comm(PMADDWD, d, a, b, None);
        }
        if self.a.level != Level::Sse2 {
            return self.comm(PMULLD, d, a, b, None);
        }
        // Fili pari e dispari a parte, poi in fila.
        let (x, y) = (self.rm(a), self.rm(b));
        let s = &mut self.a;
        s.un_i(PSHUFD, T2, x, 0xf5);
        s.un_i(PSHUFD, T0, y, 0xf5);
        s.bin(PMULUDQ, T2, T2, Rm::X(T0));
        s.mov(T1, x);
        s.bin(PMULUDQ, T1, T1, y);
        s.un_i(PSHUFD, T1, Rm::X(T1), 8);
        s.un_i(PSHUFD, T2, Rm::X(T2), 8);
        s.bin(UNPCKLPS, T1, T1, Rm::X(T2));
        self.put(d, T1);
    }
    fn mul_hi(&mut self, d: R, a: R, b: R) {
        let (x, y) = (self.rm(a), self.rm(b));
        let odd = self.table([0, !0, 0, !0, 0, !0, 0, !0]);
        let even = self.table([!0, 0, !0, 0, !0, 0, !0, 0]);
        let same = self.known(b).is_some() || self.flat(b);
        let s = &mut self.a;
        s.un_i(PSHUFD, T1, x, 0xf5);
        if same {
            s.bin(PMULUDQ, T1, T1, y);
        } else {
            s.un_i(PSHUFD, T2, y, 0xf5);
            s.bin(PMULUDQ, T1, T1, Rm::X(T2));
        }
        s.bin(PAND, T1, T1, odd);
        s.mov(T2, x);
        s.bin(PMULUDQ, T2, T2, y);
        s.un_i(PSHUFD, T2, Rm::X(T2), 0xf5);
        s.bin(PAND, T2, T2, even);
        s.bin(POR, T1, T1, Rm::X(T2));
        self.put(d, T1);
    }

    /// t = a < b.
    fn less(&mut self, t: X, a: R, b: R, signed: bool) {
        if signed || self.shape(a).top < SIGN && self.shape(b).top < SIGN {
            let a = self.rm(a);
            return self.into(PCMPGTD, t, b, a, None);
        }
        // Senza segno: si gira il bit alto a tutti e due.
        let s = self.konst(SIGN);
        let x = match self.known(a) {
            Some(k) => self.konst(k ^ SIGN),
            None => {
                self.into(PXOR, T1, a, s, None);
                Rm::X(T1)
            }
        };
        match self.known(b) {
            Some(k) => {
                let k = self.konst(k ^ SIGN);
                self.a.mov(T2, k);
            }
            None => self.into(PXOR, T2, b, s, None),
        }
        self.a.bin(PCMPGTD, t, T2, x);
    }

    /// Maschera di `c` diverso da zero in un registro, e se è al contrario.
    fn truth(&mut self, c: R, t: X) -> (X, bool) {
        if self.truth[c.0 as usize] {
            return (self.x(c, t), false);
        }
        let (z, m) = (self.konst(0), self.rm(c));
        self.a.mov(t, z);
        self.a.bin(PCMPEQD, t, t, m);
        (t, true)
    }
    fn sel(&mut self, d: R, c: R, a: R, b: R) {
        let (m, inv) = self.truth(c, T2);
        let (new, old) = if inv { (b, a) } else { (a, b) };
        let mut t = self.out(d);
        // Scegliere fra un valore e zero è spegnere dei bit.
        for (keep, zero, e) in [(new, old, PAND), (old, new, PANDN)] {
            if let Place::Konst(0) = self.place[zero.0 as usize] {
                let keep = self.rm(keep);
                self.a.bin(e, t, m, keep);
                return self.put(d, t);
            }
        }
        let new = self.rm(new);
        if new == Rm::X(t) || m == t {
            t = T1;
        }
        let old = self.x(old, T1);
        self.a.blend(t, old, new, m);
        self.put(d, t);
    }

    /// d = a × b + c. Il risultato prende il posto di uno dei tre, e in memoria ne può stare uno solo.
    fn mad(&mut self, d: R, a: R, b: R, c: R) {
        let t = self.out(d);
        let [mut a, mut b, c] = [a, b, c].map(|r| self.rm(r));
        let here = |m: Rm| matches!(m, Rm::X(_));
        if b == Rm::X(t) || a != Rm::X(t) && here(b) && !here(a) {
            (a, b) = (b, a);
        }
        let mut reg = |m: Rm| match m {
            Rm::X(x) => x,
            m => {
                self.a.mov(T2, m);
                T2
            }
        };
        let (e, from, x, y) = if a == Rm::X(t) || !here(a) && here(c) && c != Rm::X(t) {
            if here(c) { (VFMADD132PS, a, reg(c), b) } else { (VFMADD213PS, a, reg(b), c) }
        } else {
            (VFMADD231PS, c, reg(a), b)
        };
        self.a.mov(t, from);
        self.a.bin(e, t, x, y);
        self.put(d, t);
    }

    fn min_max(&mut self, e: Enc, d: R, a: R, b: R) {
        if !self.shape(b).real.nan {
            return self.two(e, d, a, b, None);
        }
        // Con un NaN a destra vince il sinistro.
        let (x, y) = (self.rm(a), self.x(b, T2));
        self.a.mov(T1, x);
        self.a.bin(e, T1, T1, Rm::X(y));
        if y != T2 {
            self.a.mov(T2, Rm::X(y));
        }
        self.a.bin_i(CMPPS, T2, T2, Rm::X(T2), 3);
        // T1 dove b è un numero, a dove non lo è.
        self.a.blend(T1, T1, x, T2);
        self.put(d, T1);
    }

    fn to_int(&mut self, d: R, a: R) {
        let (x, real) = (self.rm(a), self.shape(a).real);
        let fits = real.lo >= -f32::from_bits(TWO31) && real.hi < f32::from_bits(TWO31);
        let t = if fits && !real.nan { self.out(d) } else { T1 };
        self.a.un(CVTTPS2DQ, t, x); // fuori dai limiti dà 1 << 31
        if !fits {
            let big = self.konst(TWO31);
            self.a.mov(T2, big);
            self.a.bin_i(CMPPS, T2, T2, x, 2);
            self.a.bin(PXOR, T1, T1, Rm::X(T2)); // troppo grande: il massimo
        }
        if real.nan {
            self.a.mov(T2, x);
            self.a.bin_i(CMPPS, T2, T2, x, 7);
            self.a.bin(PAND, T1, T1, Rm::X(T2)); // NaN: zero
        }
        self.put(d, t);
    }

    /// La parola del primo filo in un registro intero.
    fn first(&mut self, r: R, to: u8) {
        match self.place[r.0 as usize] {
            Place::X(x) => self.a.word(MOVD_ST, x, Rm::X(to)),
            Place::Konst(v) => {
                self.a.bytes(&[0xb8 | to]);
                self.a.bytes(&v.to_le_bytes());
            }
            p => self.a.load32(to, at(p)),
        }
    }

    /// La routine di un accesso: una per tutti quelli uguali.
    fn routine(&mut self, mut key: Op, even: bool) -> Label {
        key.map(|_| Z);
        let key = (key, even, self.masked);
        if let Some(s) = self.subs.iter().find(|s| s.0 == key) {
            return s.1;
        }
        let l = self.a.label();
        self.subs.push((key, l));
        l
    }
    /// Legge a indirizzi qualsiasi: il risultato è in `T1`. Per i fili spenti si controlla la prima parola.
    fn gather(&mut self, op: Op, at: R) {
        let sub = self.routine(op, self.shape(at).zeros > 1);
        let rm = self.rm(at);
        if self.masked {
            self.a.bin(PAND, T1, EXEC, rm);
        } else {
            self.a.mov(T1, rm);
        }
        self.a.call(sub);
    }

    /// Chiama l'accesso un filo per volta: indirizzi e valori nel quadro.
    fn slow(&mut self, op: Op) {
        let sub = self.routine(op, false);
        let mut src = op.src();
        for (at, m) in [ADDR, VAL, RES].map(|at| (at, src.next().map(|r| self.rm(r)))) {
            let Some(m) = m else { continue };
            let x = if let Rm::X(x) = m { x } else {
                self.a.mov(T1, m);
                T1
            };
            self.a.save(M(RBP, at), x);
        }
        self.a.call(sub);
    }

    /// Accesso in fila o uguale per tutti; falso se non lo è.
    fn fast(&mut self, op: Op, i: usize) -> bool {
        let (Some(m), Some(at)) = (op.mem(), op.src().next()) else { return false };
        let s = self.shape(at);
        // Una parola sì e una no: chi tiene due parole per filo.
        let [row, pair] = [4, 8].map(|n| s.same != Same::No && s.step == n);
        let one = self.flat(at);
        let good = match op {
            Op::Load(..) => row || pair || one,
            Op::Store(..) => row && !self.masked || (row || pair) && self.a.avx(),
            _ => false,
        };
        if !good {
            return false;
        }
        let entry = TABLE + 16 * index(m);
        let (rare, back) = (self.a.label(), self.a.label());
        self.first(at, RAX);
        if s.zeros < 2 {
            self.a.bytes(&[0xa8, 3]); // test al, 3
            self.a.jcc(JNE, rare);
        }
        let wide = 4 * self.lanes as u8;
        if pair {
            // Ci devono stare due vettori.
            self.a.load32(RSI, M(RBP, entry + 12));
            self.a.bytes(&[0x83, 0xee, wide]); // sub esi, un vettore
            self.a.jcc(JB, rare);
            self.a.bytes(&[0x39, 0xf0]); // cmp eax, esi
        } else {
            self.a.int(false, &[0x3b], RAX, M(RBP, entry + if row { 12 } else { 8 }));
        }
        self.a.jcc(JAE, rare);
        self.a.load64(RCX, M(RBP, entry));
        match op {
            Op::Store(_, _, v) if pair => {
                let (x, odd, none) = (self.x(v, T1), self.table([!0, 0, !0, 0, !0, 0, !0, 0]), self.konst(0));
                // I primi quattro fili, poi gli altri: il valore due volte di fila, e la maschera con uno zero in mezzo.
                self.a.un_i(VPERMQ, T1, Rm::X(x), 0xd8);
                if !self.masked {
                    self.a.mov(T0, odd);
                }
                for (e, x) in [(UNPCKLPS, T2), (UNPCKHPS, T1)] {
                    if self.masked {
                        self.a.un_i(VPERMQ, T0, Rm::X(EXEC), 0xd8);
                        self.a.bin(e, T0, T0, none);
                    }
                    self.a.bin(e, x, T1, Rm::X(T1));
                    self.a.bin(VPMASKMOVD_ST, x, T0, I(RCX, RAX));
                    self.a.bytes(&[0x83, 0xc0, wide]); // add eax, un vettore
                }
                self.a.place(back);
            }
            Op::Store(_, _, v) => {
                let x = self.x(v, T1);
                if self.masked {
                    self.a.bin(VPMASKMOVD_ST, x, EXEC, I(RCX, RAX));
                } else {
                    self.a.un(MOVUPS_ST, x, I(RCX, RAX));
                }
                self.a.place(back);
            }
            Op::Load(d, ..) => {
                let t = self.out(d);
                if row {
                    self.a.un(MOVUPS, t, I(RCX, RAX));
                } else if pair {
                    self.a.un(MOVUPS, T1, I(RCX, RAX));
                    self.a.bytes(&[0x83, 0xc0, wide]); // add eax, un vettore
                    self.a.un(MOVUPS, T2, I(RCX, RAX));
                    self.a.bin_i(SHUFPS, T1, T1, Rm::X(T2), 0x88);
                    if self.a.avx() {
                        self.a.un_i(VPERMQ, t, Rm::X(T1), 0xd8);
                    } else {
                        self.a.mov(t, Rm::X(T1));
                    }
                } else {
                    self.a.splat(t, I(RCX, RAX));
                }
                self.a.place(back);
                self.put(d, t);
            }
            _ => {}
        }
        let note = if self.early[i] > 0 { self.mark(self.early[i]) } else { FAULT };
        self.rare.push(Rare { op, to: [rare, back], masked: self.masked, keep: self.keep, piece: self.now, note });
        true
    }

    /// Parola di un segno.
    fn mark(&self, k: u32) -> i32 {
        self.marks + 4 * (k as i32 - 1)
    }
    /// Maschera `k` del ramo `at`, nel quadro. Condizione: chi era acceso, chi è nel «se». Ciclo:
    /// chi era acceso, chi è ancora dentro, chi è ancora in questo giro.
    fn mask(&self, at: usize, k: usize) -> Rm {
        M(RBP, MASKS + 32 * (3 * at + k) as i32)
    }
    /// Condizione uguale per tutti: salta a `to` se è vera (`when`) o falsa.
    fn test(&mut self, c: R, when: bool, to: Label) {
        self.first(c, RAX);
        self.a.bytes(&[0x85, 0xc0]); // test eax, eax
        self.a.jcc(if when { JNE } else { JE }, to);
    }
    /// Apre un ramo e dà il suo posto.
    fn enter(&mut self, varied: bool, is_loop: bool) -> usize {
        let to = [(); 3].map(|_| self.a.label());
        self.open.push(Open { varied, whole: false, is_loop, was: self.masked, to, other: false, left: false, around: false });
        self.open.len() - 1
    }

    fn begin_if(&mut self, c: R, varied: bool, has_else: bool) {
        let was = self.masked;
        let at = self.enter(varied, false);
        let to = self.open[at].to[0];
        if !varied {
            return self.test(c, false, to);
        }
        if was {
            self.a.save(self.mask(at, 0), EXEC);
        }
        let (m, inv) = self.truth(c, T2);
        match (was, inv) {
            (true, false) => self.a.bin(PAND, EXEC, EXEC, Rm::X(m)),
            (true, true) => {
                self.a.bin(PANDN, T2, m, Rm::X(EXEC));
                self.a.mov(EXEC, Rm::X(T2));
            }
            (false, false) => self.a.mov(EXEC, Rm::X(m)),
            (false, true) => {
                let k = self.konst(!0);
                self.a.bin(PXOR, EXEC, m, k);
            }
        }
        if has_else {
            self.a.save(self.mask(at, 1), EXEC);
        }
        self.masked = true;
        self.a.jump_mask(EXEC, true, to);
    }
    fn begin_else(&mut self) {
        let at = self.open.len() - 1;
        let o = &mut self.open[at];
        o.other = true;
        let (to, varied, was) = (o.to, o.varied, o.was);
        if !varied {
            self.a.jmp(to[1]);
            return self.a.place(to[0]);
        }
        self.a.place(to[0]);
        self.a.mov(T1, self.mask(at, 1));
        let all = if was { self.mask(at, 0) } else { self.konst(!0) };
        self.a.bin(PANDN, EXEC, T1, all);
        self.a.jump_mask(EXEC, true, to[1]);
    }
    fn end_if(&mut self) {
        let Some(o) = self.open.pop() else { return };
        let at = self.open.len();
        if !o.other {
            self.a.place(o.to[0]);
        }
        self.a.place(o.to[1]);
        self.masked = o.was;
        if o.varied && o.was {
            self.a.mov(EXEC, self.mask(at, 0));
            if o.left {
                // Meno chi è uscito dal ciclo o è già al giro dopo.
                if let Some(l) = self.open.iter().rposition(|o| o.is_loop) {
                    let round = self.mask(l, 2);
                    self.a.bin(PAND, EXEC, EXEC, round);
                    self.none(l);
                }
            }
        }
    }
    fn begin_loop(&mut self, varied: bool, whole: bool) {
        let was = self.masked;
        let at = self.enter(varied, true);
        self.open[at].whole = whole;
        if varied {
            if was {
                self.a.save(self.mask(at, 0), EXEC);
            } else {
                let k = self.konst(!0);
                self.a.mov(EXEC, k);
            }
            self.a.save(self.mask(at, 1), EXEC);
            self.masked = true;
        }
        self.a.place(self.open[at].to[0]);
        if varied {
            self.a.save(self.mask(at, 2), EXEC);
        }
    }
    /// Se nessun filo è rimasto acceso salta dove qualcuno può esserlo: all'altrimenti o alla fine
    /// della condizione più vicina che separa i fili, o in fondo al ciclo `l`.
    fn none(&mut self, l: usize) {
        let to = match self.open[l + 1..].iter_mut().rfind(|o| o.varied) {
            Some(o) => {
                o.left = true;
                o.to[o.other as usize]
            }
            None => self.open[l].to[1],
        };
        self.a.jump_mask(EXEC, true, to);
    }
    /// Uscita dal ciclo (`quit`) o salto al giro dopo.
    fn leave(&mut self, c: R, quit: bool) {
        let Some(l) = self.open.iter().rposition(|o| o.is_loop) else { return };
        if self.open[l].around && quit {
            // Escono tutti, ma prima ogni vettore fa ciò che sta sopra.
            let (stay, end) = (self.a.label(), self.open[l].to[1]);
            self.test(c, false, stay);
            self.a.store_i(M(RBP, QUIT), 1);
            self.a.jmp(end);
            self.quits = true;
            return self.a.place(stay);
        }
        if !self.open[l].varied || quit && self.open[l].whole {
            let to = self.open[l].to[if quit { 2 } else { 1 }];
            return self.test(c, true, to);
        }
        let (m, inv) = self.truth(c, T2);
        if !self.masked {
            // Il primo salto dal ciclo che sta attorno: fin qui erano tutti accesi.
            if inv {
                self.a.mov(EXEC, Rm::X(m));
            } else {
                let k = self.konst(!0);
                self.a.bin(PXOR, EXEC, m, k);
            }
            self.a.save(self.mask(l, 2), EXEC);
            self.masked = true;
            return self.none(l);
        }
        // Chi se ne va, in T1.
        if inv {
            self.a.bin(PANDN, T1, m, Rm::X(EXEC));
        } else {
            self.a.bin(PAND, T1, m, Rm::X(EXEC));
        }
        for k in (if quit { 1 } else { 2 })..3 {
            let m = self.mask(l, k);
            self.a.bin(PANDN, T2, T1, m);
            self.a.save(m, T2);
        }
        self.a.bin(PANDN, T1, T1, Rm::X(EXEC));
        self.a.mov(EXEC, Rm::X(T1));
        self.none(l);
    }
    fn end_loop(&mut self) {
        let Some(o) = self.open.pop() else { return };
        let at = self.open.len();
        self.a.place(o.to[1]);
        self.a.alu_i(5, M(RBP, if self.outside { ROUNDS } else { LOOPS }), 1);
        self.a.jcc(JE, self.stop);
        self.masked = o.was;
        if o.varied {
            self.a.mov(EXEC, self.mask(at, 1));
            if o.whole {
                self.a.jmp(o.to[0]);
            } else {
                self.a.jump_mask(EXEC, false, o.to[0]);
            }
        } else {
            self.a.jmp(o.to[0]);
        }
        self.a.place(o.to[2]);
        if o.varied && o.was {
            self.a.mov(EXEC, self.mask(at, 0));
        }
    }

    fn op(&mut self, op: Op, i: usize, has_else: bool) {
        self.keep = op.dst().is_some() && self.keeps[i];
        match op {
            Op::Bin(_, d, a, b) if self.row == Some(i) => self.row(d, a, b),
            Op::Const(d, v) => {
                if let Place::Konst(_) = self.place[d.0 as usize] {
                    return;
                }
                let (t, k) = (self.out(d), self.konst(v));
                self.a.mov(t, k);
                self.put(d, t);
            }
            Op::Param(d, k) => {
                let t = self.out(d);
                self.a.splat(t, M(RBP, PRM + 4 * k as i32));
                self.put(d, t);
            }
            Op::Sys(d, s) => {
                let t = self.out(d);
                self.a.mov(t, match s {
                    Sys::Gid => M(RBP, GID),
                    Sys::Lid => M(RDI, LID),
                    Sys::Group => M(RBP, GROUP),
                });
                if self.by_block && s == Sys::Gid {
                    self.a.bin(PADDD, t, t, M(RDI, LID));
                }
                self.put(d, t);
            }
            Op::Un(U::Mov, d, a) => {
                let (t, m) = (self.out(d), self.rm(a));
                match m {
                    Rm::X(x) => self.put(d, x),
                    m => {
                        self.a.mov(t, m);
                        self.put(d, t);
                    }
                }
            }
            Op::Un(U::Not, d, a) => self.with(PXOR, d, a, !0),
            Op::Un(U::FNeg, d, a) => self.with(PXOR, d, a, SIGN),
            Op::Un(U::FAbs, d, a) => self.with(PAND, d, a, !SIGN),
            Op::Un(U::FToI, d, a) => self.to_int(d, a),
            Op::Un(U::HToF, d, a) => {
                // Le metà basse in fila nel primo mezzo registro.
                let (t, x, low) = (self.out(d), self.x(a, T1), self.table([0x0504_0100, 0x0d0c_0908, !0, !0, 0x0504_0100, 0x0d0c_0908, !0, !0]));
                self.a.bin(VPSHUFB, T1, x, low);
                self.a.un_i(VPERMQ, T1, Rm::X(T1), 8);
                self.a.un(VCVTPH2PS, t, Rm::X(T1));
                self.put(d, t);
            }
            Op::Un(U::FToH, d, a) => {
                let (t, x, nan) = (self.out(d), self.x(a, T1), self.shape(a).real.nan);
                self.a.un_i(VCVTPS2PH_ST, x, Rm::X(T2), 0);
                self.a.un(VPMOVZXWD, if nan { T2 } else { t }, Rm::X(T2));
                if nan {
                    // Un solo NaN, come `math::to_half`.
                    let one = self.konst(0x7e00);
                    self.a.bin_i(CMPPS, T1, x, Rm::X(x), 3);
                    self.a.blend(t, T2, one, T1);
                }
                self.put(d, t);
            }
            Op::Un(o, d, a) => {
                let (t, m) = (self.out(d), self.rm(a));
                match o {
                    U::IToF => self.a.un(CVTDQ2PS, t, m),
                    U::FSqrt => self.a.un(SQRTPS, t, m),
                    U::FRound => self.a.un_i(ROUNDPS, t, m, 0),
                    U::FFloor => self.a.un_i(ROUNDPS, t, m, 1),
                    U::FCeil => self.a.un_i(ROUNDPS, t, m, 2),
                    _ => self.a.un_i(ROUNDPS, t, m, 3),
                }
                self.put(d, t);
            }
            Op::Bin(o, d, a, b) => match o {
                B::Add => self.comm(PADDD, d, a, b, None),
                B::Sub => self.two(PSUBD, d, a, b, None),
                B::Mul => self.mul(d, a, b),
                B::MulHi => self.mul_hi(d, a, b),
                B::And => self.comm(PAND, d, a, b, None),
                B::Or => self.comm(POR, d, a, b, None),
                B::Xor => self.comm(PXOR, d, a, b, None),
                B::Shl | B::Shr | B::Sar => self.shift(o, d, a, b),
                B::Eq => self.comm(PCMPEQD, d, a, b, None),
                B::Ne => self.not(d, |g, t| {
                    let b = g.rm(b);
                    g.into(PCMPEQD, t, a, b, None)
                }),
                B::Lt | B::ILt => {
                    let t = self.out(d);
                    self.less(t, a, b, o == B::ILt);
                    self.put(d, t);
                }
                B::Ge | B::IGe => self.not(d, |g, t| g.less(t, a, b, o == B::IGe)),
                B::Min => self.comm(PMINUD, d, a, b, None),
                B::Max => self.comm(PMAXUD, d, a, b, None),
                B::IMin => self.comm(PMINSD, d, a, b, None),
                B::IMax => self.comm(PMAXSD, d, a, b, None),
                B::FAdd => self.comm(ADDPS, d, a, b, None),
                B::FSub => self.two(SUBPS, d, a, b, None),
                B::FMul => self.comm(MULPS, d, a, b, None),
                B::FDiv => self.two(DIVPS, d, a, b, None),
                B::FMin => self.min_max(MINPS, d, a, b),
                B::FMax => self.min_max(MAXPS, d, a, b),
                B::FEq => self.comm(CMPPS, d, a, b, Some(0)),
                B::FNe => self.comm(CMPPS, d, a, b, Some(4)),
                B::FLt => self.two(CMPPS, d, a, b, Some(1)),
                B::FGe => self.two(CMPPS, d, b, a, Some(2)),
                _ => self.div(d, a, b),
            },
            Op::Tri(T::FMad, d, a, b, c) => self.mad(d, a, b, c),
            Op::Tri(_, d, c, a, b) => self.sel(d, c, a, b),
            Op::Load(d, _, at) => {
                if !self.fast(op, i) {
                    self.gather(op, at);
                    self.put(d, T1);
                }
            }
            Op::Atom(_, d, ..) | Op::Cas(d, ..) => {
                self.slow(op);
                let t = self.out(d);
                self.a.mov(t, M(RBP, RES));
                self.put(d, t);
            }
            Op::Store(..) => {
                if !self.fast(op, i) {
                    self.slow(op);
                }
            }
            // Una lettura fatta in anticipo serve davvero: era fuori posto?
            Op::Barrier => {
                let (rare, back) = (self.a.label(), self.a.label());
                self.a.alu_i(7, M(RBP, self.mark(i as u32)), 0);
                self.a.jcc(JNE, rare);
                self.a.place(back);
                self.rare.push(Rare { op, to: [rare, back], masked: false, keep: false, piece: self.now, note: FAULT });
            }
            Op::If(c) => self.begin_if(c, self.shapes.fork[i] == Same::No, has_else),
            Op::Else => self.begin_else(),
            Op::EndIf => self.end_if(),
            // Chi salta da un ciclo del blocco lo fa nel suo pezzo: il ciclo resta di tutti.
            Op::Loop => self.begin_loop(self.shapes.fork[i] == Same::No && !self.outside, self.shapes.quit[i] != Same::No),
            Op::BreakIf(c) | Op::NextIf(c) => self.leave(c, matches!(op, Op::BreakIf(_))),
            Op::EndLoop => self.end_loop(),
        }
    }

    /// Una parte del programma.
    fn part(&mut self, ops: &Ops) {
        for (k, &(op, i)) in ops.iter().enumerate() {
            let mut depth = 0;
            let has_else = matches!(op, Op::If(_)) && ops[k..].iter().map_while(|(o, _)| {
                depth += matches!(o, Op::If(_) | Op::Loop) as i32 - matches!(o, Op::EndIf | Op::EndLoop) as i32;
                (depth > 0).then_some(depth == 1 && *o == Op::Else)
            }).any(|e| e);
            self.op(op, i, has_else);
        }
    }

    /// Sceglie la riga del primo filo rimasto e conta quanti fili ci stanno: fino alla fine della
    /// riga, del lancio o dei numeri a 32 bit.
    fn row(&mut self, d: R, a: R, b: R) {
        self.first(a, RAX);
        self.first(b, RCX);
        let (zero, go) = (self.a.label(), self.a.label());
        self.a.bytes(&[0x89, 0xc6, 0xf7, 0xd6, 0x31, 0xd2, 0x85, 0xc9]); // mov esi, eax; not esi; xor edx, edx; test ecx, ecx
        self.a.jcc(JE, zero);
        self.a.bytes(&[0xf7, 0xf1, 0xf7, 0xd2, 0x01, 0xd1]); // div ecx; not edx; add ecx, edx
        self.a.jmp(go);
        self.a.place(zero);
        self.a.bytes(&[0x83, 0xc8, 0xff, 0x83, 0xc9, 0xff]); // eax = ecx = -1
        self.a.place(go);
        // ecx = fili dopo il primo.
        self.a.bytes(&[0x39, 0xf1, 0x0f, 0x47, 0xce]); // cmp ecx, esi; cmova ecx, esi
        self.a.load32(RSI, M(RBP, LEFT));
        self.a.bytes(&[0xff, 0xce, 0x39, 0xf1, 0x0f, 0x47, 0xce, 0xff, 0xc1]); // dec esi; cmp ecx, esi; cmova ecx, esi; inc ecx
        self.a.store32(M(RBP, NOW), RCX);
        self.a.int(false, &[0x29], RCX, M(RBP, LEFT));
        let t = self.out(d);
        self.a.word(MOVD, t, Rm::X(RAX));
        self.a.splat(t, Rm::X(t));
        self.put(d, t);
    }

    /// Accende i primi `NOW` fili.
    fn tail(&mut self) {
        let iota = self.table([0, 1, 2, 3, 4, 5, 6, 7]);
        self.a.splat(EXEC, M(RBP, NOW));
        self.a.bin(PCMPGTD, EXEC, EXEC, iota);
        self.masked = true;
    }

    /// Somma `by` a un vettore del quadro.
    fn step(&mut self, at: i32, by: Rm) {
        self.a.mov(T1, M(RBP, at));
        self.a.bin(PADDD, T1, T1, by);
        self.a.save(M(RBP, at), T1);
    }

    /// Porta nei loro registri i valori che stanno a casa.
    fn bring(&mut self, which: &[usize]) {
        for &r in which {
            if let (Place::X(x), Some(p)) = (self.place[r], self.home[r]) {
                self.a.mov(x, at(p));
            }
        }
    }
    /// Un pezzo: i suoi valori prendono posto, e alla fine tornano a casa.
    fn piece(&mut self, plan: &Plan, k: usize, block: u32) {
        let p = &plan.pieces[k];
        if p.ops.is_empty() {
            return;
        }
        self.now = k;
        self.sit(p);
        if let Kind::Each(jumps) = p.kind {
            self.vectors(p, jumps, block);
        } else {
            self.once(p);
        }
        self.rise(p);
    }
    fn sit(&mut self, p: &Piece) {
        p.place.iter().for_each(|&(r, at)| self.place[r] = at);
    }
    fn rise(&mut self, p: &Piece) {
        p.place.iter().for_each(|&(r, _)| self.place[r] = self.home[r].unwrap_or(Place::Konst(0)));
    }
    fn once(&mut self, p: &Piece) {
        // I segni delle letture di qui, da capo.
        let mut last = 0;
        for k in p.ops.iter().filter(|o| matches!(o.0, Op::Load(..))).map(|o| self.early[o.1]) {
            if k != last && k > 0 {
                self.a.store_i(M(RBP, self.mark(k)), 0);
            }
            last = k;
        }
        self.bring(&p.load[1]);
        self.part(&p.ops);
    }
    /// Un pezzo che fanno i vettori del blocco, uno dopo l'altro; `rdi` va da un quadro al prossimo. Con `jumps` si salta da un ciclo che
    /// sta attorno.
    fn vectors(&mut self, p: &Piece, jumps: Option<bool>, block: u32) {
        let w = self.lanes as u32;
        let (full, rest) = (block / w, block % w);
        let many = block > w;
        if p.ops.iter().any(|(o, _)| wets(o)) {
            self.a.store_i(M(RBP, WET), 1);
        }
        self.bring(&p.load[0]);
        (self.outside, self.quits) = (false, false);
        for some in [false, true] {
            if if some { rest } else { full } == 0 {
                continue;
            }
            let top = self.a.here();
            self.bring(&p.load[1]);
            if some {
                let on = self.table(core::array::from_fn(|i| if (i as u32) < rest { !0 } else { 0 }));
                self.a.mov(EXEC, on);
                self.masked = true;
            }
            if let Some(deep) = jumps {
                if deep && !self.masked {
                    let on = self.konst(!0);
                    self.a.mov(EXEC, on);
                    self.masked = true;
                }
                let l = self.enter(true, true);
                self.open[l].around = true;
                if self.masked {
                    self.a.save(self.mask(l, 2), EXEC);
                }
            }
            self.budget(&p.ops);
            self.part(&p.ops);
            if let Some(o) = self.open.pop_if(|o| o.around) {
                self.a.place(o.to[1]);
            }
            self.masked = false;
            if many && !some {
                self.a.bytes(&[0x48, 0x81, 0xc7]); // add rdi, il quadro di un vettore
                self.a.bytes(&self.own.to_le_bytes());
                self.a.int(true, &[0x3b], RDI, M(RBP, FINISH));
                self.a.jcc(JB, top);
            }
        }
        if many {
            self.a.load64(RDI, M(RBP, START));
        }
        self.outside = true;
        if self.quits {
            let stay = self.a.label();
            self.a.alu_i(7, M(RBP, QUIT), 0);
            self.a.jcc(JE, stay);
            self.a.store_i(M(RBP, QUIT), 0);
            if let Some(o) = self.open.iter().rfind(|o| o.is_loop) {
                self.a.jmp(o.to[2]);
            }
            self.a.place(stay);
        }
    }
    fn budget(&mut self, ops: &Ops) {
        if ops.iter().any(|o| o.0 == Op::Loop) {
            self.a.store_i(M(RBP, LOOPS), BUDGET);
        }
    }

    /// Un pezzo che fa un vettore solo, dei programmi a righe; `then` lo segue, coi valori ancora al loro posto.
    fn lane(&mut self, plan: &Plan, k: usize, then: impl FnOnce(&mut Self)) {
        let p = &plan.pieces[k];
        self.now = k;
        self.sit(p);
        self.bring(&p.load[0]);
        self.bring(&p.load[1]);
        self.budget(&p.ops);
        self.part(&p.ops);
        then(self);
        self.rise(p);
    }

    /// Il codice intero: `fn(quadro) -> 1 se un ciclo ha passato il limite`.
    fn write(&mut self, plan: &Plan, block: u32) {
        self.a.bytes(&[0x53, 0x55, 0x48, 0x89, 0xfd]); // push rbx; push rbp; mov rbp, rdi
        self.a.lea(RBX, self.consts);
        let turn = &plan.pieces[plan.launch..];
        if self.by_block {
            self.outside = true;
            self.a.load64(RDI, M(RBP, START));
        }
        (0..plan.launch).for_each(|k| self.piece(plan, k, block));
        let top = self.a.here();
        if self.by_block {
            let all = || turn.iter().flat_map(|p| &p.ops).map(|o| &o.0);
            if all().any(wets) {
                // La memoria del blocco comincia da zero.
                let clean = self.a.label();
                self.a.alu_i(7, M(RBP, WET), 0);
                self.a.jcc(JE, clean);
                self.a.store_i(M(RBP, WET), 0);
                self.a.load64(RCX, M(RBP, TABLE + 16 * BUFS as i32));
                self.a.load32(RAX, M(RBP, TABLE + 16 * BUFS as i32 + 8));
                self.a.alu_i(0, Rm::X(RAX), 4 * self.lanes as i32 - 1);
                self.a.alu_i(4, Rm::X(RAX), -4 * self.lanes as i32);
                self.a.jcc(JE, clean);
                self.a.bin(PXOR, T1, T1, Rm::X(T1));
                let again = self.a.here();
                self.a.alu_i(5, Rm::X(RAX), 4 * self.lanes as i32);
                self.a.un(MOVUPS_ST, T1, I(RCX, RAX));
                self.a.jcc(JNE, again);
                self.a.place(clean);
            }
            if turn.iter().any(|p| p.kind == Kind::Fork && p.ops[0].0 == Op::Loop) {
                self.a.store_i(M(RBP, ROUNDS), BUDGET);
            }
            (plan.launch..plan.pieces.len()).for_each(|k| self.piece(plan, k, block));
            for (s, at, by) in [(Sys::Gid, GID, block), (Sys::Group, GROUP, 1)] {
                if all().any(|o| matches!(o, Op::Sys(_, k) if *k == s)) {
                    let by = self.konst(by);
                    self.step(at, by);
                }
            }
            self.a.alu_i(5, M(RBP, LEFT), 1);
            self.a.jcc(JNE, top);
        } else if let Some(v) = plan.hinge {
            let (w, k) = (self.lanes as i32, plan.launch);
            let [other, same, next, end] = [(); 4].map(|_| self.a.label());
            self.lane(plan, k, |g| {
                g.first(v, RAX);
                let v = g.rm(v);
                g.a.splat(T1, v);
                g.a.bin(PCMPEQD, T1, T1, v);
                g.a.un(MOVMSKPS, RCX, Rm::X(T1));
                g.a.alu_i(7, Rm::X(RCX), (1 << w) - 1);
                g.a.jcc(JNE, other);
                g.a.bytes(&[0x48, 0x0f, 0xba, 0xe8, 32]); // bts rax, 32
                g.a.int(true, &[0x3b], RAX, M(RBP, LAST));
                g.a.jcc(JE, same);
                g.a.int(true, &[0x89], RAX, M(RBP, LAST));
            });
            self.piece(plan, k + 1, block);
            self.a.place(same);
            self.lane(plan, k + 2, |_| {});
            self.a.place(next);
            let by = self.konst(w as u32);
            self.step(GID, by);
            self.a.alu_i(5, M(RBP, LEFT), w);
            self.a.jcc(JNE, top);
            self.a.jmp(end);
            self.a.place(other);
            self.lane(plan, k + 3, |_| {});
            self.a.jmp(next);
            self.a.place(end);
        } else if let [_, each] = turn {
            let (w, now) = (self.lanes as i32, |g: &mut Self, k: i32| g.a.alu_i(7, M(RBP, NOW), k));
            if plan.row.is_none() {
                self.a.load32(RAX, M(RBP, LEFT));
                self.a.store32(M(RBP, NOW), RAX);
                self.a.store_i(M(RBP, LEFT), 0);
            }
            self.piece(plan, plan.launch, block);
            self.now = plan.launch + 1;
            self.sit(each);
            self.bring(&each.load[0]);
            let [rest, next] = [(); 2].map(|_| self.a.label());
            now(self, w);
            self.a.jcc(JB, rest);
            let again = self.a.here();
            self.budget(&each.ops);
            self.part(&each.ops);
            let k = self.konst(w as u32);
            self.step(GID, k);
            self.a.alu_i(5, M(RBP, NOW), w);
            now(self, w);
            self.a.jcc(JAE, again);
            self.a.place(rest);
            now(self, 0);
            self.a.jcc(JE, next);
            self.tail();
            self.budget(&each.ops);
            self.part(&each.ops);
            self.masked = false;
            self.a.splat(T2, M(RBP, NOW));
            self.step(GID, Rm::X(T2));
            self.a.place(next);
            self.rise(each);
            self.a.alu_i(7, M(RBP, LEFT), 0);
            self.a.jcc(JNE, top);
        }
        self.a.bytes(&[0x31, 0xc0]); // xor eax, eax
        let out = self.a.here();
        if self.a.avx() {
            self.a.bytes(&[0xc5, 0xf8, 0x77]); // vzeroupper
        }
        self.a.bytes(&[0x5d, 0x5b, 0xc3]); // pop rbp; pop rbx; ret
        self.a.place(self.stop);
        self.a.bytes(&[0xb8, 1, 0, 0, 0]); // mov eax, 1
        self.a.jmp(out);
        self.tails(plan);
        // Le costanti, in fondo e allineate.
        self.a.code.resize(self.a.code.len().next_multiple_of(32), 0xcc);
        self.a.place(self.consts);
        for v in core::mem::take(&mut self.pool) {
            v[..self.lanes].iter().for_each(|w| self.a.bytes(&w.to_le_bytes()));
        }
    }

    /// Salta a `odd` se un indirizzo di `T1` è fuori dal buffer o dispari; se no in `T2` sono tutti accesi, e in `T0` gli indirizzi meno
    /// 2^31.
    fn inside(&mut self, entry: i32, even: bool, odd: Label) {
        let (sign, three, none) = (self.konst(SIGN), self.konst(3), self.konst(0));
        self.a.splat(T2, M(RBP, entry + 8));
        self.a.bin(PXOR, T2, T2, sign);
        self.a.bin(PXOR, T0, T1, sign);
        self.a.bin(PCMPGTD, T2, T2, Rm::X(T0));
        self.all(T2, odd);
        if !even {
            self.a.bin(PAND, T2, T1, three);
            self.a.bin(PCMPEQD, T2, T2, none);
            self.all(T2, odd);
        }
    }
    /// Salta a `to` se qualche filo di `t` è spento.
    fn all(&mut self, t: X, to: Label) {
        self.a.un(MOVMSKPS, RAX, Rm::X(t));
        self.a.alu_i(7, Rm::X(RAX), (1 << self.lanes) - 1);
        self.a.jcc(JNE, to);
    }

    /// Un accesso per filo: controlla indirizzo e buffer, poi `op` sulla parola. Le letture, da `T1` a `T1`, controllano gli
    /// indirizzi tutti insieme, e un filo per volta solo se qualcuno è fuori posto.
    fn sub(&mut self, op: Op, even: bool, masked: bool) {
        let entry = TABLE + 16 * op.mem().map_or(0, index);
        let load = matches!(op, Op::Load(..));
        if load && self.a.level == Level::Gather {
            let odd = self.a.label();
            self.inside(entry, even, odd);
            // L'indice ha il segno: quello di `inside` è 2^31 di meno.
            self.a.load64(RSI, M(RBP, entry));
            self.a.bytes(&[0x48, 0x81, 0xee, 0, 0, 0, 0x80]); // sub rsi, -2^31
            self.a.bin(PXOR, T1, T1, Rm::X(T1));
            if masked {
                self.a.mov(T2, Rm::X(EXEC));
            }
            self.a.bin(VPGATHERDD, T1, T2, I(RSI, T0));
            self.a.bytes(&[0xc3]);
            self.a.place(odd);
            self.a.save(M(RBP, ADDR), T1);
        } else if load {
            let (odd, many) = (self.a.label(), self.a.label());
            self.a.save(M(RBP, ADDR), T1);
            // Spesso l'indirizzo è uno solo: pixel vicini dello stesso triangolo.
            self.a.splat(T2, Rm::X(T1));
            self.a.bin(PCMPEQD, T2, T2, Rm::X(T1));
            self.all(T2, many);
            self.a.word(MOVD_ST, T1, Rm::X(RCX));
            self.a.bytes(&[0xf6, 0xc1, 3]); // test cl, 3
            self.a.jcc(JNE, odd);
            self.a.int(false, &[0x3b], RCX, M(RBP, entry + 8));
            self.a.jcc(JAE, odd);
            self.a.load64(RSI, M(RBP, entry));
            self.a.splat(T1, I(RSI, RCX));
            self.a.bytes(&[0xc3]);
            self.a.place(many);
            self.inside(entry, even, odd);
            self.a.load64(RSI, M(RBP, entry));
            for i in 0..self.lanes {
                self.a.load32(RCX, M(RBP, ADDR + 4 * i as i32));
                self.a.insert(if i < 4 { T1 } else { T2 }, I(RSI, RCX), i as u8 & 3);
            }
            if self.lanes > 4 {
                self.a.bin_i(VINSERTI128, T1, T1, Rm::X(T2), 1);
            }
            self.a.bytes(&[0xc3]);
            self.a.place(odd);
        }
        // Uno per volta, solo i fili accesi: quelli che restano sono in r8d.
        let (a, lanes) = (&mut self.a, self.lanes);
        let (store, shared) = (matches!(op, Op::Store(..)), op.mem() == Some(Mem::Group));
        let (fault, done) = (a.label(), a.label());
        if masked {
            a.un(MOVMSKPS, 8, Rm::X(EXEC));
        } else {
            a.bytes(&[0x41, 0xb8, 0xff >> 8 - lanes, 0, 0, 0]); // mov r8d, tutti
        }
        let top = a.here();
        a.bytes(&[0x41, 0x0f, 0xbc, 0xd0]); // bsf edx, r8d
        a.jcc(JE, done);
        a.bytes(&[0x41, 0x0f, 0xb3, 0xd0]); // btr r8d, edx
        a.load32(RCX, L(ADDR));
        a.bytes(&[0xf6, 0xc1, 3]); // test cl, 3
        a.jcc(JNE, fault);
        a.int(false, &[0x3b], RCX, M(RBP, entry + 8));
        a.jcc(JAE, fault);
        a.load64(RSI, M(RBP, entry));
        a.bytes(&[0x48, 0x01, 0xce]); // add rsi, rcx
        // La memoria del blocco non la tocca nessun altro processore.
        let lock: &[u8] = if shared { &[] } else { &[0xf0] };
        match op {
            Op::Load(..) => a.load32(RAX, M(RSI, 0)),
            Op::Store(..) => {
                a.load32(RCX, L(VAL));
                a.store32(M(RSI, 0), RCX);
            }
            Op::Cas(..) => {
                a.load32(RAX, L(VAL));
                a.load32(RCX, L(RES));
                a.bytes(lock);
                a.int(false, &[0x0f, 0xb1], RCX, M(RSI, 0)); // cmpxchg
            }
            Op::Atom(o, ..) => {
                a.load32(RAX, M(RSI, 0));
                let again = a.here();
                a.bytes(&[0x89, 0xc1]); // mov ecx, eax
                let mut cmov = |c: u8| {
                    a.int(false, &[0x3b], RCX, L(VAL));
                    a.int(false, &[0x0f, 0x40 | c], RCX, L(VAL));
                };
                match o {
                    AtomOp::Min => cmov(7),
                    AtomOp::Max => cmov(2),
                    AtomOp::IMin => cmov(15),
                    AtomOp::IMax => cmov(12),
                    o => a.int(false, &[match o {
                        AtomOp::Add => 0x03,
                        AtomOp::And => 0x23,
                        AtomOp::Or => 0x0b,
                        AtomOp::Xor => 0x33,
                        _ => 0x8b,
                    }], RCX, L(VAL)),
                }
                if shared {
                    a.store32(M(RSI, 0), RCX);
                } else {
                    a.bytes(lock);
                    a.int(false, &[0x0f, 0xb1], RCX, M(RSI, 0));
                    a.jcc(JNE, again);
                }
            }
            _ => {}
        }
        if !store {
            a.store32(L(RES), RAX);
        }
        a.jmp(top);
        a.place(fault);
        a.store_i(M(RBP, FAULT), 1);
        if !store {
            a.store_i(L(RES), 0);
        }
        a.jmp(top);
        a.place(done);
        if load {
            self.a.mov(T1, M(RBP, RES));
        }
        self.a.bytes(&[0xc3]);
    }

    /// In fondo: le strade rare degli accessi in fila e quelli un filo per volta.
    fn tails(&mut self, plan: &Plan) {
        for Rare { op, to: [rare, back], masked, keep, piece, note } in core::mem::take(&mut self.rare) {
            self.sit(&plan.pieces[piece]);
            self.a.place(rare);
            (self.masked, self.keep) = (masked, keep);
            match op {
                Op::Barrier => self.a.store_i(M(RBP, note), 1),
                Op::Load(d, _, at) => {
                    let t = self.out(d);
                    if self.flat(at) {
                        // Uguale per tutti e fuori posto: zero anche ai fili spenti.
                        self.a.store_i(M(RBP, note), 1);
                        self.a.bin(PXOR, t, t, Rm::X(t));
                    } else {
                        self.gather(op, at);
                        self.a.mov(t, Rm::X(T1));
                    }
                }
                _ => self.slow(op),
            }
            self.a.jmp(back);
            self.rise(&plan.pieces[piece]);
        }
        for ((op, even, masked), l) in core::mem::take(&mut self.subs) {
            self.a.place(l);
            self.sub(op, even, masked);
        }
    }
}

/// Scrive nella memoria del blocco.
fn wets(o: &Op) -> bool {
    o.mem() == Some(Mem::Group) && !matches!(o, Op::Load(..))
}

/// Posto nella tabella dei buffer.
fn index(m: Mem) -> i32 {
    match m {
        Mem::Buf(b) => b as i32,
        Mem::Group => BUFS as i32,
    }
}

impl Native {
    pub fn new(p: Code<'_>, level: Level) -> Result<Native, Error> {
        let by_block = p.group() > 0 || p.ops().contains(&Op::Barrier);
        let ops = opt::simplify(p, Target { flat: !by_block, ..target(level) })?;
        let code = Code { ops: &ops, regs: opt::writes(&ops).len() as u32, ..p };
        let plan = if by_block { pieces::blocks(code) } else { pieces::rows(code) };
        let all: Vec<Op> = plan.pieces.iter().flat_map(|p| &p.ops).map(|o| o.0).collect();
        let mut writes = opt::writes(&all);
        writes.resize(plan.home.len(), 0);
        let mut truth = vec![false; writes.len()];
        for op in &all {
            let Some(d) = op.dst().map(|d| d.0 as usize).filter(|d| writes[*d] == 1) else { continue };
            let t = |r: R| truth[r.0 as usize];
            truth[d] = match *op {
                Op::Const(_, v) => v == 0 || v == !0,
                Op::Un(U::Not, _, a) => t(a),
                Op::Bin(B::And | B::Or | B::Xor, _, a, b) => t(a) && t(b),
                Op::Bin(B::Eq | B::Ne | B::Lt | B::Ge | B::ILt | B::IGe | B::FEq | B::FNe | B::FLt | B::FGe, ..) => true,
                Op::Tri(T::Sel, _, _, a, b) => t(a) && t(b),
                _ => false,
            };
        }
        let mut a = Asm::new(level);
        let [stop, consts] = [(); 2].map(|_| a.label());
        let (marks, own) = (SLOTS + 32 * plan.slots as i32, OWN as usize / 32 + plan.own as usize);
        let mut g = Gen {
            a,
            place: plan.home.iter().map(|p| p.unwrap_or(Place::Konst(0))).collect(),
            home: &plan.home,
            shapes: &plan.shapes,
            row: plan.row,
            early: &plan.early,
            marks,
            // Col perno il programma c'è due volte.
            keeps: plan.shapes.fork.chunks(ops.len().max(1)).zip(plan.shapes.quit.chunks(ops.len().max(1))).flat_map(|(f, q)| shape::keeps(&ops, f, q)).collect(),
            keep: false,
            truth,
            pool: Vec::new(),
            lanes: level.lanes(),
            own: 32 * own as i32,
            masked: false,
            open: Vec::new(),
            by_block,
            outside: false,
            quits: false,
            consts,
            subs: Vec::new(),
            now: 0,
            rare: Vec::new(),
            stop,
        };
        g.write(&plan, p.block());
        let size = (marks as usize + 4 * plan.marks as usize).div_ceil(32);
        Ok(Native { code: g.a.finish(), level, block: p.block(), group: p.group(), by_block, size, own })
    }

    /// Esegue i fili `first .. first + threads`, arrotondati per eccesso al blocco, come
    /// `cpu::range`; un indirizzo fuori posto non ferma gli altri fili.
    ///
    /// # Safety
    /// `at` è una copia eseguibile di `code` allineata a 64 byte, e il processore ha ciò che serve
    /// al livello scelto.
    pub unsafe fn range(&self, at: *const u8, params: &[u32], bufs: &[&[AtomicU32]], first: u32, threads: u32) -> Result<(), Error> {
        // SAFETY: lo promette chi chiama; il codice tocca solo il quadro e i buffer, coi loro limiti.
        let entry: extern "sysv64" fn(*mut V) -> u32 = unsafe { core::mem::transmute(at) };
        let lanes = self.level.lanes() as u32;
        let blocks = threads.div_ceil(self.block);
        if blocks == 0 {
            return Ok(());
        }
        // La memoria del blocco, a vettori interi per chi la azzera.
        let group: Vec<AtomicU32> = (0..self.group.next_multiple_of(lanes)).map(|_| AtomicU32::new(0)).collect();
        // Il quadro del lancio, poi quelli dei vettori di un blocco.
        let vectors = if self.by_block { self.block.div_ceil(lanes) as usize } else { 0 };
        let mut frame = vec![V([0; 8]); self.size + vectors * self.own];
        let start = frame.as_ptr() as usize + 32 * self.size;
        let mut set = |at: i32, v: u32| frame[at as usize / 32].0[at as usize / 4 % 8] = v;
        // `blocks × block` può passare 2^32 di poco: si fa un lancio alla volta.
        set(LEFT, if self.by_block { blocks } else { blocks * self.block });
        let [start, finish] = [start, start + 32 * self.own * (self.block / lanes) as usize].map(|v| if self.by_block { v } else { 0 });
        for (at, v) in [(START, start), (FINISH, finish)] {
            set(at, v as u32);
            set(at + 4, (v as u64 >> 32) as u32);
        }
        for (b, k) in bufs.iter().copied().take(BUFS).zip(0..).chain([(&group[..self.group as usize], BUFS as i32)]) {
            let len = (4 * b.len() as u64).min(!3u32 as u64) as u32;
            let at = b.as_ptr() as u64;
            for (v, i) in [at as u32, (at >> 32) as u32, len, len.saturating_sub(4 * lanes - 1)].into_iter().zip(0..) {
                set(TABLE + 16 * k + 4 * i, v);
            }
        }
        params.iter().take(PARAMS).zip(0..).for_each(|(v, i)| set(PRM + 4 * i, *v));
        for i in 0..8 {
            set(GID + 4 * i, first.wrapping_add(if self.by_block { 0 } else { i as u32 }));
            set(GROUP + 4 * i, first / self.block);
        }
        for (f, v) in frame[self.size..].chunks_exact_mut(self.own).zip(0..) {
            f[LID as usize] = V(core::array::from_fn(|i| v * lanes + i as u32));
        }
        let over = entry(frame.as_mut_ptr());
        match (over, frame[0].0[FAULT as usize / 4]) {
            (0, 0) => Ok(()),
            (0, _) => Err(Error::OutOfBounds),
            _ => Err(Error::Budget),
        }
    }
}

/// Dove vivono i programmi compilati e i core su cui corrono: li dà il sistema.
///
/// # Safety
/// `code` dà una copia esatta, allineata a 64 byte ed eseguibile, che resta com'è fino a `uncode`.
pub unsafe trait Casa: Sync {
    /// Mette le istruzioni in pagine che si eseguono e non si scrivono. `None` se non ci stanno.
    fn code(&self, code: &[u8]) -> Option<*const u8>;
    /// Riprende le pagine date da `code`: nessuno le sta eseguendo.
    fn uncode(&self, at: *const u8);
    /// Chiama `f(0)` … `f(n - 1)` sui core liberi, e torna quando sono finite tutte.
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync));
}

/// Un programma pronto a correre su tutti i core.
pub struct Prog {
    native: Native,
    at: usize,
    casa: &'static dyn Casa,
}

impl Prog {
    /// `None` se il programma non si compila o non ci sta.
    pub fn new(code: Code<'_>, casa: &'static dyn Casa) -> Option<Prog> {
        let native = Native::new(code, Level::here()).ok()?;
        let at = casa.code(&native.code)? as usize;
        Some(Prog { native, at, casa })
    }

    /// Come `cpu::range`, a tratti di almeno 4096 fili: sotto conta di più svegliare i core.
    pub fn run(&self, params: &[u32], bufs: &[&[AtomicU32]], first: u32, threads: u32) -> Result<(), Error> {
        let step = (threads / 64).max(4096).next_multiple_of(self.native.block);
        let bad = AtomicU32::new(0);
        self.casa.each(threads.div_ceil(step) as usize, &|i| {
            let at = i as u32 * step;
            // SAFETY: il codice di `new`, nella sua casa fino a `drop`; il livello è di questa macchina.
            match unsafe { self.native.range(self.at as *const u8, params, bufs, first.wrapping_add(at), step.min(threads - at)) } {
                Ok(()) => {}
                Err(Error::Budget) => bad.store(2, Relaxed),
                Err(_) => _ = bad.fetch_max(1, Relaxed),
            }
        });
        match bad.load(Relaxed) {
            0 => Ok(()),
            1 => Err(Error::OutOfBounds),
            _ => Err(Error::Budget),
        }
    }
}

impl Drop for Prog {
    fn drop(&mut self) {
        self.casa.uncode(self.at as *const u8);
    }
}
