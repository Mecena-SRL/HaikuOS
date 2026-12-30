//! GIC versione 2 o 3, dove dice la scheda (`board.rs`): distributore, poi interfaccia CPU (v2, fino
//! a 8 core) o registri ICC_* e un ridistributore per core (v3). Con la v3 gli interrupt stanno nel
//! gruppo 1.
use core::arch::asm;
use core::ptr::{read_volatile as rd, write_volatile as wr};

use crate::board;

/// Dentro un ridistributore: la metà coi registri degli interrupt privati.
const SGI: usize = 0x1_0000;

fn v3() -> bool {
    board::get().gic.is_some_and(|g| g.v3)
}

/// Distributore; `None` se la scheda non ha un GIC che conosciamo.
fn gicd() -> Option<usize> {
    board::get().gic.map(|g| g.dist.0 as usize)
}

/// Interfaccia CPU della v2.
fn gicc() -> Option<usize> {
    board::get().gic.and_then(|g| g.cpu.first().map(|c| c.0 as usize))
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
    let gic = board::get().gic.as_ref()?;
    for &(start, len) in &gic.cpu[..] {
        let mut r = start as usize;
        while r + 2 * SGI <= (start + len) as usize {
            // SAFETY: zona dei ridistributori, mappata come dispositivo (`mmu::enable`).
            let (lo, aff) = unsafe { (rd((r + 8) as *const u32), rd((r + 12) as *const u32)) }; // TYPER
            if aff == want {
                return Some(r);
            }
            if lo & 1 << 4 != 0 {
                break; // l'ultimo della fila
            }
            r += match gic.stride as usize {
                0 if lo & 1 << 1 != 0 => 4 * SGI, // con le VLPI (v4) è doppio
                0 => 2 * SGI,
                s => s,
            };
        }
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
    let Some(d) = gicd() else { return };
    let n = id as usize;
    // SAFETY: registri del GIC, mappati come dispositivo.
    unsafe {
        if v3() {
            // Affinità (ARE) e gruppo 1; prima del resto, perché cambia il senso degli altri registri.
            wr(d as *mut u32, 0x13);
            while rd(d as *const u32) & 1 << 31 != 0 {} // RWP
            if id < 32 {
                return cpu_v3(id);
            }
            let group = (d + 0x80 + 4 * (n / 32)) as *mut u32;
            wr(group, rd(group) | 1 << (id % 32));
            wr((d + 0x400 + n) as *mut u8, 0x80);
            wr((d + 0x6000 + 8 * n) as *mut u64, affinity()); // IROUTER
            wr((d + 0x100 + 4 * (n / 32)) as *mut u32, 1 << (id % 32));
            return;
        }
        wr(d as *mut u32, 1); // CTLR: distributore on
        wr((d + 0x100 + 4 * (n / 32)) as *mut u32, 1 << (id % 32)); // ISENABLER
        wr((d + 0x400 + n) as *mut u8, 0x80); // IPRIORITYR
        wr((d + 0x800 + n) as *mut u8, 1); // ITARGETSR: CPU 0
        iface();
    }
}

/// Accende l'interfaccia CPU della v2 di questo core, a tutte le priorità.
fn iface() {
    let Some(c) = gicc() else { return };
    // SAFETY: registri del GIC, mappati come dispositivo.
    unsafe {
        wr(c as *mut u32, 1); // CTLR
        wr((c + 0x04) as *mut u32, 0xFF); // PMR
    }
}

/// Interfaccia CPU di un core secondario e un suo interrupt privato (PPI, registri per core): serve
/// al timer che ferma le app in EL0 su quel core.
pub fn cpu_init(ppi: u32) {
    if v3() {
        return cpu_v3(ppi);
    }
    let Some(d) = gicd() else { return };
    // SAFETY: registri del GIC, mappati come dispositivo.
    unsafe {
        wr((d + 0x100) as *mut u32, 1 << ppi); // ISENABLER0 di questo core
        wr((d + 0x400 + ppi as usize) as *mut u8, 0x80);
        iface();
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
    // SAFETY: registro del GIC. Senza GIC: 1023, nessun interrupt.
    gicc().map_or(0x3FF, |c| unsafe { rd((c + 0x0C) as *const u32) })
}

pub fn eoi(iar: u32) {
    if iar & 0x3FF >= 1020 {
        return; // nessun interrupt vero da chiudere
    }
    // SAFETY: chiude l'interrupt letto da `ack` (ICC_EOIR1_EL1 con la v3).
    unsafe {
        if v3() {
            asm!("msr S3_0_C12_C12_1, {}", "isb", in(reg) iar as u64, options(nostack));
        } else if let Some(c) = gicc() {
            wr((c + 0x10) as *mut u32, iar);
        }
    }
}
