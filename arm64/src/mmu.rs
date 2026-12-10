//! MMU con mappatura identità, granule 4 KB: 0..1 GB device (UART, GIC), 1..2 GB RAM normale a
//! blocchi da 2 MB. W^X come su x86-64: l'immagine del kernel a pagine da 4 KB, testo eseguibile
//! e in sola lettura, rodata in sola lettura, il resto scrivibile e mai eseguibile.
use core::arch::asm;
use core::ptr::{addr_of, addr_of_mut};

#[repr(C, align(4096))]
struct Table([u64; 512]);

static mut L1: Table = Table([0; 512]);
/// RAM 1..2 GB a blocchi da 2 MB.
static mut L2: Table = Table([0; 512]);
/// I 2 MB dove inizia l'immagine del kernel (linker.ld), a pagine da 4 KB.
static mut L3: Table = Table([0; 512]);
const IMAGE: u64 = 0x4020_0000;

extern "C" {
    static __text_end: u8;
    static __rodata_end: u8;
}
/// Zona delle app (EL0): L1[2] = 2..3 GB, pagine da 4 KB, solo nelle tabelle di ogni app. Ogni app
/// ha il suo TTBR0: copia del kernel (AP=00, EL0 non accede) + la sua zona.
const MAX_APPS: usize = haiku_mk::userland::MAX_APPS;
const EMPTY: Table = Table([0; 512]);
static mut AL1: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AL2: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AL3: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
/// Inizio della zona delle app.
pub const USER_BASE: u64 = 0x8000_0000;

const BLOCK: u64 = 0b01;
const AF: u64 = 1 << 10;
const SH_INNER: u64 = 0b11 << 8;
const UXN_PXN: u64 = (1 << 54) | (1 << 53);

/// Attiva la MMU. Ritorna true se SCTLR_EL1 riporta M attivo.
pub fn enable() -> bool {
    unsafe {
        let l1 = addr_of_mut!(L1) as *mut u64;
        // Attributo 0: device nGnRnE (0x00). Attributo 1: normale write-back (0xFF).
        // Blocco 0: device, no shareability. Blocco 1 (RAM): normale, inner shareable.
        *l1.add(0) = 0x0 | BLOCK | AF | UXN_PXN;
        // RAM: EL0 non la tocca (AP=00) né la esegue (UXN). Il kernel esegue solo il suo testo.
        const NORMAL: u64 = 1 << 2;
        const RO: u64 = 0b10 << 6;
        const TABLE: u64 = 0b11;
        let (l2, l3) = (&mut *addr_of_mut!(L2), &mut *addr_of_mut!(L3));
        for (i, e) in l2.0.iter_mut().enumerate() {
            *e = 0x4000_0000 + (i as u64) * (2 << 20) | BLOCK | AF | SH_INNER | NORMAL | UXN_PXN;
        }
        let (text_end, ro_end) = (addr_of!(__text_end) as u64, addr_of!(__rodata_end) as u64);
        for (i, e) in l3.0.iter_mut().enumerate() {
            let a = IMAGE + i as u64 * 4096;
            let perm = if a < text_end { RO | (1 << 54) } else if a < ro_end { RO | UXN_PXN } else { UXN_PXN };
            *e = a | TABLE | AF | SH_INNER | NORMAL | perm;
        }
        l2.0[((IMAGE >> 21) & 511) as usize] = l3 as *const Table as u64 | TABLE;
        *l1.add(1) = l2 as *const Table as u64 | TABLE;
        let mair: u64 = 0xFF00;
        // T0SZ=25 (39 bit), TG0=4 KB, IRGN0/ORGN0=WB, SH0=inner, EPD1=1, IPS=40 bit.
        let tcr: u64 = 25 | (1 << 8) | (1 << 10) | (3 << 12) | (1 << 23) | (2 << 32);
        asm!("msr mair_el1, {}", in(reg) mair);
        asm!("msr tcr_el1, {}", in(reg) tcr);
        asm!("msr ttbr0_el1, {}", in(reg) l1 as u64);
        asm!("dsb ish", "tlbi vmalle1", "dsb ish", "ic iallu", "dsb sy", "isb");
        let mut sctlr: u64;
        asm!("mrs {}, sctlr_el1", out(reg) sctlr);
        sctlr |= (1 << 0) | (1 << 2) | (1 << 12); // M, C, I
        asm!("msr sctlr_el1, {}", "isb", in(reg) sctlr);
        let now: u64;
        asm!("mrs {}, sctlr_el1", out(reg) now);
        now & 1 == 1
    }
}

/// Spazio dell'app `app`: `pages[0]` codice (sola lettura, eseguibile da EL0), il resto dati e
/// stack (scrivibili, non eseguibili), da `USER_BASE`. Restituisce il TTBR0 dell'app.
pub fn app_space(app: usize, pages: &[u64]) -> Option<u64> {
    const TABLE: u64 = 0b11;
    const PAGE: u64 = 0b11;
    const NORMAL: u64 = 1 << 2;
    const AP_EL0_RW: u64 = 0b01 << 6;
    const AP_RO: u64 = 0b11 << 6;
    const PXN: u64 = 1 << 53;
    const UXN: u64 = 1 << 54;
    if app >= MAX_APPS || pages.is_empty() || pages.len() > 512 {
        return None;
    }
    // SAFETY: tabelle dell'app `app`, mai in uso mentre si riscrivono (l'app non gira).
    unsafe {
        let (l1, l2, l3) = (&mut (*addr_of_mut!(AL1))[app], &mut (*addr_of_mut!(AL2))[app], &mut (*addr_of_mut!(AL3))[app]);
        l3.0 = [0; 512];
        for (i, &a) in pages.iter().enumerate() {
            l3.0[i] = a | PAGE | AF | SH_INNER | NORMAL | PXN | if i < haiku_mk::userland::CODE_PAGES { AP_RO } else { AP_EL0_RW | UXN };
        }
        l2.0 = [0; 512];
        l2.0[0] = l3 as *const Table as u64 | TABLE;
        l1.0 = (*addr_of_mut!(L1)).0;
        l1.0[2] = l2 as *const Table as u64 | TABLE;
        asm!("dsb ish");
        Some(l1 as *const Table as u64)
    }
}

/// TTBR0 del kernel (senza zona delle app).
pub fn kernel_ttbr() -> u64 {
    addr_of_mut!(L1) as u64
}

/// Carica `ttbr` in TTBR0 e svuota il TLB di questo core (niente ASID).
pub fn switch(ttbr: u64) {
    // SAFETY: `ttbr` è il kernel o uno spazio d'app che mappa anche il kernel.
    unsafe { asm!("dsb ish", "msr ttbr0_el1, {}", "isb", "tlbi vmalle1", "dsb nsh", "isb", in(reg) ttbr) };
}

/// Rende visibile alle istruzioni il codice appena scritto in `[a, a+len)` (cache dati → istruzioni).
pub fn sync_icache(a: u64, len: u64) {
    // SAFETY: solo manutenzione della cache su memoria del kernel.
    unsafe {
        let mut p = a & !63;
        while p < a + len {
            asm!("dc cvau, {}", in(reg) p);
            p += 64;
        }
        asm!("dsb ish", "ic ialluis", "dsb ish", "isb");
    }
}
