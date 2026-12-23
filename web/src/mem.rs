//! Quanta memoria e quanta pila restano. Chi ospita il motore dà un contatore dei byte liberi (`Interp::free`); chi ne
//! vuole tanti in una volta, o cresce insieme alla pagina, chiede prima se ci stanno.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Questa resta sempre, per finire il lavoro a metà e per il resto del sistema.
pub const RESERVE: usize = 16 << 20;
/// La memoria di chi non dice quanta ne ha.
pub static PLENTY: AtomicUsize = AtomicUsize::new(usize::MAX);

#[derive(Clone, Copy)]
pub struct Free(pub &'static AtomicUsize);

impl Default for Free {
    fn default() -> Self {
        Free(&PLENTY)
    }
}

impl Free {
    /// C'è posto per altri `n` byte?
    pub fn room(self, n: usize) -> bool {
        self.share(1) >= n
    }
    /// Una parte su `n` della memoria che c'è adesso.
    pub fn share(self, n: usize) -> usize {
        self.0.load(Relaxed).saturating_sub(RESERVE) / n
    }
}

/// Byte che un elemento o un testo chiede in media agli stili, all'impaginazione e al disegno: chi ne crea li lascia liberi.
pub const EACH: usize = 800;

/// Dov'è arrivata la pila.
#[inline(always)]
pub fn here() -> usize {
    // una variabile vera: `&0` sarebbe una costante, lontana dalla pila
    let x = 0u8;
    core::ptr::from_ref(core::hint::black_box(&x)).addr()
}

/// Quello che può ancora usare chi lavora su una pagina: fin dove scende la pila, e la memoria che deve lasciare.
#[derive(Clone, Copy)]
pub struct Limit {
    pub floor: usize,
    pub free: Free,
    keep: usize,
}

impl Default for Limit {
    fn default() -> Self {
        Limit::new(0, Free::default())
    }
}

impl Limit {
    pub fn new(floor: usize, free: Free) -> Limit {
        Limit { floor, free, keep: RESERVE }
    }
    /// Solo una parte, una su `n`, della memoria che c'è adesso: il resto è di chi lavora dopo. Chi mostra la pagina può
    /// toccare mezza riserva: una pagina che si è presa tutto il resto si vede ancora.
    pub fn part(self, n: usize) -> Limit {
        let now = self.free.0.load(Relaxed);
        Limit { keep: now - now.saturating_sub(RESERVE / 2) / n, ..self }
    }
    /// C'è ancora pila?
    #[inline]
    pub fn deep(self) -> bool {
        here() < self.floor
    }
    /// C'è posto per altri `n` byte?
    #[inline]
    pub fn room(self, n: usize) -> bool {
        self.free.0.load(Relaxed) >= self.keep.saturating_add(n)
    }
    /// Aggiunge in fondo a un elenco, se c'è posto anche per quando raddoppia.
    pub fn push<T>(self, v: &mut Vec<T>, x: T) -> bool {
        let ok = v.len() < v.capacity() || self.room(v.capacity() * 3 * size_of::<T>());
        if ok {
            v.push(x);
        }
        ok
    }
}
