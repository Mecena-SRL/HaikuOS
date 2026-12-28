//! Mappa memoria E820 lasciata dal loader a 0x0A00: conteggio, poi voci da 24 byte. Comune ai kernel a 64 e 32 bit.
pub const COUNT: usize = 0x0A00;
pub const ENTRIES: usize = 0x0A10;
/// Voci della mappa lette (il loader ne copia al massimo 63, fino a 0x1000).
pub const MAX_ENTRIES: usize = 63;

/// Ogni pezzo di RAM utilizzabile (tipo 1): (inizio, byte).
pub fn each_ram(mut f: impl FnMut(u64, u64)) {
    // SAFETY: mappa lasciata dal loader, in identità.
    unsafe {
        let n = core::ptr::read_volatile(COUNT as *const u32) as usize;
        for e in (0..n.min(MAX_ENTRIES)).map(|i| ENTRIES + i * 24) {
            if core::ptr::read_volatile((e + 16) as *const u32) == 1 {
                f(core::ptr::read_volatile(e as *const u64), core::ptr::read_volatile((e + 8) as *const u64));
            }
        }
    }
}
