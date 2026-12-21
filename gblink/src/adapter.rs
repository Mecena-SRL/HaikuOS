//! Protocollo "HLINK v1" tra host e adattatore USB per il link cable. È una **proposta nostra**:
//! non conosciamo (e non abbiamo verificato) un protocollo comune agli adattatori aperti esistenti.
//! Il firmware (per esempio su un microcontrollore con USB CDC-ACM e due pin per SO, SI, SCK)
//! è da scrivere e provare. Tutto **da verificare** con hardware.
//!
//! Trasporto: byte su CDC-ACM o su due endpoint bulk. Ogni messaggio è `[codice][lunghezza][dati]`.
//! La parte in tempo reale sta nell'adattatore: l'host riempie una coda di byte da mandare
//! (come master) o da offrire quando arriva il clock (come slave) e legge i byte ricevuti.

pub const PROTOCOL_VERSION: u8 = 1;

// Comandi host → adattatore.
pub const CMD_HELLO: u8 = 0x01;
pub const CMD_CONFIG: u8 = 0x02;
pub const CMD_QUEUE: u8 = 0x03;
pub const CMD_START: u8 = 0x04;
pub const CMD_STOP: u8 = 0x05;
// Messaggi adattatore → host.
pub const EVT_HELLO: u8 = 0x81;
pub const EVT_QUEUE: u8 = 0x83;
pub const EVT_RX: u8 = 0x90;
pub const EVT_ERROR: u8 = 0x91;

/// Dati massimi di un messaggio.
pub const MAX_PAYLOAD: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Full,
    TooLong,
    Malformed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Master,
    Slave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Hello,
    /// `fast`: clock di 262144 Hz (solo CGB). `timeout_ms`: senza clock oltre questo tempo, errore.
    Config { role: Role, fast: bool, timeout_ms: u16 },
    /// Byte da mandare, nell'ordine. L'adattatore risponde con quanti posti restano.
    Queue(&'a [u8]),
    /// Master: comincia a trasferire i byte in coda. Slave: pronto a ricevere il clock.
    Start,
    /// Ferma e svuota la coda.
    Stop,
}

impl Command<'_> {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        let (code, data): (u8, &[u8]) = match self {
            Command::Hello => (CMD_HELLO, &[]),
            Command::Config { role, fast, timeout_ms } => {
                let t = timeout_ms.to_le_bytes();
                let b = [(*role == Role::Slave) as u8, *fast as u8, t[0], t[1]];
                if out.len() < 6 {
                    return Err(Error::Full);
                }
                out[0] = CMD_CONFIG;
                out[1] = 4;
                out[2..6].copy_from_slice(&b);
                return Ok(6);
            }
            Command::Queue(b) => (CMD_QUEUE, b),
            Command::Start => (CMD_START, &[]),
            Command::Stop => (CMD_STOP, &[]),
        };
        if data.len() > MAX_PAYLOAD {
            return Err(Error::TooLong);
        }
        if out.len() < 2 + data.len() {
            return Err(Error::Full);
        }
        out[0] = code;
        out[1] = data.len() as u8;
        out[2..2 + data.len()].copy_from_slice(data);
        Ok(2 + data.len())
    }
}

/// Cause di errore dell'adattatore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Slave: è arrivato il clock e la coda era vuota. Si è mandato 0xFF.
    Underrun,
    /// Troppi byte ricevuti e non letti: se ne sono persi.
    Overrun,
    /// Nessun clock entro il tempo configurato.
    Timeout,
    Other(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    Hello { version: u8, queue_size: u8, can_master: bool, can_slave: bool, can_fast: bool },
    /// Posti liberi nella coda.
    QueueFree(u8),
    /// Byte ricevuti dal cavo, nell'ordine.
    Rx(&'a [u8]),
    Fault(Fault),
    /// Messaggio sconosciuto: si ignora, senza perdere il filo.
    Unknown(u8),
}

/// Legge un messaggio dall'inizio di `buf`. `Ok(None)` se è incompleto; altrimenti messaggio e byte usati.
pub fn parse_event(buf: &[u8]) -> Result<Option<(Event<'_>, usize)>, Error> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let len = buf[1] as usize;
    if len > MAX_PAYLOAD {
        return Err(Error::Malformed);
    }
    if buf.len() < 2 + len {
        return Ok(None);
    }
    let d = &buf[2..2 + len];
    let ev = match (buf[0], len) {
        (EVT_HELLO, 3) => Event::Hello { version: d[0], queue_size: d[1], can_master: d[2] & 1 != 0, can_slave: d[2] & 2 != 0, can_fast: d[2] & 4 != 0 },
        (EVT_QUEUE, 1) => Event::QueueFree(d[0]),
        (EVT_RX, _) => Event::Rx(d),
        (EVT_ERROR, 1) => Event::Fault(match d[0] {
            0 => Fault::Underrun,
            1 => Fault::Overrun,
            2 => Fault::Timeout,
            x => Fault::Other(x),
        }),
        (EVT_HELLO | EVT_QUEUE | EVT_ERROR, _) => return Err(Error::Malformed),
        (c, _) => Event::Unknown(c),
    };
    Ok(Some((ev, 2 + len)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comandi() {
        let mut b = [0u8; 40];
        assert_eq!(Command::Hello.encode(&mut b), Ok(2));
        assert_eq!(&b[..2], &[1, 0]);
        let n = Command::Config { role: Role::Slave, fast: false, timeout_ms: 500 }.encode(&mut b).unwrap();
        assert_eq!(&b[..n], &[2, 4, 1, 0, 0xF4, 1]);
        let n = Command::Queue(&[0xA5, 0x01]).encode(&mut b).unwrap();
        assert_eq!(&b[..n], &[3, 2, 0xA5, 1]);
        assert_eq!(Command::Queue(&[0; 33]).encode(&mut b), Err(Error::TooLong));
        assert_eq!(Command::Start.encode(&mut b[..1]), Err(Error::Full));
    }

    #[test]
    fn eventi_dal_filo() {
        // Due messaggi uno dopo l'altro, poi un terzo tagliato a metà.
        let wire = [0x81, 3, 1, 16, 0b011, 0x90, 2, 0x5A, 0x01, 0x91, 1, 0, 0x90, 3, 1];
        let (e, n) = parse_event(&wire).unwrap().unwrap();
        assert_eq!(e, Event::Hello { version: 1, queue_size: 16, can_master: true, can_slave: true, can_fast: false });
        let (e, m) = parse_event(&wire[n..]).unwrap().unwrap();
        assert_eq!(e, Event::Rx(&[0x5A, 1]));
        let (e, k) = parse_event(&wire[n + m..]).unwrap().unwrap();
        assert_eq!(e, Event::Fault(Fault::Underrun));
        assert_eq!(parse_event(&wire[n + m + k..]).unwrap(), None);
        assert_eq!(parse_event(&[0x70, 1, 9]).unwrap().unwrap().0, Event::Unknown(0x70));
        assert_eq!(parse_event(&[0x81, 2, 0, 0]), Err(Error::Malformed));
        assert_eq!(parse_event(&[0x90, 99]), Err(Error::Malformed));
    }
}
