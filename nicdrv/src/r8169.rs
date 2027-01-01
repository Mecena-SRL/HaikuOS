//! Realtek r8169: RTL8169/8110 (PCI gigabit), RTL8168/8111 (PCIe gigabit, la scheda di rete più
//! diffusa nelle schede madri e nei portatili dal 2007) e RTL8101/8102/8103/8105/8106 (PCIe
//! 10/100, `10ec:8136`). Scritto dai datasheet Realtek RTL8169 e RTL8111 (registri, descrittori
//! a 16 byte con il bit OWN); i valori che cambiano con la revisione del chip sono
//! fatti letti nelle tabelle di Linux, senza codice copiato. Una coda, senza interrupt, senza
//! offload, porta I/O (BAR0) o, se manca, memoria.
//!
//! RTL8125/8126 (2,5 e 5 GbE, `multi`): stessi descrittori, ma interrupt, campanello della
//! trasmissione e code hanno altri registri, alcuni oltre i 256 byte dell'I/O: serve la BAR di
//! memoria e una corazza sua (`POLICY_MULTI`). Escluso RTL8127 (10 GbE).
//!
//! Firmware: Linux carica in alcune revisioni (8168d-h) una patch della PHY (`rtl_nic/*.fw`,
//! chiusa). Senza patch il collegamento sale lo stesso (Linux lo segnala e prosegue); la patch
//! potrà essere caricata nella corazza in seguito. La revisione del chip (XID, in TxConfig) decide
//! i valori di ricezione, la FIFO e, da 8168g in poi, lo sblocco della ricezione. Le altre
//! correzioni per revisione (ERI, MAC OCP, EPHY, ASPM) non ci sono: **da verificare** su schede vere. QEMU non emula
//! RTL8169/8168: provato solo contro il modello del datasheet (`tests/r8169.rs`).

use crate::cage::{reg, Acc, Policy, Reg};
use crate::{mac_ok, Error, Hw, Nic, FRAME_MAX};

/// Schede da 2,5G e oltre (RTL8125, RTL8126, Killer E3000/E5000): `init` con `multi`.
pub const MULTI: &[(u16, u16)] = &[(0x10EC, 0x8125), (0x10EC, 0x8126), (0x10EC, 0x3000), (0x10EC, 0x5000)];

/// Stessa cartella di Linux ma non per questo driver: 10G (RTL8127) e la Linksys 1737:1032, che
/// secondo il sottosistema può essere una Marvell (skge).
pub const EXCLUDED: &[(u16, u16)] = &[(0x10EC, 0x8127), (0x10EC, 0x0E10), (0x1737, 0x1032)];

/// Nessuna scheda verificata su hardware: tutte partono con l'avviso «da verificare».
pub const VERIFIED: &[(u16, u16)] = &[];

const IDR0: u32 = 0x00;
const MAR0: u32 = 0x08;
const TNPDS: u32 = 0x20;
const CHIP_CMD: u32 = 0x37;
const TX_POLL: u32 = 0x38;
const INTR_MASK: u32 = 0x3C;
const INTR_STATUS: u32 = 0x3E;
// Solo `multi`: interrupt a 32 bit, campanello, code e RSS.
const INT_CFG0_M: u32 = 0x34;
const INTR_MASK_M: u32 = 0x38;
const INTR_STATUS_M: u32 = 0x3C;
const TX_POLL_M: u32 = 0x90;
const TX_FORMAT_8126: u32 = 0xD8;
const RSS_CTRL_M: u32 = 0x4500;
const Q_NUM_M: u32 = 0x4800;
const TX_CONFIG: u32 = 0x40;
const RX_CONFIG: u32 = 0x44;
const CFG9346: u32 = 0x50;
const CONFIG0: u32 = 0x51;
const PHYAR: u32 = 0x60;
const PHY_STATUS: u32 = 0x6C;
const MAC_OCP: u32 = 0xB0;
const GPHY_OCP: u32 = 0xB8;
const MCU: u32 = 0xD3;
const RX_MAX_SIZE: u32 = 0xDA;
const CPLUS_CMD: u32 = 0xE0;
const RDSAR: u32 = 0xE4;
const MAX_TX_PACKET: u32 = 0xEC;
const MISC: u32 = 0xF0;

