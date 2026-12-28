//! Pagine fisiche (buddy di `memcore`) e heap, dalla mappa E820 del loader. La mappa di paging arriva
//! a 4 GB, ma per ora si usa al massimo 1 GB: la bitmap costa mezzo MB.
use crate::e820;
use core::ptr::addr_of_mut;
use haiku_memcore::{Arena, Buddy};

/// Sotto restano BIOS, info del loader e immagine del kernel.
const LOW: u64 = 2 << 20;
const HEAP_ORDER: usize = 12; // 16 MB

static mut PHYS: Buddy<4096, 17> = Buddy::new();
static mut HEAP: Arena = Arena::new();

/// Da chiamare prima del paging (la mappa sta nella pagina 0). Dà i MB di RAM liberi e prende il heap.
pub fn init() -> usize {
    // SAFETY: un solo core, interruzioni spente.
    unsafe {
        let phys = &mut *addr_of_mut!(PHYS);
        let top = (Buddy::<4096, 17>::PAGES as u64) << 12;
        e820::each_ram(|base, len| {
            let (a, b) = (base.max(LOW).div_ceil(4096), (base + len).min(top) / 4096);
            if b > a {
                phys.release(a as usize, (b - a) as usize);
            }
        });
        let free = phys.free_pages() / 256;
        if let Some(p) = phys.alloc(HEAP_ORDER) {
            (*addr_of_mut!(HEAP)).init(p << 12, 4096 << HEAP_ORDER);
        }
        free
    }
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
