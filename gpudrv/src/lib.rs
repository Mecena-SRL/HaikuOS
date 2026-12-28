//! Microkernel GPU: riconoscere ogni scheda video (`catalog`) e, famiglia per famiglia, guidarla.
//! Tutto sans-io: i registri li dà il kernel, così la logica si prova senza la scheda.
//! Fonti, licenze e traguardi: docs/gpu-famiglie.md.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod adreno;
pub mod amd;
mod board;
pub mod catalog;
mod catalog_gen;
pub mod intel;
pub mod nvidia;
pub mod sound;
pub mod virtio;

pub use board::Frame;