const CMD_RST: u8 = 0x10;
const CMD_RX_TX: u8 = 0x08 | 0x04;
const POLL_NPQ: u8 = 0x40;
const CFG_UNLOCK: u8 = 0xC0;
const CFG_LOCK: u8 = 0x00;
/// TxConfig: distanza tra frame standard (IFG 3), DMA senza limite (7).
const TX_CFG: u32 = 3 << 24 | 7 << 8;
/// TxConfig da 8168evl in poi: FIFO gestita dalla scheda.
const TX_CFG_AUTO: u32 = TX_CFG | 1 << 7;
/// RxConfig, accettazione: broadcast, multicast (IPv6), proprio MAC.
const RX_ACCEPT: u32 = 0x08 | 0x04 | 0x02;
/// RxConfig per revisione: i bit 11-15 cambiano senso (soglia FIFO, poi interrupt a 128 byte,
/// più descrittori per volta, niente ricezione anticipata). DMA sempre senza limite (7 << 8).
const RX_OLD: u32 = 7 << 13 | 7 << 8 | RX_ACCEPT;
const RX_D: u32 = 1 << 15 | 7 << 8 | RX_ACCEPT;
const RX_C: u32 = 1 << 15 | 1 << 14 | 7 << 8 | RX_ACCEPT;
const RX_G: u32 = RX_C | 1 << 11;
/// `multi`: 8 descrittori letti per volta; dalla 8125B anche la pausa a soglia (bit 11).
const RX_8125A: u32 = 8 << 27 | 7 << 8 | RX_ACCEPT;
const RX_8125B: u32 = RX_8125A | 1 << 11;
/// Registri interni (MAC OCP) ammessi: passaggio della FIFO dal firmware della scheda al driver,
/// formato dei descrittori di trasmissione, risparmio energetico UPS.
const OCP_FIFO: u16 = 0xE8DE;
const OCP_TX_FORMAT: u16 = 0xEB58;
const OCP_UPS: u16 = 0xD40A;
/// MCU: la lista dei buffer interni è pronta.
const LINK_LIST_RDY: u8 = 1 << 1;
/// MISC: ricezione bloccata (da 8168g). MCU: la scheda è in mano al firmware (fuori banda).
const RXDV_GATED: u32 = 1 << 19;
const NOW_IS_OOB: u8 = 1 << 7;
/// CPlusCmd: si tiene solo «modo normale»; via checksum, VLAN (toglierebbe l'etichetta dal frame).
const CPLUS_KEEP: u16 = 1 << 13;

/// Differenze tra le revisioni che servono qui.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    rx: u32,
    /// 8168evl e successive: FIFO automatica, soglia TX diversa.
    evl: bool,
    /// 8168g e successive: ricezione da sbloccare, PHY dietro GPHY_OCP.
    g: bool,
    /// RTL8125/8126: registri di interrupt, campanello e code propri.
    multi: bool,
}

