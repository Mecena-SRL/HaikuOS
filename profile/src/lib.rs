//! Profilo macchina e adattamento (docs/machine-profile.md). Puro, senza I/O e senza heap.
//!
//! - `hw`: descrizione dell'hardware e decodifica dei registri letti dal kernel (CPUID, PCI).
//! - `isa`: vocabolario delle istruzioni (estensioni, livelli x86-64, firma della CPU, ARM64).
//! - `tune`: scelta tra varianti già scritte: calibrazione al primo avvio e adattamento in uso.
//! - `text`: il profilo come file di testo leggibile, legato all'impronta dell'hardware.
//! - `intent`: il programma dichiara cosa vuole; qui si decide su quali core e con quanti thread.
//!
//! Questo crate serve ai verticali e all'agente. Il monolite non lo usa: resta a regole fisse.
//! Solo interi: nessun calcolo in virgola mobile.
#![cfg_attr(not(test), no_std)]

pub mod hw;
pub mod isa;
pub mod intent;
pub mod text;
pub mod tune;
