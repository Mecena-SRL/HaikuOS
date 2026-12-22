//! Simulatore di un gruppo di fili NVIDIA (SM 5.2-6.2): legge istruzioni e attese dai bit e tiene il
//! tempo al posto della scheda, che non controlla niente. Ferma la prova se un'istruzione usa un dato
//! prima che arrivi, se un salto lascia qualcosa in viaggio, se si esce dalla memoria o se un bit non
//! è quello che deve essere.
#![allow(dead_code)]
use haiku_gpu::{AtomOp, BinOp as B, TriOp as T, UnOp as U};
use std::{collections::HashMap, fmt};

/// Un operando: niente, registro, parola degli argomenti, costante.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Src {
    No,
    Reg(usize),
    Arg(usize),
    Num(u32),
}
use Src::*;

/// Quanto ci mette un'istruzione, e se è un salto o un'attesa tra i fili.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    Fixed,
    Late,
    Stop,
}
use Pace::*;

/// Ciò che serve a un filo per un calcolo: operandi, predicato o riporto che legge, numero nel
/// gruppo e gruppo. `fused`: a × b + c si arrotonda una volta sola.
struct Lane<'a> {
    i: &'a Ins,
    s: [u32; 3],
    flag: bool,
    fused: bool,
    ulp: i32,
    id: [u32; 2],
}
/// Il risultato, e il riporto nel bit 32.
type Eval = fn(&Lane) -> u64;

/// Un'istruzione, letta dai bit.
#[derive(Clone)]
pub struct Ins {
    pub name: &'static str,
    /// Predicato che la fa eseguire; con `8` se è falso.
    pub guard: usize,
    pub d: usize,
    pub s: [Src; 3],
    /// I bit dei modi, dove li ha la forma coi registri.
    pub mods: u64,
    /// Dove salta.
    pub to: usize,
    eval: Eval,
    pace: Pace,
    /// Ciò che legge e scrive: registri, da 256 i predicati, 264 il riporto.
    reads: Vec<usize>,
    writes: Vec<usize>,
    /// Attese: cicli per sé, barriera di chi scrive e di chi legge (7 nessuna), barriere da aspettare.
    pub delay: u32,
    pub bars: [usize; 2],
    pub wait: u32,
    /// Intanto lavorano gli altri.
    pub gives: bool,
}

pub const RZ: usize = 255;
const PRED: usize = 256;
const PT: usize = 7;
const CARRY: usize = PRED + 8;

const fn f(lo: u32, bits: u32) -> u64 {
    ((1 << bits) - 1) << lo
}
fn lanes(m: u32) -> impl Iterator<Item = usize> {
    (0..32).filter(move |l| m >> l & 1 == 1)
}

/// Un'istruzione di calcolo. Codici delle sue forme (0 = non c'è): secondo operando in un registro,
/// tra gli argomenti, costante di 20 bit, costante di 32 bit, terzo operando tra gli argomenti.
struct Row {
    name: &'static str,
    codes: [u64; 5],
    /// Che cosa ha: `d` registro, `p` predicato che riceve, `a` `b` `c` operandi.
    slots: &'static str,
    /// Bit sempre uguali, e bit dei modi che conosciamo.
    fixed: u64,
    mods: u64,
    /// La forma lunga ha i modi in altri posti: da, a.
    long: &'static [(u32, u32)],
    /// Le costanti corte sono la parte alta di un float.
    float: bool,
    pace: Pace,
    eval: Eval,
}

const fn row(name: &'static str, codes: [u64; 5], slots: &'static str, mods: u64, eval: Eval) -> Row {
    Row { name, codes, slots, fixed: 0, mods, long: &[], float: false, pace: Fixed, eval }
}

fn real(v: u32) -> f32 {
    f32::from_bits(v)
}
/// La scheda ha un NaN solo.
fn nan(v: u32) -> u64 {
    (if real(v).is_nan() { 0x7fff_ffff } else { v }) as u64
}
/// Con +0 e -0 il minimo è -0 e il massimo +0.
fn least(a: u32, b: u32) -> u32 {
    match (real(a), real(b)) {
        (x, _) if x.is_nan() => b,
        (_, y) if y.is_nan() => a,
        (x, y) if x == y => a | b,
        (x, y) => if x < y { a } else { b },
    }
}
const SIGN: u32 = 1 << 31;
/// I confronti: minore, uguale, maggiore, e per i float anche «non si può dire».
fn compare(how: u64, o: Option<std::cmp::Ordering>) -> bool {
    use std::cmp::Ordering::*;
    how >> match o {
        Some(Less) => 0,
        Some(Equal) => 1,
        Some(Greater) => 2,
        None => 3,
    } & 1 == 1
}
fn ints(l: &Lane) -> u64 {
    let (a, b) = (l.s[0], l.s[1]);
    let o = if l.i.mods >> 48 & 1 == 1 { (a as i32).cmp(&(b as i32)) } else { a.cmp(&b) };
    compare(l.i.mods >> 49, Some(o)) as u64
}
fn floats(l: &Lane) -> u64 {
    compare(l.i.mods >> 48, real(l.s[0]).partial_cmp(&real(l.s[1]))) as u64
}
fn product(l: &Lane, hi: u32) -> u32 {
    if l.i.mods >> hi & 1 == 0 {
        l.s[0].wrapping_mul(l.s[1])
    } else if hi == 39 && l.i.mods >> 40 & 3 == 3 {
        B::IMulHi.eval(l.s[0], l.s[1])
    } else {
        B::MulHi.eval(l.s[0], l.s[1])
    }
}
fn neg(on: bool, v: u32) -> u32 {
    v ^ (on as u32) << 31
}
const NONE: Eval = |_| panic!("non è un calcolo");

