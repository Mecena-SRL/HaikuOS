//! Simulatore di un gruppo di fili Adreno 3xx: legge istruzioni e attese dai bit e tiene il tempo al
//! posto della scheda, che non controlla niente. Ferma la prova se un dato si usa prima che arrivi, se
//! dei fili si ritrovano dove manca il segno, se si esce dalla memoria o se un bit non è quello che
//! deve essere. Ciò che nessuno ha mai scritto di questa scheda dà un numero qualsiasi.
#![allow(dead_code)]
use haiku_gpu::{AtomOp, UnOp as U};
use std::{collections::HashMap, fmt};

/// Un operando: niente, registro, parola delle costanti, valore.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Src {
    No,
    Reg(usize),
    Arg(usize),
    Num(u32),
}
use Src::*;

/// Un'istruzione, letta dai bit.
#[derive(Clone)]
pub struct Ins {
    pub name: &'static str,
    /// Famiglia: 0 salti, da 1 a 3 calcoli, 4 funzioni, 6 memoria, 7 attese tra i fili.
    kind: usize,
    pub d: Option<usize>,
    pub s: [Src; 3],
    /// Di quali operandi si prende il valore assoluto, e poi l'opposto.
    abs: [bool; 2],
    neg: [bool; 2],
    eval: Eval,
    /// Confronto, tipo dei dati di un'atomica, salto alla rovescia.
    how: usize,
    /// Dove salta.
    pub to: usize,
    /// Quante volte si ripete.
    pub times: u64,
    /// Aspetta le funzioni e chi legge, aspetta la memoria, qui arrivano dei fili.
    ss: bool,
    sy: bool,
    jp: bool,
}

/// Ciò che serve a un filo per un calcolo: operandi, confronto, precisione della scheda.
struct Lane {
    s: [u32; 3],
    how: usize,
    ulp: i32,
}
type Eval = fn(&Lane) -> u32;
const NONE: Eval = |_| panic!("non è un calcolo");

const FLAG: usize = 0xf8;
const F32: usize = 1;
const U32: usize = 3;
const S32: usize = 5;

const fn f(lo: u32, bits: u32) -> u64 {
    ((1 << bits) - 1) << lo
}
fn lanes(m: u32) -> impl Iterator<Item = usize> {
    (0..16).filter(move |l| m >> l & 1 == 1)
}
fn real(v: u32) -> f32 {
    f32::from_bits(v)
}
/// Un numero qualsiasi, ma sempre lo stesso.
fn junk(v: u32) -> u32 {
    (v ^ 0x5bd1_e995).wrapping_mul(0x9e37_79b9).rotate_left(13)
}
/// Un float che la scheda dà a meno di qualche ultimo bit; se è minuscolo, allora vale zero.
fn near(x: f32, ulp: i32) -> u32 {
    let v = x.to_bits();
    let w = v.wrapping_add_signed(ulp);
    match x.is_normal() && real(w).is_normal() {
        true => w,
        false if ulp != 0 && x.is_subnormal() => v & 1 << 31,
        false => v,
    }
}
/// Da intero a float: se non ci sta, con `ulp` a zero al più vicino, se no verso lo zero.
fn whole(v: i64, ulp: i32) -> u32 {
    let x = v as f32;
    if ulp != 0 && (x as i64).abs() > v.abs() { x.to_bits() - 1 } else { x.to_bits() }
}
fn compare(l: &Lane, o: Option<std::cmp::Ordering>) -> u32 {
    use std::cmp::Ordering::*;
    (match l.how {
        0 => o == Some(Less),
        1 => matches!(o, Some(Less | Equal)),
        2 => o == Some(Greater),
        3 => matches!(o, Some(Greater | Equal)),
        4 => o == Some(Equal),
        5 => o != Some(Equal),
        h => panic!("confronto {h}"),
    }) as u32
}
fn low(v: u32) -> u32 {
    v & 0xff_ffff
}
/// Un float a intero, se ci sta.
fn trunc(v: u32, from: f64, to: f64) -> u32 {
    let x = (real(v) as f64).trunc();
    if x >= from && x < to { x as i64 as u32 } else { junk(v) }
}

/// Conversioni: da che tipo a che tipo.
const COV: &[(&str, usize, usize, Eval)] = &[
    ("mov", U32, U32, |l| l.s[0]),
    ("cov.u32f32", U32, F32, |l| whole(l.s[0] as i64, l.ulp)),
    ("cov.s32f32", S32, F32, |l| whole(l.s[0] as i32 as i64, l.ulp)),
    ("cov.f32u32", F32, U32, |l| trunc(l.s[0], 0.0, 4294967296.0)),
    ("cov.f32s32", F32, S32, |l| trunc(l.s[0], -2147483648.0, 2147483648.0)),
];

