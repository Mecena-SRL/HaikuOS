//! Contratto comune dei file system degli altri sistemi (docs/filesystems.md).
//!
//! Ogni formato è un crate `no_std` che vede solo un [`Disk`] (il suo volume, nient'altro) e offre:
//! `format(disk, label, serial)`, `check(disk) -> Report` (non scrive mai),
//! `repair(disk) -> Report` (applica) e un tipo che implementa [`Fs`].
#![cfg_attr(not(any(test, feature = "test")), no_std)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

/// Il volume, a byte. Chi lo implementa allinea ai settori del supporto.
pub trait Disk {
    fn len(&self) -> u64;
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error>;
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error>;
    /// Barriera: ciò che è stato scritto prima è sul supporto prima di ciò che segue.
    fn flush(&mut self) -> Result<(), Error>;
}

impl<D: Disk + ?Sized> Disk for &mut D {
    fn len(&self) -> u64 {
        (**self).len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        (**self).read(off, buf)
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error> {
        (**self).write(off, data)
    }
    fn flush(&mut self) -> Result<(), Error> {
        (**self).flush()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Io,
    /// Non è un volume di questo formato.
    Format,
    Corrupt,
    Full,
    NotFound,
    Exists,
    /// Nome che il formato non sa scrivere.
    Name,
    IsDir,
    NotDir,
    NotEmpty,
    /// C'è già un file in scrittura su questo volume.
    Busy,
    /// Caratteristica che non si sa trattare: meglio fermarsi.
    Unsupported(&'static str),
    ReadOnly(Why),
}

/// Perché un volume si legge soltanto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Non smontato bene: prima va controllato.
    Dirty,
    Hibernated,
    Encrypted,
    UnknownFeature,
    /// La scrittura di questo formato non è ancora attiva.
    NotYet,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// Nome del formato ("NTFS", "ext4"...).
    pub kind: &'static str,
    pub label: String,
    pub total: u64,
    pub free: u64,
    pub read_only: Option<Why>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Un volume aperto. I percorsi sono `/a/b`; la radice è `/`.
pub trait Fs {
    fn info(&mut self) -> Result<Info, Error>;
    fn list(&mut self, path: &str) -> Result<Vec<Entry>, Error>;
    /// Legge da `off`; torna i byte letti (meno di `buf` solo a fine file).
    fn read(&mut self, path: &str, off: u64, buf: &mut [u8]) -> Result<usize, Error>;
    /// Crea o sostituisce un file intero. Se manca la corrente resta il vecchio o il nuovo.
    fn write(&mut self, _path: &str, _data: &[u8]) -> Result<(), Error> {
        Err(Error::ReadOnly(Why::NotYet))
    }
    /// Comincia un file da scrivere a pezzi (docs/servizio-file.md): compare tutto insieme con
    /// `close(h, true)`; fino ad allora il vecchio resta. `size`, se nota, fa fallire subito.
    /// Un solo scrittore per volume: il secondo riceve `Busy`.
    fn create(&mut self, _path: &str, _replace: bool, _size: Option<u64>) -> Result<u64, Error> {
        Err(Error::ReadOnly(Why::NotYet))
    }
    /// Aggiunge in coda.
    fn append(&mut self, _h: u64, _data: &[u8]) -> Result<(), Error> {
        Err(Error::NotFound)
    }
    /// `keep` falso: non resta niente.
    fn close(&mut self, _h: u64, _keep: bool) -> Result<(), Error> {
        Err(Error::NotFound)
    }
    /// Al massimo `max` voci di una cartella, dalla numero `from`.
    fn list_page(&mut self, path: &str, from: usize, max: usize) -> Result<Vec<Entry>, Error> {
        Ok(self.list(path)?.into_iter().skip(from).take(max).collect())
    }
    fn mkdir(&mut self, _path: &str) -> Result<(), Error> {
        Err(Error::ReadOnly(Why::NotYet))
    }
    /// File o cartella vuota.
    fn remove(&mut self, _path: &str) -> Result<(), Error> {
        Err(Error::ReadOnly(Why::NotYet))
    }
    fn rename(&mut self, _from: &str, _to: &str) -> Result<(), Error> {
        Err(Error::ReadOnly(Why::NotYet))
    }
}

/// Esito di un controllo. `problems` vuoto = sano.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Frase per la persona: cosa c'è e cosa farà la riparazione.
    pub what: String,
    pub fixable: bool,
}

impl Report {
    pub fn push(&mut self, what: impl Into<String>, fixable: bool) {
        self.problems.push(Problem { what: what.into(), fixable });
    }
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Disco in memoria per le prove, con la corrente che si toglie a metà.
#[cfg(any(test, feature = "test"))]
pub mod test {
    use super::{Disk, Error};

    pub struct Mem {
        pub data: std::vec::Vec<u8>,
        /// Settori da 512 byte ancora scrivibili; poi tutto fallisce.
        pub power: u64,
        pub written: u64,
    }

    impl Mem {
        pub fn new(data: std::vec::Vec<u8>) -> Mem {
            Mem { data, power: u64::MAX, written: 0 }
        }
    }

    impl Disk for Mem {
        fn len(&self) -> u64 {
            self.data.len() as u64
        }
        fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
            let a = off as usize;
            buf.copy_from_slice(self.data.get(a..a + buf.len()).ok_or(Error::Io)?);
            Ok(())
        }
        fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error> {
            let mut a = off as usize;
            if a + data.len() > self.data.len() {
                return Err(Error::Io);
            }
            let mut rest = data;
            while !rest.is_empty() {
                let n = (512 - a % 512).min(rest.len());
                if self.power == 0 {
                    return Err(Error::Io);
                }
                self.power -= 1;
                self.written += 1;
                self.data[a..a + n].copy_from_slice(&rest[..n]);
                a += n;
                rest = &rest[n..];
            }
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            if self.power == 0 {
                Err(Error::Io)
            } else {
                Ok(())
            }
        }
    }
}
