//! Accesso ai file delle condivisioni, uguale per ogni protocollo (WebDAV, SFTP, SMB...).
//! Ogni protocollo passa da `Gate`: percorso normalizzato dentro la condivisione, permessi
//! dell'utente (o ospite) controllati prima di toccare i file. Chi non ha accesso a una
//! condivisione non ne vede nemmeno l'esistenza.
use crate::shares::{Access, Shares};
use crate::users::{Accounts, Uid};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
}

/// File veri (Kintsugi nel kernel, una mappa nei test). I percorsi sono assoluti e già puliti.
pub trait Store {
    fn stat(&mut self, path: &str) -> Option<Entry>;
    fn list(&mut self, path: &str) -> Option<Vec<Entry>>;
    fn read(&mut self, path: &str) -> Option<Vec<u8>>;
    fn write(&mut self, path: &str, data: &[u8]) -> bool;
    fn mkdir(&mut self, path: &str) -> bool;
    fn remove(&mut self, path: &str) -> bool;
    fn rename(&mut self, from: &str, to: &str) -> bool;
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum FsError {
    /// Non esiste, o non hai il diritto di saperlo.
    NotFound,
    /// Vedi la condivisione ma non puoi scrivere.
    Forbidden,
    BadPath,
    Exists,
    Failed,
}

/// Divide un percorso del protocollo ("/Foto/2026/a.jpg") in componenti puliti.
/// Rifiuta `..`, byte di controllo, `\` e NUL: niente uscite dalla condivisione.
pub fn split(path: &str) -> Result<Vec<&str>, FsError> {
    let mut v = Vec::new();
    for c in path.split('/') {
        match c {
            "" | "." => {}
            ".." => return Err(FsError::BadPath),
            c if c.chars().any(|ch| ch.is_control() || ch == '\\') => return Err(FsError::BadPath),
            c => v.push(c),
        }
    }
    Ok(v)
}

pub struct Gate<'a, S: Store> {
    pub acc: &'a Accounts,
    pub shares: &'a Shares,
    pub store: &'a mut S,
    /// `None` = ospite.
    pub who: Option<Uid>,
}

impl<'a, S: Store> Gate<'a, S> {
    pub fn new(acc: &'a Accounts, shares: &'a Shares, store: &'a mut S, who: Option<Uid>) -> Self {
        Gate { acc, shares, store, who }
    }

    /// Condivisioni che l'utente vede (almeno in lettura).
    pub fn visible(&self) -> Vec<&str> {
        self.shares.list().iter().filter(|s| self.shares.access(self.acc, self.who, &s.name) >= Access::Read).map(|s| s.name.as_str()).collect()
    }

    /// (condivisione, percorso assoluto, resto del percorso) con il permesso richiesto.
    fn locate(&self, path: &str, need: Access) -> Result<(String, String, usize), FsError> {
        let parts = split(path)?;
        let name = parts.first().ok_or(FsError::BadPath)?;
        let sh = self.shares.get(name).ok_or(FsError::NotFound)?;
        let have = self.shares.access(self.acc, self.who, name);
        if have < Access::Read {
            return Err(FsError::NotFound);
        }
        if have < need {
            return Err(FsError::Forbidden);
        }
        let mut abs = String::from(sh.path.trim_end_matches('/'));
        for c in &parts[1..] {
            abs.push('/');
            abs.push_str(c);
        }
        Ok((sh.name.clone(), abs, parts.len() - 1))
    }

    /// Informazioni su un percorso; "/" è la radice con l'elenco delle condivisioni.
    pub fn stat(&mut self, path: &str) -> Result<Entry, FsError> {
        if split(path)?.is_empty() {
            return Ok(Entry { name: String::new(), dir: true, size: 0 });
        }
        let (name, abs, depth) = self.locate(path, Access::Read)?;
        if depth == 0 {
            return Ok(Entry { name, dir: true, size: 0 });
        }
        self.store.stat(&abs).ok_or(FsError::NotFound)
    }

    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>, FsError> {
        if split(path)?.is_empty() {
            return Ok(self.visible().into_iter().map(|n| Entry { name: n.into(), dir: true, size: 0 }).collect());
        }
        let (_, abs, _) = self.locate(path, Access::Read)?;
        self.store.list(&abs).ok_or(FsError::NotFound)
    }

    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, FsError> {
        let (_, abs, depth) = self.locate(path, Access::Read)?;
        if depth == 0 {
            return Err(FsError::BadPath);
        }
        self.store.read(&abs).ok_or(FsError::NotFound)
    }

    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FsError> {
        let (_, abs, depth) = self.locate(path, Access::ReadWrite)?;
        if depth == 0 || self.store.stat(&abs).is_some_and(|e| e.dir) {
            return Err(FsError::BadPath);
        }
        if self.store.write(&abs, data) { Ok(()) } else { Err(FsError::Failed) }
    }

