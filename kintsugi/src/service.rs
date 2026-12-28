//! Il servizio dei file (docs/servizio-file.md) sopra Kintsugi: maniglie, lettura e scrittura a pezzi.
//! Chi chiama decide quali percorsi può vedere chi chiede.

use crate::{DsId, Error, FileType, Ino, Pool};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Il pezzo più grande di una chiamata.
pub const PIECE: usize = 1 << 20;
const OPEN: usize = 16;
/// Ogni quanti byte scritti si fa un commit: la memoria in attesa non cresce col file.
const COMMIT: u64 = 64 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Read,
    New,
    Replace,
    Modify,
}

struct Handle {
    ds: DsId,
    ino: Ino,
    path: String,
    /// Con `New` e `Replace` si scrive qui e il nome compare alla chiusura.
    temp: Option<String>,
    mode: Mode,
    pending: u64,
}

pub struct Files {
    open: Vec<Option<Handle>>,
    serial: u32,
}

impl Files {
    pub const fn new() -> Self {
        Files { open: Vec::new(), serial: 0 }
    }

    pub fn open(&mut self, p: &mut Pool, ds: DsId, path: &str, mode: Mode) -> Result<usize, Error> {
        let h = match self.open.iter().position(Option::is_none) {
            Some(h) => h,
            None if self.open.len() < OPEN => {
                self.open.push(None);
                self.open.len() - 1
            }
            None => return Err(Error::Busy),
        };
        let found = p.lookup(ds, path);
        let (ino, temp) = match (mode, found) {
            (Mode::Read | Mode::Modify, found) => (found?, None),
            (Mode::New, Ok(_)) => return Err(Error::Exists),
            (_, Ok(i)) if p.stat(ds, i)?.ftype != FileType::File => return Err(Error::IsDir),
            _ => {
                let dir = path.rsplit_once('/').map_or("", |d| d.0);
                // Un residuo di un avvio interrotto occupa il nome: si passa al successivo.
                loop {
                    self.serial += 1;
                    let temp = format!("{dir}/.nuovo-{}", self.serial);
                    match p.create(ds, &temp) {
                        Ok(i) => break (i, Some(temp)),
                        Err(Error::Exists) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
        };
        if p.stat(ds, ino)?.ftype != FileType::File {
            return Err(Error::IsDir);
        }
        self.open[h] = Some(Handle { ds, ino, path: path.into(), temp, mode, pending: 0 });
        Ok(h)
    }

    fn get(&mut self, h: usize) -> Result<&mut Handle, Error> {
        self.open.get_mut(h).and_then(Option::as_mut).ok_or(Error::Invalid)
    }

    pub fn size(&mut self, p: &mut Pool, h: usize) -> Result<u64, Error> {
        let f = self.get(h)?;
        Ok(p.stat(f.ds, f.ino)?.size)
    }

    /// Al più [`PIECE`] byte; meno di `len` solo a fine file.
    pub fn read(&mut self, p: &mut Pool, h: usize, off: u64, len: usize) -> Result<Vec<u8>, Error> {
        let f = self.get(h)?;
        p.read(f.ds, f.ino, off, len.min(PIECE))
    }

    pub fn write(&mut self, p: &mut Pool, h: usize, off: u64, data: &[u8]) -> Result<usize, Error> {
        let f = self.get(h)?;
        if f.mode == Mode::Read {
            return Err(Error::ReadOnly);
        }
        if data.len() > PIECE || (f.mode != Mode::Modify && off != p.stat(f.ds, f.ino)?.size) {
            return Err(Error::Invalid);
        }
        let n = p.write(f.ds, f.ino, off, data)?;
        f.pending += n as u64;
        if f.pending >= COMMIT {
            f.pending = 0;
            p.sync()?;
        }
        Ok(n)
    }

    /// Senza `keep` un file nuovo sparisce e il vecchio resta com'era.
    pub fn close(&mut self, p: &mut Pool, h: usize, keep: bool) -> Result<(), Error> {
        let f = self.open.get_mut(h).and_then(Option::take).ok_or(Error::Invalid)?;
        let Some(temp) = f.temp else {
            return if f.mode == Mode::Read { Ok(()) } else { p.save().map(|_| ()) };
        };
        let done = if !keep {
            return p.unlink(f.ds, &temp).and_then(|_| p.save().map(|_| ()));
        } else if f.mode == Mode::New && p.lookup(f.ds, &f.path).is_ok() {
            Err(Error::Exists)
        } else {
            // Prima i dati al sicuro, poi il nome.
            p.save().map(|_| ()).and_then(|_| p.rename(f.ds, &temp, &f.path))
        };
        if done.is_err() {
            let _ = p.unlink(f.ds, &temp);
        }
        done.and_then(|_| p.save().map(|_| ()))
    }
}
