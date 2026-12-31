//! I file grandi del sistema (app, caratteri, voce): `grande!("../../fonts/x.ttf")`, col percorso
//! relativo al sorgente che lo scrive. Senza la feature `pacco` è `include_bytes!`; con `pacco`
//! (kernel x86) il file sta nel pacco che il kernel monta all'avvio e va elencato in `lista.txt`,
//! se no non compila. Aggiungere un'app non ingrandisce il kernel. Nel pacco i file sono quasi tutti compressi:
//! `grande!` li apre la prima volta e li tiene.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering::{Acquire, Release}};

pub mod grandi;

include!(concat!(env!("OUT_DIR"), "/tabella.rs"));

#[cfg(not(feature = "pacco"))]
#[macro_export]
macro_rules! grande {
    ($p:expr) => {{
        let f: &'static [u8] = include_bytes!($p);
        f
    }};
}

#[cfg(feature = "pacco")]
#[macro_export]
macro_rules! grande {
    ($p:expr) => {{
        const I: usize = $crate::indice($p);
        $crate::dato(I)
    }};
}

static BASE: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

/// Chi scioglie: byte delle proprietà LZMA, dati, byte veri. Lo dà chi monta: il decompressore sta in un crate
/// che usa questo.
pub type Scioglie = fn(u8, &[u8], usize) -> Option<alloc::vec::Vec<u8>>;
static SCIOGLIE: AtomicUsize = AtomicUsize::new(0);
/// I file già sciolti.
static SCIOLTI: [AtomicPtr<u8>; TABELLA.len()] = [const { AtomicPtr::new(core::ptr::null_mut()) }; TABELLA.len()];

/// FNV-1a a parole di 8 byte (la stessa di `build.rs`).
fn impronta(b: &[u8]) -> u64 {
    b.chunks_exact(8).fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ u64::from_le_bytes(w.try_into().unwrap_or_default())).wrapping_mul(0x100_0000_01b3))
}

/// Vero se all'inizio di `p` c'è l'intestazione del pacco di questo kernel.
pub fn intestazione(p: &[u8]) -> bool {
    p.len() >= 16 && &p[..4] == b"HPAK" && p[4..8] == (LEN as u32).to_le_bytes() && p[8..16] == IMPRONTA.to_le_bytes()
}

/// Usa `p` da qui in poi. Falso (e niente cambia) se è di un altro kernel o è rovinato.
pub fn monta(p: &'static [u8], scioglie: Scioglie) -> bool {
    let ok = p.len() >= LEN && intestazione(p) && impronta(&p[16..LEN]) == IMPRONTA;
    if ok {
        SCIOGLIE.store(scioglie as usize, Release);
        BASE.store(p.as_ptr() as *mut u8, Release);
    }
    ok
}

/// Posto di `percorso` nella tabella; in compilazione, per la macro.
pub const fn indice(percorso: &str) -> usize {
    let mut p = percorso.as_bytes();
    while let [b'.', b'.', b'/', resto @ ..] = p {
        p = resto;
    }
    let mut i = 0;
    while i < TABELLA.len() {
        let n = TABELLA[i].0.as_bytes();
        if n.len() == p.len() {
            let mut k = 0;
            while k < p.len() && n[k] == p[k] {
                k += 1;
            }
            if k == p.len() {
                return i;
            }
        }
        i += 1;
    }
    panic!("file grande che non è in sistema/lista.txt")
}

/// Il file `i` della tabella; vuoto se il pacco non è montato, o se non c'è memoria per scioglierlo (si può riprovare).
pub fn dato(i: usize) -> &'static [u8] {
    let b = BASE.load(Acquire);
    let (_, da, messi, veri) = TABELLA[i];
    if b.is_null() {
        return &[];
    }
    // SAFETY: `monta` ha controllato che il pacco sia lungo `LEN`, che copre ogni voce.
    let p = unsafe { core::slice::from_raw_parts(b.add(da), messi) };
    if messi == veri {
        return p;
    }
    let mut v = SCIOLTI[i].load(Acquire);
    if v.is_null() {
        // SAFETY: `monta` ci ha messo una `Scioglie` prima di `BASE`.
        let f: Scioglie = unsafe { core::mem::transmute(SCIOGLIE.load(Acquire)) };
        let Some(d) = f(p[0], &p[13..], veri).filter(|d| d.len() == veri) else { return &[] };
        let d = alloc::boxed::Box::leak(d.into_boxed_slice());
        v = d.as_mut_ptr();
        // Un altro core è arrivato prima: vale il suo.
        if let Err(suo) = SCIOLTI[i].compare_exchange(core::ptr::null_mut(), v, Release, Acquire) {
            // SAFETY: `d` è nostro e nessuno l'ha visto.
            drop(unsafe { alloc::boxed::Box::from_raw(d) });
            v = suo;
        }
    }
    // SAFETY: `veri` byte, che nessuno libera più.
    unsafe { core::slice::from_raw_parts(v, veri) }
}
