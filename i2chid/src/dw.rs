//! Controller I2C Synopsys DesignWare in modo master, in polling: quello dei portatili Intel (dentro
//! il blocco LPSS) e AMD. Un trasferimento alla volta: scrittura, lettura, o scrittura e lettura con
//! una ripartenza in mezzo. Se sta nelle code del controller parte e si raccoglie dopo, senza aspettare.
//!
//! Fatti (registri, tempi) da `include/linux/designware_i2c.h` e `drivers/i2c/busses/i2c-designware-*`
//! di Linux 7.4; codice nostro.

use alloc::vec::Vec;
use haiku_nicdrv::cage::{reg, Acc, Policy, Reg};
use haiku_nicdrv::Hw;

const CON: u32 = 0x00;
const TAR: u32 = 0x04;
const DATA: u32 = 0x10;
const SS_HCNT: u32 = 0x14;
const FS_HCNT: u32 = 0x1C;
const MASK: u32 = 0x30;
const RAW: u32 = 0x34;
const RX_TL: u32 = 0x38;
const TX_TL: u32 = 0x3C;
const CLR_INTR: u32 = 0x40;
const CLR_ABRT: u32 = 0x54;
const CLR_STOP: u32 = 0x60;
const ENABLE: u32 = 0x6C;
const STATUS: u32 = 0x70;
const TXFLR: u32 = 0x74;
const RXFLR: u32 = 0x78;
const HOLD: u32 = 0x7C;
const ABRT_SRC: u32 = 0x80;
const ENABLED: u32 = 0x9C;
const PARAM: u32 = 0xF4;
const VERSION: u32 = 0xF8;
const TYPE: u32 = 0xFC;
/// Registri privati del blocco LPSS di Intel.
const RESETS: u32 = 0x204;
const REMAP: u32 = 0x240;
const CAPS: u32 = 0x2FC;

/// "DW" e 0x0140: c'è un DesignWare I2C.
const ID: u32 = 0x4457_0140;

const READ: u32 = 1 << 8;
const STOP: u32 = 1 << 9;
const RESTART: u32 = 1 << 10;

const REGS: &[Reg] = &[
    // Master, velocità, 10 bit, ripartenza, slave spento.
    reg(CON, 4, Acc::Bits(0x77)),
    reg(TAR, 4, Acc::Bits(0x13FF)),
    reg(DATA, 4, Acc::Bits(0x7FF)),
    reg(SS_HCNT, 16, Acc::Rw),
    reg(MASK, 4, Acc::Values(&[0])),
    reg(RX_TL, 8, Acc::Bits(0xFF)),
    reg(ENABLE, 4, Acc::Bits(3)),
    reg(HOLD, 4, Acc::Rw),
    // Il resto, comprese le letture che azzerano gli eventi. I registri del DMA (0x88-0x90) no.
    reg(RAW, 4, Acc::Ro),
    reg(CLR_INTR, 0x2C, Acc::Ro),
    reg(STATUS, 12, Acc::Ro),
    reg(ABRT_SRC, 4, Acc::Ro),
    reg(ENABLED, 4, Acc::Ro),
    reg(PARAM, 12, Acc::Ro),
    reg(RESETS, 4, Acc::Values(&[0, 7])),
    // Indirizzo della propria BAR.
    reg(REMAP, 8, Acc::Rw),
    reg(CAPS, 4, Acc::Ro),
];

/// Tutto quello che il driver può toccare.
pub const POLICY: Policy = Policy { name: "i2c-designware", regs: REGS, max_faults: 0 };

/// Orologio e tempi del bus. I tempi in nanosecondi; `counts` sono quelli del firmware (`FMCN`,
/// `SSCN`: conteggio alto, basso e tenuta del dato), che vincono sul calcolo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub khz: u32,
    pub hold_ns: u32,
    pub sda_fall: u32,
    pub scl_fall: u32,
    pub hz: u32,
    pub counts: Option<(u16, u16, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nessuno risponde all'indirizzo, o rifiuta un byte.
    Nack,
    /// Un altro master ha preso il bus, o il controller si è fermato per altro.
    Lost,
    Timeout,
}

