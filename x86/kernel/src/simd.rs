//! I programmi della lingua grafica (docs/gpu-api.md) eseguiti dal processore: compilati in istruzioni
//! SSE2, SSE4.1 o AVX2 (`haiku_gpu::jit`), messi in pagine eseguibili in sola lettura
//! (`paging::code`) e divisi a tratti tra i core liberi. Serve a chi non ha una GPU riconosciuta.
//!
//! Solo dal ciclo principale: dentro una chiamata di sistema i registri vettoriali sono ancora
//! dell'app, e in un interrupt sono di chi è stato interrotto.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_gpu::jit::Native;
use haiku_gpu::{Code, Error};

pub struct Prog {
    native: Native,
    at: usize,
    block: u32,
}

impl Prog {
    /// `None` se la CPU non ha SSE o il codice non ci sta.
    pub fn new(code: Code<'_>) -> Option<Prog> {
        let native = Native::new(code, crate::profile::simd()?).ok()?;
        let at = crate::paging::code(&native.code)? as usize;
        Some(Prog { native, at, block: code.block() })
    }

    /// Tutti i fili `0..threads`, a tratti di almeno 4096: sotto conta di più svegliare i core.
    pub fn run(&self, params: &[u32], bufs: &[&[AtomicU32]], threads: u32) -> Result<(), Error> {
        let step = (threads / 64).max(4096).next_multiple_of(self.block);
        let bad = AtomicU32::new(0);
        crate::smp::each(threads.div_ceil(step) as usize, &|i| {
            let first = i as u32 * step;
            // SAFETY: codice di `new`, in pagine che restano; il livello lo ha scelto `profile::simd`.
            match unsafe { self.native.range(self.at as *const u8, params, bufs, first, step.min(threads - first)) } {
                Ok(()) => {}
                Err(Error::Budget) => bad.store(2, Relaxed),
                Err(_) => _ = bad.fetch_max(1, Relaxed),
            }
        });
        match bad.load(Relaxed) {
            0 => Ok(()),
            1 => Err(Error::OutOfBounds),
            _ => Err(Error::Budget),
        }
    }
}
