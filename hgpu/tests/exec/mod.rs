//! Programmi compilati e resi eseguibili su Linux: per le prove di qui e di chi usa la lingua.
#![allow(dead_code)]
use haiku_gpu::jit::{Level, Native};
use haiku_gpu::{cpu, Code, Error};
use std::sync::atomic::AtomicU32;

/// Codice in memoria eseguibile.
pub struct Exec(pub Native, pub *mut u8);

unsafe extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn mprotect(at: *mut u8, len: usize, prot: i32) -> i32;
    fn munmap(at: *mut u8, len: usize) -> i32;
}

impl Exec {
    pub fn new(p: Code<'_>, level: Level) -> Self {
        let n = Native::new(p, level).unwrap();
        // SAFETY: pagine nuove e nostre, scritte prima di renderle eseguibili.
        unsafe {
            let at = mmap(std::ptr::null_mut(), n.code.len(), 3, 0x22, -1, 0);
            assert!(at as isize != -1);
            at.copy_from(n.code.as_ptr(), n.code.len());
            assert_eq!(mprotect(at, n.code.len(), 5), 0);
            Exec(n, at)
        }
    }
    pub fn run(&self, params: &[u32], bufs: &mut [&mut [u32]], first: u32, threads: u32) -> Result<(), Error> {
        self.range(params, &bufs.iter_mut().map(|b| cpu::atoms(b)).collect::<Vec<_>>(), first, threads)
    }
    pub fn range(&self, params: &[u32], bufs: &[&[AtomicU32]], first: u32, threads: u32) -> Result<(), Error> {
        // SAFETY: il codice di `new`, su un processore che ha il livello scelto.
        unsafe { self.0.range(self.1, params, bufs, first, threads) }
    }
}

impl Drop for Exec {
    fn drop(&mut self) {
        // SAFETY: le pagine di `new`.
        unsafe { munmap(self.1, self.0.code.len()) };
    }
}

/// I livelli che questo processore ha, dal più semplice.
pub fn levels() -> impl Iterator<Item = Level> {
    [(Level::Sse2, true), (Level::Sse41, is_x86_feature_detected!("sse4.1")), (Level::Avx2, is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma"))].into_iter().filter(|l| l.1).map(|l| l.0)
}
