//! Tempo senza interrupt: TSC (rdtsc) calibrato sul PIT (canale 0, 100 Hz) in polling.
//! Nessuna allocazione; µs interi da `now_us()`.
use crate::io::{inb, outb};
use core::arch::asm;

/// Periodo di calibrazione: 11932 cicli del PIT ≈ 10 ms.
const CAL_COUNT: u16 = 11_932;
const PIT_HZ: u64 = 1_193_182;

static mut TSC_HZ: u64 = 1_000_000_000;
/// Cicli aggiunti al TSC: dopo S3 il TSC riparte da zero, il tempo no (`resume`).
static mut TSC_OFF: u64 = 0;

#[inline]
fn rdtsc() -> u64 {
    let (lo, hi): (u32, u32);
    unsafe { asm!("rdtsc", out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    (((hi as u64) << 32) | lo as u64).wrapping_add(unsafe { TSC_OFF })
}

/// Cicli da aggiungere al TSC, e cicli al secondo: per chi l'ora se la calcola da solo (`apps/linux/vdso.s`).
pub fn tsc() -> (u64, u64) {
    unsafe { (TSC_OFF, TSC_HZ) }
}

/// Dopo il risveglio: il tempo riprende da `before` (= `cycles()` prima di dormire) se il TSC è tornato indietro.
pub fn resume(before: u64) {
    let now = rdtsc();
    if now < before {
        unsafe { TSC_OFF = TSC_OFF.wrapping_add(before - now) };
    }
}

/// Valore corrente del contatore PIT canale 0 (latch, poi due letture).
fn pit_now() -> u16 {
    unsafe {
        outb(0x43, 0x00);
        let lo = inb(0x40) as u16;
        let hi = inb(0x40) as u16;
        (hi << 8) | lo
    }
}

/// Attende il ricaricamento del PIT: il contatore scende e un salto in su segna un periodo.
/// Falso se il PIT è fermo (PC recenti lo spengono): niente attesa infinita all'avvio.
fn wait_reload() -> bool {
    let mut prev = pit_now();
    for _ in 0..200_000 {
        let v = pit_now();
        if v > prev {
            return true;
        }
        prev = v;
    }
    false
}

/// Frequenza del TSC dalla CPU (CPUID 0x15, poi 0x16), se la dichiara.
fn cpuid_hz() -> Option<u64> {
    use core::arch::x86_64::__cpuid;
    let max = __cpuid(0).eax;
    let l15 = if max >= 0x15 { __cpuid(0x15) } else { return None };
    if l15.eax != 0 && l15.ebx != 0 && l15.ecx != 0 {
        return Some(l15.ecx as u64 * l15.ebx as u64 / l15.eax as u64);
    }
    let mhz = if max >= 0x16 { __cpuid(0x16).eax & 0xFFFF } else { 0 };
    (mhz != 0).then_some(mhz as u64 * 1_000_000)
}

/// Calibra il TSC sul PIT (tre giri da 10 ms, e vale quello di mezzo: in una macchina virtuale un
/// singhiozzo ne allunga uno e accorcia il vicino); se il PIT è fermo usa la CPU, al peggio 2 GHz. Ritorna MHz.
pub fn init() -> u32 {
    unsafe {
        outb(0x43, 0x34); // canale 0, lo/hi, modo 2 (rigenerazione), binario
        outb(0x40, (CAL_COUNT & 0xFF) as u8);
        outb(0x40, (CAL_COUNT >> 8) as u8);
    }
    let pit = || {
        if !wait_reload() {
            return None;
        }
        let mut t = rdtsc();
        let mut n = [0; 3];
        for d in &mut n {
            if !wait_reload() {
                return None;
            }
            let now = rdtsc();
            (*d, t) = (now - t, now);
        }
        n.sort_unstable();
        Some(n[1] * PIT_HZ / CAL_COUNT as u64)
    };
    let hz = pit().or_else(cpuid_hz).unwrap_or(2_000_000_000);
    unsafe { TSC_HZ = hz.max(1) };
    (hz / 1_000_000) as u32
}

/// Cicli TSC grezzi, per misurare il costo di un'operazione (profilo macchina).
pub fn cycles() -> u64 {
    rdtsc()
}

/// Microsecondi dall'avvio del TSC (u64: non si azzera per ore).
/// Nanosecondi dall'accensione (TSC).
pub fn now_ns() -> u64 {
    let hz = unsafe { TSC_HZ } as u128;
    (rdtsc() as u128 * 1_000_000_000 / hz.max(1)) as u64
}

pub fn now_us() -> u64 {
    let hz = unsafe { TSC_HZ } as u128;
    (rdtsc() as u128 * 1_000_000 / hz) as u64
}
