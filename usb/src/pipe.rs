//! I tubi di un dispositivo, come li dà la piattaforma (xHCI su x86, altro altrove).
//! Gli atomi di classe parlano solo con questa interfaccia: niente registri, niente DMA.

use crate::setup::Setup;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XferError {
    /// Il dispositivo ha risposto STALL (richiesta rifiutata o endpoint fermo).
    Stall,
    /// Nessuna risposta in tempo.
    Timeout,
    /// Errore di trasmissione o del controller.
    Io,
    /// Richiesta bloccata dalla regola della scoperta (`ReadOnly`).
    Refused,
}

pub trait Pipes {
    /// Richiesta di controllo su EP0. `data` lungo almeno `s.length`; byte trasferiti.
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError>;
    /// Bulk IN su `ep` (indirizzo con bit 7). Byte ricevuti (può essere meno: pacchetto corto).
    fn bulk_in(&mut self, ep: u8, data: &mut [u8]) -> Result<usize, XferError>;
    fn bulk_out(&mut self, ep: u8, data: &[u8]) -> Result<usize, XferError>;
    /// Dopo uno stallo: azzera lo stato dell'endpoint lato host (xHCI: Reset Endpoint e nuovo
    /// puntatore di coda). Il CLEAR_FEATURE(ENDPOINT_HALT) al dispositivo lo manda l'atomo.
    fn reset_endpoint(&mut self, ep: u8) -> Result<(), XferError>;
    /// Comandi UAS insieme, al più `uas::DEPTH` (uno solo senza flussi): torna quando ognuno ha il suo
    /// stato. `Err`: il trasporto si è rotto, e non si sa cosa sia passato.
    fn uas(&mut self, _jobs: &mut [crate::uas::Job]) -> Result<(), XferError> {
        Err(XferError::Io)
    }
    /// Quanti comandi UAS insieme regge questo dispositivo.
    fn uas_depth(&self) -> usize {
        1
    }
}

/// Tubi in sola lettura, per la scoperta: lascia passare solo le richieste che
/// `Setup::discovery_safe` ammette, niente bulk in uscita. `class` è la classe del destinatario.
pub struct ReadOnly<'a, P: Pipes> {
    pub inner: &'a mut P,
    pub class: u8,
    /// Richieste rifiutate (per il registro: se non è 0 c'è un errore nel codice di scoperta).
    pub refused: u32,
}

impl<'a, P: Pipes> ReadOnly<'a, P> {
    pub fn new(inner: &'a mut P) -> Self {
        ReadOnly { inner, class: 0, refused: 0 }
    }

    pub fn control(&mut self, s: Setup, data: &mut [u8]) -> Result<usize, XferError> {
        if !s.discovery_safe(self.class) {
            self.refused += 1;
            return Err(XferError::Refused);
        }
        self.inner.control(s, data)
    }
}

/// Lettura di controllo che rifiuta le risposte più corte di `min` byte.
pub fn read_at_least<P: Pipes>(p: &mut P, s: Setup, data: &mut [u8], min: usize) -> Result<usize, XferError> {
    let n = p.control(s, data)?;
    if n < min {
        return Err(XferError::Io);
    }
    Ok(n)
}
