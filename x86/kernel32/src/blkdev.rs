//! I dischi a blocchi del kernel a 32 bit: ciò che serve al driver AHCI comune (`ahci.rs`), senza IOMMU,
//! sospensione né prove di velocità.
use alloc::boxed::Box;
use alloc::vec::Vec;
use haiku_blk::{Block, Error};

#[path = "../../kernel/src/blkbase.rs"]
#[allow(dead_code)]
mod base;
pub use base::*;

/// Tutto in identità: un buffer del kernel è il suo indirizzo fisico; oltre i 4 GB non si arriva.
pub fn mapped(phys: u64, len: u64) -> bool {
    phys.saturating_add(len) <= 4 << 30
}

/// Dove si vede una BAR (0 = assente).
pub fn window(phys: u64, len: u64) -> Option<usize> {
    (phys != 0 && mapped(phys, len)).then_some(phys as usize)
}

static mut DISKS: Vec<Box<dyn Block>> = Vec::new();

pub fn register(dev: Box<dyn Block>) {
    // SAFETY: un solo filo.
    unsafe { (*core::ptr::addr_of_mut!(DISKS)).push(dev) }
}

/// I dischi trovati dai driver, una volta sola.
pub fn take() -> Vec<Box<dyn Block>> {
    // SAFETY: come sopra.
    unsafe { core::mem::take(&mut *core::ptr::addr_of_mut!(DISKS)) }
}

pub fn sleeps() -> u32 {
    0
}

pub fn warn(what: &str) {
    crate::serial("[avviso] ");
    crate::serial(what);
    crate::serial("\r\n");
}

pub fn fail(what: &str, _e: Error) {
    warn(what);
}
