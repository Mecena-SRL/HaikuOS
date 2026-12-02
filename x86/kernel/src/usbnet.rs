//! Adattatori di rete USB (classe CDC-ECM: chiavette Ethernet, tethering) su controller xHCI.
//! Un controller, un dispositivo, polling senza interrupt. Memoria presa all'avvio, niente
//! allocazioni nel percorso dei pacchetti. Provato in QEMU (qemu-xhci + usb-net);
//! adattatori veri: **da verificare** (molti usano protocolli propri: ASIX, Realtek RTL8152).
use alloc::collections::VecDeque;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use haiku_net::MTU as FRAME_MAX;

use crate::blkdev::{mapped, wait_until, Dma};
use crate::console::puts;
use crate::pci;

// Disposizione della regione DMA (128 KB).
const DCBAA: usize = 0x0000;
const ERST: usize = 0x0800;
const CMD_RING: usize = 0x1000;
const EVT_RING: usize = 0x2000;
const OUT_CTX: usize = 0x3000;
const IN_CTX: usize = 0x4000;
const EP0_RING: usize = 0x5000;
const TX_RING: usize = 0x6000;
const RX_RING: usize = 0x7000;
const CTRL_BUF: usize = 0x8000;
const TX_BUF: usize = 0x9000;
const RX_BUFS: usize = 0xA000;
/// 255 TRB utili per anello (l'ultimo è il collegamento): 15 buffer di ricezione, 255 = 17 × 15.
const RING: usize = 256;
const N_RX: usize = 15;
const BUF: usize = 2048;

const TRB_NORMAL: u32 = 1;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_ADDRESS: u32 = 11;
const TRB_CONFIGURE: u32 = 12;
const EVT_TRANSFER: u32 = 32;
const EVT_COMMAND: u32 = 33;

const IOC: u32 = 1 << 5;
const IDT: u32 = 1 << 6;
const ISP: u32 = 1 << 2;

/// Un anello di TRB scritto dal driver (comandi o trasferimenti), con il bit di ciclo.
struct Ring {
    base: usize,
    next: usize,
    cycle: u32,
}

impl Ring {
    fn new(base: usize) -> Ring {
        // Collegamento in fondo che torna all'inizio e inverte il ciclo.
        let link = base + (RING - 1) * 16;
        unsafe {
            write_volatile(link as *mut u64, base as u64);
            write_volatile((link + 8) as *mut u32, 0);
            write_volatile((link + 12) as *mut u32, TRB_LINK << 10 | 1 << 1);
        }
        Ring { base, next: 0, cycle: 1 }
    }

    /// Accoda un TRB; ritorna il suo indirizzo fisico.
    fn push(&mut self, param: u64, status: u32, control: u32) -> u64 {
        let at = self.base + self.next * 16;
        unsafe {
            write_volatile(at as *mut u64, param);
            write_volatile((at + 8) as *mut u32, status);
            fence(Ordering::SeqCst);
            write_volatile((at + 12) as *mut u32, control | self.cycle);
        }
        self.next += 1;
        if self.next == RING - 1 {
            let link = self.base + (RING - 1) * 16;
            unsafe {
                let c = read_volatile((link + 12) as *const u32);
                write_volatile((link + 12) as *mut u32, (c & !1) | self.cycle);
            }
            self.next = 0;
            self.cycle ^= 1;
        }
        at as u64
    }
}

#[derive(Clone, Copy)]
struct Event {
    param: u64,
    status: u32,
    control: u32,
}

impl Event {
    fn kind(&self) -> u32 {
        (self.control >> 10) & 0x3F
    }
    fn code(&self) -> u32 {
        self.status >> 24
    }
    fn slot(&self) -> u8 {
        (self.control >> 24) as u8
    }
    fn ep(&self) -> u32 {
        (self.control >> 16) & 0x1F
    }
}

pub struct UsbNet {
    op: usize,
    rt: usize,
    db: usize,
    mem: Dma,
    _scratch: Option<(Dma, Dma)>,
    ctx: usize,
    evt_next: usize,
    evt_cycle: u32,
    cmd: Ring,
    ep0: Ring,
    tx: Ring,
    rx: Ring,
    slot: u8,
    dci_out: u32,
    dci_in: u32,
    mps_out: usize,
    /// Ricezioni completate: (buffer, lunghezza).
    ready: VecDeque<(usize, usize)>,
    tx_done: bool,
    pub mac: [u8; 6],
}

