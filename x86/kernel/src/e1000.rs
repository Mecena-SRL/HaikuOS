//! Driver Intel e1000 (82540EM, 82545EM, 82574L): la scheda predefinita di VirtualBox e di QEMU.
//! Descrittori legacy, polling, niente interrupt. Memoria presa all'avvio (128 KB), nessuna
//! allocazione nel percorso dei pacchetti. Provato in QEMU; VirtualBox e schede vere: da verificare.
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use haiku_net::MTU as FRAME_MAX;

use crate::blkdev::{window, Dma};
use crate::console::puts;
use crate::nic::Port;
use crate::{pci, timer};

/// ID PCI supportati (vendor Intel 0x8086).
const IDS: &[u16] = &[0x100E, 0x100F, 0x1004];
const N: usize = 32;
const TN: usize = 8;
const BUF: usize = 2048;
/// Disposizione nella regione DMA: anelli RX e TX, poi i buffer.
const TX_RING: usize = N * 16;
const RX_BUFS: usize = 4096;
const TX_BUFS: usize = RX_BUFS + N * BUF;

const CTRL: usize = 0x0000;
const STATUS: usize = 0x0008;
const EERD: usize = 0x0014;
const ICR: usize = 0x00C0;
const IMC: usize = 0x00D8;
const RCTL: usize = 0x0100;
const TCTL: usize = 0x0400;
const TIPG: usize = 0x0410;
const RDBAL: usize = 0x2800;
const RDBAH: usize = 0x2804;
const RDLEN: usize = 0x2808;
const RDH: usize = 0x2810;
const RDT: usize = 0x2818;
const TDBAL: usize = 0x3800;
const TDBAH: usize = 0x3804;
const TDLEN: usize = 0x3808;
const TDH: usize = 0x3810;
const TDT: usize = 0x3818;
const MTA: usize = 0x5200;
const RAL: usize = 0x5400;
const RAH: usize = 0x5404;

pub struct E1000 {
    base: usize,
    mem: Dma,
    rx_next: usize,
    tx_next: usize,
    pub mac: [u8; 6],
}

impl E1000 {
    fn r(&self, o: usize) -> u32 {
        unsafe { read_volatile((self.base + o) as *const u32) }
    }
    fn w(&self, o: usize, v: u32) {
        unsafe { write_volatile((self.base + o) as *mut u32, v) }
    }
    fn at(&self, off: usize) -> usize {
        self.mem.phys as usize + off
    }

    fn eeprom(&self, word: u32) -> Option<u16> {
        self.w(EERD, word << 8 | 1);
        let end = timer::now_us() + 10_000;
        loop {
            let v = self.r(EERD);
            if v & 1 << 4 != 0 {
                return Some((v >> 16) as u16);
            }
            if timer::now_us() > end {
                return None;
            }
        }
    }

    fn init(base: usize) -> Option<E1000> {
        let mem = Dma::new(5)?;
        let mut e = E1000 { base, mem, rx_next: 0, tx_next: 0, mac: [0; 6] };
        e.w(IMC, u32::MAX);
        e.w(CTRL, e.r(CTRL) | 1 << 26);
        if !crate::blkdev::wait_until(100_000, || e.r(CTRL) & 1 << 26 == 0) {
            return None;
        }
        e.w(IMC, u32::MAX);
        let _ = e.r(ICR);
        // Link su (SLU), velocità automatica (ASDE); niente reset PHY, niente VLAN.
        e.w(CTRL, (e.r(CTRL) | 1 << 6 | 1 << 5) & !(1 << 3 | 1 << 7 | 1 << 30 | 1 << 31));
        for i in 0..128 {
            e.w(MTA + 4 * i, 0);
        }
        let (lo, hi) = (e.r(RAL), e.r(RAH));
        if hi & 1 << 31 != 0 {
            e.mac[..4].copy_from_slice(&lo.to_le_bytes());
            e.mac[4..].copy_from_slice(&hi.to_le_bytes()[..2]);
        } else {
            for i in 0..3 {
                let v = e.eeprom(i)?.to_le_bytes();
                e.mac[2 * i as usize..2 * i as usize + 2].copy_from_slice(&v);
            }
            e.w(RAL, u32::from_le_bytes([e.mac[0], e.mac[1], e.mac[2], e.mac[3]]));
            e.w(RAH, u32::from_le_bytes([e.mac[4], e.mac[5], 0, 0]) | 1 << 31);
        }
        // RX: N descrittori, buffer da 2 KB, broadcast e multicast accettati, CRC tolto.
        for i in 0..N {
            let d = e.at(i * 16);
            unsafe {
                write_volatile(d as *mut u64, (e.at(RX_BUFS + i * BUF)) as u64);
                write_volatile((d + 8) as *mut u64, 0);
            }
        }
        let rx = e.at(0) as u64;
        e.w(RDBAL, rx as u32);
        e.w(RDBAH, (rx >> 32) as u32);
        e.w(RDLEN, (N * 16) as u32);
        e.w(RDH, 0);
        e.w(RDT, (N - 1) as u32);
        e.w(RCTL, 1 << 1 | 1 << 4 | 1 << 15 | 1 << 26);
        // TX: TN descrittori, padding dei pacchetti corti, collisioni standard.
        let tx = e.at(TX_RING) as u64;
        e.w(TDBAL, tx as u32);
        e.w(TDBAH, (tx >> 32) as u32);
        e.w(TDLEN, (TN * 16) as u32);
        e.w(TDH, 0);
        e.w(TDT, 0);
        e.w(TCTL, 1 << 1 | 1 << 3 | 0x0F << 4 | 0x40 << 12);
        e.w(TIPG, 0x0060_200A);
        if !crate::blkdev::wait_until(2_000_000, || e.r(STATUS) & 1 << 1 != 0) {
            puts("[e1000] link giù: continuo\n");
        }
        Some(e)
    }

