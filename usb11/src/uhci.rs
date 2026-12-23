//! UHCI: registri in porte di I/O, lista di 1024 frame che puntano tutti allo stesso QH di lavoro
//! (più un QH per slot interrupt), un TD alla volta.
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use crate::{Bus, Ep, Error, Link, Mem, Speed, MAX_XFER, SLOTS, SLOT_BUF};

pub trait Hw {
    fn r16(&mut self, off: u16) -> u16;
    fn w8(&mut self, off: u16, v: u8);
    fn w16(&mut self, off: u16, v: u16);
    fn w32(&mut self, off: u16, v: u32);
    /// Registro di legacy support nella configurazione PCI (offset 0xC0).
    fn cfg_w16(&mut self, off: u8, v: u16);
    fn delay_us(&mut self, us: u32);
    fn now_us(&mut self) -> u64;
}

const USBCMD: u16 = 0;
const USBSTS: u16 = 2;
const USBINTR: u16 = 4;
const FRNUM: u16 = 6;
const FLBASEADD: u16 = 8;
const SOF: u16 = 12;
const PORTSC: u16 = 16;
const CMD_RS: u16 = 1;
const CMD_HCRESET: u16 = 2;
const CMD_CF: u16 = 0x40;
const CMD_MAXP: u16 = 0x80;
const STS_HCH: u16 = 0x20;
const PS_CCS: u16 = 1;
const PS_CSC: u16 = 2;
const PS_PE: u16 = 4;
const PS_PEC: u16 = 8;
const PS_RES1: u16 = 0x80;
const PS_LSDA: u16 = 0x100;
const PS_PR: u16 = 0x200;
const PS_OCC: u16 = 0x800;
const PS_RWC: u16 = PS_OCC | PS_PEC | PS_CSC;
const PS_WZ: u16 = 0xE000;
const LEGSUP: u8 = 0xC0;
const LEGSUP_RWC: u16 = 0x8F00;

const T: u32 = 1;
const Q: u32 = 2;
const ACTIVE: u32 = 1 << 23;
const STALLED: u32 = 1 << 22;
const ERR_BITS: u32 = (1 << 21) | (1 << 20) | (1 << 18) | (1 << 17); // DBUF BABBLE CRC/TO BITSTUFF
const PID_SETUP: u32 = 0x2D;
const PID_OUT: u32 = 0xE1;
const PID_IN: u32 = 0x69;

// Disposizione: frame list, QH, TD, buffer.
const FRAMES_OFF: usize = 0;
const QH_OFF: usize = 0x1000; // QH di lavoro, poi uno per slot (16 byte l'uno)
const TD_OFF: usize = 0x1100; // TD di lavoro, poi uno per slot
const SETUP_OFF: usize = 0x1200;
const WORK_OFF: usize = 0x1400; // 1024
const SLOTBUF_OFF: usize = 0x1800; // SLOT_BUF per slot
pub const REGION: usize = 0x2000;

/// Un TD è fallito solo se è `STALLED`: gli altri bit d'errore da soli dicono di un tentativo
/// andato male e poi riuscito. Con un bit d'errore è la linea (o il contatore a zero), non uno STALL.
fn outcome(ctl: u32) -> Result<(), Error> {
    match (ctl & STALLED != 0, ctl & ERR_BITS) {
        (false, _) => Ok(()),
        (true, 0) => Err(Error::Stall),
        (true, e) => Err(Error::Transfer((e >> 17) as u8)),
    }
}

pub struct Uhci<H: Hw> {
    hw: H,
    mem: Mem,
    nports: usize,
    busy: [bool; SLOTS],
    want: [usize; SLOTS],
}

