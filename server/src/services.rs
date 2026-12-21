//! Registro dei servizi del Server: cosa c'è, cosa è acceso, su quale porta, per chi.
//! Solo un amministratore cambia lo stato. Un servizio non ancora scritto (`ready: false`)
//! si vede nel pannello ma non si accende: niente interruttori finti.
use crate::users::{Accounts, Gid, Uid};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
    File,
    Rete,
    Backup,
    Media,
    Cloud,
    Remoto,
}

impl Cat {
    pub const ALL: [Cat; 6] = [Cat::File, Cat::Rete, Cat::Backup, Cat::Media, Cat::Cloud, Cat::Remoto];
    pub fn name(self) -> &'static str {
        match self {
            Cat::File => "Condivisione file",
            Cat::Rete => "Rete",
            Cat::Backup => "Backup e dischi",
            Cat::Media => "Media center",
            Cat::Cloud => "Cloud personale",
            Cat::Remoto => "Accesso remoto",
        }
    }
}

/// Voce del catalogo (fissa, nel codice).
#[derive(Clone, Copy, Debug)]
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    pub cat: Cat,
    pub about: &'static str,
    /// Porta di partenza (0 = nessuna porta propria).
    pub port: u16,
    /// Il servizio esiste già nel sistema.
    pub ready: bool,
}

const fn s(id: &'static str, name: &'static str, cat: Cat, port: u16, ready: bool, about: &'static str) -> Service {
    Service { id, name, cat, about, port, ready }
}

pub const CATALOG: [Service; 20] = [
    s("sftp", "SFTP", Cat::File, 22, true, "Cartelle via SSH, cifrato. Sperimentale: provato con un client SSH vero nel kernel in QEMU"),
    s("webdav", "WebDAV", Cat::File, 443, true, "Cartelle da browser e app, su HTTPS. Sperimentale: provato con curl nel kernel in QEMU, non con Finder o Windows"),
    s("smb", "SMB", Cat::File, 445, false, "Cartelle per Windows e Mac"),
    s("nfs", "NFS", Cat::File, 2049, false, "Cartelle per Linux e Unix"),
    s("timemachine", "Backup dei Mac", Cat::Backup, 445, false, "Destinazione Time Machine"),
    s("firewall", "Firewall", Cat::Rete, 0, true, "Regole di ingresso e uscita, a stato"),
    s("dhcp", "DHCP", Cat::Rete, 67, true, "Assegna gli indirizzi alla rete di casa"),
    s("dns", "DNS", Cat::Rete, 53, false, "Nomi della rete, con cifratura"),
    s("hotspot", "Hotspot", Cat::Rete, 0, true, "Condivide la connessione"),
    s("snapshot", "Snapshot e specchio", Cat::Backup, 0, false, "Copie istantanee e disco doppio"),
    s("backup", "Backup in rete", Cat::Backup, 0, false, "Copie programmate verso un altro server"),
    s("haikunet", "HaikuNet", Cat::Remoto, 7777, true, "Sperimentale: collegamento privato tra server HaikuOS (abbinamento con codice, ping e ricezione di flussi; non invia ancora)"),
    s("vpn", "Server VPN", Cat::Remoto, 51820, true, "Accesso da fuori casa (WireGuard)"),
    s("panel", "Pannello web", Cat::Remoto, 8443, false, "Gestire il server dal browser"),
    s("media", "Media server", Cat::Media, 8200, false, "Musica, film e foto sulla TV (DLNA)"),
    s("photos", "Foto", Cat::Media, 0, false, "Album condivisi e riconoscimento"),
    s("sync", "Sincronizzazione", Cat::Cloud, 0, false, "Cartelle sempre uguali su tutti i dispositivi"),
    s("caldav", "Calendario e contatti", Cat::Cloud, 443, false, "CalDAV e CardDAV"),
    s("mail", "Posta", Cat::Cloud, 993, false, "Server di posta personale"),
    s("apps", "App di terzi", Cat::Cloud, 0, false, "Pacchetti firmati, isolati con permessi propri"),
];

pub fn find(id: &str) -> Option<&'static Service> {
    CATALOG.iter().find(|s| s.id == id)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SvcError {
    Unknown,
    /// Il servizio non è ancora stato scritto.
    NotReady,
    /// Serve un amministratore.
    Denied,
    BadPort,
    /// Un altro servizio acceso usa già questa porta.
    PortBusy,
    Corrupt,
}

