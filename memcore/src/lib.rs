//! Primitive di memoria del kernel (docs/kernel-study.md, righe 12-14).
//! Logica pura, no_std, senza heap: strutture a dimensione fissa, decisa a compilazione.
#![cfg_attr(not(test), no_std)]

pub mod buddy;
// Le app isolate si compilano senza SSE: a loro bastano le copie del compilatore.
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
pub mod bytes;
pub mod heap;
pub mod pool;
pub mod prot;
pub mod save;

pub use buddy::Buddy;
pub use heap::Heap;
pub use pool::Pool;
pub use prot::Prot;
