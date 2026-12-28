#![no_std]
#![no_main]
//! La scrivania fuori dal kernel (docs/scrivania-fuori.md): gira in ring 3, disegna nel buffer di
//! schermo che il kernel le mappa e chiede il resto con `int 0x80` (`x86/kernel/src/scrivania.rs`).
extern crate alloc;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use haiku_desk::input::Ps2;
use haiku_desk::{Desk, Time};
use haiku_memcore::heap::Heap;

// Numeri delle chiamate: gli stessi del kernel.
const INPUT: u64 = 0x100;
const NOW_US: u64 = 0x101;
const RTC: u64 = 0x102;
const FLUSH: u64 = 0x103;
const IDLE: u64 = 0x104;
const LOG: u64 = 0x105;
/// Dove il kernel mappa il buffer di schermo.
const FB: usize = 0x80_2000_0000;

fn call(nr: u64, a: u64, b: u64) -> u64 {
    let r;
    // SAFETY: la trappola salva i registri che usa; il kernel controlla i puntatori.
    unsafe { asm!("int 0x80", inlateout("rax") nr => r, in("rdi") a, in("rsi") b) };
    r
}

fn log(s: &str) {
    call(LOG, s.as_ptr() as u64, s.len() as u64);
}

const ARENA_LEN: usize = 80 << 20;
static mut ARENA: [u8; ARENA_LEN] = [0; ARENA_LEN];
static mut H: Heap = Heap::new();

// Un thread solo.
struct A;
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        (*core::ptr::addr_of_mut!(H)).alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (*core::ptr::addr_of_mut!(H)).dealloc(p as usize, l.size())
    }
}
#[global_allocator]
static GLOBAL: A = A;

#[panic_handler]
fn panic(i: &core::panic::PanicInfo) -> ! {
    log(&alloc::format!("[scrivania] panico: {i}\n"));
    loop {
        call(IDLE, 0, 0);
    }
}

fn time() -> Time {
    let t = call(RTC, 0, 0);
    let byte = |n: u32| (t >> n) as u32 & 0xff;
    Time { year: (t >> 40) as u32, month: byte(32), day: byte(24), hour: byte(16), min: byte(8), sec: byte(0) }
}

/// `arg`: larghezza, altezza (16 bit), riga del buffer (16 bit), rotella.
#[no_mangle]
pub extern "C" fn _start(arg: u64) -> ! {
    // SAFETY: prima di ogni allocazione, un thread solo.
    unsafe { (*core::ptr::addr_of_mut!(H)).init(core::ptr::addr_of!(ARENA) as usize, ARENA_LEN) };
    let (w, h, stride) = ((arg & 0xffff) as i32, (arg >> 16 & 0xffff) as i32, (arg >> 32 & 0xffff) as usize);
    // SAFETY: il kernel mappa `stride * h` pixel a `FB`.
    let px = unsafe { core::slice::from_raw_parts_mut(FB as *mut u32, stride * h as usize) };
    log("[scrivania] avviata fuori dal kernel\n");
    let mut d = Desk::new(w, h, if w >= 2560 { 512 } else { 256 });
    let mut dec = Ps2::new();
    dec.wheel = arg >> 48 & 1 != 0;
    d.set_time(time());
    let (mut next, mut sec, mut moved, mut first) = (0u64, u32::MAX, true, true);
    loop {
        for _ in 0..64 {
            let b = call(INPUT, 0, 0);
            if b == u64::MAX {
                break;
            }
            if b & 0x100 != 0 {
                let mut out = [None; 3];
                dec.mouse(b as u8, &mut out);
                for e in out.into_iter().flatten() {
                    d.event(e);
                    moved = true;
                }
            } else if let Some(e) = dec.key(b as u8) {
                d.event(e);
                moved = true;
            }
        }
        let now = call(NOW_US, 0, 0);
        if now < next {
            call(IDLE, 0, 0);
            continue;
        }
        next = now + 16_000;
        let t = time();
        if t.sec != sec {
            sec = t.sec;
            d.set_time(t);
        }
        if d.tick((now / 1000) as u32) || moved {
            moved = false;
            for r in d.frame(px, stride) {
                let q = |v: i32| v.clamp(0, 0xffff) as u64;
                call(FLUSH, q(r.x) | q(r.y) << 16 | q(r.w) << 32 | q(r.h) << 48, 0);
            }
            if first {
                first = false;
                log("[scrivania] primo fotogramma\n");
            }
        }
    }
}
