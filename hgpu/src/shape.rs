//! Che cosa si sa di un programma senza eseguirlo: come cambia ogni valore da un filo all'altro,
//! tra quali limiti sta, quali fili fanno la stessa strada. Lo usano chi divide un lancio tra più
//! schede (`uses`), chi compila per il processore e il controllo delle barriere.
//!
//! Ogni valore è `passo × filo + resto`: del resto si sa per chi è uguale e tra quali estremi sta. Di un float si sa anche fra quali
//! numeri sta ([`Real`]).
//! Si parte supponendo tutto uguale e si ripassa il programma finché niente peggiora più.

use crate::{math, opt, BinOp as B, Code, Mem, Op, Sys, TriOp as T, UnOp as U, BUFS, R};
use alloc::{vec, vec::Vec};

/// Per quali fili una cosa è uguale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Same {
    No,
    /// Per i fili che vanno insieme: quelli dello stesso blocco.
    Near,
    All,
}

/// Un valore letto come float: tra quali estremi sta quando è un numero, e se può non esserlo. Lo zero conta col suo segno: ciò che
/// sta sopra +0 non è mai -0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Real {
    pub lo: f32,
    pub hi: f32,
    pub nan: bool,
}
/// Il minore, con -0 prima di +0.
fn least(a: f32, b: f32) -> f32 {
    if a.total_cmp(&b).is_le() { a } else { b }
}
fn most(a: f32, b: f32) -> f32 {
    -least(-a, -b)
}
impl Real {
    const ANY: Real = Real { lo: f32::NEG_INFINITY, hi: f32::INFINITY, nan: true };

    const fn is(v: u32) -> Self {
        let f = f32::from_bits(v);
        if f.is_nan() { Self::ANY } else { Real { lo: f, hi: f, nan: false } }
    }
    fn or(self, o: Self) -> Self {
        Real { lo: least(self.lo, o.lo), hi: most(self.hi, o.hi), nan: self.nan | o.nan }
    }
    pub(crate) fn finite(self) -> bool {
        self.lo.is_finite() && self.hi.is_finite()
    }
    /// `f` di un valore: basta sapere quanto fa agli estremi.
    fn map(self, f: impl Fn(f32) -> f32) -> Self {
        let (a, b) = (f(self.lo), f(self.hi));
        Real { lo: least(a, b), hi: most(a, b), nan: self.nan }
    }
    /// `f` di due valori, che agli angoli ha i suoi estremi. Un infinito può sempre dare qualcosa che non è un numero.
    fn both(self, o: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        if !self.finite() || !o.finite() {
            return Self::ANY;
        }
        let r = [f(self.lo, o.lo), f(self.lo, o.hi), f(self.hi, o.lo), f(self.hi, o.hi)].map(|v| Real { lo: v, hi: v, nan: self.nan | o.nan });
        r[0].or(r[1]).or(r[2]).or(r[3])
    }
    /// Quanto fa [`B::FMin`]: se uno non è un numero l'altro, e fra due uguali il secondo.
    fn min(self, o: Self) -> Self {
        let hi = least(self.hi, o.hi);
        let hi = if hi == 0.0 && o.lo <= 0.0 && o.hi.is_sign_positive() { 0.0 } else { hi };
        let hi = if self.nan { most(hi, o.hi) } else { hi };
        Real { lo: least(self.lo, o.lo), hi: if o.nan { most(hi, self.hi) } else { hi }, nan: self.nan & o.nan }
    }
    fn neg(self) -> Self {
        self.map(|v| -v)
    }
    /// Un conto che ogni scheda arrotonda a modo suo: qualche passo in più per parte.
    fn loose(self) -> Self {
        let by = |v: f32, out: bool| v * if out { 1.0 + 5e-7 } else { 1.0 - 5e-7 };
        Real { lo: by(self.lo, self.lo < 0.0), hi: by(self.hi, self.hi > 0.0), ..self }
    }
    /// Quoziente, se di là non c'è lo zero.
    fn over(self, o: Self) -> Self {
        if o.lo > 0.0 || o.hi < 0.0 { self.both(o, |a, b| a / b).loose() } else { Self::ANY }
    }
    /// Sommargli zero non lo cambia: è un numero, e mai -0.
    pub(crate) fn plain(self) -> bool {
        !self.nan && (self.lo.is_sign_positive() || self.hi < 0.0)
    }
    /// [`B::FMax`] dei due è sempre il primo, bit per bit.
    pub(crate) fn wins(self, o: Self) -> bool {
        let same = self.lo == o.hi && (self.lo != 0.0 || self.lo.is_sign_positive() && o.lo.is_sign_positive());
        !self.nan && !o.nan && (self.lo > o.hi || same)
    }
    /// [`B::FMin`] dei due è sempre il primo.
    pub(crate) fn loses(self, o: Self) -> bool {
        self.neg().wins(o.neg())
    }
    /// Il vero o falso di un confronto, se è sempre quello.
    pub(crate) fn compare(self, o: B, b: Self) -> Option<bool> {
        let (sure, below, above) = (!self.nan && !b.nan, self.hi < b.lo, self.lo >= b.hi);
        match o {
            B::FLt if below && sure || above => Some(below),
            B::FGe if above && sure || below => Some(above),
            B::FEq | B::FNe if below || self.lo > b.hi => Some(o == B::FNe),
            _ => None,
        }
    }
}

