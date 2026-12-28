//! Heap del kernel ARMv7: 1 MB in .bss, `haiku_memcore::Heap` con un lock spin
//! (come x86/kernel/src/mem.rs). Serve ad `alloc` (Vec, Box) su tutti i core.

use core::sync::atomic::{AtomicBool, Ordering::{Acquire, Relaxed, Release}};

const SIZE: usize = 1 << 20;
static mut MEM: [u128; SIZE / 16] = [0; SIZE / 16];
static mut HEAP: haiku_memcore::Heap = haiku_memcore::Heap::new();
static BUSY: AtomicBool = AtomicBool::new(false);

/// Da chiamare una volta, sul core di avvio, prima di ogni allocazione.
pub fn init() {
    // SAFETY: regione statica riservata a questo heap; un solo core attivo all'avvio.
    unsafe { (*core::ptr::addr_of_mut!(HEAP)).init(core::ptr::addr_of_mut!(MEM) as usize, SIZE) }
}

pub fn free() -> usize {
    with(|h| h.free_bytes())
}

fn with<T>(f: impl FnOnce(&mut haiku_memcore::Heap) -> T) -> T {
    while BUSY.compare_exchange_weak(false, true, Acquire, Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: il lock dà accesso esclusivo all'heap.
    let r = f(unsafe { &mut *core::ptr::addr_of_mut!(HEAP) });
    BUSY.store(false, Release);
    r
}

struct K;

unsafe impl core::alloc::GlobalAlloc for K {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        with(|h| h.alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8))
    }
    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        // SAFETY: `p` e `l` vengono da `alloc` (contratto di GlobalAlloc).
        with(|h| unsafe { h.dealloc(p as usize, l.size()) })
    }
}

#[global_allocator]
static KALLOC: K = K;

/// Dove chi prepara l'immagine mette i firmware, in un tar dopo il kernel.
#[cfg(feature = "flo")]
pub fn fw_module() -> Option<&'static [u8]> {
    extern "C" {
        static __firmware: u8;
    }
    // SAFETY: dopo il kernel nessuno usa quei 64 KB di RAM.
    Some(unsafe { core::slice::from_raw_parts(core::ptr::addr_of!(__firmware), 64 << 10) })
}
