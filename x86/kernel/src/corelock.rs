//! Lock tra core, rientrante sullo stesso core (spin). Per lo stato che un core di sistema e il
//! core di avvio usano insieme (interfacce di rete, console). Un interrupt sul core che già lo
//! tiene non deve entrare: usa `try_enter`, che riesce solo se il lock è libero.
use core::sync::atomic::{AtomicU32, Ordering};

pub struct CoreLock {
    /// Core proprietario + 1; 0 = libero.
    owner: AtomicU32,
    depth: AtomicU32,
}

/// Identificativo del core che esegue: ID dell'APIC locale (0 senza APIC).
pub fn core_id() -> u32 {
    let b = crate::apic::base();
    if b == 0 {
        return 0;
    }
    // SAFETY: base APIC mappata (apic::init l'ha verificata); ogni core vede il proprio APIC qui.
    unsafe { ((b + 0x20) as *const u32).read_volatile() >> 24 }
}

impl CoreLock {
    pub const fn new() -> CoreLock {
        CoreLock { owner: AtomicU32::new(0), depth: AtomicU32::new(0) }
    }

    pub fn enter(&self) -> Guard<'_> {
        let me = core_id() + 1;
        if self.owner.load(Ordering::Acquire) != me {
            while self.owner.compare_exchange_weak(0, me, Ordering::Acquire, Ordering::Relaxed).is_err() {
                core::hint::spin_loop();
            }
        }
        self.depth.fetch_add(1, Ordering::Relaxed);
        Guard(self)
    }

    /// Solo se libero (non rientra): per gli interrupt.
    pub fn try_enter(&self) -> Option<Guard<'_>> {
        let me = core_id() + 1;
        self.owner.compare_exchange(0, me, Ordering::Acquire, Ordering::Relaxed).ok()?;
        self.depth.fetch_add(1, Ordering::Relaxed);
        Some(Guard(self))
    }

    pub fn held(&self) -> bool {
        self.owner.load(Ordering::Relaxed) != 0
    }
}

pub struct Guard<'a>(&'a CoreLock);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if self.0.depth.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.0.owner.store(0, Ordering::Release);
        }
    }
}
