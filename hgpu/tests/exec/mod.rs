//! Programmi compilati e resi eseguibili su Linux: per le prove di qui e di chi usa la lingua.
#![allow(dead_code)]
use haiku_gpu::jit::{Casa, Level, Native};
use haiku_gpu::{cpu, Code, Error};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

/// Codice in memoria eseguibile.
pub struct Exec(pub Native, pub *mut u8);

unsafe extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn mprotect(at: *mut u8, len: usize, prot: i32) -> i32;
    fn munmap(at: *mut u8, len: usize) -> i32;
}

fn pagine(code: &[u8]) -> *mut u8 {
    // SAFETY: pagine nuove e nostre, scritte prima di renderle eseguibili.
    unsafe {
        let at = mmap(std::ptr::null_mut(), code.len(), 3, 0x22, -1, 0);
        assert!(at as isize != -1);
        at.copy_from(code.as_ptr(), code.len());
        assert_eq!(mprotect(at, code.len(), 5), 0);
        at
    }
}

/// Una casa per i programmi, con quattro core: tiene il conto di chi ci abita, posto e lunghezza.
pub struct Quattro(pub Mutex<Vec<(usize, usize)>>);

// SAFETY: `pagine` non si scrivono più, e restano fino a `uncode`.
unsafe impl Casa for Quattro {
    fn code(&self, code: &[u8]) -> Option<*const u8> {
        let at = pagine(code);
        self.0.lock().unwrap().push((at as usize, code.len()));
        Some(at)
    }
    fn uncode(&self, at: *const u8) {
        let mut v = self.0.lock().unwrap();
        let k = v.iter().position(|p| p.0 == at as usize).unwrap();
        // SAFETY: le pagine di `code`.
        unsafe { munmap(at as *mut u8, v.remove(k).1) };
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let i = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| while let Some(k) = Some(i.fetch_add(1, Relaxed)).filter(|k| *k < n) { f(k) });
            }
        });
    }
}

impl Exec {
    pub fn new(p: Code<'_>, level: Level) -> Self {
        let n = Native::new(p, level).unwrap();
        let at = pagine(&n.code);
        Exec(n, at)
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
    // Dove una lettura sparsa non conviene funziona lo stesso.
    [Level::Sse2, Level::Sse41, Level::Avx2, Level::Gather].into_iter().filter(|l| *l <= Level::here() || Level::here() == Level::Avx2)
}
