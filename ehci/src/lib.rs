//! Controller USB 2.0 EHCI, senza I/O: la logica (presa dal BIOS, reset, porte, lista asincrona,
//! lista periodica, trasferimenti di controllo e bulk) lavora su un trait `Hw` e su una regione di memoria
//! condivisa; il kernel dà i registri veri, i test un controller e un dispositivo software.
//!
//! Registri e strutture riscritti dai fatti di Linux v6.8 (`ehci_def.h`, `ehci.h`, `pci-quirks.c`,
//! GPL-2.0+): nessuna riga copiata. Cosa c'è: dispositivi **high speed** sulle porte radice e,
//! dietro un hub high speed, anche full e low speed: il controller spezza la transazione in due
//! (start/complete split) e il traduttore dell'hub la rifà alla velocità giusta. Gli endpoint
//! interrupt stanno nella lista periodica. Cosa non c'è: i dispositivi low/full speed sulle porte
//! radice (la porta passa al controller companion OHCI/UHCI, crate `haiku-usb11`), gli interrupt
//! del controller (si fa polling), le trasferte isocrone, il sospendere. Provato con un modello
//! software e in QEMU, che però non ha hub high speed: i traduttori li ha visti solo il modello,
//! e su macchina vera niente: **da verificare**.
#![cfg_attr(not(test), no_std)]

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

pub use haiku_usbhost::{enumerate, set_configuration, Bus, Device, Ep, Error, Link, Mem, Speed, SLOTS, SLOT_BUF};

/// Accesso al controller. `r32`/`w32`: registri (offset dall'inizio della BAR); `cfg_*`: spazio di
/// configurazione PCI (serve per la presa dal BIOS).
pub trait Hw {
    fn r32(&mut self, off: usize) -> u32;
    fn w32(&mut self, off: usize, v: u32);
    fn cfg_r32(&mut self, off: u8) -> u32;
    fn cfg_w32(&mut self, off: u8, v: u32);
    fn delay_us(&mut self, us: u32);
    fn now_us(&mut self) -> u64;
}

// ---- registri (da `ehci_def.h`)
mod reg {
    pub const HCSPARAMS: usize = 0x04;
    pub const HCCPARAMS: usize = 0x08;
    // operazionali (dopo CAPLENGTH)
    pub const CMD: usize = 0x00;
    pub const STS: usize = 0x04;
    pub const INTR: usize = 0x08;
    pub const CTRLDSSEGMENT: usize = 0x10;
    pub const PERIODICLISTBASE: usize = 0x14;
    pub const ASYNCLISTADDR: usize = 0x18;
    pub const CONFIGFLAG: usize = 0x40;
    pub const PORTSC: usize = 0x44;
}
const CMD_RUN: u32 = 1 << 0;
const CMD_RESET: u32 = 1 << 1;
const CMD_PSE: u32 = 1 << 4;
const CMD_ASE: u32 = 1 << 5;
const STS_HALT: u32 = 1 << 12;
const STS_ASS: u32 = 1 << 15;
const PORT_CONNECT: u32 = 1 << 0;
const PORT_CSC: u32 = 1 << 1;
const PORT_PE: u32 = 1 << 2;
const PORT_PEC: u32 = 1 << 3;
const PORT_OCC: u32 = 1 << 5;
const PORT_RESET: u32 = 1 << 8;
const PORT_POWER: u32 = 1 << 12;
const PORT_OWNER: u32 = 1 << 13;
const PORT_RWC: u32 = PORT_CSC | PORT_PEC | PORT_OCC;
// presa dal BIOS (`pci-quirks.c`)
const LEGSUP_BIOS: u32 = 1 << 16;
const LEGSUP_OS: u32 = 1 << 24;

// ---- qTD e QH (da `ehci.h`)
const QTD_ACTIVE: u32 = 1 << 7;
const QTD_HALT: u32 = 1 << 6;
const QTD_ERRORS: u32 = 0x3C; // DBE | BABBLE | XACT | MMF
const QTD_IOC: u32 = 1 << 15;
const PID_OUT: u32 = 0;
const PID_IN: u32 = 1;
const PID_SETUP: u32 = 2;
const T: u32 = 1; // terminatore
const QH_HEAD: u32 = 1 << 15;
const QH_DTC: u32 = 1 << 14; // il toggle viene dal qTD
const QH_CONTROL: u32 = 1 << 27; // controllo a un dispositivo non high speed
/// Microframe della richiesta (0) e, attraverso un traduttore, delle tre in cui si ritira la
/// risposta (2, 3 e 4).
const SMASK: u32 = 0x01;
const CMASK: u32 = 0x1C << 8;
const TYPE_QH: u32 = 1 << 1;