/// Chi può usare un servizio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Who {
    User(Uid),
    Group(Gid),
}

#[derive(Clone)]
struct State {
    id: &'static str,
    on: bool,
    port: u16,
    /// Vuoto = tutti gli utenti.
    only: Vec<Who>,
}

pub struct Registry {
    st: Vec<State>,
}

impl Default for Registry {
    fn default() -> Self {
        Registry { st: CATALOG.iter().map(|c| State { id: c.id, on: false, port: c.port, only: Vec::new() }).collect() }
    }
}

impl Registry {
    fn get(&self, id: &str) -> Result<&State, SvcError> {
        self.st.iter().find(|s| s.id == id).ok_or(SvcError::Unknown)
    }
    fn admin(acc: &Accounts, actor: Uid) -> Result<(), SvcError> {
        if acc.user(actor).is_some_and(|u| u.admin && !u.disabled) { Ok(()) } else { Err(SvcError::Denied) }
    }
    pub fn is_on(&self, id: &str) -> bool {
        self.get(id).is_ok_and(|s| s.on)
    }
    pub fn port(&self, id: &str) -> u16 {
        self.get(id).map_or(0, |s| s.port)
    }
    pub fn only(&self, id: &str) -> &[Who] {
        self.get(id).map_or(&[], |s| &s.only)
    }
    pub fn count_on(&self) -> usize {
        self.st.iter().filter(|s| s.on).count()
    }

    pub fn set_enabled(&mut self, acc: &Accounts, actor: Uid, id: &str, on: bool) -> Result<(), SvcError> {
        Self::admin(acc, actor)?;
        let c = find(id).ok_or(SvcError::Unknown)?;
        if on && !c.ready {
            return Err(SvcError::NotReady);
        }
        let port = self.get(id)?.port;
        if on && port != 0 && self.st.iter().any(|s| s.on && s.id != id && s.port == port && !shares_port(s.id, id)) {
            return Err(SvcError::PortBusy);
        }
        self.st.iter_mut().find(|s| s.id == id).unwrap().on = on;
        Ok(())
    }

    pub fn set_port(&mut self, acc: &Accounts, actor: Uid, id: &str, port: u16) -> Result<(), SvcError> {
        Self::admin(acc, actor)?;
        if port == 0 && find(id).ok_or(SvcError::Unknown)?.port != 0 {
            return Err(SvcError::BadPort);
        }
        if port != 0 && self.st.iter().any(|s| s.on && s.id != id && s.port == port && !shares_port(s.id, id)) {
            return Err(SvcError::PortBusy);
        }
        self.st.iter_mut().find(|s| s.id == id).ok_or(SvcError::Unknown)?.port = port;
        Ok(())
    }

    /// Limita il servizio a certi utenti o gruppi (vuoto = tutti).
    pub fn set_only(&mut self, acc: &Accounts, actor: Uid, id: &str, only: Vec<Who>) -> Result<(), SvcError> {
        Self::admin(acc, actor)?;
        self.st.iter_mut().find(|s| s.id == id).ok_or(SvcError::Unknown)?.only = only;
        Ok(())
    }

    /// Vero se l'utente può usare il servizio acceso.
    pub fn may_use(&self, acc: &Accounts, uid: Uid, id: &str) -> bool {
        let (Ok(s), Some(u)) = (self.get(id), acc.user(uid)) else { return false };
        s.on && !u.disabled && (s.only.is_empty() || s.only.iter().any(|w| match *w {
            Who::User(x) => x == uid,
            Who::Group(g) => u.in_group(g),
        }))
    }

    pub fn encode(&self) -> String {
        use core::fmt::Write;
        let mut t = String::new();
        for s in &self.st {
            let _ = write!(t, "{}:{}:{}:", s.id, s.on as u8, s.port);
            for (i, w) in s.only.iter().enumerate() {
                let (c, n) = match *w {
                    Who::User(n) => ('u', n),
                    Who::Group(n) => ('g', n),
                };
                let _ = write!(t, "{}{}{}", if i > 0 { "," } else { "" }, c, n);
            }
            t.push('\n');
        }
        t
    }

