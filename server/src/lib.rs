//! Server di HaikuOS: utenti, permessi e servizi da accendere. Puro (il tempo e il sale
//! casuale arrivano dal chiamante), `no_std` + `alloc`, testabile sull'host.
#![cfg_attr(not(test), no_std)]
extern crate alloc;

pub mod acl;
pub mod services;
pub mod shares;
pub mod users;

pub use acl::{allowed, Perm};
pub use shares::{Access, Share, ShareError, Shares};
pub use services::{Registry, Service, SvcError, CATALOG};
pub use users::{Accounts, Error, Gid, Uid, User};