impl<H: Hw> Uhci<H> {
    fn wr(&mut self, off: usize, v: u32) {
        // SAFETY: gli offset stanno nella regione (costanti sopra).
        unsafe { write_volatile(self.mem.virt.add(off) as *mut u32, v) }
    }
    fn rd(&self, off: usize) -> u32 {
        unsafe { read_volatile(self.mem.virt.add(off) as *const u32) }
    }
    fn p(&self, off: usize) -> u32 {
        (self.mem.phys + off as u64) as u32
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

    /// Reset del controller (e fine del legacy support del BIOS), lista dei frame, avvio.
    /// `ports_io` è la dimensione della finestra di I/O (conta le porte).
    pub fn init(mut hw: H, mem: Mem, ports_io: u16) -> Result<Uhci<H>, Error> {
        if mem.phys % 4096 != 0 {
            return Err(Error::Misaligned);
        }
        if mem.phys + REGION as u64 > 1 << 32 {
            return Err(Error::HighMemory);
        }
        // Niente PIRQ né SMI (spegne anche l'emulazione della tastiera del BIOS), bit RWC azzerati.
        hw.cfg_w16(LEGSUP, LEGSUP_RWC);
        hw.w16(USBCMD, CMD_HCRESET);
        let t0 = hw.now_us();
        while hw.r16(USBCMD) & CMD_HCRESET != 0 {
            if hw.now_us() > t0 + 50_000 {
                return Err(Error::Timeout("reset"));
            }
            hw.delay_us(50);
        }
        hw.w16(USBINTR, 0);
        hw.w16(USBCMD, 0);
        // Porte: il bit 7 è sempre 1; tutti uno = registro inesistente.
        let mut n = 0;
        while n < (ports_io.saturating_sub(PORTSC) / 2) as usize {
            let v = hw.r16(PORTSC + 2 * n as u16);
            if v & PS_RES1 == 0 || v == 0xFFFF {
                break;
            }
            n += 1;
        }
        if n == 0 {
            return Err(Error::NoPorts);
        }
        if n > 7 {
            n = 2;
        }
        let mut u = Uhci { hw, mem, nports: n, busy: [false; SLOTS], want: [0; SLOTS] };
        // QH di lavoro → QH degli slot → fine; ogni QH senza TD (elemento = T).
        for i in 0..=SLOTS {
            let o = QH_OFF + 16 * i;
            let link = if i < SLOTS { u.p(o + 16) | Q } else { T };
            u.wr(o, link);
            u.wr(o + 4, T);
        }
        let head = u.p(QH_OFF) | Q;
        for i in 0..1024 {
            u.wr(FRAMES_OFF + 4 * i, head);
        }
        fence(Ordering::SeqCst);
        u.hw.w8(SOF, 64);
        let fl = u.p(FRAMES_OFF);
        u.hw.w32(FLBASEADD, fl);
        u.hw.w16(FRNUM, 0);
        u.hw.w16(USBCMD, CMD_RS | CMD_CF | CMD_MAXP);
        if !u.wait(20_000, |s| s.hw.r16(USBSTS) & STS_HCH == 0) {
            return Err(Error::Timeout("avvio"));
        }
        Ok(u)
    }

    fn ps(&mut self, p: usize) -> u16 {
        self.hw.r16(PORTSC + 2 * p as u16)
    }
    fn set_ps(&mut self, p: usize, v: u16) {
        self.hw.w16(PORTSC + 2 * p as u16, v)
    }

    /// Scrive un TD per (`pid`, `toggle`, `len`, buffer a `buf`).
    fn td(&mut self, off: usize, pid: u32, addr: u8, ep: u8, toggle: bool, len: usize, buf: usize, low: bool) {
        let ctl = ACTIVE | 3 << 27 | (low as u32) << 26;
        let explen = if len == 0 { 0x7FF } else { (len as u32 - 1) & 0x7FF };
        let tok = pid | (addr as u32) << 8 | (ep as u32) << 15 | (toggle as u32) << 19 | explen << 21;
        self.wr(off, T);
        self.wr(off + 4, ctl);
        self.wr(off + 8, tok);
        let b = self.p(buf);
        self.wr(off + 12, b);
    }

    /// Esegue un TD di lavoro e aspetta (al massimo `us`). Ritorna i byte trasferiti.
    fn run(&mut self, pid: u32, addr: u8, ep: u8, toggle: bool, len: usize, buf: usize, low: bool, us: u32) -> Result<usize, Error> {
        self.td(TD_OFF, pid, addr, ep, toggle, len, buf, low);
        fence(Ordering::SeqCst);
        let td = self.p(TD_OFF);
        self.wr(QH_OFF + 4, td);
        let t0 = self.hw.now_us();
        let mut timed_out = false;
        loop {
            fence(Ordering::SeqCst);
            if self.rd(TD_OFF + 4) & ACTIVE == 0 {
                break;
            }
            if self.hw.now_us() > t0 + us as u64 {
                timed_out = true;
                break;
            }
            self.hw.delay_us(100);
        }
        self.wr(QH_OFF + 4, T);
        if timed_out {
            // Un frame perché il controller smetta di guardare il TD.
            self.hw.delay_us(2_000);
            if self.rd(TD_OFF + 4) & ACTIVE != 0 {
                return Err(Error::Timeout("trasferimento"));
            }
        }
        let ctl = self.rd(TD_OFF + 4);
        outcome(ctl)?;
        Ok((ctl.wrapping_add(1) & 0x7FF) as usize)
    }

    fn read_buf(&self, off: usize, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = unsafe { read_volatile(self.mem.virt.add(off + i)) };
        }
    }
    fn write_buf(&mut self, off: usize, data: &[u8]) {
        for (i, b) in data.iter().enumerate() {
            unsafe { write_volatile(self.mem.virt.add(off + i), *b) };
        }
    }

    /// Bulk bloccante, un pacchetto alla volta; si ferma al primo pacchetto corto.
    pub fn bulk(&mut self, ep: &mut Ep, dir_in: bool, data: &mut [u8]) -> Result<usize, Error> {
        if data.len() > MAX_XFER {
            return Err(Error::TooBig);
        }
        let mps = ep.mps as usize;
        let mut done = 0;
        loop {
            let chunk = (data.len() - done).min(mps);
            if !dir_in {
                self.write_buf(WORK_OFF, &data[done..done + chunk]);
            }
            let n = self.run(if dir_in { PID_IN } else { PID_OUT }, ep.addr, ep.num, ep.toggle, chunk, WORK_OFF, ep.link.low(), 1_000_000)?;
            ep.toggle = !ep.toggle;
            if dir_in {
                self.read_buf(WORK_OFF, &mut data[done..done + n]);
            }
            done += if dir_in { n } else { chunk };
            if done >= data.len() || (dir_in && n < chunk) || (!dir_in && chunk < mps) {
                return Ok(done);
            }
        }
    }
}