    /// Carica lo stato; i servizi sconosciuti o non pronti restano spenti.
    pub fn decode(text: &str) -> Result<Registry, SvcError> {
        let mut r = Registry::default();
        for line in text.lines().filter(|l| !l.is_empty()) {
            let f: Vec<&str> = line.splitn(4, ':').collect();
            let [id, on, port, only] = f.as_slice() else { return Err(SvcError::Corrupt) };
            let Some(c) = find(id) else { continue };
            let mut v = Vec::new();
            for w in only.split(',').filter(|w| !w.is_empty()) {
                let n: u32 = w[1..].parse().map_err(|_| SvcError::Corrupt)?;
                v.push(match &w[..1] {
                    "u" => Who::User(n),
                    "g" => Who::Group(n),
                    _ => return Err(SvcError::Corrupt),
                });
            }
            let s = r.st.iter_mut().find(|s| s.id == c.id).unwrap();
            s.on = *on == "1" && c.ready;
            s.port = port.parse().map_err(|_| SvcError::Corrupt)?;
            s.only = v;
        }
        Ok(r)
    }
}

/// Servizi che stanno insieme sulla stessa porta (SMB e backup dei Mac).
fn shares_port(a: &str, b: &str) -> bool {
    matches!((a, b), ("smb", "timemachine") | ("timemachine", "smb"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_setup::password::SALT_LEN;

    fn acc() -> (Accounts, Uid, Uid) {
        let mut a = Accounts::new();
        let s = [2; SALT_LEN];
        let adm = a.add_user_with("capo", "x", &s, true, 10).unwrap();
        let u = a.add_user_with("lei", "x", &s, false, 10).unwrap();
        (a, adm, u)
    }

    #[test]
    fn solo_admin_e_solo_servizi_pronti() {
        let (a, adm, u) = acc();
        let mut r = Registry::default();
        assert_eq!(r.set_enabled(&a, u, "vpn", true), Err(SvcError::Denied));
        assert_eq!(r.set_enabled(&a, adm, "vpn", true), Ok(()));
        assert_eq!(r.set_enabled(&a, adm, "smb", true), Err(SvcError::NotReady));
        assert_eq!(r.set_enabled(&a, adm, "nope", true), Err(SvcError::Unknown));
        assert!(r.is_on("vpn") && r.count_on() == 1);
        r.set_enabled(&a, adm, "vpn", false).unwrap();
        assert!(!r.is_on("vpn"));
    }

    #[test]
    fn porta_occupata() {
        let (a, adm, _) = acc();
        let mut r = Registry::default();
        r.set_enabled(&a, adm, "vpn", true).unwrap();
        assert_eq!(r.set_port(&a, adm, "dhcp", 51820), Err(SvcError::PortBusy));
        assert_eq!(r.set_port(&a, adm, "dhcp", 6700), Ok(()));
        assert_eq!(r.set_enabled(&a, adm, "dhcp", true), Ok(()));
        assert_eq!(r.set_port(&a, adm, "vpn", 0), Err(SvcError::BadPort));
    }

    #[test]
    fn chi_puo_usare() {
        let (mut a, adm, u) = acc();
        let g = a.add_group("amici").unwrap();
        let mut r = Registry::default();
        assert!(!r.may_use(&a, u, "vpn"), "spento");
        r.set_enabled(&a, adm, "vpn", true).unwrap();
        assert!(r.may_use(&a, u, "vpn"), "vuoto = tutti");
        r.set_only(&a, adm, "vpn", alloc::vec![Who::Group(g)]).unwrap();
        assert!(!r.may_use(&a, u, "vpn"));
        a.join(u, g).unwrap();
        assert!(r.may_use(&a, u, "vpn"));
        a.set_disabled(u, true).unwrap();
        assert!(!r.may_use(&a, u, "vpn"));
    }

    #[test]
    fn salva_e_ricarica() {
        let (a, adm, u) = acc();
        let mut r = Registry::default();
        r.set_enabled(&a, adm, "vpn", true).unwrap();
        r.set_port(&a, adm, "vpn", 4000).unwrap();
        r.set_only(&a, adm, "vpn", alloc::vec![Who::User(u), Who::Group(1)]).unwrap();
        let b = Registry::decode(&r.encode()).unwrap();
        assert!(b.is_on("vpn") && b.port("vpn") == 4000 && b.only("vpn").len() == 2);
        assert!(Registry::decode("vpn:1\n").is_err());
        // Un servizio non pronto non si accende nemmeno da file.
        assert!(!Registry::decode("smb:1:445:\n").unwrap().is_on("smb"));
    }

    #[test]
    fn catalogo_senza_doppioni() {
        for (i, c) in CATALOG.iter().enumerate() {
            assert!(CATALOG[i + 1..].iter().all(|d| d.id != c.id));
        }
    }
}