    pub fn mkdir(&mut self, path: &str) -> Result<(), FsError> {
        let (_, abs, depth) = self.locate(path, Access::ReadWrite)?;
        if depth == 0 || self.store.stat(&abs).is_some() {
            return Err(FsError::Exists);
        }
        if self.store.mkdir(&abs) { Ok(()) } else { Err(FsError::Failed) }
    }

    /// Non si toglie mai la condivisione stessa da qui: solo ciò che c'è dentro.
    pub fn remove(&mut self, path: &str) -> Result<(), FsError> {
        let (_, abs, depth) = self.locate(path, Access::ReadWrite)?;
        if depth == 0 {
            return Err(FsError::BadPath);
        }
        self.store.stat(&abs).ok_or(FsError::NotFound)?;
        if self.store.remove(&abs) { Ok(()) } else { Err(FsError::Failed) }
    }

    /// Sposta dentro la stessa o tra due condivisioni: serve scrittura su entrambe.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError> {
        let (_, a, da) = self.locate(from, Access::ReadWrite)?;
        let (_, b, db) = self.locate(to, Access::ReadWrite)?;
        if da == 0 || db == 0 {
            return Err(FsError::BadPath);
        }
        self.store.stat(&a).ok_or(FsError::NotFound)?;
        if self.store.stat(&b).is_some() {
            return Err(FsError::Exists);
        }
        if self.store.rename(&a, &b) { Ok(()) } else { Err(FsError::Failed) }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::services::Who;
    use alloc::collections::BTreeMap;
    use haiku_setup::password::SALT_LEN;

    /// File in memoria: `None` = cartella.
    #[derive(Default)]
    pub struct Mem(pub BTreeMap<String, Option<Vec<u8>>>);

    impl Store for Mem {
        fn stat(&mut self, p: &str) -> Option<Entry> {
            self.0.get(p).map(|v| Entry { name: p.rsplit('/').next().unwrap().into(), dir: v.is_none(), size: v.as_ref().map_or(0, |d| d.len() as u64) })
        }
        fn list(&mut self, p: &str) -> Option<Vec<Entry>> {
            if p != "/dischi/foto" && !self.0.get(p).is_some_and(|v| v.is_none()) {
                return None;
            }
            let pre = alloc::format!("{p}/");
            let keys: Vec<String> = self.0.keys().filter(|k| k.starts_with(&pre) && !k[pre.len()..].contains('/')).cloned().collect();
            Some(keys.iter().filter_map(|k| self.stat(k)).collect())
        }
        fn read(&mut self, p: &str) -> Option<Vec<u8>> {
            self.0.get(p)?.clone()
        }
        fn write(&mut self, p: &str, d: &[u8]) -> bool {
            self.0.insert(p.into(), Some(d.to_vec()));
            true
        }
        fn mkdir(&mut self, p: &str) -> bool {
            self.0.insert(p.into(), None);
            true
        }
        fn remove(&mut self, p: &str) -> bool {
            self.0.remove(p).is_some()
        }
        fn rename(&mut self, a: &str, b: &str) -> bool {
            self.0.remove(a).map(|v| self.0.insert(b.into(), v)).is_some()
        }
    }

