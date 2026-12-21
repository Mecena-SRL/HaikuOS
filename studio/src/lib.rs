//! Haiku Studio: editor di giochi di ruolo nativo di HaikuOS (stile RPG Maker) con MCP.
//! Nucleo `no_std` + `alloc`: modello, formato `.hgame`, motore di gioco, disegno vettoriale, editor.
//! Architettura: docs/game-editor-architecture.md.
#![cfg_attr(not(any(test, feature = "host")), no_std)]

extern crate alloc;

pub mod art;
pub mod assist;
pub mod battle;
pub mod bot;
pub mod check;
pub mod dbx;
pub mod editor;
pub mod format;
pub mod layers;
pub mod mascots;
pub mod iso;
pub mod model;
pub mod monster;
pub mod monview;
pub mod nl;
pub mod play;
pub mod presets;
pub mod race;
pub mod racedraw;
pub mod script;
pub mod shell;
pub mod style;
pub mod sounds;
pub mod synth;
pub mod theme;
pub mod sim;
pub mod simview;
pub mod ui;
pub mod view;
pub mod wizard;

#[cfg(feature = "host")]
pub mod json;
#[cfg(feature = "host")]
pub mod mcp;