/// Forma di un valore. Con `step` = 0 il resto è il valore intero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Quanto cresce da un filo al successivo.
    pub step: u32,
    /// Per chi il resto è uguale.
    pub same: Same,
    /// Estremi del resto.
    pub lo: u32,
    pub hi: u32,
    /// Il valore intero non supera mai questo.
    pub top: u32,
    /// Bit a zero in fondo al valore.
    pub zeros: u32,
    pub real: Real,
}

impl Shape {
    const fn is(v: u32) -> Self {
        Shape { step: 0, same: Same::All, lo: v, hi: v, top: v, zeros: v.trailing_zeros(), real: Real::is(v) }
    }
    pub(crate) const fn any(same: Same) -> Self {
        Shape { step: 0, same, lo: 0, hi: !0, top: !0, zeros: 0, real: Real::ANY }
    }
    /// Tra zero e `top`.
    const fn upto(same: Same, top: u32) -> Self {
        Shape { hi: top, top, ..Self::any(same) }
    }
    const fn real(same: Same, real: Real) -> Self {
        Shape { real, ..Self::any(same) }
    }
    /// Per chi è uguale il valore intero.
    pub fn flat(&self) -> Same {
        if self.step == 0 { self.same } else { Same::No }
    }
    /// Il valore, se è sempre lo stesso.
    pub fn known(&self) -> Option<u32> {
        (self.step == 0 && self.lo == self.hi && self.same == Same::All).then_some(self.lo)
    }

    fn add(self, o: Self) -> Self {
        let (lo, hi) = match self.hi.checked_add(o.hi) {
            Some(hi) => (self.lo + o.lo, hi),
            None => (0, !0),
        };
        let top = self.top.checked_add(o.top).unwrap_or(!0);
        Shape { step: self.step.wrapping_add(o.step), same: self.same.min(o.same), lo, hi, top, zeros: self.zeros.min(o.zeros), real: Real::ANY }
    }
    fn mul(self, o: Self) -> Self {
        let zeros = (self.zeros + o.zeros).min(32);
        let top = self.top.checked_mul(o.top).unwrap_or(!0);
        let (x, k) = if o.known().is_some() { (self, o.lo) } else { (o, self.lo) };
        if self.known().or(o.known()).is_none() && (self.step | o.step) != 0 {
            return Shape { zeros, top, ..Self::any(Same::No) };
        }
        let step = if x.step == 0 { 0 } else { x.step.wrapping_mul(k) };
        let (lo, hi) = self.hi.checked_mul(o.hi).map_or((0, !0), |hi| (self.lo * o.lo, hi));
        Shape { step, same: self.same.min(o.same), lo, hi, top, zeros, real: Real::ANY }
    }
    /// Un valore che può essere l'uno o l'altro; i fili di `same` scelgono insieme.
    fn or(self, o: Self, same: Same) -> Self {
        let zeros = self.zeros.min(o.zeros);
        let (top, real) = (self.top.max(o.top), self.real.or(o.real));
        if self.step != o.step {
            return Shape { zeros, top, hi: top, real, ..Self::any(Same::No) };
        }
        let same = if self == o && self.known().is_some() { Same::All } else { self.same.min(o.same).min(same) };
        Shape { step: self.step, same, lo: self.lo.min(o.lo), hi: self.hi.max(o.hi), top, zeros, real }
    }
}

