//! AMD PCnet-PCI II (Am79C970A) e PCnet-FAST III (Am79C973): la scheda emulata da QEMU
//! (`-device pcnet`) e quella predefinita di VirtualBox per molti sistemi ospiti. Scritto dai
//! datasheet AMD (registri CSR/BCR, blocco di inizializzazione, descrittori in stile 2).
//!
//! Accesso a 16 bit (WIO): l'indirizzo del registro va in RAP, il valore passa da RDP (CSR) o
//! BDP (BCR). Stile software 2 (BCR20): strutture a 32 bit, anelli di descrittori da 16 byte.
//! La scheda possiede un descrittore finché il bit OWN è 1. DMA a 32 bit: zona sotto 4 GB.

use crate::cage::{reg, Acc, Policy, Reg};
use crate::{mac_ok, Error, Hw, Nic, FRAME_MAX};

/// Am79C970A/Am79C973 (1022:2000), Am79C978 HomePNA (1022:2001), clone Trident (1023:2000).
pub const IDS: &[(u16, u16)] = &[(0x1022, 0x2000), (0x1022, 0x2001), (0x1023, 0x2000)];

const APROM: u32 = 0x00;
const RDP: u32 = 0x10;
const RAP: u32 = 0x12;
const RESET: u32 = 0x14;
const BDP: u32 = 0x16;

const CSR0_INIT: u16 = 1 << 0;
const CSR0_STRT: u16 = 1 << 1;
const CSR0_TDMD: u16 = 1 << 3;
const CSR0_IDON: u16 = 1 << 8;
/// CSR4: valore di reset (0x0115) più riempimento automatico dei frame corti (APAD_XMT).
const CSR4_VAL: u16 = 0x0115 | 1 << 11;
/// BCR20: strutture a 32 bit (SSIZE32) e stile software 2 (PCnet-PCI).
const BCR20_VAL: u16 = 1 << 8 | 2;
/// BCR4: LED0 = stato del collegamento (LNKSTE); il bit 15 dice se il LED è acceso.
const BCR4_LNK: u16 = 1 << 15;

const OWN: u32 = 1 << 31;
const ERR: u32 = 1 << 30;
const STP: u32 = 1 << 25;
const ENP: u32 = 1 << 24;
/// Bit 12-15 del conteggio: sempre 1 (il conteggio è in complemento a due).
const ONES: u32 = 0xF000;

const RX_N: usize = 16;
const TX_N: usize = 8;
const BUF: usize = 1536;
const IB: usize = 0;
const RX_RING: usize = 0x100;
const TX_RING: usize = 0x200;
const RX_BUFS: usize = 0x400;
const TX_BUFS: usize = RX_BUFS + RX_N * BUF;
pub const DMA_LEN: usize = TX_BUFS + TX_N * BUF;

/// Registri che il driver può toccare (corazza). CSR e BCR passano da RDP/BDP: la corazza vede
/// le porte, non il registro interno; il resto del confine lo tiene l'IOMMU.
pub const POLICY: Policy = Policy { name: "pcnet", regs: REGS, max_faults: 0 };
const REGS: &[Reg] = &[
    reg(APROM, 16, Acc::Ro),
    reg(RDP, 2, Acc::Rw),
    reg(RAP, 2, Acc::Bits(0x7F)),
    reg(RESET, 2, Acc::Ro),
    reg(BDP, 2, Acc::Rw),
];

fn bcnt(n: usize) -> u32 {
    ONES | (n as u32).wrapping_neg() & 0x0FFF
}

pub struct Pcnet<H: Hw> {
    hw: H,
    mac: [u8; 6],
    rx: usize,
    tx: usize,
}

impl<H: Hw> Pcnet<H> {
    fn csr_w(&mut self, n: u16, v: u16) {
        self.hw.w16(RAP, n);
        self.hw.w16(RDP, v);
    }
    fn csr_r(&mut self, n: u16) -> u16 {
        self.hw.w16(RAP, n);
        self.hw.r16(RDP)
    }
    fn bcr_w(&mut self, n: u16, v: u16) {
        self.hw.w16(RAP, n);
        self.hw.w16(BDP, v);
    }
    fn bcr_r(&mut self, n: u16) -> u16 {
        self.hw.w16(RAP, n);
        self.hw.r16(BDP)
    }

