//! OHCI: registri in memoria, HCCA, una sola lista (controllo) con un ED di lavoro seguito da un
//! ED per slot interrupt; un TD alla volta, ciascuno con il suo TD finto in coda (ping-pong).
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use crate::{Bus, Ep, Error, Link, Mem, Speed, MAX_XFER, SLOTS, SLOT_BUF};

pub trait Hw {
    fn r32(&mut self, off: usize) -> u32;
    fn w32(&mut self, off: usize, v: u32);
    fn delay_us(&mut self, us: u32);
    fn now_us(&mut self) -> u64;
}

const REVISION: usize = 0x00;
const CONTROL: usize = 0x04;
const CMDSTATUS: usize = 0x08;
const INTRSTATUS: usize = 0x0C;
const INTRENABLE: usize = 0x10;
const INTRDISABLE: usize = 0x14;
const HCCA: usize = 0x18;
const CONTROLHEAD: usize = 0x20;
const BULKHEAD: usize = 0x28;
const FMINTERVAL: usize = 0x34;
const PERIODICSTART: usize = 0x40;
const RHA: usize = 0x48;
const RHB: usize = 0x4C;
const RHSTATUS: usize = 0x50;
const RHPORT: usize = 0x54;

const CTRL_CBSR: u32 = 3;
const CTRL_CLE: u32 = 1 << 4;
const CTRL_OPER: u32 = 2 << 6;
const CTRL_IR: u32 = 1 << 8;
const CTRL_RWC: u32 = 1 << 9;
const CS_HCR: u32 = 1;
const CS_CLF: u32 = 1 << 1;
const CS_OCR: u32 = 1 << 3;
const INTR_WDH: u32 = 1 << 1;
const INTR_OC: u32 = 1 << 30;
const RHS_LPSC: u32 = 1 << 16;
const RHA_NPS: u32 = 1 << 9;
const RHB_PPCM: u32 = 0xFFFF_0000;
const PS_CCS: u32 = 1;
const PS_PES: u32 = 2; // scritto: abilita
const PS_PRS: u32 = 1 << 4;
const PS_PPS: u32 = 1 << 8;
const PS_LSDA: u32 = 1 << 9;
const PS_CSC: u32 = 1 << 16;
const PS_PRSC: u32 = 1 << 20;
const FI: u32 = 0x2EDF;
const FIT: u32 = 1 << 31;

const ED_SKIP: u32 = 1 << 14;
const ED_LOW: u32 = 1 << 13;
const TD_R: u32 = 1 << 18;
const DP_SETUP: u32 = 0;
const DP_OUT: u32 = 1;
const DP_IN: u32 = 2;
const DI_NONE: u32 = 7 << 21;
const T_DATA0: u32 = 2 << 24;
const T_DATA1: u32 = 3 << 24;
const CC_NOT_ACCESSED: u32 = 0xF;
const CC_STALL: u32 = 4;

// Disposizione.
const HCCA_OFF: usize = 0;
const ED_OFF: usize = 0x100; // ED di lavoro, poi uno per slot (16 byte)
const TD_OFF: usize = 0x200; // due TD per ED (ping-pong): 32 byte per ED
const SETUP_OFF: usize = 0x400;
const WORK_OFF: usize = 0x800; // 1024
const SLOTBUF_OFF: usize = 0xC00;
pub const REGION: usize = 0x1000;

/// Un ED con i suoi due TD: `dummy` è quello che al momento fa da coda.
#[derive(Clone, Copy)]
struct Q {
    ed: usize,
    td: [usize; 2],
    dummy: usize,
}

pub struct Ohci<H: Hw> {
    hw: H,
    mem: Mem,
    nports: usize,
    work: Q,
    slots: [Q; SLOTS],
    busy: [bool; SLOTS],
    start: [u32; SLOTS],
}

fn q(i: usize) -> Q {
    Q { ed: ED_OFF + 16 * i, td: [TD_OFF + 32 * i, TD_OFF + 32 * i + 16], dummy: 0 }
}

impl<H: Hw> Ohci<H> {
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

