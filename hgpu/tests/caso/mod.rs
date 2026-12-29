//! Programmi a caso, sempre validi: tutte le operazioni, rami e cicli annidati, memoria del blocco,
//! barriere e atomiche. Servono a confrontare due esecutori sullo stesso lavoro.
#![allow(dead_code)]
use haiku_gpu::opt::{consts, tune, Target};
use haiku_gpu::{cpu, AtomOp, BinOp, Code, Mem, Op, Program, TriOp, UnOp, R};

pub mod blocchi;
pub mod numeri;

pub const OPS: usize = 2048;
/// Parole del buffer d'ingresso (0), d'uscita per filo (1) e comuni a tutti (2).
pub const IN: usize = 256;
pub const OUT: usize = 16;
pub const ALL: usize = 8;
/// Parametri con un significato: fili del lancio, larghezza e primo pixel dell'immagine.
const THREADS: u8 = 29;
const WIDTH: u8 = 30;
const BASE: u8 = 31;

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        ((z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb) >> 32) as u32
    }
    pub fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }
    fn of<T: Copy>(&mut self, s: &[T]) -> T {
        s[self.below(s.len())]
    }
    /// Un intero scomodo, o uno qualunque.
    pub fn int(&mut self) -> u32 {
        match self.below(4) {
            0 => self.of(&[0, 1, 2, 31, 32, 255, !0, 1 << 31, 0x7fff_ffff, 0xffff]),
            1 => self.next() & 63,
            _ => self.next() >> self.below(32),
        }
    }
    pub fn float(&mut self, special: bool) -> f32 {
        match self.below(6) {
            0 if special => self.of(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-40, -0.0, 3e38, 4.3e9, -3e9]),
            1 => self.of(&[0.0, 1.0, -1.0, 0.5, 2.5, -1.5, 255.0]),
            _ => (self.next() as i32 as f32 / 65536.0) * self.of(&[1.0, 0.001, 0.125]),
        }
    }
}

/// Che cosa può uscire: ciò che dipende dalla scheda si lascia fuori quando si prova una scheda.
#[derive(Clone, Copy)]
pub struct Taste {
    /// Divisioni per zero, float oltre i limiti degli interi, NaN, infiniti, subnormali.
    pub wild: bool,
    /// Funzioni arrotondate a modo della scheda.
    pub loose: bool,
    /// Divisioni tra float: non tutte le schede danno l'ultimo bit giusto.
    pub div: bool,
    /// Memoria del blocco e atomiche.
    pub group: bool,
    /// Un'immagine: riga e colonna del filo, letture in fila, un piano per ogni uscita.
    pub rows: bool,
}

/// Per i traduttori: di tutto, poi con la memoria del blocco, poi un'immagine.
pub const TASTES: [Taste; 3] = [
    Taste { wild: true, loose: true, div: true, group: false, rows: false },
    Taste { wild: true, loose: true, div: true, group: true, rows: false },
    Taste { wild: true, loose: true, div: true, group: false, rows: true },
];

/// Chi per `FMad` fa un conto solo, e chi ne fa due.
pub const UNO: Target = Target { native: |_| true, imm: consts, flat: false };
pub const DUE: Target = Target { native: |o| !matches!(o, Op::Tri(TriOp::FMad, ..)), ..UNO };

pub struct Caso {
    pub p: Box<Program<OPS>>,
    pub params: Vec<u32>,
    pub input: Vec<u32>,
    /// Quali uscite sono float.
    pub float: [bool; OUT],
    /// Uscite a piani: tutti i fili dell'uscita 0, poi quelli della 1…
    pub planes: bool,
}

struct Build<'a> {
    p: Box<Program<OPS>>,
    rng: &'a mut Rng,
    taste: Taste,
    ints: Vec<R>,
    floats: Vec<R>,
    /// Confronti che servono solo da condizione, anche molto dopo.
    conds: Vec<R>,
    vars: [R; 8], // interi, poi float
    /// Lavora soprattutto con le variabili: le copia una nell'altra, le rilegge e le riscrive.
    mosse: bool,
    loops: usize,
}