/// Codici da `sm50.rs` di NAK, scritti qui un'altra volta: il traduttore li calcola.
const ROWS: &[Row] = &[
    Row { fixed: 7 << 39, float: true, ..row("fset", [0x5800, 0x4800, 0x3000, 0, 0], "dab", f(48, 4), |l| floats(l) * 0xffff_ffff) },
    Row { float: true, ..row("ffma", [0x5980, 0x4980, 0x3280, 0, 0x5180], "dabc", f(48, 1), |l| {
        let a = neg(l.i.mods >> 48 & 1 == 1, l.s[0]);
        nan(if l.fused { real(a).mul_add(real(l.s[1]), real(l.s[2])).to_bits() } else { T::FMad.eval(a, l.s[1], l.s[2]) })
    }) },
    Row { pace: Late, ..row("imad", [0x5a00, 0x4a00, 0x3400, 0, 0x5200], "dabc", f(51, 1) | f(54, 1), |l| {
        let v = product(l, 54);
        (if l.i.mods >> 51 & 1 == 1 { v.wrapping_neg() } else { v }).wrapping_add(l.s[2]) as u64
    }) },
    Row { fixed: 7 << 39, ..row("iset", [0x5b50, 0x4b50, 0x3650, 0, 0], "dab", f(48, 4), |l| ints(l) * 0xffff_ffff) },
    Row { fixed: 7 << 39 | 7, ..row("isetp", [0x5b60, 0x4b60, 0x3660, 0, 0], "pab", f(48, 4), ints) },
    Row { fixed: 7 << 39 | 7, float: true, ..row("fsetp", [0x5bb0, 0x4bb0, 0x36b0, 0, 0], "pab", f(48, 4), floats) },
    row("bfe", [0x5c00, 0x4c00, 0x3800, 0, 0], "dab", f(40, 1), |l| {
        let v = if l.i.mods >> 40 & 1 == 1 { l.s[0].reverse_bits() } else { l.s[0] };
        let (at, size) = (l.s[1] & 255, l.s[1] >> 8 & 255);
        v.checked_shr(at).unwrap_or(0) as u64 & f(0, size.min(32))
    }),
    Row { pace: Late, ..row("popc", [0x5c08, 0x4c08, 0x3808, 0, 0], "db", 0, |l| l.s[1].count_ones() as u64) },
    Row { long: &[(56, 49)], ..row("iadd", [0x5c10, 0x4c10, 0x3810, 0x1c00, 0], "dab", f(43, 1) | f(47, 3), |l| {
        let m = l.i.mods;
        assert!(m >> 48 == 0 || m & (f(43, 1) | f(47, 1)) == 0 && m >> 48 != 3);
        let [a, b] = [(l.s[0], 49), (l.s[1], 48)].map(|(v, n)| if m >> n & 1 == 1 { v.wrapping_neg() } else { v });
        a as u64 + b as u64 + (m >> 43 & 1 == 1 && l.flag) as u64
    }) },
    Row { fixed: 7 << 39, ..row("imnmx", [0x5c20, 0x4c20, 0x3820, 0, 0], "dab", f(42, 1) | f(48, 1), |l| {
        let o = [B::Min, B::Max, B::IMin, B::IMax][(l.i.mods >> 42 & 1 | l.i.mods >> 47 & 2) as usize];
        o.eval(l.s[0], l.s[1]) as u64
    }) },
    Row { fixed: 1 << 39, ..row("shr", [0x5c28, 0x4c28, 0x3828, 0, 0], "dab", f(48, 1), |l| if l.i.mods >> 48 & 1 == 1 { B::Sar } else { B::Shr }.eval(l.s[0], l.s[1]) as u64) },
    Row { pace: Late, ..row("flo", [0x5c30, 0x4c30, 0x3830, 0, 0], "db", f(41, 1), |l| match (U::Msb.eval(l.s[1]), l.i.mods >> 41 & 1) {
        (0xffff_ffff, _) => 0xffff_ffff,
        (n, m) => (if m == 1 { 31 - n } else { n }) as u64,
    }) },
    Row { long: &[(53, 39), (54, 40), (55, 41)], pace: Late, ..row("imul", [0x5c38, 0x4c38, 0x3838, 0x1f00, 0], "dab", f(39, 3), |l| product(l, 39) as u64) },
    Row { fixed: 7 << 48, long: &[(53, 41), (54, 42)], ..row("lop", [0x5c40, 0x4c40, 0x3840, 0x0400, 0], "dab", f(40, 3), |l| {
        let b = if l.i.mods >> 40 & 1 == 1 { !l.s[1] } else { l.s[1] };
        [l.s[0] & b, l.s[0] | b, l.s[0] ^ b, b][(l.i.mods >> 41 & 3) as usize] as u64
    }) },
    Row { fixed: 1 << 39, ..row("shl", [0x5c48, 0x4c48, 0x3848, 0, 0], "dab", 0, |l| B::Shl.eval(l.s[0], l.s[1]) as u64) },
    Row { float: true, long: &[(56, 48)], ..row("fadd", [0x5c58, 0x4c58, 0x3858, 0x0800, 0], "dab", f(45, 1) | f(48, 1), |l| nan(B::FAdd.eval(neg(l.i.mods >> 48 & 1 == 1, l.s[0]), neg(l.i.mods >> 45 & 1 == 1, l.s[1])))) },
    Row { fixed: 7 << 39, float: true, ..row("fmnmx", [0x5c60, 0x4c60, 0x3860, 0, 0], "dab", f(42, 1), |l| {
        let s = (l.i.mods >> 42 & 1) as u32 * SIGN;
        nan(least(l.s[0] ^ s, l.s[1] ^ s) ^ s)
    }) },
    Row { float: true, ..row("fmul", [0x5c68, 0x4c68, 0x3868, 0x1e00, 0], "dab", 0, |l| nan(B::FMul.eval(l.s[0], l.s[1]))) },
    // Solo `mufu.ex2` sa leggere ciò che prepara.
    Row { fixed: 1 << 39, pace: Late, ..row("rro", [0x5c90, 0x4c90, 0x3890, 0, 0], "db", 0, |l| (l.s[1].rotate_left(9) ^ 0x5bd1_e995) as u64) },
    Row { fixed: 15 << 39, ..row("mov", [0x5c98, 0x4c98, 0x3898, 0, 0], "db", 0, |l| l.s[1] as u64) },
    Row { fixed: 15 << 12, ..row("mov32i", [0, 0, 0, 0x0100, 0], "db", 0, |l| l.s[1] as u64) },
    row("sel", [0x5ca0, 0x4ca0, 0x38a0, 0, 0], "dab", f(39, 4), |l| l.s[!l.flag as usize] as u64),
    Row { pace: Late, ..row("f2f", [0x5ca8, 0x4ca8, 0x38a8, 0, 0], "db", f(8, 4) | f(39, 2) | f(42, 1), |l| {
        let v = l.s[1];
        match (l.i.mods >> 8 & 15, l.i.mods >> 39 & 15) {
            (0b1010, how @ 8..) => nan([U::FRound, U::FFloor, U::FCeil, U::FTrunc][how as usize & 3].eval(v)),
            (0b1001, 0) => 0xbad0_0000 | if real(v).is_nan() { 0x7fff } else { U::FToH.eval(v) as u64 },
            (0b0110, 0) => nan(U::HToF.eval(v & 0xffff)),
            m => panic!("f2f {m:?}"),
        }
    }) },
    Row { fixed: 10 << 8 | 3 << 39, pace: Late, ..row("f2i", [0x5cb0, 0x4cb0, 0x38b0, 0, 0], "db", f(12, 1), |l| if l.i.mods >> 12 & 1 == 1 { U::FToI } else { U::FToU }.eval(l.s[1]) as u64) },
    Row { fixed: 10 << 8, pace: Late, ..row("i2f", [0x5cb8, 0x4cb8, 0x38b8, 0, 0], "db", f(13, 1), |l| if l.i.mods >> 13 & 1 == 1 { U::IToF } else { U::UToF }.eval(l.s[1]) as u64) },
    Row { pace: Late, ..row("mufu", [0x5080, 0, 0, 0, 0], "da", f(20, 4), |l| {
        let v = l.s[0];
        nan(match l.i.mods >> 20 {
            2 => U::FExp2.eval((v ^ 0x5bd1_e995).rotate_right(9)),
            3 => U::FLog2.eval(v),
            4 => {
                // Il più vicino, o sempre quello sopra o quello sotto.
                let (r, exact) = (U::FRcp.eval(v), 1.0 / real(v) as f64);
                let off = real(r).is_normal() && (exact - real(r) as f64) * exact.signum() * l.ulp as f64 > 0.0;
                r.wrapping_add_signed(if off { l.ulp } else { 0 })
            }
            5 => U::FRsq.eval(v),
            8 => U::FSqrt.eval(v),
            o => panic!("mufu {o}"),
        })
    }) },
    Row { pace: Late, ..row("s2r", [0xf0c8, 0, 0, 0, 0], "d", f(20, 8), |l| match l.i.mods >> 20 {
        0x21 => l.id[0] as u64,
        0x25 => l.id[1] as u64,
        o => panic!("s2r {o:#x}"),
    }) },
];

