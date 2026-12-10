//! Condivisioni: un disco intero o una cartella messa in rete, con chi può usarla.
//! Come su Mac: ogni condivisione ha un elenco di utenti e gruppi con Nessun accesso,
//! Lettura o Lettura e scrittura, e un ospite opzionale in sola lettura. "Nessun accesso"
//! vince sempre. Una condivisione nuova è privata: solo chi l'ha creata.
use crate::services::Who;
use crate::users::{Accounts, Uid};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Access {
    None,
    Read,
    ReadWrite,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ShareError {
    Denied,
    BadName,
    BadPath,
    Exists,
    NotFound,
    Corrupt,
}

#[derive(Clone)]
pub struct Share {
    pub name: String,
    pub path: String,
    /// Disco intero (vero) o cartella (falso).
    pub disk: bool,
    pub guest: bool,
    pub entries: Vec<(Who, Access)>,
}

#[derive(Default)]
pub struct Shares {
    list: Vec<Share>,
}

fn name_ok(n: &str) -> bool {
    let n = n.trim();
    !n.is_empty() && n.len() <= 40 && !n.contains(['|', ':', '/', ',', '\n', '='])
}

/// Percorso assoluto, senza `..` né caratteri di controllo.
fn path_ok(p: &str) -> bool {
    p.starts_with('/') && p.len() <= 200 && !p.contains(['|', '\n', '\0']) && !p.split('/').any(|c| c == "..")
}

fn admin(acc: &Accounts, a: Uid) -> Result<(), ShareError> {
    if acc.user(a).is_some_and(|u| u.admin && !u.disabled) { Ok(()) } else { Err(ShareError::Denied) }
}

impl Shares {
    pub fn list(&self) -> &[Share] {
        &self.list
    }
    pub fn get(&self, name: &str) -> Option<&Share> {
        self.list.iter().find(|s| s.name == name)
    }
    fn get_mut(&mut self, name: &str) -> Result<&mut Share, ShareError> {
        self.list.iter_mut().find(|s| s.name == name).ok_or(ShareError::NotFound)
    }

    /// Crea una condivisione privata: solo `actor` in lettura e scrittura.
    pub fn add(&mut self, acc: &Accounts, actor: Uid, name: &str, path: &str, disk: bool) -> Result<(), ShareError> {
        admin(acc, actor)?;
        let name = name.trim();
        if !name_ok(name) {
            return Err(ShareError::BadName);
        }
        if !path_ok(path) {
            return Err(ShareError::BadPath);
        }
        if self.list.iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
            return Err(ShareError::Exists);
        }
        self.list.push(Share { name: name.into(), path: path.into(), disk, guest: false, entries: alloc::vec![(Who::User(actor), Access::ReadWrite)] });
        Ok(())
    }

    pub fn remove(&mut self, acc: &Accounts, actor: Uid, name: &str) -> Result<(), ShareError> {
        admin(acc, actor)?;
        self.get(name).ok_or(ShareError::NotFound)?;
        self.list.retain(|s| s.name != name);
        Ok(())
    }

    /// Imposta l'accesso di un utente o gruppo (sostituisce la voce precedente).
    pub fn set_access(&mut self, acc: &Accounts, actor: Uid, name: &str, who: Who, a: Access) -> Result<(), ShareError> {
        admin(acc, actor)?;
        let s = self.get_mut(name)?;
        s.entries.retain(|e| e.0 != who);
        // "Nessun accesso" resta come voce esplicita: vince sul gruppo.
        s.entries.push((who, a));
        Ok(())
    }

    /// Toglie la voce di un utente o gruppo (torna a decidere il resto).
    pub fn clear_access(&mut self, acc: &Accounts, actor: Uid, name: &str, who: Who) -> Result<(), ShareError> {
        admin(acc, actor)?;
        self.get_mut(name)?.entries.retain(|e| e.0 != who);
        Ok(())
    }

    pub fn set_guest(&mut self, acc: &Accounts, actor: Uid, name: &str, on: bool) -> Result<(), ShareError> {
        admin(acc, actor)?;
        self.get_mut(name)?.guest = on;
        Ok(())
    }

    /// Voce esplicita di un utente (non quella dei suoi gruppi).
    pub fn explicit(&self, name: &str, uid: Uid) -> Option<Access> {
        self.get(name)?.entries.iter().find(|e| e.0 == Who::User(uid)).map(|e| e.1)
    }

    /// Cosa può fare `who` (`None` = ospite) sulla condivisione.
    pub fn access(&self, acc: &Accounts, who: Option<Uid>, name: &str) -> Access {
        let Some(s) = self.get(name) else { return Access::None };
        let Some(uid) = who else { return if s.guest { Access::Read } else { Access::None } };
        let Some(u) = acc.user(uid).filter(|u| !u.disabled) else { return Access::None };
        let mut best = if s.guest { Access::Read } else { Access::None };
        for (w, a) in &s.entries {
            let hit = match *w {
                Who::User(x) => x == uid,
                Who::Group(g) => u.in_group(g),
            };
            if hit {
                if *a == Access::None {
                    return Access::None;
                }
                best = best.max(*a);
            }
        }
        best
    }

    pub fn encode(&self) -> String {
        use core::fmt::Write;
        let mut t = String::new();
        for s in &self.list {
            let _ = write!(t, "{}|{}|{}|{}|", s.name, s.path, s.disk as u8, s.guest as u8);
            for (i, (w, a)) in s.entries.iter().enumerate() {
                let (c, n) = match *w {
                    Who::User(n) => ('u', n),
                    Who::Group(n) => ('g', n),
                };
                let _ = write!(t, "{}{}{}{}", if i > 0 { "," } else { "" }, c, n, ["=n", "=r", "=w"][*a as usize]);
            }
            t.push('\n');
        }
        t
    }

    pub fn decode(text: &str) -> Result<Shares, ShareError> {
        let mut out = Shares::default();
        for line in text.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.splitn(5, '|').collect();
            let [name, path, disk, guest, ents] = f.as_slice() else { return Err(ShareError::Corrupt) };
            if !name_ok(name) || !path_ok(path) {
                return Err(ShareError::Corrupt);
            }
            let mut entries = Vec::new();
            for e in ents.split(',').filter(|e| !e.is_empty()) {
                let (w, a) = e.split_once('=').ok_or(ShareError::Corrupt)?;
                let n: u32 = w.get(1..).and_then(|x| x.parse().ok()).ok_or(ShareError::Corrupt)?;
                let who = match w.get(..1) {
                    Some("u") => Who::User(n),
                    Some("g") => Who::Group(n),
                    _ => return Err(ShareError::Corrupt),
                };
                let a = match a {
                    "n" => Access::None,
                    "r" => Access::Read,
                    "w" => Access::ReadWrite,
                    _ => return Err(ShareError::Corrupt),
                };
                entries.push((who, a));
            }
            out.list.push(Share { name: (*name).into(), path: (*path).into(), disk: *disk == "1", guest: *guest == "1", entries });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_setup::password::SALT_LEN;

    fn acc() -> (Accounts, Uid, Uid, Uid) {
        let mut a = Accounts::new();
        let s = [3; SALT_LEN];
        let adm = a.add_user_with("capo", "x", &s, true, 10).unwrap();
        let mamma = a.add_user_with("mamma", "x", &s, false, 10).unwrap();
        let figlio = a.add_user_with("figlio", "x", &s, false, 10).unwrap();
        (a, adm, mamma, figlio)
    }

    #[test]
    fn nuova_condivisione_e_privata() {
        let (a, adm, mamma, _) = acc();
        let mut s = Shares::default();
        s.add(&a, adm, "Foto", "/dischi/dati/foto", false).unwrap();
        assert_eq!(s.access(&a, Some(adm), "Foto"), Access::ReadWrite);
        assert_eq!(s.access(&a, Some(mamma), "Foto"), Access::None);
        assert_eq!(s.access(&a, None, "Foto"), Access::None);
        assert_eq!(s.add(&a, mamma, "X", "/x", false), Err(ShareError::Denied));
    }

    #[test]
    fn nomi_e_percorsi_validi() {
        let (a, adm, _, _) = acc();
        let mut s = Shares::default();
        assert_eq!(s.add(&a, adm, "", "/x", false), Err(ShareError::BadName));
        assert_eq!(s.add(&a, adm, "a/b", "/x", false), Err(ShareError::BadName));
        assert_eq!(s.add(&a, adm, "ok", "x", false), Err(ShareError::BadPath));
        assert_eq!(s.add(&a, adm, "ok", "/a/../etc", false), Err(ShareError::BadPath));
        s.add(&a, adm, "Dati", "/dischi/1", true).unwrap();
        assert_eq!(s.add(&a, adm, "dati", "/dischi/2", true), Err(ShareError::Exists));
    }

    #[test]
    fn gruppi_ospite_e_divieto() {
        let (mut a, adm, mamma, figlio) = acc();
        let g = a.add_group("famiglia").unwrap();
        a.join(mamma, g).unwrap();
        a.join(figlio, g).unwrap();
        let mut s = Shares::default();
        s.add(&a, adm, "Casa", "/casa", false).unwrap();
        s.set_access(&a, adm, "Casa", Who::Group(g), Access::Read).unwrap();
        assert_eq!(s.access(&a, Some(mamma), "Casa"), Access::Read);
        // Un permesso più ampio per la persona prevale sul gruppo...
        s.set_access(&a, adm, "Casa", Who::User(mamma), Access::ReadWrite).unwrap();
        assert_eq!(s.access(&a, Some(mamma), "Casa"), Access::ReadWrite);
        // ...ma "Nessun accesso" vince sempre.
        s.set_access(&a, adm, "Casa", Who::User(figlio), Access::None).unwrap();
        assert_eq!(s.access(&a, Some(figlio), "Casa"), Access::None);
        s.set_guest(&a, adm, "Casa", true).unwrap();
        assert_eq!(s.access(&a, None, "Casa"), Access::Read);
        assert_eq!(s.access(&a, Some(figlio), "Casa"), Access::None, "il divieto vale anche con l'ospite");
    }

    #[test]
    fn utente_disattivato_e_sconosciuto() {
        let (mut a, adm, mamma, _) = acc();
        let mut s = Shares::default();
        s.add(&a, adm, "C", "/c", false).unwrap();
        s.set_access(&a, adm, "C", Who::User(mamma), Access::Read).unwrap();
        a.set_disabled(mamma, true).unwrap();
        assert_eq!(s.access(&a, Some(mamma), "C"), Access::None);
        assert_eq!(s.access(&a, Some(9999), "C"), Access::None);
        assert_eq!(s.access(&a, Some(adm), "nope"), Access::None);
    }

    #[test]
    fn salva_e_ricarica() {
        let (a, adm, mamma, _) = acc();
        let mut s = Shares::default();
        s.add(&a, adm, "Film", "/dischi/media", true).unwrap();
        s.set_access(&a, adm, "Film", Who::User(mamma), Access::Read).unwrap();
        s.set_access(&a, adm, "Film", Who::Group(77), Access::None).unwrap();
        s.set_guest(&a, adm, "Film", true).unwrap();
        let b = Shares::decode(&s.encode()).unwrap();
        assert_eq!(b.access(&a, Some(mamma), "Film"), Access::Read);
        assert!(b.get("Film").unwrap().disk && b.get("Film").unwrap().guest);
        assert!(Shares::decode("a|b").is_err());
        assert!(Shares::decode("x|rel|0|0|\n").is_err());
        let mut c = b;
        c.remove(&a, adm, "Film").unwrap();
        assert!(c.list().is_empty());
    }
}
