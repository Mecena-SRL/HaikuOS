//! Realtek RTL8111/8168 (famiglie 8168g e 8168h), senza I/O: la logica di avvio, i registri e gli
//! anelli di descrittori. Il kernel passa l'accesso ai registri (`Hw`) e una regione DMA.
//!
//! Riscritto da `drivers/net/ethernet/realtek/r8169_main.c` di Linux v6.8 (GPL-2.0-only: si sono
//! letti registri, ordine delle scritture e valori; il codice è nostro). Letto il 21/12/2026.
//! Chip gestiti: XID 0x4c0 (8168g_1, VER_40), 0x509 (8168g_2, VER_42/43), 0x541 (8168h_1, VER_46/48),
//! cioè le RTL8111G/GUS/H delle schede madri recenti. Gli altri 8168 (b, c, d, e, f, ep) hanno altre
//! sequenze di avvio e **non** sono gestiti: `init` risponde `Error::UnsupportedChip(xid)`.
//!
//! Non fatto, rispetto a Linux (`r8169_phy_config.c`): le regolazioni del PHY per revisione e il
//! firmware del PHY (linux-firmware `rtl_nic`); ASPM resta spento. Mai provato su scheda vera
//! (QEMU non emula la RTL8168): **da verificare**.
#![cfg_attr(not(test), no_std)]

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

/// Registri (offset in byte da BAR di memoria).
pub mod reg {
    pub const MAC0: usize = 0x00;
    pub const MAR0: usize = 0x08;
    pub const TX_DESC_LO: usize = 0x20;
    pub const TX_DESC_HI: usize = 0x24;
    pub const CHIP_CMD: usize = 0x37;
    pub const TX_POLL: usize = 0x38;
    pub const INTR_MASK: usize = 0x3C;
    pub const INTR_STATUS: usize = 0x3E;
    pub const TX_CONFIG: usize = 0x40;
    pub const RX_CONFIG: usize = 0x44;
    pub const CFG9346: usize = 0x50;
    pub const CONFIG3: usize = 0x54;
    pub const PHYAR: usize = 0x60;
    pub const CSIDR: usize = 0x64;
    pub const CSIAR: usize = 0x68;
    pub const PHY_STATUS: usize = 0x6C;
    pub const EPHYAR: usize = 0x80;
    pub const ERIDR: usize = 0x70;
    pub const ERIAR: usize = 0x74;
    pub const OCPDR: usize = 0xB0;
    pub const GPHY_OCP: usize = 0xB8;
    pub const RX_MAX_SIZE: usize = 0xDA;
    pub const DLLPR: usize = 0xD0;
    pub const CPLUS_CMD: usize = 0xE0;
    pub const INTR_MITIGATE: usize = 0xE2;
    pub const RX_DESC_LO: usize = 0xE4;
    pub const RX_DESC_HI: usize = 0xE8;
    pub const MAX_TX_PACKET: usize = 0xEC;
    pub const MISC: usize = 0xF0;
    pub const MISC_1: usize = 0xF2;
    pub const EEE_LED: usize = 0x1B;
}

const CMD_RESET: u8 = 0x10;
const CMD_RX_EN: u8 = 0x08;
const CMD_TX_EN: u8 = 0x04;
const NPQ: u8 = 0x40;
const CFG_UNLOCK: u8 = 0xC0;
const CFG_LOCK: u8 = 0x00;
const FLAG: u32 = 0x8000_0000;
const OWN: u32 = 1 << 31;
const RING_END: u32 = 1 << 30;
const FIRST: u32 = 1 << 29;
const LAST: u32 = 1 << 28;
const RX_RES: u32 = 1 << 21;
const OCP_STD_PHY_BASE: u16 = 0xA400;
const EARLY_SIZE: u8 = 0x27;
const RXDV_GATED_EN: u32 = 1 << 19;
const TXCFG_AUTO_FIFO: u32 = 1 << 7;
/// RxConfig per 8168g/h (VER_40..53): RX128_INT_EN | RX_MULTI_EN | RX_DMA_BURST | RX_EARLY_OFF.
const RX_CONFIG_G: u32 = 1 << 15 | 1 << 14 | 7 << 8 | 1 << 11;
const TX_CONFIG_G: u32 = 7 << 8 | 3 << 24 | TXCFG_AUTO_FIFO;
const ACCEPT_OK: u32 = 0x0F;
const ACCEPT_BROADCAST: u32 = 0x08;
const ACCEPT_MULTICAST: u32 = 0x04;
const ACCEPT_MY_PHYS: u32 = 0x02;

