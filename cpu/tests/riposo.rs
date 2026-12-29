//! Il riposo: quanto si dorme, e il sonno profondo con valori CPUID come quelli di processori veri.

use haiku_cpu::riposo::{dopo, fondo, passo, sonno};

const INTEL: [u32; 4] = [0x16, 0x756E_6547, 0x6C65_746E, 0x4965_6E69];
const ARAT: u32 = 1 << 2;

/// Un processore: foglia 0, firma, ECX della foglia 1, foglia 5 (ECX, EDX), EAX della 6, EDX della 0x8000_0007.
fn cpu(zero: [u32; 4], firma: u32, ecx: u32, stati: [u32; 2], sei: u32, tsc: u32) -> Option<u32> {
    fondo(&mut |f, _| match f {
        0 => zero,
        1 => [firma, 0, ecx, 0],
        5 => [0x40, 0x40, stati[0], stati[1]],
        6 => [sei, 0, 0, 0],
        0x8000_0000 => [0x8000_0008, 0, 0, 0],
        0x8000_0007 => [0, 0, 0, tsc],
        _ => [0; 4],
    })
}

#[test]
fn sonno_profondo_solo_dove_si_può() {
    let mwait = 1 << 3;
    // MacBook Pro 13" 2013 (Haswell ULT): C8. Lo stesso processore in una macchina virtuale: solo `hlt`.
    assert_eq!(cpu(INTEL, 0x0004_0651, mwait, [3, 0x1114_2120], 0x77, 1 << 8), Some(0x40));
    assert_eq!(cpu(INTEL, 0x0004_0651, mwait | 1 << 31, [3, 0x1114_2120], 0x77, 1 << 8), None);
    assert_eq!(cpu(INTEL, 0x0004_0651, 0, [3, 0x1114_2120], 0x77, 1 << 8), None);
    // Ivy Bridge: non ha C8. Skylake-H: ce l'ha, ma lì si blocca. Alder Lake e Tiger Lake: senza C3.
    assert_eq!(cpu(INTEL, 0x0003_06A9, mwait, [3, 0x0002_1120], 0x77, 1 << 8), Some(0x20));
    assert_eq!(cpu(INTEL, 0x0005_06E3, mwait, [3, 0x1114_2120], 0x77, 1 << 8), Some(0x20));
    assert_eq!(cpu(INTEL, 0x0008_06C1, mwait, [3, 0x1112_1020], 0x77, 1 << 8), Some(0x40));
    // Bay Trail: i suoi stati profondi hanno altri numeri, e lo bloccavano.
    assert_eq!(cpu(INTEL, 0x0003_0678, mwait, [3, 0x3300_0020], ARAT, 1 << 8), None);
    // Nehalem: nel sonno il timer si ferma. Core 2: si ferma anche il TSC.
    assert_eq!(cpu(INTEL, 0x0001_06E5, mwait, [3, 0x1120], 0x3, 1 << 8), None);
    assert_eq!(cpu(INTEL, 0x0001_0676, mwait, [3, 0x0002_2220], ARAT, 0), None);
    // Un Ryzen ha `mwait`, ma il sonno profondo si chiede in un altro modo.
    assert_eq!(cpu([0x10, 0x6874_7541, 0x444D_4163, 0x6974_6E65], 0x0080_0F11, mwait, [3, 0x11], ARAT, 1 << 8), None);
}

#[test]
fn si_dorme_un_centesimo_della_quiete() {
    assert_eq!([0, 150_000, 300_000, 10_000_000].map(sonno), [1, 1, 3, 8]);
    assert_eq!([0, 1_600_000, 3_000_000, 60_000_000].map(passo), [16_000, 16_000, 30_000, 64_000]);
    // Quanto dorme chi vede un fatto ogni `t` µs, a regime.
    let regime = |t| (0..20).fold(u64::MAX, |q, _| dopo(q) + t);
    // Un fotogramma ogni 16 ms, o un pacchetto ogni 50: sveglio come se lo toccassero.
    assert_eq!([16_000, 50_000].map(|t| sonno(regime(t))), [1, 1]);
    // Il cursore che lampeggia ogni mezzo secondo lascia dormire.
    assert_eq!(sonno(regime(500_000)), 8);
    assert!(sonno(dopo(u64::MAX)) >= 4);
}
