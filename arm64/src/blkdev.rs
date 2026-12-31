//! Registri, memoria DMA e attese per i driver del kernel x86-64 che girano anche qui (`xhci.rs`): sono
//! quelli di `blkbase.rs`, qui c'è solo dove si vedono gli indirizzi. Il DMA passa dalle cache.
#[allow(dead_code)] // qui niente dischi né dispositivi Thunderbolt
#[path = "../../x86/kernel/src/blkbase.rs"]
mod base;
pub use base::*;

/// Dove si vedono i registri di una scheda. Le finestre sono già mappate tutte: basta che ci cominci
/// dentro (chi chiama chiede il massimo, e una BAR piccola può stare in fondo alla finestra).
pub fn window(bus: u64, _len: u64) -> Option<usize> {
    crate::ecam::window(bus, 4096)
}

/// Memoria che i dispositivi possono leggere e scrivere: lo heap, mappato uno a uno.
pub fn mapped(addr: u64, len: u64) -> bool {
    crate::heap::has(addr, len)
}
