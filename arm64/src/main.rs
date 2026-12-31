//! Kernel ARM64 di HaikuOS: avvio dal device tree, a EL1 (docs/arm64-avvio.md).
#![no_std]
#![no_main]

extern crate alloc;

use core::arch::{asm, global_asm};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

static TICKS: AtomicU32 = AtomicU32::new(0);
/// Periodo del tick in ms (100; più corto durante la prova di prelazione).
pub static TICK_MS: AtomicU64 = AtomicU64::new(100);

/// Una riga sulla seriale.
#[allow(unused_macros)]
macro_rules! kprintln {
    ($s:expr) => {{
        $crate::puts($s);
        $crate::puts("\n");
    }};
}
#[cfg(feature = "desk")]
pub(crate) use kprintln;

// Sorgenti condivisi con il simulatore: alcune parti non servono al kernel.
#[allow(dead_code)]
#[path = "../../sim/src/multitouch.rs"]
mod multitouch;
mod mkdev;
mod heap;
#[allow(dead_code)]
#[path = "../../sim/src/virtio_input.rs"]
mod virtio_input;
mod vinput;
mod fb;
#[cfg(feature = "desk")]
mod deskmode;
#[cfg(feature = "desk")]
#[path = "../../x86/kernel/src/snd.rs"]
mod snd;
#[cfg(feature = "desk")]
#[path = "../../x86/kernel/src/synth.rs"]
mod synth;
#[cfg(feature = "desk")]
mod sndhw;
#[cfg(feature = "desk")]
#[allow(dead_code)] // `wake`: qui non c'è ancora la sospensione S3
#[path = "../../x86/kernel/src/sndpci.rs"]
mod sndpci;
#[cfg(feature = "desk")]
mod ecam;
#[cfg(feature = "desk")]
#[allow(dead_code)] // del kernel x86-64: qui servono l'elenco e le BAR
#[path = "../../x86/kernel/src/pci.rs"]
mod pci;
/// I driver condivisi con l'x86-64 lo chiamano così.
#[cfg(feature = "desk")]
use heap as mem;
#[cfg(feature = "desk")]
mod blkdev;
#[cfg(feature = "desk")]
#[allow(dead_code)] // del kernel x86-64: qui niente dischi, webcam e audio USB
#[path = "../../x86/kernel/src/xhci.rs"]
mod xhci;
#[cfg(feature = "desk")]
#[path = "../../x86/kernel/src/usbtouch.rs"]
mod usbtouch;
#[cfg(feature = "desk")]
#[allow(dead_code)] // qui nessun programma prende i controller per sé
#[path = "../../x86/kernel/src/usbpad.rs"]
mod usbpad;
#[cfg(feature = "desk")]
mod usbin;
#[allow(dead_code)]
#[path = "../../sim/src/phone_power.rs"]
mod phone_power;
mod board;
mod gic;
mod mmu;
mod smp;
mod cpumk;
mod timer;
mod uart;
mod user;
#[cfg(feature = "x86")]
mod x86;