/// Come un programma usa un buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uso {
    Nessuno,
    Legge,
    /// Il filo `g` tocca solo i byte da `g × passo` a `(g + 1) × passo`, finché il conto sta in
    /// 32 bit: più schede possono fare tratti diversi e ognuna restituisce il suo pezzo.
    Suo { passo: u32 },
    /// Scrive dove vuole.
    Ovunque,
}

pub struct Shapes {
    /// Forma di ogni registro.
    pub regs: Vec<Shape>,
    /// Quali fili fanno la stessa strada fino a ogni operazione.
    pub path: Vec<Same>,
    /// Per ogni `If` e `Loop`, quali fili scelgono insieme.
    pub fork: Vec<Same>,
    /// Per ogni `Loop`, quali fili ne escono insieme: anche se in un giro qualcuno salta la fine (`NextIf`), al prossimo ci sono tutti.
    pub quit: Vec<Same>,
}

/// Chi «va insieme» (`Same::Near`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// I fili di un blocco.
    Block,
    /// I fili di una riga: chi compila tiene ferma questa operazione, una divisione del numero del
    /// filo. Con `None` la riga è il lancio intero.
    Row(Option<usize>),
    /// I fili di un vettore, che comincia sempre da un multiplo di 8: tutti, o quelli per cui questa operazione dà lo stesso valore.
    Vector(Option<usize>),
}

/// Quali letture della memoria del blocco danno a tutti lo stesso valore, se l'indirizzo è lo stesso: quelle che non si incontrano
/// mai con una scrittura fra due barriere.
fn still(ops: &[Op]) -> Vec<bool> {
    // Il programma a pezzi, e da quale si passa a quale senza barriere. `starts`: il primo pezzo e quelli dopo una barriera.
    let (mut ways, mut starts, mut count, mut now) = (Vec::new(), vec![0], 1, 0);
    // Rami aperti. Condizione: dove comincia e dove finisce l'altra metà. Ciclo: cima e uscita.
    let mut open: Vec<(usize, usize, bool)> = Vec::new();
    let mut at = Vec::with_capacity(ops.len());
    let mut wet = Vec::new();
    for op in ops {
        at.push(now);
        let mut new = || {
            count += 1;
            count - 1
        };
        match op {
            Op::Barrier => {
                now = new();
                starts.push(now);
            }
            Op::If(_) => open.push((now, now, false)),
            Op::Else => {
                if let Some(o) = open.last_mut() {
                    (o.1, now) = (now, o.0);
                }
            }
            Op::EndIf => {
                if let Some(o) = open.pop().filter(|o| o.1 != now) {
                    let end = new();
                    ways.extend([(now, end), (o.1, end)]);
                    now = end;
                }
            }
            Op::Loop => {
                let top = new();
                ways.push((now, top));
                open.push((top, new(), true));
                now = top;
            }
            Op::BreakIf(_) => ways.extend(open.iter().rfind(|o| o.2).map(|o| (now, o.1))),
            Op::NextIf(_) => ways.extend(open.iter().rfind(|o| o.2).map(|o| (now, o.0))),
            Op::EndLoop => {
                if let Some(o) = open.pop() {
                    ways.push((now, o.0));
                    now = o.1;
                }
            }
            Op::Load(..) => {}
            _ if op.mem() == Some(Mem::Group) => wet.push(now),
            _ => {}
        }
    }
    let mut moving = vec![false; count];
    for s in starts {
        let (mut seen, mut todo) = (vec![false; count], vec![s]);
        while let Some(n) = todo.pop() {
            if !core::mem::replace(&mut seen[n], true) {
                todo.extend(ways.iter().filter(|w| w.0 == n).map(|w| w.1));
            }
        }
        if wet.iter().any(|w| seen[*w]) {
            moving.iter_mut().zip(seen).for_each(|(m, s)| *m |= s);
        }
    }
    at.into_iter().map(|a| !moving[a]).collect()
}