/// Calcoli a uno e due operandi. Mancano apposta quelli che su questa scheda non funzionano (contare i
/// bit, rovesciarli) o che non si sa come trattano i casi difficili (minimo e massimo tra float).
const TWO: &[(&str, usize, usize, Eval)] = &[
    ("add.f", 0, 2, |l| (real(l.s[0]) + real(l.s[1])).to_bits()),
    ("mul.f", 3, 2, |l| (real(l.s[0]) * real(l.s[1])).to_bits()),
    ("cmps.f", 5, 2, |l| compare(l, real(l.s[0]).partial_cmp(&real(l.s[1])))),
    ("floor.f", 9, 1, |l| real(l.s[0]).floor().to_bits()),
    ("ceil.f", 10, 1, |l| real(l.s[0]).ceil().to_bits()),
    ("rndne.f", 11, 1, |l| real(l.s[0]).round_ties_even().to_bits()),
    ("trunc.f", 13, 1, |l| real(l.s[0]).trunc().to_bits()),
    ("add.u", 16, 2, |l| l.s[0].wrapping_add(l.s[1])),
    ("sub.u", 18, 2, |l| l.s[0].wrapping_sub(l.s[1])),
    ("cmps.u", 20, 2, |l| compare(l, Some(l.s[0].cmp(&l.s[1])))),
    ("cmps.s", 21, 2, |l| compare(l, Some((l.s[0] as i32).cmp(&(l.s[1] as i32))))),
    ("min.u", 22, 2, |l| l.s[0].min(l.s[1])),
    ("min.s", 23, 2, |l| (l.s[0] as i32).min(l.s[1] as i32) as u32),
    ("max.u", 24, 2, |l| l.s[0].max(l.s[1])),
    ("max.s", 25, 2, |l| (l.s[0] as i32).max(l.s[1] as i32) as u32),
    ("and.b", 28, 2, |l| l.s[0] & l.s[1]),
    ("or.b", 29, 2, |l| l.s[0] | l.s[1]),
    ("not.b", 30, 1, |l| !l.s[0]),
    ("xor.b", 31, 2, |l| l.s[0] ^ l.s[1]),
    ("mul.u24", 48, 2, |l| low(l.s[0]).wrapping_mul(low(l.s[1]))),
    ("mull.u", 50, 2, |l| (l.s[0] & 0xffff) * (l.s[1] & 0xffff)),
    ("clz.b", 53, 1, |l| l.s[0].leading_zeros()),
    ("shl.b", 54, 2, |l| l.s[0] << (l.s[1] & 31)),
    ("shr.b", 55, 2, |l| l.s[0] >> (l.s[1] & 31)),
    ("ashr.b", 56, 2, |l| (l.s[0] as i32 >> (l.s[1] & 31)) as u32),
];

const THREE: &[(&str, usize, Eval)] = &[
    ("madsh.m16", 3, |l| ((l.s[0] & 0xffff) * (l.s[1] >> 16) << 16).wrapping_add(l.s[2])),
    ("mad.u24", 4, |l| low(l.s[0]).wrapping_mul(low(l.s[1])).wrapping_add(l.s[2])),
    ("mad.f32", 7, |l| (real(l.s[0]) * real(l.s[1]) + real(l.s[2])).to_bits()),
    ("sel.b32", 9, |l| if l.s[1] != 0 { l.s[0] } else { l.s[2] }),
];

const FUNC: &[(&str, usize, Eval)] = &[
    ("rcp", 0, |l| near(1.0 / real(l.s[0]), l.ulp)),
    ("rsq", 1, |l| near(real(U::FRsq.eval(l.s[0])), l.ulp)),
    ("log2", 2, |l| near(real(U::FLog2.eval(l.s[0])), l.ulp)),
    ("exp2", 3, |l| near(real(U::FExp2.eval(l.s[0])), l.ulp)),
    ("sqrt", 6, |l| near(real(U::FSqrt.eval(l.s[0])), l.ulp)),
];