// ---- disposizione della regione
const QH_OFF: usize = 0;
const QTD_OFF: usize = 0x80;
const QTD_SZ: usize = 64;
// Uno per slot interrupt: QH, qTD, rapporto.
const IQH_OFF: usize = 0x400;
const IQH_SZ: usize = 0x80;
const IQTD_OFF: usize = 0x800;
const IBUF_OFF: usize = 0xC00;
const SETUP_OFF: usize = 0x1000;
/// Dati: 16 KiB allineati a pagina (5 puntatori di buffer coprono 20 KiB).
const DATA_OFF: usize = 0x2000;
pub const MAX_XFER: usize = 16384;
/// Lista periodica: 1024 frame da 1 ms. Lo slot `i` sta nei frame con resto `i` nella divisione
/// per 8: uno per frame, così due endpoint dietro lo stesso traduttore non si pestano i piedi.
const FRAMES_OFF: usize = DATA_OFF + MAX_XFER;
const FRAMES: usize = 1024;
pub const REGION: usize = FRAMES_OFF + 4 * FRAMES;

pub struct Ehci<H: Hw> {
    hw: H,
    mem: Mem,
    op: usize,
    pub nports: u8,
    /// Porte passate al companion (low/full speed): non si possono usare qui.
    pub released: u8,
    busy: [bool; SLOTS],
    want: [usize; SLOTS],
}

impl<H: Hw> Ehci<H> {
    fn wr(&mut self, off: usize, v: u32) {
        // SAFETY: `off` sta nella regione (costanti sopra); i descrittori sono letti dal controller.
        unsafe { write_volatile(self.mem.virt.add(off) as *mut u32, v) }
    }
    fn rd(&self, off: usize) -> u32 {
        unsafe { read_volatile(self.mem.virt.add(off) as *const u32) }
    }
    fn p(&self, off: usize) -> u32 {
        (self.mem.phys + off as u64) as u32
    }
    fn r(&mut self, o: usize) -> u32 {
        let op = self.op;
        self.hw.r32(op + o)
    }
    fn w(&mut self, o: usize, v: u32) {
        let op = self.op;
        self.hw.w32(op + o, v)
    }
    fn wait(&mut self, us: u32, mut f: impl FnMut(&mut Self) -> bool) -> bool {
        let t0 = self.hw.now_us();
        loop {
            if f(self) {
                return true;
            }
            if self.hw.now_us() > t0 + us as u64 {
                return false;
            }
            self.hw.delay_us(50);
        }
    }

