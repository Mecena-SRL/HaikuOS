//! Motore web di HaikuOS. Logica pura `no_std` con `alloc`: nessun I/O, nessun hardware.
//! Il trasporto (TCP, TLS) entra da fuori tramite il trait [`http::Transport`].
//! Stato e lacune: `docs/browser-roadmap.md`.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod css;
pub mod dom;
pub mod html;
pub mod http;
pub mod inflate;
pub mod url;
