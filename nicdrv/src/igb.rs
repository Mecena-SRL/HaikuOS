//! Intel igb: 82576 (emulata da QEMU, `-device igb`), I350 (server), I210/I211 (molte schede madri
//! 2013-2020). Scritto dal datasheet Intel 82576 (registri, descrittori avanzati). Solo la coda 0,
//! senza interrupt, senza offload: lo stack fa checksum e segmentazione.
//!
//! Ricezione: descrittori avanzati a un buffer (SRRCTL.DESCTYPE = 1). La scheda riscrive il
//! descrittore (stato a +8, lunghezza a +12) e il driver lo rimette nella forma di lettura.
//! Trasmissione: descrittori avanzati di dati (DTYP = 3, DEXT); DD nello stato dice che è finito.
//! I210/I211/I350: stessi registri della coda 0, **da verificare** su hardware vero.
//!
//! Igc (I225/I226, 2,5 GbE, schede madri dal 2019): stesse code e stessi descrittori, quindi lo
//! stesso codice con un altro avvio (`init_igc`) e un'altra corazza (`POLICY_IGC`): si ferma il
//! bus master prima del reset, si aspetta la rilettura della NVM, il MAC è sempre in RAL/RAH e la
//! PHY non si tocca (la condivide il firmware della scheda, dietro un semaforo). QEMU non emula
//! igc: le code sono provate come igb, l'avvio solo contro il modello. **Da verificare**.

use crate::cage::{reg, Acc, Policy, Reg};
use crate::{mac_ok, Error, Hw, Nic, FRAME_MAX};

/// 82576 (QEMU: 10c9), I350, I210, I211. Altre schede della famiglia igb (82575, 82580, I354)
/// hanno differenze nella PHY e nell'avvio: restano nel catalogo come «da fare».
pub const IDS: &[(u16, u16)] = &[
    (0x8086, 0x10C9),
    (0x8086, 0x10E6),
    (0x8086, 0x10E7),
    (0x8086, 0x10E8),
    (0x8086, 0x1526),
    (0x8086, 0x150A),
    (0x8086, 0x1518),
    (0x8086, 0x150D),
    (0x8086, 0x1521),
    (0x8086, 0x1522),
    (0x8086, 0x1523),
    (0x8086, 0x1524),
    (0x8086, 0x1533),
    (0x8086, 0x1536),
    (0x8086, 0x1537),
    (0x8086, 0x1538),
    (0x8086, 0x157B),
    (0x8086, 0x157C),
    (0x8086, 0x1539),
];

/// I225, I226, I220-V, I221-V. Fuori le due con la NVM vuota (125F, 15FD): non hanno un MAC.
pub const IDS_IGC: &[(u16, u16)] = &[
    (0x8086, 0x15F2),
    (0x8086, 0x15F3),
    (0x8086, 0x15F8),
    (0x8086, 0x15F7),
    (0x8086, 0x3100),
    (0x8086, 0x3101),
    (0x8086, 0x3102),
    (0x8086, 0x5502),
    (0x8086, 0x5503),
    (0x8086, 0x0D9F),
    (0x8086, 0x125B),
    (0x8086, 0x125C),
    (0x8086, 0x125D),
    (0x8086, 0x125E),
];

/// Schede verificate (QEMU). Le altre di `IDS` partono con l'avviso «da verificare».
pub const VERIFIED: &[(u16, u16)] = &[(0x8086, 0x10C9)];

const CTRL: u32 = 0x0000;
const STATUS: u32 = 0x0008;
/// Solo letto (igc): bit 9, NVM riletta dopo il reset.
const EECD: u32 = 0x0010;
const EECD_AUTO_RD: u32 = 1 << 9;
const EERD: u32 = 0x0014;
const CTRL_EXT: u32 = 0x0018;
const MDIC: u32 = 0x0020;
const IMC: u32 = 0x150C;
const EIMC: u32 = 0x1528;
const RCTL: u32 = 0x0100;
const TCTL: u32 = 0x0400;
const MTA: u32 = 0x5200;
const RAL: u32 = 0x5400;
const RAH: u32 = 0x5404;
const RDBAL: u32 = 0xC000;
const RDBAH: u32 = 0xC004;
const RDLEN: u32 = 0xC008;
const SRRCTL: u32 = 0xC00C;
const RDH: u32 = 0xC010;
const RDT: u32 = 0xC018;
const RXDCTL: u32 = 0xC028;
const TDBAL: u32 = 0xE000;
const TDBAH: u32 = 0xE004;
const TDLEN: u32 = 0xE008;
const TDH: u32 = 0xE010;
const TDT: u32 = 0xE018;
const TXDCTL: u32 = 0xE028;

