//! Porte seriali dietro una sola interfaccia (docs/atomic-protocols.md, §6).
//! Due atomi la implementano: la UART 16550 legacy (`uart`) e il CDC-ACM USB (crate `haiku-usb`).
//! Codice puro: nessun I/O diretto. Il kernel dà le porte (`PortIo`) o i tubi USB.
//! Uguale su x86 a 32 e 64 bit e su ARM a 32 e 64 bit: niente `usize` nei formati,
//! byte little-endian espliciti.
#![cfg_attr(not(test), no_std)]

pub mod uart;

/// Parità della linea.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parity {
    None,
    Odd,
    Even,
    Mark,
    Space,
}

/// Bit di stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    One,
    OneHalf,
    Two,
}

/// Impostazioni della linea: velocità, bit di dati, parità, stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub baud: u32,
    pub data_bits: u8,
    pub parity: Parity,
    pub stop: Stop,
}

impl Line {
    /// 115200 8N1: il valore più comune.
    pub const DEFAULT: Line = Line { baud: 115_200, data_bits: 8, parity: Parity::None, stop: Stop::One };

    /// Formato `LINE_CODING` di CDC (7 byte, little-endian), come lo vuole `SET_LINE_CODING`.
    pub fn to_cdc(&self) -> [u8; 7] {
        let b = self.baud.to_le_bytes();
        let stop = match self.stop {
            Stop::One => 0,
            Stop::OneHalf => 1,
            Stop::Two => 2,
        };
        let parity = match self.parity {
            Parity::None => 0,
            Parity::Odd => 1,
            Parity::Even => 2,
            Parity::Mark => 3,
            Parity::Space => 4,
        };
        [b[0], b[1], b[2], b[3], stop, parity, self.data_bits]
    }

    /// Da `GET_LINE_CODING`. `None` se i valori non sono quelli della specifica.
    pub fn from_cdc(b: &[u8]) -> Option<Line> {
        if b.len() < 7 {
            return None;
        }
        let stop = match b[4] {
            0 => Stop::One,
            1 => Stop::OneHalf,
            2 => Stop::Two,
            _ => return None,
        };
        let parity = match b[5] {
            0 => Parity::None,
            1 => Parity::Odd,
            2 => Parity::Even,
            3 => Parity::Mark,
            4 => Parity::Space,
            _ => return None,
        };
        if !matches!(b[6], 5..=8 | 16) {
            return None;
        }
        Some(Line { baud: u32::from_le_bytes([b[0], b[1], b[2], b[3]]), data_bits: b[6], parity, stop })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// La porta non accetta queste impostazioni (es. velocità senza divisore esatto).
    Unsupported,
    /// Errore di trasferimento (UART assente, tubo USB in stallo...).
    Io,
}

/// Una porta seriale, qualunque sia il trasporto. Non blocca: legge e scrive quello che può.
pub trait Serial {
    /// Nome breve per il registro e il log (es. "COM1", "cdc-acm").
    fn name(&self) -> &str;
    fn set_line(&mut self, line: Line) -> Result<(), Error>;
    /// Byte scritti (può essere meno di `b.len()` se la coda è piena).
    fn write(&mut self, b: &[u8]) -> Result<usize, Error>;
    /// Byte letti, 0 se non c'è niente.
    fn read(&mut self, b: &mut [u8]) -> Result<usize, Error>;
}

/// Scrive tutto, ripetendo finché la porta accetta byte (al massimo `tries` giri a vuoto).
pub fn write_all(s: &mut dyn Serial, mut b: &[u8], tries: u32) -> Result<(), Error> {
    let mut idle = 0;
    while !b.is_empty() {
        let n = s.write(b)?;
        if n == 0 {
            idle += 1;
            if idle > tries {
                return Err(Error::Io);
            }
        }
        b = &b[n..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_coding_cdc_andata_e_ritorno() {
        let l = Line { baud: 9600, data_bits: 7, parity: Parity::Even, stop: Stop::Two };
        let b = l.to_cdc();
        assert_eq!(b, [0x80, 0x25, 0, 0, 2, 2, 7]);
        assert_eq!(Line::from_cdc(&b), Some(l));
        assert_eq!(Line::DEFAULT.to_cdc(), [0x00, 0xC2, 0x01, 0x00, 0, 0, 8]);
    }

    #[test]
    fn line_coding_cdc_rifiuta_valori_fuori_specifica() {
        assert_eq!(Line::from_cdc(&[0, 0, 0, 0, 3, 0, 8]), None);
        assert_eq!(Line::from_cdc(&[0, 0, 0, 0, 0, 9, 8]), None);
        assert_eq!(Line::from_cdc(&[0, 0, 0, 0, 0, 0, 9]), None);
        assert_eq!(Line::from_cdc(&[0, 0, 0]), None);
    }
}
