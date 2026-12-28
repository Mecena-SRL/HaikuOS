//! Solo per le prove (`tests/ostile.rs`): cambia i metadati prima che se ne calcoli l'impronta. Ne esce un
//! disco con le impronte giuste e il contenuto sbagliato, come quello preparato da chi vuole far cadere il
//! sistema: i danni a caso li ferma già BLAKE3, questi no.

use alloc::boxed::Box;
use alloc::vec::Vec;
use std::cell::RefCell;

/// Tipo passato alla funzione per il superblocco (gli altri sono quelli di `ptr`).
pub const SUPER: u8 = 255;
/// Lo stesso, per una voce del registro.
pub const LOG: u8 = 254;

type Fault = Box<dyn FnMut(u8, u8, &mut Vec<u8>)>;

std::thread_local! {
    static FAULT: RefCell<Option<Fault>> = const { RefCell::new(None) };
}

/// Da qui in poi, in questo thread, ogni blocco preparato passa da `f` (tipo, livello, contenuto).
pub fn set(f: Option<Fault>) {
    FAULT.with(|c| *c.borrow_mut() = f);
}

pub(crate) fn apply(kind: u8, level: u8, b: &mut Vec<u8>) {
    FAULT.with(|c| {
        if let Some(f) = c.borrow_mut().as_mut() {
            f(kind, level, b);
        }
    });
}
