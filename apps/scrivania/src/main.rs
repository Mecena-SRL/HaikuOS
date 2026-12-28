#![no_std]
#![no_main]
//! La scrivania fuori dal kernel: per ora solo disegna, per misurare quanto pesa.
extern crate alloc;
use core::alloc::{GlobalAlloc, Layout};

struct Heap;
static mut ARENA: [u8; 160 << 20] = [0; 160 << 20];
static mut H: haiku_memcore::heap::Heap = haiku_memcore::heap::Heap::new();

// Un thread solo (per la misura).
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let h = &mut *core::ptr::addr_of_mut!(H);
        if h.free_bytes() == 0 {
            let a = core::ptr::addr_of_mut!(ARENA);
            h.init(a as usize, 160 << 20);
        }
        h.alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (*core::ptr::addr_of_mut!(H)).dealloc(p as usize, l.size())
    }
}
#[global_allocator]
static A: Heap = Heap;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    let mut d = haiku_desk::Desk::new(1280, 800, 256);
    let mut px = alloc::vec![0u32; 1280 * 800];
    loop {
        core::hint::black_box(d.frame(&mut px, 1280));
    }
}
