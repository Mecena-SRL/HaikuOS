//! Sigillo di un volume ([`crate::Pool::seal_volume`]): l'elenco di tutto ciò che contiene, con le
//! impronte dei contenuti record per record. L'impronta dell'elenco dipende solo da nomi, permessi e
//! contenuti, non da dove stanno i blocchi né da quando sono nati: è la stessa su ogni computer, e chi
//! pubblica il volume la firma una volta sola. È l'idea dell'SSV di APFS e di fs-verity: all'apertura si
//! controlla la firma e l'elenco, i contenuti quando si leggono.
//!
//! Chi firma e con quale chiave lo sa chi usa il pool: qui la firma è una sequenza di byte.
//! Le date non sono coperte.

use crate::enc::{R, W};
use crate::{blake3, Error, FileType, Ino, REC};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

const MAGIC: &[u8; 8] = b"KTSUSEAL";
const VERSION: u8 = 1;
/// Firma più lunga accettata.
pub const SIG_MAX: usize = 1024;

pub type Hash = [u8; 32];

/// Una voce del volume. Le cartelle vengono prima di ciò che contengono, in ordine di nome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub ftype: FileType,
    pub mode: u16,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    /// Regole di accesso e attributi estesi (zero: nessuno).
    pub extra: Hash,
}

impl Entry {
    pub(crate) fn records(&self) -> u64 {
        if self.ftype == FileType::Dir { 0 } else { self.size.div_ceil(REC as u64) }
    }
}

/// Impronta del record `rec` di un file lungo `size`; `buf` può essere più corto (il resto è zero).
pub(crate) fn record(buf: &[u8], size: u64, rec: u64) -> Hash {
    let n = (size - rec * REC as u64).min(REC as u64) as usize;
    if buf.len() >= n {
        return blake3::hash(&buf[..n]);
    }
    let mut b = buf.to_vec();
    b.resize(n, 0);
    blake3::hash(&b)
}

/// Impronte dei record di ogni file di un volume aperto.
pub(crate) type Index = BTreeMap<Ino, Vec<Hash>>;

pub(crate) fn enc(nocase: bool, list: &[(Entry, Vec<Hash>)]) -> Vec<u8> {
    let mut w = W::new();
    w.bytes(MAGIC).u8(VERSION).u8(nocase as u8);
    for (e, recs) in list {
        w.u8(e.ftype as u8).u16(e.mode).u32(e.uid).u32(e.gid).u32(e.path.len() as u32).bytes(e.path.as_bytes()).u64(e.size).bytes(&e.extra);
        for r in recs {
            w.bytes(r);
        }
    }
    w.0
}

pub(crate) fn dec(b: &[u8]) -> Result<(bool, Vec<(Entry, Vec<Hash>)>), Error> {
    let mut r = R::new(b);
    if r.take(8)? != MAGIC || r.u8()? != VERSION {
        return Err(Error::Invalid);
    }
    let nocase = r.u8()? != 0;
    let mut list = Vec::new();
    while r.left() > 0 {
        let ftype = FileType::from(r.u8()?)?;
        let (mode, uid, gid) = (r.u16()?, r.u32()?, r.u32()?);
        let n = r.u32()? as usize;
        let path = String::from_utf8(r.take(n)?.to_vec()).map_err(|_| Error::Corrupt)?;
        let e = Entry { path, ftype, mode, uid, gid, size: r.u64()?, extra: r.arr()? };
        let n = e.records();
        if n > (r.left() / 32) as u64 {
            return Err(Error::Corrupt);
        }
        let recs = (0..n).map(|_| r.arr()).collect::<Result<_, _>>()?;
        list.push((e, recs));
    }
    Ok((nocase, list))
}
