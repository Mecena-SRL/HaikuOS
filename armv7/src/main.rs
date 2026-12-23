//! Kernel ARMv7 a 32 bit di HaikuOS: QEMU virt (Cortex-A15 e A7) e Nexus 7 2013 (feature `flo`,
//! docs/nexus7.md). Monolite e sandbox sono quelli comuni (`mk`).
#![no_std]
#![no_main]

extern crate alloc;

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU32, Ordering};

macro_rules! say {
    ($($a:tt)*) => { crate::text::say(format_args!($($a)*)) };
}
macro_rules! report {
    ($ok:expr, $($a:tt)*) => { crate::text::report($ok, format_args!($($a)*)) };
}

mod board;
#[cfg(feature = "flo")]
#[path = "../../x86/kernel/src/fwbox.rs"]
mod fwbox;
#[cfg(feature = "flo")]
mod gpu;
mod mem;
mod mmu;
mod text;

// Avvio: solo il core 0, stack, VFP/NEON acceso, .bss a zero, vettori, poi Rust.
global_asm!(
    ".section .text.boot",
    ".arm",
    ".global _start",
    "_start:",
    "mrc p15, 0, r0, c0, c0, 5", // MPIDR: i core secondari aspettano
    "ands r0, r0, #3",
    "bne 2f",
    "cps #0x1B",                 // modo Undefined: stack proprio
    "ldr sp, =__und_top",
    "cps #0x13",                 // modo Supervisor
    "ldr sp, =__stack_top",
    "mrc p15, 0, r0, c1, c0, 2", // CPACR: cp10 e cp11 (VFP/NEON) pieni
    "orr r0, r0, #(0xF << 20)",
    "mcr p15, 0, r0, c1, c0, 2",
    "isb",
    "mov r0, #0x40000000",       // FPEXC.EN
    "vmsr fpexc, r0",
    "ldr r0, =vectors",          // VBAR
    "mcr p15, 0, r0, c12, c0, 0",
    // Fuori dalla cache ciò che chi avvia avesse lasciato qui: tornerebbe quando la cache si accende.
    "ldr r0, =__bss_start",
    "ldr r1, =__stack_top",
    "3: mcr p15, 0, r0, c7, c14, 1",
    "add r0, r0, #64",
    "cmp r0, r1",
    "blo 3b",
    "dsb",
    "ldr r0, =__bss_start",
    "ldr r1, =__bss_end",
    "mov r2, #0",
    "1: cmp r0, r1",
    "strlo r2, [r0], #4",
    "blo 1b",
    "bl kmain",
    "2: wfe",
    "b 2b",
    // Vettori. L'istruzione non definita della prova si salta. Gli altri errori si dicono e fermano tutto,
    // tranne quello di un accesso già passato, che arriva in ritardo.
    ".balign 32",
    "vectors:",
    "b .",          // reset
    "b und_entry",  // istruzione non definita
    "b svc_entry",  // svc
    "b pabt_entry", // prefetch abort
    "b dabt_entry", // data abort
    "b .",
    "b .",          // irq
    "b .",          // fiq
    "und_entry:",
    "push {{r0-r3, r12, lr}}",
    "sub r0, lr, #4",
    "bl undef_handler",
    "pop {{r0-r3, r12, lr}}",
    "movs pc, lr",
    "svc_entry: mov r0, #0",
    "b 4f",
    "pabt_entry: mov r0, #1",
    "4: mov r1, lr",
    "cps #0x13",
    "b fault",
    "dabt_entry:",
    "sub lr, lr, #8",       // l'istruzione che non è riuscita
    "srsdb sp!, #0x13",     // sullo stack del modo Supervisor, l'unico
    "cps #0x13",
    "push {{r0-r3, r12, lr}}",
    "vpush {{d0-d7}}",
    "ldr r0, [sp, #88]",
    "bl abort_handler",
    "vpop {{d0-d7}}",
    "pop {{r0-r3, r12, lr}}",
    "rfeia sp!",
);

/// Istruzioni non definite incontrate: la prima è la prova.
static UNDEF: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
extern "C" fn undef_handler(pc: u32) {
    // load+store, non fetch_add: prima della MMU ldrex/strex su memoria non in cache non è garantito.
    let n = UNDEF.load(Ordering::Relaxed);
    UNDEF.store(n + 1, Ordering::Relaxed);
    if n > 0 {
        report!(false, "istruzione non definita a {pc:#x}");
        halt()
    }
}

#[no_mangle]
extern "C" fn fault(kind: u32, lr: u32) -> ! {
    report!(false, "{} prima di {lr:#x}", ["svc inatteso", "codice non leggibile"][kind as usize & 1]);
    halt()
}

#[no_mangle]
extern "C" fn abort_handler(pc: u32) {
    let (why, at): (u32, u32);
    unsafe {
        asm!("mrc p15, 0, {}, c5, c0, 0", out(reg) why); // DFSR
        asm!("mrc p15, 0, {}, c6, c0, 0", out(reg) at); // DFAR
    }
    // Errore di un accesso già passato: l'indirizzo non si sa, e il lavoro può proseguire.
    if why >> 6 & 16 | why & 15 == 22 {
        return report!(false, "un accesso di prima di {pc:#x} non riuscito ({why:#x})");
    }
    report!(false, "accesso a {at:#x} non riuscito, da {pc:#x} ({why:#x})");
    halt()
}

fn halt() -> ! {
    loop {
        unsafe { asm!("wfi") };
    }
}

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    board::init();
    // Lo schermo si cerca prima della MMU: la sua zona resta fuori dalla cache.
    let fb = board::screen();
    text::init(fb);
    say!("HaikuOS 0.1 - kernel ARMv7 (32 bit) avviato su {}", board::NAME);
    if let Some(f) = fb {
        say!("schermo dal bootloader: {}x{}, {} byte a punto, {} a riga, da {:#x}", f.w, f.h, f.bpp, f.stride, f.base);
    }
    unsafe { asm!("cpsie a", ".arm", "udf #0") }; // da qui si vedono anche gli errori in ritardo
    report!(UNDEF.load(Ordering::Relaxed) == 1, "vettori: istruzione non definita gestita e ripresa");
    let t = board::now_us();
    let ticks = (0..1_000_000).any(|_| board::now_us() > t);
    report!(ticks, "orologio: {}", if ticks { "va avanti" } else { "fermo" });
    let pool = board::pool(fb);
    mmu::init(&[fb.map_or((0, 0), |f| (f.base, f.stride * f.h)), pool]);
    report!(true, "MMU attiva (sezioni da 1 MB, in cache solo il kernel)");
    mem::init();
    let v = alloc::vec![7u8; 4096];
    report!(v.iter().all(|&b| b == 7), "heap: byte liberi {}", mem::free());
    drop(v);
    report!(haiku_mk::selftest::run().ok(), "canale mk: code condivise, guasti, watchdog");
    // Monolite: un core e 128 MB (la RAM vera, dal device tree o dagli ATAG: passo successivo).
    let total = haiku_mk::ledger::Res { cpu_threads: 1, gpu_pct: 100, ram_kb: 128 << 10, vram_kb: 0 };
    report!(haiku_mk::ledger::selftest(total), "monolite: quote, riserva 10%, revoca");
    report!(haiku_mk::sandbox::selftest(), "sandbox app: minimo, crescita, riserva, revoca");
    report!(true, "ARMv7 pronto");
    // Senza orologio chi accende la GPU aspetterebbe per sempre.
    #[cfg(feature = "flo")]
    if ticks {
        gpu::start(fb, pool);
    }
    halt()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    report!(false, "[PANIC] {info}");
    halt()
}
