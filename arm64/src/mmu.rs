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
/// I primi `L3N` x 2 MB dell'immagine del kernel (linker.ld), a pagine da 4 KB: con la scrivania
/// testo e rodata superano i 2 MB. Oltre, la RAM resta a blocchi da 2 MB (scrivibili, non eseguibili).
const L3N: usize = 8;
static mut L3: [Table; L3N] = [EMPTY; L3N];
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
        let (l2, l3s) = (&mut *addr_of_mut!(L2), &mut *addr_of_mut!(L3));
        for (i, e) in l2.0.iter_mut().enumerate() {
            *e = 0x4000_0000 + (i as u64) * (2 << 20) | BLOCK | AF | SH_INNER | NORMAL | UXN_PXN;
        }
        let (text_end, ro_end) = (addr_of!(__text_end) as u64, addr_of!(__rodata_end) as u64);
        for (t, l3) in l3s.iter_mut().enumerate() {
            for (i, e) in l3.0.iter_mut().enumerate() {
                let a = IMAGE + (t * 512 + i) as u64 * 4096;
                let perm = if a < text_end { RO | (1 << 54) } else if a < ro_end { RO | UXN_PXN } else { UXN_PXN };
                *e = a | TABLE | AF | SH_INNER | NORMAL | perm;
            }
            l2.0[(((IMAGE >> 21) & 511) as usize) + t] = l3 as *const Table as u64 | TABLE;
        }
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
/// Codice delle app protetto da BTI (bit GP), se la CPU lo ha: lo decide `cfi_init`.
static BTI: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// CFI per le app in EL0, su ogni core: BTI (un salto indiretto nel codice dell'app deve cadere su
/// `bti`/`paciasp`) e PAC (indirizzi di ritorno firmati con la chiave IA, `key`). Ognuno solo se la
/// CPU lo ha; altrimenti le istruzioni restano NOP. Esito (BTI, PAC).
pub fn cfi_init(key: [u64; 2]) -> (bool, bool) {
    let (pfr1, isar1): (u64, u64);
    // SAFETY: registri di identificazione e di sistema a EL1.
    unsafe {
        asm!("mrs {}, S3_0_C0_C4_1", "mrs {}, S3_0_C0_C6_1", out(reg) pfr1, out(reg) isar1);
        let (bti, pac) = (pfr1 & 0xf != 0, isar1 >> 4 & 0xff != 0);
        if pac {
            let mut sctlr: u64;
            asm!("msr S3_0_C2_C1_0, {}", "msr S3_0_C2_C1_1, {}", "mrs {}, sctlr_el1", in(reg) key[0], in(reg) key[1], out(reg) sctlr);
            asm!("msr sctlr_el1, {}", "isb", in(reg) sctlr | 1 << 31); // EnIA
        }
        BTI.store(bti, core::sync::atomic::Ordering::Relaxed);
        (bti, pac)
    }
}

/// Base casuale nella zona delle app per `n` pagine (ASLR): blocco da 2 MB e pagina a caso, circa
/// 18 bit. Il caso viene dal contatore del timer (manca un generatore vero su ARM64).
pub fn aslr_base(n: usize) -> u64 {
    let c: u64;
    // SAFETY: contatore virtuale, leggibile a EL1.
    unsafe { asm!("mrs {}, cntvct_el0", out(reg) c) };
    let mut z = c.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    USER_BASE + (z & 511) * (1 << 21) + (z >> 9) % (513 - n as u64).max(1) * 4096
}

pub fn app_space(app: usize, pages: &[u64], base: u64, code: usize) -> Option<u64> {
    const TABLE: u64 = 0b11;
    const PAGE: u64 = 0b11;
    const NORMAL: u64 = 1 << 2;
    const AP_EL0_RW: u64 = 0b01 << 6;
    const AP_RO: u64 = 0b11 << 6;
    const PXN: u64 = 1 << 53;
    const UXN: u64 = 1 << 54;
    const GP: u64 = 1 << 50;
    let (k, o) = ((base >> 21) as usize & 511, (base >> 12) as usize & 511);
    if app >= MAX_APPS || base >> 30 != USER_BASE >> 30 || base & 0xfff != 0 || pages.is_empty() || o + pages.len() > 512 {
        return None;
    }
    let gp = if BTI.load(core::sync::atomic::Ordering::Relaxed) { GP } else { 0 };
    // SAFETY: tabelle dell'app `app`, mai in uso mentre si riscrivono (l'app non gira).
    unsafe {
        let (l1, l2, l3) = (&mut (*addr_of_mut!(AL1))[app], &mut (*addr_of_mut!(AL2))[app], &mut (*addr_of_mut!(AL3))[app]);
        l3.0 = [0; 512];
        for (i, &a) in pages.iter().enumerate() {
            l3.0[o + i] = a | PAGE | AF | SH_INNER | NORMAL | PXN | if i < code { AP_RO | gp } else { AP_EL0_RW | UXN };
        }
        l2.0 = [0; 512];
        l2.0[k] = l3 as *const Table as u64 | TABLE;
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