/// Ferma il bus master della scheda; STATUS dice quando è fermo.
const CTRL_MASTER_DISABLE: u32 = 1 << 2;
const STATUS_MASTER_ENABLE: u32 = 1 << 19;
/// Velocità e duplex forzati: si tolgono, decide l'autonegoziazione.
const CTRL_FORCE: u32 = 1 << 11 | 1 << 12;
const CTRL_SLU: u32 = 1 << 6;
const CTRL_RST: u32 = 1 << 26;
/// Reset della PHY: vietato (la PHY la lascia com'è il firmware della scheda).
const CTRL_PHY_RST: u32 = 1 << 31;
/// Avvisa il firmware di gestione della scheda che un driver ha preso la scheda.
const CTRL_EXT_DRV_LOAD: u32 = 1 << 28;
const STATUS_LU: u32 = 1 << 1;
/// MDIC: scrittura (OP = 01) del registro 0 (BMCR, IEEE 802.3 clausola 22) della PHY 1 con
/// autonegoziazione accesa e riavviata. Dopo il reset della scheda la PHY non sempre rinegozia
/// da sola (QEMU no): senza questo il collegamento resta giù. È l'unico comando PHY ammesso.
const MDIC_AN_RESTART: u32 = 1 << 26 | 1 << 21 | (1 << 12 | 1 << 9);
const MDIC_READY: u32 = 1 << 28;
const QUEUE_ENABLE: u32 = 1 << 25;
/// RCTL: ricezione (EN), multicast tutto (MPE: IPv6), broadcast (BAM), FCS tolta (SECRC).
const RCTL_VAL: u32 = 1 << 1 | 1 << 4 | 1 << 15 | 1 << 26;
/// TCTL: trasmissione (EN), frame corti riempiti (PSP), soglia collisioni e distanza standard.
const TCTL_VAL: u32 = 1 << 1 | 1 << 3 | 0x0F << 4 | 0x3F << 12;
/// SRRCTL: buffer da 2 KB, descrittori avanzati a un buffer, scarto se l'anello è pieno.
const SRRCTL_VAL: u32 = 2 | 1 << 25 | 1 << 31;

const RX_N: usize = 32;
const TX_N: usize = 8;
const BUF: usize = 2048;
const RX_RING: usize = 0;
const TX_RING: usize = 0x200;
const RX_BUFS: usize = 0x1000;
const TX_BUFS: usize = RX_BUFS + RX_N * BUF;
pub const DMA_LEN: usize = TX_BUFS + TX_N * BUF;

/// Stato del descrittore: fatto (DD), fine pacchetto (EOP), errori RX (bit 20-31).
const DD: u32 = 1;
const EOP: u32 = 1 << 1;
const RX_ERR: u32 = 0xFFF0_0000;
/// Comando TX: EOP, IFCS, RS, DEXT; tipo 3 = dati avanzati.
const TX_CMD: u32 = 1 << 24 | 1 << 25 | 1 << 27 | 1 << 29 | 3 << 20;

/// Registri che il driver può toccare (corazza). Niente EEPROM/flash in scrittura (EECD, EEWR,
/// FLA, FLSW), della PHY solo il riavvio dell'autonegoziazione, niente code oltre la 0, niente
/// filtri di gestione.
pub const POLICY: Policy = Policy { name: "igb", regs: REGS, max_faults: 0 };
const REGS: &[Reg] = &[
    reg(CTRL, 4, Acc::Bits(!CTRL_PHY_RST)),
    reg(STATUS, 4, Acc::Ro),
    reg(EERD, 4, Acc::Bits(0xFFFC | 1)),
    reg(CTRL_EXT, 4, Acc::Rw),
    reg(MDIC, 4, Acc::Values(&[MDIC_AN_RESTART])),
    reg(IMC, 4, Acc::Rw),
    reg(EIMC, 4, Acc::Rw),
    reg(RCTL, 4, Acc::Values(&[0, RCTL_VAL])),
    reg(TCTL, 4, Acc::Values(&[0, TCTL_VAL])),
    reg(MTA, 0x200, Acc::Rw),
    reg(RAL, 4, Acc::Rw),
    reg(RAH, 4, Acc::Rw),
    reg(RDBAL, 4, Acc::Dma32 { span: (RX_N * 16) as u32 }),
    reg(RDBAH, 4, Acc::DmaHi),
    reg(RDLEN, 4, Acc::Values(&[(RX_N * 16) as u32])),
    reg(SRRCTL, 4, Acc::Values(&[SRRCTL_VAL])),
    reg(RDH, 4, Acc::Rw),
    reg(RDT, 4, Acc::Rw),
    reg(RXDCTL, 4, Acc::Rw),
    reg(TDBAL, 4, Acc::Dma32 { span: (TX_N * 16) as u32 }),
    reg(TDBAH, 4, Acc::DmaHi),
    reg(TDLEN, 4, Acc::Values(&[(TX_N * 16) as u32])),
    reg(TDH, 4, Acc::Rw),
    reg(TDT, 4, Acc::Rw),
    reg(TXDCTL, 4, Acc::Rw),
];

