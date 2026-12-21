//! Realtek RTL8139 (e cloni con lo stesso chip): la scheda Fast Ethernet più diffusa dei PC
//! 1998-2008, emulata da QEMU (`-device rtl8139`) e da molti hypervisor. Scritto dal datasheet
//! Realtek RTL8139C(L)+ (registri, anello di ricezione, 4 descrittori di trasmissione).
//!
//! Ricezione: un anello unico da 8 KB in cui la scheda scrive i pacchetti uno dopo l'altro, ognuno
//! preceduto da 4 byte (stato, lunghezza con FCS), allineati a 4 byte. Con WRAP la scheda scrive
//! oltre la fine dell'anello invece di tornare all'inizio: dopo l'anello c'è spazio per un frame.
//! Trasmissione: 4 buffer fissi, a turno; ogni registro di stato TSD dice se il suo è libero.
//! DMA a 32 bit: la zona deve stare sotto 4 GB.

use crate::cage::{reg, Acc, Policy, Reg};
use crate::{mac_ok, Error, Hw, Nic, FRAME_MAX};

/// Schede servite: RTL8139/8139C/8139C+ e le schede di altre marche con lo stesso chip
/// (ID dalla tabella di Linux `8139too.c`/`8139cp.c`; l'RTL8129, con PHY esterno, no).
pub const IDS: &[(u16, u16)] = &[
    (0x10EC, 0x8139),
    (0x10EC, 0x8138),
    (0x1113, 0x1211),
    (0x1500, 0x1360),
    (0x4033, 0x1360),
    (0x1186, 0x1300),
    (0x1186, 0x1340),
    (0x13D1, 0xAB06),
    (0x1259, 0xA117),
    (0x1259, 0xA11E),
    (0x14EA, 0xAB06),
    (0x14EA, 0xAB07),
    (0x11DB, 0x1234),
    (0x1432, 0x9130),
    (0x02AC, 0x1012),
    (0x018A, 0x0106),
    (0x126C, 0x1211),
    (0x1743, 0x8139),
    (0x021B, 0x8139),
    (0x16EC, 0xAB06),
    (0x0357, 0x000A),
];

const IDR: u32 = 0x00;
const MAR: u32 = 0x08;
const TSD: u32 = 0x10;
const TSAD: u32 = 0x20;
const RBSTART: u32 = 0x30;
const CR: u32 = 0x37;
const CAPR: u32 = 0x38;
const IMR: u32 = 0x3C;
const ISR: u32 = 0x3E;
const TCR: u32 = 0x40;
const RCR: u32 = 0x44;
const BMSR: u32 = 0x64;

const CR_RST: u8 = 1 << 4;
const CR_RE: u8 = 1 << 3;
const CR_TE: u8 = 1 << 2;
const CR_BUFE: u8 = 1 << 0;

/// TSD: lunghezza (bit 0-12), OWN = DMA finito e buffer di nuovo nostro (bit 13).
const TSD_OWN: u32 = 1 << 13;
const TSD_SIZE: u32 = 0x1FFF;
/// Soglia di trasmissione anticipata (bit 16-21, unità di 32 byte): 256 byte.
const TSD_ERTXTH: u32 = 8 << 16;

/// RCR: broadcast (AB), multicast (AM), al nostro MAC (APM), WRAP, DMA senza limite,
/// nessuna soglia di FIFO (pacchetto intero prima del DMA), anello da 8 KB + 16.
const RCR_VAL: u32 = 1 << 3 | 1 << 2 | 1 << 1 | 1 << 7 | 7 << 8 | 7 << 13;
/// TCR: intervallo tra frame standard (IFG = 11b), DMA a 2048 byte.
const TCR_VAL: u32 = 3 << 24 | 7 << 8;

/// Stato del pacchetto ricevuto: ricevuto bene (ROK).
const RX_ROK: u16 = 1;
/// Lunghezza scritta dalla scheda mentre il DMA del pacchetto è ancora in corso.
const RX_EARLY: u16 = 0xFFF0;

const RING: usize = 8192;
const RX_OFF: usize = 0;
/// Anello + 16 byte + spazio per un frame scritto oltre la fine (WRAP).
const RX_LEN: usize = RING + 16 + 1536;
const TX_OFF: usize = 12288;
const TX_BUF: usize = 2048;
const TX_N: usize = 4;
/// Zona DMA minima.
pub const DMA_LEN: usize = TX_OFF + TX_N * TX_BUF;