/// Di quanti fili sono i gruppi che fanno `o` e `k` dal numero del filo, se sono fatti di vettori interi.
fn whole(o: B, k: Shape) -> Option<u32> {
    let k = k.known()?;
    let k = match o {
        B::And => k.checked_add(1).filter(|k| k.is_power_of_two())?,
        B::Shr => 1 << (k & 31),
        _ => k,
    };
    (k > 0 && k % 8 == 0).then_some(k)
}

pub fn of(p: Code<'_>, near: Near) -> Shapes {
    let row = if let Near::Row(r) | Near::Vector(r) = near { r } else { None };
    let ops = p.ops();
    let still = if near == Near::Block { still(ops) } else { Vec::new() };
    let tight = near == Near::Block || matches!(near, Near::Vector(_)) && p.block() % 8 == 0;
    let mut now: Vec<Option<Shape>> = vec![None; p.regs()];
    let mut path = vec![Same::All; ops.len()];
    let mut fork = vec![Same::All; ops.len()];
    let mut quit = fork.clone();
    let written: [bool; BUFS] = core::array::from_fn(|b| ops.iter().any(|o| o.mem() == Some(Mem::Buf(b as u8)) && !matches!(o, Op::Load(..))));
    let (mut writes, mut born) = (vec![0u8; p.regs()], vec![0; p.regs()]);
    for (i, d) in ops.iter().enumerate().filter_map(|(i, o)| Some((i, o.dst()?.0 as usize))) {
        (writes[d], born[d]) = ((writes[d] + 1).min(2), i);
    }
    let def = |r: R| (writes[r.0 as usize] == 1).then(|| ops[born[r.0 as usize]]);
    let mut round = 0;
    let mut more = true;
    while core::mem::take(&mut more) {
        round += 1;
        // I rami aperti, e per i cicli chi non ha ancora saltato la fine di questo giro.
        let mut open: Vec<(usize, Same)> = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            let is_loop = |at: usize| matches!(ops[at], Op::Loop);
            let from = |open: &[(usize, Same)]| open.iter().fold(Same::All, |s, &(at, next)| s.min(if is_loop(at) { quit[at].min(next) } else { fork[at] }));
            let here = from(&open);
            path[i] = here;
            let g = |r: R| now[r.0 as usize].unwrap_or(Shape::is(0));
            let new = match *op {
                _ if row == Some(i) => Shape::any(Same::Near),
                // Senza blocchi, posto e blocco cambiano da un filo all'altro senza regola. Ma un vettore sta tutto in un blocco di
                // vettori interi.
                Op::Sys(_, Sys::Lid) if !tight => Shape::upto(Same::No, p.block() - 1),
                Op::Sys(_, Sys::Group) if !tight => Shape::any(Same::No),
                // Il posto e il numero in un gruppo di fili che contiene vettori interi.
                Op::Bin(o @ (B::And | B::Shr | B::Rem | B::Div), _, a, b) if matches!(near, Near::Vector(_)) && matches!(def(a), Some(Op::Sys(_, Sys::Gid))) && whole(o, g(b)).is_some() => {
                    let k = whole(o, g(b)).unwrap_or(8);
                    if matches!(o, B::And | B::Rem) { Shape { step: 1, top: k - 1, ..Shape::any(Same::Near) } } else { Shape::upto(Same::Near, !0 / k) }
                }
                Op::Load(_, Mem::Buf(b), a) if !written[b as usize] => Shape::any(g(a).flat()),
                Op::Load(_, Mem::Group, a) if still.get(i) == Some(&true) => Shape::any(g(a).flat().min(Same::Near)),
                Op::If(c) => {
                    fork[i] = g(c).flat();
                    open.push((i, Same::All));
                    continue;
                }
                Op::Loop => {
                    open.push((i, Same::All));
                    continue;
                }
                Op::BreakIf(c) | Op::NextIf(c) => {
                    // Chi esce si separa dagli altri per tutto il ciclo, chi salta fino al prossimo giro.
                    if let Some(at) = open.iter().rposition(|o| is_loop(o.0)) {
                        let inside = from(&open[at..]).min(g(c).flat());
                        let top = open[at].0;
                        if matches!(op, Op::NextIf(_)) {
                            open[at].1 = inside.min(open[at].1);
                        } else {
                            more |= inside < quit[top];
                            quit[top] = inside.min(quit[top]);
                        }
                        fork[top] = inside.min(fork[top]);
                    }
                    continue;
                }
                Op::EndIf | Op::EndLoop => {
                    open.pop();
                    continue;
                }
                Op::Store(..) | Op::Barrier | Op::Else => continue,
                _ => value(op, p.block(), g, def),
            };
            let Some(d) = op.dst().map(|d| d.0 as usize) else { continue };
            let new = match now[d] {
                // Una variabile vale una qualunque delle sue scritture; chi non passa di qui la
                // tiene com'era. I limiti che dopo tre giri crescono ancora non si inseguono.
                Some(old) if writes[d] > 1 => {
                    let n = old.or(new, here);
                    if n != old && round > 3 { Shape { lo: 0, hi: !0, top: !0, zeros: 0, real: Real::ANY, ..n } } else { n }
                }
                None if writes[d] > 1 => Shape { same: new.same.min(here), ..new },
                _ => new,
            };
            more |= now[d] != Some(new);
            now[d] = Some(new);
        }
    }
    Shapes { regs: now.into_iter().map(|s| s.unwrap_or(Shape::any(Same::No))).collect(), path, fork, quit }
}