/// Fuori dal reset il blocco LPSS (`bar` = indirizzo fisico dei registri). Falso se non è un I2C.
pub fn lpss(hw: &mut impl Hw, bar: u64) -> bool {
    if hw.r32(CAPS) >> 4 & 0xF != 0 {
        return false;
    }
    hw.w32(RESETS, 0);
    hw.w32(RESETS, 7);
    hw.w32(REMAP, bar as u32);
    hw.w32(REMAP + 4, (bar >> 32) as u32);
    true
}

struct Xfer {
    out: Vec<u8>,
    want: usize,
    /// Byte già chiesti (scritti o da leggere) e letti.
    sent: usize,
    got: Vec<u8>,
    until: u64,
}

pub struct Dw {
    con: u32,
    counts: (u32, u32),
    hold: Option<u32>,
    tx: usize,
    rx: usize,
    x: Option<Xfer>,
    /// Esito di un trasferimento finito dentro `begin`.
    done: Option<Result<Vec<u8>, Error>>,
    /// Durata di un byte in µs, arrotondata in su.
    byte: u64,
}

impl Dw {
    /// Riconosce il controller e ne prepara i tempi.
    pub fn new(hw: &mut impl Hw, c: &Clock) -> Result<Dw, &'static str> {
        if hw.r32(TYPE) != ID {
            return Err("non è un controller DesignWare");
        }
        let fast = c.hz > 100_000;
        // Alto e basso minimi della specifica I2C, più il fronte di discesa.
        let (high, low) = match c.hz {
            ..=100_000 => (4000, 4700),
            100_001..=999_999 => (600, 1300),
            _ => (260, 500),
        };
        let near = |ns: u32| ((c.khz as u64 * ns as u64 + 500_000) / 1_000_000) as u32;
        let or = |v: u32| if v == 0 { 300 } else { v };
        let counts = match c.counts {
            Some((h, l, _)) => (h as u32, l as u32),
            None if c.khz == 0 => return Err("orologio del controller sconosciuto"),
            None => (near(high + or(c.sda_fall)).saturating_sub(3), near(low + or(c.scl_fall)).saturating_sub(1)),
        };
        if counts.0 < 6 || counts.1 < 8 || counts.0.max(counts.1) > 0xFFFF {
            return Err("tempi del bus fuori misura");
        }
        // Tenuta del dato: dalla versione 1.11; in ricezione almeno 1, contro dispositivi troppo svelti.
        let hold = (hw.r32(VERSION) >= 0x3131_312A).then(|| {
            let v = match c.counts {
                Some((_, _, h)) if h != 0 => h,
                _ if c.hold_ns != 0 && c.khz != 0 => near(c.hold_ns),
                _ => hw.r32(HOLD),
            };
            if v & 0xFF_0000 == 0 { v | 0x1_0000 } else { v }
        });
        let p = hw.r32(PARAM);
        let deep = |v: u32| if v < 2 { 8 } else { v as usize };
        Ok(Dw {
            // Master, slave spento, ripartenze; velocità 1 = normale, 2 = veloce.
            con: 0x61 | if fast { 2 << 1 } else { 1 << 1 },
            counts,
            hold,
            tx: deep((p >> 16 & 0xFF) + 1),
            rx: deep((p >> 8 & 0xFF) + 1),
            x: None,
            done: None,
            byte: 9_000_000u64.div_ceil(c.hz.clamp(50_000, 1_000_000) as u64),
        })
    }

    pub fn busy(&self) -> bool {
        self.x.is_some() || self.done.is_some()
    }

    /// Ferma quello che c'è in corso. Un trasferimento a metà va interrotto prima di spegnere.
    pub fn off(&mut self, hw: &mut impl Hw) {
        (self.x, self.done) = (None, None);
        if hw.r32(RAW) & 1 << 13 != 0 || hw.r32(STATUS) & 1 << 7 != 0 {
            hw.w32(ENABLE, 1);
            hw.w32(ENABLE, 3);
            wait(hw, 1_000, |hw| hw.r32(ENABLE) & 2 == 0);
        }
        hw.w32(ENABLE, 0);
        wait(hw, 1_000, |hw| hw.r32(ENABLED) & 1 == 0);
    }

    /// Comincia: scrive `out`, poi legge `want` byte. Il risultato lo dà [`Self::step`].
    pub fn begin(&mut self, hw: &mut impl Hw, addr: u16, out: &[u8], want: usize) {
        self.off(hw);
        hw.w32(CON, self.con);
        let at = if self.con & 2 << 1 != 0 { FS_HCNT } else { SS_HCNT };
        hw.w32(at, self.counts.0);
        hw.w32(at + 4, self.counts.1);
        if let Some(h) = self.hold {
            hw.w32(HOLD, h);
        }
        hw.w32(TX_TL, 0);
        hw.w32(RX_TL, 0);
        hw.w32(TAR, addr as u32 & 0x3FF);
        hw.w32(MASK, 0);
        hw.w32(ENABLE, 1);
        hw.r32(ENABLED);
        hw.r32(CLR_INTR);
        let n = (out.len() + want) as u64 + 2;
        // Il dispositivo può allungare l'orologio: margine largo.
        let until = hw.now_us() + 25_000 + 4 * n * self.byte;
        self.x = Some(Xfer { out: out.to_vec(), want, sent: 0, got: Vec::with_capacity(want), until });
        self.feed(hw);
        // Più lungo delle code: si resta qui finché tutto è almeno chiesto, perché con la coda vuota
        // certi controller chiudono il trasferimento da soli.
        if self.x.as_ref().is_some_and(|x| x.sent < x.out.len() + x.want) {
            self.done = self.step(hw);
        }
    }

    /// Riempie la coda dei comandi, senza chiedere più byte di quanti ne tenga quella dei dati.
    fn feed(&mut self, hw: &mut impl Hw) {
        let Some(x) = &mut self.x else { return };
        let all = x.out.len() + x.want;
        let mut room = self.tx.saturating_sub(hw.r32(TXFLR) as usize);
        while x.sent < all && room > 0 {
            let reads = x.sent.saturating_sub(x.out.len());
            let mut c = match x.out.get(x.sent) {
                Some(&b) => b as u32,
                None if reads - x.got.len() >= self.rx => break,
                None => READ,
            };
            if x.sent == x.out.len() && x.sent > 0 {
                c |= RESTART;
            }
            x.sent += 1;
            if x.sent == all {
                c |= STOP;
            }
            hw.w32(DATA, c);
            room -= 1;
        }
    }

    /// Un giro: `None` se non è ancora finito.
    pub fn step(&mut self, hw: &mut impl Hw) -> Option<Result<Vec<u8>, Error>> {
        if self.done.is_some() {
            return self.done.take();
        }
        loop {
            self.x.as_ref()?;
            let raw = hw.r32(RAW);
            if raw & 1 << 6 != 0 {
                // Il motivo si perde leggendo l'azzeramento: prima quello.
                let why = hw.r32(ABRT_SRC);
                hw.r32(CLR_ABRT);
                self.off(hw);
                // Indirizzo (0-2), dato (3) o chiamata generale (4) senza risposta.
                return Some(Err(if why & 0x1F != 0 { Error::Nack } else { Error::Lost }));
            }
            let n = hw.r32(RXFLR);
            let x = self.x.as_mut()?;
            for _ in 0..(n as usize).min(x.want - x.got.len()) {
                x.got.push(hw.r32(DATA) as u8);
            }
            let all = x.out.len() + x.want;
            if x.sent == all && x.got.len() == x.want && raw & 1 << 9 != 0 {
                hw.r32(CLR_STOP);
                let got = core::mem::take(&mut x.got);
                self.x = None;
                hw.w32(ENABLE, 0);
                return Some(Ok(got));
            }
            if hw.now_us() > x.until {
                self.off(hw);
                return Some(Err(Error::Timeout));
            }
            if x.sent == all {
                return None;
            }
            self.feed(hw);
        }
    }
}

fn wait<H: Hw>(hw: &mut H, us: u64, mut ok: impl FnMut(&mut H) -> bool) {
    let end = hw.now_us() + us;
    while !ok(hw) && hw.now_us() < end {}
}
