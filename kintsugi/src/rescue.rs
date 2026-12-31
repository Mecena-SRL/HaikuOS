//! Recupero d'emergenza: tirare fuori i file da un pool che non si monta più, senza scrivere niente sui suoi dischi.
//!
//! Ogni blocco ha la sua impronta, quindi si sa sempre che cosa è buono. Il copy-on-write lascia in giro le versioni
//! di prima, quindi un ramo rovinato dell'albero di un volume si riempie con quello delle ultime transazioni, o degli
//! snapshot. Il resto del file system non se ne accorge: cartelle, volumi cifrati e cassaforti si leggono come sempre.
//! Ciò che ha perso il nome finisce nella cartella [`FOUND`].
use crate::dev::{BlockDevice, Peek};
use crate::fs::{DsId, Ino, Pool, REC};
use crate::ptr::BlockPtr;
use crate::velo::{self, Veil};
use crate::Error;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Cartella, in cima al volume, di file e cartelle che non hanno più un nome.
pub const FOUND: &str = "Ritrovati";

/// Com'è andata con un volume.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mended {
    /// Tratti dell'albero illeggibili, e quelli per cui non c'era nemmeno una versione precedente.
    pub holes: usize,
    pub lost: usize,
    /// File e cartelle senza più un nome, messi in `dir`.
    pub found: usize,
    pub dir: Option<alloc::string::String>,
    /// Nomi rimasti senza il loro file.
    pub gone: usize,
}

pub struct Rescue {
    /// Per leggere: `readdir`, `stat`, `load_key`, `unlock`… Ciò che si scrive resta in memoria.
    pub pool: Pool,
    roots: BTreeMap<DsId, Vec<BlockPtr>>,
}

impl Rescue {
    /// `secret`: la password o la chiave di recupero dei dischi, se sono cifrati. `NotFound`: qui non c'è (più)
    /// nemmeno un'etichetta di Kintsugi.
    pub fn open(devs: Vec<Option<Box<dyn BlockDevice>>>, secret: Option<&[u8]>, seed: &[u8]) -> Result<Rescue, Error> {
        let mut devs: Vec<_> = devs.into_iter().map(|d| d.map(|d| Veil::wrap(Box::new(Peek::new(d))))).collect();
        velo::unlock(&mut devs, secret)?;
        let (pool, roots) = Pool::wreck(devs, seed)?;
        Ok(Rescue { pool, roots })
    }

    /// Prepara un volume (o uno snapshot) alla lettura. Se è cifrato, dopo `pool.load_key`; altrimenti `Locked`.
    pub fn mend(&mut self, ds: DsId) -> Result<Mended, Error> {
        self.pool.mend_volume(ds, self.roots.get(&ds).map_or(&[], |r| r))
    }

    /// Legge un tratto di file mettendo zeri dove i dati sono persi. Rende i byte e quanti sono finti.
    pub fn read(&mut self, ds: DsId, ino: Ino, off: u64, len: usize) -> Result<(Vec<u8>, u64), Error> {
        match self.pool.read(ds, ino, off, len) {
            Err(Error::Corrupt | Error::Io) => {}
            r => return r.map(|v| (v, 0)),
        }
        let end = self.pool.stat(ds, ino)?.size.min(off.saturating_add(len as u64));
        let (mut out, mut lost, mut at) = (Vec::new(), 0, off);
        while at < end {
            let n = (at / REC as u64 + 1).saturating_mul(REC as u64).min(end) - at;
            match self.pool.read(ds, ino, at, n as usize) {
                Ok(v) if v.len() as u64 == n => out.extend_from_slice(&v),
                Err(Error::Locked) => return Err(Error::Locked),
                _ => {
                    out.resize(out.len() + n as usize, 0);
                    lost += n;
                }
            }
            at += n;
        }
        Ok((out, lost))
    }
}
