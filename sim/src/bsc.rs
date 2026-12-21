//! I2C del Raspberry Pi: controller BSC (BCM2835/2837/2711), a polling. I registri passano da
//! `Mmio`, così lo stesso codice gira nel kernel e nei test sull'host. Nessun heap.

use crate::i2c::{I2c, I2cError};

pub trait Mmio {
    fn rd(&mut self, off: usize) -> u32;
    fn wr(&mut self, off: usize, v: u32);
}

const C: usize = 0x00;
const S: usize = 0x04;
const DLEN: usize = 0x08;
const A: usize = 0x0C;
const FIFO: usize = 0x10;
const DIV: usize = 0x14;
const C_I2CEN: u32 = 1 << 15;
const C_ST: u32 = 1 << 7;
const C_CLEAR: u32 = 1 << 4;
const C_READ: u32 = 1 << 0;
const S_CLKT: u32 = 1 << 9;
const S_ERR: u32 = 1 << 8;
const S_RXD: u32 = 1 << 5;
const S_TXD: u32 = 1 << 4;
const S_DONE: u32 = 1 << 1;
const GIRI: u32 = 100_000;

pub struct Bsc<M: Mmio> {
    pub m: M,
}

impl<M: Mmio> Bsc<M> {
    /// `core_hz`: clock del VPU (250 MHz sul Pi 3). Bus a 100 kHz.
    pub fn new(mut m: M, core_hz: u32) -> Self {
        m.wr(DIV, core_hz / 100_000);
        m.wr(C, C_I2CEN | C_CLEAR);
        Bsc { m }
    }

    fn avvia(&mut self, addr: u8, len: usize, read: bool) -> Result<(), I2cError> {
        if len > 0xFFFF || addr > 0x7F {
            return Err(I2cError::Bus);
        }
        self.m.wr(S, S_CLKT | S_ERR | S_DONE);
        self.m.wr(C, C_I2CEN | C_CLEAR);
        self.m.wr(A, addr as u32);
        self.m.wr(DLEN, len as u32);
        self.m.wr(C, C_I2CEN | C_ST | if read { C_READ } else { 0 });
        Ok(())
    }

    fn fine(&mut self, s: u32) -> Result<(), I2cError> {
        self.m.wr(S, S_CLKT | S_ERR | S_DONE);
        if s & S_ERR != 0 {
            Err(I2cError::Nack)
        } else if s & S_CLKT != 0 || s & S_DONE == 0 {
            Err(I2cError::Bus)
        } else {
            Ok(())
        }
    }

    fn scrivi(&mut self, addr: u8, d: &[u8]) -> Result<(), I2cError> {
        self.avvia(addr, d.len(), false)?;
        let mut i = 0;
        let mut s = 0;
        for _ in 0..GIRI {
            s = self.m.rd(S);
            while i < d.len() && s & S_TXD != 0 {
                self.m.wr(FIFO, d[i] as u32);
                i += 1;
                s = self.m.rd(S);
            }
            if s & (S_DONE | S_ERR | S_CLKT) != 0 {
                break;
            }
        }
        self.fine(s)
    }

    fn leggi(&mut self, addr: u8, r: &mut [u8]) -> Result<(), I2cError> {
        self.avvia(addr, r.len(), true)?;
        let mut i = 0;
        let mut s = 0;
        for _ in 0..GIRI {
            s = self.m.rd(S);
            while i < r.len() && s & S_RXD != 0 {
                r[i] = self.m.rd(FIFO) as u8;
                i += 1;
                s = self.m.rd(S);
            }
            if s & (S_ERR | S_CLKT) != 0 || (s & S_DONE != 0 && (i == r.len() || s & S_RXD == 0)) {
                break;
            }
        }
        if i < r.len() && s & S_ERR == 0 {
            s &= !S_DONE; // dati mancanti
        }
        self.fine(s)
    }
}

impl<M: Mmio> I2c for Bsc<M> {
    fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), I2cError> {
        self.scrivi(addr, data)
    }
    /// Scrittura del registro, stop, poi lettura (il BSC non fa lo start ripetuto da solo;
    /// ICM-20948 e Si4735 lo accettano).
    fn write_read(&mut self, addr: u8, w: &[u8], r: &mut [u8]) -> Result<(), I2cError> {
        if !w.is_empty() {
            self.scrivi(addr, w)?;
        }
        self.leggi(addr, r)
    }
}
