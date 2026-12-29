//! Il file del Dizionario per la sua app (`haiku-dizionario`): quello del sistema se il kernel lo sa
//! leggere, se no le poche parole scritte da noi.
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Byte del file da `off` in `out`; quanti, 0 se non c'è.
pub type Gancio = fn(u32, &mut [u8]) -> usize;
static GANCIO: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());
const PICCOLO: &[u8] = include_bytes!("../../dizionario/dati/piccolo.hdz");

pub fn set(f: Gancio) {
    GANCIO.store(f as *mut (), Ordering::Relaxed);
}

/// Al più 4 KB.
pub fn leggi(off: u32) -> Vec<u8> {
    let mut v = alloc::vec![0; 4096];
    let p = GANCIO.load(Ordering::Relaxed);
    let n = if p.is_null() {
        0
    } else {
        // SAFETY: `GANCIO` riceve solo puntatori a `Gancio`.
        unsafe { core::mem::transmute::<*mut (), Gancio>(p)(off, &mut v) }
    };
    if n == 0 {
        return PICCOLO.get(off as usize..).map_or(Vec::new(), |d| d[..d.len().min(4096)].to_vec());
    }
    v.truncate(n);
    v
}
