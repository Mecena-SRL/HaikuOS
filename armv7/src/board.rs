//! Scheda: QEMU virt (predefinita) o Nexus 7 2013 "flo" (feature `flo`, APQ8064).
//! Fonti flo: base 0x80200000 per fastboot, seriale UART-DM a 0x16640000 (cavo nel jack delle
//! cuffie, 115200 8N1), registri MDP4 come nel bootloader LK; contatore e cane da guardia (indirizzi e
//! valori, non codice) da Linux (`drivers/clocksource/timer-qcom.c`, `drivers/watchdog/qcom-wdt.c`,
//! GPL-2.0). Tutto **da verificare** sul tablet.
use core::ptr::{read_volatile as rd, write_volatile as wr};

#[cfg(not(feature = "flo"))]
mod b {
    use core::arch::asm;

    pub const NAME: &str = "QEMU virt";
    const UART: usize = 0x0900_0000;

    pub fn init() {}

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

    pub fn pool(_: Option<super::Fb>) -> (usize, usize) {
        (0, 0)
    }

    /// Microsecondi dall'accensione: timer generico (CNTFRQ, CNTPCT) di Cortex-A7 e A15.
    pub fn now_us() -> u64 {
        let (f, lo, hi): (u32, u32, u32);
        unsafe {
            asm!("mrc p15, 0, {}, c14, c0, 0", out(reg) f);
            asm!("isb", "mrrc p15, 0, {}, {}, c14", out(reg) lo, out(reg) hi);
        }
        (u64::from(hi) << 32 | u64::from(lo)) * 1_000_000 / u64::from(f)
    }
}

#[cfg(feature = "flo")]
mod b {
    pub const NAME: &str = "Nexus 7 2013 (flo)";
    const RAM: core::ops::Range<usize> = 0x8000_0000..0xFFFF_FFFF;
    const UART: usize = 0x1664_0000;
    /// Orologi fermi del chip: i bit 14 e 15 sono i due della seriale.
    const STILL: usize = 0x0090_2FD0;
    const MDP: usize = 0x0510_0000;
    /// Contatori e cane da guardia del core 0.
    const TIMER: usize = 0x0208_A000;

    /// Spegne il cane da guardia, se chi avvia lo ha acceso, e fa ripartire da zero il contatore a 6,75 MHz.
    pub fn init() {
        for (at, v) in [(0x40, 0), (0x2C, 0), (0x34, 3), (0x30, 0), (0x2C, 1)] {
            unsafe { super::wr((TIMER + at) as *mut u32, v) };
        }
    }

    /// UART-DM: aspetta il trasmettitore vuoto, un carattere alla volta, con un limite. Se chi avvia l'ha
    /// lasciata senza orologio non si tocca: il processore resterebbe fermo per sempre.
    pub fn putc(c: u8) {
        unsafe {
            if super::rd(STILL as *const u32) & 3 << 14 != 0 {
                return;
            }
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
        [(0x9_0008, 0x9_0004, 0x9_000C), (0x4_0010, 0x4_0000, 0x4_0040)].into_iter().find_map(|(a, s, st)| {
            let (base, size, stride) = (r(a), r(s), r(st) & 0xFFFF);
            let (w, h) = (size & 0xFFFF, size >> 16);
            let bpp = if w > 0 { stride / w } else { 0 };
            (w >= 320 && h >= 320 && matches!(bpp, 2..=4) && RAM.contains(&base)).then_some(super::Fb { base, w, h, stride, bpp })
        })
    }

    /// RAM per la GPU, indirizzo e byte: nel kernel Android di questo tablet da 0x90000000 a 0x9FE00000 è
    /// tutta libera. Se lì c'è lo schermo se ne prende un pezzo più avanti.
    pub fn pool(fb: Option<super::Fb>) -> (usize, usize) {
        let (at, len) = (0x9000_0000, 32 << 20);
        let hit = fb.is_some_and(|f| f.base < at + len && f.base + f.stride * f.h > at);
        (if hit { at + 2 * len } else { at }, len)
    }

    /// Microsecondi da `init`. Il contatore va per conto suo: una lettura può coglierlo a metà di un
    /// cambio, due vicine no.
    pub fn now_us() -> u64 {
        /// Giri contati finora: il contatore ha 32 bit e riparte da zero ogni dieci minuti.
        static mut TURNS: u64 = 0;
        let read = || unsafe { super::rd((TIMER + 0x28) as *const u32) };
        let (mut a, mut b) = (read(), read());
        for _ in 0..10 {
            if b.wrapping_sub(a) < 64 {
                break;
            }
            (a, b) = (b, read());
        }
        // SAFETY: lavora solo il core 0, e nessuna interruzione guarda l'ora.
        unsafe {
            // Un passo indietro non conta.
            TURNS += (b.wrapping_sub(TURNS as u32) as i32).max(0) as u64;
            TURNS * 4 / 27
        }
    }
}

pub use b::{init, now_us, pool, putc, screen, NAME};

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
