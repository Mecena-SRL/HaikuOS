//! Canale tra microkernel (driver di risorsa e monolite). `no_std`, senza heap, dimensioni fisse.
//!
//! - Ogni endpoint ha un id `0..E`. Per convenzione l'endpoint `0` è il monolite.
//! - Le regole `from -> to` le imposta solo il monolite (`allow`). Nessun messaggio concede diritti.
//! - Un messaggio ha dimensione fissa (`MSG_BYTES`). La coda di ogni endpoint è fissa (`Q`).
//! - Un endpoint fermato (`stop`) riceve `Stopped`: il monolite lo ferma quando un driver si guasta.
//! Regole in docs/microkernel-layers.md.

use crate::{Error, Queue};

/// Dimensione fissa del payload di un messaggio. Da verificare sul profilo GBA.
pub const MSG_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msg {
    pub from: u8,
    pub to: u8,
    pub len: u8,
    pub data: [u8; MSG_BYTES],
}

impl Msg {
    /// Contenuto utile del messaggio.
    pub fn payload(&self) -> &[u8] {
        &self.data[..(self.len as usize).min(MSG_BYTES)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusError {
    /// Id di endpoint fuori dal bus.
    UnknownEndpoint,
    /// Nessuna regola `from -> to`.
    NotAllowed,
    /// Payload oltre `MSG_BYTES`.
    TooLarge,
    /// Coda del destinatario piena: il mittente deve riprovare o scartare.
    Full,
    /// Destinatario fermato dal monolite.
    Stopped,
}

/// Bus con `E` endpoint e code di profondità `depth` (`depth <= Q`).
#[derive(Debug, PartialEq, Eq)]
pub struct Bus<const E: usize, const Q: usize> {
    rules: [[bool; E]; E],
    stopped: [bool; E],
    inbox: [Queue<Msg, Q>; E],
}

impl<const E: usize, const Q: usize> Bus<E, Q> {
    pub fn new(depth: usize) -> Self {
        Self {
            rules: [[false; E]; E],
            stopped: [false; E],
            inbox: core::array::from_fn(|_| Queue::new(depth)),
        }
    }

    /// Solo il monolite chiama questa funzione, all'avvio.
    pub fn allow(&mut self, from: u8, to: u8) -> Result<(), BusError> {
        let (f, t) = (from as usize, to as usize);
        if f >= E || t >= E {
            return Err(BusError::UnknownEndpoint);
        }
        self.rules[f][t] = true;
        Ok(())
    }

    /// Ferma un endpoint: non riceve più messaggi. La coda residua si svuota con `recv`.
    pub fn stop(&mut self, ep: u8) -> Result<(), BusError> {
        let e = ep as usize;
        if e >= E {
            return Err(BusError::UnknownEndpoint);
        }
        self.stopped[e] = true;
        Ok(())
    }

    /// Riavvio di un driver: torna attivo con la coda vuota. Lo chiama il monolite dopo un guasto.
    pub fn restart(&mut self, ep: u8) -> Result<(), BusError> {
        let e = ep as usize;
        if e >= E {
            return Err(BusError::UnknownEndpoint);
        }
        while self.inbox[e].pop().is_some() {}
        self.stopped[e] = false;
        Ok(())
    }

    /// Invia `payload` da `from` a `to`. Controlli in ordine: id, regola, dimensione, stato (mittente
    /// o destinatario fermi), coda.
    pub fn send(&mut self, from: u8, to: u8, payload: &[u8]) -> Result<(), BusError> {
        let (f, t) = (from as usize, to as usize);
        if f >= E || t >= E {
            return Err(BusError::UnknownEndpoint);
        }
        if !self.rules[f][t] {
            return Err(BusError::NotAllowed);
        }
        if payload.len() > MSG_BYTES {
            return Err(BusError::TooLarge);
        }
        if self.stopped[f] || self.stopped[t] {
            return Err(BusError::Stopped);
        }
        let mut data = [0u8; MSG_BYTES];
        data[..payload.len()].copy_from_slice(payload);
        let msg = Msg { from, to, len: payload.len() as u8, data };
        self.inbox[t].push(msg).map_err(|e| match e {
            Error::Full | Error::Stopped => BusError::Full,
        })
    }

    /// Prossimo messaggio per `ep`, in ordine di arrivo. Vale anche per endpoint fermati.
    pub fn recv(&mut self, ep: u8) -> Option<Msg> {
        let e = ep as usize;
        if e >= E {
            return None;
        }
        self.inbox[e].pop()
    }

    pub fn pending(&self, ep: u8) -> usize {
        self.inbox.get(ep as usize).map_or(0, |q| q.len())
    }
}
