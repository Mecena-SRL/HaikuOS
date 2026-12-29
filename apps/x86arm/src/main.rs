//! Fa girare su ARM64 programmi Linux compilati per x86: il cuscinetto di `cushion` con la macchina in software di `x86lin`,
//! tutto in EL0 (docs/traduttori.md). Per ora i programmi di prova del kernel x86, e l'esito va sul seriale.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::vec::Vec;
use core::arch::asm;
use haiku_cushion::files::{Tree, What};
use haiku_cushion::{Session, World};

/// Gli stessi programmi, e le stesse uscite, di `x86/kernel/src/linux.rs`.
static PROVE: [(&str, &[u8], &str); 4] = [
    ("ciao", include_bytes!("../../bin/linux-ciao-x86_64.elf"), "ciao da Linux\nENOSYS ok\n"),
    ("muro", include_bytes!("../../bin/linux-muro-x86_64.elf"), "kernel irraggiungibile, memoria del padre intatta\n"),
    ("vettori", include_bytes!("../../bin/linux-vettori-x86_64.elf"), "registri vettoriali intatti\n"),
    ("coro", include_bytes!("../../bin/linux-coro-x86_64.elf"), "quattro contano insieme\n"),
];

/// `svc` del kernel: scrive `s` sul seriale.
fn print(s: &[u8]) {
    // SAFETY: il kernel legge solo dalla memoria dell'app.
    unsafe { asm!("svc #0", in("x8") 100u64, inlateout("x0") s.as_ptr() => _, in("x1") s.len()) }
}

fn now() -> u64 {
    let (t, f): (u64, u64);
    // SAFETY: il contatore del tempo, aperto a EL0 dal kernel.
    unsafe { asm!("mrs {}, cntvct_el0", "mrs {}, cntfrq_el0", out(reg) t, out(reg) f) };
    t * 1000 / f
}

fn exit(code: u64) -> ! {
    // SAFETY: non torna.
    unsafe { asm!("svc #0", in("x8") 1u64, in("x0") code, options(noreturn)) }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    print(b"[x86] l'app si e' fermata\n");
    exit(2)
}

const HEAP: usize = 24 << 20;
static mut MEM: [u128; HEAP / 16] = [0; HEAP / 16];
static mut ARENA: haiku_memcore::Arena = haiku_memcore::Arena::new();

struct A;
// SAFETY: l'app ha un thread solo, e `ARENA` è pronta prima di ogni allocazione.
unsafe impl core::alloc::GlobalAlloc for A {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        (*core::ptr::addr_of_mut!(ARENA)).alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: core::alloc::Layout) {
        (*core::ptr::addr_of_mut!(ARENA)).dealloc(p as usize, l.size(), l.align())
    }
}
#[global_allocator]
static ALLOC: A = A;

/// Vero se `name` dà l'uscita attesa e finisce con 0.
fn run(jit: Option<*mut u32>, name: &str, elf: &[u8], want: &str) -> bool {
    let mut files = Tree::default();
    let Ok(cwd) = files.dirs("/x") else { return false };
    if files.put(name, What::File, elf.to_vec(), true).is_err() {
        return false;
    }
    // Manca un orologio leggibile da qui: il tempo avanza a ogni domanda.
    let ticks = core::cell::Cell::new(0u64);
    let mono = || {
        ticks.set(ticks.get() + 1000);
        ticks.get()
    };
    let mut random = || mono().wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut w = World { files: &mut files, mono: &mono, real: 1_700_000_000_000_000_000, random: &mut random, cores: 1, ram_mb: 64, net: None, audio: None };
    let mut m = x86lin::Interp::default();
    if let Some(at) = jit {
        // SAFETY: la finestra è di un programma alla volta, e nessun altro la guarda.
        m.translate_in(x86lin::Window { words: unsafe { core::slice::from_raw_parts_mut(at, 1 << 20) }, seal: exec });
    }
    let path = alloc::format!("/{name}");
    let Ok(mut s) = Session::start(&mut m, &mut w, &path, alloc::vec![path.clone().into_bytes()], Vec::new(), cwd, None) else { return false };
    s.limit(2048);
    for _ in 0..1_000_000 {
        if s.code.is_some() {
            break;
        }
        s.step(&mut m, &mut w, 100_000_000);
    }
    print(&s.term.out);
    print(&s.err);
    let ok = s.code == Some(0) && s.term.out == want.as_bytes();
    s.close(&mut m);
    ok
}

/// Un blocco della finestra del traduttore diventa eseguibile, o torna scrivibile.
fn exec(block: usize, on: bool) {
    // SAFETY: il kernel cambia solo i permessi della finestra.
    unsafe { asm!("svc #0", in("x8") 101u64, inlateout("x0") block => _, in("x1") on as u64) }
}

/// La finestra si scrive, si sigilla e si esegue; poi si riscrive: `mov x0, #n; ret`.
fn window(at: *mut u32) -> bool {
    (41..43).all(|n: u32| {
        exec(0, false);
        // SAFETY: la finestra è scrivibile e solo nostra; dopo il sigillo contiene due istruzioni valide.
        unsafe {
            at.write_volatile(0xD280_0000 | n << 5);
            at.add(1).write_volatile(0xD65F_03C0);
            exec(0, true);
            core::mem::transmute::<*mut u32, extern "C" fn() -> u32>(at)() == n
        }
    })
}

#[no_mangle]
pub extern "C" fn _start(jit: *mut u32) -> ! {
    // SAFETY: prima di ogni allocazione, una volta sola.
    unsafe { (*core::ptr::addr_of_mut!(ARENA)).init(core::ptr::addr_of_mut!(MEM) as usize, HEAP) }
    let mut bad = !window(jit) as u64;
    print(if bad == 0 { b"[x86] ok finestra del traduttore\n" } else { b"[x86] ERRORE finestra del traduttore\n" });
    for (name, elf, want) in PROVE {
        // Prima interpretato, poi tradotto: i tempi si confrontano dal seriale.
        let t = now();
        let slow = run(None, name, elf, want);
        let mid = now();
        let ok = run(Some(jit), name, elf, want) && slow;
        let end = now();
        print(if ok { b"[x86] ok " } else { b"[x86] ERRORE " });
        print(alloc::format!("{name}: interpretato {} ms, tradotto {} ms\n", mid - t, end - mid).as_bytes());
        bad += !ok as u64;
    }
    exit(bad)
}
