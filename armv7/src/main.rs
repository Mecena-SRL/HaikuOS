//! Kernel ARMv7 a 32 bit di HaikuOS (primo passo): QEMU virt, Cortex-A15, seriale PL011.
//! Obiettivo: Nexus 7 (2013) e telefoni Android vecchi. Monolite e sandbox sono quelli comuni (`mk`).
#![no_std]
#![no_main]

extern crate alloc;

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU32, Ordering};

mod board;
mod heap;
mod mmu;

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
    "ldr r0, =__bss_start",
    "ldr r1, =__bss_end",
    "mov r2, #0",
    "1: cmp r0, r1",
    "strlo r2, [r0], #4",
    "blo 1b",
    "bl kmain",
    "2: wfe",
    "b 2b",
    // Vettori: istruzione non definita ripresa dopo (prova), il resto si ferma con un messaggio.
    ".balign 32",
    "vectors:",
    "b .",          // reset
    "b und_entry",  // istruzione non definita
    "b fault_svc",  // svc
    "b fault_pabt", // prefetch abort
    "b fault_dabt", // data abort
    "b .",
    "b .",          // irq
    "b .",          // fiq
    "und_entry:",
    "push {{r0-r3, r12, lr}}",
    "bl undef_handler",
    "pop {{r0-r3, r12, lr}}",
    "movs pc, lr",
    "fault_svc: mov r0, #0",
    "b fault",
    "fault_pabt: mov r0, #1",
    "b fault",
    "fault_dabt: mov r0, #2",
    "mov r1, lr",
    "b fault",
);

use board::putc;

fn puts(s: &str) {
    s.bytes().for_each(putc);
}

fn put_dec(mut n: u64) {
    let mut b = [0u8; 20];
    let mut i = b.len();
    loop {
        i -= 1;
        b[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    b[i..].iter().copied().for_each(putc);
}

static UNDEF: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
extern "C" fn undef_handler() {
    // load+store, non fetch_add: prima della MMU ldrex/strex su memoria non in cache non è garantito.
    UNDEF.store(UNDEF.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
}

#[no_mangle]
extern "C" fn fault(kind: u32) -> ! {
    puts(["\n[ERRORE] svc inatteso\n", "\n[ERRORE] prefetch abort\n", "\n[ERRORE] data abort\n"][kind as usize % 3]);
    halt()
}

fn halt() -> ! {
    loop {
        unsafe { asm!("wfi") };
    }
}

/// Timer generico (CNTFRQ, CNTPCT) di Cortex-A7/A15. Krait (Nexus 7) usa un timer suo: **da verificare**.
fn freq() -> u32 {
    let f: u32;
    unsafe { asm!("mrc p15, 0, {}, c14, c0, 0", out(reg) f) };
    f
}

/// Righe di prova: sul seriale e, se c'è lo schermo, una barra verde (ok) o rossa (errore).
struct Report {
    fb: Option<board::Fb>,
    n: usize,
}

impl Report {
    fn line(&mut self, ok: bool, msg: &str) {
        puts(if ok { "[ok] " } else { "[ERRORE] " });
        puts(msg);
        puts("\n");
        if let Some(f) = self.fb {
            let h = f.h / 24;
            f.rect(f.w / 10, h * (3 + 2 * self.n), f.w * 8 / 10, h, if ok { 0x2E_CC71 } else { 0xE7_4C3C });
        }
        self.n += 1;
    }
}

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    puts("HaikuOS 0.1 - kernel ARMv7 (32 bit) avviato su ");
    puts(board::NAME);
    puts("\n");
    // Lo schermo si cerca prima della MMU: la sua zona resta fuori dalla cache.
    let fb = board::screen();
    let mut r = Report { fb, n: 0 };
    if let Some(f) = fb {
        f.rect(0, 0, f.w, f.h, 0x1B_2A41); // sfondo blu notte: il kernel è partito
        puts("[ok] schermo dal bootloader: ");
        put_dec(f.w as u64);
        puts("x");
        put_dec(f.h as u64);
        puts("\n");
    }
    unsafe { asm!(".arm", "udf #0") };
    r.line(UNDEF.load(Ordering::Relaxed) == 1, "vettori: istruzione non definita gestita e ripresa");
    puts("[ok] timer generico: ");
    put_dec(freq() as u64);
    puts(" Hz\n");
    mmu::init(fb.map(|f| (f.base, f.stride * f.h)));
    r.line(true, "MMU attiva (sezioni da 1 MB, RAM in cache)");
    heap::init();
    let v = alloc::vec![7u8; 4096];
    let ok = v.iter().all(|&b| b == 7);
    drop(v);
    puts("[ok] heap: byte liberi ");
    put_dec(heap::free() as u64);
    puts("\n");
    r.line(ok, "heap");
    r.line(haiku_mk::selftest::run().ok(), "canale mk: code condivise, guasti, watchdog");
    // Monolite: un core, RAM della scheda (lettura dal device tree o dagli ATAG: passo successivo).
    let ram_kb = ((board::RAM.1 - board::RAM.0) as u32).min(128) * 1024;
    let total = haiku_mk::ledger::Res { cpu_threads: 1, gpu_pct: 100, ram_kb, vram_kb: 0 };
    r.line(haiku_mk::ledger::selftest(total), "monolite: quote, riserva 10%, revoca");
    r.line(haiku_mk::sandbox::selftest(), "sandbox app: minimo, crescita, riserva, revoca");
    r.line(true, "ARMv7 pronto");
    halt()
}

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    puts("\n[PANIC]\n");
    halt()
}