// Tabella dei vettori EL1 (2 KB, voci da 128 byte). Solo IRQ da SP_EL1 (voce 0x280) è usata.
global_asm!(
    ".balign 2048",
    ".global vectors",
    "vectors:",
    ".balign 0x80", "b exc_sync",   // 0x000 sincrono SP0
    ".balign 0x80", "b .",          // 0x080 IRQ SP0
    ".balign 0x80", "b .",          // 0x100 FIQ SP0
    ".balign 0x80", "b exc_serror", // 0x180 SError SP0
    ".balign 0x80", "b exc_sync",   // 0x200 sincrono SPx
    ".balign 0x80", "b irq_entry",  // 0x280 IRQ SPx
    ".balign 0x80", "b .",          // 0x300 FIQ SPx
    ".balign 0x80", "b exc_serror", // 0x380 SError SPx
    ".balign 0x80", "b el0_sync",   // 0x400 sincrono da EL0 (app, user.rs)
    ".balign 0x80", "b el0_irq",    // 0x480 IRQ da EL0: prelazione (user.rs)
    ".balign 0x80", "b .",          // 0x500 FIQ da EL0
    ".balign 0x80", "b el0_sync",   // 0x580 SError da EL0: guasto dell'app
    // Eccezioni sincrone e SError: salva x0..x30, chiama Rust (che può riprendere), eret.
    ".macro EXC_ENTRY name, kind",
    "\\name:",
    "sub sp, sp, #256",
    "stp x0, x1, [sp, #0]", "stp x2, x3, [sp, #16]", "stp x4, x5, [sp, #32]",
    "stp x6, x7, [sp, #48]", "stp x8, x9, [sp, #64]", "stp x10, x11, [sp, #80]",
    "stp x12, x13, [sp, #96]", "stp x14, x15, [sp, #112]", "stp x16, x17, [sp, #128]",
    "stp x18, x19, [sp, #144]", "stp x20, x21, [sp, #160]", "stp x22, x23, [sp, #176]",
    "stp x24, x25, [sp, #192]", "stp x26, x27, [sp, #208]", "stp x28, x29, [sp, #224]",
    "str x30, [sp, #240]",
    "mov x0, sp",
    "mov x1, #\\kind",
    "bl exception_handler",
    "ldp x0, x1, [sp, #0]", "ldp x2, x3, [sp, #16]", "ldp x4, x5, [sp, #32]",
    "ldp x6, x7, [sp, #48]", "ldp x8, x9, [sp, #64]", "ldp x10, x11, [sp, #80]",
    "ldp x12, x13, [sp, #96]", "ldp x14, x15, [sp, #112]", "ldp x16, x17, [sp, #128]",
    "ldp x18, x19, [sp, #144]", "ldp x20, x21, [sp, #160]", "ldp x22, x23, [sp, #176]",
    "ldp x24, x25, [sp, #192]", "ldp x26, x27, [sp, #208]", "ldp x28, x29, [sp, #224]",
    "ldr x30, [sp, #240]",
    "add sp, sp, #256",
    "eret",
    ".endm",
    "EXC_ENTRY exc_sync, 0",
    "EXC_ENTRY exc_serror, 1",
    "irq_entry:",
    "stp x0, x1, [sp, #-16]!",
    "stp x2, x3, [sp, #-16]!",
    "stp x4, x5, [sp, #-16]!",
    "stp x6, x7, [sp, #-16]!",
    "stp x8, x9, [sp, #-16]!",
    "stp x10, x11, [sp, #-16]!",
    "stp x12, x13, [sp, #-16]!",
    "stp x14, x15, [sp, #-16]!",
    "stp x16, x17, [sp, #-16]!",
    "stp x18, x30, [sp, #-16]!",
    // Anche i registri vettoriali: il motore del suono gira qui dentro, e chi è interrotto li usa.
    "sub sp, sp, #528",
    "stp q0, q1, [sp, #0]", "stp q2, q3, [sp, #32]", "stp q4, q5, [sp, #64]", "stp q6, q7, [sp, #96]",
    "stp q8, q9, [sp, #128]", "stp q10, q11, [sp, #160]", "stp q12, q13, [sp, #192]", "stp q14, q15, [sp, #224]",
    "stp q16, q17, [sp, #256]", "stp q18, q19, [sp, #288]", "stp q20, q21, [sp, #320]", "stp q22, q23, [sp, #352]",
    "stp q24, q25, [sp, #384]", "stp q26, q27, [sp, #416]", "stp q28, q29, [sp, #448]", "stp q30, q31, [sp, #480]",
    "mrs x0, fpsr", "mrs x1, fpcr", "str x0, [sp, #512]", "str x1, [sp, #520]",
    "bl irq_handler",
    "ldr x0, [sp, #512]", "ldr x1, [sp, #520]", "msr fpsr, x0", "msr fpcr, x1",
    "ldp q0, q1, [sp, #0]", "ldp q2, q3, [sp, #32]", "ldp q4, q5, [sp, #64]", "ldp q6, q7, [sp, #96]",
    "ldp q8, q9, [sp, #128]", "ldp q10, q11, [sp, #160]", "ldp q12, q13, [sp, #192]", "ldp q14, q15, [sp, #224]",
    "ldp q16, q17, [sp, #256]", "ldp q18, q19, [sp, #288]", "ldp q20, q21, [sp, #320]", "ldp q22, q23, [sp, #352]",
    "ldp q24, q25, [sp, #384]", "ldp q26, q27, [sp, #416]", "ldp q28, q29, [sp, #448]", "ldp q30, q31, [sp, #480]",
    "add sp, sp, #528",
    "ldp x18, x30, [sp], #16",
    "ldp x16, x17, [sp], #16",
    "ldp x14, x15, [sp], #16",
    "ldp x12, x13, [sp], #16",
    "ldp x10, x11, [sp], #16",
    "ldp x8, x9, [sp], #16",
    "ldp x6, x7, [sp], #16",
    "ldp x4, x5, [sp], #16",
    "ldp x2, x3, [sp], #16",
    "ldp x0, x1, [sp], #16",
    "eret",
);