/// Atomiche, nell'ordine dei loro numeri da 16.
const ATOMS: [(&str, Option<AtomOp>); 11] = [
    ("add", Some(AtomOp::Add)),
    ("sub", None),
    ("xchg", Some(AtomOp::Swap)),
    ("inc", None),
    ("dec", None),
    ("cmpxchg", None),
    ("min", Some(AtomOp::Min)),
    ("max", Some(AtomOp::Max)),
    ("and", Some(AtomOp::And)),
    ("or", Some(AtomOp::Or)),
    ("xor", Some(AtomOp::Xor)),
];

/// L'istruzione `at` di un programma.
pub fn read(w: u64, at: usize) -> Ins {
    let get = |lo: u32, n: u32| (w >> lo & f(0, n)) as usize;
    let kind = get(61, 3);
    let mut i = Ins { name: "", kind, d: None, s: [No; 3], abs: [false; 2], neg: [false; 2], eval: NONE, how: 0, to: 0, times: 1, ss: false, sy: get(60, 1) == 1, jp: false };
    // I bit che questa istruzione può avere, e quelli che deve avere.
    let (mut free, mut must) = (1 << 60, (kind as u64) << 61);
    if kind != 6 {
        (i.ss, i.jp) = (get(44, 1) == 1, get(59, 1) == 1);
        free |= 1 << 44 | 1 << 59;
    }
    if !matches!(kind, 0 | 7) {
        i.d = Some(get(32, 8));
        free |= f(32, 8);
    }
    // Un operando di 16 bit: registro, costante, valore breve.
    let short = |lo: u32, float: bool| match get(lo + 11, 3) {
        0 => (Reg(get(lo, 8)), f(lo, 8), 0),
        2 => (Arg(get(lo, 11)), f(lo, 11), 1 << (lo + 12)),
        4 => {
            let v = (get(lo, 11) as i32) << 21 >> 21;
            assert!(!float && v.abs() < 512, "valore breve {v}");
            (Num(v as u32), f(lo, 11), 1 << (lo + 13))
        }
        5 => {
            assert!(float, "un float in un conto tra interi");
            let table = [0.0f32, 0.5, 1.0, 2.0, 2.718_281_7, 3.141_592_7, 0.318_309_9, 0.693_147_2, 1.442_695, 0.301_03, 3.321_928, 4.0];
            (Num(table[get(lo, 10)].to_bits()), f(lo, 10), 1 << (lo + 13) | 1 << (lo + 11))
        }
        k => panic!("operando {k}"),
    };
    match kind {
        0 => {
            i.name = match get(55, 4) {
                0 => "nop",
                1 => "br",
                2 => "jump",
                6 => "end",
                k => panic!("salto {k}"),
            };
            must |= (get(55, 4) as u64) << 55;
            match i.name {
                "nop" => {
                    i.times = 1 + get(40, 3) as u64;
                    assert!(i.times <= 6);
                    free |= f(40, 3);
                }
                "br" | "jump" => {
                    // Questa scheda guarda 16 bit, chi scrive le istruzioni ne riempie 32.
                    let by = get(0, 32) as u32 as i32;
                    assert!(by == by as i16 as i32, "salto di {by}");
                    i.to = at.wrapping_add_signed(by as isize);
                    free |= f(0, 32);
                    if i.name == "br" {
                        (i.s[0], i.how) = (Reg(FLAG), get(52, 1));
                        free |= 1 << 52;
                    }
                }
                _ => {}
            }
        }
        1 => {
            let c = COV.iter().find(|c| (c.1, c.2) == (get(50, 3), get(46, 3))).expect("conversione");
            (i.name, i.eval) = (c.0, c.3);
            must |= (c.1 as u64) << 50 | (c.2 as u64) << 46 | (get(53, 2) as u64) << 53;
            let (s, bits) = match get(53, 2) {
                0 => (Reg(get(0, 8)), f(0, 8)),
                1 => (Arg(get(0, 11)), f(0, 11)),
                2 => (Num(get(0, 32) as u32), f(0, 32)),
                k => panic!("operando {k}"),
            };
            i.s[0] = s;
            free |= bits;
        }
        2 => {
            let c = TWO.iter().find(|c| c.1 == get(53, 6)).unwrap_or_else(|| panic!("calcolo {}", get(53, 6)));
            (i.name, i.eval) = (c.0, c.3);
            must |= (c.1 as u64) << 53 | 1 << 52;
            for k in 0..c.2 {
                let (s, bits, fixed) = short(16 * k as u32, c.1 < 16);
                i.s[k] = s;
                free |= bits;
                must |= fixed;
            }
            if c.1 < 16 {
                for k in 0..c.2 {
                    (i.neg[k], i.abs[k]) = (get(14 + 16 * k as u32, 1) == 1, get(15 + 16 * k as u32, 1) == 1);
                    free |= f(14 + 16 * k as u32, 2);
                }
            }
            if c.0.starts_with("cmps") {
                i.how = get(48, 3);
                free |= f(48, 3);
            }
            assert!(!matches!(i.s, [Arg(_), Arg(_), _] | [Num(_), Num(_), _]), "due costanti dello stesso tipo");
        }
        3 => {
            let c = THREE.iter().find(|c| c.1 == get(55, 4)).unwrap_or_else(|| panic!("calcolo {}", get(55, 4)));
            (i.name, i.eval) = (c.0, c.2);
            must |= (c.1 as u64) << 55;
            i.s[1] = Reg(get(47, 8));
            free |= f(47, 8);
            for (k, lo) in [(0, 0), (2, 16)] {
                let (s, bits, fixed) = short(lo, false);
                assert!(!matches!(s, Num(_)), "un valore breve in un conto a tre");
                i.s[k] = s;
                free |= bits;
                must |= fixed;
            }
        }
        4 => {
            let c = FUNC.iter().find(|c| c.1 == get(53, 6)).expect("funzione");
            (i.name, i.eval, i.s[0]) = (c.0, c.2, Reg(get(0, 8)));
            must |= (c.1 as u64) << 53 | 1 << 52;
            free |= f(0, 8);
        }
        6 => {
            let op = get(54, 5);
            i.how = get(49, 3);
            must |= (op as u64) << 54 | (i.how as u64) << 49;
            match op {
                0 => {
                    (i.name, i.s[0]) = ("ldg", Reg(get(14, 8)));
                    must |= 1 | 1 << 23 | 1 << 24;
                    free |= f(14, 8);
                }
                3 => {
                    (i.name, i.d, i.s) = ("stg", None, [Reg(get(41, 8)), Reg(get(1, 8)), No]);
                    must |= 1 << 23 | 1 << 24 | 1 << 40;
                    free = free & !f(32, 8) | f(41, 8) | f(1, 8);
                }
                16..=26 => {
                    i.name = ATOMS[op - 16].0;
                    let v = get(24, 8);
                    i.s = [Reg(get(14, 8)), Reg(v), if op == 21 { Reg(v + 1) } else { No }];
                    must |= 1 | 1 << 52;
                    free |= f(14, 8) | f(24, 8);
                }
                k => panic!("memoria {k}"),
            }
            assert!(i.how == U32 || i.how == S32 && matches!(op, 22 | 23), "tipo {}", i.how);
        }
        7 => {
            let op = get(55, 4);
            (i.name, must) = match op {
                0 => ("bar", must | 1 << 49 | 3 << 53),
                1 => ("fence", must | 1 << 55 | 1 << 49 | 15 << 51),
                k => panic!("attesa {k}"),
            };
        }
        k => panic!("famiglia {k}"),
    }
    assert_eq!(w & !free, must, "{w:#018x}: bit che «{}» non ha", i.name);
    i
}

