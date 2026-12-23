//! MMU ARMv7 a descrittori corti: 4096 sezioni da 1 MB in mappa identità. In cache sta solo la RAM del
//! kernel; schermo e RAM della GPU, che non guarda la cache, ne restano fuori; tutto il resto, RAM
//! compresa, è un dispositivo: il processore non lo legge mai di sua iniziativa.
use core::arch::asm;
use core::ptr::addr_of;

#[repr(C, align(16384))]
struct Table([u32; 4096]);

static mut TABLE: Table = Table([0; 4096]);

extern "C" {
    static _start: u8;
    static __stack_top: u8;
}

/// Le sezioni toccate da `len` byte a `at`.
fn sections((at, len): (usize, usize)) -> core::ops::Range<usize> {
    at >> 20..(at + len).div_ceil(1 << 20)
}

/// `bare`: zone (indirizzo, byte) di RAM fuori dalla cache.
pub fn init(bare: &[(usize, usize)]) {
    let from = addr_of!(_start) as usize;
    let ours = sections((from, addr_of!(__stack_top) as usize - from));
    // SAFETY: un solo core, prima di accendere la MMU.
    let t = unsafe { &mut *core::ptr::addr_of_mut!(TABLE) };
    for (i, e) in t.0.iter_mut().enumerate() {
        // AP=11 (lettura e scrittura), sezione (0b10), TEX C B, condivisa (1 << 16), XN (1 << 4).
        let attr = if ours.contains(&i) {
            1 << 12 | 1 << 16 | 0b1100 // write-back
        } else if bare.iter().any(|&b| sections(b).contains(&i)) {
            1 << 12 | 1 << 16 | 1 << 4 // normale, senza cache
        } else {
            1 << 4 | 0b0100 // dispositivo
        };
        *e = (i as u32) << 20 | 3 << 10 | attr | 0b10;
    }
    // Ciò che chi avvia avesse lasciato in cache di quelle zone finirebbe un giorno sopra i nostri dati.
    for &(at, len) in bare {
        for line in (at..at + len).step_by(64) {
            unsafe { asm!("mcr p15, 0, {}, c7, c14, 1", in(reg) line) };
        }
    }
    let base = t.0.as_ptr() as u32;
    unsafe {
        asm!(
            "dsb",
            "mcr p15, 0, {z}, c8, c7, 0",  // TLB invalidato
            "mcr p15, 0, {z}, c7, c5, 0",  // cache istruzioni e predittore invalidati
            "mcr p15, 0, {z}, c2, c0, 2",  // TTBCR = 0: solo TTBR0
            "mcr p15, 0, {ttb}, c2, c0, 0",
            "mcr p15, 0, {dacr}, c3, c0, 0", // dominio 0: client (permessi controllati)
            "dsb",
            "isb",
            "mrc p15, 0, {r}, c1, c0, 0",
            "bic {r}, {r}, #(3 << 28)",    // TRE e AFE spenti: gli attributi sono quelli scritti sopra
            "orr {r}, {r}, {on}",
            "mcr p15, 0, {r}, c1, c0, 0",  // SCTLR: M, C, Z, I
            "isb",
            z = in(reg) 0u32,
            ttb = in(reg) base | 0b1001010, // tabella in cache write-back, condivisa
            dacr = in(reg) 1u32,
            on = in(reg) 1u32 | 1 << 2 | 1 << 11 | 1 << 12,
            r = out(reg) _,
        );
    }
}