/// Forma del risultato di un'operazione, da quelle dei suoi operandi. `def`: come è nato un registro che non cambia.
pub(crate) fn value(op: &Op, block: u32, g: impl Fn(R) -> Shape, def: impl Fn(R) -> Option<Op>) -> Shape {
    // Il minimo tra gli operandi, per ciò che non ha una regola sua.
    let flat = op.src().fold(Same::All, |s, r| s.min(g(r).flat()));
    match *op {
        Op::Const(_, v) => Shape::is(v),
        Op::Param(..) => Shape::any(Same::All),
        Op::Sys(_, Sys::Gid) => Shape { step: 1, hi: 0, ..Shape::any(Same::All) },
        Op::Sys(_, Sys::Lid) => Shape { step: 1, top: block - 1, ..Shape::any(Same::Near) },
        Op::Sys(_, Sys::Group) => Shape::upto(Same::Near, !0 / block),
        Op::Un(U::Mov, _, a) => g(a),
        Op::Un(o, _, a) => un(o, g(a), flat),
        Op::Tri(T::Mad, _, a, b, c) => g(a).mul(g(b)).add(g(c)),
        Op::Tri(T::Sel, _, c, a, b) => g(a).or(g(b), g(c).flat()),
        // Quanto avanza da un intero.
        Op::Bin(B::FSub, _, a, b) if matches!(def(b), Some(Op::Un(U::FFloor, _, x)) if x == a) && def(a).is_some() => {
            let r = g(a).real;
            Shape::real(flat, Real { lo: 0.0, hi: 1.0, nan: r.nan || !r.finite() })
        }
        Op::Bin(o, _, a, b) => bin(o, g(a), g(b), flat),
        Op::Tri(T::FMad, _, a, b, c) => {
            let [a, b, c] = [a, b, c].map(|r| g(r).real);
            // Una scheda arrotonda una volta, un'altra due.
            let at = |k: f32| a.both(b, |a, b| math::fma(a, b, k)).or(a.both(b, |a, b| a * b + k));
            let real = if c.finite() { at(c.lo).or(at(c.hi)) } else { Real::ANY };
            Shape::real(flat, Real { nan: real.nan | c.nan, ..real })
        }
        _ => Shape::any(Same::No),
    }
}

