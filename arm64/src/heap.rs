//! Heap del kernel ARM64: 1 MB in .bss, `haiku_memcore::Arena` con un lock spin tra i core
//! (come x86/kernel/src/mem.rs). Serve ad `alloc` (Vec, Box) su tutti i core.

use core::sync::atomic::{AtomicBool, Ordering::{Acquire, Relaxed, Release}};

#[cfg(not(feature = "desk"))]
const SIZE: usize = 1 << 20;
/// Con la scrivania: 96 MB, dentro l'immagine del kernel.
#[cfg(feature = "desk")]
const SIZE: usize = 96 << 20;
static mut MEM: [u128; SIZE / 16] = [0; SIZE / 16];
static mut HEAP: haiku_memcore::Arena = haiku_memcore::Arena::new();
static BUSY: AtomicBool = AtomicBool::new(false);

/// Da chiamare una volta, sul core di avvio, prima di ogni allocazione.
pub fn init() {
    // SAFETY: regione statica riservata a questo heap; un solo core attivo all'avvio.
    unsafe { (*core::ptr::addr_of_mut!(HEAP)).init(core::ptr::addr_of_mut!(MEM) as usize, SIZE) }
}

pub fn free() -> usize {
    with(|h| h.free_bytes())
}

/// `2^order` pagine contigue, allineate alla loro misura: per il DMA dei driver condivisi con l'x86-64.
#[cfg(feature = "desk")]
pub fn alloc_pages(order: usize) -> Option<u64> {
    with(|h| h.alloc(4096 << order, 4096 << order)).map(|a| a as u64)
}

#[cfg(feature = "desk")]
pub fn free_pages(phys: u64, order: usize) {
    // SAFETY: vengono da `alloc_pages` con lo stesso `order`.
    with(|h| unsafe { h.dealloc(phys as usize, 4096 << order, 4096 << order) })
}

/// `len` byte da `addr` stanno tutti nello heap.
#[cfg(feature = "desk")]
pub fn has(addr: u64, len: u64) -> bool {
    let base = core::ptr::addr_of!(MEM) as u64;
    addr >= base && len <= SIZE as u64 && addr - base <= SIZE as u64 - len
}

fn with<T>(f: impl FnOnce(&mut haiku_memcore::Arena) -> T) -> T {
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
        with(|h| unsafe { h.dealloc(p as usize, l.size(), l.align()) })
    }
}

#[global_allocator]
static KALLOC: K = K;

/// Prova: tutti i core allocano e liberano insieme. Vero se i risultati tornano e non resta niente.
pub fn selftest(cores: u32) -> bool {
    fn churn(_: usize) -> usize {
        let mut sum = 0usize;
        for i in 0..3000usize {
            let v = alloc::vec![i as u8; 16 + i % 300];
            sum = sum.wrapping_add(v[v.len() - 1] as usize);
        }
        sum
    }
    let before = free();
    let mask = haiku_sched::cores::first(cores as usize);
    crate::smp::run(mask, churn, 0) == churn(0).wrapping_mul(cores as usize) && free() == before
}
