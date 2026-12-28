//! Scorrere un flusso di `compcol` con un tetto all'uscita.
use crate::flusso::{errore, Dec, Fonte};
use crate::{Errore, Esito};
use alloc::vec;
use alloc::vec::Vec;
use compcol::limit::LimitedDecoder;
use compcol::{Decoder, Encoder, Status};

/// Decomprime `inp`, al massimo `max` byte.
pub fn apri<D: Decoder>(d: D, inp: &[u8], max: usize) -> Esito<Vec<u8>> {
    let mut d = LimitedDecoder::new(d, max as u64);
    let (mut out, mut buf, mut i) = (Vec::new(), vec![0; 1 << 16], 0);
    loop {
        let (p, s) = d.decode(&inp[i..], &mut buf).map_err(errore)?;
        out.extend_from_slice(&buf[..p.written]);
        i += p.consumed;
        match s {
            Status::StreamEnd => return Ok(out),
            Status::InputEmpty => break,
            Status::OutputFull if p.consumed == 0 && p.written == 0 => break,
            Status::OutputFull => {}
        }
    }
    loop {
        let (p, s) = d.finish(&mut buf).map_err(errore)?;
        out.extend_from_slice(&buf[..p.written]);
        if s == Status::StreamEnd {
            return Ok(out);
        }
        if p.written == 0 {
            return Err(Errore::Rotto);
        }
    }
}

/// Decomprime a pezzi: `dentro` aggiunge altro ingresso (niente = finito); escono al più `size` byte.
pub fn apri_su<D: Decoder>(d: D, size: u64, dentro: &mut dyn FnMut(&mut Vec<u8>) -> Esito<()>, out: crate::Uscita) -> Esito<()> {
    struct Da<'a>(&'a mut dyn FnMut(&mut Vec<u8>) -> Esito<()>);
    impl Fonte for Da<'_> {
        fn leggi(&mut self, o: &mut Vec<u8>) -> Esito<bool> {
            let prima = o.len();
            (self.0)(o)?;
            Ok(o.len() > prima)
        }
    }
    let mut d = Dec::nuovo(Da(dentro), LimitedDecoder::new(d, size), Vec::new());
    let mut o = Vec::new();
    while d.leggi(&mut o)? {
        out(&o)?;
        o.clear();
    }
    Ok(())
}

/// Un compressore alimentato a pezzi; con `d` vuoto e `fine` chiude il flusso.
pub fn avanti<E: Encoder>(e: &mut E, d: &[u8], fine: bool, out: crate::Uscita) -> Esito<()> {
    let (mut buf, mut i) = (vec![0; 1 << 16], 0);
    while i < d.len() {
        let (p, _) = e.encode(&d[i..], &mut buf).map_err(errore)?;
        out(&buf[..p.written])?;
        i += p.consumed;
    }
    while fine {
        let (p, s) = e.finish(&mut buf).map_err(errore)?;
        out(&buf[..p.written])?;
        if s == Status::StreamEnd {
            break;
        }
        if p.written == 0 {
            return Err(Errore::Rotto);
        }
    }
    Ok(())
}

/// Comprime tutto `inp`.
pub fn chiudi<E: Encoder>(mut e: E, inp: &[u8]) -> Esito<Vec<u8>> {
    let (mut out, mut buf, mut i) = (Vec::new(), vec![0; 1 << 16], 0);
    while i < inp.len() {
        let (p, _) = e.encode(&inp[i..], &mut buf).map_err(errore)?;
        out.extend_from_slice(&buf[..p.written]);
        i += p.consumed;
    }
    loop {
        let (p, s) = e.finish(&mut buf).map_err(errore)?;
        out.extend_from_slice(&buf[..p.written]);
        if s == Status::StreamEnd {
            return Ok(out);
        }
        if p.written == 0 {
            return Err(Errore::Rotto);
        }
    }
}
