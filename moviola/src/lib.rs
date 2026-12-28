//! Il cuore di Moviola (docs/moviola.md): il film, il suo tempo e i suoi valori.
//! Puro: chi lo usa gli dà i file e l'ora.
#![no_std]
extern crate alloc;

pub mod film;
pub mod tempo;
pub mod valori;

pub use film::{Cosa, Film, Id};
pub use tempo::{Cadenza, Tempo, SECONDO};