/// Revisione dall'XID (bit 20-30 di TxConfig). `None`: RTL8127 o chip ancora sconosciuti.
pub fn chip(tx_config: u32) -> Option<Chip> {
    let x = tx_config >> 20 & 0x7CF;
    let c = |rx, evl, g| Some(Chip { rx, evl, g, multi: false });
    let m = |rx| Some(Chip { rx, evl: false, g: true, multi: true });
    match (x, x & 0x7C8) {
        (0x4C0 | 0x502 | 0x509 | 0x541 | 0x54A | 0x54B | 0x5C8 | 0x6C0, _) => c(RX_G, true, true),
        (0x609, _) => m(RX_8125A),
        (0x641 | 0x649 | 0x64A | 0x681 | 0x688..=0x68B | 0x708, _) => m(RX_8125B),
        (0x600.., _) => None,
        (_, 0x2C8 | 0x480 | 0x488) => c(RX_C, true, false),
        (_, 0x3C0 | 0x3C8) => c(RX_C, false, false),
        (_, 0x440) => c(RX_D, true, false),
        (_, 0x280 | 0x288 | 0x2C0 | 0x408 | 0x448 | 0x248 | 0x348) => c(RX_D, false, false),
        _ => c(RX_OLD, false, false),
    }
}

/// PHYAR: scrittura (bit 31) del registro 0 (BMCR) con autonegoziazione accesa e riavviata.
const PHYAR_AN_RESTART: u32 = 1 << 31 | 0x1200;
/// Lo stesso comando da 8168g in poi (registro 0xA400 dietro GPHY_OCP). Nessun altro è ammesso.
const OCP_AN_RESTART: u32 = 1 << 31 | 0xA400 << 15 | 0x1200;
const PHY_LINK: u8 = 0x02;
const RX_MAX: u16 = 1536;
/// MaxTxPacketSize in unità di 128 byte; da 8168evl è la soglia di inizio trasmissione.
const MAX_TX_VAL: u8 = 0x3F;
const EARLY_TX_VAL: u8 = 0x27;

/// Descrittore: opts1 (OWN, EOR, FS, LS, lunghezza), opts2, indirizzo a 64 bit.
const OWN: u32 = 1 << 31;
const EOR: u32 = 1 << 30;
const FS: u32 = 1 << 29;
const LS: u32 = 1 << 28;
/// Errore di ricezione (RES) nel descrittore riscritto.
const RX_RES: u32 = 1 << 21;
const LEN_MASK: u32 = 0x3FFF;

const RX_N: usize = 32;
const TX_N: usize = 8;
const BUF: usize = 2048;
/// Anelli allineati a 256 byte (datasheet).
const RX_RING: usize = 0;
const TX_RING: usize = 0x200;
const RX_BUFS: usize = 0x1000;
const TX_BUFS: usize = RX_BUFS + RX_N * BUF;
pub const DMA_LEN: usize = TX_BUFS + TX_N * BUF;
/// Frame minimo senza FCS: alcune revisioni non riempiono da sole i frame corti.
const MIN_FRAME: usize = 60;

/// Registri che il driver può toccare. Il MAC e i registri Config si leggono soltanto
/// (niente scrittura della EEPROM: 9346 si sblocca solo per i registri di dimensione), della
/// PHY solo il riavvio dell'autonegoziazione, niente coda ad alta priorità né registri ERI,
/// dei registri interni (MAC OCP) solo il passaggio della FIFO.
pub const POLICY: Policy = Policy { name: "r8169", regs: REGS, max_faults: 0 };
const REGS: &[Reg] = &[
    reg(IDR0, 6, Acc::Ro),
    reg(MAR0, 8, Acc::Rw),
    reg(TNPDS, 4, Acc::Dma32 { span: (TX_N * 16) as u32 }),
    reg(TNPDS + 4, 4, Acc::DmaHi),
    reg(CHIP_CMD, 1, Acc::Values(&[CMD_RST as u32, CMD_RX_TX as u32, 0])),
    reg(TX_POLL, 1, Acc::Values(&[POLL_NPQ as u32])),
    reg(INTR_MASK, 2, Acc::Values(&[0])),
    reg(INTR_STATUS, 2, Acc::Rw),
    reg(TX_CONFIG, 4, Acc::Values(&[TX_CFG, TX_CFG_AUTO])),
    reg(RX_CONFIG, 4, Acc::Values(&[RX_OLD, RX_D, RX_C, RX_G])),
    reg(CFG9346, 1, Acc::Values(&[CFG_UNLOCK as u32, CFG_LOCK as u32])),
    reg(CONFIG0, 6, Acc::Ro),
    reg(PHYAR, 4, Acc::Values(&[PHYAR_AN_RESTART])),
    reg(PHY_STATUS, 1, Acc::Ro),
    reg(MAC_OCP, 4, Acc::Ocp(&[OCP_FIFO])),
    reg(GPHY_OCP, 4, Acc::Values(&[OCP_AN_RESTART])),
    reg(MCU, 1, Acc::Bits(!(NOW_IS_OOB as u32))),
    reg(RX_MAX_SIZE, 2, Acc::Values(&[RX_MAX as u32])),
    reg(RDSAR, 4, Acc::Dma32 { span: (RX_N * 16) as u32 }),
    reg(RDSAR + 4, 4, Acc::DmaHi),
    reg(MAX_TX_PACKET, 1, Acc::Values(&[MAX_TX_VAL as u32, EARLY_TX_VAL as u32])),
    reg(CPLUS_CMD, 2, Acc::Bits(CPLUS_KEEP as u32)),
    reg(MISC, 4, Acc::Bits(!RXDV_GATED)),
];

