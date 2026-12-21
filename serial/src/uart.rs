//! UART 16550 e parenti (8250/16450/16550/16550A/16750): scoperta, prova di loopback,
//! identificazione della FIFO, impostazione della linea. Logica pura sopra `PortIo`:
//! il kernel x86 dà `inb`/`outb` sulle porte COM; su ARM sarebbe MMIO (stessi registri).

use crate::{Error, Line, Parity, Serial, Stop};

/// Basi I/O classiche delle porte COM1-4 sui PC.
pub const COM_BASES: [u16; 4] = [0x3F8, 0x2F8, 0x3E8, 0x2E8];
/// Orologio di riferimento: divisore 1 = 115200 baud.
pub const BASE_BAUD: u32 = 115_200;

// Registri (scostamento dalla base).
const RBR_THR: u8 = 0;
const IER: u8 = 1;
const IIR_FCR: u8 = 2;
const LCR: u8 = 3;
const MCR: u8 = 4;
const LSR: u8 = 5;
const MSR: u8 = 6;
const SCR: u8 = 7;

const LSR_DR: u8 = 1;
const LSR_THRE: u8 = 1 << 5;
const LSR_TEMT: u8 = 1 << 6;
const MCR_LOOP: u8 = 0x1E; // loopback, OUT2, OUT1, RTS
const LCR_DLAB: u8 = 0x80;

/// Accesso ai registri di una UART (scostamento 0..=7).
pub trait PortIo {
    fn inb(&mut self, off: u8) -> u8;
    fn outb(&mut self, off: u8, v: u8);
}

/// Tipo di chip, dedotto da registro scratch e bit FIFO di IIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// Senza FIFO (16450, o 8250 con scratch).
    U16450,
    /// FIFO dichiarata ma guasta (primo 16550): non si usa.
    U16550Buggy,
    /// FIFO da 16 byte.
    U16550A,
    /// FIFO da 64 byte.
    U16750,
}

impl Chip {
    /// Byte che si possono scrivere di fila quando THR è vuoto.
    pub fn fifo(&self) -> usize {
        match self {
            Chip::U16550A => 16,
            Chip::U16750 => 64,
            _ => 1,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Chip::U16450 => "16450 (senza FIFO)",
            Chip::U16550Buggy => "16550 (FIFO guasta, spenta)",
            Chip::U16550A => "16550A (FIFO 16 byte)",
            Chip::U16750 => "16750 (FIFO 64 byte)",
        }
    }
}

/// Esito della scoperta di una porta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probe {
    pub chip: Chip,
    /// Il byte scritto in loopback è tornato uguale.
    pub loopback: bool,
    /// In loopback le linee di modem riflettono MCR (CTS=RTS, RI=OUT1, DCD=OUT2).
    pub modem_lines: bool,
}

/// Massimo di letture di stato prima di arrendersi (niente orologio nel crate).
const SPIN: u32 = 100_000;

fn wait(io: &mut impl PortIo, bit: u8) -> bool {
    (0..SPIN).any(|_| io.inb(LSR) & bit != 0)
}

/// Scopre la UART: registro scratch, prova di loopback, FIFO. Lascia la porta come l'ha trovata
/// (MCR e LCR ripristinati), con la FIFO accesa se funziona. `None` = nessuna UART.
/// La prova di loopback non manda nulla sul cavo: il byte torna dentro il chip.
pub fn probe(io: &mut impl PortIo) -> Option<Probe> {
    // Scratch: due valori diversi devono tornare uguali. Una porta assente legge 0xFF.
    for v in [0x55u8, 0xAA] {
        io.outb(SCR, v);
        if io.inb(SCR) != v {
            return None;
        }
    }
    let (mcr, lcr) = (io.inb(MCR), io.inb(LCR));
    io.outb(LCR, lcr & !LCR_DLAB);
    // Aspetta che l'ultimo byte in uscita sia partito: il loopback non deve tagliarlo.
    wait(io, LSR_TEMT);
    io.outb(MCR, MCR_LOOP);
    while io.inb(LSR) & LSR_DR != 0 {
        io.inb(RBR_THR);
    }
    io.outb(RBR_THR, 0xA5);
    let loopback = wait(io, LSR_DR) && io.inb(RBR_THR) == 0xA5;
    let modem_lines = io.inb(MSR) & 0xF0 == 0xD0;
    io.outb(MCR, mcr);
    // FIFO: si accende (con la richiesta dei 64 byte) e si legge cosa dice IIR.
    io.outb(IIR_FCR, 0xE7);
    let iir = io.inb(IIR_FCR);
    let chip = match iir >> 6 {
        3 if iir & 0x20 != 0 => Chip::U16750,
        3 => Chip::U16550A,
        2 => Chip::U16550Buggy,
        _ => Chip::U16450,
    };
    io.outb(IIR_FCR, if chip.fifo() > 1 { 0xC7 } else { 0 });
    io.outb(LCR, lcr);
    Some(Probe { chip, loopback, modem_lines })
}

