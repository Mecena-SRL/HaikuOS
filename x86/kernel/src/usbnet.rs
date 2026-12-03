//! Adattatori di rete USB (classe CDC-ECM: chiavette Ethernet, tethering) su controller xHCI
//! (`xhci.rs`). Un controller, un dispositivo, polling senza interrupt. Memoria presa all'avvio,
//! niente allocazioni nel percorso dei pacchetti. Provato in QEMU (qemu-xhci + usb-net);
//! adattatori veri: **da verificare** (molti usano protocolli propri: ASIX, Realtek RTL8152).
use alloc::collections::VecDeque;

use haiku_net::MTU as FRAME_MAX;

use crate::blkdev::Dma;
use crate::xhci::{Dev, Hc, Ring, EP_RING, EVT_TRANSFER, IOC, ISP, RING, TRB_NORMAL};

/// Buffer (32 KB): invio in testa, poi 15 di ricezione (255 TRB = 17 × 15).
const N_RX: usize = 15;
const BUF: usize = 2048;

pub struct UsbNet {
    // `hc` per primo: si ferma il controller prima di liberare la memoria del dispositivo.
    hc: Hc,
    dev: Dev,
    bufs: Dma,
    tx: Ring,
    rx: Ring,
    dci_out: u32,
    dci_in: u32,
    mps_out: usize,
    /// Ricezioni completate: (buffer, lunghezza).
    ready: VecDeque<(usize, usize)>,
    tx_done: bool,
    pub mac: [u8; 6],
}

impl UsbNet {
    fn buf(&self, k: usize) -> usize {
        self.bufs.phys as usize + (k + 1) * BUF
    }

    /// Smista un evento del controller; `false` se non ce n'erano.
    fn pump(&mut self) -> bool {
        let Some(e) = self.hc.event() else { return false };
        if e.kind() == EVT_TRANSFER && e.slot() == self.dev.slot {
            if e.ep() == self.dci_in {
                let idx = (e.param as usize).wrapping_sub(self.rx.base()) / 16;
                let len = if matches!(e.code(), 1 | 13) { BUF.saturating_sub((e.status & 0xFF_FFFF) as usize) } else { 0 };
                self.ready.push_back((idx % N_RX, len));
            } else if e.ep() == self.dci_out {
                self.tx_done = true;
            }
        }
        true
    }

    /// Prova la porta `p`: se c'è un adattatore CDC-ECM lo configura.
    fn attach(hc: Hc, p: usize) -> Result<UsbNet, Hc> {
        let mut hc = hc;
        let Some(mut d) = hc.address(p) else { return Err(hc) };
        let f = (|| {
            if hc.control(&mut d, 0x80, 6, 0x0100, 0, 18).is_none_or(|n| n < 18) {
                return None;
            }
            (0..hc.ctrl_buf(18)[17]).find_map(|c| {
                let n = hc.config_desc(&mut d, c)?;
                Ecm::parse(hc.ctrl_buf(n))
            })
        })();
        let Some(f) = f else {
            hc.disable(d);
            return Err(hc);
        };
        let Some(bufs) = Dma::new(3) else {
            hc.disable(d);
            return Err(hc);
        };
        let tx = Ring::new(d.at(EP_RING[0]));
        let rx = Ring::new(d.at(EP_RING[1]));
        let mut u = UsbNet {
            hc,
            dev: d,
            bufs,
            tx,
            rx,
            dci_out: 2 * (f.ep_out & 0xF) as u32,
            dci_in: 2 * (f.ep_in & 0xF) as u32 + 1,
            mps_out: f.mps_out as usize,
            ready: VecDeque::with_capacity(N_RX),
            tx_done: false,
            mac: [0; 6],
        };
        if u.configure(f) {
            Ok(u)
        } else {
            let UsbNet { mut hc, dev, .. } = u;
            hc.disable(dev);
            Err(hc)
        }
    }

    fn configure(&mut self, f: Ecm) -> bool {
        let (hc, d) = (&mut self.hc, &mut self.dev);
        // MAC dalla stringa del descrittore (12 cifre esadecimali in UTF-16).
        if hc.control(d, 0x80, 6, 0x0300 | f.mac_index as u16, 0x0409, 26).is_none_or(|n| n < 26) {
            return false;
        }
        let s = hc.ctrl_buf(26);
        for i in 0..6 {
            let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            let (Some(h), Some(l)) = (hex(s[2 + 4 * i]), hex(s[4 + 4 * i])) else { return false };
            self.mac[i] = h << 4 | l;
        }
        let eps = [
            (f.ep_out, 2, f.mps_out as u32, 0, self.tx.base() as u64),
            (f.ep_in, 6, f.mps_in as u32, 0, self.rx.base() as u64),
        ];
        if !hc.configure(d, f.config, &eps) {
            return false;
        }
        if f.data_alt != 0 && hc.control(d, 0x01, 11, f.data_alt as u16, f.data_if as u16, 0).is_none() {
            return false;
        }
        // Ricezione: tutti i buffer in coda.
        for k in 0..N_RX {
            let b = self.buf(k) as u64;
            self.rx.push(b, BUF as u32, TRB_NORMAL << 10 | ISP | IOC);
        }
        self.hc.ring_db(self.dev.slot, self.dci_in);
        // Filtro: diretti, broadcast, multicast. Facoltativo: alcuni adattatori lo rifiutano.
        let _ = self.hc.control(&mut self.dev, 0x21, 0x43, 0x0E, f.comm_if as u16, 0);
        true
    }

