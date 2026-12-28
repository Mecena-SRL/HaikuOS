//! Programmi a caso per chi va a blocchi: cicli e condizioni che il blocco prende insieme e che qualcuno lascia prima degli altri, la
//! memoria del blocco usata come fa chi raccoglie i triangoli di una tessera, letture comuni in strade che a volte non prende nessuno.
//! E per chi va a righe con un perno ([`perno`]): lì è comune ciò che dipende da un valore letto in fila, uguale per tanti fili vicini.
use super::{AtomOp, BinOp::*, Caso, Mem, Program, Rng, UnOp, ALL, IN, OPS, OUT, R};

/// Memoria del blocco: una parola per filo, poi una per ogni atomica.
const OWN: u32 = 64;

struct Build<'a> {
    p: Box<Program<OPS>>,
    rng: &'a mut Rng,
    /// Valori uguali in tutto il blocco, e gli altri; poi le variabili.
    near: Vec<R>,
    far: Vec<R>,
    same: [R; 3],
    own: [R; 4],
    /// Nessuno scrive la memoria del blocco fino alla prossima barriera.
    still: bool,
    /// Senza memoria del blocco e senza barriere.
    rows: bool,
}

/// Dove siamo: tutto il blocco insieme, o ognuno per conto suo; e se c'è un ciclo.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Whole,
    Apart,
}
use Way::*;

