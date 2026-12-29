//! MMU con mappatura identità, granule 4 KB: RAM normale e dispositivi dove li mette la scheda
//! (`board.rs`), a blocchi da 1 GB e 2 MB, su 48 bit; il resto non è mappato. W^X come su x86-64: l'immagine
//! del kernel a pagine da 4 KB, testo eseguibile e in sola lettura, rodata in sola lettura, il resto
//! scrivibile e mai eseguibile.
use core::arch::asm;
use core::ptr::{addr_of, addr_of_mut};

use crate::board::Board;

#[repr(C, align(4096))]
struct Table([u64; 512]);

/// Tabelle radice, 48 bit di indirizzi: [0] quella d'avvio (kernel e device tree), [1] quella vera.
static mut ROOT: [Table; 2] = [EMPTY; 2];
/// Tabelle di sotto (512 GB a pezzi da 1 GB, 1 GB a blocchi da 2 MB), date via via; `USED` quante.
const POOLN: usize = 48;
static mut POOL: [Table; POOLN] = [EMPTY; POOLN];
static mut USED: usize = 0;
/// I primi `L3N` x 2 MB dell'immagine del kernel (linker.ld), a pagine da 4 KB: con la scrivania
/// testo e rodata superano i 2 MB. Oltre, la RAM resta a blocchi da 2 MB (scrivibili, non eseguibili).
const L3N: usize = 16;
static mut L3: [Table; L3N] = [EMPTY; L3N];

extern "C" {
    static __image_start: u8;
    static __text_end: u8;
    static __rodata_end: u8;
    static __stack_top: u8;
}
/// Zona delle app (EL0): 1 GB a pagine da 4 KB, solo nelle tabelle di ogni app. Ogni app ha il suo
/// TTBR0: copia del kernel (AP=00, EL0 non accede) + la sua zona.
const MAX_APPS: usize = haiku_mk::userland::MAX_APPS;
const EMPTY: Table = Table([0; 512]);
static mut AL0: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AL1: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AL2: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
static mut AL3: [Table; MAX_APPS] = [EMPTY; MAX_APPS];
/// Inizio della zona delle app, lontano dalla RAM e dai dispositivi delle schede. Le app di prova
/// (user.rs) lo hanno scritto dentro. Quel GB non si mappa mai altrimenti.
pub const USER_BASE: u64 = 0x60_8000_0000;

/// Fine degli indirizzi.
const TOP: u64 = 1 << 48;
const GB: u64 = 1 << 30;
const MB2: u64 = 2 << 20;
const BLOCK: u64 = 0b01;
const TABLE: u64 = 0b11;
const AF: u64 = 1 << 10;
const SH_INNER: u64 = 0b11 << 8;
const UXN_PXN: u64 = (1 << 54) | (1 << 53);
const NORMAL: u64 = 1 << 2;
/// Attributo 0: device nGnRnE, no shareability. Attributo 1: normale write-back, inner shareable.
const DEVICE: u64 = AF | UXN_PXN;
/// Attributo 2: normale senza cache, per lo schermo (le scritture si raggruppano).
const SCREEN: u64 = AF | SH_INNER | 2 << 2 | UXN_PXN;
/// Oltre, una finestra PCI non si mappa: otto tabelle.
const WINDOW: u64 = 4 << 40;
const RAM: u64 = AF | SH_INNER | NORMAL | UXN_PXN;

/// Indirizzo a cui il kernel è stato caricato.
pub fn image() -> u64 {
    addr_of!(__image_start) as u64
}

/// La tabella sotto la voce `e`, nuova se non c'è; un blocco grande si divide in pezzi da `step` byte.
/// `None` a tabelle finite.
///
/// # Safety
/// `e` sta in una tabella che nessun core sta usando.
unsafe fn below(e: &mut u64, step: u64) -> Option<&'static mut Table> {
    if *e & 0b11 != TABLE {
        let n = addr_of_mut!(USED);
        let t = &mut *(addr_of_mut!(POOL) as *mut Table).add((*n < POOLN).then_some(*n)?);
        *n += 1;
        for (i, d) in t.0.iter_mut().enumerate() {
            *d = if *e == 0 { 0 } else { *e + i as u64 * step };
        }
        *e = t as *const Table as u64 | TABLE;
    }
    Some(&mut *((*e & 0xFFFF_FFFF_F000) as *mut Table))
}

/// Descrittore del GB che contiene `a`. `None` oltre i 48 bit, nella zona delle app o a tabelle finite.
///
/// # Safety
/// Come `below`.
unsafe fn giga(root: &mut Table, a: u64) -> Option<&'static mut u64> {
    if a >= TOP || a / GB == USER_BASE / GB {
        return None;
    }
    Some(&mut below(&mut root.0[(a >> 39) as usize], 0)?.0[(a / GB % 512) as usize])
}

/// Descrittore del blocco da 2 MB che contiene `a`.
///
/// # Safety
/// Come `below`.
unsafe fn block(root: &mut Table, a: u64) -> Option<&'static mut u64> {
    Some(&mut below(giga(root, a)?, MB2)?.0[(a / MB2 % 512) as usize])
}

