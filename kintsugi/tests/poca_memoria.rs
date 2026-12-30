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
    drop(p);
    long_passes();
}

/// La memoria di un giro su tutto il pool dipende dalla coda, non da quanti blocchi ci sono: con 40.000 record un
/// elenco intero sarebbe più di 10 MB (e più di 2 GB per ogni TB di disco).
fn long_passes() {
    let d = Shared::new(512 * 256);
    let mut p = Pool::format(vec![Box::new(d)], b"c").unwrap();
    let fs = p.find("root").unwrap();
    p.set_cache(0, 256 << 10);
    p.set_queue(500);
    let mut buf = vec![7u8; 64 * 65536];
    for i in 0..10 {
        let f = p.create(fs, &format!("/g{i}")).unwrap();
        for k in 0..63u64 {
            buf.chunks_mut(65536).enumerate().for_each(|(j, c)| c[..8].copy_from_slice(&(i << 40 | k << 20 | j as u64).to_le_bytes()));
            p.write(fs, f, k * buf.len() as u64, &buf).unwrap();
        }
        p.sync().unwrap();
    }
    let mut blocks = 0;
    let n = peak(|| {
        p.start_pass().unwrap();
        blocks = loop {
            if let Some(r) = p.pass_step(64).unwrap() {
                break r.blocks;
            }
        }
    });
    assert!(blocks > 40_000 && n < 2 << 20, "{blocks} blocchi, {n} byte");
}
