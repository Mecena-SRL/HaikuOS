//! Registri che il driver può toccare. Il resto della finestra è chiuso: in particolare gli altri
//! indirizzi DMA, e la finestra mobile sulla memoria interna è aperta solo sulle quattro parole
//! che servono all'accensione.
use haiku_nicdrv::cage::{reg, Acc, Policy, Reg};

/// Zona di registri della scheda; quella dell'MT7925.
pub const BAR_LEN: u32 = 0x10_0000;
pub const BAR_LEN_7925: u32 = 0x20_0000;

/// Finestra mobile: quale pezzo da 64 KB si vede a `WINDOW`.
pub const WINDOW_SEL: u32 = 0xfe24c;
pub const WINDOW: u32 = 0x4_0000;
/// Indirizzi interni raggiunti dalla finestra.
pub const CHIP: u32 = 0x7001_0200;
pub const REVISION: u32 = 0x7001_0204;
pub const SUBSYS_RESET: u32 = 0x1800_0140;
pub const DRIVER_OWN: u32 = 0x1806_0010;

/// A chi appartiene la scheda: 1 al suo firmware (dorme), 2 a noi; bit 2: è sua.
pub const OWN: u32 = 0xe0010;
/// Firmware: 1 pronto ai comandi, 3 in funzione.
pub const FW_STATE: u32 = 0xe00f0;
pub const PCIE_INT: u32 = 0x10188;
pub const PCIE_PM: u32 = 0x10194;
pub const REINIT: u32 = 0x02120;
/// Nell'MT7925 la finestra è un'altra, scelta coi bit alti, e l'accensione passa da registri suoi.
pub const WINDOW_SEL_7925: u32 = 0x15_5024;
pub const WINDOW_7925: u32 = 0x13_0000;
pub const SUBSYS_RESET_7925: u32 = 0xf0140;
pub const MEMORY_CTL: u32 = 0x1801_1100;
pub const DCR_7925: u32 = 0x0e800;
pub const TABLE_7925: u32 = 0x34380;
/// Velocità fisse per numero: comando, valore.
pub const RATE_GO: u32 = 0x343b0;
pub const RATE_VALUE: u32 = 0x343b8;
pub const SWDEF_MODE: u32 = 0x9f23c;

const DMA: u32 = 0xd4000;
pub const DMA_RST: u32 = DMA + 0x100;
pub const TO_HOST: u32 = DMA + 0x1f4;
pub const INT_ENABLE: u32 = DMA + 0x204;
pub const DMA_CFG: u32 = DMA + 0x208;
pub const DMA_RST_TX: u32 = DMA + 0x20c;
pub const DMA_EXT0: u32 = DMA + 0x2b0;
pub const DMA_RST_RX: u32 = DMA + 0x280;
/// Quanto può chiedere in una volta a chi sta sopra, solo nell'MT7925.
pub const DMA_EXT1: u32 = DMA + 0x2b4;
pub const DMA_PAUSE: u32 = DMA + 0x298;
pub const DMA_DELAY: u32 = DMA + 0x2f0;
pub const TX_RING: u32 = DMA + 0x300;
pub const RX_RING: u32 = DMA + 0x500;
pub const TX_PREFETCH: u32 = DMA + 0x600;
pub const RX_PREFETCH: u32 = DMA + 0x680;
/// Smistatore delle code: bit 28, si salta.
pub const SCHEDULER: u32 = 0xd6004;

/// Controllore: tabella delle stazioni, filtri, conteggi delle due bande.
pub const DCR0: u32 = 0x0f000;
pub const DCR1: u32 = 0x0f004;
pub const TABLE: u32 = 0x34230;

const fn ring(off: u32, span: u32) -> Reg {
    reg(off, 4, Acc::Dma32 { span })
}
const fn rw(off: u32, len: u32) -> Reg {
    reg(off, len, Acc::Rw)
}

pub static POLICY: Policy = Policy {
    name: "mt7921",
    regs: &[
        rw(REINIT, 4),
        rw(DCR0, 8),
        rw(PCIE_INT, 4),
        rw(PCIE_PM, 4),
        rw(0x20000, 0x5000),
        rw(TABLE, 4),
        rw(WINDOW + 0x10, 4),
        rw(WINDOW + 0x140, 4),
        rw(WINDOW + 0x200, 8),
        rw(SWDEF_MODE, 4),
        rw(0xa0000, 0x5000),
        rw(DMA_RST, 4),
        rw(TO_HOST, 4),
        rw(INT_ENABLE, 12),
        rw(DMA_EXT0, 4),
        rw(DMA_DELAY, 4),
        // Anelli: dati, caricamento del firmware, comandi; avvisi, avvisi dopo l'avvio, trame.
        ring(TX_RING, 0x1000),
        rw(TX_RING + 4, 12),
        // I comandi dell'MT7902.
        ring(TX_RING + 0xf0, 0x100),
        rw(TX_RING + 0xf4, 12),
        ring(TX_RING + 0x100, 0x100),
        rw(TX_RING + 0x104, 12),
        ring(TX_RING + 0x110, 0x100),
        rw(TX_RING + 0x114, 12),
        ring(RX_RING, 0x400),
        rw(RX_RING + 4, 12),
        ring(RX_RING + 0x20, 0x1800),
        rw(RX_RING + 0x24, 12),
        ring(RX_RING + 0x40, 0x200),
        rw(RX_RING + 0x44, 12),
        rw(TX_PREFETCH, 0x48),
        rw(RX_PREFETCH, 0x18),
        rw(SCHEDULER, 4),
        rw(OWN, 4),
        rw(FW_STATE, 4),
        rw(WINDOW_SEL, 4),
    ],
    max_faults: 0,
};

pub static POLICY_7925: Policy = Policy {
    name: "mt7925",
    regs: &[
        rw(REINIT, 4),
        rw(DCR_7925, 8),
        rw(PCIE_INT, 4),
        rw(PCIE_PM, 4),
        rw(0x20000, 0x5000),
        rw(TABLE_7925, 4),
        rw(RATE_GO, 4),
        rw(RATE_VALUE, 8),
        rw(0xa0000, 0x5000),
        rw(DMA_RST, 4),
        rw(TO_HOST, 4),
        rw(INT_ENABLE, 12),
        rw(DMA_RST_RX, 4),
        rw(DMA_PAUSE, 8),
        rw(DMA_EXT0, 8),
        rw(DMA_DELAY, 4),
        // Anelli: dati, comandi, caricamento del firmware; avvisi, trame.
        ring(TX_RING, 0x1000),
        rw(TX_RING + 4, 12),
        ring(TX_RING + 0xf0, 0x100),
        rw(TX_RING + 0xf4, 12),
        ring(TX_RING + 0x100, 0x100),
        rw(TX_RING + 0x104, 12),
        ring(RX_RING, 0x400),
        rw(RX_RING + 4, 12),
        ring(RX_RING + 0x20, 0x1800),
        rw(RX_RING + 0x24, 12),
        rw(TX_PREFETCH, 0x48),
        rw(RX_PREFETCH, 0x10),
        rw(SCHEDULER, 4),
        rw(OWN, 4),
        rw(FW_STATE, 4),
        rw(SUBSYS_RESET_7925, 4),
        rw(WINDOW_7925 + 0x200, 8),
        rw(WINDOW_7925 + 0x1100, 4),
        rw(WINDOW_SEL_7925, 4),
    ],
    max_faults: 0,
};