/// Mappa con `attr` i blocchi da 2 MB toccati da `(a, len)`, a GB interi dove si può; con `attr` 0 li
/// toglie.
///
/// # Safety
/// Come `below`.
unsafe fn map(root: &mut Table, (a, len): (u64, u64), attr: u64) {
    let end = a.saturating_add(len).min(TOP);
    let mut p = a / MB2 * MB2;
    while p < end {
        let Some(g) = giga(root, p) else {
            p = (p / GB + 1) * GB;
            continue;
        };
        if attr != 0 && *g == 0 && p % GB == 0 && p + GB <= end {
            *g = p | attr | BLOCK;
            p += GB;
            continue;
        }
        if let Some(e) = block(root, p) {
            *e = if attr == 0 { 0 } else { p | attr | BLOCK };
        }
        p += MB2;
    }
}

/// Mappa la RAM: solo i blocchi che ci stanno interi.
///
/// # Safety
/// Come `below`.
unsafe fn map_ram(root: &mut Table, (a, len): (u64, u64)) {
    let (from, end) = (a.div_ceil(MB2) * MB2, a.saturating_add(len) / MB2 * MB2);
    map(root, (from, end.saturating_sub(from)), RAM);
}

/// Mappa d'avvio: il kernel (tutto scrivibile ed eseguibile, per poco) e il device tree `dtb`.
pub fn early(dtb: Option<(u64, u64)>) {
    // SAFETY: un core solo, MMU spenta: le tabelle non sono in uso.
    unsafe {
        let root = &mut *(addr_of_mut!(ROOT) as *mut Table);
        if let Some(d) = dtb {
            map(root, d, RAM);
        }
        // Dopo: un blocco in comune col device tree resta eseguibile.
        map(root, (image(), addr_of!(__stack_top) as u64 - image()), RAM & !(1 << 53));
        on(root);
    }
}

/// Passa alla mappa della scheda. Ritorna true se SCTLR_EL1 riporta M attivo.
pub fn enable(b: &Board) -> bool {
    // SAFETY: un core solo; questa radice non è ancora in uso.
    unsafe {
        let root = &mut *(addr_of_mut!(ROOT) as *mut Table).add(1);
        b.ram.iter().for_each(|&r| map_ram(root, r));
        // Prima di kernel e device tree: un blocco in comune con loro resta con le cache.
        if let Some(s) = &b.screen {
            map(root, (s.base, s.stride as u64 * s.h as u64), SCREEN);
        }
        // Memoria del firmware: nemmeno le letture speculative ci devono arrivare.
        b.hidden.iter().for_each(|&h| map(root, h, 0));
        let dtb = crate::board::dtb();
        map(root, (dtb.as_ptr() as u64, dtb.len() as u64), RAM);
        if let Some(g) = &b.gic {
            map(root, g.dist, DEVICE);
            g.cpu.iter().for_each(|&c| map(root, c, DEVICE));
        }
        let small = b.uart.iter().map(|u| u.base).chain(b.fwcfg).chain(b.virtio.iter().copied());
        small.for_each(|a| map(root, (a, 0x200), DEVICE));
        // Il PCI lo guarda solo chi cerca schede: la scrivania.
        if let Some(p) = b.pci.filter(|_| cfg!(feature = "desk")) {
            map(root, p.ecam, DEVICE);
            p.mem.iter().for_each(|m| map(root, (m.1, m.2.min(WINDOW)), DEVICE));
        }
        // RAM: EL0 non la tocca (AP=00) né la esegue (UXN). Il kernel esegue solo il suo testo.
        const RO: u64 = 0b10 << 6;
        let (start, text_end, ro_end) = (image() / MB2 * MB2, addr_of!(__text_end) as u64, addr_of!(__rodata_end) as u64);
        map(root, (image(), addr_of!(__stack_top) as u64 - image()), RAM);
        for t in 0..L3N {
            let l3 = &mut *(addr_of_mut!(L3) as *mut Table).add(t);
            let at = start + t as u64 * MB2;
            // Oltre la fine della RAM (macchina piccola) il blocco non c'è, e resta così.
            let Some(e) = block(root, at).filter(|e| **e != 0) else { continue };
            for (i, d) in l3.0.iter_mut().enumerate() {
                let a = at + i as u64 * 4096;
                let perm = if a < image() || a >= ro_end { UXN_PXN } else if a < text_end { RO | (1 << 54) } else { RO | UXN_PXN };
                *d = a | TABLE | AF | SH_INNER | NORMAL | perm;
            }
            *e = l3 as *const Table as u64 | TABLE;
        }
        on(root)
    }
}

