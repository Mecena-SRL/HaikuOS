//! Suite: la logica delle app creative di HaikuOS, senza interfaccia.
//! Ogni app ha qui il suo modello di documento e le operazioni; desk si limita a
//! disegnarle e il server MCP (`suite-mcp`) le espone agli agenti.
//!  - Kairos: album fotografico (libreria, album, ricordi, ritocchi veloci)
//!  - Lumen: sviluppo fotografico professionale (ricette di modifica)
//!  - Diapason: musica, tracce e strumenti
//!  - Moviola: montaggio video
//!  - Biblioteca: libri e documenti (PDF, EPUB, Markdown)
//!  - Musica: lettore e libreria di brani e video
//!  - Proiettore: lettore e registratore di filmati (come QuickTime), taglio senza ricodifica
//!
//! `audio::Sink` è l'uscita audio comune a Diapason e Musica.
#![no_std]
extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

pub mod audio;
pub mod biblioteca;
pub mod diapason;
pub mod json;
pub mod kairos;
pub mod lumen;
pub mod mcp;
pub mod moviola;
pub mod musica;
pub mod proiettore;

pub use prisma;
