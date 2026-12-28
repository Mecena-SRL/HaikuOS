//! Quali istruzioni vettoriali usare. SSE2 c'è su ogni x86-64; AVX2 si usa se la CPU l'ha e il sistema
//! l'ha acceso (XCR0), cosa che il kernel fa su ogni core prima di tutto il resto (`fpu::init`).
//! I risultati sono identici, byte per byte: cambia solo la velocità.
use core::sync::atomic::{AtomicU8, Ordering};

/// 0 = non ancora guardato, 1 = solo la base, 2 = AVX2.
static LEVEL: AtomicU8 = AtomicU8::new(0);

/// Si può usare AVX2?
#[inline]
pub fn avx2() -> bool {
    match LEVEL.load(Ordering::Relaxed) {
        0 => {
            let yes = detect();
            LEVEL.store(1 + yes as u8, Ordering::Relaxed);
            yes
        }
        l => l == 2,
    }
}

/// Spegne o riaccende le vie veloci (prove e misure). Accendere non aggiunge ciò che la CPU non ha.
pub fn set_fast(on: bool) {
    LEVEL.store(1 + (on && detect()) as u8, Ordering::Relaxed);
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
fn detect() -> bool {
    #[allow(unused_unsafe)]
    // SAFETY: CPUID esiste su ogni x86-64; XGETBV si legge solo se OSXSAVE dice che è acceso.
    unsafe {
        use core::arch::x86_64::__cpuid_count;
        // OSXSAVE (bit 27) e AVX (bit 28).
        if __cpuid_count(0, 0).eax < 7 || __cpuid_count(1, 0).ecx & 3 << 27 != 3 << 27 {
            return false;
        }
        let xcr0: u32;
        core::arch::asm!("xgetbv", in("ecx") 0u32, out("eax") xcr0, out("edx") _, options(nomem, nostack, preserves_flags));
        xcr0 & 6 == 6 && __cpuid_count(7, 0).ebx & 1 << 5 != 0
    }
}

#[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
fn detect() -> bool {
    false
}