/// Accende la MMU con la radice `root`. Se era già accesa si spegne un momento: lo stesso indirizzo
/// cambia misura del blocco, e il TLB non deve mai avere le due versioni insieme.
///
/// # Safety
/// `root` mappa il kernel.
unsafe fn on(root: &Table) -> bool {
    let mair: u64 = 0x44_FF00;
    let pa: u64;
    asm!("mrs {}, id_aa64mmfr0_el1", out(reg) pa);
    // T0SZ=16 (48 bit), TG0=4 KB, IRGN0/ORGN0=WB, SH0=inner, EPD1=1, IPS=quanto sa la CPU (al più 48 bit).
    let tcr: u64 = 16 | (1 << 8) | (1 << 10) | (3 << 12) | (1 << 23) | (pa & 0xF).min(5) << 32;
    let now: u64;
    asm!(
        "dsb ish",
        "mrs {s}, sctlr_el1",
        "bic {s}, {s}, #1", // M
        "msr sctlr_el1, {s}",
        "isb",
        "msr mair_el1, {mair}",
        "msr tcr_el1, {tcr}",
        "msr ttbr0_el1, {root}",
        "isb",
        "tlbi vmalle1",
        "dsb ish",
        "ic iallu",
        "dsb sy",
        "isb",
        "orr {s}, {s}, #0x1", // M
        "orr {s}, {s}, #0x4", // C
        "orr {s}, {s}, #0x1000", // I
        "msr sctlr_el1, {s}",
        "isb",
        "mrs {s}, sctlr_el1",
        s = out(reg) now,
        mair = in(reg) mair,
        tcr = in(reg) tcr,
        root = in(reg) root as *const Table as u64,
    );
    now & 1 == 1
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
    const PAGE: u64 = 0b11;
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
        let (l0, l1, l2, l3) = (&mut (*addr_of_mut!(AL0))[app], &mut (*addr_of_mut!(AL1))[app], &mut (*addr_of_mut!(AL2))[app], &mut (*addr_of_mut!(AL3))[app]);
        l3.0 = [0; 512];
        for (i, &a) in pages.iter().enumerate() {
            l3.0[o + i] = a | PAGE | AF | SH_INNER | NORMAL | PXN | if i < code { AP_RO | gp } else { AP_EL0_RW | UXN };
        }
        l2.0 = [0; 512];
        l2.0[k] = l3 as *const Table as u64 | TABLE;
        // Come il kernel, tranne i primi 512 GB: gli stessi più la zona dell'app.
        l0.0 = (*addr_of_mut!(ROOT))[1].0;
        l1.0 = below(&mut (*addr_of_mut!(ROOT))[1].0[0], 0)?.0;
        l1.0[(USER_BASE / GB) as usize] = l2 as *const Table as u64 | TABLE;
        l0.0[0] = l1 as *const Table as u64 | TABLE;
        asm!("dsb ish");
        Some(l0 as *const Table as u64)
    }
}

/// Spazio dell'app grande (`x86.rs`): `blocks` blocchi da 2 MB da `pa` in `USER_BASE`, i primi `code` di sola lettura ed
/// eseguibili da EL0, gli altri scrivibili. Usa le tabelle dell'app 0, che gli altri non toccano.
#[cfg(feature = "x86")]
pub fn big_space(pa: u64, blocks: usize, code: usize) -> Option<u64> {
    const AP_EL0_RW: u64 = 0b01 << 6;
    const AP_RO: u64 = 0b11 << 6;
    if blocks > 512 || pa % MB2 != 0 {
        return None;
    }
    // SAFETY: tabelle non in uso mentre si riscrivono.
    unsafe {
        let (l0, l1, l2) = (&mut (*addr_of_mut!(AL0))[0], &mut (*addr_of_mut!(AL1))[0], &mut (*addr_of_mut!(AL2))[0]);
        l2.0 = [0; 512];
        for i in 0..blocks {
            let perm = if i < code { AP_RO } else { AP_EL0_RW | 1 << 54 };
            l2.0[i] = (pa + i as u64 * MB2) | BLOCK | AF | SH_INNER | NORMAL | 1 << 53 | perm;
        }
        l0.0 = (*addr_of_mut!(ROOT))[1].0;
        l1.0 = below(&mut (*addr_of_mut!(ROOT))[1].0[0], 0)?.0;
        l1.0[(USER_BASE / GB) as usize] = l2 as *const Table as u64 | TABLE;
        l0.0[0] = l1 as *const Table as u64 | TABLE;
        asm!("dsb ish");
        Some(l0 as *const Table as u64)
    }
}

/// Il blocco `i` dell'app grande passa a eseguibile (e di sola lettura) o torna scrivibile (e non eseguibile): mai insieme.
#[cfg(feature = "x86")]
pub fn big_exec(i: usize, on: bool) {
    const PERM: u64 = 0b11 << 6 | 1 << 54;
    // SAFETY: tabella dell'app 0, l'app grande, ferma nella sua chiamata su questo core.
    unsafe {
        let e = &mut (*addr_of_mut!(AL2))[0].0[i & 511];
        let pa = *e & 0x0000_FFFF_FFE0_0000;
        if on {
            sync_icache(pa, MB2);
        }
        *e = *e & !PERM | if on { 0b11 << 6 } else { 0b01 << 6 | 1 << 54 };
        asm!("dsb ishst", "tlbi vmalle1", "dsb nsh", "isb");
    }
}

/// TTBR0 del kernel (senza zona delle app).
pub fn kernel_ttbr() -> u64 {
    // SAFETY: solo l'indirizzo.
    unsafe { addr_of!((*addr_of!(ROOT))[1]) as u64 }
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