impl Build<'_> {
    fn pick(&mut self, near: bool) -> R {
        match self.rng.below(3) {
            _ if near => self.rng.of(&self.near),
            0 => self.rng.of(&self.near),
            _ => self.rng.of(&self.far),
        }
    }
    /// Un valore nuovo, uguale per tutti o no.
    fn value(&mut self, near: bool) {
        let (a, b) = (self.pick(near), self.pick(near));
        let word = |p: &mut Program<OPS>, a, top| {
            let (m, two) = (p.konst(top), p.konst(2));
            let a = p.and(a, m);
            p.shl(a, two)
        };
        let r = match self.rng.below(12) {
            0..=2 => {
                // Una volta ogni tanto l'indirizzo è fuori posto: conta solo se qualcuno ci passa.
                let a = word(&mut self.p, a, if self.rng.below(8) == 0 { 2 * IN as u32 - 1 } else { IN as u32 - 1 });
                self.p.load(0, a)
            }
            3 | 4 if self.still && !self.rows => {
                let a = word(&mut self.p, a, OWN - 1);
                self.p.gload(a)
            }
            // Un'immagine con le sue righe: il blocco dice dove comincia, il posto nel blocco quanto si va avanti.
            3 | 4 if self.rows && !near => {
                let (g, l, two) = (self.p.group(), self.p.lid(), self.p.konst(2));
                let k = self.p.konst(self.rng.of(&[8, 40, 64, 71, 96]));
                let at = self.p.mul(g, k);
                let at = self.p.add(at, l);
                let at = self.p.shl(at, two);
                self.p.load(0, at)
            }
            5 => {
                let c = self.pick(near);
                self.p.sel(c, a, b)
            }
            6 => {
                let c = self.pick(near);
                let [a, b, c] = [a, b, c].map(|v| self.p.un(UnOp::IToF, v));
                self.p.fmad(a, b, c)
            }
            _ => {
                let o = self.rng.of(&[Add, Sub, Mul, And, Or, Xor, Shl, Shr, Eq, Ne, Lt, ILt, Min, Max]);
                self.p.bin(o, a, b)
            }
        };
        if near { self.near.push(r) } else { self.far.push(r) }
    }
    fn cond(&mut self, near: bool) -> R {
        let (a, b) = (self.pick(near), self.pick(near));
        let o = self.rng.of(&[Lt, ILt, Ne, Eq]);
        if self.rng.below(3) == 0 { a } else { self.p.bin(o, a, b) }
    }
    /// I valori nati in un ramo restano lì.
    fn inside(&mut self, f: impl FnOnce(&mut Self)) {
        let (n, f0) = (self.near.len(), self.far.len());
        f(self);
        self.near.truncate(n);
        self.far.truncate(f0);
    }
    fn branch(&mut self, near: bool, way: Way, depth: usize, turn: bool) {
        let c = self.cond(near);
        self.p.begin_if(c);
        self.inside(|b| b.steps(way, depth + 1, 4, turn));
        if self.rng.below(2) == 0 {
            self.p.begin_else();
            self.inside(|b| b.steps(way, depth + 1, 4, turn));
        }
        self.p.end_if();
    }
    /// Un ciclo di pochi giri. Se il blocco lo fa insieme, verso la fine ognuno può saltare al prossimo per conto suo.
    fn turns(&mut self, way: Way, depth: usize) {
        let near = way == Whole;
        let (i, zero, one, three) = (self.p.reg(), self.p.konst(0), self.p.konst(1), self.p.konst(3));
        let n = self.pick(near);
        let n = self.p.and(n, three);
        self.p.set(i, zero);
        self.p.begin_loop();
        self.inside(|b| {
            let end = b.p.ge(i, n);
            b.p.break_if(end);
            let next = b.p.add(i, one);
            b.p.set(i, next);
            if near { b.near.push(i) } else { b.far.push(i) }
            b.steps(way, depth + 1, 5, true);
            if near && b.rng.below(3) > 0 {
                if b.rng.below(2) == 0 {
                    // Una condizione comune che qualcuno lascia a metà: fino al salto erano ancora tutti insieme.
                    let c = b.cond(true);
                    b.p.begin_if(c);
                    b.inside(|b| {
                        b.straight(true, 3);
                        if b.rng.below(2) == 0 {
                            let c = b.cond(true);
                            b.p.break_if(c);
                        }
                        b.straight(true, 2);
                        b.jump();
                        b.steps(Apart, depth + 2, 3, false);
                    });
                    b.p.end_if();
                } else {
                    b.jump();
                }
                b.steps(Apart, depth + 1, 5, false);
                if b.rng.below(2) == 0 {
                    b.jump();
                    b.steps(Apart, depth + 1, 3, false);
                }
            }
        });
        self.p.end_loop();
    }
    fn jump(&mut self) {
        let c = self.cond(false);
        self.p.next_if(c);
    }
    /// Conti e variabili; quelle comuni solo se qui si passa tutti insieme.
    fn straight(&mut self, whole: bool, n: usize) {
        for _ in 0..n {
            match self.rng.below(5) {
                0 if whole => {
                    let (r, v) = (self.rng.of(&self.same), self.pick(true));
                    self.p.set(r, v);
                }
                1 => {
                    let (r, v) = (self.rng.of(&self.own), self.pick(false));
                    self.p.set(r, v);
                }
                k => self.value(k > 2),
            }
        }
    }
    /// Ognuno scrive la sua parola, qualcuno tiene un conto comune; poi si legge tutti.
    fn share(&mut self, depth: usize) {
        self.p.barrier();
        self.still = false;
        let (l, two, v) = (self.p.lid(), self.p.konst(2), self.pick(false));
        let at = self.p.shl(l, two);
        let c = self.cond(false);
        self.p.begin_if(c);
        self.p.gstore(at, v);
        self.p.end_if();
        let k = self.rng.below(ALL);
        let o = [AtomOp::Add, AtomOp::And, AtomOp::Or, AtomOp::Xor, AtomOp::Min, AtomOp::Max, AtomOp::IMin, AtomOp::IMax][k];
        self.inside(|b| {
            b.turns(Apart, depth + 1);
            let (at, v) = (b.p.konst(4 * (OWN + k as u32)), b.pick(false));
            b.p.atom(o, Mem::Group, at, v);
        });
        self.p.barrier();
        self.still = true;
        self.inside(|b| {
            let at = b.p.konst(4 * (OWN + k as u32));
            let v = b.p.gload(at);
            b.near.push(v);
            b.steps(Whole, depth + 1, 6, false);
        });
        self.p.barrier();
        self.still = true;
    }
    fn steps(&mut self, way: Way, depth: usize, n: usize, turn: bool) {
        let whole = way == Whole;
        for _ in 0..n {
            if self.p.ops().len() > OPS - 400 {
                return;
            }
            match self.rng.below(14) {
                0 if depth < 4 => self.branch(true, way, depth, turn),
                1 if depth < 4 => self.branch(false, Apart, depth, turn && !whole),
                2 if depth < 3 => self.turns(way, depth),
                3 if depth < 3 => self.turns(Apart, depth),
                4 if whole && depth < 3 && !self.rows => self.share(depth),
                5 if turn => {
                    let c = self.cond(whole);
                    if self.rng.below(2) == 0 { self.p.break_if(c) } else { self.p.next_if(c) }
                }
                6 => {
                    let k = self.rng.below(2);
                    let (at, v) = (self.p.konst(4 * k as u32), self.pick(false));
                    self.p.atom([AtomOp::Add, AtomOp::And][k], Mem::Buf(2), at, v);
                }
                7 if whole && self.still && !self.rows => self.p.barrier(),
                _ => self.straight(whole, 1),
            }
        }
    }
}

