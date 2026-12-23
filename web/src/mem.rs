//! Quanta memoria resta. Chi ospita il motore dà un contatore dei byte liberi (`Interp::free`); chi ne vuole tanti in una
//! volta, o cresce insieme alla pagina, chiede prima se ci stanno.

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
}
