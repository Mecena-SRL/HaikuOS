//! Tubo di byte tra chi produce il suono e chi lo consuma: un solo scrittore, un solo lettore,
//! nessun lucchetto. Uno dei due è il giro del motore, dentro l'interrupt. I contatori possono stare
//! in una pagina condivisa con un'app: valori falsi danno suono sbagliato, mai memoria altrui.

use alloc::{boxed::Box, sync::Arc, vec};
use core::sync::atomic::{AtomicU32, Ordering::*};

/// Intestazione in memoria: byte scritti e letti dall'inizio (girano a 2³²). Poi i dati.
#[repr(C)]
struct Head {
    wr: AtomicU32,
    rd: AtomicU32,
}

pub struct Pipe {
    head: *const Head,
    data: *mut u8,
    /// Potenza di due, decisa da chi crea il tubo.
    cap: u32,
    _own: Option<Box<[u64]>>,
}

// SAFETY: i byte li tocca solo chi ne ha il turno secondo i contatori atomici.
unsafe impl Send for Pipe {}
unsafe impl Sync for Pipe {}

impl Pipe {
    pub const HEAD: usize = size_of::<Head>();

    /// Tubo in memoria del kernel, almeno `cap` byte.
    pub fn new(cap: usize) -> Arc<Pipe> {
        let cap = cap.next_power_of_two().max(64);
        let mut own = vec![0u64; (cap + Self::HEAD) / 8].into_boxed_slice();
        let at = own.as_mut_ptr() as *mut u8;
        // SAFETY: memoria nostra, azzerata, tenuta in vita da `_own` (spostare la scatola non la muove).
        let p = unsafe { Pipe::at(at, cap) };
        Arc::new(Pipe { _own: Some(own), ..p })
    }

    /// Tubo su memoria condivisa.
    ///
    /// # Safety
    /// `at .. at + HEAD + cap` è valida e allineata a 8 finché il tubo esiste; `cap` è potenza di due.
    pub unsafe fn at(at: *mut u8, cap: usize) -> Pipe {
        Pipe { head: at as *const Head, data: at.add(Self::HEAD), cap: cap as u32, _own: None }
    }

    fn head(&self) -> &Head {
        // SAFETY: promesso a `at`.
        unsafe { &*self.head }
    }

    /// Byte pronti da leggere. Contatori impossibili valgono «vuoto».
    pub fn len(&self) -> usize {
        let n = self.head().wr.load(Acquire).wrapping_sub(self.head().rd.load(Acquire));
        if n > self.cap { 0 } else { n as usize }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn cap(&self) -> usize {
        self.cap as usize
    }

    pub fn room(&self) -> usize {
        self.cap() - self.len()
    }

    /// Dove cade il byte `at` e quanti ce ne sono prima del giro.
    fn spot(&self, at: u32, n: usize) -> (*mut u8, usize) {
        let i = (at & (self.cap - 1)) as usize;
        // SAFETY: `i < cap`.
        (unsafe { self.data.add(i) }, n.min(self.cap() - i))
    }

    /// Accoda ciò che entra; ritorna i byte presi.
    pub fn write(&self, b: &[u8]) -> usize {
        let (n, wr) = (b.len().min(self.room()), self.head().wr.load(Relaxed));
        let (p, k) = self.spot(wr, n);
        // SAFETY: `n` byte liberi, del solo scrittore finché non alza `wr`.
        unsafe {
            p.copy_from_nonoverlapping(b.as_ptr(), k);
            self.data.copy_from_nonoverlapping(b.as_ptr().add(k), n - k);
        }
        self.head().wr.store(wr.wrapping_add(n as u32), Release);
        n
    }

    /// Toglie fino a `b.len()` byte; ritorna quanti.
    pub fn read(&self, b: &mut [u8]) -> usize {
        let n = self.peek(0, b);
        self.skip(n);
        n
    }

    /// Legge senza togliere, da `at` byte dopo il primo; ritorna quanti.
    pub fn peek(&self, at: usize, b: &mut [u8]) -> usize {
        let n = b.len().min(self.len().saturating_sub(at));
        let (p, k) = self.spot(self.head().rd.load(Relaxed).wrapping_add(at as u32), n);
        // SAFETY: `n` byte pronti, del solo lettore finché non alza `rd`.
        unsafe {
            b.as_mut_ptr().copy_from_nonoverlapping(p, k);
            b.as_mut_ptr().add(k).copy_from_nonoverlapping(self.data, n - k);
        }
        n
    }

    /// Toglie `n` byte, se ci sono.
    pub fn skip(&self, n: usize) {
        let rd = self.head().rd.load(Relaxed);
        self.head().rd.store(rd.wrapping_add(n.min(self.len()) as u32), Release);
    }

    /// Chi legge butta tutto ciò che c'è.
    pub fn clear(&self) {
        self.head().rd.store(self.head().wr.load(Acquire), Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_fili_insieme() {
        let p = Pipe::new(1000);
        assert_eq!(p.cap(), 1024);
        let q = p.clone();
        let t = std::thread::spawn(move || {
            let (mut next, mut b) = (0u32, [0; 97]);
            while next < 1_000_000 {
                let n = q.read(&mut b);
                for x in &b[..n] {
                    assert_eq!(*x, next as u8);
                    next += 1;
                }
            }
        });
        let mut i = 0u32;
        while i < 1_000_000 {
            let b: Vec<u8> = (i..(i + 61).min(1_000_000)).map(|x| x as u8).collect();
            i += p.write(&b) as u32;
        }
        t.join().unwrap();
        assert!(p.is_empty());
    }

    #[test]
    fn contatori_falsi_non_escono_dal_tubo() {
        let mut m = vec![0u64; 1 + 8];
        let p = unsafe { Pipe::at(m.as_mut_ptr() as *mut u8, 64) };
        p.head().wr.store(1 << 20, Relaxed);
        assert_eq!((p.len(), p.read(&mut [0; 8])), (0, 0));
        p.head().rd.store((1 << 20) - 50, Relaxed);
        assert_eq!(p.read(&mut [0; 64]), 50);
    }
}
