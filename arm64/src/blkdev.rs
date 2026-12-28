//! Ciò che `xhci.rs` del kernel x86-64 chiede alla macchina: attese, registri e memoria per il DMA.
//! Come `x86/kernel/src/blkdev.rs`.
use alloc::alloc::{alloc_zeroed, dealloc, Layout};

/// Dove si vedono i registri di una scheda. Le finestre sono già mappate tutte: basta che ci cominci
/// dentro (chi chiama chiede il massimo, e una BAR piccola può stare in fondo alla finestra).
pub fn window(bus: u64, _len: u64) -> Option<usize> {
    crate::ecam::window(bus, 4096)
}

/// Aspetta `ok` al più `us` microsecondi.
pub fn wait_until(us: u64, mut ok: impl FnMut() -> bool) -> bool {
    let end = crate::timer::now_us() + us;
    loop {
        if ok() {
            return true;
        }
        if crate::timer::now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
}

/// Pagine contigue azzerate, dallo heap: la RAM è mappata uno a uno e il DMA passa dalle cache.
pub struct Dma {
    pub phys: u64,
    order: usize,
}

impl Dma {
    /// Come le pagine dell'x86: l'inizio è multiplo della misura, `2^order` pagine.
    fn layout(order: usize) -> Option<Layout> {
        Layout::from_size_align(4096 << order, 4096 << order).ok()
    }

    pub fn new(order: usize) -> Option<Dma> {
        // SAFETY: misura maggiore di zero.
        let phys = unsafe { alloc_zeroed(Self::layout(order)?) } as u64;
        (phys != 0).then_some(Dma { phys, order })
    }

    pub fn len(&self) -> usize {
        4096 << self.order
    }
}

impl Drop for Dma {
    fn drop(&mut self) {
        if let Some(l) = Self::layout(self.order) {
            // SAFETY: presa da `new` con la stessa `Layout`.
            unsafe { dealloc(self.phys as *mut u8, l) };
        }
    }
}
