//! Ospite del driver `wl` di Broadcom (docs/driver-chiusi.md): le funzioni `osl_*` e `wl_*` che il suo
//! `.o` chiede. Gira in un programma a sé, con un solo driver: lo stato è globale e a un filo solo.
//! L'hardware è tutto dietro [`Dev`]; nessuna riga viene dal file di Broadcom.

#![no_std]
#![cfg(target_arch = "x86_64")]

extern crate alloc;

mod fmt;
mod osl;
mod wl;

pub use wl::{bind, run_timers};

use alloc::boxed::Box;
use haiku_elfload::rel::Import;

/// Il dispositivo concesso al driver.
pub trait Dev {
    fn cfg_read(&mut self, off: u32, size: u32) -> u32;
    fn cfg_write(&mut self, off: u32, size: u32, val: u32);
    /// Lettura di `size` byte (1, 2, 4) a un indirizzo dei registri mappati.
    fn read(&mut self, addr: usize, size: u32) -> u32;
    fn write(&mut self, addr: usize, size: u32, val: u32);
    /// Registri a un indirizzo fisico: dove il driver li vede (0 se non concessi).
    fn map(&mut self, pa: u64, len: u32) -> usize;
    /// Memoria per il DMA: indirizzo del programma e indirizzo visto dal dispositivo.
    fn dma_alloc(&mut self, len: usize) -> Option<(*mut u8, u64)>;
    fn dma_free(&mut self, va: *mut u8, len: usize);
    /// Rende `va` leggibile dal dispositivo fino a `unmap`; 0 se non si può.
    fn dma_map(&mut self, va: *mut u8, len: usize, to_device: bool) -> u64;
    fn dma_unmap(&mut self, pa: u64, len: usize, to_device: bool);
    /// Microsecondi da un momento qualsiasi.
    fn now_us(&mut self) -> u64;
    fn log(&mut self, text: &[u8]);
}

/// Dà il dispositivo all'ospite; va chiamata prima di entrare nel driver.
pub fn attach(dev: Box<dyn Dev>) {
    osl::set_dev(dev);
}

/// L'indirizzo (o la misura) di un simbolo chiesto dal driver, per `elfload::rel::load`.
pub fn import(name: &str) -> Option<Import> {
    if name == "g_assert_type" {
        return Some(Import::Data(4));
    }
    osl::func(name).map(Import::Func)
}