    pub fn send(&mut self, frame: &[u8]) -> bool {
        if frame.is_empty() || frame.len() > FRAME_MAX {
            return false;
        }
        let i = self.tx_next;
        let buf = self.at(TX_BUFS + i * BUF);
        let d = self.at(TX_RING + i * 16);
        unsafe {
            core::ptr::copy_nonoverlapping(frame.as_ptr(), buf as *mut u8, frame.len());
            write_volatile(d as *mut u64, buf as u64);
            write_volatile((d + 8) as *mut u16, frame.len() as u16);
            write_volatile((d + 10) as *mut u8, 0);
            // EOP, IFCS, RS.
            write_volatile((d + 11) as *mut u8, 0x0B);
            write_volatile((d + 12) as *mut u8, 0);
        }
        fence(Ordering::SeqCst);
        self.tx_next = (i + 1) % TN;
        self.w(TDT, self.tx_next as u32);
        let end = timer::now_us() + 100_000;
        while unsafe { read_volatile((d + 12) as *const u8) } & 1 == 0 {
            if timer::now_us() > end {
                return false;
            }
            core::hint::spin_loop();
        }
        true
    }

    pub fn recv(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        let end = timer::now_us() + us;
        loop {
            let i = self.rx_next;
            let d = self.at(i * 16);
            let status = unsafe { read_volatile((d + 12) as *const u8) };
            if status & 1 != 0 {
                fence(Ordering::SeqCst);
                let len = unsafe { read_volatile((d + 8) as *const u16) } as usize;
                let errors = unsafe { read_volatile((d + 13) as *const u8) };
                // Pacchetto intero (EOP), senza errori, entro un frame.
                let ok = status & 2 != 0 && errors == 0 && len > 0 && len <= FRAME_MAX;
                if ok {
                    let src = self.at(RX_BUFS + i * BUF) as *const u8;
                    unsafe { core::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), len) };
                }
                unsafe { write_volatile((d + 12) as *mut u8, 0) };
                self.w(RDT, i as u32);
                self.rx_next = (i + 1) % N;
                if ok {
                    return Some(len);
                }
                continue;
            }
            if timer::now_us() > end {
                return None;
            }
            core::hint::spin_loop();
        }
    }
}

/// Indirizzo fisico della BAR0 di memoria (32 o 64 bit). `None` se è una BAR di I/O.
fn bar0(d: pci::Dev) -> Option<u64> {
    let lo = pci::read(d.bus, d.dev, d.func, 0x10);
    if lo & 1 != 0 {
        return None;
    }
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
    Some((hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64)
}

/// Cerca la prima scheda e1000 sul bus e la avvia.
pub fn probe() -> Option<E1000> {
    let mut found = None;
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        if d.vendor == 0x8086 && IDS.contains(&id) {
            found.get_or_insert(d);
        }
    });
    let d = found?;
    let Some(base) = window(bar0(d)?, 0x2_0000) else {
        puts("[e1000] BAR0 fuori dalla mappa: non avviato\n");
        return None;
    };
    pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
    let e = E1000::init(base);
    if e.is_none() {
        puts("[e1000] avvio fallito\n");
    }
    e
}

impl Port for E1000 {
    fn name(&self) -> &'static str {
        "e1000"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.send(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.recv(out, us)
    }
}