pub fn blocchi(seed: u64) -> Caso {
    fai(seed, false)
}
/// Tre blocchi al più: di più l'ingresso non ne ha in fila.
pub fn perno(seed: u64) -> Caso {
    fai(seed, true)
}
fn fai(seed: u64, rows: bool) -> Caso {
    let mut rng = Rng(seed ^ 0xb10c_0000);
    let mut p = Box::new(Program::<OPS>::new());
    p.block = if rows { rng.of(&[8, 16, 64]) } else { rng.of(&[1, 3, 4, 7, 8, 12, 20, 33, 64]) };
    p.group = if rows { 0 } else { OWN + ALL as u32 };
    let params = (0..32).map(|_| rng.int()).collect();
    let mut input: Vec<u32> = (0..IN).map(|_| rng.int()).collect();
    let (gid, lid) = (p.gid(), p.lid());
    let common = if rows {
        // Lo stesso valore per un tratto, lungo o corto.
        let long = rng.of(&[2, 6, 20, 90]);
        let mut at = 0;
        while at < IN {
            let (n, v) = (1 + rng.below(long), input[at]);
            input[at..IN.min(at + n)].fill(v);
            at += n;
        }
        let two = p.konst(2);
        let at = p.shl(gid, two);
        p.load(0, at)
    } else {
        p.group()
    };
    let mut near = vec![common];
    near.extend((0..6).map(|k| if k < 4 { p.param(k) } else { p.konst(rng.int()) }));
    let same = core::array::from_fn(|k| {
        let r = p.reg();
        p.set(r, near[k + 1]);
        r
    });
    let own = core::array::from_fn(|k| {
        let r = p.reg();
        p.set(r, [gid, lid][k % 2]);
        r
    });
    near.extend(same);
    let mut b = Build { p, rng: &mut rng, near, far: vec![gid, lid, own[0], own[1], own[2], own[3]], same, own, still: true, rows };
    b.steps(Whole, 0, 14, false);
    let (width, mut out) = (b.p.konst(4 * OUT as u32), b.same.to_vec());
    out.extend(b.own);
    if rows {
        // Abbastanza letture perché il perno convenga.
        let (mask, two, mut sum) = (b.p.konst(IN as u32 - 1), b.p.konst(2), gid);
        for k in 0..10 {
            let k = b.p.konst(37 * k);
            let at = b.p.add(common, k);
            let at = b.p.and(at, mask);
            let at = b.p.shl(at, two);
            let v = b.p.load(0, at);
            sum = b.p.xor(sum, v);
        }
        out.push(sum);
    }
    out.resize_with(OUT, || b.pick(false));
    // A volte un piano per ogni uscita, dove il filo va in fila cogli altri: e chi è lo dicono il blocco e il posto nel blocco.
    let planes = rows && b.rng.below(2) == 0;
    let block = b.p.block;
    let row = if planes {
        let (g, k, four) = (b.p.group(), b.p.konst(block), b.p.konst(4));
        let at = b.p.mul(g, k);
        let at = b.p.add(at, lid);
        b.p.mul(at, four)
    } else {
        b.p.mul(gid, width)
    };
    for (k, v) in out.into_iter().enumerate() {
        let at = b.p.konst(4 * k as u32 * if planes { 3 * block } else { 1 });
        let at = b.p.add(row, at);
        b.p.store(1, at, v);
    }
    Caso { p: b.p, params, input, float: [false; OUT], planes }
}
