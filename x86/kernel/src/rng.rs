//! Casualità del kernel: RDRAND se la CPU lo ha, sempre mescolato con il contatore di cicli
//! attraverso BLAKE2s. Senza RDRAND (es. CPU qemu64) la qualità è **da verificare**:
//! la fonte vera da aggiungere è virtio-rng.
use blake2::{Blake2s256, Digest};
use core::arch::x86_64::{__cpuid, _rdrand64_step};

use crate::timer;

static mut COUNTER: u64 = 0;

fn has_rdrand() -> bool {
    __cpuid(1).ecx & (1 << 30) != 0
}

#[target_feature(enable = "rdrand")]
unsafe fn rdrand() -> Option<u64> {
    let mut v = 0u64;
    for _ in 0..10 {
        if _rdrand64_step(&mut v) == 1 {
            return Some(v);
        }
    }
    None
}

/// 32 byte casuali.
pub fn bytes32() -> [u8; 32] {
    let mut h = Blake2s256::new();
    // SAFETY: kernel a un solo core.
    let c = unsafe {
        COUNTER += 1;
        COUNTER
    };
    h.update(c.to_le_bytes());
    if has_rdrand() {
        for _ in 0..4 {
            // SAFETY: controllato con CPUID.
            if let Some(v) = unsafe { rdrand() } {
                h.update(v.to_le_bytes());
            }
        }
    }
    for _ in 0..16 {
        h.update(timer::cycles().to_le_bytes());
    }
    h.finalize().into()
}

pub fn u64() -> u64 {
    u64::from_le_bytes(bytes32()[..8].try_into().unwrap())
}

pub fn fill(buf: &mut [u8]) {
    for c in buf.chunks_mut(32) {
        c.copy_from_slice(&bytes32()[..c.len()]);
    }
}

/// Casualità per le librerie che usano `getrandom` (crittografia di TLS).
fn getrandom_kernel(buf: &mut [u8]) -> Result<(), getrandom::Error> {
    fill(buf);
    Ok(())
}
getrandom::register_custom_getrandom!(getrandom_kernel);