impl Build<'_> {
    fn i(&mut self) -> R {
        if self.mosse && self.rng.below(2) == 0 { self.vars[self.rng.below(4)] } else { self.rng.of(&self.ints) }
    }
    fn f(&mut self) -> R {
        if self.mosse && self.rng.below(2) == 0 { self.vars[4 + self.rng.below(4)] } else { self.rng.of(&self.floats) }
    }
    fn c(&mut self) -> R {
        if self.conds.is_empty() || self.rng.below(2) == 0 { self.i() } else { self.rng.of(&self.conds) }
    }
    fn add_i(&mut self, r: R) {
        self.ints.push(r)
    }
    fn add_c(&mut self, r: R) {
        if self.rng.below(2) == 0 { self.ints.push(r) } else { self.conds.push(r) }
    }
    fn small(&mut self, r: R, mask: u32) -> R {
        let m = self.p.konst(mask);
        self.p.and(r, m)
    }

    fn step(&mut self) {
        use {BinOp::*, UnOp::*};
        let wild = self.taste.wild;
        match self.rng.below(if self.mosse { 40 } else { 20 }) {
            0..=6 => {
                let o = self.rng.of(&[Add, Sub, Mul, MulHi, IMulHi, And, Or, Xor, Shl, Shr, Sar, Eq, Ne, Lt, Ge, ILt, IGe, Min, Max, IMin, IMax, Div, IDiv, Rem, IRem]);
                let (a, mut b) = (self.i(), self.i());
                if !wild && matches!(o, Div | IDiv | Rem | IRem) {
                    let one = self.p.konst(1);
                    b = self.small(b, 0xffff);
                    b = self.p.or(b, one);
                }
                let r = self.p.bin(o, a, b);
                if matches!(o, Eq | Ne | Lt | Ge | ILt | IGe) { self.add_c(r) } else { self.add_i(r) }
            }
            7 => {
                let o = self.rng.of(&[Mov, Not, Ones, Msb, Lsb, Rev]);
                let a = self.i();
                let r = self.p.un(o, a);
                self.add_i(r);
            }
            8 => {
                let o = self.rng.of(&[TriOp::Mad, TriOp::Sel]);
                let (a, b, c) = (if o == TriOp::Sel { self.c() } else { self.i() }, self.i(), self.i());
                let r = self.p.tri(o, a, b, c);
                self.add_i(r);
            }
            9..=12 => {
                let o = self.rng.of(&[FAdd, FSub, FMul, FMin, FMax, FAdd, FMul, FDiv]);
                let (a, b) = (self.f(), self.f());
                if matches!(o, FDiv) && !(self.taste.loose && self.taste.div) {
                    return;
                }
                let r = self.p.bin(o, a, b);
                self.floats.push(r);
            }
            13 => {
                let o = self.rng.of(&[FNeg, FAbs, FFloor, FCeil, FTrunc, FRound, FSqrt, FRcp, FRsq, FExp2, FLog2, FSin, FCos]);
                if !self.taste.loose && !matches!(o, FNeg | FAbs | FFloor | FCeil | FTrunc | FRound) {
                    return;
                }
                let a = self.f();
                let r = self.p.un(o, a);
                self.floats.push(r);
            }
            14 => {
                if self.taste.loose {
                    let (a, b, c) = (self.f(), self.f(), self.f());
                    let r = self.p.fmad(a, b, c);
                    self.floats.push(r);
                }
                let (c, a, b) = (self.c(), self.f(), self.f());
                let r = self.p.sel(c, a, b);
                self.floats.push(r);
            }
            15 => {
                let (o, a, b) = (self.rng.of(&[FEq, FNe, FLt, FGe]), self.f(), self.f());
                let r = self.p.bin(o, a, b);
                self.add_c(r);
            }
            16 => {
                let a = self.i();
                let a = if wild { a } else { self.small(a, 0xff_ffff) };
                let o = self.rng.of(&[IToF, UToF]);
                let r = self.p.un(o, a);
                self.floats.push(r);
            }
            17 => {
                let mut a = self.f();
                if !wild {
                    let (lo, hi) = (self.p.konst(0f32.to_bits()), self.p.konst(1e6f32.to_bits()));
                    a = self.p.fmin(a, hi);
                    a = self.p.fmax(a, lo);
                }
                let o = self.rng.of(&[FToI, FToU]);
                let r = self.p.un(o, a);
                self.add_i(r);
                if wild {
                    let r = self.p.un(FToH, a);
                    self.add_i(r);
                    let r = self.p.un(HToF, r);
                    self.floats.push(r);
                }
            }
            18 => {
                let a = self.i();
                let a = self.small(a, IN as u32 - 1);
                let two = self.p.konst(2);
                let a = self.p.shl(a, two);
                let r = self.p.load(0, a);
                self.add_i(r);
            }
            _ => {
                let k = self.rng.below(8);
                let r = if k < 4 { self.i() } else { self.f() };
                self.p.set(self.vars[k], r);
            }
        }
    }

    fn block(&mut self, depth: usize, steps: usize) {
        let wild = self.taste.wild;
        for _ in 0..steps {
            if self.p.ops().len() > OPS - 200 {
                return;
            }
            let (ni, nf, nc) = (self.ints.len(), self.floats.len(), self.conds.len());
            match self.rng.below(12) {
                0 if depth < 4 => {
                    let c = self.c();
                    self.p.begin_if(c);
                    self.block(depth + 1, 4);
                    self.ints.truncate(ni);
                    self.floats.truncate(nf);
                    self.conds.truncate(nc);
                    if self.rng.below(2) == 0 {
                        self.p.begin_else();
                        self.block(depth + 1, 4);
                    }
                    self.p.end_if();
                }
                1 if depth < 3 => {
                    // Un contatore ferma sempre il ciclo; altre uscite sono a caso.
                    let zero = self.p.konst(0);
                    let i = self.p.reg();
                    self.p.set(i, zero);
                    let n = self.i();
                    let n = self.small(n, 3);
                    self.p.begin_loop();
                    let stop = self.p.ge(i, n);
                    self.p.break_if(stop);
                    let one = self.p.konst(1);
                    let next = self.p.add(i, one);
                    self.p.set(i, next);
                    self.ints.push(next);
                    self.loops += 1;
                    self.block(depth + 1, 5);
                    self.loops -= 1;
                    self.p.end_loop();
                }
                2 if self.loops > 0 => {
                    let c = self.c();
                    if self.rng.below(2) == 0 {
                        self.p.break_if(c)
                    } else {
                        self.p.next_if(c)
                    }
                    continue;
                }
                3 if depth == 0 && self.taste.group => {
                    // Ogni filo scrive il suo posto, la barriera, poi legge un posto qualunque; a
                    // volte più giri, tutti insieme.
                    let zero = self.p.konst(0);
                    let i = self.p.reg();
                    self.p.set(i, zero);
                    let times = self.rng.below(4) as u32;
                    if times > 0 {
                        self.p.begin_loop();
                    }
                    let (l, v, at) = (self.p.lid(), self.i(), self.i());
                    let two = self.p.konst(2);
                    let own = self.p.shl(l, two);
                    self.p.gstore(own, v);
                    self.p.barrier();
                    let at = self.small(at, self.p.block - 1);
                    let at = self.p.shl(at, two);
                    let r = self.p.gload(at);
                    self.p.set(self.vars[0], r);
                    self.p.barrier();
                    if times > 0 {
                        let (one, n) = (self.p.konst(1), self.p.konst(times));
                        let next = self.p.add(i, one);
                        self.p.set(i, next);
                        let stop = self.p.ge(i, n);
                        self.p.break_if(stop);
                        self.p.end_loop();
                    }
                    continue;
                }
                4 if self.taste.group => {
                    // Solo operazioni che non dipendono dall'ordine, ognuna nella sua parola; con e
                    // senza segno insieme non vanno su virgl.
                    let k = self.rng.below(if wild { ALL } else { ALL - 2 });
                    let o = [AtomOp::Add, AtomOp::And, AtomOp::Or, AtomOp::Xor, AtomOp::Min, AtomOp::Max, AtomOp::IMin, AtomOp::IMax][k];
                    let (at, v) = (self.p.konst(4 * k as u32), self.i());
                    self.p.atom(o, Mem::Buf(2), at, v);
                    continue;
                }
                _ => {
                    self.step();
                    continue;
                }
            }
            self.ints.truncate(ni);
            self.floats.truncate(nf);
            self.conds.truncate(nc);
        }
    }
}

