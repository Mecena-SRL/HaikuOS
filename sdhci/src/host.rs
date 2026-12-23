//! Il controller: orologio, comandi, trasferimenti.
use crate::{Error, Hw, ENTRIES};

pub(crate) mod reg {
    pub const BLOCK: usize = 0x04;
    pub const ARG: usize = 0x08;
    pub const CMD: usize = 0x0C;
    pub const RESP: usize = 0x10;
    pub const PORT: usize = 0x20;
    pub const PRESENT: usize = 0x24;
    pub const CTRL: usize = 0x28;
    pub const POWER: usize = 0x29;
    pub const CLOCK: usize = 0x2C;
    pub const TIMEOUT: usize = 0x2E;
    pub const RESET: usize = 0x2F;
    pub const INT: usize = 0x30;
    pub const INT_ON: usize = 0x34;
    pub const SIGNAL: usize = 0x38;
    pub const CAPS: usize = 0x40;
    pub const ADMA: usize = 0x58;
    pub const VERSION: usize = 0xFE;
}
use reg::*;

const RESET_ALL: u8 = 1;
const RESET_LINES: u8 = 6;

const CMD_DONE: u32 = 1;
const DATA_DONE: u32 = 2;
const WRITE_READY: u32 = 1 << 4;
const READ_READY: u32 = 1 << 5;
const FAIL: u32 = 1 << 15;
const FAILS: u32 = 0xFFFF << 16;
const CMD_TIMEOUT: u32 = 1 << 16;

/// Risposta attesa: bit di tipo e controlli del registro del comando.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Resp {
    None = 0,
    /// 136 bit, con CRC.
    R2 = 1 | 8,
    /// 48 bit senza CRC né numero (OCR).
    R3 = 2,
    R1 = 2 | 8 | 16,
    R1b = 3 | 8 | 16,
}

/// Dati di un comando.
pub(crate) enum Data<'a> {
    None,
    /// Pochi byte in un blocco solo, a mano dalla porta: registri della scheda.
    Small(&'a mut [u8]),
    /// Blocchi da 512 byte in memoria fisica contigua: in scrittura o lettura.
    Dma { phys: u32, len: u32, write: bool },
    /// Come `Dma`, un blocco alla volta dalla porta: controller senza ADMA2.
    Pio { buf: *mut u8, len: u32, write: bool },
}

pub struct Host<H: Hw> {
    pub hw: H,
    caps: [u32; 2],
    v3: bool,
    /// Un comando coi dati non è finito: la memoria può essere ancora scritta.
    pub(crate) flying: bool,
}

const BUSY_US: u64 = 1_000_000;
/// Le schede possono tenere occupata la linea a lungo mentre cancellano.
const DATA_US: u64 = 5_000_000;

impl<H: Hw> Host<H> {
    /// Azzera il controller. `None` se i registri non rispondono.
    pub fn new(hw: H) -> Option<Host<H>> {
        let mut h = Host { hw, caps: [0; 2], v3: false, flying: false };
        if h.hw.r32(PRESENT) == !0 || !h.reset(RESET_ALL) {
            return None;
        }
        h.caps = [h.hw.r32(CAPS), h.hw.r32(CAPS + 4)];
        h.v3 = h.hw.r16(VERSION) & 0xFF >= 2;
        Some(h)
    }

    pub(crate) fn wait(&mut self, us: u64, ok: impl Fn(&H) -> bool) -> bool {
        let end = self.hw.now_us() + us;
        loop {
            if ok(&self.hw) {
                return true;
            }
            if self.hw.now_us() > end {
                return false;
            }
            core::hint::spin_loop();
        }
    }

    pub(crate) fn pause(&mut self, us: u64) {
        self.wait(us, |_| false);
    }

    fn reset(&mut self, what: u8) -> bool {
        self.hw.w8(RESET, what);
        self.wait(100_000, |h| h.r8(RESET) & what == 0)
    }

    /// Ferma tutto: nessun trasferimento resta in volo.
    pub(crate) fn stop(&mut self) -> bool {
        let ok = self.reset(RESET_ALL);
        self.flying &= !ok;
        ok
    }

