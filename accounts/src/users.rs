//! Utenti e gruppi. Password con Argon2id (come la schermata di blocco), attesa crescente
//! dopo gli errori per utente. Sempre almeno un amministratore attivo.
use alloc::string::String;
use alloc::vec::Vec;
use haiku_setup::password::{Hash, COST, SALT_LEN};

pub type Uid = u32;
pub type Gid = u32;

/// Gruppo degli amministratori e gruppo di tutti gli utenti.
pub const ADMINS: Gid = 0;
pub const USERS: Gid = 1;
/// Primo uid degli utenti.
pub const FIRST_UID: Uid = 1000;
/// Durata della conferma dell'amministratore (come `sudo`): 5 minuti.
pub const CONFIRM_MS: u32 = 5 * 60 * 1000;
const FREE: u32 = 3;
const MAX_WAIT_MS: u32 = 300_000;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    BadName,
    Exists,
    NotFound,
    /// Toglierebbe l'ultimo amministratore attivo.
    LastAdmin,
    /// Password sbagliata (o utente sconosciuto/disattivato: stesso esito, nessun indizio).
    Wrong,
    /// Troppi errori: riprovare tra questi millisecondi.
    Wait(u32),
    Corrupt,
}

#[derive(Clone)]
pub struct User {
    pub uid: Uid,
    pub name: String,
    pub gid: Gid,
    /// Gruppi supplementari.
    pub groups: Vec<Gid>,
    pub admin: bool,
    pub disabled: bool,
    hash: Option<Hash>,
    fails: u32,
    until: u32,
}

impl User {
    /// Vero se l'utente appartiene al gruppo (primario o supplementare).
    pub fn in_group(&self, g: Gid) -> bool {
        self.gid == g || self.groups.contains(&g) || (g == ADMINS && self.admin) || g == USERS
    }
    pub fn has_password(&self) -> bool {
        self.hash.is_some()
    }
}

#[derive(Clone)]
pub struct Group {
    pub gid: Gid,
    pub name: String,
}

pub struct Accounts {
    users: Vec<User>,
    groups: Vec<Group>,
    next_uid: Uid,
    next_gid: Gid,
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 32 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

impl Default for Accounts {
    fn default() -> Self {
        Accounts::new()
    }
}

impl Accounts {
    pub fn new() -> Accounts {
        Accounts {
            users: Vec::new(),
            groups: alloc::vec![Group { gid: ADMINS, name: "admin".into() }, Group { gid: USERS, name: "utenti".into() }],
            next_uid: FIRST_UID,
            next_gid: 100,
        }
    }
    /// Primo avvio: un amministratore `admin` senza password, da proteggere subito.
    pub fn first_boot() -> Accounts {
        let mut a = Accounts::new();
        let _ = a.add_user_with("admin", "", &[0; SALT_LEN], true, 8);
        a
    }
    /// Primo amministratore attivo: è lui a entrare quando nessuno ha una password.
    pub fn first_admin(&self) -> Uid {
        self.users.iter().find(|u| u.admin && !u.disabled).map_or(FIRST_UID, |u| u.uid)
    }
    /// Almeno un utente attivo ha una password: la schermata di blocco chiede nome e password.
    pub fn needs_login(&self) -> bool {
        self.users.iter().any(|u| !u.disabled && u.hash.is_some())
    }
    pub fn users(&self) -> &[User] {
        &self.users
    }
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }
    pub fn user(&self, uid: Uid) -> Option<&User> {
        self.users.iter().find(|u| u.uid == uid)
    }
    pub fn by_name(&self, name: &str) -> Option<&User> {
        self.users.iter().find(|u| u.name == name)
    }
    fn get(&mut self, uid: Uid) -> Result<&mut User, Error> {
        self.users.iter_mut().find(|u| u.uid == uid).ok_or(Error::NotFound)
    }
    fn admins_left(&self, except: Uid) -> usize {
        self.users.iter().filter(|u| u.admin && !u.disabled && u.uid != except).count()
    }

    pub fn add_user(&mut self, name: &str, pw: &str, salt: &[u8; SALT_LEN], admin: bool) -> Result<Uid, Error> {
        self.add_user_with(name, pw, salt, admin, COST)
    }
    pub fn add_user_with(&mut self, name: &str, pw: &str, salt: &[u8; SALT_LEN], admin: bool, iters: u32) -> Result<Uid, Error> {
        if !valid_name(name) {
            return Err(Error::BadName);
        }
        if self.by_name(name).is_some() {
            return Err(Error::Exists);
        }
        let uid = self.next_uid;
        self.next_uid += 1;
        self.users.push(User {
            uid,
            name: name.into(),
            gid: USERS,
            groups: Vec::new(),
            admin,
            disabled: false,
            hash: (!pw.is_empty()).then(|| Hash::new(pw.as_bytes(), salt, iters)),
            fails: 0,
            until: 0,
        });
        Ok(uid)
    }

