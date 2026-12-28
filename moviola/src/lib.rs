//! Il cuore di Moviola (docs/moviola.md): il film e il diario che non perde niente.
//! Puro: chi lo usa gli dà i file e l'ora.
#![no_std]
extern crate alloc;

pub mod diario;
pub mod film;
pub mod piano;
pub mod taglio;
pub mod tempo;
pub mod valori;

pub use film::{Cosa, Film, Id};
pub use tempo::{Cadenza, Tempo, SECONDO};
