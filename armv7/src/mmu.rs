//! MMU ARMv7 a descrittori corti: 4096 sezioni da 1 MB in mappa identità. RAM di QEMU virt
//! normale in cache, schermo senza cache, il resto dispositivi non eseguibili (`board::RAM`).
use core::arch::asm;

#[repr(C, align(16384))]
struct Table([u32; 4096]);

static mut TABLE: Table = Table([0; 4096]);

/// `fb` = schermo (indirizzo, byte): normale ma fuori dalla cache, così il pannello vede i punti.
pub fn init(fb: Option<(usize, usize)>) {
    // SAFETY: un solo core, prima di accendere la MMU.
    let t = unsafe { &mut *core::ptr::addr_of_mut!(TABLE) };
    for (i, e) in t.0.iter_mut().enumerate() {
        let ram = (crate::board::RAM.0..crate::board::RAM.1).contains(&i);
        let screen = fb.is_some_and(|(b, n)| (b >> 20..=(b + n - 1) >> 20).contains(&i));
        // AP=11 (lettura e scrittura), sezione (0b10). RAM: TEX=001 C B (write-back), condivisa.
        // Dispositivi: B (device condiviso), XN.
        let attr = match (screen, ram) {
            (true, _) => 1 << 12 | 1 << 16, // TEX=001, C=B=0: normale senza cache
            (_, true) => 1 << 12 | 1 << 16 | 0b1100,
            _ => 1 << 4 | 0b0100,
        };
        *e = (i as u32) << 20 | 3 << 10 | attr | 0b10;
    }
    let base = t.0.as_ptr() as u32;
    unsafe {
        asm!(
            "mcr p15, 0, {z}, c8, c7, 0",  // TLB invalidato
            "mcr p15, 0, {z}, c7, c5, 0",  // cache istruzioni e predittore invalidati
            "mcr p15, 0, {z}, c2, c0, 2",  // TTBCR = 0: solo TTBR0
            "mcr p15, 0, {ttb}, c2, c0, 0",
            "mcr p15, 0, {dacr}, c3, c0, 0", // dominio 0: client (permessi controllati)
            "isb",
            "mrc p15, 0, {r}, c1, c0, 0",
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
