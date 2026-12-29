//! La traduzione contro `step`: pezzetti di programma a caso, che finiscono con `svc`.
use super::*;
use a64::{jit, Cpu, Stop};
use std::collections::BTreeMap;

const TEXT: u64 = 0x10_2000_0000;

/// Chi scrive o legge i segni, e chi salta (avanti, dentro il pezzetto): messi insieme apposta.
fn near(d: &mut Dice, left: u64) -> u32 {
    let r = d.roll();
    let i = (r >> 32) as u32;
    let to = 1 + (r >> 8) as u32 % left as u32;
    match r % 16 {
        0..=2 => 0x5400_0000 | i & 15 | to << 5,
        3 => 0x3400_0000 | i & 0x8100_001F | to << 5,
        4 => 0x3600_0000 | i & 0x81F8_001F | to << 5,
        5 | 6 => 0x1A80_0000 | i & 0xC01F_F7FF,
        7 => 0x3A40_0000 | i & 0xC01F_FBEF,
        8 => 0x1A00_0000 | i & 0xE01F_03FF,
        9 => 0x1E20_0C00 | i & 0x005F_F3FF,
        10 => 0x1E20_2000 | i & 0x005F_03F8,
        11 => 0x3100_0000 | i & 0xC07F_FFFF,
        12 | 13 => 0x2B00_0000 | i & 0xC01F_03FF,
        14 => 0x6A00_0000 | i & 0x803F_03FF,
        _ => 0x1400_0000 | to,
    }
}

unsafe fn end(c: *mut Cpu, s: Stop) {
    let c = &mut *c;
    assert!(s == Stop::Svc(0), "{s:?} a {:x}", c.pc);
    c.hold.0 = 0;
    c.pc = jit::EXIT;
}
unsafe fn out(c: *mut Cpu) -> *const usize { let c = &*c; panic!("salto a {:x}", c.pc) }
extern "C" fn trouble(n: i32, i: *const libc::siginfo_t, c: *const libc::ucontext_t) {
    unsafe { eprintln!("segnale {n} a {:x} su {:x}, prova {}", (*c).uc_mcontext.gregs[16], (*i).si_addr() as u64, { NOW }); libc::_exit(1) }
}
static mut NOW: usize = 0;

pub fn main(many: u64, seed: u64) {
    let mut d = Dice(seed);
    std::panic::set_hook(Box::new(|_| {}));
    let mut tests: Vec<(usize, State, u64)> = Vec::new();
    let mut text: Vec<u32> = Vec::new();
    while (tests.len() as u64) < many {
        let from = text.len();
        let keep = d.0;
        let (i, s) = setup(&mut d);
        let known = |i: u32| {
            if i >> 27 & 7 == 7 && i >> 25 & 5 == 4 && i >> 21 & 1 != 0 && i >> 10 & 3 == 2 && i >> 5 & 31 == i >> 16 & 31 { return false; }
            // Vero se `step` la conosce: le altre fermano il pezzetto.
            let mut c = Cpu::new(|| 0);
            (c.x, c.v, c.pc) = (s.x, s.v, TEXT);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { a64::step(&mut c, i) })).is_ok_and(|r| r.is_ok())
        };
        if !known(i) { continue; }
        if d.of(2) == 0 || i >> 25 & 5 == 4 { text.push(i); } else {
            let n = 2 + d.of(6);
            text.push(i);
            for k in 1..n {
                let i = loop { let i = if d.of(3) != 0 { near(&mut d, n - k) } else { pick(&mut d) }; if i >> 25 & 5 == 4 { continue; } if i >> 26 & 7 == 5 || known(i) { break i; } };
                text.push(i);
            }
        }
        text.push(0xD400_0001);
        tests.push((from, s, keep));
    }
    unsafe {
        let len = text.len() * 4 + 4095 & !4095;
        assert!(libc::mmap(TEXT as *mut _, len, 3, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED, -1, 0) as u64 == TEXT);
        std::ptr::copy_nonoverlapping(text.as_ptr(), TEXT as *mut u32, text.len());
        jit::add(TEXT, len as u64);
        let alt = libc::stack_t { ss_sp: Box::leak(vec![0u8; 65536].into_boxed_slice()).as_mut_ptr() as *mut _, ss_flags: 0, ss_size: 65536 };
        libc::sigaltstack(&alt, std::ptr::null_mut());
        let mut a: libc::sigaction = std::mem::zeroed();
        a.sa_sigaction = trouble as *const () as usize;
        a.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        for s in [libc::SIGILL, libc::SIGSEGV, libc::SIGBUS, libc::SIGTRAP, libc::SIGFPE] { libc::sigaction(s, &a, std::ptr::null_mut()); }
    }
    let mut bad: BTreeMap<String, (u32, String)> = BTreeMap::new();
    let mut fine = 0;
    for (k, &(from, s, keep)) in tests.iter().enumerate() {
        unsafe { NOW = from; }
        let code = &text[from..from + 1 + text[from..].iter().position(|&i| i == 0xD400_0001).unwrap()];
        let memory = code[0] >> 25 & 5 == 4;
        let fill = || { let mut d = Dice(keep); let (_, _) = setup(&mut d); };
        let mut c = Cpu::new(|| 0);
        (c.x, c.v, c.pc) = (s.x, s.v, TEXT + 4 * from as u64);
        c.set_nzcv((s.nzcv >> 28) as u32);
        (c.trouble, c.call) = (end, out);
        let mut j = c.clone();
        if memory { fill(); }
        let mut path = String::new();
        loop {
            let i = unsafe { *(c.pc as *const u32) };
            if i == 0xD400_0001 { break; }
            path += &format!(" {i:08x}");
            unsafe { a64::step(&mut c, i).unwrap(); }
        }
        let m = if memory { sum(code[0]) } else { 0 };
        if memory { fill(); }
        unsafe { jit::enter(&mut j); }
        let mut w = String::new();
        for k in 0..32 { if c.x[k] != j.x[k] { w += &format!(" x{k}: jit {:x} step {:x}", j.x[k], c.x[k]); } if c.v[k] != j.v[k] { w += &format!(" v{k}: jit {:032x} step {:032x}", j.v[k], c.v[k]); } }
        if c.nzcv() != j.nzcv() { w += &format!(" segni: jit {:x} step {:x}", j.nzcv(), c.nzcv()); }
        if memory && sum(code[0]) != m { w += " memoria"; }
        if w.is_empty() { fine += 1; continue; }
        let i = code[0];
        let key = if code.len() == 2 { format!("sola {:08x}", i & 0xFFE0_FC00) } else { "pezzetto".into() };
        let e = bad.entry(key).or_insert_with(|| {
            let all: String = code.iter().map(|i| format!(" {i:08x}")).collect();
            (0, format!("{all}\n   fatte:{path}\n   {w}\n   da: segni {:x} xn {:x} xm {:x} vn {:032x} vm {:032x} vd {:032x} (prova {k})", s.nzcv >> 28, s.x[(i >> 5 & 31) as usize], s.x[(i >> 16 & 31) as usize], s.v[(i >> 5 & 31) as usize], s.v[(i >> 16 & 31) as usize], s.v[(i & 31) as usize]))
        });
        e.0 += 1;
    }
    println!("{fine} uguali, {} forme diverse", bad.len());
    for (k, (n, t)) in &bad { println!("{k} x{n}:{t}"); }
}
