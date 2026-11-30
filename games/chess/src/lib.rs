//! Scacchi di HaikuOS: regole complete, motore, notazioni (FEN, SAN, PGN), interfaccia e disegno.
//! Tutto `no_std` e senza allocazione; il binario host (feature `host`) è in `main.rs`.
//! Documentazione: `docs/chess.md`.

#![cfg_attr(not(test), no_std)]

pub mod bitboard;
pub mod position;
pub mod text;
pub mod types;
pub mod zobrist;

pub use position::{perft, Position, START_FEN};
pub use types::*;
