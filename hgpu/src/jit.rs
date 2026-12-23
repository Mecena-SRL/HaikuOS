//! Compilatore della lingua per il processore: per chi non ha una GPU riconosciuta, e per i lavori
//! che conviene fare lì. Il programma ottimizzato (`opt`) diventa istruzioni vere che fanno 4 fili
//! per volta (SSE) o 8 (AVX2); gli stessi bit dell'interprete, su più core a tratti (`run`).
//!
//! - **Righe.** Un programma che divide il numero del filo per una larghezza (`y = filo / w`) si
//!   percorre a righe: tutto ciò che dipende solo da `y` si conta una volta per riga, ciò che
//!   dipende solo dai parametri una volta per lancio (`plan`).
//! - **Rami.** Se tutti i fili scelgono insieme (`shape`) è un salto; altrimenti `EXEC` dice quali
//!   fili sono accesi e si scrivono solo le variabili di quelli.
//! - **Memoria.** Indirizzi in fila o uguali: un accesso solo, con un controllo. Gli altri, uno per
//!   filo. Fuori dal buffer si legge zero, non si scrive, e il lancio dà `OutOfBounds`.
//! - **Barriere.** Ogni gruppo di fili si ferma, salva i registri e lascia andare il prossimo.

use crate::opt::{self, Target};
use crate::shape::{self, Near, Same, Shape, Shapes};
use crate::x86::{Rm::{I, L, M}, *};
use crate::{AtomOp, BinOp as B, Code, Error, Mem, Op, Sys, TriOp as T, UnOp as U, BUFS, DEPTH, PARAMS, R};
use alloc::{vec, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub use crate::x86::Level;

/// Giri di ciclo per gruppo di fili: un ciclo senza uscita non blocca il sistema.
const BUDGET: i32 = 1 << 24;

// Quadro del lancio (`rdi`): parole, tabella dei buffer (la memoria del blocco è l'ultimo),
// parametri, poi vettori da 32 byte.
const LEFT: i32 = 0; // fili ancora da fare
const NOW: i32 = 4; // fili rimasti in questa riga
const FAULT: i32 = 8;
const LOOPS: i32 = 12;
const STAGE: i32 = 16; // barriera da cui riprendere
const TABLE: i32 = 32; // indirizzo, byte, limite per un vettore intero
const PRM: i32 = TABLE + 16 * (BUFS as i32 + 1);
const VECS: i32 = (PRM + 4 * PARAMS as i32 + 31) & !31;
const GID: i32 = VECS;
const LID: i32 = VECS + 32;
const GROUP: i32 = VECS + 64;
/// Passaggio di valori a chi lavora un filo per volta: indirizzi, fili accesi, valori, risultati.
const ADDR: i32 = VECS + 96;
const MASK: i32 = VECS + 128;
const VAL: i32 = VECS + 160;
const RES: i32 = VECS + 192;
const SLOTS: i32 = VECS + 224;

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
    /// Un gruppo di fili di un blocco per chiamata, non l'intero lancio.
    by_block: bool,
    /// Ha barriere.
    stops: bool,
    /// Pezzi da 32 byte del quadro.
    size: usize,
}

/// Operazioni in ordine di esecuzione: quelle di tutto il lancio, della riga, del gruppo di fili.
struct Plan {
    parts: [Vec<(Op, usize)>; 3],
    /// Nella parte della riga, il posto della divisione che la sceglie.
    row: Option<usize>,
    shapes: Shapes,
}

