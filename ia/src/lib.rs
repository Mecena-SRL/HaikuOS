//! Motore IA locale. I pesi ([`Model`]) si prestano da un solo blocco di byte, condivisibile fra processi;
//! ogni conversazione ha la sua [`Session`]. Studio e piano: `docs/ia-locale.md`.
#![no_std]
extern crate alloc;

pub mod ascolto;
pub mod chat;
pub mod gguf;
pub mod model;
pub mod ocr;
pub mod onnx;
pub mod quant;
pub mod tok;
pub mod volti;

pub use chat::Chat;
pub use model::{Model, Session};
pub use tok::Tokenizer;

/// Chi dà i processori: chiama `f(0)`…`f(n-1)`, ognuna una volta, e torna quando sono finite.
pub trait Team: Sync {
    fn cores(&self) -> usize {
        1
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(f)
    }
}
/// Un processore solo.
pub struct Solo;
impl Team for Solo {}
