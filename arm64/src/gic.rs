//! GIC di QEMU virt, versione 2 o 3: distributore 0x08000000 per entrambe, poi interfaccia CPU a
//! 0x08010000 (v2, fino a 8 core) o registri ICC_* e un ridistributore per core da 0x080A0000 (v3).
//! Con la v3 gli interrupt stanno nel gruppo 1.
use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};
use core::ptr::{read_volatile as rd, write_volatile as wr};

const GICD: usize = 0x0800_0000;
const GICC: usize = 0x0801_0000;
const GICR: usize = 0x080A_0000;
/// Fine dei ridistributori: 123 da 128 KB (`virt.c`).
const GICR_END: usize = 0x0900_0000;
/// Dentro un ridistributore: la metà coi registri degli interrupt privati.
const SGI: usize = 0x1_0000;

static V3: AtomicBool = AtomicBool::new(false);

fn v3() -> bool {
    V3.load(Ordering::Relaxed)
}

/// È un GICv3 se la CPU ha i registri di sistema (ID_AA64PFR0_EL1.GIC) e il distributore non si
/// dichiara v2 (ICPIDR2 a 0xFE8; nella v3 lì c'è 0): l'A64FX di QEMU ha i primi anche col GICv2.
/// Stessa regola in `el2_to_el1` (main.rs).
fn detect() {
    let p: u64;
    // SAFETY: registro di identificazione e registro del distributore, mappato come dispositivo.
    let v2 = unsafe {
        asm!("mrs {}, id_aa64pfr0_el1", out(reg) p, options(nomem, nostack));
        rd((GICD + 0xFE8) as *const u32) >> 4 & 0xF != 0
    };
    V3.store(p >> 24 & 0xF != 0 && !v2, Ordering::Relaxed);
}

/// Affinità di questo core come la vuole `IROUTER`: Aff3 nei bit 39:32, Aff2..0 nei 24 bassi.
pub fn affinity() -> u64 {
    let m: u64;
    // SAFETY: registro di identificazione.
    unsafe { asm!("mrs {}, mpidr_el1", out(reg) m, options(nomem, nostack)) };
    m & 0xFF_00FF_FFFF
}

/// Il ridistributore di questo core.
fn redist() -> Option<usize> {
    let a = affinity();
    let want = (a >> 32 << 24 | a & 0xFF_FFFF) as u32;
    let mut r = GICR;
    while r < GICR_END {
        // SAFETY: zona dei ridistributori, mappata come dispositivo (`mmu::enable`).
        let (lo, aff) = unsafe { (rd((r + 8) as *const u32), rd((r + 12) as *const u32)) }; // TYPER
        if aff == want {
            return Some(r);
        }
        if lo & 1 << 4 != 0 {
            break; // l'ultimo della fila
        }
        r += if lo & 1 << 1 != 0 { 4 * SGI } else { 2 * SGI }; // con le VLPI (v4) è doppio
    }
    None
}

/// Accende l'interrupt privato (PPI) `ppi` di questo core e i registri con cui li riceve.
fn cpu_v3(ppi: u32) {
    let Some(r) = redist() else { return };
    // SAFETY: ridistributore di questo core; registri ICC_* presenti (v3).
    unsafe {
        let waker = (r + 0x14) as *mut u32;
        wr(waker, rd(waker) & !(1 << 1)); // ProcessorSleep
        while rd(waker) & 1 << 2 != 0 {} // ChildrenAsleep
        let group = (r + SGI + 0x80) as *mut u32;
        wr(group, rd(group) | 1 << ppi);
        wr((r + SGI + 0x400 + ppi as usize) as *mut u8, 0x80); // IPRIORITYR
        wr((r + SGI + 0x100) as *mut u32, 1 << ppi); // ISENABLER0
        asm!(
            "mrs {t}, S3_0_C12_C12_5", // ICC_SRE_EL1.SRE
            "orr {t}, {t}, #1",
            "msr S3_0_C12_C12_5, {t}",
            "isb",
            "mov {t}, #0xFF",
            "msr S3_0_C4_C6_0, {t}", // ICC_PMR_EL1: tutte le priorità
            "mov {t}, #1",
            "msr S3_0_C12_C12_7, {t}", // ICC_IGRPEN1_EL1
            "isb",
            t = out(reg) _,
        );
    }
}

/// Abilita il distributore e l'interfaccia CPU, poi l'interrupt `id` (priorità media) per questo core.
pub fn enable_irq(id: u32) {
    detect();
    let n = id as usize;
    // SAFETY: registri del GIC, mappati come dispositivo.
    unsafe {
        if v3() {
            // Affinità (ARE) e gruppo 1; prima del resto, perché cambia il senso degli altri registri.
            wr(GICD as *mut u32, 0x13);
            while rd(GICD as *const u32) & 1 << 31 != 0 {} // RWP
            if id < 32 {
                return cpu_v3(id);
            }
            let group = (GICD + 0x80 + 4 * (n / 32)) as *mut u32;
            wr(group, rd(group) | 1 << (id % 32));
            wr((GICD + 0x400 + n) as *mut u8, 0x80);
            wr((GICD + 0x6000 + 8 * n) as *mut u64, affinity()); // IROUTER
            wr((GICD + 0x100 + 4 * (n / 32)) as *mut u32, 1 << (id % 32));
            return;
        }
        wr(GICD as *mut u32, 1); // CTLR: distributore on
        wr((GICD + 0x100 + 4 * (n / 32)) as *mut u32, 1 << (id % 32)); // ISENABLER
        wr((GICD + 0x400 + n) as *mut u8, 0x80); // IPRIORITYR
        wr((GICD + 0x800 + n) as *mut u8, 1); // ITARGETSR: CPU 0
        wr(GICC as *mut u32, 1); // CTLR CPU: on
        wr((GICC + 0x04) as *mut u32, 0xFF); // PMR: accetta tutte le priorità
    }
}

/// Interfaccia CPU di un core secondario e un suo interrupt privato (PPI, registri per core): serve
/// al timer che ferma le app in EL0 su quel core.
pub fn cpu_init(ppi: u32) {
    if v3() {
        return cpu_v3(ppi);
    }
    // SAFETY: registri del GIC, mappati come dispositivo.
    unsafe {
        wr((GICD + 0x100) as *mut u32, 1 << ppi); // ISENABLER0 di questo core
        wr((GICD + 0x400 + ppi as usize) as *mut u8, 0x80);
        wr(GICC as *mut u32, 1);
        wr((GICC + 0x04) as *mut u32, 0xFF);
    }
}

/// Legge l'id dell'interrupt attivo (IAR). Va chiuso con `eoi`.
pub fn ack() -> u32 {
    if v3() {
        let i: u64;
        // SAFETY: ICC_IAR1_EL1, presente con la v3.
        unsafe { asm!("mrs {}, S3_0_C12_C12_0", "dsb sy", out(reg) i, options(nostack)) };
        return i as u32;
    }
    // SAFETY: registro del GIC.
    unsafe { rd((GICC + 0x0C) as *const u32) }
}

pub fn eoi(iar: u32) {
    if iar & 0x3FF >= 1020 {
        return; // nessun interrupt vero da chiudere
    }
    // SAFETY: chiude l'interrupt letto da `ack` (ICC_EOIR1_EL1 con la v3).
    unsafe {
        if v3() {
            asm!("msr S3_0_C12_C12_1, {}", "isb", in(reg) iar as u64, options(nostack));
        } else {
            wr((GICC + 0x10) as *mut u32, iar);
        }
    }
}