    /// Presa dal BIOS, arresto, reset e avvio. Dopo `Ok` le porte sono alimentate; il resto
    /// (`enumerate`) cerca i dispositivi.
    pub fn init(mut hw: H, mem: Mem) -> Result<Ehci<H>, Error> {
        if mem.phys % 4096 != 0 {
            return Err(Error::Misaligned);
        }
        if mem.phys + REGION as u64 > 1 << 32 {
            return Err(Error::HighMemory);
        }
        let op = (hw.r32(0) & 0xFF) as usize;
        let hcs = hw.r32(reg::HCSPARAMS);
        let hcc = hw.r32(reg::HCCPARAMS);
        let nports = (hcs & 0xF) as u8;
        if nports == 0 {
            return Err(Error::NoPorts);
        }
        let mut e = Ehci { hw, mem, op, nports, released: 0, busy: [false; SLOTS], want: [0; SLOTS] };
        // Capacità estese: semaforo BIOS/OS (id 1).
        let mut eecp = ((hcc >> 8) & 0xFF) as u8;
        let mut hops = 0;
        while eecp >= 0x40 && hops < 8 {
            let cap = e.hw.cfg_r32(eecp);
            if cap & 0xFF == 1 {
                e.hw.cfg_w32(eecp, cap | LEGSUP_OS);
                let ok = e.wait(1_000_000, |s| s.hw.cfg_r32(eecp) & LEGSUP_BIOS == 0);
                if !ok {
                    // Come Linux: dopo un secondo il BIOS si toglie a forza.
                    let c = e.hw.cfg_r32(eecp);
                    e.hw.cfg_w32(eecp, c & !LEGSUP_BIOS);
                }
                // Niente SMI su cambio di proprietà.
                e.hw.cfg_w32(eecp + 4, 0);
                break;
            }
            eecp = ((cap >> 8) & 0xFF) as u8;
            hops += 1;
        }
        // Arresto (16 ms) e reset (250 ms).
        let c = e.r(reg::CMD);
        e.w(reg::CMD, c & !CMD_RUN);
        if !e.wait(16_000, |s| s.r(reg::STS) & STS_HALT != 0) {
            return Err(Error::Timeout("arresto"));
        }
        let c = e.r(reg::CMD);
        e.w(reg::CMD, c | CMD_RESET);
        if !e.wait(250_000, |s| s.r(reg::CMD) & CMD_RESET == 0) {
            return Err(Error::Timeout("reset"));
        }
        // Lista asincrona: un solo QH in testa che punta a se stesso.
        e.w(reg::INTR, 0);
        e.w(reg::CTRLDSSEGMENT, 0);
        let qh = e.p(QH_OFF);
        e.w(reg::ASYNCLISTADDR, qh);
        // Lista periodica: ogni QH di slot è vuoto, si accende al primo `submit_in`.
        for f in 0..FRAMES {
            e.wr(FRAMES_OFF + 4 * f, T);
        }
        let frames = e.p(FRAMES_OFF);
        e.w(reg::PERIODICLISTBASE, frames);
        let c = e.r(reg::CMD);
        e.w(reg::CMD, c | CMD_RUN);
        // Tutte le porte al controller EHCI (le low/full speed torneranno al companion da sole).
        e.w(reg::CONFIGFLAG, 1);
        if !e.wait(16_000, |s| s.r(reg::STS) & STS_HALT == 0) {
            return Err(Error::Timeout("avvio"));
        }
        if hcs & (1 << 4) != 0 {
            for p in 0..nports as usize {
                let v = e.r(reg::PORTSC + 4 * p);
                e.w(reg::PORTSC + 4 * p, (v & !PORT_RWC) | PORT_POWER);
            }
        }
        // Alimentazione buona e contatti fermi (USB 2.0, 7.1.7.3).
        e.hw.delay_us(100_000);
        Ok(e)
    }

    fn portsc(&mut self, p: usize) -> u32 {
        self.r(reg::PORTSC + 4 * p)
    }
    fn set_portsc(&mut self, p: usize, v: u32) {
        self.w(reg::PORTSC + 4 * p, v)
    }

    /// Passa la porta al controller companion.
    fn release(&mut self, p: usize) {
        let v = self.portsc(p);
        self.set_portsc(p, (v & !PORT_RWC) | PORT_OWNER);
        self.released += 1;
    }

    /// Scrive il qTD all'offset `o`.
    fn qtd(&mut self, o: usize, next: u32, alt: u32, pid: u32, toggle: bool, len: usize, buf: u32, ioc: bool) {
        self.wr(o, next);
        self.wr(o + 4, alt);
        let tok = QTD_ACTIVE | pid << 8 | 3 << 10 | (len as u32) << 16 | (toggle as u32) << 31 | if ioc { QTD_IOC } else { 0 };
        self.wr(o + 8, tok);
        self.wr(o + 12, buf);
        for k in 1..5 {
            self.wr(o + 12 + 4 * k, (buf & !0xFFF).wrapping_add(0x1000 * k as u32));
        }
        for k in 0..5 {
            self.wr(o + 32 + 4 * k, 0);
        }
    }

    /// Parole 1 e 2 di un QH: velocità, pacchetto e, se serve, traduttore.
    fn info(addr: u8, ep: u8, link: Link, mps: u16) -> (u32, u32) {
        let eps = match link.speed {
            Speed::Full => 0,
            Speed::Low => 1,
            Speed::High => 2,
        };
        let (hub, port) = link.tt.unwrap_or((0, 0));
        (addr as u32 | (ep as u32) << 8 | eps << 12 | QH_DTC | (mps as u32) << 16, 1 << 30 | (port as u32) << 23 | (hub as u32) << 16)
    }