    /// Presa dal BIOS (SMM), reset, HCCA, lista di controllo e porte alimentate.
    pub fn init(mut hw: H, mem: Mem) -> Result<Ohci<H>, Error> {
        if mem.phys % 4096 != 0 {
            return Err(Error::Misaligned);
        }
        if mem.phys + REGION as u64 > 1 << 32 {
            return Err(Error::HighMemory);
        }
        if hw.r32(REVISION) & 0xFF != 0x10 {
            return Err(Error::Unsupported);
        }
        let control = hw.r32(CONTROL);
        if control & CTRL_IR != 0 {
            // Un driver SMM del BIOS: gli si chiede di lasciare (fino a 5 s).
            hw.w32(INTRENABLE, INTR_OC);
            hw.w32(CMDSTATUS, CS_OCR);
            let t0 = hw.now_us();
            while hw.r32(CONTROL) & CTRL_IR != 0 && hw.now_us() < t0 + 5_000_000 {
                hw.delay_us(10_000);
            }
        }
        hw.w32(INTRDISABLE, !0);
        // Stato di reset, con la lunghezza di frame che il BIOS aveva scelto.
        hw.w32(CONTROL, control & CTRL_RWC);
        let mut fmi = hw.r32(FMINTERVAL);
        hw.w32(CMDSTATUS, CS_HCR);
        let t0 = hw.now_us();
        while hw.r32(CMDSTATUS) & CS_HCR != 0 {
            if hw.now_us() > t0 + 10_000 {
                return Err(Error::Timeout("reset"));
            }
            hw.delay_us(1);
        }
        let mut o = Ohci { hw, mem, nports: 0, work: q(0), slots: core::array::from_fn(|i| q(i + 1)), busy: [false; SLOTS], start: [0; SLOTS] };
        // Ora il controllo è in SUSPEND: entro 2 ms deve diventare OPERATIONAL.
        // ED: il lavoro in testa, poi gli slot (tutti saltati, vuoti).
        o.work.dummy = 0;
        for i in 0..=SLOTS {
            let qq = if i == 0 { o.work } else { o.slots[i - 1] };
            let d = o.p(qq.td[0]);
            o.wr(qq.td[0], 0);
            o.wr(qq.td[0] + 4, 0);
            o.wr(qq.td[0] + 8, 0);
            o.wr(qq.td[0] + 12, 0);
            o.wr(qq.ed, ED_SKIP);
            o.wr(qq.ed + 4, d);
            o.wr(qq.ed + 8, d);
            let next = if i < SLOTS { o.p(o.slots[i].ed) } else { 0 };
            o.wr(qq.ed + 12, next);
        }
        let ctl_head = o.p(o.work.ed);
        let hcca = o.p(HCCA_OFF);
        o.hw.w32(CONTROLHEAD, ctl_head);
        o.hw.w32(BULKHEAD, 0);
        o.hw.w32(HCCA, hcca);
        let fi = if fmi & 0x3FFF < 1000 { FI } else { fmi & 0x3FFF };
        fmi = (hw_fit(&mut o.hw) ^ FIT) | fi | ((6 * (fi - 210) / 7) & 0x7FFF) << 16;
        o.hw.w32(FMINTERVAL, fmi);
        o.hw.w32(PERIODICSTART, (9 * fi / 10) & 0x3FFF);
        o.hw.w32(CONTROL, control & CTRL_RWC | CTRL_CBSR | CTRL_CLE | CTRL_OPER);
        o.hw.w32(INTRSTATUS, !0);
        // Alimentazione delle porte come Linux: potenza globale, poi per porta.
        let a = o.hw.r32(RHA);
        o.nports = ((a & 0xFF) as usize).min(15);
        if o.nports == 0 {
            return Err(Error::NoPorts);
        }
        o.hw.w32(RHSTATUS, RHS_LPSC);
        o.hw.w32(RHB, if a & RHA_NPS != 0 { 0 } else { RHB_PPCM });
        for p in 0..o.nports {
            o.hw.w32(RHPORT + 4 * p, PS_PPS);
        }
        let potpgt = (a >> 24) & 0xFF;
        o.hw.delay_us(potpgt * 2_000);
        Ok(o)
    }

    fn port(&mut self, p: usize) -> u32 {
        self.hw.r32(RHPORT + 4 * p)
    }

    fn td(&mut self, off: usize, dp: u32, toggle: bool, len: usize, buf: usize, next: usize, round: bool) {
        let t = if toggle { T_DATA1 } else { T_DATA0 };
        let d0 = (if round { TD_R } else { 0 }) | dp << 19 | DI_NONE | t | CC_NOT_ACCESSED << 28;
        let (cbp, be) = if len == 0 { (0, 0) } else { (self.p(buf), self.p(buf) + len as u32 - 1) };
        let nx = self.p(next);
        self.wr(off, d0);
        self.wr(off + 4, cbp);
        self.wr(off + 8, nx);
        self.wr(off + 12, be);
    }

