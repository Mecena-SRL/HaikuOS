//! Seriale del Game Boy (registri SB 0xFF01 e SC 0xFF02) e tempi del cavo.
//! Fonte: Pan Docs, "Serial Data Transfer (Link Cable)". **Da verificare** su console vere.
//!
//! SC: bit 7 = trasferimento in corso, bit 1 = clock veloce (solo CGB), bit 0 = 1 clock interno (master).
//! A ogni periodo di clock si sposta un bit: esce il bit 7 di SB, entra il bit dal partner.
//! Dopo 8 bit il bit 7 di SC torna a 0 e scatta l'interrupt seriale.

/// Frequenza della CPU del DMG.
pub const CPU_HZ: u32 = 4_194_304;
/// Clock del cavo, in Hz: normale (8192) e veloce del CGB (262144).
pub const CLOCK_NORMAL: u32 = 8192;
pub const CLOCK_FAST: u32 = 262_144;

/// Cicli CPU per bit.
pub const fn bit_cycles(fast: bool) -> u32 {
    CPU_HZ / if fast { CLOCK_FAST } else { CLOCK_NORMAL }
}

/// Microsecondi per un byte (8 bit).
pub const fn byte_micros(fast: bool) -> u32 {
    8 * 1_000_000 / if fast { CLOCK_FAST } else { CLOCK_NORMAL }
}

/// Un lato del cavo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Serial {
    sb: u8,
    sc: u8,
    bits: u8,
    cycles: u32,
    /// Interrupt seriale in attesa.
    pub irq: bool,
}

impl Serial {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn write_sb(&mut self, v: u8) {
        self.sb = v;
    }
    pub fn read_sb(&self) -> u8 {
        self.sb
    }
    /// Scrivere con il bit 7 acceso avvia un trasferimento.
    pub fn write_sc(&mut self, v: u8) {
        self.sc = v & 0x83;
        if v & 0x80 != 0 {
            self.bits = 0;
            self.cycles = 0;
        }
    }
    /// I bit inutilizzati si leggono come 1.
    pub fn read_sc(&self) -> u8 {
        self.sc | 0x7C
    }
    fn active(&self) -> bool {
        self.sc & 0x80 != 0
    }
    pub fn is_master(&self) -> bool {
        self.sc & 1 != 0
    }
    pub fn is_fast(&self) -> bool {
        self.sc & 2 != 0
    }
    fn shift(&mut self, bit_in: bool) {
        self.sb = self.sb << 1 | bit_in as u8;
        self.bits += 1;
        if self.bits == 8 {
            self.sc &= !0x80;
            self.irq = true;
        }
    }
}

/// Fa avanzare il cavo di `cycles` cicli CPU, tra `master` e un eventuale `slave`.
/// Senza slave pronto la linea resta alta: il master riceve 0xFF.
pub fn run(master: &mut Serial, mut slave: Option<&mut Serial>, cycles: u32) {
    if !(master.active() && master.is_master()) {
        return;
    }
    let period = bit_cycles(master.is_fast());
    master.cycles += cycles;
    while master.cycles >= period && master.active() {
        master.cycles -= period;
        let m_out = master.sb & 0x80 != 0;
        let mut s_out = true;
        if let Some(s) = slave.as_deref_mut() {
            if s.active() && !s.is_master() {
                s_out = s.sb & 0x80 != 0;
                s.shift(m_out);
            }
        }
        master.shift(s_out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempi() {
        assert_eq!(bit_cycles(false), 512);
        assert_eq!(bit_cycles(true), 16);
        assert_eq!(byte_micros(false), 976); // ~1 KB/s
        assert_eq!(byte_micros(true), 30);
    }

    #[test]
    fn scambio_tra_due_console() {
        let (mut m, mut s) = (Serial::new(), Serial::new());
        m.write_sb(0xA5);
        s.write_sb(0x5A);
        s.write_sc(0x80); // slave: clock esterno, pronto
        m.write_sc(0x81); // master: clock interno, via
        run(&mut m, Some(&mut s), 4095);
        assert!(!m.irq && m.read_sc() & 0x80 != 0, "manca un ciclo");
        run(&mut m, Some(&mut s), 1);
        assert_eq!((m.read_sb(), s.read_sb()), (0x5A, 0xA5));
        assert!(m.irq && s.irq);
        assert_eq!((m.read_sc(), s.read_sc()), (0x7D, 0x7C));
    }

    #[test]
    fn senza_slave_si_legge_ff() {
        let mut m = Serial::new();
        m.write_sb(0x12);
        m.write_sc(0x81);
        run(&mut m, None, 4096);
        assert_eq!(m.read_sb(), 0xFF);
        assert!(m.irq);
        // Slave non pronto (SC senza bit 7): come se non ci fosse.
        let mut s = Serial::new();
        s.write_sb(0x34);
        m.write_sc(0x81);
        run(&mut m, Some(&mut s), 4096);
        assert_eq!((m.read_sb(), s.read_sb()), (0xFF, 0x34));
    }

    #[test]
    fn clock_veloce() {
        let (mut m, mut s) = (Serial::new(), Serial::new());
        m.write_sb(1);
        s.write_sb(2);
        s.write_sc(0x80);
        m.write_sc(0x83);
        run(&mut m, Some(&mut s), 128);
        assert_eq!((m.read_sb(), s.read_sb()), (2, 1));
    }
}
