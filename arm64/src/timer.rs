//! Timer generico ARM, virtuale (CNTVCT_EL0, CNTV_*): a EL1 c'è sempre, anche sotto un hypervisor
//! (KVM, HVF di UTM sui Mac Apple, Hyper-V) dove il timer fisico è emulato o vietato.
use core::arch::asm;
use core::sync::atomic::{AtomicU32, Ordering};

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

/// Dall'accensione, in ns e in µs.
#[cfg(feature = "desk")]
pub fn now_ns() -> u64 {
    let (c, f) = (count(), freq().max(1));
    c / f * 1_000_000_000 + c % f * 1_000_000_000 / f
}

#[cfg(feature = "desk")]
pub fn now_us() -> u64 {
    now_ns() / 1000
}

/// Attesa di `ms` millisecondi con il contatore. Ritorna i tick misurati.
pub fn busy_wait_ms(ms: u64) -> u64 {
    let start = count();
    let ticks = freq() / 1000 * ms;
    while count().wrapping_sub(start) < ticks {}
    count().wrapping_sub(start)
}

/// Interrupt del timer virtuale: 27 (PPI 11) per l'architettura, salvo che il device tree dica altro.
static IRQ: AtomicU32 = AtomicU32::new(27);

pub fn irq() -> u32 {
    IRQ.load(Ordering::Relaxed)
}

pub fn set_irq(n: Option<u32>) {
    if let Some(n) = n {
        IRQ.store(n, Ordering::Relaxed);
    }
}

pub fn stop() {
    unsafe { asm!("msr cntv_ctl_el0, {}", in(reg) 0u64) };
}

/// Scatta `us` microsecondi dopo l'ultima volta, non da adesso: chi si sveglia in ritardo non perde il passo.
#[cfg(feature = "desk")]
pub fn arm_next(us: u64) {
    let (step, now, last) = (freq() * us / 1_000_000, count(), {
        let v: u64;
        unsafe { asm!("mrs {}, cntv_cval_el0", out(reg) v) };
        v
    });
    let from = if now.wrapping_sub(last) < 4 * step { last } else { now };
    unsafe {
        asm!("msr cntv_cval_el0, {}", in(reg) from + step);
        asm!("msr cntv_ctl_el0, {}", "isb", in(reg) 1u64);
    }
}

/// Scatta fra `ms` millisecondi, una volta: chi riceve l'interrupt riarma.
pub fn arm_tick(ms: u64) {
    arm_us(ms * 1000);
}

fn arm_us(us: u64) {
    unsafe {
        asm!("msr cntv_tval_el0, {}", in(reg) freq() * us / 1_000_000);
        asm!("msr cntv_ctl_el0, {}", in(reg) 1u64); // ENABLE=1, IMASK=0
    }
}
