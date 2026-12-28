//! Simulatore di un gruppo di fili Turing (SM 7.5) o Ampere (SM 8.6). Ogni filo ha un punto suo: i trentadue
//! di una fila vanno insieme finché un salto non li separa, e da lì sono squadre che la scheda manda avanti
//! nell'ordine che vuole. Tornano una sola dove si aspettano, e solo lì. Ogni squadra tiene il suo tempo,
//! come se le altre non le lasciassero mai il tempo di respirare; quando si riuniscono vale il caso peggiore.
//! Codici da `sm70_encode.rs` di NAK, scritti qui un'altra volta; tempi da `sm75_instr_latencies.rs` e
//! `sm80_instr_latencies.rs`.
use super::{compare, lanes, least, nan, rcp, real, Pace::{self, *}, Ram, Src::{self, *}, PRED, PT, RZ, SIGN};
use haiku_gpu::{AtomOp, BinOp as B, TriOp as T, UnOp as U};
use std::{collections::HashMap, fmt};

const fn f(lo: u32, bits: u32) -> u128 {
    ((1 << bits) - 1) << lo
}
/// Dopo i registri e i predicati, i registri uguali per tutta la fila.
const UREG: usize = PRED + 8;
const UZ: usize = UREG + 63;
const ALL: usize = UZ + 1;

/// Ciò che serve a un filo per un calcolo: operandi, la seconda metà del terzo, predicato che legge, numero nel
/// gruppo e gruppo.
struct Lane<'a> {
    i: &'a Ins,
    s: [u32; 3],
    high: u32,
    flag: bool,
    ulp: i32,
    id: [u32; 2],
}
/// Il risultato; nei 32 bit alti il secondo registro, o il riporto.
type Eval = fn(&Lane) -> u64;

/// Un'istruzione, letta dai bit.
#[derive(Clone)]
pub struct Ins {
    pub name: &'static str,
    /// L'istruzione senza le attese.
    word: u128,
    /// Predicato che la fa eseguire; con `8` se è falso.
    pub guard: usize,
    pub d: usize,
    pub s: [Src; 3],
    /// Operandi col segno cambiato.
    neg: [bool; 3],
    /// Predicato che legge, come `guard`.
    flag: usize,
    /// Dove salta, o dove si riuniscono i fili.
    pub to: usize,
    eval: Eval,
    pace: Pace,
    reads: Vec<usize>,
    writes: Vec<usize>,
    /// Attese: cicli per sé, gettone di chi scrive e di chi legge (7 nessuno), gettoni da aspettare.
    pub delay: u32,
    pub bars: [usize; 2],
    pub wait: u32,
    /// Intanto lavorano gli altri.
    pub gives: bool,
}

impl Ins {
    fn get(&self, lo: u32, bits: u32) -> usize {
        (self.word >> lo & f(0, bits)) as usize
    }
}

/// Un'istruzione di calcolo.
struct Row {
    name: &'static str,
    code: u128,
    /// Le sue forme: 1 tutti registri; 4 e 5, il secondo operando è nell'istruzione o tra gli argomenti; 2 e 3, il
    /// terzo.
    forms: &'static [u128],
    /// Che cosa ha: `a` `b` `c` operandi, che con `-` possono cambiare segno, `d` registro che riceve, `p` predicato
    /// che riceve, `o` il riporto, `q` predicato che legge. Maiuscole le coppie.
    slots: &'static str,
    /// Bit sempre uguali, e bit dei modi che conosciamo.
    fixed: u128,
    mods: u128,
    eval: Eval,
}

const fn row(name: &'static str, code: u128, slots: &'static str, fixed: u128, mods: u128, eval: Eval) -> Row {
    Row { name, code, forms: &[1, 4, 5], slots, fixed, mods, eval }
}

/// Un operando float, col suo segno.
fn fl(l: &Lane, k: usize) -> u32 {
    l.s[k] ^ (l.i.neg[k] as u32) << 31
}