    /// C'è una scheda (o una memoria saldata) in questo posto?
    pub fn present(&mut self) -> bool {
        // Tipo del posto 1: saldata, senza contatto. Altrimenti il contatto va lasciato fermare.
        self.soldered() || (self.wait(BUSY_US, |h| h.r32(PRESENT) & 1 << 17 != 0) && self.hw.r32(PRESENT) & 1 << 16 != 0)
    }

    pub(crate) fn soldered(&self) -> bool {
        self.caps[0] >> 30 == 1
    }

    /// La linguetta della scheda SD vieta di scrivere.
    pub(crate) fn locked(&self) -> bool {
        !self.soldered() && self.hw.r32(PRESENT) & 1 << 19 == 0
    }

    pub(crate) fn eight_wires(&self) -> bool {
        self.caps[0] & 1 << 18 != 0
    }

    pub(crate) fn fast(&self) -> bool {
        self.caps[0] & 1 << 21 != 0
    }

    pub(crate) fn adma(&self) -> bool {
        self.caps[0] & 1 << 19 != 0
    }

    /// Alimenta la scheda a 3,3 V (o 3,0) e accende stati ed errori, senza interrupt.
    pub(crate) fn power(&mut self) -> Result<(), Error> {
        let v = match self.caps[0] >> 24 & 3 {
            0 => return Err(Error::Controller),
            v if v & 1 != 0 => 7 << 1,
            _ => 6 << 1,
        };
        self.hw.w8(POWER, v);
        self.hw.w8(POWER, v | 1);
        self.hw.w32(INT_ON, 0x00FF_0000 | CMD_DONE | DATA_DONE | WRITE_READY | READ_READY | 1 << 24 | 1 << 25);
        self.hw.w32(SIGNAL, 0);
        self.hw.w8(TIMEOUT, 0xE);
        self.hw.w8(CTRL, if self.adma() { 2 << 3 } else { 0 });
        self.pause(10_000);
        Ok(())
    }

    /// Orologio della scheda, il più vicino sotto `hz`.
    pub(crate) fn clock(&mut self, hz: u32) -> Result<(), Error> {
        let base = (self.caps[0] >> 8 & if self.v3 { 0xFF } else { 0x3F }) * 1_000_000;
        if base == 0 {
            return Err(Error::Controller);
        }
        self.hw.w16(CLOCK, 0);
        // Frequenza = base / 2N; N = 0: la base.
        let mut n = if hz >= base { 0 } else { base.div_ceil(2 * hz) };
        n = if self.v3 { n.min(1023) } else { n.checked_next_power_of_two().filter(|_| n > 0).unwrap_or(0).min(128) };
        let v = (n as u16 & 0xFF) << 8 | (n as u16 >> 8) << 6 | 1;
        self.hw.w16(CLOCK, v);
        if !self.wait(150_000, |h| h.r16(CLOCK) & 2 != 0) {
            return Err(Error::Controller);
        }
        self.hw.w16(CLOCK, v | 4);
        self.pause(1_000);
        Ok(())
    }

    /// Fili di dati (1, 4 o 8) e fronte veloce.
    pub(crate) fn bus(&mut self, wires: u8, fast: bool) {
        let c = self.hw.r8(CTRL) & !(2 | 4 | 0x20);
        self.hw.w8(CTRL, c | match wires { 8 => 0x20, 4 => 2, _ => 0 } | (fast as u8) << 2);
    }

