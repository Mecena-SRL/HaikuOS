//! Timer generico ARM, virtuale (CNTVCT_EL0, CNTV_*): a EL1 c'è sempre, anche sotto un hypervisor
//! (KVM, HVF di UTM sui Mac Apple, Hyper-V) dove il timer fisico è emulato o vietato.
use core::arch::asm;

pub fn freq() -> u64 {
    let f: u64;
    unsafe { asm!("mrs {}, cntfrq_el0", out(reg) f) };
    f
}

pub fn count() -> u64 {
    let c: u64;
    unsafe { asm!("mrs {}, cntvct_el0", out(reg) c) };
    c
}

/// Attesa di `ms` millisecondi con il contatore. Ritorna i tick misurati.
pub fn busy_wait_ms(ms: u64) -> u64 {
    let start = count();
    let ticks = freq() / 1000 * ms;
    while count().wrapping_sub(start) < ticks {}
    count().wrapping_sub(start)
}

/// Timer virtuale EL1 con interrupt (PPI 27): scatta ogni `ms` millisecondi finché non si riarma.
pub const IRQ: u32 = 27;

pub fn stop() {
    unsafe { asm!("msr cntv_ctl_el0, {}", in(reg) 0u64) };
}

pub fn arm_tick(ms: u64) {
    unsafe {
        asm!("msr cntv_tval_el0, {}", in(reg) freq() / 1000 * ms);
        asm!("msr cntv_ctl_el0, {}", in(reg) 1u64); // ENABLE=1, IMASK=0
    }
}
