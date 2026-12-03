//! Suite: la logica delle app creative di HaikuOS, senza interfaccia.
//! Ogni app ha qui il suo modello di documento e le operazioni; desk si limita a
//! disegnarle e il server MCP (`suite-mcp`) le espone agli agenti.
//!  - Hikari (光): libreria e ritocco foto
//!  - Kanade (奏): musica, tracce e strumenti
//!  - Utsushi (映): montaggio video
//!  - Shiori (栞): libri e documenti (PDF, EPUB, Markdown)
//!
//! `audio::Sink` è l'uscita audio comune a Kanade e Musica.
#![no_std]
extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

pub mod audio;
pub mod hikari;
pub mod json;
pub mod kanade;
pub mod mcp;
pub mod shiori;
pub mod utsushi;

pub use nagare;
