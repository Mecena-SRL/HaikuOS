//! Cuore dell'app Password (docs/password.md). Senza I/O: la casualità e la chiave le passa il
//! sistema (la chiave nasce dalla casa Kintsugi dell'utente, Argon2id, docs/users.md).
#![no_std]
extern crate alloc;

pub mod check;
pub mod gen;
pub mod totp;
pub mod vault;

/// Casualità fornita dal chiamante (RNG del kernel).
pub type Rand<'a> = &'a mut dyn FnMut(&mut [u8]);
pub mod csv;
