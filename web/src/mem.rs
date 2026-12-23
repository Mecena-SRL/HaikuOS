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
        self.0.load(Relaxed).saturating_sub(RESERVE) >= n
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

/// Byte che un elemento o un testo chiede in media agli stili, all'impaginazione e al disegno: chi ne crea li lascia liberi.
pub const EACH: usize = 800;

/// Dov'è arrivata la pila.
#[inline(always)]
pub fn here() -> usize {
    // una variabile vera: `&0` sarebbe una costante, lontana dalla pila
    let x = 0u8;
    core::ptr::from_ref(core::hint::black_box(&x)).addr()
}

/// Quello che può ancora usare chi lavora su una pagina: fin dove scende la pila, e la memoria.
#[derive(Clone, Copy, Default)]
pub struct Limit {
    pub floor: usize,
    pub free: Free,
}

impl Limit {
    /// C'è ancora pila, e posto per altri `n` byte?
    pub fn ok(self, n: usize) -> bool {
        here() >= self.floor && self.free.room(n)
    }
}
