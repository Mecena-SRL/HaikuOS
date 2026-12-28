//! Memoria: pezzi piccoli in liste per misura, divise in otto gruppi perché i thread non si aspettino; i grandi al sistema.
use crate::thread::{me, Lock};
use crate::*;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::null_mut;

/// Davanti a ogni pezzo 16 byte: che cos'è (gruppo e misura, `BIG`, `SKEW`), e un numero che dipende da quello.
const BIG: u32 = 1 << 30;
const SKEW: u32 = 1 << 31;
const MARK: u32 = 0x6D61_6300;
const CLASSES: usize = 64 + 8 * 8;
const TOP: usize = 256 << 10;
const ARENA: usize = 1 << 20;
#[repr(C)]
struct Head { kind: u32, mark: u32, n: usize }

struct Group { lock: Lock, free: [*mut u8; CLASSES], at: *mut u8, left: usize }
static mut GROUPS: [Group; 8] = [const { Group { lock: Lock::new(), free: [null_mut(); CLASSES], at: null_mut(), left: 0 } }; 8];

/// Misura → lista: di 16 in 16 fino a 1 KB, poi otto per ogni raddoppio.
fn class(n: usize) -> usize {
    if n <= 1024 { return (n.max(1) - 1) / 16; }
    let b = (n - 1).ilog2() as usize;
    64 + (b - 10) * 8 + ((n - 1) >> (b - 3)) - 8
}
fn size(c: usize) -> usize {
    if c < 64 { (c + 1) * 16 } else { (8 + (c - 64) % 8 + 1) << ((c - 64) / 8 + 7) }
}
unsafe fn head(p: *mut u8) -> *mut Head {
    p.sub(16).cast()
}
pub unsafe fn map(n: usize) -> *mut u8 {
    let r = raw!(9, 0, n, 3, 0x22, -1isize, 0);
    if r < 0 { null_mut() } else { r as *mut u8 }
}
/// Le liste ferme mentre il processo si sdoppia.
pub unsafe fn hold(on: bool) {
    for g in &mut *&raw mut GROUPS { if on { g.lock.take() } else { g.lock.leave() } }
}