const D: u64 = f(0, 8);
const A: u64 = f(8, 8);
const DATA: u64 = f(20, 8);
const JUMP: u64 = f(20, 24);
/// Le altre: nome, bit sempre uguali, bit liberi oltre al predicato.
const OTHERS: &[(&str, u64, u64, Pace)] = &[
    ("ldg", 0xeed4 << 48 | 1 << 45, D | A, Late),
    ("stg", 0xeedc << 48 | 1 << 45, D | A, Late),
    ("lds", 0xef4c << 48, D | A, Late),
    ("sts", 0xef5c << 48, D | A, Late),
    ("atom", 0xed01 << 48, D | A | DATA | f(49, 1) | f(52, 4), Late),
    ("red", 0xebf9 << 48, D | A | f(20, 1) | f(23, 3), Late),
    ("atoms", 0xec00 << 48, D | A | DATA | f(28, 1) | f(52, 4), Late),
    ("cas", 0xeef1 << 48, D | A | DATA, Late),
    ("cass", 0xee40 << 48, D | A | DATA, Late),
    ("bra", 0xe240 << 48 | 15, JUMP, Stop),
    ("ssy", 0xe290 << 48 | 15, JUMP, Stop),
    ("pbk", 0xe2a0 << 48 | 15, JUMP, Stop),
    ("pcnt", 0xe2b0 << 48 | 15, JUMP, Stop),
    ("exit", 0xe300 << 48 | 15, 0, Stop),
    ("brk", 0xe340 << 48 | 15, 0, Stop),
    ("cont", 0xe350 << 48 | 15, 0, Stop),
    ("sync", 0xf0f8 << 48 | 15, 0, Stop),
    ("nop", 0x50b0 << 48 | 15 << 8, 0, Fixed),
    ("bar", 0xf0a8 << 48 | 255 << 8 | 7 << 39, 0, Stop),
    ("membar", 0xef98 << 48, f(8, 2), Stop),
    ("cctl", 0xef70 << 48 | 255 << 8 | 6, 0, Stop),
];