extern "C" {
    static vectors: u8;
}

/// Numero logico del core (0 = quello di avvio): lo mettono in TPIDR_EL1 `_start` e `ap_entry`.
/// L'MPIDR non basta: con più cluster Aff0 si ripete.
pub fn core_id() -> u64 {
    let m: u64;
    // SAFETY: lettura di un registro di sistema.
    unsafe { asm!("mrs {}, tpidr_el1", out(reg) m, options(nomem, nostack)) };
    m
}

/// Gestisce un IRQ e ne restituisce il numero.
#[no_mangle]
pub extern "C" fn irq_handler() -> u32 {
    let iar = gic::ack();
    let id = iar & 0x3FF;
    if id == timer::irq() {
        if core_id() == 0 {
            TICKS.fetch_add(1, Ordering::Relaxed); // orologio del sistema: solo il core 0
            #[cfg(feature = "desk")]
            snd::tick();
        }
        timer::arm_tick(TICK_MS.load(Ordering::Relaxed));
    }
    if Some(id) == uart::irq() {
        uart::read_all(|c| {
            puts("RX:");
            putc(c);
            puts("\n");
        });
        uart::clear_irq();
    }
    gic::eoi(iar);
    id
}

/// Installa la tabella dei vettori. Presto, prima di MMU e interrupt.
fn vectors_init() {
    unsafe {
        let v = core::ptr::addr_of!(vectors) as u64;
        asm!("msr vbar_el1, {}", "isb", in(reg) v);
    }
}

static BRKS: AtomicU32 = AtomicU32::new(0);

/// Nome della classe di eccezione (ESR_EL1.EC).
fn ec_name(ec: u64) -> &'static str {
    match ec {
        0x00 => "sconosciuta",
        0x01 => "WFI/WFE intercettata",
        0x07 => "SIMD/FP disattivato",
        0x0E => "stato di esecuzione non valido",
        0x15 => "SVC (chiamata di sistema)",
        0x18 => "MSR/MRS non permessa",
        0x20 => "abort istruzione da EL0",
        0x21 => "abort istruzione da EL1",
        0x22 => "PC non allineato",
        0x24 => "abort dati da EL0",
        0x25 => "abort dati da EL1",
        0x26 => "SP non allineato",
        0x2F => "SError",
        0x3C => "BRK (breakpoint)",
        _ => "altra",
    }
}

fn put_hex(v: u64) {
    puts("0x");
    for i in (0..16).rev() {
        let d = ((v >> (i * 4)) & 0xf) as u8;
        putc(if d < 10 { b'0' + d } else { b'a' + d - 10 });
    }
}

/// Gestore comune: `kind` 0 = sincrona, 1 = SError. `regs` = x0..x30 salvati.
#[no_mangle]
extern "C" fn exception_handler(regs: *const u64, kind: u64) {
    let (esr, elr, far): (u64, u64, u64);
    unsafe {
        asm!("mrs {}, esr_el1", out(reg) esr);
        asm!("mrs {}, elr_el1", out(reg) elr);
        asm!("mrs {}, far_el1", out(reg) far);
    }
    let ec = (esr >> 26) & 0x3f;
    if kind == 0 && ec == 0x3C {
        // Breakpoint: si salta l'istruzione e si riprende.
        BRKS.fetch_add(1, Ordering::Relaxed);
        puts("[exc] BRK a elr=");
        put_hex(elr);
        puts(", ripreso\n");
        unsafe { asm!("msr elr_el1, {}", in(reg) elr + 4) };
        return;
    }
    puts("\n[ECCEZIONE] ");
    puts(if kind == 1 { "SError" } else { ec_name(ec) });
    puts(" (EC ");
    put_hex(ec);
    puts(")\n  esr=");
    put_hex(esr);
    puts(" elr=");
    put_hex(elr);
    puts("\n  far=");
    put_hex(far);
    if ec == 0x24 || ec == 0x25 {
        puts(if (esr >> 6) & 1 == 1 { " scrittura" } else { " lettura" });
    }
    let r = |i: usize| unsafe { *regs.add(i) };
    puts("\n  x0=");
    put_hex(r(0));
    puts(" x1=");
    put_hex(r(1));
    puts(" x30=");
    put_hex(r(30));
    puts("\n[ECCEZIONE] sistema fermo\n");
    halt();
}