    pub fn setup() -> (Accounts, Shares, Mem, Uid, Uid, Uid) {
        let mut a = Accounts::new();
        let s = [4; SALT_LEN];
        let adm = a.add_user_with("capo", "x", &s, true, 10).unwrap();
        let mamma = a.add_user_with("mamma", "pw", &s, false, 10).unwrap();
        let figlio = a.add_user_with("figlio", "x", &s, false, 10).unwrap();
        let mut sh = Shares::default();
        sh.add(&a, adm, "Foto", "/dischi/foto", false).unwrap();
        sh.add(&a, adm, "Segreti", "/dischi/segreti", false).unwrap();
        sh.set_access(&a, adm, "Foto", Who::User(mamma), Access::ReadWrite).unwrap();
        sh.set_access(&a, adm, "Foto", Who::User(figlio), Access::Read).unwrap();
        let mut m = Mem::default();
        m.0.insert("/dischi/foto/mare.jpg".into(), Some(b"JPG".to_vec()));
        m.0.insert("/dischi/segreti/pin.txt".into(), Some(b"1234".to_vec()));
        (a, sh, m, adm, mamma, figlio)
    }

    #[test]
    fn percorsi_puliti() {
        assert_eq!(split("/Foto//a/./b").unwrap(), ["Foto", "a", "b"]);
        assert_eq!(split("/Foto/../Segreti"), Err(FsError::BadPath));
        assert_eq!(split("/Foto/a\\b"), Err(FsError::BadPath));
        assert_eq!(split("/Foto/a\0b"), Err(FsError::BadPath));
        assert!(split("/").unwrap().is_empty());
    }

    #[test]
    fn vede_solo_le_sue_condivisioni() {
        let (a, sh, mut m, _, mamma, figlio) = setup();
        let mut g = Gate::new(&a, &sh, &mut m, Some(mamma));
        assert_eq!(g.list("/").unwrap().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Foto"]);
        assert_eq!(g.read("/Segreti/pin.txt"), Err(FsError::NotFound), "non rivela che esiste");
        assert_eq!(g.read("/Foto/mare.jpg").unwrap(), b"JPG");
        let mut g = Gate::new(&a, &sh, &mut m, Some(figlio));
        assert_eq!(g.write("/Foto/x.txt", b"x"), Err(FsError::Forbidden));
        assert_eq!(g.remove("/Foto/mare.jpg"), Err(FsError::Forbidden));
        assert_eq!(g.read("/Foto/mare.jpg").unwrap(), b"JPG");
    }

    #[test]
    fn scrittura_e_limiti() {
        let (a, sh, mut m, _, mamma, _) = setup();
        let mut g = Gate::new(&a, &sh, &mut m, Some(mamma));
        g.mkdir("/Foto/2026").unwrap();
        g.write("/Foto/2026/a.txt", b"ciao").unwrap();
        assert_eq!(g.mkdir("/Foto/2026"), Err(FsError::Exists));
        assert_eq!(g.remove("/Foto"), Err(FsError::BadPath), "la condivisione non si toglie da qui");
        assert_eq!(g.write("/Foto", b"x"), Err(FsError::BadPath));
        assert_eq!(g.write("/Foto/../Segreti/pin.txt", b"x"), Err(FsError::BadPath));
        g.rename("/Foto/2026/a.txt", "/Foto/b.txt").unwrap();
        assert_eq!(g.rename("/Foto/b.txt", "/Foto/mare.jpg"), Err(FsError::Exists));
        assert_eq!(g.rename("/Foto/b.txt", "/Segreti/b.txt"), Err(FsError::NotFound), "senza accesso all'altra condivisione");
        g.remove("/Foto/b.txt").unwrap();
        assert_eq!(g.stat("/Foto/b.txt"), Err(FsError::NotFound));
    }

    #[test]
    fn ospite_e_disattivato() {
        let (mut a, mut sh, mut m, adm, mamma, _) = setup();
        assert_eq!(Gate::new(&a, &sh, &mut m, None).read("/Foto/mare.jpg"), Err(FsError::NotFound));
        sh.set_guest(&a, adm, "Foto", true).unwrap();
        let mut g = Gate::new(&a, &sh, &mut m, None);
        assert_eq!(g.read("/Foto/mare.jpg").unwrap(), b"JPG");
        assert_eq!(g.write("/Foto/x", b"x"), Err(FsError::Forbidden));
        a.set_disabled(mamma, true).unwrap();
        assert_eq!(Gate::new(&a, &sh, &mut m, Some(mamma)).read("/Foto/mare.jpg"), Err(FsError::NotFound));
    }
}