fn un(o: U, a: Shape, flat: Same) -> Shape {
    let r = a.real;
    // Da intero: sotto 2³¹ non è negativo.
    let from = |lo: f32, hi: f32| Real { lo, hi, nan: false };
    let real = match o {
        U::Ones => return Shape::upto(flat, 32),
        U::FToH => return Shape::upto(flat, 0xFFFF),
        // Chi non è un numero fa zero, chi è troppo grande il massimo.
        U::FToI if r.lo > -1.0 => return Shape::upto(flat, r.hi.max(0.0) as i32 as u32),
        U::FToU => return Shape::upto(flat, r.hi.max(0.0) as u32),
        U::IToF if a.top < 1 << 31 => from(if a.step == 0 { a.lo as f32 } else { 0.0 }, a.top as f32),
        U::IToF => from(i32::MIN as f32, -(i32::MIN as f32)),
        U::UToF => from(0.0, a.top as f32),
        U::FNeg => r.neg(),
        U::FAbs => Real { lo: if r.lo >= 0.0 { r.lo.abs() } else { 0.0 }, hi: r.hi.max(-r.lo).abs(), nan: r.nan },
        U::FSqrt if r.hi >= 0.0 => {
            let (lo, nan) = if r.lo < 0.0 { (-0.0, true) } else { (r.lo, r.nan) };
            Real { lo, nan, ..r }.map(|v| f32::from_bits(o.eval(v.to_bits()))).loose()
        }
        U::FRcp => Real::is(1f32.to_bits()).over(r),
        U::FFloor | U::FCeil | U::FTrunc | U::FRound => r.map(|v| f32::from_bits(o.eval(v.to_bits()))),
        _ => Real::ANY,
    };
    Shape::real(flat, real)
}

fn bin(o: B, a: Shape, b: Shape, flat: Same) -> Shape {
    let both = a.step == 0 && b.step == 0;
    match o {
        B::Add => a.add(b),
        B::Sub => {
            let (lo, hi) = if a.lo >= b.hi { (a.lo - b.hi, a.hi - b.lo) } else { (0, !0) };
            Shape { step: a.step.wrapping_sub(b.step), same: a.same.min(b.same), lo, hi, top: if both { hi } else { !0 }, zeros: a.zeros.min(b.zeros), real: Real::ANY }
        }
        B::Mul => a.mul(b),
        B::Shl if b.known().is_some() => a.mul(Shape::is(1 << (b.lo & 31))),
        // Bit che non si toccano: è una somma.
        B::Or | B::Xor if a.zeros < 32 && b.top >> a.zeros == 0 || b.zeros < 32 && a.top >> b.zeros == 0 => a.add(b),
        B::Or | B::Xor => {
            let top = !0u32 >> (a.top | b.top).leading_zeros().min(31);
            Shape { zeros: a.zeros.min(b.zeros), ..Shape::upto(flat, top) }
        }
        B::And => Shape { zeros: a.zeros.max(b.zeros), ..Shape::upto(flat, a.top.min(b.top)) },
        B::Shr if b.known().is_some() => Shape { zeros: a.zeros.saturating_sub(b.lo & 31), lo: if both { a.lo >> (b.lo & 31) } else { 0 }, ..Shape::upto(flat, a.top >> (b.lo & 31)) },
        B::Div if b.known().is_some_and(|k| k != 0) => Shape::upto(flat, a.top / b.lo),
        B::Rem if b.known().is_some_and(|k| k != 0) => Shape::upto(flat, a.top.min(b.lo - 1)),
        // Di quanto non si sa, ma non cresce.
        B::Shr => Shape::upto(flat, a.top),
        B::Min => Shape::upto(flat, a.top.min(b.top)),
        B::Max => Shape { lo: if both { a.lo.max(b.lo) } else { 0 }, ..Shape::upto(flat, a.top.max(b.top)) },
        B::FAdd => Shape::real(flat, a.real.both(b.real, |a, b| a + b)),
        B::FSub => Shape::real(flat, a.real.both(b.real, |a, b| a - b)),
        B::FMul => Shape::real(flat, a.real.both(b.real, |a, b| a * b)),
        B::FDiv => Shape::real(flat, a.real.over(b.real)),
        B::FMin => Shape::real(flat, a.real.min(b.real)),
        B::FMax => Shape::real(flat, a.real.neg().min(b.real.neg()).neg()),
        _ => Shape::any(flat),
    }
}