    pub fn remove_user(&mut self, uid: Uid) -> Result<(), Error> {
        let u = self.user(uid).ok_or(Error::NotFound)?;
        if u.admin && !u.disabled && self.admins_left(uid) == 0 {
            return Err(Error::LastAdmin);
        }
        self.users.retain(|u| u.uid != uid);
        Ok(())
    }

    pub fn set_admin(&mut self, uid: Uid, on: bool) -> Result<(), Error> {
        if !on && self.user(uid).ok_or(Error::NotFound)?.admin && self.admins_left(uid) == 0 {
            return Err(Error::LastAdmin);
        }
        self.get(uid)?.admin = on;
        Ok(())
    }

    pub fn set_disabled(&mut self, uid: Uid, off: bool) -> Result<(), Error> {
        let u = self.user(uid).ok_or(Error::NotFound)?;
        if off && u.admin && self.admins_left(uid) == 0 {
            return Err(Error::LastAdmin);
        }
        self.get(uid)?.disabled = off;
        Ok(())
    }

    /// Hash già pronto (per riprendere la vecchia password della schermata di blocco).
    pub fn set_hash(&mut self, uid: Uid, h: Option<Hash>) -> Result<(), Error> {
        self.get(uid)?.hash = h;
        Ok(())
    }

    /// Millisecondi che `name` deve ancora attendere prima di riprovare.
    pub fn wait(&self, name: &str, now: u32) -> u32 {
        self.by_name(name).map_or(0, |u| (u.until.wrapping_sub(now) as i32).max(0) as u32)
    }

    pub fn set_password(&mut self, uid: Uid, pw: &str, salt: &[u8; SALT_LEN]) -> Result<(), Error> {
        self.set_password_with(uid, pw, salt, COST)
    }
    pub fn set_password_with(&mut self, uid: Uid, pw: &str, salt: &[u8; SALT_LEN], iters: u32) -> Result<(), Error> {
        let u = self.get(uid)?;
        u.hash = (!pw.is_empty()).then(|| Hash::new(pw.as_bytes(), salt, iters));
        u.fails = 0;
        Ok(())
    }

    pub fn add_group(&mut self, name: &str) -> Result<Gid, Error> {
        if !valid_name(name) {
            return Err(Error::BadName);
        }
        if self.groups.iter().any(|g| g.name == name) {
            return Err(Error::Exists);
        }
        let gid = self.next_gid;
        self.next_gid += 1;
        self.groups.push(Group { gid, name: name.into() });
        Ok(gid)
    }

    /// Toglie un gruppo (non quelli di sistema) e lo toglie a tutti gli utenti.
    pub fn remove_group(&mut self, gid: Gid) -> Result<(), Error> {
        if gid <= USERS || !self.groups.iter().any(|g| g.gid == gid) {
            return Err(Error::NotFound);
        }
        self.groups.retain(|g| g.gid != gid);
        for u in &mut self.users {
            u.groups.retain(|&g| g != gid);
            if u.gid == gid {
                u.gid = USERS;
            }
        }
        Ok(())
    }

    pub fn join(&mut self, uid: Uid, gid: Gid) -> Result<(), Error> {
        if !self.groups.iter().any(|g| g.gid == gid) {
            return Err(Error::NotFound);
        }
        let u = self.get(uid)?;
        if !u.groups.contains(&gid) {
            u.groups.push(gid);
        }
        Ok(())
    }

    pub fn leave(&mut self, uid: Uid, gid: Gid) -> Result<(), Error> {
        self.get(uid)?.groups.retain(|&g| g != gid);
        Ok(())
    }

