//! Client PTP/MTP completo sopra i tubi di `haiku-usb`: sessione, memorie, elenco e lettura degli
//! oggetti. **Solo lettura**: nessuna operazione che crea, cancella o modifica qualcosa sul dispositivo.
//! Nessuna allocazione: i dati grandi passano a pezzi da un `sink`.
//!
//! Una transazione è comando → (dati) → risposta. Dopo un errore di trasporto o di protocollo i due
//! lati non sono più allineati: il client si dichiara guasto e rifiuta ogni altra richiesta.

use crate::{
    Container, DeviceInfo, Error as PtpError, ObjectInfo, Session, ALL, CONTAINER_DATA, CONTAINER_RESPONSE, HEADER_LEN,
    OP_CLOSE_SESSION, OP_GET_DEVICE_INFO, OP_GET_OBJECT, OP_GET_OBJECT_HANDLES, OP_GET_OBJECT_INFO, OP_GET_STORAGE_IDS,
    RC_SESSION_ALREADY_OPEN,
};
use haiku_usb::pipe::{Pipes, XferError};
use haiku_usb::setup;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Trasporto USB: stallo, silenzio, errore.
    Xfer(XferError),
    Ptp(PtpError),
    /// Un errore precedente ha disallineato la conversazione.
    Broken,
    /// Risposta più grande dello spazio dato.
    TooBig,
}

impl From<PtpError> for Error {
    fn from(e: PtpError) -> Self {
        Error::Ptp(e)
    }
}

/// Buffer di lavoro minimo: un pacchetto SuperSpeed.
pub const MIN_WORK: usize = 1024;

pub struct Client {
    ep_in: u8,
    ep_out: u8,
    /// Byte per pacchetto del bulk IN.
    packet: usize,
    session: Session,
    broken: bool,
}

impl Client {
    pub fn new(ep_in: u8, ep_out: u8, packet: u16) -> Client {
        Client { ep_in, ep_out, packet: (packet as usize).clamp(8, MIN_WORK), session: Session::new(1), broken: false }
    }

    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Apre la sessione. "Già aperta" va bene: capita se il sistema è ripartito senza staccare il cavo.
    pub fn open<P: Pipes>(&mut self, p: &mut P, work: &mut [u8]) -> Result<(), Error> {
        let mut cmd = [0u8; 32];
        let n = self.session.open(&mut cmd)?;
        match self.run(p, &cmd[..n], work, &mut |_| true) {
            Err(Error::Ptp(PtpError::Response(RC_SESSION_ALREADY_OPEN))) => Ok(()),
            r => r.map(|_| ()),
        }
    }

    pub fn close<P: Pipes>(&mut self, p: &mut P, work: &mut [u8]) -> Result<(), Error> {
        self.request(p, OP_CLOSE_SESSION, &[], work, &mut |_| true).map(|_| ())
    }

