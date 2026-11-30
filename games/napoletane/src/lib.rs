//! Carte napoletane: Scopa, Scopone scientifico, Briscola (2 e 4) e Asso piglia tutto.
//! Motore regole comune (`rules`), IA a livelli (`ai`), gioco locale a turni (`hotseat`),
//! rete a messaggi fissi (`net`), menu (`menu`) e vista vettoriale (`view`, feature `view`).
//! Tutto `no_std` e senza allocazione. Regole e scelte: `docs/napoletane.md`.
#![cfg_attr(not(test), no_std)]

pub mod ai;
pub mod app;
pub mod briscola;
pub mod card;
pub mod game;
pub mod layout;
pub mod presa;
pub mod net;
pub mod rules;
pub mod session;

pub use card::{Card, CardSet, Rng, Suit};
pub use game::{Config, Game, GameKind, Match};
pub use rules::{Event, Move, MoveList, PlayError, Rules};

#[cfg(feature = "view")]
pub mod art;
#[cfg(feature = "view")]
pub mod view;
