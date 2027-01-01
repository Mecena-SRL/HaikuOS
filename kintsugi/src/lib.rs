//! # Kintsugi
//!
//! File system di HaikuOS. Il nome viene dall'arte giapponese di riparare la ceramica con
//! l'oro: il file system trova i propri danni e li ripara da solo. Progetto, fonti e confronto
//! con ZFS, Btrfs, bcachefs, APFS, ReFS, F2FS e Synology SHR in `docs/kintsugi.md`.
//!
//! `no_std` con `alloc`: lo stesso codice gira nel kernel e nei test sull'host.

#![no_std]

extern crate alloc;
#[cfg(any(test, feature = "std"))]
extern crate std;

pub mod acl;
pub mod argon2;
pub mod blake3;
pub mod btree;
pub mod chacha;
pub mod compact;
pub mod crypto;
pub mod defrag;
pub mod dev;
pub mod enc;
pub mod fs;
pub mod cache;
pub mod scia;
pub mod io;
pub mod log;
pub mod mappa;
pub mod plan;
pub mod lz;
mod zs;
pub mod part;
pub mod par;
pub mod ptr;
pub mod rs;
pub mod seal;
pub mod service;
pub mod send;
pub mod simd;
pub mod velo;
mod cifra;
pub mod rescue;
pub mod fold;
#[cfg(feature = "guasti")]
pub mod guasti;
#[rustfmt::skip]
mod fold_gen;

pub use cifra::Cover;
pub use dev::{BlockDevice, MemDev, Shared, BS};
pub use defrag::Defrag;
pub use fs::*;
pub use io::{Red, Tier};
pub use scia::Scie;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Errore del dispositivo.
    Io,
    /// Impronta o struttura non valida e nessuna copia sana.
    Corrupt,
    NoSpace,
    /// Il volume ha raggiunto il suo limite (`Pool::set_limits`).
    Quota,
    NotFound,
    Exists,
    NotDir,
    IsDir,
    NotEmpty,
    BadName,
    /// Dataset cifrato senza chiave caricata.
    Locked,
    /// Chiave o passphrase errata, o blocco cifrato falsificato.
    BadKey,
    ReadOnly,
    /// Una regola di accesso ([`acl`]) lo vieta.
    Denied,
    /// Operazione impedita da dipendenze (cloni, snapshot).
    Busy,
    /// Snapshot bloccato: non si cancella prima della sua data (`Pool::hold`).
    Held,
    Invalid,
    TooBig,
    /// Una cartella non può finire dentro sé stessa.
    Loop,
    /// Volume sigillato non ancora controllato, o diverso da ciò che è stato firmato.
    BadSeal,
}