/// Un programma: a quattro istruzioni per volta, e quattro vuote dopo la fine.
pub fn decode(code: &[u32]) -> Vec<Ins> {
    assert_eq!(code.len() % 8, 0);
    let out: Vec<Ins> = code.chunks(2).enumerate().map(|(at, w)| read(w[0] as u64 | (w[1] as u64) << 32, at)).collect();
    let end = out.iter().position(|i| i.name == "end").expect("manca la fine");
    assert!(out.len() >= end + 5 && out[end + 1..].iter().all(|i| i.name == "nop"));
    assert!(out.iter().all(|i| i.to <= end));
    out
}

impl fmt::Display for Ins {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mark = |on: bool, s: &'static str| if on { s } else { "" };
        write!(f, "{}{}{}", mark(self.sy, "(sy)"), mark(self.ss, "(ss)"), mark(self.jp, "(jp)"))?;
        write!(f, "{}", self.name)?;
        if self.name.starts_with("cmps") {
            write!(f, ".{}", ["lt", "le", "gt", "ge", "eq", "ne"][self.how])?;
        }
        let reg = |r: usize| if r == FLAG { "p0.x".into() } else { format!("r{}.{}", r / 4, ["x", "y", "z", "w"][r % 4]) };
        let d = self.d.map(reg).into_iter();
        let s = (0..3).filter(|k| self.s[*k] != No).map(|k| {
            let sign = [mark(k < 2 && self.neg[k], "-"), mark(k < 2 && self.abs[k], "abs ")].concat();
            sign + &match self.s[k] {
                Reg(r) => reg(r),
                Arg(w) => format!("c[{w}]"),
                Num(v) => format!("{v:#x}"),
                No => String::new(),
            }
        });
        write!(f, " {}", d.chain(s).collect::<Vec<_>>().join(", "))?;
        match self.name {
            "br" | "jump" => write!(f, "{} -> {}", mark(self.how == 1, " !"), self.to),
            "nop" if self.times > 1 => write!(f, "x{}", self.times),
            _ => Ok(()),
        }
    }
}

