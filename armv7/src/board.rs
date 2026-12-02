//! Scheda: QEMU virt (predefinita) o Nexus 7 2013 "flo" (feature `flo`, APQ8064).
//! Fonti flo: base 0x80200000 per fastboot, seriale UART-DM a 0x16640000 (cavo nel jack delle
//! cuffie, 115200 8N1), registri MDP4 come nel bootloader LK. Tutto **da verificare** sul tablet.
use core::ptr::{read_volatile as rd, write_volatile as wr};

#[cfg(not(feature = "flo"))]
mod b {
    pub const NAME: &str = "QEMU virt";
    /// RAM in sezioni da 1 MB: [inizio, fine).
    pub const RAM: (usize, usize) = (0x400, 0x800);
    const UART: usize = 0x0900_0000;

    pub fn putc(c: u8) {
        // PL011: FIFO piena (bit 5) → aspetta, con un limite.
        for _ in 0..100_000 {
            if unsafe { super::rd((UART + 0x18) as *const u32) } & 1 << 5 == 0 {
                break;
            }
        }
        unsafe { super::wr(UART as *mut u32, c as u32) };
    }

    pub fn screen() -> Option<super::Fb> {
        None
    }
}

#[cfg(feature = "flo")]
mod b {
    pub const NAME: &str = "Nexus 7 2013 (flo)";
    pub const RAM: (usize, usize) = (0x800, 0x1000);
    const UART: usize = 0x1664_0000;
    const MDP: usize = 0x0510_0000;

    /// UART-DM: aspetta il trasmettitore vuoto, un carattere alla volta. Limiti ovunque: se il
    /// bootloader l'ha spento non ci si blocca (lo schermo deve comunque partire).
    pub fn putc(c: u8) {
        unsafe {
            for _ in 0..200_000 {
                if super::rd((UART + 0x08) as *const u32) & 1 << 3 != 0 {
                    break;
                }
            }
            super::wr((UART + 0x10) as *mut u32, 3 << 8); // CR: azzera TX_READY
            super::wr((UART + 0x40) as *mut u32, 1); // NCF_TX: un carattere
            super::wr((UART + 0x70) as *mut u32, c as u32); // TF
        }
    }

    /// Schermo lasciato acceso dal bootloader: DMA_P di MDP4 (come LK), altrimenti la pipe RGB1.
    /// Registri: (indirizzo, misure alto<<16|largo, passo riga).
    pub fn screen() -> Option<super::Fb> {
        let r = |o: usize| unsafe { super::rd((MDP + o) as *const u32) } as usize;
        let ram = (RAM.0 << 20)..(RAM.1 << 20);
        [(0x9_0008, 0x9_0004, 0x9_000C), (0x4_0010, 0x4_0000, 0x4_0040)].into_iter().find_map(|(a, s, st)| {
            let (base, size, stride) = (r(a), r(s), r(st) & 0xFFFF);
            let (w, h) = (size & 0xFFFF, size >> 16);
            let bpp = if w > 0 { stride / w } else { 0 };
            (w >= 320 && h >= 320 && matches!(bpp, 2..=4) && ram.contains(&base)).then_some(super::Fb { base, w, h, stride, bpp })
        })
    }
}

pub use b::{putc, screen, NAME, RAM};

/// Schermo lineare lasciato dal bootloader.
#[derive(Clone, Copy)]
pub struct Fb {
    pub base: usize,
    pub w: usize,
    pub h: usize,
    pub stride: usize,
    pub bpp: usize,
}

impl Fb {
    pub fn rect(&self, x: usize, y: usize, w: usize, h: usize, rgb: u32) {
        for yy in y..(y + h).min(self.h) {
            for xx in x..(x + w).min(self.w) {
                let p = self.base + yy * self.stride + xx * self.bpp;
                unsafe {
                    match self.bpp {
                        2 => wr(p as *mut u16, ((rgb >> 8 & 0xF800) | (rgb >> 5 & 0x7E0) | (rgb >> 3 & 0x1F)) as u16),
                        4 => wr(p as *mut u32, rgb),
                        // RGB888: tre byte, ordine B G R come in LK (**da verificare**).
                        _ => (0..3).for_each(|i| wr((p + i) as *mut u8, (rgb >> (8 * i)) as u8)),
                    }
                }
            }
        }
    }
}