const ROWS: &[Row] = &[
    row("mov", 0x002, "db", 15 << 72, 0, |l| l.s[1] as u64),
    row("sel", 0x007, "dabq", 0, 0, |l| l.s[!l.flag as usize] as u64),
    // Il minimo se il predicato è vero.
    row("fmnmx", 0x009, "-dabq", 0, 0, |l| {
        let s = !l.flag as u32 * SIGN;
        nan(least(fl(l, 0) ^ s, fl(l, 1) ^ s) ^ s)
    }),
    row("fsetp", 0x00b, "-pab", 7 << 84 | 7 << 87, f(76, 4), |l| compare(l.i.get(76, 4) as u64, real(fl(l, 0)).partial_cmp(&real(fl(l, 1)))) as u64),
    row("isetp", 0x00c, "pab", 7 << 68 | 7 << 84 | 7 << 87, 1 << 73 | f(76, 3), |l| {
        let (a, b) = (l.s[0], l.s[1]);
        let o = if l.i.get(73, 1) == 1 { (a as i32).cmp(&(b as i32)) } else { a.cmp(&b) };
        compare(l.i.get(76, 3) as u64, Some(o)) as u64
    }),
    // Tre numeri e un riporto, che c'è solo col bit 74.
    row("iadd3", 0x010, "-dabcoq", 15 << 77 | 7 << 84, 1 << 74, |l| {
        let (more, minus) = (l.i.get(74, 1) == 1, l.i.neg != [false; 3]);
        assert!(!(l.i.neg[0] && l.i.neg[1]) && (more || l.i.flag == PT | 8) && !(minus && (more || l.i.writes.len() > 1)));
        let v = |k: usize| (if l.i.neg[k] { l.s[k].wrapping_neg() } else { l.s[k] }) as u64;
        v(0) + v(1) + v(2) + l.flag as u64
    }),
    row("lop3", 0x012, "dabc", 7 << 81 | 15 << 87, f(72, 8), |l| {
        let of = |v: u32, on: bool| if on { v } else { !v };
        (0..8).filter(|k| l.i.get(72 + k, 1) == 1).fold(0, |o, k| o | of(l.s[0], k & 4 > 0) & of(l.s[1], k & 2 > 0) & of(l.s[2], k & 1 > 0)) as u64
    }),
    row("imnmx", 0x017, "dabq", 0, 1 << 73, |l| {
        let o = [B::Max, B::Min, B::IMax, B::IMin][2 * l.i.get(73, 1) + l.flag as usize];
        o.eval(l.s[0], l.s[1]) as u64
    }),
    // Il primo operando è la metà bassa, il terzo quella alta.
    row("shf", 0x019, "dabc", 0, f(73, 4) | 1 << 80, |l| {
        let (x, bits) = (l.s[0] as u64 | (l.s[2] as u64) << 32, if l.i.get(74, 1) == 1 { 32 } else { 64 });
        let by = if l.i.get(75, 1) == 1 { l.s[1] % bits } else { l.s[1].min(bits) };
        let v = match (l.i.get(76, 1), l.i.get(73, 1)) {
            (0, _) => x.checked_shl(by).unwrap_or(0),
            (_, 0) => (x as i64 >> by.min(63)) as u64,
            _ => x.checked_shr(by).unwrap_or(0),
        };
        v >> (32 * l.i.get(80, 1)) & 0xffff_ffff
    }),
    row("fmul", 0x020, "-dab", 255 << 64 | 4 << 84, 0, |l| nan(B::FMul.eval(fl(l, 0), fl(l, 1)))),
    Row { forms: &[1], ..row("fadd", 0x021, "-dab", 0, 0, |l| nan(B::FAdd.eval(fl(l, 0), fl(l, 1)))) },
    Row { forms: &[2, 3], ..row("fadd", 0x021, "-dac", 255 << 64, 0, |l| nan(B::FAdd.eval(fl(l, 0), fl(l, 2)))) },
    Row { forms: &[1, 2, 3, 4, 5], ..row("ffma", 0x023, "-dabc", 0, 0, |l| nan(T::FMad.eval(fl(l, 0), fl(l, 1), fl(l, 2)))) },
    Row { forms: &[1, 2, 3, 4, 5], ..row("imad", 0x024, "dabc", 7 << 81 | 15 << 87, 1 << 73, |l| T::Mad.eval(l.s[0], l.s[1], l.s[2]) as u64) },
    row("imad.wide", 0x025, "DabC", 7 << 81 | 15 << 87, 1 << 73, |l| {
        let (a, b) = (l.s[0], l.s[1]);
        let v = if l.i.get(73, 1) == 1 { (a as i32 as i64 * b as i32 as i64) as u64 } else { a as u64 * b as u64 };
        v.wrapping_add(l.s[2] as u64 | (l.high as u64) << 32)
    }),
    // Dov'è il primo uno: il suo posto, o quanto spostare per portarlo in cima.
    row("flo", 0x100, "db", 7 << 81, 1 << 74, |l| match l.s[1].leading_zeros() {
        32 => 0xffff_ffff,
        n => (if l.i.get(74, 1) == 1 { n } else { 31 - n }) as u64,
    }),
    row("brev", 0x101, "db", 0, 0, |l| l.s[1].reverse_bits() as u64),
    row("popc", 0x109, "db", 0, 0, |l| l.s[1].count_ones() as u64),
    row("f2f", 0x104, "db", 0, f(75, 4) | f(84, 2), |l| match (l.i.get(84, 2), l.i.get(75, 2), l.i.get(78, 2)) {
        // Della metà alta non si sa niente.
        (2, 1, 0) => 0xbad0_0000 | if real(l.s[1]).is_nan() { 0x7fff } else { U::FToH.eval(l.s[1]) as u64 },
        (1, 2, 0) => nan(U::HToF.eval(l.s[1] & 0xffff)),
        m => panic!("f2f {m:?}"),
    }),
    row("f2i", 0x105, "db", 2 << 75 | 1 << 77 | 3 << 78 | 2 << 84, 1 << 72, |l| if l.i.get(72, 1) == 1 { U::FToI } else { U::FToU }.eval(l.s[1]) as u64),
    row("i2f", 0x106, "db", 2 << 75 | 2 << 84, 1 << 74, |l| if l.i.get(74, 1) == 1 { U::IToF } else { U::UToF }.eval(l.s[1]) as u64),
    row("frnd", 0x107, "db", 2 << 75 | 2 << 84, f(78, 2), |l| nan([U::FRound, U::FFloor, U::FCeil, U::FTrunc][l.i.get(78, 2)].eval(l.s[1]))),
    row("mufu", 0x108, "db", 0, f(74, 6), |l| match l.i.get(74, 6) {
        2 => nan(U::FExp2.eval(l.s[1])),
        3 => nan(U::FLog2.eval(l.s[1])),
        4 => nan(rcp(l.s[1], l.ulp)),
        5 => nan(U::FRsq.eval(l.s[1])),
        8 => nan(U::FSqrt.eval(l.s[1])),
        o => panic!("mufu {o}"),
    }),
];

