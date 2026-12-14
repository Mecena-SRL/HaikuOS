//! Messaggi di HaikuNet dentro il canale cifrato, e replica degli snapshot a pezzi.
//! Un messaggio = 1 byte di tipo + dati. Un flusso di replica (quello di Kintsugi `send`) viaggia
//! come: Offer(nome, lunghezza) · Chunk × N · End(impronta). Chi riceve rifiuta ciò che supera
//! la lunghezza dichiarata o il limite, e controlla l'impronta alla fine.
use alloc::string::String;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};

pub const MAX_CHUNK: usize = 32 * 1024;
/// Un flusso di replica non supera questa taglia in memoria (il kernel lo tiene intero).
pub const MAX_STREAM: usize = 256 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Msg {
    Ping(u64),
    Pong(u64),
    /// Comincia una replica del volume `name` di `len` byte.
    Offer { name: String, len: u64 },
    Chunk(Vec<u8>),
    /// Fine: SHA-256 di tutto il flusso.
    End([u8; 32]),
    /// Ricevuta riuscita (true) o rifiutata (false) con motivo.
    Done { ok: bool, why: String },
}

impl Msg {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Msg::Ping(n) => {
                o.push(1);
                o.extend_from_slice(&n.to_be_bytes());
            }
            Msg::Pong(n) => {
                o.push(2);
                o.extend_from_slice(&n.to_be_bytes());
            }
            Msg::Offer { name, len } => {
                o.push(3);
                o.extend_from_slice(&len.to_be_bytes());
                o.extend_from_slice(name.as_bytes());
            }
            Msg::Chunk(d) => {
                o.push(4);
                o.extend_from_slice(d);
            }
            Msg::End(h) => {
                o.push(5);
                o.extend_from_slice(h);
            }
            Msg::Done { ok, why } => {
                o.push(6);
                o.push(*ok as u8);
                o.extend_from_slice(why.as_bytes());
            }
        }
        o
    }

    pub fn decode(b: &[u8]) -> Option<Msg> {
        let (&t, r) = b.split_first()?;
        let n8 = |r: &[u8]| -> Option<u64> { Some(u64::from_be_bytes(r.get(..8)?.try_into().ok()?)) };
        Some(match t {
            1 => Msg::Ping(n8(r)?),
            2 => Msg::Pong(n8(r)?),
            3 => Msg::Offer { len: n8(r)?, name: String::from_utf8(r.get(8..)?.to_vec()).ok().filter(|n| !n.is_empty() && n.len() <= 64)? },
            4 if r.len() <= MAX_CHUNK => Msg::Chunk(r.to_vec()),
            5 => Msg::End(r.try_into().ok()?),
            6 => Msg::Done { ok: *r.first()? == 1, why: String::from_utf8(r.get(1..)?.to_vec()).ok()? },
            _ => return None,
        })
    }
}

/// Un flusso da mandare, come sequenza di messaggi.
pub fn split(name: &str, stream: &[u8]) -> Vec<Msg> {
    let mut v = alloc::vec![Msg::Offer { name: name.into(), len: stream.len() as u64 }];
    v.extend(stream.chunks(MAX_CHUNK).map(|c| Msg::Chunk(c.to_vec())));
    v.push(Msg::End(Sha256::digest(stream).into()));
    v
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Messaggio fuori posto.
    Order,
    /// Più byte di quelli dichiarati, o oltre il limite.
    TooBig,
    /// Meno byte di quelli dichiarati, o impronta diversa.
    Corrupt,
}

/// Rimette insieme un flusso ricevuto a pezzi.
#[derive(Default)]
pub struct Assembler {
    name: Option<String>,
    want: u64,
    buf: Vec<u8>,
}

impl Assembler {
    /// `Ok(Some((nome, flusso)))` quando è completo e l'impronta torna.
    pub fn push(&mut self, m: Msg) -> Result<Option<(String, Vec<u8>)>, Refused> {
        match m {
            Msg::Offer { name, len } => {
                if self.name.is_some() {
                    return Err(Refused::Order);
                }
                if len > MAX_STREAM as u64 {
                    return Err(Refused::TooBig);
                }
                self.name = Some(name);
                self.want = len;
                Ok(None)
            }
            Msg::Chunk(d) => {
                if self.name.is_none() {
                    return Err(Refused::Order);
                }
                if (self.buf.len() + d.len()) as u64 > self.want {
                    return Err(Refused::TooBig);
                }
                self.buf.extend_from_slice(&d);
                Ok(None)
            }
            Msg::End(h) => {
                let name = self.name.take().ok_or(Refused::Order)?;
                let buf = core::mem::take(&mut self.buf);
                if buf.len() as u64 != self.want || Sha256::digest(&buf).as_slice() != h {
                    return Err(Refused::Corrupt);
                }
                Ok(Some((name, buf)))
            }
            _ => Err(Refused::Order),
        }
    }
}