c! {
    fn malloc(n: usize) -> *mut u8 {
        if n > TOP {
            let len = match n.checked_add(16 + 4095) { Some(l) if n < 1 << 46 => l & !4095, _ => { sys::fail(12); return null_mut(); } };
            let p = map(len);
            if p.is_null() { sys::fail(12); return p; }
            *p.cast() = Head { kind: BIG, mark: MARK ^ BIG, n: len };
            return p.add(16);
        }
        let (c, k) = (class(n), me().tid as usize & 7);
        let g = &mut GROUPS[k];
        g.lock.take();
        let mut p = g.free[c];
        if !p.is_null() {
            g.free[c] = *p.cast();
        } else {
            let len = size(c) + 16;
            if g.left < len {
                let a = map(ARENA);
                if a.is_null() { g.lock.leave(); sys::fail(12); return a; }
                (g.at, g.left) = (a, ARENA);
            }
            p = g.at.add(16);
            (g.at, g.left) = (g.at.add(len), g.left - len);
        }
        g.lock.leave();
        let kind = (k << 8 | c) as u32;
        *head(p) = Head { kind, mark: MARK ^ kind, n: 0 };
        p
    }
    fn free(p: *mut u8) {
        if p.is_null() { return; }
        let h = &mut *head(p);
        if h.mark != MARK ^ h.kind { say!("free: pezzo di memoria non valido ({:p})\n", p); #[cfg(feature = "spia")] crate::dyld::trace(p); sys::abort(); }
        if h.kind == SKEW { return free(h.n as *mut u8); }
        if h.kind == BIG { raw!(11, h as *mut Head, h.n); return; }
        h.mark = 0;
        // In ascolto niente si riusa: chi tocca una cosa già buttata si ferma lì, e si vede chi è.
        #[cfg(feature = "spia")] { core::ptr::write_bytes(p.add(8), 0x5A, size(h.kind as usize & 127) - 8); *p.cast::<usize>() ^= 0x5A << 56; return; }
        let g = &mut GROUPS[(h.kind >> 8) as usize & 7];
        g.lock.take();
        let f = &mut g.free[h.kind as usize & 127];
        *p.cast() = *f;
        *f = p;
        g.lock.leave();
    }
    fn malloc_size(p: *const u8) -> usize {
        if p.is_null() { return 0; }
        let h = &*head(p as *mut u8);
        if h.mark != MARK ^ h.kind { 0 } else if h.kind == SKEW { malloc_size(h.n as *const u8) - (p as usize - h.n) } else if h.kind == BIG { h.n - 16 } else { size(h.kind as usize & 127) }
    }
    fn realloc(p: *mut u8, n: usize) -> *mut u8 {
        if p.is_null() { return malloc(n); }
        let old = malloc_size(p);
        let h = head(p);
        if n <= old && ((*h).kind != BIG && n * 2 > old || n > TOP && n + 4096 > old || old <= 64) { return p; }
        if (*h).kind == BIG && n > TOP && n < 1 << 46 {
            let len = (n + 16 + 4095) & !4095;
            let r = raw!(25, h, (*h).n, len, 1);
            if r < 0 { sys::fail(12); return null_mut(); }
            (*(r as *mut Head)).n = len;
            return (r as *mut u8).add(16);
        }
        let q = malloc(n);
        if !q.is_null() { core::ptr::copy_nonoverlapping(p, q, old.min(n)); free(p); }
        q
    }
    fn reallocf(p: *mut u8, n: usize) -> *mut u8 { let q = realloc(p, n); if q.is_null() { free(p); } q }
    fn calloc(a: usize, b: usize) -> *mut u8 {
        let Some(n) = a.checked_mul(b) else { sys::fail(12); return null_mut() };
        let p = malloc(n);
        // Quelli grandi arrivano già a zero.
        if !p.is_null() && n <= TOP { core::ptr::write_bytes(p, 0, n); }
        p
    }
    fn posix_memalign(out: *mut *mut u8, al: usize, n: usize) -> i32 {
        if !al.is_power_of_two() || al < 8 { return 22; }
        let p = if al <= 16 { malloc(n) } else { malloc(n.saturating_add(al)) };
        if p.is_null() { return 12; }
        let q = ((p as usize + al - 1) & !(al - 1)) as *mut u8;
        if al > 16 && q != p { *head(q) = Head { kind: SKEW, mark: MARK ^ SKEW, n: p as usize }; }
        *out = if al <= 16 { p } else { q };
        0
    }
    fn aligned_alloc(al: usize, n: usize) -> *mut u8 { let mut p = null_mut(); let e = posix_memalign(&mut p, al.max(8), n); if e != 0 { sys::fail(e); } p }
    fn valloc(n: usize) -> *mut u8 { aligned_alloc(mach::page(), n) }
    fn malloc_good_size(n: usize) -> usize { if n > TOP { (n + 16 + 4095 & !4095) - 16 } else { size(class(n)) } }

    // Le «zone» del Mac: una sola, la nostra.
    fn malloc_default_zone() -> *mut usize {
        let z = &mut *&raw mut ZONE;
        if z[2] == 0 {
            // Qualcuno (SQLite) non chiama le funzioni qui sotto ma quelle scritte nella zona.
            z[3..10].copy_from_slice(&[malloc_zone_malloc as *const () as usize, malloc_zone_calloc as *const () as usize, malloc_zone_valloc as *const () as usize, malloc_zone_free as *const () as usize, malloc_zone_realloc as *const () as usize, malloc_destroy_zone as *const () as usize, c"DefaultMallocZone".as_ptr() as usize]);
            (z[13], z[14], z[2]) = (5, malloc_zone_memalign as *const () as usize, zone_size as *const () as usize);
        }
        z.as_mut_ptr()
    }
    fn malloc_zone_valloc(_z: usize, n: usize) -> *mut u8 { aligned_alloc(mach::page(), n) }
    fn malloc_create_zone(_n: usize, _f: u32) -> *mut usize { malloc_default_zone() }
    fn malloc_destroy_zone(_z: usize) {}
    fn malloc_set_zone_name(_z: usize, _n: *const u8) {}
    fn malloc_zone_from_ptr(p: *const u8) -> *mut usize { if malloc_size(p) == 0 { null_mut() } else { malloc_default_zone() } }
    fn malloc_zone_malloc(_z: usize, n: usize) -> *mut u8 { malloc(n) }
    fn malloc_zone_calloc(_z: usize, a: usize, b: usize) -> *mut u8 { calloc(a, b) }
    fn malloc_zone_realloc(_z: usize, p: *mut u8, n: usize) -> *mut u8 { realloc(p, n) }
    fn malloc_zone_memalign(_z: usize, a: usize, n: usize) -> *mut u8 { aligned_alloc(a, n) }
    fn malloc_zone_free(_z: usize, p: *mut u8) { free(p) }
    fn malloc_zone_register(_z: usize) {}
    fn malloc_zone_unregister(_z: usize) {}
    fn malloc_zone_pressure_relief(_z: usize, _n: usize) -> usize { 0 }
}
static mut ZONE: [usize; 32] = [0; 32];
unsafe extern "C" fn zone_size(_z: usize, p: *const u8) -> usize { malloc_size(p) }

struct Heap;
// SAFETY: `malloc` dà pezzi allineati a 16; per di più c'è `posix_memalign`.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() > 16 { aligned_alloc(l.align(), l.size()) } else { malloc(l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
        free(p)
    }
    unsafe fn realloc(&self, p: *mut u8, _: Layout, n: usize) -> *mut u8 {
        realloc(p, n)
    }
}
#[global_allocator]
static HEAP: Heap = Heap;