/// Come `POLICY`, per RTL8125/8126 (BAR di memoria).
pub const POLICY_MULTI: Policy = Policy { name: "r8125", regs: REGS_MULTI, max_faults: 0 };
const REGS_MULTI: &[Reg] = &[
    reg(IDR0, 6, Acc::Ro),
    reg(MAR0, 8, Acc::Rw),
    reg(TNPDS, 4, Acc::Dma32 { span: (TX_N * 16) as u32 }),
    reg(TNPDS + 4, 4, Acc::DmaHi),
    reg(INT_CFG0_M, 1, Acc::Values(&[0])),
    reg(CHIP_CMD, 1, Acc::Values(&[CMD_RST as u32, CMD_RX_TX as u32, 0])),
    reg(INTR_MASK_M, 4, Acc::Values(&[0])),
    reg(INTR_STATUS_M, 4, Acc::Rw),
    reg(TX_CONFIG, 4, Acc::Values(&[TX_CFG])),
    reg(RX_CONFIG, 4, Acc::Values(&[RX_8125A, RX_8125B])),
    reg(CFG9346, 1, Acc::Values(&[CFG_UNLOCK as u32, CFG_LOCK as u32])),
    reg(CONFIG0, 6, Acc::Ro),
    reg(PHY_STATUS, 1, Acc::Ro),
    reg(TX_POLL_M, 2, Acc::Values(&[1])),
    reg(MAC_OCP, 4, Acc::Ocp(&[OCP_FIFO, OCP_TX_FORMAT, OCP_UPS])),
    reg(GPHY_OCP, 4, Acc::Values(&[OCP_AN_RESTART])),
    reg(MCU, 1, Acc::Bits(!(NOW_IS_OOB as u32))),
    reg(TX_FORMAT_8126, 1, Acc::Bits(!2)),
    reg(RX_MAX_SIZE, 2, Acc::Values(&[RX_MAX as u32])),
    reg(CPLUS_CMD, 2, Acc::Bits(CPLUS_KEEP as u32)),
    reg(RDSAR, 4, Acc::Dma32 { span: (RX_N * 16) as u32 }),
    reg(RDSAR + 4, 4, Acc::DmaHi),
    reg(MISC, 4, Acc::Bits(!RXDV_GATED)),
    reg(RSS_CTRL_M, 4, Acc::Values(&[0])),
    reg(Q_NUM_M, 2, Acc::Values(&[0])),
];

pub struct R8169<H: Hw> {
    hw: H,
    multi: bool,
    mac: [u8; 6],
    rx: usize,
    tx: usize,
}

fn eor(i: usize, n: usize) -> u32 {
    if i == n - 1 {
        EOR
    } else {
        0
    }
}

