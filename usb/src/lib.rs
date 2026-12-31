//! USB a componenti atomici di protocollo (docs/atomic-protocols.md).
//!
//! Un dispositivo non ha un driver: ha un piano. La scoperta (`discover`, sola lettura) legge
//! cosa il dispositivo dichiara; il compositore (`compose`) sceglie gli atomi (`atom`) che lo
//! servono e verifica che il piano sia completo (fail closed); la piattaforma attiva solo i
//! piani completi. Gli atomi di classe (`hid`, `msc`, `cdc`, `hub`) parlano solo con `Pipes`.
//! Il registro (`registry`) scrive l'esito in testo leggibile, legato a VID/PID/serie.
//!
//! Codice puro, no_std, nessuna allocazione: uguale su x86 a 32/64 bit e ARM a 32/64 bit.
//! I formati usano byte little-endian espliciti (SCSI: big-endian, come da specifica).
#![cfg_attr(not(test), no_std)]

pub mod atom;
pub mod cdc;
pub mod compose;
pub mod desc;
pub mod discover;
pub mod eth;
pub mod hid;
pub mod hub;
pub mod msc;
pub mod pad;
pub mod pipe;
pub mod registry;
pub mod serial;
pub mod setup;
pub mod trackpad;
pub mod uas;

#[cfg(test)]
mod tests;