/// Divisore per `baud`: solo se esatto (115200 / baud intero).
pub fn divisor(baud: u32) -> Option<u16> {
    if baud == 0 || BASE_BAUD % baud != 0 {
        return None;
    }
    u16::try_from(BASE_BAUD / baud).ok()
}

/// Registro LCR (senza DLAB) per la linea. `None` se la UART non la sa fare.
pub fn lcr(line: &Line) -> Option<u8> {
    let bits = match line.data_bits {
        5 => 0,
        6 => 1,
        7 => 2,
        8 => 3,
        _ => return None,
    };
    let stop = match (line.stop, line.data_bits) {
        (Stop::One, _) => 0,
        (Stop::OneHalf, 5) | (Stop::Two, 6..=8) => 1 << 2,
        _ => return None,
    };
    let parity = match line.parity {
        Parity::None => 0,
        Parity::Odd => 0b001 << 3,
        Parity::Even => 0b011 << 3,
        Parity::Mark => 0b101 << 3,
        Parity::Space => 0b111 << 3,
    };
    Some(bits | stop | parity)
}

/// Una UART scoperta, dietro l'interfaccia `Serial`.
pub struct Uart<I: PortIo> {
    pub io: I,
    pub chip: Chip,
    name: &'static str,
}

impl<I: PortIo> Uart<I> {
    /// Scoperta più apertura. La porta resta con le impostazioni di prima finché non si chiama
    /// `set_line` (così la console su COM1 non cambia velocità).
    pub fn open(mut io: I, name: &'static str) -> Option<(Uart<I>, Probe)> {
        let p = probe(&mut io)?;
        if !p.loopback {
            return None; // fail closed: chip che non torna in loopback non si usa
        }
        io.outb(IER, 0); // polling, niente interrupt
        Some((Uart { io, chip: p.chip, name }, p))
    }
}

impl<I: PortIo> Serial for Uart<I> {
    fn name(&self) -> &str {
        self.name
    }

    fn set_line(&mut self, line: Line) -> Result<(), Error> {
        let d = divisor(line.baud).ok_or(Error::Unsupported)?;
        let l = lcr(&line).ok_or(Error::Unsupported)?;
        let [lo, hi] = d.to_le_bytes();
        self.io.outb(LCR, LCR_DLAB);
        self.io.outb(RBR_THR, lo);
        self.io.outb(IER, hi);
        self.io.outb(LCR, l);
        Ok(())
    }

    fn write(&mut self, b: &[u8]) -> Result<usize, Error> {
        if self.io.inb(LSR) & LSR_THRE == 0 {
            return Ok(0);
        }
        // THR vuoto: con la FIFO ci stanno `fifo` byte di fila.
        let n = b.len().min(self.chip.fifo());
        for &x in &b[..n] {
            self.io.outb(RBR_THR, x);
        }
        Ok(n)
    }

    fn read(&mut self, b: &mut [u8]) -> Result<usize, Error> {
        let mut n = 0;
        while n < b.len() && self.io.inb(LSR) & LSR_DR != 0 {
            b[n] = self.io.inb(RBR_THR);
            n += 1;
        }
        Ok(n)
    }
}

#[cfg(test)]
pub(crate) mod sim {
    //! UART simulata per i test: registri, loopback, FIFO del tipo scelto.
    use super::*;
    use std::collections::VecDeque;

    pub struct Sim {
        pub present: bool,
        pub chip: Option<Chip>,
        pub broken_loop: bool,
        pub lcr: u8,
        pub mcr: u8,
        pub scr: u8,
        pub fcr: u8,
        pub dll: u8,
        pub dlm: u8,
        pub rx: VecDeque<u8>,
        pub wire: Vec<u8>,
    }

    impl Sim {
        pub fn new(chip: Chip) -> Sim {
            Sim {
                present: true,
                chip: Some(chip),
                broken_loop: false,
                lcr: 0x03,
                mcr: 0x0B,
                scr: 0,
                fcr: 0,
                dll: 1,
                dlm: 0,
                rx: VecDeque::new(),
                wire: Vec::new(),
            }
        }
        pub fn absent() -> Sim {
            Sim { present: false, ..Sim::new(Chip::U16450) }
        }
    }