fn irq_init() {
    if let Some(i) = uart::irq() {
        gic::enable_irq(i);
        uart::rx_irq_on();
    }
    unsafe { asm!("msr daifclr, #2") }
}

// Ingresso: intestazione «Image» (protocollo d'avvio di Linux: U-Boot, QEMU e gli altri la sanno
// avviare; x0 = device tree). Da EL2 scende a EL1, corregge gli indirizzi se il kernel non è dove è
// stato linkato, poi stack, azzeramento BSS, kmain(EL di ingresso, device tree).
global_asm!(
    ".section .text.boot, \"ax\"",
    ".global _start",
    "_start:",
    "b 9f",
    ".long 0",
    ".quad 0x200000",      // spostamento dall'inizio della RAM (a 2 MB): lo stesso di linker.ld
    ".quad __image_size",  // con .bss e pila, che nel file non ci sono
    ".quad 0xA",           // little endian, pagine da 4 KB, ovunque nella RAM
    ".quad 0, 0, 0",
    ".ascii \"ARM\\x64\"",
    ".long 0",
    "9:",
    "mov x20, x0",
    "mrs x19, CurrentEL",
    "bl el2_to_el1",
    "msr tpidr_el1, xzr", // core 0 (`core_id`)
    "mov x0, #(3 << 20)", // FP e SIMD: il compilatore li usa anche per le copie
    "msr cpacr_el1, x0",
    "isb",
    // Rilocazioni: ogni voce (dove, tipo, valore) vale per il kernel a {link}.
    "adrp x1, __image_start",
    "mov x2, #{link}",
    "sub x1, x1, x2",
    "adrp x3, __rela_start",
    "add x3, x3, :lo12:__rela_start",
    "adrp x4, __rela_end",
    "add x4, x4, :lo12:__rela_end",
    "4:",
    "cmp x3, x4",
    "b.hs 6f",
    "ldp x5, x6, [x3], #16",
    "ldr x7, [x3], #8",
    "cmp w6, #1027", // R_AARCH64_RELATIVE
    "b.ne 4b",
    "add x7, x7, x1",
    "str x7, [x5, x1]",
    "b 4b",
    "6:",
    "adrp x0, __stack_top",
    "add x0, x0, :lo12:__stack_top",
    "mov sp, x0",
    "adrp x1, __bss_start",
    "add x1, x1, :lo12:__bss_start",
    "adrp x2, __bss_end",
    "add x2, x2, :lo12:__bss_end",
    "1:",
    "cmp x1, x2",
    "b.hs 2f",
    "str xzr, [x1], #8",
    "b 1b",
    "2:",
    // Scritto a cache spente: via le righe vecchie che il firmware può aver lasciato in cache.
    "adrp x1, __image_start",
    "mrs x3, ctr_el0",
    "ubfx x3, x3, #16, #4",
    "mov x4, #4",
    "lsl x3, x4, x3",
    "dsb sy",
    "5:",
    "dc ivac, x1",
    "add x1, x1, x3",
    "cmp x1, x0",
    "b.lo 5b",
    "dsb sy",
    "lsr x0, x19, #2",
    "mov x1, x20",
    "bl kmain",
    "3:",
    "wfe",
    "b 3b",
    // el2_to_el1: da EL2 (firmware, U-Boot, m1n1, QEMU con virtualization=on) torna a x30 in EL1
    // a 64 bit senza trappole verso EL2, come rpi/src/main.rs; da EL1 torna e basta. Usa x9..x11.
    ".text",
    ".global el2_to_el1",
    "el2_to_el1:",
    "mrs x9, CurrentEL",
    "cmp x9, #8",
    "b.ne 1f",
    "mov x9, #(1 << 31)", // HCR_EL2.RW (E2H resta se fisso, come sui Mac Apple)
    "orr x9, x9, #(3 << 40)", // APK, API: le chiavi PAC (`mmu::cfi_init`) senza trappola
    "msr hcr_el2, x9",
    "isb",
    "mrs x9, hcr_el2",
    "tbnz x9, #34, 2f",
    "mov x9, #0x33ff", // CPTR_EL2 senza E2H: FP/SIMD a EL1 e EL0 senza trappole
    "b 3f",
    "2:",
    "mov x9, #(3 << 20)", // con E2H ha il formato di CPACR: FPEN
    "3:",
    "msr cptr_el2, x9",
    "msr cntvoff_el2, xzr",
    "mrs x9, mpidr_el1", // ciò che EL1 leggerà come MPIDR e MIDR
    "msr vmpidr_el2, x9",
    "mrs x9, midr_el1",
    "msr vpidr_el2, x9",
    "mrs x9, id_aa64pfr0_el1",
    "ubfx x9, x9, #24, #4",
    "cbz x9, 4f",
    // La CPU può dichiarare questi registri e la macchina avere un GICv2 (A64FX in QEMU): se non
    // ci sono, il vettore provvisorio salta l'istruzione.
    "mrs x11, vbar_el2",
    "adrp x9, el2_skip",
    "add x9, x9, :lo12:el2_skip",
    "msr vbar_el2, x9",
    "isb",
    "mov x9, #0xf", // GICv3: ICC_SRE_EL2, i registri ICC_* anche a EL1
    "msr S3_4_C12_C9_5, x9",
    "isb",
    "msr S3_4_C12_C11_0, xzr", // ICH_HCR_EL2: nessun interrupt virtuale
    "msr vbar_el2, x11",
    "isb",
    "4:",
    "mov x9, #0x0800",
    "movk x9, #0x30d0, lsl #16", // SCTLR_EL1: MMU e cache spente, little endian
    "msr sctlr_el1, x9",
    "mov x9, #0x3c5", // EL1h, DAIF mascherati
    "msr spsr_el2, x9",
    "msr elr_el2, x30",
    "eret",
    "1:",
    "ret",
    ".balign 2048",
    "el2_skip:",
    ".skip 0x200", // sincrono da EL2 con SP_EL2
    "mrs x10, elr_el2",
    "add x10, x10, #4",
    "msr elr_el2, x10",
    "eret",
    link = const LINK,
);
/// Indirizzo a cui linker.ld mette il kernel.
const LINK: u64 = 0x4020_0000;

