//! `./prova.sh [quante] [seme]`: per ogni prova un'istruzione e uno stato a caso. Il programma compilato per Arm la esegue
//! davvero (su `qemu-aarch64`) e scrive com'è finita; quello Intel la fa con `a64` e confronta registri, segni e memoria.
//! `confronto jit QUANTE SEME`: la traduzione contro `step`. `confronto gira PROGRAMMA`: un programma Linux intero.
#[cfg(target_arch = "x86_64")]
mod gira;
#[cfg(target_arch = "x86_64")]
mod jit;

/// Dove stanno i dati di prova, allo stesso indirizzo da tutte e due le parti.
const AREA: u64 = 0x10_0000_0000;
const HALF: u64 = 1200;

struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    fn of(&mut self, n: u64) -> u64 { self.roll() % n }
    /// Numeri che fanno sbagliare: bordi, zeri, infiniti, NaN, oppure a caso.
    fn odd(&mut self) -> u64 {
        const D: [u64; 14] = [0, 1 << 63, 0x3FF0 << 48, 0x7FF0 << 48, 0xFFF0 << 48, 0x7FF8 << 48, 0x7FF0_0000_0000_0001, 1, 0x4330 << 48, 0xC1E0_0000_0010_0000, 0x3FE0 << 48, 0xBFF8 << 48, 0x43E0 << 48, 0x0010 << 48];
        const S: [u32; 14] = [0, 1 << 31, 0x3F80_0000, 0x7F80_0000, 0xFF80_0000, 0x7FC0_0000, 0x7F80_0001, 1, 0x4B00_0000, 0xCF00_0000, 0x3F00_0000, 0xBFC0_0000, 0x5F00_0000, 0x0080_0000];
        const H: [u16; 14] = [0, 1 << 15, 0x3C00, 0x7C00, 0xFC00, 0x7E00, 0x7C01, 1, 0x6400, 0xF800, 0x3800, 0xBE00, 0x7BFF, 0x0400];
        let r = self.roll();
        let k = |s: u32| (r >> s) as usize % 14;
        match r >> 60 {
            0..=2 => self.roll(),
            3 => D[k(0)],
            4 => (self.of(4096) as f64 / 16.0 - 100.0).to_bits(),
            5 => S[k(0)] as u64 | (S[k(8)] as u64) << 32,
            6 => { let mut f = || (self.of(4096) as f32 / 16.0 - 100.0).to_bits() as u64; f() | f() << 32 }
            7 | 8 => (0..4).fold(0, |v, j| v | (H[k(8 * j)] as u64) << (16 * j)),
            9 => self.of(300),
            10 => (self.of(300) as i64 - 150) as u64,
            11 => [0x7F, 0x80, 0x7FFF, 0x8000, 0x7FFF_FFFF, 0x8000_0000, i64::MAX as u64, 1 << 63, !0][k(0) % 9],
            12 => 0x7F80_FF01_0080_7FFF_u64.rotate_left(8 * (r as u32 & 7)),
            13 => { let x = self.of(1 << 24) as f32; ((x * 1e-4).to_bits() as u64) << 32 | (x * 1e3).to_bits() as u64 }
            14 => (self.roll() as i64 as f64 * 1e-3).to_bits(),
            _ => { let mut h = || self.of(0x7C00) | self.of(2) << 15; h() | h() << 16 | h() << 32 | h() << 48 }
        }
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Debug)]
struct State { v: [u128; 32], x: [u64; 32], nzcv: u64, how: u64, area: u64, home: [u64; 13] }

