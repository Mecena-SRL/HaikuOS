//! Città-impero: logica di gioco pura, senza I/O né rendering.
//! Regole e valori: vedi `README.md`. Il rendering vive in `view` e `raster`.

pub mod logica;
pub mod menu;
pub mod raster;
pub mod view;

pub use logica::*;