    /// Accesso: nome e password. Un utente disattivato o sconosciuto dà `Wrong`.
    /// Durante l'attesa la password non viene controllata.
    pub fn login(&mut self, name: &str, pw: &str, now: u32) -> Result<Uid, Error> {
        self.login_with(name, pw, now, COST)
    }
    pub fn login_with(&mut self, name: &str, pw: &str, now: u32, cost: u32) -> Result<Uid, Error> {
        let u = self.users.iter_mut().find(|u| u.name == name && !u.disabled).ok_or(Error::Wrong)?;
        let left = u.until.wrapping_sub(now) as i32;
        if left > 0 {
            return Err(Error::Wait(left as u32));
        }
        let ok = match u.hash {
            Some(h) => h.verify(pw.as_bytes()),
            None => pw.is_empty(),
        };
        if ok {
            u.fails = 0;
            // Hash vecchio (PBKDF2 o Argon2id leggero): rifatto ora che la password è nota.
            if let Some(h) = u.hash.filter(|h| h.outdated(cost)) {
                u.hash = Some(Hash::new(pw.as_bytes(), &h.salt, cost));
            }
            return Ok(u.uid);
        }
        u.fails += 1;
        if u.fails >= FREE {
            let ms = 1000u32.checked_shl(u.fails - FREE).unwrap_or(MAX_WAIT_MS).min(MAX_WAIT_MS);
            u.until = now.wrapping_add(ms);
        }
        Err(Error::Wrong)
    }

    /// Conferma di un amministratore attivo con la sua password, con la stessa attesa crescente
    /// dell'accesso. Ok: istante in cui la conferma scade.
    pub fn confirm_admin(&mut self, uid: Uid, pw: &str, now: u32) -> Result<u32, Error> {
        let name = self.user(uid).filter(|u| u.admin && !u.disabled).ok_or(Error::Wrong)?.name.clone();
        self.login(&name, pw, now).map(|_| now.wrapping_add(CONFIRM_MS))
    }

    /// Testo da salvare (mai password in chiaro). Una riga per gruppo e per utente.
    pub fn encode(&self) -> String {
        use core::fmt::Write;
        let mut s = String::new();
        let _ = writeln!(s, "n:{}:{}", self.next_uid, self.next_gid);
        for g in &self.groups {
            let _ = writeln!(s, "g:{}:{}", g.gid, g.name);
        }
        for u in &self.users {
            let _ = write!(s, "u:{}:{}:{}:{}{}:", u.uid, u.name, u.gid, u.admin as u8, u.disabled as u8);
            for (i, g) in u.groups.iter().enumerate() {
                let _ = write!(s, "{}{}", if i > 0 { "," } else { "" }, g);
            }
            let _ = writeln!(s, ":{}", u.hash.map(|h| String::from(h.encode().as_str())).unwrap_or_default());
        }
        s
    }

    pub fn decode(s: &str) -> Result<Accounts, Error> {
        let mut a = Accounts { users: Vec::new(), groups: Vec::new(), next_uid: FIRST_UID, next_gid: 100 };
        for line in s.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.splitn(7, ':').collect();
            let num = |x: &str| x.parse::<u32>().map_err(|_| Error::Corrupt);
            match f.as_slice() {
                ["n", u, g] => {
                    a.next_uid = num(u)?;
                    a.next_gid = num(g)?;
                }
                ["g", gid, name] if valid_name(name) => a.groups.push(Group { gid: num(gid)?, name: (*name).into() }),
                ["u", uid, name, gid, fl, groups, hash] if valid_name(name) && fl.len() == 2 => {
                    let b = fl.as_bytes();
                    let mut gs = Vec::new();
                    for g in groups.split(',').filter(|g| !g.is_empty()) {
                        gs.push(num(g)?);
                    }
                    let hash = if hash.is_empty() { None } else { Some(Hash::decode(hash).ok_or(Error::Corrupt)?) };
                    a.users.push(User { uid: num(uid)?, name: (*name).into(), gid: num(gid)?, groups: gs, admin: b[0] == b'1', disabled: b[1] == b'1', hash, fails: 0, until: 0 });
                }
                _ => return Err(Error::Corrupt),
            }
        }
        if !a.groups.iter().any(|g| g.gid == ADMINS) || !a.groups.iter().any(|g| g.gid == USERS) {
            return Err(Error::Corrupt);
        }
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: [u8; SALT_LEN] = [5; SALT_LEN];

    fn acc() -> (Accounts, Uid, Uid) {
        let mut a = Accounts::new();
        let adm = a.add_user_with("ivan", "segreta", &S, true, 10).unwrap();
        let usr = a.add_user_with("ospite", "pw", &S, false, 10).unwrap();
        (a, adm, usr)
    }