    /// Esegue la catena di `n` qTD già scritta su un QH per (`addr`, `ep`, `mps`). La lista
    /// asincrona è accesa solo per la durata del trasferimento.
    fn run(&mut self, addr: u8, ep: u8, link: Link, mps: u16, n: usize) -> Result<(), Error> {
        if link.speed != Speed::High && link.tt.is_none() {
            return Err(Error::Unsupported);
        }
        let c = self.r(reg::CMD);
        self.w(reg::CMD, c & !CMD_ASE);
        if !self.wait(20_000, |s| s.r(reg::STS) & STS_ASS == 0) {
            return Err(Error::Timeout("lista asincrona ferma"));
        }
        let qh = self.p(QH_OFF);
        self.wr(QH_OFF, qh | TYPE_QH);
        let (i1, i2) = Self::info(addr, ep, link, mps);
        let ctl = if ep == 0 && link.speed != Speed::High { QH_CONTROL } else { 0 };
        self.wr(QH_OFF + 4, i1 | QH_HEAD | ctl);
        self.wr(QH_OFF + 8, i2);
        self.wr(QH_OFF + 12, 0);
        let first = self.p(QTD_OFF);
        self.wr(QH_OFF + 16, first);
        self.wr(QH_OFF + 20, T);
        for k in 6..16 {
            self.wr(QH_OFF + 4 * k, 0);
        }
        fence(Ordering::SeqCst);
        self.w(reg::ASYNCLISTADDR, qh);
        let c = self.r(reg::CMD);
        self.w(reg::CMD, c | CMD_ASE);
        let last = QTD_OFF + (n - 1) * QTD_SZ + 8;
        let t0 = self.hw.now_us();
        let mut res = Ok(());
        loop {
            fence(Ordering::SeqCst);
            let mut halted = false;
            for i in 0..n {
                if self.rd(QTD_OFF + i * QTD_SZ + 8) & QTD_HALT != 0 {
                    halted = true;
                }
            }
            if halted || self.rd(last) & QTD_ACTIVE == 0 {
                break;
            }
            if self.hw.now_us() > t0 + 1_000_000 {
                res = Err(Error::Timeout("trasferimento"));
                break;
            }
            self.hw.delay_us(100);
        }
        let c = self.r(reg::CMD);
        self.w(reg::CMD, c & !CMD_ASE);
        if !self.wait(20_000, |s| s.r(reg::STS) & STS_ASS == 0) {
            return Err(Error::Timeout("lista asincrona ferma"));
        }
        res?;
        for i in 0..n {
            let tok = self.rd(QTD_OFF + i * QTD_SZ + 8);
            if tok & QTD_HALT != 0 {
                return Err(if tok & QTD_ERRORS == 0 { Error::Stall } else { Error::Transfer(tok as u8) });
            }
        }
        Ok(())
    }

    /// Dopo un errore o una scadenza il traduttore può tenersi la transazione a metà e rifiutare
    /// le prossime: si svuota (CLEAR_TT_BUFFER; il controllo in tutte e due le direzioni).
    /// Traduttore 1: usiamo l'impostazione con un solo traduttore per hub.
    fn clear_tt(&mut self, addr: u8, link: Link, ep: u8, dir_in: bool) {
        let Some((hub, _)) = link.tt else { return };
        let what = ep as u16 | (addr as u16) << 4 | if ep == 0 { 0 } else { 2 << 11 };
        for d in [false, true] {
            if ep == 0 || d == dir_in {
                let [lo, hi] = (what | (d as u16) << 15).to_le_bytes();
                let _ = self.control_once(hub, Link::root(Speed::High), 64, [0x23, 8, lo, hi, 1, 0, 0, 0], &mut []);
            }
        }
    }