/// Gruppi di istruzioni che a caso non escono quasi mai: i bit fissi e quelli liberi.
const RARE: [(u32, u32); 34] = [
    // Le tre righe di chi lavora su immagini e suoni.
    (0x0C00_0000, 0x40DF_FFFF), (0x0D00_0000, 0x40FF_FFFF), (0x0F00_0400, 0x607F_FBFF), (0x0F00_0000, 0x60FF_FBFF), (0x0E00_0800, 0x40DF_73FF),
    (0x0E20_0400, 0x60DF_FBFF), (0x0E20_0000, 0x60DF_F3FF), (0x0E20_4400, 0x60DF_1BFF),
    (0x4E28_4800, 0x3000 | 0x3FF), (0x5E28_0800, 0x3000 | 0x3FF), (0x5E00_0000, 0x7000 | 0x1F_03FF), (0xCE60_8000, 0xC00 | 0x1F_03FF), (0xCEC0_8000, 0x3FF),
    (0xCE00_0000, 0x3F_7FFF), (0xCE80_0000, 0x1F_FFFF), (0x9AC0_4000, 0x8000_0000 | 0x1F_1FFF), (0x5AC0_0000, 0x8000_1FFF), (0x1E20_0000, 0x80DF_03FF | 0x1F_0000),
    (0x1E20_4000, 0xDF_83FF), (0x1E20_2000, 0xDF_03F8), (0x0E20_0800, 0x60C1_F3FF), (0x0E30_0800, 0x60C1_F3FF), (0x5E20_0800, 0x20C1_F3FF),
    (0x5E30_0800, 0x20C1_F3FF), (0x0E78_0800, 0x6081_F3FF), (0x5E78_0800, 0x2081_F3FF), (0x0E40_0400, 0x609F_3BFF), (0x5E40_0400, 0x209F_3BFF),
    (0x0E00_8400, 0x60DF_7BFF), (0x0F00_0400, 0x6007_FBFF), (0x0E20_C400, 0x60DF_3BFF), (0x5E20_C400, 0x20DF_3BFF), (0xD53B_4200, 0x1F), (0xBA40_0000, 0x401F_FBFF),
];
fn pick(d: &mut Dice) -> u32 {
    loop {
        let r = d.roll();
        let i = (r >> 32) as u32;
        let i = match r % 16 {
            0 => i & !(0xF << 25) | (8 | (i >> 28 & 1)) << 25,
            1 | 2 => i & !(7 << 25) | 5 << 25,
            3..=5 => i & !(5 << 25) | 4 << 25,
            6..=10 => i & !(7 << 25) | 7 << 25,
            _ => { let (a, b) = RARE[(r >> 8) as usize % RARE.len()]; a | i & b }
        };
        let op = i >> 25 & 15;
        if op & 5 == 4 {
            // Letterali, etichette di memoria, firme.
            if i >> 27 & 7 == 3 && i >> 24 & 3 == 0 || i >> 24 == 0xD9 || i >> 24 & 0x3B == 0x19 && i & 0x20_0C00 != 0 { continue; }
            // `prfm`, `ldraa`, `ld64b`.
            if i >> 30 == 3 && i >> 26 & 1 == 0 && (i >> 27 & 7 == 7 && (i >> 22 & 3 == 2 || i & 0x20_0400 == 0x20_0400)) { continue; }
            // Due caricamenti nello stesso registro: Arm non dice chi vince.
            if i >> 27 & 7 == 5 && i >> 22 & 1 != 0 && i & 31 == i >> 10 & 31 { continue; }
            // Spostamento vicino.
            let i = if i >> 27 & 7 == 7 && i >> 24 & 3 == 1 { i & !(0xFF << 14) } else { i };
            return i;
        }
        // Firme sui puntatori (spente per i programmi `arm64`).
        if i & 0x7FFF_0000 == 0x5AC1_0000 || i & 0xFFE0_FC00 == 0x9AC0_3000 { continue; }
        // Mezzi numeri, un registro: qemu si ferma sulle forme che non esistono.
        if i & 0x8F7E_0C00 == 0x0E78_0800 {
            let (k, a, u, one) = (i >> 12 & 31, i >> 23 & 1, i >> 29 & 1, i >> 28 & 1 != 0);
            if !match (k, a, u) { (12 | 13, 1, _) | (14, 1, 0) | (26..=29, 0, _) | (26 | 27 | 29, 1, _) => true, (15, 1, _) | (24 | 25, 0, _) | (24, 1, 0) | (25, 1, _) | (31, 1, 1) => !one, (31, 1, 0) => one, _ => false } { continue; }
        }
        if op & 14 == 10 && i & !31 != 0xD53B_4200 { continue; }
        return i;
    }
}
fn setup(d: &mut Dice) -> (u32, State) {
    let i = pick(d);
    let mut s = State { v: [0; 32], x: [0; 32], nzcv: d.of(16) << 28, how: 0, area: 0, home: [0; 13] };
    for x in &mut s.x { *x = d.odd(); }
    for v in &mut s.v { *v = d.odd() as u128 | (d.odd() as u128) << 64; }
    s.x[31] &= !15;
    if i >> 25 & 5 == 4 {
        let (n, m) = (i >> 5 & 31, i >> 16 & 31);
        let loose = i >> 27 & 7 == 7 && !(i >> 21 & 1 != 0 && i >> 10 & 3 == 0 && i >> 24 & 3 == 0) && n != 31;
        if m != 31 { s.x[m as usize] = d.of(64); }
        s.x[n as usize] = AREA + 4096 + if loose { d.of(16) } else { 0 };
    }
    // SAFETY: la zona l'ha mappata `main`.
    let a = unsafe { std::slice::from_raw_parts_mut((AREA + 4096 - HALF) as *mut u64, HALF as usize / 4) };
    if i >> 25 & 5 == 4 { a.iter_mut().for_each(|w| *w = d.odd()); }
    (i, s)
}
fn sum(i: u32) -> u64 {
    if i >> 25 & 5 != 4 { return 0; }
    let a = unsafe { std::slice::from_raw_parts((AREA + 4096 - HALF) as *const u64, HALF as usize / 4) };
    a.iter().fold(0xCBF2_9CE4_8422_2325, |h, w| (h ^ w).wrapping_mul(0x1_0000_0001_B3).rotate_left(23))
}
fn area() { unsafe { assert!(libc::mmap(AREA as *mut _, 8192, 3, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED, -1, 0) as u64 == AREA) } }