pub const RX_N: usize = 64;
pub const TX_N: usize = 32;
pub const BUF: usize = 2048;
/// Dimensione della regione DMA: anello RX, anello TX (256 byte allineati), poi i buffer.
pub const REGION: usize = RX_N * 16 + TX_N * 16 + (RX_N + TX_N) * BUF;
const RX_RING: usize = 0;
const TX_RING: usize = RX_N * 16;
const RX_BUFS: usize = RX_N * 16 + TX_N * 16;
const TX_BUFS: usize = RX_BUFS + RX_N * BUF;

/// Accesso ai registri e al tempo, fornito dal kernel.
pub trait Hw {
    fn r8(&mut self, o: usize) -> u8;
    fn r16(&mut self, o: usize) -> u16;
    fn r32(&mut self, o: usize) -> u32;
    fn w8(&mut self, o: usize, v: u8);
    fn w16(&mut self, o: usize, v: u16);
    fn w32(&mut self, o: usize, v: u32);
    fn delay_us(&mut self, us: u32);
    fn now_us(&mut self) -> u64;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// XID letto da TxConfig (bit 30:20 e 6:2... `(TxConfig >> 20) & 0xfcf`): chip non gestito.
    UnsupportedChip(u16),
    ResetTimeout,
    /// L'accesso a un registro indiretto (PHY, ERI, CSI, EPHY, OCP) non è finito in tempo.
    IndirectTimeout(usize),
    /// Regione DMA non allineata a 256 byte.
    Misaligned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// RTL8168g, VER_40.
    G1,
    /// RTL8168gu, VER_42 (gigabit) e VER_43.
    G2,
    /// RTL8168h, VER_46 (gigabit) e VER_48.
    H1,
}

/// `xid` = `(TxConfig >> 20) & 0xfcf`; `gmii` = la scheda ha il PHY gigabit (tutte le 8168 PCIe).
pub fn chip_from_xid(xid: u16) -> Result<Chip, Error> {
    match xid & 0x7cf {
        0x4c0 => Ok(Chip::G1),
        0x509 => Ok(Chip::G2),
        0x541 => Ok(Chip::H1),
        _ => Err(Error::UnsupportedChip(xid)),
    }
}

/// Regione DMA: indirizzo visto dalla CPU e indirizzo visto dalla scheda.
#[derive(Clone, Copy)]
pub struct Mem {
    pub virt: *mut u8,
    pub phys: u64,
}

pub struct Rtl<H: Hw> {
    hw: H,
    pub chip: Chip,
    pub mac: [u8; 6],
    mem: Mem,
    func: u32,
    ocp_base: u16,
    rx_next: usize,
    tx_next: usize,
}

struct Ephy(u8, u16, u16);

