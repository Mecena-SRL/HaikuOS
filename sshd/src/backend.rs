//! Ciò che il server SSH chiede al sistema: chi può entrare e i file (sempre tramite `Gate`).
use alloc::vec::Vec;
use haiku_server::vfs::{Entry, FsError, Gate, Store};
use haiku_server::{Accounts, Shares, Uid};

#[derive(Debug, PartialEq, Eq)]
pub enum AuthErr {
    Wrong,
    /// Troppi errori: attendere.
    Wait,
}

pub trait Backend {
    /// Controlla nome e password; se vanno bene, i file seguenti sono quelli di quell'utente.
    fn login(&mut self, user: &str, pw: &str) -> Result<(), AuthErr>;
    fn stat(&mut self, path: &str) -> Result<Entry, FsError>;
    fn list(&mut self, path: &str) -> Result<Vec<Entry>, FsError>;
    fn read(&mut self, path: &str) -> Result<Vec<u8>, FsError>;
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FsError>;
    fn mkdir(&mut self, path: &str) -> Result<(), FsError>;
    fn remove(&mut self, path: &str) -> Result<(), FsError>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError>;
}

/// Utenti e condivisioni del Server: stesso controllo dei permessi di WebDAV.
pub struct GateBackend<'a, S: Store> {
    pub acc: &'a mut Accounts,
    pub shares: &'a Shares,
    pub store: &'a mut S,
    pub now: u32,
    pub who: Option<Uid>,
    /// Se c'è, vale «chi può usare» il servizio `sftp`.
    pub reg: Option<&'a haiku_server::Registry>,
}

impl<S: Store> GateBackend<'_, S> {
    fn gate(&mut self) -> Gate<'_, S> {
        Gate { acc: self.acc, shares: self.shares, store: self.store, who: self.who }
    }
}

impl<S: Store> Backend for GateBackend<'_, S> {
    fn login(&mut self, user: &str, pw: &str) -> Result<(), AuthErr> {
        match self.acc.login(user, pw, self.now) {
            Ok(uid) if self.reg.is_some_and(|r| !r.may_use(self.acc, uid, "sftp")) => Err(AuthErr::Wrong),
            Ok(uid) => {
                self.who = Some(uid);
                Ok(())
            }
            Err(haiku_server::Error::Wait(_)) => Err(AuthErr::Wait),
            Err(_) => Err(AuthErr::Wrong),
        }
    }
    fn stat(&mut self, p: &str) -> Result<Entry, FsError> {
        self.gate().stat(p)
    }
    fn list(&mut self, p: &str) -> Result<Vec<Entry>, FsError> {
        self.gate().list(p)
    }
    fn read(&mut self, p: &str) -> Result<Vec<u8>, FsError> {
        self.gate().read(p)
    }
    fn write(&mut self, p: &str, d: &[u8]) -> Result<(), FsError> {
        self.gate().write(p, d)
    }
    fn mkdir(&mut self, p: &str) -> Result<(), FsError> {
        self.gate().mkdir(p)
    }
    fn remove(&mut self, p: &str) -> Result<(), FsError> {
        self.gate().remove(p)
    }
    fn rename(&mut self, a: &str, b: &str) -> Result<(), FsError> {
        self.gate().rename(a, b)
    }
}