#[cfg(target_arch = "aarch64")]
mod arm {
    use super::*;
    use std::io::{BufWriter, Write};
    // `run(stato)`: mette lo stato nei registri, esegue `slot`, e lo riprende. `tpidr_el0` tiene x30 mentre si esce.
    std::arch::global_asm!(r#"
        .text
        .p2align 12
        .global run, slot, out
    run:
        adrp x9, here
        str x0, [x9, :lo12:here]
        add x1, x0, #792
        stp x19, x20, [x1]
        stp x21, x22, [x1, #16]
        stp x23, x24, [x1, #32]
        stp x25, x26, [x1, #48]
        stp x27, x28, [x1, #64]
        stp x29, x30, [x1, #80]
        mov x2, sp
        str x2, [x1, #96]
        ldp q0, q1, [x0]
        ldp q2, q3, [x0, #32]
        ldp q4, q5, [x0, #64]
        ldp q6, q7, [x0, #96]
        ldp q8, q9, [x0, #128]
        ldp q10, q11, [x0, #160]
        ldp q12, q13, [x0, #192]
        ldp q14, q15, [x0, #224]
        ldp q16, q17, [x0, #256]
        ldp q18, q19, [x0, #288]
        ldp q20, q21, [x0, #320]
        ldp q22, q23, [x0, #352]
        ldp q24, q25, [x0, #384]
        ldp q26, q27, [x0, #416]
        ldp q28, q29, [x0, #448]
        ldp q30, q31, [x0, #480]
        ldr x1, [x0, #768]
        msr nzcv, x1
        add x30, x0, #512
        ldr x1, [x30, #248]
        mov sp, x1
        ldp x0, x1, [x30]
        ldp x2, x3, [x30, #16]
        ldp x4, x5, [x30, #32]
        ldp x6, x7, [x30, #48]
        ldp x8, x9, [x30, #64]
        ldp x10, x11, [x30, #80]
        ldp x12, x13, [x30, #96]
        ldp x14, x15, [x30, #112]
        ldp x16, x17, [x30, #128]
        ldp x18, x19, [x30, #144]
        ldp x20, x21, [x30, #160]
        ldp x22, x23, [x30, #176]
        ldp x24, x25, [x30, #192]
        ldp x26, x27, [x30, #208]
        ldp x28, x29, [x30, #224]
        ldr x30, [x30, #240]
        clrex
        b slot
    out:
        msr tpidr_el0, x30
        adrp x30, here
        ldr x30, [x30, :lo12:here]
        stp q0, q1, [x30]
        stp q2, q3, [x30, #32]
        stp q4, q5, [x30, #64]
        stp q6, q7, [x30, #96]
        stp q8, q9, [x30, #128]
        stp q10, q11, [x30, #160]
        stp q12, q13, [x30, #192]
        stp q14, q15, [x30, #224]
        stp q16, q17, [x30, #256]
        stp q18, q19, [x30, #288]
        stp q20, q21, [x30, #320]
        stp q22, q23, [x30, #352]
        stp q24, q25, [x30, #384]
        stp q26, q27, [x30, #416]
        stp q28, q29, [x30, #448]
        stp q30, q31, [x30, #480]
        add x30, x30, #512
        stp x0, x1, [x30]
        stp x2, x3, [x30, #16]
        stp x4, x5, [x30, #32]
        stp x6, x7, [x30, #48]
        stp x8, x9, [x30, #64]
        stp x10, x11, [x30, #80]
        stp x12, x13, [x30, #96]
        stp x14, x15, [x30, #112]
        stp x16, x17, [x30, #128]
        stp x18, x19, [x30, #144]
        stp x20, x21, [x30, #160]
        stp x22, x23, [x30, #176]
        stp x24, x25, [x30, #192]
        stp x26, x27, [x30, #208]
        stp x28, x29, [x30, #224]
        mrs x0, tpidr_el0
        mov x1, sp
        stp x0, x1, [x30, #240]
        mrs x0, nzcv
        str x0, [x30, #256]
        add x1, x30, #280
        ldp x19, x20, [x1]
        ldp x21, x22, [x1, #16]
        ldp x23, x24, [x1, #32]
        ldp x25, x26, [x1, #48]
        ldp x27, x28, [x1, #64]
        ldp x29, x30, [x1, #80]
        ldr x2, [x1, #96]
        mov sp, x2
        ret
        .p2align 12
    slot:
        nop
        b out
        .p2align 12
        .data
        .p2align 3
    here: .quad 0
        .text
    "#);
    extern "C" { fn run(s: *mut State); static mut slot: u32; fn out(); }
    static mut HOW: u64 = 0;
    extern "C" fn trouble(n: i32, _: usize, c: *mut libc::ucontext_t) { unsafe { HOW = n as u64; (*c).uc_mcontext.pc = out as *const () as u64; } }
    pub fn main(many: u64, seed: u64) {
        unsafe {
            let here = &raw mut slot;
            assert!(libc::mprotect(here as *mut _, 4096, 7) == 0);
            let alt = libc::stack_t { ss_sp: Box::leak(vec![0u8; 65536].into_boxed_slice()).as_mut_ptr() as *mut _, ss_flags: 0, ss_size: 65536 };
            libc::sigaltstack(&alt, std::ptr::null_mut());
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = trouble as *const () as usize;
            a.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
            for s in [libc::SIGILL, libc::SIGSEGV, libc::SIGBUS, libc::SIGTRAP] { libc::sigaction(s, &a, std::ptr::null_mut()); }
            let mut to = BufWriter::with_capacity(1 << 20, std::io::stdout().lock());
            to.write_all(&(here as u64).to_le_bytes()).unwrap();
            let mut d = Dice(seed);
            // Il registro delle variabili del thread torna com'era prima di usare la libreria.
            let tls: u64;
            std::arch::asm!("mrs {}, tpidr_el0", out(reg) tls);
            for _ in 0..many {
                let (i, mut s) = setup(&mut d);
                here.write_volatile(i);
                std::arch::asm!("ic ivau, {}", "dsb ish", "isb", in(reg) here);
                HOW = 0;
                run(&mut s);
                std::arch::asm!("msr tpidr_el0, {}", in(reg) tls);
                s.how = HOW;
                s.area = sum(i);
                to.write_all(&*(&raw const s as *const [u8; 792])).unwrap();
                if many < 20000 { to.flush().unwrap(); }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod intel {
    use super::*;
    use std::io::Read;
    use std::collections::BTreeMap;
    pub fn main(many: u64, seed: u64, arm: &str) {
        let mut from = std::process::Command::new("qemu-aarch64").args(["-cpu", "max,sve=off,sme=off", arm, &many.to_string(), &seed.to_string()]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut r = std::io::BufReader::with_capacity(1 << 20, from.stdout.take().unwrap());
        let mut b = [0u8; 8];
        r.read_exact(&mut b).unwrap();
        let slot = u64::from_le_bytes(b);
        let mut d = Dice(seed);
        // Per ogni forma d'istruzione: quante volte, e un esempio.
        let mut bad: BTreeMap<(&str, u32), (u32, u32, String)> = BTreeMap::new();
        let (mut fine, mut ill) = (0, 0);
        for _ in 0..many {
            let (i, s) = setup(&mut d);
            let mut t = s;
            unsafe { r.read_exact(std::slice::from_raw_parts_mut(&mut t as *mut State as *mut u8, 792)).unwrap_or_else(|_| panic!("qemu si è fermato: {i:08x} o poco dopo")); }
            // Un indirizzo fuori dalla zona di prova: qui ci fermerebbe.
            if t.how == 11 { continue; }
            let mut c = a64::Cpu::new(|| 0);
            (c.x, c.v, c.pc) = (s.x, s.v, slot);
            c.set_nzcv((s.nzcv >> 28) as u32);
            let how = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { a64::step(&mut c, i) }));
            let mut note = |k: &'static str, t: String| { let e = bad.entry((k, i & 0xFFE0_FC00 & if i >> 25 & 7 == 7 { !0 } else { !0xFC00 })).or_insert((0, i, t)); e.0 += 1; };
            let Ok(how) = how else { note("panico", String::new()); continue };
            match (t.how, how) {
                (0, Ok(())) => {
                    let m = sum(i);
                    if c.x != t.x || c.v != t.v || (c.nzcv() as u64) << 28 != t.nzcv || m != t.area {
                        let mut w = String::new();
                        for k in 0..32 { if c.x[k] != t.x[k] { w += &format!(" x{k}: noi {:x} lui {:x}", c.x[k], t.x[k]); } if c.v[k] != t.v[k] { w += &format!(" v{k}: noi {:032x} lui {:032x}", c.v[k], t.v[k]); } }
                        if (c.nzcv() as u64) << 28 != t.nzcv { w += &format!(" segni: noi {:x} lui {:x}", c.nzcv(), t.nzcv >> 28); }
                        if m != t.area { w += " memoria"; }
                        let (n, m, a, dd) = (i >> 5 & 31, i >> 16 & 31, i >> 10 & 31, i & 31);
                        w += &format!("\n     da: n v{n}={:032x} m v{m}={:032x} a v{a}={:032x} d v{dd}={:032x} xn={:x} xm={:x}", s.v[n as usize], s.v[m as usize], s.v[a as usize], s.v[dd as usize], s.x[n as usize], s.x[m as usize]);
                        note("diverso", w);
                    } else { fine += 1; }
                }
                (0, Err(_)) => note("manca", String::new()),
                (4, Err(_)) => ill += 1,
                (4, _) => note("di troppo", String::new()),
                (n, _) => note("segnale", format!("{n}")),
            }
        }
        println!("{fine} uguali, {ill} che nessuno dei due conosce, {} forme diverse", bad.len());
        for ((k, _), (n, i, t)) in &bad { println!("{k} {i:08x} x{n}{t}"); }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    #[cfg(target_arch = "x86_64")]
    if a[1] == "gira" { return gira::main(&a[2..]); }
    if a[1] == "jit" {
        area();
        #[cfg(target_arch = "x86_64")]
        jit::main(a[2].parse().unwrap(), a[3].parse().unwrap());
        return;
    }
    let (many, seed) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    area();
    #[cfg(target_arch = "aarch64")]
    arm::main(many, seed);
    #[cfg(target_arch = "x86_64")]
    intel::main(many, seed, &a[3]);
}