fn putc(c: u8) {
    uart::put(c);
}

fn puts(s: &str) {
    for b in s.bytes() {
        if b == b'\n' {
            putc(b'\r');
        }
        putc(b);
    }
}

/// Monolite → scheduler → core, come su x86-64 (x86/kernel/src/main.rs `sched_bench`).
fn sched_bench(cores: u32) {
    use haiku_mk::ledger::{Ledger, Quota, Res};
    use haiku_sched::cores::mix_work;
    const N: usize = 16_000_000;
    let mut l: Ledger<2> = Ledger::new(Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb: 1024, vram_kb: 0 }, 10, Res::default());
    let _ = l.admit(1, Res { cpu_threads: 1, ..Res::default() });
    let grant = l.request(1, Res { cpu_threads: 4, ..Res::default() }).map_or(1, |g| g.cpu_threads as usize);
    let mask = cpumk::app_cores(1, grant, cores as usize).mask();
    let ms = |t: u64| t * 1000 / timer::freq();
    let t0 = timer::count();
    let one = mix_work(N);
    let t1 = timer::count();
    let many = smp::run(mask, mix_work, N);
    let t2 = timer::count();
    cpumk::report(1);
    cpumk::release(1);
    puts(if one == many { "[ok] scheduler: " } else { "[ERRORE] scheduler: " });
    put_dec(mask.count_ones() as u64);
    puts(" core pesanti (quota ");
    put_dec(grant as u64);
    puts("), ");
    put_dec(ms(t2 - t1));
    puts(" ms contro ");
    put_dec(ms(t1 - t0));
    puts(" ms su 1 core\n");
}

fn put_dec(mut n: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    for &b in &buf[i..] {
        putc(b);
    }
}

/// RAM dal device tree. QEMU virt mette il blob all'inizio della RAM per i kernel ELF;
/// senza blob valido resta il minimo sicuro di 128 MB.
/// Chiave PAC (IA) per le app, uguale su ogni core. Dal contatore del timer: manca un generatore vero.
static CFI_KEY: [core::sync::atomic::AtomicU64; 2] = [const { core::sync::atomic::AtomicU64::new(0) }; 2];

