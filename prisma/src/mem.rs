//! Quanta memoria resta. Chi ospita prisma può dare un contatore dei byte liberi: chi legge un file che non conosce chiede prima
//! se ciò che vuole ci sta, e se no si ferma con un errore, invece di finire la memoria di tutto il sistema.

use crate::{Error, Result};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Questa resta sempre, per finire il lavoro a metà e per il resto del sistema.
pub const RESERVE: usize = 16 << 20;
/// La memoria di chi non dice quanta ne ha.
pub static PLENTY: AtomicUsize = AtomicUsize::new(usize::MAX);

/// Un contatore dei byte liberi, mai più di mezza `RESERVE` oltre il blocco più lungo che si può avere.
#[derive(Clone, Copy, Debug)]
pub struct Free(pub &'static AtomicUsize);

impl Default for Free {
    fn default() -> Self {
        Free(&PLENTY)
    }
}

/// Non fa parte di ciò che descrive chi lo porta con sé: due tracce uguali lo sono con qualunque memoria.
impl PartialEq for Free {
    fn eq(&self, _: &Free) -> bool {
        true
    }
}

impl Eq for Free {}

impl Free {
    /// C'è posto per altri `n` byte?
    pub fn room(self, n: usize) -> bool {
        self.0.load(Relaxed) >= RESERVE.saturating_add(n)
    }

    /// Una parte su `n` della memoria che c'è adesso.
    pub fn share(self, n: usize) -> usize {
        self.0.load(Relaxed).saturating_sub(RESERVE) / n
    }

    /// `Unsupported` se non c'è posto per altri `n` byte.
    pub fn need(self, n: usize) -> Result<()> {
        if self.room(n) { Ok(()) } else { Err(Error::Unsupported) }
    }

    /// Lo stesso per altri `n` elementi in fondo a un elenco, che forse deve raddoppiare.
    pub fn grow<T>(self, v: &Vec<T>, n: usize) -> Result<()> {
        self.need(if v.len() + n <= v.capacity() { 0 } else { (v.capacity() * 3 + n) * size_of::<T>() })
    }

    /// Aggiunge in fondo a un elenco, se ci sta.
    pub fn push<T>(self, v: &mut Vec<T>, x: T) -> Result<()> {
        self.grow(v, 1)?;
        v.push(x);
        Ok(())
    }
}