    #[test]
    fn login_giusto_e_sbagliato() {
        let (mut a, adm, _) = acc();
        assert_eq!(a.login("ivan", "no", 0), Err(Error::Wrong));
        assert_eq!(a.login("ivan", "segreta", 0), Ok(adm));
        assert_eq!(a.login("nessuno", "x", 0), Err(Error::Wrong));
    }

    #[test]
    fn attesa_crescente_per_utente() {
        let (mut a, adm, _) = acc();
        for _ in 0..3 {
            assert_eq!(a.login("ivan", "no", 0), Err(Error::Wrong));
        }
        assert_eq!((a.wait("ivan", 500), a.wait("ospite", 500)), (500, 0));
        assert_eq!(a.login("ivan", "segreta", 500), Err(Error::Wait(500)));
        assert_eq!(a.login("ivan", "segreta", 1000), Ok(adm));
        // Gli altri utenti non sono toccati.
        assert!(a.login("ospite", "pw", 0).is_ok());
    }

    #[test]
    fn conferma_solo_da_amministratore() {
        let (mut a, adm, usr) = acc();
        assert_eq!(a.confirm_admin(usr, "pw", 0), Err(Error::Wrong), "un utente standard non conferma");
        assert_eq!(a.confirm_admin(adm, "no", 0), Err(Error::Wrong));
        assert_eq!(a.confirm_admin(adm, "segreta", 7), Ok(7 + CONFIRM_MS));
    }

    #[test]
    fn ultimo_admin_protetto() {
        let (mut a, adm, usr) = acc();
        assert_eq!(a.remove_user(adm), Err(Error::LastAdmin));
        assert_eq!(a.set_admin(adm, false), Err(Error::LastAdmin));
        assert_eq!(a.set_disabled(adm, true), Err(Error::LastAdmin));
        a.set_admin(usr, true).unwrap();
        assert!(a.remove_user(adm).is_ok());
        assert_eq!(a.remove_user(usr), Err(Error::LastAdmin));
    }

    #[test]
    fn disattivato_non_entra() {
        let (mut a, _, usr) = acc();
        a.set_disabled(usr, true).unwrap();
        assert_eq!(a.login("ospite", "pw", 0), Err(Error::Wrong));
    }

    #[test]
    fn nomi_e_gruppi() {
        let (mut a, _, usr) = acc();
        assert_eq!(a.add_user_with("Ivan", "x", &S, false, 10), Err(Error::BadName));
        assert_eq!(a.add_user_with("ivan", "x", &S, false, 10), Err(Error::Exists));
        let g = a.add_group("famiglia").unwrap();
        assert_eq!(a.add_group("admin"), Err(Error::Exists));
        a.join(usr, g).unwrap();
        assert!(a.user(usr).unwrap().in_group(g));
        a.remove_group(g).unwrap();
        assert!(!a.user(usr).unwrap().in_group(g));
        assert_eq!(a.remove_group(ADMINS), Err(Error::NotFound));
    }

    #[test]
    fn salva_e_ricarica() {
        let (mut a, _, usr) = acc();
        let g = a.add_group("foto").unwrap();
        a.join(usr, g).unwrap();
        let t = a.encode();
        assert!(!t.contains("segreta") && t.contains("argon2id$10$"));
        let mut b = Accounts::decode(&t).unwrap();
        assert_eq!(b.login("ivan", "segreta", 0).map(|_| ()), Ok(()));
        assert!(b.user(usr).unwrap().in_group(g));
        assert!(Accounts::decode("u:1:x").is_err());
        assert!(Accounts::decode("").is_err());
    }

    #[test]
    fn hash_vecchio_rifatto_al_login() {
        use alloc::format;
        use haiku_setup::password::Alg;
        let (mut a, _, _) = acc();
        let t = a.encode();
        let old = Hash::with(Alg::Pbkdf2(10), b"vecchia", &[5; SALT_LEN]).encode();
        let line = t.lines().find(|l| l.starts_with("u:")).unwrap();
        let cut = line.rfind(':').unwrap();
        let t = t.replace(line, &format!("{}:{}", &line[..cut], old.as_str()));
        a = Accounts::decode(&t).unwrap();
        let name = a.users()[0].name.clone();
        assert_eq!(a.login_with(&name, "no", 0, 10), Err(Error::Wrong));
        assert!(a.encode().contains("pbkdf2-sha256$10$"), "senza password giusta resta com'è");
        assert!(a.login_with(&name, "vecchia", 0, 10).is_ok());
        assert!(!a.encode().contains("pbkdf2") && a.login_with(&name, "vecchia", 0, 10).is_ok());
    }
}