/// Come `POLICY`, per igc: niente EEPROM e niente PHY.
pub const POLICY_IGC: Policy = Policy { name: "igc", regs: REGS_IGC, max_faults: 0 };
const REGS_IGC: &[Reg] = &[
    reg(CTRL, 4, Acc::Bits(!CTRL_PHY_RST)),
    reg(STATUS, 4, Acc::Ro),
    reg(EECD, 4, Acc::Ro),
    reg(CTRL_EXT, 4, Acc::Rw),
    reg(IMC, 4, Acc::Rw),
    reg(EIMC, 4, Acc::Rw),
    reg(RCTL, 4, Acc::Values(&[0, RCTL_VAL])),
    reg(TCTL, 4, Acc::Values(&[0, TCTL_VAL])),
    reg(MTA, 0x200, Acc::Rw),
    reg(RAL, 4, Acc::Ro),
    reg(RAH, 4, Acc::Ro),
    reg(RDBAL, 4, Acc::Dma32 { span: (RX_N * 16) as u32 }),
    reg(RDBAH, 4, Acc::DmaHi),
    reg(RDLEN, 4, Acc::Values(&[(RX_N * 16) as u32])),
    reg(SRRCTL, 4, Acc::Values(&[SRRCTL_VAL])),
    reg(RDH, 4, Acc::Rw),
    reg(RDT, 4, Acc::Rw),
    reg(RXDCTL, 4, Acc::Rw),
    reg(TDBAL, 4, Acc::Dma32 { span: (TX_N * 16) as u32 }),
    reg(TDBAH, 4, Acc::DmaHi),
    reg(TDLEN, 4, Acc::Values(&[(TX_N * 16) as u32])),
    reg(TDH, 4, Acc::Rw),
    reg(TDT, 4, Acc::Rw),
    reg(TXDCTL, 4, Acc::Rw),
];

pub struct Igb<H: Hw> {
    hw: H,
    name: &'static str,
    mac: [u8; 6],
    rx: usize,
    tx: usize,
    /// Descrittori di trasmissione consegnati e non ancora visti finiti.
    tx_busy: [bool; TX_N],
}

impl<H: Hw> Igb<H> {
    fn eeprom(hw: &mut H, word: u32) -> Option<u16> {
        hw.w32(EERD, word << 2 | 1);
        let mut v = 0;
        hw.wait(10_000, |h| {
            v = h.r32(EERD);
            v & 2 != 0
        })
        .then_some((v >> 16) as u16)
    }

    /// I225/I226: come `init`, con l'avvio di igc.
    pub fn init_igc(hw: H) -> Result<Self, Error> {
        Self::start(hw, true)
    }

    pub fn init(hw: H) -> Result<Self, Error> {
        Self::start(hw, false)
    }

