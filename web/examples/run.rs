//! Esegue uno o più file con il motore; `T=1` mostra i tempi, `M=160` dà solo 160 MB in tutto (come il kernel).
use web::js::Interp;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Counted;
static FREE: AtomicUsize = AtomicUsize::new(1 << 40);
static LOW: AtomicUsize = AtomicUsize::new(1 << 40);
// SAFETY: passa tutto a `System`; tiene solo il conto dei byte.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let n = l.size().next_multiple_of(16);
        let left = FREE.load(Relaxed);
        if n > left { return std::ptr::null_mut(); }
        FREE.store(left - n, Relaxed);
        LOW.fetch_min(left - n, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        FREE.fetch_add(l.size().next_multiple_of(16), Relaxed);
        System.dealloc(p, l)
    }
}
#[global_allocator]
static A: Counted = Counted;

fn main() {
    let t = Instant::now();
    let mut it = Interp::new();
    let boot = t.elapsed();
    it.max_steps = 20_000_000_000;
    if let Some(m) = std::env::var("M").ok().and_then(|m| m.parse::<usize>().ok()) {
        FREE.store(m << 20, Relaxed);
        LOW.store(m << 20, Relaxed);
        it.free = &FREE;
        it.max_steps = 400_000_000;
    }
    it.set_clock(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as f64);
    for l in it.log.drain(..) { println!("{l}"); }
    for f in std::env::args().skip(1) {
        let s = if f == "-e" { std::env::var("E").unwrap() } else { std::fs::read_to_string(&f).unwrap() };
        if std::env::var("D").is_ok() {
            fn dump(c: &web::js::vm::Code, d: usize) {
                println!("{:d$}-- {:?} registri {} parametri {}", "", c.name.as_ref().map(|n| n.as_str().to_string()), c.nregs, c.nparams);
                for (i, o) in c.ops.iter().enumerate() { println!("{:d$}{i:4} {o:?}", ""); }
                for f in c.fns.iter().filter_map(|f| f.code.get()) { dump(f, d + 4); }
            }
            if let Ok((c, _)) = it.compile(Interp::source(&s, &f), web::js::parse::Goal::Script, None) { dump(&c, 0); }
            continue;
        }
        let t = Instant::now();
        if f.ends_with(".mjs") {
            let p = it.module_run(&f, Some(&s));
            it.run_jobs();
            loop {
                let w = std::mem::take(&mut it.loader.wants);
                if w.is_empty() { break; }
                for u in w { match std::fs::read_to_string(&u) { Ok(t) => it.module_text(&u, Ok(&t)), Err(e) => it.module_text(&u, Err(&e.to_string())) } }
                it.run_jobs();
            }
            let _ = p;
        } else {
            match it.eval_source(&s) {
                Ok(v) => if std::env::var("V").is_ok() { let s = it.inspect(&v, 0); println!("= {s}") },
                Err(e) => println!("ERR {e}"),
            }
        }
        it.run_timers(100000);
        for l in it.log.drain(..) { println!("{l}"); }
        if std::env::var("T").is_ok() { println!("[{f}: {:?}, passi {}, minimo libero {} MB]", t.elapsed(), it.steps, LOW.load(Relaxed) >> 20); }
    }
    if std::env::var("T").is_ok() { println!("[avvio {boot:?}]"); }
}