pub fn caso(seed: u64, taste: Taste) -> Caso {
    let mut rng = Rng(seed);
    let mut p = Box::new(Program::<OPS>::new());
    p.block = rng.of(&[1, 4, 8, 16, 32, 64]);
    p.group = if taste.group { p.block } else { 0 };
    let mut params: Vec<u32> = (0..32).map(|i| if i < 16 { rng.int() } else { rng.float(taste.wild).to_bits() }).collect();
    let input: Vec<u32> = (0..IN).map(|i| if i % 2 == 0 { rng.int() } else { rng.float(taste.wild).to_bits() }).collect();
    if taste.rows {
        params[WIDTH as usize] = rng.of(&[0, 1, 3, 7, 16, 33, 100, 1000]);
        params[BASE as usize] = rng.of(&[0, 0, 1, 5, 1 << 20, !0 - 40]);
    }
    let (g, l, b) = (p.gid(), p.lid(), p.group());
    let mut ints = vec![g, l, b];
    let mut floats = vec![];
    let two = p.konst(2);
    if taste.rows {
        // Larghezza e primo pixel sono parametri; a volte la larghezza è zero.
        let (w, base) = (p.param(WIDTH), p.param(BASE));
        let i = p.add(g, base);
        let y = p.div(i, w);
        let yw = p.mul(y, w);
        let x = p.sub(i, yw);
        ints.extend([x, y]);
        let at = p.shl(g, two);
        ints.push(p.load(0, at));
        let (one, n) = (p.konst(1), p.konst(IN as u32 - 1));
        let next = p.sub(n, g);
        let next = p.shl(next, two); // all'indietro
        floats.push(p.load(0, next));
        let row = p.and(y, n);
        let row = p.shl(row, two); // uguale in tutta la riga
        ints.push(p.load(0, row));
        let y1 = p.add(y, one);
        ints.push(y1);
    }
    let three = p.konst(3);
    let mask = p.konst(IN as u32 / 2 - 1);
    for k in 0..3 {
        // Un ingresso diverso per filo: pari interi, dispari float.
        let (sh, m) = (p.konst(k), p.konst(4));
        let at = p.shl(g, sh);
        let at = p.and(at, mask);
        let at = p.shl(at, three);
        ints.push(p.load(0, at));
        let at = p.add(at, m);
        floats.push(p.load(0, at));
    }
    for k in 0..4 {
        ints.push(p.param(rng.below(16) as u8));
        floats.push(p.param(16 + rng.below(13) as u8));
        ints.push(p.konst(rng.int()));
        floats.push(p.konst(rng.float(taste.wild).to_bits()));
        let _ = k;
    }
    let vars = core::array::from_fn(|k| {
        let r = p.reg();
        let from = if k < 4 { rng.of(&ints) } else { rng.of(&floats) };
        p.set(r, from);
        r
    });
    // Le variabili si leggono anche a metà strada, non solo alla fine.
    ints.extend(&vars[..4]);
    floats.extend(&vars[4..]);
    let steps = 10 + rng.below(50);
    let mosse = rng.below(3) == 0;
    let mut b = Build { p, rng: &mut rng, taste, ints, floats, conds: vec![], vars, mosse, loops: 0 };
    b.block(0, steps);
    let mut float = [false; OUT];
    let width = b.p.konst(if taste.rows { 4 } else { OUT as u32 * 4 });
    let own = b.p.mul(g, width);
    let threads = b.p.param(THREADS);
    for (k, float) in float.iter_mut().enumerate() {
        *float = k % 8 >= 4;
        let v = match k {
            0..=7 => vars[k],
            8..=11 => b.i(),
            _ => b.f(),
        };
        let mut off = b.p.konst(4 * k as u32);
        if taste.rows {
            off = b.p.mul(off, threads);
        }
        let at = b.p.add(own, off);
        // Un piano su quattro lo scrivono solo alcuni fili.
        let some = b.i();
        if k % 4 == 3 {
            b.p.begin_if(some);
        }
        b.p.store(1, at, v);
        if k % 4 == 3 {
            b.p.end_if();
        }
    }
    Caso { p: b.p, params, input, float, planes: taste.rows }
}