/// Le parole che un'istruzione di calcolo può avere in una sua forma.
fn shape(r: &Row, form: usize) -> (u64, u64) {
    let has = |c| r.slots.contains(c);
    let (fixed, mods) = match form {
        3 if r.name != "mov32i" => (0, r.long.iter().fold(0, |m, (from, _)| m | 1 << from)),
        _ => (r.fixed, r.mods),
    };
    let second = [f(20, 8), f(20, 14), f(20, 19) | 1 << 56, f(20, 32), f(20, 14)][form];
    let free = has('d') as u64 * D | has('p') as u64 * f(3, 3) | has('a') as u64 * A | has('b') as u64 * second | has('c') as u64 * f(39, 8);
    (r.codes[form] << 48 | fixed, free | mods)
}

/// L'istruzione `at` di un programma, con le sue attese.
pub fn read(w: u64, waits: u64, at: usize) -> Ins {
    let get = |lo: u32, n: u32| (w >> lo & f(0, n)) as usize;
    let guard = get(16, 4);
    let is = |(fixed, free): (u64, u64)| w & !(free | f(16, 4)) == fixed;
    let mut found = Vec::new();
    let mut i = Ins { name: "", guard, d: RZ, s: [No; 3], mods: 0, to: 0, eval: NONE, pace: Fixed, reads: vec![], writes: vec![], delay: 0, bars: [7; 2], wait: 0, gives: false };
    for r in ROWS {
        for form in (0..5).filter(|k| r.codes[*k] > 0 && is(shape(r, *k))) {
            found.push(r.name);
            let has = |c| r.slots.contains(c);
            let short = (get(20, 19) | get(56, 1) << 19) as u32;
            let second = [Reg(get(20, 8)), Arg(get(20, 14)), Num(if r.float { short << 12 } else { (short << 12) as i32 as u32 }), Num(get(20, 32) as u32), Arg(get(20, 14))][form];
            let second = if let (2, false) = (form, r.float) { Num(((short << 12) as i32 >> 12) as u32) } else { second };
            let third = Reg(get(39, 8));
            i.s = [if has('a') { Reg(get(8, 8)) } else { No }, if has('b') { second } else { No }, if has('c') { third } else { No }];
            if form == 4 {
                i.s.swap(1, 2);
            }
            i.mods = if form == 3 { r.long.iter().fold(0, |m, (from, to)| m | (w >> from & 1) << to) } else { w & r.mods };
            i.d = if has('p') { PRED + get(3, 3) } else { get(0, 8) };
            (i.name, i.eval, i.pace) = (r.name, r.eval, r.pace);
        }
    }
    for (name, fixed, free, pace) in OTHERS {
        if is((*fixed, *free)) {
            found.push(name);
            (i.name, i.pace) = (name, *pace);
            i.mods = w & free;
            if *free & D > 0 {
                let data = free & DATA == DATA;
                (i.d, i.s) = (get(0, 8), [Reg(get(8, 8)), if data { Reg(get(20, 8)) } else { No }, No]);
                i.mods &= !(D | A | if data { DATA } else { 0 });
            }
            if *free == JUMP {
                // I byte si contano dall'istruzione dopo; si arriva solo all'inizio di un gruppo.
                let byte = (at / 3 * 32 + 16 + at % 3 * 8) as i64 + ((w << 20) as i64 >> 40);
                assert!(byte >= 0 && byte % 32 == 8, "salto a {byte}");
                (i.to, i.mods) = (byte as usize / 32 * 3, 0);
            }
        }
    }
    assert_eq!(found.len(), 1, "{w:#018x}: {found:?}");
    let regs = |r: Src| if let Reg(r) = r { r } else { RZ };
    i.reads = i.s.iter().map(|s| regs(*s)).collect();
    i.writes = vec![i.d];
    match i.name {
        "iadd" if i.mods >> 43 & 1 == 1 => i.reads.push(CARRY),
        "iadd" if i.mods >> 47 & 1 == 1 => i.writes.push(CARRY),
        "sel" => i.reads.push(PRED + (i.mods >> 39 & 7) as usize),
        "ldg" | "stg" | "atom" | "red" | "cas" => {
            let a = regs(i.s[0]);
            assert!(a % 2 == 0 && a < RZ, "indirizzo di 64 bit in r{a}");
            i.reads.push(a + 1);
        }
        _ => {}
    }
    match i.name {
        "stg" | "sts" | "red" => i.reads.push(std::mem::replace(&mut i.writes[0], RZ)),
        "cas" | "cass" => {
            let d = regs(i.s[1]);
            assert!(d % 2 == 0 && d < RZ);
            i.reads.push(d + 1);
        }
        _ => {}
    }
    for r in [&mut i.reads, &mut i.writes] {
        r.retain(|r| *r != RZ && *r != PRED + PT);
    }
    // Il predicato si guarda subito.
    i.reads.push(PRED + (guard & 7));
    let get = |lo: u32, n: u32| (waits >> lo & f(0, n)) as u32;
    (i.delay, i.gives, i.bars, i.wait) = (get(0, 4), get(4, 1) == 1, [get(5, 3) as usize, get(8, 3) as usize], get(11, 6));
    assert_eq!(waits >> 17, 0, "registri da riusare");
    i
}