    impl PortIo for Sim {
        fn inb(&mut self, off: u8) -> u8 {
            if !self.present {
                return 0xFF;
            }
            let dlab = self.lcr & LCR_DLAB != 0;
            match off {
                0 if dlab => self.dll,
                0 => self.rx.pop_front().unwrap_or(0),
                1 if dlab => self.dlm,
                1 => 0,
                2 => {
                    let on = self.fcr & 1 != 0;
                    match self.chip {
                        Some(Chip::U16750) if on => 0xE1,
                        Some(Chip::U16550A) if on => 0xC1,
                        Some(Chip::U16550Buggy) if on => 0x81,
                        _ => 0x01,
                    }
                }
                3 => self.lcr,
                4 => self.mcr,
                5 => LSR_THRE | LSR_TEMT | (!self.rx.is_empty() as u8),
                6 if self.mcr & 0x10 != 0 => (self.mcr & 0x0C) << 4 | (self.mcr & 0x02) << 3 | (self.mcr & 0x01) << 5,
                6 => 0,
                7 => self.scr,
                _ => 0xFF,
            }
        }

        fn outb(&mut self, off: u8, v: u8) {
            if !self.present {
                return;
            }
            let dlab = self.lcr & LCR_DLAB != 0;
            match off {
                0 if dlab => self.dll = v,
                0 if self.mcr & 0x10 != 0 => self.rx.push_back(if self.broken_loop { !v } else { v }),
                0 => self.wire.push(v),
                1 if dlab => self.dlm = v,
                2 => self.fcr = v,
                3 => self.lcr = v,
                4 => self.mcr = v,
                7 => self.scr = v,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sim::Sim;
    use super::*;

    #[test]
    fn porta_assente() {
        assert_eq!(probe(&mut Sim::absent()), None);
    }

    #[test]
    fn identifica_i_tipi_di_fifo() {
        for (chip, fifo) in [(Chip::U16550A, 16), (Chip::U16750, 64), (Chip::U16550Buggy, 1), (Chip::U16450, 1)] {
            let mut s = Sim::new(chip);
            let p = probe(&mut s).unwrap();
            assert_eq!(p.chip, chip);
            assert!(p.loopback && p.modem_lines);
            assert_eq!(p.chip.fifo(), fifo);
            // Stato ripristinato: MCR e LCR come prima, niente byte sul cavo.
            assert_eq!((s.mcr, s.lcr), (0x0B, 0x03));
            assert!(s.wire.is_empty() && s.rx.is_empty());
            // FIFO accesa solo se funziona.
            assert_eq!(s.fcr & 1 != 0, fifo > 1);
        }
    }

    #[test]
    fn loopback_guasto_non_apre_la_porta() {
        let mut s = Sim::new(Chip::U16550A);
        s.broken_loop = true;
        assert!(!probe(&mut s).unwrap().loopback);
        let mut s = Sim::new(Chip::U16550A);
        s.broken_loop = true;
        assert!(Uart::open(s, "COM2").is_none());
    }

    #[test]
    fn divisori_e_lcr() {
        assert_eq!(divisor(115_200), Some(1));
        assert_eq!(divisor(9600), Some(12));
        assert_eq!(divisor(50), Some(2304));
        assert_eq!(divisor(100_000), None);
        assert_eq!(divisor(0), None);
        assert_eq!(lcr(&Line::DEFAULT), Some(0x03));
        let l = Line { baud: 9600, data_bits: 7, parity: Parity::Even, stop: Stop::Two };
        assert_eq!(lcr(&l), Some(0b0001_1110));
        assert_eq!(lcr(&Line { data_bits: 9, ..Line::DEFAULT }), None);
        assert_eq!(lcr(&Line { stop: Stop::OneHalf, ..Line::DEFAULT }), None);
    }

    #[test]
    fn imposta_linea_e_scrive_a_blocchi_di_fifo() {
        let (mut u, _) = Uart::open(Sim::new(Chip::U16550A), "COM2").unwrap();
        u.set_line(Line { baud: 9600, ..Line::DEFAULT }).unwrap();
        assert_eq!((u.io.dll, u.io.dlm, u.io.lcr), (12, 0, 0x03));
        let msg = [b'x'; 40];
        assert_eq!(u.write(&msg), Ok(16));
        crate::write_all(&mut u, &msg, 10).unwrap();
        assert_eq!(u.io.wire.len(), 16 + 40);
        u.io.rx.extend(b"ok");
        let mut b = [0u8; 8];
        assert_eq!(u.read(&mut b), Ok(2));
        assert_eq!(&b[..2], b"ok");
        assert_eq!(u.set_line(Line { baud: 7, ..Line::DEFAULT }), Err(Error::Unsupported));
    }
}
