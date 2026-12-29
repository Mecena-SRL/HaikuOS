//! Motore 2D di HaikuOS (docs/disegno.md). Chi disegna scrive un elenco ([`Lista`]) di cose da disegnare ([`Cosa`]), senza
//! toccare i pixel; poi l'elenco si dipinge solo dove è diverso da quello di prima, a fasce, su tutti i processori insieme.
//! Rust puro, gli stessi pixel ovunque.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod dove;
mod film;
mod gara;
pub mod geom;
mod lista;
mod pittore;
mod programmi;
mod px;
pub mod raster;
mod riga;
mod scheda;
mod tela;

pub use dove::Dove;
pub use film::Film;
pub use gara::Costo;
pub use lista::{unisci, Lista};
pub use pittore::{Pittore, Schede};
pub use px::{Bitmap, Px};
pub use scheda::{Aspetta, Scheda};
pub use tela::{Come, Cosa, Tela};