/// Un programma: gruppi di 32 byte, le attese di tre istruzioni e poi le tre istruzioni.
pub fn decode(code: &[u32]) -> Vec<Ins> {
    assert_eq!(code.len() % 8, 0);
    let two = |w: &[u32]| w[0] as u64 | (w[1] as u64) << 32;
    let mut out = Vec::new();
    for g in code.chunks(8) {
        assert_eq!(g[1] >> 31, 0);
        for k in 0..3 {
            out.push(read(two(&g[2 + 2 * k..]), two(g) >> (21 * k) & f(0, 21), out.len()));
        }
    }
    // L'ultima istruzione non si esegue mai.
    let run = &out[..out.len() - 1];
    assert!(run.windows(2).all(|i| i[0].pace != Stop || i[1].name == "nop" && i[1].delay == 2), "dopo un salto ci vogliono due cicli di niente");
    out
}

/// Un programma dalla memoria, un gruppo di istruzioni per volta: finisce dove una fine senza condizioni
/// sta dopo ogni salto.
pub fn fetch(mut next: impl FnMut() -> [u32; 8]) -> Vec<u32> {
    let two = |w: &[u32]| w[0] as u64 | (w[1] as u64) << 32;
    let (mut code, mut far, mut end) = (vec![], 0, None);
    while end.is_none_or(|e| e < far) {
        let (g, n) = (next(), code.len() / 8 * 3);
        for k in 0..3 {
            let i = read(two(&g[2 + 2 * k..]), two(&g) >> (21 * k) & f(0, 21), n + k);
            far = far.max(i.to);
            end = if i.name == "exit" && i.guard == PT { Some(n + k) } else { end };
        }
        code.extend(g);
    }
    code
}

impl fmt::Display for Ins {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let pred = |p: usize| format!("{}p{}", if p & 8 > 0 { "!" } else { "" }, p & 7);
        if self.guard != PT {
            write!(f, "@{} ", pred(self.guard))?;
        }
        write!(f, "{}", self.name)?;
        if self.mods != 0 {
            write!(f, ".{:x}", self.mods >> self.mods.trailing_zeros().min(48))?;
        }
        let reg = |r: usize| if r == RZ { "rz".into() } else if r >= PRED { pred(r - PRED) } else { format!("r{r}") };
        let s = self.s.iter().filter(|s| **s != No).map(|s| match s {
            Reg(r) => reg(*r),
            Arg(w) => format!("c[{w}]"),
            Num(v) => format!("{v:#x}"),
            No => String::new(),
        });
        let all: Vec<String> = [reg(self.d)].into_iter().chain(s).collect();
        write!(f, " {}", if self.to > 0 { format!("-> {}", self.to) } else { all.join(", ") })?;
        write!(f, "   [{} {:?} {:06b}]", self.delay, self.bars, self.wait)
    }
}

