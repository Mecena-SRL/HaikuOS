//! I file grandi del sistema (app, caratteri, voce): `grande!("../../fonts/x.ttf")`, col percorso
//! relativo al sorgente che lo scrive. Senza la feature `pacco` è `include_bytes!`; con `pacco`
//! (kernel x86) il file sta nel pacco che il kernel monta all'avvio e va elencato in `lista.txt`,
//! se no non compila. Aggiungere un'app non ingrandisce il kernel.
#![cfg_attr(not(test), no_std)]

use core::sync::atomic::{AtomicPtr, Ordering::{Acquire, Release}};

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

/// FNV-1a a parole di 8 byte (la stessa di `build.rs`).
fn impronta(b: &[u8]) -> u64 {
    b.chunks_exact(8).fold(0xcbf2_9ce4_8422_2325, |h, w| (h ^ u64::from_le_bytes(w.try_into().unwrap_or_default())).wrapping_mul(0x100_0000_01b3))
}

/// Vero se all'inizio di `p` c'è l'intestazione del pacco di questo kernel.
pub fn intestazione(p: &[u8]) -> bool {
    p.len() >= 16 && &p[..4] == b"HPAK" && p[4..8] == (LEN as u32).to_le_bytes() && p[8..16] == IMPRONTA.to_le_bytes()
}

/// Usa `p` da qui in poi. Falso (e niente cambia) se è di un altro kernel o è rovinato.
pub fn monta(p: &'static [u8]) -> bool {
    let ok = p.len() >= LEN && intestazione(p) && impronta(&p[16..LEN]) == IMPRONTA;
    if ok {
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

/// Il file `i` della tabella; vuoto se il pacco non è montato.
pub fn dato(i: usize) -> &'static [u8] {
    let b = BASE.load(Acquire);
    let (_, da, n) = TABELLA[i];
    // SAFETY: `monta` ha controllato che il pacco sia lungo `LEN`, che copre ogni voce.
    if b.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(b.add(da), n) } }
}
