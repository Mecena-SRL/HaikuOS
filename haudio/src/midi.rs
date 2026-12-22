//! MIDI: i messaggi, e come viaggiano su USB (USB MIDI 1.0, pacchetti da 4 byte).

use crate::engine::Dev;
use crate::pipe::Pipe;

/// Un messaggio, fino a 3 byte. Quelli esclusivi (SysEx) sono più lunghi e viaggiano a pezzi: il primo
/// comincia con F0, l'ultimo finisce con F7.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Msg {
    pub len: u8,
    pub b: [u8; 3],
}

impl Msg {
    /// Dai primi byte di `b` (al massimo 3).
    pub fn new(b: &[u8]) -> Msg {
        let mut m = Msg { len: b.len().min(3) as u8, b: [0; 3] };
        m.b[..m.len as usize].copy_from_slice(&b[..m.len as usize]);
        m
    }

    pub fn bytes(&self) -> &[u8] {
        &self.b[..self.len as usize]
    }

    /// Tutte le note giù di un canale: per quando chi le teneva sparisce.
    pub fn hush(channel: u8) -> Msg {
        Msg::new(&[0xB0 | channel & 15, 123, 0])
    }

    /// Da un pacchetto USB: cavo e messaggio. `None`: riempitivo.
    pub fn from_usb(p: [u8; 4]) -> Option<(u8, Msg)> {
        // Byte buoni per ogni codice (tabella 4-1 della specifica); 0 e 1 sono riservati.
        const LEN: [u8; 16] = [0, 0, 2, 3, 3, 1, 2, 3, 3, 3, 3, 3, 2, 2, 3, 1];
        let n = LEN[(p[0] & 15) as usize] as usize;
        (n > 0).then(|| (p[0] >> 4, Msg::new(&p[1..1 + n])))
    }

    pub fn to_usb(self, cable: u8) -> [u8; 4] {
        let code = match (self.b[0], self.len) {
            (0x80..=0xEF, _) => self.b[0] >> 4,
            (0xF1 | 0xF3, _) => 2,
            (0xF2, _) => 3,
            (0xF6, _) => 5,
            (0xF8.., _) => 15,
            // Pezzi di SysEx: con F7 dentro è l'ultimo, e il codice dice quanto è lungo.
            (_, n) if self.bytes().contains(&0xF7) => 4 + n,
            _ => 4,
        };
        [cable << 4 | code, self.b[0], self.b[1], self.b[2]]
    }
}

/// Un messaggio arrivato: quando (µs del motore) e da che presa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heard {
    pub at_us: u64,
    pub from: Dev,
    pub msg: Msg,
}

impl Heard {
    /// Byte che occupa in un tubo.
    pub const SIZE: usize = 16;

    /// Nel tubo di chi ascolta: intero o niente.
    pub(crate) fn put(&self, p: &Pipe) {
        let mut b = [0; Self::SIZE];
        b[..8].copy_from_slice(&self.at_us.to_le_bytes());
        b[8..11].copy_from_slice(&[self.from.card, self.from.port, self.msg.len]);
        b[11..14].copy_from_slice(&self.msg.b);
        if p.room() >= b.len() {
            p.write(&b);
        }
    }

    /// Il prossimo dal tubo.
    pub fn take(p: &Pipe) -> Option<Heard> {
        let mut b = [0; Self::SIZE];
        if p.len() < b.len() {
            return None;
        }
        p.read(&mut b);
        let at_us = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
        Some(Heard { at_us, from: Dev { card: b[8], port: b[9] }, msg: Msg { len: b[10].min(3), b: [b[11], b[12], b[13]] } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacchetti_usb() {
        for (b, code) in [
            (&[0x90, 60, 100][..], 9),
            (&[0xC3, 7], 12),
            (&[0xE0, 0, 64], 14),
            (&[0xF8], 15),
            (&[0xF2, 1, 2], 3),
            (&[0xF0, 0x7E, 0x7F], 4),
            (&[1, 2, 3], 4),
            (&[4, 0xF7], 6),
            (&[0xF7], 5),
            (&[0xF0, 1, 0xF7], 7),
        ] {
            let p = Msg::new(b).to_usb(2);
            assert_eq!(p[0], 0x20 | code, "{b:x?}");
            assert_eq!(Msg::from_usb(p), Some((2, Msg::new(b))));
        }
        assert_eq!(Msg::from_usb([0; 4]), None);
    }
}