/// La memoria della scheda, una parola per volta.
pub trait Far {
    /// Una lettura, che può dare ciò che una cache ricorda.
    fn load(&mut self, at: u64) -> u32;
    /// Ciò che c'è davvero, per un'atomica.
    fn atom(&mut self, at: u64) -> u32;
    /// `atom`: è il risultato di un'atomica.
    fn store(&mut self, at: u64, v: u32, atom: bool);
    /// La cache dimentica.
    fn forget(&mut self) {}
}

/// Indirizzo e parole di ogni buffer.
impl Far for Vec<(u64, &mut [u32])> {
    fn load(&mut self, at: u64) -> u32 {
        let (b, w) = self.iter().find(|(b, w)| (*b..*b + 4 * w.len() as u64).contains(&at)).expect("fuori dai buffer");
        w[(at - b) as usize / 4]
    }
    fn atom(&mut self, at: u64) -> u32 {
        self.load(at)
    }
    fn store(&mut self, at: u64, v: u32, _: bool) {
        let (b, w) = self.iter_mut().find(|(b, w)| (*b..*b + 4 * w.len() as u64).contains(&at)).expect("fuori dai buffer");
        w[(at - *b) as usize / 4] = v;
    }
}

/// La memoria che vede un gruppo.
pub struct Ram<'a> {
    /// Il buffer costante 0: gli argomenti.
    pub args: Vec<u32>,
    pub far: &'a mut dyn Far,
    pub shared: Vec<u32>,
    /// Il reciproco dato dalla scheda: 0 il più vicino, 1 e -1 sempre quello sopra o quello sotto.
    pub ulp: i32,
    /// Parole scritte che gli altri fili non vedono ancora: chi, e se con un'atomica.
    pub fresh: HashMap<u64, (usize, bool)>,
}

/// Un segno sulla pila dei rami: chi l'ha messo, dove si va quando torna in cima, quali fili c'erano.
struct Mark {
    by: &'static str,
    to: usize,
    all: u32,
}

/// Trentadue fili che vanno insieme.
pub struct Warp {
    pub v: Vec<[u32; 32]>,
    /// I predicati e il riporto, un bit per filo.
    p: [u32; 9],
    pc: usize,
    /// Numero nel gruppo e gruppo; fili che ci sono, fili che stanno andando, e segno che ogni altro
    /// aspetta.
    id: [u32; 2],
    alive: u32,
    on: u32,
    home: [usize; 32],
    stack: Vec<Mark>,
    /// Quanti segni ci stanno.
    room: usize,
    /// Che ora è; da quando ogni cosa si può leggere, quando è stata letta, e le barriere di chi la
    /// sta scrivendo o leggendo.
    clock: u32,
    ready: [u32; CARRY + 1],
    seen: [u32; CARRY + 1],
    coming: [u32; CARRY + 1],
    held: [u32; CARRY + 1],
    bars: [Option<u32>; 6],
    /// Parole dei buffer già lette: finché non si dimenticano si rileggono da qui.
    near: HashMap<u64, u32>,
    dividing: bool,
    pub count: usize,
}

/// Un gruppo: i fili vanno avanti a trentadue per volta, da una barriera all'altra.
pub fn group(code: &[Ins], all: &mut [Warp], m: &mut Ram) {
    // Chi parte prima lo decide la scheda.
    if all[0].id[1] % 2 == 1 {
        all.reverse();
    }
    loop {
        let wait: Vec<bool> = all.iter_mut().map(|w| w.run(code, m)).collect();
        assert!(wait.iter().all(|w| *w == wait[0]), "una barriera senza tutti");
        if !wait[0] {
            return;
        }
    }
}

impl Warp {
    /// Parte con `on` fili; nei registri c'è quello che ha lasciato chi c'era prima.
    pub fn new(regs: usize, on: u32, id: [u32; 2], room: usize) -> Warp {
        let junk = |k: usize| (k as u32 ^ id[1] << 9 ^ id[0] << 20).wrapping_mul(0x9e37_79b9).rotate_left(13);
        let mut p = core::array::from_fn(|k| junk(!k));
        p[PT] = !0;
        Warp {
            v: (0..regs).map(|r| core::array::from_fn(|l| junk(r * 32 + l))).collect(),
            p,
            pc: 0,
            id,
            alive: on,
            on,
            home: [usize::MAX; 32],
            stack: vec![],
            room,
            clock: 100,
            ready: [0; CARRY + 1],
            seen: [0; CARRY + 1],
            coming: [0; CARRY + 1],
            held: [0; CARRY + 1],
            bars: [None; 6],
            near: HashMap::new(),
            dividing: false,
            count: 0,
        }
    }