impl Caso {
    /// Buffer d'uscita e comuni come prima del lancio.
    pub fn start(&self, threads: u32) -> [Vec<u32>; 2] {
        [vec![0xdead_beef; threads as usize * OUT], vec![0, !0, 0, 0, !0, 0, 0x7fff_ffff, 1 << 31]]
    }

    pub fn params(&self, threads: u32) -> Vec<u32> {
        let mut p = self.params.clone();
        p[THREADS as usize] = threads;
        p
    }

    /// Il risultato dell'interprete.
    pub fn want(&self, threads: u32) -> [Vec<u32>; 2] {
        self.run(self.p.code().unwrap(), &self.params(threads), threads).unwrap()
    }
    /// Quello di chi ha solo ciò che dice `t`; niente se un filo legge fuori posto.
    pub fn want_as(&self, t: Target, params: &[u32], threads: u32) -> Option<[Vec<u32>; 2]> {
        self.run(tune(self.p.code().unwrap(), t).unwrap().code(), params, threads)
    }
    fn run(&self, p: Code<'_>, params: &[u32], threads: u32) -> Option<[Vec<u32>; 2]> {
        let [mut out, mut all] = self.start(threads);
        cpu::run_code(p, params, &mut [&mut self.input.clone(), &mut out, &mut all], threads).ok()?;
        Some([out, all])
    }

    /// Prima uscita diversa: stessi bit, due NaN, o float vicini entro `slack` (relativo).
    pub fn differ(&self, a: &[Vec<u32>; 2], b: &[Vec<u32>; 2], slack: f32) -> Option<String> {
        let near = |x: u32, y: u32| {
            let (f, g) = (f32::from_bits(x), f32::from_bits(y));
            x == y || f.is_nan() && g.is_nan() || slack > 0.0 && (f == g || (f - g).abs() <= slack * f.abs().max(g.abs()).max(1e-3))
        };
        let threads = a[0].len() / OUT;
        for (i, (&x, &y)) in a[0].iter().zip(&b[0]).enumerate() {
            let (g, k) = if self.planes { (i % threads, i / threads) } else { (i / OUT, i % OUT) };
            if x != y && !(self.float[k] && near(x, y)) {
                return Some(format!("filo {g} uscita {k}: {x:#x} contro {y:#x} ({:e} {:e})", f32::from_bits(x), f32::from_bits(y)));
            }
        }
        (a[1] != b[1]).then(|| format!("comuni: {:x?} contro {:x?}", a[1], b[1]))
    }
}

/// Valori scomodi: limiti degli interi, float speciali, piccolissimi, a metà strada tra due.
const HARD: [u32; 32] = [
    0, 1, 2, 31, 32, 33, 0xffff, 0x1_0000, 0xff_ffff, 0x100_0000, 0x7fff_ffff, 1 << 31, 0x8000_0800, !0 - 1, !0, 0x3f80_0000, 0xbf80_0000, 0x3f00_0000, 0x4020_0000, 0xc020_0000,
    0x7f80_0000, 0xff80_0000, 0x7fc0_0000, 0xffc0_1234, 0x0040_0000, 0x4f00_0000, 0xcf00_0000, 0x4f80_0000, 0x3380_0000, 0x477f_f000, 0x4b00_0001, 0x3e22_f983,
];

