//! Mappa memoria BIOS (E820) lasciata da stage2 a 0x0A00: conteggio, poi voci da 24 byte.
const COUNT: usize = 0x0A00;
const ENTRIES: usize = 0x0A10;

/// Byte di RAM utilizzabile (tipo 1, voci della mappa BIOS).
pub fn usable() -> u64 {
    let mut usable = 0u64;
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        for i in 0..n.min(16) {
            let e = ENTRIES + i * 24;
            let len = core::ptr::read_volatile((e + 8) as *const u64);
            let kind = core::ptr::read_volatile((e + 16) as *const u32);
            if kind == 1 {
                usable += len;
            }
        }
    }
    usable
}

/// Allocatore di pagine fisiche: 64K pagine (256 MB), blocchi fino a 2^16 pagine.
type Phys = haiku_memcore::Buddy<1024, 17>;
static mut PHYS: Phys = Phys::new();

extern "C" {
    /// Fine dell'immagine del kernel (testo, dati, bss con heap, stack): dal linker.
    static __stack_top: u8;
}

/// Prima pagina che l'allocatore può dare. Sotto restano, in uso:
/// - 0..1 MB: IVT/BIOS, mappa E820 a 0x0A00, tabelle di pagina attive a 0x1000..0x5000,
///   stage 2 e il suo stack a 0x90000, memoria video;
/// - 1 MB..`__stack_top`: l'immagine del kernel, heap da 2 MB compreso.
/// Senza questo limite la mappa BIOS li dichiara "utilizzabili" e il primo `alloc_pages`
/// potrebbe restituire la PML4 o il codice del kernel.
fn first_free_page() -> usize {
    let end = unsafe { core::ptr::addr_of!(__stack_top) as usize };
    end.max(0x10_0000).div_ceil(4096)
}

/// Riempie l'allocatore con le regioni utili della mappa BIOS (pagine da 4 KB), escluse le
/// pagine in uso (vedi `first_free_page`). Solo la RAM sotto 256 MB, il resto viene ignorato.
pub fn init_phys() -> usize {
    let mut pages = 0usize;
    let low = first_free_page();
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        let phys = &mut *core::ptr::addr_of_mut!(PHYS);
        for i in 0..n.min(16) {
            let e = ENTRIES + i * 24;
            let base = core::ptr::read_volatile(e as *const u64);
            let len = core::ptr::read_volatile((e + 8) as *const u64);
            let kind = core::ptr::read_volatile((e + 16) as *const u32);
            if kind != 1 {
                continue;
            }
            let first = (base as usize).div_ceil(4096).max(low);
            let end = ((base + len) as usize / 4096).min(Phys::PAGES);
            // Il buffer di lavoro dello schermo sta a indirizzo fisso (fb.rs): resta fuori.
            let (b0, b1) = (crate::fb::BACK / 4096, (crate::fb::BACK + crate::fb::BACK_MAX).div_ceil(4096));
            for (a, z) in [(first, end.min(b0)), (first.max(b1), end)] {
                if z > a {
                    phys.release(a, z - a);
                    pages += z - a;
                }
            }
        }
    }
    pages
}

/// Alloca 2^order pagine fisiche; restituisce l'indirizzo fisico della prima.
pub fn alloc_pages(order: usize) -> Option<u64> {
    unsafe {
        let phys = &mut *core::ptr::addr_of_mut!(PHYS);
        phys.alloc(order).map(|p| (p as u64) << 12)
    }
}

/// Libera 2^order pagine partendo dall'indirizzo fisico `addr` (allineato a 4 KB).
pub fn free_pages(addr: u64, order: usize) {
    unsafe {
        let phys = &mut *core::ptr::addr_of_mut!(PHYS);
        phys.free((addr >> 12) as usize, order);
    }
}

/// Heap del kernel: 2 MB in .bss, gestito da `haiku_memcore::Heap` (first-fit, con fusione).
const HEAP_SIZE: usize = 2 << 20;
#[repr(align(16))]
struct HeapMem([u8; HEAP_SIZE]);
static mut HEAP_MEM: HeapMem = HeapMem([0; HEAP_SIZE]);
static mut HEAP: haiku_memcore::Heap = haiku_memcore::Heap::new();

/// Inizializza il heap globale. Va chiamata una volta, prima di qualsiasi `alloc`.
pub fn init_heap() {
    unsafe {
        let start = core::ptr::addr_of_mut!(HEAP_MEM) as usize;
        (*core::ptr::addr_of_mut!(HEAP)).init(start, HEAP_SIZE);
    }
}

/// Byte liberi nel heap del kernel.
pub fn heap_free() -> usize {
    unsafe { (*core::ptr::addr_of!(HEAP)).free_bytes() }
}

struct KHeap;

unsafe impl core::alloc::GlobalAlloc for KHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        let heap = unsafe { &mut *core::ptr::addr_of_mut!(HEAP) };
        heap.alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }

    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        let heap = unsafe { &mut *core::ptr::addr_of_mut!(HEAP) };
        unsafe { heap.dealloc(p as usize, l.size()) };
    }
}

#[global_allocator]
static KALLOC: KHeap = KHeap;
