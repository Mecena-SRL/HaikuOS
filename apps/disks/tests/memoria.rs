//! Scrivere il sistema in uno slot non deve chiedere memoria quanto il kernel: sulla chiavetta live l'heap è di
//! 160 MB e ce n'è già una copia. Il 29/12/2026 una copia raddoppiata (76 MB) fermava l'installazione.
use haiku_disks::sector::{self, Dev};
use haiku_disks::{install, slots};
use kintsugi::MemDev;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Conta;
static MAX: AtomicUsize = AtomicUsize::new(0);

// SAFETY: passa tutto a `System`, segnando la richiesta più grande.
unsafe impl GlobalAlloc for Conta {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MAX.fetch_max(l.size(), Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        MAX.fetch_max(n, Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Conta = Conta;

#[test]
fn lo_slot_si_scrive_a_pezzi() {
    let d: Dev = sector::share(Box::new(MemDev::new(900 * 256)));
    // Non finisce su un cluster, né su un settore.
    let kernel: Vec<u8> = (0..20_000_001u32).map(|i| (i >> 8) as u8 ^ i as u8).collect();
    let files: [(&str, &[u8]); 2] = [("EFI/BOOT/BOOTX64.EFI", b"efi"), ("boot/kernel.bin", &kernel)];
    MAX.store(0, Relaxed);
    install::install(&d, &files, b"seme", install::Mode::Auto, &Default::default(), 0, &mut |_| {}).unwrap();
    let max = MAX.load(Relaxed);
    assert!(max < 8 << 20, "chiesti {max} byte in una volta");
    assert!(slots::file(&d, b'a', "boot/kernel.bin").as_deref() == Some(&kernel[..]));
}
