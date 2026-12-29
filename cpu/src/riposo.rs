//! Quanto dormire, e quanto a fondo, quando non c'è niente da fare (docs/power.md).

use crate::ident::x86_signature;

/// Quanti ms dorme il ciclo principale dopo `quiete` µs in cui non è successo niente: l'1%, da 1 a 8. Chi arriva
/// aspetta al più un centesimo di quanto tutto è stato fermo.
pub fn sonno(quiete: u64) -> u32 {
    (quiete / 100_000).clamp(1, 8) as u32
}

/// Ogni quanti µs la scrivania guarda se c'è da ridisegnare: l'1%, da 16 a 64 ms.
pub fn passo(quiete: u64) -> u64 {
    (quiete / 100).clamp(16_000, 64_000)
}

/// La quiete che resta dopo un fatto solo (un pacchetto, un fotogramma): la metà. Uno ogni tanto lascia dormire,
/// una fila no: se ne arriva uno ogni `t`, la quiete sta fra `t` e `2t`.
pub fn dopo(quiete: u64) -> u64 {
    quiete.min(800_000) / 2
}

/// Cosa dire a `mwait` perché un processore Intel dorma a fondo (C8, se no C6 o C3); `None`: basta `hlt`. Il timer
/// dell'APIC e il TSC devono andare avanti anche là sotto, perché sono loro a svegliare e a dire l'ora.
pub fn fondo(cpuid: &mut dyn FnMut(u32, u32) -> [u32; 4]) -> Option<u32> {
    let [max, b, c, d] = cpuid(0, 0);
    let [firma, _, ecx, _] = cpuid(1, 0);
    let (famiglia, modello, _) = x86_signature(firma);
    // `mwait` c'è, e questa non è una macchina virtuale.
    if [b, d, c] != [0x756E_6547, 0x4965_6E69, 0x6C65_746E] || famiglia != 6 || max < 6 || ecx & (1 << 3 | 1 << 31) != 1 << 3 {
        return None;
    }
    let sempre = |r: u32, bit: u32| r & 1 << bit != 0;
    if !sempre(cpuid(6, 0)[0], 2) || cpuid(0x8000_0000, 0)[0] < 0x8000_0007 || !sempre(cpuid(0x8000_0007, 0)[3], 8) {
        return None;
    }
    let [_, _, estesa, stati] = cpuid(5, 0);
    // Certi Core di sesta generazione da portatile (Skylake-H) si bloccano in C8.
    let c8 = if modello == 0x5E { 0x20 } else { 0x40 };
    [c8, 0x20, 0x10].into_iter().find(|h| sempre(estesa, 0) && stati >> ((h >> 4) + 1) * 4 & 0xF != 0)
}