pub(crate) fn cfi_key() -> [u64; 2] {
    if CFI_KEY[0].load(Ordering::Relaxed) == 0 {
        let a = mmu::aslr_base(1) << 20;
        CFI_KEY[0].store(a.rotate_left(17) ^ 0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
        CFI_KEY[1].store(mmu::aslr_base(1).rotate_left(41) ^ a, Ordering::Relaxed);
    }
    [CFI_KEY[0].load(Ordering::Relaxed), CFI_KEY[1].load(Ordering::Relaxed)]
}

/// Core attivi e RAM, per «Informazioni» (`haiku_desk::sysinfo`).
static CORES: AtomicU32 = AtomicU32::new(1);
static RAM_KB: AtomicU32 = AtomicU32::new(0);

/// La macchina per «Informazioni»: il nome del core dal registro MIDR.
#[cfg(feature = "desk")]
pub(crate) fn sysinfo() -> haiku_desk::sysinfo::Hw {
    use haiku_profile::isa;
    let midr: u64;
    // SAFETY: lettura di un registro ID, senza effetti.
    unsafe { asm!("mrs {}, MIDR_EL1", out(reg) midr) };
    let (vendor, part) = isa::arm64_name(isa::arm64_midr(midr));
    let cpu = if part == "sconosciuto" { alloc::string::String::from("ARM64") } else { alloc::format!("{vendor} {part}") };
    haiku_desk::sysinfo::Hw { cpu, cores: CORES.load(Ordering::Relaxed) as u16, ram_mb: RAM_KB.load(Ordering::Relaxed) >> 10, arch: "ARM64", audio: snd::names(), ..Default::default() }
}

/// RAM della macchina in KB, dal device tree (`read`) o quella presunta.
fn ram_kb(read: bool) -> u32 {
    let kb = (board::get().ram_bytes() >> 10).min(u32::MAX as u64) as u32;
    puts(if read { "[ok] RAM dal device tree: " } else { "[avviso] device tree assente: RAM " });
    put_dec(kb as u64 >> 10);
    puts(" MB\n");
    kb
}

fn halt() -> ! {
    loop {
        unsafe { asm!("wfe") }
    }
}

/// Vocabolario delle istruzioni (docs/machine-profile.md): registri ID del core, decodificati dal
/// crate puro `haiku-profile`. Solo lettura: nessuna estensione viene abilitata qui.
fn isa_report() {
    use haiku_profile::isa;
    let (midr, isar0, pfr0): (u64, u64, u64);
    unsafe {
        asm!("mrs {}, MIDR_EL1", out(reg) midr);
        asm!("mrs {}, ID_AA64ISAR0_EL1", out(reg) isar0);
        asm!("mrs {}, ID_AA64PFR0_EL1", out(reg) pfr0);
    }
    let core = isa::arm64_midr(midr);
    let (vendor, part) = isa::arm64_name(core);
    puts("[profilo] core ");
    puts(vendor);
    puts(" ");
    puts(part);
    puts(" r");
    put_dec(core.variant as u64);
    puts("p");
    put_dec(core.revision as u64);
    puts(", isa:");
    for n in isa::arm64(isar0, pfr0).names() {
        puts(" ");
        puts(n);
    }
    puts("\n");
}

#[no_mangle]
pub extern "C" fn kmain(boot_el: u64, dtb: u64) -> ! {
    vectors_init();
    let (dt, mmu_on) = board::init(dtb);
    puts("HaikuOS 0.1 - kernel ARM64\n");
    // Senza device tree: da EL2 nessun hypervisor sopra, PSCI risponde al firmware con `smc`.
    smp::PSCI_SMC.store(board::get().psci_smc.unwrap_or(boot_el == 2), Ordering::Relaxed);
    if boot_el == 2 {
        puts("[ok] avvio da EL2: sceso a EL1\n");
    }
    let el: u64;
    unsafe { asm!("mrs {}, CurrentEL", out(reg) el) };
    // CurrentEL bit [3:2]: 1 = EL1. Altrimenti stop (nessun avvio parziale).
    if (el >> 2) & 3 != 1 {
        puts("[errore] EL diverso da EL1: fermo\n");
        halt();
    }
    board::report();
    if mmu::image() % (2 << 20) != 0 {
        // Lo vuole il protocollo d'avvio; pile e tabelle contano sull'allineamento.
        puts("[errore] kernel caricato a un indirizzo non multiplo di 2 MB: fermo\n");
        halt();
    }
    unsafe { asm!("brk #0") };
    if BRKS.load(Ordering::Relaxed) == 1 {
        puts("[ok] vettori di eccezione: BRK gestito e ripreso\n");
    } else {
        puts("[errore] vettori di eccezione: BRK non gestito\n");
    }
    puts("[ok] seriale e EL1\n");
    let ticks = timer::busy_wait_ms(100);
    puts("[ok] timer generico: ");
    put_dec(timer::freq());
    puts(" Hz, 100 ms = ");
    put_dec(ticks);
    puts(" tick\n");
    if mmu_on {
        puts("[ok] MMU attiva: RAM e dispositivi della scheda\n");
    } else {
        puts("[errore] MMU non attiva\n");
    }
    isa_report();
    #[cfg(feature = "prova-eccezione")]
    unsafe {
        // Prova voluta: indirizzo fuori dai 39 bit mappati, deve dare un abort dati leggibile.
        core::ptr::read_volatile(0x0000_7f00_dead_0000 as *const u64);
    }
    if board::get().gic.is_none() {
        puts("[errore] nessun GIC nel device tree: niente timer, fermo\n");
        halt();
    }
    irq_init();
    puts("[ok] GIC e UART RX con interrupt: scrivi nel seriale\n");
    gic::enable_irq(timer::irq());
    timer::arm_tick(100);
    while TICKS.load(Ordering::Relaxed) < 3 {
        unsafe { asm!("wfi") }
    }
    puts("[ok] timer con interrupt: 3 tick da 100 ms\n");
    puts(if haiku_mk::selftest::run().ok() { "[ok] canale mk: code condivise, guasti, watchdog\n" } else { "[ERRORE] canale mk\n" });
    heap::init();
    let cfi = mmu::cfi_init(cfi_key());
    let cores = smp::start();
    puts("[ok] core attivi: ");
    put_dec(cores as u64);
    puts("\n");
    // Monolite: quote per app.
    let ram_kb = ram_kb(dt);
    CORES.store(cores as u32, Ordering::Relaxed);
    RAM_KB.store(ram_kb, Ordering::Relaxed);
    let total = haiku_mk::ledger::Res { cpu_threads: cores as u16, gpu_pct: 100, ram_kb, vram_kb: 0 };
    puts(if haiku_mk::ledger::selftest(total) { "[ok] monolite: quote, riserva 10%, revoca\n" } else { "[ERRORE] monolite: quote\n" });
    puts(if haiku_mk::sandbox::selftest() { "[ok] sandbox app: minimo, crescita, riserva, revoca\n" } else { "[ERRORE] sandbox app\n" });
    // Microkernel CPU e federazione: prima delle app, che prendono i core da qui.
    cpumk::init(cores as u32);
    let (ok, n, mask) = user::selftest(total);
    if ok {
        puts("[ok] app in EL0: quote dal monolite, kernel non raggiungibile, guasti isolati\n");
        puts("[ok] app a piu' thread in EL0: ");
        put_dec(n as u64);
        puts(" thread concessi dal monolite su ");
        put_dec(mask.count_ones() as u64);
        puts(" core, spazio di memoria proprio\n");
    } else {
        puts("[ERRORE] app in EL0\n");
    }
    TICK_MS.store(5, Ordering::Relaxed);
    match user::preempt_selftest() {
        Some(n) => {
            puts("[ok] prelazione in EL0: 2 app infinite a turni sul core 0, ");
            put_dec(n as u64);
            puts(" turni dal timer\n");
        }
        None => puts("[ERRORE] prelazione in EL0\n"),
    }
    TICK_MS.store(100, Ordering::Relaxed);
    puts(if user::guard_selftest() {
        "[ok] app sicure in EL0: registri a zero all'ingresso, app infinita fermata alla chiusura\n"
    } else {
        "[ERRORE] sicurezza app in EL0\n"
    });
    // I thread in corso cambiano processore da soli, a seconda di guasti e carichi.
    cpumk::flow_selftest();
    puts(if user::elf_selftest() {
        "[ok] app da file ELF in EL0: apps/ciao, quota chiesta, finestra disegnata, calcolo, uscita\n"
    } else {
        "[ERRORE] app da file ELF\n"
    });
    #[cfg(feature = "x86")]
    puts(if x86::run() { "[ok] programmi Linux x86 su ARM64\n" } else { "[ERRORE] programmi x86\n" });
    match user::cfi_selftest(cfi.0, cfi.1) {
        (None, None) => puts("[ok] CFI: la CPU non ha BTI ne' PAC, le istruzioni restano NOP\n"),
        (b, p) if b != Some(false) && p != Some(false) => {
            puts(if b.is_some() { "[ok] CFI: BTI ferma i salti indiretti fuori posto\n" } else { "" });
            puts(if p.is_some() { "[ok] CFI: PAC firma gli indirizzi di ritorno\n" } else { "" });
        }
        _ => puts("[ERRORE] CFI in EL0\n"),
    }
    puts(if heap::selftest(cores) { "[ok] heap: allocazioni da tutti i core insieme\n" } else { "[ERRORE] heap tra i core\n" });
    sched_bench(cores);
    use haiku_mk::chan::Chan;
    use mkdev::{dot_arg, DOT, FILL, POLL};
    let schermo = fb::init();
    let mut scr = Chan::<mkdev::Screen, 8, 1>::new(mkdev::Screen);
    let mut draw = |code, arg| {
        if schermo.is_some() {
            let _ = scr.call(code, arg, &[], &mut []);
        }
    };
    if let Some(name) = schermo {
        draw(FILL, 0x0020_2020);
        puts("[ok] ");
        puts(name);
        puts(": schermo attivo\n");
    } else {
        puts("[info] nessuno schermo\n");
    }
    puts("[ok] schermo e tocco dietro il canale mk\n");
    // Alimentazione: schermo spento e sospensione dopo inattività. Con `prova-alim` i tempi sono brevi.
    let (off_ms, susp_ms) = if cfg!(feature = "prova-alim") {
        (1000, 2000)
    } else if cfg!(feature = "tablet") {
        (phone_power::TABLET_SCREEN_OFF_MS, phone_power::TABLET_SUSPEND_MS)
    } else {
        (phone_power::SCREEN_OFF_MS, phone_power::SUSPEND_MS)
    };
    let now = || TICKS.load(Ordering::Relaxed) as u64 * 100;
    let mut pw = phone_power::PhonePower::with_timeouts(now(), off_ms, susp_ms);
    const SFONDO: u32 = 0x0020_2020;
    #[cfg(feature = "desk")]
    ecam::init();
    let (w, h) = fb::size();
    match vinput::init(w as u32, h as u32) {
        #[cfg(feature = "desk")]
        tablet if schermo.is_some() => {
            // Il motore del suono fa un giro al millesimo, nell'interrupt.
            TICK_MS.store(1, Ordering::Relaxed);
            snd::init();
            #[cfg(feature = "audio-test")]
            {
                snd::cook_selftest();
                snd::live_selftest();
            }
            puts("[ok] scrivania ARM64: avvio\n");
            deskmode::run(tablet)
        }
        Some(tablet) => {
            puts("[ok] virtio-input: tablet trovato\n");
            let mut touch = Chan::<mkdev::Touch, 8, 1>::new(mkdev::Touch(tablet));
            let mut ev = [0u8; 16 * mkdev::C_BYTES];
            loop {
                cpumk::organize();
                let t = now();
                let n = touch.call_rw(POLL, 0, &mut ev).unwrap_or(0);
                for c in ev[..n].chunks_exact(mkdev::C_BYTES).filter_map(|b| mkdev::contact(b, t)) {
                    if let multitouch::Contact::Down { x, y, .. } | multitouch::Contact::Move { x, y, .. } = c {
                        if pw.state() != phone_power::PowerState::Awake {
                            puts("[alim] sveglio: tocco\n");
                            draw(FILL, SFONDO as u64);
                        }
                        pw.wake(t, phone_power::Wake::Touch);
                        draw(DOT, dot_arg(x, y, 0x00FF_FFFF));
                    }
                }
                let prima = pw.state();
                let dopo = pw.tick(now());
                if dopo != prima {
                    match dopo {
                        phone_power::PowerState::ScreenOff => {
                            puts("[alim] schermo spento\n");
                            draw(FILL, 0);
                        }
                        phone_power::PowerState::Suspended => puts("[alim] sospeso\n"),
                        phone_power::PowerState::Awake => {}
                    }
                }
                unsafe { asm!("wfi") }
            }
        }
        None => puts("[info] nessun tablet virtio-input\n"),
    }
    loop {
        unsafe { asm!("wfi") }
    }
}

struct Out;

impl core::fmt::Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        puts(s);
        Ok(())
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    use core::fmt::Write;
    let mut o = Out;
    let _ = write!(o, "\n[PANIC] {}", info.message());
    if let Some(l) = info.location() {
        let _ = write!(o, "\n[PANIC] in {}:{}:{}", l.file(), l.line(), l.column());
    }
    puts("\n[PANIC] sistema fermo\n");
    halt()
}