impl<H: Hw> R8169<H> {
    fn rx_give(&mut self, i: usize) {
        let addr = self.hw.dma_base() + (RX_BUFS + i * BUF) as u64;
        let d = RX_RING + i * 16;
        self.hw.dma_w64(d + 8, addr);
        self.hw.dma_w32(d + 4, 0);
        self.hw.dma_w32(d, OWN | eor(i, RX_N) | BUF as u32);
    }

    /// Cambia i bit `clear` e `set` di un registro interno.
    fn ocp(hw: &mut H, r: u16, clear: u16, set: u16) {
        hw.w32(MAC_OCP, (r as u32) << 15);
        let v = hw.r32(MAC_OCP) as u16;
        hw.w32(MAC_OCP, 1 << 31 | (r as u32) << 15 | (v & !clear | set) as u32);
    }

    /// `multi`: la scheda è fra le `MULTI` (corazza `POLICY_MULTI`, registri in memoria).
    pub fn init(mut hw: H, multi: bool) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN {
            return Err(Error::Dma);
        }
        // Prima di toccare altro: che chip è? (a TxConfig riscritto l'XID resta leggibile)
        let x = hw.r32(TX_CONFIG);
        let c = chip(x).filter(|c| c.multi == multi).ok_or(Error::Init)?;
        if multi {
            hw.w32(INTR_MASK_M, 0);
            hw.w32(INTR_STATUS_M, u32::MAX);
        } else {
            hw.w16(INTR_MASK, 0);
            hw.w16(INTR_STATUS, 0xFFFF);
        }
        hw.w8(CHIP_CMD, CMD_RST);
        if !hw.wait(100_000, |h| h.r8(CHIP_CMD) & CMD_RST == 0) {
            return Err(Error::Reset);
        }
        // MAC: caricato dalla EEPROM (o dagli eFuse) all'accensione.
        let mut mac = [0u8; 6];
        for (i, b) in mac.iter_mut().enumerate() {
            *b = hw.r8(IDR0 + i as u32);
        }
        if !mac_ok(&mac) {
            return Err(Error::Mac);
        }
        let mut n = R8169 { hw, multi, mac, rx: 0, tx: 0 };
        for i in 0..RX_N {
            n.rx_give(i);
        }
        n.hw.dma_write(TX_RING, &[0u8; TX_N * 16]);
        let hw = &mut n.hw;
        // Ordine del datasheet: registri di dimensione e anelli con 9346 sbloccato, poi
        // ricezione e trasmissione accese, poi la loro configurazione.
        hw.w8(CFG9346, CFG_UNLOCK);
        if c.g {
            // Dal firmware della scheda al driver, poi ricezione sbloccata.
            let m = hw.r8(MCU);
            hw.w8(MCU, m & !NOW_IS_OOB);
            Self::ocp(hw, OCP_FIFO, 1 << 14, 0);
            hw.wait(5_000, |h| h.r8(MCU) & LINK_LIST_RDY != 0);
            if !multi {
                Self::ocp(hw, OCP_FIFO, 0, 1 << 15);
                hw.wait(5_000, |h| h.r8(MCU) & LINK_LIST_RDY != 0);
            }
            let m = hw.r32(MISC);
            hw.w32(MISC, m & !RXDV_GATED);
        }
        let p = hw.r16(CPLUS_CMD);
        hw.w16(CPLUS_CMD, p & CPLUS_KEEP);
        if multi {
            // Una coda, niente RSS, niente risparmio UPS, descrittori nel formato classico.
            hw.w8(INT_CFG0_M, 0);
            hw.w32(RSS_CTRL_M, 0);
            hw.w16(Q_NUM_M, 0);
            Self::ocp(hw, OCP_UPS, 1 << 4, 0);
            Self::ocp(hw, OCP_TX_FORMAT, 1, 0);
            if matches!(x >> 20 & 0x7CF, 0x649 | 0x64A) {
                let v = hw.r8(TX_FORMAT_8126);
                hw.w8(TX_FORMAT_8126, v & !2);
            }
        } else {
            hw.w8(MAX_TX_PACKET, if c.evl { EARLY_TX_VAL } else { MAX_TX_VAL });
        }
        hw.w16(RX_MAX_SIZE, RX_MAX);
        let (tx, rx) = (base + TX_RING as u64, base + RX_RING as u64);
        hw.w32(TNPDS + 4, (tx >> 32) as u32);
        hw.w32(TNPDS, tx as u32);
        hw.w32(RDSAR + 4, (rx >> 32) as u32);
        hw.w32(RDSAR, rx as u32);
        hw.w8(CFG9346, CFG_LOCK);
        hw.w8(CHIP_CMD, CMD_RX_TX);
        hw.w32(RX_CONFIG, c.rx);
        hw.w32(TX_CONFIG, if c.evl { TX_CFG_AUTO } else { TX_CFG });
        hw.w32(MAR0, u32::MAX);
        hw.w32(MAR0 + 4, u32::MAX);
        let (phy, cmd) = if c.g { (GPHY_OCP, OCP_AN_RESTART) } else { (PHYAR, PHYAR_AN_RESTART) };
        hw.w32(phy, cmd);
        // La scheda azzera il bit 31 a scrittura fatta; senza risposta si prosegue.
        hw.wait(10_000, |h| h.r32(phy) & 1 << 31 == 0);
        Ok(n)
    }

    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }
}

