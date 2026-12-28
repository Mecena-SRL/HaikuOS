//! La memoria di salvataggio della cartuccia: SRAM, Flash (64 e 128 KB) o EEPROM. Il tipo lo dice una scritta
//! che le librerie di Nintendo lasciano nel gioco.
use alloc::vec;
use alloc::vec::Vec;

#[derive(PartialEq)]
enum Kind { Sram, Flash, Eeprom }

pub struct Save {
    kind: Kind,
    data: Vec<u8>,
    dirty: bool,
    /// Flash: passo del comando (0..=2), comando in corso, banco.
    step: u8,
    cmd: u8,
    bank: usize,
    /// EEPROM: bit d'indirizzo (6 o 14), bit ricevuti, bit da dare.
    width: u32,
    bits: Vec<u8>,
    out: Vec<u8>,
}

impl Save {
    pub fn detect(rom: &[u8]) -> Save {
        let has = |s: &[u8]| rom.windows(s.len()).step_by(4).any(|w| w == s);
        let (kind, size) = if has(b"EEPROM_V") { (Kind::Eeprom, 0x2000) }
            else if has(b"FLASH1M_V") { (Kind::Flash, 0x2_0000) }
            else if has(b"FLASH_V") || has(b"FLASH512_V") { (Kind::Flash, 0x1_0000) }
            else { (Kind::Sram, 0x8000) };
        Save { kind, data: vec![0xff; size], dirty: false, step: 0, cmd: 0, bank: 0, width: 14, bits: Vec::new(), out: Vec::new() }
    }

    pub fn changed(&mut self) -> Option<&[u8]> {
        core::mem::take(&mut self.dirty).then_some(&self.data[..])
    }
    pub fn restore(&mut self, d: &[u8]) {
        let n = d.len().min(self.data.len());
        self.data[..n].copy_from_slice(&d[..n]);
    }

    pub fn read(&self, a: u32) -> u8 {
        let a = a as usize & 0xffff;
        match self.kind {
            Kind::Sram => self.data[a & 0x7fff],
            // Identificativo: Sanyo 128 KB, Panasonic 64 KB.
            Kind::Flash if self.cmd == 0x90 && a < 2 => if self.data.len() > 0x1_0000 { [0x62, 0x13][a] } else { [0x32, 0x1b][a] },
            Kind::Flash => self.data[self.bank + a],
            Kind::Eeprom => 0xff,
        }
    }

    pub fn write(&mut self, a: u32, v: u8) {
        let a = a as usize & 0xffff;
        match self.kind {
            Kind::Sram => { self.data[a & 0x7fff] = v; self.dirty = true; }
            Kind::Flash => self.flash(a, v),
            Kind::Eeprom => {}
        }
    }

    fn flash(&mut self, a: usize, v: u8) {
        match self.cmd {
            0xa0 => { self.data[self.bank + a] = v; self.cmd = 0; self.dirty = true; return; }
            0xb0 if a == 0 => { self.bank = (v as usize & 1) * 0x1_0000 % self.data.len(); self.cmd = 0; return; }
            _ => {}
        }
        match self.step {
            0 if a == 0x5555 && v == 0xaa => self.step = 1,
            1 if a == 0x2aaa && v == 0x55 => self.step = 2,
            2 => {
                self.step = 0;
                if self.cmd == 0x80 && v == 0x30 {
                    let at = self.bank + (a & 0xf000);
                    self.data[at..at + 0x1000].fill(0xff);
                    self.dirty = true;
                    self.cmd = 0;
                } else if a == 0x5555 {
                    if self.cmd == 0x80 && v == 0x10 { self.data.fill(0xff); self.dirty = true; self.cmd = 0; }
                    else { self.cmd = if v == 0xf0 { 0 } else { v }; }
                }
            }
            _ => { self.step = 0; if v == 0xf0 { self.cmd = 0; } }
        }
    }

    pub fn is_eeprom(&self) -> bool { self.kind == Kind::Eeprom }
    /// Quanti bit manda il DMA dicono quant'è grande la EEPROM.
    pub fn eeprom_width(&mut self, n: u32) {
        match n { 9 | 73 => self.width = 6, 17 | 81 => self.width = 14, _ => {} }
    }

    pub fn eeprom_write(&mut self, v: u16) {
        self.bits.push(v as u8 & 1);
        let w = self.width as usize;
        if self.bits.len() < 2 { return; }
        let leggi = self.bits[1] == 1;
        let lungo = 2 + w + if leggi { 1 } else { 65 };
        if self.bits.len() < lungo { return; }
        if self.bits[0] == 1 {
            let at = self.bits[2..2 + w].iter().fold(0usize, |x, &b| x << 1 | b as usize) % 1024 * 8;
            if leggi {
                self.out.clear();
                for byte in (0..8).rev() {
                    for bit in 0..8 { self.out.push(self.data[at + 7 - byte] >> bit & 1); }
                }
                self.out.extend_from_slice(&[0; 4]);
            } else {
                for byte in 0..8 {
                    self.data[at + byte] = self.bits[2 + w + byte * 8..][..8].iter().fold(0, |x, &b| x << 1 | b);
                }
                self.dirty = true;
            }
        }
        self.bits.clear();
    }

    /// Un bit alla volta; senza niente da dare risponde «pronto».
    pub fn eeprom_read(&mut self) -> u16 { self.out.pop().map_or(1, u16::from) }
}