fn target(level: Level) -> Target {
    let native: fn(&Op) -> bool = match level {
        Level::Sse2 => |o| base(o) && !matches!(o, Op::Un(U::FFloor | U::FCeil | U::FTrunc | U::FRound, ..) | Op::Bin(B::Min | B::Max | B::IMin | B::IMax, ..)),
        _ => base,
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

/// Divide il programma nelle sue tre parti.
fn plan(p: Code<'_>, by_block: bool) -> Plan {
    let ops = p.ops();
    let writes = opt::writes(ops);
    let fixed = |r: R| writes[r.0 as usize] == 1;
    let mut parts = [const { Vec::new() }; 3];
    if by_block {
        parts[2] = ops.iter().copied().zip(0..).collect();
        return Plan { parts, row: None, shapes: shape::of(p, Near::Block) };
    }
    // La riga: numero del filo più qualcosa, diviso per un valore uguale per tutti.
    let s = shape::of(p, Near::Row(None));
    let at = |r: R| s.regs[r.0 as usize];
    let written = |m: Mem| ops.iter().any(|o| o.mem() == Some(m) && !matches!(o, Op::Load(..)));
    // Per ogni registro: 0 si conta per il lancio, 1 per la riga, 2 per ogni gruppo di fili;
    // 3 non si può contare prima del suo posto.
    let mut level = vec![3u8; writes.len()];
    let (mut row, mut depth) = (None, 0);
    for (i, op) in ops.iter().enumerate() {
        depth += matches!(op, Op::If(_) | Op::Loop) as i32 - matches!(op, Op::EndIf | Op::EndLoop) as i32;
        let up = op.src().map(|r| level[r.0 as usize]).max().unwrap_or(0);
        let mut l = match *op {
            Op::Bin(B::Div, d, a, b) if row.is_none() && fixed(d) && up < 3 && at(a).step == 1 && at(a).same == Same::All && at(b).flat() == Same::All => {
                row = Some(i);
                1
            }
            Op::Sys(..) => 2,
            Op::Load(_, m, _) if depth == 0 && !written(m) => up,
            ref o if opt::pure(o) => up,
            _ => 3,
        };
        match op.dst() {
            Some(d) if fixed(d) => level[d.0 as usize] = l,
            _ => l = 3,
        }
        if row != Some(i) {
            parts[l.min(2) as usize].push((*op, i));
        }
    }
    let mut shapes = shape::of(p, Near::Row(row));
    // Per scegliere la riga serve il dividendo del primo filo: una copia di ciò che lo calcola.
    let mut place = None;
    if let Some(i) = row {
        let mut need: Vec<R> = ops[i].src().collect();
        let mut copy: Vec<(Op, usize)> = Vec::new();
        for (k, op) in ops[..i].iter().enumerate().rev() {
            if op.dst().is_some_and(|d| need.contains(&d) && level[d.0 as usize] == 2) {
                need.extend(op.src());
                copy.push((*op, k));
            }
        }
        copy.reverse();
        copy.push((ops[i], i));
        let mut new: Vec<(R, R)> = Vec::new();
        for (op, k) in &mut copy {
            op.map(|r| new.iter().find(|n| n.0 == r).map_or(r, |n| n.1));
            if let Some(d) = op.dst().filter(|_| *k != i) {
                let n = R(shapes.regs.len() as u32);
                shapes.regs.push(shapes.regs[d.0 as usize]);
                new.push((d, n));
                op.set_dst(n);
            }
        }
        place = Some(copy.len() - 1);
        copy.append(&mut parts[1]);
        parts[1] = copy;
    }
    Plan { parts, row: place, shapes }
}

/// Dove sta un valore.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    X(X),
    Slot(i32),
    Konst(u32),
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
    /// Condizione: c'è un altrimenti, e ci siamo dentro.
    has_else: bool,
    other: bool,
    /// Dentro la condizione qualcuno ha lasciato il ciclo che la contiene.
    left: bool,
}

struct Gen<'a> {
    a: Asm,
    place: Vec<Place>,
    shapes: &'a Shapes,
    /// Registri scritti più volte; quelli che sono solo tutto acceso o spento; quelli mai NaN.
    var: Vec<bool>,
    truth: Vec<bool>,
    solid: Vec<bool>,
    pool: Vec<[u32; 8]>,
    lanes: usize,
    masked: bool,
    open: Vec<Open>,
    /// Da qui in poi nel quadro: tre maschere per ogni ramo aperto, poi i registri alle barriere.
    masks: i32,
    consts: Label,
    /// Accessi a indirizzi qualsiasi, scritti in fondo e chiamati; per le letture, se gli indirizzi sono per forza multipli di 4.
    subs: Vec<(Op, bool, Label)>,
    /// Strade rare degli accessi in fila, scritte in fondo: operazione, dove tornare.
    rare: Vec<(Op, Label, Label, bool)>,
    end: Label,
    stop: Label,
    stages: Vec<Label>,
}

