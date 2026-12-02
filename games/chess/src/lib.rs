//! Scacchi di HaikuOS: regole complete, motore, notazioni (FEN, SAN, PGN), interfaccia e disegno.
//! Tutto `no_std` e senza allocazione; il binario host (feature `host`) è in `main.rs`.
//! Documentazione: `docs/chess.md`.

#![cfg_attr(not(test), no_std)]

pub mod app;
pub mod bitboard;
pub mod clock;
pub mod draw;
pub mod eval;
pub mod game;
pub mod pgn;
pub mod pieces;
pub mod position;
pub mod raster;
pub mod san;
pub mod search;
pub mod text;
pub mod theme;
pub mod types;
pub mod zobrist;

pub use game::{Game, Outcome, Reason};
pub use position::{perft, Position, START_FEN};
pub use types::*;