    fn control_once(&mut self, addr: u8, link: Link, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
        if data.len() > MAX_XFER {
            return Err(Error::TooBig);
        }
        let dir_in = setup[0] & 0x80 != 0;
        for (i, b) in setup.iter().enumerate() {
            // SAFETY: SETUP_OFF + 8 sta nella regione.
            unsafe { write_volatile(self.mem.virt.add(SETUP_OFF + i), *b) };
        }
        if !dir_in {
            for (i, b) in data.iter().enumerate() {
                unsafe { write_volatile(self.mem.virt.add(DATA_OFF + i), *b) };
            }
        }
        let q = |s: &Self, i: usize| s.p(QTD_OFF + i * QTD_SZ);
        let (setup_p, data_p) = (self.p(SETUP_OFF), self.p(DATA_OFF));
        let n = if data.is_empty() { 2 } else { 3 };
        let status = n - 1;
        let (q1, qs) = (q(self, 1), q(self, status));
        self.qtd(QTD_OFF, q1, T, PID_SETUP, false, 8, setup_p, false);
        if n == 3 {
            let q2 = q(self, 2);
            // Dati corti: si salta alla fase di stato.
            self.qtd(QTD_OFF + QTD_SZ, q2, qs, if dir_in { PID_IN } else { PID_OUT }, true, data.len(), data_p, false);
        }
        // Stato: direzione opposta (IN se non c'è dati), lunghezza 0, toggle 1.
        let spid = if dir_in && n == 3 { PID_OUT } else { PID_IN };
        let spid = if n == 2 { PID_IN } else { spid };
        self.qtd(QTD_OFF + status * QTD_SZ, T, T, spid, true, 0, data_p, true);
        let mut done = 0;
        self.run(addr, 0, link, mps, n)?;
        if n == 3 {
            let tok = self.rd(QTD_OFF + QTD_SZ + 8);
            done = data.len() - ((tok >> 16) & 0x7FFF) as usize;
            if dir_in {
                for i in 0..done {
                    data[i] = unsafe { read_volatile(self.mem.virt.add(DATA_OFF + i)) };
                }
            }
        }
        Ok(done)
    }

    /// Bulk: un solo qTD fino a `MAX_XFER` byte. IN: ritorna i byte
    /// ricevuti (anche meno di `data.len()`); OUT: quelli mandati.
    pub fn bulk(&mut self, ep: &mut Ep, dir_in: bool, data: &mut [u8]) -> Result<usize, Error> {
        if data.len() > MAX_XFER {
            return Err(Error::TooBig);
        }
        if !dir_in {
            for (i, b) in data.iter().enumerate() {
                unsafe { write_volatile(self.mem.virt.add(DATA_OFF + i), *b) };
            }
        }
        let data_p = self.p(DATA_OFF);
        self.qtd(QTD_OFF, T, T, if dir_in { PID_IN } else { PID_OUT }, ep.toggle, data.len(), data_p, true);
        let r = self.run(ep.addr, ep.num, ep.link, ep.mps, 1);
        if matches!(r, Err(Error::Timeout(_) | Error::Transfer(_))) {
            self.clear_tt(ep.addr, ep.link, ep.num, dir_in);
        }
        r?;
        let tok = self.rd(QTD_OFF + 8);
        let done = data.len() - ((tok >> 16) & 0x7FFF) as usize;
        let packets = if done == 0 { 1 } else { done.div_ceil(ep.mps as usize) };
        if packets % 2 == 1 {
            ep.toggle = !ep.toggle;
        }
        if dir_in {
            for i in 0..done {
                data[i] = unsafe { read_volatile(self.mem.virt.add(DATA_OFF + i)) };
            }
        }
        Ok(done)
    }
}

impl<H: Hw> Bus for Ehci<H> {
    fn nports(&self) -> usize {
        self.nports as usize
    }
    fn released(&self) -> usize {
        self.released as usize
    }
    fn delay_us(&mut self, us: u32) {
        self.hw.delay_us(us)
    }

    /// Low e full speed vengono lasciati al companion (`None`).
    fn port_reset(&mut self, p: usize) -> Option<Speed> {
        let sc = self.portsc(p);
        if sc & PORT_CONNECT == 0 || sc & PORT_OWNER != 0 {
            return None;
        }
        // Linea in stato K a porta spenta: dispositivo low speed, non è roba nostra.
        if sc & PORT_PE == 0 && (sc >> 10) & 3 == 1 {
            self.release(p);
            return None;
        }
        self.set_portsc(p, (sc & !(PORT_RWC | PORT_PE)) | PORT_RESET);
        self.hw.delay_us(50_000);
        let v = self.portsc(p);
        self.set_portsc(p, v & !(PORT_RWC | PORT_RESET));
        if !self.wait(20_000, |s| s.portsc(p) & PORT_RESET == 0) {
            return None;
        }
        self.hw.delay_us(10_000);
        let v = self.portsc(p);
        if v & PORT_PE == 0 {
            // Dopo il reset la porta non è abilitata: era full speed.
            self.release(p);
            return None;
        }
        self.set_portsc(p, v | PORT_RWC);
        Some(Speed::High)
    }