    /// Le regole del tempo.
    fn time(&mut self, i: &Ins) {
        let now = self.clock;
        for k in lanes(i.wait) {
            let since = self.bars[k].take().expect("si aspetta una barriera che nessuno ha preso");
            assert!(now >= since + 2, "barriera {k} aspettata troppo presto");
            self.coming.iter_mut().chain(&mut self.held).for_each(|b| *b &= !(1 << k));
        }
        for r in i.reads.iter().chain(&i.writes) {
            assert!(self.coming[*r] == 0 && now >= self.ready[*r], "{r} usato prima che arrivi");
        }
        for r in &i.writes {
            assert!(self.held[*r] == 0 && now >= self.seen[*r] + 4, "{r} scritto mentre qualcuno lo legge");
        }
        assert!(i.reads.iter().chain(&i.writes).all(|r| *r >= PRED || *r < self.v.len()), "registri fuori dal numero chiesto");
        i.reads.iter().for_each(|r| self.seen[*r] = now);
        let own = i.bars.map(|k| k != 7);
        assert_eq!(own, [i.pace == Late && !i.writes.is_empty(), i.pace == Late && i.writes.is_empty()], "barriere di chi non ne ha bisogno");
        for k in i.bars.into_iter().filter(|k| *k != 7) {
            assert!(self.bars[k].replace(now).is_none(), "barriera {k} presa due volte");
            i.writes.iter().for_each(|r| self.coming[*r] |= 1 << k);
            i.reads.iter().filter(|r| **r != PRED + (i.guard & 7)).for_each(|r| self.held[*r] |= 1 << k);
        }
        if i.pace == Fixed {
            i.writes.iter().for_each(|r| self.ready[*r] = now + if (PRED..CARRY).contains(r) { 13 } else { 6 });
        }
        if i.pace == Stop {
            assert!(self.bars == [None; 6] && i.delay >= 13, "un salto con qualcosa in viaggio");
        }
        assert!(i.delay > 0 && i.gives == (i.name == "bar"));
        self.clock += i.delay;
    }

    fn get(&self, s: Src, l: usize, m: &Ram) -> u32 {
        match s {
            No | Reg(RZ) => 0,
            Reg(r) => self.v[r][l],
            Arg(w) => m.args[w],
            Num(v) => v,
        }
    }

    fn calc(&mut self, i: &Ins, on: u32, m: &Ram) {
        let flag = match i.name {
            "sel" => self.p[(i.mods >> 39 & 7) as usize] ^ if i.mods >> 42 & 1 == 1 { !0 } else { 0 },
            _ => self.p[8],
        };
        // Una divisione comincia guardando gli esponenti e finisce guardando il quoziente. Fuori da
        // lì l'arrotondamento lo decide la scheda, e si fa come l'interprete per avere gli stessi bit.
        self.dividing = match i.name {
            "lop" if i.s[1] == Num(0x7e00_0000) => true,
            "fsetp" if i.mods >> 48 == 10 => false,
            _ => self.dividing,
        };
        let mut out = [0; 32];
        for l in lanes(on) {
            let s = i.s.map(|s| self.get(s, l, m));
            out[l] = (i.eval)(&Lane { i, s, flag: flag >> l & 1 == 1, fused: self.dividing, ulp: m.ulp, id: [32 * self.id[0] + l as u32, self.id[1]] });
        }
        for l in lanes(on) {
            let mut put = |p: usize, v: u64| self.p[p] = self.p[p] & !(1 << l) | (v as u32 & 1) << l;
            if i.writes.contains(&CARRY) {
                put(8, out[l] >> 32);
            }
            match i.d {
                RZ | 263 => {}
                p @ PRED.. => put(p - PRED, out[l]),
                r => self.v[r][l] = out[l] as u32,
            }
        }
    }

