//! Modelli linguistici (docs/modelli-linguistici.md): si apre un file GGUF, si portano i pesi nella
//! memoria unificata e si scrive una parola alla volta.
//!
//! - `gguf`: il file; `tok`: testo e token; `chat`: come si parla a ogni modello;
//! - `mat`: matrici a 4 e 8 bit, sul processore; `gpu`: gli stessi conti per le schede;
//! - `model`: il modello, un passo breve alla volta, così la scrivania resta viva;
//! - `sample`: la scelta della parola.
//!
//! Il crate non conosce il kernel: memoria, core e schede glieli dà un `Host`.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod chat;
pub mod gguf;
pub mod gpu;
pub mod mat;
pub mod math;
pub mod model;
pub mod sample;
pub mod talk;
pub mod tok;

use alloc::string::String;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Non è un file GGUF.
    NotModel,
    /// Il file è rovinato o incompleto.
    Broken,
    /// Un modello fatto in un modo che non sappiamo eseguire.
    Unsupported(String),
    /// Non ci sta, nemmeno contando il disco.
    NoSpace,
    /// Il discorso ha riempito lo spazio che il modello può ricordare.
    Full,
}

/// Byte di una pagina.
pub const PAGE: usize = 4096;

/// Un prodotto da fare con una scheda: tutto a pagine intere, nella memoria di `Host::alloc`.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    pub form: mat::Form,
    /// Indirizzo e pagine di matrice, vettori e risultato.
    pub mat: (usize, usize),
    pub x: (usize, usize),
    pub out: (usize, usize),
    /// Per `gpu::program`.
    pub params: [u32; 5],
    pub threads: u32,
}

/// Ciò che il sistema dà al modello.
pub trait Host {
    /// Pagine intere, a zero, di seguito, finché non si rendono con `free`.
    fn alloc(&mut self, name: &str, bytes: usize) -> Option<*mut u8>;
    fn free(&mut self, p: *mut u8);
    /// `f(0)`, …, `f(n - 1)` sui core liberi; torna quando sono finiti tutti.
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync));
    /// Il processore ha AVX2, acceso.
    fn avx2(&self) -> bool;
    fn now_us(&self) -> u64;
    /// Fa i prodotti con una scheda e aspetta che siano finiti. Falso: non c'è, o non ce la fa, e allora
    /// i conti li fa il processore.
    fn gpu(&mut self, jobs: &[Job]) -> bool;
}
