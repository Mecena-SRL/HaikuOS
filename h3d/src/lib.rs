//! Motore 3D di HaikuOS (docs/grafica-3d.md): i triangoli si disegnano con programmi di calcolo nella nostra lingua, senza le unità
//! fisse delle schede. Va su ogni scheda che ha un driver nostro e sul processore, con le stesse regole dei pixel di Vulkan e DirectX.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod formati;
pub mod immagini;
pub mod miscela;
pub mod parola;
pub mod programmi;
pub mod quadro;
