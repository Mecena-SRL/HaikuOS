//! Utenti, gruppi e permessi dei file: un solo elenco per tutto il sistema (schermata di
//! blocco, Impostazioni, Server, kernel), salvato in `/Library/Accounts`. Vedi `docs/users.md`.
//! Puro (tempo e sale casuale arrivano dal chiamante), `no_std` + `alloc`, testabile sull'host.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

pub mod acl;
pub mod recovery;
pub mod users;

pub use acl::{allowed, Perm};
pub use users::{Accounts, Error, Gid, Group, Uid, User, ADMINS, CONFIRM_MS, USERS};