impl<H: Hw> Rtl<H> {
    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }

    fn wait(&mut self, us_total: u32, step: u32, mut done: impl FnMut(&mut H) -> bool) -> bool {
        let mut t = 0;
        while t <= us_total {
            if done(&mut self.hw) {
                return true;
            }
            self.hw.delay_us(step);
            t += step;
        }
        false
    }

    // ---- accessi indiretti (Linux: rtl_eri_*, r8168_*_ocp_*, rtl_ephy_*, rtl_csi_*) ----

    fn eri_write(&mut self, addr: u32, mask: u32, val: u32) -> Result<(), Error> {
        self.hw.w32(reg::ERIDR, val);
        // ERIAR_WRITE_CMD | ERIAR_EXGMAC (tipo 0) | maschera << 12 | indirizzo
        self.hw.w32(reg::ERIAR, FLAG | mask << 12 | addr);
        if self.wait(10_000, 100, |h| h.r32(reg::ERIAR) & FLAG == 0) { Ok(()) } else { Err(Error::IndirectTimeout(reg::ERIAR)) }
    }

    fn eri_read(&mut self, addr: u32) -> Result<u32, Error> {
        self.hw.w32(reg::ERIAR, 0xF << 12 | addr);
        if self.wait(10_000, 100, |h| h.r32(reg::ERIAR) & FLAG != 0) { Ok(self.hw.r32(reg::ERIDR)) } else { Err(Error::IndirectTimeout(reg::ERIAR)) }
    }

    fn eri_w0w1(&mut self, addr: u32, set: u32, clear: u32) -> Result<(), Error> {
        let v = self.eri_read(addr)?;
        self.eri_write(addr, 0xF, (v & !clear) | set)
    }

    fn mac_ocp_write(&mut self, reg_: u32, data: u16) {
        self.hw.w32(reg::OCPDR, FLAG | reg_ << 15 | data as u32);
    }

    fn mac_ocp_read(&mut self, reg_: u32) -> u16 {
        self.hw.w32(reg::OCPDR, reg_ << 15);
        self.hw.r32(reg::OCPDR) as u16
    }

    fn mac_ocp_modify(&mut self, reg_: u32, mask: u16, set: u16) {
        let v = self.mac_ocp_read(reg_);
        self.mac_ocp_write(reg_, (v & !mask) | set);
    }

    fn phy_ocp_write(&mut self, reg_: u32, data: u16) -> Result<(), Error> {
        self.hw.w32(reg::GPHY_OCP, FLAG | reg_ << 15 | data as u32);
        if self.wait(250, 10, |h| h.r32(reg::GPHY_OCP) & FLAG == 0) { Ok(()) } else { Err(Error::IndirectTimeout(reg::GPHY_OCP)) }
    }

    fn phy_ocp_read(&mut self, reg_: u32) -> Result<u16, Error> {
        self.hw.w32(reg::GPHY_OCP, reg_ << 15);
        if self.wait(250, 10, |h| h.r32(reg::GPHY_OCP) & FLAG != 0) { Ok(self.hw.r32(reg::GPHY_OCP) as u16) } else { Err(Error::IndirectTimeout(reg::GPHY_OCP)) }
    }

    /// `r8168g_mdio_write`: il registro 0x1f sceglie la pagina, il resto passa dall'OCP del PHY.
    fn mdio_write(&mut self, r: u8, v: u16) -> Result<(), Error> {
        if r == 0x1F {
            self.ocp_base = if v != 0 { v << 4 } else { OCP_STD_PHY_BASE };
            return Ok(());
        }
        let r = if self.ocp_base != OCP_STD_PHY_BASE { r - 0x10 } else { r };
        let a = self.ocp_base as u32 + r as u32 * 2;
        self.phy_ocp_write(a, v)
    }

    fn mdio_read(&mut self, r: u8) -> Result<u16, Error> {
        if r == 0x1F {
            return Ok(if self.ocp_base == OCP_STD_PHY_BASE { 0 } else { self.ocp_base >> 4 });
        }
        let r = if self.ocp_base != OCP_STD_PHY_BASE { r - 0x10 } else { r };
        let a = self.ocp_base as u32 + r as u32 * 2;
        self.phy_ocp_read(a)
    }

    fn phy_read_paged(&mut self, page: u16, r: u8) -> Result<u16, Error> {
        let old = self.mdio_read(0x1F)?;
        self.mdio_write(0x1F, page)?;
        let v = self.mdio_read(r);
        self.mdio_write(0x1F, old)?;
        v
    }

    fn ephy_init(&mut self, table: &[Ephy]) -> Result<(), Error> {
        for Ephy(off, mask, bits) in table {
            self.hw.w32(reg::EPHYAR, (*off as u32 & 0x1F) << 16);
            if !self.wait(1000, 10, |h| h.r32(reg::EPHYAR) & FLAG != 0) {
                return Err(Error::IndirectTimeout(reg::EPHYAR));
            }
            let v = (self.hw.r32(reg::EPHYAR) as u16 & !mask) | bits;
            self.hw.w32(reg::EPHYAR, FLAG | v as u32 | (*off as u32 & 0x1F) << 16);
            if !self.wait(1000, 10, |h| h.r32(reg::EPHYAR) & FLAG == 0) {
                return Err(Error::IndirectTimeout(reg::EPHYAR));
            }
            self.hw.delay_us(10);
        }
        Ok(())
    }

    fn csi_read(&mut self, addr: u32) -> Result<u32, Error> {
        self.hw.w32(reg::CSIAR, (addr & 0xFFF) | self.func << 16 | 0xF000);
        if self.wait(1000, 10, |h| h.r32(reg::CSIAR) & FLAG != 0) { Ok(self.hw.r32(reg::CSIDR)) } else { Err(Error::IndirectTimeout(reg::CSIAR)) }
    }

    fn csi_write(&mut self, addr: u32, v: u32) -> Result<(), Error> {
        self.hw.w32(reg::CSIDR, v);
        self.hw.w32(reg::CSIAR, FLAG | (addr & 0xFFF) | 0xF000 | self.func << 16);
        if self.wait(1000, 10, |h| h.r32(reg::CSIAR) & FLAG == 0) { Ok(()) } else { Err(Error::IndirectTimeout(reg::CSIAR)) }
    }

    // ---- avvio ----

    /// Configurazione comune 8168g (`rtl_hw_start_8168g`), valori letti da Linux v6.8.
    fn start_g(&mut self) -> Result<(), Error> {
        // rtl_set_fifo_size(0x08, 0x10, 0x02, 0x06)
        self.eri_write(0xC8, 0xF, 8 << 16 | 2)?;
        self.eri_write(0xE8, 0xF, 0x10 << 16 | 6)?;
        // rtl8168g_set_pause_thresholds(0x38, 0x48)
        self.eri_write(0xCC, 0x1, 0x38)?;
        self.eri_write(0xD0, 0x1, 0x48)?;
        self.aspm_latency()?;
        self.reset_packet_filter()?;
        Ok(())
    }

    /// `rtl_set_def_aspm_entry_latency`: 0x27 a 0x70f dello spazio di configurazione, via CSI
    /// (il kernel non ha l'accesso esteso ECAM).
    fn aspm_latency(&mut self) -> Result<(), Error> {
        let csi = self.csi_read(0x70C)? & 0x00FF_FFFF;
        self.csi_write(0x70C, csi | 0x27 << 24)
    }

    fn reset_packet_filter(&mut self) -> Result<(), Error> {
        self.eri_w0w1(0xDC, 0, 1)?;
        self.eri_w0w1(0xDC, 1, 0)
    }

    fn rxdv_gate_off(&mut self) {
        let v = self.hw.r32(reg::MISC);
        self.hw.w32(reg::MISC, v & !RXDV_GATED_EN);
    }

    fn eee_mac(&mut self) -> Result<(), Error> {
        let v = self.hw.r8(reg::EEE_LED);
        self.hw.w8(reg::EEE_LED, v & !0x07);
        self.eri_w0w1(0x1B0, 0x0003, 0)
    }

    fn l2l3_off(&mut self) {
        let v = self.hw.r8(reg::CONFIG3);
        self.hw.w8(reg::CONFIG3, v & !0x02);
    }

    /// Parte comune a g_1, g_2 e h_1 dopo la tabella EPHY (Linux: dentro `rtl_hw_start_8168g`).
    fn g_tail(&mut self) -> Result<(), Error> {
        self.eri_write(0x2F8, 0x3, 0x1D8F)?;
        self.rxdv_gate_off();
        self.eri_write(0xC0, 0x3, 0)?;
        self.eri_write(0xB8, 0x3, 0)?;
        self.eee_mac()?;
        self.eri_w0w1(0x2FC, 0x01, 0x06)?;
        self.eri_w0w1(0x1B0, 0, 1 << 12)?;
        self.l2l3_off();
        Ok(())
    }

    fn hw_config(&mut self) -> Result<(), Error> {
        match self.chip {
            Chip::G1 => {
                self.start_g()?;
                self.g_tail()?;
                self.ephy_init(&[Ephy(0x00, 0x0008, 0), Ephy(0x0C, 0x3FF0, 0x0820), Ephy(0x1E, 0, 0x0001), Ephy(0x19, 0x8000, 0)])
            }
            Chip::G2 => {
                self.start_g()?;
                self.g_tail()?;
                self.ephy_init(&[
                    Ephy(0x00, 0x0008, 0),
                    Ephy(0x0C, 0x3FF0, 0x0820),
                    Ephy(0x19, 0xFFFF, 0x7C00),
                    Ephy(0x1E, 0xFFFF, 0x20EB),
                    Ephy(0x0D, 0xFFFF, 0x1666),
                    Ephy(0x00, 0xFFFF, 0x10A3),
                    Ephy(0x06, 0xFFFF, 0xF050),
                    Ephy(0x04, 0x0000, 0x0010),
                    Ephy(0x1D, 0x4000, 0),
                ])
            }
            Chip::H1 => {
                self.ephy_init(&[
                    Ephy(0x1E, 0x0800, 0x0001),
                    Ephy(0x1D, 0x0000, 0x0800),
                    Ephy(0x05, 0xFFFF, 0x2089),
                    Ephy(0x06, 0xFFFF, 0x5881),
                    Ephy(0x04, 0xFFFF, 0x854A),
                    Ephy(0x01, 0xFFFF, 0x068B),
                ])?;
                self.eri_write(0xC8, 0xF, 8 << 16 | 2)?;
                self.eri_write(0xE8, 0xF, 0x10 << 16 | 6)?;
                self.eri_write(0xCC, 0x1, 0x38)?;
                self.eri_write(0xD0, 0x1, 0x48)?;
                self.aspm_latency()?;
                self.reset_packet_filter()?;
                self.eri_w0w1(0xDC, 0x001C, 0)?;
                self.eri_write(0x5F0, 0x3, 0x4F87)?;
                self.rxdv_gate_off();
                self.eri_write(0xC0, 0x3, 0)?;
                self.eri_write(0xB8, 0x3, 0)?;
                self.eee_mac()?;
                let v = self.hw.r8(reg::DLLPR);
                self.hw.w8(reg::DLLPR, v & !(1 << 6)); // PFM_EN
                let v = self.hw.r8(reg::MISC_1);
                self.hw.w8(reg::MISC_1, v & !(1 << 6)); // PFM_D3COLD_EN
                let v = self.hw.r8(reg::DLLPR);
                self.hw.w8(reg::DLLPR, v & !(1 << 7)); // TX_10M_PS_EN
                self.eri_w0w1(0x1B0, 0, 1 << 12)?;
                self.l2l3_off();
                let saw = self.phy_read_paged(0x0C42, 0x13)? & 0x3FFF;
                if saw > 0 {
                    let ini = (16_000_000u32 / saw as u32) as u16 & 0x0FFF;
                    self.mac_ocp_modify(0xD412, 0x0FFF, ini);
                }
                self.mac_ocp_modify(0xE056, 0x00F0, 0x0070);
                self.mac_ocp_modify(0xE052, 0x6000, 0x8008);
                self.mac_ocp_modify(0xE0D6, 0x01FF, 0x017F);
                self.mac_ocp_modify(0xD420, 0x0FFF, 0x047F);
                self.mac_ocp_write(0xE63E, 0x0001);
                self.mac_ocp_write(0xE63E, 0x0000);
                self.mac_ocp_write(0xC094, 0);
                self.mac_ocp_write(0xC09E, 0);
                Ok(())
            }
        }
    }

    /// Riconosce il chip, lo resetta, lo configura e lo mette in ascolto (polling, niente interrupt).
    /// `mem` deve essere lunga `REGION`, allineata a 256 byte e azzerata; `func` è la funzione PCI.
    pub fn init(mut hw: H, mem: Mem, func: u32) -> Result<Rtl<H>, Error> {
        if mem.phys % 256 != 0 {
            return Err(Error::Misaligned);
        }
        let xid = ((hw.r32(reg::TX_CONFIG) >> 20) & 0xFCF) as u16;
        let chip = chip_from_xid(xid)?;
        let mut r = Rtl { hw, chip, mac: [0; 6], mem, func, ocp_base: OCP_STD_PHY_BASE, rx_next: 0, tx_next: 0 };

        // Niente interrupt, eventi pendenti spenti; poi reset (CmdReset si azzera da solo).
        r.hw.w16(reg::INTR_MASK, 0);
        r.hw.w16(reg::INTR_STATUS, 0xFFFF);
        r.hw.w8(reg::CHIP_CMD, CMD_RESET);
        if !r.wait(10_000, 100, |h| h.r8(reg::CHIP_CMD) & CMD_RESET == 0) {
            return Err(Error::ResetTimeout);
        }
        for i in 0..6 {
            r.mac[i] = r.hw.r8(reg::MAC0 + i);
        }
        r.init_rings();
        r.phy_start()?;

        // rtl_hw_start
        r.hw.w8(reg::CFG9346, CFG_UNLOCK);
        let cp = r.hw.r16(reg::CPLUS_CMD) & (1 << 13 | 0x3); // CPCMD_MASK senza RxVlan e RxChkSum
        r.hw.w16(reg::CPLUS_CMD, cp);
        r.hw.w8(reg::MAX_TX_PACKET, EARLY_SIZE);
        r.hw_config()?;
        r.hw.w16(reg::INTR_MITIGATE, 0);
        r.mac_ocp_modify(0xC0AC, 0, 0x1F80); // rtl_enable_exit_l1
        r.hw.w16(reg::RX_MAX_SIZE, BUF as u16 + 1);
        let (tx, rx) = (mem.phys + TX_RING as u64, mem.phys + RX_RING as u64);
        r.hw.w32(reg::TX_DESC_HI, (tx >> 32) as u32);
        r.hw.w32(reg::TX_DESC_LO, tx as u32);
        r.hw.w32(reg::RX_DESC_HI, (rx >> 32) as u32);
        r.hw.w32(reg::RX_DESC_LO, rx as u32);
        r.hw.w8(reg::CFG9346, CFG_LOCK);
        let _ = r.hw.r8(reg::CHIP_CMD); // commit PCI
        r.hw.w8(reg::CHIP_CMD, CMD_TX_EN | CMD_RX_EN);
        r.hw.w32(reg::RX_CONFIG, RX_CONFIG_G);
        r.hw.w32(reg::TX_CONFIG, TX_CONFIG_G);
        // rtl_set_rx_mode: broadcast, multicast (tutti), indirizzo proprio.
        r.hw.w32(reg::MAR0 + 4, 0xFFFF_FFFF);
        r.hw.w32(reg::MAR0, 0xFFFF_FFFF);
        let v = r.hw.r32(reg::RX_CONFIG);
        r.hw.w32(reg::RX_CONFIG, (v & !ACCEPT_OK) | ACCEPT_BROADCAST | ACCEPT_MULTICAST | ACCEPT_MY_PHYS);
        Ok(r)
    }

    /// Autonegoziazione: reset del PHY, annuncia 10/100/1000, riavvia (registri MII standard).
    fn phy_start(&mut self) -> Result<(), Error> {
        self.mdio_write(0x1F, 0)?;
        self.mdio_write(0x00, 0x8000)?;
        let mut tries = 0;
        while self.mdio_read(0x00)? & 0x8000 != 0 {
            tries += 1;
            if tries > 600 {
                break;
            }
            self.hw.delay_us(1000);
        }
        self.mdio_write(0x04, 0x01E1)?; // 10/100 half e full
        self.mdio_write(0x09, 0x0300)?; // 1000 half e full
        self.mdio_write(0x00, 0x1200) // autoneg acceso e riavviato
    }

    /// Link su (`PHYstatus` bit 1).
    pub fn link_up(&mut self) -> bool {
        self.hw.r8(reg::PHY_STATUS) & 0x02 != 0
    }

    /// Aspetta il link fino a `us` microsecondi.
    pub fn wait_link(&mut self, us: u32) -> bool {
        self.wait(us, 10_000, |h| h.r8(reg::PHY_STATUS) & 0x02 != 0)
    }

    fn desc(&self, ring: usize, i: usize) -> *mut u32 {
        unsafe { self.mem.virt.add(ring + i * 16) as *mut u32 }
    }

    fn init_rings(&mut self) {
        for i in 0..RX_N {
            let d = self.desc(RX_RING, i);
            let addr = self.mem.phys + (RX_BUFS + i * BUF) as u64;
            unsafe {
                write_volatile(d.add(1), 0);
                write_volatile(d.add(2), addr as u32);
                write_volatile(d.add(3), (addr >> 32) as u32);
                let end = if i == RX_N - 1 { RING_END } else { 0 };
                write_volatile(d, OWN | end | BUF as u32);
            }
        }
        for i in 0..TX_N {
            let d = self.desc(TX_RING, i);
            unsafe {
                write_volatile(d, if i == TX_N - 1 { RING_END } else { 0 });
                write_volatile(d.add(1), 0);
            }
        }
    }

    /// Manda un frame e aspetta che la scheda lo prenda. Pacchetti corti riempiti fino a 60 byte.
    pub fn send(&mut self, frame: &[u8]) -> bool {
        if frame.is_empty() || frame.len() > BUF {
            return false;
        }
        let i = self.tx_next;
        let d = self.desc(TX_RING, i);
        if unsafe { read_volatile(d) } & OWN != 0 {
            return false;
        }
        let buf = unsafe { self.mem.virt.add(TX_BUFS + i * BUF) };
        let len = frame.len().max(60);
        unsafe {
            core::ptr::copy_nonoverlapping(frame.as_ptr(), buf, frame.len());
            core::ptr::write_bytes(buf.add(frame.len()), 0, len - frame.len());
            let addr = self.mem.phys + (TX_BUFS + i * BUF) as u64;
            write_volatile(d.add(1), 0);
            write_volatile(d.add(2), addr as u32);
            write_volatile(d.add(3), (addr >> 32) as u32);
        }
        fence(Ordering::SeqCst);
        let end = if i == TX_N - 1 { RING_END } else { 0 };
        unsafe { write_volatile(d, OWN | end | FIRST | LAST | len as u32) };
        self.tx_next = (i + 1) % TX_N;
        self.hw.w8(reg::TX_POLL, NPQ);
        let t0 = self.hw.now_us();
        while unsafe { read_volatile(d) } & OWN != 0 {
            if self.hw.now_us() > t0 + 100_000 {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }

    /// Un frame ricevuto, senza CRC. Scarta errori e frammenti. `None` allo scadere di `us`.
    pub fn recv(&mut self, out: &mut [u8], us: u64) -> Option<usize> {
        let end = self.hw.now_us() + us;
        loop {
            let i = self.rx_next;
            let d = self.desc(RX_RING, i);
            let status = unsafe { read_volatile(d) };
            if status & OWN == 0 {
                fence(Ordering::SeqCst);
                let total = (status & 0x3FFF) as usize;
                let ok = status & RX_RES == 0 && status & (FIRST | LAST) == (FIRST | LAST) && total > 4 && total - 4 <= out.len() && total <= BUF;
                let mut n = 0;
                if ok {
                    n = total - 4;
                    unsafe { core::ptr::copy_nonoverlapping(self.mem.virt.add(RX_BUFS + i * BUF), out.as_mut_ptr(), n) };
                }
                // Di nuovo alla scheda: opts2 a zero prima di OWN.
                unsafe { write_volatile(d.add(1), 0) };
                fence(Ordering::SeqCst);
                let rend = if i == RX_N - 1 { RING_END } else { 0 };
                unsafe { write_volatile(d, OWN | rend | BUF as u32) };
                self.rx_next = (i + 1) % RX_N;
                if ok {
                    return Some(n);
                }
                continue;
            }
            if self.hw.now_us() > end {
                return None;
            }
            core::hint::spin_loop();
        }
    }
}

#[cfg(test)]
mod tests;
