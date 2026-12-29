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

/// Consegna al correttore di `haiku-testo` il filtro delle parole (una volta; senza file, niente).
pub fn parole() {
    static FATTO: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
    let h = leggi(24);
    let u = |i: usize| h.get(i..i + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (at, n) = (u(0), u(4) as usize);
    if n != haiku_testo::parole::BYTE || FATTO.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut v = Vec::with_capacity(n);
    while v.len() < n {
        let b = leggi(at + v.len() as u32);
        if b.is_empty() {
            return;
        }
        v.extend_from_slice(&b[..b.len().min(n - v.len())]);
    }
    if let Ok(f) = alloc::boxed::Box::<[u8; haiku_testo::parole::BYTE]>::try_from(v.into_boxed_slice()) {
        haiku_testo::parole::usa(alloc::boxed::Box::leak(f));
    }
}
