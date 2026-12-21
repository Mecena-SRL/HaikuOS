//! Atomo CDC-ACM: una porta seriale su USB (interfaccia di controllo + interfaccia dati bulk).
//! Implementa `haiku_serial::Serial`, la stessa interfaccia della UART 16550.

use haiku_serial::{Error, Line, Serial};

use crate::compose::Unit;
use crate::atom::AtomId;
use crate::pipe::Pipes;
use crate::setup;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acm {
    pub ctrl_iface: u8,
    pub ep_in: u8,
    pub ep_out: u8,
    /// Endpoint delle notifiche (stato delle linee), se c'è.
    pub ep_notify: Option<u8>,
}

impl Acm {
    /// Dal piano: solo se l'unità è completa e il suo atomo di classe è CDC-ACM.
    pub fn from_unit(u: &Unit) -> Option<Acm> {
        if u.class_atom() != Some(AtomId::CdcAcm) || u.status != crate::compose::Status::Ready {
            return None;
        }
        Some(Acm {
            ctrl_iface: u.iface,
            ep_in: u.ep(AtomId::BulkIn)?.addr,
            ep_out: u.ep(AtomId::BulkOut)?.addr,
            ep_notify: u.ep(AtomId::InterruptIn).map(|e| e.addr),
        })
    }
}

/// La porta CDC-ACM con i suoi tubi, dietro `Serial`.
pub struct AcmPort<'a, P: Pipes> {
    pub acm: Acm,
    pub pipes: &'a mut P,
}

impl<P: Pipes> AcmPort<'_, P> {
    /// Attivazione (non scoperta): DTR e RTS accesi, il dispositivo inizia a parlare.
    pub fn open(&mut self, line: Line) -> Result<(), Error> {
        self.set_line(line)?;
        self.pipes.control(setup::cdc_set_control_lines(self.acm.ctrl_iface, true, true), &mut []).map_err(|_| Error::Io)?;
        Ok(())
    }
}

impl<P: Pipes> Serial for AcmPort<'_, P> {
    fn name(&self) -> &str {
        "cdc-acm"
    }

    fn set_line(&mut self, line: Line) -> Result<(), Error> {
        let mut b = line.to_cdc();
        match self.pipes.control(setup::cdc_set_line_coding(self.acm.ctrl_iface), &mut b) {
            Ok(_) => Ok(()),
            Err(crate::pipe::XferError::Stall) => Err(Error::Unsupported),
            Err(_) => Err(Error::Io),
        }
    }

    fn write(&mut self, b: &[u8]) -> Result<usize, Error> {
        self.pipes.bulk_out(self.acm.ep_out, b).map_err(|_| Error::Io)
    }

    fn read(&mut self, b: &mut [u8]) -> Result<usize, Error> {
        match self.pipes.bulk_in(self.acm.ep_in, b) {
            Ok(n) => Ok(n),
            Err(crate::pipe::XferError::Timeout) => Ok(0),
            Err(_) => Err(Error::Io),
        }
    }
}