    /// Mette un TD sulla coda di `qq` (nel ping-pong); ritorna l'offset del TD e la sua CBP iniziale.
    fn queue(&mut self, qq: &mut Q, dp: u32, toggle: bool, len: usize, buf: usize, round: bool) -> usize {
        let cur = qq.td[qq.dummy];
        let nxt = qq.td[qq.dummy ^ 1];
        self.td(cur, dp, toggle, len, buf, nxt, round);
        for k in 0..4 {
            self.wr(nxt + 4 * k, 0);
        }
        fence(Ordering::SeqCst);
        let tail = self.p(nxt);
        self.wr(qq.ed + 4, tail);
        qq.dummy ^= 1;
        self.hw.w32(CMDSTATUS, CS_CLF);
        cur
    }

    fn cc(&self, td: usize) -> u32 {
        self.rd(td) >> 28
    }

    /// Svuota l'ED dopo un errore o un annullamento: testa = coda (azzera H e il carry).
    fn flush(&mut self, qq: &Q) {
        let tail = self.rd(qq.ed + 4);
        self.wr(qq.ed + 8, tail);
    }

    fn finish(&mut self, td: usize, start: u32, len: usize) -> Result<usize, Error> {
        let cc = self.cc(td);
        self.hw.w32(INTRSTATUS, INTR_WDH);
        match cc {
            0 => {
                let cbp = self.rd(td + 4);
                Ok(if len == 0 || cbp == 0 { len } else { (cbp - start) as usize })
            }
            CC_STALL => Err(Error::Stall),
            c => Err(Error::Transfer(c as u8)),
        }
    }