const Z: R = R(0);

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
            Place::X(x) => Rm::X(x),
            Place::Slot(s) => M(RDI, s),
            Place::Konst(v) => self.konst(v),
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

    /// Di una variabile cambiano solo i fili accesi. Se vale lo stesso per tutti no: chi la legge guarda il primo filo, anche spento.
    fn blend(&self, d: R) -> bool {
        self.masked && self.var[d.0 as usize] && !self.flat(d)
    }
    /// Dove calcolare il risultato: il registro di `d`, o `T1` se poi va fuso o salvato.
    fn out(&self, d: R) -> X {
        match self.place[d.0 as usize] {
            Place::X(x) if !self.blend(d) => x,
            _ => T1,
        }
    }
    /// Porta in `d` il risultato che sta in `t`.
    fn put(&mut self, d: R, t: X) {
        let blend = self.blend(d);
        match self.place[d.0 as usize] {
            Place::X(x) if blend => self.a.blend(x, x, Rm::X(t), EXEC),
            Place::X(x) => self.a.mov(x, Rm::X(t)),
            Place::Slot(s) => {
                let mut t = t;
                if blend {
                    self.a.mov(T2, M(RDI, s));
                    self.a.blend(T2, T2, Rm::X(t), EXEC);
                    t = T2;
                }
                self.a.save(M(RDI, s), t);
            }
            Place::Konst(_) => {}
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
            self.a.save(M(RDI, VAL), x);
            self.a.save(M(RDI, ADDR), y);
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
            self.a.mov(T1, M(RDI, RES));
            return self.put(d, T1);
        }
        // Due metà in doppia precisione: con 53 bit il quoziente troncato di due interi a 32 bit è
        // esatto. 2^52 + n ha n nei 32 bit bassi, all'andata e al ritorno.
        let hi = self.konst(0x4330_0000);
        let bias = self.table([0, 0x4330_0000, 0, 0x4330_0000, 0, 0x4330_0000, 0, 0x4330_0000]);
        self.a.save(M(RDI, VAL), x);
        self.a.save(M(RDI, ADDR), y);
        for (e, at) in [(UNPCKLPS, RES), (UNPCKHPS, MASK)] {
            let a = &mut self.a;
            a.mov(T2, M(RDI, ADDR));
            a.bin(e, T2, T2, hi);
            a.bin(SUBPD, T2, T2, bias);
            a.save(M(RDI, at), T2);
            a.mov(T2, M(RDI, VAL));
            a.bin(e, T2, T2, hi);
            a.bin(SUBPD, T2, T2, bias);
            a.bin(DIVPD, T2, T2, M(RDI, at));
            a.un_i(ROUNDPD, T2, Rm::X(T2), 3);
            a.bin(ADDPD, T2, T2, bias);
            a.save(M(RDI, at), T2);
        }
        let zero = self.konst(0);
        let a = &mut self.a;
        a.mov(T1, M(RDI, RES));
        a.bin_i(SHUFPS, T1, T1, M(RDI, MASK), 0x88);
        a.mov(T2, M(RDI, ADDR));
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
            self.a.save(M(RDI, VAL), x);
            self.a.save(M(RDI, ADDR), y);
            self.each(|a, _| {
                a.load32(RCX, L(ADDR));
                a.load32(RAX, L(VAL));
                a.bytes(&[0xd3, [0xe0, 0xe8, 0xf8][(n as usize != 6) as usize + (n == 4) as usize]]); // per cl
                a.store32(L(RES), RAX);
            });
            self.a.mov(t, M(RDI, RES));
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
        s.un_i(PSHUFD, T1, x, 0xf5);
        s.un_i(PSHUFD, T0, y, 0xf5);
        s.bin(PMULUDQ, T1, T1, Rm::X(T0));
        s.mov(T2, x);
        s.bin(PMULUDQ, T2, T2, y);
        s.un_i(PSHUFD, T2, Rm::X(T2), 8);
        s.un_i(PSHUFD, T1, Rm::X(T1), 8);
        s.bin(UNPCKLPS, T2, T2, Rm::X(T1));
        self.put(d, T2);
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
        let new = self.rm(new);
        if new == Rm::X(t) || m == t {
            t = T1;
        }
        let old = self.x(old, T1);
        self.a.blend(t, old, new, m);
        self.put(d, t);
    }

    fn min_max(&mut self, e: Enc, d: R, a: R, b: R) {
        if self.solid[b.0 as usize] {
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
        let (x, big) = (self.rm(a), self.konst(TWO31));
        let s = &mut self.a;
        s.un(CVTTPS2DQ, T1, x); // fuori dai limiti dà 1 << 31
        s.mov(T2, big);
        s.bin_i(CMPPS, T2, T2, x, 2);
        s.bin(PXOR, T1, T1, Rm::X(T2)); // troppo grande: il massimo
        s.mov(T2, x);
        s.bin_i(CMPPS, T2, T2, x, 7);
        s.bin(PAND, T1, T1, Rm::X(T2)); // NaN: zero
        self.put(d, T1);
    }

    /// La parola del primo filo in un registro intero.
    fn first(&mut self, r: R, to: u8) {
        match self.place[r.0 as usize] {
            Place::X(x) => self.a.word(MOVD_ST, x, Rm::X(to)),
            Place::Slot(s) => self.a.load32(to, M(RDI, s)),
            Place::Konst(v) => {
                self.a.bytes(&[0xb8 | to]);
                self.a.bytes(&v.to_le_bytes());
            }
        }
    }

    /// La routine di un accesso: una per tutti quelli uguali.
    fn routine(&mut self, mut key: Op, even: bool) -> Label {
        key.map(|_| Z);
        if let Some(s) = self.subs.iter().find(|s| (s.0, s.1) == (key, even)) {
            return s.2;
        }
        let l = self.a.label();
        self.subs.push((key, even, l));
        l
    }
    /// Legge a indirizzi qualsiasi: il risultato è in `T1`. I fili spenti leggono la prima parola.
    fn gather(&mut self, op: Op, at: R) {
        let sub = self.routine(op, self.shape(at).zeros > 1);
        let rm = self.rm(at);
        if self.masked {
            self.a.bin(PAND, T1, EXEC, rm);
            self.a.save(M(RDI, MASK), EXEC);
        } else {
            let on = self.konst(!0);
            self.a.mov(T2, on);
            self.a.save(M(RDI, MASK), T2);
            self.a.mov(T1, rm);
        }
        self.a.call(sub);
    }

    /// Chiama l'accesso un filo per volta: indirizzi, fili accesi e valori nel quadro.
    fn slow(&mut self, op: Op) {
        let sub = self.routine(op, false);
        let mut src = op.src();
        let on = if self.masked { Rm::X(EXEC) } else { self.konst(!0) };
        for (at, m) in [(ADDR, src.next().map(|r| self.rm(r))), (VAL, src.next().map(|r| self.rm(r))), (RES, src.next().map(|r| self.rm(r))), (MASK, Some(on))] {
            let Some(m) = m else { continue };
            let x = if let Rm::X(x) = m { x } else {
                self.a.mov(T1, m);
                T1
            };
            self.a.save(M(RDI, at), x);
        }
        self.a.call(sub);
    }

    /// Accesso in fila o uguale per tutti; falso se non lo è.
    fn fast(&mut self, op: Op) -> bool {
        let (Some(m), Some(at)) = (op.mem(), op.src().next()) else { return false };
        let s = self.shape(at);
        let row = s.same != Same::No && s.step == 4;
        let one = self.flat(at);
        let good = match op {
            Op::Load(..) => row || one,
            Op::Store(..) => row && (!self.masked || self.a.avx()),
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
        self.a.int(false, &[0x3b], RAX, M(RDI, entry + if row { 12 } else { 8 }));
        self.a.jcc(JAE, rare);
        self.a.load64(RCX, M(RDI, entry));
        match op {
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
                } else {
                    self.a.splat(t, I(RCX, RAX));
                }
                self.a.place(back);
                self.put(d, t);
            }
            _ => {}
        }
        self.rare.push((op, rare, back, self.masked));
        true
    }

    /// Maschera `k` del ramo `at`, nel quadro. Condizione: chi era acceso, chi è nel «se». Ciclo:
    /// chi era acceso, chi è ancora dentro, chi è ancora in questo giro.
    fn mask(&self, at: usize, k: usize) -> Rm {
        M(RDI, self.masks + 32 * (3 * at + k) as i32)
    }
    /// Condizione uguale per tutti: salta a `to` se è vera (`when`) o falsa.
    fn test(&mut self, c: R, when: bool, to: Label) {
        self.first(c, RAX);
        self.a.bytes(&[0x85, 0xc0]); // test eax, eax
        self.a.jcc(if when { JNE } else { JE }, to);
    }
    /// Apre un ramo e dà il suo posto.
    fn enter(&mut self, varied: bool, is_loop: bool, has_else: bool) -> usize {
        let to = [(); 3].map(|_| self.a.label());
        self.open.push(Open { varied, whole: false, is_loop, was: self.masked, to, has_else, other: false, left: false });
        self.open.len() - 1
    }

    fn begin_if(&mut self, c: R, varied: bool, has_else: bool) {
        let was = self.masked;
        let at = self.enter(varied, false, has_else);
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
        if !o.has_else {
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
        let at = self.enter(varied, true, false);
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
                o.to[(o.has_else && o.other) as usize]
            }
            None => self.open[l].to[1],
        };
        self.a.jump_mask(EXEC, true, to);
    }
    /// Uscita dal ciclo (`quit`) o salto al giro dopo.
    fn leave(&mut self, c: R, quit: bool) {
        let Some(l) = self.open.iter().rposition(|o| o.is_loop) else { return };
        if !self.open[l].varied || quit && self.open[l].whole {
            let to = self.open[l].to[if quit { 2 } else { 1 }];
            return self.test(c, true, to);
        }
        // Chi se ne va, in T1.
        let (m, inv) = self.truth(c, T2);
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
        self.a.alu_i(5, M(RDI, LOOPS), 1);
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

    /// Ferma i fili del gruppo: salva i registri e torna; si riprende da qui.
    fn barrier(&mut self) {
        let home = self.masks + 32 * 3 * DEPTH as i32;
        for x in FREE..=EXEC {
            self.a.save(M(RDI, home + 32 * x as i32), x);
        }
        let l = self.a.label();
        self.stages.push(l);
        self.a.store_i(M(RDI, STAGE), self.stages.len() as i32);
        self.a.jmp(self.end);
        self.a.place(l);
        for x in FREE..=EXEC {
            self.a.mov(x, M(RDI, home + 32 * x as i32));
        }
    }

    fn op(&mut self, op: Op, i: usize, has_else: bool) {
        match op {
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
                self.a.splat(t, M(RDI, PRM + 4 * k as i32));
                self.put(d, t);
            }
            Op::Sys(d, s) => {
                let t = self.out(d);
                self.a.mov(t, M(RDI, match s {
                    Sys::Gid => GID,
                    Sys::Lid => LID,
                    Sys::Group => GROUP,
                }));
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
            Op::Tri(_, d, c, a, b) => self.sel(d, c, a, b),
            Op::Load(d, _, at) => {
                if !self.fast(op) {
                    self.gather(op, at);
                    self.put(d, T1);
                }
            }
            Op::Atom(_, d, ..) | Op::Cas(d, ..) => {
                self.slow(op);
                let t = self.out(d);
                self.a.mov(t, M(RDI, RES));
                self.put(d, t);
            }
            Op::Store(..) => {
                if !self.fast(op) {
                    self.slow(op);
                }
            }
            Op::Barrier => self.barrier(),
            Op::If(c) => self.begin_if(c, self.shapes.fork[i] == Same::No, has_else),
            Op::Else => self.begin_else(),
            Op::EndIf => self.end_if(),
            Op::Loop => self.begin_loop(self.shapes.fork[i] == Same::No, self.shapes.quit[i] != Same::No),
            Op::BreakIf(c) | Op::NextIf(c) => self.leave(c, matches!(op, Op::BreakIf(_))),
            Op::EndLoop => self.end_loop(),
        }
    }

    /// Una parte del programma.
    fn part(&mut self, ops: &[(Op, usize)]) {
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
        self.a.load32(RSI, M(RDI, LEFT));
        self.a.bytes(&[0xff, 0xce, 0x39, 0xf1, 0x0f, 0x47, 0xce, 0xff, 0xc1]); // dec esi; cmp ecx, esi; cmova ecx, esi; inc ecx
        self.a.store32(M(RDI, NOW), RCX);
        self.a.int(false, &[0x29], RCX, M(RDI, LEFT));
        let t = self.out(d);
        self.a.word(MOVD, t, Rm::X(RAX));
        self.a.splat(t, Rm::X(t));
        self.put(d, t);
    }

    /// Accende i primi `NOW` fili.
    fn tail(&mut self) {
        let iota = self.table([0, 1, 2, 3, 4, 5, 6, 7]);
        self.a.splat(EXEC, M(RDI, NOW));
        self.a.bin(PCMPGTD, EXEC, EXEC, iota);
        self.masked = true;
    }

    /// Somma `by` al numero di ogni filo.
    fn step(&mut self, by: Rm) {
        self.a.mov(T1, M(RDI, GID));
        self.a.bin(PADDD, T1, T1, by);
        self.a.save(M(RDI, GID), T1);
    }

    /// Il codice intero: `fn(quadro) -> 1 se un ciclo ha passato il limite`.
    fn write(&mut self, plan: &Plan, by_block: bool) {
        let w = self.lanes as i32;
        let [launch, row, each] = &plan.parts;
        let loops = each.iter().any(|o| o.0 == Op::Loop);
        let budget = |g: &mut Self| if loops { g.a.store_i(M(RDI, LOOPS), BUDGET) };
        let now = |g: &mut Self, k: i32| g.a.alu_i(7, M(RDI, NOW), k);
        self.a.bytes(&[0x53]); // push rbx
        self.a.lea(RBX, self.consts);
        if by_block {
            // Un gruppo di fili, dall'inizio o dalla barriera dove si era fermato.
            let [pick, full, done] = [(); 3].map(|_| self.a.label());
            self.a.jmp(pick);
            let some = self.a.here();
            self.tail();
            self.part(each);
            self.masked = false;
            self.a.jmp(done);
            self.a.place(full);
            self.part(each);
            self.a.place(done);
            self.a.store_i(M(RDI, STAGE), 0);
            self.a.jmp(self.end);
            self.a.place(pick);
            for (k, l) in (1..).zip(core::mem::take(&mut self.stages)) {
                self.a.alu_i(7, M(RDI, STAGE), k);
                self.a.jcc(JE, l);
            }
            now(self, w);
            self.a.jcc(JB, some);
            self.a.jmp(full);
        } else {
            self.part(launch);
            let top = self.a.here();
            if let Some(k) = plan.row {
                self.part(&row[..k]);
                if let Op::Bin(_, d, a, b) = row[k].0 {
                    self.row(d, a, b);
                }
                self.part(&row[k + 1..]);
            } else {
                self.a.load32(RAX, M(RDI, LEFT));
                self.a.store32(M(RDI, NOW), RAX);
                self.a.store_i(M(RDI, LEFT), 0);
            }
            let [rest, next] = [(); 2].map(|_| self.a.label());
            now(self, w);
            self.a.jcc(JB, rest);
            let again = self.a.here();
            budget(self);
            self.part(each);
            let k = self.konst(w as u32);
            self.step(k);
            self.a.alu_i(5, M(RDI, NOW), w);
            now(self, w);
            self.a.jcc(JAE, again);
            self.a.place(rest);
            now(self, 0);
            self.a.jcc(JE, next);
            self.tail();
            budget(self);
            self.part(each);
            self.masked = false;
            self.a.splat(T2, M(RDI, NOW));
            self.step(Rm::X(T2));
            self.a.place(next);
            self.a.alu_i(7, M(RDI, LEFT), 0);
            self.a.jcc(JNE, top);
        }
        self.a.place(self.end);
        self.a.bytes(&[0x31, 0xc0]); // xor eax, eax
        let out = self.a.here();
        if self.a.avx() {
            self.a.bytes(&[0xc5, 0xf8, 0x77]); // vzeroupper
        }
        self.a.bytes(&[0x5b, 0xc3]); // pop rbx; ret
        self.a.place(self.stop);
        self.a.bytes(&[0xb8, 1, 0, 0, 0]); // mov eax, 1
        self.a.jmp(out);
        self.tails();
        // Le costanti, in fondo e allineate.
        self.a.code.resize(self.a.code.len().next_multiple_of(32), 0xcc);
        self.a.place(self.consts);
        for v in core::mem::take(&mut self.pool) {
            v[..self.lanes].iter().for_each(|w| self.a.bytes(&w.to_le_bytes()));
        }
    }

    /// Un accesso per filo: controlla indirizzo e buffer, poi `op` sulla parola. Le letture, da `T1` a `T1`, controllano gli
    /// indirizzi tutti insieme, e un filo per volta solo se qualcuno è fuori posto.
    fn sub(&mut self, op: Op, even: bool) {
        let entry = TABLE + 16 * op.mem().map_or(0, index);
        let load = matches!(op, Op::Load(..));
        if load {
            let (odd, many, all) = (self.a.label(), self.a.label(), (1 << self.lanes) - 1);
            self.a.save(M(RDI, ADDR), T1);
            // Spesso l'indirizzo è uno solo: pixel vicini dello stesso triangolo.
            self.a.splat(T2, Rm::X(T1));
            self.a.bin(PCMPEQD, T2, T2, Rm::X(T1));
            self.a.un(MOVMSKPS, RAX, Rm::X(T2));
            self.a.alu_i(7, Rm::X(RAX), all);
            self.a.jcc(JNE, many);
            self.a.word(MOVD_ST, T1, Rm::X(RCX));
            self.a.bytes(&[0xf6, 0xc1, 3]); // test cl, 3
            self.a.jcc(JNE, odd);
            self.a.int(false, &[0x3b], RCX, M(RDI, entry + 8));
            self.a.jcc(JAE, odd);
            self.a.load64(RSI, M(RDI, entry));
            self.a.splat(T1, I(RSI, RCX));
            self.a.bytes(&[0xc3]);
            self.a.place(many);
            let sign = self.konst(SIGN);
            self.a.splat(T2, M(RDI, entry + 8));
            self.a.bin(PXOR, T2, T2, sign);
            self.a.bin(PXOR, T0, T1, sign);
            self.a.bin(PCMPGTD, T2, T2, Rm::X(T0));
            if !even {
                let (three, none) = (self.konst(3), self.konst(0));
                self.a.bin(PAND, T1, T1, three);
                self.a.bin(PCMPEQD, T1, T1, none);
                self.a.bin(PAND, T2, T2, Rm::X(T1));
            }
            self.a.un(MOVMSKPS, RAX, Rm::X(T2));
            self.a.alu_i(7, Rm::X(RAX), all);
            self.a.jcc(JNE, odd);
            self.a.load64(RSI, M(RDI, entry));
            for i in 0..self.lanes {
                self.a.load32(RCX, M(RDI, ADDR + 4 * i as i32));
                self.a.insert(if i < 4 { T1 } else { T2 }, I(RSI, RCX), i as u8 & 3);
            }
            if self.lanes > 4 {
                self.a.bin_i(VINSERTI128, T1, T1, Rm::X(T2), 1);
            }
            self.a.bytes(&[0xc3]);
            self.a.place(odd);
        }
        self.each(|a, next| {
            let (off, fault) = (a.label(), a.label());
            a.alu_i(7, L(MASK), 0);
            a.jcc(JE, off);
            a.load32(RCX, L(ADDR));
            a.bytes(&[0xf6, 0xc1, 3]); // test cl, 3
            a.jcc(JNE, fault);
            a.int(false, &[0x3b], RCX, M(RDI, entry + 8));
            a.jcc(JAE, fault);
            a.load64(RSI, M(RDI, entry));
            a.bytes(&[0x48, 0x01, 0xce]); // add rsi, rcx
            match op {
                Op::Load(..) => a.load32(RAX, M(RSI, 0)),
                Op::Store(..) => {
                    a.load32(RCX, L(VAL));
                    a.store32(M(RSI, 0), RCX);
                }
                Op::Cas(..) => {
                    a.load32(RAX, L(VAL));
                    a.load32(RCX, L(RES));
                    a.bytes(&[0xf0]);
                    a.int(false, &[0x0f, 0xb1], RCX, M(RSI, 0)); // lock cmpxchg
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
                    a.bytes(&[0xf0]);
                    a.int(false, &[0x0f, 0xb1], RCX, M(RSI, 0));
                    a.jcc(JNE, again);
                }
                _ => {}
            }
            a.store32(L(RES), RAX);
            a.jmp(next);
            a.place(fault);
            a.store_i(M(RDI, FAULT), 1);
            a.place(off);
            a.store_i(L(RES), 0);
        });
        if load {
            self.a.mov(T1, M(RDI, RES));
        }
        self.a.bytes(&[0xc3]);
    }

    /// In fondo: le strade rare degli accessi in fila e quelli un filo per volta.
    fn tails(&mut self) {
        for (op, rare, back, masked) in core::mem::take(&mut self.rare) {
            self.a.place(rare);
            self.masked = masked;
            if let Op::Load(d, _, at) = op {
                let t = self.out(d);
                if self.flat(at) {
                    // Uguale per tutti e fuori posto: zero anche ai fili spenti.
                    self.a.store_i(M(RDI, FAULT), 1);
                    let z = self.konst(0);
                    self.a.mov(t, z);
                } else {
                    self.gather(op, at);
                    self.a.mov(t, Rm::X(T1));
                }
            } else {
                self.slow(op);
            }
            self.a.jmp(back);
        }
        for (op, even, l) in core::mem::take(&mut self.subs) {
            self.a.place(l);
            self.sub(op, even);
        }
    }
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
        let regs = opt::writes(&ops).len();
        let plan = plan(Code { ops: &ops, regs: regs as u32, ..p }, by_block);
        // I registri si scelgono sul programma come verrà eseguito: riga e gruppi di fili sono cicli.
        let [a, b, c] = &plan.parts;
        let of = |p: &Vec<(Op, usize)>| p.iter().map(|o| o.0).collect::<Vec<_>>();
        let all = [of(a), vec![Op::Loop], of(b), vec![Op::Loop], of(c), vec![Op::EndLoop, Op::EndLoop]].concat();
        let given = opt::assign(&all, opt::consts);
        let writes = opt::writes(&all);
        // I più usati, contando di più quelli nei cicli, stanno nei registri; gli altri nel quadro.
        let mut weight = vec![(0u64, 0u32); given.temps as usize];
        weight.iter_mut().zip(0..).for_each(|(w, i)| w.1 = i);
        let mut depth = 0;
        for op in &all {
            depth += matches!(op, Op::Loop) as u32;
            depth -= matches!(op, Op::EndLoop) as u32;
            for r in op.src().chain(op.dst()).map(|r| given.real[r.0 as usize]).filter(|r| *r < given.temps) {
                weight[r as usize].0 += 1 << (3 * depth.min(12));
            }
        }
        weight.sort_unstable_by(|a, b| b.cmp(a));
        let mut home = vec![Place::Konst(0); given.temps as usize];
        let kept = (EXEC - FREE) as usize;
        for (k, (_, r)) in weight.iter().enumerate() {
            home[*r as usize] = if k < kept { Place::X(FREE + k as u8) } else { Place::Slot(SLOTS + 32 * (k - kept) as i32) };
        }
        let spilled = weight.len().saturating_sub(kept);
        let mut place: Vec<Place> = given.real.iter().map(|&r| home.get(r as usize).copied().unwrap_or(Place::Konst(0))).collect();
        let (mut truth, mut solid) = (vec![false; writes.len()], vec![false; writes.len()]);
        for op in &all {
            let Some(d) = op.dst().map(|d| d.0 as usize).filter(|d| writes[*d] == 1) else { continue };
            let t = |r: R| truth[r.0 as usize];
            let s = |r: R| solid[r.0 as usize];
            let (tr, so) = match *op {
                Op::Const(_, v) => {
                    if given.real[d] >= given.temps {
                        place[d] = Place::Konst(v);
                    }
                    (v == 0 || v == !0, !f32::from_bits(v).is_nan())
                }
                Op::Un(U::Not, _, a) => (t(a), false),
                Op::Un(U::IToF, ..) => (false, true),
                Op::Bin(B::And | B::Or | B::Xor, _, a, b) => (t(a) && t(b), false),
                Op::Bin(B::Eq | B::Ne | B::Lt | B::Ge | B::ILt | B::IGe | B::FEq | B::FNe | B::FLt | B::FGe, ..) => (true, false),
                Op::Bin(B::FMin | B::FMax, _, a, b) => (false, s(a) || s(b)),
                Op::Tri(T::Sel, _, _, a, b) => (t(a) && t(b), s(a) && s(b)),
                _ => (false, false),
            };
            (truth[d], solid[d]) = (tr, so);
        }
        let lanes = if level == Level::Avx2 { 8 } else { 4 };
        let mut a = Asm::new(level);
        let [end, stop, consts] = [(); 3].map(|_| a.label());
        let masks = SLOTS + 32 * spilled as i32;
        let mut g = Gen {
            a,
            place,
            shapes: &plan.shapes,
            var: writes.iter().map(|w| *w > 1).collect(),
            truth,
            solid,
            pool: Vec::new(),
            lanes,
            masked: false,
            open: Vec::new(),
            masks,
            consts,
            subs: Vec::new(),
            rare: Vec::new(),
            end,
            stop,
            stages: Vec::new(),
        };
        g.write(&plan, by_block);
        Ok(Native {
            code: g.a.finish(),
            level,
            block: p.block(),
            group: p.group(),
            by_block,
            stops: p.ops().contains(&Op::Barrier),
            size: (masks / 32) as usize + 3 * DEPTH + EXEC as usize + 1,
        })
    }

    /// Esegue i fili `first .. first + threads`, arrotondati per eccesso al blocco, come
    /// `cpu::range`; un indirizzo fuori posto non ferma gli altri fili.
    ///
    /// # Safety
    /// `at` è una copia eseguibile di `code` allineata a 64 byte, e il processore ha ciò che serve
    /// al livello scelto.
    pub unsafe fn range(&self, at: *const u8, params: &[u32], bufs: &[&[AtomicU32]], first: u32, threads: u32) -> Result<(), Error> {
        // SAFETY: lo promette chi chiama; il codice tocca solo il quadro e i buffer, coi loro limiti.
        let entry: extern "sysv64" fn(*mut u32) -> u32 = unsafe { core::mem::transmute(at) };
        let lanes = if self.level == Level::Avx2 { 8 } else { 4 };
        let group: Vec<AtomicU32> = (0..self.group).map(|_| AtomicU32::new(0)).collect();
        let blocks = threads.div_ceil(self.block);
        // Con una barriera ogni gruppo di fili del blocco ha il suo quadro.
        let vectors = if self.by_block { self.block.div_ceil(lanes) } else { 1 };
        let mut frames = vec![V([0; 8]); self.size * if self.stops { vectors as usize } else { 1 }];
        for f in frames.chunks_exact_mut(self.size) {
            let table = bufs.iter().copied().take(BUFS).zip(0..).chain([(&group[..], BUFS)]);
            for (b, k) in table {
                let len = (4 * b.len() as u64).min(!3u32 as u64) as u32;
                let at = b.as_ptr() as u64;
                let e = TABLE as usize / 4 + 4 * k;
                for (i, v) in [at as u32, (at >> 32) as u32, len, len.saturating_sub(4 * lanes - 1)].into_iter().enumerate() {
                    f[(e + i) / 8].0[(e + i) % 8] = v;
                }
            }
            for (i, &v) in params.iter().take(PARAMS).enumerate() {
                let e = PRM as usize / 4 + i;
                f[e / 8].0[e % 8] = v;
            }
        }
        let mut call = |k: usize, start: Option<[u32; 4]>| {
            let f = &mut frames[self.size * k..][..self.size];
            if let Some([threads, gid, lid, group]) = start {
                let near = threads.min(lanes);
                let head = [if self.by_block { 0 } else { threads }, near, f[0].0[FAULT as usize / 4], BUDGET as u32, 0, 0, 0, 0];
                f[0] = V(head);
                for (at, v, step) in [(GID, gid, 1), (LID, lid, 1), (GROUP, group, 0)] {
                    f[at as usize / 32] = V(core::array::from_fn(|i| v.wrapping_add(step * i as u32)));
                }
            }
            let bad = entry(f.as_mut_ptr().cast());
            let f = &f[0].0;
            if bad != 0 { Err(Error::Budget) } else { Ok((f[STAGE as usize / 4] != 0, f[FAULT as usize / 4] != 0)) }
        };
        let mut fault = false;
        if !self.by_block {
            // `blocks × block` può passare 2^32 di poco: si fa un lancio alla volta.
            if blocks > 0 {
                fault = call(0, Some([blocks * self.block, first, 0, 0]))?.1;
            }
            return if fault { Err(Error::OutOfBounds) } else { Ok(()) };
        }
        for g in 0..blocks {
            group.iter().for_each(|w| w.store(0, Relaxed));
            let mut start = true;
            let mut more = true;
            while more {
                more = false;
                for v in 0..vectors {
                    let lid = v * lanes;
                    let start = start.then(|| [self.block - lid, first.wrapping_add(g * self.block + lid), lid, first / self.block + g]);
                    let (waits, bad) = call(if self.stops { v as usize } else { 0 }, start)?;
                    more |= waits;
                    fault |= bad;
                }
                start = false;
            }
        }
        if fault { Err(Error::OutOfBounds) } else { Ok(()) }
    }
}