    fn port_disable(&mut self, p: usize) {
        let v = self.portsc(p);
        self.set_portsc(p, v & !(PORT_RWC | PORT_PE));
    }

    /// `setup` di 8 byte; `data` riempito se la richiesta è IN (bit 7 di bmRequestType), letto se
    /// è OUT. Ritorna i byte trasferiti nella fase dati.
    fn control(&mut self, addr: u8, link: Link, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
        let r = self.control_once(addr, link, mps, setup, data);
        if matches!(r, Err(Error::Timeout(_) | Error::Transfer(_))) {
            self.clear_tt(addr, link, 0, false);
        }
        r
    }

    /// Lo slot si interroga ogni 8 ms (chi chiede meno perde solo un po' di prontezza).
    fn submit_in(&mut self, slot: usize, ep: &Ep, len: usize) -> Result<(), Error> {
        if slot >= SLOTS || self.busy[slot] || len > SLOT_BUF || len == 0 {
            return Err(Error::BadSlot);
        }
        if ep.link.speed != Speed::High && ep.link.tt.is_none() {
            return Err(Error::Unsupported);
        }
        let (qh, td) = (IQH_OFF + IQH_SZ * slot, IQTD_OFF + QTD_SZ * slot);
        let buf = self.p(IBUF_OFF + SLOT_BUF * slot);
        self.qtd(td, T, T, PID_IN, ep.toggle, len, buf, false);
        // Il QH è fermo (niente di attivo, nessun qTD dopo): il controller lo legge e basta.
        let (i1, i2) = Self::info(ep.addr, ep.num, ep.link, ep.mps);
        self.wr(qh, T);
        self.wr(qh + 4, i1);
        self.wr(qh + 8, i2 | SMASK | if ep.link.tt.is_some() { CMASK } else { 0 });
        self.wr(qh + 20, T);
        self.wr(qh + 24, 0);
        fence(Ordering::SeqCst);
        let first = self.p(td);
        self.wr(qh + 16, first);
        fence(Ordering::SeqCst);
        let link = self.p(qh) | TYPE_QH;
        for f in (slot..FRAMES).step_by(SLOTS) {
            self.wr(FRAMES_OFF + 4 * f, link);
        }
        let c = self.r(reg::CMD);
        if c & CMD_PSE == 0 {
            self.w(reg::CMD, c | CMD_PSE);
        }
        self.busy[slot] = true;
        self.want[slot] = len;
        Ok(())
    }

    fn poll_in(&mut self, slot: usize, ep: &mut Ep, out: &mut [u8]) -> Result<Option<usize>, Error> {
        if slot >= SLOTS || !self.busy[slot] {
            return Err(Error::BadSlot);
        }
        fence(Ordering::SeqCst);
        let tok = self.rd(IQTD_OFF + QTD_SZ * slot + 8);
        if tok & QTD_ACTIVE != 0 {
            return Ok(None);
        }
        self.busy[slot] = false;
        self.wr(IQH_OFF + IQH_SZ * slot + 16, T);
        if tok & QTD_HALT != 0 {
            return Err(if tok & QTD_ERRORS == 0 { Error::Stall } else { Error::Transfer(tok as u8) });
        }
        ep.toggle = !ep.toggle;
        let n = (self.want[slot] - ((tok >> 16) as usize & 0x7FFF).min(self.want[slot])).min(out.len());
        for (i, b) in out[..n].iter_mut().enumerate() {
            // SAFETY: il buffer dello slot sta nella regione.
            *b = unsafe { read_volatile(self.mem.virt.add(IBUF_OFF + SLOT_BUF * slot + i)) };
        }
        Ok(Some(n))
    }

    fn cancel(&mut self, slot: usize) {
        if slot >= SLOTS || !self.busy[slot] {
            return;
        }
        for f in (slot..FRAMES).step_by(SLOTS) {
            self.wr(FRAMES_OFF + 4 * f, T);
        }
        // Due frame: il controller ha finito quello che stava facendo con questo QH.
        fence(Ordering::SeqCst);
        self.hw.delay_us(2_000);
        let qh = IQH_OFF + IQH_SZ * slot;
        self.wr(qh + 16, T);
        self.wr(qh + 24, 0);
        self.busy[slot] = false;
    }
}

#[cfg(test)]
mod tests;
