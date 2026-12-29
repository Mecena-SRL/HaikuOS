//! Pagine fisiche (buddy di `memcore`) e heap, dalla mappa E820 del loader. La mappa di paging arriva
//! a 4 GB, ma per ora si usa al massimo 1 GB: la bitmap costa mezzo MB.
use crate::e820;
use core::ptr::addr_of_mut;
use haiku_memcore::{Arena, Buddy};

extern "C" {
    /// Fine dell'immagine del kernel: sotto restano BIOS, info del loader e kernel.
    static __end: u8;
}

static mut PHYS: Buddy<4096, 17> = Buddy::new();
static mut HEAP: Arena = Arena::new();

/// Da chiamare prima del paging (la mappa sta nella pagina 0). Dà i MB di RAM liberi e prende il heap.
/// `floor`: primo byte che può andare al heap (0: subito dopo il kernel). Rende i MB liberi e se `floor` è
/// stato rispettato: con poca RAM no, e ciò che sta sotto si perde.
pub fn init(floor: u64) -> (usize, bool) {
    // SAFETY: un solo core, interruzioni spente.
    unsafe {
        let phys = &mut *addr_of_mut!(PHYS);
        let top = (Buddy::<4096, 17>::PAGES as u64) << 12;
        let mut ram = 0;
        e820::each_ram(|base, len| ram = ram.max((base + len).min(top)));
        let kept = floor != 0 && ram >= floor + (96 << 20);
        let low = if kept { floor } else { core::ptr::addr_of!(__end) as u64 };
        e820::each_ram(|base, len| {
            let (a, b) = (base.max(low).div_ceil(4096), (base + len).min(top) / 4096);
            if b > a {
                phys.release(a as usize, (b - a) as usize);
            }
        });
        let free = phys.free_pages() / 256;
        // Il heap più grande che c'è, fino a 256 MB: la scrivania tiene sfondi e fogli in RAM.
        if let Some((p, order)) = (12..17).rev().find_map(|o| phys.alloc(o).map(|p| (p, o))) {
            (*addr_of_mut!(HEAP)).init(p << 12, 4096 << order);
        }
        (free, kept)
    }
}

/// Pagine contigue per il DMA (indirizzo fisico = virtuale).
pub fn alloc_pages(order: usize) -> Option<u64> {
    // SAFETY: un solo core.
    unsafe { (*addr_of_mut!(PHYS)).alloc(order).map(|p| (p as u64) << 12) }
}

pub fn free_pages(addr: u64, order: usize) {
    // SAFETY: come sopra.
    unsafe { (*addr_of_mut!(PHYS)).free((addr >> 12) as usize, order) };
}

pub fn heap_free() -> usize {
    // SAFETY: come sopra.
    unsafe { (*addr_of_mut!(HEAP)).free_bytes() }
}

struct Global;

// SAFETY: un solo core e nessun gestore di interruzioni che alloca: niente lucchetto, per ora.
unsafe impl core::alloc::GlobalAlloc for Global {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        (*addr_of_mut!(HEAP)).alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        (*addr_of_mut!(HEAP)).dealloc(p as usize, l.size(), l.align())
    }
}

#[global_allocator]
static GLOBAL: Global = Global;