/// Gli angoli che il caso trova di rado: ogni operazione coi valori scomodi, in registri, parametri e
/// costanti; i numeri sul limite di ciò che regge un'istruzione corta; condizioni usate lontano da dove
/// nascono, o come valori; conti fatti solo da qualche filo; il valore che torna dalle atomiche. `run` esegue un programma col traduttore
/// in prova. `esatta`: la scheda divide i float come l'interprete, e moltiplica e somma arrotondando una
/// volta sola; se no niente divisioni, e in `FMad` va bene anche chi arrotonda due volte.
pub fn angoli(esatta: bool, mut run: impl FnMut(&Program<OPS>, &[u32], &mut [Vec<u32>], u32)) {
    use {BinOp::*, UnOp::*};
    let n = HARD.len();
    let threads = (n * n) as u32;
    let pairs = |f: fn(usize, usize) -> usize| (0..n * n).map(|i| HARD[f(i / n, i % n) % n]).collect::<Vec<u32>>();
    let mut check = |name: &str, float: bool, p: &Program<OPS>, params: &[u32]| {
        let mut want = [pairs(|a, _| a), pairs(|_, b| b), pairs(|a, b| 7 * a + 3 * b + 1), vec![0; 64 * n * n]];
        let mut got = want.clone();
        let mut two = want.clone();
        let split = tune(p.code().unwrap(), DUE).unwrap();
        for (p, [a, b, c, d]) in [(p.code().unwrap(), &mut want), (split.code(), &mut two)] {
            cpu::run_code(p, params, &mut [a, b, c, d], threads).unwrap();
        }
        run(p, params, &mut got, threads);
        for (i, ((x, z), y)) in want.iter().flatten().zip(two.iter().flatten()).zip(got.iter().flatten()).enumerate() {
            let nan = float && f32::from_bits(*x).is_nan() && f32::from_bits(*y).is_nan();
            assert!(x == y || nan || !esatta && y == z, "{name}, parola {i}: {x:#x}, non {y:#x}");
        }
    };
    type P = Program<OPS>;
    // Un programma: legge i tre valori del filo, scrive ciò che `f` ne ricava.
    let build = |f: &dyn Fn(&mut P, [R; 3]) -> Vec<R>| {
        let mut p = Box::new(P::new());
        let (g, two) = (p.gid(), p.konst(2));
        let at = p.shl(g, two);
        let v = [0, 1, 2].map(|b| p.load(b, at));
        let out = f(&mut p, v);
        assert!(out.len() <= 64);
        let row = p.konst(256);
        let row = p.mul(g, row);
        for (k, r) in out.into_iter().enumerate() {
            let k = p.konst(4 * k as u32);
            let at = p.add(row, k);
            p.store(3, at, r);
        }
        p
    };
    let un = [Mov, Not, Ones, Msb, Lsb, Rev, FToI, FToU, FToH, FNeg, FAbs, FFloor, FCeil, FTrunc, FRound, FSqrt, FRcp, FRsq, FExp2, FLog2, FSin, FCos, IToF, UToF, HToF];
    let bin = [
        Add, Sub, Mul, MulHi, IMulHi, Div, IDiv, Rem, IRem, And, Or, Xor, Shl, Shr, Sar, Eq, Ne, Lt, Ge, ILt, IGe, Min, Max, IMin, IMax, FEq, FNe, FLt, FGe, FAdd, FSub, FMul, FDiv, FMin, FMax,
    ];
    let z = R(0);
    let ops = un.iter().enumerate().map(|(i, o)| (Op::Un(*o, z, z), i > 8)).chain(bin.iter().enumerate().map(|(i, o)| (Op::Bin(*o, z, z, z), i > 28)));
    let ops = ops.filter(|o| esatta || !matches!(o.0, Op::Bin(FDiv, ..)));
    for (o, float) in ops.chain([TriOp::Mad, TriOp::Sel, TriOp::FMad].map(|o| (Op::Tri(o, z, z, z, z), o == TriOp::FMad))) {
        let put = |p: &mut P, a: R, b: R, c: R| match o {
            Op::Un(o, ..) => p.un(o, a),
            Op::Bin(o, ..) => p.bin(o, a, b),
            Op::Tri(o, ..) => p.tri(o, a, b, c),
            _ => unreachable!(),
        };
        let name = format!("{o:?}");
        // Registri e parametri in ogni posto, e una condizione che nasce prima e serve dopo.
        for k in (0..n).step_by(8) {
            let p = build(&|p, [a, b, c]| {
                let (s, t) = (p.param(0), p.param(1));
                let mut out: Vec<R> = [[a, b, c], [a, s, t], [s, b, t], [s, t, c], [a, a, a]].map(|[a, b, c]| put(p, a, b, c)).into();
                let less = p.lt(b, c);
                let r = put(p, c, a, b);
                out.push(p.sel(less, r, a));
                // Solo per qualche filo, sparso: gli altri tengono ciò che avevano.
                let (one, keep) = (p.konst(1), p.un(Mov, c));
                let some = p.and(c, one);
                p.begin_if(some);
                let r = put(p, b, c, a);
                p.set(keep, r);
                p.end_if();
                out.push(keep);
                out
            });
            check(&name, float, &p, &[HARD[k], HARD[(k + 13) % n]]);
        }
        let p = build(&|p, [a, b, _]| {
            HARD.iter()
                .flat_map(|k| {
                    let k = p.konst(*k);
                    [put(p, a, k, b), put(p, k, a, b)]
                })
                .collect()
        });
        check(&name, float, &p, &[]);
    }
    for top in [0xffff, 0x1_0000, 0x1_ffff, 0xff_ffff, 0x100_0000, 0x1ff_ffff, 0x3ff_ffff] {
        let p = build(&|p, [a, b, c]| {
            let t = p.konst(top);
            let (x, y) = (p.min(a, t), p.min(b, t));
            let m = p.mad(x, y, c);
            let two = [(Mul, x, b), (Mul, x, y), (MulHi, x, b), (MulHi, b, x), (MulHi, x, y), (Div, x, b), (Div, b, x), (Div, x, y)].map(|(o, a, b)| p.bin(o, a, b));
            two.into_iter().chain([m, p.un(IToF, x), p.un(UToF, x)]).collect()
        });
        check(&format!("fino a {top:#x}"), true, &p, &[]);
    }
    let p = build(&|p, [a, b, _]| {
        // Interi e float che stanno o non stanno dentro un'istruzione, su una scheda o sull'altra.
        let int = [16, 64, 65, 127, 128, 511, 512, 513, 1024, 0x7_ffff, 0x8_0000].into_iter().flat_map(|k: i32| [k, -k]);
        let float = [0.5f32, 1.0, 2.0, 4.0, 3.0].into_iter().flat_map(|k| [k, -k]);
        let int = int.map(|k| (k as u32, [Add, Sub][(k & 1) as usize]));
        int.chain(float.map(|k| (k.to_bits(), FMul))).map(|(k, o)| { let k = p.konst(k); p.bin(o, a, k) }).chain([b]).collect()
    });
    check("costanti", true, &p, &[]);
    let p = build(&|p, [a, b, c]| {
        // Tra quali numeri sta un float: chi lo sa risparmia un controllo, chi sbaglia si vede.
        let mut f = |k: f32| p.konst(k.to_bits());
        let [zero, one, three, five, seven, ten, big, inf] = [0.0, 1.0, 3.0, 5.0, -7.0, 10.0, 1e12, f32::INFINITY].map(&mut f);
        let less = f(f32::NEG_INFINITY);
        let few = |p: &mut P, mask: u32, less: R| { let m = p.konst(mask); let v = p.and(a, m); let v = p.un(UToF, v); p.fsub(v, less) };
        let [bit, near, some] = [(1, one), (3, one), (7, five)].map(|(m, l)| few(p, m, l));
        let most = p.konst(0xc000_0000);
        let most = p.min(a, most);
        let [u, i, m] = [(UToF, a), (IToF, a), (UToF, most)].map(|(o, a)| p.un(o, a));
        let low = p.fmin(some, ten);
        let (up, down) = (p.sel(a, three, seven), p.sel(a, seven, three));
        // Un numero qualsiasi, infiniti compresi, più un altro: può non essere un numero.
        let (x, y) = (p.fmin(a, inf), p.fmax(b, less));
        let sum = p.fadd(x, y);
        // Più scritture: vale l'ultima che è passata, non quella che si vede.
        let (v, w, n, k) = (p.reg(), p.reg(), p.reg(), p.konst(1));
        [(v, one), (w, three), (n, k)].iter().for_each(|(r, a)| p.set(*r, *a));
        p.begin_loop();
        let next = p.fmul(v, big);
        p.set(v, next);
        let (next, end) = (p.add(n, k), p.ge(n, b));
        p.set(n, next);
        p.break_if(end);
        let six = p.konst(6);
        let end = p.ge(n, six);
        p.break_if(end);
        p.end_loop();
        p.begin_if(a);
        p.set(w, seven);
        p.begin_else();
        p.set(w, zero);
        p.end_if();
        let tiny = p.konst(1e-5f32.to_bits());
        let part = p.fmul(i, tiny);
        let mut out: Vec<R> = [(FToU, part), (FToI, u), (FToU, u), (FToI, i), (FToU, i), (FToI, m), (FToI, bit), (FToU, bit), (FToU, some), (FToU, low), (FToU, up), (FToU, down), (FToI, v), (FToU, v), (FToU, w)].map(|(o, a)| p.un(o, a)).into();
        out.extend([(FMin, sum, c), (FMin, c, sum), (FMax, sum, c), (FMax, c, sum), (FMin, x, c), (FMax, c, y)].map(|(o, a, b)| p.bin(o, a, b)));
        let q = [p.fdiv(one, near), p.fdiv(bit, bit)]; // da meno uno a due: ogni scheda le dà giuste
        out.extend(q.map(|q| p.un(FToI, q)));
        out
    });
    check("intervalli", true, &p, &[]);
    let p = build(&|p, [a, b, c]| {
        // Un confronto vale tutti uno anche da numero; ognuno serve una volta sola, in un posto suo.
        let [l, m, n, o, q, r, s] = [(Lt, a, b), (ILt, b, c), (Ge, a, c), (IGe, b, a), (Eq, c, b), (FLt, a, c), (Ne, a, b)].map(|(o, a, b)| p.bin(o, a, b));
        let both = p.and(l, m);
        let mut out = vec![both, p.sel(n, n, c), p.sel(o, c, o)];
        let both = p.or(r, s);
        let not = p.un(Not, both);
        let last = p.lt(b, a);
        let not = p.and(not, last);
        let bit = p.un(Msb, q);
        out.extend([p.sel(not, a, b), p.sel(bit, a, b)]);
        let less = p.ilt(a, c);
        let both = p.or(less, last);
        let not = p.un(Not, both);
        out.push(p.sel(not, b, c));
        let (r, s, t, v) = (p.reg(), p.reg(), p.reg(), p.konst(0));
        [r, s, t].iter().for_each(|r| p.set(*r, v));
        // Nasce in un ramo e serve dopo; nasce in fondo a un giro e serve quando il ciclo è finito.
        p.begin_if(c);
        let x = p.lt(a, c);
        p.set(r, x);
        p.end_if();
        p.begin_if(r);
        p.set(t, a);
        p.end_if();
        let (n, one, five) = (p.reg(), p.konst(1), p.konst(5));
        p.set(n, v);
        p.begin_loop();
        let next = p.add(n, one);
        p.set(n, next);
        let end = p.ge(next, five);
        p.break_if(end);
        let x = p.lt(b, next);
        p.set(s, x);
        p.end_loop();
        p.begin_if(s);
        let x = p.add(t, b);
        p.set(t, x);
        p.end_if();
        out.push(t);
        out
    });
    check("confronti come numeri", false, &p, &[]);
    let p = build(&|p, [a, b, c]| {
        // Una funzione legge subito dopo un ramo o un ciclo ciò che è stato scritto appena prima.
        let (v, w, n, one, four) = (p.reg(), p.reg(), p.reg(), p.konst(1), p.konst(4));
        [(v, a), (w, b), (n, one)].iter().for_each(|(r, a)| p.set(*r, *a));
        p.begin_if(c);
        let x = p.add(a, b);
        p.set(v, x);
        p.end_if();
        let x = p.un(FSqrt, v);
        p.begin_if(a);
        p.set(v, b);
        p.begin_else();
        p.set(v, c);
        p.end_if();
        let y = p.un(FSqrt, v);
        let s = p.reg();
        p.set(s, x);
        p.begin_loop();
        let z = p.un(FSqrt, w);
        let z = p.fadd(s, z);
        p.set(s, z);
        let (next, end) = (p.add(n, one), p.ge(n, four));
        p.set(n, next);
        p.break_if(end);
        let odd = p.lt(a, n);
        let z = p.add(w, b);
        p.set(w, z);
        p.next_if(odd);
        let z = p.add(w, a);
        p.set(w, z);
        p.end_loop();
        let z = p.un(FSqrt, w);
        vec![x, y, s, z]
    });
    check("funzioni dopo i salti", true, &p, &[]);
    let (one, six) = (|p: &mut P| p.konst(1), |p: &mut P| p.konst(6));
    let p = build(&|p, [b, a, c]| {
        // Chi è già uscito dal ciclo non rientra, e la condizione dell'ultimo giro serve fuori.
        let (one, six) = (one(p), six(p));
        let (i, sum, last) = (p.reg(), p.reg(), p.reg());
        [i, sum, last].iter().for_each(|r| p.set(*r, one));
        p.begin_loop();
        let j = p.add(i, one);
        p.set(i, j);
        let stop = p.ge(i, six);
        p.break_if(stop);
        let less = p.lt(a, i);
        p.break_if(less);
        p.next_if(less);
        let s = p.add(sum, i);
        p.set(sum, s);
        let odd = p.lt(b, i);
        p.next_if(odd);
        let l = p.lt(c, i);
        p.set(last, l);
        p.end_loop();
        let l = p.sel(last, a, b);
        // Una condizione dopo un ramo che ne guarda un'altra.
        let less = p.lt(a, b);
        p.begin_if(c);
        p.set(sum, a);
        p.end_if();
        let x = p.sel(less, sum, i);
        let less = p.ilt(b, c);
        let y = p.sel(a, b, c);
        p.begin_if(less);
        p.set(i, y);
        p.begin_else();
        let y = p.sel(less, a, x);
        p.set(sum, y);
        p.end_if();
        vec![i, sum, l, x, y].into_iter().take(4).collect()
    });
    check("condizioni", false, &p, &[]);
    let p = build(&|p, [a, b, c]| {
        // La stessa condizione prima, dentro e dopo un ramo, e all'inizio di ogni giro.
        let (one, six) = (one(p), six(p));
        let (i, v) = (p.reg(), p.reg());
        [i, v].iter().for_each(|r| p.set(*r, one));
        let less = p.lt(a, b);
        p.begin_if(less);
        p.set(v, c);
        p.end_if();
        let x = p.sel(less, v, a);
        let less = p.ilt(c, a);
        p.begin_loop();
        p.break_if(less);
        let j = p.add(i, one);
        p.set(i, j);
        let stop = p.ge(j, six);
        p.break_if(stop);
        p.end_loop();
        vec![x, i]
    });
    check("condizioni che restano", false, &p, &[]);
    let p = build(&|p, [a, b, c]| {
        // Un confronto tra float sceglie tra interi pronti da un pezzo, e serve ancora dopo.
        let less = p.bin(FLt, a, b);
        vec![p.sel(less, b, c), less]
    });
    check("un float sceglie tra interi", false, &p, &[]);
    let atoms = [AtomOp::Add, AtomOp::And, AtomOp::Or, AtomOp::Xor, AtomOp::Min, AtomOp::Max, AtomOp::IMin, AtomOp::IMax, AtomOp::Swap];
    for (o, shared, used) in atoms.into_iter().map(Some).chain([None]).flat_map(|o| [(o, true, true), (o, false, true), (o, false, false)]) {
        // Ogni filo la sua parola, dall'ultima: l'indirizzo non serve più e lascia il registro al valore che torna.
        let mut p = Box::new(P::new());
        p.group = if shared { p.block } else { 0 };
        let (g, l, two) = (p.gid(), p.lid(), p.konst(2));
        let at = p.shl(g, two);
        let [a, b] = [0, 1].map(|b| p.load(b, at));
        let end = p.konst(if shared { p.block } else { threads } - 1);
        let own = p.sub(end, if shared { l } else { g });
        let own = p.shl(own, two);
        let m = if shared { Mem::Group } else { Mem::Buf(2) };
        if shared {
            p.gstore(own, b);
        }
        let old = match o {
            Some(o) => p.atom(o, m, own, a),
            None => {
                let was = if shared { b } else { p.load(2, own) };
                let (one, not) = (p.konst(1), p.and(g, two));
                let not = p.shr(not, one);
                let was = p.xor(was, not); // uno su due non è quello che c'è
                p.cas(m, own, was, a)
            }
        };
        if used {
            p.store(3, at, old);
        }
        if shared {
            let own = p.sub(end, l);
            let own = p.shl(own, two);
            let v = p.gload(own);
            p.store(0, at, v);
        }
        check(&format!("{o:?} {m:?}"), false, &p, &[]);
    }
    // Chi riscrive la memoria del blocco non arriva prima di chi la sta leggendo.
    let mut p = Box::new(P::new());
    p.group = p.block;
    let (g, l, two) = (p.gid(), p.lid(), p.konst(2));
    let (at, own) = (p.shl(g, two), p.shl(l, two));
    let [a, b] = [0, 1].map(|b| p.load(b, at));
    p.gstore(own, a);
    let x = p.gload(own);
    p.gstore(own, b);
    let y = p.gload(own);
    p.store(3, at, x);
    p.store(0, at, y);
    check("riletta e riscritta", false, &p, &[]);
}

/// Chi legge oltre la memoria del blocco che ha chiesto non vede ciò che ha lasciato un'altra app; quella
/// chiesta c'è tutta.
pub fn pulita(run: impl FnOnce(&Program<OPS>, &mut [Vec<u32>])) {
    let mut p = Box::new(Program::new());
    p.group = 300;
    let (l, two, five) = (p.lid(), p.konst(2), p.konst(5));
    let at = p.shl(l, two);
    let far = p.shl(at, five);
    for (k, a) in [at, far].into_iter().enumerate() {
        let v = p.gload(a);
        p.store(k as u8, at, v);
    }
    p.barrier();
    let last = p.konst(4 * (300 - 64));
    let last = p.add(at, last);
    p.gstore(last, l);
    let v = p.gload(last);
    p.store(2, at, v);
    let mut bufs = [vec![1; 64], vec![1; 64], vec![1; 64]];
    run(&p, &mut bufs);
    assert_eq!(bufs, [vec![0; 64], vec![0; 64], (0..64).collect()]);
}
