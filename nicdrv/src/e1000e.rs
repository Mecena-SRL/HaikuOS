//! Intel e1000e: 82571/82572/82573/82574/82583 e 80003ES2LAN (schede PCIe 2005-2012, QEMU
//! `-device e1000e` = 82574L) e il MAC dentro i chipset Intel (ICH8-10, PCH: 82577/82578/82579,
//! I217, I218, I219: quasi tutti i portatili e i PC Intel dal 2008). Scritto dai datasheet Intel
//! 82574 e «Intel Ethernet Connection I219» (registri, descrittori legacy); da Linux solo ID e nomi dei
//! bit. Solo la coda 0, senza
//! interrupt, senza offload.
//!
//! Tre gruppi, stessi registri della coda 0:
//! - `Classic` (8257x, 82583, 80003): MAC da RAL/RAH o dalla EEPROM (EERD), PHY 1.
//! - `Ich` (ICH8-10, PCH, PCH2): niente EEPROM (la NVM è nella flash del BIOS e la scheda carica
//!   da sola il MAC in RAL/RAH).
//! - `Lpt` (I217, I218, I219): come `Ich`, più l'accensione del collegamento MAC-PHY
//!   (LANPHYPC) quando nessun firmware di gestione (ME) tiene la PHY: dopo Windows o una
//!   sospensione la PHY può restare in basso consumo e il collegamento non salirebbe.
//!
//! Provato in QEMU solo la 82574L; il resto è **da verificare** su hardware vero (in particolare
//! I219 con la PHY in basso consumo profondo, che Linux sblocca con scritture nella PHY che qui
//! non sono ammesse).

use crate::cage::{reg, Acc, Policy, Reg};
use crate::{mac_ok, Error, Hw, Nic, FRAME_MAX};

/// Gruppo della scheda: decide MAC, attese dopo il reset e PHY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Classic,
    Ich,
    Lpt,
}

/// 82571, 82572, 82573, 82574, 82583, 80003ES2LAN (Intel, vendor 8086).
const CLASSIC: &[u16] = &[
    0x105E, 0x105F, 0x1060, 0x107D, 0x107E, 0x107F, 0x108B, 0x108C, 0x1096, 0x1098, 0x109A, 0x10A4, 0x10A5, 0x10B9,
    0x10BA, 0x10BB, 0x10BC, 0x10D3, 0x10D5, 0x10D9, 0x10DA, 0x10F6, 0x150C,
];
/// ICH8, ICH9, ICH10, PCH (82577/82578), PCH2 (82579).
const ICH: &[u16] = &[
    0x1049, 0x104A, 0x104B, 0x104C, 0x104D, 0x10BD, 0x10BF, 0x10C0, 0x10C2, 0x10C3, 0x10C4, 0x10C5, 0x10CB, 0x10CC,
    0x10CD, 0x10CE, 0x10DE, 0x10DF, 0x10E5, 0x10EA, 0x10EB, 0x10EF, 0x10F0, 0x10F5, 0x1501, 0x1502, 0x1503, 0x1525,
    0x294C,
];

/// Gruppo di una scheda Intel della famiglia e1000e (il kernel decide la famiglia dal catalogo):
/// ogni ID che non è delle 8257x né dei chipset vecchi è I217/I218/I219 o successiva.
pub fn variant(device: u16) -> Variant {
    if CLASSIC.contains(&device) {
        Variant::Classic
    } else if ICH.contains(&device) {
        Variant::Ich
    } else {
        Variant::Lpt
    }
}

/// Schede verificate (QEMU). Le altre partono con l'avviso «da verificare».
pub const VERIFIED: &[(u16, u16)] = &[(0x8086, 0x10D3)];

const CTRL: u32 = 0x0000;
const STATUS: u32 = 0x0008;
const EERD: u32 = 0x0014;
const CTRL_EXT: u32 = 0x0018;
const MDIC: u32 = 0x0020;
const ICR: u32 = 0x00C0;
const IMC: u32 = 0x00D8;
const RCTL: u32 = 0x0100;
const TCTL: u32 = 0x0400;
const TIPG: u32 = 0x0410;
const RDBAL: u32 = 0x2800;
const RDBAH: u32 = 0x2804;
const RDLEN: u32 = 0x2808;
const RDH: u32 = 0x2810;
const RDT: u32 = 0x2818;
const TDBAL: u32 = 0x3800;
const TDBAH: u32 = 0x3804;
const TDLEN: u32 = 0x3808;
const TDH: u32 = 0x3810;
const TDT: u32 = 0x3818;
const MTA: u32 = 0x5200;
const RAL: u32 = 0x5400;
const RAH: u32 = 0x5404;
/// Stato del firmware di gestione (ME) nei chipset: sola lettura.
const FWSM: u32 = 0x5B54;

