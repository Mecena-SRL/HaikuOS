//! Editor di app semplificate di HaikuOS: app → tabelle → viste.
//! `model` dati e operazioni, `fmt` formato `.happ`, `nl` da testo naturale ad app.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod fmt;
pub mod model;
pub mod nl;