/// La memoria della scheda, una parola per volta; `atom`: per un'atomica.
pub trait Far {
    fn load(&mut self, at: u32, atom: bool) -> u32;
    fn store(&mut self, at: u32, v: u32, atom: bool);
}

/// La memoria che vede un gruppo.
pub struct Ram<'a> {
    /// Le costanti del lancio; quella di posto tre è l'indirizzo della parola che nessuno legge.
    pub args: Vec<u32>,
    pub far: &'a mut dyn Far,
    /// Quanto sbagliano reciproci e funzioni; se non è zero, gli interi diventano float verso lo zero.
    pub ulp: i32,
    /// Parole scritte che gli altri fili non vedono ancora: chi, e se con un'atomica.
    pub fresh: HashMap<u32, (usize, bool)>,
}

/// Sedici fili che vanno insieme.
pub struct Wave {
    pub v: Vec<[u32; 16]>,
    flag: u32,
    pc: [usize; 16],
    id: usize,
    alive: u32,
    /// Chi ha eseguito l'ultima istruzione: gli altri, se tornano, tornano dove c'è il segno.
    last: u32,
    clock: u64,
    /// Da quando un calcolo può leggere ogni registro, filo per filo; poi chi aspetta: il risultato di
    /// una funzione, qualcuno che lo legge, la memoria.
    ready: Vec<[u64; 16]>,
    late: Vec<[u32; 3]>,
    /// Dopo una barriera la prossima istruzione aspetta tutto.
    stop: bool,
    pub count: usize,
}

