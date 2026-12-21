//! Che cosa si sa di un programma senza eseguirlo: come cambia ogni valore da un filo all'altro,
//! tra quali limiti sta, quali fili fanno la stessa strada. Lo usano chi divide un lancio tra più
//! schede (`uses`), chi compila per il processore e il controllo delle barriere.
//!
//! Ogni valore è `passo × filo + resto`: del resto si sa per chi è uguale e tra quali estremi sta.
//! Si parte supponendo tutto uguale e si ripassa il programma finché niente peggiora più.

use crate::{BinOp as B, Code, Mem, Op, Sys, TriOp as T, UnOp as U, BUFS};
use alloc::{vec, vec::Vec};

/// Per quali fili una cosa è uguale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Same {
    No,
    /// Per i fili che vanno insieme: quelli dello stesso blocco.
    Near,
    All,
}

/// Forma di un valore. Con `step` = 0 il resto è il valore intero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

impl Shape {
    const fn is(v: u32) -> Self {
        Shape { step: 0, same: Same::All, lo: v, hi: v, top: v, zeros: v.trailing_zeros() }
    }
    const fn any(same: Same) -> Self {
        Shape { step: 0, same, lo: 0, hi: !0, top: !0, zeros: 0 }
    }
    /// Tra zero e `top`.
    const fn upto(same: Same, top: u32) -> Self {
        Shape { step: 0, same, lo: 0, hi: top, top, zeros: 0 }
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
        Shape { step: self.step.wrapping_add(o.step), same: self.same.min(o.same), lo, hi, top, zeros: self.zeros.min(o.zeros) }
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
        Shape { step, same: self.same.min(o.same), lo, hi, top, zeros }
    }
    /// Un valore che può essere l'uno o l'altro; i fili di `same` scelgono insieme.
    fn or(self, o: Self, same: Same) -> Self {
        let zeros = self.zeros.min(o.zeros);
        let top = self.top.max(o.top);
        if self.step != o.step {
            return Shape { zeros, top, hi: top, ..Self::any(Same::No) };
        }
        let same = if self == o && self.known().is_some() { Same::All } else { self.same.min(o.same).min(same) };
        Shape { step: self.step, same, lo: self.lo.min(o.lo), hi: self.hi.max(o.hi), top, zeros }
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
}

/// `row`: operazione (una divisione del numero del filo) che chi compila tiene ferma lungo una
/// riga; allora «insieme» vanno i fili della riga, non quelli del blocco.
pub fn of(p: Code<'_>, row: Option<usize>) -> Shapes {
    let ops = p.ops();
    let mut now: Vec<Option<Shape>> = vec![None; p.regs()];
    let mut path = vec![Same::All; ops.len()];
    // Per ogni ciclo, quanto restano insieme i fili che lo percorrono.
    let mut held = vec![Same::All; ops.len()];
    let written: [bool; BUFS] = core::array::from_fn(|b| ops.iter().any(|o| o.mem() == Some(Mem::Buf(b as u8)) && !matches!(o, Op::Load(..))));
    let mut writes = vec![0u8; p.regs()];
    ops.iter().filter_map(|o| o.dst()).for_each(|d| writes[d.0 as usize] = (writes[d.0 as usize] + 1).min(2));
    let mut round = 0;
    let mut more = true;
    while core::mem::take(&mut more) {
        round += 1;
        // Rami aperti: posto, e quanto restano insieme i fili dentro.
        let mut open: Vec<(usize, Same)> = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            let here = open.iter().fold(Same::All, |s, &(at, c)| s.min(c).min(held[at]));
            path[i] = here;
            let g = |r: crate::R| now[r.0 as usize].unwrap_or(Shape::is(0));
            // Il minimo tra gli operandi, per ciò che non ha una regola sua.
            let flat = op.src().fold(Same::All, |s, r| s.min(g(r).flat()));
            let new = match *op {
                Op::Const(_, v) => Shape::is(v),
                Op::Param(..) => Shape::any(Same::All),
                Op::Sys(_, Sys::Gid) => Shape { step: 1, hi: 0, ..Shape::any(Same::All) },
                Op::Sys(_, Sys::Lid) if row.is_none() => Shape { step: 1, top: p.block() - 1, ..Shape::any(Same::Near) },
                Op::Sys(_, Sys::Lid) => Shape::upto(Same::No, p.block() - 1),
                Op::Sys(_, Sys::Group) => Shape::upto(if row.is_none() { Same::Near } else { Same::No }, !0 / p.block()),
                _ if row == Some(i) => Shape::any(Same::Near),
                Op::Un(U::Mov, _, a) => g(a),
                Op::Un(U::Ones, ..) => Shape::upto(flat, 32),
                Op::Un(..) => Shape::any(flat),
                Op::Bin(o, _, a, b) => bin(o, g(a), g(b), flat),
                Op::Tri(T::Mad, _, a, b, c) => g(a).mul(g(b)).add(g(c)),
                Op::Tri(T::Sel, _, c, a, b) => g(a).or(g(b), g(c).flat()),
                Op::Tri(..) => Shape::any(flat),
                Op::Load(_, Mem::Buf(b), _) if !written[b as usize] => Shape::any(flat),
                Op::Load(..) | Op::Atom(..) | Op::Cas(..) => Shape::any(Same::No),
                Op::If(c) => {
                    open.push((i, g(c).flat()));
                    continue;
                }
                Op::Loop => {
                    open.push((i, Same::All));
                    continue;
                }
                Op::BreakIf(c) | Op::NextIf(c) => {
                    // Chi esce o salta si separa dagli altri per tutto il ciclo.
                    if let Some(at) = open.iter().rposition(|o| matches!(ops[o.0], Op::Loop)) {
                        let inside = open[at..].iter().fold(g(c).flat(), |s, o| s.min(o.1));
                        let h = &mut held[open[at].0];
                        more |= inside < *h;
                        *h = inside.min(*h);
                    }
                    continue;
                }
                Op::EndIf | Op::EndLoop => {
                    open.pop();
                    continue;
                }
                Op::Store(..) | Op::Barrier | Op::Else => continue,
            };
            let Some(d) = op.dst().map(|d| d.0 as usize) else { continue };
            let new = match now[d] {
                // Una variabile vale una qualunque delle sue scritture; chi non passa di qui la
                // tiene com'era. I limiti che dopo tre giri crescono ancora non si inseguono.
                Some(old) if writes[d] > 1 => {
                    let n = old.or(new, here);
                    if n != old && round > 3 { Shape { lo: 0, hi: !0, top: !0, zeros: 0, ..n } } else { n }
                }
                None if writes[d] > 1 => Shape { same: new.same.min(here), ..new },
                _ => new,
            };
            more |= now[d] != Some(new);
            now[d] = Some(new);
        }
    }
    Shapes { regs: now.into_iter().map(|s| s.unwrap_or(Shape::any(Same::No))).collect(), path }
}

fn bin(o: B, a: Shape, b: Shape, flat: Same) -> Shape {
    let both = a.step == 0 && b.step == 0;
    match o {
        B::Add => a.add(b),
        B::Sub => {
            let (lo, hi) = if a.lo >= b.hi { (a.lo - b.hi, a.hi - b.lo) } else { (0, !0) };
            Shape { step: a.step.wrapping_sub(b.step), same: a.same.min(b.same), lo, hi, top: if both { hi } else { !0 }, zeros: a.zeros.min(b.zeros) }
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
        B::Min => Shape::upto(flat, a.top.min(b.top)),
        B::Max => Shape::upto(flat, a.top.max(b.top)),
        _ => Shape::any(flat),
    }
}

/// Come il programma usa ogni buffer.
pub fn uses(p: Code<'_>) -> [Uso; BUFS] {
    let s = of(p, None);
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
