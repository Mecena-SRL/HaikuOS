//! Microkernel GPU: riconoscere ogni scheda video (`catalog`) e, famiglia per famiglia, guidarla.
//! Tutto sans-io: i registri li dà il kernel, così la logica si prova senza la scheda.
//! Fonti, licenze e traguardi: docs/gpu-famiglie.md.
#![cfg_attr(not(test), no_std)]

pub mod catalog;
mod catalog_gen;
pub mod host;
pub mod virtio;