    /// Un comando, coi suoi dati. Ritorna la risposta (per R2 le quattro parole, dalla bassa).
    pub(crate) fn command(&mut self, index: u8, arg: u32, resp: Resp, data: Data) -> Result<[u32; 4], Error> {
        let uses_data = !matches!(data, Data::None) || resp == Resp::R1b;
        let inhibit = 1 | (uses_data as u32) << 1;
        if !self.wait(BUSY_US, |h| h.r32(PRESENT) & inhibit == 0) {
            return Err(Error::Timeout);
        }
        let pending = self.hw.r32(INT);
        self.hw.w32(INT, pending);
        let (mut mode, mut flag) = (0u32, 0u32);
        match &data {
            Data::None => {}
            Data::Small(b) => {
                self.hw.w32(BLOCK, b.len() as u32 | 1 << 16);
                (mode, flag) = (1 << 4, 1 << 5);
            }
            Data::Dma { len, write, .. } | Data::Pio { len, write, .. } => {
                let n = len / 512;
                self.hw.w32(BLOCK, 512 | n << 16);
                // Blocchi contati; se sono più d'uno, CMD12 da solo alla fine.
                mode = 1 << 1 | if n > 1 { 1 << 5 | 1 << 2 } else { 0 } | (!*write as u32) << 4;
                flag = 1 << 5;
            }
        }
        if let Data::Dma { phys, len, .. } = data {
            self.describe(phys, len)?;
            mode |= 1;
            self.flying = true;
        }
        self.hw.w32(ARG, arg);
        self.hw.w32(CMD, mode | ((index as u32) << 8 | resp as u32 | flag) << 16);
        if !self.wait(BUSY_US, |h| h.r32(INT) & (CMD_DONE | FAIL) != 0) {
            return Err(Error::Timeout);
        }
        self.failed()?;
        self.hw.w32(INT, CMD_DONE);
        let r = core::array::from_fn(|i| self.hw.r32(RESP + 4 * i));
        match data {
            Data::None if resp != Resp::R1b => return Ok(r),
            Data::None | Data::Dma { .. } => {}
            Data::Small(b) => {
                self.ready(READ_READY)?;
                for c in b.chunks_mut(4) {
                    let w = self.hw.r32(PORT).to_le_bytes();
                    c.copy_from_slice(&w[..c.len()]);
                }
            }
            Data::Pio { buf, len, write } => {
                for o in (0..len as usize).step_by(4) {
                    if o % 512 == 0 {
                        self.ready(if write { WRITE_READY } else { READ_READY })?;
                    }
                    // SAFETY: chi chiama dà `len` byte suoi, multiplo di 512, fino alla fine del comando.
                    unsafe {
                        let p = buf.add(o) as *mut u32;
                        if write {
                            let v = p.read_unaligned();
                            self.hw.w32(PORT, v);
                        } else {
                            p.write_unaligned(self.hw.r32(PORT));
                        }
                    }
                }
            }
        }
        if !self.wait(DATA_US, |h| h.r32(INT) & (DATA_DONE | FAIL) != 0) {
            return Err(Error::Timeout);
        }
        self.failed()?;
        self.hw.w32(INT, DATA_DONE);
        self.flying = false;
        Ok(r)
    }

    fn ready(&mut self, bit: u32) -> Result<(), Error> {
        if !self.wait(DATA_US, |h| h.r32(INT) & (bit | FAIL) != 0) {
            return Err(Error::Timeout);
        }
        self.failed()?;
        self.hw.w32(INT, bit);
        Ok(())
    }

    /// Dopo un errore le linee si azzerano, e con loro il trasferimento.
    fn failed(&mut self) -> Result<(), Error> {
        let s = self.hw.r32(INT);
        if s & FAIL == 0 {
            return Ok(());
        }
        self.hw.w32(INT, s);
        if self.reset(RESET_LINES) {
            self.flying = false;
        }
        Err(if s & FAILS == CMD_TIMEOUT { Error::Timeout } else { Error::Device((s >> 16) as u16) })
    }

    /// La memoria del trasferimento in voci da 32 KB: qualche controller sbaglia quelle da 64 (lunghezza 0).
    fn describe(&mut self, phys: u32, len: u32) -> Result<(), Error> {
        const STEP: u32 = 32 << 10;
        let n = len.div_ceil(STEP);
        if phys % 4 != 0 || len == 0 || n as usize > ENTRIES {
            return Err(Error::Misaligned);
        }
        for i in 0..n {
            let l = (len - i * STEP).min(STEP);
            // Valida, trasferimento; l'ultima chiude la tabella.
            self.hw.entry(i as usize, [l << 16 | 0x21 | ((i + 1 == n) as u32) << 1, phys + i * STEP]);
        }
        let t = self.hw.table();
        self.hw.w32(ADMA, t);
        self.hw.w32(ADMA + 4, 0);
        Ok(())
    }
}