const CTRL_SLU: u32 = 1 << 6;
/// Velocità e duplex forzati: si tolgono, decide l'autonegoziazione.
const CTRL_FORCE: u32 = 1 << 11 | 1 << 12;
/// Accensione del collegamento MAC-PHY nei chipset LPT+: override e valore.
const CTRL_LANPHYPC_OVERRIDE: u32 = 1 << 16;
const CTRL_LANPHYPC_VALUE: u32 = 1 << 17;
const CTRL_RST: u32 = 1 << 26;
/// Reset della PHY: vietato (nei chipset la PHY è condivisa col firmware di gestione).
const CTRL_PHY_RST: u32 = 1 << 31;
/// CTRL_EXT: il collegamento MAC-PHY è tornato su dopo LANPHYPC.
const CTRL_EXT_LPCD: u32 = 1 << 2;
const CTRL_EXT_DRV_LOAD: u32 = 1 << 28;
const STATUS_LU: u32 = 1 << 1;
const STATUS_LAN_INIT_DONE: u32 = 1 << 9;
/// FWSM: un firmware di gestione valido tiene la PHY (allora LANPHYPC non si tocca).
const FWSM_FW_VALID: u32 = 1 << 15;
/// MDIC: scrittura del registro 0 (BMCR) della PHY 1 con autonegoziazione accesa e riavviata.
/// Solo per le schede `Classic`; è l'unico comando PHY ammesso.
const MDIC_AN_RESTART: u32 = 1 << 26 | 1 << 21 | (1 << 12 | 1 << 9);
const MDIC_READY: u32 = 1 << 28;
/// RCTL: ricezione (EN), multicast tutto (MPE: IPv6), broadcast (BAM), buffer da 2 KB, FCS tolta.
const RCTL_VAL: u32 = 1 << 1 | 1 << 4 | 1 << 15 | 1 << 26;
/// TCTL: trasmissione (EN), frame corti riempiti (PSP), soglia collisioni 15, distanza 63.
const TCTL_VAL: u32 = 1 << 1 | 1 << 3 | 0x0F << 4 | 0x3F << 12;
/// TIPG per il rame dal datasheet: IPGT 8, IPGR1 8, IPGR2 6.
const TIPG_VAL: u32 = 8 | 8 << 10 | 6 << 20;

const RX_N: usize = 32;
const TX_N: usize = 8;
const BUF: usize = 2048;
const RX_RING: usize = 0;
const TX_RING: usize = 0x200;
const RX_BUFS: usize = 0x1000;
const TX_BUFS: usize = RX_BUFS + RX_N * BUF;
pub const DMA_LEN: usize = TX_BUFS + TX_N * BUF;

/// Descrittore legacy: stato (DD, EOP) a +12, errori a +13; comando TX a +11 (EOP, IFCS, RS).
const DD: u8 = 1;
const EOP: u8 = 1 << 1;
const TX_CMD: u8 = 1 | 1 << 1 | 1 << 3;

/// Registri che il driver può toccare. Niente EEPROM/flash in scrittura (EECD, EEWR, FLA, i
/// registri della flash dei chipset), niente reset della PHY, della PHY solo il riavvio
/// dell'autonegoziazione, niente filtri di gestione, niente registri del firmware ME in scrittura.
/// STATUS è scrivibile perché nei chipset `LAN_INIT_DONE` si azzera scrivendolo (gli altri bit
/// sono di sola lettura nella scheda).
pub const POLICY: Policy = Policy { name: "e1000e", regs: REGS, max_faults: 0 };
const REGS: &[Reg] = &[
    reg(CTRL, 4, Acc::Bits(!CTRL_PHY_RST)),
    reg(STATUS, 4, Acc::Rw),
    reg(EERD, 4, Acc::Bits(0xFFFC | 1)),
    reg(CTRL_EXT, 4, Acc::Rw),
    reg(MDIC, 4, Acc::Values(&[MDIC_AN_RESTART])),
    reg(ICR, 4, Acc::Ro),
    reg(IMC, 4, Acc::Rw),
    reg(RCTL, 4, Acc::Values(&[0, RCTL_VAL])),
    reg(TCTL, 4, Acc::Values(&[0, TCTL_VAL])),
    reg(TIPG, 4, Acc::Values(&[TIPG_VAL])),
    reg(RDBAL, 4, Acc::Dma32 { span: (RX_N * 16) as u32 }),
    reg(RDBAH, 4, Acc::DmaHi),
    reg(RDLEN, 4, Acc::Values(&[(RX_N * 16) as u32])),
    reg(RDH, 4, Acc::Rw),
    reg(RDT, 4, Acc::Rw),
    reg(TDBAL, 4, Acc::Dma32 { span: (TX_N * 16) as u32 }),
    reg(TDBAH, 4, Acc::DmaHi),
    reg(TDLEN, 4, Acc::Values(&[(TX_N * 16) as u32])),
    reg(TDH, 4, Acc::Rw),
    reg(TDT, 4, Acc::Rw),
    reg(MTA, 0x200, Acc::Rw),
    reg(RAL, 4, Acc::Rw),
    reg(RAH, 4, Acc::Rw),
    reg(FWSM, 4, Acc::Ro),
];

