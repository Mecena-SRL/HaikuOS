//! La scheda: riconoscimento (SD o eMMC), misura, blocchi.
use haiku_blk::Text;

use crate::host::{Data, Host, Resp};
use crate::{Error, Hw};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Sd,
    Emmc,
}

pub struct Card<H: Hw> {
    pub host: Host<H>,
    pub media: Media,
    pub sectors: u64,
    pub name: Text<40>,
    pub serial: Text<20>,
    /// Fili di dati e MHz scelti.
    pub wires: u8,
    pub mhz: u8,
    /// Indirizzi in settori (SDHC e oltre) o in byte.
    blocks: bool,
    rca: u32,
    /// Scritture vietate dalla scheda stessa.
    frozen: bool,
}

/// Bit d'errore della risposta R1. Senza «comando sconosciuto» e «CRC»: parlano del comando di prima, e a quelli la
/// scheda non risponde.
const R1_ERRORS: u32 = 0xFD39_E008;
/// La scheda è chiusa in scrittura.
pub const LOCKED: Error = Error::Device(0x200);

/// `len` bit dal bit `at` di un registro da 128 bit (R2: il controller toglie gli 8 bassi).
fn bits(r: &[u32; 4], at: usize, len: usize) -> u32 {
    (0..len).fold(0, |v, i| {
        let b = at + i - 8;
        v | (r[b / 32] >> (b % 32) & 1) << i
    })
}

impl<H: Hw> Card<H> {
    /// Accende e identifica la scheda nel posto.
    pub fn open(host: Host<H>) -> Result<Card<H>, (Host<H>, Error)> {
        let mut c = Card { host, media: Media::Sd, sectors: 0, name: Text::empty(), serial: Text::empty(), wires: 1, mhz: 0, blocks: false, rca: 0, frozen: false };
        match c.wake() {
            Ok(()) => Ok(c),
            Err(e) => {
                c.host.stop();
                Err((c.host, e))
            }
        }
    }

    fn cmd(&mut self, i: u8, arg: u32, r: Resp, d: Data) -> Result<[u32; 4], Error> {
        let v = self.host.command(i, arg, r, d)?;
        if matches!(r, Resp::R1 | Resp::R1b) && v[0] & R1_ERRORS != 0 {
            return Err(Error::Device((v[0] >> 16) as u16));
        }
        Ok(v)
    }

    /// Comando «d'applicazione» delle SD: preceduto dal 55.
    fn acmd(&mut self, i: u8, arg: u32, r: Resp, d: Data) -> Result<[u32; 4], Error> {
        self.cmd(55, self.rca, Resp::R1, Data::None)?;
        self.cmd(i, arg, r, d)
    }

    /// Dall'alimentazione alla scheda pronta. Anche dopo un azzeramento del controller.
    fn wake(&mut self) -> Result<(), Error> {
        (self.rca, self.wires) = (0, 1);
        self.host.power()?;
        self.host.bus(1, false);
        self.host.clock(400_000)?;
        self.cmd(0, 0, Resp::None, Data::None)?;
        self.host.pause(2_000);
        // Le SD dalla 2.0 ripetono il motivo; le altre tacciono, e il controller va liberato.
        let v2 = matches!(self.host.command(8, 0x1AA, Resp::R1, Data::None), Ok(r) if r[0] & 0xFFF == 0x1AA);
        let ocr = match self.sd_ocr(v2) {
            Ok(o) => {
                self.media = Media::Sd;
                o
            }
            Err(Error::Timeout) => {
                self.media = Media::Emmc;
                self.cmd(0, 0, Resp::None, Data::None)?;
                self.host.pause(2_000);
                self.ocr(|c| c.cmd(1, 0x40FF_8000, Resp::R3, Data::None))?
            }
            Err(e) => return Err(e),
        };
        self.blocks = ocr & 1 << 30 != 0;
        let cid = self.cmd(2, 0, Resp::R2, Data::None)?;
        let sd = self.media == Media::Sd;
        self.rca = if sd {
            // Risposta R6: l'indirizzo sta dove la R1 ha gli errori.
            self.host.command(3, 0, Resp::R1, Data::None).map(|r| r[0] & 0xFFFF_0000)?
        } else {
            self.cmd(3, 1 << 16, Resp::R1, Data::None).map(|_| 1 << 16)?
        };
        let csd = self.cmd(9, self.rca, Resp::R2, Data::None)?;
        self.identify(&cid, &csd)?;
        self.cmd(7, self.rca, Resp::R1b, Data::None)?;
        self.host.clock(if sd { 25_000_000 } else { 26_000_000 })?;
        self.mhz = if sd { 25 } else { 26 };
        if !self.blocks {
            self.cmd(16, 512, Resp::R1, Data::None)?;
        }
        if sd { self.tune_sd() } else { self.tune_emmc() }
    }