const FAR: u128 = 1 << 72 | 1 << 84 | 1 << 91;
const NEAR: u128 = 1 << 91;
const WORD: u128 = 4 << 73;
/// Le altre: nome, bit sempre uguali, che cosa hanno (`place`), bit dei modi.
const OTHERS: &[(&str, u128, &str, u128, Pace)] = &[
    ("s2r", 0x919, "d", f(72, 8), Late),
    ("uldc", 0xab9 | 5 << 73, "", f(16, 6) | f(40, 14), Fixed),
    ("ldg", 0x981 | FAR | WORD | 7 << 81, "dauo", f(64, 4), Late),
    ("stg", 0x986 | FAR | WORD, "abUo", 0, Late),
    ("lds", 0x984 | NEAR | WORD | 63 << 32, "da", 0, Late),
    ("sts", 0x988 | NEAR | WORD | 63 << 64, "ab", 0, Late),
    ("atom", 0x9a8 | FAR | 7 << 81, "dabUo", 1 << 73 | f(87, 4), Late),
    ("red", 0x98e | FAR | 255 << 16, "abUo", 1 << 73 | f(87, 3), Late),
    ("atoms", 0x98c | NEAR | 63 << 64, "dab", 1 << 73 | f(87, 4), Late),
    ("cas", 0x3a9 | 1 << 72 | 7 << 81 | 1 << 84, "dabco", 0, Late),
    ("cass", 0x38d, "dabc", 0, Late),
    ("bclear", 0x355 | 255 << 16 | 1 << 84, "", f(24, 4), Fixed),
    ("bssy", 0x945 | 7 << 87, "m", f(34, 30), Fixed),
    ("bsync", 0x941 | 7 << 87, "m", 0, Fixed),
    ("break", 0x942, "mq", 0, Fixed),
    ("nop", 0x918, "", 0, Fixed),
    ("bra", 0x947 | 7 << 87, "", f(34, 48), Stop),
    ("exit", 0x94d | 7 << 87, "", 0, Stop),
    ("bar", 0xb1d, "", 0, Stop),
    ("membar", 0x992, "", f(76, 3), Stop),
    ("cctl", 0x98f | 255 << 24, "", f(87, 4), Stop),
];
/// Dove sta ogni cosa: registro che riceve, indirizzo, dato, ciò che chi confronta e cambia mette al suo posto, una
/// coppia uguale per tutti (`U` in chi scrive), ordine, incontro, predicato.
fn place(c: char) -> (u32, u32) {
    match c {
        'd' => (16, 8),
        'a' => (24, 8),
        'b' => (32, 8),
        'c' => (64, 8),
        'u' => (32, 6),
        'U' => (64, 6),
        'o' => (77, 4),
        'm' => (16, 4),
        'q' => (87, 4),
        c => panic!("{c}"),
    }
}

/// Bit sempre uguali e bit liberi di un'istruzione di calcolo in una sua forma.
fn shape(r: &Row, form: u128) -> (u128, u128) {
    let has = |c: &str| r.slots.contains(|k| c.contains(k));
    let low = [0, f(32, 8), f(32, 32), f(40, 14), f(32, 32), f(40, 14)][form as usize];
    let (b, c) = if form / 2 == 1 { (f(64, 8), low) } else { (low, f(64, 8)) };
    let sign = 1 << 72 | (form % 2) << 63 | (has("c") as u128) << 75;
    let all = [("dD", f(16, 8)), ("a", f(24, 8)), ("b", b), ("cC", c), ("po", f(81, 3)), ("q", f(87, 4)), ("-", sign)];
    (r.code | form << 9 | r.fixed, all.iter().filter(|(s, _)| has(s)).fold(r.mods, |m, (_, k)| m | k))
}