pub struct E1000e<H: Hw> {
    hw: H,
    mac: [u8; 6],
    rx: usize,
    tx: usize,
    tx_busy: [bool; TX_N],
}

fn pause<H: Hw>(hw: &mut H, us: u64) {
    let t = hw.now_us();
    hw.wait(us + 1, |h| h.now_us() > t + us);
}

impl<H: Hw> E1000e<H> {
    fn eeprom(hw: &mut H, word: u32) -> Option<u16> {
        hw.w32(EERD, word << 2 | 1);
        let mut v = 0;
        hw.wait(10_000, |h| {
            v = h.r32(EERD);
            v & 2 != 0
        })
        .then_some((v >> 16) as u16)
    }

    /// Spegne e riaccende il collegamento MAC-PHY (LANPHYPC) e aspetta che torni (LPCD).
    fn lanphypc(hw: &mut H) {
        let c = hw.r32(CTRL) & !CTRL_PHY_RST;
        hw.w32(CTRL, (c | CTRL_LANPHYPC_OVERRIDE) & !CTRL_LANPHYPC_VALUE);
        pause(hw, 10);
        hw.w32(CTRL, c & !(CTRL_LANPHYPC_OVERRIDE | CTRL_LANPHYPC_VALUE));
        // Il datasheet dà fino a 100 ms; poi la PHY ha bisogno di altri 30 ms.
        hw.wait(100_000, |h| h.r32(CTRL_EXT) & CTRL_EXT_LPCD != 0);
        pause(hw, 30_000);
    }