    fn sd_ocr(&mut self, v2: bool) -> Result<u32, Error> {
        self.ocr(|c| c.acmd(41, (v2 as u32) << 30 | 0xFF_8000, Resp::R3, Data::None))
    }

    /// Ripete finché la scheda dice di essere accesa.
    fn ocr(&mut self, ask: impl Fn(&mut Self) -> Result<[u32; 4], Error>) -> Result<u32, Error> {
        let end = self.host.hw.now_us() + 1_500_000;
        loop {
            let r = ask(self)?[0];
            if r >> 31 != 0 {
                return Ok(r);
            }
            if self.host.hw.now_us() > end {
                return Err(Error::Controller);
            }
            self.host.pause(10_000);
        }
    }

    fn identify(&mut self, cid: &[u32; 4], csd: &[u32; 4]) -> Result<(), Error> {
        let sd = self.media == Media::Sd;
        let mut name = [0u8; 6];
        let n = if sd { 5 } else { 6 };
        for (i, b) in name[..n].iter_mut().enumerate() {
            *b = bits(cid, 96 - 8 * i, 8) as u8;
        }
        self.name = Text::from_ascii(&name[..n]);
        let psn = bits(cid, if sd { 24 } else { 16 }, 32);
        let hex: [u8; 8] = core::array::from_fn(|i| b"0123456789abcdef"[(psn >> (28 - 4 * i) & 15) as usize]);
        self.serial = Text::from_ascii(&hex);
        self.sectors = match (sd, bits(csd, 126, 2)) {
            (true, 1) => (bits(csd, 48, 22) as u64 + 1) << 10,
            // SDUC, oltre 2 TB: altri comandi.
            (true, 2..) => return Err(Error::Controller),
            _ => (bits(csd, 62, 12) as u64 + 1) << (bits(csd, 47, 3) + 2 + bits(csd, 80, 4)) >> 9,
        };
        self.frozen = bits(csd, 12, 2) != 0;
        Ok(())
    }

    fn tune_sd(&mut self) -> Result<(), Error> {
        let mut scr = [0u8; 8];
        self.acmd(51, 0, Resp::R1, Data::Small(&mut scr))?;
        if scr[1] & 4 != 0 {
            self.acmd(6, 2, Resp::R1, Data::None)?;
            self.wires = 4;
            self.host.bus(4, false);
        }
        // Dalla 1.10 si può chiedere il modo veloce: prima si guarda, poi si cambia.
        if scr[0] & 15 >= 1 && self.host.fast() {
            let mut s = [0u8; 64];
            self.cmd(6, 0x00FF_FFF1, Resp::R1, Data::Small(&mut s))?;
            if s[13] & 2 != 0 {
                self.cmd(6, 0x80FF_FFF1, Resp::R1, Data::Small(&mut s))?;
                if s[16] & 15 == 1 {
                    self.host.bus(self.wires, true);
                    self.host.clock(50_000_000)?;
                    self.mhz = 50;
                }
            }
        }
        Ok(())
    }