    fn start(mut hw: H, igc: bool) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN {
            return Err(Error::Dma);
        }
        hw.w32(IMC, u32::MAX);
        hw.w32(EIMC, u32::MAX);
        hw.w32(RCTL, 0);
        hw.w32(TCTL, 0);
        if igc {
            // Il firmware del PC può aver usato la scheda (avvio da rete): prima si ferma il DMA.
            let c = hw.r32(CTRL);
            hw.w32(CTRL, c & !CTRL_PHY_RST | CTRL_MASTER_DISABLE);
            hw.wait(80_000, |h| h.r32(STATUS) & STATUS_MASTER_ENABLE == 0);
        }
        let c = hw.r32(CTRL);
        hw.w32(CTRL, c & !CTRL_PHY_RST | CTRL_RST);
        // Durante il reset la scheda non risponde: si aspetta 1 ms prima di rileggere.
        let t = hw.now_us();
        hw.wait(5_000, |h| h.now_us() > t + 1000);
        if !hw.wait(100_000, |h| h.r32(CTRL) & CTRL_RST == 0) {
            return Err(Error::Reset);
        }
        if igc {
            // Senza conferma si prosegue: il MAC si controlla sotto.
            hw.wait(20_000, |h| h.r32(EECD) & EECD_AUTO_RD != 0);
        }
        hw.w32(IMC, u32::MAX);
        hw.w32(EIMC, u32::MAX);
        let ext = hw.r32(CTRL_EXT);
        hw.w32(CTRL_EXT, ext | CTRL_EXT_DRV_LOAD);
        let c = hw.r32(CTRL);
        let off = CTRL_PHY_RST | if igc { CTRL_FORCE | CTRL_MASTER_DISABLE } else { 0 };
        hw.w32(CTRL, c & !off | CTRL_SLU);
        if !igc {
            hw.w32(MDIC, MDIC_AN_RESTART);
        }
        if !igc && !hw.wait(10_000, |h| h.r32(MDIC) & MDIC_READY != 0) {
            return Err(Error::Init);
        }
        // MAC: dai registri di indirizzo (caricati dalla NVM al reset), se no dalla EEPROM.
        let (lo, hi) = (hw.r32(RAL), hw.r32(RAH));
        let mut mac = [0u8; 6];
        if hi & 1 << 31 != 0 {
            mac[..4].copy_from_slice(&lo.to_le_bytes());
            mac[4..].copy_from_slice(&hi.to_le_bytes()[..2]);
        } else if igc {
            return Err(Error::Mac);
        } else {
            for i in 0..3 {
                let w = Self::eeprom(&mut hw, i).ok_or(Error::Mac)?.to_le_bytes();
                mac[2 * i as usize..2 * i as usize + 2].copy_from_slice(&w);
            }
            hw.w32(RAL, u32::from_le_bytes([mac[0], mac[1], mac[2], mac[3]]));
            hw.w32(RAH, u32::from_le_bytes([mac[4], mac[5], 0, 0]) | 1 << 31);
        }
        if !mac_ok(&mac) {
            return Err(Error::Mac);
        }
        for i in 0..128 {
            hw.w32(MTA + 4 * i, 0);
        }
        // Ricezione.
        for i in 0..RX_N {
            hw.dma_w64(RX_RING + i * 16, base + (RX_BUFS + i * BUF) as u64);
            hw.dma_w64(RX_RING + i * 16 + 8, 0);
        }
        let rx = base + RX_RING as u64;
        hw.w32(RDBAL, rx as u32);
        hw.w32(RDBAH, (rx >> 32) as u32);
        hw.w32(RDLEN, (RX_N * 16) as u32);
        hw.w32(SRRCTL, SRRCTL_VAL);
        hw.w32(RDH, 0);
        hw.w32(RDT, 0);
        let v = hw.r32(RXDCTL);
        hw.w32(RXDCTL, v | QUEUE_ENABLE);
        if !hw.wait(100_000, |h| h.r32(RXDCTL) & QUEUE_ENABLE != 0) {
            return Err(Error::Init);
        }
        hw.w32(RCTL, RCTL_VAL);
        hw.w32(RDT, (RX_N - 1) as u32);
        // Trasmissione.
        hw.dma_write(TX_RING, &[0u8; TX_N * 16]);
        let tx = base + TX_RING as u64;
        hw.w32(TDBAL, tx as u32);
        hw.w32(TDBAH, (tx >> 32) as u32);
        hw.w32(TDLEN, (TX_N * 16) as u32);
        hw.w32(TDH, 0);
        hw.w32(TDT, 0);
        let v = hw.r32(TXDCTL);
        hw.w32(TXDCTL, v | QUEUE_ENABLE);
        if !hw.wait(100_000, |h| h.r32(TXDCTL) & QUEUE_ENABLE != 0) {
            return Err(Error::Init);
        }
        hw.w32(TCTL, TCTL_VAL);
        Ok(Igb { hw, name: if igc { "igc" } else { "igb" }, mac, rx: 0, tx: 0, tx_busy: [false; TX_N] })
    }

    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }
}

impl<H: Hw> Nic for Igb<H> {
    fn name(&self) -> &'static str {
        self.name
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
        if self.tx_busy[i] && !self.hw.wait(10_000, |h| h.dma_r32(d + 12) & DD != 0) {
            return false;
        }
        let buf = TX_BUFS + i * BUF;
        self.hw.dma_write(buf, frame);
        let addr = self.hw.dma_base() + buf as u64;
        self.hw.dma_w64(d, addr);
        self.hw.dma_w32(d + 8, TX_CMD | frame.len() as u32);
        self.hw.dma_w32(d + 12, (frame.len() as u32) << 14);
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
            let st = self.hw.dma_r32(d + 8);
            if st & DD == 0 || st == u32::MAX {
                return None;
            }
            let len = (self.hw.dma_r32(d + 12) & 0xFFFF) as usize;
            let ok = st & EOP != 0 && st & RX_ERR == 0 && (14..=FRAME_MAX).contains(&len);
            let n = len.min(out.len());
            if ok {
                self.hw.dma_read(RX_BUFS + i * BUF, &mut out[..n]);
            }
            // Di nuovo in forma di lettura: la riscrittura ha coperto l'indirizzo del buffer.
            let addr = self.hw.dma_base() + (RX_BUFS + i * BUF) as u64;
            self.hw.dma_w64(d, addr);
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