    /// GetDeviceInfo nel buffer `out`.
    pub fn device_info<'a, P: Pipes>(&mut self, p: &mut P, work: &mut [u8], out: &'a mut [u8]) -> Result<DeviceInfo<'a>, Error> {
        let n = self.collect(p, OP_GET_DEVICE_INFO, &[], work, out)?;
        Ok(DeviceInfo::parse(&out[..n])?)
    }

    /// Id delle memorie. Nessuna memoria di solito vuol dire telefono bloccato o in sola carica.
    pub fn storages<P: Pipes>(&mut self, p: &mut P, work: &mut [u8], out: &mut [u32]) -> Result<usize, Error> {
        self.ids(p, OP_GET_STORAGE_IDS, &[], work, out).map(|(n, _)| n)
    }

    /// Oggetti dentro `parent` ([`ALL`] = radice). Ritorna quanti in `out` e quanti in tutto: se non
    /// ci stanno, restano gli **ultimi**, che di solito sono i più recenti.
    pub fn handles<P: Pipes>(&mut self, p: &mut P, storage: u32, parent: u32, work: &mut [u8], out: &mut [u32]) -> Result<(usize, usize), Error> {
        self.ids(p, OP_GET_OBJECT_HANDLES, &[storage, 0, parent], work, out)
    }

    /// Radice di una memoria.
    pub fn root<P: Pipes>(&mut self, p: &mut P, storage: u32, work: &mut [u8], out: &mut [u32]) -> Result<(usize, usize), Error> {
        self.handles(p, storage, ALL, work, out)
    }

    pub fn object_info<'a, P: Pipes>(&mut self, p: &mut P, handle: u32, work: &mut [u8], out: &'a mut [u8]) -> Result<ObjectInfo<'a>, Error> {
        let n = self.collect(p, OP_GET_OBJECT_INFO, &[handle], work, out)?;
        Ok(ObjectInfo::parse(&out[..n])?)
    }

    /// Legge un oggetto intero, a pezzi. Ritorna i byte. Se `sink` torna falso il resto si scarta
    /// ([`Error::TooBig`]) e il client resta usabile.
    pub fn read_object<P: Pipes>(
        &mut self,
        p: &mut P,
        handle: u32,
        work: &mut [u8],
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<u32, Error> {
        self.request(p, OP_GET_OBJECT, &[handle], work, sink)
    }

    /// Dati di una richiesta raccolti in `out`.
    fn collect<P: Pipes>(&mut self, p: &mut P, op: u16, params: &[u32], work: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
        let mut n = 0;
        self.request(p, op, params, work, &mut |b| {
            let Some(to) = out.get_mut(n..n + b.len()) else { return false };
            to.copy_from_slice(b);
            n += b.len();
            true
        })?;
        Ok(n)
    }

    /// Array PTP di u32: conteggio e valori, anche spezzati a metà tra due pezzi.
    fn ids<P: Pipes>(&mut self, p: &mut P, op: u16, params: &[u32], work: &mut [u8], out: &mut [u32]) -> Result<(usize, usize), Error> {
        let (mut word, mut have) = ([0u8; 4], 0);
        let mut total: Option<usize> = None;
        let mut seen = 0usize;
        self.request(p, op, params, work, &mut |b| {
            for &x in b {
                word[have] = x;
                have += 1;
                if have < 4 {
                    continue;
                }
                have = 0;
                let v = u32::from_le_bytes(word);
                if total.is_none() {
                    total = Some(v as usize);
                } else {
                    if !out.is_empty() {
                        out[seen % out.len()] = v;
                    }
                    seen += 1;
                }
            }
            true
        })?;
        if have != 0 || total != Some(seen) {
            return Err(Error::Ptp(PtpError::Malformed));
        }
        if seen > out.len() && !out.is_empty() {
            let cut = seen % out.len();
            out.rotate_left(cut);
        }
        Ok((seen.min(out.len()), seen))
    }

    fn request<P: Pipes>(
        &mut self,
        p: &mut P,
        op: u16,
        params: &[u32],
        work: &mut [u8],
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<u32, Error> {
        let mut cmd = [0u8; 32];
        let n = self.session.request(&mut cmd, op, params)?;
        self.run(p, &cmd[..n], work, sink)
    }

    fn run<P: Pipes>(&mut self, p: &mut P, cmd: &[u8], work: &mut [u8], sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<u32, Error> {
        if self.broken {
            return Err(Error::Broken);
        }
        let r = self.transact(p, cmd, work, sink);
        // Un rifiuto pulito del dispositivo, o dati che il chiamante non vuole, lasciano i due lati
        // allineati. Tutto il resto no.
        match r {
            Ok(_) | Err(Error::Ptp(PtpError::Response(_)) | Error::TooBig) => {}
            Err(Error::Xfer(XferError::Stall)) => {
                self.broken = true;
                for ep in [self.ep_in, self.ep_out] {
                    let _ = p.reset_endpoint(ep);
                    let _ = p.control(setup::clear_halt(ep), &mut []);
                }
            }
            Err(_) => self.broken = true,
        }
        r
    }

    fn transact<P: Pipes>(&mut self, p: &mut P, cmd: &[u8], work: &mut [u8], sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<u32, Error> {
        // Letture sempre a pacchetti interi: il dispositivo non può mandare più di quanto chiesto.
        let room = work.len() / self.packet * self.packet;
        if room < self.packet {
            return Err(Error::TooBig);
        }
        let work = &mut work[..room];
        if p.bulk_out(self.ep_out, cmd).map_err(Error::Xfer)? != cmd.len() {
            return Err(Error::Xfer(XferError::Io));
        }
        // Il primo pacchetto da solo: contiene l'intestazione, e dice quanto leggere dopo.
        let packet = self.packet;
        let n = self.bulk_in(p, &mut work[..packet])?;
        let c = Container::parse(&work[..n])?;
        if c.kind == CONTAINER_RESPONSE {
            self.session.response(&work[..n])?;
            return Ok(0);
        }
        if c.kind != CONTAINER_DATA || c.length == u32::MAX {
            return Err(Error::Ptp(PtpError::Malformed));
        }
        self.session.expect_data(&c)?;
        let total = c.length as usize - HEADER_LEN;
        let mut got = n - HEADER_LEN;
        if got > total {
            return Err(Error::Ptp(PtpError::Malformed));
        }
        // Se il sink rifiuta (troppo grande) si leggono comunque i dati fino in fondo, senza darglieli:
        // così la conversazione resta allineata e il file dopo si può ancora leggere.
        let mut wanted = sink(&work[HEADER_LEN..n]);
        while got < total {
            let want = (total - got).div_ceil(packet) * packet;
            let want = want.min(room);
            let n = self.bulk_in(p, &mut work[..want])?;
            if n == 0 || n > total - got {
                return Err(Error::Ptp(PtpError::Malformed));
            }
            got += n;
            wanted = wanted && sink(&work[..n]);
        }
        // Dati multipli esatti del pacchetto: il dispositivo può chiudere con un pacchetto vuoto.
        let mut n = self.bulk_in(p, &mut work[..packet])?;
        if n == 0 {
            n = self.bulk_in(p, &mut work[..packet])?;
        }
        self.session.response(&work[..n])?;
        if wanted {
            Ok(total as u32)
        } else {
            Err(Error::TooBig)
        }
    }

    fn bulk_in<P: Pipes>(&self, p: &mut P, b: &mut [u8]) -> Result<usize, Error> {
        p.bulk_in(self.ep_in, b).map_err(Error::Xfer)
    }
}

#[cfg(test)]
mod tests;
