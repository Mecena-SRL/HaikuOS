//! Registri che il driver può toccare. Il resto della finestra è chiuso: in particolare gli altri
//! indirizzi DMA e la finestra sulla memoria interna, aperta solo sulle tabelle della stazione.
use haiku_nicdrv::cage::{reg, Acc, Policy, Reg};

/// Zona di registri della scheda: il controllore, la banda base e la finestra sulla memoria.
pub const BAR_LEN: u32 = 0x4_0020;

const fn dma(off: u32, span: u32) -> Reg {
    reg(off, 4, Acc::Dma32 { span })
}
const fn hi(off: u32) -> Reg {
    reg(off, 4, Acc::DmaHi)
}

pub static POLICY: Policy = Policy {
    name: "rtw89",
    regs: &[
        reg(0x0000, 0xc04, Acc::Rw),
        reg(0x0c04, 4, Acc::Values(&[0x1880_0000, 0x1880_0004, 0x1880_0008, 0x1880_000c, 0x1884_0000])),
        // PCI: comandi, anelli, indirizzi, bus della parte fisica.
        reg(0x1000, 0x3c, Acc::Rw),
        reg(0x1050, 0x34, Acc::Rw),
        reg(0x10a0, 8, Acc::Rw),
        dma(0x1100, 0x200),
        hi(0x1104),
        dma(0x1108, 0x100),
        hi(0x110c),
        dma(0x1110, 0x100),
        hi(0x1114),
        dma(0x1118, 0x100),
        hi(0x111c),
        dma(0x1120, 0x100),
        hi(0x1124),
        dma(0x1128, 0x100),
        hi(0x112c),
        dma(0x1150, 0x100),
        hi(0x1154),
        dma(0x1158, 0x100),
        hi(0x115c),
        dma(0x1160, 0x100),
        hi(0x1164),
        reg(0x11c0, 4, Acc::Rw),
        reg(0x11d8, 4, Acc::Rw),
        reg(0x1200, 0x2c, Acc::Rw),
        reg(0x13f0, 4, Acc::Rw),
        // Controllore: messaggi, memorie, code, protocollo, filtri, arbitro col Bluetooth.
        reg(0x8000, 0x8000, Acc::Rw),
        // Banda base, e per suo tramite radio e calibrazioni.
        reg(0x1_0000, 0x1_0000, Acc::Rw),
        reg(0x4_0000, 0x20, Acc::Rw),
    ],
    max_faults: 0,
};
