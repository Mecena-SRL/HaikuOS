//! Server di HaikuOS: condivisioni e servizi da accendere; utenti e permessi in `haiku-accounts`.
//! Puro (il tempo e il sale casuale arrivano dal chiamante), `no_std` + `alloc`, testabile sull'host.
#![cfg_attr(not(test), no_std)]
#[macro_use]
extern crate alloc;

pub mod http;
pub mod services;
pub mod shares;
pub mod vfs;
pub mod webdav;

/// Utenti e permessi stanno nel crate di sistema `haiku-accounts`.
pub use haiku_accounts::{acl, users};

pub use acl::{allowed, Perm};
pub use shares::{Access, Share, ShareError, Shares};
pub use services::{Registry, Service, SvcError, CATALOG};
pub use users::{Accounts, Error, Gid, Uid, User};