    fn tune_emmc(&mut self) -> Result<(), Error> {
        let mut x = [0u8; 512];
        self.cmd(8, 0, Resp::R1, Data::Small(&mut x))?;
        let n = u32::from_le_bytes([x[212], x[213], x[214], x[215]]);
        if self.blocks {
            self.sectors = n as u64;
        }
        if x[196] & 2 != 0 && self.host.fast() {
            self.switch(185, 1)?;
            self.host.bus(1, true);
            self.host.clock(52_000_000)?;
            self.mhz = 52;
        }
        let (wires, v) = if self.host.eight_wires() { (8, 2) } else { (4, 1) };
        self.switch(183, v)?;
        self.host.bus(wires, self.mhz == 52);
        self.wires = wires;
        // Il contatore dei fili si prova rileggendo: se non torna uguale, un filo solo.
        let mut y = [0u8; 512];
        if self.cmd(8, 0, Resp::R1, Data::Small(&mut y)).is_err() || y[212..216] != x[212..216] {
            self.host.bus(1, self.mhz == 52);
            self.switch(183, 0)?;
            self.wires = 1;
        }
        Ok(())
    }

    /// Scrive un byte dell'EXT_CSD.
    fn switch(&mut self, at: u32, v: u32) -> Result<(), Error> {
        self.cmd(6, 3 << 24 | at << 16 | v << 8, Resp::R1b, Data::None)?;
        self.settled()
    }

    /// Aspetta che la scheda abbia finito di programmare.
    pub fn settled(&mut self) -> Result<(), Error> {
        let end = self.host.hw.now_us() + 5_000_000;
        loop {
            let s = self.cmd(13, self.rca, Resp::R1, Data::None)?[0];
            // SWITCH_ERROR: il cambio chiesto non è valido.
            if s & 1 << 7 != 0 {
                return Err(Error::Device(0x80));
            }
            if s & 1 << 8 != 0 && s >> 9 & 15 != 7 {
                return Ok(());
            }
            if self.host.hw.now_us() > end {
                return Err(Error::Timeout);
            }
        }
    }

    pub fn read_only(&self) -> bool {
        self.frozen || self.host.locked()
    }

    /// `len` byte (multiplo di 512, al massimo [`crate::MAX_REQ`]) dal settore `lba`.
    ///
    /// # Safety
    /// `buf` è memoria valida di chi chiama all'indirizzo fisico `phys`, sua finché [`Card::in_flight`] è vero.
    pub unsafe fn transfer(&mut self, lba: u64, buf: *mut u8, phys: u32, len: u32, write: bool) -> Result<(), Error> {
        if len == 0 || len % 512 != 0 || len > crate::MAX_REQ {
            return Err(Error::Misaligned);
        }
        let n = (len / 512) as u64;
        if lba.checked_add(n).is_none_or(|e| e > self.sectors) {
            return Err(Error::OutOfRange);
        }
        if write && self.read_only() {
            return Err(LOCKED);
        }
        let at = if self.blocks { lba } else { lba * 512 };
        let i = if write { 24 } else { 17 } + (n > 1) as u8;
        // L'ADMA2 vuole memoria allineata a 4.
        let d = if self.host.adma() && phys % 4 == 0 { Data::Dma { phys, len, write } } else { Data::Pio { buf, len, write } };
        self.cmd(i, at as u32, Resp::R1, d)?;
        if write { self.settled() } else { Ok(()) }
    }

    pub fn in_flight(&self) -> bool {
        self.host.flying
    }

    /// Azzera controller e scheda. `false`: non è più lei, o non risponde.
    pub fn restart(&mut self) -> bool {
        let (sectors, serial) = (self.sectors, self.serial);
        self.host.stop() && self.host.present() && self.wake().is_ok() && (sectors, serial) == (self.sectors, self.serial)
    }

    pub fn stop(&mut self) -> bool {
        self.host.stop()
    }
}