    fn memory(&mut self, i: &Ins, on: u32, m: &mut Ram) {
        let near = matches!(i.name, "lds" | "sts" | "atoms" | "cass");
        let (load, store, cas) = (i.name.starts_with("ld"), i.name.starts_with("st"), i.name.starts_with("cas"));
        // Il codice dell'operazione, e se ha il segno.
        let (code, signed) = match i.name {
            "atom" => (i.mods >> 52, i.mods >> 49 & 1),
            "red" => (i.mods >> 23 & 7, i.mods >> 20 & 1),
            "atoms" => (i.mods >> 52, i.mods >> 28 & 1),
            _ => (8, 0),
        };
        let how = match (code, signed) {
            (0, 0) => AtomOp::Add,
            (1, 0) => AtomOp::Min,
            (2, 0) => AtomOp::Max,
            (1, 1) => AtomOp::IMin,
            (2, 1) => AtomOp::IMax,
            (5, 0) => AtomOp::And,
            (6, 0) => AtomOp::Or,
            (7, 0) => AtomOp::Xor,
            (8, 0) => AtomOp::Swap,
            c => panic!("atomica {c:?}"),
        };
        let me = self.id[0] as usize;
        for l in lanes(on) {
            let Reg(a) = i.s[0] else { panic!() };
            let at = if near { self.get(Reg(a), l, m) as u64 } else { self.v[a][l] as u64 | (self.v[a + 1][l] as u64) << 32 };
            let data = if store || i.name == "red" { Reg(i.d) } else { i.s[1] };
            // Una coppia: ciò che ci si aspetta, poi il nuovo.
            let (old, new) = match data {
                Reg(r) if cas => (self.v[r][l], self.v[r + 1][l]),
                r => (0, self.get(r, l, m)),
            };
            assert_eq!(at % 4, 0, "indirizzo storto");
            if let Some((who, atom)) = m.fresh.get(&at) {
                assert!(*who == me || *atom && !load && !store, "{at:#x} non è ancora arrivata agli altri");
            }
            let v = if near {
                *m.shared.get(at as usize / 4).expect("fuori dalla memoria del blocco")
            } else if load {
                *self.near.entry(at).or_insert_with(|| m.far.load(at))
            } else if store {
                0
            } else {
                m.far.atom(at)
            };
            if !load {
                if !cas || v == old {
                    let v = how.eval(v, new);
                    if near {
                        m.shared[at as usize / 4] = v;
                    } else {
                        m.far.store(at, v, !store);
                    }
                }
                self.near.remove(&at);
                m.fresh.insert(at, (me, !store));
            }
            if i.writes.len() == 1 {
                self.v[i.d][l] = v;
            }
        }
    }

    /// I fili `off` vanno ad aspettare al segno che `by` ha messo per ultimo.
    fn leave(&mut self, by: &str, off: u32) {
        let at = self.stack.iter().rposition(|m| m.by == by).expect("nessuno ha detto dove andare");
        let over: &[&str] = match by {
            "ssy" => &["bra"],
            "pcnt" => &["bra", "ssy"],
            _ => &["bra", "ssy", "pcnt"],
        };
        assert!(self.stack[at + 1..].iter().all(|m| over.contains(&m.by)), "si esce da un ramo aperto");
        lanes(off).for_each(|l| self.home[l] = at);
        self.on &= !off;
    }

    /// Va avanti fino a una barriera (vero) o alla fine.
    fn run(&mut self, code: &[Ins], m: &mut Ram) -> bool {
        for _ in 0..200_000 {
            let i = &code[self.pc];
            self.count += 1;
            self.time(i);
            let on = self.on & (self.p[i.guard & 7] ^ if i.guard & 8 > 0 { !0 } else { 0 });
            assert!(i.guard == PT || !matches!(i.name, "ssy" | "pbk" | "pcnt" | "nop" | "bar" | "membar" | "cctl"));
            self.pc += 1;
            match i.name {
                "nop" => {}
                "ssy" | "pbk" | "pcnt" => self.stack.push(Mark { by: i.name, to: i.to, all: on }),
                "bra" if on == self.on => self.pc = i.to,
                "bra" => {
                    if on != 0 {
                        // Prima una parte e poi l'altra: quale, lo sa la scheda.
                        let mut both = [(on, i.to), (self.on & !on, self.pc)];
                        both.rotate_left(self.count & 1);
                        let [(all, to), now] = both;
                        self.stack.push(Mark { by: "bra", to, all });
                        (self.on, self.pc) = now;
                    }
                }
                "sync" => self.leave("ssy", on),
                "brk" => self.leave("pbk", on),
                "cont" => self.leave("pcnt", on),
                "exit" => {
                    self.alive &= !on;
                    self.on &= !on;
                }
                "membar" => {
                    // Fino al gruppo la memoria del blocco, fino a tutta la scheda anche i buffer.
                    let far = i.mods >> 8 == 1;
                    m.fresh.retain(|at, (who, _)| *who != self.id[0] as usize || !far && *at >= 1 << 32);
                }
                "cctl" => {
                    self.near.clear();
                    m.far.forget();
                }
                "bar" => {
                    assert_eq!(self.on, self.alive, "una barriera senza tutti");
                    return true;
                }
                _ if i.pace == Late && matches!(i.name, "ldg" | "stg" | "lds" | "sts" | "atom" | "red" | "atoms" | "cas" | "cass") => self.memory(i, on, m),
                _ => self.calc(i, on, m),
            }
            assert!(self.stack.len() <= self.room, "pila dei rami piena");
            while self.on == 0 {
                // Torna su l'ultimo segno: vanno avanti i fili che lo aspettavano.
                let Some(k) = self.stack.pop() else { return false };
                self.on = lanes(k.all & self.alive).filter(|l| self.home[*l] >= self.stack.len()).fold(0, |m, l| m | 1 << l);
                lanes(self.on).for_each(|l| self.home[l] = usize::MAX);
                self.pc = k.to;
            }
        }
        panic!("programma senza fine");
    }
}
