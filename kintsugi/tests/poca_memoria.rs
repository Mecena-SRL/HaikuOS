//! Con poca memoria (`Pool::set_zstd(false)`) si scrive con un appoggio piccolo e si legge ciò che è già scritto con Zstd.
//! Un test solo: la memoria si conta per tutto il processo.

use kintsugi::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
struct Count;
// SAFETY: passa tutto a `System`, contando i byte.
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Count = Count;

/// Byte in più, al massimo, mentre gira `f`.
fn peak(f: impl FnOnce()) -> usize {
    let b = NOW.load(Relaxed);
    PEAK.store(b, Relaxed);
    f();
    PEAK.load(Relaxed) - b
}

#[test]
fn a_small_heap_is_enough() {
    let d = Shared::new(64 * 256);
    let mut p = Pool::format(vec![Box::new(d.clone())], b"c").unwrap();
    let fs = p.find("root").unwrap();
    let text: Vec<u8> = (0..4000).flat_map(|i| format!("riga {i} di un testo che si ripete\n").into_bytes()).take(65536).collect();
    let save = |p: &mut Pool, name: &str| {
        let f = p.create(fs, name).unwrap();
        p.write(fs, f, 0, &text).unwrap();
        peak(|| p.sync().unwrap())
    };
    p.set_zstd(true);
    let zstd = save(&mut p, "a");
    p.set_zstd(false);
    let lz = save(&mut p, "b");
    assert!(zstd > 1 << 20, "{zstd}");
    assert!(lz < 512 << 10, "{lz}");
    drop(p);
    let mut p = Pool::mount(vec![Some(Box::new(d.clone()))], b"m").unwrap();
    for name in ["a", "b"] {
        let f = p.lookup(fs, name).unwrap();
        let mut b = Vec::new();
        let n = peak(|| b = p.read(fs, f, 0, text.len()).unwrap());
        assert_eq!(b, text);
        assert!(n < 1 << 20, "{n}");
    }
}
