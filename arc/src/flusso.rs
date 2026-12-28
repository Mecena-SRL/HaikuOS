//! I dati che escono un pezzo per volta: tratti dell'archivio, cifratura e decompressori in catena.
//! Così un file si estrae senza tenerlo intero in memoria.
use crate::cripto::cbc_apri;
use crate::{leggi, Dati, Errore, Esito, Sorgente, Uscita};
use alloc::boxed::Box;
use alloc::vec::Vec;
use compcol::{Decoder, Status};

pub(crate) trait Fonte {
    /// Aggiunge in `o` il prossimo pezzo; falso = finito.
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool>;
}

pub(crate) type Cosa = Box<dyn Fonte>;

impl Fonte for Cosa {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        (**self).leggi(o)
    }
}

/// Un intervallo dell'archivio, 64 KB alla volta.
pub(crate) struct Tratto(pub Dati, pub u64, pub u64);
impl Fonte for Tratto {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        let n = self.2.min(1 << 16);
        if n > 0 {
            o.extend(leggi(&self.0, self.1, n)?);
            (self.1, self.2) = (self.1 + n, self.2 - n);
        }
        Ok(n > 0)
    }
}

/// Byte già in memoria.
pub(crate) struct Tutto(pub Vec<u8>);
impl Fonte for Tutto {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        let c = !self.0.is_empty();
        o.append(&mut self.0);
        Ok(c)
    }
}

/// Più fonti una dietro l'altra.
pub(crate) struct Catena(pub alloc::collections::VecDeque<Cosa>);
impl Fonte for Catena {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        while let Some(f) = self.0.front_mut() {
            if f.leggi(o)? {
                return Ok(true);
            }
            self.0.pop_front();
        }
        Ok(false)
    }
}

/// AES-CBC (la coda che non fa un blocco si butta).
pub(crate) struct Cbc {
    pub da: Cosa,
    pub chiave: Vec<u8>,
    pub iv: [u8; 16],
    pub resto: Vec<u8>,
}
impl Fonte for Cbc {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        while self.resto.len() < 16 {
            if !self.da.leggi(&mut self.resto)? {
                return Ok(false);
            }
        }
        let n = self.resto.len() & !15;
        o.extend(cbc_apri(&self.chiave, &self.iv, &self.resto[..n]));
        self.iv.copy_from_slice(&self.resto[n - 16..n]);
        self.resto.drain(..n);
        Ok(true)
    }
}

/// Un decompressore di `compcol` alimentato da una fonte.
pub(crate) struct Dec<F: Fonte, D: Decoder> {
    pub da: F,
    pub d: D,
    inp: Vec<u8>,
    i: usize,
    finita: bool,
    chiusa: bool,
    buf: Vec<u8>,
}

impl<F: Fonte, D: Decoder> Dec<F, D> {
    /// `testa`: byte da dare al decompressore prima di quelli della fonte.
    pub fn nuovo(da: F, d: D, testa: Vec<u8>) -> Self {
        Dec { da, d, inp: testa, i: 0, finita: false, chiusa: false, buf: alloc::vec![0; 1 << 16] }
    }

    /// La fonte cambia (un altro membro di un gruppo solido): il decompressore ricorda ciò che ha visto.
    pub fn riparti(&mut self, da: F) {
        (self.da, self.i, self.finita, self.chiusa) = (da, 0, false, false);
        self.inp.clear();
    }

    fn altro(&mut self) -> Esito<()> {
        self.inp.drain(..self.i);
        self.i = 0;
        self.finita = !self.da.leggi(&mut self.inp)?;
        Ok(())
    }
}

pub(crate) fn errore(e: compcol::Error) -> Errore {
    match e {
        compcol::Error::OutputLimitExceeded => Errore::Troppo,
        compcol::Error::Unsupported => Errore::NonSupportato,
        _ => Errore::Rotto,
    }
}

impl<F: Fonte, D: Decoder> Fonte for Dec<F, D> {
    fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
        let mut fine = false;
        while !self.chiusa {
            if self.i == self.inp.len() && !self.finita {
                self.altro()?;
            }
            let (scritti, stato) = if fine || self.finita && self.i == self.inp.len() {
                fine = true;
                let (p, s) = self.d.finish(&mut self.buf).map_err(errore)?;
                if p.written == 0 && s != Status::StreamEnd {
                    return Err(Errore::Rotto);
                }
                (p.written, s)
            } else {
                let (p, s) = self.d.decode(&self.inp[self.i..], &mut self.buf).map_err(errore)?;
                self.i += p.consumed;
                if p.consumed == 0 && p.written == 0 && s != Status::StreamEnd {
                    // Niente avanza: serve altro ingresso, o il decompressore sta chiudendo.
                    if s == Status::OutputFull || self.finita {
                        fine = true;
                    } else {
                        self.altro()?;
                    }
                }
                (p.written, s)
            };
            self.chiusa = stato == Status::StreamEnd;
            if scritti > 0 {
                o.extend_from_slice(&self.buf[..scritti]);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Scorre una fonte solo in avanti: `dai` i byte da un punto in poi.
pub(crate) struct Cursore {
    f: Cosa,
    /// Dove comincia `buf` nel flusso.
    pub pos: u64,
    buf: Vec<u8>,
}

impl Cursore {
    pub fn nuovo(f: Cosa) -> Cursore {
        Cursore { f, pos: 0, buf: Vec::new() }
    }

    /// `n` byte da `da` (non prima di `pos`).
    pub fn dai(&mut self, mut da: u64, mut n: u64, out: Uscita) -> Esito<()> {
        while n > 0 {
            if da >= self.pos + self.buf.len() as u64 {
                self.pos += self.buf.len() as u64;
                self.buf.clear();
                if !self.f.leggi(&mut self.buf)? {
                    return Err(Errore::Rotto);
                }
                continue;
            }
            let s = da.checked_sub(self.pos).ok_or(Errore::Rotto)? as usize;
            let k = n.min((self.buf.len() - s) as u64);
            out(&self.buf[s..s + k as usize])?;
            (da, n) = (da + k, n - k);
        }
        Ok(())
    }

    /// Quanto è lungo in tutto il flusso.
    pub fn conta(mut self) -> Esito<u64> {
        loop {
            self.pos += self.buf.len() as u64;
            self.buf.clear();
            if !self.f.leggi(&mut self.buf)? {
                return Ok(self.pos);
            }
        }
    }
}

/// Un flusso compresso visto come archivio: si legge in avanti, e tornando indietro si ricomincia.
pub(crate) struct Scorre {
    pub apri: Box<dyn Fn() -> Cosa>,
    pub cursore: core::cell::RefCell<Cursore>,
    pub lungo: u64,
}

impl Sorgente for Scorre {
    fn lungo(&self) -> u64 {
        self.lungo
    }
    fn in_(&self, da: u64, o: &mut [u8]) -> Esito<()> {
        let mut c = self.cursore.borrow_mut();
        if da < c.pos {
            *c = Cursore::nuovo((self.apri)());
        }
        let mut k = 0;
        c.dai(da, o.len() as u64, &mut |d| {
            o[k..k + d.len()].copy_from_slice(d);
            k += d.len();
            Ok(())
        })
    }
}
