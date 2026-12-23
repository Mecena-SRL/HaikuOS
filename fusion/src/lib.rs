//! Più schede insieme (docs/fusion-gpu.md): GPU di marche diverse e processore lavorano come una
//! sola, **a livello di lavori** e di pezzi di lancio.
//!
//! - `team`: la `hal::Gpu` che le unisce: chi fa che cosa, dove stanno i dati, chi aspetta chi.
//! - `model`: divisione di un lavoro in proporzione alle velocità misurate, entro permessi e
//!   budget del monolite (`Grant`).
//! - `share`: le pagine dei programmi usate dalle schede, con le più calde tenute nella memoria della
//!   scheda.
//! - `resize`: ridimensionamento di un'immagine per fasce, pianificato con `model`.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod model;
pub mod resize;
pub mod share;
pub mod team;

pub use model::{levels, plan, Cand, DevId, Grant, Intent, Job, Level, Measure, Plan, PlanError, Strategy, MAX_DEV};
pub use team::{Speed, Team};
