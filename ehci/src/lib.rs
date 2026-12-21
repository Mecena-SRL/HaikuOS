//! Controller USB 2.0 EHCI, senza I/O: la logica (presa dal BIOS, reset, porte, lista asincrona,
//! trasferimenti di controllo e bulk) lavora su un trait `Hw` e su una regione di memoria
//! condivisa; il kernel dà i registri veri, i test un controller e un dispositivo software.
//!
//! Registri e strutture riscritti dai fatti di Linux v6.8 (`ehci_def.h`, `ehci.h`, `pci-quirks.c`,
//! GPL-2.0+): nessuna riga copiata. Cosa c'è: dispositivi **high speed** collegati direttamente
//! alle porte radice. Cosa non c'è: i dispositivi low/full speed (la porta passa al controller
//! companion OHCI/UHCI, crate `haiku-usb11`), gli hub (e quindi la transaction translator), gli
//! interrupt (si fa polling), la lista periodica (gli endpoint interrupt si interrogano come
//! bulk dalla lista asincrona), le trasferte isocrone, il sospendere. Provato con un
//! modello software e, per l'enumerazione, in QEMU: su macchina vera **da verificare**.
#![cfg_attr(not(test), no_std)]

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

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

/// Regione di memoria condivisa (allineata a 4 KiB, sotto i 4 GiB, azzerata dal chiamante).
#[derive(Clone, Copy)]
pub struct Mem {
    pub virt: *mut u8,
    pub phys: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Timeout(&'static str),
    Misaligned,
    /// La regione deve stare sotto i 4 GiB (non usiamo il segmento a 64 bit).
    HighMemory,
    NoPorts,
    /// Il dispositivo ha risposto STALL (richiesta non supportata).
    Stall,
    /// Errore di transazione: byte di stato del qTD.
    Transfer(u8),
    TooBig,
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
    pub const ASYNCLISTADDR: usize = 0x18;
    pub const CONFIGFLAG: usize = 0x40;
    pub const PORTSC: usize = 0x44;
}
const CMD_RUN: u32 = 1 << 0;
const CMD_RESET: u32 = 1 << 1;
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
const TYPE_QH: u32 = 1 << 1;

// ---- disposizione della regione
const QH_OFF: usize = 0;
const QTD_OFF: usize = 0x80;
const QTD_SZ: usize = 64;
const SETUP_OFF: usize = 0x1000;
/// Dati: 16 KiB allineati a pagina (5 puntatori di buffer coprono 20 KiB).
const DATA_OFF: usize = 0x2000;
pub const MAX_XFER: usize = 16384;
pub const REGION: usize = DATA_OFF + MAX_XFER;

/// Un endpoint bulk/interrupt: indirizzo del dispositivo, numero, pacchetto massimo e toggle.
#[derive(Clone, Copy, Debug)]
pub struct Ep {
    pub addr: u8,
    pub num: u8,
    pub mps: u16,
    pub toggle: bool,
}

/// Dispositivo high speed trovato sulle porte radice.
#[derive(Clone, Copy)]
pub struct Device {
    pub port: u8,
    pub addr: u8,
    pub mps0: u8,
    pub vid: u16,
    pub pid: u16,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub cfg: [u8; 256],
    pub cfg_len: usize,
}

impl Device {
    pub const EMPTY: Device = Device { port: 0, addr: 0, mps0: 0, vid: 0, pid: 0, class: 0, sub: 0, proto: 0, cfg: [0; 256], cfg_len: 0 };
}

pub struct Ehci<H: Hw> {
    hw: H,
    mem: Mem,
    op: usize,
    pub nports: u8,
    /// Porte passate al companion (low/full speed): non si possono usare qui.
    pub released: u8,
    next_addr: u8,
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
        let mut e = Ehci { hw, mem, op, nports, released: 0, next_addr: 1 };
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
        let c = e.r(reg::CMD);
        e.w(reg::CMD, c | CMD_RUN);
        // Tutte le porte al controller EHCI (le low/full speed torneranno al companion da sole).
        e.w(reg::CONFIGFLAG, 1);
        if !e.wait(16_000, |s| s.r(reg::STS) & STS_HALT == 0) {
            return Err(Error::Timeout("avvio"));
        }
        e.hw.delay_us(5_000);
        if hcs & (1 << 4) != 0 {
            for p in 0..nports as usize {
                let v = e.r(reg::PORTSC + 4 * p);
                e.w(reg::PORTSC + 4 * p, (v & !PORT_RWC) | PORT_POWER);
            }
            e.hw.delay_us(20_000);
        }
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

