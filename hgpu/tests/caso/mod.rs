//! Programmi a caso, sempre validi: tutte le operazioni, rami e cicli annidati, memoria del blocco,
//! barriere e atomiche. Servono a confrontare due esecutori sullo stesso lavoro.
#![allow(dead_code)]
use haiku_gpu::{cpu, AtomOp, BinOp, Mem, Program, TriOp, UnOp, R};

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
    /// Memoria del blocco e atomiche.
    pub group: bool,
    /// Un'immagine: riga e colonna del filo, letture in fila, un piano per ogni uscita.
    pub rows: bool,
}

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
    vars: [R; 8], // interi, poi float
    loops: usize,
}

impl Build<'_> {
    fn i(&mut self) -> R {
        self.rng.of(&self.ints)
    }
    fn f(&mut self) -> R {
        self.rng.of(&self.floats)
    }
    fn add_i(&mut self, r: R) {
        self.ints.push(r)
    }
    fn small(&mut self, r: R, mask: u32) -> R {
        let m = self.p.konst(mask);
        self.p.and(r, m)
    }

    fn step(&mut self) {
        use {BinOp::*, UnOp::*};
        let wild = self.taste.wild;
        match self.rng.below(20) {
            0..=6 => {
                let o = self.rng.of(&[Add, Sub, Mul, MulHi, IMulHi, And, Or, Xor, Shl, Shr, Sar, Eq, Ne, Lt, Ge, ILt, IGe, Min, Max, IMin, IMax, Div, IDiv, Rem, IRem]);
                let (a, mut b) = (self.i(), self.i());
                if !wild && matches!(o, Div | IDiv | Rem | IRem) {
                    let one = self.p.konst(1);
                    b = self.small(b, 0xffff);
                    b = self.p.or(b, one);
                }
                let r = self.p.bin(o, a, b);
                self.add_i(r);
            }
            7 => {
                let o = self.rng.of(&[Mov, Not, Ones, Msb, Lsb, Rev]);
                let a = self.i();
                let r = self.p.un(o, a);
                self.add_i(r);
            }
            8 => {
                let (o, a, b, c) = (self.rng.of(&[TriOp::Mad, TriOp::Sel]), self.i(), self.i(), self.i());
                let r = self.p.tri(o, a, b, c);
                self.add_i(r);
            }
            9..=12 => {
                let o = self.rng.of(&[FAdd, FSub, FMul, FMin, FMax, FAdd, FMul, FDiv]);
                let (a, b) = (self.f(), self.f());
                if matches!(o, FDiv) && !self.taste.loose {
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
                let (c, a, b) = (self.i(), self.f(), self.f());
                let r = self.p.sel(c, a, b);
                self.floats.push(r);
            }
            15 => {
                let (o, a, b) = (self.rng.of(&[FEq, FNe, FLt, FGe]), self.f(), self.f());
                let r = self.p.bin(o, a, b);
                self.add_i(r);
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
            let (ni, nf) = (self.ints.len(), self.floats.len());
            match self.rng.below(12) {
                0 if depth < 4 => {
                    let c = self.i();
                    self.p.begin_if(c);
                    self.block(depth + 1, 4);
                    self.ints.truncate(ni);
                    self.floats.truncate(nf);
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
                    let c = self.i();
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
    let mut b = Build { p, rng: &mut rng, taste, ints, floats, vars, loops: 0 };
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
        let [mut out, mut all] = self.start(threads);
        let mut input = self.input.clone();
        cpu::run(&self.p, &self.params(threads), &mut [&mut input, &mut out, &mut all], threads).unwrap();
        [out, all]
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
