//! Il Vulkan di HaikuOS (docs/grafica-3d.md). Per ora i programmi: un modulo SPIR-V si legge ([`modulo`]), i suoi rami diventano un
//! albero ([`rami`]) e le sue istruzioni operazioni della nostra lingua ([`traduci`]).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod calcolo;
pub mod disegno;
mod matematica;
pub mod modulo;
pub mod programma;
pub mod rami;
pub mod traduci;

use haiku_gpu::typed::V;

type U<'a> = V<'a, u32>;
type I<'a> = V<'a, i32>;
type F<'a> = V<'a, f32>;
type B<'a> = V<'a, bool>;
