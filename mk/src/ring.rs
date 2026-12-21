//! Coda SPSC (un produttore, un consumatore) in memoria condivisa tra un driver e il monolite.
//!
//! - `repr(C)`, dimensione fissa, nessun puntatore: si può mettere in una pagina mappata in due
//!   spazi di indirizzi. Gli indici sono atomici; i dati passano solo per copia.
//! - Campanello (`bell`): il produttore lo alza dopo ogni invio. Il consumatore lo abbassa con
//!   `take_bell`. Polling oggi; con interrupt (IPI o SGI) è **da verificare** il costo.
//! - Un `Link` è una coppia di code: `down` (monolite → driver) e `up` (driver → monolite).
//! - La separazione produttore/consumatore è garantita da `split(&mut self)`: si fa una volta sola.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, Ordering::*};

use crate::bus::MSG_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingError {
    Full,
    TooLarge,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub len: u32,
    pub data: [u8; MSG_BYTES],
}

impl Slot {
    pub fn payload(&self) -> &[u8] {
        &self.data[..(self.len as usize).min(MSG_BYTES)]
    }
}

/// Coda di `N` posti (`N` potenza di 2).
#[repr(C)]
pub struct Ring<const N: usize> {
    head: AtomicU32,
    tail: AtomicU32,
    bell: AtomicU32,
    slots: [UnsafeCell<Slot>; N],
}

// SAFETY: un solo produttore scrive `slots[tail]`, un solo consumatore legge `slots[head]`;
// `split` garantisce l'unicità, gli ordini Acquire/Release pubblicano i dati.
unsafe impl<const N: usize> Sync for Ring<N> {}

impl<const N: usize> Ring<N> {
    pub const fn new() -> Self {
        assert!(N.is_power_of_two(), "ring: N deve essere potenza di 2");
        const EMPTY: Slot = Slot { len: 0, data: [0; MSG_BYTES] };
        Self {
            head: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            bell: AtomicU32::new(0),
            slots: [const { UnsafeCell::new(EMPTY) }; N],
        }
    }

    /// Una sola coppia di estremi per coda.
    pub fn split(&mut self) -> (Tx<'_, N>, Rx<'_, N>) {
        (Tx(self), Rx(self))
    }

    pub fn len(&self) -> usize {
        self.tail.load(Acquire).wrapping_sub(self.head.load(Acquire)) as usize
    }

    /// Svuota la coda (solo con entrambi gli estremi fermi: riavvio di un driver).
    pub fn reset(&mut self) {
        *self.head.get_mut() = 0;
        *self.tail.get_mut() = 0;
        *self.bell.get_mut() = 0;
    }
}

impl<const N: usize> Default for Ring<N> {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Tx<'a, const N: usize>(&'a Ring<N>);
pub struct Rx<'a, const N: usize>(&'a Ring<N>);

impl<const N: usize> Tx<'_, N> {
    pub fn send(&mut self, payload: &[u8]) -> Result<(), RingError> {
        if payload.len() > MSG_BYTES {
            return Err(RingError::TooLarge);
        }
        let r = self.0;
        let t = r.tail.load(Relaxed);
        if t.wrapping_sub(r.head.load(Acquire)) as usize >= N {
            return Err(RingError::Full);
        }
        // SAFETY: il posto `t` non è visibile al consumatore finché `tail` non avanza.
        let s = unsafe { &mut *r.slots[t as usize % N].get() };
        s.len = payload.len() as u32;
        s.data[..payload.len()].copy_from_slice(payload);
        r.tail.store(t.wrapping_add(1), Release);
        r.bell.store(1, Release);
        Ok(())
    }
}

impl<const N: usize> Rx<'_, N> {
    pub fn recv(&mut self) -> Option<Slot> {
        let r = self.0;
        let h = r.head.load(Relaxed);
        let t = r.tail.load(Acquire);
        // Coda vuota, o `tail` scritto male dall'altra parte (più di N posti avanti): niente da leggere.
        if h == t || t.wrapping_sub(h) as usize > N {
            return None;
        }
        // SAFETY: `tail` letto con Acquire: il produttore ha finito di scrivere il posto `h`.
        let s = unsafe { *r.slots[h as usize % N].get() };
        r.head.store(h.wrapping_add(1), Release);
        Some(s)
    }

    /// C'è un messaggio da leggere (senza toglierlo).
    pub fn recv_ready(&self) -> bool {
        self.0.head.load(Relaxed) != self.0.tail.load(Acquire)
    }

    /// `true` se il produttore ha suonato dall'ultima volta. Lo abbassa.
    pub fn take_bell(&mut self) -> bool {
        self.0.bell.swap(0, AcqRel) != 0
    }
}

/// Collegamento tra il monolite e un driver: due code a senso unico.
#[repr(C)]
pub struct Link<const N: usize> {
    pub down: Ring<N>,
    pub up: Ring<N>,
}

impl<const N: usize> Link<N> {
    pub const fn new() -> Self {
        Self { down: Ring::new(), up: Ring::new() }
    }

    /// (lato monolite, lato driver).
    pub fn split(&mut self) -> ((Tx<'_, N>, Rx<'_, N>), (Rx<'_, N>, Tx<'_, N>)) {
        let (dt, dr) = self.down.split();
        let (ut, ur) = self.up.split();
        ((dt, ur), (dr, ut))
    }
}

impl<const N: usize> Default for Link<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordine_piena_campanello() {
        let mut r = Ring::<4>::new();
        let (mut tx, mut rx) = r.split();
        assert!(!rx.take_bell());
        for i in 0..4u8 {
            tx.send(&[i]).unwrap();
        }
        assert_eq!(tx.send(&[9]), Err(RingError::Full));
        assert_eq!(tx.send(&[0; MSG_BYTES + 1]), Err(RingError::TooLarge));
        assert!(rx.take_bell() && !rx.take_bell());
        for i in 0..4u8 {
            assert_eq!(rx.recv().unwrap().payload(), &[i]);
        }
        assert!(rx.recv().is_none());
        tx.send(&[7]).unwrap(); // giro dell'indice
        assert_eq!(rx.recv().unwrap().payload(), &[7]);
        // `tail` scritto male dall'altra parte: nessuna lettura oltre la coda.
        r.tail.store(r.head.load(Relaxed).wrapping_add(100), Release);
        assert!(r.split().1.recv().is_none());
    }

    #[test]
    fn due_thread() {
        static mut R: Ring<8> = Ring::new();
        // SAFETY: unico `split`, poi i due estremi vanno a due thread.
        let (mut tx, mut rx) = unsafe { (*core::ptr::addr_of_mut!(R)).split() };
        extern crate std;
        std::thread::scope(|s| {
            s.spawn(move || {
                for i in 0..10_000u32 {
                    while tx.send(&i.to_le_bytes()).is_err() {}
                }
            });
            let mut want = 0u32;
            while want < 10_000 {
                if let Some(m) = rx.recv() {
                    assert_eq!(m.payload(), &want.to_le_bytes());
                    want += 1;
                }
            }
        });
    }
}