/// Per ogni operazione: scrive una variabile che qualche filo, spento in quel momento, può ancora leggere com'era? Un filo spento aspetta
/// l'altrimenti o la fine di una condizione, il prossimo giro di un ciclo o la sua uscita: conta che cosa si legge da lì in poi. `fork` e
/// `quit` sono quelli di [`Shapes`].
pub(crate) fn keeps(ops: &[Op], fork: &[Same], quit: &[Same]) -> Vec<bool> {
    let mut count = 0;
    let vars: Vec<Option<usize>> = opt::writes(ops).into_iter().map(|w| (w > 1).then(|| (count, count += 1).0)).collect();
    let (var, none) = (|r: R| vars[r.0 as usize], vec![0u64; count.div_ceil(64)]);
    let join = |a: &mut Vec<u64>, b: &[u64]| a.iter_mut().zip(b).for_each(|(a, b)| *a |= b);
    // Per ogni condizione e ogni ciclo, le variabili che si leggono dall'altrimenti (o dalla cima) e da dopo la fine. Si va all'indietro,
    // finché ciò che serve in cima ai cicli non cresce più.
    let mut wait: Vec<[Vec<u64>; 2]> = ops.iter().map(|o| [(); 2].map(|_| if matches!(o, Op::If(_) | Op::Loop) { none.clone() } else { Vec::new() })).collect();
    // Dove comincia ciò che finisce qui.
    let (mut start, mut open) = (vec![0; ops.len()], Vec::new());
    for (i, op) in ops.iter().enumerate() {
        match op {
            Op::If(_) | Op::Loop => open.push(i),
            Op::EndIf | Op::EndLoop => start[i] = open.pop().unwrap_or(0),
            _ => {}
        }
    }
    let mut more = count > 0;
    while core::mem::take(&mut more) {
        let mut live = none.clone();
        let mut open: Vec<usize> = Vec::new();
        for (i, op) in ops.iter().enumerate().rev() {
            let round = || open.iter().rfind(|i| matches!(ops[**i], Op::Loop)).map_or(0, |i| *i);
            match op {
                Op::EndIf => {
                    open.push(start[i]);
                    wait[start[i]] = [live.clone(), live.clone()];
                }
                Op::Else => {
                    let w = &mut wait[*open.last().unwrap_or(&0)];
                    w[0] = core::mem::replace(&mut live, w[1].clone());
                }
                Op::EndLoop => {
                    open.push(start[i]);
                    let w = &mut wait[start[i]];
                    w[1] = core::mem::replace(&mut live, w[0].clone());
                }
                Op::If(_) => {
                    open.pop();
                    join(&mut live, &wait[i][0]);
                }
                Op::Loop => {
                    open.pop();
                    join(&mut live, &wait[i][0]);
                    more |= live != wait[i][0];
                    wait[i][0] = live.clone();
                }
                Op::BreakIf(_) => join(&mut live, &wait[round()][1]),
                Op::NextIf(_) => join(&mut live, &wait[round()][0]),
                _ => {}
            }
            if let Some(v) = op.dst().and_then(var) {
                live[v / 64] &= !(1 << (v % 64));
            }
            op.src().filter_map(var).for_each(|v| live[v / 64] |= 1 << (v % 64));
        }
    }
    // I rami aperti: per una condizione se si è nell'altrimenti, per un ciclo se qualcuno può essere già al giro dopo.
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut keeps = |(i, op): (usize, &Op)| {
        match op {
            Op::If(_) | Op::Loop => open.push((i, false)),
            Op::EndIf | Op::EndLoop => _ = open.pop(),
            Op::Else => open.last_mut().into_iter().for_each(|o| o.1 = true),
            Op::NextIf(_) => open.iter_mut().rfind(|o| matches!(ops[o.0], Op::Loop)).into_iter().for_each(|o| o.1 = true),
            _ => {}
        }
        let v = op.dst().and_then(var)?;
        let reads = |i: usize, k: usize| wait[i][k][v / 64] >> (v % 64) & 1 != 0;
        Some(open.iter().any(|&(i, then)| match ops[i] {
            Op::Loop => quit[i] == Same::No && reads(i, 1) || then && fork[i] == Same::No && reads(i, 0),
            _ => fork[i] == Same::No && reads(i, then as usize),
        }))
    };
    ops.iter().enumerate().map(|o| keeps(o) == Some(true)).collect()
}

