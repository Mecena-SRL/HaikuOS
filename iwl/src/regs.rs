//! Registri della scheda e loro elenco chiuso per la corazza (`haiku_nicdrv::cage`).
use haiku_nicdrv::cage::{reg, Acc, Policy};

pub const HW_IF_CONFIG: u32 = 0x000;
pub const INT_COALESCING: u32 = 0x004;
pub const INT: u32 = 0x008;
pub const INT_MASK: u32 = 0x00c;
pub const FH_INT: u32 = 0x010;
pub const RESET: u32 = 0x020;
pub const GP_CNTRL: u32 = 0x024;
pub const HW_REV: u32 = 0x028;
pub const GIO: u32 = 0x03c;
pub const CTXT_INFO_BA: u32 = 0x040;
pub const DRV_GP1_CLR: u32 = 0x05c;
pub const MBOX_SET: u32 = 0x088;
pub const HW_RF_ID: u32 = 0x09c;
pub const SHADOW_CTRL: u32 = 0x0a8;
pub const LTR_LONG: u32 = 0x0d4;
pub const GIO_CHICKEN: u32 = 0x100;
pub const HPET_MEM: u32 = 0x240;
pub const LINK_PWR: u32 = 0x250;
/// Indirizzo MAC: OTP a +0 e +4, valore imposto dalla macchina a +8 e +12.
pub const MAC_ADDR: u32 = 0x380;
pub const PRPH_WADDR: u32 = 0x444;
pub const PRPH_RADDR: u32 = 0x448;
pub const PRPH_WDAT: u32 = 0x44c;
pub const PRPH_RDAT: u32 = 0x450;
/// Campanello delle code: `indice | coda << 16`.
pub const WRPTR: u32 = 0x460;
/// Indice di scrittura dell'anello dei buffer di ricezione liberi.
pub const RX_WIDX: u32 = 0x1c80;

pub const IF_HAP_WAKE: u32 = 0x0008_0000;
pub const IF_NIC_READY: u32 = 0x0040_0000;
pub const IF_PREPARE: u32 = 0x0800_0000;
pub const INT_ALIVE: u32 = 1;
pub const INT_ERR: u32 = 1 << 29 | 1 << 25;
pub const INT_FH_RX: u32 = 1 << 31;
pub const RESET_SW: u32 = 0x80;
pub const RESET_MASTER_OFF: u32 = 0x100;
pub const RESET_STOP_MASTER: u32 = 0x200;
pub const GP_CLOCK_READY: u32 = 1;
pub const GP_INIT_DONE: u32 = 4;
pub const GP_ACCESS_REQ: u32 = 8;
pub const GP_SLEEPING: u32 = 0x10;
/// Acceso = la radio può trasmettere (interruttore della macchina non premuto).
pub const GP_RADIO_ON: u32 = 0x0800_0000;

/// Registri interni, dietro le finestre PRPH.
pub mod prph {
    pub const HPM_DEBUG: u32 = 0xa0_3440;
    pub const HPM_GEN_CFG: u32 = 0xa0_3458;
    pub const HPM_UMAC_LTR: u32 = 0xa0_3480;
    pub const HPM_MAC_LTR: u32 = 0xa0_348c;
    pub const WPROT: u32 = 0xa0_4d00;
    pub const CHICK: u32 = 0xa0_5c00;
    pub const CPU_INIT_RUN: u32 = 0xa0_5c44;
}

/// Valore da scrivere nella finestra per raggiungere `a`.
pub const fn window(a: u32) -> u32 {
    a & 0x000f_ffff | 3 << 24
}

use prph::*;

/// La scheda non riceve altri indirizzi DMA dai registri che quello delle informazioni di
/// contesto; i registri interni raggiungibili sono otto. Flash, OTP e SRAM restano fuori.
pub static POLICY: Policy = Policy {
    name: "iwlwifi",
    regs: &[
        reg(HW_IF_CONFIG, 4, Acc::Rw),
        reg(INT_COALESCING, 4, Acc::Values(&[0x40])),
        reg(INT, 12, Acc::Rw),
        reg(RESET, 4, Acc::Rw),
        reg(GP_CNTRL, 4, Acc::Rw),
        reg(HW_REV, 4, Acc::Ro),
        reg(GIO, 4, Acc::Rw),
        reg(CTXT_INFO_BA, 4, Acc::Dma32 { span: 4096 }),
        reg(CTXT_INFO_BA + 4, 4, Acc::DmaHi),
        reg(DRV_GP1_CLR, 4, Acc::Bits(6)),
        reg(MBOX_SET, 4, Acc::Rw),
        reg(HW_RF_ID, 4, Acc::Ro),
        reg(SHADOW_CTRL, 4, Acc::Rw),
        reg(LTR_LONG, 4, Acc::Rw),
        reg(GIO_CHICKEN, 4, Acc::Rw),
        reg(HPET_MEM, 4, Acc::Rw),
        reg(LINK_PWR, 4, Acc::Rw),
        reg(MAC_ADDR, 16, Acc::Ro),
        reg(PRPH_WADDR, 4, Acc::Values(&[window(HPM_DEBUG), window(HPM_GEN_CFG), window(HPM_UMAC_LTR), window(HPM_MAC_LTR), window(CHICK), window(CPU_INIT_RUN)])),
        reg(PRPH_RADDR, 4, Acc::Values(&[window(HPM_DEBUG), window(HPM_GEN_CFG), window(WPROT)])),
        reg(PRPH_WDAT, 4, Acc::Rw),
        reg(PRPH_RDAT, 4, Acc::Ro),
        reg(WRPTR, 4, Acc::Bits(0x01ff_00ff)),
        reg(RX_WIDX, 4, Acc::Bits(0x1f8)),
    ],
    max_faults: 0,
};
