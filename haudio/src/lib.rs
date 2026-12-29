//! Motore audio di HaikuOS (docs/audio.md). Sta tra le app e le schede: mescola, ricampiona,
//! instrada e tiene il passo di ogni scheda, un giro ogni millisecondo dentro l'interrupt del timer.
//!
//! - **Solo interi**: lo stesso risultato, bit per bit, su ogni macchina. Un campione è un `i32` Q31, le somme sono `i64`: ogni formato intero
//!   fino a 32 bit passa intatto, `f32` e `f64` si leggono dai loro bit.
//! - **Niente memoria presa nel giro**: si alloca solo quando si apre o si chiude qualcosa.
//! - I driver stanno dietro un contratto solo (`hal::Card`), con la stessa prova per tutti (`conform`).
#![cfg_attr(not(test), no_std)]
#![allow(clippy::precedence)]
extern crate alloc;

pub mod ac97;
pub mod acp;
pub mod bce;
pub mod blue;
pub mod catalog;
mod catalog_gen;
pub mod conform;
pub mod eld;
pub mod engine;
pub mod fmt;
pub mod gm;
pub mod hal;
pub mod hda;
mod ipc3;
pub mod midi;
pub mod nhlt;
pub mod pipe;
pub mod rate;
pub mod sbc;
pub mod sdca;
pub mod sdw;
pub mod smf;
pub mod sof;
#[cfg(target_has_atomic = "64")]
pub mod soft;
pub mod speaker;
pub mod synth;
pub mod t2;
pub mod usb;
pub mod virtio;
