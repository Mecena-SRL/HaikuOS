//! Dati e logica di Telefono, Messaggi e Rubrica. Nessun disegno: lo fanno `apps/phone`
//! (schermo verticale) e `desk` (scrivania). `no_std` + alloc.
#![no_std]
extern crate alloc;

pub mod contacts;
pub mod phone;
pub mod telephony;
