//! Casualità del kernel: RDRAND se la CPU lo ha, sempre mescolato con il contatore di cicli
//! attraverso BLAKE2s. Senza RDRAND (es. CPU qemu64) la qualità è **da verificare**:
//! la fonte vera da aggiungere è virtio-rng.
use blake2::{Blake2s256, Digest};
#[cfg(target_arch = "x86")]
use core::arch::x86::{__cpuid, _rdrand32_step as step};
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{__cpuid, _rdrand64_step as step};

use crate::timer;

static mut COUNTER: u64 = 0;
/// Stato che si accumula: ogni risultato e ogni [`stir`] restano dentro quelli successivi.
static mut POOL: [u8; 32] = [0; 32];

/// Mescola nel pool l'istante di un evento da fuori (tasto, mouse, pacchetto): senza RDRAND è ciò che non si indovina.
pub fn stir(x: u64) {
    let mut h = Blake2s256::new();
    // SAFETY: kernel a un solo core.
    unsafe {
        h.update(*core::ptr::addr_of!(POOL));
        h.update(x.to_le_bytes());
        h.update(timer::cycles().to_le_bytes());
        POOL = h.finalize().into();
    }
}

fn has_rdrand() -> bool {
    __cpuid(1).ecx & (1 << 30) != 0
}

#[target_feature(enable = "rdrand")]
unsafe fn rdrand() -> Option<u64> {
    let mut v = Default::default();
    for _ in 0..10 {
        if step(&mut v) == 1 {
            return Some(v.into());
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
    // SAFETY: come sopra.
    h.update(unsafe { *core::ptr::addr_of!(POOL) });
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
    let out: [u8; 32] = h.finalize().into();
    // Il pool avanza, senza contenere ciò che si è appena dato.
    stir(c);
    out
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
