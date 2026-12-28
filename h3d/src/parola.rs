//! Ciò che si sa già quando si scrive un programma, e ciò che dirà la memoria mentre gira. Chi scrive lo usa allo stesso modo: se una
//! cosa si sa, nel programma resta solo la strada giusta.
use crate::programmi::{B, U};
use alloc::vec::Vec;
use haiku_gpu::typed::{Var, Word, Writer, V};

/// Una parola che dice com'è fatta una cosa.
#[derive(Clone, Copy)]
pub enum Parola<'a> {
    Nota(u32),
    Viva(U<'a>),
}
/// Una condizione su una [`Parola`].
#[derive(Clone, Copy)]
pub enum Caso<'a> {
    Certo(bool),
    Forse(B<'a>),
}
use {Caso::*, Parola::*};

impl<'a> Parola<'a> {
    /// `n` bit, dal bit `da`.
    pub fn pezzo(self, da: u32, n: u32) -> Self {
        match self {
            Nota(v) => Nota(v >> da & (1 << n) - 1),
            Viva(v) => Viva(v >> da & (1 << n) - 1),
        }
    }
    pub fn e(self, k: u32) -> Caso<'a> {
        match self {
            Nota(v) => Certo(v == k),
            Viva(v) => Forse(v.eq(k)),
        }
    }
    pub fn bit(self, k: u32) -> Caso<'a> {
        match self {
            Nota(v) => Certo(v & 1 << k != 0),
            Viva(v) => Forse((v & 1 << k).ne(0)),
        }
    }
    pub fn v(self, g: &'a Writer) -> U<'a> {
        match self {
            Nota(v) => g.k(v),
            Viva(v) => v,
        }
    }
    /// `v` per 2 alla `self`.
    pub fn volte(self, v: U<'a>) -> U<'a> {
        match self {
            Nota(0) => v,
            Nota(n) => v << n,
            Viva(n) => v << n,
        }
    }

    /// I numeri che dà il caso scelto da questa parola, uno di `casi` (in ordine). Se non si sa quale si cerca dimezzando.
    pub fn scegli(self, g: &'a Writer, casi: &[u32], n: usize, f: &dyn Fn(u32) -> Vec<U<'a>>) -> Vec<U<'a>> {
        fn cerca<'a>(g: &'a Writer, p: U<'a>, casi: &[u32], f: &dyn Fn(u32) -> Vec<U<'a>>, v: &[Var<'a, u32>]) {
            if let [c] = casi {
                return v.iter().zip(f(*c)).for_each(|(v, r)| v.set(r));
            }
            let (a, b) = casi.split_at(casi.len() / 2);
            g.open_if(p.lt(b[0]));
            cerca(g, p, a, f, v);
            g.open_else();
            cerca(g, p, b, f, v);
            g.close_if();
        }
        match self {
            Nota(k) => f(k),
            Viva(p) => {
                let v: Vec<_> = (0..n).map(|_| g.var(0u32)).collect();
                cerca(g, p, casi, f, &v);
                v.into_iter().map(|v| v.get()).collect()
            }
        }
    }
}
impl<'a> Caso<'a> {
    pub fn b(self, g: &'a Writer) -> B<'a> {
        match self {
            Certo(c) => g.k(c),
            Forse(c) => c,
        }
    }
    pub fn no(self) -> Self {
        match self {
            Certo(c) => Certo(!c),
            Forse(c) => Forse(!c),
        }
    }
    pub fn e(self, c: Self) -> Self {
        match (self, c) {
            (Certo(false), _) | (_, Certo(false)) => Certo(false),
            (Certo(true), c) | (c, Certo(true)) => c,
            (Forse(a), Forse(b)) => Forse(a & b),
        }
    }
    pub fn o(self, c: Self) -> Self {
        self.no().e(c.no()).no()
    }
    pub fn sel<T: Word>(self, a: V<'a, T>, b: V<'a, T>) -> V<'a, T> {
        match self {
            Certo(c) => if c { a } else { b },
            Forse(c) => c.sel(a, b),
        }
    }
    /// I valori di una strada o dell'altra: se non si sa quale, un ramo vero.
    pub fn rami<T: Word, const N: usize>(self, g: &'a Writer, a: impl FnOnce() -> [V<'a, T>; N], b: impl FnOnce() -> [V<'a, T>; N]) -> [V<'a, T>; N] {
        match self {
            Certo(true) => a(),
            Certo(false) => b(),
            Forse(c) => {
                g.open_if(c);
                let v = a().map(|a| g.var(a));
                g.open_else();
                v.iter().zip(b()).for_each(|(v, b)| v.set(b));
                g.close_if();
                v.map(|v| v.get())
            }
        }
    }
}