/// L'istruzione `at` di un programma per un Turing, o con `new` per un Ampere.
fn read(w: u128, at: usize, new: bool) -> Ins {
    let word = w & f(0, 105);
    let get = |lo: u32, n: u32| (w >> lo & f(0, n)) as usize;
    let is = |(fixed, free): (u128, u128)| word & !(free | f(12, 4)) == fixed;
    let mut i = Ins {
        name: "", word, guard: get(12, 4), d: RZ, s: [No; 3], neg: [false; 3], flag: PT | 8, to: 0, eval: |_| panic!("non è un calcolo"),
        pace: Fixed, reads: vec![], writes: vec![], delay: get(105, 4) as u32, bars: [get(110, 3), get(113, 3)], wait: get(116, 6) as u32, gives: get(109, 1) == 1,
    };
    assert_eq!(w >> 122, 0, "registri da riusare");
    let mut found = Vec::new();
    for r in ROWS {
        for form in r.forms.iter().filter(|k| is(shape(r, **k))) {
            found.push(r.name);
            let has = |c: &str| r.slots.contains(|k| c.contains(k));
            let low = [No, Reg(get(32, 8)), Num(get(32, 32) as u32), Arg(get(40, 14)), Num(get(32, 32) as u32), Arg(get(40, 14))][*form as usize];
            let (b, c) = ((low, form % 2 == 1 && get(63, 1) == 1), (Reg(get(64, 8)), get(75, 1) == 1));
            let (b, c) = if form / 2 == 1 { (c, b) } else { (b, c) };
            let all = [("a", (Reg(get(24, 8)), get(72, 1) == 1)), ("b", b), ("cC", c)];
            for (k, (_, (s, neg))) in all.into_iter().enumerate().filter(|(_, (slot, _))| has(slot)) {
                (i.s[k], i.neg[k]) = (s, has("-") && neg);
            }
            if has("dD") {
                i.d = get(16, 8);
            }
            i.writes.push(i.d);
            if has("D") && i.d != RZ {
                assert_eq!(i.d % 2, 0, "coppia storta");
                i.writes.push(i.d + 1);
            }
            if let (true, Reg(c)) = (has("C"), i.s[2]) {
                assert!(c == RZ || c % 2 == 0, "coppia storta");
                i.reads.extend((c != RZ).then_some(c + 1));
            }
            if has("po") {
                i.writes.push(PRED + get(81, 3));
            }
            if has("q") {
                i.flag = get(87, 4);
                i.reads.push(PRED + (i.flag & 7));
            }
            (i.name, i.eval, i.pace) = (r.name, r.eval, if r.code < 0x100 { Fixed } else { Late });
        }
    }
    for (name, fixed, slots, mods, pace) in OTHERS {
        if !is((*fixed, slots.chars().map(place).fold(*mods, |m, (at, n)| m | f(at, n)))) {
            continue;
        }
        found.push(name);
        (i.name, i.pace) = (name, *pace);
        for c in slots.chars() {
            let v = get(place(c).0, place(c).1);
            match c {
                'd' => {
                    i.d = v;
                    i.writes.push(v);
                }
                'a' => i.s[0] = Reg(v),
                'b' => i.s[1] = Reg(v),
                'c' => i.s[2] = Reg(v),
                'u' | 'U' => {
                    assert!(v % 2 == 0 && v < 62, "coppia storta");
                    i.to = v;
                    i.reads.extend([UREG + v, UREG + v + 1]);
                }
                // Da una copia vicina, o fino a tutta la scheda; chi scrive sempre così.
                'o' => assert!(v == if new { 7 } else { 10 } || *name == "ldg" && v == 4, "{name}: ordine {v}"),
                'q' => {
                    i.flag = v;
                    i.reads.push(PRED + (v & 7));
                }
                _ => {}
            }
        }
        match *name {
            "uldc" => {
                assert!(get(16, 6) % 2 == 0 && get(40, 14) % 2 == 0, "coppia storta");
                i.d = UREG + get(16, 6);
                i.writes = vec![i.d, i.d + 1];
                i.s[0] = Arg(get(40, 14));
            }
            "ldg" => {
                i.flag = get(64, 4) ^ 7;
                i.reads.push(PRED + (i.flag & 7));
            }
            "cas" => {
                let a = get(24, 8);
                assert!(a % 2 == 0 && a < RZ, "indirizzo di 64 bit in r{a}");
                i.reads.push(a + 1);
            }
            "membar" => assert!([0, 2].contains(&get(76, 3))),
            "cctl" => assert!([4, 7].contains(&get(87, 4))),
            "bra" | "bssy" => {
                // Parole di 32 bit, contate dall'istruzione dopo.
                let out = if *name == "bra" { 16 } else { 34 };
                let by = ((w >> 34) as i64) << out >> out;
                let to = 4 * (at as i64 + 1) + by;
                assert!(to >= 0 && to % 4 == 0, "salto a {to}");
                i.to = to as usize / 4;
            }
            _ => {}
        }
    }
    assert_eq!(found.len(), 1, "{w:#034x}: {found:?}");
    i.reads.extend(i.s.iter().filter_map(|s| if let Reg(r) = s { Some(*r) } else { None }));
    for r in [&mut i.reads, &mut i.writes] {
        r.retain(|r| ![RZ, PRED + PT, UZ].contains(r));
    }
    i
}