impl UsbNet {
    fn at(&self, off: usize) -> usize {
        self.mem.phys as usize + off
    }
    fn opr(&self, o: usize) -> u32 {
        unsafe { read_volatile((self.op + o) as *const u32) }
    }
    fn opw(&self, o: usize, v: u32) {
        unsafe { write_volatile((self.op + o) as *mut u32, v) }
    }
    fn opw64(&self, o: usize, v: u64) {
        self.opw(o, v as u32);
        self.opw(o + 4, (v >> 32) as u32);
    }
    fn ring_db(&self, slot: u8, target: u32) {
        fence(Ordering::SeqCst);
        unsafe { write_volatile((self.db + 4 * slot as usize) as *mut u32, target) }
    }

    /// Prossimo evento, se c'è.
    fn event(&mut self) -> Option<Event> {
        let at = self.at(EVT_RING) + self.evt_next * 16;
        let control = unsafe { read_volatile((at + 12) as *const u32) };
        if control & 1 != self.evt_cycle {
            return None;
        }
        fence(Ordering::SeqCst);
        let e = unsafe { Event { param: read_volatile(at as *const u64), status: read_volatile((at + 8) as *const u32), control } };
        self.evt_next += 1;
        if self.evt_next == RING {
            self.evt_next = 0;
            self.evt_cycle ^= 1;
        }
        let erdp = (self.at(EVT_RING) + self.evt_next * 16) as u64 | 1 << 3;
        unsafe {
            write_volatile((self.rt + 0x38) as *mut u32, erdp as u32);
            write_volatile((self.rt + 0x3C) as *mut u32, (erdp >> 32) as u32);
        }
        if e.kind() == EVT_TRANSFER && e.slot() == self.slot && self.slot != 0 {
            if e.ep() == self.dci_in {
                let idx = (e.param as usize).wrapping_sub(self.at(RX_RING)) / 16;
                let len = BUF.saturating_sub((e.status & 0xFF_FFFF) as usize);
                if e.code() == 1 || e.code() == 13 {
                    self.ready.push_back((idx % N_RX, len));
                } else {
                    self.ready.push_back((idx % N_RX, 0));
                }
            } else if e.ep() == self.dci_out {
                self.tx_done = true;
            }
        }
        Some(e)
    }

    /// Aspetta un evento di tipo `kind` (comando o trasferimento su EP0). Codice e evento.
    fn wait(&mut self, kind: u32, us: u64) -> Option<Event> {
        let end = crate::timer::now_us() + us;
        loop {
            if let Some(e) = self.event() {
                if e.kind() == kind && (kind != EVT_TRANSFER || e.ep() == 1) {
                    return Some(e);
                }
                continue;
            }
            if crate::timer::now_us() > end {
                return None;
            }
            core::hint::spin_loop();
        }
    }

    fn command(&mut self, param: u64, control: u32) -> Option<Event> {
        self.cmd.push(param, 0, control);
        self.ring_db(0, 0);
        let e = self.wait(EVT_COMMAND, 500_000)?;
        (e.code() == 1).then_some(e)
    }

    /// Richiesta di controllo su EP0. `len` byte di dati (IN se `rt & 0x80`). Byte trasferiti.
    fn control(&mut self, rt: u8, req: u8, value: u16, index: u16, len: u16) -> Option<usize> {
        let setup = rt as u64 | (req as u64) << 8 | (value as u64) << 16 | (index as u64) << 32 | (len as u64) << 48;
        let input = rt & 0x80 != 0;
        let trt = if len == 0 { 0 } else if input { 3 } else { 2 };
        self.ep0.push(setup, 8, TRB_SETUP << 10 | IDT | trt << 16);
        if len > 0 {
            let buf = self.at(CTRL_BUF) as u64;
            self.ep0.push(buf, len as u32, TRB_DATA << 10 | (input as u32) << 16 | ISP);
        }
        let dir = if len > 0 && input { 0 } else { 1 };
        self.ep0.push(0, 0, TRB_STATUS << 10 | dir << 16 | IOC);
        self.ring_db(self.slot, 1);
        // Con ISP il dato corto genera un evento a parte: aspetta quello dello stato (IOC).
        let mut got = len as usize;
        loop {
            let e = self.wait(EVT_TRANSFER, 500_000)?;
            match e.code() {
                1 => {
                    // Evento dello stato: fine.
                    if e.param == 0 || (e.param as usize) < self.at(EP0_RING) || (e.param as usize) >= self.at(EP0_RING) + RING * 16 {
                        return Some(got);
                    }
                    let trb_ctl = unsafe { read_volatile((e.param as usize + 12) as *const u32) };
                    if (trb_ctl >> 10) & 0x3F == TRB_STATUS {
                        return Some(got);
                    }
                }
                13 => got = len as usize - (e.status & 0xFF_FFFF) as usize,
                _ => return None,
            }
        }
    }