/// Come il programma usa ogni buffer.
pub fn uses(p: Code<'_>) -> [Uso; BUFS] {
    let s = of(p, Near::Block);
    core::array::from_fn(|b| {
        let all = || p.ops().iter().filter(move |o| o.mem() == Some(Mem::Buf(b as u8)));
        if all().all(|o| matches!(o, Op::Load(..))) {
            return if all().next().is_none() { Uso::Nessuno } else { Uso::Legge };
        }
        let mut passo = 0;
        for a in all().filter_map(|o| o.src().next()).map(|r| s.regs[r.0 as usize]) {
            let fits = (4..1 << 31).contains(&a.step) && a.hi <= a.step - 4 && (passo == 0 || passo == a.step);
            if !fits {
                return Uso::Ovunque;
            }
            passo = a.step;
        }
        Uso::Suo { passo }
    })
}

/// Un bit per ogni buffer `Suo` che nessuno legge e ogni filo riscrive per intero, qualunque strada
/// faccia: ciò che c'era prima non serve, nemmeno a chi fa solo un tratto del lancio.
pub fn fills(p: Code<'_>) -> u8 {
    let (s, uses) = (of(p, Near::Block), uses(p));
    let (mut open, mut words) = (0, [0u64; BUFS]);
    for op in p.ops() {
        match *op {
            Op::If(_) | Op::Loop => open += 1,
            Op::EndIf | Op::EndLoop => open -= 1,
            Op::Store(Mem::Buf(b), a, _) => {
                let a = s.regs[a.0 as usize];
                if open == 0 && a.lo == a.hi && a.lo < 256 {
                    words[b as usize] |= 1 << (a.lo / 4);
                }
            }
            _ => {}
        }
    }
    let read = |b: usize| p.ops().iter().any(|o| o.mem() == Some(Mem::Buf(b as u8)) && !matches!(o, Op::Store(..)));
    let whole = |b: usize| matches!(uses[b], Uso::Suo { passo } if words[b].count_ones() == passo / 4) && !read(b);
    (0..BUFS).filter(|b| whole(*b)).fold(0, |m, b| m | 1 << b)
}
