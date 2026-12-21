//! Driver astratto del modem: parla con un collegamento a byte (UART o USB, da scegliere) e
//! traduce i messaggi tipizzati in `Event`. Nessun comando AT, nessun firmware. Il chip reale
//! implementerà `Link` con il suo formato; qui c'è solo un collegamento finto nei test.
//! Frame di 2 byte: codice e argomento. Nessun heap.

use crate::radio::{Baseband, Event, Reg, RadioError};

/// Collegamento a byte verso il modem.
pub trait Link {
    fn send(&mut self, bytes: &[u8]) -> Result<(), RadioError>;
    /// Copia nei byte disponibili di `buf`; ritorna quanti (0 se nulla).
    fn recv(&mut self, buf: &mut [u8]) -> usize;
}

// Comandi verso il modem.
const CMD_OFF: u8 = 0x00;
const CMD_ON: u8 = 0x01;
// Eventi dal modem (solo questi entrano nel microkernel).
const EV_POWER_ON: u8 = 0x10;
const EV_POWER_OFF: u8 = 0x11;
const EV_SIM_READY: u8 = 0x12;
const EV_SIM_MISSING: u8 = 0x13;
const EV_FOUND: u8 = 0x14;
const EV_ATTACHED: u8 = 0x15; // arg: 0 casa, 1 roaming
const EV_REJECTED: u8 = 0x16; // arg: causa
const EV_LOST: u8 = 0x17;

const BUF: usize = 64;

/// Decodifica un frame. Codici sconosciuti: `None` (il frame viene scartato).
pub fn decode(code: u8, arg: u8) -> Option<Event> {
    Some(match code {
        EV_POWER_ON => Event::PowerOn,
        EV_POWER_OFF => Event::PowerOff,
        EV_SIM_READY => Event::SimReady,
        EV_SIM_MISSING => Event::SimMissing,
        EV_FOUND => Event::Found,
        EV_ATTACHED => Event::Attached(if arg == 0 { Reg::Home } else { Reg::Roaming }),
        EV_REJECTED => Event::Rejected(arg),
        EV_LOST => Event::Lost,
        _ => return None,
    })
}

pub struct LinkBaseband<L: Link> {
    link: L,
    buf: [u8; BUF],
    len: usize,
    /// Frame scartati perché sconosciuti: diagnostica, non errore.
    pub ignorati: u32,
}

impl<L: Link> LinkBaseband<L> {
    pub fn new(link: L) -> Self {
        LinkBaseband { link, buf: [0; BUF], len: 0, ignorati: 0 }
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }
}

impl<L: Link> Baseband for LinkBaseband<L> {
    fn set_power(&mut self, on: bool) -> Result<(), RadioError> {
        self.link.send(&[if on { CMD_ON } else { CMD_OFF }, 0])
    }

    fn poll(&mut self) -> Option<Event> {
        loop {
            if self.len >= 2 {
                let (code, arg) = (self.buf[0], self.buf[1]);
                self.buf.copy_within(2..self.len, 0);
                self.len -= 2;
                match decode(code, arg) {
                    Some(e) => return Some(e),
                    None => self.ignorati += 1,
                }
                continue;
            }
            if self.len == BUF {
                // Non può accadere con frame da 2 byte: difesa contro un collegamento corrotto.
                self.len = 0;
            }
            let n = self.link.recv(&mut self.buf[self.len..]);
            if n == 0 {
                return None;
            }
            self.len += n;
        }
    }
}
