//! App di prova per i thread (x86-64): lo stesso calcolo prima da sola e poi con `thread::insieme`, ogni
//! parte con un suo pezzo di heap; poi chiede thread sbagliati, e alla fine tre thread che contano senza
//! fine e che il kernel deve saper chiudere. Il kernel legge gli esiti nella pagina dati
//! (`haiku_mk::userland::Fili`).
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../thread.rs"]
mod thread;

use core::sync::atomic::{AtomicU64, Ordering::*};

const PARTI: usize = 64;

/// Come `haiku_mk::userland::FILI_*`: fase, somma da sola, somma insieme, thread visti (bit), rifiuti
/// giusti, poi i conti dei tre thread senza fine.
#[repr(C)]
struct Out([AtomicU64; 8]);
#[link_section = ".bss.app"]
static OUT: Out = Out([const { AtomicU64::new(0) }; 8]);

/// Somma di splitmix64 su una fetta di numeri, passando da un vettore.
fn parte(i: usize) -> u64 {
    let mut v = alloc::vec![0u64; 64 + i];
    for k in 0..40_000u64 {
        let mut z = ((i as u64) << 32 | k).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let n = v.len();
        v[k as usize % n] = v[k as usize % n].wrapping_add(z ^ (z >> 31));
    }
    v.iter().fold(0, |a, b| a.wrapping_add(*b))
}

/// Conta senza fine nel posto del suo thread.
extern "C" fn senza_fine(t: usize) -> ! {
    loop {
        OUT.0[4 + t.clamp(1, 3)].fetch_add(1, Relaxed);
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    let o = &OUT.0;
    o[1].store((0..PARTI).fold(0u64, |s, i| s.wrapping_add(parte(i))), Relaxed);
    o[0].store(1, Release);
    // Dieci volte: thread che finiscono e ripartono, porta che si chiude e si riapre.
    let mut ok = true;
    for g in 0..10 {
        let s = AtomicU64::new(0);
        let giro = if g == 0 { PARTI } else { 8 };
        thread::insieme(giro, &|i| {
            o[3].fetch_or(1 << thread::chi(), Relaxed);
            s.fetch_add(parte(i), Relaxed);
        });
        if g == 0 {
            o[2].store(s.load(Relaxed), Relaxed);
            o[0].store(2, Release);
        } else {
            ok &= s.load(Relaxed) == (0..giro).fold(0u64, |s, i| s.wrapping_add(parte(i)));
        }
    }
    // Fuori dall'app, e nei dati (non eseguibili).
    ok &= thread::avvia(0).is_none() && thread::avvia(core::ptr::addr_of!(OUT) as u64).is_none();
    // Gli aiuti di prima possono essere ancora in uscita: si riprova finché ne partono tre, il quarto no.
    let mut n = 0;
    while n < 3 {
        n += thread::avvia(senza_fine as *const () as u64).is_some() as u32;
    }
    ok &= thread::avvia(senza_fine as *const () as u64).is_none();
    o[4].store(ok as u64, Relaxed);
    o[0].store(3, Release);
    loop {
        core::hint::spin_loop();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