    pub fn init(mut hw: H) -> Result<Self, Error> {
        let base = hw.dma_base();
        if hw.dma_len() < DMA_LEN || base + DMA_LEN as u64 > 1 << 32 {
            return Err(Error::Dma);
        }
        // Leggere RESET azzera la scheda e la lascia ferma (STOP) in modo a 16 bit.
        let _ = hw.r16(RESET);
        let t = hw.now_us();
        hw.wait(1000, |h| h.now_us() > t + 10);
        let mut mac = [0u8; 6];
        for (i, b) in mac.iter_mut().enumerate() {
            *b = hw.r8(APROM + i as u32);
        }
        if !mac_ok(&mac) {
            return Err(Error::Mac);
        }
        let mut p = Pcnet { hw, mac, rx: 0, tx: 0 };
        p.bcr_w(20, BCR20_VAL);
        // Blocco di inizializzazione (stile 2): modo, log2 degli anelli, MAC, filtro multicast
        // tutto aperto (lo filtra lo stack), indirizzi degli anelli.
        let mut ib = [0u8; 28];
        ib[2] = (RX_N.trailing_zeros() as u8) << 4;
        ib[3] = (TX_N.trailing_zeros() as u8) << 4;
        ib[4..10].copy_from_slice(&mac);
        ib[12..20].fill(0xFF);
        ib[20..24].copy_from_slice(&((base + RX_RING as u64) as u32).to_le_bytes());
        ib[24..28].copy_from_slice(&((base + TX_RING as u64) as u32).to_le_bytes());
        p.hw.dma_write(IB, &ib);
        for i in 0..RX_N {
            let d = RX_RING + i * 16;
            p.hw.dma_w32(d, (base + (RX_BUFS + i * BUF) as u64) as u32);
            p.hw.dma_w32(d + 8, 0);
            p.hw.dma_w32(d + 12, 0);
            p.hw.dma_w32(d + 4, OWN | bcnt(BUF));
        }
        for i in 0..TX_N {
            p.hw.dma_write(TX_RING + i * 16, &[0; 16]);
        }
        let ib_addr = (base + IB as u64) as u32;
        p.csr_w(1, ib_addr as u16);
        p.csr_w(2, (ib_addr >> 16) as u16);
        p.csr_w(4, CSR4_VAL);
        p.csr_w(0, CSR0_INIT);
        if !p.hw.wait(100_000, |h| {
            h.w16(RAP, 0);
            h.r16(RDP) & CSR0_IDON != 0
        }) {
            return Err(Error::Init);
        }
        // Avvio; scrivere 1 su IDON lo azzera.
        p.csr_w(0, CSR0_STRT | CSR0_IDON);
        if p.csr_r(0) & CSR0_STRT == 0 {
            return Err(Error::Init);
        }
        Ok(p)
    }

    pub fn hw(&mut self) -> &mut H {
        &mut self.hw
    }
}

impl<H: Hw> Nic for Pcnet<H> {
    fn name(&self) -> &'static str {
        "pcnet"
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
        if !self.hw.wait(10_000, |h| h.dma_r32(d + 4) & OWN == 0) {
            return false;
        }
        let buf = TX_BUFS + i * BUF;
        self.hw.dma_write(buf, frame);
        let addr = (self.hw.dma_base() + buf as u64) as u32;
        self.hw.dma_w32(d, addr);
        self.hw.dma_w32(d + 8, 0);
        // OWN per ultimo: da qui il descrittore è della scheda.
        self.hw.dma_w32(d + 4, OWN | STP | ENP | bcnt(frame.len()));
        self.tx = (i + 1) % TX_N;
        self.csr_w(0, CSR0_TDMD);
        true
    }

    fn recv(&mut self, out: &mut [u8]) -> Option<usize> {
        loop {
            let d = RX_RING + self.rx * 16;
            let st = self.hw.dma_r32(d + 4);
            if st & OWN != 0 {
                return None;
            }
            // Byte ricevuti, FCS compresa.
            let len = (self.hw.dma_r32(d + 8) & 0x0FFF) as usize;
            let ok = st & (ERR | STP | ENP) == STP | ENP && (14 + 4..=FRAME_MAX + 4).contains(&len);
            let n = len.saturating_sub(4).min(out.len());
            if ok {
                self.hw.dma_read(RX_BUFS + self.rx * BUF, &mut out[..n]);
            }
            self.hw.dma_w32(d + 8, 0);
            self.hw.dma_w32(d + 4, OWN | bcnt(BUF));
            self.rx = (self.rx + 1) % RX_N;
            if ok {
                return Some(n);
            }
        }
    }

    fn link(&mut self) -> bool {
        self.bcr_r(4) & BCR4_LNK != 0
    }
}
