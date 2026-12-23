//! Lettori SD ed eMMC «SDHCI» (PCI classe 08.05): accende la scheda, ne legge la misura, trasferisce blocchi.
//!
//! Senza I/O: registri, orologio e memoria DMA arrivano dal trait [`Hw`]. Registri dalla «SD Host Controller
//! Simplified Specification», comandi dalla «SD Physical Layer Simplified Specification» e dalla JESD84 (eMMC);
//! stranezze dei controller veri da Linux (`sdhci.c`, `core/{sd,mmc}.c`, GPL-2.0: solo fatti).
//!
//! Tensione sempre 3,3 V: SD fino a 50 MHz per 4 fili (25 MB/s), eMMC fino a 52 MHz per 8 fili (52 MB/s). I modi
//! più veloci (UHS-I, HS200) vogliono 1,8 V e una taratura che solo una scheda vera può provare.
#![no_std]

mod card;
mod host;

pub use card::{Card, Media};
pub use haiku_blk::Error;
pub use host::Host;

/// Ciò che serve dal kernel. Gli accessi a 8 e 16 bit restano tali: certi registri cambiano a metà parola.
pub trait Hw {
    fn r8(&self, off: usize) -> u8;
    fn r16(&self, off: usize) -> u16;
    fn r32(&self, off: usize) -> u32;
    fn w8(&mut self, off: usize, v: u8);
    fn w16(&mut self, off: usize, v: u16);
    fn w32(&mut self, off: usize, v: u32);
    fn now_us(&self) -> u64;
    /// Tabella ADMA2: indirizzo fisico sotto 4 GB, [`TABLE`] byte, allineata a 8.
    fn table(&self) -> u32;
    /// Scrive una voce della tabella (due parole da 32 bit).
    fn entry(&mut self, n: usize, v: [u32; 2]);
}

/// Byte della tabella ADMA2.
pub const TABLE: usize = 8 * ENTRIES;
pub(crate) const ENTRIES: usize = 32;
/// Byte al massimo per richiesta.
pub const MAX_REQ: u32 = 1 << 20;