/// Registri che il driver può toccare (corazza). Niente EEPROM (9346CR), niente CONFIG.
pub const POLICY: Policy = Policy { name: "rtl8139", regs: REGS, max_faults: 0 };
const REGS: &[Reg] = &[
    reg(IDR, 6, Acc::Ro),
    reg(MAR, 8, Acc::Rw),
    reg(TSD, 16, Acc::Bits(TSD_SIZE | 0x3F << 16)),
    reg(TSAD, 16, Acc::Dma32 { span: TX_BUF as u32 }),
    reg(RBSTART, 4, Acc::Dma32 { span: RX_LEN as u32 }),
    reg(CR, 1, Acc::Bits((CR_RST | CR_RE | CR_TE) as u32)),
    reg(CAPR, 2, Acc::Rw),
    reg(IMR, 2, Acc::Rw),
    reg(ISR, 2, Acc::Rw),
    reg(TCR, 4, Acc::Values(&[TCR_VAL])),
    reg(RCR, 4, Acc::Values(&[RCR_VAL])),
    reg(BMSR, 2, Acc::Ro),
];

pub struct Rtl8139<H: Hw> {
    hw: H,
    mac: [u8; 6],
    rx: usize,
    tx: usize,
}

impl<H: Hw> Rtl8139<H> {
    pub fn init(mut hw: H) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN || base + DMA_LEN as u64 > 1 << 32 {
            return Err(Error::Dma);
        }
        hw.w8(CR, CR_RST);
        if !hw.wait(100_000, |h| h.r8(CR) & CR_RST == 0) {
            return Err(Error::Reset);
        }
        let mut mac = [0u8; 6];
        for (i, b) in mac.iter_mut().enumerate() {
            *b = hw.r8(IDR + i as u32);
        }
        if !mac_ok(&mac) {
            return Err(Error::Mac);
        }
        hw.w16(IMR, 0);
        hw.w16(ISR, 0xFFFF);
        hw.w32(RBSTART, (base + RX_OFF as u64) as u32);
        for i in 0..TX_N {
            hw.w32(TSAD + 4 * i as u32, (base + (TX_OFF + i * TX_BUF) as u64) as u32);
        }
        // Il datasheet chiede ricezione e trasmissione accese prima di RCR e TCR.
        hw.w8(CR, CR_RE | CR_TE);
        hw.w32(RCR, RCR_VAL);
        hw.w32(TCR, TCR_VAL);
        // Tutti i gruppi multicast (IPv6, mDNS): il filtro lo fa lo stack.
        hw.w32(MAR, u32::MAX);
        hw.w32(MAR + 4, u32::MAX);
        hw.w16(CAPR, (RX_OFF as u16).wrapping_sub(16));
        Ok(Rtl8139 { hw, mac, rx: 0, tx: 0 })
    }

    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }

    /// Riparte da capo con la ricezione (dopo un pacchetto rovinato nell'anello).
    fn rx_reset(&mut self) {
        self.hw.w8(CR, CR_TE);
        self.hw.w8(CR, CR_RE | CR_TE);
        self.hw.w32(RCR, RCR_VAL);
        self.rx = 0;
        self.hw.w16(CAPR, 0u16.wrapping_sub(16));
    }
}

impl<H: Hw> Nic for Rtl8139<H> {
    fn name(&self) -> &'static str {
        "rtl8139"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        if frame.is_empty() || frame.len() > FRAME_MAX {
            return false;
        }
        let i = self.tx;
        let tsd = TSD + 4 * i as u32;
        if !self.hw.wait(10_000, |h| h.r32(tsd) & TSD_OWN != 0) {
            return false;
        }
        let off = TX_OFF + i * TX_BUF;
        self.hw.dma_write(off, frame);
        // Frame corti: riempiti a 60 byte (la scheda non lo fa da sola).
        let len = frame.len().max(60);
        if frame.len() < len {
            self.hw.dma_write(off + frame.len(), &[0u8; 60][..len - frame.len()]);
        }
        self.hw.w32(tsd, len as u32 | TSD_ERTXTH);
        self.tx = (i + 1) % TX_N;
        true
    }

    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        if self.hw.r8(CR) & CR_BUFE != 0 {
            return None;
        }
        let mut h = [0u8; 4];
        self.hw.dma_read(RX_OFF + self.rx, &mut h);
        let status = u16::from_le_bytes([h[0], h[1]]);
        let len = u16::from_le_bytes([h[2], h[3]]);
        if len == RX_EARLY {
            return None;
        }
        let len = len as usize;
        if status & RX_ROK == 0 || !(4 + 14..=FRAME_MAX + 4 + 4).contains(&len) {
            self.rx_reset();
            return None;
        }
        let n = (len - 4).min(FRAME_MAX).min(out.len());
        self.hw.dma_read(RX_OFF + self.rx + 4, &mut out[..n]);
        self.rx = ((self.rx + len + 4 + 3) & !3) % RING;
        self.hw.w16(CAPR, (self.rx as u16).wrapping_sub(16));
        // Conferma ricezione e trabocchi (scrivere 1 azzera).
        self.hw.w16(ISR, 1 | 1 << 4 | 1 << 6);
        Some(n)
    }

    fn link(&mut self) -> bool {
        self.hw.r16(BMSR) & 1 << 2 != 0
    }
}
