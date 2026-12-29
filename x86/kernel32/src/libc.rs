//! I soli simboli di libc che qualcuno chiede: `getrandom` (cifratura di TLS) usa la chiamata di sistema di Linux,
//! e qui la casualità è quella di `rng`. Il resto è il suo ripiego, mai raggiunto.
#![allow(clippy::missing_safety_doc)]

const SYS_GETRANDOM: i32 = 355;
static mut ERRNO: i32 = 0;

#[no_mangle]
pub unsafe extern "C" fn syscall(n: i32, buf: *mut u8, len: usize, _flags: u32) -> i32 {
    if n != SYS_GETRANDOM {
        return -1;
    }
    if len > 0 {
        for c in core::slice::from_raw_parts_mut(buf, len).chunks_mut(32) {
            c.copy_from_slice(&crate::rng::bytes32()[..c.len()]);
        }
    }
    len as i32
}

#[no_mangle]
pub extern "C" fn __errno_location() -> *mut i32 {
    core::ptr::addr_of_mut!(ERRNO)
}

macro_rules! assente {
    ($($n:ident = $r:expr),*) => { $( #[no_mangle] pub extern "C" fn $n() -> i32 { $r } )* };
}
assente!(open = -1, read = -1, close = -1, poll = -1, pthread_mutex_lock = 0, pthread_mutex_unlock = 0);
