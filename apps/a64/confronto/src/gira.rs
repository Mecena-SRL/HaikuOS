//! Fa girare un programma Linux per Arm, statico, con la traduzione: serve a provare programmi interi e la velocità.
use a64::{jit, Cpu, Stop};

fn now() -> u64 { let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 }; unsafe { libc::clock_gettime(1, &mut t); } t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64 }
/// Le istruzioni che hanno chiesto più spesso `step`.
#[cfg(feature = "conta")]
fn slow() {
    let mut m = std::collections::BTreeMap::new();
    for (k, n) in jit::SLOW.iter().enumerate() { let n = n.load(std::sync::atomic::Ordering::Relaxed); if n != 0 { *m.entry(k as u32 & if k >> 15 & 7 == 7 { 0x3F_F83F } else { 0x3F_F803 }).or_insert(0u64) += n as u64; } }
    let mut v: Vec<_> = m.into_iter().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.1));
    for (k, n) in v.iter().take(40) { eprintln!("{n:>12} {:08x}", k << 10); }
}
unsafe fn trouble(c: *mut Cpu, s: Stop) {
    let c = &mut *c;
    #[cfg(feature = "conta")]
    if c.x[8] == 94 { slow(); }
    let Stop::Svc(0) = s else { panic!("{s:?} a {:x}: {:08x}", c.pc, *(c.pc as *const u32)) };
    let n = match c.x[8] { 25 => 72, 29 => 16, 56 => 257, 57 => 3, 62 => 8, 63 => 0, 64 => 1, 66 => 20, 73 => 271, 78 => 267, 93 => 60, 94 => 231, 96 => 218, 98 => 202, 99 => 273, 101 => 35, 113 => 228, 123 => 204, 124 => 24, 131 => 234, 160 => 63, 172 => 39, 178 => 186, 214 => 12, 215 => 11, 216 => 25, 222 => 9, 226 => 10, 233 => 28, 278 => 318, 132 | 134 | 135 => -1, n => { eprintln!("chiamata {n}"); -2 } };
    c.x[0] = match n {
        -1 => 0,
        -2 => -38i64 as u64,
        _ => { let r = libc::syscall(n, c.x[0], c.x[1], c.x[2], c.x[3], c.x[4], c.x[5]); if r == -1 { -(*libc::__errno_location() as i64) as u64 } else { r as u64 } }
    };
    c.pc += 4;
}
unsafe fn out(c: *mut Cpu) -> *const usize { let c = &*c; panic!("salto a {:x} da {:x}", c.pc, c.x[30]) }

pub fn main(a: &[String]) {
    let f = std::fs::read(&a[0]).unwrap();
    let q = |at: usize| u64::from_le_bytes(f[at..at + 8].try_into().unwrap());
    let h = |at: usize| u16::from_le_bytes(f[at..at + 2].try_into().unwrap()) as usize;
    let base = if h(16) == 3 { 0x20_0000_0000 } else { 0 };
    let ph = q(32) as usize;
    let mut texts = Vec::new();
    unsafe {
        for k in 0..h(56) {
            let p = ph + k * 56;
            if h(p) != 1 { continue; }
            let (off, at, size, full) = (q(p + 8) as usize, base + q(p + 16), q(p + 32) as usize, q(p + 40));
            let (lo, hi) = (at & !4095, at + full + 4095 & !4095);
            assert!(libc::mmap(lo as *mut _, (hi - lo) as usize, 3, 0x32, -1, 0) as u64 == lo);
            std::ptr::copy_nonoverlapping(f[off..].as_ptr(), at as *mut u8, size);
            if h(p + 4) & 1 != 0 { texts.push((at & !3, (full + 3) & !3)); }
        }
        for (at, len) in texts { jit::add(at, len); }
        let mut c = Cpu::new(now);
        (c.call, c.trouble) = (out, trouble);
        let size = 8 << 20;
        let top = libc::mmap(std::ptr::null_mut(), size, 3, 0x22, -1, 0) as u64 + size as u64;
        let mut sp = top - 4096;
        let mut args = vec![a.len() as u64];
        for s in a { sp -= s.len() as u64 + 1; std::ptr::copy_nonoverlapping(s.as_ptr(), sp as *mut u8, s.len()); args.push(sp); }
        args.extend([0, 0]);
        // Quello che il kernel dice al programma: intestazioni, pagina, ingresso, numeri a caso.
        for (k, v) in [(3, base + q(ph + 16) - q(ph + 8) + ph as u64), (4, 56), (5, h(56) as u64), (6, 4096), (7, 0), (9, base + q(24)), (25, top - 64), (16, 0x1FF), (0, 0)] { args.extend([k, v]); }
        // La prima intestazione può non essere un pezzo caricato: l'indirizzo giusto è quello del pezzo che parte da zero.
        for k in 0..h(56) { let p = ph + k * 56; if h(p) == 1 && q(p + 8) == 0 { let n = a.len() + 3; args[n + 1] = base + q(p + 16) + ph as u64; } }
        sp = (sp & !15) - (args.len() as u64 * 8 + 15 & !15);
        std::ptr::copy_nonoverlapping(args.as_ptr(), sp as *mut u64, args.len());
        (c.pc, c.x[31], c.x[30]) = (base + q(24), sp, jit::EXIT);
        jit::enter(&mut c);
    }
}
