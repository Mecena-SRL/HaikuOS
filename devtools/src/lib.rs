//! Strumenti host di HaikuOS (std, non fanno parte del sistema).
//! - `manifest`: legge `haiku.toml` di un pacchetto.
//! - `build`: piano e esecuzione dei passi di compilazione.
//! - `pm`: indice, risoluzione dipendenze, installazione atomica.
//! - `ide`: buffer di testo con annulla (nucleo dell'IDE, senza GUI).
//! - `project`: elenco file, caricamento e salvataggio dei buffer.
//! - `graph`: ordine di build con rilevamento dei cicli.
//! - `pkg`: verifica SHA-256 del payload di un pacchetto.
//! - `install`: installa da repo git o cartella in `<prefix>/bin`.

pub mod build;
pub mod deepseek;
pub mod graph;
pub mod ide;
pub mod install;
pub mod pm;
pub mod release;
pub mod project;
pub mod manifest;
pub mod pkg;
pub mod hpk;