/// Un programma, un'istruzione ogni quattro parole.
pub fn decode(code: &[u32], new: bool) -> Vec<Ins> {
    let (all, rest) = code.as_chunks::<4>();
    assert!(rest.is_empty());
    let out: Vec<Ins> = all.iter().enumerate().map(|(at, w)| read(w.iter().rev().fold(0, |v, w| v << 32 | *w as u128), at, new)).collect();
    for (at, i) in out.iter().enumerate() {
        let least = match i.name {
            "bar" | "membar" => 6,
            "cctl" => 11,
            "bra" | "exit" | "bsync" => 5,
            _ => 1,
        };
        assert!(i.delay >= least, "{at} {i}: ci vogliono {least} cicli");
        assert!(least < 6 || out[at + 1].name == "nop" && out[at + 1].delay == 2, "{at} {i}: poi ci vogliono due cicli di niente");
        assert!(!matches!(i.name, "bra" | "bssy") || i.to < out.len());
        assert_eq!(i.gives, matches!(i.name, "bar" | "bsync"));
    }
    assert!(out.last().is_some_and(|i| i.name == "exit" && i.guard == PT), "un programma che non finisce");
    // Intorno a una barriera si fa come NAK: ciò che si è scritto esce fino a tutta la scheda, e dopo le copie vicine si
    // dimenticano. A chi usa solo la memoria del blocco basta che lo sappia il gruppo.
    let far = out.iter().any(|i| matches!(i.name, "ldg" | "stg" | "atom" | "red" | "cas"));
    let is = |at: usize, name, lo, v| out[at].name == name && out[at].get(lo, 3) == v;
    for at in (0..out.len()).filter(|at| out[*at].name == "bar") {
        assert!(is(at - 2, "membar", 76, 2 * far as usize), "{at}: una barriera che non aspetta la memoria");
        assert!(!far || is(at - 4, "cctl", 87, 7) && is(at + 2, "cctl", 87, 4), "{at}: una barriera con le copie vecchie");
    }
    // Una copia vicina vale per tutto il lancio: dopo una barriera la memoria può cambiare, anche sotto un altro nome.
    assert!(!out.iter().any(|i| i.name == "bar") || !out.iter().any(|i| i.name == "ldg" && i.get(77, 4) == 4), "una copia vecchia");
    out
}

/// Un programma per un Turing dalla memoria, come `warp::fetch`.
pub fn fetch(mut next: impl FnMut() -> [u32; 4]) -> Vec<u32> {
    let (mut code, mut far, mut end) = (vec![], 0, None);
    while end.is_none_or(|e| e < far) {
        let (w, at) = (next(), code.len() / 4);
        let i = read(w.iter().rev().fold(0, |v, w| v << 32 | *w as u128), at, false);
        far = far.max(i.to * matches!(i.name, "bra" | "bssy") as usize);
        end = if i.name == "exit" && i.guard == PT { Some(at) } else { end };
        code.extend(w);
    }
    code
}

impl fmt::Display for Ins {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let pred = |p: usize| format!("{}p{}", if p & 8 > 0 { "!" } else { "" }, p & 7);
        if self.guard != PT {
            write!(f, "@{} ", pred(self.guard))?;
        }
        let reg = |r: usize| match r {
            RZ => "rz".into(),
            UREG.. => format!("u{}", r - UREG),
            PRED.. => pred(r - PRED),
            _ => format!("r{r}"),
        };
        let s = self.s.iter().zip(self.neg).filter(|(s, _)| **s != No).map(|(s, n)| {
            let s = match s {
                Reg(r) => reg(*r),
                Arg(w) => format!("c[{w}]"),
                Num(v) => format!("{v:#x}"),
                No => String::new(),
            };
            if n { format!("-{s}") } else { s }
        });
        let all: Vec<String> = self.writes.iter().map(|r| reg(*r)).chain(s).collect();
        write!(f, "{} {}", self.name, all.join(", "))?;
        if self.flag != PT | 8 {
            write!(f, ", {}", pred(self.flag))?;
        }
        match self.name {
            "bra" => write!(f, " -> {}", self.to)?,
            "bssy" => write!(f, " b{} -> {}", self.get(16, 4), self.to)?,
            "bsync" | "break" => write!(f, " b{}", self.get(16, 4))?,
            "bclear" => write!(f, " b{}", self.get(24, 4))?,
            _ => {}
        }
        write!(f, "   {:x} [{} {:?} {:06b}]", self.word >> 72, self.delay, self.bars, self.wait)
    }
}