    /// Un pacchetto sul lavoro: configura l'ED, accoda il TD e aspetta.
    fn run(&mut self, addr: u8, ep: u8, mps: u16, low: bool, dp: u32, toggle: bool, len: usize, buf: usize, us: u32) -> Result<usize, Error> {
        let ed0 = (addr as u32) | (ep as u32) << 7 | if low { ED_LOW } else { 0 } | (mps as u32) << 16;
        let mut w = self.work;
        // L'ED è vuoto (testa = coda): si può riconfigurare.
        self.wr(w.ed, ed0);
        let start = if len == 0 { 0 } else { self.p(buf) };
        let td = self.queue(&mut w, dp, toggle, len, buf, dp == DP_IN);
        self.work = w;
        let t0 = self.hw.now_us();
        loop {
            fence(Ordering::SeqCst);
            if self.cc(td) != CC_NOT_ACCESSED {
                break;
            }
            if self.hw.now_us() > t0 + us as u64 {
                // Salta l'ED, aspetta un frame, butta il TD.
                self.wr(w.ed, ed0 | ED_SKIP);
                self.hw.delay_us(2_000);
                let done = self.cc(td) != CC_NOT_ACCESSED;
                self.flush(&w);
                if !done {
                    return Err(Error::Timeout("trasferimento"));
                }
                break;
            }
            self.hw.delay_us(100);
        }
        let r = self.finish(td, start, len);
        if r.is_err() {
            self.flush(&w);
        }
        r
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
            let n = self.run(ep.addr, ep.num, ep.mps, ep.link.low(), if dir_in { DP_IN } else { DP_OUT }, ep.toggle, chunk, WORK_OFF, 1_000_000)?;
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

/// Bit FIT attuale (da invertire a ogni reinizializzazione degli intervalli).
fn hw_fit<H: Hw>(h: &mut H) -> u32 {
    h.r32(FMINTERVAL) & FIT
}

impl<H: Hw> Bus for Ohci<H> {
    fn nports(&self) -> usize {
        self.nports
    }
    fn delay_us(&mut self, us: u32) {
        self.hw.delay_us(us)
    }

    fn port_reset(&mut self, p: usize) -> Option<Speed> {
        let v = self.port(p);
        if v & PS_CCS == 0 {
            return None;
        }
        self.hw.w32(RHPORT + 4 * p, PS_PRS);
        let t0 = self.hw.now_us();
        while self.port(p) & PS_PRSC == 0 {
            if self.hw.now_us() > t0 + 100_000 {
                return None;
            }
            self.hw.delay_us(500);
        }
        self.hw.w32(RHPORT + 4 * p, PS_PRSC | PS_CSC);
        let mut v = self.port(p);
        if v & PS_PES == 0 {
            self.hw.w32(RHPORT + 4 * p, PS_PES);
            v = self.port(p);
        }
        self.hw.delay_us(10_000);
        if v & PS_PES == 0 || v & PS_CCS == 0 {
            return None;
        }
        Some(if v & PS_LSDA != 0 { Speed::Low } else { Speed::Full })
    }

    fn port_disable(&mut self, p: usize) {
        // Scrivere 1 su CCS spegne l'abilitazione (ClearPortEnable).
        self.hw.w32(RHPORT + 4 * p, PS_CCS);
    }

    fn control(&mut self, addr: u8, link: Link, mps: u16, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
        let low = link.low();
        if data.len() > MAX_XFER {
            return Err(Error::TooBig);
        }
        let dir_in = setup[0] & 0x80 != 0;
        self.write_buf(SETUP_OFF, &setup);
        self.run(addr, 0, mps, low, DP_SETUP, false, 8, SETUP_OFF, 500_000)?;
        let (mut done, mut toggle) = (0, true);
        while done < data.len() {
            let chunk = (data.len() - done).min(mps as usize);
            if !dir_in {
                self.write_buf(WORK_OFF, &data[done..done + chunk]);
            }
            let n = self.run(addr, 0, mps, low, if dir_in { DP_IN } else { DP_OUT }, toggle, chunk, WORK_OFF, 500_000)?;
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
        let sdp = if dir_in && !data.is_empty() { DP_OUT } else { DP_IN };
        self.run(addr, 0, mps, low, sdp, true, 0, WORK_OFF, 500_000)?;
        Ok(done)
    }

    fn submit_in(&mut self, slot: usize, ep: &Ep, len: usize) -> Result<(), Error> {
        if slot >= SLOTS || self.busy[slot] || len > SLOT_BUF || len == 0 {
            return Err(Error::BadSlot);
        }
        let mut s = self.slots[slot];
        let buf = SLOTBUF_OFF + SLOT_BUF * slot;
        let ed0 = (ep.addr as u32) | (ep.num as u32) << 7 | if ep.link.low() { ED_LOW } else { 0 } | (ep.mps as u32) << 16;
        self.wr(s.ed, ed0 | ED_SKIP);
        self.start[slot] = self.p(buf);
        let _ = self.queue(&mut s, DP_IN, ep.toggle, len, buf, true);
        self.slots[slot] = s;
        self.wr(s.ed, ed0); // fuori dallo skip
        fence(Ordering::SeqCst);
        self.hw.w32(CMDSTATUS, CS_CLF);
        self.busy[slot] = true;
        Ok(())
    }

    fn poll_in(&mut self, slot: usize, ep: &mut Ep, out: &mut [u8]) -> Result<Option<usize>, Error> {
        if slot >= SLOTS || !self.busy[slot] {
            return Err(Error::BadSlot);
        }
        let s = self.slots[slot];
        // Il TD in attesa è quello che non fa più da coda.
        let td = s.td[s.dummy ^ 1];
        fence(Ordering::SeqCst);
        if self.cc(td) == CC_NOT_ACCESSED {
            self.hw.w32(CMDSTATUS, CS_CLF);
            return Ok(None);
        }
        self.busy[slot] = false;
        let ed = self.rd(s.ed);
        self.wr(s.ed, ed | ED_SKIP);
        let len = ((self.rd(td + 12) + 1).wrapping_sub(self.start[slot])) as usize;
        let r = self.finish(td, self.start[slot], len);
        self.flush(&s);
        let n = r?.min(out.len());
        self.read_buf(SLOTBUF_OFF + SLOT_BUF * slot, &mut out[..n]);
        ep.toggle = !ep.toggle;
        Ok(Some(n))
    }

    fn cancel(&mut self, slot: usize) {
        if slot < SLOTS && self.busy[slot] {
            let s = self.slots[slot];
            let ed = self.rd(s.ed);
            self.wr(s.ed, ed | ED_SKIP);
            self.hw.delay_us(2_000);
            self.flush(&s);
            self.busy[slot] = false;
        }
    }
}
