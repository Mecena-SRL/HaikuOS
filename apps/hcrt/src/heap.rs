//! La memoria del programma: `HeapAlloc`, e `malloc` che è la stessa. I pezzi piccoli si danno e si riprendono qui, senza fermarsi dal
//! sistema: una lista di liberi per ogni multiplo di 16 byte. I grandi li dà lui (`HaikuAlloc`).
//! Davanti a ogni pezzo, da chiunque venga, 16 byte: il posto che ha, la misura chiesta, e un segno che dipende da dove sta.
use crate::*;
use core::ptr::{copy_nonoverlapping, null_mut, write_bytes};

const SMALL: usize = 1024;
const ARENA: usize = 1 << 18;
const MARK: u64 = 0x6861_696B_7520_6865;
struct Pool {
    free: [*mut u8; SMALL / 16 + 1],
    at: *mut u8,
    left: usize,
    lock: Lock,
}
static mut POOL: Pool = Pool { free: [null_mut(); SMALL / 16 + 1], at: null_mut(), left: 0, lock: Lock::new() };

/// Il posto di `p` e la misura chiesta, se è davvero un pezzo in uso.
unsafe fn size(p: *mut u8) -> Option<(usize, usize)> {
    let [n, m] = p.wrapping_sub(16).cast::<[u64; 2]>().read_unaligned();
    (m == (p as u64 - 16) ^ MARK).then_some((n as u32 as usize, (n >> 32) as usize))
}
unsafe fn mark(p: *mut u8, room: usize, n: usize) {
    *p.sub(16).cast() = [room as u64 | (n as u64) << 32, (p as u64 - 16) ^ MARK];
}

k! {
    fn HeapAlloc(_h: usize, f: u32, n: usize) -> *mut u8 {
        if n > SMALL { return HaikuAlloc(f, n); }
        let c = n.div_ceil(16).max(1);
        let s = &mut *&raw mut POOL;
        s.lock.take();
        let mut p = s.free[c];
        if !p.is_null() {
            s.free[c] = *p.cast();
        } else {
            let need = 16 + 16 * c;
            if s.left < need { (s.at, s.left) = (HaikuAlloc(0, ARENA), ARENA); }
            if s.at.is_null() { s.left = 0; } else { p = s.at.add(16); (s.at, s.left) = (s.at.add(need), s.left - need); }
        }
        s.lock.leave();
        if p.is_null() { return p; }
        mark(p, 16 * c, n);
        if f & 8 != 0 { write_bytes(p, 0, 16 * c); }
        p
    }
    fn HeapFree(_h: usize, _f: u32, p: *mut u8) -> i32 {
        if p.is_null() { return 1; }
        let Some((room, _)) = size(p) else { return 0 };
        if room > SMALL { return HaikuFree(p); }
        let s = &mut *&raw mut POOL;
        *p.sub(8).cast() = 0u64;
        s.lock.take();
        *p.cast() = s.free[room / 16];
        s.free[room / 16] = p;
        s.lock.leave();
        1
    }
    fn HeapSize(_h: usize, _f: u32, p: *mut u8) -> usize { size(p).map_or(usize::MAX, |s| s.1) }
    // `f & 8`: quello che si aggiunge è a zero; `f & 0x10`: solo se può restare dov'è.
    fn HeapReAlloc(h: usize, f: u32, p: *mut u8, n: usize) -> *mut u8 {
        let Some((room, old)) = size(p) else { SetLastError(87); return null_mut() };
        if n <= room {
            mark(p, room, n);
            if f & 8 != 0 && n > old { write_bytes(p.add(old), 0, n - old); }
            return p;
        }
        let q = if f & 0x10 == 0 { HeapAlloc(h, f, n) } else { null_mut() };
        if !q.is_null() { copy_nonoverlapping(p, q, old); HeapFree(h, 0, p); }
        q
    }
}