/// Fili che vanno insieme, col loro tempo.
#[derive(Clone)]
struct Team {
    on: u32,
    pc: usize,
    /// L'incontro dove aspettano.
    wait: Option<usize>,
    /// Che ora è; da quando ogni cosa si può leggere, quando è stata letta, e i gettoni di chi la sta scrivendo o
    /// leggendo.
    clock: u32,
    ready: [u32; ALL],
    seen: [u32; ALL],
    coming: [u8; ALL],
    held: [u8; ALL],
    bars: [Option<u32>; 6],
}

impl Team {
    /// Le regole del tempo. Un predicato decide se un'istruzione si esegue tredici cicli dopo che è stato scritto, ma
    /// un calcolo lo legge dopo quattro.
    fn time(&mut self, i: &Ins) {
        let (now, guard) = (self.clock, PRED + (i.guard & 7));
        for k in lanes(i.wait) {
            assert!(self.bars[k].take().is_none_or(|since| now >= since + 2), "gettone {k} aspettato troppo presto");
            self.coming.iter_mut().chain(&mut self.held).for_each(|b| *b &= !(1 << k));
        }
        let calc = i.pace == Fixed && i.name != "break";
        assert!(guard == PRED + PT || now >= self.ready[guard], "{i}: il predicato non è ancora arrivato");
        for r in &i.reads {
            let early = if calc && (PRED..UREG).contains(r) { 9 } else { 0 };
            assert!(self.coming[*r] == 0 && now + early >= self.ready[*r], "{i}: {r} usato prima che arrivi");
        }
        for r in &i.writes {
            // Un predicato si riscrive dopo due cicli.
            let gone = if (PRED..UREG).contains(r) { now + 11 >= self.ready[*r] } else { now >= self.ready[*r] && now >= self.seen[*r] + 1 + (i.pace == Late) as u32 };
            assert!(self.coming[*r] == 0 && self.held[*r] == 0 && gone, "{i}: {r} scritto mentre qualcuno lo usa");
            assert!(now > self.seen[*r]);
        }
        let own = i.bars.map(|k| k != 7);
        assert_eq!(own, [i.pace == Late && !i.writes.is_empty(), i.pace == Late && i.writes.is_empty()], "{i}: gettoni di chi non ne ha bisogno");
        for k in i.bars.into_iter().filter(|k| *k != 7) {
            assert!(self.bars[k].replace(now).is_none(), "{i}: gettone preso due volte");
            i.writes.iter().for_each(|r| self.coming[*r] |= 1 << k);
            i.reads.iter().for_each(|r| self.held[*r] |= 1 << k);
        }
        i.reads.iter().chain((guard != PRED + PT).then_some(&guard)).for_each(|r| self.seen[*r] = now);
        if i.pace == Fixed {
            i.writes.iter().for_each(|r| self.ready[*r] = now + if (PRED..UREG).contains(r) { 13 } else { 6 });
        }
        assert!(i.pace != Stop || self.bars == [None; 6], "{i}: qualcosa è ancora in viaggio");
        self.clock += i.delay;
    }

    /// Due squadre ne fanno una: di ogni cosa vale il ritardo più lungo.
    fn join(&mut self, mut o: Team) {
        assert_eq!(self.pc, o.pc, "si aspettano in due posti diversi");
        let clock = self.clock.max(o.clock);
        for t in [&mut *self, &mut o] {
            let by = clock - t.clock;
            t.ready.iter_mut().chain(&mut t.seen).chain(t.bars.iter_mut().flatten()).for_each(|v| *v += by);
            t.clock = clock;
        }
        for r in 0..ALL {
            self.ready[r] = self.ready[r].max(o.ready[r]);
            self.seen[r] = self.seen[r].max(o.seen[r]);
            self.coming[r] |= o.coming[r];
            self.held[r] |= o.held[r];
        }
        self.bars.iter_mut().zip(o.bars).for_each(|(a, b)| *a = (*a).max(b));
        self.on |= o.on;
    }
}

/// Una fila di trentadue fili.
pub struct Warp {
    v: Vec<[u32; 32]>,
    u: [u32; 64],
    /// I predicati, un bit per filo.
    p: [u32; 8],
    /// Numero nel gruppo e gruppo; fili che ci sono.
    id: [u32; 2],
    alive: u32,
    teams: Vec<Team>,
    /// Gli incontri: chi si aspetta e dove. Niente, finché il registro non è stato svuotato.
    meets: [Option<(u32, usize)>; 16],
    /// Si sono già incontrati tutti: prima, la memoria del blocco può essere ancora di chi c'era prima.
    met: bool,
    /// Parole dei buffer già lette da una copia vicina: finché non si dimenticano si rileggono da qui.
    near: HashMap<u64, u32>,
    dice: u32,
    pub count: usize,
}

