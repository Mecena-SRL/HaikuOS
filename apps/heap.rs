//! Heap per le app che usano `alloc` (crate condivisi con la scrivania, es. `haiku-phonecore`):
//! regione fissa nelle pagine dati, `haiku_memcore::heap`. Si include con
//! `#[path = "../../heap.rs"] mod heap;`. Un solo thread per app; con la funzione `heap-thread` anche più
//! d'uno (`apps/thread.rs`).
use core::alloc::{GlobalAlloc, Layout};
use haiku_memcore::heap::Heap;

/// 128 KB; 1 MB con la funzione `heap-big` dell'app (Testo: file lunghi e la storia); 4 MB con
/// `heap-huge` (Studio: il progetto del gioco e i passi per annullare, le bitmap stanno a parte); 8 MB con
/// `heap-largo` (Testo: file di 1 MB con la storia e il salvataggio); 48 MB con
/// `heap-enorme` (Archivi: l'archivio, il file aperto e il compressore).
#[allow(unexpected_cfgs)]
const SIZE: usize = if cfg!(all(feature = "heap-enorme", any(target_arch = "x86_64", not(feature = "heap-solo-x86")))) {
    48 << 20
} else if cfg!(feature = "heap-largo") {
    8 << 20
} else if cfg!(all(feature = "heap-huge", any(target_arch = "x86_64", not(feature = "heap-solo-x86")))) {
    4 * 1024 * 1024
} else if cfg!(feature = "heap-big") {
    1024 * 1024
} else {
    128 * 1024
};
static mut ARENA: [u8; SIZE] = [0; SIZE];
static mut H: Heap = Heap::new();
static mut READY: bool = false;

/// Un thread alla volta nel heap (solo con `heap-thread`).
#[allow(unexpected_cfgs)]
const FILI: bool = cfg!(feature = "heap-thread");
static CHIUSO: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

struct Dentro;

fn entra() -> Dentro {
    while FILI && CHIUSO.swap(true, core::sync::atomic::Ordering::Acquire) {
        core::hint::spin_loop();
    }
    Dentro
}

impl Drop for Dentro {
    fn drop(&mut self) {
        if FILI {
            CHIUSO.store(false, core::sync::atomic::Ordering::Release);
        }
    }
}

struct A;

unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let _d = entra();
        let h = &mut *core::ptr::addr_of_mut!(H);
        if !READY {
            h.init(core::ptr::addr_of_mut!(ARENA) as usize, SIZE);
            READY = true;
        }
        h.alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        {
            let _d = entra();
            if (*core::ptr::addr_of_mut!(H)).grow(p as usize, l.size(), n) {
                return p;
            }
        }
        let q = self.alloc(Layout::from_size_align_unchecked(n, l.align()));
        if !q.is_null() {
            core::ptr::copy_nonoverlapping(p, q, l.size().min(n));
            self.dealloc(p, l);
        }
        q
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let _d = entra();
        (*core::ptr::addr_of_mut!(H)).dealloc(p as usize, l.size());
    }
}

#[global_allocator]
static ALLOC: A = A;
