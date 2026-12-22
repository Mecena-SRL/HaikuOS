//! Motore 2D di HaikuOS (docs/disegno.md). Chi disegna scrive un elenco ([`Lista`]) di cose da disegnare ([`Cosa`]), senza
//! toccare i pixel; poi l'elenco si dipinge solo dove è diverso da quello di prima, a fasce, su tutti i processori insieme.
//! Rust puro e numeri interi: gli stessi pixel ovunque.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod geom;
pub mod impronte;
mod lista;
mod px;
pub mod raster;
mod tela;

pub use lista::Lista;
pub use px::{Bitmap, Px};
pub use tela::{copre, Come, Cosa, Disegno, Glifo, Tela};
