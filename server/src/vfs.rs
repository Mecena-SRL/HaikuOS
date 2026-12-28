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

/// Cosa si vuole fare con un percorso, per le regole di accesso della cartella.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Op {
    /// Leggere il file, elencare la cartella.
    Read,
    /// Cambiare un file che c'è già.
    Write,
    /// Creare qui un file.
    AddFile,
    /// Creare qui una cartella.
    AddDir,
    Delete,
}

/// File veri (Kintsugi nel kernel, una mappa nei test). I percorsi sono assoluti e già puliti.
pub trait Store {
    fn stat(&mut self, path: &str) -> Option<Entry>;
    fn list(&mut self, path: &str) -> Option<Vec<Entry>>;
    fn read(&mut self, path: &str) -> Option<Vec<u8>>;
    /// Un file nuovo è di `who` (`None` = ospite): conta nel suo limite.
    fn write(&mut self, path: &str, data: &[u8], who: Option<Uid>) -> Result<(), FsError>;
    fn mkdir(&mut self, path: &str, who: Option<Uid>) -> Result<(), FsError>;
    fn remove(&mut self, path: &str) -> bool;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError>;
    /// Le regole di accesso del file system lo permettono a `who` (`None` = ospite)? Per `AddFile` e
    /// `AddDir` il percorso è la cartella. Chi non ha regole lascia decidere alla condivisione.
    fn may(&mut self, path: &str, acc: &Accounts, who: Option<Uid>, op: Op) -> bool;
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum FsError {
    /// Non esiste, o non hai il diritto di saperlo.
    NotFound,
    /// Vedi la condivisione ma non puoi scrivere.
    Forbidden,
    BadPath,
    Exists,
    /// Il disco è pieno, o la cartella o l'utente hanno raggiunto il loro limite.
    Full,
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

    /// Le regole della cartella possono solo restringere ciò che la condivisione concede. A chi non può
    /// leggere non si dice nemmeno che il file esiste.
    fn check(&mut self, abs: &str, op: Op) -> Result<(), FsError> {
        if !self.store.may(abs, self.acc, self.who, Op::Read) {
            return Err(FsError::NotFound);
        }
        if op != Op::Read && !self.store.may(abs, self.acc, self.who, op) {
            return Err(FsError::Forbidden);
        }
        Ok(())
    }

    /// Creare `abs`: decide la cartella che lo conterrà.
    fn check_new(&mut self, abs: &str, op: Op) -> Result<(), FsError> {
        let dir = abs.rsplit_once('/').map_or("/", |x| x.0);
        self.check(if dir.is_empty() { "/" } else { dir }, op)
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
        self.check(&abs, Op::Read)?;
        self.store.stat(&abs).ok_or(FsError::NotFound)
    }

    pub fn list(&mut self, path: &str) -> Result<Vec<Entry>, FsError> {
        if split(path)?.is_empty() {
            return Ok(self.visible().into_iter().map(|n| Entry { name: n.into(), dir: true, size: 0 }).collect());
        }
        let (_, abs, _) = self.locate(path, Access::Read)?;
        self.check(&abs, Op::Read)?;
        let mut v = self.store.list(&abs).ok_or(FsError::NotFound)?;
        v.retain(|e| self.store.may(&alloc::format!("{}/{}", abs.trim_end_matches('/'), e.name), self.acc, self.who, Op::Read));
        Ok(v)
    }

    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, FsError> {
        let (_, abs, depth) = self.locate(path, Access::Read)?;
        if depth == 0 {
            return Err(FsError::BadPath);
        }
        self.check(&abs, Op::Read)?;
        self.store.read(&abs).ok_or(FsError::NotFound)
    }

    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<(), FsError> {
        let (_, abs, depth) = self.locate(path, Access::ReadWrite)?;
        if depth == 0 {
            return Err(FsError::BadPath);
        }
        self.check_new(&abs, Op::Read)?;
        match self.store.stat(&abs) {
            // Un file che c'è ma non si vede: non si dice che c'è, ma non si tocca.
            Some(e) => {
                if self.check(&abs, Op::Write).is_err() {
                    return Err(FsError::Forbidden);
                }
                if e.dir {
                    return Err(FsError::BadPath);
                }
            }
            None => self.check_new(&abs, Op::AddFile)?,
        }
        self.store.write(&abs, data, self.who)
    }

    pub fn mkdir(&mut self, path: &str) -> Result<(), FsError> {
        let (_, abs, depth) = self.locate(path, Access::ReadWrite)?;
        if depth > 0 {
            self.check_new(&abs, Op::AddDir)?;
        }
        if depth == 0 || self.store.stat(&abs).is_some() {
            return Err(FsError::Exists);
        }
        self.store.mkdir(&abs, self.who)
    }

    /// Non si toglie mai la condivisione stessa da qui: solo ciò che c'è dentro.
    pub fn remove(&mut self, path: &str) -> Result<(), FsError> {
        let (_, abs, depth) = self.locate(path, Access::ReadWrite)?;
        if depth == 0 {
            return Err(FsError::BadPath);
        }
        self.check(&abs, Op::Delete)?;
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
        self.check(&a, Op::Delete)?;
        let dir = self.store.stat(&a).ok_or(FsError::NotFound)?.dir;
        self.check_new(&b, if dir { Op::AddDir } else { Op::AddFile })?;
        if self.store.stat(&b).is_some() {
            return Err(FsError::Exists);
        }
        self.store.rename(&a, &b)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::services::Who;
    use alloc::collections::BTreeMap;
    use haiku_setup::password::SALT_LEN;

    /// File in memoria: `None` = cartella.
    /// Il secondo campo sono le regole: chi non può fare cosa sotto quel percorso (`None` = nemmeno leggere).
    #[derive(Default)]
    pub struct Mem(pub BTreeMap<String, Option<Vec<u8>>>, pub Vec<(&'static str, Option<Uid>, Option<Op>)>);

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
        fn write(&mut self, p: &str, d: &[u8], _: Option<Uid>) -> Result<(), FsError> {
            if d == b"troppo" {
                return Err(FsError::Full);
            }
            self.0.insert(p.into(), Some(d.to_vec()));
            Ok(())
        }
        fn mkdir(&mut self, p: &str, _: Option<Uid>) -> Result<(), FsError> {
            self.0.insert(p.into(), None);
            Ok(())
        }
        fn remove(&mut self, p: &str) -> bool {
            self.0.remove(p).is_some()
        }
        fn rename(&mut self, a: &str, b: &str) -> Result<(), FsError> {
            self.0.remove(a).map(|v| self.0.insert(b.into(), v)).map(|_| ()).ok_or(FsError::Failed)
        }
        fn may(&mut self, p: &str, _: &Accounts, who: Option<Uid>, op: Op) -> bool {
            !self.1.iter().any(|(at, w, o)| *w == who && o.map_or(true, |o| o == op) && (p == *at || p.strip_prefix(at).is_some_and(|r| r.starts_with('/'))))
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
        assert_eq!(g.write("/Foto/b", b"troppo"), Err(FsError::Full));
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

    /// Le regole di una cartella restringono la condivisione: chi non può leggere non ne vede l'esistenza.
    #[test]
    fn cartella_riservata() {
        let (a, sh, mut m, _, mamma, figlio) = setup();
        for (f, d) in [("priv", None), ("priv/x.txt", Some(b"x".to_vec())), ("sola", None), ("sola/y.txt", Some(b"y".to_vec()))] {
            m.0.insert(alloc::format!("/dischi/foto/{f}"), d);
        }
        m.1 = alloc::vec![("/dischi/foto/priv", Some(figlio), None)];
        for op in [Op::Write, Op::AddFile, Op::AddDir, Op::Delete] {
            m.1.push(("/dischi/foto/sola", Some(mamma), Some(op)));
        }
        let mut g = Gate::new(&a, &sh, &mut m, Some(figlio));
        assert!(g.list("/Foto").unwrap().iter().all(|e| e.name != "priv"));
        assert_eq!((g.stat("/Foto/priv"), g.list("/Foto/priv")), (Err(FsError::NotFound), Err(FsError::NotFound)));
        assert_eq!(g.read("/Foto/priv/x.txt"), Err(FsError::NotFound));
        let mut g = Gate::new(&a, &sh, &mut m, Some(mamma));
        assert_eq!(g.read("/Foto/priv/x.txt").unwrap(), b"x");
        assert_eq!(g.read("/Foto/sola/y.txt").unwrap(), b"y");
        for r in [
            g.write("/Foto/sola/y.txt", b"z"),
            g.write("/Foto/sola/nuovo", b"z"),
            g.mkdir("/Foto/sola/d"),
            g.remove("/Foto/sola/y.txt"),
            g.rename("/Foto/sola/y.txt", "/Foto/y.txt"),
            g.rename("/Foto/mare.jpg", "/Foto/sola/m.jpg"),
        ] {
            assert_eq!(r, Err(FsError::Forbidden));
        }
        g.write("/Foto/altro.txt", b"ok").unwrap();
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