impl<H: Hw> Bus for Uhci<H> {
    fn nports(&self) -> usize {
        self.nports
    }
    fn delay_us(&mut self, us: u32) {
        self.hw.delay_us(us)
    }

    fn port_reset(&mut self, p: usize) -> Option<Speed> {
        let v = self.ps(p);
        if v & PS_CCS == 0 {
            return None;
        }
        self.set_ps(p, (v & !(PS_RWC | PS_WZ)) | PS_PR);
        self.hw.delay_us(50_000);
        let v = self.ps(p);
        self.set_ps(p, v & !(PS_RWC | PS_WZ | PS_PR));
        self.hw.delay_us(10);
        // La riga di reset ha prodotto cambi di stato: si azzerano e si abilita la porta.
        let v = self.ps(p);
        self.set_ps(p, (v & !(PS_RWC | PS_WZ)) | PS_CSC | PS_PEC);
        let v = self.ps(p);
        self.set_ps(p, (v & !(PS_RWC | PS_WZ)) | PS_PE);
        self.hw.delay_us(10_000);
        let v = self.ps(p);
        if v & PS_PE == 0 || v & PS_CCS == 0 {
            return None;
        }
        Some(if v & PS_LSDA != 0 { Speed::Low } else { Speed::Full })
    }

    fn port_disable(&mut self, p: usize) {
        let v = self.ps(p);
        self.set_ps(p, v & !(PS_RWC | PS_WZ | PS_PE));
    }

    fn control(&mut self, addr: u8, link: Link, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
        let low = link.low();
        if data.len() > MAX_XFER {
            return Err(Error::TooBig);
        }
        let dir_in = setup[0] & 0x80 != 0;
        self.write_buf(SETUP_OFF, &setup);
        self.run(PID_SETUP, addr, 0, false, 8, SETUP_OFF, low, 500_000)?;
        let (mut done, mut toggle) = (0, true);
        while done < data.len() {
            let chunk = (data.len() - done).min(mps as usize);
            if !dir_in {
                self.write_buf(WORK_OFF, &data[done..done + chunk]);
            }
            let n = self.run(if dir_in { PID_IN } else { PID_OUT }, addr, 0, toggle, chunk, WORK_OFF, low, 500_000)?;
            toggle = !toggle;
            if dir_in {
                self.read_buf(WORK_OFF, &mut data[done..done + n]);
                done += n;
                if n < chunk {
                    break;
                }
            } else {
                done += chunk;
            }
        }
        let spid = if dir_in && !data.is_empty() { PID_OUT } else { PID_IN };
        self.run(spid, addr, 0, true, 0, WORK_OFF, low, 500_000)?;
        Ok(done)
    }

    fn submit_in(&mut self, slot: usize, ep: &Ep, len: usize) -> Result<(), Error> {
        if slot >= SLOTS || self.busy[slot] || len > SLOT_BUF || len == 0 {
            return Err(Error::BadSlot);
        }
        let td = TD_OFF + 16 * (slot + 1);
        let buf = SLOTBUF_OFF + SLOT_BUF * slot;
        self.td(td, PID_IN, ep.addr, ep.num, ep.toggle, len, buf, ep.link.low());
        fence(Ordering::SeqCst);
        let t = self.p(td);
        self.wr(QH_OFF + 16 * (slot + 1) + 4, t);
        self.busy[slot] = true;
        self.want[slot] = len;
        Ok(())
    }

    fn poll_in(&mut self, slot: usize, ep: &mut Ep, out: &mut [u8]) -> Result<Option<usize>, Error> {
        if slot >= SLOTS || !self.busy[slot] {
            return Err(Error::BadSlot);
        }
        let td = TD_OFF + 16 * (slot + 1);
        fence(Ordering::SeqCst);
        let ctl = self.rd(td + 4);
        if ctl & ACTIVE != 0 {
            return Ok(None);
        }
        self.wr(QH_OFF + 16 * (slot + 1) + 4, T);
        self.busy[slot] = false;
        outcome(ctl)?;
        let n = ((ctl.wrapping_add(1) & 0x7FF) as usize).min(out.len());
        self.read_buf(SLOTBUF_OFF + SLOT_BUF * slot, &mut out[..n]);
        ep.toggle = !ep.toggle;
        Ok(Some(n))
    }

    fn cancel(&mut self, slot: usize) {
        if slot < SLOTS && self.busy[slot] {
            self.wr(QH_OFF + 16 * (slot + 1) + 4, T);
            self.hw.delay_us(2_000);
            self.busy[slot] = false;
        }
    }
}
