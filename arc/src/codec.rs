//! Scorrere un flusso di `compcol` con un tetto all'uscita.
use crate::{Errore, Esito};
use alloc::vec;
use alloc::vec::Vec;
use compcol::limit::LimitedDecoder;
use compcol::{Decoder, Encoder, Error, Status};

fn errore(e: Error) -> Errore {
    match e {
        Error::OutputLimitExceeded => Errore::Troppo,
        Error::Unsupported => Errore::NonSupportato,
        _ => Errore::Rotto,
    }
}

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

/// LZMA senza intestazione `.lzma` (ZIP e 7z): le 5 proprietà e la misura la fanno.
pub fn lzma(props: &[u8], inp: &[u8], size: u64, max: usize) -> Esito<Vec<u8>> {
    if size > max as u64 {
        return Err(Errore::Troppo);
    }
    let mut b = Vec::with_capacity(13 + inp.len());
    b.extend_from_slice(props.get(..5).ok_or(Errore::Rotto)?);
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(inp);
    apri(compcol::lzma::Decoder::new(), &b, max)
}

pub fn deflate(inp: &[u8], max: usize) -> Esito<Vec<u8>> {
    use compcol::Algorithm;
    apri(compcol::deflate::Deflate::decoder(), inp, max)
}