    /// Resetta le porte con qualcosa collegato e legge i dispositivi high speed (indirizzo, device
    /// e configurazione). Low e full speed vengono lasciati al companion. Ritorna quanti ne ha
    /// messi in `out`.
    pub fn enumerate(&mut self, out: &mut [Device]) -> usize {
        let mut n = 0;
        for p in 0..self.nports as usize {
            if n == out.len() {
                break;
            }
            let sc = self.portsc(p);
            if sc & PORT_CONNECT == 0 || sc & PORT_OWNER != 0 {
                continue;
            }
            // Linea in stato K: dispositivo low speed, non è roba nostra.
            if (sc >> 10) & 3 == 1 {
                self.release(p);
                continue;
            }
            self.set_portsc(p, (sc & !(PORT_RWC | PORT_PE)) | PORT_RESET);
            self.hw.delay_us(50_000);
            let v = self.portsc(p);
            self.set_portsc(p, v & !(PORT_RWC | PORT_RESET));
            if !self.wait(20_000, |s| s.portsc(p) & PORT_RESET == 0) {
                continue;
            }
            self.hw.delay_us(10_000);
            let v = self.portsc(p);
            if v & PORT_PE == 0 {
                // Dopo il reset la porta non è abilitata: era full speed.
                self.release(p);
                continue;
            }
            self.set_portsc(p, v | PORT_RWC);
            if let Ok(d) = self.setup_device(p as u8) {
                out[n] = d;
                n += 1;
            }
        }
        n
    }

    fn setup_device(&mut self, port: u8) -> Result<Device, Error> {
        let mut d = Device::EMPTY;
        d.port = port;
        let mut b = [0u8; 18];
        // Indirizzo 0, pacchetto da 64 (high speed): i primi 8 byte dicono la misura vera.
        self.control(0, 64, [0x80, 6, 0, 1, 0, 0, 8, 0], &mut b[..8])?;
        d.mps0 = b[7];
        let addr = self.next_addr;
        self.next_addr += 1;
        self.control(0, 64, [0, 5, addr, 0, 0, 0, 0, 0], &mut [])?;
        self.hw.delay_us(10_000);
        d.addr = addr;
        self.control(addr, d.mps0 as u16, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut b)?;
        d.class = b[4];
        d.sub = b[5];
        d.proto = b[6];
        d.vid = u16::from_le_bytes([b[8], b[9]]);
        d.pid = u16::from_le_bytes([b[10], b[11]]);
        let mut h = [0u8; 9];
        self.control(addr, d.mps0 as u16, [0x80, 6, 0, 2, 0, 0, 9, 0], &mut h)?;
        let total = (u16::from_le_bytes([h[2], h[3]]) as usize).min(256);
        d.cfg_len = total.max(9);
        let mut cfg = [0u8; 256];
        let len = d.cfg_len;
        self.control(addr, d.mps0 as u16, [0x80, 6, 0, 2, 0, 0, len as u8, (len >> 8) as u8], &mut cfg[..len])?;
        d.cfg = cfg;
        Ok(d)
    }

    pub fn set_configuration(&mut self, d: &Device, value: u8) -> Result<(), Error> {
        self.control(d.addr, d.mps0 as u16, [0, 9, value, 0, 0, 0, 0, 0], &mut [])?;
        Ok(())
    }

    fn qtd(&mut self, i: usize, next: u32, alt: u32, pid: u32, toggle: bool, len: usize, buf: u32, ioc: bool) {
        let o = QTD_OFF + i * QTD_SZ;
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

    /// Esegue la catena di qTD già scritta su un QH per (`addr`, `ep`, `mps`). Ritorna il byte di
    /// stato peggiore. La lista asincrona è accesa solo per la durata del trasferimento.
    fn run(&mut self, addr: u8, ep: u8, mps: u16, n: usize) -> Result<(), Error> {
        let c = self.r(reg::CMD);
        self.w(reg::CMD, c & !CMD_ASE);
        if !self.wait(20_000, |s| s.r(reg::STS) & STS_ASS == 0) {
            return Err(Error::Timeout("lista asincrona ferma"));
        }
        let qh = self.p(QH_OFF);
        self.wr(QH_OFF, qh | TYPE_QH);
        // H (testa), DTC (il toggle viene dal qTD), alta velocità (2).
        self.wr(QH_OFF + 4, addr as u32 | (ep as u32) << 8 | 2 << 12 | 1 << 14 | 1 << 15 | (mps as u32) << 16);
        self.wr(QH_OFF + 8, 1 << 30);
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

    /// Trasferimento di controllo: `setup` di 8 byte; `data` riempito se la richiesta è IN
    /// (bit 7 di bmRequestType), letto se è OUT. Ritorna i byte trasferiti nella fase dati.
    pub fn control(&mut self, addr: u8, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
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
        self.qtd(0, q1, T, PID_SETUP, false, 8, setup_p, false);
        if n == 3 {
            let q2 = q(self, 2);
            // Dati corti: si salta alla fase di stato.
            self.qtd(1, q2, qs, if dir_in { PID_IN } else { PID_OUT }, true, data.len(), data_p, false);
        }
        // Stato: direzione opposta (IN se non c'è dati), lunghezza 0, toggle 1.
        let spid = if dir_in && n == 3 { PID_OUT } else { PID_IN };
        let spid = if n == 2 { PID_IN } else { spid };
        self.qtd(status, T, T, spid, true, 0, data_p, true);
        let mut done = 0;
        self.run(addr, 0, mps, n)?;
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

    /// Bulk (o interrupt interrogato): un solo qTD fino a `MAX_XFER` byte. IN: ritorna i byte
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
        self.qtd(0, T, T, if dir_in { PID_IN } else { PID_OUT }, ep.toggle, data.len(), data_p, true);
        self.run(ep.addr, ep.num, ep.mps, 1)?;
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

#[cfg(test)]
mod tests;