    fn ctrl_buf(&self, n: usize) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.at(CTRL_BUF) as *const u8, n) }
    }

    /// Scrive un contesto (8 dword) nel contesto di ingresso, all'indice `i` (0 = controllo).
    fn in_ctx(&self, i: usize, dw: [u32; 8]) {
        let at = self.at(IN_CTX) + i * self.ctx;
        for (k, v) in dw.iter().enumerate() {
            unsafe { write_volatile((at + 4 * k) as *mut u32, *v) };
        }
    }

    fn clear_in_ctx(&self) {
        unsafe { core::ptr::write_bytes(self.at(IN_CTX) as *mut u8, 0, 33 * self.ctx) };
    }

    fn init(base: usize) -> Option<UsbNet> {
        let cap = |o: usize| unsafe { read_volatile((base + o) as *const u32) };
        let caplen = cap(0) & 0xFF;
        let hcs1 = cap(0x04);
        let hcs2 = cap(0x08);
        let hcc1 = cap(0x10);
        let mem = Dma::new(5)?;
        let mut u = UsbNet {
            op: base + caplen as usize,
            rt: base + (cap(0x18) & !0x1F) as usize,
            db: base + (cap(0x14) & !0x3) as usize,
            ctx: if hcc1 & 1 << 2 != 0 { 64 } else { 32 },
            cmd: Ring::new(mem.phys as usize + CMD_RING),
            ep0: Ring::new(mem.phys as usize + EP0_RING),
            tx: Ring::new(mem.phys as usize + TX_RING),
            rx: Ring::new(mem.phys as usize + RX_RING),
            mem,
            _scratch: None,
            evt_next: 0,
            evt_cycle: 1,
            slot: 0,
            dci_out: 0,
            dci_in: 0,
            mps_out: 512,
            ready: VecDeque::new(),
            tx_done: false,
            mac: [0; 6],
        };
        // Ferma e reimposta il controller.
        u.opw(0, u.opr(0) & !1);
        if !wait_until(100_000, || u.opr(4) & 1 != 0) {
            return None;
        }
        u.opw(0, 1 << 1);
        if !wait_until(500_000, || u.opr(0) & 1 << 1 == 0 && u.opr(4) & 1 << 11 == 0) {
            return None;
        }
        let slots = (hcs1 & 0xFF).min(8);
        u.opw(0x38, slots);
        // Pagine di appoggio chieste dal controller (scratchpad).
        let n_scratch = ((hcs2 >> 27) & 0x1F | ((hcs2 >> 21) & 0x1F) << 5) as usize;
        if n_scratch > 0 {
            if n_scratch > 64 {
                return None;
            }
            let arr = Dma::new(0)?;
            let pages = Dma::new(6)?;
            for i in 0..n_scratch {
                unsafe { write_volatile((arr.phys as usize + 8 * i) as *mut u64, pages.phys + 4096 * i as u64) };
            }
            unsafe { write_volatile(u.at(DCBAA) as *mut u64, arr.phys) };
            u._scratch = Some((arr, pages));
        }
        u.opw64(0x30, u.at(DCBAA) as u64);
        u.opw64(0x18, u.at(CMD_RING) as u64 | 1);
        // Anello degli eventi: un segmento.
        unsafe {
            write_volatile(u.at(ERST) as *mut u64, u.at(EVT_RING) as u64);
            write_volatile((u.at(ERST) + 8) as *mut u32, RING as u32);
            write_volatile((u.rt + 0x28) as *mut u32, 1);
            write_volatile((u.rt + 0x38) as *mut u32, u.at(EVT_RING) as u32);
            write_volatile((u.rt + 0x3C) as *mut u32, (u.at(EVT_RING) as u64 >> 32) as u32);
            write_volatile((u.rt + 0x30) as *mut u32, u.at(ERST) as u32);
            write_volatile((u.rt + 0x34) as *mut u32, (u.at(ERST) as u64 >> 32) as u32);
            write_volatile((u.rt + 0x20) as *mut u32, 0);
        }
        u.opw(0, 1);
        if !wait_until(100_000, || u.opr(4) & 1 == 0) {
            return None;
        }
        let ports = (hcs1 >> 24) as usize;
        for p in 1..=ports {
            if u.attach(p) {
                return Some(u);
            }
        }
        None
    }

    fn portsc(&self, p: usize) -> usize {
        0x400 + 0x10 * (p - 1)
    }

    /// Prova la porta `p`: se c'è un adattatore CDC-ECM lo configura.
    fn attach(&mut self, p: usize) -> bool {
        let at = self.portsc(p);
        // Bit da non riscrivere a 1 per sbaglio (si azzerano scrivendo 1), PED compreso.
        const RW1C: u32 = 0x00FE_0002;
        let sc = self.opr(at);
        if sc & 1 == 0 {
            return false;
        }
        if sc & 2 == 0 {
            self.opw(at, (sc & !RW1C) | 1 << 4);
            if !wait_until(500_000, || self.opr(at) & 1 << 21 != 0) {
                return false;
            }
        }
        let sc = self.opr(at);
        self.opw(at, (sc & !RW1C) | 0x00FE_0000);
        if sc & 2 == 0 {
            return false;
        }
        let speed = (sc >> 10) & 0xF;
        let Some(e) = self.command(0, TRB_ENABLE_SLOT << 10) else { return false };
        self.slot = e.slot();
        // Indirizzo: contesto del dispositivo (slot + EP0).
        unsafe { write_volatile((self.at(DCBAA) + 8 * self.slot as usize) as *mut u64, self.at(OUT_CTX) as u64) };
        let mps0 = match speed {
            2 => 8,
            4.. => 512,
            _ => 64,
        };
        self.clear_in_ctx();
        self.in_ctx(0, [0, 0b11, 0, 0, 0, 0, 0, 0]);
        self.in_ctx(1, [speed << 20 | 1 << 27, (p as u32) << 16, 0, 0, 0, 0, 0, 0]);
        let deq = self.at(EP0_RING) as u64 | 1;
        self.in_ctx(2, [0, 3 << 1 | 4 << 3 | mps0 << 16, deq as u32, (deq >> 32) as u32, 8, 0, 0, 0]);
        if self.command(self.at(IN_CTX) as u64, TRB_ADDRESS << 10 | (self.slot as u32) << 24).is_none() {
            return false;
        }
        // Descrittore del dispositivo, poi le configurazioni: si cerca CDC-ECM.
        if self.control(0x80, 6, 0x0100, 0, 18).is_none_or(|n| n < 18) {
            return false;
        }
        let n_conf = self.ctrl_buf(18)[17];
        for c in 0..n_conf {
            if self.control(0x80, 6, 0x0200 | c as u16, 0, 9).is_none() {
                continue;
            }
            let total = u16::from_le_bytes([self.ctrl_buf(4)[2], self.ctrl_buf(4)[3]]).min(1024);
            let Some(n) = self.control(0x80, 6, 0x0200 | c as u16, 0, total) else { continue };
            if let Some(f) = Ecm::parse(self.ctrl_buf(n.min(total as usize))) {
                return self.configure(f);
            }
        }
        false
    }

    fn configure(&mut self, f: Ecm) -> bool {
        // MAC dalla stringa del descrittore (12 cifre esadecimali in UTF-16).
        if self.control(0x80, 6, 0x0300 | f.mac_index as u16, 0x0409, 26).is_none_or(|n| n < 26) {
            return false;
        }
        let mut s = [0u8; 26];
        s.copy_from_slice(self.ctrl_buf(26));
        for i in 0..6 {
            let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            let (Some(h), Some(l)) = (hex(s[2 + 4 * i]), hex(s[4 + 4 * i])) else { return false };
            self.mac[i] = h << 4 | l;
        }
        self.dci_out = 2 * (f.ep_out & 0xF) as u32;
        self.dci_in = 2 * (f.ep_in & 0xF) as u32 + 1;
        self.mps_out = f.mps_out as usize;
        self.clear_in_ctx();
        let last = self.dci_out.max(self.dci_in);
        self.in_ctx(0, [0, 1 | 1 << self.dci_out | 1 << self.dci_in, 0, 0, 0, 0, 0, 0]);
        // Slot: copia dal contesto di uscita, con più voci.
        let slot0 = unsafe { read_volatile(self.at(OUT_CTX) as *const u32) };
        let slot1 = unsafe { read_volatile((self.at(OUT_CTX) + 4) as *const u32) };
        self.in_ctx(1, [(slot0 & !(0x1F << 27)) | last << 27, slot1, 0, 0, 0, 0, 0, 0]);
        let o = self.at(TX_RING) as u64 | 1;
        let i = self.at(RX_RING) as u64 | 1;
        self.in_ctx(1 + self.dci_out as usize, [0, 3 << 1 | 2 << 3 | (f.mps_out as u32) << 16, o as u32, (o >> 32) as u32, 1024, 0, 0, 0]);
        self.in_ctx(1 + self.dci_in as usize, [0, 3 << 1 | 6 << 3 | (f.mps_in as u32) << 16, i as u32, (i >> 32) as u32, 1024, 0, 0, 0]);
        if self.command(self.at(IN_CTX) as u64, TRB_CONFIGURE << 10 | (self.slot as u32) << 24).is_none() {
            return false;
        }
        if self.control(0x00, 9, f.config as u16, 0, 0).is_none() {
            return false;
        }
        if f.data_alt != 0 && self.control(0x01, 11, f.data_alt as u16, f.data_if as u16, 0).is_none() {
            return false;
        }
        // Ricezione: tutti i buffer in coda.
        for k in 0..N_RX {
            let b = self.at(RX_BUFS + k * BUF) as u64;
            self.rx.push(b, BUF as u32, TRB_NORMAL << 10 | ISP | IOC);
        }
        self.ring_db(self.slot, self.dci_in);
        // Filtro: diretti, broadcast, multicast. Facoltativo: alcuni adattatori lo rifiutano.
        let _ = self.control(0x21, 0x43, 0x0E, f.comm_if as u16, 0);
        true
    }

    pub fn send(&mut self, frame: &[u8]) -> bool {
        if frame.is_empty() || frame.len() > FRAME_MAX {
            return false;
        }
        let buf = self.at(TX_BUF);
        unsafe { core::ptr::copy_nonoverlapping(frame.as_ptr(), buf as *mut u8, frame.len()) };
        self.tx_done = false;
        // Un frame lungo un multiplo del pacchetto USB va chiuso da un pacchetto vuoto.
        let zlp = frame.len() % self.mps_out == 0;
        self.tx.push(buf as u64, frame.len() as u32, TRB_NORMAL << 10 | if zlp { 0 } else { IOC });
        if zlp {
            self.tx.push(0, 0, TRB_NORMAL << 10 | IOC);
        }
        self.ring_db(self.slot, self.dci_out);
        let end = crate::timer::now_us() + 100_000;
        while !self.tx_done {
            if self.event().is_none() {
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
            while self.event().is_some() {}
            if let Some((k, len)) = self.ready.pop_front() {
                let b = self.at(RX_BUFS + k * BUF);
                let n = len.min(FRAME_MAX);
                if n > 0 {
                    unsafe { core::ptr::copy_nonoverlapping(b as *const u8, out.as_mut_ptr(), n) };
                }
                // Il buffer torna in coda (lo stesso posto nel giro: 255 = 17 × 15).
                self.rx.push(b as u64, BUF as u32, TRB_NORMAL << 10 | ISP | IOC);
                self.ring_db(self.slot, self.dci_in);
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

fn bar0(d: pci::Dev) -> Option<u64> {
    let lo = pci::read(d.bus, d.dev, d.func, 0x10);
    if lo & 1 != 0 {
        return None;
    }
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
    Some((hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64)
}

/// Cerca un controller xHCI con un adattatore CDC-ECM collegato.
pub fn probe() -> Option<UsbNet> {
    let mut found = None;
    pci::scan(|d| {
        if d.class == 0x0C && d.sub == 0x03 && d.prog_if == 0x30 {
            found.get_or_insert(d);
        }
    });
    let d = found?;
    let base = bar0(d)?;
    if base == 0 || !mapped(base, 0x1_0000) {
        puts("[usb-net] BAR0 fuori dalla mappa: non avviato\n");
        return None;
    }
    pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
    UsbNet::init(base as usize)
}
