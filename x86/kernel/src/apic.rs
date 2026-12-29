//! APIC locale: timer periodico a 1000 Hz, così il ciclo della scrivania può fermare la CPU
//! con `hlt` invece di girare a vuoto (docs/kernel-audit.md, passo 7). Il PIC 8259 resta
//! mascherato: tastiera e mouse sono ancora in polling, letti a ogni risveglio (1 ms; a computer fermo
//! il ciclo della scrivania dorme di più, `riposo.rs`).
//! Il gestore fa EOI, conta i tick e chiama `apic_tick_rust` con tutti i registri salvati.
use crate::fpu::{fpu_in, fpu_load, fpu_out, fpu_poison, fpu_save};
use crate::io::outb;
use crate::timer;
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const TIMER_VEC: usize = 32;
const SPURIOUS_VEC: usize = 47;
const HZ: u64 = 1000;
// Registri (offset dalla base MMIO).
const SVR: usize = 0xF0;
const EOI: usize = 0xB0;
const LVT_TIMER: usize = 0x320;
const INIT_COUNT: usize = 0x380;
const CUR_COUNT: usize = 0x390;
const DIVIDE: usize = 0x3E0;

/// Indirizzo del registro EOI, letto dal gestore in assembly.
#[no_mangle]
static mut APIC_EOI_ADDR: u64 = 0;
/// Tick del timer dall'attivazione: uno per millisecondo, mentre il core di avvio lavora.
#[no_mangle]
pub static APIC_TICKS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static PER_TICK: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Conteggio del timer APIC per 1 ms (calibrato sul core 0, uguale sugli altri core).
pub fn per_tick() -> u32 {
    PER_TICK.load(Ordering::Relaxed)
}

/// Base MMIO dell'APIC locale, 0 se non attivo.
pub fn base() -> u64 {
    BASE.load(Ordering::Relaxed)
}

global_asm!(
    ".global apic_timer_isr",
    "apic_timer_isr:",
    "push rax",
    "lock inc qword ptr [rip + APIC_TICKS]",
    "mov rax, [rip + APIC_EOI_ADDR]",
    "mov dword ptr [rax], 0",
    // Interrotta un'app in ring 3 (CS con RPL 3): decide la prelazione (user.rs).
    "test byte ptr [rsp + 16], 3",
    "jnz user_preempt",
    // Registri che Rust può sporcare, poi il suo lavoro. Niente zona rossa nel kernel.
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push rbp",
    "cld",
    fpu_in!(),
    "call apic_tick_rust",
    fpu_out!(),
    "pop rbp",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rax",
    "iretq",
    ".global apic_spurious_isr",
    "apic_spurious_isr:",
    "test byte ptr [rsp + 8], 3", "jnz to_user",
    "iretq",
);

/// Lavoro periodico dal timer, con gli interrupt disabilitati: deve restare breve e non
/// toccare stato del ciclo principale senza le sue guardie.
#[no_mangle]
extern "C" fn apic_tick_rust() {
    // Il suono per primo, e mai dietro la rete: mentre quella lavora (può durare) gli interrupt sono
    // accesi, e il giro annidato fa solo il suono.
    static INNER: AtomicBool = AtomicBool::new(false);
    // Il lavoro dell'interrupt non è di chi è stato interrotto.
    let _t = crate::misure::per(0, crate::misure::MK_AUDIO);
    crate::snd::tick();
    let _t = crate::misure::per(0, crate::misure::RETE);
    if !INNER.swap(true, Ordering::Relaxed) {
        // SAFETY: EOI già dato; il gestore annidato trova `INNER` e non rientra nella rete.
        unsafe { asm!("sti", options(nomem, nostack)) };
        crate::nic::background_tick();
        crate::nic::kick_core();
        unsafe { asm!("cli", options(nomem, nostack)) };
        INNER.store(false, Ordering::Relaxed);
    }
}

extern "C" {
    fn apic_timer_isr();
    fn apic_spurious_isr();
}