    pub fn send(&mut self, frame: &[u8]) -> bool {
        if frame.is_empty() || frame.len() > FRAME_MAX {
            return false;
        }
        let buf = self.bufs.phys as usize;
        unsafe { core::ptr::copy_nonoverlapping(frame.as_ptr(), buf as *mut u8, frame.len()) };
        self.tx_done = false;
        // Un frame lungo un multiplo del pacchetto USB va chiuso da un pacchetto vuoto.
        let zlp = frame.len() % self.mps_out == 0;
        self.tx.push(buf as u64, frame.len() as u32, TRB_NORMAL << 10 | if zlp { 0 } else { IOC });
        if zlp {
            self.tx.push(0, 0, TRB_NORMAL << 10 | IOC);
        }
        self.hc.ring_db(self.dev.slot, self.dci_out);
        let end = crate::timer::now_us() + 100_000;
        while !self.tx_done {
            if !self.pump() {
                if crate::timer::now_us() > end {
                    return false;
                }
                core::hint::spin_loop();
            }
        }
        true
    }

    pub fn recv(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        let end = crate::timer::now_us() + us;
        loop {
            while self.pump() {}
            if let Some((k, len)) = self.ready.pop_front() {
                let b = self.buf(k);
                let n = len.min(FRAME_MAX);
                if n > 0 {
                    unsafe { core::ptr::copy_nonoverlapping(b as *const u8, out.as_mut_ptr(), n) };
                }
                // Il buffer torna in coda (lo stesso posto nel giro).
                self.rx.push(b as u64, BUF as u32, TRB_NORMAL << 10 | ISP | IOC);
                self.hc.ring_db(self.dev.slot, self.dci_in);
                if n >= 14 {
                    return Some(n);
                }
                continue;
            }
            if crate::timer::now_us() > end {
                return None;
            }
            core::hint::spin_loop();
        }
    }
}
/// Le parti di una configurazione CDC-ECM che servono.
#[derive(Clone, Copy, Default)]
struct Ecm {
    config: u8,
    comm_if: u8,
    data_if: u8,
    data_alt: u8,
    mac_index: u8,
    ep_in: u8,
    ep_out: u8,
    mps_in: u16,
    mps_out: u16,
}

impl Ecm {
    fn parse(d: &[u8]) -> Option<Ecm> {
        // Descrittore dal dispositivo: lunghezze e campi non fidati.
        if d.len() < 9 {
            return None;
        }
        let mut f = Ecm { config: d[5], ..Default::default() };
        let (mut is_comm, mut is_data, mut ecm) = (false, false, false);
        let mut i = 0;
        while i + 2 <= d.len() {
            let len = d[i] as usize;
            if len < 2 || i + len > d.len() {
                break;
            }
            let x = &d[i..i + len];
            match x[1] {
                4 if len >= 9 => {
                    // Interfaccia: classe 2/6 = comunicazione ECM, classe 0x0A = dati.
                    is_comm = x[5] == 2 && x[6] == 6;
                    is_data = x[5] == 0x0A;
                    if is_comm {
                        f.comm_if = x[2];
                        ecm = true;
                    }
                    if is_data {
                        f.data_if = x[2];
                        f.data_alt = x[3];
                        f.ep_in = 0;
                        f.ep_out = 0;
                    }
                }
                0x24 if is_comm && len >= 4 && x[2] == 0x0F => f.mac_index = x[3],
                5 if is_data && len >= 7 && x[3] & 3 == 2 && x[2] & 0xF != 0 && u16::from_le_bytes([x[4], x[5]]) & 0x7FF != 0 => {
                    let mps = u16::from_le_bytes([x[4], x[5]]) & 0x7FF;
                    if x[2] & 0x80 != 0 {
                        f.ep_in = x[2];
                        f.mps_in = mps;
                    } else {
                        f.ep_out = x[2];
                        f.mps_out = mps;
                    }
                }
                _ => {}
            }
            if ecm && f.ep_in != 0 && f.ep_out != 0 && f.mac_index != 0 {
                return Some(f);
            }
            i += len;
        }
        None
    }
}

/// Cerca su ogni controller xHCI libero un adattatore CDC-ECM collegato.
pub fn probe() -> Option<UsbNet> {
    const _: () = assert!((RING - 1) % N_RX == 0);
    let mut found = None;
    Hc::each(|base| {
        let Some(mut hc) = Hc::init(base) else { return false };
        for p in 1..=hc.ports {
            match UsbNet::attach(hc, p) {
                Ok(u) => {
                    found = Some(u);
                    return true;
                }
                Err(h) => hc = h,
            }
        }
        false
    });
    found
}