/// Un gruppo: le file vanno avanti da una barriera all'altra.
pub fn group(code: &[Ins], all: &mut [Warp], m: &mut Ram) {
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
    /// Parte con `on` fili e `regs` registri per filo, due dei quali se li tiene la scheda; dentro c'è quello che ha
    /// lasciato chi c'era prima.
    pub fn new(regs: usize, on: u32, id: [u32; 2]) -> Warp {
        let junk = |k: usize| (k as u32 ^ id[1] << 9 ^ id[0] << 20).wrapping_mul(0x9e37_79b9).rotate_left(13);
        let mut p = core::array::from_fn(|k| junk(!k));
        p[PT] = !0;
        let one = Team { on, pc: 0, wait: None, clock: 100, ready: [0; ALL], seen: [0; ALL], coming: [0; ALL], held: [0; ALL], bars: [None; 6] };
        Warp {
            v: (0..regs - 2).map(|r| core::array::from_fn(|l| junk(r * 32 + l))).collect(),
            u: core::array::from_fn(|k| if k == 63 { 0 } else { junk(k << 16) }),
            p, id, alive: on, teams: vec![one], meets: [None; 16], met: false, near: HashMap::new(), dice: id[1] * 77 + id[0], count: 0,
        }
    }

    /// I fili per cui un predicato è vero; con `8`, falso.
    fn yes(&self, p: usize) -> u32 {
        self.p[p & 7] ^ if p & 8 > 0 { !0 } else { 0 }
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
        let flag = self.yes(i.flag);
        let mut out = [0; 32];
        for l in lanes(on) {
            let s = i.s.map(|s| self.get(s, l, m));
            let high = if let (Reg(r), "imad.wide") = (i.s[2], i.name) { self.get(Reg(if r == RZ { r } else { r + 1 }), l, m) } else { 0 };
            out[l] = (i.eval)(&Lane { i, s, high, flag: flag >> l & 1 == 1, ulp: m.ulp, id: [32 * self.id[0] + l as u32, self.id[1]] });
        }
        for l in lanes(on) {
            for r in &i.writes {
                match *r {
                    p @ PRED.. => {
                        // Un confronto, o il riporto di una somma.
                        let v = if i.d == RZ { out[l] } else { (out[l] >> 32).min(1) };
                        self.p[p - PRED] = self.p[p - PRED] & !(1 << l) | (v as u32 & 1) << l;
                    }
                    r => self.v[r][l] = (out[l] >> if r == i.d { 0 } else { 32 }) as u32,
                }
            }
        }
    }

    fn memory(&mut self, i: &Ins, on: u32, m: &mut Ram) {
        let near = matches!(i.name, "lds" | "sts" | "atoms" | "cass");
        let (load, store, cas) = (i.name.starts_with("ld"), i.name.starts_with("st"), i.name.starts_with("cas"));
        let how = match (i.name, i.get(73, 1)) {
            ("atom" | "atoms", s) => Some((i.get(87, 4), s)),
            ("red", s) => Some((i.get(87, 3), s)),
            _ => None,
        };
        let how = how.map_or(AtomOp::Swap, |how| match how {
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
        });
        assert!(!near || self.met, "la memoria del blocco prima di un incontro");
        let go = if i.name == "ldg" { self.yes(i.flag) } else { !0 };
        for l in lanes(on) {
            let me = 32 * self.id[0] as usize + l;
            let low = self.get(i.s[0], l, m) as u64;
            let at = match i.name {
                _ if near => low,
                "cas" => {
                    let Reg(a) = i.s[0] else { panic!() };
                    low | (self.v[a + 1][l] as u64) << 32
                }
                _ => low + (self.u[i.to] as u64 | (self.u[i.to + 1] as u64) << 32),
            };
            if go >> l & 1 == 0 {
                self.v[i.d][l] = 0;
                continue;
            }
            let (old, new) = if cas { (self.get(i.s[1], l, m), self.get(i.s[2], l, m)) } else { (0, self.get(i.s[1], l, m)) };
            assert_eq!(at % 4, 0, "indirizzo storto");
            if let Some((who, atom)) = m.fresh.get(&at) {
                assert!(*who == me || *atom && !load && !store, "{at:#x} non è ancora arrivata agli altri");
            }
            let v = if near {
                *m.shared.get(at as usize / 4).expect("fuori dalla memoria del blocco")
            } else if load && i.get(77, 4) == 4 {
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
                m.fresh.insert(at, (me, !store));
            }
            if !i.writes.is_empty() {
                self.v[i.d][l] = v;
            }
        }
    }

    /// Va avanti fino a una barriera (vero) o alla fine.
    fn run(&mut self, code: &[Ins], m: &mut Ram) -> bool {
        for _ in 0..400_000 {
            // Chi va avanti lo decide la scheda: chi capita, o sempre la stessa squadra finché può. In ogni fila a modo suo.
            let free = self.teams.iter().filter(|t| t.wait.is_none()).count();
            if free == 0 {
                assert!(self.teams.is_empty(), "tutti aspettano qualcuno che non arriva");
                return false;
            }
            self.dice = self.dice.wrapping_mul(0x915f_77f5).wrapping_add(1);
            let pick = [self.dice as usize >> 8, 0, free - 1][(self.id[0] + self.id[1]) as usize % 3] % free;
            let t = (0..self.teams.len()).filter(|t| self.teams[*t].wait.is_none()).nth(pick).unwrap();
            if self.step(t, code, m) {
                return true;
            }
        }
        panic!("programma senza fine");
    }

    /// Un'istruzione della squadra `t`.
    fn step(&mut self, t: usize, code: &[Ins], m: &mut Ram) -> bool {
        let team = &mut self.teams[t];
        let i = &code[team.pc];
        team.time(i);
        team.pc += 1;
        self.count += 1;
        let (all, pc) = (team.on, team.pc);
        let on = all & self.yes(i.guard);
        assert!(i.reads.iter().chain(&i.writes).all(|r| *r >= PRED || *r < self.v.len()), "registri fuori dal numero chiesto");
        assert!(i.guard == PT || !matches!(i.name, "bclear" | "bssy" | "bsync" | "break" | "nop" | "bar" | "membar" | "cctl" | "uldc"));
        let meet = i.get(16, 4);
        match i.name {
            "nop" => {}
            "uldc" => {
                assert_eq!(all, self.alive, "un registro di tutti cambiato solo da qualcuno");
                let Arg(w) = i.s[0] else { panic!() };
                self.u[i.d - UREG..][..2].copy_from_slice(&m.args[w..w + 2]);
            }
            "bclear" => {
                let b = &mut self.meets[i.get(24, 4)];
                assert!(b.is_none_or(|(who, _)| who & !all == 0), "{i}: qualcuno si aspetta ancora lì");
                *b = Some((0, 0));
            }
            "bssy" => {
                assert_eq!(self.meets[meet], Some((0, 0)), "{i}: un incontro non svuotato");
                self.meets[meet] = Some((all, i.to));
            }
            "bsync" => {
                let (who, to) = self.meets[meet].expect("un incontro che non c'è");
                assert!(all & !who == 0 && to == pc, "{i}: qualcuno non è atteso qui");
                self.teams[t].wait = Some(meet);
            }
            "break" => {
                let off = all & self.yes(i.flag);
                let (who, _) = self.meets[meet].as_mut().expect("un incontro che non c'è");
                assert_eq!(off & !*who, 0, "{i}: chi se ne va non era atteso");
                *who &= !off;
            }
            "bra" if on == all => self.teams[t].pc = i.to,
            "bra" => {
                if on != 0 {
                    let team = &mut self.teams[t];
                    team.on &= !on;
                    let far = Team { on, pc: i.to, ..team.clone() };
                    self.teams.push(far);
                }
            }
            "exit" => {
                self.alive &= !on;
                self.teams[t].on &= !on;
                self.meets.iter_mut().flatten().for_each(|b| b.0 &= !on);
                self.teams.retain(|t| t.on != 0);
            }
            "membar" => {
                // Fino al gruppo la memoria del blocco, fino a tutta la scheda anche i buffer.
                let (me, far) = (self.id[0] as usize, i.get(76, 3) == 2);
                m.fresh.retain(|at, (who, _)| *who / 32 != me || all >> (*who % 32) & 1 == 0 || !far && *at >= 1 << 32);
            }
            "cctl" if i.get(87, 4) == 4 => {
                self.near.clear();
                m.far.forget();
            }
            "cctl" => {}
            "bar" => {
                assert_eq!(all, self.alive, "una barriera senza tutti");
                return true;
            }
            "ldg" | "stg" | "lds" | "sts" | "atom" | "red" | "atoms" | "cas" | "cass" => self.memory(i, on, m),
            "s2r" => {
                for l in lanes(on) {
                    self.v[i.d][l] = match i.get(72, 8) {
                        0x21 => 32 * self.id[0] + l as u32,
                        0x25 => self.id[1],
                        o => panic!("s2r {o:#x}"),
                    };
                }
            }
            _ => self.calc(i, on, m),
        }
        // Chi se ne va può essere l'ultimo che mancava.
        if matches!(i.name, "bsync" | "break" | "exit") {
            for b in 0..16 {
                let here = self.teams.iter().filter(|t| t.wait == Some(b)).fold(0, |m, t| m | t.on);
                if here != 0 && self.meets[b].is_some_and(|(who, _)| who == here) {
                    let (wait, rest) = std::mem::take(&mut self.teams).into_iter().partition(|t| t.wait == Some(b));
                    self.teams = rest;
                    let wait: Vec<Team> = wait;
                    let mut one = wait.into_iter().reduce(|mut a, b| { a.join(b); a }).unwrap();
                    one.wait = None;
                    self.teams.push(one);
                    self.meets[b] = None;
                    self.met |= here == self.alive;
                }
            }
        }
        false
    }
}