fn reg(base: u64, off: usize) -> *mut u32 {
    (base as usize + off) as *mut u32
}

/// Attiva l'APIC locale e il timer. Falso se la CPU non ha APIC o la base non è mappata.
pub fn init() -> bool {
    // CPUID 1, EDX bit 9: APIC presente.
    if core::arch::x86_64::__cpuid(1).edx & (1 << 9) == 0 {
        return false;
    }
    let (lo, hi): (u32, u32);
    unsafe { asm!("rdmsr", in("ecx") 0x1Bu32, out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    // Firmware con x2APIC acceso (frequente su PC recenti): l'MMIO non risponde. Si torna a
    // xAPIC passando da APIC spento (Intel SDM 10.12.5), altrimenti timer e IPI tacciono.
    if lo & 1 << 10 != 0 {
        unsafe { asm!("wrmsr", in("ecx") 0x1Bu32, in("eax") lo & !(3 << 10), in("edx") hi, options(nomem, nostack)) };
    }
    let lo = lo & !(1 << 10);
    let base = ((hi as u64) << 32 | lo as u64) & 0xF_FFFF_F000;
    // Sotto 4 GB (vedi blkdev::mapped).
    if !crate::blkdev::mapped(base, 0x1000) {
        return false;
    }
    unsafe {
        // PIC 8259 tutto mascherato: nessun IRQ legacy arriva sui vettori delle eccezioni.
        outb(0x21, 0xFF);
        outb(0xA1, 0xFF);
        // MSR APIC_BASE: bit 11 = APIC abilitato.
        asm!("wrmsr", in("ecx") 0x1Bu32, in("eax") lo | 1 << 11, in("edx") hi, options(nomem, nostack));
        crate::idt::set_irq(TIMER_VEC, apic_timer_isr as *const () as u64);
        crate::idt::set_irq(SPURIOUS_VEC, apic_spurious_isr as *const () as u64);
        reg(base, SVR).write_volatile(0x100 | SPURIOUS_VEC as u32);
        reg(base, DIVIDE).write_volatile(0b0011); // divisore 16
        // Calibrazione: conteggio libero per 10 ms misurati con il TSC.
        reg(base, LVT_TIMER).write_volatile(1 << 16); // mascherato, un colpo
        reg(base, INIT_COUNT).write_volatile(u32::MAX);
        let t0 = timer::now_us();
        while timer::now_us() < t0 + 10_000 {}
        let used = u32::MAX - reg(base, CUR_COUNT).read_volatile();
        let per_tick = (used as u64 * 100 / HZ).clamp(1, u32::MAX as u64) as u32;
        *core::ptr::addr_of_mut!(APIC_EOI_ADDR) = base + EOI as u64;
        reg(base, LVT_TIMER).write_volatile(TIMER_VEC as u32 | 1 << 17); // periodico
        reg(base, INIT_COUNT).write_volatile(per_tick);
        PER_TICK.store(per_tick, Ordering::Relaxed);
        asm!("sti", options(nomem, nostack));
    }
    BASE.store(base, Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
    true
}

/// Il timer c'è: il core di avvio può fermarsi, qualcuno lo sveglia.
pub fn acceso() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Il prossimo tick del core di avvio fra `ms` millesimi, e da lì uno ogni tanti così.
pub fn fra(ms: u32) {
    // SAFETY: APIC locale di questo core, acceso da `init`.
    unsafe { reg(base(), INIT_COUNT).write_volatile(per_tick().saturating_mul(ms)) };
}

/// Niente da fare: ferma la CPU fino al prossimo interrupt (≤ 1 ms). Senza APIC gira a vuoto.
#[inline]
pub fn idle() {
    if ON.load(Ordering::Relaxed) {
        let _t = crate::misure::riposo(false);
        // SAFETY: interrupt abilitati in `init`; il timer periodico sveglia sempre la CPU.
        unsafe { asm!("hlt", options(nomem, nostack)) };
    } else {
        core::hint::spin_loop();
    }
}