/// Un gruppo: i fili vanno avanti a sedici per volta, da una barriera all'altra.
pub fn group(code: &[Ins], all: &mut [Wave], m: &mut Ram, id: u32) {
    // Chi parte prima lo decide la scheda.
    if id % 2 == 1 {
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

impl Wave {
    /// L'onda `id` di un blocco, con i fili di `on`: di suo ha solo il posto di ognuno, gli altri
    /// registri tengono ciò che ha lasciato chi c'era prima.
    pub fn new(regs: usize, id: usize, wave: usize, on: u32) -> Wave {
        let mut v: Vec<[u32; 16]> = (0..4 * regs).map(|r| core::array::from_fn(|l| junk((r * 16 + l + id * 4096) as u32))).collect();
        v[0] = core::array::from_fn(|l| (id * wave + l) as u32);
        (v[1], v[2]) = ([0; 16], [0; 16]);
        Wave { v, flag: junk(id as u32), pc: [0; 16], id, alive: on, last: on, clock: 100, ready: vec![[0; 16]; 256], late: vec![[0; 3]; 256], stop: false, count: 0 }
    }

    fn get(&self, s: Src, l: usize, m: &Ram) -> u32 {
        match s {
            No => 0,
            Reg(FLAG) => self.flag >> l & 1,
            Reg(r) => self.v[r][l],
            Arg(w) => m.args[w],
            Num(v) => v,
        }
    }

    /// Le regole del tempo.
    fn time(&mut self, i: &Ins, on: u32) {
        assert!(!self.stop || i.ss && i.sy, "dopo una barriera non si aspetta");
        self.stop = false;
        for l in &mut self.late {
            *l = [if i.ss { 0 } else { l[0] }, if i.ss { 0 } else { l[1] }, if i.sy { 0 } else { l[2] }];
        }
        let plain = matches!(i.kind, 1..=3);
        for (k, s) in i.s.iter().enumerate() {
            let Reg(r) = *s else { continue };
            assert!(r < self.v.len() || r == FLAG && i.name == "br", "registro {r} oltre quelli chiesti");
            assert!((self.late[r][0] | self.late[r][2]) & on == 0, "registro {r} letto prima che arrivi");
            // Un prodotto con somma legge due posti dopo ciò che somma; chi non è un calcolo legge prima.
            let when = self.clock + if k == 2 && i.name.starts_with("mad") { 2 } else { 0 } - if plain { 0 } else { 3 };
            assert!(lanes(on).all(|l| self.ready[r][l] <= when), "registro {r} letto troppo presto");
        }
        if let Some(d) = i.d {
            assert!(d < self.v.len() || d == FLAG && i.name.starts_with("cmps"), "registro {d} oltre quelli chiesti");
            assert!(self.late[d].iter().all(|l| l & on == 0), "registro {d} scritto mentre qualcuno lo usa");
            lanes(on).for_each(|l| self.ready[d][l] = if plain { self.clock + 4 } else { 0 });
            match i.kind {
                4 => self.late[d][0] |= on,
                6 => self.late[d][2] |= on,
                _ => {}
            }
        }
        if matches!(i.kind, 4 | 6) {
            for s in i.s {
                if let Reg(r) = s {
                    self.late[r][1] |= on;
                }
            }
        }
        self.clock += i.times;
    }

    fn memory(&mut self, i: &Ins, on: u32, m: &mut Ram) {
        let (load, store) = (i.name == "ldg", i.name == "stg");
        for l in lanes(on) {
            let [at, new, old] = i.s.map(|s| self.get(s, l, m));
            assert_eq!(at % 4, 0, "indirizzo storto");
            let trash = at == m.args[3];
            if let Some((who, atom)) = m.fresh.get(&at) {
                assert!(*who == self.id || *atom && !load && !store, "{at:#x} non è ancora arrivata agli altri");
            }
            let v = if store { 0 } else { m.far.load(at, !load) };
            if !load {
                let how = match (ATOMS.iter().find(|a| a.0 == i.name).and_then(|a| a.1), i.how) {
                    (Some(AtomOp::Min), S32) => AtomOp::IMin,
                    (Some(AtomOp::Max), S32) => AtomOp::IMax,
                    (o, _) => o.unwrap_or(AtomOp::Swap),
                };
                if i.name != "cmpxchg" || v == old {
                    m.far.store(at, how.eval(v, new), !store);
                }
                if !trash {
                    m.fresh.insert(at, (self.id, !store));
                }
            }
            if let Some(d) = i.d {
                self.v[d][l] = v;
            }
        }
    }

    /// Va avanti fino a una barriera (vero) o alla fine.
    fn run(&mut self, code: &[Ins], m: &mut Ram) -> bool {
        for _ in 0..200_000 {
            // Prosegue chi è più indietro, con chi sta nello stesso posto.
            let pc = lanes(self.alive).map(|l| self.pc[l]).min().unwrap();
            let on = lanes(self.alive).filter(|l| self.pc[*l] == pc).fold(0, |m, l| m | 1 << l);
            let i = &code[pc];
            assert!(on & !self.last == 0 || i.jp, "dei fili tornano alla {pc}, che non ha il segno");
            self.last = on;
            self.count += i.times as usize;
            self.time(i, on);
            lanes(on).for_each(|l| self.pc[l] += 1);
            match i.name {
                "nop" | "fence" | "bar" | "end" => {}
                "br" | "jump" => lanes(on).filter(|l| i.name == "jump" || (self.flag >> l & 1) as usize != i.how).for_each(|l| self.pc[l] = i.to),
                _ if i.kind == 6 => self.memory(i, on, m),
                _ => {
                    for l in lanes(on) {
                        let mut s = i.s.map(|s| self.get(s, l, m));
                        for k in 0..2 {
                            s[k] = s[k] & !((i.abs[k] as u32) << 31) ^ (i.neg[k] as u32) << 31;
                        }
                        let v = (i.eval)(&Lane { s, how: i.how, ulp: m.ulp });
                        match i.d {
                            Some(FLAG) => self.flag = self.flag & !(1 << l) | v << l,
                            Some(d) => self.v[d][l] = v,
                            None => {}
                        }
                    }
                }
            }
            match i.name {
                "fence" => m.fresh.retain(|_, (who, _)| *who != self.id),
                "bar" => {
                    assert!(on == self.alive && i.ss && i.sy, "una barriera senza tutti");
                    self.stop = true;
                    return true;
                }
                "end" => {
                    assert!(on == self.alive, "la fine senza tutti");
                    assert!(self.late.iter().flatten().all(|l| *l == 0), "la fine con qualcosa in arrivo");
                    return false;
                }
                _ => {}
            }
        }
        panic!("programma senza fine");
    }
}