    pub fn init(mut hw: H, v: Variant) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN {
            return Err(Error::Dma);
        }
        hw.w32(IMC, u32::MAX);
        hw.w32(RCTL, 0);
        hw.w32(TCTL, 0);
        if v == Variant::Lpt && hw.r32(FWSM) & FWSM_FW_VALID == 0 {
            Self::lanphypc(&mut hw);
        }
        let c = hw.r32(CTRL);
        hw.w32(CTRL, c & !CTRL_PHY_RST | CTRL_RST);
        // Durante il reset la scheda non risponde; nei chipset il datasheet chiede 20 ms.
        pause(&mut hw, if v == Variant::Classic { 1_000 } else { 20_000 });
        if !hw.wait(100_000, |h| h.r32(CTRL) & CTRL_RST == 0) {
            return Err(Error::Reset);
        }
        if v != Variant::Classic {
            // Configurazione ricaricata dalla NVM: il bit si azzera a mano. Segue il reset della
            // PHY, che qui non si fa: se non arriva non è un errore (il MAC si controlla sotto).
            if hw.wait(50_000, |h| h.r32(STATUS) & STATUS_LAN_INIT_DONE != 0) {
                let s = hw.r32(STATUS);
                hw.w32(STATUS, s & !STATUS_LAN_INIT_DONE);
            }
        }
        hw.w32(IMC, u32::MAX);
        let _ = hw.r32(ICR);
        let ext = hw.r32(CTRL_EXT);
        hw.w32(CTRL_EXT, ext | CTRL_EXT_DRV_LOAD);
        let c = hw.r32(CTRL);
        hw.w32(CTRL, (c | CTRL_SLU) & !(CTRL_PHY_RST | CTRL_FORCE));
        if v == Variant::Classic {
            hw.w32(MDIC, MDIC_AN_RESTART);
            // Senza risposta si prosegue: il collegamento può salire lo stesso.
            hw.wait(10_000, |h| h.r32(MDIC) & MDIC_READY != 0);
        }
        // MAC: dai registri di indirizzo (caricati dalla NVM al reset), se no dalla EEPROM.
        let (lo, hi) = (hw.r32(RAL), hw.r32(RAH));
        let mut mac = [0u8; 6];
        if hi & 1 << 31 != 0 {
            mac[..4].copy_from_slice(&lo.to_le_bytes());
            mac[4..].copy_from_slice(&hi.to_le_bytes()[..2]);
        } else if v == Variant::Classic {
            for i in 0..3 {
                let w = Self::eeprom(&mut hw, i).ok_or(Error::Mac)?.to_le_bytes();
                mac[2 * i as usize..2 * i as usize + 2].copy_from_slice(&w);
            }
            hw.w32(RAL, u32::from_le_bytes([mac[0], mac[1], mac[2], mac[3]]));
            hw.w32(RAH, u32::from_le_bytes([mac[4], mac[5], 0, 0]) | 1 << 31);
        } else {
            return Err(Error::Mac);
        }
        if !mac_ok(&mac) {
            return Err(Error::Mac);
        }
        for i in 0..128 {
            hw.w32(MTA + 4 * i, 0);
        }
        // Ricezione: descrittori legacy, indirizzo del buffer a +0, stato azzerato.
        for i in 0..RX_N {
            hw.dma_w64(RX_RING + i * 16, base + (RX_BUFS + i * BUF) as u64);
            hw.dma_w64(RX_RING + i * 16 + 8, 0);
        }
        let rx = base + RX_RING as u64;
        hw.w32(RDBAL, rx as u32);
        hw.w32(RDBAH, (rx >> 32) as u32);
        hw.w32(RDLEN, (RX_N * 16) as u32);
        hw.w32(RDH, 0);
        hw.w32(RDT, (RX_N - 1) as u32);
        hw.w32(RCTL, RCTL_VAL);
        // Trasmissione.
        hw.dma_write(TX_RING, &[0u8; TX_N * 16]);
        let tx = base + TX_RING as u64;
        hw.w32(TDBAL, tx as u32);
        hw.w32(TDBAH, (tx >> 32) as u32);
        hw.w32(TDLEN, (TX_N * 16) as u32);
        hw.w32(TDH, 0);
        hw.w32(TDT, 0);
        hw.w32(TIPG, TIPG_VAL);
        hw.w32(TCTL, TCTL_VAL);
        Ok(E1000e { hw, mac, rx: 0, tx: 0, tx_busy: [false; TX_N] })
    }

    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }
}

impl<H: Hw> Nic for E1000e<H> {
    fn name(&self) -> &'static str {
        "e1000e"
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
        if self.tx_busy[i] && !self.hw.wait(10_000, |h| h.dma_r32(d + 12) as u8 & DD != 0) {
            return false;
        }
        let buf = TX_BUFS + i * BUF;
        self.hw.dma_write(buf, frame);
        let addr = self.hw.dma_base() + buf as u64;
        self.hw.dma_w64(d, addr);
        // Lunghezza (16 bit), CSO 0, comando; stato, CSS e speciale a zero.
        self.hw.dma_w32(d + 8, frame.len() as u32 | (TX_CMD as u32) << 24);
        self.hw.dma_w32(d + 12, 0);
        self.tx_busy[i] = true;
        self.tx = (i + 1) % TX_N;
        self.hw.w32(TDT, self.tx as u32);
        true
    }

    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        // Un giro al massimo: una scheda che rimette sempre frame rotti non tiene il core per sé.
        for _ in 0..RX_N {
            let i = self.rx;
            let d = RX_RING + i * 16;
            let w = self.hw.dma_r32(d + 12);
            let (st, err) = (w as u8, (w >> 8) as u8);
            if st & DD == 0 || w == u32::MAX {
                return None;
            }
            let len = (self.hw.dma_r32(d + 8) & 0xFFFF) as usize;
            let ok = st & EOP != 0 && err == 0 && (14..=FRAME_MAX).contains(&len);
            let n = len.min(out.len());
            if ok {
                self.hw.dma_read(RX_BUFS + i * BUF, &mut out[..n]);
            }
            self.hw.dma_w64(d + 8, 0);
            self.hw.w32(RDT, i as u32);
            self.rx = (i + 1) % RX_N;
            if ok {
                return Some(n);
            }
        }
        None
    }

    fn link(&mut self) -> bool {
        self.hw.r32(STATUS) & STATUS_LU != 0
    }
}