impl<H: Hw> Nic for R8169<H> {
    fn name(&self) -> &'static str {
        if self.multi {
            "r8125"
        } else {
            "r8169"
        }
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        if frame.is_empty() || frame.len() > FRAME_MAX {
            return false;
        }
        let i = self.tx;
        let d = TX_RING + i * 16;
        if !self.hw.wait(10_000, |h| h.dma_r32(d) & OWN == 0) {
            return false;
        }
        let buf = TX_BUFS + i * BUF;
        let len = frame.len().max(MIN_FRAME);
        self.hw.dma_write(buf, frame);
        if len > frame.len() {
            self.hw.dma_write(buf + frame.len(), &[0u8; MIN_FRAME][..len - frame.len()]);
        }
        let addr = self.hw.dma_base() + buf as u64;
        self.hw.dma_w64(d + 8, addr);
        self.hw.dma_w32(d + 4, 0);
        // OWN per ultimo: da qui il descrittore è della scheda.
        self.hw.dma_w32(d, OWN | eor(i, TX_N) | FS | LS | len as u32);
        self.tx = (i + 1) % TX_N;
        if self.multi {
            self.hw.w16(TX_POLL_M, 1);
        } else {
            self.hw.w8(TX_POLL, POLL_NPQ);
        }
        true
    }

    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        // Un giro al massimo: una scheda che rimette sempre frame rotti non tiene il core per sé.
        for _ in 0..RX_N {
            let i = self.rx;
            let o = self.hw.dma_r32(RX_RING + i * 16);
            if o & OWN != 0 || o == u32::MAX {
                return None;
            }
            // La lunghezza comprende la FCS (4 byte).
            let len = ((o & LEN_MASK) as usize).saturating_sub(4);
            let ok = o & (FS | LS) == FS | LS && o & RX_RES == 0 && (14..=FRAME_MAX).contains(&len);
            let n = len.min(out.len());
            if ok {
                self.hw.dma_read(RX_BUFS + i * BUF, &mut out[..n]);
            }
            self.rx_give(i);
            self.rx = (i + 1) % RX_N;
            if ok {
                return Some(n);
            }
        }
        None
    }

    fn link(&mut self) -> bool {
        self.hw.r8(PHY_STATUS) & PHY_LINK != 0
    }
}
