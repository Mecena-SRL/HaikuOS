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
/// Da scrivere con `SCRATCH_START` prima di avviare BE200 e BE201.
pub const FUNC_SCRATCH: u32 = 0x02c;
/// `MAC_ADDR` di BE200 e BE201.
pub const MAC_ADDR_BZ: u32 = 0x030;
pub const GIO: u32 = 0x03c;
pub const CTXT_INFO_BA: u32 = 0x040;
pub const DRV_GP1_CLR: u32 = 0x05c;
pub const MBOX_SET: u32 = 0x088;
pub const HW_RF_ID: u32 = 0x09c;
pub const SHADOW_CTRL: u32 = 0x0a8;
pub const LTR_LONG: u32 = 0x0d4;
pub const LTR_LAST: u32 = 0x0dc;
pub const GIO_CHICKEN: u32 = 0x100;
/// Generazione 3: informazioni di contesto e caricatore (indirizzi da 64 bit, poi i byte).
pub const CTXT_ADDR: u32 = 0x118;
pub const LOADER_ADDR: u32 = 0x120;
pub const LOADER_SIZE: u32 = 0x128;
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
/// Cause di interrupt MSI-X, lette a interrogazione: il bit 1 dice caricatore copiato.
pub const HW_CAUSES: u32 = 0x2808;

/// Generazione 3: la scheda si avvia da sé dalle informazioni di contesto.
pub const IF_SELF_BOOT: u32 = 2;
pub const IF_HAP_WAKE: u32 = 0x0008_0000;
pub const IF_NIC_READY: u32 = 0x0040_0000;
pub const IF_PREPARE: u32 = 0x0800_0000;
pub const CAUSE_LOADER: u32 = 2;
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

/// `GP_CNTRL` di BE200 e BE201: acceso, avvio, pronto e sveglio, richiesta di restare sveglio, DMA
/// fermo e richiesta di fermarlo, reset.
pub const BZ_INIT: u32 = 1 << 6;
pub const BZ_START: u32 = 1 << 7;
pub const BZ_READY: u32 = 1 << 20;
pub const BZ_ACCESS_REQ: u32 = 1 << 21;
pub const BZ_MASTER_OFF: u32 = 1 << 28;
pub const BZ_STOP_MASTER: u32 = 1 << 29;
pub const BZ_RESET: u32 = 1 << 31;
pub const SCRATCH_START: u32 = 0x0101_0101;
/// Numero della coda dei buffer liberi nel campanello di BE200 e BE201.
pub const RX_QUEUE: u32 = 512 << 16;

/// Registri interni, dietro le finestre PRPH.
pub mod prph {
    /// Passo del chip di rete nel chipset (bit 24-27).
    pub const CNVI_CHIP: u32 = 0xa2_00b0;
    pub const HPM_DEBUG: u32 = 0xa0_3440;
    pub const HPM_GEN_CFG: u32 = 0xa0_3458;
    pub const HPM_UMAC_LTR: u32 = 0xa0_3480;
    pub const HPM_MAC_LTR: u32 = 0xa0_348c;
    pub const WPROT: u32 = 0xa0_4d00;
    pub const CHICK: u32 = 0xa0_5c00;
    pub const DOORBELL: u32 = 0xa0_5c04;
    pub const CPU_INIT_RUN: u32 = 0xa0_5c44;
}

/// Campanello dei dati della radio pronti (`prph::DOORBELL`).
pub const DOORBELL_PNVM: u32 = 1 << 20;

/// Valore da scrivere nella finestra per raggiungere `a`.
pub const fn window(a: u32) -> u32 {
    a & 0x000f_ffff | 3 << 24
}

/// Come `window` nella generazione 3, dove i registri del processore UMAC stanno 3 MB più su.
pub const fn window3(a: u32) -> u32 {
    a + 0x30_0000 | 3 << 24
}

/// Registro fuori dal processore UMAC, per intero (dalla generazione 3).
pub const fn window_far(a: u32) -> u32 {
    a | 3 << 24
}

use prph::*;

/// La scheda non riceve altri indirizzi DMA dai registri che quelli delle informazioni di
/// contesto e del caricatore; i registri interni raggiungibili sono undici. Flash, OTP e SRAM restano fuori.
pub static POLICY: Policy = Policy {
    name: "iwlwifi",
    regs: &[
        reg(HW_IF_CONFIG, 4, Acc::Rw),
        reg(INT_COALESCING, 4, Acc::Values(&[0x40])),
        reg(INT, 12, Acc::Rw),
        reg(RESET, 4, Acc::Rw),
        reg(GP_CNTRL, 4, Acc::Rw),
        reg(HW_REV, 4, Acc::Ro),
        reg(FUNC_SCRATCH, 4, Acc::Values(&[SCRATCH_START])),
        reg(MAC_ADDR_BZ, 12, Acc::Ro),
        reg(GIO, 4, Acc::Rw),
        reg(CTXT_INFO_BA, 4, Acc::Dma32 { span: 4096 }),
        reg(CTXT_INFO_BA + 4, 4, Acc::DmaHi),
        reg(DRV_GP1_CLR, 4, Acc::Bits(6)),
        reg(MBOX_SET, 4, Acc::Rw),
        reg(HW_RF_ID, 4, Acc::Ro),
        reg(SHADOW_CTRL, 4, Acc::Rw),
        reg(LTR_LONG, 4, Acc::Rw),
        reg(LTR_LAST, 4, Acc::Ro),
        reg(CTXT_ADDR, 4, Acc::Dma32 { span: 4096 }),
        reg(CTXT_ADDR + 4, 4, Acc::DmaHi),
        reg(LOADER_ADDR, 4, Acc::Dma32 { span: 0x8000 }),
        reg(LOADER_ADDR + 4, 4, Acc::DmaHi),
        reg(LOADER_SIZE, 4, Acc::Bits(0x7fff)),
        reg(GIO_CHICKEN, 4, Acc::Rw),
        reg(HPET_MEM, 4, Acc::Rw),
        reg(LINK_PWR, 4, Acc::Rw),
        reg(MAC_ADDR, 16, Acc::Ro),
        reg(PRPH_WADDR, 4, Acc::Values(&[window(HPM_DEBUG), window(HPM_GEN_CFG), window(HPM_UMAC_LTR), window(HPM_MAC_LTR), window(CHICK), window(CPU_INIT_RUN), window3(CHICK), window3(DOORBELL), window3(CPU_INIT_RUN)])),
        reg(PRPH_RADDR, 4, Acc::Values(&[window(HPM_DEBUG), window(HPM_GEN_CFG), window(WPROT), window_far(CNVI_CHIP)])),
        reg(PRPH_WDAT, 4, Acc::Rw),
        reg(PRPH_RDAT, 4, Acc::Ro),
        reg(WRPTR, 4, Acc::Bits(0x03ff_ffff)),
        reg(RX_WIDX, 4, Acc::Bits(0x1f8)),
        reg(HW_CAUSES, 4, Acc::Values(&[CAUSE_LOADER])),
    ],
    max_faults: 0,
};
